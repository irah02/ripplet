//! Prism: a layered paint and image editor built on Ripplet.
//!
//! What it shows off:
//! - several documents in tabs, each with its own layers, selection, view
//!   and undo history;
//! - a tiled canvas composited on the CPU, where only changed tiles are
//!   re-rendered (`FrameImages::paint_in`) and panning/zooming re-renders none;
//! - pixel layers with blend modes, opacity and locks, non-destructive
//!   adjustment layers, selections that confine painting and filters, and
//!   filters previewed live off the UI thread;
//! - pro controls (colour picker, curves, gradient editor, scrubbable number
//!   fields), docked panel groups in resizable panes, Lucide icons;
//! - every action as a command: menus, shortcuts, the palette, and MCP tools
//!   so an AI agent can edit images (`prism --mcp`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod canvas;
mod commands;
mod dialogs;
mod doc;
mod format;
mod panels;
mod properties;

use canvas::{CanvasState, canvas_view, finish_thumbnails};
use dialogs::Dialog;
use doc::{Tool, Workspace};
use ripplet::gpui::FontWeight;
use ripplet::prelude::*;
use ripplet::ui::{Theme, Variant, button, icon_button};
use ripplet_prism::selection::Combine;

fn main() {
    let files = image_args(std::env::args().skip(1));
    App::new("Prism")
        .app_id("dev.ripplet.Prism")
        .size(1480., 920.)
        .theme(Theme::studio())
        .automation(true)
        .run(move || {
            component(move || {
                let ws = Workspace::new();
                let mut opened = false;
                for f in &files {
                    match commands::open_path(ws, std::path::Path::new(f)) {
                        Ok(_) => opened = true,
                        Err(e) => eprintln!("prism: {e}"),
                    }
                }
                if !opened {
                    ws.new_document(None, (1600, 1000), false);
                }
                move |_, _| app(ws)
            })
        });
}

/// The files to open: the arguments that aren't automation flags (or a
/// `--run` command and its JSON arguments).
fn image_args(args: impl Iterator<Item = String>) -> Vec<String> {
    let mut files = Vec::new();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        if arg == "--run" {
            args.next();
            if args.peek().is_some_and(|a| a.trim_start().starts_with('{')) {
                args.next();
            }
        } else if !arg.starts_with("--") {
            files.push(arg);
        }
    }
    files
}

/// Which tab each panel group shows.
#[derive(Clone, Copy)]
struct Panels {
    top: Signal<&'static str>,
    middle: Signal<&'static str>,
    bottom: Signal<&'static str>,
}

fn app(ws: Workspace) -> Component {
    component_with(move |_, cx| {
        let canvas = CanvasState::new();
        let dialog = signal(None::<Dialog>);
        dialogs::remember(ws);
        commands::register(ws, canvas, dialog);
        app_menus(cx, menus);
        let right = signal(376f32);
        let top_h = signal(300f32);
        let bottom_h = signal(280f32);
        let panels = Panels { top: signal("properties"), middle: signal("color"), bottom: signal("layers") };
        // Show the Properties panel when an adjustment layer is picked.
        effect(move || {
            if let Some(doc) = ws.doc()
                && doc.active_layer().is_some_and(|l| l.is_adjustment())
            {
                untrack(|| panels.top.set("properties"));
            }
        });
        move |_, _| {
            let t = use_theme();
            let center = div().size_full().flex().flex_col().min_w_0().child(document_tabs(ws)).child(
                div().flex_1().min_h_0().child(match ws.doc() {
                    Some(doc) => canvas_view(ws, doc, canvas).into_any_element(),
                    None => welcome().into_any_element(),
                }),
            );
            let side = split(
                "side-top",
                top_h,
                panel_top(ws, panels),
                split("side-bottom", bottom_h, panel_middle(ws, panels), panel_bottom(ws, panels))
                    .vertical()
                    .size_second()
                    .min(140.)
                    .reset_to(280.),
            )
            .vertical()
            .min(120.)
            .max(560.)
            .reset_to(300.);
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(t.background)
                .text_color(t.text)
                .text_size(t.scaled(14.))
                .child(title_bar(ws))
                .child(options_bar(ws, canvas))
                .child(
                    div().flex_1().min_h_0().flex().child(toolbar(ws)).child(
                        div().flex_1().min_w_0().child(
                            split(
                                "main",
                                right,
                                center,
                                div()
                                    .size_full()
                                    .flex()
                                    .border_l_1()
                                    .border_color(t.border)
                                    .child(rail(panels))
                                    .child(div().flex_1().min_w_0().child(side)),
                            )
                            .size_second()
                            .min(260.)
                            .max(560.)
                            .reset_to(376.),
                        ),
                    ),
                )
                .child(status_bar(ws))
                .child(dialogs::dialogs(ws, dialog))
                .child(command_palette())
                .child(finish_thumbnails())
        }
    })
}

