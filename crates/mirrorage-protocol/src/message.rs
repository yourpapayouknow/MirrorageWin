//! RFB 客户端消息与服务器画面消息。

use std::collections::HashMap;
use std::io::{Read, Write};

use mirrorage_core::wire::{Reader, discard, read_exact_vec, read_u8, read_u16_be, read_u32_be};

use crate::cursor::{CursorImage, MAXIMUM_CURSOR_COMPRESSED, decode_cursor};
use crate::decode::{DecodeError, Decoders};
use crate::display::{DisplayError, DisplayLayout, parse_display_layout};
use crate::encoding::Encoding;
use crate::filecopy::{FileCopyError, FileCopyMessage, read_message_after_type};
use crate::framebuffer::{Framebuffer, FramebufferError, Rect};
use crate::mvs;
use crate::pasteboard::{
    Clipboard, ClipboardFlavor, ClipboardItem, ClipboardTag, FILE_URL, MAX_PASTEBOARD,
    PasteboardError, build_pasteboard_archive, compress_pasteboard, inflate_pasteboard,
    parse_pasteboard_archive,
};
use crate::pixel_format::PixelFormat;
use crate::text::decode_desktop_name;

const MAX_CUT_TEXT: usize = 8 << 20;
const MAX_DESKTOP_NAME: usize = 1 << 20;
const MAX_RAW_PAYLOAD: usize = 256 << 20;
const MAX_MVS_PAYLOAD: usize = 64 << 20;
const REKEY_BYTES: usize = 36;
/// 1101 显示器信息头长度。
const DISPLAY_INFO_HEADER: usize = 10;
/// 1101 单条显示器信息记录长度。
const DISPLAY_INFO_RECORD: usize = 0x1c;
/// 无障碍消息头长度。
const ACCESSIBILITY_HEADER: usize = 14;
const MAX_DRAG: usize = 0x63f_ffff;
const MAX_DROP_PATH: usize = 1023;
const MAX_DRAG_SENT: usize = 7 << 20;

pub const DRAG_EVENT: u8 = 0x20;

/// 编码文件拖拽公告。
pub fn fl_drg(id: u32, names: &[&str]) -> Result<Vec<u8>, MessageError> {
    let mut message = vec![DRAG_EVENT, 0, 0, 0];
    message.extend_from_slice(&id.to_be_bytes());
    if names.is_empty() {
        message.extend_from_slice(&[0; 8]);
        return Ok(message);
    }
    let items = names
        .iter()
        .map(|name| {
            let mut url = b"file:///".to_vec();
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            for byte in name.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    url.push(byte);
                } else {
                    url.extend_from_slice(&[
                        b'%',
                        HEX[usize::from(byte >> 4)],
                        HEX[usize::from(byte & 0xf)],
                    ]);
                }
            }
            ClipboardItem {
                flavors: vec![ClipboardFlavor {
                    uti: FILE_URL.into(),
                    tags: vec![ClipboardTag {
                        key: "com.apple.ostype".into(),
                        value: "furl".into(),
                    }],
                    data: url,
                    promise: false,
                }],
            }
        })
        .collect();
    let archive = build_pasteboard_archive(&Clipboard {
        items,
        promise: false,
    });
    if archive.len() > MAX_DRAG {
        return Err(MessageError::TooLarge {
            length: archive.len(),
            limit: MAX_DRAG,
        });
    }
    let compressed = compress_pasteboard(&archive)?;
    if compressed.len() > MAX_DRAG_SENT {
        return Err(MessageError::TooLarge {
            length: compressed.len(),
            limit: MAX_DRAG_SENT,
        });
    }
    message.extend_from_slice(&(archive.len() as u32).to_be_bytes());
    message.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    message.extend_from_slice(&compressed);
    Ok(message)
}

