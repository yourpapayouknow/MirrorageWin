//! Apple Pasteboard：0x1f ClipboardSend、0x0b ClipboardFetch 与 0x15 AutoPasteboard。

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

/// UTF-8 纯文本 UTI。
pub const UTF8_PLAIN_TEXT: &str = "public.utf8-plain-text";
/// UTF-16 纯文本 UTI；线格式为大端。
pub const UTF16_PLAIN_TEXT: &str = "public.utf16-plain-text";
/// 剪贴板压缩与解压长度上限。
pub const MAX_PASTEBOARD: usize = 100 << 20;

const MAX_FLAVOR_COUNT: usize = 1024;
const MAX_TAG_COUNT: usize = 256;
const MAX_FIELD: usize = 4096;

/// PNG 图像表示。
pub const PUBLIC_PNG: &str = "public.png";

/// TIFF 图像表示。
pub const PUBLIC_TIFF: &str = "public.tiff";

/// JPEG 图像表示。
pub const PUBLIC_JPEG: &str = "public.jpeg";

/// RTF 富文本表示。
pub const PUBLIC_RTF: &str = "public.rtf";
/// 文件 URL 表示。
pub const FILE_URL: &str = "public.file-url";

/// 拖拽文件。
#[derive(Debug, PartialEq, Eq)]
pub struct DragFile {
    /// Mac 路径。
    pub path: String,
    /// 目录标志。
    pub folder: bool,
}

/// Apple 剪贴板。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clipboard {
    /// 粘贴板条目。
    pub items: Vec<ClipboardItem>,
    /// 是否为延迟承诺。
    pub promise: bool,
}

impl Clipboard {
    /// 构建纯文本剪贴板。
    pub fn new_text(text: &str) -> Self {
        if text.is_empty() {
            return Self::default();
        }
        Self {
            items: vec![ClipboardItem {
                flavors: vec![ClipboardFlavor {
                    uti: UTF8_PLAIN_TEXT.into(),
                    tags: Vec::new(),
                    data: text.as_bytes().to_vec(),
                    promise: false,
                }],
            }],
            promise: false,
        }
    }

    /// 构建指定 UTI 的图像剪贴板。
    pub fn new_image(uti: &str, data: &[u8]) -> Self {
        if data.is_empty() {
            return Self::default();
        }
        Self {
            items: vec![ClipboardItem {
                flavors: vec![ClipboardFlavor {
                    uti: uti.into(),
                    tags: Vec::new(),
                    data: data.to_vec(),
                    promise: false,
                }],
            }],
            promise: false,
        }
    }

    /// 构建 PNG 图像剪贴板。
    pub fn new_png(data: &[u8]) -> Self {
        Self::new_image(PUBLIC_PNG, data)
    }

    /// 构建 RTF 富文本剪贴板。
    pub fn new_rtf(data: &[u8]) -> Self {
        Self::new_image(PUBLIC_RTF, data)
    }

    /// 读取首个 RTF 表示。
    pub fn rtf(&self) -> Option<&[u8]> {
        self.items
            .iter()
            .flat_map(|item| &item.flavors)
            .find(|flavor| !flavor.promise && flavor.uti == PUBLIC_RTF)
            .map(|flavor| flavor.data.as_slice())
    }

    /// 读取首个 PNG/TIFF 图像表示。
    pub fn image(&self) -> Option<(&str, &[u8])> {
        self.items
            .iter()
            .flat_map(|item| &item.flavors)
            .find(|flavor| {
                !flavor.promise
                    && matches!(flavor.uti.as_str(), PUBLIC_PNG | PUBLIC_TIFF | PUBLIC_JPEG)
            })
            .map(|flavor| (flavor.uti.as_str(), flavor.data.as_slice()))
    }

    /// 读取拖拽文件。
    pub fn drg_fls(&self) -> impl Iterator<Item = DragFile> + '_ {
        self.items
            .iter()
            .flat_map(|item| &item.flavors)
            .filter(|flavor| !flavor.promise && flavor.uti == FILE_URL)
            .filter_map(|flavor| rd_furl(&flavor.data))
    }

    /// 读取首个 UTF-8 纯文本条目。
    pub fn text(&self) -> Option<String> {
        self.items
            .iter()
            .flat_map(|item| &item.flavors)
            .find(|flavor| flavor.uti == UTF8_PLAIN_TEXT && !flavor.promise)
            .map(|flavor| String::from_utf8_lossy(&flavor.data).into_owned())
    }
}

