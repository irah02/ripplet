//! Everything Prism can do, as commands: menus, shortcuts, the palette, and
//! MCP tools so an AI agent can paint (`prism --mcp`).

use ripplet::command::Value;
use ripplet::prelude::*;
use ripplet_prism::engine::{Backdrop, Blend, Raster, lut_from};

use crate::doc::{Doc, Tool, color_hex, parse_color, to_color};

fn point(v: &Value) -> Result<(f32, f32), String> {
    let p = v.as_array().filter(|a| a.len() == 2).ok_or("points are [x, y] pairs")?;
    let n = |v: &Value| v.as_f64().map(|f| f as f32).ok_or("coordinates are numbers");
    Ok((n(&p[0])?, n(&p[1])?))
}

fn layer_json(doc: &Doc, l: &crate::doc::Layer) -> Value {
    command::json!({
        "id": l.id,
        "name": l.name,
        "visible": l.visible,
        "locked": l.locked,
        "opacity": l.opacity,
        "blend": l.blend.id(),
        "active": l.id == doc.active.get_untracked(),
    })
}

fn color_arg(args: &Args, doc: &Doc) -> Result<ripplet_prism::engine::Color, String> {
    match args.opt::<String>("color")? {
        Some(hex) => parse_color(&hex),
        None => Ok(to_color(doc.color.get_untracked())),
    }
}