/// 协议消息错误。
#[derive(Debug, thiserror::Error)]
pub enum MessageError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
    /// 帧缓冲错误。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("帧缓冲错误: ", "Framebuffer error: "))]
    Framebuffer(#[from] FramebufferError),
    /// 编码解码错误。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("解码错误: ", "Decoder error: "))]
    Decode(#[from] DecodeError),
    /// 尚未实现的编码。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("不支持的编码: ", "Unsupported encoding: "))]
    UnsupportedEncoding(Encoding),
    /// MVS 解码失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("MVS 解码失败: ", "MVS decoding failed: "))]
    Mvs(String),
    /// 未知服务器消息。
    #[error("{_mrg_l0}{0:02X}", _mrg_l0 = mirrorage_core::locale::tr("不支持的服务器消息: 0x", "Unsupported server message: 0x"))]
    UnsupportedServerMessage(u8),
    /// 消息超过上限。
    #[error("{_mrg_l0}{length}{_mrg_l1}{limit}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("消息长度 ", "Message length "), _mrg_l1 = mirrorage_core::locale::tr(" 超过 ", " exceeds the "), _mrg_l2 = mirrorage_core::locale::tr(" 字节上限", "-byte limit"))]
    TooLarge {
        /// 实际长度。
        length: usize,
        /// 上限。
        limit: usize,
    },
    /// 协议字段非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("协议错误: ", "Protocol error: "))]
    Protocol(String),
}

impl From<mirrorage_core::Error> for MessageError {
    fn from(error: mirrorage_core::Error) -> Self {
        Self::Protocol(error.to_string())
    }
}

impl From<PasteboardError> for MessageError {
    fn from(error: PasteboardError) -> Self {
        Self::Protocol(error.to_string())
    }
}

impl From<DisplayError> for MessageError {
    fn from(error: DisplayError) -> Self {
        Self::Protocol(error.to_string())
    }
}

impl From<FileCopyError> for MessageError {
    fn from(error: FileCopyError) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// 客户端到服务器的 RFB 消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientMessage<'a> {
    /// 设置像素格式。
    SetPixelFormat(PixelFormat),
    /// 设置编码列表。
    SetEncodings(&'a [Encoding]),
    /// 请求帧缓冲更新。
    FramebufferUpdateRequest {
        /// 是否增量。
        incremental: bool,
        /// 区域 X。
        x: u16,
        /// 区域 Y。
        y: u16,
        /// 宽度。
        width: u16,
        /// 高度。
        height: u16,
    },
    /// 键盘事件。
    KeyEvent {
        /// 是否按下。
        down: bool,
        /// X11 keysym。
        keysym: u32,
    },
    /// 指针事件。
    PointerEvent {
        /// 按钮位。
        buttons: u8,
        /// X。
        x: u16,
        /// Y。
        y: u16,
    },
    /// 客户端剪贴板文本。
    ClientCutText(&'a [u8]),
    /// Apple 无障碍消息。
    Accessibility {
        /// 功能编号。
        feature: u32,
        /// 消息编号。
        message: u32,
        /// 回复编号。
        reply_to: u32,
        /// 负载。
        data: &'a [u8],
    },
}

impl ClientMessage<'_> {
    /// 编码为线上字节。
    pub fn to_bytes(self) -> Result<Vec<u8>, MessageError> {
        match self {
            Self::SetPixelFormat(format) => {
                let mut bytes = vec![0_u8; 20];
                bytes[4..].copy_from_slice(&format.encode());
                Ok(bytes)
            }
            Self::SetEncodings(encodings) => {
                let count = u16::try_from(encodings.len()).map_err(|_| MessageError::TooLarge {
                    length: encodings.len(),
                    limit: usize::from(u16::MAX),
                })?;
                let mut bytes = Vec::with_capacity(4 + encodings.len() * 4);
                bytes.extend_from_slice(&[2, 0]);
                bytes.extend_from_slice(&count.to_be_bytes());
                for encoding in encodings {
                    bytes.extend_from_slice(&encoding.0.to_be_bytes());
                }
                Ok(bytes)
            }
            Self::FramebufferUpdateRequest {
                incremental,
                x,
                y,
                width,
                height,
            } => {
                let mut bytes = Vec::with_capacity(10);
                bytes.extend_from_slice(&[3, u8::from(incremental)]);
                bytes.extend_from_slice(&x.to_be_bytes());
                bytes.extend_from_slice(&y.to_be_bytes());
                bytes.extend_from_slice(&width.to_be_bytes());
                bytes.extend_from_slice(&height.to_be_bytes());
                Ok(bytes)
            }
            Self::KeyEvent { down, keysym } => {
                let mut bytes = Vec::with_capacity(8);
                bytes.extend_from_slice(&[4, u8::from(down), 0, 0]);
                bytes.extend_from_slice(&keysym.to_be_bytes());
                Ok(bytes)
            }
            Self::PointerEvent { buttons, x, y } => {
                let mut bytes = Vec::with_capacity(6);
                bytes.extend_from_slice(&[5, buttons]);
                bytes.extend_from_slice(&x.to_be_bytes());
                bytes.extend_from_slice(&y.to_be_bytes());
                Ok(bytes)
            }
            Self::Accessibility {
                feature,
                message,
                reply_to,
                data,
            } => Accessibility::encode(feature, message, reply_to, data),
            Self::ClientCutText(text) => {
                let length = u32::try_from(text.len()).map_err(|_| MessageError::TooLarge {
                    length: text.len(),
                    limit: u32::MAX as usize,
                })?;
                let mut bytes = Vec::with_capacity(8 + text.len());
                bytes.extend_from_slice(&[6, 0, 0, 0]);
                bytes.extend_from_slice(&length.to_be_bytes());
                bytes.extend_from_slice(text);
                Ok(bytes)
            }
        }
    }

    /// 写入流。
    pub fn write_to(self, writer: &mut impl Write) -> Result<(), MessageError> {
        writer.write_all(&self.to_bytes()?)?;
        Ok(())
    }
}

/// 服务器到客户端的画面相关消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    /// 帧缓冲更新。
    FramebufferUpdate(Update),
    /// 颜色表。
    SetColourMapEntries {
        /// 起始颜色。
        first_colour: u16,
        /// 颜色表。
        colours: Vec<[u16; 3]>,
    },
    /// 响铃。
    Bell,
    /// 服务器剪贴板文本。
    ServerCutText(Vec<u8>),
    /// Apple 状态消息。
    AppleStatus(u16),
    /// Apple 粘贴板。
    Pasteboard(Clipboard),
    /// Apple 拖拽落点。
    DropDestination(u32, Vec<u8>),
    /// Apple 远端拖拽。
    RemoteDrag(u32, Option<Clipboard>),
    /// 文件复制。
    FileCopy(FileCopyMessage),
    /// Apple 无障碍消息。
    Accessibility(Accessibility),
}

/// Apple 无障碍消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accessibility {
    /// 功能编号。
    pub feature: u32,
    /// 消息编号。
    pub message: u32,
    /// 回复编号。
    pub reply_to: u32,
    /// 负载。
    pub data: Vec<u8>,
}

