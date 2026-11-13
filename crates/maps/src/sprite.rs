//! Our own icons, merged into the basemap's sprite by floord, once per map data version, in
//! memory: a new icon ships with floord instead of waiting for a data build.
//!
//! Ours win over an icon of the same name already in the data's sprite. The merged sprite is
//! served under a name carrying a hash of its contents (`/sprites/inlights-<hash>/light`), which
//! the style names: MapLibre appends `.json` and `@2x.png` itself, so a query string cannot
//! version it. If the merge fails, the style keeps the data's own sprite.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Cursor;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const SPRITE_PREFIX: &str = "inlights-";
const GAP: usize = 2;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$(($name,
            include_bytes!(concat!("../icons/1x/", $name, ".png")).as_slice(),
            include_bytes!(concat!("../icons/2x/", $name, ".png")).as_slice())),*]
    };
}

/// (name, 1x PNG, 2x PNG), made from inlights-maps' build/icons SVGs.
const ICONS: &[(&str, &[u8], &[u8])] = icons!(
    "inlights-gateway",
    "inlights-head",
    "inlights-head-lens-amber",
    "inlights-head-lens-green",
    "inlights-head-lens-red",
    "inlights-junction",
    "inlights-lamp",
    "inlights-parking",
    "inlights-pie-1-1",
    "inlights-pie-2-1",
    "inlights-pie-2-2",
    "inlights-pie-3-1",
    "inlights-pie-3-2",
    "inlights-pie-3-3",
    "inlights-pie-4-1",
    "inlights-pie-4-2",
    "inlights-pie-4-3",
    "inlights-pie-4-4",
    "inlights-pie-5-1",
    "inlights-pie-5-2",
    "inlights-pie-5-3",
    "inlights-pie-5-4",
    "inlights-pie-5-5",
    "inlights-pie-6-1",
    "inlights-pie-6-2",
    "inlights-pie-6-3",
    "inlights-pie-6-4",
    "inlights-pie-6-5",
    "inlights-pie-6-6",
    "inlights-pie-ring",
    "inlights-signal-grey",
    "inlights-signal",
);

const ICONS_JSON: &str = include_str!("../icons/icons.json");

/// An RGBA image.
#[derive(Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

pub fn decode(png_bytes: &[u8]) -> Result<Image, String> {
    let mut d = png::Decoder::new(Cursor::new(png_bytes));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size().ok_or("image too large")?];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width as usize, info.height as usize);
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed image was not expanded".into()),
    };
    if pixels.len() != w * h * 4 {
        return Err("the image's size does not match its pixels".into());
    }
    Ok(Image {
        width: w,
        height: h,
        pixels,
    })
}

pub fn encode(img: &Image) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&img.pixels).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn blit(dst: &mut Image, src: &Image, x: usize, y: usize) {
    let row = src.width * 4;
    for r in 0..src.height {
        let so = r * row;
        let d = ((y + r) * dst.width + x) * 4;
        dst.pixels[d..d + row].copy_from_slice(&src.pixels[so..so + row]);
    }
}

#[derive(Serialize)]
struct Entry {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    #[serde(rename = "pixelRatio")]
    pixel_ratio: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    sdf: bool,
}

struct Own {
    name: &'static str,
    img: Image,
    sdf: bool,
}

