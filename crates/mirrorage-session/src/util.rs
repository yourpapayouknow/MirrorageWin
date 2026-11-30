//! 会话层共享工具。

/// 把坐标裁剪到 `u16`。
pub(crate) fn clamp_u16(value: i32) -> u16 {
    value.clamp(0, i32::from(u16::MAX)) as u16
}
