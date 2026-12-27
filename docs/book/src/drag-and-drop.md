# Drag and drop, and the clipboard

## Between elements

Any element with an id can be dragged, and can take drops. What is dragged is
a value of your own type, and a target only takes its own type:

```rust,no_run
# use ripplet::prelude::*;
# fn move_to_done(_: u32) {}
#[derive(Clone)]
struct CardId(u32);

div().id("card").draggable(CardId(7), |_| div().p_2().child("Write the docs"));

div().id("done").drop_target(move |card: &CardId| move_to_done(card.0));
```

The second argument of `draggable` draws what follows the pointer. A target
is tinted while something it takes is over it; for another look, add GPUI's
`.drag_over::<CardId>(|style, _, _, _| ..)`.

For something that changes all through the drag, such as a slider or a brush,
use [`drag_area`](animation-and-painting.md) instead.

## Files from other apps

```rust,no_run
# use ripplet::prelude::*;
# fn open_all(_: Vec<std::path::PathBuf>) {}
div().id("window").size_full().drop_files(|paths| open_all(paths))
# ;
```

## The clipboard

`ripplet::clipboard` works from any UI code. Writing is immediate, and reading
is async:

```rust,no_run
# use ripplet::prelude::*;
# use ripplet::clipboard;
# fn insert(_: Vec<u8>) {}
# let png_bytes = vec![];
clipboard::write_text("Hello");
clipboard::write_image(clipboard::ImageFormat::Png, png_bytes);

spawn_local(async move {
    if let Some(image) = clipboard::read_image().await {
        insert(image.bytes);
    }
})
.detach();
```

`read_files` gives the files copied in a file manager, and `read` everything
at once.
