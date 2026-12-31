# Stability and versioning

Ripplet 1.0 froze its API. 2.0 and 3.0 each made a few breaking changes (see
*Upgrading to 3.0* and *Upgrading to 2.0* below). This chapter says exactly what
the promise covers, and how GPUI upgrades fit into it.

## What SemVer covers

Within 3.x, a release never breaks code that compiles against an earlier 3.x
release **through Ripplet's own API**:

* everything exported from `ripplet` and `ripplet-reactive` (functions, types,
  traits, modules, the `prelude`), and the meaning of each;
* the default and documented Cargo features (`persist`, `tokio`,
  `test-support`).

Patch releases (such as 3.0.1) fix bugs. Minor releases (such as 3.1.0) add
things and may deprecate things; a deprecated item keeps working until 4.0.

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
| `AsyncState`, `TaskStatus`, `Prop`, `unsaved::Saved` | use the variants; add a `_ =>` arm when you `match` |
| `animation::Spring`, `animation::Tween` | `Spring::new`, `Spring::with_params`, `Tween::new` |
| `paint::PixelBuffer` | `PixelBuffer::from_bgra`, `PixelBuffer::from_rgba` |
| `Toast`, `devtools::Snapshot`, `devtools::PerfSnapshot`, `devtools::ComponentStats`, `reactive::NodeStats`, `crash_recovery::Backup` | produced by Ripplet; read their fields |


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
* **Moving to a new GPUI version is a minor release**, never a patch
  release. Ripplet's own API stays compatible across it; the only breakage is
  GPUI's, and the changelog lists what changed in GPUI and how to migrate.
* **Use the re-export.** Depend on `ripplet` only and write `ripplet::gpui`
  (the `prelude` already re-exports the common GPUI items). Then Cargo can
  never pick a GPUI that doesn't match Ripplet's. If you also depend on `gpui`
  directly, pin it to the same version as the table below.
* To stay on a GPUI version, pin Ripplet's minor version:
  `ripplet = "~3.0"`.
* The nightly CI job builds Ripplet against GPUI's `main` branch, so upcoming
  GPUI changes are usually known before they are released.

| Ripplet | GPUI |
|---------|------|
| 1.0 to 3.x | 0.3 |

## Minimum supported Rust version

Ripplet's MSRV is declared as `rust-version` in its `Cargo.toml`, so Cargo
tells you when your toolchain is too old. It follows GPUI's, which tracks
recent stable Rust (GPUI 0.3 needs 1.100), so Ripplet needs **Rust 1.100**.
Raising it is allowed in a minor release, and is listed in the changelog.

## Upgrading to 3.0

Most apps only change the version number.

* **Signals stay on the UI thread.** Using a signal, memo or scope on another
  thread used to panic while the app ran; now it doesn't compile (`cannot be
  sent between threads safely`). Send the *value* to the thread
  and set the signal back on the UI thread, with `channel` and `listen` (see
  [Async data](async.md)).
* **`resource` compares its source.** The source must be `Clone + PartialEq`,
  and the data is fetched again only when its value differs. Derive the two for
  a type of your own.
* **`select` returns a `Select`**, so that it can be named for screen readers.
  As a child it works as before; where a `Component` is needed, add
  `.into_component()`.
* **`match` on `AsyncState`, `TaskStatus`, `Prop` or `unsaved::Saved`** needs a
  `_ =>` arm.
* **Shortcuts work in their own window.** An app with several windows adds
  `.in_every_window()` to commands such as Quit.
* **`MenuItem::with_app` and notification handlers** get an
  `Option<&mut Window>`. Those that ignore the window need no change.
* **`open_window` returns a future** that gives the window. Put a `;` after
  the call where it was the last line of a closure.
* **`set_if_changed` is gone**: use `set`.
* **Some names changed**, such as `App` to `RippletApp` and `for_each` to `keyed`.
  The old ones work for all of 3.x, and the compiler's warning gives the new
  one. The changelog has the whole list.

## Upgrading to 2.0

2.0 changes one thing: `Signal::set` (and `WriteSignal::set`, `Store::set`)
now skips values equal to the old one, as Solid's setters do, and so needs
`T: PartialEq`. Before, every `set` notified, which made it easy to write an
effect that clears a signal it reads and re-runs itself forever.

* **It doesn't compile** (`the method set exists … but its trait bounds were not
  satisfied`): the type isn't `PartialEq`. Derive it if the type is yours,
  or call `set_always`, which keeps the 1.x behaviour.
* **`set_if_changed`** is now the same as `set`; it is deprecated, so replace
  it with `set` (3.0 removed it).
* **A `set` that should re-run readers with the same value** (to "refresh"):
  rare, and it compiles, so search for it. Use `set_always`, or better, a
  counter or an `Option` the reader clears back to `None`.

Quire, about 60,000 lines with some 1,400 `set` calls, needed nine changes, all
`set` → `set_always` on `Arc` values.
