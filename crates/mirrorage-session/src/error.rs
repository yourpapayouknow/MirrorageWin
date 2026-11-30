//! 会话错误。

use mirrorage_protocol::{HandshakeError, MediaError, MessageError, RecordError, ServerError};

/// 会话错误。
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// 底层 I/O 失败。
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 握手失败。
    #[error("握手失败: {0}")]
    Handshake(#[from] HandshakeError),
    /// 画面消息失败。
    #[error("消息错误: {0}")]
    Message(#[from] MessageError),
    /// Apple 记录层失败。
    #[error("记录层错误: {0}")]
    Record(#[from] RecordError),
    /// 媒体协商失败。
    #[error("媒体错误: {0}")]
    Media(#[from] MediaError),
    /// 服务器拒绝媒体流。
    #[error("媒体流被拒绝: {0}")]
    MediaRejected(#[from] ServerError),
    /// 参数非法。
    #[error("参数非法: {0}")]
    InvalidOptions(String),
    /// 功能尚未接入。
    #[error("不支持: {0}")]
    Unsupported(String),
}

/// 会话结果类型。
pub type Result<T> = std::result::Result<T, SessionError>;
