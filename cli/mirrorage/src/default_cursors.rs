//! 内置默认矢量光标样式（移植自原仓库 `PointerShape.swift`）。

use std::collections::HashMap;

use mirrorage_win::SystemCursor;

use crate::cursor_theme::svg::SvgDoc;
use crate::standard_cursor::StandardCursor;

/// 原仓库 `PointerShape.arrow` 矢量路径（热点在原点 `(0, 0)`）。
const ARROW_PATH: &str = "M 0 -1.5 \
    C 0.40664 -1.5 0.79586 -1.334903 1.07848 -1.042533 \
    L 10.5422 8.7475 \
    C 11.118 9.3432 11.1019 10.2928 10.5063 10.8686 \
    C 10.2266 11.1389 9.8528 11.2901 9.4637 11.2901 \
    L 5.08348 11.2901 \
    C 4.70819 11.2901 4.34653 11.4307 4.06989 11.6843 \
    L 1.01359 14.4859 \
    C 0.40291 15.0457 -0.545943 15.0045 -1.105731 14.3938 \
    C -1.359322 14.1172 -1.5 13.7555 -1.5 13.3802 \
    L -1.5 0 \
    C -1.5 -0.828427 -0.828427 -1.5 0 -1.5 Z";

/// 按角色和窗口 DPI 倍率预渲染内置默认矢量光标集。
pub fn build_default_cursors(dpi_scale: u32) -> HashMap<String, SystemCursor> {
    let scale = f64::from(dpi_scale.max(1));
    let mut map = HashMap::new();

    let specs: &[(&str, &str, f64, f64, f64, f64)] = &[
        // (role, svg_body, min_x, min_y, width, height)
        (
            "default",
            &format!(
                r##"<path d="{ARROW_PATH}" fill="#1f2328" fill-opacity="0.88" stroke="#ffffff" stroke-width="1.2" stroke-linejoin="round"/>"##
            ),
            -3.0,
            -3.0,
            16.0,
            20.0,
        ),
        (
            "text",
            r##"<rect x="-1.5" y="-12" width="3" height="24" rx="1.5" fill="#1f2328" stroke="#ffffff" stroke-width="0.9"/>"##,
            -4.0,
            -14.0,
            8.0,
            28.0,
        ),
        (
            "vertical-text",
            r##"<rect x="-12" y="-1.5" width="24" height="3" rx="1.5" fill="#1f2328" stroke="#ffffff" stroke-width="0.9"/>"##,
            -14.0,
            -4.0,
            28.0,
            8.0,
        ),
        (
            "crosshair",
            r##"<path d="M -10 -1 H -1 V -10 H 1 V -1 H 10 V 1 H 1 V 10 H -1 V 1 H -10 Z" fill="#1f2328" stroke="#ffffff" stroke-width="0.9"/>"##,
            -12.0,
            -12.0,
            24.0,
            24.0,
        ),
        (
            "ew-resize",
            r##"<path d="M -11 0 L -4 -5 V -1.5 H 4 V -5 L 11 0 L 4 5 V 1.5 H -4 V 5 Z" fill="#1f2328" stroke="#ffffff" stroke-width="0.9" stroke-linejoin="round"/>"##,
            -13.0,
            -7.0,
            26.0,
            14.0,
        ),
        (
            "ns-resize",
            r##"<path d="M 0 -11 L 5 -4 H 1.5 V 4 H 5 L 0 11 L -5 4 H -1.5 V -4 H -5 Z" fill="#1f2328" stroke="#ffffff" stroke-width="0.9" stroke-linejoin="round"/>"##,
            -7.0,
            -13.0,
            14.0,
            26.0,
        ),
        (
            "nwse-resize",
            r##"<g transform="rotate(45)"><path d="M -11 0 L -4 -5 V -1.5 H 4 V -5 L 11 0 L 4 5 V 1.5 H -4 V 5 Z" fill="#1f2328" stroke="#ffffff" stroke-width="0.9" stroke-linejoin="round"/></g>"##,
            -11.0,
            -11.0,
            22.0,
            22.0,
        ),
        (
            "nesw-resize",
            r##"<g transform="rotate(-45)"><path d="M -11 0 L -4 -5 V -1.5 H 4 V -5 L 11 0 L 4 5 V 1.5 H -4 V 5 Z" fill="#1f2328" stroke="#ffffff" stroke-width="0.9" stroke-linejoin="round"/></g>"##,
            -11.0,
            -11.0,
            22.0,
            22.0,
        ),
        (
            "not-allowed",
            &format!(
                r##"<path d="{ARROW_PATH}" fill="#1f2328" fill-opacity="0.88" stroke="#ffffff" stroke-width="1.2" stroke-linejoin="round"/>
                <circle cx="13" cy="14" r="4.5" fill="#d1242f" stroke="#ffffff" stroke-width="1"/>
                <line x1="10.2" y1="11.2" x2="15.8" y2="16.8" stroke="#ffffff" stroke-width="1.3"/>"##
            ),
            -3.0,
            -3.0,
            22.0,
            23.0,
        ),
        (
            "copy",
            &format!(
                r##"<path d="{ARROW_PATH}" fill="#1f2328" fill-opacity="0.88" stroke="#ffffff" stroke-width="1.2" stroke-linejoin="round"/>
                <circle cx="13" cy="14" r="4.5" fill="#1a7f37" stroke="#ffffff" stroke-width="1"/>
                <path d="M 13 11.5 V 16.5 M 10.5 14 H 15.5" stroke="#ffffff" stroke-width="1.3"/>"##
            ),
            -3.0,
            -3.0,
            22.0,
            23.0,
        ),
    ];

    for &(role, body, min_x, min_y, w, h) in specs {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{min_x} {min_y} {w} {h}" width="{w}" height="{h}">{body}</svg>"#
        );
        let Some(doc) = SvgDoc::parse(svg.as_bytes()) else {
            continue;
        };
        let pw = ((w * scale).round() as u32).clamp(1, 256);
        let ph = ((h * scale).round() as u32).clamp(1, 256);
        let Some(rgba) = doc.render(pw, ph) else {
            continue;
        };
        let mut bgra = Vec::with_capacity((pw * ph * 4) as usize);
        for px in rgba.as_raw().as_chunks::<4>().0 {
            bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        let hx = ((-min_x * scale).round() as i32).clamp(0, pw as i32 - 1) as u32;
        let hy = ((-min_y * scale).round() as i32).clamp(0, ph as i32 - 1) as u32;
        if let Ok(sys) = SystemCursor::new(pw, ph, (hx, hy), &bgra) {
            map.insert(role.to_owned(), sys);
        }
    }

    map
}

