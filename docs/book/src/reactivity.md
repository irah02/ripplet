# Signals, derived values and effects

Ripplet's reactivity lives in the standalone `ripplet-reactive` crate (no GPUI
dependency) and is re-exported by `ripplet`.

## Signals

```rust,no_run
# use ripplet::prelude::*;
let count = signal(0);
count.get();                 // read (clones) and subscribe
count.with(|n| *n > 3);      // read by reference and subscribe
count.set(5);                // replace; notify only if it changed (`!=`)
count.update(|n| *n += 1);   // mutate in place and notify
count.set_always(5);         // replace and notify even if unchanged
```

`set` needs `T: PartialEq` and does nothing visible when the new value equals
the old one, as in Solid. That makes the common "clear it if it's set" effect
safe: an effect that writes a signal it reads stops once the value settles,
instead of re-running itself forever. For values that can't be compared
(closures, `Arc` of a type without `==`), use `set_always` or `update`, which
always notify.

A `Signal<T>` is a small `Copy` handle. The value lives in a reactive arena
owned by the scope that created it (usually a component). When the scope is
disposed the value is dropped, and later writes are silently ignored, which is
what you want for a late async reply.

Use `signal` unless you want to hand out only one half: `create_signal(v)`
returns the two, `let (count, set_count) = create_signal(0)`. The name is the
one Solid and Leptos have.

## Derived values

```rust,no_run
# use ripplet::prelude::*;
let first = signal("Ada".to_string());
let last = signal("Lovelace".to_string());
let full = derived(move || format!("{} {}", first.get(), last.get()));
```

A derived value (`Memo<T>`) is lazy and cached. It recomputes only when one of
its inputs changed, and it notifies its own readers only if the new value is
`!=` the old one, so a chain of memos stops propagating as soon as nothing
actually changed.

`memo` is `derived` for when you need the previous value too, which is `None`
the first time:

```rust,no_run
# use ripplet::prelude::*;
# let level = signal(3);
let highest = memo(move |last: Option<&i32>| level.get().max(*last.unwrap_or(&0)));
```

## Debouncing and throttling

`debounced` and `throttled` turn a signal, memo or closure into a read-only
signal that lags behind it, using a timer:

```rust,no_run
# use ripplet::prelude::*;
# use std::time::Duration;
# type Sample = f32;
let query = signal(String::new());
// Search as you type: update only once typing pauses.
let search = debounced(query, Duration::from_millis(200));

let samples = signal(Vec::new());
// Live histogram: redraw at most ten times a second while samples stream in.
let plotted = throttled(samples, Duration::from_millis(100));
# let _: Signal<Vec<Sample>> = samples;
```

`debounced(source, duration)` starts from the source's current value and
publishes a new value only after the source has been quiet for `duration`;
every change restarts the wait.

`throttled(source, duration)` publishes the first change immediately, holds
changes that arrive during the next `duration`, then publishes the latest one
when the interval ends (which starts a new interval). Values are never
published closer together than `duration`, and the final value of a burst is
always delivered. `Duration::ZERO` makes either pass changes through
immediately.

Both are owned by the current scope: when a component unmounts, or a `Root`
is dropped, their pending timers are cancelled and their nodes freed. In
headless tests, advance the simulated clock with
`cx.executor().advance_clock(duration)`.

## Effects

```rust,no_run
# use ripplet::prelude::*;
# let count = signal(0);
effect(move || println!("count is {}", count.get()));
watch(move || count.get(), |now, before| println!("{before:?} -> {now}"), false);
```

An effect runs once immediately, then again whenever something it read
changes. `watch(deps, f, immediate)` separates *what to track* from *what to
do*: `f` runs untracked, receives the new and previous value, and runs only
when `deps()` changes.

`on_cleanup(f)` registers `f` to run when the current scope is disposed, or
before an effect re-runs.

## Batching and untracking

```rust,no_run
# use ripplet::prelude::*;
# let (first, last) = (signal(String::new()), signal(String::new()));
# let count = signal(0);
batch(|| {
    first.set("Grace".into());
    last.set("Hopper".into());
}); // readers of `full` update once

let snapshot = untrack(|| count.get()); // read without subscribing
```

Inside a component you rarely need `batch`: writes made in one event handler
are already coalesced into a single render on the next frame.

## A common mistake

```rust,no_run
# use ripplet::prelude::*;
# component(|| {
# let count = signal(0);
move |_, _| {
    let n = count.get();
    count.set(n + 1); // re-renders itself forever
    div()
}
# });
```

Writing a signal you read during the same render schedules another render.
Debug builds print a warning naming the line. Move the write into an event
handler or effect, or compute the value with `derived`.
