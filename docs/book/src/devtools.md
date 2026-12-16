# Devtools

Ripplet's devtools answer the questions fine-grained reactivity raises: what
re-rendered, how often, and why.

## Turning them on

Run the app with `RIPPLET_DEVTOOLS=1` (or call `.devtools(true)` on the
`App`), then press **Ctrl+Shift+D** (**⌘⇧D** on macOS) to show the panel.
`RIPPLET_DEVTOOLS=open` starts with it shown, and `RIPPLET_DEVTOOLS=graph`
starts on the Graph tab. While devtools are off, their hooks cost one flag
check.

## Overview

The Overview tab counts live signals, memos, effects, scopes and mounted
components, and lists components by where they're defined, with how many are
mounted, how many times they rendered, and how many renders happened in the
last second. A component rendering dozens of times a second while nothing
visible changes shows up in red: something it reads is changing too often.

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

`devtools::snapshot()` returns the Overview numbers, and
`ripplet::reactive::graph()` returns every live node with its owner, edges,
creation site, type and change count. Both are useful in tests: a leak test
can check that the node count returns to where it started after a view
closes (see [Testing](testing.md)).
