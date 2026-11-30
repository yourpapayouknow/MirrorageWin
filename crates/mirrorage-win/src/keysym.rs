//! Win32 虚拟键码到 X11 keysym 的映射。

/// Shift 左键。
pub const SHIFT_LEFT: u32 = 0xffe1;
/// Shift 右键。
pub const SHIFT_RIGHT: u32 = 0xffe2;
/// Control 左键。
pub const CONTROL_LEFT: u32 = 0xffe3;
/// Control 右键。
pub const CONTROL_RIGHT: u32 = 0xffe4;
/// Caps Lock。
pub const CAPS_LOCK: u32 = 0xffe5;
/// Meta 左键。
pub const META_LEFT: u32 = 0xffe7;
/// Meta 右键。
pub const META_RIGHT: u32 = 0xffe8;
/// Super/Command 左键。
pub const SUPER_LEFT: u32 = 0xffeb;
/// Super/Command 右键。
pub const SUPER_RIGHT: u32 = 0xffec;

/// Escape。
pub const ESCAPE: u32 = 0xff1b;
/// Tab。
pub const TAB: u32 = 0xff09;
/// Return。
pub const RETURN: u32 = 0xff0d;
/// Backspace。
pub const BACKSPACE: u32 = 0xff08;
/// Delete。
pub const DELETE: u32 = 0xffff;
/// Insert。
pub const INSERT: u32 = 0xff63;
/// Home。
pub const HOME: u32 = 0xff50;
/// End。
pub const END: u32 = 0xff57;
/// Page Up。
pub const PAGE_UP: u32 = 0xff55;
/// Page Down。
pub const PAGE_DOWN: u32 = 0xff56;
/// Left。
pub const LEFT: u32 = 0xff51;
/// Up。
pub const UP: u32 = 0xff52;
/// Right。
pub const RIGHT: u32 = 0xff53;
/// Down。
pub const DOWN: u32 = 0xff54;
/// Menu。
pub const MENU: u32 = 0xff67;

/// F1 的 keysym；F1-F12 连续排列。
const F1: u32 = 0xffbe;

/// 把 Win32 虚拟键码转换为 keysym。
pub fn keysym_for(virtual_key: u32, extended: bool) -> Option<u32> {
    keysym_for_opts(virtual_key, extended, false)
}

/// 把 Win32 虚拟键码转换为 keysym；`swap_win_alt` 为真时交换 Win 与 Alt。
pub fn keysym_for_opts(virtual_key: u32, extended: bool, swap_win_alt: bool) -> Option<u32> {
    keysym_for_key(virtual_key, extended, false, false, swap_win_alt)
}