fn menus() -> Vec<AppMenu> {
    let items = |ids: &[&str]| -> Vec<MenuItem> {
        ids.iter().map(|id| if *id == "-" { MenuItem::separator() } else { command::menu_item(id) }).collect()
    };
    let mut file = items(&[
        "document.new",
        "document.open",
        "-",
        "document.save",
        "document.save-as",
        "document.export",
        "document.quick-export",
        "-",
        "document.close",
        "-",
    ]);
    file.push(MenuItem::with_app("Quit", |_, cx| cx.quit()).hint(command::format_keys("mod-q")));
    let mut filter = Vec::new();
    for (i, g) in ["Blur", "Sharpen", "Noise", "Stylize"].iter().enumerate() {
        if i > 0 {
            filter.push(MenuItem::separator());
        }
        filter.extend(
            dialogs::FILTERS
                .iter()
                .filter(|f| f.group == *g)
                .map(|f| command::menu_item(&format!("filter.{}", f.id))),
        );
    }
    vec![
        AppMenu::new("File", file),
        AppMenu::new(
            "Edit",
            items(&[
                "edit.undo",
                "edit.redo",
                "-",
                "edit.fill",
                "edit.clear",
                "-",
                "color.swap",
                "color.reset",
                "-",
                "palette.open",
            ]),
        ),
        AppMenu::new(
            "Image",
            items(&[
                "image.size",
                "image.crop",
                "-",
                "image.rotate-cw",
                "image.rotate-ccw",
                "image.flip-h",
                "image.flip-v",
                "-",
                "image.auto-levels",
                "image.invert",
                "image.desaturate",
                "-",
                "image.flatten",
            ]),
        ),
        AppMenu::new(
            "Layer",
            items(&[
                "layer.new",
                "layer.duplicate",
                "layer.merge-down",
                "-",
                "layer.raise",
                "layer.lower",
                "-",
                "layer.delete",
            ]),
        ),
        AppMenu::new("Select", items(&["select.all", "select.none", "select.invert", "-", "select.feather"])),
        AppMenu::new("Filter", filter),
        AppMenu::new(
            "View",
            items(&["view.zoom-in", "view.zoom-out", "view.fit", "view.actual", "-", "view.transparency"]),
        ),
    ]
}

// ===========================================================================
// Chrome
// ===========================================================================

fn title_bar(ws: Workspace) -> impl IntoElement {
    let t = use_theme();
    let title = ws.doc().map(|d| (d.name.get(), d.dirty()));
    // The title is centred on the whole bar, drawn over the menu bar's
    // background (it takes no clicks).
    let centered =
        div().absolute().inset_0().flex().items_center().justify_center().text_color(t.muted).children(
            title.map(|(name, dirty)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(name)
                    .when(dirty, |d| d.child(div().size(px(6.)).rounded_full().bg(t.muted)))
            }),
        );
    div()
        .relative()
        .h(px(34.))
        .flex_none()
        .flex()
        .items_center()
        .px_2()
        .gap_2()
        .bg(t.surface)
        .border_b_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .pr_2()
                .child(div().text_color(t.accent).child(icon(Icon::Sparkles)))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Prism")),
        )
        .child(menu_bar())
        .child(div().flex_1())
        .child(
            div()
                .id("search")
                .flex()
                .items_center()
                .gap_2()
                .w(px(220.))
                .h(px(24.))
                .px_2()
                .rounded_md()
                .bg(t.background)
                .border_1()
                .border_color(t.border)
                .text_color(t.muted)
                .text_xs()
                .cursor_pointer()
                .on_click(|_, _, _| command::trigger("palette.open", Args::new()))
                .child(icon(Icon::Search).size(px(13.)))
                .child(div().flex_1().child("Search commands"))
                .child(command::format_keys("mod-shift-p")),
        )
        .child(centered)
}

