# Panels, tabs, trees and icons

Desktop tools are made of resizable panels, tabbed groups, trees and toolbars.
These pieces compose: a split holds tab groups, a tab shows a tree, a toolbar
is a column of icon buttons.

## Split panes

`split(id, size, first, second)` lays two panes side by side with a draggable
divider. `size` is a `Signal<f32>` holding the first pane's width in pixels,
so the layout can be saved (see [persisted state](persistence.md)):

```rust
let sidebar = persisted("sidebar_width", 260.0f32);

split("main", sidebar, file_tree(), editor())
    .min(160.)
    .max(480.)
    .reset_to(260.) // double-click the divider to reset
```

* `.vertical()` stacks the panes, top and bottom.
* `.size_second()` makes `size` the second pane's size, for a panel docked on
  the right or bottom that should keep its size when the window grows.
* Splits nest: a vertical split inside the second pane of a horizontal one
  gives the classic three-panel layout.

## Tabs

`tab_bar(id, value, tabs)` switches a `Signal<T>` between tabs. Render the
selected tab's content yourself, which keeps each tab an ordinary view:

```rust
let panel = signal("layers");

div()
    .child(tab_bar("right-panel", panel, [("layers", "Layers"), ("history", "History")]))
    .child(match panel.get() {
        "layers" => layers_panel().into_any_element(),
        _ => history_panel().into_any_element(),
    })
```

For open documents, `.document()` gives the taller editor-style tabs and
`.on_close(|doc| ...)` adds a close button (middle-click closes too).
`.trailing(element)` puts something after the tabs, such as a "+" button.
Tabs are keyboard navigable with the arrow keys.

## Trees

`tree_view(id, items, selected, expanded)` shows a hierarchy of `TreeItem`s.
`selected` is a `Signal<Option<K>>` and `expanded` a `Signal<HashSet<K>>` of
open keys:

```rust
let selected = signal(None::<PathBuf>);
let expanded = signal(HashSet::new());

tree_view("files", move || folder_items(), selected, expanded)
    .on_activate(|path| open(path)) // double-click or Enter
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

`icon(Icon::Brush)` draws one of 121 built-in line icons, a subset of
[Lucide](https://lucide.dev). Icons are sized like text and drawn in the
surrounding text colour, so a button's hover colour recolours its icon too:

```rust
div().flex().gap_2().text_color(t.muted).child(icon(Icon::Layers)).child("Layers")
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

```rust
App::new("Studio").theme(Theme::studio()).run(app)
```
