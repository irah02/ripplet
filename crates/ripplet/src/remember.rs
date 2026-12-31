//! Windows that reopen where they were, with the size they had.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Bounds, Context, DisplayId, Pixels, Point, Size, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::persist;

/// How long a window has to settle: systems place, zoom and animate it in
/// several steps, and only the last one is where it is.
const SETTLE: Duration = Duration::from_millis(400);
/// How far a system may put a window from where it was asked to, for the
/// frame around it. Further away, something else moved it.
const FRAME: f32 = 64.;
/// How far apart windows with one key open.
const STEP: f32 = 28.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    #[default]
    Normal,
    Maximized,
    Fullscreen,
}

/// What is stored. Position and size are the ones to go back to while the
/// window is maximized or full screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Place {
    width: f32,
    height: f32,
    /// Unknown on Wayland, which doesn't tell.
    #[serde(default)]
    at: Option<(f32, f32)>,
    #[serde(default)]
    state: State,
    /// The display `at` is on, by its lasting id.
    #[serde(default)]
    display: Option<String>,
}

impl Place {
    fn is_sound(&self) -> bool {
        let (x, y) = self.at.unwrap_or_default();
        [self.width, self.height].iter().all(|n| (1. ..1e5).contains(n))
            && [x, y].iter().all(|n| n.abs() < 1e6)
    }
}

thread_local! {
    static KEEPERS: RefCell<Vec<std::rc::Weak<RefCell<Keeper>>>> = const { RefCell::new(Vec::new()) };
    /// How many windows are open for each key.
    static OPEN: RefCell<BTreeMap<String, usize>> = const { RefCell::new(BTreeMap::new()) };
}

/// Where to open a window, and what keeps its place up to date.
pub(crate) struct Opening {
    pub bounds: WindowBounds,
    pub display: Option<DisplayId>,
    pub keeper: Keeper,
}

pub(crate) struct Keeper {
    key: String,
    place: Place,
    /// Where it was asked to open.
    asked: Point<Pixels>,
    /// How far from there the system put it, once that is known.
    off: Option<Point<Pixels>>,
    waiting: bool,
    /// Where it is, when that isn't stored yet.
    unsaved: Option<Place>,
}

/// The place stored for `key`, or the middle of the screen in `default` size.
pub(crate) fn opening(key: &str, default: Size<Pixels>, min: Option<Size<Pixels>>, cx: &App) -> Opening {
    let stored = persist::load::<Place>(&stored_as(key)).filter(Place::is_sound);
    let place = stored.unwrap_or(Place {
        width: default.width.into(),
        height: default.height.into(),
        at: None,
        state: State::Normal,
        display: None,
    });
    let wanted = size(px(place.width), px(place.height)).max(&min.unwrap_or_default());
    let known = place.display.as_ref().and_then(|id| {
        cx.displays().into_iter().find(|d| d.uuid().is_ok_and(|uuid| uuid.to_string() == *id))
    });
    // A position is about its display: without that, it means nothing.
    let at = place.at.filter(|_| known.is_some() || place.display.is_none());
    let display = known.or_else(|| cx.primary_display());
    let others = OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let count = open.entry(key.to_string()).or_default();
        *count += 1;
        *count - 1
    });
    let bounds = match &display {
        // Wayland's compositor decides, and tells sizes in units of its own.
        Some(display) if !is_wayland(cx) => {
            let screen = display.visible_bounds();
            let at = at.map(|(x, y)| point(px(x), px(y)));
            let at = at.unwrap_or_else(|| screen.center() - point(wanted.width / 2., wanted.height / 2.));
            let step = px(STEP * others as f32);
            fit(Bounds::new(at + point(step, step), wanted), screen)
        }
        _ => Bounds::new(Point::default(), wanted),
    };
    Opening {
        bounds: match place.state {
            State::Normal => WindowBounds::Windowed(bounds),
            State::Maximized => WindowBounds::Maximized(bounds),
            State::Fullscreen => WindowBounds::Fullscreen(bounds),
        },
        display: display.map(|d| d.id()),
        keeper: Keeper {
            key: key.to_string(),
            place,
            asked: bounds.origin,
            off: None,
            waiting: false,
            unsaved: None,
        },
    }
}

fn stored_as(key: &str) -> String {
    format!("window:{key}")
}

fn is_wayland(cx: &App) -> bool {
    cx.compositor_name() == "Wayland"
}

/// `window`, moved into `screen` if it is too large for it, or if its middle
/// or its top, which it is dragged by, would be out of reach.
fn fit(window: Bounds<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = window.size.min(&screen.size);
    if size == window.size && screen.contains(&window.center()) && window.top() >= screen.top() {
        return window;
    }
    let last = screen.bottom_right() - point(size.width, size.height);
    Bounds::new(window.origin.min(&last).max(&screen.origin), size)
}

