# Commands and undo

Pro apps have hundreds of actions, and each one shows up in several
places: a menu, a shortcut, the command palette, the undo history, and
(for agents and scripts) an automation API. Ripplet lets you define each
action **once**, as a `Command`, and derives all of those from it.

## Defining commands

```rust,no_run
# #[derive(Clone, Default, PartialEq)]
# struct Layer { opacity: f32 }
# #[derive(Clone, Default, PartialEq)]
# struct Doc { layers: Vec<Layer> }
# impl Doc { fn add_layer(&mut self) {} }
# let doc = signal(Doc::default());
use ripplet::prelude::*;
use ripplet::command::Value;

component(move || {
    command::register(
        Command::new("layer.add", "Add layer")   // stable id, visible label
            .category("Layer")
            .keys("mod-shift-n")
            .description("Adds an empty layer above the selected one.")
            .run(move || doc.update(|d| d.add_layer())),
    );
    command::register(
        Command::new("layer.opacity", "Set layer opacity")
            .param(Param::integer("index", "Which layer"))
            .param(Param::number("opacity", "0.0 to 1.0"))
            .enabled_when(move || doc.with(|d| !d.layers.is_empty()))
            .run_with(move |args| {
                let (i, o): (usize, f32) = (args.get("index")?, args.get("opacity")?);
                doc.update(|d| d.layers[i].opacity = o);
                Ok(Value::Null)
            }),
    );
    move |_, _| div()
})
# ;
```

* A command lives as long as the component that registered it, like a
  `shortcut`. Registering an id that already exists overrides it until the
  newer one goes away, so a focused editor can take over `edit.copy`.
* `enabled_when` is reactive. Disabled commands are greyed out in menus,
  their shortcuts pass through, and running them returns an error.
* `yield_to_text_input()` makes the shortcut step aside while a text field
  has focus, for keys the field uses itself (`mod-z`, `mod-a`…).

## Using them

* **Menus:** `command::menu_item("layer.add")` is a `MenuItem` with the label,
  the shortcut as its hint, and the enabled state.
* **Code:** `command::run("layer.opacity", Args::new().with("index", 0).with("opacity", 0.5))`
  checks that the command exists, is enabled and got the right argument types.
* **Listing:** `command::commands()` returns every registered command with its
  parameters, reactively. `CommandInfo::input_schema()` describes the
  parameters as JSON Schema.

## Undo and redo

`UndoHistory` snapshots the signals you track around each change:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Default, PartialEq)]
# struct Layer { opacity: f32 }
# #[derive(Clone, Default, PartialEq)]
# struct Doc { layers: Vec<Layer> }
# impl Doc { fn add_layer(&mut self) {} }
let history = UndoHistory::new();
let doc = history.track(signal(Doc::default()));
history.commands(); // edit.undo (mod-z) and edit.redo (mod-shift-z)

history.transact("Add layer", || doc.update(|d| d.add_layer()));
```

* Nested transactions fold into the outermost one. A transaction that
  changes nothing records nothing.
* `Command::undoable(history)` records every run of a command as one step,
  labelled with the command's label.
* `transact_merging(key, label, f)` merges consecutive changes with the same
  key into one step, for slider drags and arrow-key nudges;
  `seal()` ends the run. Reading the history doesn't end a run, so a history
  panel can stay live during a drag.
* `push(label, undo, redo)` (or `push_step`) records your own inverse
  operations for state that isn't in tracked signals. It takes no snapshots.
* `history.buttons("edit")` is an Undo and a Redo button for a toolbar. Both
  stay in place, faded while there is nothing to do, and a click leaves the
  keyboard focus where it was.
* `can_undo`, `undo_label`, `steps` and friends are reactive, for buttons of
  your own and a history panel.

Tracked values are cloned once when a step starts, not on every change.
During a merged run the history keeps only the first before snapshot and
takes the after snapshot lazily when the step is sealed or inspected
(`seal()`, a different key or label, undo/redo, or reading the history).
Between changes of a drag it therefore holds no extra clone of the current
value, so `Rc::make_mut` edits in place after the first change instead of
deep-copying the whole document on every pointer move. Keep large documents
in `Rc`/`Arc`-shared structures (`im` or `rpds` collections work well) so
the one before snapshot is cheap.

## The command palette

Add `command_palette()` to your root component. Ctrl+Shift+P (⇧⌘P on
macOS), or running the `palette.open` command, opens a searchable list of
every command that needs no arguments:

```rust,no_run
# use ripplet::prelude::*;
# fn app_body() -> Div { div() }
div().size_full().child(app_body()).child(command_palette())
# ;
```

Matching is fuzzy (`svas` finds "Save as"), prefers runs of typed letters
and word starts, and puts recently run commands first. ↑/↓ move, Enter
runs, Escape or a click outside closes, and focus goes back where it was.
Use `.hide_from_palette()` for commands that shouldn't be listed.

## Shortcuts people can change

Every command's keys can be changed while the app runs. Put the ready-made page
in your settings, and have the changes remembered:

```rust,no_run
# use ripplet::prelude::*;
use ripplet::keymap;

# fn f() -> Component {
component(|| {
    keymap::remember();
    move |_, _| div().size_full().child(keymap::editor())
})
# }
```

The page finds commands by name or keys, records new keys as they are pressed,
and says when another command has them already: nothing is taken from it unless
the user says so. Menus, the palette and the keyboard follow at once.

For a page of your own there are `keymap::keys`, `set`, `reset`, `reset_all` and
`commands_using`. Keys given to `shortcut(..)` belong to no command and stay as
they are, so make a command of what people may want to change.
