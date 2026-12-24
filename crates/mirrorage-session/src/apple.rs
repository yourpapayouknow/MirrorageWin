//! Apple 高性能 RFB 客户端：明文前导、记录层切换与加密消息。

use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};

use mirrorage_protocol::{
    AuthOutcome, ClientMessage, Dialect, Encoding, Framebuffer, FramebufferDecoder,
    HandshakeOutcome, MediaReply, Opened, PixelFormat, RecordKeys, RecordOpener, RecordSealer,
    ServerInfo, ServerMessage, Update, VirtualDisplay, encrypt_session_credentials,
    handshake as protocol_handshake, parse_reply, virtual_display_message,
};

use crate::coord::{CoordCmd, MediaCoordinator};
use crate::error::{Result, SessionError};
use crate::event::SessionEvent;
use crate::media::MediaSession;
use crate::options::{SessionChoice, SessionOptions};
use crate::util::clamp_u16;

/// 明文阶段的加密切换请求。
const SET_ENCRYPTION_START: [u8; 12] = [0x12, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0, 1];

/// Apple 状态：粘贴板需要重新同步。
const WATCH: u16 = 3;
/// 记录层就绪后的加密切换确认。
const SET_ENCRYPTION_READY: [u8; 8] = [0x12, 0, 0, 2, 0, 1, 0, 0];

/// Apple 高性能客户端。
pub struct AppleClient<S> {
    reader: BufReader<S>,
    info: ServerInfo,
    auth: AuthOutcome,
    input_key: [u8; 16],
    decoder: FramebufferDecoder,
    opener: RecordOpener,
    sealer: RecordSealer,
    pending: Vec<u8>,
    offset: usize,
    outgoing: Vec<u8>,
    encodings: Vec<Encoding>,
    auto_refresh: bool,
    mirror_frames: bool,
}

/// 拆分后的控制读半部。
pub struct AppleReader<S> {
    reader: BufReader<S>,
    decoder: FramebufferDecoder,
    opener: RecordOpener,
    pending: Vec<u8>,
    offset: usize,
    mirror_frames: bool,
}

/// 拆分后的控制写半部。
pub struct AppleWriter<S> {
    stream: S,
    sealer: RecordSealer,
    outgoing: Vec<u8>,
}

impl AppleReader<TcpStream> {
    /// 关闭底层读连接。
    pub fn shutdown(&self) -> std::io::Result<()> {
        self.reader.get_ref().shutdown(Shutdown::Both)
    }
}

impl AppleWriter<TcpStream> {
    /// 关闭底层写连接。
    pub fn shutdown(&self) -> std::io::Result<()> {
        self.stream.shutdown(Shutdown::Both)
    }
}

#[cfg(windows)]
impl<S: std::os::windows::io::AsRawSocket> AppleWriter<S> {
    /// 底层套接字，供 TCP 统计。
    pub fn raw_socket(&self) -> std::os::windows::io::RawSocket {
        self.stream.as_raw_socket()
    }
}

impl<S: Read> AppleReader<S> {
    /// 读取并解码一个控制事件。
    pub fn read_event(&mut self) -> Result<SessionEvent> {
        let mut event = {
            let Self {
                decoder,
                reader,
                opener,
                pending,
                offset,
                ..
            } = self;
            let mut plaintext = PlaintextReader {
                source: reader,
                opener,
                pending,
                offset,
            };
            decode_event(decoder, &mut plaintext)?
        };
        if self.mirror_frames
            && let SessionEvent::Framebuffer(update) = &event
            && let Some(frame) = frame_pixels(self.decoder.framebuffer(), update)
        {
            event = frame;
        }
        Ok(event)
    }
}

/// 复制帧缓冲脏区像素为兜底事件。
fn frame_pixels(framebuffer: &Framebuffer, update: &Update) -> Option<SessionEvent> {
    let rect = update.dirty;
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    let stride = framebuffer.stride();
    let pixels = framebuffer.pixels();
    let mut frame = Vec::with_capacity(rect.width as usize * rect.height as usize * 4);
    for row in rect.y..rect.bottom() {
        let start = row as usize * stride + rect.x as usize * 4;
        let end = start + rect.width as usize * 4;
        if end > pixels.len() {
            return None;
        }
        frame.extend_from_slice(&pixels[start..end]);
    }
    let (width, height) = framebuffer.size();
    Some(SessionEvent::FramePixels {
        width,
        height,
        rect,
        pixels: frame,
    })
}

impl<S: Write> AppleWriter<S> {
    /// 发送加密键盘事件。
    pub fn send_key(&mut self, down: bool, keysym: u32) -> Result<()> {
        self.write_message(ClientMessage::KeyEvent { down, keysym })
    }

    /// 发送加密指针事件；坐标会裁剪到 `u16`。
    pub fn send_pointer(&mut self, buttons: u8, x: i32, y: i32) -> Result<()> {
        self.write_message(ClientMessage::PointerEvent {
            buttons,
            x: clamp_u16(x),
            y: clamp_u16(y),
        })
    }

    /// 发送加密剪贴板文本。
    pub fn send_cut_text(&mut self, text: &[u8]) -> Result<()> {
        self.write_message(ClientMessage::ClientCutText(text))
    }

    /// 发送一条加密客户端消息。
    pub fn write_message(&mut self, message: ClientMessage<'_>) -> Result<()> {
        let bytes = message.to_bytes()?;
        self.write_raw(&bytes)
    }