/// 匹配内置默认样式对应的渲染键（无专用图标的角色回退为 `default`）。
pub fn default_role_for(cursor: Option<StandardCursor>) -> &'static str {
    let Some(c) = cursor else {
        return "default";
    };
    match c {
        StandardCursor::IBeam => "text",
        StandardCursor::VerticalIBeam => "vertical-text",
        StandardCursor::Crosshair => "crosshair",
        StandardCursor::ResizeLeft
        | StandardCursor::ResizeRight
        | StandardCursor::ResizeLeftRight => "ew-resize",
        StandardCursor::ResizeUp | StandardCursor::ResizeDown | StandardCursor::ResizeUpDown => {
            "ns-resize"
        }
        StandardCursor::ResizeUpLeftDownRight => "nwse-resize",
        StandardCursor::ResizeUpRightDownLeft => "nesw-resize",
        StandardCursor::OperationNotAllowed => "not-allowed",
        StandardCursor::DragCopy | StandardCursor::ZoomIn => "copy",
        _ => "default",
    }
}

#[cfg(test)]
mod tests {
    use super::build_default_cursors;

    #[test]
    fn renders_builtin_default_cursors() {
        let map = build_default_cursors(2);
        assert!(map.contains_key("default"));
        assert!(map.contains_key("text"));
        assert!(map.contains_key("ew-resize"));
    }
}
