//! Apple 光标图像 0x450：STORE/SELECT 缓存与 BGRA 像素。

use std::io::Read;

use flate2::read::ZlibDecoder;

/// 光标单边最大像素数。
pub const MAXIMUM_CURSOR_SIZE: u32 = 1024;
/// 压缩光标负载上限。
pub const MAXIMUM_CURSOR_COMPRESSED: usize = 1 << 20;

/// 光标图像；`pixels` 为 BGRA。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorImage {
    /// 服务器分配的缓存 ID。
    pub cache_id: u32,
    /// 宽。
    pub width: u32,
    /// 高。
    pub height: u32,
    /// 热点 X。
    pub hotspot_x: u16,
    /// 热点 Y。
    pub hotspot_y: u16,
    /// BGRA 像素。
    pub pixels: Vec<u8>,
}

impl CursorImage {
    /// 空光标（无效 STORE 或未知 SELECT）。
    pub const fn empty(cache_id: u32) -> Self {
        Self {
            cache_id,
            width: 0,
            height: 0,
            hotspot_x: 0,
            hotspot_y: 0,
            pixels: Vec::new(),
        }
    }
}

/// 光标解码错误。
#[derive(Debug, thiserror::Error)]
pub enum CursorError {
    /// 尺寸无效或超限。
    #[error("{_mrg_l0}{width}x{height}", _mrg_l0 = mirrorage_core::locale::tr("光标尺寸无效: ", "Invalid cursor dimensions: "))]
    InvalidSize {
        /// 宽。
        width: u32,
        /// 高。
        height: u32,
    },
    /// 解压失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("光标解压失败: ", "Cursor decompression failed: "))]
    Inflate(#[from] std::io::Error),
    /// 解压长度不符。
    #[error("{_mrg_l0}{actual}{_mrg_l1}{expected}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("光标解压长度 ", "Cursor decompressed length "), _mrg_l1 = mirrorage_core::locale::tr(" 与声明 ", " differs from declared "), _mrg_l2 = mirrorage_core::locale::tr(" 不符", ""))]
    InflateLength {
        /// 期望长度。
        expected: usize,
        /// 实际长度。
        actual: usize,
    },
}

/// 解码 STORE 光标负载。
pub fn decode_cursor(
    cache_id: u32,
    width: u16,
    height: u16,
    hotspot_x: u16,
    hotspot_y: u16,
    compressed: &[u8],
) -> Result<CursorImage, CursorError> {
    let width = u32::from(width);
    let height = u32::from(height);
    if width == 0 || height == 0 || width > MAXIMUM_CURSOR_SIZE || height > MAXIMUM_CURSOR_SIZE {
        return Err(CursorError::InvalidSize { width, height });
    }
    let pixels = width * height;
    let expected = pixels as usize * 5;
    let raw = inflate_cursor(compressed, expected)?;
    let mut image = vec![0_u8; pixels as usize * 4];
    let alpha = &raw[pixels as usize * 4..];
    for index in 0..pixels as usize {
        image[index * 4..index * 4 + 3].copy_from_slice(&raw[index * 4..index * 4 + 3]);
        image[index * 4 + 3] = alpha[index];
    }
    Ok(CursorImage {
        cache_id,
        width,
        height,
        hotspot_x,
        hotspot_y,
        pixels: image,
    })
}

/// 解压光标归档；Z_SYNC_FLUSH 流按声明长度停止。
fn inflate_cursor(compressed: &[u8], expected: usize) -> Result<Vec<u8>, CursorError> {
    if compressed.len() < 2 {
        return Err(CursorError::InflateLength {
            expected,
            actual: 0,
        });
    }
    let mut decoder = ZlibDecoder::new(compressed).take(expected as u64);
    let mut raw = Vec::with_capacity(expected);
    decoder.read_to_end(&mut raw)?;
    if raw.len() != expected {
        return Err(CursorError::InflateLength {
            expected,
            actual: raw.len(),
        });
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::{CursorError, decode_cursor};

    /// 2x2 光标：像素平面 + 独立 alpha 平面。
    #[test]
    fn decodes_cursor_pixels_and_alpha() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0, 0, 255, 0]);
        raw.extend_from_slice(&[0, 255, 0, 0]);
        raw.extend_from_slice(&[255, 0, 0, 0]);
        raw.extend_from_slice(&[255, 255, 255, 0]);
        raw.extend_from_slice(&[0x10, 0x20, 0x30, 0x40]);
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&raw).expect("write");
        let compressed = encoder.finish().expect("finish");
        let cursor = decode_cursor(1000, 2, 2, 1, 1, &compressed).expect("decode");
        assert_eq!(cursor.width, 2);
        assert_eq!(cursor.height, 2);
        assert_eq!(cursor.hotspot_x, 1);
        assert_eq!(cursor.hotspot_y, 1);
        assert_eq!(cursor.pixels.len(), 16);
        assert_eq!(&cursor.pixels[0..4], &[0, 0, 255, 0x10]);
        assert_eq!(&cursor.pixels[12..16], &[255, 255, 255, 0x40]);
    }

    /// 尺寸超限被拒绝。
    #[test]
    fn rejects_invalid_size() {
        let error = decode_cursor(1001, 2048, 2, 0, 0, &[0, 0]).expect_err("must reject");
        assert!(matches!(error, CursorError::InvalidSize { .. }));
    }

    /// 压缩数据不足被拒绝。
    #[test]
    fn rejects_short_stream() {
        let error = decode_cursor(1002, 2, 2, 0, 0, &[0x78]).expect_err("must reject");
        assert!(matches!(error, CursorError::InflateLength { .. }));
    }
}
