//! Apple 媒体状态机协调。

use std::time::Instant;

use mirrorage_protocol::{
    Accessibility, Answer, ClientMessage, DisplayLayout, Encoding, MediaReply, Offer, Ports,
    ServerError, ServerInfo, VirtualDisplay, auto_pasteboard, virtual_display_message,
};

use crate::error::{Result, SessionError};
use crate::media::MediaSession;

use crate::peer::{self, PeerAction, PeerReply};

/// 媒体状态机输出。
#[derive(Debug, Clone, PartialEq)]
pub enum CoordCmd {
    /// 发送一条加密客户端消息。
    Send(Vec<u8>),
    /// 同一端口重启媒体流。
    ReusePorts(Ports),
    /// 媒体答复已到达。
    Answer(Answer),
    /// 媒体流终止（服务器拒绝或不可恢复）。
    Abort(String),
}

/// 媒体会话状态。
#[derive(Debug, Default)]
struct MediaState {
    ports_seen: bool,
    starting: bool,
    reconfiguring: bool,
    unanswered: bool,
    reoffer: bool,
    ports: Option<Ports>,
    ports_payload: Vec<u8>,
    video_arrived: bool,
    busy: bool,
}

/// 服务器忙判定。
fn busy(error: &ServerError) -> bool {
    (error.kind, error.sub_code) == (1, 1)
}

/// 媒体协调器。
pub struct MediaCoordinator {
    offer: Offer,
    media_stream: bool,
    state: Option<MediaState>,
    held_display: Option<Vec<u8>>,
    held_selection: Option<Vec<u8>>,
    layout: Option<DisplayLayout>,
    virtual_display: Option<VirtualDisplay>,
    accepts_arm: bool,
    accepts_peer: bool,
    shared_clipboard: bool,
    peer: peer::PeerState,
    peer_seq: u32,
    peer_ids: Vec<u32>,
    peer_clock: Instant,
    peer_querying: bool,
    peer_take_at: Option<u64>,
    held_query: Option<u32>,
    last_ports: Option<Ports>,
    answer: Option<Answer>,
    snapshot: Option<MediaSession>,
    waiting_peer: bool,
    size: (u16, u16),
    pending: std::collections::VecDeque<CoordCmd>,
}

impl MediaCoordinator {
    /// 按服务器能力与选项创建协调器。
    pub fn new(offer: Offer, info: &ServerInfo, shared_clipboard: bool) -> Self {
        let peer_seq = offer.video_ssrc();
        Self {
            offer,
            media_stream: false,
            state: None,
            held_display: None,
            held_selection: None,
            layout: None,
            virtual_display: None,
            accepts_arm: info.accepts(0x09),
            accepts_peer: info.accepts(0x24),
            shared_clipboard,
            peer: peer::PeerState::default(),
            peer_seq,
            peer_ids: Vec::new(),
            peer_clock: Instant::now(),
            peer_querying: false,
            peer_take_at: None,
            held_query: None,
            last_ports: None,
            answer: None,
            snapshot: None,
            waiting_peer: false,
            size: (
                u16::try_from(info.width).unwrap_or(u16::MAX),
                u16::try_from(info.height).unwrap_or(u16::MAX),
            ),
            pending: std::collections::VecDeque::new(),
        }
    }

    /// 请求虚拟显示器。
    pub fn set_virtual_display(&mut self, display: VirtualDisplay) -> Result<()> {
        let message = virtual_display_message(&display)
            .map_err(|error| SessionError::InvalidOptions(error.to_string()))?;
        self.virtual_display = Some(display);
        self.stage_display(message, false)
    }

    /// 选择显示器。
    pub fn select_display(&mut self, id: u32) -> Result<()> {
        let mut message = vec![0x0d, u8::from(id == 0), 0, 0];
        message.extend_from_slice(&id.to_be_bytes());
        self.stage_display(message, true)
    }

