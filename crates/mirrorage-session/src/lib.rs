//! RFB 会话编排与事件。

pub mod apple;
mod audio;
pub mod coord;
pub mod error;
pub mod event;
pub mod media;
mod net;
pub mod options;
pub mod outbox;
pub mod peer;
mod util;

pub use apple::{AppleClient, AppleReader, AppleWriter};
pub use coord::{CoordCmd, MediaCoordinator};
pub use error::SessionError;
pub use event::SessionEvent;
pub use media::{MediaEvent, MediaSession, MediaStream};
pub use options::{SessionChoice, SessionOptions};
pub use outbox::Outbox;
