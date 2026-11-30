//! macOS Mousecape `.cape` 光标主题解析。

use std::collections::BTreeMap;

use image::{GenericImageView, ImageFormat};
use plist::{Dictionary, Value};

use super::{Frame, MAX_FILE_SIZE, Theme, path_base, resolve_cursors};

fn cape_roles() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        ("default", &["com.apple.coregraphics.Arrow"]),
        (
            "context-menu",
            &["com.apple.cursor.24", "com.apple.coregraphics.ArrowCtx"],
        ),
        ("pointer", &["com.apple.cursor.13"]),
        ("grab", &["com.apple.cursor.12"]),
        ("grabbing", &["com.apple.cursor.11"]),
        (
            "alias",
            &["com.apple.cursor.2", "com.apple.coregraphics.Alias"],
        ),
        (
            "copy",
            &["com.apple.cursor.5", "com.apple.coregraphics.Copy"],
        ),
        ("not-allowed", &["com.apple.cursor.3"]),
        (
            "text",
            &[
                "com.apple.coregraphics.IBeam",
                "com.apple.coregraphics.IBeamXOR",
            ],
        ),
        ("vertical-text", &["com.apple.cursor.26"]),
        ("crosshair", &["com.apple.cursor.7", "com.apple.cursor.8"]),
        ("zoom-in", &["com.apple.cursor.42"]),
        ("zoom-out", &["com.apple.cursor.43"]),
        ("n-resize", &["com.apple.cursor.31", "com.apple.cursor.21"]),
        ("s-resize", &["com.apple.cursor.36", "com.apple.cursor.22"]),
        ("e-resize", &["com.apple.cursor.27", "com.apple.cursor.18"]),
        ("w-resize", &["com.apple.cursor.38", "com.apple.cursor.17"]),
        ("ne-resize", &["com.apple.cursor.29"]),
        ("nw-resize", &["com.apple.cursor.33"]),
        ("se-resize", &["com.apple.cursor.35"]),
        ("sw-resize", &["com.apple.cursor.37"]),
        ("ns-resize", &["com.apple.cursor.32", "com.apple.cursor.23"]),
        ("ew-resize", &["com.apple.cursor.28", "com.apple.cursor.19"]),
        ("nesw-resize", &["com.apple.cursor.30"]),
        ("nwse-resize", &["com.apple.cursor.34"]),
        (
            "col-resize",
            &["com.apple.cursor.19", "com.apple.cursor.28"],
        ),
        (
            "row-resize",
            &["com.apple.cursor.23", "com.apple.cursor.32"],
        ),
        ("move", &["com.apple.cursor.39"]),
        ("all-scroll", &["com.apple.cursor.39"]),
        ("help", &["com.apple.cursor.40"]),
        ("progress", &["com.apple.cursor.4"]),
        ("wait", &["com.apple.coregraphics.Wait"]),
    ]
}

/// 解析文件集中的全部 `.cape` 主题。
pub fn parse_cape_themes(files: &BTreeMap<String, Vec<u8>>) -> Vec<Theme> {
    let mut themes = Vec::new();
    for (name, content) in files {
        if !name.to_ascii_lowercase().ends_with(".cape") {
            continue;
        }
        let Ok(Value::Dictionary(dict)) = plist::from_bytes::<Value>(content) else {
            continue;
        };
        let Some(Value::Dictionary(cursor_map)) = dict.get("Cursors") else {
            continue;
        };
        let cursors = resolve_cursors(cape_roles(), |identifier| {
            let Some(Value::Dictionary(entry)) = cursor_map.get(identifier) else {
                return Vec::new();
            };
            decode_cape_cursor(entry)
        });
        if cursors.is_empty() {
            continue;
        }
        let base = path_base(name);
        let fallback = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
        let theme_name = dict
            .get("CapeName")
            .and_then(Value::as_string)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_owned();
        themes.push(Theme {
            root: name.clone(),
            name: theme_name,
            cursors,
        });
    }
    themes
}

fn plist_number(dict: &Dictionary, key: &str) -> Option<f64> {
    match dict.get(key)? {
        Value::Real(v) => Some(*v),
        Value::Integer(i) => i
            .as_signed()
            .map(|v| v as f64)
            .or_else(|| i.as_unsigned().map(|v| v as f64)),
        _ => None,
    }
}

fn decode_cape_cursor(dict: &Dictionary) -> Vec<Frame> {
    let points_wide = plist_number(dict, "PointsWide").unwrap_or(0.0);
    let points_high = plist_number(dict, "PointsHigh").unwrap_or(0.0);
    if points_wide <= 0.0 || points_high <= 0.0 {
        return Vec::new();
    }
    let count = (plist_number(dict, "FrameCount").unwrap_or(1.0) as u32).max(1);
    let hotspot_x = plist_number(dict, "HotSpotX").unwrap_or(0.0);
    let hotspot_y = plist_number(dict, "HotSpotY").unwrap_or(0.0);
    let Some(Value::Array(reps)) = dict.get("Representations") else {
        return Vec::new();
    };

    let mut best: BTreeMap<u32, Frame> = BTreeMap::new();
    for rep in reps {
        let Some(bytes) = rep.as_data() else {
            continue;
        };
        let format = if bytes.starts_with(b"\x89PNG") {
            ImageFormat::Png
        } else if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
            ImageFormat::Tiff
        } else {
            continue;
        };
        let Ok(img) = image::load_from_memory_with_format(bytes, format) else {
            continue;
        };
        let width = img.width();
        let height = img.height();
        if width == 0 || height < count || (width as usize) * (height as usize) > MAX_FILE_SIZE / 4
        {
            continue;
        }
        if best.contains_key(&width) {
            continue;
        }
        let frame_height = height / count;
        let first = img.view(0, 0, width, frame_height).to_image();
        let scale = f64::from(width) / points_wide;
        best.insert(
            width,
            Frame {
                image: first,
                hotspot_x: (hotspot_x * scale).round() as i32,
                hotspot_y: (hotspot_y * f64::from(height) / f64::from(count) / points_high).round()
                    as i32,
                scale,
            },
        );
    }
    best.into_values().collect()
}
