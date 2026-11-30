//! Xcursor 二进制格式解析与角色名称映射。

use std::collections::{BTreeMap, HashMap, HashSet};

use image::RgbaImage;

use super::{Frame, Theme, index_theme_name, path_base, path_dir, resolve_cursors};

const XCURSOR_IMAGE_TYPE: u32 = 0xfffd_0002;
pub const XCURSOR_NOMINAL_SIZE: f64 = 24.0;

/// 标准角色到 X11/FreeDesktop/KDE/Xcursor 名称别名列表。
pub fn xcursor_roles() -> &'static [(&'static str, &'static [&'static str])] {
    &[
        (
            "default",
            &["default", "left_ptr", "arrow", "top_left_arrow"],
        ),
        ("context-menu", &["context-menu"]),
        (
            "pointer",
            &[
                "pointer",
                "hand2",
                "pointing_hand",
                "hand1",
                "hand",
                "e29285e634086352946a0e7090d73106",
                "9d800788f1b08800ae810202380a0822",
            ],
        ),
        (
            "grab",
            &["grab", "openhand", "5aca4d189052212118709018842178c0"],
        ),
        (
            "grabbing",
            &["grabbing", "closedhand", "208530c400c041818281048008011002"],
        ),
        (
            "alias",
            &[
                "alias",
                "dnd-link",
                "link",
                "3085a0e285430894940527032f8b26df",
                "640fb0e74195791501fd1ed57b41487f",
            ],
        ),
        (
            "copy",
            &[
                "copy",
                "dnd-copy",
                "1081e37283d90000800003c07f3ef6bf",
                "6407b0e94181790501fd1e167b474872",
            ],
        ),
        (
            "not-allowed",
            &[
                "not-allowed",
                "crossed_circle",
                "forbidden",
                "circle",
                "no-drop",
                "03b6e0fcb3499374a867c041f52298f0",
            ],
        ),
        ("text", &["text", "xterm", "ibeam"]),
        ("vertical-text", &["vertical-text"]),
        (
            "crosshair",
            &[
                "crosshair",
                "cross",
                "tcross",
                "cross_reverse",
                "diamond_cross",
            ],
        ),
        ("zoom-in", &["zoom-in"]),
        ("zoom-out", &["zoom-out"]),
        ("n-resize", &["n-resize", "top_side"]),
        ("s-resize", &["s-resize", "bottom_side"]),
        ("e-resize", &["e-resize", "right_side"]),
        ("w-resize", &["w-resize", "left_side"]),
        ("ne-resize", &["ne-resize", "top_right_corner"]),
        ("nw-resize", &["nw-resize", "top_left_corner"]),
        ("se-resize", &["se-resize", "bottom_right_corner"]),
        ("sw-resize", &["sw-resize", "bottom_left_corner"]),
        (
            "ns-resize",
            &[
                "ns-resize",
                "sb_v_double_arrow",
                "v_double_arrow",
                "size_ver",
                "00008160000006810000408080010102",
            ],
        ),
        (
            "ew-resize",
            &[
                "ew-resize",
                "sb_h_double_arrow",
                "h_double_arrow",
                "size_hor",
                "028006030e0e7ebffc7f7070c0600140",
            ],
        ),
        (
            "nesw-resize",
            &[
                "nesw-resize",
                "fd_double_arrow",
                "size_bdiag",
                "fcf1c3c7cd4491d801f1e1c78f100000",
            ],
        ),
        (
            "nwse-resize",
            &[
                "nwse-resize",
                "bd_double_arrow",
                "size_fdiag",
                "c7088f0f3e6c8088236ef8e1e3e70000",
            ],
        ),
        ("col-resize", &["col-resize", "split_h"]),
        ("row-resize", &["row-resize", "split_v"]),
        (
            "move",
            &[
                "move",
                "fleur",
                "size_all",
                "4498f0e0c1937ffe01fd06f973665830",
                "9081237383d90e509aa00f00170e968f",
            ],
        ),
        ("all-scroll", &["all-scroll"]),
        (
            "help",
            &[
                "help",
                "question_arrow",
                "whats_this",
                "5c6cd98b3f3ebcb1f9c7f1c204630408",
                "d9ce0ab605698f320427677b458ad60b",
            ],
        ),
        (
            "progress",
            &[
                "progress",
                "left_ptr_watch",
                "half-busy",
                "3ecb610c1bf2410f44200f48c40d3599",
                "00000000000000020006000e7e9ffc3f",
            ],
        ),
        ("wait", &["wait", "watch"]),
    ]
}

/// 解析文件集中的全部 Xcursor 主题。
pub fn parse_xcursor_themes(files: &BTreeMap<String, Vec<u8>>) -> Vec<Theme> {
    let mut roots: BTreeMap<String, HashMap<&str, &[u8]>> = BTreeMap::new();
    for (name, content) in files {
        let dir = path_dir(name);
        if path_base(&dir) != "cursors" || !content.starts_with(b"Xcur") {
            continue;
        }
        let root = path_dir(&dir);
        roots
            .entry(root)
            .or_default()
            .insert(path_base(name), content.as_slice());
    }
    let mut themes = Vec::new();
    for (root, entries) in roots {
        let cursors = resolve_cursors(xcursor_roles(), |name| {
            entries
                .get(name)
                .map(|data| decode_xcursor(data))
                .unwrap_or_default()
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

/// 解码单个 Xcursor 文件的多尺寸图像帧。
pub fn decode_xcursor(data: &[u8]) -> Vec<Frame> {
    if data.len() < 16 {
        return Vec::new();
    }
    let header_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let count = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    if header_size < 16 || count > 0x10000 || header_size.saturating_add(count * 12) > data.len() {
        return Vec::new();
    }
    let mut frames = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..count {
        let entry = &data[header_size + index * 12..header_size + (index + 1) * 12];
        let kind = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        let size = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
        let pos = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        if kind != XCURSOR_IMAGE_TYPE || seen.contains(&size) || size == 0 || pos + 36 > data.len()
        {
            continue;
        }
        let chunk = &data[pos..];
        let width = u32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]);
        let height = u32::from_le_bytes([chunk[20], chunk[21], chunk[22], chunk[23]]);
        if width == 0 || height == 0 || width > 0x7fff || height > 0x7fff {
            continue;
        }
        let byte_len = (width as usize) * (height as usize) * 4;
        if pos + 36 + byte_len > data.len() {
            continue;
        }
        let pixels = &chunk[36..36 + byte_len];
        let mut rgba = Vec::with_capacity(byte_len);
        for bgra in pixels.as_chunks::<4>().0 {
            // Xcursor 为预乘 BGRA，这里保留原 Alpha/通道顺序并转 RGBA。
            rgba.extend_from_slice(&[bgra[2], bgra[1], bgra[0], bgra[3]]);
        }
        let Some(image) = RgbaImage::from_raw(width, height, rgba) else {
            continue;
        };
        let hotspot_x = u32::from_le_bytes([chunk[24], chunk[25], chunk[26], chunk[27]]) as i32;
        let hotspot_y = u32::from_le_bytes([chunk[28], chunk[29], chunk[30], chunk[31]]) as i32;
        seen.insert(size);
        frames.push(Frame {
            image,
            hotspot_x,
            hotspot_y,
            scale: f64::from(size) / XCURSOR_NOMINAL_SIZE,
        });
    }
    frames
}
