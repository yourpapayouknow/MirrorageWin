//! Apple 状态消息编号与名称。

/// 粘贴板内容变更。
pub const PASTEBOARD_CHANGED: u16 = 2;
/// 心跳。
pub const HEARTBEAT: u16 = 4;
/// 恢复控制。
pub const CONTROL_ALLOWED: u16 = 9;
/// 仅观察。
pub const OBSERVE_ONLY: u16 = 10;
/// 远端指针隐藏。
pub const POINTER_HIDDEN: u16 = 11;
/// 远端指针恢复显示。
pub const POINTER_SHOWN: u16 = 12;

/// 状态名称；未知编号返回 `None`。
pub const fn status_name(code: u16) -> Option<&'static str> {
    match code {
        1 => Some("session-ending"),
        PASTEBOARD_CHANGED => Some("pasteboard-changed"),
        3 => Some("pasteboard-needs-data"),
        HEARTBEAT => Some("heartbeat"),
        5 => Some("displays-sleep"),
        6 => Some("displays-wake"),
        7 => Some("connection-paused"),
        8 => Some("connection-resumed"),
        CONTROL_ALLOWED => Some("control-allowed"),
        OBSERVE_ONLY => Some("observe-only"),
        POINTER_HIDDEN => Some("pointer-hidden"),
        POINTER_SHOWN => Some("pointer-shown"),
        13 => Some("busy-cursor-start"),
        14 => Some("busy-cursor-end"),
        17 => Some("user-session-changed"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{CONTROL_ALLOWED, HEARTBEAT, OBSERVE_ONLY, PASTEBOARD_CHANGED, status_name};

    /// 已知状态有名称，未知编号返回空。
    #[test]
    fn names_known_statuses() {
        assert_eq!(status_name(PASTEBOARD_CHANGED), Some("pasteboard-changed"));
        assert_eq!(status_name(HEARTBEAT), Some("heartbeat"));
        assert_eq!(status_name(CONTROL_ALLOWED), Some("control-allowed"));
        assert_eq!(status_name(OBSERVE_ONLY), Some("observe-only"));
        assert_eq!(status_name(17), Some("user-session-changed"));
        assert_eq!(status_name(999), None);
    }
}