    /// 把原始客户端消息封入记录层并写出。
    pub fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        write_sealed(
            &mut self.sealer,
            &mut self.outgoing,
            &mut self.stream,
            bytes,
        )
    }
}

impl AppleClient<TcpStream> {
    /// 建立 TCP 连接并完成 Apple 明文前导与记录层切换。
    pub fn connect(options: &SessionOptions) -> Result<Self> {
        let stream = crate::net::connect_tcp(options)?;
        let client = Self::handshake(stream, options)?;
        client
            .reader
            .get_ref()
            .set_read_timeout(options.read_timeout)?;
        Ok(client)
    }

    /// 关闭底层连接。
    pub fn shutdown(&self) -> std::io::Result<()> {
        self.reader.get_ref().shutdown(Shutdown::Both)
    }

    /// 本地 TCP 地址，供媒体 UDP 绑定。
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.reader.get_ref().local_addr()
    }

    /// 远端 TCP 地址，供媒体 UDP 连接。
    pub fn peer_addr(&self) -> std::io::Result<SocketAddr> {
        self.reader.get_ref().peer_addr()
    }

    /// 拆分读线程与写句柄，共用同一 TCP 连接。
    pub fn split(self) -> Result<(AppleReader<TcpStream>, AppleWriter<TcpStream>)> {
        let writer_stream = self.reader.get_ref().try_clone()?;
        Ok((
            AppleReader {
                reader: self.reader,
                decoder: self.decoder,
                opener: self.opener,
                pending: self.pending,
                offset: self.offset,
                mirror_frames: self.mirror_frames,
            },
            AppleWriter {
                stream: writer_stream,
                sealer: self.sealer,
                outgoing: self.outgoing,
            },
        ))
    }
}

impl<S: Read + Write> AppleClient<S> {
    /// 完成握手、Apple 前导、enc1103 重钥交换并建立记录层。
    pub fn handshake(mut stream: S, options: &SessionOptions) -> Result<Self> {
        options.validate().map_err(SessionError::InvalidOptions)?;
        let outcome = protocol_handshake(&mut stream, &options.handshake_options())?;
        Self::from_outcome(stream, outcome, options)
    }

