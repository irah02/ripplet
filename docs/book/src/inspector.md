# Property inspectors

Tools are full of settings panels: brush options, export settings, an
object's properties. Writing a label and a control for every field gets old.
Derive `Inspect` next to [`Store`](stores.md) and Ripplet builds the panel:

```rust,no_run
# use ripplet::prelude::*;
# #[derive(Clone, Copy, Default, PartialEq)]
# enum Shape { #[default] Round, Square }
# impl ripplet::inspector::Choices for Shape {
#     fn choices() -> Vec<(Self, SharedString)> { vec![] }
# }
#[derive(FieldStore, Inspect, Clone, Default, PartialEq)]
struct Brush {
    #[inspect(min = 1, max = 500, step = 1, suffix = "px")]
    size: f32,
    #[inspect(min = 0, max = 1, step = 0.01)]
    hardness: f32,
    color: Hsla,
    pressure: bool,
    #[inspect(label = "Tip", section = "Shape")]
    shape: Shape,
    #[inspect(skip)]
    cache: Vec<u8>,
}

let brush = field_store(Brush::default());
inspector("brush", brush) // in a render
# ;
```

Each row is a label and an editor bound to that field's signal, so editing a
row updates exactly that field, and anything reading `brush.size` sees it.

## Which editor a field gets

The field's type picks its editor, through the `inspector::Editable` trait:

| Type | Editor |
|------|--------|
| `f32`, `f64`, integers | number field, plus a slider when it has both `min` and `max` |
| `bool` | switch |
| `String` | text field |
| `Hsla` | colour swatch that opens a colour picker |
| an enum implementing `Choices` | dropdown |

For an enum, list its values:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::inspector::Choices;
#[derive(Clone, Copy, PartialEq)]
enum Shape { Round, Square }

impl Choices for Shape {
    fn choices() -> Vec<(Self, SharedString)> {
        vec![(Shape::Round, "Round".into()), (Shape::Square, "Square".into())]
    }
}
```

Implement `Editable` for your own types to give them an editor.

## Field options

`#[inspect(..)]` takes:

* `label = "Text"`: the row's label. By default the field name, humanised
  (`brush_size` becomes "Brush size").
* `min`, `max`, `step`, `suffix = "px"`: for numbers.
* `section = "Heading"`: groups rows under a heading.
* `skip`: leaves the field out.

A field marked `#[store(nested)]` whose type also derives `Inspect` shows its
fields under a section named after the field.

## Hand-built inspectors

`inspector::property(label, id, signal, options)` makes one row from any
signal of an `Editable` type, and `inspector::rows(properties)` lays a list of
them out the same way, for panels that mix stores or need custom rows
(`Property::new(label, || editor)`).
