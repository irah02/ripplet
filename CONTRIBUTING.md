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
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

* New features need a test. GPUI-facing features use the headless window tests in
  `crates/ripplet/tests/` (see the `mount` and `click` helpers).
* Reactive-core changes need unit tests in `crates/ripplet-reactive/src/tests.rs`.
* Public items need doc comments (`missing_docs` is an error in CI), and doc examples
  must compile: use `no_run` for ones that need a window, never `ignore`.
* Behaviour users see belongs in the book (`docs/book`) too.
* Reactive-core changes that affect how much work runs should update the `work_*` tests,
  which pin exact recompute counts.
* Big or API-shaping changes start as an RFC: see `docs/rfcs/README.md`.
* Add a line to `CHANGELOG.md` under *Unreleased*.

## API stability

Ripplet follows SemVer for its own API (see the book's *Stability and versioning* chapter):

* A new public struct or enum that callers may need to grow later gets `#[non_exhaustive]` up front.
* Don't remove or rename public items in a minor release: add the new one and `#[deprecated]` the old.
* CI runs `cargo semver-checks` against the last release; a failure there means the change has to wait for the next major version.
* Upgrading GPUI is a minor release: add a *GPUI upgrade* section to the changelog with migration notes,
  and update the version table in `stability.md` and the README.

## Releasing

1. `cargo semver-checks -p ripplet -p ripplet-reactive -p ripplet-gpui-component -p ripplet-update` passes.
2. Version bumped in the workspace `Cargo.toml` (there also for `ripplet-reactive` and `ripplet-macros`, and for `ripplet` in the `Cargo.toml` of `ripplet-update` and `ripplet-gpui-component`), and for a new major version in the README, the guide, the site and `templates/app`.
3. `CHANGELOG.md`: move *Unreleased* under the new version and date.
4. Publish `ripplet-reactive`, then `ripplet-macros`, then `ripplet`, then
   `ripplet-gpui-component` and `ripplet-update`; tag `vX.Y.Z`.

## Design principles

1. **No lock-in**: everything returns plain GPUI elements and interoperates with plain GPUI views.
2. **Honest cost model**: don't claim rendering behaviour GPUI can't deliver; document trade-offs.
3. **Small API surface**: prefer one obvious way to do a thing.

Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md); report
security issues privately as described in [SECURITY.md](SECURITY.md).

By contributing you agree that your contributions are dual-licensed under MIT OR Apache-2.0.
