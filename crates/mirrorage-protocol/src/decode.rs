//! RFB 画面编码解码器。

use std::io::Read;

use flate2::{Decompress, FlushDecompress, Status};
use mirrorage_core::wire::{Reader, read_u8, read_u16_be, read_u32_be};

use crate::encoding::Encoding;
use crate::framebuffer::{Framebuffer, FramebufferError, Rect};

const MAX_COMPRESSED: usize = 128 << 20;
const MAX_INFLATED: usize = 512 << 20;
const HEXTILE_RAW: u8 = 1;
const HEXTILE_BACKGROUND: u8 = 2;
const HEXTILE_FOREGROUND: u8 = 4;
const HEXTILE_SUBRECTS: u8 = 8;
const HEXTILE_COLOURED: u8 = 16;

/// 解码错误。
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
    /// 帧缓冲失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("帧缓冲错误: ", "Framebuffer error: "))]
    Framebuffer(#[from] FramebufferError),
    /// zlib 数据非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("zlib 错误: ", "zlib error: "))]
    Zlib(String),
    /// 编码数据非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("编码数据非法: ", "Invalid encoding data: "))]
    Protocol(String),
    /// 数据超过上限。
    #[error("{_mrg_l0}{length}{_mrg_l1}{limit}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("消息长度 ", "Message length "), _mrg_l1 = mirrorage_core::locale::tr(" 超过 ", " exceeds the "), _mrg_l2 = mirrorage_core::locale::tr(" 字节上限", "-byte limit"))]
    TooLarge {
        /// 实际长度。
        length: usize,
        /// 上限。
        limit: usize,
    },
    /// 尚未实现的编码。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("不支持的编码: ", "Unsupported encoding: "))]
    UnsupportedEncoding(Encoding),
}

