//! Files: a small file browser built on Ripplet.
//!
//! Shows async data loaded on background threads (`resource` +
//! `spawn_background`), a reducer for navigation history, a virtual list
//! over thousands of entries, breadcrumbs, keyboard navigation, image and
//! text previews, and error states.
//!
//! `files [folder]` opens `folder`, or your home folder.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model;

use std::path::PathBuf;

use model::{Entry, History, Kind, Nav, Preview};
use ripplet::gpui::{ClickEvent, FontWeight, ObjectFit};
use ripplet::prelude::*;

fn main() {
    let start = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"));
    let start = std::fs::canonicalize(&start).unwrap_or(start);
    App::new("Files").app_id("dev.ripplet.Files").size(1040., 680.).run(move || {
        component(move || {
            let browser = Browser::new(start, persisted("show_hidden", false));
            move |_, _| app(browser)
        })
    });
}

/// The browser's state. `Copy`.
#[derive(Clone, Copy)]
struct Browser {
    history: Store<History>,
    nav: Dispatch<Nav>,
    show_hidden: Signal<bool>,
    filter: Signal<String>,
    selected: Signal<Option<PathBuf>>,
}

impl Browser {
    fn new(start: PathBuf, show_hidden: Signal<bool>) -> Self {
        let (history, nav) = reducer(History::new(start), History::reduce);
        Browser { history, nav, show_hidden, filter: signal(String::new()), selected: signal(None) }
    }

    /// Navigates, starting the new folder with no filter or selection.
    fn go(&self, nav: Nav) {
        batch(|| {
            self.nav.send(nav);
            self.filter.set(String::new());
            self.selected.set(None);
        });
    }

    /// Opens a folder, or selects a file.
    fn activate(&self, entry: &Entry) {
        match entry.kind {
            Kind::Dir => self.go(Nav::Open(entry.path.clone())),
            Kind::File => self.selected.set(Some(entry.path.clone())),
        }
    }
}

fn app(browser: Browser) -> Component {
    component_with(move |_, cx| {
        let b = browser;
        set_app_menus(
            cx,
            vec![
                AppMenu::new("File", vec![MenuItem::with_app("Quit", |_, cx| cx.quit()).hint("Ctrl+Q")]),
                AppMenu::new(
                    "Go",
                    vec![
                        MenuItem::new("Back", move || b.go(Nav::Back)).hint("Alt+Left"),
                        MenuItem::new("Forward", move || b.go(Nav::Forward)).hint("Alt+Right"),
                        MenuItem::new("Enclosing folder", move || b.go(Nav::Up)).hint("Alt+Up"),
                    ],
                ),
                AppMenu::new(
                    "View",
                    vec![
                        MenuItem::new("Show hidden files", move || b.show_hidden.update(|h| *h = !*h))
                            .hint("Ctrl+H"),
                    ],
                ),
            ],
        );
        shortcut("mod-q", |_, cx| cx.quit());
        shortcut("alt-left", move |_, _| b.go(Nav::Back));
        shortcut("alt-right", move |_, _| b.go(Nav::Forward));
        shortcut("alt-up", move |_, _| b.go(Nav::Up));
        shortcut("backspace", move |_, _| b.go(Nav::Up)); // not while typing in the filter
        shortcut("mod-h", move |_, _| b.show_hidden.update(|h| *h = !*h));
        move |_, _| {
            let t = use_theme();
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.background)
                .text_color(t.text)
                .child(menu_bar())
                .child(toolbar(b))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(folders(b))
                        .child(listing(b))
                        .child(preview_pane(b)),
                )
        }
    })
}

