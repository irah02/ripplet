//! The code in the book, compiled as doc tests.

macro_rules! chapters {
    ($($name:ident $file:literal)*) => {
        $(#[doc = include_str!(concat!("../../../docs/book/src/", $file, ".md"))]
        mod $name {})*
    };
}

chapters! {
    accessibility "accessibility"
    animation_and_painting "animation-and-painting"
    app_shell "app-shell"
    async_data "async"
    automation "automation"
    commands "commands"
    components "components"
    context "context"
    drag_and_drop "drag-and-drop"
    editors "editors"
    embedding "embedding"
    forms "forms"
    inspector "inspector"
    introduction "introduction"
    languages "languages"
    lists "lists"
    packaging "packaging"
    panels_and_layout "panels-and-layout"
    performance "performance"
    persistence "persistence"
    plugins "plugins"
    pro_controls "pro-controls"
    quick_start "quick-start"
    reactivity "reactivity"
    routing "routing"
    shortcuts_and_overlays "shortcuts-and-overlays"
    stores "stores"
    testing "testing"
    unsaved_work "unsaved-work"
}
