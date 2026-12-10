# Performance and the cost model

## What re-renders

1. A signal changes.
2. Ripplet notifies exactly the components whose render read it, batching any
   number of writes into one render on the next frame.
3. GPUI re-renders those components **and every ancestor up to the window
   root**, plus the uncached children of each re-rendered view.

Step 3 is GPUI's model, not something Ripplet can change. Render closures are
usually cheap, so this rarely matters, but for big subtrees and long lists:

```rust
expensive_panel().cached(StyleRefinement::default().w(px(360.)).h_full())
```

A cached component is skipped unless its own signals changed. GPUI lays it
out from the given style alone, so it needs a definite size. For lists use
`for_each(..).cached_rows(style)` or `virtual_list`.

## Rules of thumb

* Keep render pure and cheap; GPUI may call it extra times (mouse down/up).
* Read signals as low in the tree as possible: a clock read by a small
  component re-renders that component, not the page.
* Use `derived` to compute once and share, and `select` on stores so readers
  only wake for their slice.
* Do heavy work with `spawn_background`, and repaint custom pixels through
  `paint::FrameImages`.
* Optimise dependencies in debug builds (`[profile.dev.package."*"] opt-level = 2`).

## What the core costs

`cargo bench -p ripplet-reactive` measures the reactive core. On a
desktop CPU (Ripplet 0.3, release build):

| Operation | Time |
|---|---|
| Create and dispose 1,000 signals | ~92 µs |
| One write through a chain of 100 memos | ~11 µs |
| One write re-running 1,000 effects | ~380 µs |
| 100 writes in one `batch`, one effect | ~4.5 µs |
| `signal_map`: 1,000 inserts, then one update | ~260 µs |

Rendering, not the reactive graph, is almost always the cost that matters.
The core is also checked by a seeded fuzz test (`tests/fuzz.rs`) that
compares random graphs of signals, memos and effects against a
from-scratch reference: no stale values, no glitches, no missed or extra
effect runs, and no leaked nodes after disposal.