/// 解码文件 URL 路径。
fn rd_furl(data: &[u8]) -> Option<DragFile> {
    let (scheme, location) = str::from_utf8(data).ok()?.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let location = location.split(['?', '#']).next()?;
    let path = match location.strip_prefix("//") {
        Some(authority) => &authority[authority.find('/')?..],
        None => location,
    };
    if !path.starts_with('/') {
        return None;
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let mut path = String::from_utf8(decoded).ok()?;
    if path.contains('\0') {
        return None;
    }
    let folder = path.len() > 1 && path.ends_with('/');
    if folder {
        path.pop();
    }
    Some(DragFile { path, folder })
}

/// 粘贴板条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardItem {
    /// 同一数据的不同表示。
    pub flavors: Vec<ClipboardFlavor>,
}

/// 粘贴板表示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFlavor {
    /// 统一类型标识。
    pub uti: String,
    /// 附加标签。
    pub tags: Vec<ClipboardTag>,
    /// 数据；空表示延迟承诺。
    pub data: Vec<u8>,
    /// 是否为延迟承诺。
    pub promise: bool,
}

/// 粘贴板标签。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardTag {
    /// 标签名。
    pub key: String,
    /// 标签值。
    pub value: String,
}

/// 粘贴板错误。
#[derive(Debug, thiserror::Error)]
pub enum PasteboardError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("剪贴板 I/O 错误: ", "Clipboard I/O error: "))]
    Io(#[from] std::io::Error),
    /// 字段超过上限。
    #[error("{_mrg_l0}{length}{_mrg_l1}{limit}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("剪贴板字段 ", "Clipboard field "), _mrg_l1 = mirrorage_core::locale::tr(" 超过 ", " exceeds the "), _mrg_l2 = mirrorage_core::locale::tr(" 字节上限", "-byte limit"))]
    TooLarge {
        /// 实际长度。
        length: usize,
        /// 上限。
        limit: usize,
    },
    /// 数据不足。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("剪贴板数据截断", "Clipboard data truncated"))]
    Truncated,
    /// 条目数超限。
    #[error("{_mrg_l0}{limit}", _mrg_l0 = mirrorage_core::locale::tr("剪贴板条目数超过 ", "Clipboard item count exceeds "))]
    TooManyEntries {
        /// 上限。
        limit: usize,
    },
    /// 解压长度与声明不符。
    #[error("{_mrg_l0}{actual}{_mrg_l1}{expected}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("剪贴板解压长度 ", "Clipboard decompressed length "), _mrg_l1 = mirrorage_core::locale::tr(" 与声明 ", " differs from declared "), _mrg_l2 = mirrorage_core::locale::tr(" 不符", ""))]
    InflateLength {
        /// 声明长度。
        expected: usize,
        /// 实际长度。
        actual: usize,
    },
}

/// 解析内层粘贴板归档。
pub fn parse_pasteboard_archive(archive: &[u8]) -> Result<Clipboard, PasteboardError> {
    let mut reader = ArchiveReader::new(archive);
    let mut clipboard = Clipboard::default();
    while reader.remaining() > 0 {
        let count = reader.u32()? as usize;
        if count > MAX_FLAVOR_COUNT {
            return Err(PasteboardError::TooManyEntries {
                limit: MAX_FLAVOR_COUNT,
            });
        }
        let mut item = ClipboardItem {
            flavors: Vec::with_capacity(count),
        };
        for _ in 0..count {
            let uti = String::from_utf8_lossy(reader.counted(MAX_FIELD)?).into_owned();
            let _reserved = reader.u32()?;
            let tag_count = reader.u32()? as usize;
            if tag_count > MAX_TAG_COUNT {
                return Err(PasteboardError::TooManyEntries {
                    limit: MAX_TAG_COUNT,
                });
            }
            let mut tags = Vec::with_capacity(tag_count);
            for _ in 0..tag_count {
                let key = String::from_utf8_lossy(reader.counted(MAX_FIELD)?).into_owned();
                let value = String::from_utf8_lossy(reader.counted(MAX_FIELD)?).into_owned();
                tags.push(ClipboardTag { key, value });
            }
            let mut data = reader.counted(MAX_PASTEBOARD)?.to_vec();
            let promise = data.is_empty();
            if uti == UTF16_PLAIN_TEXT {
                swap_utf16_order(&mut data);
            }
            item.flavors.push(ClipboardFlavor {
                uti,
                tags,
                data,
                promise,
            });
        }
        clipboard.items.push(item);
    }
    Ok(clipboard)
}

