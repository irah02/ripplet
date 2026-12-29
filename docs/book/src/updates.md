# Updating from inside the app

`ripplet-update` is a crate of its own. It looks for a newer release, says
what is new in it, and installs it when the user says so.

```toml
[dependencies]
ripplet-update = "2.4"
```

```rust,no_run
use ripplet::prelude::*;
use ripplet_update::Updates;

fn root() -> Component {
    component_with(|_, cx| {
        let updater = Updates::new(
            "Notes",
            env!("CARGO_PKG_VERSION"),
            "https://github.com/you/notes/releases",
            ripplet_update::key("cb8837cd6902cad1e51da596a8f987514cb21ae6c906282045b26cba34c94a20"),
        )
        .start(cx);
        updater.register_commands();
        move |_, _| {
            div()
                .size_full()
                .child(updater.badge()) // in your title bar: "Update to 1.3.0"
                .child(updater.dialogs())
        }
    })
}
# fn main() {}
```

* It looks once a day, unless the user turns that off, and never downloads
  anything by itself.
* It sends the app's name and version, and nothing about the user.
* Only files that your key vouches for are installed. A tampered release page
  can't replace the app.
* AppImages, a Windows folder with the program and macOS `.app` bundles are
  replaced in place. Other copies, such as one from a package manager, get a
  link to the download page.
* `Updates::changelog` shows what is new after an update as well.

An app with [documents](unsaved-work.md) asks about them before it restarts:

```rust,no_run
# use ripplet::unsaved::{Documents, Guard};
# use ripplet_update::Updates;
# fn setup(updates: Updates, guard: Guard<impl Documents>, files: Vec<std::path::PathBuf>) -> Updates {
updates.on_restart(move |updater, _| {
    let files = files.clone(); // opened again after the restart
    guard.leave(move |cx| updater.restart(&files, cx));
})
# }
```

## Signing releases

Copy [`release.py`](https://github.com/irah02/ripplet/blob/main/crates/ripplet-update/release.py)
to your repository. It needs Python and OpenSSL 3, which GitHub's Ubuntu
machines have.

1. Run `release.py keygen update-key.pem` once. It prints the public half, the
   text for `ripplet_update::key`. **Back the file up and keep it out of the
   repository.** Whoever has it can sign updates for your app, and without it
   you can't update your users any more.
2. Give the file's text to your release workflow as a secret.
3. When releasing, after the packages are built and before they are uploaded:

```sh
UPDATE_KEY="$SECRET" python3 release.py sign 1.3.0 dist \
  linux-x86_64=Notes-x86_64.AppImage \
  windows-x86_64=Notes-windows.zip \
  macos-aarch64=Notes-macos.zip
```

This writes `dist/update.json`, with the notes from the `## 1.3.0` section of
your `CHANGELOG.md`. Attach it and the packages to the release tagged `v1.3.0`.

Try an update from one real release to the next on every system you ship for:
whether a system lets an app replace itself also depends on how it was
installed and signed.
