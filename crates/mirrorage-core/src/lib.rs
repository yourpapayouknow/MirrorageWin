//! Mirrorage 后端共享基础模块：错误、字节读写与 Annex B 访问单元。

pub mod annexb;
pub mod error;
pub mod wire;

pub use error::{Error, Result};
