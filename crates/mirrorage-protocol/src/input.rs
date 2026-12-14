//! Apple 扩展输入消息。

use crate::auth::{AuthError, aes_ecb_encrypt};

pub const INPUT_EVENT: u8 = 0x17;
pub const ENCRYPTED_POINTER: u8 = 0x10;

/// 编码加密指针事件。
pub fn enc_ptr(
    key: &[u8; 16],
    buttons: u8,
    point: (i32, i32),
    clicks: u8,
) -> Result<[u8; 18], AuthError> {
    let mut wire = [0; 18];
    wire[0] = ENCRYPTED_POINTER;
    if clicks != 0 {
        wire[1] = 1 | (clicks.min(7) << 1);
    }
    wire[12] = 0xff;
    wire[13] = buttons;
    wire[14..16].copy_from_slice(&wr_coord(point.0).to_be_bytes());
    wire[16..18].copy_from_slice(&wr_coord(point.1).to_be_bytes());
    aes_ecb_encrypt(key, &mut wire[2..])?;
    Ok(wire)
}

/// 编码 Apple 加密键盘事件，通知远端优先使用 Mac ANSI 键位。
pub fn enckey(key: &[u8; 16], code: u16, keysym: u32, down: bool) -> Result<[u8; 18], AuthError> {
    const KEYCODE_VALID: u8 = 1;
    const PREFER_KEYCODE: u8 = 2;
    const ANSI_KEYBOARD: u16 = 40;
    let mut wire = [0; 18];
    wire[0] = ENCRYPTED_POINTER;
    wire[1] = KEYCODE_VALID | PREFER_KEYCODE;
    wire[2] = 0xff;
    wire[3] = u8::from(down);
    wire[4..8].copy_from_slice(&keysym.to_be_bytes());
    wire[14..16].copy_from_slice(&ANSI_KEYBOARD.to_be_bytes());
    wire[16..18].copy_from_slice(&code.to_be_bytes());
    aes_ecb_encrypt(key, &mut wire[2..])?;
    Ok(wire)
}

/// Apple 手势阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GesturePhase {
    Began = 1,
    Changed = 2,
    Ended = 4,
    Cancelled = 8,
}

/// Apple 手势类型。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    Magnify(f64),
    Rotate(f64),
    Pan(f64, f64),
}

/// 手势序列状态。
#[derive(Default)]
pub struct GestureState {
    active: u8,
    remainder: (f64, f64),
}

impl GestureState {
    /// 编码连续手势。
    pub fn gst_msg(&mut self, point: (i32, i32), gesture: Gesture, phase: GesturePhase) -> Vec<u8> {
        let (kind, subtype, amount, mask) = match gesture {
            Gesture::Magnify(amount) => (1, 3, amount, 4_u64),
            Gesture::Rotate(amount) => (2, 5, amount, 0),
            Gesture::Pan(dx, dy) => return self.pan_msg(point, (dx, dy), phase),
        };
        let mut wire = Vec::with_capacity(52);
        if phase == GesturePhase::Began {
            if self.active == 0 {
                gst_bound(&mut wire, 1, point);
            }
            self.active |= kind;
        }
        evt_hdr(&mut wire, 2, subtype, 28);
        wire.extend_from_slice(&amount.to_be_bytes());
        pos_b(&mut wire, point);
        wire.extend_from_slice(&(phase as u64).to_be_bytes());
        wire.extend_from_slice(&mask.to_be_bytes());
        if matches!(phase, GesturePhase::Ended | GesturePhase::Cancelled) && self.active & kind != 0
        {
            self.active &= !kind;
            if self.active == 0 {
                gst_bound(&mut wire, 2, point);
            }
        }
        wire
    }

    /// 编码连续滚动。
    fn pan_msg(&mut self, point: (i32, i32), delta: (f64, f64), phase: GesturePhase) -> Vec<u8> {
        if phase == GesturePhase::Began {
            self.remainder = (0.0, 0.0);
        }
        let rounded = (
            (delta.0 + self.remainder.0).round(),
            (delta.1 + self.remainder.1).round(),
        );
        self.remainder.0 += delta.0 - rounded.0;
        self.remainder.1 += delta.1 - rounded.1;
        let mut wire = Vec::with_capacity(94);
        whl_msg(&mut wire, point, rounded, Some(phase));
        evt_hdr(&mut wire, 1, 8, 28);
        wire.extend_from_slice(&(delta.0 as f32).to_be_bytes());
        wire.extend_from_slice(&(delta.1 as f32).to_be_bytes());
        wire.extend_from_slice(&[0; 8]);
        wire.extend_from_slice(&(phase as u32).to_be_bytes());
        wire.extend_from_slice(&[0; 4]);
        pos_b(&mut wire, point);
        wire
    }
}

/// 编码 Apple 双轴滚轮事件。
pub fn scrl_whl(point: (i32, i32), delta: (f64, f64)) -> Vec<u8> {
    let mut wire = Vec::with_capacity(58);
    whl_msg(&mut wire, point, delta, None);
    wire
}