fn own_icons(ratio: usize) -> Result<Vec<Own>, String> {
    let meta: HashMap<String, Value> =
        serde_json::from_str(ICONS_JSON).map_err(|e| format!("icons.json: {e}"))?;
    ICONS
        .iter()
        .map(|(name, x1, x2)| {
            let img = decode(if ratio == 1 { x1 } else { x2 })
                .map_err(|e| format!("icon {name}@{ratio}x: {e}"))?;
            let sdf = meta
                .get(*name)
                .and_then(|m| m.get("sdf"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Ok(Own { name, img, sdf })
        })
        .collect()
}

/// The base sprite with our icons packed in rows below it.
fn merge(
    base_json: &[u8],
    base_png: &[u8],
    ratio: usize,
    own: &[Own],
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut index: BTreeMap<String, Value> =
        serde_json::from_slice(base_json).map_err(|e| format!("sprite index: {e}"))?;
    let base = decode(base_png).map_err(|e| format!("sprite image: {e}"))?;
    let width = base.width.max(256 * ratio);
    let mut order: Vec<&Own> = own.iter().collect();
    order.sort_by_key(|o| std::cmp::Reverse(o.img.height));
    let (mut x, mut y, mut shelf) = (GAP, base.height + GAP, 0);
    let mut at = Vec::new();
    for ic in order {
        let (w, h) = (ic.img.width, ic.img.height);
        if w + 2 * GAP > width {
            return Err(format!("icon {} is wider than the sprite", ic.name));
        }
        if x + w + GAP > width {
            (x, y, shelf) = (GAP, y + shelf + GAP, 0);
        }
        at.push((ic, x, y));
        x += w + GAP;
        shelf = shelf.max(h);
    }
    let height = if at.is_empty() {
        base.height
    } else {
        y + shelf + GAP
    };
    let mut out = Image {
        width,
        height,
        pixels: vec![0; width * height * 4],
    };
    blit(&mut out, &base, 0, 0);
    for (ic, x, y) in at {
        blit(&mut out, &ic.img, x, y);
        index.insert(
            ic.name.to_owned(),
            serde_json::to_value(Entry {
                x,
                y,
                width: ic.img.width,
                height: ic.img.height,
                pixel_ratio: ratio,
                sdf: ic.sdf,
            })
            .map_err(|e| e.to_string())?,
        );
    }
    let js = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
    Ok((js, encode(&out)?))
}

pub struct SpriteSet {
    /// What it was made from: the base files' sizes and times.
    pub key: String,
    /// `inlights-<hash>`, the name the style uses.
    pub name: String,
    /// light.json, light.png, light@2x.json, light@2x.png.
    pub files: HashMap<String, Vec<u8>>,
    /// Every icon in it.
    pub names: HashSet<String>,
}

const FILES: [&str; 4] = ["light.json", "light.png", "light@2x.json", "light@2x.png"];

pub fn sprite_key(dir: &Path) -> String {
    let mut s = dir.display().to_string();
    for f in FILES {
        match std::fs::metadata(dir.join(f)) {
            Ok(m) => {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                s.push_str(&format!("|{f}:{}:{t}", m.len()));
            }
            Err(_) => s.push_str(&format!("|{f}:-")),
        }
    }
    s
}

pub fn build(dir: &Path) -> Result<SpriteSet, String> {
    let mut set = SpriteSet {
        key: sprite_key(dir),
        name: String::new(),
        files: HashMap::new(),
        names: HashSet::new(),
    };
    let mut h = Sha256::new();
    for (suffix, ratio) in [("", 1), ("@2x", 2)] {
        let read = |ext: &str| {
            let p = dir.join(format!("light{suffix}.{ext}"));
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
        };
        let (js, img) = (read("json")?, read("png")?);
        let own = own_icons(ratio)?;
        let (mj, mp) = merge(&js, &img, ratio, &own)?;
        h.update(&mj);
        h.update(&mp);
        if ratio == 1 {
            let index: BTreeMap<String, Value> =
                serde_json::from_slice(&mj).map_err(|e| e.to_string())?;
            set.names = index.into_keys().collect();
        }
        set.files.insert(format!("light{suffix}.json"), mj);
        set.files.insert(format!("light{suffix}.png"), mp);
    }
    set.name = format!("{SPRITE_PREFIX}{}", &hex::encode(h.finalize())[..12]);
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_icons_go_below_the_base() {
        let base = Image {
            width: 64,
            height: 10,
            pixels: vec![255; 64 * 10 * 4],
        };
        let base_png = encode(&base).unwrap();
        let base_json = br#"{"road":{"x":0,"y":0,"width":4,"height":4,"pixelRatio":1}}"#;
        let own = own_icons(1).unwrap();
        let (js, png) = merge(base_json, &base_png, 1, &own).unwrap();
        let index: BTreeMap<String, Value> = serde_json::from_slice(&js).unwrap();
        assert!(index.contains_key("road"));
        assert_eq!(index.len(), 1 + ICONS.len());
        let pie = &index["inlights-pie-3-2"];
        assert_eq!(pie["sdf"], true);
        assert!(pie["y"].as_u64().unwrap() >= 12);
        assert!(index["inlights-lamp"].get("sdf").is_none());
        let img = decode(&png).unwrap();
        assert_eq!(img.width, 256);
        // The base is untouched at the top left.
        assert_eq!(&img.pixels[..4], &[255, 255, 255, 255]);
    }
}
