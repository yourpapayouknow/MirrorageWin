//! Win32 剪贴板文本读写。

use mirrorage_protocol::pasteboard::{PUBLIC_JPEG, PUBLIC_PNG, PUBLIC_TIFF};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_TIFF;
use windows::core::PCWSTR;

use crate::error::{Result, WinError};

/// Unicode 文本剪贴板格式。
const CF_UNICODETEXT: u32 = 13;

/// 读取上限（UTF-16 单元）。
const MAX_TEXT: usize = 8 << 20;

/// PNG 注册剪贴板格式名。
const PNG_FORMAT: &str = "PNG";

/// JPEG 注册剪贴板格式名。
const JFIF_FORMAT: &str = "JFIF";

/// RTF 注册剪贴板格式名。
const RTF_FORMAT: &str = "Rich Text Format";

/// HTML 注册剪贴板格式名。
const HTML_FORMAT: &str = "HTML Format";

/// DIB 剪贴板格式。
const CF_DIB: u32 = 8;

/// 图像边长上限。
const MAX_IMAGE_SIDE: u32 = 8192;

/// 注册剪贴板格式；失败返回 0。
fn registered_format(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) }
}

/// 以 UTF-16LE 编码文本（含结尾 NUL）。
fn encode_utf16(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    units.into_iter().flat_map(u16::to_le_bytes).collect()
}

/// 一次写入多个格式；任一格式分配失败则不写剪贴板。
pub fn write_formats(formats: &[(u32, &[u8])]) -> Result<()> {
    let mut handles = Vec::with_capacity(formats.len());
    for &(format, data) in formats.iter().filter(|(_, data)| !data.is_empty()) {
        let Some(handle) = allocate(data) else {
            for (_, handle) in handles {
                let _ = unsafe { GlobalFree(Some(handle)) };
            }
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("GlobalLock 失败", "GlobalLock failed").into(),
            ));
        };
        handles.push((format, handle));
    }
    if handles.is_empty() {
        return Ok(());
    }
    open()?;
    let result = (|| {
        unsafe { EmptyClipboard()? };
        for (format, handle) in handles {
            unsafe { SetClipboardData(format, Some(HANDLE(handle.0)))? };
        }
        Ok(())
    })();
    let _ = unsafe { CloseClipboard() };
    result
}

/// 把字节复制到可移动全局内存；锁定失败返回 `None`。
fn allocate(data: &[u8]) -> Option<HGLOBAL> {
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len()) }.ok()?;
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        let _ = unsafe { GlobalFree(Some(handle)) };
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), pointer.cast::<u8>(), data.len());
    }
    let _ = unsafe { GlobalUnlock(handle) };
    Some(handle)
}

/// 结合文本与 HTML 一次写入（剪贴板保存）。
pub fn write_html(text: &str, html: &str) -> Result<()> {
    let plain = encode_utf16(text);
    let format = registered_format(HTML_FORMAT);
    if format == 0 || html.is_empty() {
        return write_formats(&[(CF_UNICODETEXT, &plain)]);
    }
    let fragment = format_html_fragment(html);
    write_formats(&[(CF_UNICODETEXT, &plain), (format, fragment.as_bytes())])
}

/// 构造 CF_HTML 片段：偏移以 10 位定长表示，相对片段起点。
fn format_html_fragment(body: &str) -> String {
    const PREFIX: &str = "<html><body><!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment--></body></html>";
    let head = |start: usize, end: usize| {
        format!(
            "Version:0.9\r\nStartHTML:0\r\nEndHTML:{end:010}\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n"
        )
    };
    let start = head(0, 0).len();
    let end = start + PREFIX.len() + body.len();
    format!("{}{PREFIX}{body}{SUFFIX}", head(start, end))
}

/// 剪贴板当前序列号。
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// 打开剪贴板；被其他进程短暂占用时重试。
fn open() -> Result<()> {
    opn_clp(None)
}

