//! Windows 光标方案（`.inf`/`.reg`/`.theme`/`.crs`）与 `.cur`/`.ani` 解码。

use std::collections::{BTreeMap, HashMap, HashSet};

use image::{ImageFormat, Rgba, RgbaImage};

use super::{Frame, Theme, path_base, path_dir};

const WINDOWS_NOMINAL_SIZE: f64 = 32.0;

const WINDOWS_SCHEME_ROLES: &[&str] = &[
    "default",
    "help",
    "progress",
    "wait",
    "crosshair",
    "text",
    "",
    "not-allowed",
    "ns-resize",
    "ew-resize",
    "nwse-resize",
    "nesw-resize",
    "move",
    "",
    "pointer",
    "",
    "",
];

fn windows_value_role(key: &str) -> Option<&'static str> {
    match key.to_ascii_lowercase().as_str() {
        "arrow" => Some("default"),
        "help" => Some("help"),
        "appstarting" => Some("progress"),
        "wait" => Some("wait"),
        "crosshair" | "precisionhair" => Some("crosshair"),
        "ibeam" => Some("text"),
        "no" => Some("not-allowed"),
        "sizens" => Some("ns-resize"),
        "sizewe" => Some("ew-resize"),
        "sizenwse" => Some("nwse-resize"),
        "sizenesw" => Some("nesw-resize"),
        "sizeall" => Some("move"),
        "hand" => Some("pointer"),
        "pan" => Some("grab"),
        "grabbing" => Some("grabbing"),
        "zoom-in" => Some("zoom-in"),
        "zoom-out" => Some("zoom-out"),
        _ => None,
    }
}

#[derive(Default, Clone)]
struct WindowsScheme {
    name: String,
    roles: HashMap<String, String>,
}

#[derive(Default)]
struct WindowsSchemes {
    current: WindowsScheme,
    listed: Vec<WindowsScheme>,
}

impl WindowsSchemes {
    fn set_value(&mut self, name: &str, value: &str) {
        if name.is_empty() {
            self.current.name = value.to_owned();
            return;
        }
        let Some(role) = windows_value_role(name) else {
            return;
        };
        let file = windows_file_name(value);
        if file.is_empty() {
            return;
        }
        self.current.roles.insert(role.to_owned(), file);
    }

    fn add_list(&mut self, name: &str, list: &str) {
        let mut scheme = WindowsScheme {
            name: name.to_owned(),
            roles: HashMap::new(),
        };
        for (index, reference) in list.split(',').enumerate() {
            let Some(&role) = WINDOWS_SCHEME_ROLES.get(index) else {
                break;
            };
            let file = windows_file_name(reference);
            if !role.is_empty() && !file.is_empty() {
                scheme.roles.insert(role.to_owned(), file);
            }
        }
        self.listed.push(scheme);
    }

    fn finish(mut self) -> Vec<WindowsScheme> {
        if self.current.roles.is_empty() {
            return self.listed;
        }
        if let Some(existing) = self.listed.iter_mut().find(|s| s.name == self.current.name) {
            existing.roles = self.current.roles;
            self.listed
        } else {
            self.listed.push(self.current);
            self.listed
        }
    }
}

/// 解析文件集中的全部 Windows 光标主题。
pub fn parse_windows_themes(files: &BTreeMap<String, Vec<u8>>) -> Vec<Theme> {
    let cursor_files: Vec<&str> = files
        .keys()
        .map(String::as_str)
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower.ends_with(".cur") || lower.ends_with(".ani")
        })
        .collect();

    let mut themes = Vec::new();
    let mut seen = HashSet::new();

    for (name, content) in files {
        let lower = name.to_ascii_lowercase();
        let mut schemes = if lower.ends_with(".inf") {
            parse_windows_inf(&decode_windows_text(content))
        } else if lower.ends_with(".reg") {
            parse_windows_reg(&decode_windows_text(content))
        } else if lower.ends_with(".theme") {
            parse_windows_profile(&decode_windows_text(content))
        } else if lower.ends_with(".crs") {
            let stem = path_base(name)
                .rsplit_once('.')
                .map_or(path_base(name), |(s, _)| s);
            let mut list = parse_windows_profile(&decode_windows_text(content));
            for scheme in &mut list {
                scheme.name = stem.to_owned();
            }
            list
        } else {
            continue;
        };

        let dir = path_dir(name);
        let dir_name = if dir == "." { "" } else { path_base(&dir) };

        for scheme in schemes.drain(..) {
            let mut cursors = BTreeMap::new();
            let mut assignments = Vec::new();
            for (role, file) in scheme.roles {
                let Some(resolved) = resolve_windows_file(&cursor_files, &file, &dir) else {
                    continue;
                };
                let frames = decode_windows_cursor(&files[resolved]);
                if !frames.is_empty() {
                    assignments.push(format!("{role}={resolved}"));
                    cursors.insert(role, frames);
                }
            }
            assignments.sort();
            let key = assignments.join("\n");
            if cursors.is_empty() || seen.contains(&key) {
                continue;
            }
            seen.insert(key);
            let theme_name = [scheme.name.trim(), dir_name]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or("")
                .to_owned();
            themes.push(Theme {
                root: dir.clone(),
                name: theme_name,
                cursors,
            });
        }
    }

    if themes.is_empty()
        && cursor_files.len() == 1
        && let Some(only) = cursor_files.first()
    {
        let frames = decode_windows_cursor(&files[*only]);
        if !frames.is_empty() {
            let mut cursors = BTreeMap::new();
            cursors.insert("default".to_owned(), frames);
            themes.push(Theme {
                root: path_dir(only),
                name: String::new(),
                cursors,
            });
        }
    }

    themes
}