    /// 从已完成的握手中建立 Apple 会话；供测试与上层复用。
    pub(crate) fn from_outcome(
        mut stream: S,
        outcome: HandshakeOutcome,
        options: &SessionOptions,
    ) -> Result<Self> {
        if outcome.info.dialect != Dialect::Apple {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr(
                    "服务器不是 Apple 扩展 RFB",
                    "Server is not Apple extended RFB",
                )
                .into(),
            ));
        }
        let wrap_key = outcome.auth.wrap_key.ok_or_else(|| {
            SessionError::Unsupported(
                mirrorage_core::locale::tr(
                    "Apple 记录层需要带包装密钥的账号登录",
                    "Apple record layer requires account authentication with a wrapping key",
                )
                .into(),
            )
        })?;
        if outcome.info.flags & SERVER_FLAG_SESSION_SELECT != 0 {
            select_session(&mut stream, &wrap_key, options)?;
        }

        let width = u16::try_from(outcome.info.width).map_err(|_| {
            SessionError::InvalidOptions(
                mirrorage_core::locale::tr("桌面宽度超过 u16", "Desktop width exceeds u16").into(),
            )
        })?;
        let height = u16::try_from(outcome.info.height).map_err(|_| {
            SessionError::InvalidOptions(
                mirrorage_core::locale::tr("桌面高度超过 u16", "Desktop height exceeds u16").into(),
            )
        })?;
        let mut reader = BufReader::with_capacity(256 * 1024, stream);
        let mut decoder = FramebufferDecoder::new(outcome.info.width, outcome.info.height)?;
        let encodings = options.encodings_for(Dialect::Apple);

        let mut prelude = viewer_info();
        prelude.extend_from_slice(&set_mode(if options.observe { 0 } else { 1 }));
        if options.clipboard {
            prelude.extend_from_slice(&auto_pasteboard(true));
        }
        prelude.extend_from_slice(&SET_ENCRYPTION_START);
        write_plain(&mut reader, &prelude)?;

        let mut setup = Vec::new();
        ClientMessage::SetPixelFormat(PixelFormat::STANDARD_BGRA).write_to(&mut setup)?;
        ClientMessage::SetEncodings(&encodings).write_to(&mut setup)?;
        // 0x09 AutoFrameBufferUpdate：版本 1、全屏、配合非增量 0x03 武装光标流。
        let mut auto_update = Vec::with_capacity(16);
        auto_update.extend_from_slice(&[0x09, 0]);
        auto_update.extend_from_slice(&1_u16.to_be_bytes());
        auto_update.extend_from_slice(&0xffff_ffff_u32.to_be_bytes());
        auto_update.extend_from_slice(&0_u16.to_be_bytes());
        auto_update.extend_from_slice(&0_u16.to_be_bytes());
        auto_update.extend_from_slice(&width.to_be_bytes());
        auto_update.extend_from_slice(&height.to_be_bytes());
        setup.extend_from_slice(&auto_update);
        ClientMessage::FramebufferUpdateRequest {
            incremental: false,
            x: 0,
            y: 0,
            width,
            height,
        }
        .write_to(&mut setup)?;
        write_plain(&mut reader, &setup)?;

        let rekey = loop {
            match decoder.read_message(&mut reader)? {
                ServerMessage::FramebufferUpdate(update) => {
                    if let Some(blob) = update.rekey {
                        break blob;
                    }
                }
                ServerMessage::AppleStatus(_)
                | ServerMessage::Accessibility(_)
                | ServerMessage::Bell
                | ServerMessage::ServerCutText(_)
                | ServerMessage::Pasteboard(_)
                | ServerMessage::DropDestination(..)
                | ServerMessage::RemoteDrag(..)
                | ServerMessage::FileCopy(_)
                | ServerMessage::SetColourMapEntries { .. } => {}
            }
        };
        let keys = RecordKeys::unwrap(&rekey, &wrap_key)?;
        write_plain(&mut reader, &SET_ENCRYPTION_READY)?;

        Ok(Self {
            reader,
            info: outcome.info,
            auth: outcome.auth,
            input_key: keys.key,
            decoder,
            opener: RecordOpener::new(&keys),
            sealer: RecordSealer::new(&keys),
            pending: Vec::new(),
            offset: 0,
            outgoing: Vec::new(),
            encodings,
            auto_refresh: options.auto_refresh,
            mirror_frames: options.mirror_frames,
        })
    }

    /// 启用帧缓冲脏区像素事件（媒体协商失败时回退标准画面）。
    pub fn enable_frame_mirroring(&mut self) -> Result<()> {
        self.mirror_frames = true;
        // 回退前重新声明不含媒体流的编码，避免服务器只发送 0x05 媒体更新。
        if self.encodings.contains(&Encoding::MEDIA_STREAM) {
            self.encodings
                .retain(|encoding| *encoding != Encoding::MEDIA_STREAM);
            let encodings = self.encodings.clone();
            self.write_message(ClientMessage::SetEncodings(&encodings))?;
            self.write_message(ClientMessage::FramebufferUpdateRequest {
                incremental: false,
                x: 0,
                y: 0,
                width: self.info.width as u16,
                height: self.info.height as u16,
            })?;
        }
        Ok(())
    }

    /// 请求虚拟显示器配置。
    pub fn set_display(&mut self, display: VirtualDisplay) -> Result<()> {
        let message = virtual_display_message(&display)
            .map_err(|error| SessionError::InvalidOptions(error.to_string()))?;
        self.write_raw(&message)
    }

    /// 启动媒体协商：按协调器顺序声明编码、等待首个 Ports，返回协商结果。
    pub fn start_media_stream(&mut self, coord: &mut MediaCoordinator) -> Result<MediaSession> {
        self.encodings
            .retain(|encoding| *encoding != Encoding::MEDIA_STREAM);
        self.encodings.insert(0, Encoding::MEDIA_STREAM);
        let mut commands = coord.take_staged();
        commands.extend(coord.start());
        for command in commands {
            self.exec(command)?;
        }
        let mut ports = None;
        let mut answer = None;
        loop {
            let event = self.read_event()?;
            if let SessionEvent::DisplayLayout(layout) = &event {
                log_display_layout(layout);
            }
            for command in coord.drive_event(&event, coord.peer_ms())? {
                match command {
                    CoordCmd::ReusePorts(value) => ports = ports.or(Some(value)),
                    CoordCmd::Answer(value) => answer = Some(value),
                    CoordCmd::Abort(reason)
                        if let SessionEvent::MediaReply(MediaReply::Error(error), _) = &event =>
                    {
                        if (error.kind, error.sub_code) == (1, 1) {
                            for command in coord.on_stopped(Some(reason), coord.peer_ms()) {
                                self.exec(command)?;
                            }
                        }
                        return Err(SessionError::MediaRejected(*error));
                    }
                    other => self.exec(other)?,
                }
            }
            if let (Some(ports), Some(answer)) = (ports, answer.clone()) {
                return Ok(MediaSession {
                    ports,
                    answer,
                    offer: coord.offer().clone(),
                });
            }
        }
    }

    /// 执行协调器输出。
    fn exec(&mut self, command: CoordCmd) -> Result<()> {
        match command {
            CoordCmd::Send(bytes) => self.write_raw(&bytes),
            CoordCmd::Abort(reason) => Err(SessionError::Unsupported(mirrorage_core::loc!(
                format,
                "媒体流终止: {reason}",
                "Media stream terminated: {reason}"
            ))),
            CoordCmd::ReusePorts(_) | CoordCmd::Answer(_) => Ok(()),
        }
    }

    /// 读取一个加密会话事件。
    pub fn read_event(&mut self) -> Result<SessionEvent> {
        let mut event = {
            let Self {
                decoder,
                reader,
                opener,
                pending,
                offset,
                ..
            } = self;
            let mut plaintext = PlaintextReader {
                source: reader,
                opener,
                pending,
                offset,
            };
            decode_event(decoder, &mut plaintext)?
        };
        if self.auto_refresh
            && let SessionEvent::Framebuffer(update) = &event
        {
            self.request_update(update.resized.is_some())?;
        }
        if self.mirror_frames
            && let SessionEvent::Framebuffer(update) = &event
            && let Some(frame) = frame_pixels(self.decoder.framebuffer(), update)
        {
            event = frame;
        }
        Ok(event)
    }

    /// 发送加密键盘事件。
    pub fn send_key(&mut self, down: bool, keysym: u32) -> Result<()> {
        self.write_message(ClientMessage::KeyEvent { down, keysym })
    }

    /// 发送加密指针事件；坐标会裁剪到 `u16`。
    pub fn send_pointer(&mut self, buttons: u8, x: i32, y: i32) -> Result<()> {
        self.write_message(ClientMessage::PointerEvent {
            buttons,
            x: clamp_u16(x),
            y: clamp_u16(y),
        })
    }

    /// 发送加密剪贴板文本。
    pub fn send_cut_text(&mut self, text: &[u8]) -> Result<()> {
        self.write_message(ClientMessage::ClientCutText(text))
    }

    /// 当前帧缓冲。
    pub fn framebuffer(&self) -> &Framebuffer {
        self.decoder.framebuffer()
    }

    /// 服务器信息。
    pub fn server_info(&self) -> &ServerInfo {
        &self.info
    }

    /// 认证结果。
    pub fn auth(&self) -> AuthOutcome {
        self.auth
    }

    /// 获取当前输入密钥。
    pub fn inpt_key(&self) -> [u8; 16] {
        self.input_key
    }

    /// 发送一条加密客户端消息。
    fn write_message(&mut self, message: ClientMessage<'_>) -> Result<()> {
        let bytes = message.to_bytes()?;
        self.write_raw(&bytes)
    }

    /// 把原始客户端消息封入记录层并写出。
    fn write_raw(&mut self, bytes: &[u8]) -> Result<()> {
        write_sealed(
            &mut self.sealer,
            &mut self.outgoing,
            self.reader.get_mut(),
            bytes,
        )
    }

    /// 请求一次更新；尺寸变化时使用非增量刷新。
    fn request_update(&mut self, resized: bool) -> Result<()> {
        let (width, height) = self.decoder.framebuffer().size();
        let width = u16::try_from(width).map_err(|_| {
            SessionError::InvalidOptions(
                mirrorage_core::locale::tr("帧缓冲宽度超过 u16", "Framebuffer width exceeds u16")
                    .into(),
            )
        })?;
        let height = u16::try_from(height).map_err(|_| {
            SessionError::InvalidOptions(
                mirrorage_core::locale::tr("帧缓冲高度超过 u16", "Framebuffer height exceeds u16")
                    .into(),
            )
        })?;
        self.write_message(ClientMessage::FramebufferUpdateRequest {
            incremental: !resized,
            x: 0,
            y: 0,
            width,
            height,
        })
    }
}