/// 打开指定窗口的剪贴板。
fn opn_clp(owner: Option<HWND>) -> Result<()> {
    let mut last = None;
    for _ in 0..10 {
        match unsafe { OpenClipboard(owner) } {
            Ok(()) => return Ok(()),
            Err(error) => {
                last = Some(error);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }
    Err(WinError::Windows(last.expect(mirrorage_core::locale::tr(
        "重试错误",
        "Retry error",
    ))))
}

/// 读取剪贴板文本；无文本时返回 `None`。
pub fn read_text() -> Result<Option<String>> {
    open()?;
    let result = read_locked();
    let _ = unsafe { CloseClipboard() };
    result
}

/// 在已打开的剪贴板上读取文本。
fn read_locked() -> Result<Option<String>> {
    let data = unsafe { GetClipboardData(CF_UNICODETEXT) }?;
    let handle = HGLOBAL(data.0);
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return Err(WinError::Renderer(
            mirrorage_core::locale::tr("GlobalLock 失败", "GlobalLock failed").into(),
        ));
    }
    let units = unsafe { copy_utf16(pointer.cast::<u16>()) };
    let _ = unsafe { GlobalUnlock(handle) };
    Ok(Some(String::from_utf16_lossy(&units)))
}

/// 复制 NUL 结尾的 UTF-16 文本。
unsafe fn copy_utf16(source: *const u16) -> Vec<u16> {
    let mut length = 0;
    while length < MAX_TEXT && unsafe { *source.add(length) } != 0 {
        length += 1;
    }
    unsafe { std::slice::from_raw_parts(source, length) }.to_vec()
}

/// 读取剪贴板图像；返回 UTI 与原始编码数据。
pub fn read_image() -> Result<Option<(&'static str, Vec<u8>)>> {
    open()?;
    let result = (|| {
        for (name, uti) in [(PNG_FORMAT, "public.png"), (JFIF_FORMAT, "public.jpeg")] {
            let format = registered_format(name);
            if format != 0
                && let Some(data) = read_bytes(format)?
            {
                return Ok(Some((uti, data)));
            }
        }
        if let Some(dib) = read_bytes(CF_DIB)?
            && let Some(png) = dib_to_png(&dib)?
        {
            return Ok(Some(("public.png", png)));
        }
        Ok(None)
    })();
    let _ = unsafe { CloseClipboard() };
    result
}

/// 写入 PNG、JPEG 或 TIFF 图像。
pub fn write_image(owner: HWND, uti: &str, data: &[u8]) -> Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let format = match uti {
        PUBLIC_PNG => registered_format(PNG_FORMAT),
        PUBLIC_JPEG => registered_format(JFIF_FORMAT),
        PUBLIC_TIFF => u32::from(CF_TIFF.0),
        _ => {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "不支持的图像类型",
                "Unsupported image type",
            )));
        }
    };
    if format == 0 {
        return Err(WinError::Renderer(
            mirrorage_core::locale::tr(
                "注册图像剪贴板格式失败",
                "Failed to register image clipboard format",
            )
            .into(),
        ));
    }
    opn_clp(Some(owner))?;
    let result = write_bytes(format, data);
    let _ = unsafe { CloseClipboard() };
    result
}

