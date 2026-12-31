# Introduction

Ripplet is an application framework for [GPUI](https://www.gpui.rs), the
GPU-accelerated UI toolkit behind the Zed editor. It plays the role that
Solid, React and Next.js play on the web:

* **Signals** hold state. They are `Copy`, so they move into click handlers,
  async tasks and child components without cloning or `Rc<RefCell<_>>`.
* **Components** set up once and re-render when a signal they read changes.
  There is no `cx.listener`, no `cx.notify()` and no `Entity` plumbing.
* **Batteries**: async data, routing with layouts, keyed and virtual lists,
  stores, forms with validation, shortcuts, dialogs, toasts, persisted state,
  animation, and test helpers that drive real (headless) GPUI windows.

Everything Ripplet renders is a plain GPUI element, so you keep GPUI's styling
API (`.flex()`, `.p_4()`, `.rounded_md()`...) and can mix Ripplet components
with hand-written GPUI views in either direction.

```rust,no_run
use ripplet::prelude::*;

fn main() {
    RippletApp::new("Counter").run(|| {
        component(|| {
            let count = signal(0);
            move |_, _| {
                ui::page().p_8().child(
                    ui::button("inc", format!("Clicked {} times", count.get()), Variant::Primary)
                        .on_click(move |_, _, _| count.update(|n| *n += 1)),
                )
            }
        })
    });
}
```

## Status

Ripplet is **stable (3.x)**: its API follows SemVer. It is built against
`gpui 0.3`, which is itself still before 1.0; GPUI upgrades arrive in Ripplet's
minor releases (see [Stability and versioning](stability.md)). CI also builds
against GPUI's `main` branch every night, so breakage shows up early.

## How this guide is organised

*Getting started* gets an app on screen. *Core concepts* explains the reactive
model, which everything else builds on; read it once even if you skim the rest.
*Building apps* is a tour of the batteries, one feature per chapter.
*Going further* covers testing, performance and embedding.
