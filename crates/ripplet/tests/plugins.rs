//! Plugins.

use std::cell::Cell;
use std::rc::Rc;

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::testing::{exists, mount, settle};

#[gpui::test]
fn plugins_switch_on_and_off_whole(cx: &mut TestAppContext) {
    let count = signal(1);
    let cleaned = signal(0);
    let slot_plugins = Rc::new(Cell::new(None));
    let out = slot_plugins.clone();
    let cx = mount(cx, move || {
        component(move || {
            let plugins = Plugins::new([
                Plugin::new("counter", "Counter", move || {
                    command::register(
                        Command::new("counter.up", "Up").run(move || count.update(|c| *c += 1)),
                    );
                    on_cleanup(move || cleaned.update(|c| *c += 1));
                    let double = derived(move || count.get() * 2);
                    add_plugin_view("bar", move || {
                        let selector = format!("double-{}", double.get());
                        div().debug_selector(move || selector.clone()).child("x")
                    });
                }),
                Plugin::new("broken", "Broken", || {
                    add_plugin_view("bar", || div().debug_selector(|| "broken".into()));
                    panic!("no luck");
                }),
            ]);
            out.set(Some(plugins));
            move |_, _| div().children(plugin_views("bar"))
        })
    });
    let plugins = slot_plugins.get().unwrap();
    assert!(!command::is_registered("counter.up"));
    assert!(plugins.enable("counter") && plugins.enable("counter"));
    settle(cx);
    assert!(exists(cx, "double-2"));
    command::run("counter.up", Args::new()).unwrap();
    settle(cx);
    assert!(exists(cx, "double-4"), "the view follows the plugin's state");

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let started = plugins.enable("broken");
    std::panic::set_hook(hook);
    assert!(!started && !plugins.enable("missing"));
    settle(cx);
    assert!(!exists(cx, "broken"), "what it had set up is undone");
    let info = untrack(|| plugins.list());
    assert_eq!((info[0].enabled, info[1].enabled), (true, false));
    assert_eq!(info[1].error.as_deref(), Some("no luck"));

    plugins.disable("counter");
    settle(cx);
    assert!(!exists(cx, "double-4") && !command::is_registered("counter.up"));
    assert_eq!(cleaned.get_untracked(), 1);
    assert!(plugins.enable("counter"), "and on again");
    settle(cx);
    assert!(exists(cx, "double-4"));
}