/// 把 DIB（BI_RGB 24/32bpp）转换为 PNG；不支持的格式返回 `None`。
fn dib_to_png(dib: &[u8]) -> Result<Option<Vec<u8>>> {
    if dib.len() < 40 {
        return Ok(None);
    }
    let header_size = u32::from_le_bytes(
        dib[0..4]
            .try_into()
            .expect(mirrorage_core::locale::tr("DIB 头", "DIB header")),
    ) as usize;
    if header_size < 40 || dib.len() < header_size {
        return Ok(None);
    }
    let width = i32::from_le_bytes(
        dib[4..8]
            .try_into()
            .expect(mirrorage_core::locale::tr("宽度", "Width")),
    );
    let signed_height = i32::from_le_bytes(
        dib[8..12]
            .try_into()
            .expect(mirrorage_core::locale::tr("高度", "Height")),
    );
    let bit_count = u16::from_le_bytes(
        dib[14..16]
            .try_into()
            .expect(mirrorage_core::locale::tr("位数", "Bit depth")),
    );
    let compression = u32::from_le_bytes(
        dib[16..20]
            .try_into()
            .expect(mirrorage_core::locale::tr("压缩", "Compression")),
    );
    let rle = matches!(compression, 1 | 2);
    if (compression != 0 && !rle)
        || !matches!(bit_count, 1 | 4 | 8 | 24 | 32)
        || width <= 0
        || signed_height == 0
    {
        return Ok(None);
    }
    if rle && !matches!((compression, bit_count), (1, 8) | (2, 4)) {
        return Ok(None);
    }
    let width = width as usize;
    let height = signed_height.unsigned_abs() as usize;
    if width as u32 > MAX_IMAGE_SIDE || height as u32 > MAX_IMAGE_SIDE {
        return Ok(None);
    }
    let top_down = signed_height < 0;
    let palette_count: usize = match bit_count {
        1 => 2,
        4 => 16,
        8 => 256,
        _ => 0,
    };
    let palette = if palette_count > 0 {
        let end = header_size + palette_count * 4;
        if dib.len() < end {
            return Ok(None);
        }
        Some(&dib[header_size..end])
    } else {
        None
    };
    let offset_base = header_size + palette_count * 4;
    if rle {
        let palette = palette.expect(mirrorage_core::locale::tr("RLE 调色板", "RLE palette"));
        let Some(indices) = decode_rle(&dib[offset_base..], width, height, compression == 2)?
        else {
            return Ok(None);
        };
        let mut rgba = vec![0_u8; width * height * 4];
        for (index, sample) in indices.iter().enumerate() {
            let offset = usize::from(*sample) * 4;
            if offset + 4 > palette.len() {
                return Ok(None);
            }
            rgba[index * 4] = palette[offset + 2];
            rgba[index * 4 + 1] = palette[offset + 1];
            rgba[index * 4 + 2] = palette[offset];
            rgba[index * 4 + 3] = 0xff;
        }
        return encode_png(&rgba, width, height);
    }
    let row_bytes = (width * usize::from(bit_count)).div_ceil(8).div_ceil(4) * 4;
    if dib.len() < offset_base + row_bytes * height {
        return Ok(None);
    }
    let bytes_per_pixel = usize::from(bit_count.div_ceil(8));
    let mut rgba = vec![0_u8; width * height * 4];
    for row in 0..height {
        let source_row = if top_down { row } else { height - 1 - row };
        let start = offset_base + source_row * row_bytes;
        for column in 0..width {
            let output = (row * width + column) * 4;
            if let Some(palette) = palette {
                let index = match bit_count {
                    1 => {
                        let byte = dib[start + column / 8];
                        usize::from((byte >> (7 - column % 8)) & 1)
                    }
                    4 => {
                        let byte = dib[start + column / 2];
                        usize::from(if column % 2 == 0 {
                            byte >> 4
                        } else {
                            byte & 0x0f
                        })
                    }
                    _ => usize::from(dib[start + column]),
                };
                let entry = &palette[index * 4..index * 4 + 4];
                rgba[output] = entry[2];
                rgba[output + 1] = entry[1];
                rgba[output + 2] = entry[0];
                rgba[output + 3] = 0xff;
                continue;
            }
            let offset = start + column * bytes_per_pixel;
            rgba[output] = dib[offset + 2];
            rgba[output + 1] = dib[offset + 1];
            rgba[output + 2] = dib[offset];
            rgba[output + 3] = if bytes_per_pixel == 4 {
                dib[offset + 3]
            } else {
                0xff
            };
        }
    }
    encode_png(&rgba, width, height)
}

