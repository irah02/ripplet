//! Everything Prism can do, as commands: the menus, shortcuts and the
//! palette call them, and so can AI agents over MCP (`prism --mcp`).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use ripplet::command::Value;
use ripplet::dialogs::{OpenDialog, open, save};
use ripplet::prelude::*;
use ripplet_prism::engine::{Backdrop, Blend, Raster};
use ripplet_prism::filters::{self, Adjustment};
use ripplet_prism::selection::{Combine, Mask};

use crate::canvas::CanvasState;
use crate::dialogs::{Dialog, FILTERS, apply_filter};
use crate::doc::{Doc, Layer, Tool, Workspace, color_hex, from_color, parse_color, to_color};

fn point(v: &Value) -> Result<(f32, f32), String> {
    let p = v.as_array().filter(|a| a.len() == 2).ok_or("points are [x, y] pairs")?;
    let n = |v: &Value| v.as_f64().map(|f| f as f32).ok_or("coordinates are numbers");
    Ok((n(&p[0])?, n(&p[1])?))
}

fn points(args: &Args) -> Result<Vec<(f32, f32)>, String> {
    args.get::<Value>("points")?.as_array().ok_or("points must be an array")?.iter().map(point).collect()
}

fn layer_json(doc: &Doc, l: &Layer) -> Value {
    command::json!({
        "id": l.id,
        "name": l.name,
        "kind": l.kind(),
        "visible": l.visible,
        "locked": l.locked,
        "opacity": l.opacity,
        "blend": l.blend.id(),
        "active": l.id == doc.active.get_untracked(),
    })
}

fn color_arg(args: &Args, ws: &Workspace) -> Result<ripplet_prism::engine::Color, String> {
    match args.opt::<String>("color")? {
        Some(hex) => parse_color(&hex),
        None => Ok(to_color(ws.color.get_untracked())),
    }
}

fn combine_arg(args: &Args) -> Result<Combine, String> {
    Ok(match args.opt::<String>("mode")?.as_deref() {
        None | Some("replace") => Combine::Replace,
        Some("add") => Combine::Add,
        Some("subtract") => Combine::Subtract,
        Some("intersect") => Combine::Intersect,
        Some(m) => return Err(format!("unknown mode `{m}`: use replace, add, subtract or intersect")),
    })
}

/// Whether a command was started by a person (menu, shortcut, palette)
/// rather than an agent: dialogs only open for people.
fn from_person() -> bool {
    !command::from_automation()
}

/// Opens an image or a `.prism` document from disk.
pub fn open_path(ws: Workspace, path: &Path) -> Result<Doc, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Image".into());
    let doc = if bytes.starts_with(b"PRISM") {
        let d = crate::format::decode(&bytes)?;
        let active = d.layers[d.active.min(d.layers.len() - 1)].id;
        let doc = ws.open(name, d.size, d.layers, Some(path.to_path_buf()));
        doc.active.set(active);
        doc
    } else {
        let raster = Raster::from_image_bytes(&bytes)?;
        let size = (raster.width(), raster.height());
        let layer = Layer {
            id: 1,
            name: "Background".into(),
            visible: true,
            locked: false,
            opacity: 1.,
            blend: Blend::Normal,
            raster: Rc::new(raster),
            adjust: None,
        };
        // Images are saved as .prism, never over the original.
        ws.open(name, size, vec![layer], None)
    };
    ws.say(format!("Opened {}", path.display()));
    Ok(doc)
}

/// Saves `doc` as `.prism` at `path`.
pub fn save_to(ws: Workspace, doc: Doc, path: &Path) -> Result<PathBuf, String> {
    let path = if path.extension().is_some_and(|e| e == "prism") {
        path.to_path_buf()
    } else {
        path.with_extension("prism")
    };
    std::fs::write(&path, crate::format::encode(&doc)).map_err(|e| format!("{}: {e}", path.display()))?;
    batch(|| {
        doc.path.set(Some(path.clone()));
        doc.name.set(path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        doc.mark_saved();
    });
    ws.say(format!("Saved {}", path.display()));
    Ok(path)
}

/// Exports the flattened image (PNG, JPEG or WebP by extension).
pub fn export_to(ws: Workspace, doc: Doc, path: &Path) -> Result<PathBuf, String> {
    let flat = doc.flattened();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
    let bytes = match ext.as_str() {
        "png" => flat.to_png(),
        "jpg" | "jpeg" | "webp" => {
            let img = image::RgbaImage::from_raw(flat.width(), flat.height(), flat.data().to_vec())
                .ok_or("bad image")?;
            let mut out = std::io::Cursor::new(Vec::new());
            let img = image::DynamicImage::ImageRgba8(img);
            if ext == "webp" {
                img.write_to(&mut out, image::ImageFormat::WebP)
            } else {
                image::DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut out, image::ImageFormat::Jpeg)
            }
            .map_err(|e| e.to_string())?;
            out.into_inner()
        }
        other => return Err(format!("can't export .{other}: use png, jpg or webp")),
    };
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    ws.say(format!("Exported {}", path.display()));
    Ok(path.to_path_buf())
}

pub fn pictures_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let pictures = home.join("Pictures");
    if pictures.is_dir() { pictures } else { home }
}