fn windows_file_name(reference: &str) -> String {
    let trimmed = reference.trim();
    let idx = trimmed.rfind(['\\', '/']).map_or(0, |i| i + 1);
    trimmed[idx..].to_ascii_lowercase()
}

fn resolve_windows_file<'a>(
    cursor_files: &[&'a str],
    file: &str,
    directory: &str,
) -> Option<&'a str> {
    let mut best: Option<&'a str> = None;
    let mut closeness = -1_i32;
    let prefix = format!("{directory}/");
    for &name in cursor_files {
        if path_base(name).to_ascii_lowercase() != file {
            continue;
        }
        let rank = if path_dir(name) == directory {
            2
        } else if directory == "." || name.starts_with(&prefix) {
            1
        } else {
            0
        };
        if rank > closeness {
            best = Some(name);
            closeness = rank;
        }
    }
    best
}

fn parse_windows_inf(content: &str) -> Vec<WindowsScheme> {
    let mut entries = Vec::new();
    let mut section = String::new();
    for line in windows_lines(content, true) {
        if let Some(rest) = line.strip_prefix('[') {
            section = rest
                .split(']')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            continue;
        }
        entries.push((section.clone(), line));
    }

    let mut values: HashMap<String, String> = HashMap::new();
    for (sec, text) in &entries {
        if sec != "strings" && !sec.starts_with("strings.") {
            continue;
        }
        let Some((k, v)) = text.split_once('=') else {
            continue;
        };
        let key = unquote_windows_field(k).to_ascii_lowercase();
        if sec == "strings" || !values.contains_key(&key) {
            values.insert(key, unquote_windows_field(v));
        }
    }

    let expand = |mut text: &str| -> String {
        let mut out = String::new();
        while let Some(start) = text.find('%') {
            let after = &text[start + 1..];
            let Some(end) = after.find('%') else {
                break;
            };
            out.push_str(&text[..start]);
            let key = &after[..end];
            if key.is_empty() {
                out.push('%');
            } else if let Some(val) = values.get(&key.to_ascii_lowercase()) {
                out.push_str(val);
            }
            text = &after[end + 1..];
        }
        out.push_str(text);
        out
    };

    let mut schemes = WindowsSchemes::default();
    for (_, text) in &entries {
        let fields = split_windows_fields(text);
        if fields.len() < 5 || !fields[0].eq_ignore_ascii_case("HKCU") {
            continue;
        }
        let key = expand(&fields[1]);
        if key.eq_ignore_ascii_case(r"Control Panel\Cursors\Schemes") {
            schemes.add_list(&expand(&fields[2]), &expand(&fields[4]));
        } else if key.eq_ignore_ascii_case(r"Control Panel\Cursors") {
            schemes.set_value(&expand(&fields[2]), &expand(&fields[4]));
        }
    }
    schemes.finish()
}

fn parse_windows_reg(content: &str) -> Vec<WindowsScheme> {
    let mut schemes = WindowsSchemes::default();
    let mut key = String::new();
    for line in windows_lines(content, false) {
        if let Some(rest) = line.strip_prefix('[') {
            key = rest.split(']').next().unwrap_or("").to_owned();
            continue;
        }
        let Some((name, value)) = parse_reg_value(&line) else {
            continue;
        };
        if key.eq_ignore_ascii_case(r"HKEY_CURRENT_USER\Control Panel\Cursors\Schemes") {
            schemes.add_list(&name, &value);
        } else if key.eq_ignore_ascii_case(r"HKEY_CURRENT_USER\Control Panel\Cursors") {
            schemes.set_value(&name, &value);
        }
    }
    schemes.finish()
}

