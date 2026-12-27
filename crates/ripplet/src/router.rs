//! Client-side routing, in the spirit of Next.js / React Router.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn home() -> Div {
//! #     div()
//! # }
//! # fn user_page(_: String) -> Div {
//! #     div()
//! # }
//! # fn docs(_: Option<String>) -> Div {
//! #     div()
//! # }
//! # fn not_found(_: &str) -> Div {
//! #     div()
//! # }
//! # fn shell(_: AnyElement) -> Div {
//! #     div()
//! # }
//! # fn main() {
//! Router::new()
//!     .route("/", |_| home())
//!     .route("/users/:id", |p| user_page(p.get("id").unwrap_or_default()))
//!     .route("/docs/*rest", |p| docs(p.get("rest")))
//!     .fallback(|p| not_found(p.path()))
//!     .layout(|outlet, _, _| shell(outlet))
//!     .into_component();
//! # }
//! ```
//!
//! Each matched URL gets its own component instance, so navigating from
//! `/users/1` to `/users/2` starts the page with fresh state, while state
//! *outside* the outlet (e.g. in the layout) is preserved.

use std::panic::Location;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, StatefulInteractiveElement, Window, div,
    prelude::*,
};
use ripplet_reactive::{Signal, expect_context, provide_context, signal};

use crate::component::{Component, component};

// ---------------------------------------------------------------------------
// Navigation state
// ---------------------------------------------------------------------------

/// History-backed navigation, available to every component under a router
/// through [`use_navigator`]. `Copy`.
#[derive(Clone, Copy)]
pub struct Navigator {
    location: Signal<String>,
    back: Signal<Vec<String>>,
    forward: Signal<Vec<String>>,
}

impl Navigator {
    fn new(initial: String) -> Self {
        Navigator { location: signal(initial), back: signal(Vec::new()), forward: signal(Vec::new()) }
    }

    /// The current URL, e.g. `/users/3?tab=posts` (tracked).
    pub fn location(&self) -> String {
        self.location.get()
    }

    /// The current path without the query string (tracked).
    pub fn path(&self) -> String {
        self.location.with(|l| split_query(l).0.to_owned())
    }

    /// `true` if the current path equals `href` or is nested below it.
    pub fn is_active(&self, href: &str) -> bool {
        self.location.with(|l| {
            let path = split_query(l).0;
            path == href || (href != "/" && path.starts_with(href) && path[href.len()..].starts_with('/'))
        })
    }

    /// Navigates to `href`, adding it to the history.
    pub fn push(&self, href: impl Into<String>) {
        let href = href.into();
        let current = self.location.get_untracked();
        if current == href {
            return;
        }
        ripplet_reactive::batch(|| {
            self.back.update(|b| b.push(current));
            self.forward.update(Vec::clear);
            self.location.set(href);
        });
    }

    /// Navigates to `href`, replacing the current history entry.
    pub fn replace(&self, href: impl Into<String>) {
        self.location.set(href.into());
    }

    /// Goes to the previous page, if any.
    pub fn go_back(&self) {
        let Some(previous) = self.back.with_untracked(|b| b.last().cloned()) else { return };
        ripplet_reactive::batch(|| {
            self.back.update(|b| {
                b.pop();
            });
            self.forward.update(|f| f.push(self.location.get_untracked()));
            self.location.set(previous);
        });
    }

    /// Goes to the next page after going back, if any.
    pub fn go_forward(&self) {
        let Some(next) = self.forward.with_untracked(|f| f.last().cloned()) else { return };
        ripplet_reactive::batch(|| {
            self.forward.update(|f| {
                f.pop();
            });
            self.back.update(|b| b.push(self.location.get_untracked()));
            self.location.set(next);
        });
    }

    /// Whether [`go_back`](Self::go_back) has somewhere to go (tracked).
    pub fn can_go_back(&self) -> bool {
        self.back.with(|b| !b.is_empty())
    }

    /// Whether [`go_forward`](Self::go_forward) has somewhere to go (tracked).
    pub fn can_go_forward(&self) -> bool {
        self.forward.with(|f| !f.is_empty())
    }
}

