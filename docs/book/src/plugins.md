# Plugins

A plugin is a part of the app that can be switched on and off while it runs.
Its start function is like a component's setup: it registers commands and
shortcuts, makes signals and effects, and adds views to the app's *slots*:
the app marks a place with `slot("name")`, and a plugin puts a view there with
`contribute("name", view)`.
Everything it creates belongs to it, so switching it off removes all of it,
and there is nothing to write for that.

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::clipboard;
fn word_count(text: Signal<String>) -> Plugin {
    Plugin::new("word-count", "Word count", move || {
        let words = derived(move || text.with(|t| t.split_whitespace().count()));
        contribute("status-bar", move || div().child(format!("{} words", words.get())));
        command::register(Command::new("words.copy", "Copy word count")
            .run(move || clipboard::write_text(words.get().to_string())));
    })
}
```

The app creates its `Plugins` in the root component and says where the slots
are:

```rust,no_run
# use ripplet::prelude::*;
# fn word_count(_: Signal<String>) -> Plugin { todo!() }
# fn spell_check(_: Signal<String>) -> Plugin { todo!() }
# fn editor(_: Signal<String>) -> Div { div() }
# component(|| {
# let text = signal(String::new());
let plugins = Plugins::new([word_count(text), spell_check(text)]);
plugins.enable("word-count");

move |_, _| div().child(editor(text)).child(div().flex().children(slot("status-bar")))
# });
```

* `plugins.list()` has what a settings page needs: each plugin's name, whether
  it is on, and what went wrong if it panicked while starting. A plugin that
  panics while starting is switched off again and the app goes on.
* To remember which are on, keep their ids in a `persisted` signal.
* Plugins find the app's state in what you pass them, or in context you
  provide next to `Plugins::new`.
* Use `on_cleanup` in a start function for anything Ripplet doesn't know
  about, such as a connection.

Plugins are compiled into the app: other people's come as crates. Ripplet
doesn't load code at run time or keep plugins away from the app's data.