/// The folder tree: rooted at your home folder (or the start folder when
/// it's elsewhere), loading each folder's subfolders when it's opened, and
/// following the current folder both ways.
fn folders(b: Browser) -> Component {
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    component(move || {
        let start = b.history.with_untracked(|h| h.current.clone());
        let root = std::env::home_dir()
            .and_then(|h| std::fs::canonicalize(h).ok())
            .filter(|h| start.starts_with(h))
            .unwrap_or_else(|| start.clone());
        let children = signal(HashMap::<PathBuf, Vec<PathBuf>>::new());
        let expanded = signal(HashSet::from([root.clone()]));
        let selected = signal(Some(start));
        let load = move |dir: &Path| {
            if children.with_untracked(|c| c.contains_key(dir)) {
                return;
            }
            let subdirs = model::list_dir(dir, b.show_hidden.get_untracked())
                .map(|es| es.into_iter().filter(|e| e.kind == Kind::Dir).map(|e| e.path).collect())
                .unwrap_or_default();
            children.update(|c| {
                c.insert(dir.to_path_buf(), subdirs);
            });
        };
        // Open folders get their children; showing hidden files reloads.
        effect(move || {
            b.show_hidden.track();
            untrack(|| children.set(HashMap::new()));
        });
        effect(move || {
            children.track();
            for dir in expanded.get() {
                untrack(|| load(&dir));
            }
        });
        // The current folder is selected, with its ancestors open.
        let root2 = root.clone();
        effect(move || {
            let cwd = b.history.with(|h| h.current.clone());
            untrack(|| {
                if cwd.starts_with(&root2) {
                    let opens: Vec<PathBuf> = cwd
                        .ancestors()
                        .skip(1)
                        .take_while(|a| a.starts_with(&root2))
                        .map(Path::to_path_buf)
                        .collect();
                    if opens.iter().any(|a| !expanded.with(|e| e.contains(a))) {
                        expanded.update(|e| e.extend(opens));
                    }
                }
                if selected.get().as_ref() != Some(&cwd) {
                    selected.set(Some(cwd));
                }
            });
        });
        // Selecting a folder in the tree opens it.
        effect(move || {
            if let Some(dir) = selected.get() {
                untrack(|| {
                    if b.history.with(|h| h.current != dir) {
                        b.go(Nav::Open(dir));
                    }
                });
            }
        });
        let items = move || {
            fn node(
                dir: &Path,
                name: String,
                children: &HashMap<PathBuf, Vec<PathBuf>>,
            ) -> TreeItem<PathBuf> {
                let item = TreeItem::new(dir.to_path_buf(), name).icon(Icon::Folder);
                match children.get(dir) {
                    Some(subs) => item.children(subs.iter().map(|p| {
                        let name =
                            p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        node(p, name, children)
                    })),
                    None => item.expandable(),
                }
            }
            let name = root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string());
            children.with(|c| vec![node(&root, name, c)])
        };
        let tree = std::rc::Rc::new(move || tree_view("folders", items.clone(), selected, expanded));
        move |_, _| {
            let t = use_theme();
            div()
                .w(px(220.))
                .flex_none()
                .h_full()
                .p_1()
                .bg(t.surface)
                .border_r_1()
                .border_color(t.border)
                .child(tree())
        }
    })
}

fn toolbar(b: Browser) -> Component {
    component(move || {
        let can_back = b.history.select(|h| !h.back.is_empty());
        let can_forward = b.history.select(|h| !h.forward.is_empty());
        let crumbs = b.history.select(|h| model::breadcrumbs(&h.current));
        move |_, _| {
            let t = use_theme();
            let nav_button = |id: &'static str, label: &'static str, enabled: bool, nav: fn() -> Nav| {
                ui::button(id, label, Variant::Ghost)
                    .when(!enabled, |d| d.opacity(0.35))
                    .on_click(move |_, _, _| b.go(nav()))
            };
            let mut path = ui::row().flex_1().min_w_0().gap_0p5().overflow_hidden();
            let crumbs = crumbs.get();
            let last = crumbs.len().saturating_sub(1);
            for (i, (name, target)) in crumbs.into_iter().enumerate() {
                if i > 0 {
                    path = path.child(div().text_color(t.muted).child("›"));
                }
                path = path.child(
                    div()
                        .id(("crumb", i))
                        .debug_selector(move || format!("crumb-{i}"))
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.))
                        .text_sm()
                        .when(i == last, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .when(i != last, |d| d.text_color(t.muted))
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.border.opacity(0.6)))
                        .on_click(move |_, _, _| b.go(Nav::Open(target.clone())))
                        .child(name),
                );
            }
            ui::row()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(t.border)
                .child(nav_button("back", "←", can_back.get(), || Nav::Back))
                .child(nav_button("forward", "→", can_forward.get(), || Nav::Forward))
                .child(nav_button("up", "↑", true, || Nav::Up))
                .child(path)
                .child(div().w(px(200.)).child(text_input(b.filter).placeholder("Filter")))
                .child(ui::row().child(ui::muted("Hidden")).child(switch("show-hidden", b.show_hidden)))
        }
    })
}

