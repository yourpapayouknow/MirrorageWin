//! RDP 对共用查看器设置的适配。

use crate::options::{CursorStyle, MouseMode, Options};
use crate::standard_cursor::StandardCursor;
use anyhow::{Result, ensure};
use ironrdp::graphics::pointer::DecodedPointer;
use mirrorage_win::{NativeCursor, SystemCursor, Window, WindowEvent};
use std::collections::HashMap;

/// RDP 查看器处理的快捷键。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Fullscreen,
    RemoteDelete,
    Consume,
}

/// 跟踪窗口修饰键并识别 RDP 快捷键。
#[derive(Default)]
pub(crate) struct RdpKeys {
    ctrl: u8,
    alt: u8,
    win: u8,
    full_down: bool,
    end_down: Option<bool>,
}

impl RdpKeys {
    /// 返回快捷键动作或消费对应的重复与释放事件。
    pub(crate) fn handle(&mut self, event: &WindowEvent, swap: bool) -> Option<KeyAction> {
        let WindowEvent::Key {
            virtual_key,
            down,
            extended,
            ..
        } = *event
        else {
            return None;
        };
        let key = match virtual_key {
            0x11 => Some((&mut self.ctrl, u8::from(extended))),
            0xa2 | 0xa3 => Some((&mut self.ctrl, (virtual_key - 0xa2) as u8)),
            0x12 => Some((&mut self.alt, u8::from(extended))),
            0xa4 | 0xa5 => Some((&mut self.alt, (virtual_key - 0xa4) as u8)),
            0x5b | 0x5c => Some((&mut self.win, (virtual_key - 0x5b) as u8)),
            _ => None,
        };
        if let Some((state, bit)) = key {
            *state = (*state & !(1 << bit)) | (u8::from(down) << bit);
        }
        if matches!(virtual_key, 0x03 | 0x13) {
            if down {
                if self.full_down {
                    return Some(KeyAction::Consume);
                }
                self.full_down = self.ctrl != 0 && self.alt != 0;
                return self.full_down.then_some(KeyAction::Fullscreen);
            }
            return std::mem::take(&mut self.full_down).then_some(KeyAction::Consume);
        }
        if virtual_key == 0x23 && extended {
            if !down {
                return (self.end_down.take() == Some(true)).then_some(KeyAction::Consume);
            }
            if let Some(mapped) = self.end_down {
                return mapped.then_some(KeyAction::Consume);
            }
            let remote_alt = if swap { self.win } else { self.alt };
            let chord = self.ctrl != 0 && remote_alt != 0;
            self.end_down = Some(chord);
            return chord.then_some(KeyAction::RemoteDelete);
        }
        None
    }
}

/// 将共用的逻辑尺寸与密度换算成 RDP 桌面像素和缩放百分比。
pub(crate) fn desk_size(
    options: &Options,
    width: u32,
    height: u32,
    dpi: u32,
    initial: bool,
) -> Result<(u32, u32, u32)> {
    let display = match (
        options.display.as_ref().filter(|_| initial),
        options.encode_scale,
    ) {
        (Some(value), _) => Some(crate::live::parse_virtual_display(
            value,
            options.display_density.unwrap_or(1),
        )?),
        (None, Some(scale)) => Some(crate::live::scale_virtual_display(scale, width, height)?),
        (None, None) => None,
    };
    let scale = options.display_density.map_or(dpi, |density| density * 100);
    let (width, height) = display.map_or((width, height), |display| {
        (
            display.width.saturating_mul(display.density),
            display.height.saturating_mul(display.density),
        )
    });
    mirrorage_core::loc!(
        ensure,
        (200..=8192).contains(&width) && (200..=8192).contains(&height),
        "RDP 桌面宽高应在 200 到 8192 像素之间",
        "RDP desktop dimensions must be 200–8192 pixels"
    );
    Ok((width & !1, height, scale))
}

pub(crate) struct Pointer {
    local: bool,
    style: CursorStyle,
    custom: bool,
    theme: HashMap<String, SystemCursor>,
    current: Option<SystemCursor>,
}