    /// 获取下一个显示器 ID。
    pub fn nxt_dspl(&self) -> Option<u32> {
        let layout = self.layout.as_ref()?;
        if layout.displays.len() < 2 {
            return None;
        }
        let index = layout
            .displays
            .iter()
            .position(|display| display.id == layout.current);
        Some(
            layout
                .displays
                .get(index.map_or(0, |index| index + 1))
                .map_or(0, |display| display.id),
        )
    }

    /// 媒体已协商。
    pub const fn active(&self) -> bool {
        self.state.is_some()
    }

    /// 记录协商结果。
    pub fn set_session(&mut self, value: MediaSession) {
        self.snapshot = Some(value);
    }

    /// 重建用的协商结果。
    pub fn session(&self) -> Option<MediaSession> {
        self.snapshot.clone().map(|mut value| {
            value.offer = self.offer.clone();
            value
        })
    }

    /// 当前 Offer（兼容回退后会被替换）。
    pub const fn offer(&self) -> &Offer {
        &self.offer
    }

    /// 取出待发送命令。
    pub fn take_staged(&mut self) -> Vec<CoordCmd> {
        self.pending.drain(..).collect()
    }

    /// 启动媒体协商。
    pub fn start(&mut self) -> Vec<CoordCmd> {
        self.media_stream = true;
        self.state = Some(MediaState {
            starting: true,
            ..MediaState::default()
        });
        self.peer_clock = Instant::now();
        self.peer_querying = false;
        self.peer_take_at = None;
        let mut cmds = Vec::new();
        if self.accepts_peer {
            let id = self.next_peer();
            self.peer.start(id);
            if let Ok(bytes) = peer::encode_message(PeerAction::Query, id, 0) {
                self.peer_querying = true;
                cmds.push(CoordCmd::Send(bytes));
            }
        }
        cmds.push(CoordCmd::Send(self.encodings_message()));
        cmds
    }

    /// 读取协商计时。
    pub fn peer_ms(&self) -> u64 {
        self.peer_clock.elapsed().as_millis() as u64
    }

    /// 分配协商编号。
    fn next_peer(&mut self) -> u32 {
        self.peer_seq = self.peer_seq.wrapping_add(1).max(1);
        self.peer_ids.push(self.peer_seq);
        self.peer_seq
    }

    /// 回复占用。
    fn answer_query(&mut self) -> Vec<CoordCmd> {
        let Some(query) = self.held_query.take() else {
            return Vec::new();
        };
        let id = self.next_peer();
        match peer::encode_message(PeerAction::Occupied, id, query) {
            Ok(bytes) => vec![CoordCmd::Send(bytes)],
            Err(error) => vec![CoordCmd::Abort(error.to_string())],
        }
    }

    /// 处理一个会话事件。
    pub fn drive_event(
        &mut self,
        event: &crate::SessionEvent,
        now_ms: u64,
    ) -> Result<Vec<CoordCmd>> {
        match event {
            crate::SessionEvent::MediaReply(reply, raw) => self.on_reply(reply, raw),
            crate::SessionEvent::DisplayLayout(layout) => self.on_layout(layout),
            crate::SessionEvent::AppleStatus(code) => self.on_status(*code),
            crate::SessionEvent::Accessibility(message) => self.on_access(message, now_ms),
            crate::SessionEvent::Watch => {
                self.pending
                    .push_back(CoordCmd::Send(auto_pasteboard(true).to_vec()));
                Ok(Vec::new())
            }
            crate::SessionEvent::Framebuffer(update) => {
                if let Some(size) = update.resized {
                    self.size = (
                        u16::try_from(size.0).unwrap_or(u16::MAX),
                        u16::try_from(size.1).unwrap_or(u16::MAX),
                    );
                }
                Ok(Vec::new())
            }
            crate::SessionEvent::FramePixels { width, height, .. } => {
                self.size = (
                    u16::try_from(*width).unwrap_or(u16::MAX),
                    u16::try_from(*height).unwrap_or(u16::MAX),
                );
                Ok(Vec::new())
            }
            _ => {
                let _ = now_ms;
                Ok(Vec::new())
            }
        }
    }

