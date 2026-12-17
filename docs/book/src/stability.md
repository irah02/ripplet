# Stability and versioning

Ripplet 1.0 freezes its API. This chapter says exactly what that promise
covers, and how GPUI upgrades fit into it.

## What SemVer covers

Within 1.x, a release never breaks code that compiles against an earlier 1.x
release **through Ripplet's own API**:

* everything exported from `ripplet` and `ripplet-reactive` (functions, types,
  traits, modules, the `prelude`), and the meaning of each;
* the default and documented Cargo features (`persist`, `tokio`,
  `test-support`).

Patch releases (1.0.x) fix bugs. Minor releases (1.x.0) add things and may
deprecate things; a deprecated item keeps working until 2.0.

Every release is checked with
[`cargo-semver-checks`](https://github.com/obi1kenobi/cargo-semver-checks)
in CI before it is published.

### Types that can grow

These types are `#[non_exhaustive]`, so later releases can add fields or
variants:

| Type | How to make one |
|------|-----------------|
| `ui::Theme` | `let mut t = Theme::dark(); t.accent = …;` |
| `ui::Variant`, `ToastKind`, `ImageData` | use the variants; add a `_ =>` arm when you `match` |
| `animation::Spring`, `animation::Tween` | `Spring::new`, `Spring::with_params`, `Tween::new` |
| `paint::PixelBuffer` | `PixelBuffer::from_bgra`, `PixelBuffer::from_rgba` |
| `Toast`, `devtools::Snapshot`, `devtools::PerfSnapshot`, `devtools::ComponentStats`, `reactive::NodeStats` | produced by Ripplet; read their fields |

`AsyncState` (`Loading` / `Ready` / `Failed`) and `Prop` are exhaustive: you
can `match` them without a wildcard, and that will stay true for all of 1.x.

### Not covered

* Items marked `#[doc(hidden)]`, and anything that is only public in debug
  builds (`reactive::take_warnings`).
* Exact rendering: pixel output, default colours and spacing of the `ui`
  helpers, and the order in which effects scheduled in the same batch run
  (beyond what the [reactivity chapter](reactivity.md) documents).
* Devtools' overlay and the text of warnings and error messages.
* The minimum supported Rust version (see below).

## GPUI versions

GPUI is pre-1.0 and changes its API between releases. Ripplet's API is built
from GPUI types (`Window`, `Div`, `Hsla`, `SharedString`, the `cx`
contexts…), so a breaking GPUI release would reach you whatever Ripplet did.
The policy:

* **Each Ripplet release supports exactly one GPUI version**, shown in the
  table below and in the README.
* **Moving to a new GPUI version is a minor release** (1.x.0), never a patch
  release. Ripplet's own API stays compatible across it; the only breakage is
  GPUI's, and the changelog lists what changed in GPUI and how to migrate.
* **Use the re-export.** Depend on `ripplet` only and write `ripplet::gpui`
  (the `prelude` already re-exports the common GPUI items). Then Cargo can
  never pick a GPUI that doesn't match Ripplet's. If you also depend on `gpui`
  directly, pin it to the same version as the table below.
* To stay on a GPUI version, pin Ripplet's minor version:
  `ripplet = "~1.0"`.
* The nightly CI job builds Ripplet against GPUI's `main` branch, so upcoming
  GPUI changes are usually known before they are released.

| Ripplet | GPUI |
|---------|------|
| 1.0     | 0.3  |

## Minimum supported Rust version

Ripplet's MSRV is declared as `rust-version` in its `Cargo.toml`, so Cargo
tells you when your toolchain is too old. It follows GPUI's, which tracks
recent stable Rust (GPUI 0.3 needs 1.100), so Ripplet 1.0 needs **Rust 1.100**.
Raising it is allowed in a minor release, and is listed in the changelog.
