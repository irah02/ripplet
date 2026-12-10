//! Application bootstrap (the `create-next-app` / `render(<App/>)` part).

use gpui::{
    AppContext, Bounds, SharedString, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

use gpui::{Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled, div};

use crate::component::{Component, Mounted};
use crate::ui::Theme;

/// Opens a window running a root component.
///
/// ```ignore
/// ripplet::App::new("My app").size(900., 640.).run(|| app_root());
/// ```
pub struct App {
    title: SharedString,
    width: f32,
    height: f32,
    theme: Theme,
    quit_on_close: bool,
    app_id: Option<String>,
    fonts: Vec<&'static [u8]>,
}

impl App {
    pub fn new(title: impl Into<SharedString>) -> Self {
        App {
            title: title.into(),
            width: 960.0,
            height: 640.0,
            theme: Theme::dark(),
            quit_on_close: true,
            app_id: None,
            fonts: Vec::new(),
        }
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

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

    /// The desktop application id (Wayland `app_id` / X11 `WM_CLASS`), for
    /// example `"dev.ripplet.SolarExplorer"`. Linux launchers use it to match the
    /// window to its `.desktop` entry, so the dock shows the right name and icon.
    /// Name the `.desktop` file after it, or set `StartupWMClass` to it.
    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }

    /// Starts GPUI, installs Ripplet and mounts `root()` in a window. Never
    /// returns on desktop platforms.
    pub fn run(self, root: impl FnOnce() -> Component + 'static) {
        let App { title, width, height, theme, quit_on_close, app_id, fonts } = self;
        #[cfg(feature = "persist")]
        crate::persist::set_default_location(app_id.as_deref().unwrap_or(&title));
        gpui_platform::application().run(move |cx: &mut gpui::App| {
            crate::init(cx);
            if !fonts.is_empty()
                && let Err(e) =
                    cx.text_system().add_fonts(fonts.into_iter().map(std::borrow::Cow::Borrowed).collect())
            {
                eprintln!("ripplet: failed to load fonts: {e}");
            }
            #[cfg(feature = "persist")]
            cx.on_app_quit(|_| {
                crate::persist::flush();
                async {}
            })
            .detach();
            if quit_on_close {
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
            }
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some(title), ..Default::default() }),
                app_id,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                // The app-level root provides the theme to every component.
                let (theme_root, root) = ripplet_reactive::Root::new(|| {
                    ripplet_reactive::provide_context(theme);
                    root()
                });
                let shell = cx.new(|cx| Shell::new(root, window, cx));
                // Keep the theme scope alive as long as the window's root view.
                shell.update(cx, |shell, cx| shell.root.update(cx, |root, _| root.retain(theme_root)));
                shell
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    }
}

/// The window's root view: the app plus the overlay layer (toasts) above it.
pub(crate) struct Shell {
    pub(crate) root: Entity<Mounted>,
    toaster: Entity<Mounted>,
    /// Keeps the window's key dispatch path rooted here while nothing else
    /// has focus, so Tab and shortcuts work from the first key press.
    focus: gpui::FocusHandle,
}

impl Shell {
    pub(crate) fn new(root: Component, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> Self {
        let toaster = crate::overlay::toaster();
        let focus = cx.focus_handle();
        let shell = Shell {
            root: cx.new(|cx| Mounted::from_component(root, window, cx)),
            toaster: cx.new(|cx| Mounted::from_component(toaster, window, cx)),
            focus: focus.clone(),
        };
        // Don't steal focus from an `autofocus` input created above.
        if window.focused(cx).is_none() {
            window.focus(&focus, cx);
        }
        shell
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        crate::focus::tab_navigation(div().track_focus(&self.focus))
            .size_full()
            .relative()
            .child(self.root.clone())
            .child(self.toaster.clone())
    }
}