impl From<mirrorage_core::Error> for DecodeError {
    fn from(error: mirrorage_core::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// 可复用的编码解码状态。
#[derive(Default)]
pub(crate) struct Decoders {
    zlib: ZlibStream,
    zrle: ZlibStream,
    halftone: ZlibStream,
    gray: ZlibStream,
    thousands: ZlibStream,
    payload: Vec<u8>,
    tile: Vec<u8>,
}

impl Decoders {
    /// 解码一个像素矩形。
    pub(crate) fn decode(
        &mut self,
        stream: &mut impl Read,
        framebuffer: &mut Framebuffer,
        rect: Rect,
        encoding: Encoding,
    ) -> Result<(), DecodeError> {
        match encoding {
            Encoding::HEXTILE => self.decode_hextile(stream, framebuffer, rect),
            Encoding::ZLIB => {
                self.read_payload(stream)?;
                let expected = pixel_bytes(rect)?;
                self.zlib.reserve(expected);
                let data = self.zlib.inflate(&self.payload, expected)?;
                if data.len() != expected {
                    return Err(DecodeError::Protocol(mirrorage_core::loc!(
                        format,
                        "zlib 解压 {} 字节，期望 {expected}",
                        "zlib decompressed {} bytes, expected {expected}",
                        data.len()
                    )));
                }
                framebuffer.blit_bgra(rect, data)?;
                Ok(())
            }
            Encoding::ZRLE => {
                self.read_payload(stream)?;
                let limit = zrle_limit(rect);
                let data = self.zrle.inflate(&self.payload, limit)?;
                decode_zrle(data, &mut self.tile, framebuffer, rect)
            }
            Encoding::APPLE_HALFTONE | Encoding::APPLE_GRAY | Encoding::APPLE_THOUSANDS => {
                self.read_payload(stream)?;
                let (zlib, row_bytes, decode) = match encoding {
                    Encoding::APPLE_HALFTONE => (
                        &mut self.halftone,
                        (rect.width as usize).div_ceil(8),
                        blit_halftone as fn(&mut Framebuffer, Rect, &[u8], usize),
                    ),
                    Encoding::APPLE_GRAY => (
                        &mut self.gray,
                        (rect.width as usize).div_ceil(2),
                        blit_gray as fn(&mut Framebuffer, Rect, &[u8], usize),
                    ),
                    _ => (
                        &mut self.thousands,
                        rect.width as usize * 2,
                        blit_thousands as fn(&mut Framebuffer, Rect, &[u8], usize),
                    ),
                };
                let expected =
                    row_bytes
                        .checked_mul(rect.height as usize)
                        .ok_or(DecodeError::TooLarge {
                            length: usize::MAX,
                            limit: MAX_INFLATED,
                        })?;
                zlib.reserve(expected);
                let data = zlib.inflate(&self.payload, expected)?;
                if data.len() != expected {
                    return Err(DecodeError::Protocol(mirrorage_core::loc!(
                        format,
                        "{} 解压 {} 字节，期望 {expected}",
                        "{} decompressed {} bytes, expected {expected}",
                        encoding.name(),
                        data.len()
                    )));
                }
                decode(framebuffer, rect, data, row_bytes);
                Ok(())
            }
            other => Err(DecodeError::UnsupportedEncoding(other)),
        }
    }

    /// 读取带长度前缀的压缩负载，复用缓冲。
    fn read_payload(&mut self, stream: &mut impl Read) -> Result<(), DecodeError> {
        let length = read_u32_be(stream)? as usize;
        if length > MAX_COMPRESSED {
            return Err(DecodeError::TooLarge {
                length,
                limit: MAX_COMPRESSED,
            });
        }
        self.payload.clear();
        self.payload.resize(length, 0);
        stream.read_exact(&mut self.payload)?;
        Ok(())
    }

    /// 解码 Hextile。
    fn decode_hextile(
        &mut self,
        stream: &mut impl Read,
        framebuffer: &mut Framebuffer,
        rect: Rect,
    ) -> Result<(), DecodeError> {
        let mut background = [0_u8; 4];
        let mut foreground = [0_u8; 4];
        for tile_y in (0..rect.height).step_by(16) {
            let tile_height = 16.min(rect.height - tile_y);
            for tile_x in (0..rect.width).step_by(16) {
                let tile_width = 16.min(rect.width - tile_x);
                let subencoding = read_u8(stream)?;
                if subencoding & HEXTILE_RAW != 0 {
                    let bytes = tile_width as usize * tile_height as usize * 4;
                    self.tile.resize(bytes, 0);
                    stream.read_exact(&mut self.tile)?;
                    framebuffer.blit_bgra(
                        Rect::new(rect.x + tile_x, rect.y + tile_y, tile_width, tile_height),
                        &self.tile,
                    )?;
                    continue;
                }
                if subencoding & HEXTILE_BACKGROUND != 0 {
                    background = pixel_from_wire(read_u32_be(stream)?);
                }
                let tile = Rect::new(rect.x + tile_x, rect.y + tile_y, tile_width, tile_height);
                framebuffer.fill(tile, background);
                if subencoding & HEXTILE_FOREGROUND != 0 {
                    foreground = pixel_from_wire(read_u32_be(stream)?);
                }
                if subencoding & HEXTILE_SUBRECTS == 0 {
                    continue;
                }
                let count = read_u8(stream)?;
                let coloured = subencoding & HEXTILE_COLOURED != 0;
                for _ in 0..count {
                    let colour = if coloured {
                        pixel_from_wire(read_u32_be(stream)?)
                    } else {
                        foreground
                    };
                    let geometry = read_u16_be(stream)?;
                    let sub_x = u32::from(geometry >> 12);
                    let sub_y = u32::from((geometry >> 8) & 0x0f);
                    if sub_x >= tile_width || sub_y >= tile_height {
                        continue;
                    }
                    let sub_width = (u32::from((geometry >> 4) & 0x0f) + 1).min(tile_width - sub_x);
                    let sub_height = (u32::from(geometry & 0x0f) + 1).min(tile_height - sub_y);
                    framebuffer.fill(
                        Rect::new(
                            rect.x + tile_x + sub_x,
                            rect.y + tile_y + sub_y,
                            sub_width,
                            sub_height,
                        ),
                        colour,
                    );
                }
            }
        }
        Ok(())
    }
}

/// 跨矩形复用的 zlib 解压流。
pub(crate) struct ZlibStream {
    decompressor: Decompress,
    output: Vec<u8>,
    restart: bool,
}

impl Default for ZlibStream {
    fn default() -> Self {
        Self {
            decompressor: Decompress::new(true),
            output: Vec::with_capacity(64 * 1024),
            restart: false,
        }
    }
}

impl ZlibStream {
    /// 预留输出容量。
    fn reserve(&mut self, additional: usize) {
        self.output.reserve(additional);
    }

    /// 解压一段 zlib 数据并返回输出。
    pub(crate) fn inflate(
        &mut self,
        compressed: &[u8],
        limit: usize,
    ) -> Result<&[u8], DecodeError> {
        if self.restart {
            self.decompressor.reset(true);
            self.restart = false;
        }
        self.output.clear();

        let mut consumed = 0;
        let mut stream_end = false;
        loop {
            if self.output.len() == self.output.capacity() {
                self.output.reserve((64 * 1024).max(self.output.len()));
            }
            let before_in = self.decompressor.total_in();
            let before_out = self.decompressor.total_out();
            let status = self
                .decompressor
                .decompress_vec(
                    &compressed[consumed..],
                    &mut self.output,
                    FlushDecompress::Sync,
                )
                .map_err(|error| DecodeError::Zlib(error.to_string()))?;
            let used = (self.decompressor.total_in() - before_in) as usize;
            let produced = (self.decompressor.total_out() - before_out) as usize;
            consumed += used;
            if self.output.len() > limit {
                return Err(DecodeError::TooLarge {
                    length: self.output.len(),
                    limit,
                });
            }
            if status == Status::StreamEnd {
                stream_end = true;
                break;
            }
            if consumed == compressed.len() && produced == 0 {
                break;
            }
            if used == 0 && produced == 0 {
                if self.output.len() == self.output.capacity() {
                    self.output.reserve(64 * 1024);
                    continue;
                }
                return Err(DecodeError::Zlib(
                    mirrorage_core::locale::tr(
                        "zlib 解压无进展",
                        "zlib decompression made no progress",
                    )
                    .into(),
                ));
            }
        }
        if consumed != compressed.len() {
            return Err(DecodeError::Zlib(mirrorage_core::loc!(
                format,
                "zlib 输入剩余 {} 字节",
                "zlib input has {} trailing bytes",
                compressed.len() - consumed
            )));
        }
        if stream_end {
            self.restart = true;
        }
        Ok(&self.output)
    }
}

/// 解码 ZRLE。
fn decode_zrle(
    data: &[u8],
    tile: &mut Vec<u8>,
    framebuffer: &mut Framebuffer,
    rect: Rect,
) -> Result<(), DecodeError> {
    let mut reader = Reader::new(data);
    let mut palette = [[0_u8; 4]; 128];

    for tile_y in (0..rect.height).step_by(64) {
        let tile_height = 64.min(rect.height - tile_y);
        for tile_x in (0..rect.width).step_by(64) {
            let tile_width = 64.min(rect.width - tile_x);
            let subencoding = reader.u8()?;
            let rle = subencoding & 0x80 != 0;
            let palette_size = usize::from(subencoding & 0x7f);
            for entry in palette.iter_mut().take(palette_size) {
                *entry = compact_pixel(reader.take(3)?);
            }

            let count = tile_width as usize * tile_height as usize;
            tile.resize(count * 4, 0);
            if !rle && palette_size == 1 {
                fill_tile(tile, palette[0]);
            } else if !rle && palette_size == 0 {
                for pixel in tile.as_chunks_mut::<4>().0.iter_mut() {
                    *pixel = compact_pixel(reader.take(3)?);
                }
            } else if !rle {
                if palette_size > 16 {
                    return Err(DecodeError::Protocol(mirrorage_core::loc!(
                        format,
                        "ZRLE 调色板 {palette_size} 色超过 16",
                        "ZRLE palette of {palette_size} colors exceeds 16"
                    )));
                }
                let bits = if palette_size <= 2 {
                    1
                } else if palette_size <= 4 {
                    2
                } else {
                    4
                };
                let row_bytes = (tile_width as usize * bits).div_ceil(8);
                let packed = reader.take(row_bytes * tile_height as usize)?;
                let mask = ((1_u16 << bits) - 1) as u8;
                for row in 0..tile_height as usize {
                    let row_start = row * tile_width as usize * 4;
                    let source = &packed[row * row_bytes..(row + 1) * row_bytes];
                    for (column, pixel) in tile[row_start..row_start + tile_width as usize * 4]
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .enumerate()
                    {
                        let bit = column * bits;
                        let index = (source[bit / 8] >> (8 - bits - bit % 8)) & mask;
                        let index = usize::from(index);
                        if index >= palette_size {
                            return Err(DecodeError::Protocol(mirrorage_core::loc!(
                                format,
                                "ZRLE 调色板索引 {index} 越界",
                                "ZRLE palette index {index} out of bounds"
                            )));
                        }
                        *pixel = palette[index];
                    }
                }
            } else {
                let mut filled = 0;
                while filled < count {
                    let (colour, run) = if palette_size == 0 {
                        let colour = compact_pixel(reader.take(3)?);
                        let run = zrle_run(&mut reader, count - filled)?;
                        (colour, run)
                    } else {
                        let index_byte = reader.u8()?;
                        let index = usize::from(index_byte & 0x7f);
                        if index >= palette_size {
                            return Err(DecodeError::Protocol(mirrorage_core::loc!(
                                format,
                                "ZRLE 调色板索引 {index} 越界",
                                "ZRLE palette index {index} out of bounds"
                            )));
                        }
                        let run = if index_byte & 0x80 != 0 {
                            zrle_run(&mut reader, count - filled)?
                        } else {
                            1
                        };
                        (palette[index], run)
                    };
                    if filled + run > count {
                        return Err(DecodeError::Protocol(
                            mirrorage_core::locale::tr(
                                "ZRLE 游程超出 tile",
                                "ZRLE run exceeds tile",
                            )
                            .into(),
                        ));
                    }
                    for pixel in tile[filled * 4..(filled + run) * 4]
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                    {
                        *pixel = colour;
                    }
                    filled += run;
                }
            }

            framebuffer.blit_bgra(
                Rect::new(rect.x + tile_x, rect.y + tile_y, tile_width, tile_height),
                &tile[..count * 4],
            )?;
        }
    }

    if !reader.is_empty() {
        return Err(DecodeError::Protocol(mirrorage_core::loc!(
            format,
            "ZRLE 末尾剩余 {} 字节",
            "ZRLE has {} trailing bytes",
            reader.remaining()
        )));
    }
    Ok(())
}

/// 读取 ZRLE 游程长度。
fn zrle_run(reader: &mut Reader<'_>, remaining: usize) -> Result<usize, DecodeError> {
    let mut run = 1;
    loop {
        let value = reader.u8()?;
        run += usize::from(value);
        if run > remaining {
            return Err(DecodeError::Protocol(
                mirrorage_core::locale::tr("ZRLE 游程超出 tile", "ZRLE run exceeds tile").into(),
            ));
        }
        if value != 255 {
            return Ok(run);
        }
    }
}

/// 用单像素填满 tile。
fn fill_tile(tile: &mut [u8], colour: [u8; 4]) {
    for pixel in tile.as_chunks_mut::<4>().0.iter_mut() {
        *pixel = colour;
    }
}

/// 把 3 字节紧凑像素转为 BGRA。
fn compact_pixel(bytes: &[u8]) -> [u8; 4] {
    [bytes[0], bytes[1], bytes[2], 0xff]
}

/// 把线上 32 位像素转为 BGRA。
fn pixel_from_wire(value: u32) -> [u8; 4] {
    let pixel =
        (value >> 24) | ((value >> 8) & 0x0000_ff00) | ((value << 8) & 0x00ff_0000) | 0xff00_0000;
    pixel.to_le_bytes()
}

/// 计算 BGRA 像素字节数。
fn pixel_bytes(rect: Rect) -> Result<usize, DecodeError> {
    (rect.width as usize)
        .checked_mul(rect.height as usize)
        .and_then(|value| value.checked_mul(4))
        .ok_or(DecodeError::TooLarge {
            length: usize::MAX,
            limit: MAX_INFLATED,
        })
}

/// 计算 ZRLE 解压上限。
fn zrle_limit(rect: Rect) -> usize {
    let tiles = u64::from(rect.width.div_ceil(64)) * u64::from(rect.height.div_ceil(64));
    let limit = u64::from(rect.width) * u64::from(rect.height) * 5 + tiles * 384;
    usize::try_from(limit)
        .unwrap_or(MAX_INFLATED)
        .min(MAX_INFLATED)
}

/// 解码 Apple 半色调。
fn blit_halftone(framebuffer: &mut Framebuffer, rect: Rect, data: &[u8], row_bytes: usize) {
    let Some(clipped) = rect.clipped_to(framebuffer.width(), framebuffer.height()) else {
        return;
    };
    let stride = framebuffer.stride();
    let pixels = framebuffer.pixels_mut();
    for row in 0..clipped.height as usize {
        let source_row = (clipped.y - rect.y) as usize * row_bytes + row * row_bytes;
        let target_offset = (clipped.y as usize + row) * stride + clipped.x as usize * 4;
        let target = &mut pixels[target_offset..target_offset + clipped.width as usize * 4];
        for (column, pixel) in target.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source_column = (clipped.x - rect.x) as usize + column;
            let value = if data[source_row + source_column / 8] & (0x80 >> (source_column % 8)) != 0
            {
                0xff
            } else {
                0
            };
            *pixel = [value, value, value, 0xff];
        }
    }
}

/// 解码 Apple 灰度。
fn blit_gray(framebuffer: &mut Framebuffer, rect: Rect, data: &[u8], row_bytes: usize) {
    let Some(clipped) = rect.clipped_to(framebuffer.width(), framebuffer.height()) else {
        return;
    };
    let stride = framebuffer.stride();
    let pixels = framebuffer.pixels_mut();
    for row in 0..clipped.height as usize {
        let source_row = (clipped.y - rect.y) as usize * row_bytes + row * row_bytes;
        let target_offset = (clipped.y as usize + row) * stride + clipped.x as usize * 4;
        let target = &mut pixels[target_offset..target_offset + clipped.width as usize * 4];
        for (column, pixel) in target.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source_column = (clipped.x - rect.x) as usize + column;
            let byte = data[source_row + source_column / 2];
            let nibble = if source_column.is_multiple_of(2) {
                byte >> 4
            } else {
                byte & 0x0f
            };
            let value = if nibble == 15 { 0xff } else { nibble * 16 };
            *pixel = [value, value, value, 0xff];
        }
    }
}