pub fn register(doc: Doc) {
    let h = doc.history;
    let blends = Blend::ALL.iter().map(|b| b.id()).collect::<Vec<_>>().join(", ");

    // ---- tools ----------------------------------------------------------
    for tool in Tool::ALL {
        command::register(
            Command::new(format!("tool.{}", tool.id()), format!("{} tool", tool.label()))
                .category("Tools")
                .keys(tool.key())
                .no_automation()
                .run(move || doc.tool.set(tool)),
        );
    }
    command::register(
        Command::new("brush.bigger", "Bigger brush")
            .category("Tools")
            .keys("]")
            .no_automation()
            .run(move || doc.brush.size.update(|s| *s = (*s * 1.25).min(1000.))),
    );
    command::register(
        Command::new("brush.smaller", "Smaller brush")
            .category("Tools")
            .keys("[")
            .no_automation()
            .run(move || doc.brush.size.update(|s| *s = (*s / 1.25).max(1.))),
    );
    command::register(
        Command::new("color.swap", "Swap colours").category("Tools").keys("x").no_automation().run(
            move || {
                let (a, b) = (doc.color.get_untracked(), doc.secondary.get_untracked());
                batch(|| {
                    doc.color.set(b);
                    doc.secondary.set(a);
                });
            },
        ),
    );

    // ---- view -----------------------------------------------------------
    command::register(
        Command::new("view.zoom-in", "Zoom in")
            .category("View")
            .keys("mod-=")
            .no_automation()
            .run(move || doc.zoom_center(1.25)),
    );
    command::register(
        Command::new("view.zoom-out", "Zoom out")
            .category("View")
            .keys("mod--")
            .no_automation()
            .run(move || doc.zoom_center(0.8)),
    );
    command::register(
        Command::new("view.fit", "Fit on screen")
            .category("View")
            .keys("mod-0")
            .no_automation()
            .run(move || doc.fit()),
    );
    command::register(
        Command::new("view.actual", "Actual pixels").category("View").keys("mod-1").no_automation().run(
            move || {
                let z = doc.zoom.get_untracked();
                doc.zoom_center(1. / z);
            },
        ),
    );
    command::register(
        Command::new("view.backdrop", "Toggle transparency grid").category("View").no_automation().run(
            move || {
                doc.backdrop.update(|b| {
                    *b = if *b == Backdrop::Checker {
                        Backdrop::Solid([40, 40, 44, 255])
                    } else {
                        Backdrop::Checker
                    }
                })
            },
        ),
    );

    // ---- canvas (agents) --------------------------------------------------
    command::register(
        Command::new("canvas.info", "Canvas info")
            .description(
                "The canvas size, the layers (bottom first) with their ids, the current colour and brush.",
            )
            .hide_from_palette()
            .run_with(move |_| {
                let layers: Vec<Value> =
                    doc.layers.with_untracked(|ls| ls.iter().map(|l| layer_json(&doc, l)).collect());
                Ok(command::json!({
                    "width": doc.width,
                    "height": doc.height,
                    "coordinates": "pixels, origin top-left, x right, y down",
                    "layers": layers,
                    "color": color_hex(to_color(doc.color.get_untracked())),
                    "brush_size": doc.brush.size.get_untracked(),
                    "blend_modes": Blend::ALL.iter().map(|b| b.id()).collect::<Vec<_>>(),
                }))
            }),
    );
    command::register(
        Command::new("canvas.stats", "Layer statistics")
            .description("Pixel statistics of a layer (default: active): transparent and opaque pixel counts and the mean colour of the painted (non-transparent) pixels. Use it to check your drawing.")
            .param(Param::integer("layer", "Layer id").optional())
            .hide_from_palette()
            .run_with(move |args| {
                let layer = doc.find(doc.target(args.opt("layer")?)?)?;
                let (transparent, opaque, mean) = layer.raster.stats();
                Ok(command::json!({ "transparent": transparent, "opaque": opaque, "mean": color_hex(mean) }))
            }),
    );
    command::register(
        Command::new("canvas.export", "Export PNG")
            .category("File")
            .keys("mod-shift-e")
            .description("Saves the flattened image as a PNG. Without a path, saves to the Pictures folder. Returns the path.")
            .param(Param::string("path", "File path (.png)").optional())
            .run_with(move |args| {
                let path = match args.opt::<String>("path")? {
                    Some(p) => std::path::PathBuf::from(p),
                    None => {
                        let dir = dirs_pictures();
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs());
                        dir.join(format!("prism-{stamp}.png"))
                    }
                };
                std::fs::write(&path, doc.flattened().to_png()).map_err(|e| format!("{}: {e}", path.display()))?;
                toast::success(format!("Exported {}", path.display()));
                Ok(Value::String(path.display().to_string()))
            }),
    );
    command::register(
        Command::new("canvas.import", "Import image as layer")
            .category("File")
            .description("Opens a PNG/JPEG/WebP file as a new layer, placed at the top-left (cropped or padded to the canvas). Returns the layer id.")
            .param(Param::string("path", "Image file"))
            .undoable(h)
            .run_with(move |args| {
                let path: String = args.get("path")?;
                let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
                let img = Raster::from_image_bytes(&bytes)?;
                let mut fitted = Raster::new(doc.width, doc.height);
                fitted.merge_from(&pad(&img, doc.width, doc.height), 1., Blend::Normal);
                let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned());
                Ok(command::json!({ "id": doc.add_layer(name, Some(fitted)) }))
            }),
    );

    // ---- layers -----------------------------------------------------------
    command::register(
        Command::new("layer.new", "New layer")
            .category("Layer")
            .keys("mod-shift-n")
            .description("Adds an empty layer above the active one and makes it active. Returns its id.")
            .param(Param::string("name", "Name").optional())
            .undoable(h)
            .run_with(move |args| Ok(command::json!({ "id": doc.add_layer(args.opt("name")?, None) }))),
    );
    command::register(
        Command::new("layer.duplicate", "Duplicate layer")
            .category("Layer")
            .keys("mod-j")
            .param(Param::integer("layer", "Layer id").optional())
            .undoable(h)
            .run_with(move |args| {
                Ok(command::json!({ "id": doc.duplicate_layer(doc.target(args.opt("layer")?)?)? }))
            }),
    );
    command::register(
        Command::new("layer.delete", "Delete layer")
            .category("Layer")
            .param(Param::integer("layer", "Layer id").optional())
            .enabled_when(move || doc.layers.with(Vec::len) > 1)
            .undoable(h)
            .run_with(move |args| {
                doc.delete_layer(doc.target(args.opt("layer")?)?)?;
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("layer.merge-down", "Merge down")
            .category("Layer")
            .keys("mod-e")
            .param(Param::integer("layer", "Layer id").optional())
            .undoable(h)
            .run_with(move |args| {
                doc.merge_down(doc.target(args.opt("layer")?)?)?;
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("layer.raise", "Move layer up")
            .category("Layer")
            .keys("mod-]")
            .param(Param::integer("layer", "Layer id").optional())
            .undoable(h)
            .run_with(move |args| {
                doc.move_layer(doc.target(args.opt("layer")?)?, true);
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("layer.lower", "Move layer down")
            .category("Layer")
            .keys("mod-[")
            .param(Param::integer("layer", "Layer id").optional())
            .undoable(h)
            .run_with(move |args| {
                doc.move_layer(doc.target(args.opt("layer")?)?, false);
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("layer.select", "Select layer")
            .description("Makes a layer active: drawing commands without a layer go to it.")
            .param(Param::integer("layer", "Layer id"))
            .hide_from_palette()
            .run_with(move |args| {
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
            .undoable(h)
            .run_with(move |args| {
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
                });
                Ok(Value::Null)
            }),
    );

    // ---- drawing (agents) --------------------------------------------------
    let draw = |id: &str, label: &str, description: &str| {
        Command::new(id.to_string(), label.to_string())
            .description(format!("{description} Colours are #rrggbb or #rrggbbaa (default: the current colour). Draws on `layer` (default: active). Undoable."))
            .param(Param::integer("layer", "Layer id").optional())
            .param(Param::string("color", "Colour").optional())
            .hide_from_palette()
            .undoable(h)
    };
    command::register(
        draw(
            "draw.stroke",
            "Brush stroke",
            "Paints a brush stroke through `points` ([[x, y], …]) with the soft round brush.",
        )
        .param(Param::json("points", "Points [[x, y], …]"))
        .param(Param::number("size", "Brush diameter in px").optional())
        .param(Param::number("hardness", "0 soft … 1 hard").optional())
        .param(Param::number("flow", "0..1").optional())
        .run_with(move |args| {
            let pts: Vec<(f32, f32)> = args
                .get::<Value>("points")?
                .as_array()
                .ok_or("points must be an array")?
                .iter()
                .map(point)
                .collect::<Result<_, _>>()?;
            let first = *pts.first().ok_or("give at least one point")?;
            let mut dab = doc.dab(false);
            dab.color = color_arg(args, &doc)?;
            if let Some(s) = args.opt::<f32>("size")? {
                dab.radius = (s / 2.).max(0.5);
            }
            if let Some(v) = args.opt::<f32>("hardness")? {
                dab.hardness = v.clamp(0., 1.);
            }
            if let Some(v) = args.opt::<f32>("flow")? {
                dab.flow = v.clamp(0., 1.);
            }
            let spacing = doc.brush.spacing.get_untracked();
            doc.paint(doc.target(args.opt("layer")?)?, |r| {
                let mut carry = 0.;
                r.stroke_segment(first, first, &dab, spacing, &mut carry);
                for w in pts.windows(2) {
                    r.stroke_segment(w[0], w[1], &dab, spacing, &mut carry);
                }
            })?;
            Ok(Value::Null)
        }),
    );
    command::register(
        draw("draw.line", "Line", "Draws a hard antialiased line from (x1, y1) to (x2, y2).")
            .param(Param::number("x1", "x1"))
            .param(Param::number("y1", "y1"))
            .param(Param::number("x2", "x2"))
            .param(Param::number("y2", "y2"))
            .param(Param::number("width", "Width in px").optional())
            .run_with(move |args| {
                let c = color_arg(args, &doc)?;
                let (a, b) = ((args.get("x1")?, args.get("y1")?), (args.get("x2")?, args.get("y2")?));
                let w = args.opt::<f32>("width")?.unwrap_or(4.);
                doc.paint(doc.target(args.opt("layer")?)?, |r| r.line(a, b, w, c))?;
                Ok(Value::Null)
            }),
    );
    command::register(
        draw("draw.rect", "Rectangle", "Fills the rectangle at (x, y) of size (w, h).")
            .param(Param::number("x", "x"))
            .param(Param::number("y", "y"))
            .param(Param::number("w", "Width"))
            .param(Param::number("h", "Height"))
            .run_with(move |args| {
                let c = color_arg(args, &doc)?;
                let (x, y, w, hh) = (args.get("x")?, args.get("y")?, args.get("w")?, args.get("h")?);
                doc.paint(doc.target(args.opt("layer")?)?, |r| r.fill_rect(x, y, w, hh, c))?;
                Ok(Value::Null)
            }),
    );
    command::register(
        draw(
            "draw.ellipse",
            "Ellipse",
            "Fills an ellipse centred at (cx, cy) with radii (rx, ry); a circle when rx == ry.",
        )
        .param(Param::number("cx", "Centre x"))
        .param(Param::number("cy", "Centre y"))
        .param(Param::number("rx", "Radius x"))
        .param(Param::number("ry", "Radius y"))
        .run_with(move |args| {
            let c = color_arg(args, &doc)?;
            let (cx, cy, rx, ry) = (args.get("cx")?, args.get("cy")?, args.get("rx")?, args.get("ry")?);
            doc.paint(doc.target(args.opt("layer")?)?, |r| r.fill_ellipse(cx, cy, rx, ry, c))?;
            Ok(Value::Null)
        }),
    );
    command::register(
        draw(
            "draw.fill",
            "Flood fill",
            "Flood-fills the contiguous region around (x, y). Returns the number of pixels changed.",
        )
        .param(Param::integer("x", "x"))
        .param(Param::integer("y", "y"))
        .param(Param::integer("tolerance", "0..255 (default 24)").optional())
        .run_with(move |args| {
            let c = color_arg(args, &doc)?;
            let (x, y): (u32, u32) = (args.get("x")?, args.get("y")?);
            if x >= doc.width || y >= doc.height {
                return Err("point is outside the canvas".into());
            }
            let tol = args.opt::<u8>("tolerance")?.unwrap_or(24);
            let mut n = 0;
            doc.paint(doc.target(args.opt("layer")?)?, |r| n = r.flood_fill(x, y, c, tol))?;
            Ok(command::json!({ "changed": n }))
        }),
    );
    command::register(
        Command::new("draw.gradient", "Linear gradient")
            .description("Paints a linear gradient over the whole layer from (x1, y1) to (x2, y2) through `colors` (evenly spaced #rrggbb[aa] strings, at least two; default: the gradient panel's stops). Undoable.")
            .param(Param::number("x1", "x1")).param(Param::number("y1", "y1"))
            .param(Param::number("x2", "x2")).param(Param::number("y2", "y2"))
            .param(Param::json("colors", "Colours").optional())
            .param(Param::integer("layer", "Layer id").optional())
            .hide_from_palette()
            .undoable(h)
            .run_with(move |args| {
                let stops = match args.opt::<Value>("colors")? {
                    Some(v) => {
                        let list = v.as_array().filter(|a| a.len() >= 2).ok_or("colors: at least two colours")?;
                        let n = (list.len() - 1) as f32;
                        list.iter().enumerate().map(|(i, c)| {
                            Ok((i as f32 / n, parse_color(c.as_str().ok_or("colours are strings")?)?))
                        }).collect::<Result<Vec<_>, String>>()?
                    }
                    None => doc.gradient_stops(),
                };
                let (a, b) = ((args.get("x1")?, args.get("y1")?), (args.get("x2")?, args.get("y2")?));
                doc.paint(doc.target(args.opt("layer")?)?, |r| r.linear_gradient(a, b, &stops))?;
                Ok(Value::Null)
            }),
    );
    command::register(
        draw("draw.clear", "Clear layer", "Makes every pixel of the layer transparent.").run_with(
            move |args| {
                let (w, hh) = (doc.width, doc.height);
                doc.paint(doc.target(args.opt("layer")?)?, |r| *r = Raster::new(w, hh))?;
                Ok(Value::Null)
            },
        ),
    );
    command::register(
        Command::new("color.set", "Set colour")
            .description("Sets the current painting colour.")
            .param(Param::string("color", "#rrggbb or #rrggbbaa"))
            .hide_from_palette()
            .run_with(move |args| {
                let c = parse_color(&args.get::<String>("color")?)?;
                doc.color.set(crate::doc::from_color(c));
                Ok(Value::Null)
            }),
    );

    // ---- adjustments ------------------------------------------------------
    command::register(
        Command::new("adjust.curves", "Apply curves")
            .category("Adjust")
            .keys("mod-m")
            .description("Applies the Curves panel's tone curve to the active layer.")
            .undoable(h)
            .run_with(move |_| {
                let pts = doc.curve.get_untracked();
                let lut = lut_from(|x| ripplet::widgets::curve_eval(&pts, x));
                doc.paint(doc.active.get_untracked(), |r| r.apply_lut(&lut))?;
                Ok(Value::Null)
            }),
    );
    command::register(
        Command::new("adjust.invert", "Invert colours")
            .category("Adjust")
            .keys("mod-i")
            .undoable(h)
            .run_with(move |_| {
                let lut = lut_from(|x| 1. - x);
                doc.paint(doc.active.get_untracked(), |r| r.apply_lut(&lut))?;
                Ok(Value::Null)
            }),
    );

    h.commands();
}

/// Copies `img` into a `w`×`h` raster at the top-left (cropping or padding).
fn pad(img: &Raster, w: u32, h: u32) -> Raster {
    if img.width() == w && img.height() == h {
        return img.clone();
    }
    let mut out = Raster::new(w, h);
    let data = img.data();
    let mut bytes = out.data().to_vec();
    for y in 0..h.min(img.height()) {
        let n = w.min(img.width()) as usize * 4;
        let src = y as usize * img.width() as usize * 4;
        let dst = y as usize * w as usize * 4;
        bytes[dst..dst + n].copy_from_slice(&data[src..src + n]);
    }
    let png = {
        let buf = image::RgbaImage::from_raw(w, h, bytes).expect("size");
        let mut out = std::io::Cursor::new(Vec::new());
        buf.write_to(&mut out, image::ImageFormat::Png).expect("encode");
        out.into_inner()
    };
    out = Raster::from_image_bytes(&png).unwrap_or(out);
    out
}

fn dirs_pictures() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let pictures = home.join("Pictures");
    if pictures.is_dir() { pictures } else { home }
}