/// 服务器标志：会话选择。
const SERVER_FLAG_SESSION_SELECT: u32 = 0x04;

/// 处理 Apple 会话选择提示。
fn select_session<S: Read + Write>(
    stream: &mut S,
    wrap_key: &[u8; 16],
    options: &SessionOptions,
) -> Result<()> {
    let mut header = [0_u8; 4];
    stream.read_exact(&mut header)?;
    let length = usize::from(u16::from_be_bytes([header[0], header[1]]));
    if length < 2 {
        return Err(SessionError::Unsupported(
            mirrorage_core::locale::tr(
                "会话选择提示长度非法",
                "Invalid session selection prompt length",
            )
            .into(),
        ));
    }
    let mut prompt = header.to_vec();
    prompt.resize(4 + length - 2, 0);
    stream.read_exact(&mut prompt[4..])?;
    if prompt.len() < 13 {
        return Err(SessionError::Unsupported(
            mirrorage_core::locale::tr("会话选择提示过短", "Session selection prompt too short")
                .into(),
        ));
    }
    let flags = u32::from_be_bytes([prompt[4], prompt[5], prompt[6], prompt[7]]);
    let console_user = prompt[12..]
        .split(|byte| *byte == 0)
        .next()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    let share_available = flags & 3 != 0;
    let own_available = flags & 0x0c == 4;
    let choice = match options.session_choice {
        SessionChoice::ShareConsole if share_available => SessionChoice::ShareConsole,
        SessionChoice::OwnSession if own_available => SessionChoice::OwnSession,
        SessionChoice::Cancel => {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr("会话选择已取消", "Session selection cancelled").into(),
            ));
        }
        _ if share_available => SessionChoice::ShareConsole,
        _ if own_available => SessionChoice::OwnSession,
        _ => {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr(
                    "服务器未提供可用会话",
                    "Server offered no usable session",
                )
                .into(),
            ));
        }
    };
    let name = options.client_name.as_bytes();
    let name_length = name.len().min(63);
    let mut body = Vec::new();
    match choice {
        SessionChoice::ShareConsole => {
            body.resize(72, 0);
            body[..2].copy_from_slice(&1_u16.to_be_bytes());
            body[6] = u8::from(flags & 2 != 0);
        }
        SessionChoice::OwnSession => {
            body.resize(200, 0);
            body[..2].copy_from_slice(&2_u16.to_be_bytes());
            body[6] = 2;
            let credentials = encrypt_session_credentials(
                wrap_key,
                options.credentials.username(),
                options.credentials.password(),
            )
            .map_err(|error| SessionError::Unsupported(error.to_string()))?;
            body[0x48..0x48 + 128].copy_from_slice(&credentials);
        }
        SessionChoice::Cancel => unreachable!(),
    }
    body[8..8 + name_length].copy_from_slice(&name[..name_length]);
    let mut message = Vec::with_capacity(2 + body.len());
    message.extend_from_slice(&(body.len() as u16).to_be_bytes());
    message.extend_from_slice(&body);
    stream.write_all(&message)?;
    stream.flush()?;

    let mut result_header = [0_u8; 2];
    stream.read_exact(&mut result_header)?;
    let result_length = usize::from(u16::from_be_bytes(result_header));
    if result_length < 80 {
        return Err(SessionError::Unsupported(
            mirrorage_core::locale::tr("会话选择结果过短", "Session selection result too short")
                .into(),
        ));
    }
    let mut result = vec![0_u8; result_length];
    stream.read_exact(&mut result)?;
    match result[2] {
        0 => {
            mirrorage_core::loc!(
                eprintln,
                "会话选择: {} 控制台用户={console_user}",
                "Session choice: {} console user={console_user}",
                match choice {
                    SessionChoice::ShareConsole =>
                        mirrorage_core::locale::tr("分享控制台", "Share console"),
                    SessionChoice::OwnSession =>
                        mirrorage_core::locale::tr("独立会话", "Private session"),
                    SessionChoice::Cancel => mirrorage_core::locale::tr("取消", "Cancel"),
                }
            );
            Ok(())
        }
        1 => Err(SessionError::Unsupported(
            mirrorage_core::locale::tr("会话选择被拒绝", "Session selection rejected").into(),
        )),
        status => Err(SessionError::Unsupported(mirrorage_core::loc!(
            format,
            "会话选择失败 ({status})",
            "Session selection failed ({status})"
        ))),
    }
}

