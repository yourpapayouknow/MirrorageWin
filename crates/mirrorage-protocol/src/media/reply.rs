//! Apple 媒体 Ports/Answer 回复解析。

use std::fmt;

use plist::Value;

use super::protobuf;
use super::{MediaError, Result, zlib_decompress};

const MAX_NEGOTIATOR_BLOB: usize = 1 << 20;
const BLOB_KEY: &str = "avcMediaStreamNegotiatorMediaBlob";

/// 单路媒体端口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leg {
    /// UDP 端口。
    pub port: u16,
    /// 是否启用。
    pub enabled: bool,
    /// 是否 HDR。
    pub hdr: bool,
}

/// 服务器分配的媒体端口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// 音频。
    pub audio: Leg,
    /// 视频。
    pub video: Leg,
    /// 第二条视频。
    pub video2: Leg,
}

/// 视频 Answer。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// 服务端 SSRC。
    pub ssrc: u32,
    /// 编码画布宽度。
    pub width: u32,
    /// 编码画布高度。
    pub height: u32,
    /// 每帧条带数。
    pub tiles_per_frame: u32,
    /// LTRP 是否启用。
    pub ltrp_enabled: Option<bool>,
}

/// 服务器拒绝媒体流。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerError {
    /// 错误类型。
    pub kind: u32,
    /// 子码。
    pub sub_code: u32,
}

impl fmt::Display for ServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        mirrorage_core::loc!(
            write,
            formatter,
            "服务器拒绝媒体流（类型 {}，子码 {}）",
            "Server rejected media stream (type {}, subcode {})",
            self.kind,
            self.sub_code
        )
    }
}

impl std::error::Error for ServerError {}

/// 媒体流回复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaReply {
    /// 端口分配。
    Ports(Ports),
    /// 视频答案。
    Answer(Answer),
    /// 服务器拒绝。
    Error(ServerError),
}

/// 解析媒体流控制负载；输入包含 2 字节长度前缀。
pub fn parse_reply(payload: &[u8]) -> Result<MediaReply> {
    if payload.len() < 2 {
        return Err(MediaError::Protocol(
            mirrorage_core::locale::tr("媒体回复缺少长度", "Media response is missing its length")
                .into(),
        ));
    }
    let size = usize::from(u16::from_be_bytes([payload[0], payload[1]]));
    if size < 8 {
        return Err(MediaError::Protocol(
            mirrorage_core::locale::tr(
                "媒体回复短于 8 字节头",
                "Media response shorter than 8-byte header",
            )
            .into(),
        ));
    }
    if payload.len() < 2 + size {
        return Err(MediaError::Protocol(
            mirrorage_core::locale::tr("媒体回复被截断", "Media response truncated").into(),
        ));
    }
    let body = &payload[2..2 + size];
    let kind = u16::from_be_bytes([body[0], body[1]]);
    match kind {
        1 => {
            if body.len() < 26 {
                return Err(MediaError::Protocol(
                    mirrorage_core::locale::tr(
                        "端口回复不足 26 字节",
                        "Port response shorter than 26 bytes",
                    )
                    .into(),
                ));
            }
            let leg = |offset: usize| Leg {
                port: u16::from_be_bytes([body[offset], body[offset + 1]]),
                enabled: read_u32(body, offset + 2) & 1 != 0,
                hdr: read_u32(body, offset + 2) & 2 != 0,
            };
            Ok(MediaReply::Ports(Ports {
                audio: leg(8),
                video: leg(14),
                video2: leg(20),
            }))
        }
        2 => {
            if body.len() < 18 {
                return Err(MediaError::Protocol(
                    mirrorage_core::locale::tr(
                        "Answer 回复不足 18 字节头",
                        "Answer response shorter than 18-byte header",
                    )
                    .into(),
                ));
            }
            let audio_length = usize::from(u16::from_be_bytes([body[8], body[9]]));
            let video_length = usize::from(u16::from_be_bytes([body[10], body[11]]));
            let video2_length = usize::from(u16::from_be_bytes([body[12], body[13]]));
            let total = 18_usize
                .checked_add(audio_length)
                .and_then(|value| value.checked_add(video_length))
                .and_then(|value| value.checked_add(video2_length))
                .ok_or_else(|| {
                    MediaError::Protocol(
                        mirrorage_core::locale::tr("Answer 长度溢出", "Answer length overflow")
                            .into(),
                    )
                })?;
            if body.len() < total {
                return Err(MediaError::Protocol(
                    mirrorage_core::locale::tr("Answer 回复被截断", "Answer response truncated")
                        .into(),
                ));
            }
            let video_start = 18 + audio_length;
            let video_end = video_start + video_length;
            Ok(MediaReply::Answer(parse_video_answer(
                &body[video_start..video_end],
            )?))
        }
        3 => {
            if body.len() < 16 {
                return Err(MediaError::Protocol(
                    mirrorage_core::locale::tr(
                        "错误回复不足 16 字节",
                        "Error response shorter than 16 bytes",
                    )
                    .into(),
                ));
            }
            Ok(MediaReply::Error(ServerError {
                kind: read_u32(body, 8),
                sub_code: read_u32(body, 12),
            }))
        }
        other => Err(MediaError::Protocol(mirrorage_core::loc!(
            format,
            "未知媒体回复类型 {other}",
            "Unknown media response type {other}"
        ))),
    }
}