/// 解码 Apple 千色。
fn blit_thousands(framebuffer: &mut Framebuffer, rect: Rect, data: &[u8], row_bytes: usize) {
    let Some(clipped) = rect.clipped_to(framebuffer.width(), framebuffer.height()) else {
        return;
    };
    let stride = framebuffer.stride();
    let pixels = framebuffer.pixels_mut();
    for row in 0..clipped.height as usize {
        let source_row = (clipped.y - rect.y) as usize * row_bytes + row * row_bytes;
        let target_offset = (clipped.y as usize + row) * stride + clipped.x as usize * 4;
        let target = &mut pixels[target_offset..target_offset + clipped.width as usize * 4];
        for (column, pixel) in target.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source_column = (clipped.x - rect.x) as usize + column;
            let offset = source_row + source_column * 2;
            let value = u16::from_be_bytes([data[offset], data[offset + 1]]);
            let red = expand_five(((value >> 10) & 0x1f) as u8);
            let green = expand_five(((value >> 5) & 0x1f) as u8);
            let blue = expand_five((value & 0x1f) as u8);
            *pixel = [blue, green, red, 0xff];
        }
    }
}

/// 5 位色扩展到 8 位。
fn expand_five(value: u8) -> u8 {
    value << 3 | value >> 2
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use flate2::{Compression, write::DeflateEncoder};

    use super::{Decoders, zrle_limit};
    use crate::encoding::Encoding;
    use crate::framebuffer::{Framebuffer, Rect};

    fn zlib_payload(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).expect("deflate 写入");
        let raw = encoder.finish().expect("deflate 结束");
        let mut compressed = vec![0x78, 0x9c];
        compressed.extend_from_slice(&raw);
        let mut payload = Vec::with_capacity(4 + compressed.len());
        payload.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        payload.extend_from_slice(&compressed);
        payload
    }

    #[test]
    fn decodes_zlib_rectangle() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let pixels = [0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
        let payload = zlib_payload(&pixels);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 2),
                Encoding::ZLIB,
            )
            .expect("zlib");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 255, 0xff]));
        assert_eq!(framebuffer.pixel(1, 1), Some([255, 255, 255, 0xff]));
    }

    #[test]
    fn decodes_zrle_solid_palette() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let payload = zlib_payload(&[1, 0, 0, 255]);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 2),
                Encoding::ZRLE,
            )
            .expect("zrle");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 255, 0xff]));
        assert_eq!(framebuffer.pixel(1, 1), Some([0, 0, 255, 0xff]));
    }

    #[test]
    fn decodes_zrle_runs() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let payload = zlib_payload(&[128, 0, 255, 0, 3]);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 2),
                Encoding::ZRLE,
            )
            .expect("zrle runs");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 255, 0, 0xff]));
        assert_eq!(framebuffer.pixel(1, 1), Some([0, 255, 0, 0xff]));
    }

    #[test]
    fn decodes_hextile_raw_tile() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let mut payload = vec![1];
        payload.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 2),
                Encoding::HEXTILE,
            )
            .expect("hextile");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 255, 0xff]));
        assert_eq!(framebuffer.pixel(1, 1), Some([255, 255, 255, 0xff]));
    }

    #[test]
    fn decodes_hextile_background_and_subrect() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let payload = vec![2 | 8, 0, 0, 255, 0, 1, 0x00, 0x00];
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 2),
                Encoding::HEXTILE,
            )
            .expect("hextile 子矩形");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 0, 0]));
        assert_eq!(framebuffer.pixel(1, 0), Some([0, 0, 255, 0xff]));
    }

    #[test]
    fn decodes_apple_thousands() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 1).expect("帧缓冲");
        let payload = zlib_payload(&[0x7c, 0x00, 0x03, 0xe0]);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 1),
                Encoding::APPLE_THOUSANDS,
            )
            .expect("thousands");
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 255, 0xff]));
        assert_eq!(framebuffer.pixel(1, 0), Some([0, 255, 0, 0xff]));
    }

    #[test]
    fn decodes_apple_gray() {
        let mut decoder = Decoders::default();
        let mut framebuffer = Framebuffer::new(2, 1).expect("帧缓冲");
        let payload = zlib_payload(&[0xf0]);
        decoder
            .decode(
                &mut Cursor::new(payload),
                &mut framebuffer,
                Rect::new(0, 0, 2, 1),
                Encoding::APPLE_GRAY,
            )
            .expect("gray");
        assert_eq!(framebuffer.pixel(0, 0), Some([255, 255, 255, 0xff]));
        assert_eq!(framebuffer.pixel(1, 0), Some([0, 0, 0, 0xff]));
    }

    #[test]
    fn zrle_limit_covers_pixel_data() {
        assert!(zrle_limit(Rect::new(0, 0, 64, 64)) >= 64 * 64 * 4);
    }
}