/// 低频输出显示器布局。
fn log_display_layout(layout: &mirrorage_protocol::DisplayLayout) {
    mirrorage_core::loc!(
        eprintln,
        "显示器布局: framebuffer={}x{} 当前={} ID={:?}",
        "Display layout: framebuffer={}x{} current={} ID={:?}",
        layout.framebuffer_width,
        layout.framebuffer_height,
        layout.current,
        layout
            .displays
            .iter()
            .map(|display| display.id)
            .collect::<Vec<_>>()
    );
}

/// 解码一个服务器事件。
fn decode_event(decoder: &mut FramebufferDecoder, stream: &mut impl Read) -> Result<SessionEvent> {
    let message = decoder.read_message(stream)?;
    if let Some(layout) = decoder.take_display_layout() {
        return Ok(SessionEvent::DisplayLayout(layout));
    }
    if let Some((width, height)) = decoder.take_display_info() {
        return Ok(SessionEvent::DisplayInfo { width, height });
    }
    if let Some(cursor) = decoder.take_cursor() {
        return Ok(SessionEvent::Cursor(cursor));
    }
    match message {
        ServerMessage::FramebufferUpdate(mut update) => {
            if let Some(media) = update.media_stream.take() {
                return Ok(match parse_reply(&media) {
                    Ok(reply) => SessionEvent::MediaReply(reply, media),
                    Err(_) => SessionEvent::MediaStream(media),
                });
            }
            if update.rekey.is_some() {
                return Err(SessionError::Unsupported(
                    mirrorage_core::locale::tr(
                        "会话中重钥尚未接入",
                        "Session rekeying is unsupported",
                    )
                    .into(),
                ));
            }
            Ok(SessionEvent::Framebuffer(update))
        }
        ServerMessage::Bell => Ok(SessionEvent::Bell),
        ServerMessage::ServerCutText(text) => Ok(SessionEvent::Clipboard(text)),
        ServerMessage::SetColourMapEntries {
            first_colour,
            colours,
        } => Ok(SessionEvent::ColourMap {
            first_colour,
            colours,
        }),
        ServerMessage::AppleStatus(WATCH) => Ok(SessionEvent::Watch),
        ServerMessage::AppleStatus(status) => Ok(SessionEvent::AppleStatus(status)),
        ServerMessage::Pasteboard(clipboard) => Ok(SessionEvent::Pasteboard(clipboard)),
        ServerMessage::DropDestination(id, path) => Ok(SessionEvent::DropDestination(id, path)),
        ServerMessage::RemoteDrag(id, drag) => Ok(SessionEvent::RemoteDrag(id, drag)),
        ServerMessage::FileCopy(message) => Ok(SessionEvent::FileCopy(message)),
        ServerMessage::Accessibility(message) => Ok(SessionEvent::Accessibility(message)),
    }
}

/// 封入记录层并写出。
fn write_sealed(
    sealer: &mut RecordSealer,
    outgoing: &mut Vec<u8>,
    stream: &mut impl Write,
    bytes: &[u8],
) -> Result<()> {
    outgoing.clear();
    sealer.seal_into(outgoing, bytes)?;
    stream.write_all(outgoing)?;
    stream.flush()?;
    Ok(())
}

/// 从记录层向解码器提供连续明文字节。
struct PlaintextReader<'a, R: Read> {
    source: &'a mut R,
    opener: &'a mut RecordOpener,
    pending: &'a mut Vec<u8>,
    offset: &'a mut usize,
}

impl<R: Read> Read for PlaintextReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if *self.offset == self.pending.len() {
            loop {
                match self.opener.read(self.source)? {
                    Opened::Message(body) => {
                        self.pending.clear();
                        self.pending.extend_from_slice(body);
                        *self.offset = 0;
                        if !self.pending.is_empty() {
                            break;
                        }
                    }
                    Opened::BadMac => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            mirrorage_core::locale::tr(
                                "记录 MAC 校验失败",
                                "Record MAC verification failed",
                            ),
                        ));
                    }
                }
            }
        }
        let available = self.pending.len() - *self.offset;
        let count = buffer.len().min(available);
        buffer[..count].copy_from_slice(&self.pending[*self.offset..*self.offset + count]);
        *self.offset += count;
        Ok(count)
    }
}

/// 明文写入并刷新。
fn write_plain<S: Read + Write>(reader: &mut BufReader<S>, bytes: &[u8]) -> Result<()> {
    reader.get_mut().write_all(bytes)?;
    reader.get_mut().flush()?;
    Ok(())
}

