//! RFB 与 Apple 高性能协议的线格式、认证与消息层。

pub mod auth;
pub mod cursor;
pub mod decode;
pub mod display;
pub mod encoding;
pub mod filecopy;
pub mod framebuffer;
pub mod handshake;
pub mod input;
pub mod keyed;
pub mod media;
pub mod message;
pub mod mvs;
pub mod pasteboard;
pub mod pixel_format;
pub mod probe;
pub mod record;
pub mod security;
pub mod status;
pub mod text;
pub mod touch;

pub use auth::{AuthOutcome, Credentials, encrypt_session_credentials, fingerprint_hex};
pub use cursor::{CursorError, CursorImage, MAXIMUM_CURSOR_SIZE, decode_cursor};
pub use decode::DecodeError;
pub use display::{
    Display, DisplayError, DisplayLayout, DisplayRect, VirtualDisplay, parse_display_layout,
    virtual_display_message,
};
pub use encoding::{Encoding, SUPPORTED_ENCODINGS};
pub use filecopy::{
    COMMAND_START_RECEIVE, CompressedData, FileCopyError, FileCopyMessage, ITEM_TYPE_FILE,
    ITEM_TYPE_FOLDER, ItemTotals, MacDate, WireItem, data_message, end_message, item_info_message,
    new_item_message, posix_mode, start_message,
};
pub use framebuffer::{Framebuffer, FramebufferError, Rect};
pub use handshake::{
    AuthMode, Dialect, HandshakeError, HandshakeOptions, HandshakeOutcome, ProtocolVersion,
    ServerInfo, handshake,
};
pub use keyed::{KeyedError, decode_dict, encode_dict};
pub use media::{
    Answer, Codec, Leg, MediaError, MediaReply, Offer, OfferOptions, PixelFormats, Ports,
    ServerError, VideoMode, parse_reply,
};
pub use message::{
    Accessibility, ClientMessage, FramebufferDecoder, MessageError, ServerMessage, Update,
};
pub use pasteboard::{
    Clipboard, ClipboardFlavor, ClipboardItem, ClipboardTag, PUBLIC_JPEG, PUBLIC_PNG, PUBLIC_RTF,
    PUBLIC_TIFF, PasteboardError, auto_pasteboard, clipboard_fetch, pasteboard_message,
};
pub use pixel_format::PixelFormat;
pub use probe::{ProbeReport, probe as probe_server};
pub use record::{Opened, RecordError, RecordKeys, RecordOpener, RecordSealer};
pub use security::SecurityType;
pub use status::{
    CONTROL_ALLOWED, HEARTBEAT, OBSERVE_ONLY, PASTEBOARD_CHANGED, POINTER_HIDDEN, POINTER_SHOWN,
    status_name,
};
