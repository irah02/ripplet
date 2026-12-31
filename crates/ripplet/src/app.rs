//! Application bootstrap (the `create-next-app` / `render(<App/>)` part).

use std::path::PathBuf;

use futures::StreamExt;
use gpui::{AppContext, Bounds, SharedString, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use gpui::{Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled, div};

use crate::component::{Component, Mounted};
use crate::ui::Theme;

/// Opens a window running a root component.
///
/// Not [`gpui::App`], which is what `cx: &mut gpui::App` is: this one says how
/// the app starts, that one is the running app. The prelude has this one, so
/// write GPUI's with its `gpui::`.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn app_root() -> Component {
/// #     component(|| move |_, _| div())
/// # }
/// # fn main() {
/// ripplet::App::new("My app").size(900., 640.).run(|| app_root());
/// # }
/// ```
pub struct App {
    title: SharedString,
    width: f32,
    height: f32,
    theme: Theme,
    quit_on_close: bool,
    app_id: Option<String>,
    version: Option<String>,
    fonts: Vec<&'static [u8]>,
    font_family: Option<SharedString>,
    devtools: bool,
    perf_hud: bool,
    automation: bool,
    flight_recorder: bool,
    #[cfg(feature = "persist")]
    remember_window: bool,
    // AssertUnwindSafe: the builder is plain configuration; keeps `App`
    // UnwindSafe as it was in 1.0.
    assets: Option<std::panic::AssertUnwindSafe<Box<dyn gpui::AssetSource>>>,
    hooks: std::panic::AssertUnwindSafe<Hooks>,
}

/// What extensions (such as component-library adapters) add to an app.
#[derive(Default)]
struct Hooks {
    on_start: Vec<OnStart>,
    wrap_windows: Option<WrapWindow>,
    extra_assets: Vec<Box<dyn gpui::AssetSource>>,
    on_open_files: Option<OnOpenFiles>,
}

type OnOpenFiles = Box<dyn Fn(Vec<PathBuf>) + Send + Sync>;
type OnStart = Box<dyn FnOnce(&Theme, &mut gpui::App) + Send + Sync>;
type WrapWindow =
    std::sync::Arc<dyn Fn(gpui::AnyView, &mut gpui::Window, &mut gpui::App) -> gpui::AnyView + Send + Sync>;

impl App {
    /// An app whose first window is titled `title`. Configure it with the
    /// builder methods, then call [`run`](Self::run).
    pub fn new(title: impl Into<SharedString>) -> Self {
        let env = std::env::var_os("RIPPLET_DEVTOOLS");
        App {
            title: title.into(),
            width: 960.0,
            height: 640.0,
            theme: Theme::dark(),
            quit_on_close: true,
            app_id: None,
            version: None,
            fonts: Vec::new(),
            font_family: None,
            devtools: env.as_ref().is_some_and(|v| v != "0"),
            perf_hud: env.as_ref().is_some_and(|v| v == "perf"),
            automation: false,
            flight_recorder: false,
            #[cfg(feature = "persist")]
            remember_window: false,
            assets: None,
            hooks: Default::default(),
        }
    }

    /// Enables devtools: Ctrl+Shift+D (Cmd+Shift+D on macOS) toggles a
    /// panel of reactive-node counts and component render stats. Also on
    /// when the app runs with `RIPPLET_DEVTOOLS=1`. See [`crate::devtools`].
    pub fn devtools(mut self, on: bool) -> Self {
        self.devtools = on;
        self
    }

    /// Shows the frame-time performance HUD over every window and enables
    /// devtools. Also on when the app runs with `RIPPLET_DEVTOOLS=perf`; the
    /// `devtools.perf_hud` command toggles it at runtime and
    /// [`devtools::perf_hud`](crate::devtools::perf_hud) does the same from
    /// code. See [`crate::devtools`].
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # fn app_root() -> Component {
    /// #     component(|| move |_, _| div())
    /// # }
    /// # fn main() {
    /// ripplet::App::new("My app").perf_hud(true).run(app_root);
    /// # }
    /// ```
    pub fn perf_hud(mut self, on: bool) -> Self {
        self.perf_hud = on;
        self
    }

    /// Lets scripts and AI agents drive the app through its commands, when
    /// it's started with `--mcp`, `--json` or `--run <command>`. See
    /// [`crate::automation`]. Off by default: an app opts in.
    pub fn automation(mut self, on: bool) -> Self {
        self.automation = on;
        self
    }

    /// Keeps the last commands and tracked signals, and saves them when the
    /// app panics or on the "Save recording" command, to replay as a test.
    /// Off by default, as recordings hold what the user did and typed. See
    /// [`crate::recorder`].
    pub fn flight_recorder(mut self, on: bool) -> Self {
        self.flight_recorder = on;
        self
    }

    /// The app's own assets (images, SVGs) for GPUI to load by path.
    /// Ripplet's [icons](crate::icons) are always available as well.
    pub fn assets(mut self, source: impl gpui::AssetSource) -> Self {
        self.assets = Some(std::panic::AssertUnwindSafe(Box::new(source)));
        self
    }

    /// Runs `f` with the files the system asks a running app to open. On
    /// macOS that is every file opened from Finder, dropped on the Dock icon
    /// or chosen with "Open With", also the one the app is started with: an
    /// app that opens files needs this there. Linux and Windows start the app
    /// again with the files as arguments (`std::env::args_os`).
    ///
    /// It runs once the first window is open, on the UI thread.
    ///
    /// ```no_run
    /// # use ripplet::prelude::*;
    /// # fn app_root() -> Component {
    /// #     component(|| move |_, _| div())
    /// # }
    /// # fn main() {
    /// ripplet::App::new("Viewer")
    ///     .on_open_files(|files| {
    ///         for file in files {
    ///             ripplet::command::trigger("file.open", Args::new().with("path", file));
    ///         }
    ///     })
    ///     .run(app_root);
    /// # }
    /// ```
    pub fn on_open_files(mut self, f: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) -> Self {
        self.hooks.on_open_files = Some(Box::new(f));
        self
    }

    /// Runs `f` once GPUI has started, after Ripplet's own setup and before
    /// the first window opens, with the app's theme. For libraries that need
    /// initialising, such as `gpui_component::init`. Calls run in order.
    pub fn on_start(mut self, f: impl FnOnce(&Theme, &mut gpui::App) + Send + Sync + 'static) -> Self {
        self.hooks.on_start.push(Box::new(f));
        self
    }

    /// Wraps every window's root view (Ripplet's, holding the app) in the
    /// view `wrap` returns: for component libraries whose windows need their
    /// own root, such as gpui-component's `Root`. A later call replaces an
    /// earlier one.
    pub fn wrap_windows(
        mut self,
        wrap: impl Fn(gpui::AnyView, &mut gpui::Window, &mut gpui::App) -> gpui::AnyView + Send + Sync + 'static,
    ) -> Self {
        self.hooks.wrap_windows = Some(std::sync::Arc::new(wrap));
        self
    }

    /// Another asset source, searched after the app's own [`assets`](Self::assets)
    /// (and after earlier extra sources): for a library's icons.
    pub fn extra_assets(mut self, source: impl gpui::AssetSource) -> Self {
        self.hooks.extra_assets.push(Box::new(source));
        self
    }

    /// The first window's size in logical pixels (default 960 × 640).
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Opens the first window where it was when the app was last closed, with
    /// the size it had; see [`NewWindow::remember`]. Its key is `"main"`.
    #[cfg(feature = "persist")]
    pub fn remember_window(mut self) -> Self {
        self.remember_window = true;
        self
    }

    /// The theme every window provides to its components (default [`Theme::dark`]).
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Whether closing the last window quits the app (default `true`).
    pub fn quit_on_close(mut self, quit: bool) -> Self {
        self.quit_on_close = quit;
        self
    }

    /// Embeds a font (TTF/OTF bytes) and makes its family available to
    /// `.font_family("…")`, like `next/font`. Fonts ship inside the binary:
    /// `.font(include_bytes!("../assets/Inter.ttf"))`.
    pub fn font(mut self, bytes: &'static [u8]) -> Self {
        self.fonts.push(bytes);
        self
    }

    /// The window's default font family, inherited by all text. Defaults to
    /// the platform UI font; on Linux, the first installed of a few common
    /// UI families (Inter, Noto Sans, Cantarell, Ubuntu, DejaVu Sans…).
    pub fn font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    /// The desktop application id (Wayland `app_id` / X11 `WM_CLASS`), for
    /// example `"dev.ripplet.SolarExplorer"`. Linux launchers use it to match the
    /// window to its `.desktop` entry, so the dock shows the right name and icon.
    /// Name the `.desktop` file after it, or set `StartupWMClass` to it.
    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    /// The app's version, usually `env!("CARGO_PKG_VERSION")`. Programs that
    /// drive the app over MCP are told it.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Starts GPUI, installs Ripplet and mounts `root()` in a window. Never
    /// returns on desktop platforms.
    ///
    /// Call it before starting threads of your own, or make sure they don't
    /// read or change environment variables until the window is open: on
    /// Linux with several graphics cards, this sets the variables that choose
    /// the one your display is on, and that isn't safe while another thread
    /// reads them. Code to run once the app is up goes in
    /// [`on_start`](Self::on_start).
    pub fn run(self, root: impl FnOnce() -> Component + 'static) {
        let App {
            title,
            width,
            height,
            theme,
            quit_on_close,
            app_id,
            version,
            fonts,
            font_family,
            devtools,
            perf_hud,
            automation,
            flight_recorder,
            #[cfg(feature = "persist")]
            remember_window,
            assets,
            hooks: std::panic::AssertUnwindSafe(hooks),
        } = self;
        let Hooks { on_start, wrap_windows, extra_assets, on_open_files } = hooks;
        APP_VERSION.with(|v| *v.borrow_mut() = version);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        prefer_display_gpu();
        let sources: Vec<Box<dyn gpui::AssetSource>> =
            assets.map(|a| a.0).into_iter().chain(extra_assets).collect();
        let automation = match automation {
            true => match crate::automation::Options::from_args(text_args()) {
                Ok(options) => Some(options),
                Err(e) => {
                    eprintln!("ripplet: {e}");
                    std::process::exit(2);
                }
            },
            false => None,
        };
        if devtools || perf_hud {
            crate::devtools::enable();
            crate::devtools::perf_hud(perf_hud);
        }
        set_app_name(app_id.as_deref().unwrap_or(&title));
        #[cfg(feature = "persist")]
        crate::persist::set_default_location(app_id.as_deref().unwrap_or(&title));
        let application = gpui_platform::application().with_assets(crate::icons::Assets(sources));
        // They can come before there is a window: they wait here for it.
        let opened = on_open_files.map(|f| {
            let (send, receive) = futures::channel::mpsc::unbounded::<Vec<String>>();
            application.on_open_urls(move |urls| {
                let _ = send.unbounded_send(urls);
            });
            (f, receive)
        });
        application.run(move |cx: &mut gpui::App| {
            // Names the app in notifications (and Windows' taskbar grouping).
            cx.set_app_identity(app_id.as_deref().unwrap_or(&title), &title);
            crate::init(cx);
            if !fonts.is_empty()
                && let Err(e) =
                    cx.text_system().add_fonts(fonts.into_iter().map(std::borrow::Cow::Borrowed).collect())
            {
                eprintln!("ripplet: failed to load fonts: {e}");
            }
            if quit_on_close {
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
            }
            if flight_recorder {
                crate::recorder::install();
            }
            for f in on_start {
                f(&theme, cx);
            }
            let font_family = font_family.or_else(|| default_font_family(cx));
            WINDOW_DEFAULTS.with(|d| {
                *d.borrow_mut() = Some(WindowDefaults { theme, font_family, app_id, wrap: wrap_windows })
            });
            let window = NewWindow::new(title).size(width, height);
            #[cfg(feature = "persist")]
            let window = if remember_window { window.remember("main") } else { window };
            let opening = open_window(cx, window, root);
            cx.spawn(async move |_| {
                if opening.await.is_err() {
                    // Nothing to see and nothing to close: don't run on unseen.
                    std::process::exit(1);
                }
            })
            .detach();
            cx.activate(true);
            #[cfg(unix)]
            crate::exit::on_signals(cx);
            if let Some((f, mut receive)) = opened {
                cx.spawn(async move |_| {
                    while let Some(urls) = receive.next().await {
                        let files: Vec<PathBuf> = urls.iter().filter_map(|u| file_path(u)).collect();
                        if !files.is_empty() {
                            ripplet_reactive::batch(|| f(files));
                        }
                    }
                })
                .detach();
            }
            if let Some(options) = automation {
                crate::automation::start(cx, options);
            }
        });
    }
}

/// The arguments that are text. One that isn't is a file's name, not an option.
fn text_args() -> impl Iterator<Item = String> {
    std::env::args_os().skip(1).filter_map(|a| a.into_string().ok())
}

/// The file a `file://` address names.
fn file_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest).as_bytes();
    let mut bytes = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        let hex = |at: usize| path.get(at).and_then(|b| (*b as char).to_digit(16));
        match (path[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => {
                bytes.push((a * 16 + b) as u8);
                i += 3;
            }
            (b, ..) => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    #[cfg(unix)]
    let path = PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes));
    #[cfg(not(unix))]
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    path.has_root().then_some(path)
}

