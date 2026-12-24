//! BGRA 帧缓冲与矩形操作。

/// 最大边长。
const MAX_DIMENSION: u32 = 16384;
/// 最大缓冲字节数。
const MAX_BYTES: usize = 512 << 20;

/// 帧缓冲错误。
#[derive(Debug, thiserror::Error)]
pub enum FramebufferError {
    /// 尺寸为零或超过上限。
    #[error("{_mrg_l0}{width}x{height}", _mrg_l0 = mirrorage_core::locale::tr("帧缓冲尺寸非法: ", "Invalid framebuffer dimensions: "))]
    InvalidSize {
        /// 宽度。
        width: u32,
        /// 高度。
        height: u32,
    },
    /// 分配超过上限。
    #[error("{_mrg_l0}{limit}{_mrg_l1}", _mrg_l0 = mirrorage_core::locale::tr("帧缓冲超过 ", "Framebuffer exceeds the "), _mrg_l1 = mirrorage_core::locale::tr(" 字节上限", "-byte limit"))]
    TooLarge {
        /// 字节上限。
        limit: usize,
    },
    /// 输入数据长度与矩形不匹配。
    #[error("{_mrg_l0}{actual}{_mrg_l1}{expected}", _mrg_l0 = mirrorage_core::locale::tr("矩形数据长度 ", "Rectangle data length "), _mrg_l1 = mirrorage_core::locale::tr("，期望 ", ", expected "))]
    DataLength {
        /// 实际长度。
        actual: usize,
        /// 期望长度。
        expected: usize,
    },
}

/// 像素矩形。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    /// 左上角 X。
    pub x: u32,
    /// 左上角 Y。
    pub y: u32,
    /// 宽度。
    pub width: u32,
    /// 高度。
    pub height: u32,
}

impl Rect {
    /// 构造矩形。
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 是否为空。
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// 右边界。
    pub const fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// 下边界。
    pub const fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// 裁剪到给定画布；完全在外时返回 `None`。
    pub fn clipped_to(&self, width: u32, height: u32) -> Option<Self> {
        let left = self.x.min(width);
        let top = self.y.min(height);
        let right = self.right().min(width);
        let bottom = self.bottom().min(height);
        if right <= left || bottom <= top {
            return None;
        }
        Some(Self::new(left, top, right - left, bottom - top))
    }

    /// 合并两个矩形。
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Self::new(left, top, right - left, bottom - top)
    }
}

/// BGRA 帧缓冲。
pub struct Framebuffer {
    width: u32,
    height: u32,
    stride: usize,
    pixels: Vec<u8>,
}

impl Framebuffer {
    /// 创建零初始化帧缓冲。
    pub fn new(width: u32, height: u32) -> Result<Self, FramebufferError> {
        let capacity = Self::capacity(width, height)?;
        Ok(Self {
            width,
            height,
            stride: width as usize * 4,
            pixels: vec![0; capacity],
        })
    }

    /// 宽度。
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// 高度。
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// 行跨度，字节。
    pub const fn stride(&self) -> usize {
        self.stride
    }

    /// 尺寸。
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 只读像素。
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// 可写像素。
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    /// 调整尺寸；尺寸变化时返回 `true`。
    pub fn resize(&mut self, width: u32, height: u32) -> Result<bool, FramebufferError> {
        if width == self.width && height == self.height {
            return Ok(false);
        }
        let capacity = Self::capacity(width, height)?;
        self.width = width;
        self.height = height;
        self.stride = width as usize * 4;
        self.pixels.clear();
        self.pixels.resize(capacity, 0);
        Ok(true)
    }

    /// 用单像素填充矩形。
    pub fn fill(&mut self, rect: Rect, pixel: [u8; 4]) {
        let Some(clipped) = rect.clipped_to(self.width, self.height) else {
            return;
        };
        for row in 0..clipped.height {
            let offset = (clipped.y + row) as usize * self.stride + clipped.x as usize * 4;
            let end = offset + clipped.width as usize * 4;
            for target in self.pixels[offset..end].as_chunks_mut::<4>().0 {
                target.copy_from_slice(&pixel);
            }
        }
    }

    /// 写入行主序 BGRA 数据，自动裁剪并把 alpha 置为不透明。
    pub fn blit_bgra(&mut self, rect: Rect, data: &[u8]) -> Result<(), FramebufferError> {
        let expected = (rect.width as usize)
            .checked_mul(rect.height as usize)
            .and_then(|value| value.checked_mul(4))
            .ok_or(FramebufferError::TooLarge { limit: MAX_BYTES })?;
        if data.len() != expected {
            return Err(FramebufferError::DataLength {
                actual: data.len(),
                expected,
            });
        }
        let Some(clipped) = rect.clipped_to(self.width, self.height) else {
            return Ok(());
        };
        let row_bytes = clipped.width as usize * 4;
        for row in 0..clipped.height {
            let source_offset = ((clipped.y - rect.y + row) as usize * rect.width as usize
                + (clipped.x - rect.x) as usize)
                * 4;
            let target_offset = (clipped.y + row) as usize * self.stride + clipped.x as usize * 4;
            let source = &data[source_offset..source_offset + row_bytes];
            let target = &mut self.pixels[target_offset..target_offset + row_bytes];
            target.copy_from_slice(source);
            for pixel in target.as_chunks_mut::<4>().0 {
                pixel[3] = 0xff;
            }
        }
        Ok(())
    }

