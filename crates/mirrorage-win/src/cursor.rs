//! 系统光标：由 BGRA 图像创建 HCURSOR。

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

use crate::error::{Result, WinError};

/// 系统光标；析构时销毁图标。
pub struct SystemCursor {
    handle: HICON,
}

impl SystemCursor {
    /// 由 BGRA 像素（第 4 字节为 alpha）创建光标。
    pub fn new(width: u32, height: u32, hotspot: (u32, u32), pixels: &[u8]) -> Result<Self> {
        Self::new_scaled(width, height, hotspot, pixels, 1)
    }

    /// 由 BGRA 像素按整数倍率放大后创建光标。
    pub fn new_scaled(
        width: u32,
        height: u32,
        hotspot: (u32, u32),
        pixels: &[u8],
        scale: u32,
    ) -> Result<Self> {
        if width == 0 || height == 0 || width > 256 || height > 256 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "光标尺寸非法",
                "Invalid cursor dimensions",
            )));
        }
        if hotspot.0 >= width || hotspot.1 >= height {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "光标热点越界",
                "Cursor hotspot out of bounds",
            )));
        }
        let expected = width as usize * height as usize * 4;
        if pixels.len() < expected {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "光标像素不足",
                "Insufficient cursor pixels",
            )));
        }
        let scale = scale.max(1);
        let scaled_pixels;
        let (out_w, out_h, out_hotspot, out_pixels): (u32, u32, (u32, u32), &[u8]) =
            if scale > 1 && width * scale <= 256 && height * scale <= 256 {
                let sw = width * scale;
                let sh = height * scale;
                let mut buf = vec![0_u8; sw as usize * sh as usize * 4];
                for y in 0..sh {
                    let sy = y / scale;
                    for x in 0..sw {
                        let sx = x / scale;
                        let src = (sy as usize * width as usize + sx as usize) * 4;
                        let dst = (y as usize * sw as usize + x as usize) * 4;
                        buf[dst..dst + 4].copy_from_slice(&pixels[src..src + 4]);
                    }
                }
                scaled_pixels = buf;
                (
                    sw,
                    sh,
                    (hotspot.0 * scale, hotspot.1 * scale),
                    &scaled_pixels,
                )
            } else {
                (width, height, hotspot, &pixels[..expected])
            };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: out_w as i32,
                biHeight: -(out_h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [Default::default()],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)? };
        if bits.is_null() {
            let _ = unsafe { DeleteObject(HGDIOBJ(color.0)) };
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("光标位图创建失败", "Failed to create cursor bitmap")
                    .into(),
            ));
        }
        unsafe {
            std::ptr::copy_nonoverlapping(out_pixels.as_ptr(), bits.cast::<u8>(), out_pixels.len());
        }
        let mask = unsafe { CreateBitmap(out_w as i32, out_h as i32, 1, 1, None) };
        let icon = ICONINFO {
            fIcon: false.into(),
            xHotspot: out_hotspot.0,
            yHotspot: out_hotspot.1,
            hbmMask: mask,
            hbmColor: color,
        };
        let handle = unsafe { CreateIconIndirect(&icon) };
        unsafe {
            let _ = DeleteObject(HGDIOBJ(mask.0));
            let _ = DeleteObject(HGDIOBJ(color.0));
        }
        Ok(Self { handle: handle? })
    }

    /// 原生图标句柄。
    pub const fn handle(&self) -> HICON {
        self.handle
    }
}

impl Drop for SystemCursor {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.handle) };
    }
}
