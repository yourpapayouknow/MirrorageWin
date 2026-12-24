//! 后端共享错误类型。

use std::io;

/// 跨模块共享的错误。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 输入在读取所需字节数之前结束。
    #[error("{_mrg_l0}{offset}{_mrg_l1}{needed}{_mrg_l2}{remaining}{_mrg_l3}", _mrg_l0 = mirrorage_core::locale::tr("输入在偏移 ", "Input truncated at offset "), _mrg_l1 = mirrorage_core::locale::tr(" 处截断：需要 ", ": need "), _mrg_l2 = mirrorage_core::locale::tr(" 字节，剩余 ", " bytes, "), _mrg_l3 = mirrorage_core::locale::tr(" 字节", " remaining"))]
    Truncated {
        offset: usize,
        needed: usize,
        remaining: usize,
    },
    /// 底层 I/O 失败。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("I/O 错误: ", "I/O error: "))]
    Io(#[from] io::Error),
    /// 数据不符合协议。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("协议错误: ", "Protocol error: "))]
    Protocol(String),
    /// 数据内容非法。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("数据非法: ", "Invalid data: "))]
    InvalidData(String),
    /// 功能尚未实现或不受支持。
    #[error("{_mrg_l0}{0}", _mrg_l0 = mirrorage_core::locale::tr("不支持: ", "Unsupported: "))]
    Unsupported(String),
}

/// 共享结果类型。
pub type Result<T> = std::result::Result<T, Error>;
