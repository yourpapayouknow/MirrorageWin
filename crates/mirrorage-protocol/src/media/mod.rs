//! Apple 媒体协商：Offer、Ports/Answer 与 protobuf。

pub mod offer;
pub mod protobuf;
pub mod reply;

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

pub use offer::{Codec, Offer, OfferOptions, PixelFormats, VideoMode};
pub use reply::{Answer, Leg, MediaReply, Ports, ServerError, parse_reply};

/// 媒体协议错误。
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// 字段非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("媒体协议错误: ", "Media protocol error: "))]
    Protocol(String),
    /// 数据超过上限。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("媒体数据超过上限", "Media data exceeds the limit"))]
    TooLarge,
    /// I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
    /// 二进制 plist 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("plist 错误: ", "plist error: "))]
    Plist(String),
    /// zlib 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("zlib 错误: ", "zlib error: "))]
    Zlib(String),
}

/// 媒体结果类型。
pub type Result<T> = std::result::Result<T, MediaError>;

/// zlib 压缩。
fn zlib_compress(data: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data)?;
    encoder.finish().map_err(Into::into)
}

/// zlib 解压并限制输出。
fn zlib_decompress(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(data);
    let mut output = Vec::new();
    decoder
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut output)?;
    if output.len() > limit {
        return Err(MediaError::TooLarge);
    }
    Ok(output)
}
