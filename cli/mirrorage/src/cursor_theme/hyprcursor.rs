//! Hyprcursor 光标主题解析。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Cursor, Read};

use zip::ZipArchive;

use super::svg::SvgDoc;
use super::xcursor::{XCURSOR_NOMINAL_SIZE, xcursor_roles};
use super::{
    Frame, MAX_FILE_SIZE, SCALABLE_MAX_SIZE, SCALABLE_SCALES, Theme, path_base, path_dir,
    path_join, resolve_cursors,
};

struct HyprShape<'a> {
    zip_bytes: &'a [u8],
    hotspot_x: f32,
    hotspot_y: f32,
    nominal_size: f32,
    images: Vec<(i32, String)>,
    overrides: Vec<String>,
}

/// 解析文件集中的全部 Hyprcursor 主题。
pub fn parse_hyprcursor_themes(files: &BTreeMap<String, Vec<u8>>) -> Vec<Theme> {
    let mut manifests: BTreeMap<String, &[u8]> = BTreeMap::new();
    for (name, content) in files {
        match path_base(name) {
            "manifest.hl" => {
                manifests.insert(path_dir(name), content.as_slice());
            }
            "manifest.toml" => {
                let dir = path_dir(name);
                if !files.contains_key(&path_join(&dir, "manifest.hl")) {
                    manifests.insert(dir, content.as_slice());
                }
            }
            _ => {}
        }
    }

    let mut themes = Vec::new();
    for (root, manifest_bytes) in manifests {
        let manifest = parse_hypr_config(manifest_bytes);
        let Some(cursors_dir_val) = manifest
            .get("cursors_directory")
            .and_then(|v| v.first())
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        let directory = path_join(&root, cursors_dir_val);
        let mut shapes: HashMap<String, HyprShape<'_>> = HashMap::new();
        let mut overrides: HashMap<String, usize> = HashMap::new();
        let mut override_list: Vec<HyprShape<'_>> = Vec::new();

        for (name, content) in files {
            if path_dir(name) != directory {
                continue;
            }
            let Some(shape) = parse_hypr_shape(content) else {
                continue;
            };
            let base = path_base(name);
            let stem = base
                .rsplit_once('.')
                .map_or(base, |(prefix, _)| prefix)
                .to_owned();
            if !shape.overrides.is_empty() {
                let idx = override_list.len();
                for ov in &shape.overrides {
                    overrides.entry(ov.clone()).or_insert(idx);
                }
                override_list.push(HyprShape {
                    zip_bytes: shape.zip_bytes,
                    hotspot_x: shape.hotspot_x,
                    hotspot_y: shape.hotspot_y,
                    nominal_size: shape.nominal_size,
                    images: shape.images.clone(),
                    overrides: Vec::new(),
                });
            }
            shapes.insert(stem, shape);
        }

        let cursors = resolve_cursors(xcursor_roles(), |role_name| {
            if let Some(shape) = shapes.get(role_name) {
                return decode_hypr_shape(shape);
            }
            if let Some(&idx) = overrides.get(role_name) {
                return decode_hypr_shape(&override_list[idx]);
            }
            Vec::new()
        });
        if cursors.is_empty() {
            continue;
        }
        let mut name = if root == "." {
            String::new()
        } else {
            path_base(&root).to_owned()
        };
        if let Some(n) = manifest
            .get("name")
            .and_then(|v| v.first())
            .filter(|v| !v.is_empty())
        {
            name = n.clone();
        }
        themes.push(Theme {
            root,
            name,
            cursors,
        });
    }
    themes
}

/// 解析 Hyprcursor 键值对配置（`.hl` / `.toml`）。
fn parse_hypr_config(content: &[u8]) -> HashMap<String, Vec<String>> {
    let mut values: HashMap<String, Vec<String>> = HashMap::new();
    let text = String::from_utf8_lossy(content);
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() || key.starts_with('#') || key.starts_with('[') {
            continue;
        }
        let mut val = v.trim();
        let parsed = if let Some(first) = val.chars().next().filter(|&c| c == '"' || c == '\'') {
            let rest = &val[first.len_utf8()..];
            if let Some(end) = rest.find(first) {
                rest[..end].to_owned()
            } else {
                val.to_owned()
            }
        } else {
            let mut out = String::new();
            let bytes = val.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'#' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'#' {
                        out.push('#');
                        i += 2;
                        continue;
                    }
                    break;
                }
                out.push(bytes[i] as char);
                i += 1;
            }
            val = out.trim();
            val.to_owned()
        };
        values.entry(key.to_owned()).or_default().push(parsed);
    }
    values
}

