//! What was renamed in 3.0 still works under its old name.
#![allow(deprecated)]

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount};
use ripplet::{SharedSpace, create_signal};

#[derive(Store, Clone, PartialEq)]
struct Doc {
    title: String,
}

fn bar() -> Plugin {
    Plugin::new("bar", "Bar", || {
        contribute("bar", || div().id("old-view").debug_selector(|| "old-view".into()))
    })
}

#[gpui::test]
fn the_old_names_still_work(cx: &mut TestAppContext) {
    // Only built: these need a real app.
    let _ = || App::new("Old").run(|| component(|| |_, _| div()));
    let _ = ripplet::recorder::is_on();
    let _ = |text: Vec<u8>| ripplet::recovery::Snapshot::new(text);
    let cx = mount(cx, || {
        component_with(|_, cx| {
            set_app_menus(cx, vec![AppMenu::new("File", vec![])]);
            let (count, set_count) = create_signal(1);
            let total = memo(move |before: Option<&i32>| before.unwrap_or(&0) + count.get());
            assert_eq!(total.get_untracked(), 1);
            set_count.set(2);
            assert_eq!(total.get_untracked(), 3);

            let doc = field_store(Doc { title: "A".into() });
            assert_eq!(doc.title.get_untracked(), "A");

            let width = signal(100.);
            let space: SharedSpace = share_space(|| 500., vec![SharedPane::new(width, 50., 200.)]);
            assert!(space.most(0) >= 100.);

            spawn_local(async {}).detach();
            let done = task(|_| Some(1));
            let latest = restartable(count, |n, _| Some(n));
            let plugins = Plugins::new(vec![bar()]);
            plugins.enable("bar");
            let rows: ForEach<i32, i32> = for_each(
                || vec![1],
                |n| *n,
                |_| component(|| |_, _| div().id("old-row").debug_selector(|| "old-row".into())),
            );
            move |_, _| {
                let _ = (done.status(), latest.status());
                div().children(rows.render()).children(slot("bar"))
            }
        })
    });
    assert!(exists(cx, "old-row") && exists(cx, "old-view"));
}
