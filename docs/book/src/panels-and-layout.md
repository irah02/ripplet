# Panels, tabs, trees and icons

Desktop tools are made of resizable panels, tabbed groups, trees and toolbars.
These pieces compose: a split holds tab groups, a tab shows a tree, a toolbar
is a column of icon buttons.

## Split panes

`split(id, size, first, second)` lays two panes side by side with a draggable
divider. `size` is a `Signal<f32>` holding the first pane's width in pixels,
so the layout can be saved (see [persisted state](persistence.md)):

```rust,no_run
# use ripplet::prelude::*;
# fn file_tree() -> Div { div() }
# fn editor() -> Div { div() }
let sidebar = persisted("sidebar_width", 260.0f32);

split("main", sidebar, file_tree(), editor())
    .min(160.)
    .max(480.)
    .reset_to(260.) // double-click the divider to reset
# ;
```

* `.vertical()` stacks the panes, top and bottom.
* `.size_second()` makes `size` the second pane's size, for a panel docked on
  the right or bottom that should keep its size when the window grows.
* Splits nest: a vertical split inside the second pane of a horizontal one
  gives the classic three-panel layout.

### Panes that make room for each other

With a panel on each side, dragging one wide can squeeze the page between
them. `fit_panes` keeps a least width free: the pane dragged last gets the
size it was dragged to, the others shrink as far as their least, and grow back
when there is room again:

```rust,no_run
# use ripplet::prelude::*;
# fn files() -> Div { div() }
# fn page() -> Div { div() }
# fn notes() -> Div { div() }
# component(|| {
let (left, right) = (signal(240.0f32), signal(320.0f32)); // in setup
let space = fit_panes(
    || window_size().0 - 400., // the page keeps 400 pixels
    vec![FitPane::new(left, 160., 480.), FitPane::new(right, 200., 900.)],
);

move |_, _| {
    let main = split("left", left, files(), page()).min(160.).max(space.most(0));
    split("right", right, main, notes()).size_second().min(200.).max(space.most(1))
}
# });
```

## Tabs

`tab_bar(id, value, tabs)` switches a `Signal<T>` between tabs. Render the
selected tab's content yourself, which keeps each tab an ordinary view:

```rust,no_run
# use ripplet::prelude::*;
# fn layers_panel() -> Div { div() }
# fn history_panel() -> Div { div() }
let panel = signal("layers");

div()
    .child(tab_bar("right-panel", panel, [("layers", "Layers"), ("history", "History")]))
    .child(match panel.get() {
        "layers" => layers_panel().into_any_element(),
        _ => history_panel().into_any_element(),
    })
# ;
```

For open documents, `.document()` gives the taller editor-style tabs and
`.on_close(|doc| ...)` adds a close button (middle-click closes too).
`.trailing(element)` puts something after the tabs, such as a "+" button.
Tabs are keyboard navigable with the arrow keys.

## Panels people arrange

`dock` shows panels in groups of tabs. Dragging a tab onto another group
joins it; onto a group's edge, splits it. Dividers resize, and a double click
on one evens the two sides out:

```rust,no_run
# use ripplet::prelude::*;
# fn files() -> Div { div() }
# fn editor() -> Div { div() }
# fn terminal() -> Div { div() }
# component(|| {
let layout = persisted("panels", DockLayout::columns(
    0.2,
    DockLayout::tabs(["files", "search"]),
    DockLayout::rows(0.7, DockLayout::tabs(["editor"]), DockLayout::tabs(["terminal"])),
));
let panels = Dock::new(layout); // in setup

move |_, _| dock("panels", panels, |panel| match panel {
    "files" => files().into_any_element(),
    "editor" => editor().into_any_element(),
    _ => terminal().into_any_element(),
})
.closable()
# });
```

* The layout is a plain value in a signal: save it, reset it, or track it in
  an `UndoHistory`. `panels.show("terminal")` brings a panel to the front,
  also after it was closed, which makes a good command.
* A panel's components keep their state when it is moved. Only a group's
  front tab is drawn, so what a panel should remember while it is behind
  another belongs in signals outside it.
* `layout.with(|l| l.is_front("files"))` says whether a panel is in sight, for a
  menu's check mark or a button that shows it.
* If a later version of your app drops a panel, call `DockLayout::retain` on
  the saved layout with the names it still knows.

## Trees

`tree_view(id, items, selected, expanded)` shows a hierarchy of `TreeItem`s.
`selected` is a `Signal<Option<K>>` and `expanded` a `Signal<HashSet<K>>` of
open keys:

```rust,no_run
# use ripplet::prelude::*;
# use std::{collections::HashSet, path::PathBuf};
# fn folder_items() -> Vec<TreeItem<PathBuf>> { vec![] }
# fn open(_: PathBuf) {}
let selected = signal(None::<PathBuf>);
let expanded = signal(HashSet::new());

tree_view("files", move || folder_items(), selected, expanded)
    .on_activate(|path| open(path)) // double-click or Enter
# ;
```

* Build items with `TreeItem::new(key, label).icon(Icon::Folder).children(..)`.
* The items closure re-runs when a signal it reads changes. For a lazy tree,
  mark unloaded folders `.expandable()` (they show an arrow), and load a
  folder's children when its key appears in `expanded`. The Files app does
  this for its folder sidebar.
* Only visible rows are built, so trees of many thousands of items stay fast,
  and the selection is scrolled into view when it changes.
* Keys: Up/Down move, Right opens or enters, Left closes or goes to the
  parent, Home/End jump, Enter activates.

## Icons

`icon(Icon::Brush)` draws one of 149 built-in line icons, a subset of
[Lucide](https://lucide.dev). Icons are sized like text and drawn in the
surrounding text colour, so a button's hover colour recolours its icon too:

```rust,no_run
# use ripplet::prelude::*;
# let t = use_theme();
div().flex().gap_2().text_color(t.muted).child(icon(Icon::Layers)).child("Layers")
# ;
```

`ui::icon_button(id, icon, label, selected)` is a square toolbar button; the
label is its tooltip and accessible name. Add your own SVGs with
[`App::assets`](app-shell.md).

## A theme for tools

`Theme::studio()` is a neutral grey theme with a blue accent, made for
creative and technical tools, where the user's content should be the most
colourful thing on screen. It is also denser: `Theme::density` scales text
and control heights, and `theme.scaled(14.)` gives a size scaled by it for
your own views. The other themes keep a density of 1.0.

```rust,no_run
# use ripplet::prelude::*;
# fn app() -> Component { component(|| |_, _| div()) }
App::new("Studio").theme(Theme::studio()).run(app)
# ;
```