    /// 处理协商消息。
    fn on_access(&mut self, message: &Accessibility, now_ms: u64) -> Result<Vec<CoordCmd>> {
        if self.peer_ids.contains(&message.reply_to) {
            return Ok(Vec::new());
        }
        let Some(decoded) = peer::decode_message(message) else {
            return Ok(Vec::new());
        };
        let running = self.state.as_ref().is_some_and(|state| state.video_arrived);
        let mut cmds = Vec::new();
        match self.peer.apply(&decoded) {
            Some(PeerReply::Occupied(_)) if running => self.held_query = Some(message.reply_to),
            Some(PeerReply::Release) if running => self.release_peer(message.reply_to),
            None if decoded.action == PeerAction::Occupied
                && self.peer_querying
                && self.peer.occupied() =>
            {
                if let Some(cmd) = self.begin_takeover(now_ms) {
                    cmds.push(cmd);
                }
            }
            _ => {}
        }
        Ok(cmds)
    }

    /// 发送接管请求。
    fn begin_takeover(&mut self, now_ms: u64) -> Option<CoordCmd> {
        if self.peer.takeover() != 0 {
            return None;
        }
        let id = self.next_peer();
        self.peer.begin(id);
        let bytes = peer::encode_message(PeerAction::TakeOver, id, 0).ok()?;
        self.peer_take_at = Some(now_ms);
        mirrorage_core::loc!(
            eprintln,
            "媒体占用: 请求接管",
            "Media busy: requesting control"
        );
        Some(CoordCmd::Send(bytes))
    }

    /// 答复被他人接管的释放。
    fn release_peer(&mut self, target: u32) {
        let id = self.next_peer();
        if let Ok(bytes) = peer::encode_message(PeerAction::Released, id, target) {
            self.pending.push_back(CoordCmd::Send(bytes));
        }
        self.pending.push_back(CoordCmd::Abort(
            mirrorage_core::locale::tr("他人接管", "Another user took control").into(),
        ));
    }

    /// 发送已暂存的占用答复。
    pub fn flush_query(&mut self) -> Vec<CoordCmd> {
        self.answer_query()
    }

    /// 输入坐标按缩放反算。
    pub fn map_input(point: (i32, i32), scale: f64) -> (i32, i32) {
        if scale == 1.0 || !scale.is_finite() || scale <= 0.0 {
            return point;
        }
        let convert = |value: i32| (f64::from(value) / scale).round() as i32;
        (convert(point.0), convert(point.1))
    }

    /// 当前布局缩放。
    pub fn input_scale(&self) -> f64 {
        self.layout.as_ref().map_or(1.0, DisplayLayout::scale)
    }

    /// 处理媒体停止。
    pub fn on_stopped(&mut self, error: Option<String>, _now_ms: u64) -> Vec<CoordCmd> {
        let previous = self.state.take();
        let mut cmds = Vec::new();
        if previous.as_ref().is_some_and(|state| state.busy) {
            self.waiting_peer = self.peer_querying;
            self.media_stream = false;
            self.snapshot = None;
            self.release_held(&mut cmds);
            cmds.push(CoordCmd::Send(self.encodings_message()));
            if self.waiting_peer {
                mirrorage_core::loc!(
                    eprintln,
                    "媒体忙: 等待占用方释放",
                    "Media busy: waiting for current owner to release"
                );
            }
            return cmds;
        }
        let blocked = previous.as_ref().is_some_and(|state| state.video_arrived);
        if let Some(reason) = error
            && !blocked
            && let Some(ports) = previous.as_ref().and_then(|state| state.ports)
            && let Some(fallback) = self.offer.legacy_fallback().ok().flatten()
        {
            // 兼容回退：沿用旧端口与载荷，以 RemoteDesktop 模式重发 Offer。
            self.offer = fallback;
            let mut state = MediaState {
                ports_seen: true,
                unanswered: true,
                ports: Some(ports),
                starting: true,
                ..MediaState::default()
            };
            state.ports_payload = previous
                .as_ref()
                .map(|previous| previous.ports_payload.clone())
                .unwrap_or_default();
            mirrorage_core::loc!(
                eprintln,
                "媒体失败: {reason}；以兼容 Offer 重试",
                "Media failed: {reason}; retrying with compatible offer"
            );
            self.state = Some(state);
            cmds.push(CoordCmd::Send(self.encodings_message()));
            cmds.extend(self.reoffer_message());
            return cmds;
        }
        self.release_held(&mut cmds);
        cmds.push(CoordCmd::Send(self.encodings_message()));
        cmds
    }