/// What every window inherits from [`App`]: set once by [`App::run`].
#[derive(Clone)]
struct WindowDefaults {
    theme: Theme,
    font_family: Option<SharedString>,
    app_id: Option<String>,
    wrap: Option<WrapWindow>,
}

thread_local! {
    static WINDOW_DEFAULTS: std::cell::RefCell<Option<WindowDefaults>> = const { std::cell::RefCell::new(None) };
}

/// Set when Ripplet chose the graphics card through the environment.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
static GPU_CHOSEN: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// A command that starts another program, like [`std::process::Command::new`].
///
/// Use it for programs that show windows, such as `xdg-open`. On Linux,
/// Ripplet tells its own process which graphics card to use, through the
/// environment, and programs started otherwise inherit that.
///
/// ```no_run
/// # fn main() -> std::io::Result<()> {
/// ripplet::program("xdg-open").arg("report.pdf").spawn()?;
/// # Ok(())
/// # }
/// ```
pub fn program(name: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(name);
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if GPU_CHOSEN.get().is_some() {
        command.env_remove("VK_LOADER_DRIVERS_SELECT").env_remove("GPUI_DEVICE_ID");
    }
    command
}

/// A window to open with [`open_window`].
pub struct NewWindow {
    title: SharedString,
    width: f32,
    height: f32,
    min_size: Option<(f32, f32)>,
    theme: Option<Theme>,
    #[cfg(feature = "persist")]
    remember: Option<String>,
}

