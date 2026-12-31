# Devtools

Ripplet's devtools answer the questions fine-grained reactivity raises: what
re-rendered, how often, and why.

## Turning them on

Run the app with `RIPPLET_DEVTOOLS=1` (or call `.devtools(true)` on the
`RippletApp`), then press **Ctrl+Shift+D** (**⌘⇧D** on macOS) to show the panel.
`RIPPLET_DEVTOOLS=open` starts with it shown, `RIPPLET_DEVTOOLS=graph`
starts on the Graph tab, and `RIPPLET_DEVTOOLS=perf` starts with the
performance HUD on. While devtools are off, their hooks cost one flag check.

## Overview

The Overview tab counts live signals, memos, effects, scopes and mounted
components, and lists components by where they're defined, with how many are
mounted, how many times they rendered, and how many renders happened in the
last second. A component rendering dozens of times a second while nothing
visible changes shows up in red: something it reads is changing too often.

Click a component to see **why it last redrew**: the value it reads that
changed, back through memos and effects to the line that set the signal.

```text
Why cart.rs:31 last redrew
because memo i32 cart.rs:12 changed
because signal i32 cart.rs:9 was set at cart.rs:24
written by command cart.add
```

Ripplet notes this only while the Overview tab is showing, so open it, do the
thing, then click. In a test, use [`trace.why`](testing.md) instead.

## Performance

The Performance tab measures how expensive frames are:

* **Frame time**: the last, average and worst over the last 2 s. This is the
  time spent in Ripplet component render closures during a frame (plus the
  shell's own render), measured with `Instant`; GPUI layout and painting
  outside those closures are not included.
* **Frames over budget**: how many frames in the last 2 s took longer than
  16.7 ms, one frame at 60 fps.
* **Component renders per frame**: the average number of component render
  closures per frame over the last 2 s.
* **Top components**: the component definition sites that spent the most
  time rendering in the last second, with their render count, so you can see
  which one to cache or make cheaper.

The HUD is a compact overlay with the same numbers over the app. Turn it on
with `RippletApp::perf_hud(true)`, `RIPPLET_DEVTOOLS=perf`, or the `devtools.perf_hud`
command (**Ctrl+Shift+H**, **⌘⇧H** on macOS); the command toggles it at
runtime. When the HUD is off, it costs nothing; when devtools are off, all
their hooks are one flag check.

## The signal graph

The Graph tab shows the live reactive graph itself:

* Every node, as a tree by owner: the window's scope, each component's scope
  (labelled with its `component(..)` line), and the signals, memos, effects
  and renders created inside it.
* Each node is labelled with its value type and the line that created it,
  such as `Signal<Vec<Layer>>  doc.rs:668`.
* Nodes that changed in the last half second are marked `●`.

Select a node to see how many times it was written (signals) or ran (memos,
effects, renders), **what it reads** and **what reads it**. Click an edge to
jump to that node. To find out why a view re-rendered, select its render
node, look at what it reads, and follow the edges back to the signal that
changed.

## From code

`devtools::snapshot()` returns the Overview numbers,
`devtools::perf_snapshot()` returns the Performance numbers (frame times,
frames over budget, renders per frame and the slowest components), and
`ripplet::reactive::graph()` returns every live node with its owner, edges,
creation site, type and change count. `devtools::perf_hud(true)` and
`is_perf_hud()` toggle or read the HUD from code. All are useful in tests: a
leak test can check that the node count returns to where it started after a
view closes (see [Testing](testing.md)).
