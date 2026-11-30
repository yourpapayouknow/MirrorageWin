//! Windows 平台层错误。

use std::path::PathBuf;

/// 窗口与原生渲染层错误。
#[derive(Debug, thiserror::Error)]
pub enum WinError {
    /// Win32 API 失败。
    #[error("Win32 错误: {0}")]
    Windows(#[from] windows::core::Error),
    /// DLL 加载或符号解析失败。
    #[error("加载 DLL 失败: {0}")]
    Library(#[from] libloading::Error),
    /// 参数不合法。
    #[error("参数非法: {0}")]
    InvalidArgument(&'static str),
    /// 原生渲染会话返回失败。
    #[error("渲染器错误: {0}")]
    Renderer(String),
    /// 音频播放失败。
    #[error("音频错误: {0}")]
    Audio(String),
    /// 渲染会话被跨线程调用。
    #[error("渲染会话必须在创建它的窗口线程使用")]
    WrongThread,
    /// DLL 路径不是绝对路径。
    #[error("路径必须是绝对路径: {0:?}")]
    RelativePath(PathBuf),
}

/// Windows 平台层结果类型。
pub type Result<T> = std::result::Result<T, WinError>;