/// The options of the current tool, above the canvas.
fn options_bar(ws: Workspace, canvas: canvas::CanvasState) -> impl IntoElement {
    let t = use_theme();
    let tool = ws.tool.get();
    let sep = || div().w(px(1.)).h(px(18.)).bg(t.border);
    let hint = |text: &'static str| div().text_xs().text_color(t.muted).child(text);
    let field =
        |id: &'static str, label: &'static str, s: Signal<f32>, min: f32, max: f32, suffix: &'static str| {
            // Fractions get two decimals; pixel counts none.
            let (digits, step) = if max <= 1. { (2, 0.01) } else { (0, 1.) };
            let input =
                number_field(id, s).label(label).range(min, max).suffix(suffix).precision(digits).step(step);
            div().w(px(132.)).child(input)
        };
    let row = || div().flex().items_center().gap_3();
    let options: AnyElement = match tool {
        Tool::Brush | Tool::Eraser => row()
            .child(field("opt-size", "Size", ws.brush.size, 1., 1000., "px"))
            .child(field("opt-hardness", "Hardness", ws.brush.hardness, 0., 1., ""))
            .child(field("opt-flow", "Flow", ws.brush.flow, 0.01, 1., ""))
            .child(field("opt-spacing", "Spacing", ws.brush.spacing, 0.02, 1., ""))
            .child(hint("[ and ] resize"))
            .into_any_element(),
        Tool::Marquee | Tool::Ellipse | Tool::Lasso => row()
            .child(segmented(
                "combine",
                ws.combine,
                [
                    (Combine::Replace, "New"),
                    (Combine::Add, "Add"),
                    (Combine::Subtract, "Subtract"),
                    (Combine::Intersect, "Intersect"),
                ],
            ))
            .child(sep())
            .child(field("opt-feather", "Feather", ws.select.feather, 0., 250., "px"))
            .child(hint("Shift adds · Alt subtracts · both intersect"))
            .into_any_element(),
        Tool::Crop => match canvas.crop.get() {
            Some(r) => {
                let (_, _, w, h) = r.normalized();
                row()
                    .child(div().text_xs().child(format!("{w:.0} × {h:.0} px")))
                    .child(
                        button("crop-apply", "Apply", Variant::Primary)
                            .on_click(|_, _, _| command::trigger("crop.apply", Args::new())),
                    )
                    .child(
                        button("crop-cancel", "Cancel", Variant::Ghost)
                            .on_click(move |_, _, _| canvas.crop.set(None)),
                    )
                    .child(hint("Enter applies · Esc cancels"))
                    .into_any_element()
            }
            None => hint("Drag over the image to choose what to keep").into_any_element(),
        },
        Tool::Fill => row()
            .child(field("opt-tolerance", "Tolerance", ws.select.tolerance, 0., 255., ""))
            .child(hint("Fills the connected area of similar colour"))
            .into_any_element(),
        Tool::Gradient => row()
            .child(div().w(px(320.)).child(gradient_editor(
                "opt-gradient",
                ws.gradient,
                ws.gradient_selected,
            )))
            .child(hint("Drag across the image"))
            .into_any_element(),
        Tool::Picker => {
            hint("Click to pick the foreground colour · Alt+click for the background").into_any_element()
        }
        Tool::Move => hint("Drag to move the active layer").into_any_element(),
        Tool::Hand => hint("Drag to pan · middle or right drag pans with any tool").into_any_element(),
        Tool::Zoom => row()
            .child(hint("Click to zoom in · Alt+click to zoom out"))
            .child(
                icon_button("opt-fit", Icon::Maximize, "Fit on screen", false)
                    .on_click(|_, _, _| command::trigger("view.fit", Args::new())),
            )
            .into_any_element(),
    };
    div()
        .h(px(40.))
        .flex_none()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .bg(t.surface)
        .border_b_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon(tool.icon()))
                .child(div().font_weight(FontWeight::MEDIUM).child(tool.label())),
        )
        .child(sep())
        .child(options)
}

