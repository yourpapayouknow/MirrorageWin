//! 高性能会话占用协商。

use std::time::Duration;

use mirrorage_protocol::{Accessibility, ClientMessage, decode_dict, encode_dict};

use crate::error::{Result, SessionError};

/// 协商命名空间。
const NAMESPACE: &str = "io.nekohasekai.screensharing";
/// 协商消息编号。
const PEER_MESSAGE: u32 = 0x4f53_534d;
/// 查询等待时长。
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(1);
/// 接管等待时长。
pub const TAKEOVER_TIMEOUT: Duration = Duration::from_secs(3);

/// 协商动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerAction {
    /// 查询。
    Query,
    /// 占用。
    Occupied,
    /// 接管。
    TakeOver,
    /// 释放。
    Released,
}

impl PeerAction {
    /// 线上名称。
    const fn name(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Occupied => "occupied",
            Self::TakeOver => "takeOver",
            Self::Released => "released",
        }
    }

    /// 名称解析。
    fn parse(name: &str) -> Option<Self> {
        match name {
            "query" => Some(Self::Query),
            "occupied" => Some(Self::Occupied),
            "takeOver" => Some(Self::TakeOver),
            "released" => Some(Self::Released),
            _ => None,
        }
    }
}

/// 协商消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerMessage {
    /// 动作。
    pub action: PeerAction,
    /// 目标编号。
    pub target: u32,
}

/// 构建 0x25 协商消息。
pub fn encode_message(kind: PeerAction, id: u32, target: u32) -> Result<Vec<u8>> {
    let target_text = target.to_string();
    let fields = [
        ("action", kind.name()),
        ("namespace", NAMESPACE),
        ("to", target_text.as_str()),
    ];
    let fields = if matches!(kind, PeerAction::Occupied | PeerAction::Released) {
        &fields[..]
    } else {
        &fields[..2]
    };
    let data = encode_dict(fields).map_err(|error| SessionError::Unsupported(error.to_string()))?;
    ClientMessage::Accessibility {
        feature: 0,
        message: PEER_MESSAGE,
        reply_to: id,
        data: &data,
    }
    .to_bytes()
    .map_err(|error| SessionError::Unsupported(error.to_string()))
}

/// 解析协商消息。
pub fn decode_message(message: &Accessibility) -> Option<PeerMessage> {
    if message.feature != 0 || message.message != 0 || message.reply_to == 0 {
        return None;
    }
    let fields = decode_dict(&message.data).ok()?;
    let get = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    if get("namespace") != Some(NAMESPACE) {
        return None;
    }
    Some(PeerMessage {
        action: PeerAction::parse(get("action")?)?,
        target: get("to").and_then(|text| text.parse().ok()).unwrap_or(0),
    })
}

/// 被他人接管的处置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerReply {
    /// 回复占用。
    Occupied(u32),
    /// 释放并答复。
    Release,
}

/// 占用协商状态。
#[derive(Debug, Default)]
pub struct PeerState {
    query: u32,
    takeover: u32,
    occupied: bool,
    released: bool,
}

impl PeerState {
    /// 发起查询。
    pub fn start(&mut self, id: u32) {
        self.query = id;
        self.occupied = false;
        self.takeover = 0;
        self.released = false;
    }

    /// 处理对端消息。
    pub fn apply(&mut self, message: &PeerMessage) -> Option<PeerReply> {
        match message.action {
            PeerAction::Query => Some(PeerReply::Occupied(0)),
            PeerAction::Occupied => {
                if message.target == self.query && self.takeover == 0 {
                    self.occupied = true;
                }
                None
            }
            PeerAction::Released => {
                if self.takeover != 0 && message.target == self.takeover {
                    self.released = true;
                }
                None
            }
            PeerAction::TakeOver => Some(PeerReply::Release),
        }
    }

    /// 是否已被他人占用。
    pub const fn occupied(&self) -> bool {
        self.occupied
    }

    /// 是否已收到释放。
    pub const fn released(&self) -> bool {
        self.released
    }

    /// 开始接管。
    pub fn begin(&mut self, id: u32) {
        self.takeover = id;
    }

    /// 接管编号。
    pub const fn takeover(&self) -> u32 {
        self.takeover
    }
}

#[cfg(test)]
mod tests {
    use mirrorage_protocol::Accessibility;

    use super::{PEER_MESSAGE, PeerAction, PeerMessage, PeerState, decode_message, encode_message};

    /// 解析编码后的协商消息。
    fn parse(bytes: &[u8]) -> Accessibility {
        assert_eq!(bytes[0], 0x25);
        let reply_to = u32::from_le_bytes([bytes[9], bytes[10], bytes[11], bytes[12]]);
        let length = usize::from(u16::from_le_bytes([bytes[15], bytes[16]]));
        Accessibility {
            feature: 0,
            message: 0,
            reply_to,
            data: bytes[17..17 + length].to_vec(),
        }
    }

    /// 协商消息往返。
    #[test]
    fn message_round_trips() {
        let bytes = encode_message(PeerAction::Occupied, 7, 9).expect("构建");
        let message = decode_message(&parse(&bytes)).expect("解析");
        assert_eq!(
            message,
            PeerMessage {
                action: PeerAction::Occupied,
                target: 9
            }
        );
    }

    /// 非本命名空间被忽略。
    #[test]
    fn ignores_foreign_namespace() {
        let message = Accessibility {
            feature: 0,
            message: 0,
            reply_to: 1,
            data: super::encode_dict(&[("action", "query"), ("namespace", "other")]).expect("字典"),
        };
        assert!(decode_message(&message).is_none());
    }

    /// 客户端消息形态。
    #[test]
    fn builds_client_message() {
        let bytes = encode_message(PeerAction::Query, 3, 0).expect("构建");
        assert_eq!(bytes[0], 0x25);
        assert_eq!(bytes[5..9], PEER_MESSAGE.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes([bytes[9], bytes[10], bytes[11], bytes[12]]),
            3
        );
        let fields = super::decode_dict(&parse(&bytes).data).expect("字典");
        assert!(!fields.iter().any(|(key, _)| key == "to"));
    }

    /// 占用与释放流转。
    #[test]
    fn tracks_occupancy() {
        let mut state = PeerState::default();
        state.start(5);
        assert!(!state.occupied());
        state.apply(&PeerMessage {
            action: PeerAction::Occupied,
            target: 5,
        });
        assert!(state.occupied());
        state.begin(11);
        state.apply(&PeerMessage {
            action: PeerAction::Released,
            target: 11,
        });
        assert!(state.released());
    }
}