impl Pointer {
    /// 加载共用的系统、默认或用户主题光标设置。
    pub(crate) fn new(options: &Options, window: &mut Window) -> Result<Self> {
        let local = options.mouse_mode == MouseMode::Local || options.cursor_theme.is_some();
        let style = if options.cursor_theme.is_some() {
            CursorStyle::Default
        } else {
            options.cursor_style
        };
        let theme = if let Some(path) = &options.cursor_theme {
            crate::cursor_theme::load_theme_cursors(path, f64::from(window.dpi_scale()))?
                .into_iter()
                .filter_map(|(role, bitmap)| {
                    SystemCursor::new(bitmap.width, bitmap.height, bitmap.hotspot, &bitmap.bgra)
                        .ok()
                        .map(|cursor| (role, cursor))
                })
                .collect()
        } else if local && style == CursorStyle::Default {
            crate::default_cursors::build_default_cursors(window.dpi_scale())
        } else {
            HashMap::new()
        };
        let mut pointer = Self {
            local,
            style,
            custom: options.cursor_theme.is_some(),
            theme,
            current: None,
        };
        pointer.reset(window);
        Ok(pointer)
    }

    pub(crate) fn reset(&mut self, window: &mut Window) {
        if let Some(cursor) = self.theme.get("default") {
            window.set_cursor(Some(cursor.handle()));
        } else {
            window.set_default_cursor();
        }
        self.current = None;
    }

    pub(crate) fn hide(&mut self, window: &mut Window) {
        window.set_cursor(None);
        self.current = None;
    }

    /// 将 RDP 的 RGBA 指针转成 Win32 BGRA 并按选定样式呈现。
    pub(crate) fn shape(&mut self, window: &mut Window, pointer: &DecodedPointer) {
        let width = u32::from(pointer.width);
        let height = u32::from(pointer.height);
        let hotspot = (u32::from(pointer.hotspot_x), u32::from(pointer.hotspot_y));
        let mut bgra = pointer.bitmap_data.clone();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let role = if self.local && self.style != CursorStyle::None {
            StandardCursor::fingerprint(width, height, pointer.hotspot_x, pointer.hotspot_y, &bgra)
                .and_then(StandardCursor::from_fingerprint)
        } else {
            None
        };
        let theme_role = if self.custom {
            role.map_or("default", StandardCursor::role_name)
        } else {
            crate::default_cursors::default_role_for(role)
        };
        if self.local && self.style == CursorStyle::Native {
            window.set_native_cursor(role.map_or(NativeCursor::Arrow, StandardCursor::to_native));
            self.current = None;
        } else if let Some(cursor) = self
            .theme
            .get(theme_role)
            .or_else(|| self.theme.get("default"))
        {
            window.set_cursor(Some(cursor.handle()));
            self.current = None;
        } else {
            let scale = if self.local { window.dpi_scale() } else { 1 };
            if let Ok(cursor) = SystemCursor::new_scaled(width, height, hotspot, &bgra, scale) {
                window.set_cursor(Some(cursor.handle()));
                self.current = Some(cursor);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证快捷键只触发一次，并保持修饰键交换与扩展键语义。
    #[test]
    fn rdp_keys() {
        let key = |virtual_key, down, extended| WindowEvent::Key {
            virtual_key,
            down,
            extended,
            scan_code: 0,
        };
        for (swap, remote_alt) in [(false, 0x12), (true, 0x5b)] {
            let mut keys = RdpKeys::default();
            let end = key(0x23, true, true);
            assert_eq!(keys.handle(&end, swap), None);
            keys.handle(&key(0x11, true, false), swap);
            keys.handle(&key(remote_alt, true, true), swap);
            assert_eq!(keys.handle(&end, swap), None);
            assert_eq!(keys.handle(&key(0x23, false, true), swap), None);
            assert_eq!(keys.handle(&key(0x23, true, false), swap), None);
            assert_eq!(keys.handle(&end, swap), Some(KeyAction::RemoteDelete));
            keys.handle(&key(remote_alt, false, true), swap);
            assert_eq!(keys.handle(&end, swap), Some(KeyAction::Consume));
            assert_eq!(
                keys.handle(&key(0x23, false, true), swap),
                Some(KeyAction::Consume)
            );

            keys.handle(&key(0x12, true, false), swap);
            let pause = key(0x13, true, false);
            assert_eq!(keys.handle(&pause, swap), Some(KeyAction::Fullscreen));
            assert_eq!(keys.handle(&pause, swap), Some(KeyAction::Consume));
            assert_eq!(
                keys.handle(&key(0x13, false, false), swap),
                Some(KeyAction::Consume)
            );
        }
    }
}