impl Accessibility {
    /// 构建客户端 0x25 消息。
    pub fn viewer_message(&self) -> Result<Vec<u8>, MessageError> {
        Self::encode(self.feature, self.message, self.reply_to, &self.data)
    }

    /// 按字段编码 0x25 消息。
    pub fn encode(
        feature: u32,
        message: u32,
        reply_to: u32,
        data: &[u8],
    ) -> Result<Vec<u8>, MessageError> {
        if data.len() > usize::from(u16::MAX) {
            return Err(MessageError::TooLarge {
                length: data.len(),
                limit: usize::from(u16::MAX),
            });
        }
        let mut bytes = Vec::with_capacity(17 + data.len());
        bytes.push(0x25);
        bytes.extend_from_slice(&feature.to_le_bytes());
        bytes.extend_from_slice(&message.to_le_bytes());
        bytes.extend_from_slice(&reply_to.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&(data.len() as u16).to_le_bytes());
        bytes.extend_from_slice(data);
        Ok(bytes)
    }
}

/// 帧缓冲更新结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// 脏区并集。
    pub dirty: Rect,
    /// 已裁剪的更新矩形。
    pub rectangles: Vec<Rect>,
    /// 尺寸变化。
    pub resized: Option<(u32, u32)>,
    /// 桌面名称变化。
    pub desktop_name: Option<String>,
    /// Apple enc1103 重钥块。
    pub rekey: Option<Vec<u8>>,
    /// Apple 1010 媒体流控制负载（含 2 字节长度前缀）。
    pub media_stream: Option<Vec<u8>>,
}

/// 帧缓冲解码器。
pub struct FramebufferDecoder {
    framebuffer: Framebuffer,
    decoders: Decoders,
    mvs: mvs::Decoder,
    mvs_updates: u64,
    display_layout: Option<DisplayLayout>,
    display_info: Option<(u16, u16)>,
    cursors: HashMap<u32, CursorImage>,
    cursor: Option<CursorImage>,
}

impl FramebufferDecoder {
    /// 创建指定尺寸的解码器。
    pub fn new(width: u32, height: u32) -> Result<Self, MessageError> {
        Ok(Self {
            framebuffer: Framebuffer::new(width, height)?,
            decoders: Decoders::default(),
            mvs: mvs::Decoder::new(),
            mvs_updates: 0,
            display_layout: None,
            display_info: None,
            cursors: HashMap::new(),
            cursor: None,
        })
    }

    /// 取出最近一次 0x450 光标更新。
    pub fn take_cursor(&mut self) -> Option<CursorImage> {
        self.cursor.take()
    }

    /// 取出最近一次 0x451 显示器布局。
    pub fn take_display_layout(&mut self) -> Option<DisplayLayout> {
        self.display_layout.take()
    }

    /// 取出最近一次显示器像素尺寸（1101）。
    pub fn take_display_info(&mut self) -> Option<(u16, u16)> {
        self.display_info.take()
    }

    /// 当前帧缓冲。
    pub fn framebuffer(&self) -> &Framebuffer {
        &self.framebuffer
    }

    /// 可写帧缓冲。
    pub fn framebuffer_mut(&mut self) -> &mut Framebuffer {
        &mut self.framebuffer
    }

    /// 调整帧缓冲尺寸。
    pub fn resize(&mut self, width: u32, height: u32) -> Result<bool, MessageError> {
        Ok(self.framebuffer.resize(width, height)?)
    }

    /// 读取一条服务器消息并应用像素更新。
    pub fn read_message(&mut self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        match read_u8(stream)? {
            0 => Ok(ServerMessage::FramebufferUpdate(self.read_update(stream)?)),
            1 => self.read_colour_map(stream),
            2 => Ok(ServerMessage::Bell),
            3 => self.read_cut_text(stream),
            0x14 => self.read_apple_status(stream),
            0x15 => self.read_accessibility(stream),
            0x1e => self.rd_drop_dst(stream),
            0x1f => self.read_pasteboard(stream),
            DRAG_EVENT => self.rd_drag(stream),
            0x22 => Ok(ServerMessage::FileCopy(read_message_after_type(stream)?)),
            other => Err(MessageError::UnsupportedServerMessage(other)),
        }
    }

    /// 读取拖拽落点回复。
    fn rd_drop_dst(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        discard(stream, 3)?;
        let id = read_u32_be(stream)?;
        let length = read_u32_be(stream)? as usize;
        if length > MAX_DROP_PATH {
            return Err(MessageError::TooLarge {
                length,
                limit: MAX_DROP_PATH,
            });
        }
        Ok(ServerMessage::DropDestination(
            id,
            read_exact_vec(stream, length)?,
        ))
    }