fn parse_hypr_shape(content: &[u8]) -> Option<HyprShape<'_>> {
    if !content.starts_with(b"PK\x03\x04") {
        return None;
    }
    let mut archive = ZipArchive::new(Cursor::new(content)).ok()?;
    let meta = read_zip_entry(&mut archive, "meta.hl")
        .or_else(|| read_zip_entry(&mut archive, "meta.toml"))?;
    let values = parse_hypr_config(&meta);
    let number = |key: &str, fallback: f32| -> f32 {
        values
            .get(key)
            .and_then(|v| v.last())
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(fallback)
    };
    let mut images = Vec::new();
    if let Some(defs) = values.get("define_size") {
        for value in defs {
            for item in value.split(';') {
                let mut fields = item.split(',');
                let Some(sz) = fields.next() else { continue };
                let Some(file) = fields.next() else { continue };
                let size = sz.trim().parse::<i32>().unwrap_or(0);
                images.push((size, file.trim().to_owned()));
            }
        }
    }
    let mut overrides = Vec::new();
    if let Some(ovs) = values.get("define_override") {
        for value in ovs {
            for item in value.split(';') {
                let trimmed = item.trim();
                if !trimmed.is_empty() {
                    overrides.push(trimmed.to_owned());
                }
            }
        }
    }
    Some(HyprShape {
        zip_bytes: content,
        hotspot_x: number("hotspot_x", 0.0),
        hotspot_y: number("hotspot_y", 0.0),
        nominal_size: number("nominal_size", 1.0).clamp(0.1, 2.0),
        images,
        overrides,
    })
}

fn decode_hypr_shape(shape: &HyprShape<'_>) -> Vec<Frame> {
    let Some((_, first_file)) = shape.images.first() else {
        return Vec::new();
    };
    let Ok(mut archive) = ZipArchive::new(Cursor::new(shape.zip_bytes)) else {
        return Vec::new();
    };
    if first_file.ends_with(".svg") {
        let Some(svg_bytes) = read_zip_entry(&mut archive, first_file) else {
            return Vec::new();
        };
        let Some(doc) = SvgDoc::parse(&svg_bytes) else {
            return Vec::new();
        };
        let mut frames = Vec::new();
        for &scale in SCALABLE_SCALES {
            let side =
                ((XCURSOR_NOMINAL_SIZE * scale) / f64::from(shape.nominal_size)).round() as i64;
            if side <= 0 || side > i64::from(SCALABLE_MAX_SIZE) {
                continue;
            }
            let side_u = side as u32;
            let Some(image) = doc.render(side_u, side_u) else {
                continue;
            };
            frames.push(Frame {
                image,
                hotspot_x: (f64::from(shape.hotspot_x) * side as f64).round() as i32,
                hotspot_y: (f64::from(shape.hotspot_y) * side as f64).round() as i32,
                scale,
            });
        }
        return frames;
    }

    let mut frames = Vec::new();
    let mut seen = HashSet::new();
    for (size, file) in &shape.images {
        if *size <= 0 || seen.contains(size) || file.ends_with(".svg") {
            continue;
        }
        let Some(bytes) = read_zip_entry(&mut archive, file) else {
            continue;
        };
        let Ok(img) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) else {
            continue;
        };
        let rgba = img.to_rgba8();
        if (rgba.width() as usize) * (rgba.height() as usize) > MAX_FILE_SIZE / 4 {
            continue;
        }
        seen.insert(*size);
        let size_f = f64::from(*size);
        frames.push(Frame {
            image: rgba,
            hotspot_x: (f64::from(shape.hotspot_x) * size_f).round() as i32,
            hotspot_y: (f64::from(shape.hotspot_y) * size_f).round() as i32,
            scale: size_f * f64::from(shape.nominal_size) / XCURSOR_NOMINAL_SIZE,
        });
    }
    frames
}

fn read_zip_entry(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    let mut out = Vec::new();
    file.take(MAX_FILE_SIZE as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    if out.len() > MAX_FILE_SIZE {
        return None;
    }
    Some(out)
}
