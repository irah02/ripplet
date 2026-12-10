# {{app_title}}

A [Ripplet](https://github.com/irah02/ripplet) app.

```sh
cargo run                         # run it
RIPPLET_DEVTOOLS=1 cargo run      # with devtools: Ctrl+Shift+D
cargo test                        # headless UI tests
```

On Linux, building needs the usual GPUI system libraries (Wayland/X11,
xkbcommon, fontconfig, Vulkan). See the Ripplet book's packaging chapter
for shipping it.