impl Keeper {
    /// Follows `window` for as long as it is open.
    pub(crate) fn watch<T: 'static>(self, window: &mut Window, cx: &mut Context<T>) {
        let keeper = Rc::new(RefCell::new(self));
        // Once without a change, to learn where the system put it.
        settle(&keeper, window, cx);
        KEEPERS.with(|k| k.borrow_mut().push(Rc::downgrade(&keeper)));
        cx.observe_window_bounds(window, move |_, window, cx| {
            // Closed before it settles, it is stored as it is now.
            keeper.borrow_mut().look(window, cx);
            settle(&keeper, window, cx);
        })
        .detach();
    }

    /// Notes where `window` is, once it is known where the system puts it.
    fn look(&mut self, window: &Window, cx: &App) {
        if self.off.is_some() || is_wayland(cx) {
            let place = self.place_of(window, cx);
            self.unsaved = Some(place);
        }
    }

    fn store(&mut self) {
        let Some(place) = self.unsaved.take().filter(|p| *p != self.place && p.is_sound()) else { return };
        if let Ok(json) = serde_json::to_value(&place) {
            persist::store(&stored_as(&self.key), json);
        }
        self.place = place;
    }

    fn record(&mut self, window: &Window, cx: &App) {
        let place = self.place_of(window, cx);
        self.unsaved = Some(place);
        self.store();
    }

    fn place_of(&mut self, window: &Window, cx: &App) -> Place {
        let now = window.window_bounds();
        let mut place = self.place.clone();
        place.state = match now {
            WindowBounds::Windowed(_) => State::Normal,
            WindowBounds::Maximized(_) => State::Maximized,
            WindowBounds::Fullscreen(_) => State::Fullscreen,
        };
        place.display = window.display(cx).and_then(|d| d.uuid().ok()).map(|id| id.to_string());
        // Otherwise X11 reports the maximized size: keep the one before.
        if let WindowBounds::Windowed(bounds) = now {
            // macOS reports the window with its title bar, and opens one by
            // the size of what is in it.
            let size = if cfg!(target_os = "macos") { window.viewport_size() } else { bounds.size };
            (place.width, place.height) = (size.width.into(), size.height.into());
            if !is_wayland(cx) {
                let asked = self.asked;
                let off = *self.off.get_or_insert_with(|| {
                    let off = bounds.origin - asked;
                    let near = off.x.abs() <= px(FRAME) && off.y.abs() <= px(FRAME);
                    if near { off } else { Point::default() }
                });
                let at = bounds.origin - off;
                place.at = Some((at.x.into(), at.y.into()));
            }
        }
        place
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // The thread may be ending.
        if std::thread::panicking() || OPEN.try_with(|_| ()).is_err() {
            return;
        }
        self.store();
        let _ = OPEN.try_with(|open| {
            if let Some(count) = open.borrow_mut().get_mut(&self.key) {
                *count -= 1;
            }
        });
    }
}

/// The app quits: stores where its windows are.
pub(crate) fn quit() {
    for keeper in KEEPERS.with(|k| k.take()) {
        if let Some(keeper) = keeper.upgrade() {
            keeper.borrow_mut().store();
        }
    }
}

fn settle<T: 'static>(keeper: &Rc<RefCell<Keeper>>, window: &mut Window, cx: &mut Context<T>) {
    if std::mem::replace(&mut keeper.borrow_mut().waiting, true) {
        return;
    }
    let keeper = Rc::downgrade(keeper);
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor().timer(SETTLE).await;
        let _ = cx.update(|window, cx| {
            if let Some(keeper) = keeper.upgrade() {
                let mut keeper = keeper.borrow_mut();
                keeper.waiting = false;
                keeper.record(window, cx);
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn a_window_stays_where_it_can_be_reached() {
        // A second display, right of the first, under a 30 px bar.
        let screen = at(1920., 30., 1000., 770.);
        let same = [at(2000., 100., 400., 300.), at(1800., 30., 400., 300.), at(2700., 500., 400., 300.)];
        for window in same {
            assert_eq!(fit(window, screen), window, "partly outside is how it was left");
        }
        assert_eq!(fit(at(100., 100., 400., 300.), screen), at(1920., 100., 400., 300.), "left of it");
        assert_eq!(fit(at(2900., 900., 400., 300.), screen), at(2520., 500., 400., 300.), "past its end");
        assert_eq!(fit(at(2000., -10., 400., 300.), screen), at(2000., 30., 400., 300.), "title bar hidden");
        assert_eq!(fit(at(2000., 100., 4000., 3000.), screen), screen, "a smaller screen than before");
    }

    #[test]
    fn nonsense_in_the_file_is_not_a_place() {
        let place = |json| serde_json::from_str::<Place>(json).is_ok_and(|p| p.is_sound());
        assert!(place(r#"{"width": 300, "height": 200}"#));
        assert!(!place(r#"{"width": 0, "height": 200}"#));
        assert!(!place(r#"{"width": 300, "height": 1e30}"#));
        assert!(!place(r#"{"width": 300, "height": 200, "at": [1e30, 0]}"#));
    }
}
