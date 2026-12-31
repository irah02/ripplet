# Performance and the cost model

## What re-renders

1. A signal changes.
2. Ripplet notifies exactly the components whose render read it, batching any
   number of writes into one render on the next frame.
3. GPUI re-renders those components **and every ancestor up to the window
   root**, plus the uncached children of each re-rendered view.

Step 3 is GPUI's model, not something Ripplet can change. Render closures are
usually cheap, so this rarely matters, but for big subtrees and long lists:

```rust,no_run
# use ripplet::prelude::*;
# fn expensive_panel() -> Component { component(|| |_, _| div()) }
expensive_panel().cached(StyleRefinement::default().w(px(360.)).h_full())
# ;
```

A cached component is skipped unless its own signals changed. GPUI lays it
out from the given style alone, so it needs a definite size. For lists use
`keyed(..).cached_rows(style)` or `virtual_list`.

## Rules of thumb

* Keep render pure and cheap; GPUI may call it extra times (mouse down/up).
* Read signals as low in the tree as possible: a clock read by a small
  component re-renders that component, not the page.
* Use `derived` to compute once and share, and `select` on stores so readers
  only wake for their slice.
* Keep undoable documents in `Rc`/`Arc`: a new undo step clones tracked values
  once before its first change, and merged gesture steps take their after
  snapshot lazily, so `Rc::make_mut` doesn't copy the document on every
  pointer move. See [Commands and undo](commands.md#undo-and-redo).
* Do heavy work with `spawn_background`, and repaint custom pixels through
  `paint::FrameImages`.
* Optimise dependencies in debug builds (`[profile.dev.package."*"] opt-level = 2`).

## What the core costs

`cargo bench -p ripplet-reactive` measures the reactive core. On a
desktop CPU (Ripplet 2.4, release build):

| Operation | Time |
|---|---|
| Create and dispose 1,000 signals | ~67 µs |
| One write through a chain of 100 memos | ~11 µs |
| One write re-running 1,000 effects | ~53 µs |
| 100 writes in one `batch`, one effect | ~3.4 µs |
| `signal_map`: 1,000 inserts, then one update | ~168 µs |
| `signal_map` with 10,000 rows on screen: add one and remove it | ~4 µs |

Rendering, not the reactive graph, is almost always the cost that matters.
The core is also checked by a seeded fuzz test (`tests/fuzz.rs`) that
compares random graphs of signals, memos and effects against a
from-scratch reference: no stale values, no glitches, no missed or extra
effect runs, and no leaked nodes after disposal.

## Devtools

Run your app with `RIPPLET_DEVTOOLS=1` (or call `RippletApp::devtools(true)`)
and press Ctrl+Shift+D (Cmd+Shift+D on macOS) to show the devtools panel.
`RIPPLET_DEVTOOLS=open` starts with it shown. It lists:

- live signals, memos and effects, plus scopes and mounted components.
  If these keep growing while you use the app, something isn't being
  disposed;
- each component by where it was created (`file:line`): live instances,
  renders since start, and renders in the last second. Busy components
  turn red.

The Performance tab and optional HUD (`RippletApp::perf_hud(true)` or
`RIPPLET_DEVTOOLS=perf`, toggled at runtime with the `devtools.perf_hud`
command) show frame time (last, average and worst over the last 2 s), frames
over the 16.7 ms budget, component renders per frame and the components that
spent the most time rendering in the last second; see [Devtools](devtools.md).

A component re-renders when something it reads changes, and also when
GPUI redraws the path above a changed view: if a component next to a
fast-changing one shows the same render rate, wrap the busy part with
`.cached(..)` (see above).

`ripplet::devtools::snapshot()` returns the Overview numbers and
`devtools::perf_snapshot()` the Performance numbers, so you can assert on
them in tests (call `ripplet::devtools::enable()` first).
