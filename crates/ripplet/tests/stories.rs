//! Ripplet's own stories, and the check itself.

use gpui::TestAppContext;
use ripplet::prelude::*;
use ripplet::story::{Story, gallery};
use ripplet::testing::{check_layout, check_stories, click, exists, mount_app};

#[allow(dead_code)]
#[path = "../examples/stories.rs"]
mod examples;

#[gpui::test]
fn ripplets_own_components_are_sound(cx: &mut TestAppContext) {
    let problems = check_stories(cx, examples::stories());
    assert!(problems.is_empty(), "{problems:#?}");
}

#[gpui::test]
fn the_check_finds_what_is_wrong(cx: &mut TestAppContext) {
    let wide = Story::new("Wide", || component(|| |_, _| div().w(px(700.)).h(px(20.)).flex_none()));
    let unnamed = Story::new("Unnamed", || {
        component(|| |_, _| div().id("x").size(px(20.)).role(gpui::Role::Button).on_click(|_, _, _| {}))
    });
    let empty = Story::new("Empty", || component(|| |_, _| div()));
    let fine = Story::new("Fine", || component(|| |_, _| div().w(px(700.)).h(px(20.)))).narrowest(800.);
    let problems = check_stories(cx, vec![wide, unnamed, empty, fine]);
    let of = |story: &str| problems.iter().filter(|p| p.story == story).count();
    assert!(of("Wide") >= 6 && of("Unnamed") >= 6 && of("Empty") >= 6, "{problems:#?}");
    assert_eq!(of("Fine"), 0, "{problems:#?}");
    assert!(problems[0].to_string().starts_with("Wide (Dark): `story` reaches"), "{}", problems[0]);
}

#[gpui::test]
fn the_gallery_shows_each_story_every_way(cx: &mut TestAppContext) {
    let cx = mount_app(cx, || gallery(examples::stories()));
    assert!(exists(cx, "story") && exists(cx, "save"));
    for switch in ["gallery-narrow", "gallery-rtl", "gallery-still"] {
        click(cx, switch);
        assert!(exists(cx, "save"), "{switch}");
    }
    assert!(ripplet::reduced_motion() && ripplet::i18n::is_rtl());
    click(cx, "gallery-rtl");
    assert!(!ripplet::i18n::is_rtl());
    let problems = check_layout(cx, &[(980., 680.)], &["gallery-theme", "gallery-still", "story"]);
    assert!(problems.is_empty(), "{problems:#?}");
}
