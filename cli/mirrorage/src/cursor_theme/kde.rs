//! KDE `cursors_scalable` SVG 光标主题解析。

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::svg::SvgDoc;
use super::xcursor::{XCURSOR_NOMINAL_SIZE, xcursor_roles};
use super::{
    Frame, SCALABLE_MAX_SIZE, SCALABLE_SCALES, Theme, index_theme_name, path_base, path_dir,
    path_join, resolve_cursors,
};

#[derive(Deserialize)]
struct KdeMetadataEntry {
    filename: String,
    hotspot_x: f64,
    hotspot_y: f64,
    nominal_size: f64,
}

/// 解析文件集中的全部 KDE 可缩放光标主题。
pub fn parse_kde_themes(files: &BTreeMap<String, Vec<u8>>) -> Vec<Theme> {
    let mut roots: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    for name in files.keys() {
        if path_base(name) != "metadata.json" {
            continue;
        }
        let dir = path_dir(name);
        let container = path_dir(&dir);
        if path_base(&container) != "cursors_scalable" {
            continue;
        }
        let root = path_dir(&container);
        roots
            .entry(root)
            .or_default()
            .insert(path_base(&dir).to_owned(), dir);
    }

    let mut themes = Vec::new();
    for (root, entries) in roots {
        let cursors = resolve_cursors(xcursor_roles(), |role_name| {
            let Some(dir) = entries.get(role_name) else {
                return Vec::new();
            };
            decode_kde_cursor(files, dir)
        });
        if cursors.is_empty() {
            continue;
        }
        let name = index_theme_name(files, &root);
        themes.push(Theme {
            root,
            name,
            cursors,
        });
    }
    themes
}

/// 按 KWin 规则将 SVG 光标光栅化为多倍率帧。
fn decode_kde_cursor(files: &BTreeMap<String, Vec<u8>>, dir: &str) -> Vec<Frame> {
    let Some(meta_bytes) = files.get(&path_join(dir, "metadata.json")) else {
        return Vec::new();
    };
    let Ok(entries) = serde_json::from_slice::<Vec<KdeMetadataEntry>>(meta_bytes) else {
        return Vec::new();
    };
    let Some(entry) = entries.first() else {
        return Vec::new();
    };
    if entry.nominal_size <= 0.0 {
        return Vec::new();
    }
    let Some(svg_bytes) = files.get(&path_join(dir, &entry.filename)) else {
        return Vec::new();
    };
    let Some(doc) = SvgDoc::parse(svg_bytes) else {
        return Vec::new();
    };
    let factor = XCURSOR_NOMINAL_SIZE / entry.nominal_size;
    let mut frames = Vec::new();
    for &scale in SCALABLE_SCALES {
        let width = ((doc.width() * factor).round() * scale).round() as i64;
        let height = ((doc.height() * factor).round() * scale).round() as i64;
        if width <= 0
            || height <= 0
            || width > i64::from(SCALABLE_MAX_SIZE)
            || height > i64::from(SCALABLE_MAX_SIZE)
        {
            continue;
        }
        let Some(image) = doc.render(width as u32, height as u32) else {
            continue;
        };
        frames.push(Frame {
            image,
            hotspot_x: (entry.hotspot_x * factor * scale).round() as i32,
            hotspot_y: (entry.hotspot_y * factor * scale).round() as i32,
            scale,
        });
    }
    frames
}