fn toolbar(ws: Workspace) -> impl IntoElement {
    let t = use_theme();
    let current = ws.tool.get();
    let (fg, bg) = (ws.color.get(), ws.secondary.get());
    let tool_button = move |tool: Tool| {
        let tip = format!("{} ({})", tool.label(), command::format_keys(tool.key()));
        icon_button(SharedString::from(format!("tool-{}", tool.id())), tool.icon(), tip, current == tool)
            .on_click(move |_, _, _| command::trigger(&format!("tool.{}", tool.id()), Args::new()))
    };
    let swatch =
        |c: Hsla| div().size(px(22.)).rounded_sm().border_1().border_color(hsla(0., 0., 1., 0.5)).bg(c);
    div()
        .w(px(68.))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .py_2()
        .bg(t.surface)
        .border_r_1()
        .border_color(t.border)
        .children(Tool::GROUPS.iter().enumerate().map(move |(i, group)| {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_1()
                .w(px(60.))
                .when(i > 0, |d| d.pt_2().border_t_1().border_color(t.border))
                .children(group.iter().map(|tool| tool_button(*tool)))
        }))
        .child(div().flex_1())
        // Foreground over background; click swaps.
        .child(
            div()
                .id("colors")
                .relative()
                .size(px(38.))
                .cursor_pointer()
                .tooltip(tooltip("Foreground / background (X swaps, D resets)"))
                .on_click(|_, _, _| command::trigger("color.swap", Args::new()))
                .child(div().absolute().right_0().bottom_0().child(swatch(bg)))
                .child(div().absolute().left_0().top_0().child(swatch(fg))),
        )
        .child(
            div()
                .flex()
                .gap_1()
                .child(
                    icon_button("colors-swap", Icon::ArrowLeftRight, "Swap colours (X)", false)
                        .on_click(|_, _, _| command::trigger("color.swap", Args::new())),
                )
                .child(
                    icon_button("colors-reset", Icon::RotateCcw, "Default colours (D)", false)
                        .on_click(|_, _, _| command::trigger("color.reset", Args::new())),
                ),
        )
}

/// A strip of panel icons beside the docks: click one to show that panel.
fn rail(panels: Panels) -> impl IntoElement {
    let t = use_theme();
    let entries = [
        (panels.top, "properties", Icon::SlidersHorizontal, "Properties"),
        (panels.top, "adjustments", Icon::Contrast, "Adjustments"),
        (panels.middle, "color", Icon::Palette, "Color"),
        (panels.middle, "swatches", Icon::SwatchBook, "Swatches"),
        (panels.middle, "navigator", Icon::Compass, "Navigator"),
        (panels.middle, "histogram", Icon::ChartColumn, "Histogram"),
        (panels.bottom, "layers", Icon::Layers, "Layers"),
        (panels.bottom, "history", Icon::History, "History"),
    ];
    div()
        .w(px(36.))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .py_2()
        .bg(t.surface)
        .border_r_1()
        .border_color(t.border)
        .children(entries.into_iter().enumerate().map(move |(i, (group, tab, ic, label))| {
            div().when(i == 2 || i == 6, |d| d.mt_1().pt_2().border_t_1().border_color(t.border)).child(
                icon_button(SharedString::from(format!("rail-{tab}")), ic, label, group.get() == tab)
                    .on_click(move |_, _, _| group.set(tab)),
            )
        }))
}

fn document_tabs(ws: Workspace) -> impl IntoElement {
    let t = use_theme();
    let tabs: Vec<(Option<u64>, String)> = ws
        .docs
        .get()
        .iter()
        .map(|d| {
            let layer = d.active_layer().map(|l| l.name).unwrap_or_default();
            let dirty = if d.dirty() { "*" } else { "" };
            (Some(d.id), format!("{} @ {:.0}% ({layer}, RGB/8){dirty}", d.name.get(), d.zoom.get() * 100.))
        })
        .collect();
    div().flex_none().bg(t.surface).child(
        tab_bar("docs", ws.current, tabs)
            .document()
            .on_close(move |id: Option<u64>| {
                if let Some(id) = id {
                    ws.close(id);
                }
            })
            .trailing(
                icon_button("docs-new", Icon::Plus, "New document", false)
                    .on_click(|_, _, _| command::trigger("document.new", Args::new())),
            ),
    )
}

