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

```rust
App::new("Notes").app_id("com.example.Notes").run(app);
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
driver. On laptops with two GPUs, `prime-run` or `DRI_PRIME=1` picks the
discrete one.

## macOS

Apps ship as an `.app` bundle: a folder with the binary, an `Info.plist`
(its `CFBundleIdentifier` should be your app id) and an `.icns` icon.
`cargo-bundle` builds one from `Cargo.toml` metadata. To run on other
people's Macs without warnings, sign it with a Developer ID certificate
(`codesign`) and notarize it (`xcrun notarytool`), then ship it in a
`.dmg` or `.zip`.

`set_app_menus` becomes the native menu bar there; `menu_bar()` draws
nothing, so the same code works on every platform.

## Windows

Hide the console window in release builds by putting this at the top of
`main.rs` (the template does):

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

Embed an icon and version info with the `winresource` crate from a
`build.rs`, and make an installer with WiX (`cargo-wix`) or Inno Setup,
or ship an MSIX package. Sign the executable or installer to avoid
SmartScreen warnings.

## Checklist

* Release profile, app id and title set.
* Icon installed for each platform.
* Tested from the installed package, not just `cargo run`: data
  directories, fonts and GPU access differ.
* `RIPPLET_DEVTOOLS` unset for users (it's off unless set).
