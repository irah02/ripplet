//! What a screen reader is told.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::command;
use ripplet::prelude::*;
use ripplet::testing::{Spoken, mount_app, press, screen_reader, settle, type_text};

fn said(all: &[Spoken]) -> String {
    all.iter().find(|s| s.role == "Status").expect("an announcer").name.clone()
}

#[gpui::test]
fn the_palette_says_its_commands(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || {
        component(|| {
            command::register(Command::new("file.open", "Open").category("File").run(|| {}));
            command::register(
                Command::new("file.save", "Save").category("File").enabled_when(|| false).run(|| {}),
            );
            move |_, _| div().size_full().child(command_palette())
        })
    });
    command::run("palette.open", Args::new()).unwrap();
    settle(cx);
    let all = screen_reader(cx);
    assert!(all.iter().any(|s| s.role == "Dialog" && s.name == "Commands"));
    let options: Vec<_> = all.iter().filter(|s| s.role == "ListBoxOption").collect();
    assert_eq!(options.len(), 2);
    assert!(options[0].selected && !options[1].selected);
    assert!(all.iter().all(|s| !s.clickable || !s.name.is_empty()), "{all:#?}");
    press(cx, "down");
    let all = screen_reader(cx);
    let chosen = all.iter().find(|s| s.role == "ListBoxOption" && s.selected).unwrap();
    assert_eq!(said(&all), format!("{}, 2 of 2", chosen.name));
    type_text(cx, "sav");
    assert_eq!(said(&screen_reader(cx)), "File: Save, unavailable, 1 of 1");
    type_text(cx, "zzz");
    assert_eq!(said(&screen_reader(cx)), "No matching commands");
}

#[gpui::test]
fn a_message_can_be_said_twice(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || component(|| |_, _| div()));
    // `screen_reader` leaves out the mark that tells them apart.
    let raw = |cx: &mut gpui::VisualTestContext| {
        screen_reader(cx);
        cx.update(|window, _| window.debug_a11y_tree_json()).unwrap()
    };
    ripplet::announce("Saved");
    let first = raw(cx);
    ripplet::announce("Saved");
    let second = raw(cx);
    assert!(first.contains("Saved") && second.contains("Saved"));
    assert_ne!(first.contains("Saved\u{a0}"), second.contains("Saved\u{a0}"), "different, so said again");
}

/// Everything Ripplet shows by itself has a name for what can be used.
#[gpui::test]
fn every_control_has_a_name(cx: &mut TestAppContext) {
    let size = signal(12f32);
    let cx = mount_app(cx, move || {
        component(move || {
            let (name, on, open, tab) = (signal(String::new()), signal(false), signal(true), signal(0));
            let (pick, font) = (signal(1), signal(1));
            let choices = || vec![(1, "A".into()), (2, "B".into())];
            move |_, _| {
                div()
                    .size_full()
                    .child(text_input(name).placeholder("Name"))
                    .child(field("Author", text_input(name).key("author"), None))
                    .child(field("Font", select("font", font, choices()), None))
                    .child(checkbox("agree", on, "Agree"))
                    .child(switch("digest", on).aria_label("Weekly digest"))
                    .child(slider("size", size, 1.0..=20.).step(1.).aria_label("Size"))
                    .child(number_field("w", size).label("W").aria_label("Width"))
                    .child(select("pick", pick, choices()).aria_label("Pick"))
                    .child(segmented("tab", tab, [(0, "One"), (1, "Two")]))
                    .child(ui::button("go", "Go", ui::Variant::Primary).on_click(|_, _, _| {}))
                    .child(modal(open, "Rename", move || {
                        div().child(text_input(name).placeholder("New name"))
                    }))
            }
        })
    });
    toast::info("Saved");
    settle(cx);
    let all = screen_reader(cx);
    let silent = ["Window", "Status", "RadioGroup", "Group"];
    let unnamed: Vec<_> =
        all.iter().filter(|s| s.name.is_empty() && !silent.contains(&s.role.as_str())).collect();
    assert!(unnamed.is_empty(), "{unnamed:#?}");
    let is = |role: &str, name: &str| all.iter().any(|s| s.role == role && s.name == name);
    assert!(is("TextInput", "Author"), "from the field around it");
    assert!(is("ComboBox", "Font") && is("ComboBox", "Pick"));
    assert!(is("TextInput", "Width"), "not just W");
    assert!(is("Dialog", "Rename") && is("Alert", "Saved"));
}