/// The navigator of the closest enclosing [`Router`].
#[track_caller]
pub fn use_navigator() -> Navigator {
    expect_context::<Navigator>()
}

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

/// Path parameters and query string of the matched route.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params {
    path: String,
    params: Vec<(String, String)>,
    query: Vec<(String, String)>,
}

impl Params {
    /// A path parameter such as `id` in `/users/:id`, or a wildcard's name.
    pub fn get(&self, name: &str) -> Option<String> {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }
    /// A query parameter, e.g. `tab` in `?tab=posts`.
    pub fn query(&self, name: &str) -> Option<String> {
        self.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }
    /// The current path, such as `/notes/42`.
    pub fn path(&self) -> &str {
        &self.path
    }
}

fn split_query(location: &str) -> (&str, &str) {
    location.split_once('?').unwrap_or((location, ""))
}

#[derive(Debug, PartialEq)]
enum Segment {
    Static(String),
    Param(String),
    Rest(String),
}

fn parse_pattern(pattern: &str) -> Vec<Segment> {
    pattern
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Some(name) = s.strip_prefix(':') {
                Segment::Param(name.to_owned())
            } else if let Some(name) = s.strip_prefix('*') {
                Segment::Rest(if name.is_empty() { "rest".into() } else { name.to_owned() })
            } else {
                Segment::Static(s.to_owned())
            }
        })
        .collect()
}

/// Decodes `%XX` escapes (and `+` as space in query strings). Invalid
/// escapes are kept literally; invalid UTF-8 is replaced.
fn percent_decode(s: &str, plus_is_space: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'%'
            && let Some(hex) = bytes.get(i + 1..i + 3)
            && let Some(decoded) = std::str::from_utf8(hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(decoded);
            i += 3;
            continue;
        }
        out.push(if byte == b'+' && plus_is_space { b' ' } else { byte });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn match_route(pattern: &[Segment], location: &str) -> Option<Params> {
    let (path, query) = split_query(location);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut params = Vec::new();
    let mut i = 0;
    for segment in pattern {
        match segment {
            Segment::Static(s) => {
                if parts.get(i) != Some(&s.as_str()) {
                    return None;
                }
            }
            Segment::Param(name) => params.push((name.clone(), percent_decode(parts.get(i)?, false))),
            Segment::Rest(name) => {
                let rest: Vec<String> =
                    parts[i.min(parts.len())..].iter().map(|p| percent_decode(p, false)).collect();
                params.push((name.clone(), rest.join("/")));
                i = parts.len();
                break;
            }
        }
        i += 1;
    }
    if i != parts.len() {
        return None;
    }
    let query = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (percent_decode(k, true), percent_decode(v, true))
        })
        .collect();
    Some(Params { path: path.to_owned(), params, query })
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

type View = Rc<dyn Fn(&Params) -> AnyElement>;
type Layout = Rc<dyn Fn(AnyElement, &mut Window, &mut App) -> AnyElement>;

/// Declarative route table. Turn it into a component with
/// [`Router::into_component`]; it provides a [`Navigator`] to its subtree.
pub struct Router {
    initial: String,
    routes: Vec<(Vec<Segment>, View)>,
    fallback: Option<View>,
    layout: Option<Layout>,
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

impl Router {
    /// A router with no routes, starting at `/`.
    pub fn new() -> Self {
        Router { initial: "/".into(), routes: Vec::new(), fallback: None, layout: None }
    }

    /// The URL shown first (defaults to `/`).
    pub fn initial(mut self, href: impl Into<String>) -> Self {
        self.initial = href.into();
        self
    }

    /// Adds a route. Patterns support `:param` and a trailing `*rest`.
    /// Routes are matched in insertion order.
    pub fn route<E: IntoElement>(mut self, pattern: &str, view: impl Fn(&Params) -> E + 'static) -> Self {
        self.routes.push((parse_pattern(pattern), Rc::new(move |p| view(p).into_any_element())));
        self
    }