/// 把 Win32 虚拟键码转换为 keysym，结合 `shifted`、`caps_lock` 与 `swap_win_alt`。
pub fn keysym_for_key(
    virtual_key: u32,
    extended: bool,
    shifted: bool,
    caps_lock: bool,
    swap_win_alt: bool,
) -> Option<u32> {
    match virtual_key {
        0x10 => Some(if extended { SHIFT_RIGHT } else { SHIFT_LEFT }),
        0x11 => Some(if extended {
            CONTROL_RIGHT
        } else {
            CONTROL_LEFT
        }),
        // Apple 把 Option 视作 Meta，Win 视作 Super（Command）；交换模式下互换。
        0x12 => Some(if swap_win_alt {
            if extended { SUPER_RIGHT } else { SUPER_LEFT }
        } else if extended {
            META_RIGHT
        } else {
            META_LEFT
        }),
        0x5b => Some(if swap_win_alt { META_LEFT } else { SUPER_LEFT }),
        0x5c => Some(if swap_win_alt {
            META_RIGHT
        } else {
            SUPER_RIGHT
        }),
        0x14 => Some(CAPS_LOCK),
        0x1b => Some(ESCAPE),
        0x09 => Some(TAB),
        0x0d => Some(RETURN),
        0x08 => Some(BACKSPACE),
        0x2e => Some(DELETE),
        0x2d => Some(INSERT),
        0x24 => Some(HOME),
        0x23 => Some(END),
        0x21 => Some(PAGE_UP),
        0x22 => Some(PAGE_DOWN),
        0x25 => Some(LEFT),
        0x26 => Some(UP),
        0x27 => Some(RIGHT),
        0x28 => Some(DOWN),
        0x5d => Some(MENU),
        0x70..=0x7b => Some(F1 + (virtual_key - 0x70)),
        0x20 => Some(0x20),
        // 字母按 Shift ^ CapsLock 区分大小写。
        0x41..=0x5a => Some(if shifted ^ caps_lock {
            virtual_key
        } else {
            virtual_key + 0x20
        }),
        // 主键盘数字键与 Shift 符号。
        0x30..=0x39 => {
            const SHIFT_NUMS: &[u8; 10] = b")!@#$%^&*(";
            Some(if shifted {
                u32::from(SHIFT_NUMS[(virtual_key - 0x30) as usize])
            } else {
                virtual_key
            })
        }
        // 常用美式键盘 OEM 标点。
        0xba => Some(u32::from(if shifted { b':' } else { b';' })),
        0xbb => Some(u32::from(if shifted { b'+' } else { b'=' })),
        0xbc => Some(u32::from(if shifted { b'<' } else { b',' })),
        0xbd => Some(u32::from(if shifted { b'_' } else { b'-' })),
        0xbe => Some(u32::from(if shifted { b'>' } else { b'.' })),
        0xbf => Some(u32::from(if shifted { b'?' } else { b'/' })),
        0xc0 => Some(u32::from(if shifted { b'~' } else { b'`' })),
        0xdb => Some(u32::from(if shifted { b'{' } else { b'[' })),
        0xdc => Some(u32::from(if shifted { b'|' } else { b'\\' })),
        0xdd => Some(u32::from(if shifted { b'}' } else { b']' })),
        0xde => Some(u32::from(if shifted { b'"' } else { b'\'' })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONTROL_LEFT, CONTROL_RIGHT, F1, LEFT, META_LEFT, META_RIGHT, SHIFT_LEFT, SHIFT_RIGHT,
        SUPER_LEFT, SUPER_RIGHT, keysym_for, keysym_for_key, keysym_for_opts,
    };

    #[test]
    fn maps_modifier_sides() {
        assert_eq!(keysym_for(0x10, false), Some(SHIFT_LEFT));
        assert_eq!(keysym_for(0x10, true), Some(SHIFT_RIGHT));
        assert_eq!(keysym_for(0x11, false), Some(CONTROL_LEFT));
        assert_eq!(keysym_for(0x11, true), Some(CONTROL_RIGHT));
        assert_eq!(keysym_for(0x12, false), Some(META_LEFT));
        assert_eq!(keysym_for(0x5b, true), Some(SUPER_LEFT));
        assert_eq!(keysym_for(0x5c, true), Some(SUPER_RIGHT));
    }

    #[test]
    fn swaps_win_and_alt_when_enabled() {
        assert_eq!(keysym_for_opts(0x12, false, true), Some(SUPER_LEFT));
        assert_eq!(keysym_for_opts(0x12, true, true), Some(SUPER_RIGHT));
        assert_eq!(keysym_for_opts(0x5b, true, true), Some(META_LEFT));
        assert_eq!(keysym_for_opts(0x5c, true, true), Some(META_RIGHT));
    }

    #[test]
    fn maps_function_keys_and_arrows() {
        assert_eq!(keysym_for(0x70, false), Some(F1));
        assert_eq!(keysym_for(0x7b, false), Some(0xffc9));
        assert_eq!(keysym_for(0x25, true), Some(LEFT));
    }

    #[test]
    fn maps_printable_ascii_and_rejects_unknown() {
        assert_eq!(keysym_for(0x41, false), Some(u32::from(b'a')));
        assert_eq!(keysym_for(0x30, false), Some(u32::from(b'0')));
        assert_eq!(keysym_for(0x20, false), Some(u32::from(b' ')));
        assert_eq!(keysym_for(0x01, false), None);
    }

    #[test]
    fn handles_letter_case_and_punctuation() {
        assert_eq!(
            keysym_for_key(0x41, false, false, false, false),
            Some(u32::from(b'a'))
        );
        assert_eq!(
            keysym_for_key(0x41, false, true, false, false),
            Some(u32::from(b'A'))
        );
        assert_eq!(
            keysym_for_key(0x41, false, false, true, false),
            Some(u32::from(b'A'))
        );
        assert_eq!(
            keysym_for_key(0x41, false, true, true, false),
            Some(u32::from(b'a'))
        );
        assert_eq!(
            keysym_for_key(0xbd, false, false, false, false),
            Some(u32::from(b'-'))
        );
        assert_eq!(
            keysym_for_key(0xbd, false, true, false, false),
            Some(u32::from(b'_'))
        );
    }
}
