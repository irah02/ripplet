//! Controls used by keyboard, and changed while they are in use.

use gpui::{Modifiers, MouseButton, TestAppContext, point};
use ripplet::prelude::*;
use ripplet::testing::{click, drag, mount, mount_app, press, screen_reader, settle, type_text};
use ripplet::widgets::to_hex;

fn sized(child: impl IntoElement) -> Div {
    div().w(px(600.)).h(px(400.)).child(child)
}

#[gpui::test]
fn arrows_change_a_number_and_its_limits_can_change(cx: &mut TestAppContext) {
    let (size, most) = (signal(10f32), signal(100f32));
    let history = UndoHistory::new();
    let cx = mount_app(cx, move || {
        component(move || {
            history.track(size);
            move |_, _| {
                sized(number_field("size", size).label("Size").range(0., most.get()).history(history, "Size"))
            }
        })
    });
    press(cx, "tab up up down shift-up");
    assert_eq!(size.get_untracked(), 21.);
    assert_eq!(history.steps().len(), 1, "a run of arrows is one step");
    most.set(15.);
    settle(cx);
    press(cx, "up");
    assert_eq!(size.get_untracked(), 15., "the new limit counts");
}

#[gpui::test]
fn a_hex_colour_is_taken_whole(cx: &mut TestAppContext) {
    let color = signal(hsla(0., 1., 0.5, 1.));
    let history = UndoHistory::new();
    let cx = mount_app(cx, move || {
        component(move || {
            history.track(color);
            move |_, _| sized(color_picker("brush", color).history(history, "Colour"))
        })
    });
    let select_all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    press(cx, "tab");
    press(cx, select_all);
    type_text(cx, "#123");
    assert_eq!(to_hex(color.get_untracked()), "#ff0000", "it may go on");
    type_text(cx, "456");
    assert_eq!(to_hex(color.get_untracked()), "#123456");
    press(cx, "enter");
    assert_eq!(history.steps().len(), 1);
    press(cx, select_all);
    type_text(cx, "0f0");
    press(cx, "enter");
    assert_eq!(to_hex(color.get_untracked()), "#00ff00", "three digits, once it is entered");
    assert!(screen_reader(cx).iter().any(|s| s.role == "TextInput" && s.name == "Hex colour"));
}

#[gpui::test]
fn curves_and_gradients_work_by_keyboard(cx: &mut TestAppContext) {
    let points = signal(Vec::<(f32, f32)>::new());
    let stops = signal(vec![
        GradientStop::new(0., hsla(0., 0., 0., 1.)),
        GradientStop::new(1., hsla(0., 0., 1., 1.)),
    ]);
    let selected = signal(None::<usize>);
    let cx = mount_app(cx, move || {
        component(move || {
            move |_, _| {
                sized(div().child(curves("tone", points)).child(gradient_editor("grad", stops, selected)))
            }
        })
    });
    press(cx, "tab enter shift-up alt-right");
    let now = points.get_untracked();
    assert_eq!(now.len(), 3, "{now:?}");
    assert!((now[1].0 - 0.51).abs() < 1e-4 && (now[1].1 - 0.6).abs() < 1e-4, "{now:?}");
    press(cx, "delete");
    assert_eq!(points.get_untracked(), [(0., 0.), (1., 1.)]);
    press(cx, "tab right enter alt-shift-left");
    let now = stops.get_untracked();
    assert!(now.len() == 3 && (now[2].position - 0.4).abs() < 1e-4, "{now:?}");
    press(cx, "delete");
    assert_eq!(stops.get_untracked().len(), 2);
}

#[gpui::test]
fn pressing_an_empty_curve_keeps_it_a_curve(cx: &mut TestAppContext) {
    let points = signal(Vec::<(f32, f32)>::new());
    let cx = mount(cx, move || component(move || move |_, _| sized(curves("tone", points))));
    drag(cx, "tone-curves", (0.5, 0.5), (0.5, 0.3), 2);
    let now = points.get_untracked();
    assert_eq!((now.len(), now[0], now[2]), (3, (0., 0.), (1., 1.)), "{now:?}");
    // Pressed on the right edge, the end stays the end.
    drag(cx, "tone-curves", (0.998, 0.5), (0.998, 0.4), 2);
    let now = points.get_untracked();
    assert_eq!((now.len(), now[3]), (4, (1., 1.)), "{now:?}");
    assert!(now[2].0 < 1., "{now:?}");
}

#[gpui::test]
fn an_edit_follows_its_row(cx: &mut TestAppContext) {
    let rows = signal(vec![("Ada".to_string(), 1), ("Bo".to_string(), 2)]);
    let cx = mount_app(cx, move || {
        component(move || {
            let grid = DataGrid::new(
                rows,
                [
                    Column::new("Name", |p: &(String, u32)| p.0.clone())
                        .sortable()
                        .editable(move |row, text| rows.update(|all| all[row].0 = text)),
                    Column::new("Score", |p: &(String, u32)| p.1.to_string()),
                ],
            );
            move |_, _| sized(grid.view("people"))
        })
    });
    press(cx, "tab down down enter");
    type_text(cx, "b");
    rows.update(|all| all.insert(0, ("New".into(), 3)));
    settle(cx);
    press(cx, "enter");
    let names = || rows.get_untracked().iter().map(|r| r.0.clone()).collect::<Vec<_>>();
    assert!(names()[..2] == ["New", "Ada"] && names()[2].contains('b'), "{:?}", names());
    // The row goes: nothing else is changed.
    press(cx, "enter");
    type_text(cx, "x");
    rows.update(|all| all.truncate(1));
    settle(cx);
    press(cx, "enter");
    assert_eq!(names(), ["New"]);
}