/// 构建内层粘贴板归档。
pub fn build_pasteboard_archive(clipboard: &Clipboard) -> Vec<u8> {
    let mut archive = Vec::new();
    if clipboard.items.is_empty() {
        archive.extend_from_slice(&0_u32.to_be_bytes());
        return archive;
    }
    for item in &clipboard.items {
        archive.extend_from_slice(&(item.flavors.len() as u32).to_be_bytes());
        for flavor in &item.flavors {
            append_counted(&mut archive, flavor.uti.as_bytes());
            archive.extend_from_slice(&0_u32.to_be_bytes());
            archive.extend_from_slice(&(flavor.tags.len() as u32).to_be_bytes());
            for tag in &flavor.tags {
                append_counted(&mut archive, tag.key.as_bytes());
                append_counted(&mut archive, tag.value.as_bytes());
            }
            if flavor.uti == UTF16_PLAIN_TEXT {
                let mut data = flavor.data.clone();
                swap_utf16_order(&mut data);
                append_counted(&mut archive, &data);
            } else {
                append_counted(&mut archive, &flavor.data);
            }
        }
    }
    archive
}

/// 解压粘贴板正文；长度为 0 表示空剪贴板。
pub fn inflate_pasteboard(compressed: &[u8], size: u32) -> Result<Vec<u8>, PasteboardError> {
    let expected = size as usize;
    if expected > MAX_PASTEBOARD {
        return Err(PasteboardError::TooLarge {
            length: expected,
            limit: MAX_PASTEBOARD,
        });
    }
    if expected == 0 {
        return Ok(Vec::new());
    }
    // Z_SYNC_FLUSH 流没有终止块，读取声明长度后即停止。
    let mut decoder = ZlibDecoder::new(compressed).take(expected as u64);
    let mut archive = Vec::with_capacity(expected.min(1 << 20));
    decoder.read_to_end(&mut archive)?;
    if archive.len() != expected {
        return Err(PasteboardError::InflateLength {
            expected,
            actual: archive.len(),
        });
    }
    Ok(archive)
}

/// 压缩粘贴板归档。
pub fn compress_pasteboard(archive: &[u8]) -> Result<Vec<u8>, PasteboardError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(archive)?;
    encoder.flush()?;
    Ok(std::mem::take(encoder.get_mut()))
}

/// 构建客户端 0x1f ClipboardSend 消息。
pub fn pasteboard_message(clipboard: &Clipboard, echo: u32) -> Result<Vec<u8>, PasteboardError> {
    let archive = build_pasteboard_archive(clipboard);
    if archive.len() > MAX_PASTEBOARD {
        return Err(PasteboardError::TooLarge {
            length: archive.len(),
            limit: MAX_PASTEBOARD,
        });
    }
    let compressed = compress_pasteboard(&archive)?;
    if compressed.len() > MAX_PASTEBOARD {
        return Err(PasteboardError::TooLarge {
            length: compressed.len(),
            limit: MAX_PASTEBOARD,
        });
    }
    let mut message = Vec::with_capacity(16 + compressed.len());
    message.extend_from_slice(&[0x1f, 0, u8::from(clipboard.promise), 0]);
    message.extend_from_slice(&echo.to_be_bytes());
    message.extend_from_slice(&(archive.len() as u32).to_be_bytes());
    message.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
    message.extend_from_slice(&compressed);
    Ok(message)
}

/// 构建客户端 0x0b ClipboardFetch 消息。
pub fn clipboard_fetch(echo: u32) -> [u8; 8] {
    let mut message = [0_u8; 8];
    message[0] = 0x0b;
    message[4..].copy_from_slice(&echo.to_be_bytes());
    message
}

