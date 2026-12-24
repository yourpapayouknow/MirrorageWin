//! GDI 帧缓冲呈现：BGRA 位图按脏区拉伸到窗口客户区。

use std::mem::size_of;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, COLORONCOLOR, DIB_RGB_COLORS, FillRect,
    GetDC, GetStockObject, HBRUSH, ReleaseDC, SRCCOPY, SetStretchBltMode, StretchDIBits,
};

use crate::error::{Result, WinError};

/// 帧缓冲呈现器。
pub struct FramePresenter {
    width: u32,
    height: u32,
    last_client: (u32, u32),
}

/// 计算保持帧宽高比的客户区视口 `(x, y, width, height)`。
pub fn viewport(frame: (u32, u32), client: (u32, u32)) -> (i32, i32, u32, u32) {
    if frame.0 == 0 || frame.1 == 0 || client.0 == 0 || client.1 == 0 {
        return (0, 0, client.0, client.1);
    }
    let frame_ratio = f64::from(frame.0) / f64::from(frame.1);
    let client_ratio = f64::from(client.0) / f64::from(client.1);
    if client_ratio > frame_ratio {
        let width = ((f64::from(client.1) * frame_ratio).round() as u32).clamp(1, client.0);
        (((client.0 - width) / 2) as i32, 0, width, client.1)
    } else {
        let height = ((f64::from(client.0) / frame_ratio).round() as u32).clamp(1, client.1);
        (0, ((client.1 - height) / 2) as i32, client.0, height)
    }
}

impl FramePresenter {
    /// 用黑色填满客户区（幕帘）。
    pub fn clear(&self, hwnd: HWND, client: (u32, u32)) -> Result<()> {
        if client.0 == 0 || client.1 == 0 {
            return Ok(());
        }
        let hdc = unsafe { GetDC(Some(hwnd)) };
        if hdc.0.is_null() {
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("GetDC 失败", "GetDC failed").into(),
            ));
        }
        let background = RECT {
            left: 0,
            top: 0,
            right: client.0 as i32,
            bottom: client.1 as i32,
        };
        unsafe { FillRect(hdc, &background, HBRUSH(GetStockObject(BLACK_BRUSH).0)) };
        unsafe { ReleaseDC(Some(hwnd), hdc) };
        Ok(())
    }

    /// 创建指定帧尺寸的呈现器。
    pub const fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            last_client: (0, 0),
        }
    }

    /// 更新帧尺寸。
    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
    }

    /// 把 BGRA 脏区拉伸绘制到窗口客户区。
    ///
    /// `rect` 为 `(x, y, width, height)`，`pixels` 为紧凑的 BGRA 行。
    pub fn present(
        &mut self,
        hwnd: HWND,
        rect: (u32, u32, u32, u32),
        pixels: &[u8],
        client: (u32, u32),
    ) -> Result<()> {
        let (x, y, width, height) = rect;
        if width == 0 || height == 0 || self.width == 0 || self.height == 0 {
            return Ok(());
        }
        if client.0 == 0 || client.1 == 0 {
            return Ok(());
        }
        if pixels.len() < width as usize * height as usize * 4 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "帧缓冲像素不足",
                "Insufficient framebuffer pixels",
            )));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [Default::default()],
        };
        let (view_x, view_y, view_width, view_height) = viewport((self.width, self.height), client);
        let frame_width = i64::from(self.width);
        let frame_height = i64::from(self.height);
        let left = i64::from(view_x) + i64::from(x) * i64::from(view_width) / frame_width;
        let top = i64::from(view_y) + i64::from(y) * i64::from(view_height) / frame_height;
        let right = i64::from(view_x) + i64::from(x + width) * i64::from(view_width) / frame_width;
        let bottom =
            i64::from(view_y) + i64::from(y + height) * i64::from(view_height) / frame_height;
        let destination = (
            left as i32,
            top as i32,
            (right - left).max(1) as i32,
            (bottom - top).max(1) as i32,
        );
        let hdc = unsafe { GetDC(Some(hwnd)) };
        if hdc.0.is_null() {
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("GetDC 失败", "GetDC failed").into(),
            ));
        }
        unsafe { SetStretchBltMode(hdc, COLORONCOLOR) };
        if self.last_client != client {
            self.last_client = client;
            let background = RECT {
                left: 0,
                top: 0,
                right: client.0 as i32,
                bottom: client.1 as i32,
            };
            unsafe { FillRect(hdc, &background, HBRUSH(GetStockObject(BLACK_BRUSH).0)) };
        }
        let drawn = unsafe {
            StretchDIBits(
                hdc,
                destination.0,
                destination.1,
                destination.2,
                destination.3,
                0,
                0,
                width as i32,
                height as i32,
                Some(pixels.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        unsafe { ReleaseDC(Some(hwnd), hdc) };
        if drawn == 0 {
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("StretchDIBits 失败", "StretchDIBits failed").into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::viewport;

    /// 宽屏客户区显示 4:3 帧时左右留黑边并居中。
    #[test]
    fn centers_wide_client() {
        assert_eq!(viewport((4, 3), (16, 9)), (2, 0, 12, 9));
    }

    /// 4:3 客户区显示 16:9 帧时上下留黑边。
    #[test]
    fn centers_tall_client() {
        assert_eq!(viewport((16, 9), (4, 3)), (0, 0, 4, 2));
    }

    /// 空尺寸回退到客户区。
    #[test]
    fn falls_back_on_empty_frame() {
        assert_eq!(viewport((0, 0), (10, 10)), (0, 0, 10, 10));
    }
}
