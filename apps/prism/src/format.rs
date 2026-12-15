//! The `.prism` document format: layers with their settings, losslessly.
//!
//! Layout: the magic bytes `PRISM\x01`, a little-endian `u32` length and a
//! JSON header (size, layers bottom first, active layer), then for each
//! pixel layer in order a `u32` length and its PNG.

use std::rc::Rc;

use ripplet_prism::engine::{Blend, Raster};
use ripplet_prism::filters::Adjustment;
use serde::{Deserialize, Serialize};

use crate::doc::{Adjust, Doc, Layer};

const MAGIC: &[u8] = b"PRISM\x01";

#[derive(Serialize, Deserialize)]
struct Header {
    width: u32,
    height: u32,
    active: usize,
    layers: Vec<LayerHeader>,
}

#[derive(Serialize, Deserialize)]
struct LayerHeader {
    name: String,
    visible: bool,
    locked: bool,
    opacity: f32,
    blend: Blend,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adjustment: Option<Adjustment>,
}

/// Encodes a document.
pub fn encode(doc: &Doc) -> Vec<u8> {
    let (width, height) = doc.dims();
    let layers = doc.layers.get_untracked();
    let active = layers.iter().position(|l| l.id == doc.active.get_untracked()).unwrap_or(0);
    let header = Header {
        width,
        height,
        active,
        layers: layers
            .iter()
            .map(|l| LayerHeader {
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                opacity: l.opacity,
                blend: l.blend,
                adjustment: l.adjust.as_ref().map(|a| a.adjustment.clone()),
            })
            .collect(),
    };
    let json = serde_json::to_vec(&header).expect("header serializes");
    let mut out = Vec::with_capacity(json.len() + 1024);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    for l in layers.iter().filter(|l| !l.is_adjustment()) {
        let png = l.raster.to_png();
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&png);
    }
    out
}

/// A decoded document: size, layers (bottom first, ids from 1) and the
/// index of the active layer.
pub struct Decoded {
    pub size: (u32, u32),
    pub layers: Vec<Layer>,
    pub active: usize,
}

/// Decodes a `.prism` file.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    let bad = || "not a Prism document (or a damaged one)".to_string();
    let rest = bytes.strip_prefix(MAGIC).ok_or_else(bad)?;
    let (len, rest) = take_len(rest).ok_or_else(bad)?;
    let json = rest.get(..len).ok_or_else(bad)?;
    let header: Header = serde_json::from_slice(json).map_err(|e| format!("bad header: {e}"))?;
    let mut rest = &rest[len..];
    let mut layers = Vec::new();
    for (i, h) in header.layers.into_iter().enumerate() {
        let raster = match &h.adjustment {
            Some(_) => Raster::new(0, 0),
            None => {
                let (len, after) = take_len(rest).ok_or_else(bad)?;
                let png = after.get(..len).ok_or_else(bad)?;
                rest = &after[len..];
                let r = Raster::from_image_bytes(png)?;
                if (r.width(), r.height()) != (header.width, header.height) {
                    return Err(format!("layer “{}” has the wrong size", h.name));
                }
                r
            }
        };
        layers.push(Layer {
            id: i as u64 + 1,
            name: h.name,
            visible: h.visible,
            locked: h.locked,
            opacity: h.opacity.clamp(0., 1.),
            blend: h.blend,
            raster: Rc::new(raster),
            adjust: h.adjustment.map(Adjust::new),
        });
    }
    if layers.is_empty() {
        return Err("the document has no layers".into());
    }
    let active = header.active.min(layers.len() - 1);
    Ok(Decoded { size: (header.width, header.height), layers, active })
}

fn take_len(bytes: &[u8]) -> Option<(usize, &[u8])> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;
    Some((u32::from_le_bytes(*len) as usize, rest))
}