    /// 复制源矩形到目标位置，裁剪并处理重叠。
    pub fn copy_rect(
        &mut self,
        dest_x: u32,
        dest_y: u32,
        source_x: u32,
        source_y: u32,
        width: u32,
        height: u32,
    ) {
        let Some(source) =
            Rect::new(source_x, source_y, width, height).clipped_to(self.width, self.height)
        else {
            return;
        };
        let Some(dest) = Rect::new(dest_x, dest_y, source.width, source.height)
            .clipped_to(self.width, self.height)
        else {
            return;
        };

        let row_bytes = dest.width as usize * 4;
        let reverse = dest.y > source.y;
        if reverse {
            for row in (0..dest.height).rev() {
                self.copy_row(source.x, source.y + row, dest.x, dest.y + row, row_bytes);
            }
        } else {
            for row in 0..dest.height {
                self.copy_row(source.x, source.y + row, dest.x, dest.y + row, row_bytes);
            }
        }
    }

    /// 读取单像素，越界返回 `None`。
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = y as usize * self.stride + x as usize * 4;
        let mut pixel = [0_u8; 4];
        pixel.copy_from_slice(&self.pixels[offset..offset + 4]);
        Some(pixel)
    }

    /// 复制一行。
    fn copy_row(
        &mut self,
        source_x: u32,
        source_y: u32,
        dest_x: u32,
        dest_y: u32,
        row_bytes: usize,
    ) {
        let source_start = source_y as usize * self.stride + source_x as usize * 4;
        let dest_start = dest_y as usize * self.stride + dest_x as usize * 4;
        self.pixels
            .copy_within(source_start..source_start + row_bytes, dest_start);
    }

    /// 计算并校验缓冲容量。
    fn capacity(width: u32, height: u32) -> Result<usize, FramebufferError> {
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(FramebufferError::InvalidSize { width, height });
        }
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|value| value.checked_mul(4))
            .ok_or(FramebufferError::TooLarge { limit: MAX_BYTES })?;
        if bytes > MAX_BYTES {
            return Err(FramebufferError::TooLarge { limit: MAX_BYTES });
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::{Framebuffer, FramebufferError, Rect};

    #[test]
    fn raw_blit_sets_alpha_and_clips() {
        let mut framebuffer = Framebuffer::new(4, 4).expect("帧缓冲");
        let rect = Rect::new(3, 3, 2, 2);
        let data = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0];
        framebuffer.blit_bgra(rect, &data).expect("写入");
        assert_eq!(framebuffer.pixel(3, 3), Some([1, 2, 3, 0xff]));
        assert_eq!(framebuffer.pixel(0, 0), Some([0, 0, 0, 0]));
    }

    #[test]
    fn copy_rect_handles_overlap() {
        let mut framebuffer = Framebuffer::new(4, 1).expect("帧缓冲");
        framebuffer.fill(Rect::new(0, 0, 1, 1), [1, 0, 0, 0xff]);
        framebuffer.fill(Rect::new(1, 0, 1, 1), [2, 0, 0, 0xff]);
        framebuffer.fill(Rect::new(2, 0, 1, 1), [3, 0, 0, 0xff]);
        framebuffer.fill(Rect::new(3, 0, 1, 1), [4, 0, 0, 0xff]);

        framebuffer.copy_rect(1, 0, 0, 0, 3, 1);
        assert_eq!(framebuffer.pixel(0, 0), Some([1, 0, 0, 0xff]));
        assert_eq!(framebuffer.pixel(1, 0), Some([1, 0, 0, 0xff]));
        assert_eq!(framebuffer.pixel(2, 0), Some([2, 0, 0, 0xff]));
        assert_eq!(framebuffer.pixel(3, 0), Some([3, 0, 0, 0xff]));
    }

    #[test]
    fn resize_keeps_dimensions_bounded() {
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        assert!(framebuffer.resize(4, 4).expect("调整"));
        assert_eq!(framebuffer.size(), (4, 4));
        assert!(!framebuffer.resize(4, 4).expect("同尺寸"));
        assert!(matches!(
            framebuffer.resize(0, 4),
            Err(FramebufferError::InvalidSize { .. })
        ));
        assert!(matches!(
            framebuffer.resize(16384, 16384),
            Err(FramebufferError::TooLarge { .. })
        ));
    }

    #[test]
    fn blit_rejects_wrong_length() {
        let mut framebuffer = Framebuffer::new(2, 2).expect("帧缓冲");
        let error = framebuffer
            .blit_bgra(Rect::new(0, 0, 2, 2), &[0; 4])
            .expect_err("长度不足");
        assert!(matches!(error, FramebufferError::DataLength { .. }));
    }
}