impl NewWindow {
    /// A window titled `title`, sized 640 × 480 unless [`size`](Self::size) says otherwise.
    pub fn new(title: impl Into<SharedString>) -> Self {
        NewWindow {
            title: title.into(),
            width: 640.0,
            height: 480.0,
            min_size: None,
            theme: None,
            #[cfg(feature = "persist")]
            remember: None,
        }
    }

    /// Initial size in logical pixels. Defaults to 640×480.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        (self.width, self.height) = (width, height);
        self
    }

    /// The smallest size the user can resize the window to.
    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.min_size = Some((width, height));
        self
    }

    /// Opens the window where it was when it was last open, with the size it
    /// had, maximized or full screen if it was; [`size`](Self::size) is for
    /// the first time. If that display is gone, or smaller now, the window is
    /// put where it can be reached.
    ///
    /// `key` tells the app's windows apart: `"settings"`. Several open under
    /// one key don't cover each other, and the last one changed counts. It is
    /// stored with the app's [persisted](crate::persist) state. On Wayland,
    /// the compositor alone decides where windows go, so there only the size
    /// and state come back.
    #[cfg(feature = "persist")]
    pub fn remember(mut self, key: impl Into<String>) -> Self {
        self.remember = Some(key.into());
        self
    }

    /// A theme for this window only. Defaults to the app's.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }
}