fn parse_reg_value(line: &str) -> Option<(String, String)> {
    let (name, rest) = if let Some(r) = line.strip_prefix('@') {
        (String::new(), r)
    } else {
        read_reg_string(line)?
    };
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    if rest.starts_with('"') {
        let (val, _) = read_reg_string(rest)?;
        return Some((name, val));
    }
    let lower = rest.to_ascii_lowercase();
    let hex = lower.strip_prefix("hex(2):")?;
    let mut bytes = Vec::new();
    for item in hex.split(',') {
        let b = u8::from_str_radix(item.trim(), 16).ok()?;
        bytes.push(b);
    }
    let decoded = decode_utf16_le(&bytes);
    let trimmed = decoded.split('\0').next().unwrap_or("").to_owned();
    Some((name, trimmed))
}

fn read_reg_string(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '\\' => {
                if let Some((_, esc)) = chars.next() {
                    out.push(esc);
                }
            }
            '"' => return Some((out, &rest[i + 1..])),
            _ => out.push(ch),
        }
    }
    None
}

fn parse_windows_profile(content: &str) -> Vec<WindowsScheme> {
    let mut schemes = WindowsSchemes::default();
    let mut section = String::new();
    for line in windows_lines(content, false) {
        if let Some(rest) = line.strip_prefix('[') {
            section = rest.split(']').next().unwrap_or("").trim().to_owned();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if section.eq_ignore_ascii_case(r"Control Panel\Cursors") {
            let name = if key.eq_ignore_ascii_case("DefaultValue") {
                ""
            } else {
                key
            };
            schemes.set_value(name, val);
        } else if !section.is_empty() && key.eq_ignore_ascii_case("Path") {
            schemes.set_value(&section, val);
        }
    }
    schemes.finish()
}

fn windows_lines(content: &str, inline_comments: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for raw in content.split('\n') {
        let mut text = raw.trim().to_owned();
        if inline_comments {
            let mut quoted = false;
            if let Some(cut) = text.char_indices().find_map(|(i, c)| {
                if c == '"' {
                    quoted = !quoted;
                    None
                } else if c == ';' && !quoted {
                    Some(i)
                } else {
                    None
                }
            }) {
                text = text[..cut].trim().to_owned();
            }
        } else if text.starts_with(';') {
            text.clear();
        }
        if let Some(continued) = text.strip_suffix('\\') {
            pending.push_str(continued);
            continue;
        }
        let combined = if pending.is_empty() {
            text
        } else {
            let mut full = std::mem::take(&mut pending);
            full.push_str(&text);
            full
        };
        if !combined.is_empty() {
            lines.push(combined);
        }
    }
    lines
}

fn split_windows_fields(text: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == ',' && !quoted {
            fields.push(unquote_windows_field(&text[start..i]));
            start = i + 1;
        }
    }
    fields.push(unquote_windows_field(&text[start..]));
    fields
}

