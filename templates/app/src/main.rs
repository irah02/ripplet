// No console window behind the app in Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ripplet::prelude::*;

fn main() {
    RippletApp::new("{{app_title}}")
        .app_id("dev.example.{{crate_name}}")
        .size(720., 480.)
        .run(app);
}

/// The app: its state, its menus, and the window's layout.
fn app() -> Component {
    component_with(|_, cx| {
        // Saved to disk, so the count survives restarts.
        let count = persisted("count", 0i64);
        app_menus_once(
            cx,
            vec![
                AppMenu::new(
                    "File",
                    vec![MenuItem::with_app("Quit", |_, cx| cx.quit()).keys("mod-q")],
                ),
                AppMenu::new(
                    "Edit",
                    vec![MenuItem::new("Reset counter", move || count.set(0))],
                ),
            ],
        );
        shortcut("mod-q", |_, cx| cx.quit());
        move |_, _| {
            let t = use_theme();
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.background)
                .text_color(t.text)
                .child(menu_bar())
                .child(counter(count))
        }
    })
}

/// A view takes the state it shows: easy to reuse, easy to test.
fn counter(count: Signal<i64>) -> Component {
    component(move || {
        move |_, _| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(div().text_3xl().child(count.get().to_string()))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            ui::button("dec", "−", Variant::Ghost)
                                .on_click(move |_, _, _| count.update(|c| *c -= 1)),
                        )
                        .child(
                            ui::button("inc", "+", Variant::Primary)
                                .on_click(move |_, _, _| count.update(|c| *c += 1)),
                        ),
                )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet::testing::{click, mount};

    #[gpui::test]
    fn the_buttons_change_the_count(cx: &mut gpui::TestAppContext) {
        let count = signal(0);
        let cx = mount(cx, move || counter(count));
        click(cx, "inc");
        click(cx, "inc");
        click(cx, "dec");
        assert_eq!(count.get_untracked(), 1);
    }
}
