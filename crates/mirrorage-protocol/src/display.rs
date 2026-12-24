//! Apple 显示器配置（0x1d）与布局（0x451）。

/// 虚拟显示器最大边长。
pub const MAXIMUM_DISPLAY_SIDE: u32 = 16384;
/// 布局头长度。
pub const LAYOUT_HEADER_SIZE: usize = 0x14;
/// 单显示器记录长度。
pub const LAYOUT_RECORD_SIZE: usize = 0x38;
/// 布局显示器数量上限。
pub const MAXIMUM_LAYOUT_DISPLAYS: usize = 25;

/// 显示器协议错误。
#[derive(Debug, thiserror::Error)]
pub enum DisplayError {
    /// 尺寸无效。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("虚拟显示器尺寸无效", "Invalid virtual display dimensions"))]
    InvalidSize,
    /// 密度无效。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("虚拟显示器密度必须为 1 或 2", "Virtual display density must be 1 or 2"))]
    InvalidDensity,
    /// 布局数据不足。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("显示器布局截断", "Display layout truncated"))]
    Truncated,
    /// 显示器数量超限。
    #[error("{_mrg_l0}{count}{_mrg_l1}{limit}", _mrg_l0 = mirrorage_core::locale::tr("显示器布局包含 ", "Display layout contains "), _mrg_l1 = mirrorage_core::locale::tr(" 个显示器，超过上限 ", " displays, exceeding limit "))]
    TooManyDisplays {
        /// 实际数量。
        count: usize,
        /// 上限。
        limit: usize,
    },
    /// 布局长度不足。
    #[error("{_mrg_l0}{length}{_mrg_l1}{count}{_mrg_l2}", _mrg_l0 = mirrorage_core::locale::tr("显示器布局长度 ", "Display layout length "), _mrg_l1 = mirrorage_core::locale::tr(" 不足以容纳 ", " cannot contain "), _mrg_l2 = mirrorage_core::locale::tr(" 个显示器", " displays"))]
    ShortLayout {
        /// 实际长度。
        length: usize,
        /// 显示器数量。
        count: usize,
    },
}

/// 虚拟显示器请求。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualDisplay {
    /// 逻辑宽度（点）。
    pub width: u32,
    /// 逻辑高度（点）。
    pub height: u32,
    /// 密度，1 或 2。
    pub density: u32,
    /// 最大像素宽度。
    pub maximum_width: u32,
    /// 最大像素高度。
    pub maximum_height: u32,
    /// 刷新率。
    pub refresh_rate: f64,
    /// 是否请求 HDR。
    pub hdr: bool,
}

impl VirtualDisplay {
    /// 创建密度为 1 或 2 的虚拟显示器请求。
    pub fn new(width: u32, height: u32, density: u32) -> Result<Self, DisplayError> {
        if width == 0 || height == 0 {
            return Err(DisplayError::InvalidSize);
        }
        if density != 1 && density != 2 {
            return Err(DisplayError::InvalidDensity);
        }
        let pixel_width = width.saturating_mul(density);
        let pixel_height = height.saturating_mul(density);
        Ok(Self {
            width,
            height,
            density,
            maximum_width: pixel_width.min(MAXIMUM_DISPLAY_SIDE),
            maximum_height: pixel_height.min(MAXIMUM_DISPLAY_SIDE),
            refresh_rate: 60.0,
            hdr: false,
        })
    }
}