/// 读取剪贴板 RTF；无 RTF 时返回 `None`。
pub fn read_rtf() -> Result<Option<Vec<u8>>> {
    open()?;
    let result = (|| {
        let format = registered_format(RTF_FORMAT);
        if format == 0 {
            return Ok(None);
        }
        read_bytes(format)
    })();
    let _ = unsafe { CloseClipboard() };
    result
}

/// 写入剪贴板 RTF。
pub fn write_rtf(data: &[u8]) -> Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    open()?;
    let format = registered_format(RTF_FORMAT);
    let result = if format == 0 {
        Err(WinError::Renderer(
            mirrorage_core::locale::tr(
                "注册 RTF 剪贴板格式失败",
                "Failed to register RTF clipboard format",
            )
            .into(),
        ))
    } else {
        write_bytes(format, data)
    };
    let _ = unsafe { CloseClipboard() };
    result
}

/// 解码 RLE4/RLE8 索引平面。
fn decode_rle(data: &[u8], width: usize, height: usize, four_bit: bool) -> Result<Option<Vec<u8>>> {
    let mut indices = vec![0_u8; width * height];
    let mut x = 0_usize;
    let mut y = 0_usize;
    let mut position = 0_usize;
    while position + 1 < data.len() && y < height {
        let count = usize::from(data[position]);
        let value = data[position + 1];
        position += 2;
        if count > 0 {
            for index in 0..count {
                if x >= width || y >= height {
                    return Ok(None);
                }
                let sample = if four_bit {
                    if index % 2 == 0 {
                        value >> 4
                    } else {
                        value & 0x0f
                    }
                } else {
                    value
                };
                indices[y * width + x] = sample;
                x += 1;
            }
            continue;
        }
        match value {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                if position + 2 > data.len() {
                    return Ok(None);
                }
                x += usize::from(data[position]);
                y += usize::from(data[position + 1]);
                position += 2;
            }
            _ => {
                let run = usize::from(value);
                let bytes = if four_bit { run.div_ceil(2) } else { run };
                if position + bytes > data.len() {
                    return Ok(None);
                }
                for index in 0..run {
                    if x >= width || y >= height {
                        return Ok(None);
                    }
                    let sample = if four_bit {
                        let byte = data[position + index / 2];
                        if index % 2 == 0 {
                            byte >> 4
                        } else {
                            byte & 0x0f
                        }
                    } else {
                        data[position + index]
                    };
                    indices[y * width + x] = sample;
                    x += 1;
                }
                position += bytes;
                if position % 2 == 1 {
                    position += 1;
                }
            }
        }
    }
    Ok(Some(indices))
}

/// 把 RGBA 数据编码为 PNG。
fn encode_png(rgba: &[u8], width: usize, height: usize) -> Result<Option<Vec<u8>>> {
    let mut png = Vec::new();
    {
        let mut encoder =
            png::Encoder::new(std::io::Cursor::new(&mut png), width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|error| {
            WinError::Renderer(mirrorage_core::loc!(
                format,
                "PNG 编码: {error}",
                "PNG encoding: {error}"
            ))
        })?;
        writer.write_image_data(rgba).map_err(|error| {
            WinError::Renderer(mirrorage_core::loc!(
                format,
                "PNG 编码: {error}",
                "PNG encoding: {error}"
            ))
        })?;
    }
    Ok(Some(png))
}

/// 读取注册格式的字节数据。
fn read_bytes(format: u32) -> Result<Option<Vec<u8>>> {
    let Ok(data) = (unsafe { GetClipboardData(format) }) else {
        return Ok(None);
    };
    let handle = HGLOBAL(data.0);
    let size = unsafe { GlobalSize(handle) };
    if size == 0 {
        return Ok(None);
    }
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        return Err(WinError::Renderer(
            mirrorage_core::locale::tr("GlobalLock 失败", "GlobalLock failed").into(),
        ));
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size) }.to_vec();
    let _ = unsafe { GlobalUnlock(handle) };
    Ok(Some(bytes))
}

