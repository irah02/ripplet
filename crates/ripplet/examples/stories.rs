//! Ripplet's own components, each in a typical state.
//!
//! `cargo run -p ripplet --example stories`

use ripplet::i18n::tr_count;
use ripplet::keymap;
use ripplet::prelude::*;
use ripplet::story::{self, Story};

fn main() {
    App::new("Ripplet stories").size(1100., 680.).run(|| story::gallery(stories()));
}

/// Also gone through by `tests/stories.rs`.
pub fn stories() -> Vec<Story> {
    vec![
        Story::new("Buttons", || {
            component(|| {
                let count = signal(0);
                move |_, _| {
                    let add = move |_: &_, _: &mut _, _: &mut _| count.update(|n| *n += 1);
                    ui::column()
                        .child(
                            ui::row()
                                .flex_wrap()
                                .child(ui::button("save", "Save", Variant::Primary).on_click(add))
                                .child(ui::button("more", "More", Variant::Ghost).on_click(add))
                                .child(ui::button("delete", "Delete", Variant::Danger).on_click(add))
                                .child(ui::icon_button("star", Icon::Star, "Star", false).on_click(add))
                                .child(ui::icon_button("pen", Icon::Pen, "Draw", true).on_click(add)),
                        )
                        .child(ui::muted(tr_count("Pressed {n} times", count.get())))
                }
            })
        }),
        Story::new("Choices", || {
            component(|| {
                let (wrap, dark) = (signal(true), signal(false));
                let (align, page) = (signal(1), signal("a4"));
                move |_, _| {
                    ui::column()
                        .gap_3()
                        .items_start()
                        .child(checkbox("wrap", wrap, "Wrap long lines"))
                        .child(
                            ui::row().child(switch("dark", dark).aria_label("Dark mode")).child("Dark mode"),
                        )
                        .child(segmented("align", align, [(0, "Left"), (1, "Centre"), (2, "Right")]))
                        .child(
                            select("page", page, vec![("a4", "A4".into()), ("letter", "US Letter".into())])
                                .aria_label("Page size"),
                        )
                }
            })
        }),
        Story::new("Fields", || {
            component(|| {
                let (name, mail) = (signal("Ada".to_string()), signal("ada@".to_string()));
                let notes = signal("Two\nlines".to_string());
                move |_, _| {
                    ui::column()
                        .gap_3()
                        .child(field("Name", text_input(name).placeholder("Your name"), None))
                        .child(field("Email", text_input(mail), Some("Enter a valid email address".into())))
                        .child(field("Notes", text_area(notes), None))
                }
            })
        }),
        Story::new("Numbers and colours", || {
            component(|| {
                let (size, angle) = (signal(24.), signal(45.));
                let color = signal(hsla(0.6, 0.7, 0.5, 1.));
                let curve = signal(vec![(0., 0.), (0.4, 0.6), (1., 1.)]);
                move |_, _| {
                    ui::column()
                        .gap_3()
                        .child(field("Size", slider("size", size, 8.0..=72.0), None))
                        .child(number_field("angle", angle).label("Angle").suffix("°").range(0., 360.))
                        .child(color_picker("color", color))
                        .child(curves("curve", curve))
                }
            })
        }),
        Story::new("Tabs", || {
            component(|| {
                let tab = signal(0);
                move |_, _| {
                    ui::column()
                        .child(tab_bar("tabs", tab, [(0, "Layers"), (1, "History"), (2, "Colour")]))
                        .child(ui::card().child(format!("Tab {}", tab.get() + 1)))
                }
            })
        }),
        Story::new("Shortcuts", || {
            component(|| {
                for (id, label, keys) in [("save", "Save", "mod-s"), ("bold", "Bold", "mod-b")] {
                    command::register(Command::new(id, label).category("Edit").keys(keys).run(|| {}));
                }
                |_, _| div().h(px(320.)).child(keymap::editor())
            })
        }),
    ]
}