/// 追加 Apple 滚轮报文。
fn whl_msg(wire: &mut Vec<u8>, point: (i32, i32), delta: (f64, f64), phase: Option<GesturePhase>) {
    const POINTS_PER_LINE: f64 = 10.0;
    evt_hdr(wire, 1, 11, 50);
    let points = [delta.0, delta.1, 0.0];
    for value in points {
        let mut whole = (value / POINTS_PER_LINE).round() as i16;
        if whole == 0 && value != 0.0 && phase.is_none() {
            whole = if value.is_sign_positive() { 1 } else { -1 };
        }
        wire.extend_from_slice(&whole.to_be_bytes());
    }
    for value in points {
        wire.extend_from_slice(&((value / POINTS_PER_LINE * 65_536.0) as i32).to_be_bytes());
    }
    for value in points {
        wire.extend_from_slice(&(value.round() as i32).to_be_bytes());
    }
    for word in match phase {
        Some(phase) => [phase as u32, 0, 0, 2],
        None => [0_u32, 0, 1, 0],
    } {
        wire.extend_from_slice(&word.to_be_bytes());
    }
    pos_b(wire, point);
}

/// 追加输入事件头。
fn evt_hdr(wire: &mut Vec<u8>, version: u16, subtype: u16, size: u16) {
    wire.extend_from_slice(&[INPUT_EVENT, 0]);
    wire.extend_from_slice(&(4 + size).to_be_bytes());
    wire.extend_from_slice(&version.to_be_bytes());
    wire.extend_from_slice(&subtype.to_be_bytes());
}

/// 追加手势序列边界。
fn gst_bound(wire: &mut Vec<u8>, subtype: u16, point: (i32, i32)) {
    evt_hdr(wire, 1, subtype, 8);
    wire.extend_from_slice(&[0; 4]);
    pos_b(wire, point);
}

/// 追加输入坐标。
fn pos_b(wire: &mut Vec<u8>, point: (i32, i32)) {
    for coordinate in [point.0, point.1] {
        wire.extend_from_slice(&wr_coord(coordinate).to_be_bytes());
    }
}

/// 裁剪 Apple 坐标。
fn wr_coord(coordinate: i32) -> u16 {
    coordinate.clamp(0, i32::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests {
    use aes::Aes128;
    use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};

    use super::{Gesture, GesturePhase, GestureState, enc_ptr, scrl_whl};

    /// 验证加密指针块。
    #[test]
    fn enc_ptr_wire() {
        let key = [17; 16];
        let mut message = enc_ptr(&key, 1, (0x1234, 0x5678), 1).expect("加密指针");
        assert_eq!(&message[..2], &[0x10, 3]);
        Aes128::new_from_slice(&key)
            .expect("AES-128")
            .decrypt_block(GenericArray::from_mut_slice(&mut message[2..]));
        assert_eq!(&message[2..12], &[0; 10]);
        assert_eq!(&message[12..], &[0xff, 1, 0x12, 0x34, 0x56, 0x78]);
    }

    /// 验证双轴滚轮报文。
    #[test]
    fn two_axis() {
        let bytes = scrl_whl((200, 129), (-30.0, 2.5));
        assert_eq!(bytes.len(), 58);
        assert_eq!(&bytes[..8], &[0x17, 0, 0, 54, 0, 1, 0, 11]);
        assert_eq!(&bytes[8..14], &[0xff, 0xfd, 0, 1, 0, 0]);
        assert_eq!(&bytes[14..22], &[0xff, 0xfd, 0, 0, 0, 0, 0x40, 0]);
        assert_eq!(&bytes[26..34], &[0xff, 0xff, 0xff, 0xe2, 0, 0, 0, 3]);
        assert_eq!(&bytes[46..58], &[0, 0, 0, 1, 0, 0, 0, 0, 0, 200, 0, 129]);
    }

    /// 验证重叠手势和连续滚动。
    #[test]
    fn gst_series() {
        let mut state = GestureState::default();
        let send = |state: &mut GestureState, g, phase| state.gst_msg((200, 129), g, phase);
        let began = send(&mut state, Gesture::Magnify(0.0), GesturePhase::Began);
        assert_eq!(&began[..8], &[0x17, 0, 0, 12, 0, 1, 0, 1]);
        assert_eq!(&began[16..24], &[0x17, 0, 0, 32, 0, 2, 0, 3]);
        assert_eq!(began[51], 4);
        assert_eq!(
            send(&mut state, Gesture::Rotate(0.0), GesturePhase::Began).len(),
            36
        );
        assert_eq!(
            send(&mut state, Gesture::Magnify(0.0), GesturePhase::Ended).len(),
            36
        );
        let end = send(&mut state, Gesture::Rotate(0.0), GesturePhase::Cancelled);
        assert_eq!(&end[36..44], &[0x17, 0, 0, 12, 0, 1, 0, 2]);
        let pan = send(&mut state, Gesture::Pan(0.6, 0.0), GesturePhase::Began);
        assert_eq!(&pan[8..10], &[0, 0]);
        assert_eq!(&pan[38..42], &[0, 0, 0, 1]);
        assert_eq!(&pan[58..66], &[0x17, 0, 0, 32, 0, 1, 0, 8]);
        assert_eq!(&pan[66..70], &0.6_f32.to_be_bytes());
    }
}
