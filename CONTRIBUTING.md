# Contributing to Ripplet

Thanks for helping! Ripplet aims to be the most pleasant way to write GPUI apps, so API ergonomics,
documentation and correctness matter as much as features.

## Setup

* Rust stable (edition 2024).
* Linux: install the X11/Wayland development packages GPUI needs
  (Debian/Ubuntu: `libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev`).

## Before opening a PR

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

* New features need a test. GPUI-facing features use the headless window tests in
  `crates/ripplet/tests/` (see the `mount` and `click` helpers).
* Reactive-core changes need unit tests in `crates/ripplet-reactive/src/tests.rs`.
* Public items need doc comments.
* Add a line to `CHANGELOG.md` under *Unreleased*.

## Design principles

1. **No lock-in**: everything returns plain GPUI elements and interoperates with plain GPUI views.
2. **Honest cost model**: don't claim rendering behaviour GPUI can't deliver; document trade-offs.
3. **Small API surface**: prefer one obvious way to do a thing.

By contributing you agree that your contributions are dual-licensed under MIT OR Apache-2.0.