    /// 忙等待超时后重试。
    pub fn retry_if_elapsed(&mut self, now_ms: u64) -> Vec<CoordCmd> {
        if !self.waiting_peer {
            return Vec::new();
        }
        if let Some(sent) = self.peer_take_at {
            if self.peer.released()
                || now_ms.saturating_sub(sent) >= peer::TAKEOVER_TIMEOUT.as_millis() as u64
            {
                mirrorage_core::loc!(eprintln, "媒体占用: 重新协商", "Media busy: renegotiating");
                return self.retry_when_free();
            }
        } else if now_ms >= peer::QUERY_TIMEOUT.as_millis() as u64 {
            self.waiting_peer = false;
            self.peer_querying = false;
            mirrorage_core::loc!(
                eprintln,
                "媒体占用: 查询超时",
                "Media busy: query timed out"
            );
        }
        Vec::new()
    }

    /// 重试媒体协商。
    fn retry_when_free(&mut self) -> Vec<CoordCmd> {
        self.waiting_peer = false;
        self.peer_querying = false;
        self.media_stream = true;
        self.state = Some(MediaState {
            starting: true,
            ..MediaState::default()
        });
        vec![CoordCmd::Send(self.encodings_message())]
    }

    /// 是否在等待占用方释放。
    pub fn is_busy(&self) -> bool {
        self.waiting_peer
    }

    /// 静默重启。
    pub fn reconfigure(&mut self) -> bool {
        if let Some(display) = self.virtual_display {
            let Ok(message) = virtual_display_message(&display) else {
                return false;
            };
            if let Some(state) = self.state.as_mut() {
                state.reconfiguring = true;
            }
            self.pending.push_back(CoordCmd::Send(message));
            return true;
        }
        let Some(state) = self.state.as_mut() else {
            return false;
        };
        let Some(ports) = state.ports else {
            return false;
        };
        state.starting = true;
        state.unanswered = true;
        self.pending.push_back(CoordCmd::ReusePorts(ports));
        let mut cmds = self.reoffer_message();
        self.pending.extend(cmds.drain(..));
        true
    }

    /// 处理媒体回复。
    fn on_reply(&mut self, reply: &MediaReply, raw: &[u8]) -> Result<Vec<CoordCmd>> {
        if !self.media_stream {
            return Ok(Vec::new());
        }
        let mut cmds = Vec::new();
        match reply {
            MediaReply::Ports(ports) => {
                let Some(state) = self.state.as_mut() else {
                    return Ok(cmds);
                };
                state.ports_seen = true;
                state.reconfiguring = false;
                if state.unanswered {
                    if state.ports_payload != raw {
                        state.reoffer = true;
                    }
                } else {
                    state.unanswered = true;
                    state.ports = Some(*ports);
                    self.last_ports = Some(*ports);
                    state.ports_payload.clear();
                    state.ports_payload.extend_from_slice(raw);
                    cmds.extend(self.reoffer_message());
                }
            }
            MediaReply::Answer(answer) => {
                let Some(state) = self.state.as_mut() else {
                    return Ok(cmds);
                };
                if !state.ports_seen {
                    return Ok(cmds);
                }
                state.starting = false;
                state.unanswered = false;
                if state.reoffer {
                    state.reoffer = false;
                    state.unanswered = true;
                    cmds.extend(self.reoffer_message());
                } else {
                    if let Some(ports) = state.ports {
                        cmds.push(CoordCmd::ReusePorts(ports));
                        self.set_session(MediaSession {
                            ports,
                            answer: answer.clone(),
                            offer: self.offer.clone(),
                        });
                    }
                    self.answer = Some(answer.clone());
                    cmds.push(CoordCmd::Answer(answer.clone()));
                    self.release_held(&mut cmds);
                }
            }
            MediaReply::Error(error) => {
                // 由停止回调决定是否回退。
                if let Some(state) = self.state.as_mut() {
                    state.busy = busy(error);
                }
                cmds.push(CoordCmd::Abort(error.to_string()));
            }
        }
        Ok(cmds)
    }

