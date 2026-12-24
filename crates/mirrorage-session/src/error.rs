//! 会话错误。

use mirrorage_protocol::{HandshakeError, MediaError, MessageError, RecordError, ServerError};

/// 会话错误。
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] std::io::Error),
    /// 握手失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("握手失败: ", "Handshake failed: "))]
    Handshake(#[from] HandshakeError),
    /// 画面消息失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("消息错误: ", "Message error: "))]
    Message(#[from] MessageError),
    /// Apple 记录层失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("记录层错误: ", "Record layer error: "))]
    Record(#[from] RecordError),
    /// 媒体协商失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("媒体错误: ", "Media error: "))]
    Media(#[from] MediaError),
    /// 服务器拒绝媒体流。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("媒体流被拒绝: ", "Media stream rejected: "))]
    MediaRejected(#[from] ServerError),
    /// 参数非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("参数非法: ", "Invalid argument: "))]
    InvalidOptions(String),
    /// 功能尚未接入。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("不支持: ", "Unsupported: "))]
    Unsupported(String),
}

/// 会话结果类型。
pub type Result<T> = std::result::Result<T, SessionError>;