fn listing(b: Browser) -> Component {
    component(move || {
        let cwd = b.history.select(|h| h.current.clone());
        // Re-lists whenever the folder or the hidden-files setting changes,
        // on a background thread; a newer request cancels an older one.
        let entries = resource(
            move || (cwd.get(), b.show_hidden.get()),
            |(dir, hidden)| {
                spawn_background(async move {
                    model::list_dir(&dir, hidden).map_err(|e| format!("Can't open {}: {e}", dir.display()))
                })
            },
        );
        let rows = derived(move || {
            entries.get().map(|all| model::filter(&all, &b.filter.get())).unwrap_or_default()
        });

        // Arrow keys move the selection, Enter opens it (while not typing).
        let step = move |delta: isize| {
            rows.with(|rows| {
                if rows.is_empty() {
                    return;
                }
                let current = b.selected.with(|s| rows.iter().position(|e| Some(&e.path) == s.as_ref()));
                let next = match current {
                    Some(i) => (i as isize + delta).clamp(0, rows.len() as isize - 1) as usize,
                    None if delta > 0 => 0,
                    None => rows.len() - 1,
                };
                b.selected.set(Some(rows[next].path.clone()));
            })
        };
        shortcut("down", move |_, _| step(1));
        shortcut("up", move |_, _| step(-1));
        shortcut("enter", move |_, _| {
            let entry = rows
                .with(|rows| b.selected.with(|s| rows.iter().find(|e| Some(&e.path) == s.as_ref()).cloned()));
            if let Some(entry) = entry {
                b.activate(&entry);
            }
        });

        move |_, _| {
            let t = use_theme();
            let body = match entries.state() {
                AsyncState::Loading => centered(ui::muted("Loading…")),
                AsyncState::Failed(error) => centered(
                    ui::column()
                        .items_center()
                        .gap_3()
                        .child(div().debug_selector(|| "list-error".into()).text_color(t.danger).child(error))
                        .child(
                            ui::button("error-back", "Go back", Variant::Ghost)
                                .on_click(move |_, _, _| b.go(Nav::Back)),
                        ),
                ),
                AsyncState::Ready(all) if rows.with(Vec::is_empty) => {
                    centered(ui::muted(if all.is_empty() {
                        "This folder is empty."
                    } else {
                        "Nothing matches the filter."
                    }))
                }
                AsyncState::Ready(_) => virtual_list("entries", rows, move |i, e: &Entry| entry_row(b, i, e))
                    .flex_1()
                    .into_any_element(),
            };
            let count = rows.with(Vec::len);
            div().flex_1().min_w_0().h_full().flex().flex_col().child(body).child(
                div().px_3().py_1().border_t_1().border_color(t.border).child(ui::muted(if count == 1 {
                    "1 item".into()
                } else {
                    format!("{count} items")
                })),
            )
        }
    })
}

fn centered(child: impl IntoElement) -> AnyElement {
    div().flex_1().flex().items_center().justify_center().p_6().child(child).into_any_element()
}

fn entry_row(b: Browser, i: usize, entry: &Entry) -> impl IntoElement + use<> {
    let t = use_theme();
    let selected = b.selected.with(|s| s.as_ref() == Some(&entry.path));
    let name = entry.name.clone();
    let selector = format!("entry-{name}");
    let for_click = entry.clone();
    let is_dir = entry.kind == Kind::Dir;
    div()
        .id(("entry", i))
        .debug_selector(move || selector.clone())
        .h(px(30.))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .cursor_pointer()
        .when(selected, |d| d.bg(t.accent.opacity(0.18)))
        .when(!selected, |d| d.hover(move |s| s.bg(t.border.opacity(0.5))))
        .when(entry.is_hidden(), |d| d.opacity(0.6))
        .on_click(move |event: &ClickEvent, _, _| {
            // A single click selects; a double click (or Enter) opens.
            if event.click_count() >= 2 {
                b.activate(&for_click);
            } else {
                b.selected.set(Some(for_click.path.clone()));
            }
        })
        .child(div().w(px(16.)).text_color(if is_dir { t.accent } else { t.muted }).child(if is_dir {
            "▸"
        } else {
            "·"
        }))
        .child(div().flex_1().min_w_0().truncate().child(if is_dir { format!("{name}/") } else { name }))
        .child(div().text_xs().text_color(t.muted).child(if is_dir {
            String::new()
        } else {
            model::human_size(entry.size)
        }))
}