/// Opens another window running `root()`, from any event handler:
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # #[derive(Clone, Copy)]
/// # struct State;
/// # fn settings(_: State) -> Component {
/// #     component(|| move |_, _| div())
/// # }
/// # fn main() {
/// # let state = State;
/// ui::button("prefs", "Settings…", Variant::Ghost).on_click(move |_, _, cx| {
///     ripplet::open_window(cx, NewWindow::new("Settings").size(480., 360.), move || settings(state));
/// });
/// # }
/// ```
///
/// The window gets the app's theme, font, toasts and focus handling. It
/// does not inherit context from the component that opened it: pass the
/// state it needs into `root` (Ripplet state is `Copy`). Closing it
/// disposes everything it created. A component inside it can close it
/// with `window.remove_window()`, and code outside it with the handle that
/// awaiting the result gives.
pub fn open_window(
    cx: &mut gpui::App,
    new: NewWindow,
    root: impl FnOnce() -> Component + 'static,
) -> OpeningWindow {
    let defaults = WINDOW_DEFAULTS.with(|d| d.borrow().clone()).unwrap_or(WindowDefaults {
        theme: Theme::dark(),
        font_family: None,
        app_id: None,
        wrap: None,
    });
    #[cfg(feature = "persist")]
    let remember = new.remember;
    let NewWindow { title, width, height, min_size, theme, .. } = new;
    let theme = theme.unwrap_or(defaults.theme);
    let font_family = defaults.font_family;
    let wrap = defaults.wrap;
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let min_size = min_size.map(|(w, h)| size(px(w), px(h)));
    let (bounds, display_id) = (WindowBounds::Windowed(bounds), None);
    #[cfg(feature = "persist")]
    let (bounds, display_id, keeper) =
        match remember.map(|key| crate::remember::opening(&key, size(px(width), px(height)), min_size, cx)) {
            Some(opening) => (opening.bounds, opening.display, Some(opening.keeper)),
            None => (bounds, display_id, None),
        };
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id,
        window_min_size: min_size,
        titlebar: Some(TitlebarOptions { title: Some(title), ..Default::default() }),
        app_id: defaults.app_id,
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let shell = shell(theme, font_family, root, window, cx);
        #[cfg(feature = "persist")]
        if let Some(keeper) = keeper {
            shell.update(cx, |_, cx| keeper.watch(window, cx));
        }
        let view: gpui::AnyView = match &wrap {
            Some(wrap) => wrap(shell.into(), window, cx),
            None => shell.into(),
        };
        cx.new(|_| Frame(view))
    });
    let (tell, result) = futures::channel::oneshot::channel();
    cx.spawn(async move |cx| {
        let opened = opened.await.map(gpui::AnyWindowHandle::from).map_err(|why| format!("{why:#}"));
        if let Err(why) = &opened {
            eprintln!("The window couldn't be opened: {why}");
        }
        // Nobody waits for the answer: tell the user.
        if let Err(Err(_)) = tell.send(opened) {
            cx.update(|_| _ = crate::overlay::toast::error("The window couldn't be opened"));
        }
    })
    .detach();
    OpeningWindow(result)
}