/// Apple 查看器信息。
fn viewer_info() -> Vec<u8> {
    let mut message = vec![0_u8; 66];
    message[0] = 0x21;
    message[2..4].copy_from_slice(&62_u16.to_be_bytes());
    message[4..6].copy_from_slice(&1_u16.to_be_bytes());
    for (index, value) in [2_u32, 6, 1, 0, 26, 6, 2].iter().enumerate() {
        message[6 + index * 4..10 + index * 4].copy_from_slice(&value.to_be_bytes());
    }
    message[34] = 0xb0;
    message[36] = 0x0c;
    message[37] = 0x03;
    message[38] = 0x90;
    message[44] = 0x40;
    message
}

/// Apple 控制模式消息。
fn set_mode(mode: u16) -> [u8; 4] {
    let bytes = mode.to_be_bytes();
    [0x0a, 0, bytes[0], bytes[1]]
}

/// Apple 自动剪贴板消息。
fn auto_pasteboard(enabled: bool) -> [u8; 8] {
    [0x15, 0, 0, if enabled { 1 } else { 2 }, 0, 0, 0, 0]
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read, Write};

    use aes::Aes128;
    use aes::cipher::generic_array::GenericArray;
    use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
    use flate2::{Compression, write::ZlibEncoder};
    use mirrorage_protocol::media::protobuf::ProtoBuilder;
    use mirrorage_protocol::{
        AuthOutcome, ClientMessage, Credentials, Dialect, Encoding, HandshakeOutcome, Offer,
        OfferOptions, Opened, PixelFormat, ProtocolVersion, RecordKeys, RecordOpener, RecordSealer,
        SecurityType, ServerInfo,
    };
    use plist::{Dictionary, Value};

    use super::{AppleClient, SET_ENCRYPTION_READY};
    use crate::coord::MediaCoordinator;
    use crate::options::{SessionChoice, SessionOptions};

    struct MockStream {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl MockStream {
        fn new(input: Vec<u8>) -> Self {
            Self {
                input: Cursor::new(input),
                output: Vec::new(),
            }
        }
    }

    impl Read for MockStream {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buffer)
        }
    }

    impl Write for MockStream {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn info() -> ServerInfo {
        ServerInfo {
            version: ProtocolVersion::new(3, 889),
            dialect: Dialect::Apple,
            security_types: vec![SecurityType::APPLE_RSA],
            security_type: SecurityType::APPLE_RSA,
            name: "Mac".into(),
            width: 4,
            height: 2,
            pixel_format: PixelFormat::STANDARD_BGRA,
            flags: 0,
            commands: [0; 16],
            extended: true,
        }
    }

    fn rekey_blob(wrap: &[u8; 16], key: &[u8; 16], iv: &[u8; 16]) -> Vec<u8> {
        let cipher = Aes128::new(GenericArray::from_slice(wrap));
        let mut blob = vec![0_u8; 36];
        blob[3] = 1;
        let mut encrypted_key = *key;
        let mut encrypted_iv = *iv;
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut encrypted_key));
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut encrypted_iv));
        blob[4..20].copy_from_slice(&encrypted_key);
        blob[20..36].copy_from_slice(&encrypted_iv);
        blob
    }

    fn rekey_update(blob: &[u8]) -> Vec<u8> {
        let mut message = vec![0, 0, 0, 1];
        message.extend_from_slice(&[0; 8]);
        message.extend_from_slice(&1103_i32.to_be_bytes());
        message.extend_from_slice(blob);
        message
    }

    fn keys() -> (RecordKeys, [u8; 16], [u8; 16], [u8; 16]) {
        let wrap = [7_u8; 16];
        let key = [11_u8; 16];
        let iv = [13_u8; 16];
        (RecordKeys { key, iv }, wrap, key, iv)
    }

    fn input_with_bell() -> Vec<u8> {
        let (record_keys, wrap, key, iv) = keys();
        let blob = rekey_blob(&wrap, &key, &iv);
        let mut input = rekey_update(&blob);
        let mut server = RecordSealer::new(&record_keys);
        input.extend_from_slice(&server.seal(&[2]).expect("服务端记录"));
        input
    }

    fn media_payload(body: Vec<u8>) -> Vec<u8> {
        let mut payload = Vec::with_capacity(2 + body.len());
        payload.extend_from_slice(&(body.len() as u16).to_be_bytes());
        payload.extend_from_slice(&body);
        payload
    }

    fn ports_payload() -> Vec<u8> {
        let mut body = vec![0_u8; 26];
        body[0..2].copy_from_slice(&1_u16.to_be_bytes());
        body[8..10].copy_from_slice(&6000_u16.to_be_bytes());
        body[10..14].copy_from_slice(&1_u32.to_be_bytes());
        body[14..16].copy_from_slice(&6001_u16.to_be_bytes());
        body[16..20].copy_from_slice(&3_u32.to_be_bytes());
        body[20..22].copy_from_slice(&6002_u16.to_be_bytes());
        media_payload(body)
    }

    fn answer_payload() -> Vec<u8> {
        let video = ProtoBuilder::new()
            .uint(1, 0x1234)
            .uint(4, 1920)
            .uint(5, 1080)
            .uint(6, 1)
            .uint(7, 0);
        let blob = ProtoBuilder::new()
            .uint(1, 1)
            .message(5, &video)
            .into_bytes();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&blob).expect("zlib 写入");
        let compressed = encoder.finish().expect("zlib 结束");
        let mut dictionary = Dictionary::new();
        dictionary.insert(
            "avcMediaStreamNegotiatorMediaBlob".into(),
            Value::Data(compressed),
        );
        let mut plist_bytes = Vec::new();
        Value::Dictionary(dictionary)
            .to_writer_binary(&mut plist_bytes)
            .expect("plist");
        let mut body = vec![0_u8; 18];
        body[0..2].copy_from_slice(&2_u16.to_be_bytes());
        body[10..12].copy_from_slice(&(plist_bytes.len() as u16).to_be_bytes());
        body.extend_from_slice(&plist_bytes);
        media_payload(body)
    }

    fn media_update(payload: &[u8]) -> Vec<u8> {
        let mut message = vec![0, 0, 0, 1];
        message.extend_from_slice(&[0; 8]);
        message.extend_from_slice(&1010_i32.to_be_bytes());
        message.extend_from_slice(payload);
        message
    }

    fn input_with_media(reply: &[u8]) -> Vec<u8> {
        let (record_keys, wrap, key, iv) = keys();
        let blob = rekey_blob(&wrap, &key, &iv);
        let mut input = rekey_update(&blob);
        let mut server = RecordSealer::new(&record_keys);
        input.extend_from_slice(
            &server
                .seal(&media_update(&ports_payload()))
                .expect("端口记录"),
        );
        input.extend_from_slice(&server.seal(&media_update(reply)).expect("答复记录"));
        input
    }

    fn outcome(wrap: [u8; 16]) -> HandshakeOutcome {
        HandshakeOutcome {
            info: info(),
            auth: AuthOutcome {
                wrap_key: Some(wrap),
                server_fingerprint: None,
            },
        }
    }

    #[test]
    fn switches_to_records_and_reads_encrypted_bell() {
        let (_, wrap, key, _) = keys();
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut client =
            AppleClient::from_outcome(MockStream::new(input_with_bell()), outcome(wrap), &options)
                .expect("Apple 会话");
        assert_eq!(client.server_info().name, "Mac");
        assert_eq!(client.inpt_key(), key);
        assert_ne!(client.inpt_key(), wrap);
        let output = &client.reader.get_ref().output;
        assert_eq!(output[0], 0x21);
        assert!(output.ends_with(&SET_ENCRYPTION_READY));
        assert!(matches!(
            client.read_event().expect("加密响铃"),
            crate::SessionEvent::Bell
        ));
    }

    #[test]
    fn negotiates_media_ports_and_answer() {
        let (_, wrap, _, _) = keys();
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut client = AppleClient::from_outcome(
            MockStream::new(input_with_media(&answer_payload())),
            outcome(wrap),
            &options,
        )
        .expect("Apple 会话");
        let offer = Offer::new(OfferOptions::default()).expect("Offer");
        let mut coord = MediaCoordinator::new(offer, client.server_info(), false);
        let media = client.start_media_stream(&mut coord).expect("媒体协商");
        assert_eq!(media.ports.audio.port, 6000);
        assert_eq!(media.ports.video.port, 6001);
        assert!(media.ports.video.hdr);
        assert_eq!(media.ports.video2.port, 6002);
        assert_eq!(media.answer.ssrc, 0x1234);
        assert_eq!(media.answer.width, 1920);
        assert_eq!(media.answer.height, 1080);
        assert_eq!(media.answer.tiles_per_frame, 1);
        assert_eq!(media.answer.ltrp_enabled, Some(false));
        assert!(coord.active());
        assert!(coord.take_staged().is_empty());
    }

    /// 验证首次忙后的等待状态。
    #[test]
    fn strt_busy() {
        let (_, wrap, _, _) = keys();
        let mut connect = outcome(wrap);
        connect.info.commands[4] = 8;
        let mut reply = vec![0; 16];
        reply[1] = 3;
        reply[11] = 1;
        reply[15] = 1;
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut client = AppleClient::from_outcome(
            MockStream::new(input_with_media(&media_payload(reply))),
            connect,
            &options,
        )
        .unwrap();
        let offer = Offer::new(OfferOptions::default()).unwrap();
        let mut coord = MediaCoordinator::new(offer, client.server_info(), false);
        assert!(matches!(
            client.start_media_stream(&mut coord),
            Err(crate::SessionError::MediaRejected(error)) if (error.kind, error.sub_code) == (1, 1)
        ));
        assert!(coord.is_busy());
    }

    /// 启动阶段写出：SetEncodings → Offer（Ports 之后），随后答复复位。
    #[test]
    fn media_start_writes_encodings_then_offer() {
        let (record_keys, wrap, _, _) = keys();
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut client = AppleClient::from_outcome(
            MockStream::new(input_with_media(&answer_payload())),
            outcome(wrap),
            &options,
        )
        .expect("Apple 会话");
        let before = client.reader.get_ref().output.len();
        let offer = Offer::new(OfferOptions::default()).expect("Offer");
        let mut coord = MediaCoordinator::new(offer, client.server_info(), false);
        client.start_media_stream(&mut coord).expect("媒体协商");
        let record = client.reader.get_ref().output[before..].to_vec();
        let mut opener = RecordOpener::new(&record_keys);
        let mut cursor = Cursor::new(record.as_slice());
        let mut bodies = Vec::new();
        while let Ok(opened) = opener.read(&mut cursor) {
            match opened {
                Opened::Message(body) => bodies.push(body.to_vec()),
                Opened::BadMac => panic!("MAC 不匹配"),
            }
        }
        assert!(bodies.len() >= 2);
        assert_eq!(bodies[0][0], 2, "首条应为 SetEncodings");
        assert_eq!(
            i32::from_be_bytes([bodies[0][4], bodies[0][5], bodies[0][6], bodies[0][7]]),
            Encoding::MEDIA_STREAM.0,
            "媒体编码应排首位"
        );
        assert!(
            bodies[1..].iter().any(|body| body[0] == 0x1c),
            "Ports 之后应发送 Offer"
        );
    }

    #[test]
    fn encrypted_input_commands_round_trip() {
        let (record_keys, wrap, _, _) = keys();
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut client =
            AppleClient::from_outcome(MockStream::new(input_with_bell()), outcome(wrap), &options)
                .expect("Apple 会话");
        let before = client.reader.get_ref().output.len();
        client.send_key(true, 0xff1b).expect("加密按键");
        let record = &client.reader.get_ref().output[before..];
        let mut opener = RecordOpener::new(&record_keys);
        let mut cursor = Cursor::new(record);
        match opener.read(&mut cursor).expect("拆包") {
            Opened::Message(body) => assert_eq!(body, [4, 1, 0, 0, 0, 0, 0xff, 0x1b]),
            Opened::BadMac => panic!("MAC 不匹配"),
        }
    }

    #[test]
    fn rejects_standard_dialect_and_missing_wrap_key() {
        let options = SessionOptions {
            host: "test".into(),
            ..SessionOptions::default()
        };
        let mut standard = info();
        standard.dialect = Dialect::Standard;
        let error = AppleClient::from_outcome(
            MockStream::new(Vec::new()),
            HandshakeOutcome {
                info: standard,
                auth: AuthOutcome {
                    wrap_key: Some([1; 16]),
                    server_fingerprint: None,
                },
            },
            &options,
        );
        let error = match error {
            Ok(_) => panic!("标准方言应拒绝"),
            Err(error) => error,
        };
        assert!(matches!(error, crate::SessionError::Unsupported(_)));

        let error = AppleClient::from_outcome(
            MockStream::new(Vec::new()),
            HandshakeOutcome {
                info: info(),
                auth: AuthOutcome::none(),
            },
            &options,
        );
        let error = match error {
            Ok(_) => panic!("缺少包装密钥应拒绝"),
            Err(error) => error,
        };
        assert!(matches!(error, crate::SessionError::Unsupported(_)));
    }

    #[test]
    fn viewer_info_and_message_helpers_have_expected_shape() {
        assert_eq!(super::viewer_info().len(), 66);
        assert_eq!(super::set_mode(1), [0x0a, 0, 0, 1]);
        assert_eq!(super::auto_pasteboard(true), [0x15, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(
            ClientMessage::FramebufferUpdateRequest {
                incremental: false,
                x: 0,
                y: 0,
                width: 4,
                height: 2,
            }
            .to_bytes()
            .expect("请求"),
            [3, 0, 0, 0, 0, 0, 0, 4, 0, 2]
        );
    }

    /// 构建会话选择提示；长度字段为总长减 2。
    fn session_prompt(flags: u32, console: &str) -> Vec<u8> {
        let mut prompt = vec![0, 0, 0, 0];
        prompt.extend_from_slice(&flags.to_be_bytes());
        prompt.extend_from_slice(&0_u32.to_be_bytes());
        prompt.extend_from_slice(console.as_bytes());
        prompt.push(0);
        let length = (prompt.len() - 2) as u16;
        prompt[..2].copy_from_slice(&length.to_be_bytes());
        prompt
    }

    /// 分享控制台会话响应。
    #[test]
    fn selects_share_console_session() {
        let mut input = session_prompt(2, "alice");
        input.extend_from_slice(&80_u16.to_be_bytes());
        input.extend_from_slice(&[0_u8; 80]);
        let mut stream = MockStream::new(input);
        let options = SessionOptions {
            client_name: "viewer".into(),
            ..SessionOptions::default()
        };
        super::select_session(&mut stream, &[0x11; 16], &options).expect("select");
        let output = stream.output;
        assert_eq!(u16::from_be_bytes([output[0], output[1]]), 72);
        assert_eq!(u16::from_be_bytes([output[2], output[3]]), 1);
        assert_eq!(output[8], 1);
        assert_eq!(&output[10..16], b"viewer");
    }

    /// 独立会话响应中的加密凭据。
    #[test]
    fn selects_own_session_with_credentials() {
        let mut input = session_prompt(4, "bob");
        input.extend_from_slice(&80_u16.to_be_bytes());
        input.extend_from_slice(&[0_u8; 80]);
        let mut stream = MockStream::new(input);
        let options = SessionOptions {
            credentials: Credentials::new("user", "pass"),
            client_name: "v".into(),
            session_choice: SessionChoice::OwnSession,
            ..SessionOptions::default()
        };
        super::select_session(&mut stream, &[0x22; 16], &options).expect("select");
        let output = stream.output;
        assert_eq!(u16::from_be_bytes([output[0], output[1]]), 200);
        let body = &output[2..];
        assert_eq!(u16::from_be_bytes([body[0], body[1]]), 2);
        assert_eq!(body[6], 2);
        let mut credentials = body[0x48..0x48 + 128].to_vec();
        let cipher = Aes128::new_from_slice(&[0x22; 16]).expect("cipher");
        for block in credentials.as_chunks_mut::<16>().0 {
            cipher.decrypt_block(GenericArray::from_mut_slice(&mut block[..]));
        }
        assert_eq!(&credentials[..4], b"user");
        assert_eq!(&credentials[64..68], b"pass");
    }
}
