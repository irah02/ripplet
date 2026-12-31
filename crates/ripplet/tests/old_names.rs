//! What was renamed in 3.0 still works under its old name.
#![allow(deprecated)]

use gpui::TestAppContext;
use ripplet::SharedSpace;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount};

#[derive(Store, Clone, PartialEq)]
struct Doc {
    title: String,
}

#[gpui::test]
fn the_old_names_still_work(cx: &mut TestAppContext) {
    let cx = mount(cx, || {
        component_with(|_, cx| {
            set_app_menus(cx, vec![AppMenu::new("File", vec![])]);
            let doc = field_store(Doc { title: "A".into() });
            assert_eq!(doc.title.get_untracked(), "A");

            let width = signal(100.);
            let space: SharedSpace = share_space(|| 500., vec![SharedPane::new(width, 50., 200.)]);
            assert!(space.most(0) >= 100.);

            let rows: ForEach<i32, i32> = for_each(
                || vec![1],
                |n| *n,
                |_| component(|| |_, _| div().id("old-row").debug_selector(|| "old-row".into())),
            );
            move |_, _| div().children(rows.render())
        })
    });
    assert!(exists(cx, "old-row"));
}