/// 写入注册格式的字节数据。
fn write_bytes(format: u32, data: &[u8]) -> Result<()> {
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, data.len())? };
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        let _ = unsafe { GlobalFree(Some(handle)) };
        return Err(WinError::Renderer(
            mirrorage_core::locale::tr("GlobalLock 失败", "GlobalLock failed").into(),
        ));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), pointer.cast::<u8>(), data.len());
    }
    let _ = unsafe { GlobalUnlock(handle) };
    let result = (|| {
        unsafe { EmptyClipboard()? };
        unsafe { SetClipboardData(format, Some(HANDLE(handle.0)))? };
        Ok(())
    })();
    if result.is_err() {
        let _ = unsafe { GlobalFree(Some(handle)) };
    }
    result
}

/// 写入剪贴板文本。
pub fn write_text(text: &str) -> Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = units.len() * 2;
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes)? };
    let pointer = unsafe { GlobalLock(handle) };
    if pointer.is_null() {
        let _ = unsafe { GlobalFree(Some(handle)) };
        return Err(WinError::Renderer(
            mirrorage_core::locale::tr("GlobalLock 失败", "GlobalLock failed").into(),
        ));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr().cast::<u8>(), pointer.cast::<u8>(), bytes);
    }
    let _ = unsafe { GlobalUnlock(handle) };
    open()?;
    let result = (|| {
        unsafe { EmptyClipboard()? };
        unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(handle.0)))? };
        Ok(())
    })();
    let _ = unsafe { CloseClipboard() };
    if result.is_err() {
        let _ = unsafe { GlobalFree(Some(handle)) };
    }
    result
}

#[cfg(test)]
mod tests {
    use mirrorage_protocol::pasteboard::{
        Clipboard, PUBLIC_TIFF, build_pasteboard_archive, parse_pasteboard_archive,
    };
    use windows::Win32::System::DataExchange::{CloseClipboard, CountClipboardFormats};

    use super::{CF_TIFF, dib_to_png, format_html_fragment, open, read_bytes, write_image};

    /// 验证 TIFF 剪贴板原字节。
    #[test]
    #[ignore = "需要隔离的 Windows 剪贴板"]
    fn tiff_clp() {
        assert_eq!(
            std::env::var("MIRRORAGE_TEST_CLIP").as_deref(),
            Ok("isolated")
        );
        let window = crate::Window::create("Mirrorage TIFF", 64, 64, |_| {}).expect("测试窗口");
        open().expect("打开隔离剪贴板");
        let formats = unsafe { CountClipboardFormats() };
        let _ = unsafe { CloseClipboard() };
        assert_eq!(formats, 0);
        let tiff: [u8; 123] = [
            73, 73, 42, 0, 8, 0, 0, 0, 9, 0, 0, 1, 4, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 4, 0, 1, 0,
            0, 0, 1, 0, 0, 0, 2, 1, 3, 0, 1, 0, 0, 0, 8, 0, 0, 0, 3, 1, 3, 0, 1, 0, 0, 0, 1, 0, 0,
            0, 6, 1, 3, 0, 1, 0, 0, 0, 1, 0, 0, 0, 17, 1, 4, 0, 1, 0, 0, 0, 122, 0, 0, 0, 21, 1, 3,
            0, 1, 0, 0, 0, 1, 0, 0, 0, 22, 1, 4, 0, 1, 0, 0, 0, 1, 0, 0, 0, 23, 1, 4, 0, 1, 0, 0,
            0, 1, 0, 0, 0, 0, 0, 0, 0, 128,
        ];
        let archive = build_pasteboard_archive(&Clipboard::new_image(PUBLIC_TIFF, &tiff));
        let clipboard = parse_pasteboard_archive(&archive).expect("Apple 剪贴板");
        let (uti, image) = clipboard.image().expect("TIFF 图像");
        write_image(window.hwnd(), uti, image).expect("写入 TIFF");
        open().expect("打开隔离剪贴板");
        let data = read_bytes(u32::from(CF_TIFF.0));
        let _ = unsafe { CloseClipboard() };
        let received = data.expect("读取 TIFF").expect("TIFF 格式");
        assert!(received.starts_with(&tiff));
        println!("tiff_bytes={}", tiff.len());
    }

