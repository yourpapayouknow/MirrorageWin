//! 标准光标识别：基于 FNV-1a 64 位指纹匹配远端 0x450 光标角色。

use mirrorage_win::NativeCursor;

/// 标准光标语义角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandardCursor {
    Arrow,
    ContextualMenu,
    PointingHand,
    OpenHand,
    ClosedHand,
    DragLink,
    DragCopy,
    OperationNotAllowed,
    IBeam,
    VerticalIBeam,
    Crosshair,
    ZoomIn,
    ZoomOut,
    ResizeLeft,
    ResizeRight,
    ResizeLeftRight,
    ResizeUp,
    ResizeDown,
    ResizeUpDown,
    ResizeUpLeftDownRight,
    ResizeUpRightDownLeft,
    ResizeAll,
}

impl StandardCursor {
    /// 计算远端 BGRA 光标图像的 64 位 FNV-1a 指纹。
    pub fn fingerprint(
        width: u32,
        height: u32,
        hotspot_x: u16,
        hotspot_y: u16,
        pixels: &[u8],
    ) -> Option<u64> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if pixels.len() < len {
            return None;
        }
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, byte: u8| {
            *h ^= u64::from(byte);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        };
        for val in [width, height, u32::from(hotspot_x), u32::from(hotspot_y)] {
            mix(&mut hash, val as u8);
            mix(&mut hash, (val >> 8) as u8);
        }
        for bgra in pixels[..len].as_chunks::<4>().0 {
            let alpha = bgra[3];
            mix(&mut hash, alpha);
            if alpha == 255 {
                let lum = i32::from(bgra[0]) + 2 * i32::from(bgra[1]) + i32::from(bgra[2]);
                mix(&mut hash, u8::from(lum >= 512));
            }
        }
        Some(hash)
    }

    /// 根据指纹查表识别标准光标角色。
    pub fn from_fingerprint(fp: u64) -> Option<Self> {
        match fp {
            // macOS AppKit 光标（macOS 27.0.1）
            0x550c_f3e1_2f82_e290 => Some(Self::Arrow),
            0xa1d0_4e5d_7b36_38c1 => Some(Self::ContextualMenu),
            0x794a_89c5_f925_811d => Some(Self::PointingHand),
            0x5064_4df7_03aa_9698 => Some(Self::OpenHand),
            0xbee3_f9de_b429_0ac6 => Some(Self::ClosedHand),
            0xc45e_03a9_8e56_c597 => Some(Self::DragLink),
            0x404d_0f11_c243_6172 => Some(Self::DragCopy),
            0x95ad_88c4_cc9e_3d42 => Some(Self::OperationNotAllowed),
            0x892a_7ece_621a_c8c5 => Some(Self::IBeam),
            0x9ae3_c16e_5e50_bde8 => Some(Self::VerticalIBeam),
            0xbb6e_1a08_616b_a322 => Some(Self::Crosshair),
            0x099f_7efb_ca83_ccba => Some(Self::ZoomIn),
            0x1343_3771_90e9_03aa => Some(Self::ZoomOut),
            0xd39b_94f8_38be_4e58 | 0x96f9_141f_df6a_48f0 => Some(Self::ResizeLeft),
            0x42d8_bbc7_a95a_09ca | 0x248f_9773_6835_ac0d => Some(Self::ResizeRight),
            0x95e8_7116_9704_c06d | 0xbf87_b07e_efdd_81bf => Some(Self::ResizeLeftRight),
            0xc462_9ef7_e72b_4692 | 0x8d1c_c66a_b524_f521 => Some(Self::ResizeUp),
            0xddef_b65d_0e8d_7aa3 | 0x2168_3648_e46f_acfc => Some(Self::ResizeDown),
            0x99fa_f011_b1d1_672a | 0xc272_dbe8_fb06_c3b0 => Some(Self::ResizeUpDown),
            0x36a3_3a21_5de7_2d90
            | 0xe533_934d_212c_e831
            | 0x1427_a75f_c243_7d9a
            | 0x355b_7cb0_1599_7adc
            | 0x6f4f_0072_c53c_6f0a => Some(Self::ResizeUpLeftDownRight),
            0x8c24_bd91_dffa_9649
            | 0x5764_40b0_b8e8_5e5b
            | 0x1653_1b30_a60c_ab6b
            | 0xd739_435c_b04b_b4c2
            | 0x7659_61df_f520_bfd4 => Some(Self::ResizeUpRightDownLeft),
            // Windows 11 200% DPI 标准光标指纹
            0xb2f7_1b96_3f1e_d1e4 => Some(Self::Arrow),
            0x067a_adb2_834f_6e3b => Some(Self::IBeam),
            0xc5c5_8c55_5943_12a3 => Some(Self::Crosshair),
            0x0813_db11_b868_f101 => Some(Self::PointingHand),
            0xa196_06bd_3c41_0ec1 => Some(Self::OperationNotAllowed),
            0x8898_abd5_9d4e_c795 => Some(Self::ResizeUpLeftDownRight),
            0x0155_8509_6f91_42dd => Some(Self::ResizeUpRightDownLeft),
            0xca86_7364_a1e8_0c4c => Some(Self::ResizeLeftRight),
            0x42df_45dc_09d5_4621 => Some(Self::ResizeUpDown),
            0x5047_ed4a_7be5_e306 => Some(Self::ResizeAll),
            _ => None,
        }
    }

    /// 映射为 Windows 本机标准系统光标类型。
    pub const fn to_native(self) -> NativeCursor {
        match self {
            Self::Arrow | Self::ContextualMenu => NativeCursor::Arrow,
            Self::PointingHand
            | Self::OpenHand
            | Self::ClosedHand
            | Self::DragLink
            | Self::DragCopy => NativeCursor::Hand,
            Self::OperationNotAllowed => NativeCursor::NotAllowed,
            Self::IBeam | Self::VerticalIBeam => NativeCursor::IBeam,
            Self::Crosshair | Self::ZoomIn | Self::ZoomOut => NativeCursor::Cross,
            Self::ResizeLeft | Self::ResizeRight | Self::ResizeLeftRight => NativeCursor::SizeWe,
            Self::ResizeUp | Self::ResizeDown | Self::ResizeUpDown => NativeCursor::SizeNs,
            Self::ResizeUpLeftDownRight => NativeCursor::SizeNwse,
            Self::ResizeUpRightDownLeft => NativeCursor::SizeNesw,
            Self::ResizeAll => NativeCursor::SizeAll,
        }
    }

    /// 映射为 `theme.json` 中的光标角色键名。
    pub const fn role_name(self) -> &'static str {
        match self {
            Self::Arrow => "default",
            Self::ContextualMenu => "context-menu",
            Self::PointingHand => "pointer",
            Self::OpenHand => "grab",
            Self::ClosedHand => "grabbing",
            Self::DragLink => "alias",
            Self::DragCopy => "copy",
            Self::OperationNotAllowed => "not-allowed",
            Self::IBeam => "text",
            Self::VerticalIBeam => "vertical-text",
            Self::Crosshair => "crosshair",
            Self::ZoomIn => "zoom-in",
            Self::ZoomOut => "zoom-out",
            Self::ResizeLeft => "w-resize",
            Self::ResizeRight => "e-resize",
            Self::ResizeLeftRight => "ew-resize",
            Self::ResizeUp => "n-resize",
            Self::ResizeDown => "s-resize",
            Self::ResizeUpDown => "ns-resize",
            Self::ResizeUpLeftDownRight => "nwse-resize",
            Self::ResizeUpRightDownLeft => "nesw-resize",
            Self::ResizeAll => "move",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StandardCursor;
    use mirrorage_win::NativeCursor;

    #[test]
    fn recognizes_known_fingerprints_and_maps_roles() {
        assert_eq!(
            StandardCursor::from_fingerprint(0x550c_f3e1_2f82_e290),
            Some(StandardCursor::Arrow)
        );
        assert_eq!(
            StandardCursor::from_fingerprint(0x892a_7ece_621a_c8c5).map(StandardCursor::to_native),
            Some(NativeCursor::IBeam)
        );
        assert_eq!(
            StandardCursor::from_fingerprint(0x794a_89c5_f925_811d).map(StandardCursor::role_name),
            Some("pointer")
        );
    }

    #[test]
    fn computes_deterministic_fnv1a_fingerprint() {
        let px = [255, 255, 255, 255, 0, 0, 0, 0];
        let a = StandardCursor::fingerprint(2, 1, 0, 0, &px);
        let b = StandardCursor::fingerprint(2, 1, 0, 0, &px);
        assert!(a.is_some());
        assert_eq!(a, b);
    }
}