/// The larger ones, for editors.
#[gpui::test]
fn editors_have_names_for_what_can_be_clicked(cx: &mut TestAppContext) {
    let cx = mount_app(cx, move || {
        component(move || {
            let (doc, picked, stop) = (signal(1), signal(None), signal(None));
            let open = signal(std::collections::HashSet::from([1]));
            let rows = signal(vec![("Ada".to_string(), 3), ("Grace".to_string(), 5)]);
            let grid = DataGrid::new(
                rows,
                [
                    Column::new("Name", |r: &(String, i32)| r.0.clone()).sortable().editable(|_, _| {}),
                    Column::new("Age", |r: &(String, i32)| r.1.to_string()),
                ],
            );
            let docked = Dock::new(signal(DockLayout::columns(
                0.5,
                DockLayout::tabs(["layers", "history"]),
                DockLayout::tabs(["colour"]),
            )));
            let color = signal(hsla(0.3, 1., 0.5, 1.));
            let stops = signal(vec![GradientStop::new(0., color.get()), GradientStop::new(1., color.get())]);
            let points = signal(vec![(0., 0.), (1., 1.)]);
            let (time, clips) = (Timeline::new(), signal(vec![Clip::new(1, 0, 0., 2., "Intro")]));
            move |_, _| {
                let half = || div().w(px(600.)).h(px(140.)).flex_none();
                div()
                    .size_full()
                    .child(tab_bar("docs", doc, [(1, "One"), (2, "Two")]).document().on_close(|_| {}))
                    .child(half().child(tree_view(
                        "tree",
                        || vec![TreeItem::new(1, "Folder").children([TreeItem::new(2, "File")])],
                        picked,
                        open,
                    )))
                    .child(half().child(grid.view("grid")))
                    .child(half().child(dock("dock", docked, |_| div()).closable()))
                    .child(half().child(color_picker("color", color)))
                    .child(half().child(gradient_editor("gradient", stops, stop)))
                    .child(half().child(curves("curve", points)))
                    .child(half().child(timeline("time", time, clips, ["Video"])))
            }
        })
    });
    cx.simulate_resize(gpui::size(px(800.), px(1200.)));
    settle(cx);
    let all = screen_reader(cx);
    for role in ["Tab", "TreeItem", "Button"] {
        assert!(all.iter().any(|s| s.role == role), "{role}: {all:#?}");
    }
    let unnamed: Vec<_> = all.iter().filter(|s| s.clickable && s.name.is_empty()).collect();
    assert!(unnamed.is_empty(), "{unnamed:#?}");
}

/// A field that takes the focus as it appears, while something drawn before it has it: a screen
/// reader is told of one of them. In a debug build GPUI panics about two.
#[gpui::test]
fn a_new_field_takes_the_focus_between_two_frames(cx: &mut TestAppContext) {
    let slot = Rc::new(Cell::new(None));
    let give = slot.clone();
    let cx = mount_app(cx, move || {
        component(move || {
            let (first, second) = (signal(String::new()), signal(String::new()));
            let more = signal(false);
            give.set(Some((second, more)));
            move |_, _| {
                div().child(text_input(first).autofocus()).child(
                    // Made only when it is its turn to be drawn, after the first.
                    component(move || {
                        move |_, _| div().when(more.get(), |d| d.child(text_input(second).autofocus()))
                    })
                    .cached(StyleRefinement::default().w_full().h(px(60.))),
                )
            }
        })
    });
    screen_reader(cx);
    let (second, more) = slot.get().unwrap();
    more.set(true);
    settle(cx);
    screen_reader(cx);
    type_text(cx, "here");
    assert_eq!(second.get_untracked(), "here");
}