#[gpui::test]
fn arrows_go_on_through_a_docks_tabs(cx: &mut TestAppContext) {
    let layout = signal(DockLayout::tabs(["a", "b", "c"]));
    let cx = mount_app(cx, move || {
        component(move || {
            let state = Dock::new(layout);
            move |_, _| sized(dock("dock", state, |name| div().child(name.to_string())).closable())
        })
    });
    let front = |cx: &mut gpui::VisualTestContext| {
        screen_reader(cx).into_iter().find(|s| s.role == "Tab" && s.selected).map(|s| s.name)
    };
    press(cx, "tab right right");
    assert_eq!(front(cx).as_deref(), Some("C"));
    press(cx, "delete");
    assert_eq!(front(cx).as_deref(), Some("B"), "and Delete closes one");
    press(cx, "left");
    assert_eq!(front(cx).as_deref(), Some("A"));
}

#[gpui::test]
fn text_replaced_while_it_is_selected(cx: &mut TestAppContext) {
    let text = signal("plain letters all along".to_string());
    let undone = signal(0);
    let cx = mount_app(cx, move || {
        component(move || {
            shortcut("mod-z", move |_, _| undone.update(|n| *n += 1));
            move |_, _| div().w(px(300.)).debug_selector(|| "text".into()).child(selectable_text(text.get()))
        })
    });
    let area = cx.debug_bounds("text").unwrap();
    let at = |x: f32| point(area.left() + px(x), area.top() + px(8.));
    cx.simulate_mouse_down(at(37.), MouseButton::Left, Modifiers::default());
    text.set("éééééééééééééééééééé".into());
    settle(cx);
    for x in [60., 90., 44.] {
        cx.simulate_mouse_move(at(x), Some(MouseButton::Left), Modifiers::default());
    }
    cx.simulate_mouse_up(at(44.), MouseButton::Left, Modifiers::default());
    settle(cx);
    let (copy, undo) = if cfg!(target_os = "macos") { ("cmd-c", "cmd-z") } else { ("ctrl-c", "ctrl-z") };
    press(cx, copy);
    // Text that can't be changed leaves undo to the app.
    press(cx, undo);
    assert_eq!(undone.get_untracked(), 1);
}

#[gpui::test]
fn a_dropdown_closes_when_tab_leaves_it(cx: &mut TestAppContext) {
    let pick = signal(1);
    let cx = mount_app(cx, move || {
        component(move || {
            move |_, _| {
                let error = Some("Pick another".into());
                sized(field("Size", select("pick", pick, vec![(1, "A".into()), (2, "B".into())]), error))
            }
        })
    });
    click(cx, "pick");
    let open = |cx: &mut gpui::VisualTestContext| screen_reader(cx).iter().any(|s| s.role == "ListBox");
    assert!(open(cx));
    press(cx, "tab");
    assert!(!open(cx));
    assert!(screen_reader(cx).iter().any(|s| s.role == "Alert" && s.name == "Pick another"));
}

#[gpui::test]
fn a_form_cleared_and_reset_at_once_shows_no_errors(cx: &mut TestAppContext) {
    let name = signal("x".to_string());
    let shown = signal(None::<SharedString>);
    let made = signal(None::<Form>);
    let cx = mount(cx, move || {
        component(move || {
            let f = form();
            let field = f.field(name, [ripplet::form::rules::required("Needed")]);
            made.update(|m| *m = Some(f));
            effect(move || shown.set(field.error()));
            move |_, _| div()
        })
    });
    batch(|| {
        name.set(String::new());
        made.with_untracked(|f| f.as_ref().unwrap().reset());
    });
    settle(cx);
    assert_eq!(shown.get_untracked(), None);
}

#[gpui::test]
fn a_long_toast_stays_in_the_window(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || component(|| |_, _| sized(div())));
    let long = "Couldn't read /home/someone/a/rather/long/folder/name/and/then/the/file.pdf: No such file or directory";
    let text = |id| -> &'static str { format!("toast-text-{id}").leak() };
    let (short, long) = (text(toast::info("Saved")), text(toast::error(long)));
    settle(cx);
    let (line, wrapped) = (cx.debug_bounds(short).unwrap(), cx.debug_bounds(long).unwrap());
    let right = cx.update(|window, _| window.viewport_size().width);
    assert!(wrapped.right() < right && wrapped.size.width < px(380.), "{wrapped:?} in {right:?}");
    assert!(wrapped.size.height >= line.size.height * 2., "{wrapped:?} beside {line:?}");
}