/// 构建客户端 0x15 AutoPasteboard 消息。
pub fn auto_pasteboard(enabled: bool) -> [u8; 8] {
    [0x15, 0, 0, if enabled { 1 } else { 2 }, 0, 0, 0, 0]
}

/// 内层归档游标。
struct ArchiveReader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> ArchiveReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    const fn remaining(&self) -> usize {
        self.data.len() - self.offset
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8], PasteboardError> {
        let end = self
            .offset
            .checked_add(size)
            .ok_or(PasteboardError::Truncated)?;
        if end > self.data.len() {
            return Err(PasteboardError::Truncated);
        }
        let slice = &self.data[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, PasteboardError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn counted(&mut self, limit: usize) -> Result<&'a [u8], PasteboardError> {
        let length = self.u32()? as usize;
        if length > limit {
            return Err(PasteboardError::TooLarge { length, limit });
        }
        self.take(length)
    }
}

/// 追加 u32 长度前缀字段。
fn append_counted(output: &mut Vec<u8>, bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    output.extend_from_slice(bytes);
}

/// 在线上大端与本地字节序之间翻转 UTF-16 数据。
fn swap_utf16_order(data: &mut [u8]) {
    let (chunks, remainder) = data.as_chunks_mut::<2>();
    if !remainder.is_empty() {
        return;
    }
    for chunk in chunks {
        *chunk = u16::from_be_bytes(*chunk).to_ne_bytes();
    }
}

#[cfg(test)]
mod tests {
    /// 验证拖拽文件 URL。
    #[test]
    fn drg_furl() {
        use super::{Clipboard, DragFile, FILE_URL};

        let file = Clipboard::new_image(FILE_URL, b"file://localhost/tmp/%E6%B5%8B%20a%23.txt");
        assert_eq!(
            file.drg_fls().next(),
            Some(DragFile {
                path: "/tmp/测 a#.txt".into(),
                folder: false,
            })
        );
        let folder = Clipboard::new_image(FILE_URL, b"file:/tmp/folder/");
        assert_eq!(
            folder.drg_fls().next(),
            Some(DragFile {
                path: "/tmp/folder".into(),
                folder: true,
            })
        );
        for bad in [
            "https://localhost/tmp/a",
            "file://localhost",
            "file:relative",
            "file:///tmp/truncated%",
            "file:///tmp/null%00",
            "file:///tmp/bad%FF",
        ] {
            assert_eq!(
                Clipboard::new_image(FILE_URL, bad.as_bytes())
                    .drg_fls()
                    .next(),
                None
            );
        }
    }

    use super::{
        Clipboard, PasteboardError, UTF8_PLAIN_TEXT, UTF16_PLAIN_TEXT, auto_pasteboard,
        build_pasteboard_archive, clipboard_fetch, inflate_pasteboard, parse_pasteboard_archive,
        pasteboard_message,
    };

    /// 文本归档构建与解析往返。
    #[test]
    fn round_trips_text_archive() {
        let clipboard = Clipboard::new_text("镜像");
        let archive = build_pasteboard_archive(&clipboard);
        let parsed = parse_pasteboard_archive(&archive).expect("parse");
        assert_eq!(parsed, clipboard);
        assert_eq!(parsed.text().as_deref(), Some("镜像"));
    }

    /// PNG 图像经归档往返并保留 flavor。
    #[test]
    fn round_trips_png_image() {
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let clipboard = Clipboard::new_png(&png);
        let archive = build_pasteboard_archive(&clipboard);
        let parsed = parse_pasteboard_archive(&archive).expect("parse");
        assert_eq!(parsed.image(), Some((super::PUBLIC_PNG, png.as_slice())));
        assert_eq!(parsed.text(), None);
    }