/// 构建 0x1d SetDisplayConfiguration 消息。
pub fn virtual_display_message(display: &VirtualDisplay) -> Result<Vec<u8>, DisplayError> {
    if display.width == 0 || display.height == 0 {
        return Err(DisplayError::InvalidSize);
    }
    if display.density != 1 && display.density != 2 {
        return Err(DisplayError::InvalidDensity);
    }
    let pixel_width = display.width.saturating_mul(display.density);
    let pixel_height = display.height.saturating_mul(display.density);
    let maximum_width = display
        .maximum_width
        .min(MAXIMUM_DISPLAY_SIDE)
        .max(pixel_width);
    let maximum_height = display
        .maximum_height
        .min(MAXIMUM_DISPLAY_SIDE)
        .max(pixel_height);
    let millimetres = |points: u32| ((points as f32) / 132.0 * 25.4).to_bits();

    let mut descriptor = Vec::with_capacity(0xb8);
    descriptor.extend_from_slice(&0xb8_u16.to_be_bytes());
    descriptor.resize(0x7a, 0);
    descriptor.extend_from_slice(&1_u32.to_be_bytes());
    descriptor.extend_from_slice(&4_u32.to_be_bytes());
    descriptor.extend_from_slice(&millimetres(display.width).to_be_bytes());
    descriptor.extend_from_slice(&millimetres(display.height).to_be_bytes());
    descriptor.extend_from_slice(&maximum_width.to_be_bytes());
    descriptor.extend_from_slice(&maximum_height.to_be_bytes());
    descriptor.extend_from_slice(&0_u16.to_be_bytes());
    descriptor.extend_from_slice(&0_u16.to_be_bytes());
    descriptor.extend_from_slice(&7_u32.to_be_bytes());
    descriptor.extend_from_slice(&1_u16.to_be_bytes());
    descriptor.extend_from_slice(&pixel_width.to_be_bytes());
    descriptor.extend_from_slice(&pixel_height.to_be_bytes());
    descriptor.extend_from_slice(&display.width.to_be_bytes());
    descriptor.extend_from_slice(&display.height.to_be_bytes());
    descriptor.extend_from_slice(&display.refresh_rate.to_bits().to_be_bytes());
    descriptor.extend_from_slice(&u32::from(display.hdr).to_be_bytes());
    debug_assert_eq!(descriptor.len(), 0xb8);

    let mut body = Vec::with_capacity(8 + descriptor.len());
    body.extend_from_slice(&1_u16.to_be_bytes());
    body.extend_from_slice(&1_u16.to_be_bytes());
    body.extend_from_slice(&0_u32.to_be_bytes());
    body.extend_from_slice(&descriptor);

    let mut message = Vec::with_capacity(4 + body.len());
    message.extend_from_slice(&[0x1d, 0]);
    message.extend_from_slice(&(body.len() as u16).to_be_bytes());
    message.extend_from_slice(&body);
    Ok(message)
}

/// 显示器布局。
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayLayout {
    /// 布局版本。
    pub version: u16,
    /// 桌面宽度。
    pub desktop_width: u16,
    /// 桌面高度。
    pub desktop_height: u16,
    /// 帧缓冲宽度。
    pub framebuffer_width: u16,
    /// 帧缓冲高度。
    pub framebuffer_height: u16,
    /// 当前显示器 ID。
    pub current: u32,
    /// 会话状态。
    pub session_state: u32,
    /// 显示器列表。
    pub displays: Vec<Display>,
}

impl DisplayLayout {
    /// 首个显示器的缩放；归一化规则与 Go 一致。
    pub fn scale(&self) -> f64 {
        match self.displays.first() {
            Some(display) if display.scale > 0.0 && display.scale <= 1.0 => display.scale,
            _ => 1.0,
        }
    }

    /// 当前显示器；`current` 未匹配时回退首个。
    pub fn current_display(&self) -> Option<&Display> {
        self.displays
            .iter()
            .find(|display| display.id == self.current)
            .or_else(|| self.displays.first())
    }
}

/// 单个显示器。
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// 显示器 ID。
    pub id: u32,
    /// 像素密度。
    pub density: f64,
    /// 缩放。
    pub scale: f64,
    /// 逻辑矩形。
    pub logical: DisplayRect,
    /// 物理矩形。
    pub backing: DisplayRect,
    /// 标志。
    pub flags: u32,
}

/// 显示器矩形，坐标为有符号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayRect {
    /// 左。
    pub x: i32,
    /// 上。
    pub y: i32,
    /// 宽。
    pub width: i32,
    /// 高。
    pub height: i32,
}