/// 读取大端 u32。
fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

/// 解析视频 Answer blob。
fn parse_video_answer(blob: &[u8]) -> Result<Answer> {
    if blob.is_empty() {
        return Ok(Answer::default());
    }
    let compressed = match media_blob_from_plist(blob)? {
        Some(data) => data,
        None => blob.to_vec(),
    };
    let raw = zlib_decompress(&compressed, MAX_NEGOTIATOR_BLOB)?;
    let fields = protobuf::parse(&raw)?;
    let streams = protobuf::messages(&fields, 5)?;
    let Some(stream) = streams.first() else {
        return Ok(Answer::default());
    };
    Ok(Answer {
        ssrc: u32::try_from(protobuf::uint(stream, 1).unwrap_or(0)).map_err(|_| {
            MediaError::Protocol(
                mirrorage_core::locale::tr("Answer SSRC 溢出", "Answer SSRC overflow").into(),
            )
        })?,
        width: u32::try_from(protobuf::uint(stream, 4).unwrap_or(0)).map_err(|_| {
            MediaError::Protocol(
                mirrorage_core::locale::tr("Answer 宽度溢出", "Answer width overflow").into(),
            )
        })?,
        height: u32::try_from(protobuf::uint(stream, 5).unwrap_or(0)).map_err(|_| {
            MediaError::Protocol(
                mirrorage_core::locale::tr("Answer 高度溢出", "Answer height overflow").into(),
            )
        })?,
        tiles_per_frame: u32::try_from(protobuf::uint(stream, 6).unwrap_or(0)).map_err(|_| {
            MediaError::Protocol(
                mirrorage_core::locale::tr("Answer 条带数溢出", "Answer band count overflow")
                    .into(),
            )
        })?,
        ltrp_enabled: protobuf::uint(stream, 7).map(|value| value != 0),
    })
}

/// 从二进制 plist 取媒体 blob；不是 plist 时返回 `None`。
fn media_blob_from_plist(blob: &[u8]) -> Result<Option<Vec<u8>>> {
    if let Ok(value) = plist::from_bytes::<Value>(blob)
        && let Some(dictionary) = value.as_dictionary()
    {
        let data = dictionary
            .get(BLOB_KEY)
            .and_then(Value::as_data)
            .ok_or_else(|| {
                MediaError::Protocol(
                    mirrorage_core::locale::tr(
                        "Answer plist 缺少媒体 blob",
                        "Answer plist is missing media blob",
                    )
                    .into(),
                )
            })?;
        return Ok(Some(data.to_vec()));
    }
    if let Some(index) = find(blob, b"bplist")
        && let Ok(value) = plist::from_bytes::<Value>(&blob[index..])
        && let Some(dictionary) = value.as_dictionary()
    {
        let data = dictionary
            .get(BLOB_KEY)
            .and_then(Value::as_data)
            .ok_or_else(|| {
                MediaError::Protocol(
                    mirrorage_core::locale::tr(
                        "Answer plist 缺少媒体 blob",
                        "Answer plist is missing media blob",
                    )
                    .into(),
                )
            })?;
        return Ok(Some(data.to_vec()));
    }
    Ok(None)
}