    /// 按 RFC/Go 布局解析固定归档。
    #[test]
    fn parses_reference_archive() {
        let mut archive = Vec::new();
        archive.extend_from_slice(&1_u32.to_be_bytes());
        archive.extend_from_slice(&(UTF8_PLAIN_TEXT.len() as u32).to_be_bytes());
        archive.extend_from_slice(UTF8_PLAIN_TEXT.as_bytes());
        archive.extend_from_slice(&0_u32.to_be_bytes());
        archive.extend_from_slice(&1_u32.to_be_bytes());
        archive.extend_from_slice(&5_u32.to_be_bytes());
        archive.extend_from_slice(b"ostyp");
        archive.extend_from_slice(&4_u32.to_be_bytes());
        archive.extend_from_slice(b"utf8");
        archive.extend_from_slice(&2_u32.to_be_bytes());
        archive.extend_from_slice(b"hi");
        let clipboard = parse_pasteboard_archive(&archive).expect("parse");
        let flavor = &clipboard.items[0].flavors[0];
        assert_eq!(flavor.uti, UTF8_PLAIN_TEXT);
        assert_eq!(flavor.tags[0].key, "ostyp");
        assert_eq!(flavor.tags[0].value, "utf8");
        assert_eq!(flavor.data, b"hi");
        assert!(!flavor.promise);
    }

    /// UTF-16 线格式为大端，解析后转本地字节序并可往返。
    #[test]
    fn swaps_utf16_flavor() {
        let mut archive = Vec::new();
        archive.extend_from_slice(&1_u32.to_be_bytes());
        archive.extend_from_slice(&(UTF16_PLAIN_TEXT.len() as u32).to_be_bytes());
        archive.extend_from_slice(UTF16_PLAIN_TEXT.as_bytes());
        archive.extend_from_slice(&0_u32.to_be_bytes());
        archive.extend_from_slice(&0_u32.to_be_bytes());
        archive.extend_from_slice(&2_u32.to_be_bytes());
        archive.extend_from_slice(&[0x00, 0x41]);
        let clipboard = parse_pasteboard_archive(&archive).expect("parse");
        assert_eq!(clipboard.items[0].flavors[0].data, [0x41, 0x00]);
        assert_eq!(build_pasteboard_archive(&clipboard), archive);
    }

    /// 0x1f 消息头与压缩正文可被自身解析。
    #[test]
    fn builds_and_inflates_send_message() {
        let clipboard = Clipboard::new_text("paste");
        let message = pasteboard_message(&clipboard, 7).expect("message");
        assert_eq!(message[0], 0x1f);
        assert_eq!(u32::from_be_bytes(message[4..8].try_into().unwrap()), 7);
        let uncompressed = u32::from_be_bytes(message[8..12].try_into().unwrap());
        let compressed = u32::from_be_bytes(message[12..16].try_into().unwrap()) as usize;
        let archive =
            inflate_pasteboard(&message[16..16 + compressed], uncompressed).expect("inflate");
        let parsed = parse_pasteboard_archive(&archive).expect("parse");
        assert_eq!(parsed.text().as_deref(), Some("paste"));
    }

    /// 空归档表示没有条目。
    #[test]
    fn empty_archive_has_no_items() {
        let clipboard = parse_pasteboard_archive(&[]).expect("parse");
        assert!(clipboard.items.is_empty());
        assert!(clipboard.text().is_none());
    }

    /// 超长字段被拒绝。
    #[test]
    fn rejects_oversized_field() {
        let mut archive = Vec::new();
        archive.extend_from_slice(&1_u32.to_be_bytes());
        archive.extend_from_slice(&(super::MAX_FIELD as u32 + 1).to_be_bytes());
        let error = parse_pasteboard_archive(&archive).expect_err("must reject");
        assert!(matches!(error, PasteboardError::TooLarge { .. }));
    }

    /// Z_SYNC_FLUSH 流没有终止块，按声明长度读取。
    #[test]
    fn inflates_sync_flushed_stream() {
        use flate2::{Compress, Compression, FlushCompress, Status};

        let mut compressor = Compress::new(Compression::best(), true);
        let mut buffer = [0_u8; 64];
        let status = compressor
            .compress(b"hello", &mut buffer, FlushCompress::Sync)
            .expect("compress");
        assert_eq!(status, Status::Ok);
        let written = compressor.total_out() as usize;
        let archive = super::inflate_pasteboard(&buffer[..written], 5).expect("inflate");
        assert_eq!(archive, b"hello");
    }

    /// Fetch 与 AutoPasteboard 固定布局。
    #[test]
    fn control_message_layouts() {
        assert_eq!(clipboard_fetch(0x0102_0304), [0x0b, 0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(auto_pasteboard(true), [0x15, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(auto_pasteboard(false), [0x15, 0, 0, 2, 0, 0, 0, 0]);
    }
}