    /// 读取远端拖拽负载。
    fn rd_drag(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        discard(stream, 3)?;
        let id = read_u32_be(stream)?;
        let size = read_u32_be(stream)?;
        let length = read_u32_be(stream)? as usize;
        let maximum = length.max(size as usize);
        if maximum > MAX_DRAG {
            return Err(MessageError::TooLarge {
                length: maximum,
                limit: MAX_DRAG,
            });
        }
        if id == 0 || length == 0 {
            discard(stream, length)?;
            return Ok(ServerMessage::RemoteDrag(id, None));
        }
        let payload = read_exact_vec(stream, length)?;
        let archive = inflate_pasteboard(&payload, size)?;
        Ok(match parse_pasteboard_archive(&archive) {
            Ok(clipboard) => ServerMessage::RemoteDrag(id, Some(clipboard)),
            Err(_) => ServerMessage::RemoteDrag(0, None),
        })
    }

    /// 读取颜色表消息。
    fn read_colour_map(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        discard(stream, 1)?;
        let first_colour = read_u16_be(stream)?;
        let count = usize::from(read_u16_be(stream)?);
        let raw = read_exact_vec(stream, count * 6)?;
        let colours = raw
            .as_chunks::<6>()
            .0
            .iter()
            .map(|entry| {
                [
                    u16::from_be_bytes([entry[0], entry[1]]),
                    u16::from_be_bytes([entry[2], entry[3]]),
                    u16::from_be_bytes([entry[4], entry[5]]),
                ]
            })
            .collect();
        Ok(ServerMessage::SetColourMapEntries {
            first_colour,
            colours,
        })
    }

    /// 读取剪贴板文本。
    fn read_cut_text(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        discard(stream, 3)?;
        let length = read_u32_be(stream)? as usize;
        if length > MAX_CUT_TEXT {
            return Err(MessageError::TooLarge {
                length,
                limit: MAX_CUT_TEXT,
            });
        }
        Ok(ServerMessage::ServerCutText(read_exact_vec(
            stream, length,
        )?))
    }

    /// 读取 Apple 0x1f 粘贴板消息。
    fn read_pasteboard(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        let header = read_exact_vec(stream, 15)?;
        let promise = header[1] & 1 != 0;
        let uncompressed =
            u32::from_be_bytes([header[7], header[8], header[9], header[10]]) as usize;
        let compressed =
            u32::from_be_bytes([header[11], header[12], header[13], header[14]]) as usize;
        if uncompressed > MAX_PASTEBOARD || compressed > MAX_PASTEBOARD {
            return Err(MessageError::TooLarge {
                length: uncompressed.max(compressed),
                limit: MAX_PASTEBOARD,
            });
        }
        let payload = read_exact_vec(stream, compressed)?;
        let archive = inflate_pasteboard(&payload, uncompressed as u32)?;
        let mut clipboard = parse_pasteboard_archive(&archive)?;
        clipboard.promise = promise;
        Ok(ServerMessage::Pasteboard(clipboard))
    }

    /// 读取 Apple 0x14 状态消息。
    fn read_apple_status(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        discard(stream, 1)?;
        let length = usize::from(read_u16_be(stream)?);
        let body = read_exact_vec(stream, length)?;
        let status = if body.len() >= 4 {
            u16::from_be_bytes([body[2], body[3]])
        } else {
            0
        };
        Ok(ServerMessage::AppleStatus(status))
    }

    /// 读取无障碍消息。
    fn read_accessibility(&self, stream: &mut impl Read) -> Result<ServerMessage, MessageError> {
        let mut header = [0_u8; ACCESSIBILITY_HEADER];
        stream.read_exact(&mut header)?;
        let word = |offset: usize| {
            u32::from_le_bytes([
                header[offset],
                header[offset + 1],
                header[offset + 2],
                header[offset + 3],
            ])
        };
        let length = usize::from(u16::from_le_bytes([header[12], header[13]]));
        Ok(ServerMessage::Accessibility(Accessibility {
            feature: word(0),
            message: word(4),
            reply_to: word(8),
            data: read_exact_vec(stream, length)?,
        }))
    }

    /// 读取帧缓冲更新。
    fn read_update(&mut self, stream: &mut impl Read) -> Result<Update, MessageError> {
        discard(stream, 1)?;
        let count = read_u16_be(stream)?;
        let mut update = Update {
            rectangles: Vec::with_capacity(usize::from(count)),
            ..Update::default()
        };
        for _ in 0..count {
            let header = read_rectangle_header(stream)?;
            if header.encoding == Encoding::LAST_RECT {
                break;
            }
            self.apply_rectangle(stream, header, &mut update)?;
        }
        Ok(update)
    }

