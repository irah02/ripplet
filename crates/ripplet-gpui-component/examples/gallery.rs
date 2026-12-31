//! gpui-component widgets in a Ripplet app, bound to signals.
//!
//! `cargo run -p ripplet-gpui-component --example gallery`

use gc::gpui_component::button::{Button, ButtonVariants as _};
use ripplet::prelude::*;
use ripplet_gpui_component as gc;

fn main() {
    gc::install(App::new("gpui-component in Ripplet").theme(Theme::studio()).size(560., 460.)).run(|| {
        component(|| {
            let name = signal("Ada".to_string());
            let volume = signal(0.4f32);
            let size = signal(2u32);
            let dark = signal(true);
            let agree = signal(false);
            let clicks = signal(0u32);
            let mut shown = true;
            move |_, cx| {
                let t = if dark.get() { Theme::studio() } else { Theme::light() };
                // gpui-component's controls take their colours from its own theme.
                if std::mem::replace(&mut shown, dark.get()) != dark.get() {
                    let theme = t;
                    cx.defer(move |cx| gc::sync_theme(&theme, cx));
                }
                let row = |label: &'static str, control: AnyElement| {
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(div().w(px(90.)).text_color(t.muted).child(label))
                        .child(div().flex_1().child(control))
                };
                div()
                    .size_full()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .bg(t.background)
                    .text_color(t.text)
                    .child(div().text_xl().child("gpui-component, driven by signals"))
                    .child(row(
                        "Name",
                        gc::input(name).placeholder("Your name").cleanable().into_any_element(),
                    ))
                    .child(row("Volume", gc::slider(volume, 0.0..=1.0).step(0.01).into_any_element()))
                    .child(row(
                        "Size",
                        gc::select(
                            size,
                            vec![(1, "Small".into()), (2, "Medium".into()), (3, "Large".into())],
                        )
                        .into_any_element(),
                    ))
                    .child(row("Dark mode", gc::switch("dark", dark).into_any_element()))
                    .child(row("Terms", gc::checkbox("agree", agree).label("I agree").into_any_element()))
                    .child(row(
                        "Button",
                        Button::new("go")
                            .primary()
                            .label(format!("Clicked {} times", clicks.get()))
                            .on_click(move |_, _, _| clicks.update(|c| *c += 1))
                            .into_any_element(),
                    ))
                    .child(div().mt_2().p_3().rounded_md().bg(t.surface).text_color(t.muted).child(format!(
                        "name = {:?}, volume = {:.2}, size = {}, dark = {}, agree = {}",
                        name.get(),
                        volume.get(),
                        size.get(),
                        dark.get(),
                        agree.get()
                    )))
            }
        })
    });
}