fn stamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

type Action = Box<dyn Fn(Doc, &Args) -> Result<Value, String>>;

pub fn register(ws: Workspace, canvas: CanvasState, dialog: Signal<Option<Dialog>>) {
    let blends = Blend::ALL.iter().map(|b| b.id()).collect::<Vec<_>>().join(", ");
    let has_doc = move || ws.doc().is_some();
    let has_selection = move || ws.doc().is_some_and(|d| d.selection.with(Option::is_some));
    // Runs `f` on the shown document as one undo step named `label`.
    let undoable = move |label: &'static str, f: Action| {
        move |args: &Args| {
            let doc = ws.require()?;
            doc.history.transact(label, || f(doc, args))
        }
    };

    // ---- file -------------------------------------------------------------
    command::register(
        Command::new("document.new", "New…")
            .category("File")
            .keys("mod-n")
            .description("Creates a document of the given size (default 1600×1000, white background) and shows it. Returns its id.")
            .param(Param::integer("width", "Width in px").optional())
            .param(Param::integer("height", "Height in px").optional())
            .param(Param::string("name", "Name").optional())
            .param(Param::boolean("transparent", "Transparent background").optional())
            .run_with(move |args| {
                let w: Option<u32> = args.opt("width")?;
                let h: Option<u32> = args.opt("height")?;
                let name: Option<String> = args.opt("name")?;
                if w.is_none() && h.is_none() && name.is_none() && from_person() {
                    dialog.set(Some(Dialog::NewDocument));
                    return Ok(Value::Null);
                }
                let size = (w.unwrap_or(1600).clamp(1, 8192), h.unwrap_or(1000).clamp(1, 8192));
                let doc = ws.new_document(name, size, args.opt("transparent")?.unwrap_or(false));
                Ok(command::json!({ "id": doc.id }))
            }),
    );
    command::register(
        Command::new("document.open", "Open…")
            .category("File")
            .keys("mod-o")
            .description("Opens a PNG/JPEG/WebP image or a .prism document from `path` and shows it. Returns the document id.")
            .param(Param::string("path", "File").optional())
            .run_with(move |args| match args.opt::<String>("path")? {
                Some(path) => Ok(command::json!({ "id": open_path(ws, Path::new(&path))?.id })),
                None if !from_person() => Err("give a path".into()),
                None => {
                    spawn_local(async move {
                        if let Some(paths) = open(OpenDialog::files().multiple().prompt("Open")).await {
                            for p in paths {
                                if let Err(e) = open_path(ws, &p) {
                                    toast::error(e);
                                }
                            }
                        }
                    })
                    .detach();
                    Ok(Value::Null)
                }
            }),
    );
    command::register(
        Command::new("document.save", "Save")
            .category("File")
            .keys("mod-s")
            .description("Saves the shown document as .prism (layers and adjustments kept). Without `path`, saves to its file. Returns the path.")
            .param(Param::string("path", "File (.prism)").optional())
            .enabled_when(has_doc)
            .run_with(move |args| {
                let doc = ws.require()?;
                match args.opt::<String>("path")?.map(PathBuf::from).or_else(|| doc.path.get_untracked()) {
                    Some(path) => Ok(Value::String(save_to(ws, doc, &path)?.display().to_string())),
                    None if !from_person() => {
                        let name = doc.name.get_untracked().replace(['/', '\\'], "-");
                        let path = pictures_dir().join(format!("{name}-{}.prism", stamp()));
                        Ok(Value::String(save_to(ws, doc, &path)?.display().to_string()))
                    }
                    None => {
                        command::trigger("document.save-as", Args::new());
                        Ok(Value::Null)
                    }
                }
            }),
    );
    command::register(
        Command::new("document.save-as", "Save As…")
            .category("File")
            .keys("mod-shift-s")
            .no_automation()
            .enabled_when(has_doc)
            .run_with(move |_| {
                let doc = ws.require()?;
                let name = format!("{}.prism", doc.name.get_untracked().trim_end_matches(".prism"));
                spawn_local(async move {
                    if let Some(path) = save(pictures_dir(), Some(&name)).await
                        && let Err(e) = save_to(ws, doc, &path)
                    {
                        toast::error(e);
                    }
                })
                .detach();
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("document.export", "Export As…")
            .category("File")
            .keys("mod-alt-shift-w")
            .description("Exports the flattened image to `path` (.png, .jpg or .webp); without a path, writes a PNG to the Pictures folder. Returns the path.")
            .param(Param::string("path", "File").optional())
            .enabled_when(has_doc)
            .run_with(move |args| {
                let doc = ws.require()?;
                let base = doc.name.get_untracked().trim_end_matches(".prism").replace(['/', '\\'], "-");
                match args.opt::<String>("path")? {
                    Some(p) => Ok(Value::String(export_to(ws, doc, Path::new(&p))?.display().to_string())),
                    None if !from_person() => {
                        let path = pictures_dir().join(format!("{base}-{}.png", stamp()));
                        Ok(Value::String(export_to(ws, doc, &path)?.display().to_string()))
                    }
                    None => {
                        let name = format!("{base}.png");
                        spawn_local(async move {
                            if let Some(path) = save(pictures_dir(), Some(&name)).await {
                                match export_to(ws, doc, &path) {
                                    Ok(p) => toast::success(format!("Exported {}", p.display())),
                                    Err(e) => toast::error(e),
                                };
                            }
                        })
                        .detach();
                        Ok(Value::Null)
                    }
                }
            }),
    );
    command::register(
        Command::new("document.quick-export", "Quick Export as PNG")
            .category("File")
            .keys("mod-shift-e")
            .no_automation()
            .enabled_when(has_doc)
            .run_with(move |_| {
                let doc = ws.require()?;
                let name = doc.name.get_untracked().trim_end_matches(".prism").replace(['/', '\\'], "-");
                let p = export_to(ws, doc, &pictures_dir().join(format!("{name}-{}.png", stamp())))?;
                toast::success(format!("Exported {}", p.display()));
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("document.close", "Close")
            .category("File")
            .keys("mod-w")
            .description("Closes a document (default: the shown one). Unsaved changes are lost.")
            .param(Param::integer("document", "Document id").optional())
            .enabled_when(has_doc)
            .run_with(move |args| {
                let id = match args.opt::<u64>("document")? {
                    Some(id) => ws.find(id)?.id,
                    None => ws.require()?.id,
                };
                ws.close(id);
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("document.list", "List documents")
            .description("The open documents (id, name, size, unsaved) and which one is shown.")
            .hide_from_palette()
            .run_with(move |_| {
                let current = ws.current.get_untracked();
                Ok(ws
                    .docs
                    .get_untracked()
                    .iter()
                    .map(|d| {
                        let (w, h) = d.dims();
                        command::json!({ "id": d.id, "name": d.name.get_untracked(), "width": w, "height": h,
                            "unsaved": untrack(|| d.dirty()), "shown": Some(d.id) == current })
                    })
                    .collect())
            }),
    );
    command::register(
        Command::new("document.select", "Show document")
            .description("Shows a document: later commands act on it.")
            .param(Param::integer("document", "Document id"))
            .hide_from_palette()
            .run_with(move |args| {
                ws.current.set(Some(ws.find(args.get("document")?)?.id));
                Ok(Value::Null)
            }),
    );

    // ---- edit ---------------------------------------------------------------
    command::register(
        Command::new("edit.undo", "Undo")
            .category("Edit")
            .keys("mod-z")
            .yield_to_text_input()
            .description("Undoes the shown document's last step.")
            .enabled_when(move || ws.doc().is_some_and(|d| d.history.can_undo()))
            .run_with(move |_| {
                ws.require()?.history.undo();
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("edit.redo", "Redo")
            .category("Edit")
            .keys("mod-shift-z")
            .yield_to_text_input()
            .enabled_when(move || ws.doc().is_some_and(|d| d.history.can_redo()))
            .run_with(move |_| {
                ws.require()?.history.redo();
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("edit.fill", "Fill with Foreground")
            .category("Edit")
            .keys("alt-backspace")
            .description(
                "Fills the selection (or the whole layer) with a colour (default: the current colour).",
            )
            .param(Param::string("color", "Colour").optional())
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Fill",
                Box::new(move |doc, args| {
                    let c = color_arg(args, &ws)?;
                    let (w, h) = doc.dims();
                    doc.paint(doc.target(args.opt("layer")?)?, |r| {
                        r.fill_rect(0., 0., w as f32, h as f32, c)
                    })?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("edit.clear", "Clear")
            .category("Edit")
            .keys("delete")
            .yield_to_text_input()
            .description("Makes the selection (or the whole layer) transparent.")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Clear",
                Box::new(|doc, args| {
                    let (w, h) = doc.dims();
                    doc.paint(doc.target(args.opt("layer")?)?, |r| *r = Raster::new(w, h))?;
                    Ok(Value::Null)
                }),
            )),
    );

    // ---- tools ----------------------------------------------------------------
    for tool in Tool::all() {
        command::register(
            Command::new(format!("tool.{}", tool.id()), format!("{} Tool", tool.label()))
                .category("Tools")
                .keys(tool.key())
                .no_automation()
                .run(move || {
                    ws.tool.set(tool);
                    if tool != Tool::Crop {
                        canvas.crop.set(None);
                    }
                }),
        );
    }
    command::register(
        Command::new("brush.bigger", "Bigger Brush")
            .category("Tools")
            .keys("]")
            .no_automation()
            .run(move || ws.brush.size.update(|s| *s = (*s * 1.2).min(1000.))),
    );
    command::register(
        Command::new("brush.smaller", "Smaller Brush")
            .category("Tools")
            .keys("[")
            .no_automation()
            .run(move || ws.brush.size.update(|s| *s = (*s / 1.2).max(1.))),
    );
    command::register(
        Command::new("color.swap", "Swap Colours").category("Tools").keys("x").no_automation().run(
            move || {
                let (a, b) = (ws.color.get_untracked(), ws.secondary.get_untracked());
                batch(|| {
                    ws.color.set(b);
                    ws.secondary.set(a);
                });
            },
        ),
    );
    command::register(
        Command::new("color.reset", "Default Colours").category("Tools").keys("d").no_automation().run(
            move || {
                batch(|| {
                    ws.color.set(hsla(0., 0., 0., 1.));
                    ws.secondary.set(hsla(0., 0., 1., 1.));
                })
            },
        ),
    );
    command::register(
        Command::new("color.set", "Set colour")
            .description("Sets the foreground (painting) colour.")
            .param(Param::string("color", "#rrggbb or #rrggbbaa"))
            .hide_from_palette()
            .run_with(move |args| {
                ws.color.set(from_color(parse_color(&args.get::<String>("color")?)?));
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("crop.apply", "Apply Crop")
            .category("Image")
            .keys("enter")
            .yield_to_text_input()
            .no_automation()
            .enabled_when(move || canvas.crop.get().is_some())
            .run_with(move |_| {
                let doc = ws.require()?;
                let Some(r) = canvas.crop.get_untracked() else { return Ok(Value::Null) };
                let (x, y, w, h) = r.normalized();
                let (x, y, w, h) = (x as u32, y as u32, (w as u32).max(1), (h as u32).max(1));
                doc.history.transact("Crop", || doc.transform((w, h), |l| filters::crop(l, x, y, w, h)));
                canvas.crop.set(None);
                doc.fit();
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("crop.cancel", "Cancel Crop")
            .keys("escape")
            .no_automation()
            .hide_from_palette()
            .enabled_when(move || canvas.crop.get().is_some())
            .run(move || canvas.crop.set(None)),
    );

    // ---- view -------------------------------------------------------------------
    let view = |id: &'static str, label: &'static str, keys: &'static str, f: fn(Doc)| {
        command::register(
            Command::new(id, label)
                .category("View")
                .keys(keys)
                .no_automation()
                .enabled_when(has_doc)
                .run_with(move |_| {
                    f(ws.require()?);
                    Ok(Value::Null)
                }),
        );
    };
    view("view.zoom-in", "Zoom In", "mod-=", |d| d.zoom_center(1.25));
    view("view.zoom-out", "Zoom Out", "mod--", |d| d.zoom_center(0.8));
    view("view.fit", "Fit on Screen", "mod-0", |d| d.fit());
    view("view.actual", "Actual Pixels", "mod-1", |d| d.zoom_to(1.));
    command::register(
        Command::new("view.transparency", "Toggle Transparency Grid").category("View").no_automation().run(
            move || {
                ws.backdrop.update(|b| {
                    *b = if *b == Backdrop::Checker {
                        Backdrop::Solid([255, 255, 255, 255])
                    } else {
                        Backdrop::Checker
                    }
                })
            },
        ),
    );

    // ---- image ------------------------------------------------------------------
    command::register(
        Command::new("canvas.info", "Canvas info")
            .description("The shown document: size, layers (bottom first, with ids and kinds), selection bounds, current colour and brush, plus every blend mode, adjustment (with its fields) and filter.")
            .hide_from_palette()
            .run_with(move |_| {
                let doc = ws.require()?;
                let (w, h) = doc.dims();
                let layers: Vec<Value> = doc.layers.with_untracked(|ls| ls.iter().map(|l| layer_json(&doc, l)).collect());
                let selection = doc
                    .selection
                    .get_untracked()
                    .and_then(|m| m.bounds())
                    .map(|(x, y, w, h)| command::json!({ "x": x, "y": y, "w": w, "h": h }));
                Ok(command::json!({
                    "document": doc.id,
                    "name": doc.name.get_untracked(),
                    "width": w,
                    "height": h,
                    "coordinates": "pixels, origin top-left, x right, y down",
                    "layers": layers,
                    "selection": selection,
                    "color": color_hex(to_color(ws.color.get_untracked())),
                    "brush_size": ws.brush.size.get_untracked(),
                    "blend_modes": Blend::ALL.iter().map(|b| b.id()).collect::<Vec<_>>(),
                    "adjustments": Adjustment::defaults(),
                    "filters": FILTERS.iter().map(|f| command::json!({
                        "command": format!("filter.{}", f.id),
                        "params": f.params.iter().map(|p| command::json!({ "name": p.id, "min": p.min, "max": p.max, "default": p.default })).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                }))
            }),
    );
    command::register(
        Command::new("canvas.stats", "Layer statistics")
            .description("Pixel statistics of a layer (default: active): transparent/opaque counts and the mean colour of the painted pixels. Use it to check your work.")
            .param(Param::integer("layer", "Layer id").optional())
            .hide_from_palette()
            .run_with(move |args| {
                let doc = ws.require()?;
                let layer = doc.find(doc.target(args.opt("layer")?)?)?;
                let (transparent, opaque, mean) = layer.raster.stats();
                Ok(command::json!({ "transparent": transparent, "opaque": opaque, "mean": color_hex(mean) }))
            }),
    );
    command::register(
        Command::new("image.size", "Image Size…")
            .category("Image")
            .keys("mod-alt-i")
            .description("Resamples every layer to width × height (give one to keep proportions).")
            .param(Param::integer("width", "Width").optional())
            .param(Param::integer("height", "Height").optional())
            .enabled_when(has_doc)
            .run_with(move |args| {
                let doc = ws.require()?;
                let (w0, h0) = doc.dims();
                let (w, h) = match (args.opt::<u32>("width")?, args.opt::<u32>("height")?) {
                    (None, None) if from_person() => {
                        dialog.set(Some(Dialog::ImageSize));
                        return Ok(Value::Null);
                    }
                    (None, None) => return Err("give width and/or height".into()),
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, (w as f32 * h0 as f32 / w0 as f32).round() as u32),
                    (None, Some(h)) => ((h as f32 * w0 as f32 / h0 as f32).round() as u32, h),
                };
                let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
                doc.history.transact("Image size", || doc.transform((w, h), |r| filters::resize(r, w, h)));
                doc.fit();
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("image.crop", "Crop to Selection")
            .category("Image")
            .description("Crops the canvas to the selection's bounds (or to x, y, w, h).")
            .param(Param::integer("x", "x").optional())
            .param(Param::integer("y", "y").optional())
            .param(Param::integer("w", "Width").optional())
            .param(Param::integer("h", "Height").optional())
            .enabled_when(has_selection)
            .run_with(move |args| {
                let doc = ws.require()?;
                let (x, y, w, h) = match (
                    args.opt::<u32>("x")?,
                    args.opt::<u32>("y")?,
                    args.opt::<u32>("w")?,
                    args.opt::<u32>("h")?,
                ) {
                    (Some(x), Some(y), Some(w), Some(h)) => (x, y, w, h),
                    _ => doc
                        .selection
                        .get_untracked()
                        .and_then(|m| m.bounds())
                        .ok_or("make a selection first (or give x, y, w, h)")?,
                };
                let (dw, dh) = doc.dims();
                let (w, h) = (w.min(dw.saturating_sub(x)).max(1), h.min(dh.saturating_sub(y)).max(1));
                doc.history.transact("Crop", || doc.transform((w, h), |r| filters::crop(r, x, y, w, h)));
                doc.fit();
                Ok(Value::Null)
            }),
    );
    let whole = |id: &'static str, label: &'static str, f: fn(&Raster) -> Raster, swap: bool| {
        command::register(Command::new(id, label).category("Image").enabled_when(has_doc).run_with(
            move |_| {
                let doc = ws.require()?;
                let (w, h) = doc.dims();
                let size = if swap { (h, w) } else { (w, h) };
                doc.history.transact(label, || doc.transform(size, f));
                if swap {
                    doc.fit();
                }
                Ok(Value::Null)
            },
        ));
    };
    whole("image.rotate-cw", "Rotate 90° Clockwise", |r| filters::rotate_90(r, true), true);
    whole("image.rotate-ccw", "Rotate 90° Counter-clockwise", |r| filters::rotate_90(r, false), true);
    whole("image.flip-h", "Flip Canvas Horizontal", filters::flip_horizontal, false);
    whole("image.flip-v", "Flip Canvas Vertical", filters::flip_vertical, false);
    command::register(
        Command::new("image.flatten", "Flatten Image").category("Image").enabled_when(has_doc).run_with(
            undoable(
                "Flatten image",
                Box::new(|doc, _| {
                    doc.flatten_all();
                    Ok(Value::Null)
                }),
            ),
        ),
    );
    command::register(
        Command::new("image.auto-levels", "Auto Levels")
            .category("Image")
            .keys("mod-shift-l")
            .description("Stretches the active layer's tones to the full range.")
            .enabled_when(has_doc)
            .run_with(undoable(
                "Auto levels",
                Box::new(|doc, _| {
                    let layer = doc.find(doc.active.get_untracked())?;
                    let adj = filters::auto_levels(&layer.raster);
                    doc.paint(layer.id, |r| filters::apply(r, &adj))?;
                    Ok(Value::Null)
                }),
            )),
    );
    for (id, label, keys, adj) in [
        ("image.invert", "Invert", "mod-i", Adjustment::Invert),
        ("image.desaturate", "Desaturate", "mod-shift-u", Adjustment::BlackWhite),
    ] {
        command::register(
            Command::new(id, label).category("Image").keys(keys).enabled_when(has_doc).run_with(undoable(
                label,
                Box::new(move |doc, _| {
                    doc.paint(doc.active.get_untracked(), |r| filters::apply(r, &adj))?;
                    Ok(Value::Null)
                }),
            )),
        );
    }

    // ---- layers ---------------------------------------------------------------------
    command::register(
        Command::new("layer.new", "New Layer")
            .category("Layer")
            .keys("mod-shift-n")
            .description("Adds an empty layer above the active one and makes it active. Returns its id.")
            .param(Param::string("name", "Name").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "New layer",
                Box::new(|doc, args| Ok(command::json!({ "id": doc.add_layer(args.opt("name")?, None) }))),
            )),
    );
    command::register(
        Command::new("layer.new-adjustment", "New adjustment layer")
            .description("Adds a non-destructive adjustment layer above the active one. `adjustment` is an object such as {\"kind\": \"hue_saturation\", \"hue\": 30, \"saturation\": 0.2, \"lightness\": 0}; canvas.info's `adjustments` lists every kind with its fields. Returns its id.")
            .param(Param::json("adjustment", "Adjustment"))
            .hide_from_palette()
            .enabled_when(has_doc)
            .run_with(undoable(
                "New adjustment layer",
                Box::new(|doc, args| {
                    let adj: Adjustment = serde_json::from_value(args.get("adjustment")?).map_err(|e| format!("bad adjustment: {e}"))?;
                    Ok(command::json!({ "id": doc.add_adjustment(adj) }))
                }),
            )),
    );
    command::register(
        Command::new("layer.set-adjustment", "Change adjustment")
            .description("Replaces an adjustment layer's settings (same format as layer.new-adjustment).")
            .param(Param::integer("layer", "Layer id").optional())
            .param(Param::json("adjustment", "Adjustment"))
            .hide_from_palette()
            .enabled_when(has_doc)
            .run_with(undoable(
                "Edit adjustment",
                Box::new(|doc, args| {
                    let id = doc.target(args.opt("layer")?)?;
                    if !doc.find(id)?.is_adjustment() {
                        return Err("that's not an adjustment layer".into());
                    }
                    let adj: Adjustment = serde_json::from_value(args.get("adjustment")?)
                        .map_err(|e| format!("bad adjustment: {e}"))?;
                    doc.set_adjustment(id, adj);
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("layer.duplicate", "Duplicate Layer")
            .category("Layer")
            .keys("mod-j")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Duplicate layer",
                Box::new(|doc, args| {
                    Ok(command::json!({ "id": doc.duplicate_layer(doc.target(args.opt("layer")?)?)? }))
                }),
            )),
    );
    command::register(
        Command::new("layer.delete", "Delete Layer")
            .category("Layer")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(move || ws.doc().is_some_and(|d| d.layers.with(Vec::len) > 1))
            .run_with(undoable(
                "Delete layer",
                Box::new(|doc, args| {
                    doc.delete_layer(doc.target(args.opt("layer")?)?)?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("layer.merge-down", "Merge Down")
            .category("Layer")
            .keys("mod-e")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Merge down",
                Box::new(|doc, args| {
                    doc.merge_down(doc.target(args.opt("layer")?)?)?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("layer.raise", "Bring Forward")
            .category("Layer")
            .keys("mod-]")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Bring forward",
                Box::new(|doc, args| {
                    doc.move_layer(doc.target(args.opt("layer")?)?, true);
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("layer.lower", "Send Backward")
            .category("Layer")
            .keys("mod-[")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(has_doc)
            .run_with(undoable(
                "Send backward",
                Box::new(|doc, args| {
                    doc.move_layer(doc.target(args.opt("layer")?)?, false);
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("layer.select", "Select layer")
            .description("Makes a layer active: drawing commands without a layer go to it.")
            .param(Param::integer("layer", "Layer id"))
            .hide_from_palette()
            .run_with(move |args| {
                let doc = ws.require()?;
                doc.active.set(doc.target(Some(args.get("layer")?))?);
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("layer.set", "Set layer properties")
            .description(format!(
                "Changes a layer's name, visibility, lock, opacity (0..1) or blend mode ({blends})."
            ))
            .param(Param::integer("layer", "Layer id").optional())
            .param(Param::string("name", "Name").optional())
            .param(Param::boolean("visible", "Visible").optional())
            .param(Param::boolean("locked", "Locked").optional())
            .param(Param::number("opacity", "Opacity 0..1").optional())
            .param(Param::string("blend", "Blend mode").optional())
            .hide_from_palette()
            .run_with(move |args| {
                let doc = ws.require()?;
                let id = doc.target(args.opt("layer")?)?;
                let blend = match args.opt::<String>("blend")? {
                    Some(b) => Some(
                        Blend::from_id(&b).ok_or(format!("unknown blend mode `{b}`; use one of {blends}"))?,
                    ),
                    None => None,
                };
                let (name, visible, locked) =
                    (args.opt::<String>("name")?, args.opt::<bool>("visible")?, args.opt::<bool>("locked")?);
                let opacity = args.opt::<f32>("opacity")?;
                doc.history.transact("Layer properties", || {
                    doc.edit_layer(id, |l| {
                        if let Some(n) = name {
                            l.name = n;
                        }
                        if let Some(v) = visible {
                            l.visible = v;
                        }
                        if let Some(v) = locked {
                            l.locked = v;
                        }
                        if let Some(o) = opacity {
                            l.opacity = o.clamp(0., 1.);
                        }
                        if let Some(b) = blend {
                            l.blend = b;
                        }
                    })
                });
                Ok(Value::Null)
            }),
    );

    // ---- select -----------------------------------------------------------------------
    command::register(
        Command::new("select.all", "All")
            .category("Select")
            .keys("mod-a")
            .yield_to_text_input()
            .description("Selects the whole canvas.")
            .enabled_when(has_doc)
            .run_with(undoable(
                "Select all",
                Box::new(|doc, _| {
                    doc.select_all();
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.none", "Deselect")
            .category("Select")
            .keys("mod-d")
            .description("Removes the selection: painting affects the whole layer again.")
            .enabled_when(has_selection)
            .run_with(undoable(
                "Deselect",
                Box::new(|doc, _| {
                    doc.deselect();
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.invert", "Inverse")
            .category("Select")
            .keys("mod-shift-i")
            .description("Selects everything that wasn't selected.")
            .enabled_when(has_doc)
            .run_with(undoable(
                "Select inverse",
                Box::new(|doc, _| {
                    doc.invert_selection();
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.rect", "Select rectangle")
            .description("Selects a rectangle (mode: replace, add, subtract or intersect). Painting, fills and filters then only change the selection.")
            .param(Param::number("x", "x"))
            .param(Param::number("y", "y"))
            .param(Param::number("w", "Width"))
            .param(Param::number("h", "Height"))
            .param(Param::string("mode", "Mode").optional())
            .hide_from_palette()
            .run_with(undoable(
                "Rectangular Marquee",
                Box::new(|doc, args| {
                    let (w, h) = doc.dims();
                    doc.select(Mask::rect(w, h, args.get("x")?, args.get("y")?, args.get("w")?, args.get("h")?), combine_arg(args)?);
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.ellipse", "Select ellipse")
            .description("Selects an ellipse centred at (cx, cy) with radii (rx, ry).")
            .param(Param::number("cx", "Centre x"))
            .param(Param::number("cy", "Centre y"))
            .param(Param::number("rx", "Radius x"))
            .param(Param::number("ry", "Radius y"))
            .param(Param::string("mode", "Mode").optional())
            .hide_from_palette()
            .run_with(undoable(
                "Elliptical Marquee",
                Box::new(|doc, args| {
                    let (w, h) = doc.dims();
                    doc.select(
                        Mask::ellipse(
                            w,
                            h,
                            args.get("cx")?,
                            args.get("cy")?,
                            args.get("rx")?,
                            args.get("ry")?,
                        ),
                        combine_arg(args)?,
                    );
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.polygon", "Select polygon")
            .description("Selects the polygon through `points` ([[x, y], …]), like the lasso.")
            .param(Param::json("points", "Points"))
            .param(Param::string("mode", "Mode").optional())
            .hide_from_palette()
            .run_with(undoable(
                "Lasso",
                Box::new(|doc, args| {
                    let (w, h) = doc.dims();
                    doc.select(Mask::polygon(w, h, &points(args)?), combine_arg(args)?);
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        Command::new("select.feather", "Feather")
            .category("Select")
            .keys("shift-f6")
            .description("Softens the selection's edge by `radius` pixels (default 8).")
            .param(Param::number("radius", "Radius (px)").optional())
            .enabled_when(has_selection)
            .run_with(undoable(
                "Feather",
                Box::new(|doc, args| {
                    let r = args.opt::<f32>("radius")?.unwrap_or(8.);
                    let mut m = (*doc.selection.get_untracked().ok_or("nothing is selected")?).clone();
                    m.feather(r);
                    doc.selection.set(Some(Rc::new(m)));
                    Ok(Value::Null)
                }),
            )),
    );

    // ---- filters ----------------------------------------------------------------------
    for spec in FILTERS {
        let dots = if spec.params.is_empty() { "" } else { "…" };
        let mut cmd = Command::new(format!("filter.{}", spec.id), format!("{}{dots}", spec.label))
            .category(format!("Filter › {}", spec.group))
            .description(format!(
                "{} Applies to the active layer, inside the selection if there is one. Undoable.",
                spec.description
            ))
            .enabled_when(has_doc);
        for p in spec.params {
            cmd = cmd.param(Param::number(p.id, p.label).optional());
        }
        command::register(cmd.run_with(move |args| {
            let doc = ws.require()?;
            if !spec.params.is_empty() && from_person() {
                dialog.set(Some(Dialog::Filter(spec.id)));
                return Ok(Value::Null);
            }
            let values = spec
                .params
                .iter()
                .map(|p| Ok(args.opt::<f32>(p.id)?.unwrap_or(p.default).clamp(p.min, p.max)))
                .collect::<Result<Vec<f32>, String>>()?;
            apply_filter(doc, spec, &values)?;
            Ok(Value::Null)
        }));
    }

    // ---- drawing (agents) --------------------------------------------------------------
    let draw = |id: &str, label: &str, description: &str| {
        Command::new(id.to_string(), label.to_string())
            .description(format!(
                "{description} Colours are #rrggbb or #rrggbbaa (default: the current colour). Draws on `layer` (default: active), inside the selection if there is one. Undoable."
            ))
            .param(Param::integer("layer", "Layer id").optional())
            .param(Param::string("color", "Colour").optional())
            .hide_from_palette()
    };
    command::register(
        draw(
            "draw.stroke",
            "Brush stroke",
            "Paints a soft round brush stroke through `points` ([[x, y], …]).",
        )
        .param(Param::json("points", "Points [[x, y], …]"))
        .param(Param::number("size", "Brush diameter in px").optional())
        .param(Param::number("hardness", "0 soft … 1 hard").optional())
        .param(Param::number("flow", "0..1").optional())
        .run_with(undoable(
            "Brush stroke",
            Box::new(move |doc, args| {
                let pts = points(args)?;
                let first = *pts.first().ok_or("give at least one point")?;
                let mut dab = ws.dab(false);
                dab.color = color_arg(args, &ws)?;
                if let Some(s) = args.opt::<f32>("size")? {
                    dab.radius = (s / 2.).max(0.5);
                }
                if let Some(v) = args.opt::<f32>("hardness")? {
                    dab.hardness = v.clamp(0., 1.);
                }
                if let Some(v) = args.opt::<f32>("flow")? {
                    dab.flow = v.clamp(0., 1.);
                }
                let spacing = ws.brush.spacing.get_untracked();
                doc.paint(doc.target(args.opt("layer")?)?, |r| {
                    let mut carry = 0.;
                    r.stroke_segment(first, first, &dab, spacing, &mut carry);
                    for w in pts.windows(2) {
                        r.stroke_segment(w[0], w[1], &dab, spacing, &mut carry);
                    }
                })?;
                Ok(Value::Null)
            }),
        )),
    );
    command::register(
        draw("draw.line", "Line", "Draws a hard antialiased line from (x1, y1) to (x2, y2).")
            .param(Param::number("x1", "x1"))
            .param(Param::number("y1", "y1"))
            .param(Param::number("x2", "x2"))
            .param(Param::number("y2", "y2"))
            .param(Param::number("width", "Width in px").optional())
            .run_with(undoable(
                "Line",
                Box::new(move |doc, args| {
                    let c = color_arg(args, &ws)?;
                    let (a, b) = ((args.get("x1")?, args.get("y1")?), (args.get("x2")?, args.get("y2")?));
                    let w = args.opt::<f32>("width")?.unwrap_or(4.);
                    doc.paint(doc.target(args.opt("layer")?)?, |r| r.line(a, b, w, c))?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        draw("draw.rect", "Rectangle", "Fills the rectangle at (x, y) of size (w, h).")
            .param(Param::number("x", "x"))
            .param(Param::number("y", "y"))
            .param(Param::number("w", "Width"))
            .param(Param::number("h", "Height"))
            .run_with(undoable(
                "Rectangle",
                Box::new(move |doc, args| {
                    let c = color_arg(args, &ws)?;
                    let (x, y, w, h) = (args.get("x")?, args.get("y")?, args.get("w")?, args.get("h")?);
                    doc.paint(doc.target(args.opt("layer")?)?, |r| r.fill_rect(x, y, w, h, c))?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        draw("draw.ellipse", "Ellipse", "Fills an ellipse centred at (cx, cy) with radii (rx, ry).")
            .param(Param::number("cx", "Centre x"))
            .param(Param::number("cy", "Centre y"))
            .param(Param::number("rx", "Radius x"))
            .param(Param::number("ry", "Radius y"))
            .run_with(undoable(
                "Ellipse",
                Box::new(move |doc, args| {
                    let c = color_arg(args, &ws)?;
                    let (cx, cy, rx, ry) =
                        (args.get("cx")?, args.get("cy")?, args.get("rx")?, args.get("ry")?);
                    doc.paint(doc.target(args.opt("layer")?)?, |r| r.fill_ellipse(cx, cy, rx, ry, c))?;
                    Ok(Value::Null)
                }),
            )),
    );
    command::register(
        draw(
            "draw.fill",
            "Flood fill",
            "Flood-fills the contiguous region around (x, y). Returns the number of pixels changed.",
        )
        .param(Param::integer("x", "x"))
        .param(Param::integer("y", "y"))
        .param(Param::integer("tolerance", "0..255 (default 32)").optional())
        .run_with(undoable(
            "Paint Bucket",
            Box::new(move |doc, args| {
                let c = color_arg(args, &ws)?;
                let (x, y): (u32, u32) = (args.get("x")?, args.get("y")?);
                let (w, h) = doc.dims();
                if x >= w || y >= h {
                    return Err("point is outside the canvas".into());
                }
                let tol = args.opt::<u8>("tolerance")?.unwrap_or(32);
                let n = doc.paint(doc.target(args.opt("layer")?)?, |r| r.flood_fill(x, y, c, tol))?;
                Ok(command::json!({ "changed": n }))
            }),
        )),
    );
    command::register(
        Command::new("draw.gradient", "Linear gradient")
            .description("Paints a linear gradient from (x1, y1) to (x2, y2) through `colors` (evenly spaced #rrggbb[aa] strings, at least two; default: the gradient tool's colours). Inside the selection if there is one. Undoable.")
            .param(Param::number("x1", "x1"))
            .param(Param::number("y1", "y1"))
            .param(Param::number("x2", "x2"))
            .param(Param::number("y2", "y2"))
            .param(Param::json("colors", "Colours").optional())
            .param(Param::integer("layer", "Layer id").optional())
            .hide_from_palette()
            .run_with(undoable(
                "Gradient",
                Box::new(move |doc, args| {
                    let stops = match args.opt::<Value>("colors")? {
                        Some(v) => {
                            let list = v.as_array().filter(|a| a.len() >= 2).ok_or("colors: at least two colours")?;
                            let n = (list.len() - 1) as f32;
                            list.iter()
                                .enumerate()
                                .map(|(i, c)| Ok((i as f32 / n, parse_color(c.as_str().ok_or("colours are strings")?)?)))
                                .collect::<Result<Vec<_>, String>>()?
                        }
                        None => ws.gradient_stops(),
                    };
                    let (a, b) = ((args.get("x1")?, args.get("y1")?), (args.get("x2")?, args.get("y2")?));
                    doc.paint(doc.target(args.opt("layer")?)?, |r| r.linear_gradient(a, b, &stops))?;
                    Ok(Value::Null)
                }),
            )),
    );
}