fn welcome() -> impl IntoElement {
    let t = use_theme();
    let action = |id: &'static str, ic: Icon, label: &'static str, cmd: &'static str, keys: &'static str| {
        div()
            .id(id)
            .w(px(260.))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .hover(move |s| s.bg(t.surface))
            .on_click(move |_, _, _| command::trigger(cmd, Args::new()))
            .child(div().text_color(t.accent).child(icon(ic)))
            .child(div().flex_1().child(label))
            .child(div().text_xs().text_color(t.muted).child(command::format_keys(keys)))
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(hsla(0., 0., 0.145, 1.))
        .child(div().text_color(t.muted).child(icon(Icon::Image).size(px(48.))))
        .child(div().text_lg().font_weight(FontWeight::MEDIUM).pb_2().child("No document open"))
        .child(action("welcome-new", Icon::Plus, "New document", "document.new", "mod-n"))
        .child(action("welcome-open", Icon::FolderOpen, "Open image…", "document.open", "mod-o"))
}

fn panel_top(ws: Workspace, panels: Panels) -> impl IntoElement {
    let body: AnyElement = match ws.doc() {
        None => div().into_any_element(),
        Some(doc) => match panels.top.get() {
            "adjustments" => panels::adjustments(doc).into_any_element(),
            _ => div()
                .id("props-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(properties::properties(doc))
                .when(matches!(ws.tool.get(), Tool::Brush | Tool::Eraser), |d| {
                    d.child(
                        div()
                            .px_3()
                            .pb_3()
                            .child(properties::header(ws.tool.get().icon(), "Brush"))
                            .child(div().pt_2().child(inspector("brush", ws.brush))),
                    )
                })
                .into_any_element(),
        },
    };
    panels::group(
        "panel-top",
        panels.top,
        vec![("properties", "Properties"), ("adjustments", "Adjustments")],
        body,
    )
    .size_full()
}

fn panel_middle(ws: Workspace, panels: Panels) -> impl IntoElement {
    let body: AnyElement = match (panels.middle.get(), ws.doc()) {
        ("swatches", _) => panels::swatches(ws).into_any_element(),
        ("navigator", Some(doc)) => panels::navigator(doc).into_any_element(),
        ("histogram", Some(doc)) => panels::histogram_panel(doc).into_any_element(),
        ("color", _) => panels::color_panel(ws).into_any_element(),
        _ => div().into_any_element(),
    };
    panels::group(
        "panel-middle",
        panels.middle,
        vec![
            ("color", "Color"),
            ("swatches", "Swatches"),
            ("navigator", "Navigator"),
            ("histogram", "Histogram"),
        ],
        div().id("middle-scroll").size_full().overflow_y_scroll().child(body),
    )
    .size_full()
}

fn panel_bottom(ws: Workspace, panels: Panels) -> impl IntoElement {
    let body: AnyElement = match (panels.bottom.get(), ws.doc()) {
        ("history", Some(doc)) => panels::history_panel(doc).into_any_element(),
        ("layers", Some(doc)) => panels::layers_panel(ws, doc).into_any_element(),
        _ => div().into_any_element(),
    };
    panels::group("panel-bottom", panels.bottom, vec![("layers", "Layers"), ("history", "History")], body)
        .size_full()
}

fn status_bar(ws: Workspace) -> impl IntoElement {
    let t = use_theme();
    let item = move |text: String| div().pl_3().border_l_1().border_color(t.border).child(text);
    let mut items: Vec<Div> = Vec::new();
    let mut zoom = None;
    if let Some(doc) = ws.doc() {
        let (w, h) = doc.size.get();
        zoom = Some(
            div().w(px(72.)).child(
                number_field(
                    SharedString::from(format!("status-zoom-{}", doc.id)),
                    panels::zoom_percent(doc),
                )
                .range(1., 3200.)
                .suffix("%"),
            ),
        );
        items.push(item("RGB Color · 8 bit".into()));
        items.push(item(format!("{w} × {h} px")));
        let n = doc.layers.with(Vec::len);
        items.push(item(format!("{n} layer{}", if n == 1 { "" } else { "s" })));
        if let Some((x, y)) =
            doc.cursor.get().filter(|(x, y)| *x >= 0. && *y >= 0. && *x < w as f32 && *y < h as f32)
        {
            items.push(item(format!("X {:.0}  Y {:.0}", x.floor(), y.floor())));
        }
        if let Some((_, _, sw, sh)) = doc.selection.get().and_then(|m| m.bounds()) {
            items.push(item(format!("Selection {sw} × {sh}")));
        }
    }
    let (composited, cached) = ws.tile_stats.get();
    div()
        .h(t.scaled(34.))
        .flex_none()
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .bg(t.surface)
        .border_t_1()
        .border_color(t.border)
        .text_color(t.muted)
        .children(zoom)
        .children(items)
        .child(item(ws.message.get()).flex_1().truncate())
        .child(div().child(format!("tiles: {composited} drawn, {cached} cached")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doc::Doc;
    use ripplet::automation::handle_mcp;
    use ripplet::gpui;
    use ripplet::testing::{click, drag, mount_app, press, settle};
    use ripplet_prism::engine::Blend;
    use std::rc::Rc;

    fn painted(doc: Doc, id: u64) -> usize {
        let (w, h) = doc.dims();
        let (transparent, _, _) = doc.find(id).unwrap().raster.stats();
        (w * h) as usize - transparent
    }

    fn setup(
        cx: &mut gpui::TestAppContext,
        w: u32,
        h: u32,
    ) -> (Workspace, Doc, &mut gpui::VisualTestContext) {
        let ws = Workspace::new();
        let doc = ws.new_document(None, (w, h), false);
        let cx = mount_app(cx, move || app(ws));
        (ws, doc, cx)
    }

    #[gpui::test]
    fn closing_a_document_frees_its_state(cx: &mut gpui::TestAppContext) {
        let (ws, _, cx) = setup(cx, 200, 100);
        let second = ws.new_document(None, (64, 64), false);
        settle(cx);
        let zoom = panels::zoom_percent(second);
        assert!(zoom.is_alive() && second.zoom.is_alive());
        ws.close(second.id);
        settle(cx);
        assert!(!zoom.is_alive(), "the status bar's zoom signal went with the document");
        assert!(!second.zoom.is_alive(), "the document's own state was freed");
        // A new document can't reuse a stale cache entry.
        let third = ws.new_document(None, (64, 64), false);
        assert!(panels::zoom_percent(third).is_alive());
    }

    #[gpui::test]
    fn brushing_paints_the_active_layer_and_undo_restores_it(cx: &mut gpui::TestAppContext) {
        let (ws, doc, cx) = setup(cx, 400, 300);
        let before = doc.find(2).unwrap().raster.clone();
        drag(cx, "canvas", (0.3, 0.4), (0.7, 0.6), 12);
        assert!(painted(doc, 2) > 500, "the stroke painted pixels");
        assert_eq!(painted(doc, 1), 400 * 300, "the background is untouched");
        assert_eq!(doc.history.steps(), ["Brush stroke"], "one undo step per stroke");
        doc.history.undo();
        assert!(Rc::ptr_eq(&doc.find(2).unwrap().raster, &before), "undo restores the same pixels");

        // Tools switch by key; the eraser is a separate undo step.
        drag(cx, "canvas", (0.3, 0.5), (0.7, 0.5), 8);
        let after_paint = painted(doc, 2);
        press(cx, "e");
        assert_eq!(ws.tool.get_untracked(), Tool::Eraser);
        drag(cx, "canvas", (0.3, 0.5), (0.7, 0.5), 8);
        assert!(painted(doc, 2) < after_paint);
        assert_eq!(doc.history.steps().len(), 2);
    }

    #[gpui::test]
    fn selections_confine_painting(cx: &mut gpui::TestAppContext) {
        let (ws, doc, cx) = setup(cx, 400, 300);
        press(cx, "m");
        assert_eq!(ws.tool.get_untracked(), Tool::Marquee);
        drag(cx, "canvas", (0.1, 0.1), (0.5, 0.5), 6);
        let (x, y, w, h) = doc.selection.get_untracked().expect("a selection").bounds().unwrap();
        assert!(w > 50 && h > 50, "selected {x},{y} {w}×{h}");
        command::run("edit.fill", Args::new().with("color", "#ff0000")).unwrap();
        let r = doc.find(2).unwrap().raster;
        assert_eq!(r.pixel(x + w / 2, y + h / 2)[0], 255, "inside is filled");
        assert_eq!(r.pixel(390, 290)[3], 0, "outside is untouched");
        press(cx, "secondary-d"); // Cmd on macOS, Ctrl elsewhere
        assert!(doc.selection.get_untracked().is_none());
        doc.history.undo();
        assert!(doc.selection.get_untracked().is_some(), "deselect is undoable");
    }

    #[gpui::test]
    fn locked_layers_refuse_paint_and_layers_reorder(cx: &mut gpui::TestAppContext) {
        let (_ws, doc, cx) = setup(cx, 300, 200);
        // New layer goes above the active one and becomes active.
        click(cx, "layer-add");
        assert_eq!(doc.active.get_untracked(), 3);
        doc.edit_layer(3, |l| l.locked = true);
        drag(cx, "canvas", (0.3, 0.4), (0.7, 0.6), 6);
        assert_eq!(painted(doc, 3), 0, "locked layers refuse paint");
        let order = || doc.layers.with_untracked(|ls| ls.iter().map(|l| l.id).collect::<Vec<_>>());
        assert_eq!(order(), [1, 2, 3]);
        command::run("layer.lower", Args::new()).unwrap();
        assert_eq!(order(), [1, 3, 2]);
        doc.history.undo();
        assert_eq!(order(), [1, 2, 3]);
    }

    #[gpui::test]
    fn documents_open_in_tabs_with_separate_histories(cx: &mut gpui::TestAppContext) {
        let (ws, first, _cx) = setup(cx, 200, 100);
        command::run("draw.rect", Args::new().with("x", 0).with("y", 0).with("w", 50).with("h", 50)).unwrap();
        let second = ws.new_document(Some("Second".into()), (64, 64), true);
        assert_eq!(ws.current.get_untracked(), Some(second.id));
        assert!(!second.history.can_undo());
        assert!(command::run("edit.undo", Args::new()).is_err(), "nothing to undo in the shown document");
        assert!(first.history.can_undo());
        command::run("document.close", Args::new()).unwrap();
        assert_eq!(ws.current.get_untracked(), Some(first.id));
    }

    #[gpui::test]
    fn adjustment_layers_change_the_image_without_touching_pixels(cx: &mut gpui::TestAppContext) {
        let (_ws, doc, _cx) = setup(cx, 64, 64);
        let reply = command::run(
            "layer.new-adjustment",
            Args::new().with("adjustment", command::json!({ "kind": "invert" })),
        )
        .unwrap();
        let id = reply["id"].as_u64().unwrap();
        assert!(doc.find(id).unwrap().is_adjustment());
        assert_eq!(doc.flattened().pixel(10, 10), [0, 0, 0, 255], "white background, inverted");
        assert_eq!(doc.find(1).unwrap().raster.pixel(10, 10), [255; 4], "pixels unchanged");
        // Painting an adjustment layer is refused.
        assert!(
            command::run("draw.rect", Args::new().with("x", 0).with("y", 0).with("w", 5).with("h", 5))
                .is_err()
        );
        doc.history.undo();
        assert_eq!(doc.flattened().pixel(10, 10), [255; 4]);
    }

    #[gpui::test]
    fn documents_save_and_load_with_layers(cx: &mut gpui::TestAppContext) {
        let (ws, doc, _cx) = setup(cx, 80, 60);
        let ellipse =
            Args::new().with("cx", 40).with("cy", 30).with("rx", 10).with("ry", 10).with("color", "#00ff00");
        command::run("draw.ellipse", ellipse).unwrap();
        command::run("layer.set", Args::new().with("blend", "multiply").with("opacity", 0.5)).unwrap();
        let posterize = command::json!({ "kind": "posterize", "levels": 4 });
        command::run("layer.new-adjustment", Args::new().with("adjustment", posterize)).unwrap();
        let path = std::env::temp_dir().join(format!("prism-test-{}.prism", std::process::id()));
        command::run("document.save", Args::new().with("path", path.display().to_string())).unwrap();
        assert!(!doc.dirty());
        let loaded = commands::open_path(ws, &path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.dims(), (80, 60));
        let (a, b) = (doc.layers.get_untracked(), loaded.layers.get_untracked());
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(
                (a.name.as_str(), a.blend, a.opacity, a.is_adjustment()),
                (b.name.as_str(), b.blend, b.opacity, b.is_adjustment())
            );
            assert_eq!(a.raster.data(), b.raster.data(), "{}", a.name);
        }
        assert_eq!(doc.flattened().data(), loaded.flattened().data());
    }

    #[gpui::test]
    fn filter_dialogs_preview_then_apply(cx: &mut gpui::TestAppContext) {
        let (ws, doc, cx) = setup(cx, 120, 80);
        command::run("draw.rect", Args::new().with("x", 40).with("y", 20).with("w", 40).with("h", 40))
            .unwrap();
        let painted_before = doc.find(2).unwrap().raster.clone();
        // From a menu or the palette, a filter with settings opens its dialog
        // and previews on the layer without changing it.
        command::trigger("filter.gaussian-blur", Args::new());
        cx.run_until_parked();
        assert!(ripplet::testing::exists(cx, "filter-radius"), "the dialog shows its settings");
        let (id, preview) = doc.preview.get_untracked().expect("a live preview");
        assert_eq!(id, 2);
        assert_ne!(preview.data(), painted_before.data(), "the preview is blurred");
        assert!(
            Rc::ptr_eq(&doc.find(2).unwrap().raster, &painted_before),
            "the layer is untouched until Apply"
        );
        click(cx, "dialog-ok");
        assert!(doc.preview.get_untracked().is_none());
        assert_eq!(doc.history.steps().last().map(|s| s.to_string()).as_deref(), Some("Gaussian Blur"));
        assert_ne!(doc.find(2).unwrap().raster.data(), painted_before.data());

        // File › New opens a dialog; Create adds a document.
        command::trigger("document.new", Args::new());
        cx.run_until_parked();
        click(cx, "dialog-ok");
        assert_eq!(ws.docs.get_untracked().len(), 2);
    }

    #[test]
    fn file_arguments_skip_automation_flags() {
        let args =
            ["a.png", "--run", "layer.new", "{\"name\": \"x\"}", "--mcp", "b.prism", "--run", "view.fit"];
        assert_eq!(image_args(args.iter().map(|s| s.to_string())), ["a.png", "b.prism"]);
    }

    #[gpui::test]
    fn agents_edit_over_mcp(cx: &mut gpui::TestAppContext) {
        let (_ws, doc, _cx) = setup(cx, 200, 100);
        let call = |name: &str, args: command::Value| {
            let reply = handle_mcp(&command::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }))
            .unwrap();
            let result = &reply["result"];
            assert_eq!(result["isError"], false, "{name}: {result}");
            result["content"][0]["text"].as_str().unwrap().to_owned()
        };
        let created = call("layer_new", command::json!({ "name": "Sun" }));
        assert_eq!(created, r#"{"id":3}"#);
        call("draw_ellipse", command::json!({ "cx": 100, "cy": 50, "rx": 20, "ry": 20, "color": "#ff0000" }));
        let stats = call("canvas_stats", command::json!({}));
        assert!(stats.contains("\"mean\":\"#ff0000"), "{stats}");
        call("layer_set", command::json!({ "blend": "multiply", "opacity": 0.5 }));
        let layer = doc.find(3).unwrap();
        assert_eq!((layer.blend, layer.opacity), (Blend::Multiply, 0.5));
        // Filters run directly for agents (no dialog), inside the selection.
        call("select_rect", command::json!({ "x": 0, "y": 0, "w": 100, "h": 100 }));
        call("filter_gaussian-blur", command::json!({ "radius": 3 }));
        assert_eq!(doc.history.steps().last().map(|s| s.to_string()).as_deref(), Some("Gaussian Blur"));
        // Bad input is a tool error the agent can read, not a crash.
        let reply = handle_mcp(&command::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "layer_set", "arguments": { "blend": "sparkle" } }
        }))
        .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("unknown blend mode"));
    }
}