/// A window on its way, from [`open_window`]. Await it for the window, or for
/// why it couldn't be opened; drop it to have the user told of an error in a
/// toast. The window opens either way.
pub struct OpeningWindow(futures::channel::oneshot::Receiver<Result<gpui::AnyWindowHandle, String>>);

impl std::future::Future for OpeningWindow {
    type Output = Result<gpui::AnyWindowHandle, String>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context,
    ) -> std::task::Poll<Self::Output> {
        std::pin::Pin::new(&mut self.0)
            .poll(cx)
            .map(|r| r.unwrap_or_else(|_| Err("the app is quitting".into())))
    }
}

/// A window's shell around `root()`, in a scope that provides the theme.
pub(crate) fn shell(
    theme: Theme,
    font_family: Option<SharedString>,
    root: impl FnOnce() -> Component,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Entity<Shell> {
    let (theme_root, (root, size)) = ripplet_reactive::Root::new(|| {
        ripplet_reactive::provide_context(theme);
        crate::here::provide(window);
        let size = ripplet_reactive::signal((0., 0.));
        ripplet_reactive::provide_context(WindowSize(size));
        (root(), size)
    });
    let shell = cx.new(|cx| Shell::new(root, font_family, window, cx));
    shell.update(cx, |shell, _| shell.size = Some(size));
    // Keep the theme scope alive as long as the window's root view.
    shell.update(cx, |shell, cx| shell.root.update(cx, |root, _| root.retain(theme_root)));
    shell
}

/// A window's root view: the shell, or what an extension wrapped it in.
struct Frame(gpui::AnyView);

impl Render for Frame {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

/// The window's root view: the app plus the overlay layer (toasts) above it.
pub(crate) struct Shell {
    pub(crate) root: Entity<Mounted>,
    toaster: Entity<Mounted>,
    announcer: Entity<Mounted>,
    devtools: Option<Entity<Mounted>>,
    /// Keeps the window's key dispatch path rooted here while nothing else
    /// has focus, so Tab and shortcuts work from the first key press.
    focus: gpui::FocusHandle,
    font_family: Option<SharedString>,
    /// This window's [`window_size`].
    size: Option<ripplet_reactive::Signal<(f32, f32)>>,
}

impl Shell {
    pub(crate) fn new(
        root: Component,
        font_family: Option<SharedString>,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let toaster = crate::overlay::toaster();
        crate::here::activated(window);
        cx.observe_window_activation(window, |_, window, _| {
            if window.is_window_active() {
                crate::here::activated(window);
            }
        })
        .detach();
        let focus = cx.focus_handle();
        let shell = Shell {
            root: cx.new(|cx| Mounted::from_component(root, window, cx)),
            toaster: cx.new(|cx| Mounted::from_component(toaster, window, cx)),
            announcer: cx.new(|cx| Mounted::from_component(crate::announce::announcer(), window, cx)),
            devtools: crate::devtools::is_enabled()
                .then(|| cx.new(|cx| Mounted::from_component(crate::devtools::panel(), window, cx))),
            focus: focus.clone(),
            font_family,
            size: None,
        };
        // Don't steal focus from an `autofocus` input created above.
        if window.focused(cx).is_none() {
            window.focus(&focus, cx);
        }
        shell
    }
}

/// Context: the size of the window a component is in.
#[derive(Clone, Copy)]
struct WindowSize(ripplet_reactive::Signal<(f32, f32)>);

thread_local! {
    /// The active window's size, for reads outside any window's components
    /// (event handlers, commands).
    static WINDOW_SIZE: std::cell::Cell<Option<ripplet_reactive::Signal<(f32, f32)>>> =
        const { std::cell::Cell::new(None) };
}

fn window_size_signal() -> ripplet_reactive::Signal<(f32, f32)> {
    WINDOW_SIZE.with(|w| match w.get() {
        Some(s) => s,
        None => {
            let (root, s) = ripplet_reactive::Root::new(|| ripplet_reactive::signal((0., 0.)));
            std::mem::forget(root); // app-lifetime
            w.set(Some(s));
            s
        }
    })
}

/// The content size in logical pixels of the window this component is in
/// (outside a component, e.g. in a command: of the active window), tracked: a component
/// that reads it re-renders when the window is resized, e.g. to choose how
/// many columns a grid has. `(0, 0)` before the first frame.
///
/// ```no_run
/// # use ripplet::prelude::*;
/// # fn main() {
/// let columns = component(|| move |_, _| {
///     let (width, _) = window_size();
///     let n = if width > 1100. { 4 } else if width > 800. { 3 } else { 2 };
///     div().grid().grid_cols(n)
/// });
/// # }
/// ```
pub fn window_size() -> (f32, f32) {
    match ripplet_reactive::use_context::<WindowSize>() {
        Some(WindowSize(size)) => size.get(),
        None => window_size_signal().get(),
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let _frame = crate::devtools::frame();
        let viewport = window.viewport_size();
        let size = (f32::from(viewport.width), f32::from(viewport.height));
        if let Some(own) = self.size
            && own.get_untracked() != size
        {
            own.set(size);
        }
        let shared = window_size_signal();
        let current = shared.get_untracked();
        // Only the active window writes it: two windows taking turns would
        // re-render whatever reads it forever.
        if current != size && (self.size.is_none() || window.is_window_active() || current == (0., 0.)) {
            shared.set(size);
        }
        FIRST_RENDER.with(|f| f.set(true));
        let root = div().track_focus(&self.focus);
        let root = match &self.font_family {
            Some(family) => root.font_family(family.clone()),
            None => root,
        };
        crate::focus::tab_navigation(root)
            .on_action(crate::app_menu::run_menu_item)
            .size_full()
            .relative()
            .child(self.root.clone())
            .child(self.toaster.clone().cached(crate::overlay::fill_overlay()))
            .child(self.announcer.clone())
            .children(self.devtools.clone())
    }
}

/// On Linux GPUI's system UI font often doesn't resolve; pick an installed
/// UI family instead. Elsewhere, keep the platform font.
pub(crate) fn default_font_family(cx: &gpui::App) -> Option<SharedString> {
    if !cfg!(any(target_os = "linux", target_os = "freebsd")) {
        return None;
    }
    const CANDIDATES: &[&str] = &[
        "Inter",
        "Noto Sans",
        "Cantarell",
        "Ubuntu",
        "DejaVu Sans",
        "Liberation Sans",
        "Roboto",
        "Open Sans",
    ];
    let installed = cx.text_system().all_font_names();
    CANDIDATES.iter().find(|c| installed.iter().any(|f| f == *c)).map(|c| SharedString::from(*c))
}

thread_local! {
    static APP_NAME: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static APP_VERSION: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    static FIRST_RENDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a window has rendered yet.
pub(crate) fn has_rendered() -> bool {
    FIRST_RENDER.with(|f| f.get())
}

pub(crate) fn app_name() -> Option<String> {
    APP_NAME.with(|n| n.borrow().clone())
}

/// What [`App::version`] said.
pub(crate) fn app_version() -> Option<String> {
    APP_VERSION.with(|v| v.borrow().clone())
}

fn set_app_name(name: &str) {
    APP_NAME.with(|n| *n.borrow_mut() = Some(name.to_string()));
}

/// The per-user data folder for `app` (an app id or name), per platform
/// conventions: `$XDG_DATA_HOME/<app>` (`~/.local/share/<app>`) on Linux,
/// `~/Library/Application Support/<app>` on macOS, `%APPDATA%\<app>` on Windows.
pub fn data_dir_for(app: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let app: String =
        app.chars().map(|c| if c.is_alphanumeric() || "._-".contains(c) { c } else { '-' }).collect();
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share")))
    }?;
    Some(base.join(app))
}

/// The running app's data folder (see [`data_dir_for`]), named after its
/// [`App::app_id`] or title, created if missing. Put databases, caches and
/// downloads here. `None` before [`App::run`] or if no home folder is known.
pub fn app_data_dir() -> Option<std::path::PathBuf> {
    let name = APP_NAME.with(|n| n.borrow().clone())?;
    let dir = data_dir_for(&name)?;
    crate::private::folder(&dir).ok()?;
    Some(dir)
}

/// On hybrid-graphics Linux machines (an integrated GPU driving the
/// displays plus a discrete NVIDIA or AMD card), renders on the GPU that
/// drives the displays.
///
/// GPUI ranks discrete GPUs first unless it can tell which GPU the
/// compositor uses, which it often can't. On a laptop that means waking the
/// discrete card from its power-saving sleep (over a second at startup),
/// loading its driver (hundreds of MB), copying every frame across to the
/// display GPU, and draining the battery. A UI app gains nothing from it,
/// so Ripplet hides the other GPUs' Vulkan drivers from GPUI, which keeps
/// the discrete card asleep.
///
/// Nothing changes when the user chose already (`GPUI_DEVICE_ID`,
/// `VK_LOADER_DRIVERS_SELECT`, `VK_ICD_FILENAMES` or `VK_DRIVER_FILES` is
/// set), with `RIPPLET_GPU=any`, or when the display GPU is the only one or
/// isn't Intel or AMD.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn prefer_display_gpu() {
    const USER_CHOICES: &[&str] =
        &["GPUI_DEVICE_ID", "VK_LOADER_DRIVERS_SELECT", "VK_ICD_FILENAMES", "VK_DRIVER_FILES"];
    if USER_CHOICES.iter().any(|k| std::env::var_os(k).is_some())
        || std::env::var("RIPPLET_GPU").is_ok_and(|v| v == "any")
    {
        return;
    }
    let Some(choice) = display_gpu_choice(std::path::Path::new("/sys/class/drm")) else { return };
    // Only hide the other drivers when the display GPU's own one is installed.
    let needle = choice.driver_glob.trim_matches('*');
    let installed = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains(needle));
    if !installed {
        return;
    }
    // SAFETY: called at the start of `App::run`, before GPUI starts its
    // threads. `App::run` tells callers not to use the environment on
    // threads of their own meanwhile.
    unsafe {
        std::env::set_var("VK_LOADER_DRIVERS_SELECT", choice.driver_glob);
        std::env::set_var("GPUI_DEVICE_ID", format!("{:#06x}", choice.device));
    }
    let _ = GPU_CHOSEN.set(());
}

