//! Apple 媒体传输：RTP 头、SRTP 加解密、重放窗口与 HEVC 组包。

pub mod audio;
pub mod depacketize;
pub mod ratecontrol;
pub mod rtcp;
pub mod rtp;
pub mod srtcp;
pub mod srtp;

pub use depacketize::{
    BandPart, HevcAssembler, VideoAccessUnit, VideoCodec, VideoEvent, VideoFormat,
};
pub use ratecontrol::RateFeedback;
pub use rtcp::{ReceptionStats, receiver_report, sender_reports};
pub use rtp::{RtpHeader, RtpPacket, is_rtcp, parse_header, sequence_newer, timestamp_newer};
pub use srtcp::{SrtcpReceiver, SrtcpSender};
pub use srtp::{Keys, ReplayWindow, SrtpReceiver, SrtpSender};

/// 读取进程毫秒时钟。
pub fn tcp_now_ms() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// 媒体传输错误。
#[derive(Debug, thiserror::Error)]
pub enum MediaStreamError {
    /// RTP 包非法。
    #[error("RTP 包非法: {0}")]
    Rtp(String),
    /// SRTP 认证失败。
    #[error("SRTP 认证失败")]
    Authentication,
    /// 加密数据非法。
    #[error("SRTP 数据非法: {0}")]
    Srtp(String),
}

/// 媒体结果类型。
pub type Result<T> = std::result::Result<T, MediaStreamError>;
