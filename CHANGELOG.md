# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/) (breaking changes may happen in 0.x minor releases).

## [Unreleased]

### Added
- `ripplet-reactive`: signals, memos, effects, `watch`, `batch`, `untrack`, roots, observers, context, `Prop<T>`.
- `ripplet`: components with positional and explicit keys, `.cached(style)`, the `cx.notify` scheduler,
  `resource` for async data, `Router` with params, wildcards, query strings, layouts and history,
  `link`, the `App` bootstrap, `Theme` and basic UI primitives.
- `text_input(signal)`: single-line input with two-way binding, selection, clipboard, IME, password mode, `on_submit`.
- `animation`: `Spring`, `Tween`, easing functions, `FrameClock`.
- `paint::FrameImages`: paint CPU-rendered pixels; reuses images whose key is unchanged and frees stale GPU textures (`drop_image`) automatically. `PixelBuffer`, `paint::key`, `FloatKey`.
- `App::app_id(...)`: Wayland `app_id` / X11 `WM_CLASS`, so Linux launchers match the window to its `.desktop` entry.
- Examples: `counter`, `showcase`. Headless GPUI integration tests.