#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GpuChoice {
    pub(crate) device: u32,
    pub(crate) driver_glob: &'static str,
}

/// Reads `<drm>/card*/device/{vendor,device,boot_vga}`: when there is more
/// than one GPU and the boot (display) GPU is Intel or AMD, returns its
/// device id and a Vulkan loader glob matching only its driver.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub(crate) fn display_gpu_choice(drm: &std::path::Path) -> Option<GpuChoice> {
    let read_hex = |path: std::path::PathBuf| -> Option<u32> {
        let text = std::fs::read_to_string(path).ok()?;
        u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
    };
    let mut gpus = Vec::new();
    for entry in std::fs::read_dir(drm).ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // card0, card1…, not connectors like card0-DP-1.
        if !name.strip_prefix("card").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let dev = entry.path().join("device");
        let (Some(vendor), Some(device)) = (read_hex(dev.join("vendor")), read_hex(dev.join("device")))
        else {
            continue;
        };
        let boot = read_hex(dev.join("boot_vga")) == Some(1);
        if !gpus.iter().any(|&(v, d, _)| (v, d) == (vendor, device)) {
            gpus.push((vendor, device, boot));
        }
    }
    if gpus.len() < 2 {
        return None;
    }
    let &(vendor, device, _) = gpus.iter().find(|g| g.2)?;
    let driver_glob = match vendor {
        0x8086 => "*intel*",
        0x1002 => "*radeon*",
        _ => return None,
    };
    Some(GpuChoice { device, driver_glob })
}

