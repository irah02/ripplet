//! Tree views and `#[derive(Inspect)]` property inspectors.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::inspector::Inspect as _;
use ripplet::prelude::*;
use ripplet::testing::{click, exists, mount, press, settle};

fn items() -> Vec<TreeItem<&'static str>> {
    vec![
        TreeItem::new("src", "src").icon(Icon::Folder).children([
            TreeItem::new("main", "main.rs").icon(Icon::File),
            TreeItem::new("lib", "lib.rs").icon(Icon::File),
        ]),
        TreeItem::new("readme", "README.md").icon(Icon::File),
    ]
}

#[gpui::test]
fn tree_expands_selects_and_navigates_by_keys(cx: &mut TestAppContext) {
    let selected = Rc::new(RefCell::new(None));
    let expanded = Rc::new(RefCell::new(None));
    let activated = Rc::new(RefCell::new(Vec::new()));
    let (s, e, a) = (selected.clone(), expanded.clone(), activated.clone());
    let cx = mount(cx, move || {
        component(move || {
            let sel = signal(None::<&'static str>);
            let exp = signal(HashSet::new());
            *s.borrow_mut() = Some(sel);
            *e.borrow_mut() = Some(exp);
            let a = a.clone();
            move |_, _| {
                let a = a.clone();
                div()
                    .size(px(300.))
                    .child(tree_view("files", items, sel, exp).on_activate(move |k| a.borrow_mut().push(k)))
            }
        })
    });
    let sel = selected.borrow().unwrap();
    let exp = expanded.borrow().unwrap();

    // Collapsed: two rows.
    assert!(exists(cx, "files-row-1"));
    assert!(!exists(cx, "files-row-2"));

    click(cx, "files-toggle-0");
    assert!(exp.with_untracked(|e| e.contains("src")));
    assert!(exists(cx, "files-row-3"));

    click(cx, "files-row-2");
    assert_eq!(sel.get_untracked(), Some("lib"));

    // Keys: down to README, up twice to main, left to the parent, left closes.
    click(cx, "files");
    press(cx, "down");
    assert_eq!(sel.get_untracked(), Some("readme"));
    press(cx, "up");
    press(cx, "up");
    assert_eq!(sel.get_untracked(), Some("main"));
    press(cx, "left");
    assert_eq!(sel.get_untracked(), Some("src"));
    press(cx, "left");
    assert!(!exp.with_untracked(|e| e.contains("src")));
    settle(cx);
    assert!(!exists(cx, "files-row-2"));
    press(cx, "right");
    assert!(exp.with_untracked(|e| e.contains("src")));
    press(cx, "right");
    assert_eq!(sel.get_untracked(), Some("main"));
    press(cx, "enter");
    assert_eq!(*activated.borrow(), vec!["main"]);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Round,
    Square,
}

impl Choices for Shape {
    fn choices() -> Vec<(Self, SharedString)> {
        vec![(Shape::Round, "Round".into()), (Shape::Square, "Square".into())]
    }
}

#[derive(FieldStore, Inspect, Clone, Debug, PartialEq)]
pub struct Tip {
    pub shape: Shape,
    pub soft: bool,
}

#[derive(FieldStore, Inspect, Clone, Debug, PartialEq)]
pub struct Brush {
    pub name: String,
    #[inspect(min = 1, max = 500, step = 1, suffix = "px")]
    pub brush_size: f32,
    #[inspect(label = "Spacing %", section = "Dynamics")]
    pub spacing: u32,
    pub color: Hsla,
    #[store(nested)]
    pub tip: Tip,
    #[inspect(skip)]
    pub cache: Vec<u8>,
}

fn brush() -> Brush {
    Brush {
        name: "Round".into(),
        brush_size: 24.,
        spacing: 12,
        color: hsla(0., 0., 1., 1.),
        tip: Tip { shape: Shape::Round, soft: true },
        cache: Vec::new(),
    }
}

#[gpui::test]
fn derived_inspector_lists_fields_with_labels_and_sections(cx: &mut TestAppContext) {
    let store = Rc::new(RefCell::new(None));
    let s = store.clone();
    let cx = mount(cx, move || {
        component(move || {
            let b = field_store(brush());
            *s.borrow_mut() = Some(b);
            move |_, _| div().w(px(400.)).child(inspector("brush", b))
        })
    });
    let b: BrushStore = store.borrow().unwrap();
    let props = cx.update(|_, _| b.properties("x"));
    let labels: Vec<_> = props.iter().map(|p| p.label.to_string()).collect();
    assert_eq!(labels, ["Name", "Brush size", "Spacing %", "Color", "Shape", "Soft"]);
    let sections: Vec<_> = props.iter().map(|p| p.section.as_ref().map(|s| s.to_string())).collect();
    assert_eq!(sections, [None, None, Some("Dynamics".into()), None, Some("Tip".into()), Some("Tip".into())]);

    // Editors are live: the switch flips the nested field, the integer
    // proxy writes back to the u32.
    assert!(exists(cx, "brush-tip-soft"));
    click(cx, "brush-tip-soft");
    assert!(!b.tip.soft.get_untracked());
    assert!(exists(cx, "brush-color-swatch"));
    b.spacing.set(30);
    settle(cx);
    assert_eq!(b.spacing.get_untracked(), 30);
}

#[gpui::test]
fn tree_scrolls_the_selection_into_view(cx: &mut TestAppContext) {
    let slot = Rc::new(RefCell::new(None));
    let s = slot.clone();
    let cx = mount(cx, move || {
        component(move || {
            let sel = signal(None::<usize>);
            *s.borrow_mut() = Some(sel);
            let items = || (0..50).map(|i| TreeItem::new(i, format!("Item {i}"))).collect();
            move |_, _| {
                div().w(px(200.)).h(px(120.)).child(tree_view("long", items, sel, signal(HashSet::new())))
            }
        })
    });
    let sel = slot.borrow().unwrap();
    assert!(exists(cx, "long-row-0"));
    assert!(!exists(cx, "long-row-40"), "only visible rows are built");
    sel.set(Some(40));
    settle(cx);
    settle(cx);
    assert!(exists(cx, "long-row-40"));
    assert!(!exists(cx, "long-row-0"));
}

#[gpui::test]
fn tree_starts_scrolled_to_an_initial_selection(cx: &mut TestAppContext) {
    let cx = mount(cx, move || {
        component(move || {
            let sel = signal(Some(40usize));
            let items = || (0..50).map(|i| TreeItem::new(i, format!("Item {i}"))).collect();
            move |_, _| {
                div().w(px(200.)).h(px(120.)).child(tree_view("long", items, sel, signal(HashSet::new())))
            }
        })
    });
    settle(cx);
    assert!(exists(cx, "long-row-40"));
}

/// A folder collapsed by its arrow hides the file that is selected.
#[gpui::test]
fn keys_go_on_from_the_folder_that_hides_the_selection(cx: &mut TestAppContext) {
    let chosen = Rc::new(std::cell::Cell::new(None));
    let give = chosen.clone();
    let cx = mount(cx, move || {
        component(move || {
            let (selected, expanded) = (signal(Some(31u32)), signal(HashSet::from([3u32])));
            give.set(Some(selected));
            let items = move || {
                let folder =
                    |k: u32| TreeItem::new(k, format!("{k}")).children([TreeItem::new(k * 10 + 1, "file")]);
                (1..6).map(folder).collect::<Vec<_>>()
            };
            move |_, _| div().size(px(300.)).child(tree_view("t", items, selected, expanded))
        })
    });
    let selected = chosen.get().unwrap();
    click(cx, "t-row-3");
    assert_eq!(selected.get_untracked(), Some(31));
    click(cx, "t-toggle-2");
    press(cx, "down");
    assert_eq!(selected.get_untracked(), Some(4), "the one below the collapsed folder");
}
