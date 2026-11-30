//! 后端共享错误类型。

use std::io;

/// 跨模块共享的错误。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 输入在读取所需字节数之前结束。
    #[error("输入在偏移 {offset} 处截断：需要 {needed} 字节，剩余 {remaining} 字节")]
    Truncated {
        offset: usize,
        needed: usize,
        remaining: usize,
    },
    /// 底层 I/O 失败。
    #[error("I/O 错误: {0}")]
    Io(#[from] io::Error),
    /// 数据不符合协议。
    #[error("协议错误: {0}")]
    Protocol(String),
    /// 数据内容非法。
    #[error("数据非法: {0}")]
    InvalidData(String),
    /// 功能尚未实现或不受支持。
    #[error("不支持: {0}")]
    Unsupported(String),
}

/// 共享结果类型。
pub type Result<T> = std::result::Result<T, Error>;