    /// 应用单个矩形。
    fn apply_rectangle(
        &mut self,
        stream: &mut impl Read,
        header: RectangleHeader,
        update: &mut Update,
    ) -> Result<(), MessageError> {
        let rect = header.rect();
        match header.encoding {
            Encoding::RAW => self.read_raw(stream, rect, update),
            Encoding::COPY_RECT => self.read_copy_rect(stream, rect, update),
            Encoding::DESKTOP_SIZE => {
                self.framebuffer.resize(rect.width, rect.height)?;
                update.resized = Some((rect.width, rect.height));
                Ok(())
            }
            Encoding::EXTENDED_DESKTOP_SIZE => {
                self.read_extended_desktop_size(stream, rect, update)
            }
            Encoding::DESKTOP_NAME => self.read_desktop_name(stream, update),
            Encoding::REKEY => {
                update.rekey = Some(read_exact_vec(stream, REKEY_BYTES)?);
                Ok(())
            }
            Encoding::MEDIA_STREAM => {
                let length = usize::from(read_u16_be(stream)?);
                let mut payload = Vec::with_capacity(2 + length);
                payload.extend_from_slice(&(length as u16).to_be_bytes());
                payload.extend_from_slice(&read_exact_vec(stream, length)?);
                update.media_stream = Some(payload);
                Ok(())
            }
            Encoding::CURSOR_IMAGE => {
                let cache_id = read_u32_be(stream)?;
                if cache_id <= 999 {
                    return Ok(());
                }
                let length = read_u32_be(stream)? as usize;
                if length > MAXIMUM_CURSOR_COMPRESSED {
                    return Err(MessageError::TooLarge {
                        length,
                        limit: MAXIMUM_CURSOR_COMPRESSED,
                    });
                }
                let cursor = if length == 0 {
                    self.cursors
                        .get(&cache_id)
                        .cloned()
                        .unwrap_or_else(|| CursorImage::empty(cache_id))
                } else {
                    let compressed = read_exact_vec(stream, length)?;
                    let cursor = decode_cursor(
                        cache_id,
                        u16::try_from(rect.width).unwrap_or(u16::MAX),
                        u16::try_from(rect.height).unwrap_or(u16::MAX),
                        u16::try_from(rect.x).unwrap_or(u16::MAX),
                        u16::try_from(rect.y).unwrap_or(u16::MAX),
                        &compressed,
                    )
                    .unwrap_or_else(|_| CursorImage::empty(cache_id));
                    self.cursors.insert(cache_id, cursor.clone());
                    cursor
                };
                self.cursor = Some(cursor);
                Ok(())
            }
            Encoding::DISPLAY_LAYOUT => {
                let length = usize::from(read_u16_be(stream)?);
                let payload = read_exact_vec(stream, length)?;
                let layout = parse_display_layout(&payload)?;
                if layout.framebuffer_width > 0 && layout.framebuffer_height > 0 {
                    self.framebuffer.resize(
                        u32::from(layout.framebuffer_width),
                        u32::from(layout.framebuffer_height),
                    )?;
                }
                self.display_layout = Some(layout);
                Ok(())
            }
            Encoding::DISPLAY_INFO => {
                let mut header = [0_u8; DISPLAY_INFO_HEADER];
                stream.read_exact(&mut header)?;
                let count = usize::from(u16::from_be_bytes([header[8], header[9]]));
                discard(stream, count * DISPLAY_INFO_RECORD)?;
                if rect.width > 0 && rect.height > 0 {
                    self.framebuffer.resize(rect.width, rect.height)?;
                    update.resized = Some((rect.width, rect.height));
                    self.display_info = Some((
                        u16::try_from(rect.width).unwrap_or(u16::MAX),
                        u16::try_from(rect.height).unwrap_or(u16::MAX),
                    ));
                }
                Ok(())
            }
            Encoding::MVS => {
                let length = read_u32_be(stream)? as usize;
                if length > MAX_MVS_PAYLOAD {
                    return Err(MessageError::TooLarge {
                        length,
                        limit: MAX_MVS_PAYLOAD,
                    });
                }
                let payload = read_exact_vec(stream, length)?;
                if payload.first().is_some_and(|kind| *kind != 2) {
                    self.mvs_updates += 1;
                }
                self.mvs
                    .decode(
                        &payload,
                        rect.x as usize,
                        rect.y as usize,
                        rect.width as usize,
                        rect.height as usize,
                        &mut self.framebuffer,
                    )
                    .map_err(|error| MessageError::Mvs(error.to_string()))?;
                mark_dirty(update, rect, &self.framebuffer);
                Ok(())
            }
            Encoding::HEXTILE
            | Encoding::ZLIB
            | Encoding::ZRLE
            | Encoding::APPLE_HALFTONE
            | Encoding::APPLE_GRAY
            | Encoding::APPLE_THOUSANDS => {
                self.decoders
                    .decode(stream, &mut self.framebuffer, rect, header.encoding)?;
                mark_dirty(update, rect, &self.framebuffer);
                Ok(())
            }
            other => Err(MessageError::UnsupportedEncoding(other)),
        }
    }

    /// 读取原始 BGRA 矩形。
    fn read_raw(
        &mut self,
        stream: &mut impl Read,
        rect: Rect,
        update: &mut Update,
    ) -> Result<(), MessageError> {
        let inside =
            rect.right() <= self.framebuffer.width() && rect.bottom() <= self.framebuffer.height();
        if inside {
            let row_bytes = rect.width as usize * 4;
            for line in 0..rect.height {
                let offset =
                    (rect.y + line) as usize * self.framebuffer.stride() + rect.x as usize * 4;
                let row = &mut self.framebuffer.pixels_mut()[offset..offset + row_bytes];
                stream.read_exact(row)?;
                for pixel in row.as_chunks_mut::<4>().0 {
                    pixel[3] = 0xff;
                }
            }
        } else {
            let length = raw_payload_length(rect)?;
            let data = read_exact_vec(stream, length)?;
            self.framebuffer.blit_bgra(rect, &data)?;
        }
        mark_dirty(update, rect, &self.framebuffer);
        Ok(())
    }