fn unquote_windows_field(text: &str) -> String {
    let trimmed = text.trim();
    let mut out = String::new();
    let mut quoted = false;
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if quoted && chars.peek() == Some(&'"') {
                out.push('"');
                chars.next();
            } else {
                quoted = !quoted;
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn decode_windows_text(content: &[u8]) -> String {
    if let Some(rest) = content.strip_prefix(&[0xff, 0xfe]) {
        decode_utf16_le(rest)
    } else if let Some(rest) = content.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        String::from_utf8_lossy(content).into_owned()
    }
}

fn decode_utf16_le(content: &[u8]) -> String {
    let units: Vec<u16> = content
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

/// 解码 `.cur` 或 `.ani`（RIFF ACON）光标文件。
pub fn decode_windows_cursor(data: &[u8]) -> Vec<Frame> {
    if !data.starts_with(b"RIFF") {
        return decode_cur(data);
    }
    if data.len() < 12 || &data[8..12] != b"ACON" {
        return Vec::new();
    }
    let mut icons = Vec::new();
    let mut sequence: Option<&[u8]> = None;
    for (id, payload) in riff_chunks(&data[12..]) {
        if id == *b"seq " {
            sequence = Some(payload);
        } else if id == *b"LIST" && payload.len() >= 4 && &payload[..4] == b"fram" {
            for (sub_id, sub_payload) in riff_chunks(&payload[4..]) {
                if sub_id == *b"icon" {
                    icons.push(sub_payload);
                }
            }
        }
    }
    if icons.is_empty() {
        return Vec::new();
    }
    let first = sequence
        .and_then(|seq| {
            (seq.len() >= 4).then(|| u32::from_le_bytes([seq[0], seq[1], seq[2], seq[3]]) as usize)
        })
        .filter(|&idx| idx < icons.len())
        .unwrap_or(0);
    decode_cur(icons[first])
}

fn riff_chunks(mut data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    while data.len() >= 8 {
        let id = [data[0], data[1], data[2], data[3]];
        let size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        if size > data.len() - 8 {
            break;
        }
        out.push((id, &data[8..8 + size]));
        let adv = (8 + size + (size % 2)).min(data.len());
        data = &data[adv..];
    }
    out
}

fn decode_cur(data: &[u8]) -> Vec<Frame> {
    if data.len() < 6 || u16::from_le_bytes([data[0], data[1]]) != 0 {
        return Vec::new();
    }
    let kind = u16::from_le_bytes([data[2], data[3]]);
    if kind != 1 && kind != 2 {
        return Vec::new();
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut best: BTreeMap<u32, (Frame, u16)> = BTreeMap::new();
    for index in 0..count {
        let start = 6 + index * 16;
        if start + 16 > data.len() {
            break;
        }
        let entry = &data[start..start + 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if offset.saturating_add(size) > data.len() {
            continue;
        }
        let Some((image, depth)) = decode_cursor_dib(&data[offset..offset + size]) else {
            continue;
        };
        let width = image.width();
        let height = image.height();
        if best
            .get(&width)
            .is_some_and(|(_, prev_depth)| *prev_depth >= depth)
        {
            continue;
        }
        let hx = i32::from(u16::from_le_bytes([entry[4], entry[5]])).min(width as i32 - 1);
        let hy = i32::from(u16::from_le_bytes([entry[6], entry[7]])).min(height as i32 - 1);
        best.insert(
            width,
            (
                Frame {
                    image,
                    hotspot_x: hx,
                    hotspot_y: hy,
                    scale: f64::from(width) / WINDOWS_NOMINAL_SIZE,
                },
                depth,
            ),
        );
    }
    best.into_values().map(|(frame, _)| frame).collect()
}

fn decode_cursor_dib(data: &[u8]) -> Option<(RgbaImage, u16)> {
    if data.starts_with(b"\x89PNG") {
        let img = image::load_from_memory_with_format(data, ImageFormat::Png).ok()?;
        if img.width() > 1024 || img.height() > 1024 {
            return None;
        }
        return Some((img.to_rgba8(), 32));
    }
    if data.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let width = i32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let height = i32::from_le_bytes([data[8], data[9], data[10], data[11]]) / 2;
    let depth = u16::from_le_bytes([data[14], data[15]]);
    let compression = u32::from_le_bytes([data[16], data[17], data[18], data[19]]);
    let colors_used = u32::from_le_bytes([data[32], data[33], data[34], data[35]]) as usize;
    if header_size < 40
        || header_size > data.len()
        || compression != 0
        || width <= 0
        || width > 1024
        || height <= 0
        || height > 1024
        || !matches!(depth, 1 | 4 | 8 | 24 | 32)
    {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    let palette_size = if depth <= 8 {
        let max_colors = 1_usize << depth;
        if colors_used > 0 && colors_used < max_colors {
            colors_used
        } else {
            max_colors
        }
    } else {
        0
    };
    let color_start = header_size + palette_size * 4;
    let stride = (w * usize::from(depth)).div_ceil(32) * 4;
    let mask_start = color_start + stride * h;
    let mask_stride = w.div_ceil(32) * 4;
    if mask_start + mask_stride * h > data.len() {
        return None;
    }

    let mut has_alpha = false;
    if depth == 32 {
        for y in 0..h {
            let row = &data[color_start + y * stride..color_start + y * stride + w * 4];
            if row.as_chunks::<4>().0.iter().any(|px| px[3] != 0) {
                has_alpha = true;
                break;
            }
        }
    }

    let mut image = RgbaImage::new(width as u32, height as u32);
    for y in 0..h {
        let row = &data[color_start + (h - 1 - y) * stride..];
        let mask = &data[mask_start + (h - 1 - y) * mask_stride..];
        for x in 0..w {
            let mut px = match depth {
                32 => [row[x * 4 + 2], row[x * 4 + 1], row[x * 4], row[x * 4 + 3]],
                24 => [row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 0],
                _ => {
                    let bit = x * usize::from(depth);
                    let shift = 8 - usize::from(depth) - (bit % 8);
                    let idx = (usize::from(row[bit / 8]) >> shift) & ((1 << depth) - 1);
                    if idx < palette_size {
                        let e = &data[header_size + idx * 4..];
                        [e[2], e[1], e[0], 0]
                    } else {
                        [0, 0, 0, 0]
                    }
                }
            };
            if !has_alpha {
                let mask_bit = (mask[x / 8] >> (7 - (x % 8))) & 1;
                if mask_bit == 0 {
                    px[3] = 255;
                } else if (px[0] | px[1] | px[2]) == 0 {
                    px = [0, 0, 0, 0];
                } else {
                    px = [0, 0, 0, 255];
                }
            }
            image.put_pixel(x as u32, y as u32, Rgba(px));
        }
    }
    Some((image, depth))
}
