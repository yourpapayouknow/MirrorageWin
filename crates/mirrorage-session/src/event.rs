//! 会话事件。

use mirrorage_protocol::{
    Accessibility, Clipboard, CursorImage, DisplayLayout, FileCopyMessage, MediaReply, Rect, Update,
};

/// 会话事件。
#[derive(Debug, Clone)]
pub enum SessionEvent {
    /// 帧缓冲更新。
    Framebuffer(Update),
    /// 帧缓冲脏区像素（标准画面兜底）。
    FramePixels {
        /// 帧缓冲宽度。
        width: u32,
        /// 帧缓冲高度。
        height: u32,
        /// 脏区。
        rect: Rect,
        /// 紧凑的 BGRA 像素。
        pixels: Vec<u8>,
    },
    /// 响铃。
    Bell,
    /// 服务器剪贴板文本。
    Clipboard(Vec<u8>),
    /// Apple 粘贴板。
    Pasteboard(Clipboard),
    /// Apple 拖拽落点。
    DropDestination(u32, Vec<u8>),
    /// Apple 远端拖拽。
    RemoteDrag(u32, Option<Clipboard>),
    /// Apple 显示器布局。
    DisplayLayout(DisplayLayout),
    /// Apple 光标图像。
    Cursor(CursorImage),
    /// 文件复制消息。
    FileCopy(FileCopyMessage),
    /// 颜色表。
    ColourMap {
        /// 起始颜色。
        first_colour: u16,
        /// 颜色表。
        colours: Vec<[u16; 3]>,
    },
    /// 显示器像素尺寸变化（1101）。
    DisplayInfo {
        /// 宽度。
        width: u16,
        /// 高度。
        height: u16,
    },
    /// Apple 状态消息。
    AppleStatus(u16),
    /// Apple 无障碍消息。
    Accessibility(Accessibility),
    /// Apple 1010 媒体流控制回复；第二项为原始负载（含长度前缀）。
    MediaReply(MediaReply, Vec<u8>),
    /// 粘贴板需要重新同步（状态 3）。
    Watch,
    /// Apple 1010 无法解析的媒体流控制负载。
    MediaStream(Vec<u8>),
}