fn preview_pane(b: Browser) -> Component {
    component(move || {
        let preview = resource(
            move || b.selected.get(),
            |path| {
                spawn_background(async move {
                    match path {
                        Some(path) => model::preview(&path).map(Some).map_err(|e| e.to_string()),
                        None => Ok(None),
                    }
                })
            },
        );
        move |_, _| {
            let t = use_theme();
            let name = b.selected.get().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let body = preview.view(
                || ui::muted("Loading…"),
                move |preview| match preview {
                    None => ui::muted("Select a file to preview it.").into_any_element(),
                    Some(Preview::Image(path)) => div()
                        .debug_selector(|| "preview-image".into())
                        .flex_1()
                        .min_h_0()
                        .child(image(ImageData::File(path)).fit(ObjectFit::Contain))
                        .into_any_element(),
                    Some(Preview::Text { text, truncated }) => div()
                        .id("preview-text")
                        .debug_selector(|| "preview-text".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_3()
                        .rounded(px(6.))
                        .bg(t.background)
                        .font_family("monospace")
                        .text_xs()
                        .child(selectable_text(text))
                        .when(truncated, |d| d.child(ui::muted("… (only the start of the file is shown)")))
                        .into_any_element(),
                    Some(Preview::Binary) => ui::muted("Binary file: no preview.").into_any_element(),
                    Some(Preview::Folder { items }) => {
                        ui::muted(format!("Folder with {items} items.")).into_any_element()
                    }
                },
            );
            div()
                .w(px(380.))
                .h_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .border_l_1()
                .border_color(t.border)
                .bg(t.surface)
                .when_some(name, |d, name| d.child(ui::heading(name).truncate()))
                .child(body)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet::testing::{click, exists, mount_app, press, settle};
    use std::fs;

    /// A small tree in the temp folder, removed on drop.
    struct Tree(PathBuf);
    impl Tree {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("ripplet-files-ui-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("docs/deep")).unwrap();
            fs::write(root.join("readme.txt"), "Hello from the preview").unwrap();
            fs::write(root.join(".secret"), "").unwrap();
            fs::write(root.join("docs/notes.md"), "# Notes").unwrap();
            Tree(root)
        }
    }
    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mount_browser(
        cx: &mut gpui::TestAppContext,
        root: PathBuf,
    ) -> (&mut gpui::VisualTestContext, Browser) {
        let slot = std::rc::Rc::new(std::cell::Cell::new(None));
        let s = slot.clone();
        let cx = mount_app(cx, move || {
            let browser = Browser::new(root, signal(false));
            s.set(Some(browser));
            app(browser)
        });
        // Listing runs on a background thread.
        cx.executor().allow_parking();
        wait(cx, |cx| exists(cx, "entry-docs") || exists(cx, "list-error"));
        (cx, slot.get().unwrap())
    }

    /// Settles until `ready`, for work done on background threads.
    fn wait(cx: &mut gpui::VisualTestContext, ready: impl Fn(&mut gpui::VisualTestContext) -> bool) {
        for _ in 0..200 {
            if ready(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            settle(cx);
        }
        panic!("timed out");
    }

    #[gpui::test]
    fn lists_opens_folders_and_goes_back(cx: &mut gpui::TestAppContext) {
        let tree = Tree::new("nav");
        let (cx, b) = mount_browser(cx, tree.0.clone());
        assert!(exists(cx, "entry-readme.txt"));
        assert!(!exists(cx, "entry-.secret"), "hidden files are hidden by default");

        // Select with the keyboard, open with Enter.
        press(cx, "down enter");
        wait(cx, |cx| exists(cx, "entry-notes.md"));
        assert_eq!(b.history.with_untracked(|h| h.current.clone()), tree.0.join("docs"));

        click(cx, "back");
        wait(cx, |cx| exists(cx, "entry-readme.txt"));
        click(cx, "forward");
        wait(cx, |cx| exists(cx, "entry-deep"));
        press(cx, "alt-up");
        wait(cx, |cx| exists(cx, "entry-readme.txt"));
    }

    #[gpui::test]
    fn folder_tree_follows_and_opens_folders(cx: &mut gpui::TestAppContext) {
        let tree = Tree::new("tree");
        let (cx, b) = mount_browser(cx, tree.0.clone());
        // The start folder is the root, open, with its one subfolder.
        assert!(exists(cx, "folders-row-1"));
        assert!(!exists(cx, "folders-row-2"));
        click(cx, "folders-row-1");
        wait(cx, |cx| exists(cx, "entry-notes.md"));
        assert_eq!(b.history.with_untracked(|h| h.current.clone()), tree.0.join("docs"));

        // Navigating elsewhere opens the path to it in the tree.
        b.go(Nav::Open(tree.0.join("docs/deep")));
        wait(cx, |cx| exists(cx, "folders-row-2"));
        click(cx, "folders-row-0");
        wait(cx, |cx| exists(cx, "entry-readme.txt"));
    }

    #[gpui::test]
    fn hidden_files_and_filter(cx: &mut gpui::TestAppContext) {
        let tree = Tree::new("hidden");
        let (cx, b) = mount_browser(cx, tree.0.clone());
        click(cx, "show-hidden");
        wait(cx, |cx| exists(cx, "entry-.secret"));

        b.filter.set("READ".into());
        assert!(exists(cx, "entry-readme.txt"));
        assert!(!exists(cx, "entry-docs"));
    }

    #[gpui::test]
    fn previews_text_files(cx: &mut gpui::TestAppContext) {
        let tree = Tree::new("preview");
        let (cx, _) = mount_browser(cx, tree.0.clone());
        click(cx, "entry-readme.txt");
        wait(cx, |cx| exists(cx, "preview-text"));
    }

    #[gpui::test]
    fn missing_folder_shows_an_error(cx: &mut gpui::TestAppContext) {
        let tree = Tree::new("missing");
        let (cx, _) = mount_browser(cx, tree.0.join("nope"));
        assert!(exists(cx, "list-error"));
    }
}