/// 解析 0x451 布局负载。
pub fn parse_display_layout(payload: &[u8]) -> Result<DisplayLayout, DisplayError> {
    if payload.len() < LAYOUT_HEADER_SIZE {
        return Err(DisplayError::Truncated);
    }
    let count = usize::from(u16::from_be_bytes([payload[0x12], payload[0x13]]));
    if count > MAXIMUM_LAYOUT_DISPLAYS {
        return Err(DisplayError::TooManyDisplays {
            count,
            limit: MAXIMUM_LAYOUT_DISPLAYS,
        });
    }
    let needed = LAYOUT_HEADER_SIZE + count * LAYOUT_RECORD_SIZE;
    if payload.len() < needed {
        return Err(DisplayError::ShortLayout {
            length: payload.len(),
            count,
        });
    }
    let mut layout = DisplayLayout {
        version: u16::from_be_bytes([payload[0], payload[1]]),
        desktop_width: u16::from_be_bytes([payload[2], payload[3]]),
        desktop_height: u16::from_be_bytes([payload[4], payload[5]]),
        framebuffer_width: u16::from_be_bytes([payload[6], payload[7]]),
        framebuffer_height: u16::from_be_bytes([payload[8], payload[9]]),
        current: u32::from_be_bytes([payload[0x0a], payload[0x0b], payload[0x0c], payload[0x0d]]),
        session_state: u32::from_be_bytes([
            payload[0x0e],
            payload[0x0f],
            payload[0x10],
            payload[0x11],
        ]),
        displays: Vec::with_capacity(count),
    };
    for index in 0..count {
        let record =
            &payload[LAYOUT_HEADER_SIZE + index * LAYOUT_RECORD_SIZE..][..LAYOUT_RECORD_SIZE];
        let edges = |offset: usize| {
            let top = i32::from(i16::from_be_bytes([record[offset], record[offset + 1]]));
            let left = i32::from(i16::from_be_bytes([record[offset + 2], record[offset + 3]]));
            let bottom = i32::from(i16::from_be_bytes([record[offset + 4], record[offset + 5]]));
            let right = i32::from(i16::from_be_bytes([record[offset + 6], record[offset + 7]]));
            DisplayRect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            }
        };
        let mut density = f64::from_bits(u64::from_be_bytes(
            record[0x00..0x08].try_into().expect("density"),
        ));
        let mut scale = f64::from_bits(u64::from_be_bytes(
            record[0x08..0x10].try_into().expect("scale"),
        ));
        if scale.is_nan() || scale <= 0.0 || scale > 1.0 {
            scale = 1.0;
        }
        let logical = edges(0x14);
        let backing = edges(0x1c);
        if density == 0.0 && logical.width > 0 {
            density = f64::from(backing.width) / f64::from(logical.width) / scale;
        }
        layout.displays.push(Display {
            id: u32::from_be_bytes([record[0x10], record[0x11], record[0x12], record[0x13]]),
            density,
            scale,
            logical,
            backing,
            flags: u32::from_be_bytes([record[0x24], record[0x25], record[0x26], record[0x27]]),
        });
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::{DisplayError, VirtualDisplay, parse_display_layout, virtual_display_message};

    /// 0x1d 消息的关键字段与尺寸。
    #[test]
    fn builds_virtual_display_message() {
        let mut display = VirtualDisplay::new(1920, 1200, 1).expect("display");
        assert_eq!(display.refresh_rate, 60.0);
        display.refresh_rate = 30.0;
        display.hdr = true;
        let message = virtual_display_message(&display).expect("message");
        assert_eq!(message.len(), 4 + 8 + 0xb8);
        assert_eq!(&message[0..2], &[0x1d, 0]);
        assert_eq!(u16::from_be_bytes([message[2], message[3]]), 0xc0);
        let base = 12;
        assert_eq!(u16::from_be_bytes([message[base], message[base + 1]]), 0xb8);
        assert_eq!(
            u32::from_be_bytes([
                message[base + 0x7a],
                message[base + 0x7b],
                message[base + 0x7c],
                message[base + 0x7d],
            ]),
            1
        );
        assert_eq!(
            u32::from_be_bytes([
                message[base + 0x8a],
                message[base + 0x8b],
                message[base + 0x8c],
                message[base + 0x8d],
            ]),
            1920
        );
        assert_eq!(
            u32::from_be_bytes([
                message[base + 0x9c],
                message[base + 0x9d],
                message[base + 0x9e],
                message[base + 0x9f],
            ]),
            1920
        );
        assert_eq!(
            f64::from_bits(u64::from_be_bytes(
                message[base + 0xac..base + 0xb4]
                    .try_into()
                    .expect("refresh")
            )),
            30.0
        );
        assert_eq!(&message[base + 0xb4..base + 0xb8], &1_u32.to_be_bytes());
    }

    /// 0x451 布局解析。
    #[test]
    fn parses_display_layout() {
        let mut payload = vec![0_u8; 0x14 + 0x38];
        payload[0..2].copy_from_slice(&3_u16.to_be_bytes());
        payload[2..4].copy_from_slice(&1920_u16.to_be_bytes());
        payload[4..6].copy_from_slice(&1200_u16.to_be_bytes());
        payload[6..8].copy_from_slice(&1920_u16.to_be_bytes());
        payload[8..10].copy_from_slice(&1200_u16.to_be_bytes());
        payload[0x0a..0x0e].copy_from_slice(&1_u32.to_be_bytes());
        payload[0x0e..0x12].copy_from_slice(&4_u32.to_be_bytes());
        payload[0x12..0x14].copy_from_slice(&1_u16.to_be_bytes());
        let record = &mut payload[0x14..];
        record[0x00..0x08].copy_from_slice(&1.0_f64.to_bits().to_be_bytes());
        record[0x08..0x10].copy_from_slice(&0.5_f64.to_bits().to_be_bytes());
        record[0x10..0x14].copy_from_slice(&1_u32.to_be_bytes());
        let edges = [
            (0_i16, 0_i16, 1200_i16, 1920_i16),
            (0_i16, 0_i16, 2400_i16, 3840_i16),
        ];
        for (offset, (top, left, bottom, right)) in [(0x14, edges[0]), (0x1c, edges[1])] {
            record[offset..offset + 2].copy_from_slice(&top.to_be_bytes());
            record[offset + 2..offset + 4].copy_from_slice(&left.to_be_bytes());
            record[offset + 4..offset + 6].copy_from_slice(&bottom.to_be_bytes());
            record[offset + 6..offset + 8].copy_from_slice(&right.to_be_bytes());
        }
        record[0x24..0x28].copy_from_slice(&1_u32.to_be_bytes());
        let layout = parse_display_layout(&payload).expect("layout");
        assert_eq!(layout.version, 3);
        assert_eq!(layout.framebuffer_width, 1920);
        assert_eq!(layout.framebuffer_height, 1200);
        assert_eq!(layout.current, 1);
        assert_eq!(layout.displays.len(), 1);
        assert_eq!(layout.displays[0].id, 1);
        assert_eq!(layout.displays[0].scale, 0.5);
        assert_eq!(layout.displays[0].logical.width, 1920);
        assert_eq!(layout.displays[0].backing.width, 3840);
        assert_eq!(layout.displays[0].flags, 1);
        assert_eq!(layout.scale(), 0.5);
        assert_eq!(layout.current_display().map(|display| display.id), Some(1));
    }

    /// 无显示器或 scale 越界时回退 1。
    #[test]
    fn scale_defaults_to_one() {
        let mut payload = vec![0_u8; 0x14];
        payload[0x12..0x14].copy_from_slice(&0_u16.to_be_bytes());
        let empty = parse_display_layout(&payload).expect("layout");
        assert_eq!(empty.scale(), 1.0);
        assert!(empty.current_display().is_none());

        let mut payload = vec![0_u8; 0x14 + 0x38];
        payload[0x12..0x14].copy_from_slice(&1_u16.to_be_bytes());
        payload[0x14 + 0x08..0x14 + 0x10].copy_from_slice(&2.0_f64.to_bits().to_be_bytes());
        let invalid = parse_display_layout(&payload).expect("layout");
        assert_eq!(invalid.scale(), 1.0);
    }

    /// 截断与超限被拒绝。
    #[test]
    fn rejects_invalid_layout() {
        assert!(matches!(
            parse_display_layout(&[0; 4]),
            Err(DisplayError::Truncated)
        ));
        let mut payload = vec![0_u8; 0x14];
        payload[0x12..0x14].copy_from_slice(&30_u16.to_be_bytes());
        assert!(matches!(
            parse_display_layout(&payload),
            Err(DisplayError::TooManyDisplays { .. })
        ));
    }
}
