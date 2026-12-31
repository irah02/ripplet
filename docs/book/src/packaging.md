# Packaging and shipping

A Ripplet app is one native executable. Shipping it means building it in
release mode and wrapping it the way each platform expects.

## Release builds

```toml
[profile.release]
lto = "thin"
codegen-units = 1
```

`cargo build --release` puts the binary in `target/release/`. The
template already has this profile.

## Your app's identity

Give the app a stable id and a title:

```rust,no_run
# use ripplet::prelude::*;
# fn app() -> Component { component(|| |_, _| div()) }
RippletApp::new("Notes").app_id("com.example.Notes").run(app);
```

* The **title** is the window title and the name notifications show.
* The **app id** is used by Linux desktops to match windows to their
  `.desktop` file (icon, taskbar grouping), and on Windows for taskbar
  grouping and notifications. Use reverse-DNS, and never change it after
  release.
* **Persisted state** lives in a folder named after the app id (or the
  title, when there is no id):
  * Linux: `$XDG_DATA_HOME/<id>/` (usually `~/.local/share/<id>/`)
  * macOS: `~/Library/Application Support/<id>/`
  * Windows: `%APPDATA%\<id>\`

  Changing the id starts users with fresh state.

## Linux

Install the binary and a desktop entry whose file name is the app id:

```ini
# ~/.local/share/applications/com.example.Notes.desktop
[Desktop Entry]
Type=Application
Name=Notes
Exec=notes
Icon=com.example.Notes
Categories=Utility;
```

Put the icon in `~/.local/share/icons/hicolor/256x256/apps/com.example.Notes.png`
(system-wide: `/usr/share/...`). Without a matching file name, desktops
show a generic icon for the window.

To distribute:

* **Distro packages** (`.deb`, `.rpm`, AUR) declare GPUI's runtime
  libraries as dependencies: Vulkan, Wayland and/or X11 (xcb), xkbcommon
  and fontconfig. `cargo-deb` and `cargo-generate-rpm` build from
  `Cargo.toml` metadata.
* **Flatpak** bundles everything. Use the app id as the Flatpak id, and
  allow `--socket=wayland --socket=fallback-x11 --device=dri` so the GPU
  renderer works.
* **AppImage** works too; the target system still needs a Vulkan driver.

GPUI renders with Vulkan on Linux, so the machine needs a working Vulkan
driver. With two graphics cards, Ripplet draws on the one the screen is
connected to: another one only adds the cost of copying each frame.
`RIPPLET_GPU=any` leaves the choice to GPUI, and `GPUI_DEVICE_ID` names a card.
Start other programs with `ripplet::program`, so that they don't inherit the
choice.

## macOS

Apps ship as an `.app` bundle: a folder with the binary, an `Info.plist`
(its `CFBundleIdentifier` should be your app id) and an `.icns` icon.
`cargo-bundle` builds one from `Cargo.toml` metadata. To run on other
people's Macs without warnings, sign it with a Developer ID certificate
(`codesign`) and notarize it (`xcrun notarytool`), then ship it in a
`.dmg` or `.zip`.

`app_menus_once` becomes the native menu bar there; `menu_bar()` draws
nothing, so the same code works on every platform.

## Windows

Hide the console window in release builds by putting this at the top of
`main.rs` (the template does):

```rust,no_run
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

Embed an icon and version info with the `winresource` crate from a
`build.rs`, and make an installer with WiX (`cargo-wix`) or Inno Setup,
or ship an MSIX package. Sign the executable or installer to avoid
SmartScreen warnings.

## Releasing with GitHub Actions

The app template ships a release workflow in
`.github/workflows/release.yml` and its assets in `packaging/`. Pushing a
`v*` tag builds all three platforms and attaches the artifacts to a GitHub
release:

```sh
git tag v0.1.0
git push origin v0.1.0
```

Running the workflow by hand (`workflow_dispatch`) builds the same artifacts
without creating a release. The workflow has three build jobs:

* **Linux**: builds the release binary and bundles an AppImage with
  [linuxdeploy](https://github.com/linuxdeploy/linuxdeploy), using the
  `.desktop` entry and PNG icon from `packaging/`. It excludes
  `libxkbcommon` so the AppImage uses the target system's copy (bundling it
  can clash with X11/Wayland input). The target machine still needs a Vulkan
  driver. The artifact is `<app>-linux-x86_64.AppImage`.
* **Windows**: builds the release binary and zips the `.exe` with
  `README.md` as `<app>-windows-x86_64.zip`. The binary is not signed, so
  SmartScreen warns until you sign it.
* **macOS**: builds Apple Silicon and Intel binaries, joins them with `lipo`
  into a universal executable, wraps it in an `.app` bundle with
  `Info.plist`, and turns the packaging PNG into an `.icns` icon with
  `sips` and `iconutil`. It is **ad-hoc signed** (`codesign --sign -`) so
  Apple Silicon Macs will run it, and **not notarized**: Gatekeeper warns on
  other Macs until you sign with a Developer ID certificate and notarize it
  (see [macOS](#macos)). The artifact is `<app>-macos-universal.zip`.

`packaging/` is filled in from the template's project name, title and app
id (`dev.example.<crate_name>`): a placeholder icon (`dev.example.<crate_name>.svg`
and `.png`), a matching `.desktop` entry and `Info.plist`. Replace the
placeholder icon with your own before releasing (keep the same file names),
and keep the versions in `Info.plist` in sync with `Cargo.toml`. If you
change the app id, update it in `src/main.rs`, the `APP_ID` in the workflow,
the desktop entry and `Info.plist`, and rename the packaging files to match.

## Updates

The optional `ripplet-update` crate lets the app find and install its own
updates: see [Updating from inside the app](updates.md).

## Checklist

* Release profile, app id and title set.
* Icon installed for each platform.
* Tested from the installed package, not just `cargo run`: data
  directories, fonts and GPU access differ.
* `RIPPLET_DEVTOOLS` unset for users (it's off unless set).