    /// 读取复制矩形。
    fn read_copy_rect(
        &mut self,
        stream: &mut impl Read,
        rect: Rect,
        update: &mut Update,
    ) -> Result<(), MessageError> {
        let source = read_u32_be(stream)?;
        self.framebuffer.copy_rect(
            rect.x,
            rect.y,
            source >> 16,
            source & 0xffff,
            rect.width,
            rect.height,
        );
        mark_dirty(update, rect, &self.framebuffer);
        Ok(())
    }

    /// 读取扩展桌面尺寸。
    fn read_extended_desktop_size(
        &mut self,
        stream: &mut impl Read,
        rect: Rect,
        update: &mut Update,
    ) -> Result<(), MessageError> {
        let screens = usize::from(read_u8(stream)?);
        discard(stream, 3 + screens * 16)?;
        if rect.y == 0 {
            self.framebuffer.resize(rect.width, rect.height)?;
            update.resized = Some((rect.width, rect.height));
        }
        Ok(())
    }

    /// 读取桌面名称。
    fn read_desktop_name(
        &self,
        stream: &mut impl Read,
        update: &mut Update,
    ) -> Result<(), MessageError> {
        let length = read_u32_be(stream)? as usize;
        if length > MAX_DESKTOP_NAME {
            return Err(MessageError::TooLarge {
                length,
                limit: MAX_DESKTOP_NAME,
            });
        }
        let bytes = read_exact_vec(stream, length)?;
        update.desktop_name = Some(decode_desktop_name(&bytes));
        Ok(())
    }
}

/// 矩形头。
struct RectangleHeader {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    encoding: Encoding,
}

impl RectangleHeader {
    /// 转为像素矩形。
    fn rect(&self) -> Rect {
        Rect::new(
            u32::from(self.x),
            u32::from(self.y),
            u32::from(self.width),
            u32::from(self.height),
        )
    }
}

/// 读取 12 字节矩形头。
fn read_rectangle_header(stream: &mut impl Read) -> Result<RectangleHeader, MessageError> {
    let bytes = read_exact_vec(stream, 12)?;
    let mut reader = Reader::new(&bytes);
    Ok(RectangleHeader {
        x: reader.u16_be()?,
        y: reader.u16_be()?,
        width: reader.u16_be()?,
        height: reader.u16_be()?,
        encoding: Encoding(reader.i32_be()?),
    })
}

/// 计算原始矩形负载长度并检查上限。
fn raw_payload_length(rect: Rect) -> Result<usize, MessageError> {
    let length = u64::from(rect.width) * u64::from(rect.height) * 4;
    if length > MAX_RAW_PAYLOAD as u64 {
        return Err(MessageError::TooLarge {
            length: usize::try_from(length).unwrap_or(usize::MAX),
            limit: MAX_RAW_PAYLOAD,
        });
    }
    Ok(length as usize)
}