    /// Rendered when no route matches (Next's `not-found`).
    pub fn fallback<E: IntoElement>(mut self, view: impl Fn(&Params) -> E + 'static) -> Self {
        self.fallback = Some(Rc::new(move |p| view(p).into_any_element()));
        self
    }

    /// Wraps every page (Next's `layout`). Receives the routed page.
    pub fn layout<E: IntoElement>(
        mut self,
        layout: impl Fn(AnyElement, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.layout = Some(Rc::new(move |outlet, window, cx| layout(outlet, window, cx).into_any_element()));
        self
    }

    #[track_caller]
    /// Builds the router's component, to place in the app's tree.
    pub fn into_component(self) -> Component {
        let Router { initial, routes, fallback, layout } = self;
        component(move || {
            let nav = Navigator::new(initial);
            provide_context(nav);
            move |window: &mut Window, cx: &mut App| {
                let location = nav.location();
                let matched = routes
                    .iter()
                    .find_map(|(pattern, view)| Some((match_route(pattern, &location)?, view.clone())));
                let (params, view) = match (matched, &fallback) {
                    (Some(hit), _) => hit,
                    (None, Some(fallback)) => (
                        Params { path: split_query(&location).0.to_owned(), ..Default::default() },
                        fallback.clone(),
                    ),
                    (None, None) => (
                        Params { path: split_query(&location).0.to_owned(), ..Default::default() },
                        Rc::new(|p: &Params| {
                            div().child(format!("No route for {}", p.path())).into_any_element()
                        }) as View,
                    ),
                };
                // One page instance per *path*: navigating to another path gives
                // fresh page state, while a query change (`?tab=2`) keeps it
                // and just passes the new params.
                let path = params.path().to_owned();
                let page = Component::with_props(Location::caller(), params, move |params, _, _| {
                    move |_: &mut Window, _: &mut App| params.with(|p| view(p))
                })
                .key(ElementId::Name(format!("ripplet-route:{path}").into()))
                .into_any_element();
                match &layout {
                    Some(layout) => layout(page, window, cx),
                    None => page,
                }
            }
        })
    }
}

/// A clickable element that navigates to `href` (Next's `<Link>`).
/// Style it like any other GPUI `div`. Its element id combines the call site
/// and `href`, so several links to the same page don't collide; inside a loop
/// that repeats an `href`, give each its own id with `.id(...)`.
#[track_caller]
pub fn link(href: impl Into<String>) -> gpui::Stateful<gpui::Div> {
    let href = href.into();
    let nav = use_navigator();
    let theme = crate::ui::use_theme();
    let site = ElementId::CodeLocation(*Location::caller());
    div()
        .id(ElementId::NamedChild(std::sync::Arc::new(site), format!("ripplet-link:{href}").into()))
        .focusable()
        .tab_stop(true)
        .role(gpui::Role::Link)
        .focus_visible(move |s| crate::focus::focus_ring(s, &theme))
        .cursor_pointer()
        .on_click(move |_, _, _| nav.push(href.clone()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn percent_decoding() {
        assert_eq!(super::percent_decode("caf%C3%A9%20bar", false), "café bar");
        assert_eq!(super::percent_decode("a+b%2", true), "a b%2");
        assert_eq!(super::percent_decode("%zz", false), "%zz");
    }

    use super::*;

    #[test]
    fn matches_static_param_rest_and_query() {
        let p = parse_pattern("/users/:id");
        let hit = match_route(&p, "/users/42?tab=posts").unwrap();
        assert_eq!(hit.get("id").as_deref(), Some("42"));
        assert_eq!(hit.query("tab").as_deref(), Some("posts"));
        assert!(match_route(&p, "/users").is_none());
        assert!(match_route(&p, "/users/1/extra").is_none());

        let root = parse_pattern("/");
        assert!(match_route(&root, "/").is_some());
        assert!(match_route(&root, "/x").is_none());

        let rest = parse_pattern("/docs/*path");
        assert_eq!(match_route(&rest, "/docs/a/b").unwrap().get("path").as_deref(), Some("a/b"));
        assert_eq!(match_route(&rest, "/docs").unwrap().get("path").as_deref(), Some(""));
    }
}