    /// 24bpp DIB 转换为 PNG。
    #[test]
    fn converts_24bpp_dib() {
        let mut dib = vec![0_u8; 40 + 8];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24_u16.to_le_bytes());
        dib[40..43].copy_from_slice(&[0, 0, 255]);
        dib[44..47].copy_from_slice(&[0, 255, 0]);
        let png = dib_to_png(&dib).expect("转换").expect("PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    }

    /// RLE8 DIB 转换为 PNG。
    #[test]
    fn converts_rle8_dib() {
        let mut dib = vec![0_u8; 40 + 256 * 4 + 8];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&2_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&8_u16.to_le_bytes());
        dib[16..20].copy_from_slice(&1_u32.to_le_bytes());
        dib[40..44].copy_from_slice(&[0, 0, 255, 0]);
        dib[44..48].copy_from_slice(&[0, 255, 0, 0]);
        let offset = 40 + 256 * 4;
        dib[offset..offset + 8].copy_from_slice(&[2, 0, 0, 0, 2, 1, 0, 1]);
        let png = dib_to_png(&dib).expect("转换").expect("PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    }

    /// 1bpp DIB 转换为 PNG。
    #[test]
    fn converts_1bpp_dib() {
        let mut dib = vec![0_u8; 40 + 2 * 4 + 4];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&1_u16.to_le_bytes());
        dib[40..44].copy_from_slice(&[0, 0, 0, 0]);
        dib[44..48].copy_from_slice(&[255, 255, 255, 0]);
        dib[48] = 0b1000_0000;
        let png = dib_to_png(&dib).expect("转换").expect("PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    }

    /// 8bpp 调色板 DIB 转换为 PNG。
    #[test]
    fn converts_8bpp_palette_dib() {
        let mut dib = vec![0_u8; 40 + 256 * 4 + 4];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2_i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1_i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1_u16.to_le_bytes());
        dib[14..16].copy_from_slice(&8_u16.to_le_bytes());
        dib[40..44].copy_from_slice(&[0, 0, 255, 0]);
        dib[44..48].copy_from_slice(&[0, 255, 0, 0]);
        let pixels = 40 + 256 * 4;
        dib[pixels..pixels + 2].copy_from_slice(&[0, 1]);
        let png = dib_to_png(&dib).expect("转换").expect("PNG");
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    }

    /// 过短或非 BI_RGB DIB 返回 None。
    #[test]
    fn rejects_invalid_dib() {
        assert_eq!(dib_to_png(&[0_u8; 4]).expect("解析"), None);
        assert_eq!(dib_to_png(&[]).expect("解析"), None);
    }

    /// CF_HTML 头部偏移落在片段标记上。
    #[test]
    fn formats_html_fragment_offsets() {
        let prefix = "<html><body><!--StartFragment-->";
        let fragment = format_html_fragment("<b>hi</b>");
        let header_len = fragment.find(prefix).expect("片段起点");
        assert!(fragment[header_len..].starts_with(prefix));
        assert!(fragment[header_len..].ends_with("<!--EndFragment--></body></html>"));
        let offset = |name: &str| fragment[..header_len].find(name).map(|at| at + name.len());
        let field = |name: &str| -> usize {
            let at = offset(name).expect("头部字段");
            fragment[at..]
                .split("\r\n")
                .next()
                .expect("字段值")
                .parse()
                .expect("偏移")
        };
        assert_eq!(field("StartHTML:"), 0);
        assert_eq!(field("StartFragment:"), header_len);
    }
}
