//! Windows 平台层：Win32 窗口、键位映射与原生渲染 DLL 绑定。
//!
//! 本 crate 是唯一允许 `unsafe` 的边界；其余 crate 保持安全 Rust。

#![allow(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

mod aac;
mod audio;
pub mod clipboard;
pub mod credential;
pub mod cursor;
pub mod drop_source;
pub mod drop_target;
pub mod error;
mod file;
pub mod gdi;
mod gesture;
pub mod hud;
pub mod keysym;
pub mod moon;
pub mod msg;
pub mod nvdec;
pub mod rdpgpu;
pub mod tcp;
pub mod window;

pub use audio::{AudioPlayer, Mix as AudioMix, qpc_now};
pub use clipboard::{
    read_image, read_rtf, read_text, sequence as clipboard_sequence, write_formats, write_html,
    write_image, write_rtf, write_text,
};
pub use credential::{forget_password, load_password, save_password};
pub use cursor::SystemCursor;
pub use drop_target::FileDrag;
pub use error::{Result, WinError};
pub use file::{dir_tms, mv_new};
pub use gdi::FramePresenter;
pub use hud::{HudRow, HudTone, PerfHud, PerfHudSnapshot};
pub use msg::{WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, post_key, post_mouse};
pub use nvdec::{Codec, ColorSpace, DecodeSession, DecodeStats, Decoder, RenderSession, Renderer};
pub use tcp::{TcpStats, tcp_stats, tcp_stats_raw};
pub use window::{MouseEvent, NativeCursor, Window, WindowEvent};
