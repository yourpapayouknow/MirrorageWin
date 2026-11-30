//! 跨线程窗口消息投递。

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};

/// 鼠标左键按下消息。
pub const WM_LBUTTONDOWN: u32 = 0x0201;

/// 鼠标左键抬起消息。
pub const WM_LBUTTONUP: u32 = 0x0202;

/// 鼠标移动消息。
pub const WM_MOUSEMOVE: u32 = 0x0200;

/// 投递按键消息。
pub fn post_key(handle: usize, virtual_key: u16, down: bool) -> bool {
    let message = if down { WM_KEYDOWN } else { WM_KEYUP };
    post_message(handle, message, WPARAM(virtual_key as usize), LPARAM(0))
}

/// 投递鼠标消息。
pub fn post_mouse(handle: usize, message: u32, buttons: usize, x: i32, y: i32) -> bool {
    let point = LPARAM((y << 16 | (x & 0xffff)) as isize);
    post_message(handle, message, WPARAM(buttons), point)
}

/// 向窗口句柄值投递消息。
fn post_message(handle: usize, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    match u32::try_from(handle) {
        Ok(valid) if valid != 0 => {
            unsafe { PostMessageW(Some(HWND(valid as _)), message, wparam, lparam) }.is_ok()
        }
        _ => false,
    }
}
