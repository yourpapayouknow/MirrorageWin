//! SVG 光标光栅化：基于 `resvg` 渲染为非预乘 RGBA 图像。

use image::RgbaImage;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

/// 已解析的 SVG 文档尺寸与结构。
pub struct SvgDoc {
    tree: usvg::Tree,
}

impl SvgDoc {
    /// 解析 SVG 字节流。
    pub fn parse(data: &[u8]) -> Option<Self> {
        let options = usvg::Options::default();
        let tree = usvg::Tree::from_data(data, &options).ok()?;
        Some(Self { tree })
    }

    /// 原始声明宽度。
    pub fn width(&self) -> f64 {
        f64::from(self.tree.size().width())
    }

    /// 原始声明高度。
    pub fn height(&self) -> f64 {
        f64::from(self.tree.size().height())
    }

    /// 拉伸并光栅化到目标像素尺寸，输出直通 Alpha RGBA 图像。
    pub fn render(&self, width: u32, height: u32) -> Option<RgbaImage> {
        if width == 0 || height == 0 {
            return None;
        }
        let size = self.tree.size();
        if size.width() <= 0.0 || size.height() <= 0.0 {
            return None;
        }
        let mut pixmap = Pixmap::new(width, height)?;
        let sx = width as f32 / size.width();
        let sy = height as f32 / size.height();
        resvg::render(
            &self.tree,
            Transform::from_scale(sx, sy),
            &mut pixmap.as_mut(),
        );

        // tiny-skia 输出预乘 RGBA，PNG 编码要求非预乘（straight）RGBA。
        let mut raw = pixmap.take();
        for px in raw.as_chunks_mut::<4>().0 {
            let a = px[3];
            if a == 0 {
                px[0] = 0;
                px[1] = 0;
                px[2] = 0;
            } else if a < 255 {
                let a16 = u16::from(a);
                px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
                px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
                px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
            }
        }
        RgbaImage::from_raw(width, height, raw)
    }
}