    /// 记录视频到达。
    pub fn note_video(&mut self) {
        if let Some(state) = self.state.as_mut() {
            state.video_arrived = true;
        }
    }

    /// 处理显示器布局。
    fn on_layout(&mut self, layout: &DisplayLayout) -> Result<Vec<CoordCmd>> {
        self.layout = Some(layout.clone());
        let mut cmds = Vec::new();
        if self.shared_clipboard {
            cmds.push(CoordCmd::Send(auto_pasteboard(true).to_vec()));
        }
        cmds.extend(self.rearm());
        Ok(cmds)
    }

    /// 处理显示器睡眠与唤醒。
    fn on_status(&mut self, code: u16) -> Result<Vec<CoordCmd>> {
        const SESSION_ENDING: u16 = 1;
        const WATCH: u16 = 3;
        const DISPLAYS_WAKE: u16 = 6;
        if !self.active() {
            return Ok(Vec::new());
        }
        if code == WATCH && self.shared_clipboard {
            return Ok(vec![CoordCmd::Send(auto_pasteboard(true).to_vec())]);
        }
        if code == SESSION_ENDING {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr("远端会话已结束", "Remote session ended").into(),
            ));
        }
        if code == DISPLAYS_WAKE {
            let Some(display) = self.virtual_display else {
                return Ok(Vec::new());
            };
            let message = virtual_display_message(&display)
                .map_err(|error| SessionError::InvalidOptions(error.to_string()))?;
            if let Some(state) = self.state.as_mut() {
                state.reconfiguring = true;
            }
            return Ok(vec![CoordCmd::Send(message)]);
        }
        Ok(Vec::new())
    }

    /// 暂存显示器变更。
    fn stage_display(&mut self, message: Vec<u8>, selection: bool) -> Result<()> {
        if self.holds_changes() {
            if selection {
                self.held_selection = Some(message);
            } else {
                self.held_display = Some(message);
            }
            return Ok(());
        }
        if !selection && let Some(state) = self.state.as_mut() {
            state.reconfiguring = true;
        }
        self.pending.push_back(CoordCmd::Send(message));
        Ok(())
    }

    /// 协商期间暂存判定。
    fn holds_changes(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.starting || state.reconfiguring || state.unanswered)
    }

    /// 释放暂存变更。
    fn release_held(&mut self, cmds: &mut Vec<CoordCmd>) {
        let held = self
            .held_display
            .take()
            .into_iter()
            .chain(self.held_selection.take());
        for message in held {
            if let Some(state) = self.state.as_mut() {
                state.reconfiguring = true;
            }
            cmds.push(CoordCmd::Send(message));
        }
    }

    /// 构建媒体 Offer。
    fn reoffer_message(&mut self) -> Vec<CoordCmd> {
        match self.offer.message() {
            Ok(message) => vec![CoordCmd::Send(message)],
            Err(error) => vec![CoordCmd::Abort(error.to_string())],
        }
    }

    /// 重置画面更新请求。
    fn rearm(&mut self) -> Vec<CoordCmd> {
        let (width, height) = if self.media_stream {
            (1_u16, 1_u16)
        } else {
            let (width, height) = self.layout.as_ref().map_or(self.size, |layout| {
                (layout.framebuffer_width, layout.framebuffer_height)
            });
            (width.max(1), height.max(1))
        };
        let mut cmds = Vec::new();
        let mut request = Vec::with_capacity(10);
        let _ = ClientMessage::FramebufferUpdateRequest {
            incremental: self.media_stream,
            x: 0,
            y: 0,
            width,
            height,
        }
        .write_to(&mut request);
        cmds.push(CoordCmd::Send(request));
        if self.accepts_arm {
            let mut arm = Vec::with_capacity(16);
            arm.extend_from_slice(&[0x09, 0]);
            arm.extend_from_slice(&1_u16.to_be_bytes());
            arm.extend_from_slice(&u32::MAX.to_be_bytes());
            arm.extend_from_slice(&0_u16.to_be_bytes());
            arm.extend_from_slice(&0_u16.to_be_bytes());
            arm.extend_from_slice(&width.to_be_bytes());
            arm.extend_from_slice(&height.to_be_bytes());
            cmds.push(CoordCmd::Send(arm));
        }
        cmds
    }

    /// 构建编码声明。
    fn encodings_message(&mut self) -> Vec<u8> {
        let mut encodings: Vec<Encoding> = mirrorage_protocol::SUPPORTED_ENCODINGS.to_vec();
        if self.media_stream {
            encodings.retain(|encoding| *encoding != Encoding::MEDIA_STREAM);
            encodings.insert(0, Encoding::MEDIA_STREAM);
        }
        let mut bytes = Vec::with_capacity(8 + encodings.len() * 4);
        let _ = ClientMessage::SetEncodings(&encodings).write_to(&mut bytes);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use mirrorage_protocol::{
        Answer, Dialect, MediaReply, Offer, OfferOptions, PixelFormat, ProtocolVersion,
        SecurityType, ServerInfo, VirtualDisplay, parse_reply,
    };

    use super::{CoordCmd, MediaCoordinator};
    use crate::event::SessionEvent;

    /// 最小服务器信息。
    fn info() -> ServerInfo {
        ServerInfo {
            version: ProtocolVersion::new(3, 889),
            dialect: Dialect::Apple,
            security_types: vec![SecurityType::APPLE_RSA],
            security_type: SecurityType::APPLE_RSA,
            name: "Mac".into(),
            width: 3840,
            height: 2880,
            pixel_format: PixelFormat::STANDARD_BGRA,
            flags: 0,
            commands: [0; 16],
            extended: true,
        }
    }

    /// 构造 Ports 回复。
    fn ports(video: u16) -> (MediaReply, Vec<u8>) {
        let mut body = vec![0_u8; 26];
        body[0..2].copy_from_slice(&1_u16.to_be_bytes());
        body[14..16].copy_from_slice(&video.to_be_bytes());
        body[16..20].copy_from_slice(&1_u32.to_be_bytes());
        let mut payload = Vec::new();
        payload.extend_from_slice(&(body.len() as u16).to_be_bytes());
        payload.extend_from_slice(&body);
        (parse_reply(&payload).expect("ports"), payload)
    }

    /// 构造 Answer 回复。
    fn answer() -> (MediaReply, Vec<u8>) {
        let mut body = vec![0_u8; 18];
        body[0..2].copy_from_slice(&2_u16.to_be_bytes());
        let mut payload = Vec::new();
        payload.extend_from_slice(&(body.len() as u16).to_be_bytes());
        payload.extend_from_slice(&body);
        (parse_reply(&payload).expect("answer"), payload)
    }

    /// 启动工具。
    fn started() -> MediaCoordinator {
        let offer = Offer::new(OfferOptions::default()).expect("offer");
        let mut info = info();
        info.commands[4] = 0x08;
        let mut coord = MediaCoordinator::new(offer, &info, false);
        let _ = coord.start();
        coord
    }

    /// 统计某类命令。
    fn sends(commands: &[CoordCmd]) -> usize {
        commands
            .iter()
            .filter(|command| matches!(command, CoordCmd::Send(_)))
            .count()
    }

    /// Ports → Offer → Answer → 端口复用 + 答复。
    #[test]
    fn ports_then_offer_then_answer() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, raw.clone()), 0)
            .expect("ports");
        assert_eq!(sends(&commands), 1, "应发送 Offer");
        let (reply, _) = answer();
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("answer");
        assert!(matches!(commands[0], CoordCmd::ReusePorts(_)));
        assert!(matches!(commands[1], CoordCmd::Answer(Answer { .. })));
    }

    /// 未答复期间端口变化 → 答复后重发 Offer。
    #[test]
    fn changed_ports_while_unanswered_reoffers() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let (reply, raw) = ports(6003);
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("重复端口");
        assert_eq!(sends(&commands), 0);
        let (reply, _) = answer();
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("answer");
        assert_eq!(sends(&commands), 1, "应重新发送 Offer");
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, CoordCmd::Answer(_)))
        );
    }

    /// 未答复期间显示器变更被扣住，答复后释放。
    #[test]
    fn display_change_held_until_answer() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        coord
            .set_virtual_display(VirtualDisplay::new(1280, 720, 1).expect("display"))
            .expect("0x1d");
        assert!(coord.take_staged().is_empty(), "答复前应扣住");
        let (reply, _) = answer();
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("answer");
        assert!(commands.iter().any(|command| matches!(
            command,
            CoordCmd::Send(bytes) if bytes.first() == Some(&0x1d)
        )));
    }

    /// 空闲时显示器变更立即发送。
    #[test]
    fn display_change_sent_when_idle() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let (reply, _) = answer();
        coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("answer");
        coord
            .set_virtual_display(VirtualDisplay::new(1920, 1200, 1).expect("display"))
            .expect("0x1d");
        let commands = coord.take_staged();
        assert!(matches!(&commands[0], CoordCmd::Send(bytes) if bytes[0] == 0x1d));
    }

    /// 唤醒状态重发 0x1d，睡眠状态不发送。
    #[test]
    fn wake_status_resends_display_configuration() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let (reply, _) = answer();
        coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("answer");
        coord
            .set_virtual_display(VirtualDisplay::new(1280, 720, 1).expect("display"))
            .expect("0x1d");
        coord.take_staged();
        let commands = coord
            .drive_event(&SessionEvent::AppleStatus(5), 0)
            .expect("睡眠");
        assert!(commands.is_empty());
        let commands = coord
            .drive_event(&SessionEvent::AppleStatus(6), 0)
            .expect("唤醒");
        assert!(matches!(commands[0], CoordCmd::Send(_)));
    }

    /// 服务器忙时终止当前流并进入重试。
    #[test]
    fn busy_error_retries() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let reply = MediaReply::Error(mirrorage_protocol::ServerError {
            kind: 1,
            sub_code: 1,
        });
        let commands = coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("错误");
        assert!(matches!(commands[0], CoordCmd::Abort(_)));
    }

    /// 非忙错误且未收到视频时触发兼容回退。
    #[test]
    fn non_busy_error_falls_back() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let reply = MediaReply::Error(mirrorage_protocol::ServerError {
            kind: 2,
            sub_code: 0,
        });
        coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("错误");
        let commands = coord.on_stopped(Some("服务器拒绝媒体流".into()), 0);
        assert!(commands.iter().any(
            |command| matches!(command, CoordCmd::Send(bytes) if bytes.first() == Some(&0x1c))
        ));
    }

    /// 未收到视频前的失败触发兼容回退 Offer。
    #[test]
    fn failure_before_video_falls_back() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let commands = coord.on_stopped(Some("媒体静默".into()), 0);
        assert!(commands.iter().any(
            |command| matches!(command, CoordCmd::Send(bytes) if bytes.first() == Some(&0x1c))
        ));
    }

    /// 构建占用协商事件。
    fn peer_evt(action: &str, id: u32, target: u32) -> SessionEvent {
        let target = target.to_string();
        SessionEvent::Accessibility(mirrorage_protocol::Accessibility {
            feature: 0,
            message: 0,
            reply_to: id,
            data: mirrorage_protocol::encode_dict(&[
                ("action", action),
                ("namespace", "io.nekohasekai.screensharing"),
                ("to", target.as_str()),
            ])
            .expect("字典"),
        })
    }

    /// 验证占用查询超时。
    #[test]
    fn busy_qry_tm() {
        let mut coord = started();
        let (reply, raw) = ports(6001);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 0)
            .expect("ports");
        let reply = MediaReply::Error(mirrorage_protocol::ServerError {
            kind: 1,
            sub_code: 1,
        });
        coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("忙");
        coord.on_stopped(Some("服务器拒绝媒体流".into()), 0);
        assert!(coord.retry_if_elapsed(999).is_empty());
        assert!(coord.is_busy());
        assert!(coord.retry_if_elapsed(1000).is_empty());
        assert!(!coord.is_busy());
        assert!(!coord.active());
    }

    /// 验证释放后的媒体协商。
    #[test]
    fn peer_rls_rtry() {
        let mut coord = started();
        let query = coord.peer_seq;
        let reply = MediaReply::Error(mirrorage_protocol::ServerError {
            kind: 1,
            sub_code: 1,
        });
        coord
            .drive_event(&SessionEvent::MediaReply(reply, Vec::new()), 0)
            .expect("忙");
        coord.on_stopped(Some("服务器拒绝媒体流".into()), 0);
        assert!(
            coord
                .drive_event(&peer_evt("occupied", 77, 0), 0)
                .unwrap()
                .is_empty()
        );
        let commands = coord
            .drive_event(&peer_evt("occupied", 77, query), 0)
            .expect("占用");
        assert!(
            matches!(commands.first(), Some(CoordCmd::Send(_))),
            "应发送接管消息"
        );
        let takeover = coord.peer.takeover();
        assert_ne!(takeover, 0);
        assert!(coord.retry_if_elapsed(1).is_empty());
        assert!(coord.session().is_none());
        coord
            .drive_event(&peer_evt("released", 78, takeover), 1)
            .unwrap();
        assert_eq!(sends(&coord.retry_if_elapsed(1)), 1);
        assert!(!coord.is_busy());
        let (reply, raw) = ports(6003);
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 2)
            .unwrap();
        let (reply, raw) = answer();
        coord
            .drive_event(&SessionEvent::MediaReply(reply, raw), 3)
            .unwrap();
        assert_eq!(coord.session().unwrap().ports.video.port, 6003);
    }

    /// 对端查询在占用时回复。
    #[test]
    fn answers_peer_query_when_active() {
        let mut coord = started();
        coord.note_video();
        let commands = coord
            .drive_event(&peer_evt("query", 42, 0), 0)
            .expect("协商");
        assert!(commands.is_empty());
        let commands = coord.flush_query();
        assert!(matches!(commands[0], CoordCmd::Send(_)));
    }

    /// 输入坐标按 scale 反算；scale=1 原样返回。
    #[test]
    fn maps_input_by_layout_scale() {
        use super::MediaCoordinator as Coord;
        assert_eq!(Coord::map_input((100, 50), 1.0), (100, 50));
        assert_eq!(Coord::map_input((100, 50), 0.5), (200, 100));
        assert_eq!(Coord::map_input((100, 50), f64::NAN), (100, 50));
        assert_eq!(Coord::map_input((100, 50), 0.0), (100, 50));
    }

    /// 验证显示器轮换。
    #[test]
    fn dspl_cycle() {
        use mirrorage_protocol::{Display, DisplayLayout, DisplayRect};

        let mut coord =
            MediaCoordinator::new(Offer::new(OfferOptions::default()).unwrap(), &info(), false);
        assert_eq!(coord.nxt_dspl(), None);
        let rect = DisplayRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let mut layout = DisplayLayout {
            version: 1,
            desktop_width: 3840,
            desktop_height: 1080,
            framebuffer_width: 3840,
            framebuffer_height: 1080,
            current: u32::MAX,
            session_state: 0,
            displays: [76, 1]
                .into_iter()
                .map(|id| Display {
                    id,
                    density: 1.0,
                    scale: 1.0,
                    logical: rect,
                    backing: rect,
                    flags: 0,
                })
                .collect(),
        };
        for (current, next) in [(u32::MAX, 76), (76, 1), (1, 0)] {
            layout.current = current;
            let commands = coord.on_layout(&layout).unwrap();
            assert_eq!(
                commands.first(),
                Some(&CoordCmd::Send(vec![3, 0, 0, 0, 0, 0, 0x0f, 0, 4, 0x38]))
            );
            assert_eq!(coord.nxt_dspl(), Some(next));
        }
        layout.displays.pop();
        coord.on_layout(&layout).unwrap();
        assert_eq!(coord.nxt_dspl(), None);
    }
}
