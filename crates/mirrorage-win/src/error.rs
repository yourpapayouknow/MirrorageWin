//! Windows 平台层错误。

use std::path::PathBuf;

/// 窗口与原生渲染层错误。
#[derive(Debug, thiserror::Error)]
pub enum WinError {
    /// Win32 API 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("Win32 错误: ", "Win32 error: "))]
    Windows(#[from] windows::core::Error),
    /// DLL 加载或符号解析失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("加载 DLL 失败: ", "Failed to load DLL: "))]
    Library(#[from] libloading::Error),
    /// 参数不合法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("参数非法: ", "Invalid argument: "))]
    InvalidArgument(&'static str),
    /// 原生渲染会话返回失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("渲染器错误: ", "Renderer error: "))]
    Renderer(String),
    /// 音频播放失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("音频错误: ", "Audio error: "))]
    Audio(String),
    /// 渲染会话被跨线程调用。
    #[error("{_mrg_l0}", _mrg_l0 = mirrorage_core::locale::tr("渲染会话必须在创建它的窗口线程使用", "Render sessions must be used on their creating window thread"))]
    WrongThread,
    /// DLL 路径不是绝对路径。
    #[error("{_mrg_l0}{0:?}", _mrg_l0 = mirrorage_core::locale::tr("路径必须是绝对路径: ", "Path must be absolute: "))]
    RelativePath(PathBuf),
}

/// Windows 平台层结果类型。
pub type Result<T> = std::result::Result<T, WinError>;