#[cfg(test)]
mod gpu_tests {
    use super::{GpuChoice, display_gpu_choice};

    fn card(root: &std::path::Path, name: &str, vendor: &str, device: &str, boot: Option<&str>) {
        let dev = root.join(name).join("device");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("vendor"), format!("{vendor}\n")).unwrap();
        std::fs::write(dev.join("device"), format!("{device}\n")).unwrap();
        if let Some(boot) = boot {
            std::fs::write(dev.join("boot_vga"), format!("{boot}\n")).unwrap();
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ripplet-gpu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hybrid_laptops_render_on_the_display_gpu() {
        let drm = temp("hybrid");
        card(&drm, "card0", "0x10de", "0x2520", Some("0"));
        card(&drm, "card1", "0x8086", "0x9a68", Some("1"));
        std::fs::create_dir_all(drm.join("card1-eDP-1")).unwrap();
        assert_eq!(display_gpu_choice(&drm), Some(GpuChoice { device: 0x9a68, driver_glob: "*intel*" }));
        card(&drm, "card1", "0x1002", "0x1638", Some("1"));
        assert_eq!(display_gpu_choice(&drm), Some(GpuChoice { device: 0x1638, driver_glob: "*radeon*" }));
    }

    #[test]
    fn single_gpus_and_discrete_displays_are_left_alone() {
        let drm = temp("single");
        card(&drm, "card0", "0x8086", "0x9a68", Some("1"));
        assert_eq!(display_gpu_choice(&drm), None, "only one GPU");
        card(&drm, "card1", "0x10de", "0x2520", Some("0"));
        card(&drm, "card0", "0x8086", "0x9a68", Some("0"));
        card(&drm, "card1", "0x10de", "0x2520", Some("1"));
        assert_eq!(display_gpu_choice(&drm), None, "the display GPU is NVIDIA");
        assert_eq!(display_gpu_choice(&drm.join("missing")), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_address_gives_its_path() {
        let path = |url| file_path(url).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            path("file:///Users/a/My%20file%20%E2%82%AC.pdf").as_deref(),
            Some("/Users/a/My file €.pdf")
        );
        assert_eq!(path("file://localhost/a/100%.pdf").as_deref(), Some("/a/100%.pdf"));
        assert_eq!((path("https://example.org/a.pdf"), path("file://")), (None, None));
    }
}
