//! Examples of your components, to look at and to check: a [`Story`] shows one
//! in a typical state.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # use ripplet::story::{self, Story};
//! pub fn stories() -> Vec<Story> {
//!     vec![
//!         Story::new("Buttons", || {
//!             component(|| {
//!                 |_, _| ui::row().child(ui::button("save", "Save", Variant::Primary))
//!             })
//!         }),
//!         Story::new("Size", || {
//!             component(|| {
//!                 let size = signal(12.);
//!                 move |_, _| labelled("Size", slider("size", size, 8.0..=72.0))
//!             })
//!         }),
//!     ]
//! }
//!
//! // `cargo run --example stories`: all of them, in any theme and size.
//! fn main() {
//!     App::new("Stories").run(|| story::gallery(stories()));
//! }
//! ```
//!
//! [`testing::check_stories`](crate::testing::check_stories) goes through the
//! same list in a test, and looks at each in every theme, with large text, from
//! right to left and with little room.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Div, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use ripplet_reactive::{Signal, provide_context, signal, watch};

use crate::component::{Component, component};
use crate::controls::{checkbox, segmented};
use crate::ui::{self, Theme, Variant, use_theme};

/// A component in a typical state, under a name.
#[derive(Clone)]
pub struct Story {
    pub(crate) name: SharedString,
    pub(crate) make: Rc<dyn Fn() -> Component>,
    pub(crate) narrowest: f32,
}

impl Story {
    /// `make` is called each time the story is shown, so it starts afresh.
    pub fn new(name: impl Into<SharedString>, make: impl Fn() -> Component + 'static) -> Self {
        Story { name: name.into(), make: Rc::new(make), narrowest: 360. }
    }

    /// How little room it has to fit into, in pixels: 360 unless you say so.
    pub fn narrowest(mut self, width: f32) -> Self {
        self.narrowest = width;
        self
    }

    /// The story's name.
    pub fn name(&self) -> &SharedString {
        &self.name
    }
}

/// How a story is shown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Setting {
    pub theme: usize,
    pub size: f32,
}

type NamedTheme = (&'static str, fn() -> Theme);

pub(crate) const THEMES: [NamedTheme; 3] =
    [("Dark", Theme::dark), ("Light", Theme::light), ("Studio", Theme::studio)];

impl Setting {
    pub(crate) fn theme(self) -> Theme {
        let mut theme = THEMES[self.theme].1();
        theme.density *= self.size;
        theme
    }
}

/// `story`, made anew for each `setting`.
pub(crate) fn shown(story: &Story, setting: Setting) -> Component {
    let (make, name) = (story.make.clone(), story.name.clone());
    component(move || {
        provide_context(setting.theme());
        move |_: &mut Window, _: &mut App| make()
    })
    .key(SharedString::from(format!("{name} {setting:?}")))
}

/// What is chosen in the gallery.
#[derive(Clone, Copy)]
struct Choices {
    story: Signal<usize>,
    theme: Signal<usize>,
    size: Signal<u32>,
    narrow: Signal<bool>,
    rtl: Signal<bool>,
    still: Signal<bool>,
}

/// Every story, with a list to choose from, and switches for the theme, the
/// size, little room, the direction of writing and less motion.
#[track_caller]
pub fn gallery(stories: Vec<Story>) -> Component {
    component(move || {
        let chosen = Choices {
            story: signal(0),
            theme: signal(0),
            size: signal(100),
            narrow: signal(false),
            rtl: signal(crate::i18n::is_rtl()),
            still: signal(crate::reduced_motion()),
        };
        let stories = Rc::new(stories);
        let (ltr, rtl) = match crate::i18n::language() {
            own if chosen.rtl.get_untracked() => ("en".into(), own),
            own => (own, "ar".into()),
        };
        watch(
            move || chosen.rtl.get(),
            move |on, _| crate::i18n::set_language(if *on { &rtl } else { &ltr }),
            false,
        );
        let last = Cell::new(chosen.still.get_untracked());
        move |_: &mut Window, cx: &mut App| {
            let still = chosen.still.get();
            if last.replace(still) != still {
                cx.defer(move |cx| crate::set_reduced_motion(cx, still));
            }
            // Made anew for another theme, which is provided to all of it.
            let (theme, stories) = (chosen.theme.get(), stories.clone());
            component(move || {
                provide_context(THEMES[theme].1());
                move |_: &mut Window, _: &mut App| page(&stories, chosen)
            })
            .key(("gallery", theme))
        }
    })
}

fn page(stories: &[Story], chosen: Choices) -> Div {
    let t = use_theme();
    let setting = Setting { theme: chosen.theme.get(), size: chosen.size.get() as f32 / 100. };
    let at = chosen.story.get();
    let list = stories.iter().enumerate().map(|(i, story)| {
        let button = ui::button(("story", i), story.name.clone(), Variant::Ghost).justify_start();
        let button = button.aria_selected(i == at).on_click(move |_, _, _| chosen.story.set(i));
        if i == at { button.bg(t.accent.opacity(0.18)) } else { button }
    });
    let room = stories.get(at).map(|story| {
        let room = div().debug_selector(|| "story".into()).child(shown(story, setting));
        if chosen.narrow.get() { room.w(px(story.narrowest)).border_1().border_color(t.border) } else { room }
    });
    let themes = THEMES.iter().enumerate().map(|(i, (name, _))| (i, *name));
    let sizes = [(80u32, "80%"), (100, "100%"), (130, "130%"), (160, "160%")];
    ui::page()
        .child(
            ui::row()
                .flex_none()
                .flex_wrap()
                .gap_4()
                .p_3()
                .border_b_1()
                .border_color(t.border)
                .child(segmented("gallery-theme", chosen.theme, themes))
                .child(segmented("gallery-size", chosen.size, sizes))
                .child(checkbox("gallery-narrow", chosen.narrow, "Little room"))
                .child(checkbox("gallery-rtl", chosen.rtl, "Right to left"))
                .child(checkbox("gallery-still", chosen.still, "Less motion")),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("gallery-list")
                        .flex_none()
                        .w(px(180.))
                        .h_full()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .overflow_y_scroll()
                        .border_r_1()
                        .border_color(t.border)
                        .children(list),
                )
                .child(
                    div()
                        .id("gallery-stage")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .p_6()
                        .overflow_y_scroll()
                        .children(room),
                ),
        )
}
