//! RFB 编码编号。

use std::fmt;

/// RFB 编码；保留未知编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Encoding(pub i32);

impl Encoding {
    /// 原始 BGRA。
    pub const RAW: Self = Self(0);
    /// 复制矩形。
    pub const COPY_RECT: Self = Self(1);
    /// Hextile。
    pub const HEXTILE: Self = Self(5);
    /// Zlib。
    pub const ZLIB: Self = Self(6);
    /// ZRLE。
    pub const ZRLE: Self = Self(16);
    /// Apple 半色调。
    pub const APPLE_HALFTONE: Self = Self(1000);
    /// Apple 灰度。
    pub const APPLE_GRAY: Self = Self(1001);
    /// Apple 千色。
    pub const APPLE_THOUSANDS: Self = Self(1002);
    /// Apple 媒体流。
    pub const MEDIA_STREAM: Self = Self(1010);
    /// Apple MVS。
    pub const MVS: Self = Self(1011);
    /// 光标位置。
    pub const CURSOR_POSITION: Self = Self(1100);
    /// 显示器信息。
    pub const DISPLAY_INFO: Self = Self(1101);
    /// 用户信息。
    pub const USER_INFO: Self = Self(1102);
    /// 记录层换钥。
    pub const REKEY: Self = Self(1103);
    /// 光标图像。
    pub const CURSOR_IMAGE: Self = Self(1104);
    /// 显示器布局。
    pub const DISPLAY_LAYOUT: Self = Self(1105);
    /// 厂商 keysym。
    pub const VENDOR_KEYSYMS: Self = Self(1107);
    /// 键盘来源。
    pub const KEYBOARD_SOURCE: Self = Self(1109);
    /// 设备信息。
    pub const DEVICE_INFO: Self = Self(1110);
    /// 富光标。
    pub const RICH_CURSOR: Self = Self(-239);
    /// 指针位置。
    pub const POINTER_POSITION: Self = Self(-232);
    /// 最后一个矩形。
    pub const LAST_RECT: Self = Self(-224);
    /// 桌面尺寸变化。
    pub const DESKTOP_SIZE: Self = Self(-223);
    /// 桌面名称。
    pub const DESKTOP_NAME: Self = Self(-307);
    /// 扩展桌面尺寸。
    pub const EXTENDED_DESKTOP_SIZE: Self = Self(-308);

    /// 名称。
    pub const fn name(self) -> &'static str {
        match self.0 {
            0 => "raw",
            1 => "copyrect",
            5 => "hextile",
            6 => "zlib",
            16 => "zrle",
            1000 => "apple-halftone",
            1001 => "apple-gray",
            1002 => "apple-thousands",
            1010 => "media-stream",
            1011 => "mvs",
            1100 => "cursor-position",
            1101 => "display-info",
            1102 => "user-info",
            1103 => "rekey",
            1104 => "cursor-image",
            1105 => "display-layout",
            1107 => "vendor-keysyms",
            1109 => "keyboard-source",
            1110 => "device-info",
            -239 => "rich-cursor",
            -232 => "pointer-position",
            -224 => "last-rect",
            -223 => "desktop-size",
            -307 => "desktop-name",
            -308 => "extended-desktop-size",
            _ => "unknown",
        }
    }

    /// 是否携带像素。
    pub const fn carries_pixels(self) -> bool {
        matches!(self.0, 0 | 1 | 5 | 6 | 16 | 1000 | 1001 | 1002 | 1011)
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.name() == "unknown" {
            write!(formatter, "encoding({})", self.0)
        } else {
            write!(formatter, "{}({})", self.name(), self.0)
        }
    }
}

/// 当前解码器已实现的编码。
pub const SUPPORTED_ENCODINGS: &[Encoding] = &[
    Encoding::MVS,
    Encoding::ZRLE,
    Encoding::HEXTILE,
    Encoding::ZLIB,
    Encoding::APPLE_HALFTONE,
    Encoding::APPLE_GRAY,
    Encoding::APPLE_THOUSANDS,
    Encoding::COPY_RECT,
    Encoding::RAW,
    Encoding::DISPLAY_INFO,
    Encoding::DISPLAY_LAYOUT,
    Encoding::CURSOR_IMAGE,
];

/// Go 基线的标准画面编码顺序。
pub const STANDARD_PICTURE_ENCODINGS: &[Encoding] = &[
    Encoding::ZRLE,
    Encoding::HEXTILE,
    Encoding::ZLIB,
    Encoding::COPY_RECT,
    Encoding::RAW,
];

/// Go 基线的标准元数据编码。
pub const STANDARD_METADATA_ENCODINGS: &[Encoding] = &[
    Encoding::RICH_CURSOR,
    Encoding::POINTER_POSITION,
    Encoding::DESKTOP_SIZE,
    Encoding::EXTENDED_DESKTOP_SIZE,
    Encoding::DESKTOP_NAME,
    Encoding::LAST_RECT,
];

/// Go 基线的 Apple 元数据编码。
pub const APPLE_METADATA_ENCODINGS: &[Encoding] = &[
    Encoding::CURSOR_IMAGE,
    Encoding::CURSOR_POSITION,
    Encoding::DESKTOP_SIZE,
    Encoding::DISPLAY_INFO,
    Encoding::DISPLAY_LAYOUT,
    Encoding::VENDOR_KEYSYMS,
    Encoding::KEYBOARD_SOURCE,
    Encoding::DEVICE_INFO,
];

#[cfg(test)]
mod tests {
    use super::Encoding;

    #[test]
    fn names_and_display() {
        assert_eq!(Encoding::RAW.name(), "raw");
        assert_eq!(Encoding(999).name(), "unknown");
        assert_eq!(Encoding(-999).to_string(), "encoding(-999)");
    }

    #[test]
    fn pixel_encodings_are_marked() {
        assert!(Encoding::RAW.carries_pixels());
        assert!(Encoding::MVS.carries_pixels());
        assert!(!Encoding::DESKTOP_SIZE.carries_pixels());
    }
}