/// 标记脏区。
fn mark_dirty(update: &mut Update, rect: Rect, framebuffer: &Framebuffer) {
    let Some(clipped) = rect.clipped_to(framebuffer.width(), framebuffer.height()) else {
        return;
    };
    update.dirty = update.dirty.union(&clipped);
    update.rectangles.push(clipped);
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{ClientMessage, FramebufferDecoder, MessageError, ServerMessage, fl_drg};
    use crate::encoding::Encoding;
    use crate::framebuffer::Rect;
    use crate::pasteboard::{Clipboard, build_pasteboard_archive, compress_pasteboard};
    use crate::pixel_format::PixelFormat;

    /// 验证拖拽控制消息与后续消息边界。
    #[test]
    fn drg_wire() {
        let mut decoder = FramebufferDecoder::new(1, 1).expect("帧缓冲");
        let clipboard = Clipboard::new_text("test");
        let archive = build_pasteboard_archive(&clipboard);
        let compressed = compress_pasteboard(&archive).expect("压缩粘贴板");
        let mut wire = vec![0x20, 0, 0, 0];
        wire.extend_from_slice(&1_u32.to_be_bytes());
        wire.extend_from_slice(&(archive.len() as u32).to_be_bytes());
        wire.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        wire.extend_from_slice(&compressed);
        wire.extend_from_slice(&[0x1e, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 4]);
        wire.extend_from_slice(b"/tmp");
        wire.extend_from_slice(&[0x20, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        wire.push(2);
        let mut stream = Cursor::new(wire);
        assert_eq!(
            decoder.read_message(&mut stream).expect("开始拖拽"),
            ServerMessage::RemoteDrag(1, Some(clipboard))
        );
        assert_eq!(
            decoder.read_message(&mut stream).expect("落点"),
            ServerMessage::DropDestination(6, b"/tmp".to_vec())
        );
        assert_eq!(
            decoder.read_message(&mut stream).expect("结束拖拽"),
            ServerMessage::RemoteDrag(1, None)
        );
        assert_eq!(
            decoder.read_message(&mut stream).expect("后续消息"),
            ServerMessage::Bell
        );
    }

    /// 验证文件拖拽公告与转义。
    #[test]
    fn drg_fl_url() {
        let mut decoder = FramebufferDecoder::new(1, 1).expect("帧缓冲");
        let wire = fl_drg(3, &["a b#中.txt"]).expect("拖拽公告");
        assert!(wire.ends_with(&[0, 0, 0xff, 0xff]));
        let ServerMessage::RemoteDrag(3, Some(clipboard)) = decoder
            .read_message(&mut wire.as_slice())
            .expect("解析拖拽")
        else {
            panic!("缺少拖拽公告")
        };
        let flavor = &clipboard.items[0].flavors[0];
        assert_eq!(flavor.uti, "public.file-url");
        assert_eq!(flavor.tags[0].value, "furl");
        assert_eq!(flavor.data, b"file:///a%20b%23%E4%B8%AD.txt");
    }

    fn rectangle(x: u16, y: u16, width: u16, height: u16, encoding: Encoding) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(12);
        bytes.extend_from_slice(&x.to_be_bytes());
        bytes.extend_from_slice(&y.to_be_bytes());
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&encoding.0.to_be_bytes());
        bytes
    }

    fn update(rectangles: &[u8], count: u16) -> Vec<u8> {
        let mut bytes = vec![0, 0];
        bytes.extend_from_slice(&count.to_be_bytes());
        bytes.extend_from_slice(rectangles);
        bytes
    }

    #[test]
    fn client_messages_match_wire_layout() {
        assert_eq!(
            ClientMessage::SetPixelFormat(PixelFormat::STANDARD_BGRA)
                .to_bytes()
                .expect("像素格式"),
            [
                vec![0, 0, 0, 0],
                PixelFormat::STANDARD_BGRA.encode().to_vec()
            ]
            .concat()
        );
        assert_eq!(
            ClientMessage::SetEncodings(&[Encoding::RAW, Encoding::COPY_RECT])
                .to_bytes()
                .expect("编码列表"),
            [2, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            ClientMessage::FramebufferUpdateRequest {
                incremental: false,
                x: 1,
                y: 2,
                width: 3,
                height: 4,
            }
            .to_bytes()
            .expect("刷新请求"),
            [3, 0, 0, 1, 0, 2, 0, 3, 0, 4]
        );
        assert_eq!(
            ClientMessage::KeyEvent {
                down: true,
                keysym: 0xff1b,
            }
            .to_bytes()
            .expect("按键"),
            [4, 1, 0, 0, 0, 0, 0xff, 0x1b]
        );
        assert_eq!(
            ClientMessage::PointerEvent {
                buttons: 1,
                x: 2,
                y: 3,
            }
            .to_bytes()
            .expect("指针"),
            [5, 1, 0, 2, 0, 3]
        );
        assert_eq!(
            ClientMessage::ClientCutText(b"hi")
                .to_bytes()
                .expect("剪贴板"),
            [6, 0, 0, 0, 0, 0, 0, 2, b'h', b'i']
        );
    }

    #[test]
    fn decodes_raw_update_and_sets_alpha() {
        let mut rectangles = rectangle(1, 1, 2, 2, Encoding::RAW);
        rectangles.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]);
        let mut decoder = FramebufferDecoder::new(4, 4).expect("解码器");
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("更新");
        let ServerMessage::FramebufferUpdate(update) = message else {
            panic!("应为帧缓冲更新");
        };
        assert_eq!(update.dirty, Rect::new(1, 1, 2, 2));
        assert_eq!(update.rectangles, [Rect::new(1, 1, 2, 2)]);
        assert_eq!(decoder.framebuffer().pixel(1, 1), Some([0, 0, 255, 0xff]));
        assert_eq!(decoder.framebuffer().pixel(2, 1), Some([0, 255, 0, 0xff]));
        assert_eq!(decoder.framebuffer().pixel(0, 0), Some([0, 0, 0, 0]));
    }

    #[test]
    fn decodes_copy_rect() {
        let mut decoder = FramebufferDecoder::new(4, 1).expect("解码器");
        decoder
            .framebuffer_mut()
            .fill(Rect::new(0, 0, 2, 1), [9, 8, 7, 0xff]);
        let mut rectangles = rectangle(1, 0, 2, 1, Encoding::COPY_RECT);
        rectangles.extend_from_slice(&0_u32.to_be_bytes());
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("复制矩形");
        assert!(matches!(message, ServerMessage::FramebufferUpdate(_)));
        assert_eq!(decoder.framebuffer().pixel(1, 0), Some([9, 8, 7, 0xff]));
        assert_eq!(decoder.framebuffer().pixel(2, 0), Some([9, 8, 7, 0xff]));
    }

    #[test]
    fn desktop_size_resizes_framebuffer() {
        let rectangles = rectangle(0, 0, 8, 6, Encoding::DESKTOP_SIZE);
        let mut decoder = FramebufferDecoder::new(4, 4).expect("解码器");
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("尺寸变化");
        let ServerMessage::FramebufferUpdate(update) = message else {
            panic!("应为帧缓冲更新");
        };
        assert_eq!(update.resized, Some((8, 6)));
        assert_eq!(decoder.framebuffer().size(), (8, 6));
    }

    /// 1101 显示器信息：跳过头与记录并调整帧缓冲。
    #[test]
    fn display_info_resizes_framebuffer() {
        let mut rectangles = rectangle(0, 0, 16, 10, Encoding::DISPLAY_INFO);
        rectangles.extend_from_slice(&[0_u8; 8]);
        rectangles.extend_from_slice(&2_u16.to_be_bytes());
        rectangles.extend_from_slice(&[7_u8; 2 * 0x1c]);
        let mut decoder = FramebufferDecoder::new(4, 4).expect("解码器");
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("显示器信息");
        let ServerMessage::FramebufferUpdate(update) = message else {
            panic!("应为帧缓冲更新");
        };
        assert_eq!(update.resized, Some((16, 10)));
        assert_eq!(decoder.framebuffer().size(), (16, 10));
        assert_eq!(decoder.take_display_info(), Some((16, 10)));
        assert_eq!(decoder.take_display_info(), None);
    }

    /// 空区域的 1101 只跳过头与记录。
    #[test]
    fn display_info_without_region_is_ignored() {
        let mut rectangles = rectangle(0, 0, 0, 0, Encoding::DISPLAY_INFO);
        rectangles.extend_from_slice(&[0_u8; 8]);
        rectangles.extend_from_slice(&1_u16.to_be_bytes());
        rectangles.extend_from_slice(&[0_u8; 0x1c]);
        let mut decoder = FramebufferDecoder::new(4, 4).expect("解码器");
        decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("显示器信息");
        assert_eq!(decoder.framebuffer().size(), (4, 4));
        assert_eq!(decoder.take_display_info(), None);
    }

    #[test]
    fn reads_bell_and_cut_text() {
        let mut decoder = FramebufferDecoder::new(1, 1).expect("解码器");
        assert_eq!(
            decoder
                .read_message(&mut Cursor::new(vec![2]))
                .expect("响铃"),
            ServerMessage::Bell
        );
        let mut cut_text = vec![3, 0, 0, 0, 0, 0, 0, 3];
        cut_text.extend_from_slice(b"foo");
        assert_eq!(
            decoder
                .read_message(&mut Cursor::new(cut_text))
                .expect("剪贴板"),
            ServerMessage::ServerCutText(b"foo".to_vec())
        );
    }

    #[test]
    fn rejects_unknown_encoding_and_message() {
        let rectangles = rectangle(0, 0, 1, 1, Encoding(999));
        let mut decoder = FramebufferDecoder::new(1, 1).expect("解码器");
        let error = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect_err("未知编码");
        assert!(matches!(error, MessageError::UnsupportedEncoding(_)));

        let error = decoder
            .read_message(&mut Cursor::new(vec![0x7f]))
            .expect_err("未知消息");
        assert!(matches!(
            error,
            MessageError::UnsupportedServerMessage(0x7f)
        ));
    }

    #[test]
    fn reads_media_stream_payload() {
        let mut rectangles = rectangle(0, 0, 0, 0, Encoding::MEDIA_STREAM);
        rectangles.extend_from_slice(&3_u16.to_be_bytes());
        rectangles.extend_from_slice(&[1, 2, 3]);
        let mut decoder = FramebufferDecoder::new(1, 1).expect("解码器");
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("媒体流");
        let ServerMessage::FramebufferUpdate(update) = message else {
            panic!("应为帧缓冲更新");
        };
        assert_eq!(update.media_stream, Some(vec![0, 3, 1, 2, 3]));
        assert!(update.dirty.is_empty());
    }

    #[test]
    fn reads_apple_status_and_rekey() {
        let mut decoder = FramebufferDecoder::new(1, 1).expect("解码器");
        let status = vec![0x14, 0, 0, 6, 0, 0, 0, 9, 0, 0];
        assert_eq!(
            decoder
                .read_message(&mut Cursor::new(status))
                .expect("状态"),
            ServerMessage::AppleStatus(9)
        );

        let mut rectangles = rectangle(0, 0, 0, 0, Encoding::REKEY);
        rectangles.extend_from_slice(&[0xab; 36]);
        let message = decoder
            .read_message(&mut Cursor::new(update(&rectangles, 1)))
            .expect("重钥");
        let ServerMessage::FramebufferUpdate(update) = message else {
            panic!("应为帧缓冲更新");
        };
        assert_eq!(update.rekey, Some(vec![0xab; 36]));
        assert!(update.dirty.is_empty());
    }

    #[test]
    fn truncated_update_is_an_error() {
        let mut decoder = FramebufferDecoder::new(1, 1).expect("解码器");
        assert!(decoder.read_message(&mut Cursor::new(vec![0])).is_err());
    }

    /// 0x22 文件复制消息进入服务器消息分发。
    #[test]
    fn reads_filecopy_message() {
        let message = crate::filecopy::session_state_message(3, 7).expect("消息");
        let mut decoder = FramebufferDecoder::new(4, 4).expect("解码器");
        let parsed = decoder
            .read_message(&mut Cursor::new(message))
            .expect("读取");
        assert!(matches!(
            parsed,
            ServerMessage::FileCopy(message) if message.command == 3 && message.session == 7
        ));
    }
}