/// 查找子串。
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use plist::{Dictionary, Value};

    use super::{Answer, Leg, MediaReply, Ports, ServerError, parse_reply};
    use crate::media::protobuf::ProtoBuilder;
    use crate::media::zlib_compress;

    fn wrap(body: Vec<u8>) -> Vec<u8> {
        let mut payload = Vec::with_capacity(2 + body.len());
        payload.extend_from_slice(&(body.len() as u16).to_be_bytes());
        payload.extend_from_slice(&body);
        payload
    }

    #[test]
    fn parses_ports() {
        let mut body = vec![0_u8; 26];
        body[0..2].copy_from_slice(&1_u16.to_be_bytes());
        body[8..10].copy_from_slice(&5000_u16.to_be_bytes());
        body[10..14].copy_from_slice(&1_u32.to_be_bytes());
        body[14..16].copy_from_slice(&5001_u16.to_be_bytes());
        body[16..20].copy_from_slice(&3_u32.to_be_bytes());
        body[20..22].copy_from_slice(&5002_u16.to_be_bytes());
        let reply = parse_reply(&wrap(body)).expect("端口");
        assert_eq!(
            reply,
            MediaReply::Ports(Ports {
                audio: Leg {
                    port: 5000,
                    enabled: true,
                    hdr: false
                },
                video: Leg {
                    port: 5001,
                    enabled: true,
                    hdr: true
                },
                video2: Leg {
                    port: 5002,
                    enabled: false,
                    hdr: false
                },
            })
        );
    }

    #[test]
    fn parses_answer_blob() {
        let video = ProtoBuilder::new()
            .uint(1, 0xdead_beef)
            .uint(4, 2560)
            .uint(5, 1440)
            .uint(6, 1)
            .uint(7, 0);
        let blob = ProtoBuilder::new()
            .uint(1, 1)
            .message(5, &video)
            .into_bytes();
        let compressed = zlib_compress(&blob).expect("压缩");
        let mut dictionary = Dictionary::new();
        dictionary.insert(
            "avcMediaStreamNegotiatorMediaBlob".into(),
            Value::Data(compressed),
        );
        let mut plist_bytes = Vec::new();
        Value::Dictionary(dictionary)
            .to_writer_binary(&mut plist_bytes)
            .expect("plist");
        let mut body = vec![0_u8; 18];
        body[0..2].copy_from_slice(&2_u16.to_be_bytes());
        body[10..12].copy_from_slice(&(plist_bytes.len() as u16).to_be_bytes());
        body.extend_from_slice(&plist_bytes);
        let reply = parse_reply(&wrap(body)).expect("Answer");
        assert_eq!(
            reply,
            MediaReply::Answer(Answer {
                ssrc: 0xdead_beef,
                width: 2560,
                height: 1440,
                tiles_per_frame: 1,
                ltrp_enabled: Some(false),
            })
        );
    }

    #[test]
    fn parses_server_error_and_rejects_truncation() {
        let mut body = vec![0_u8; 16];
        body[0..2].copy_from_slice(&3_u16.to_be_bytes());
        body[8..12].copy_from_slice(&1_u32.to_be_bytes());
        body[12..16].copy_from_slice(&1_u32.to_be_bytes());
        assert_eq!(
            parse_reply(&wrap(body)).expect("错误"),
            MediaReply::Error(ServerError {
                kind: 1,
                sub_code: 1
            })
        );
        assert!(parse_reply(&[0, 8, 0]).is_err());
        assert!(parse_reply(&[0, 20, 0, 1]).is_err());
        assert!(parse_reply(&[]).is_err());
    }
}
