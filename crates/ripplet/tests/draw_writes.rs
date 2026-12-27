//! Signals written while a frame is drawn: measured sizes, mostly.

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{mount, settle};

/// What a canvas measures shows in the text beside it, also after the window
/// is resized.
#[gpui::test]
fn a_size_measured_while_drawing_reaches_the_screen(cx: &mut TestAppContext) {
    let shown = std::rc::Rc::new(std::cell::Cell::new(0f32));
    let seen = shown.clone();
    let cx = mount(cx, move || {
        component(move || {
            let width = signal(0f32);
            move |_, _| {
                seen.set(width.get());
                div().size_full().child(
                    gpui::canvas(move |bounds, _, _| width.set(bounds.size.width.into()), |_, _, _, _| {})
                        .size_full(),
                )
            }
        })
    });
    for size in [800., 500., 900.] {
        cx.simulate_resize(gpui::size(px(size), px(400.)));
        settle(cx);
        assert_eq!(shown.get(), size);
    }
}
