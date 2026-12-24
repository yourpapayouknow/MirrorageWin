//! 已协商的 Apple 媒体流与 UDP 接收。

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use mirrorage_media::audio::AudioPacket;
use mirrorage_media::{
    HevcAssembler, RateFeedback, ReceptionStats, SrtcpReceiver, SrtcpSender, SrtpReceiver,
    VideoEvent, is_rtcp, receiver_report, sender_reports,
};
use mirrorage_protocol::{Answer, Offer, Ports};

use crate::audio::AudioLeg;
use crate::error::{Result, SessionError};

const VIDEO_CLOCK_RATE: u32 = 24_000;

/// 跨线程唤醒主循环的回调。
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// 有界事件队列与唤醒。
struct MediaEmitter {
    sender: Sender<MediaEvent>,
    discard: Receiver<MediaEvent>,
    wake: Option<Wake>,
}

impl MediaEmitter {
    /// 非阻塞发送；队列满时丢最旧一帧后重发。
    fn try_emit(&self, event: MediaEvent) -> std::result::Result<(), Box<MediaEvent>> {
        let mut event = event;
        loop {
            match self.sender.try_send(event) {
                Ok(()) => {
                    if let Some(wake) = &self.wake {
                        wake();
                    }
                    return Ok(());
                }
                Err(TrySendError::Full(returned)) => {
                    // 丢最旧的普通帧腾位；同步帧不可丢，否则后续无法解码
                    match self.discard.try_recv() {
                        Ok(MediaEvent::Video(VideoEvent::AccessUnit(unit))) if !unit.sync => {
                            event = returned;
                        }
                        Ok(MediaEvent::Video(VideoEvent::Format(_)))
                        | Ok(MediaEvent::Stats(_))
                        | Ok(MediaEvent::Restart) => {
                            event = returned;
                        }
                        _ => return Err(Box::new(returned)),
                    }
                }
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
    }

    /// 清空积压事件并返回丢弃数量。
    fn discard_pending(&self) -> usize {
        let mut count = 0;
        while self.discard.try_recv().is_ok() {
            count += 1;
        }
        count
    }

    /// 必须送达的控制事件；队列满时先清空积压。
    fn emit_control(&self, mut event: MediaEvent) {
        loop {
            match self.sender.try_send(event) {
                Ok(()) => {
                    if let Some(wake) = &self.wake {
                        wake();
                    }
                    return;
                }
                Err(TrySendError::Full(returned)) => {
                    self.discard_pending();
                    event = returned;
                }
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

/// 媒体流事件。
#[derive(Debug, Clone)]
pub enum MediaEvent {
    /// 视频格式或访问单元。
    Video(VideoEvent),
    /// 低频接收统计。
    Stats(MediaStats),
    /// 请求重下发显示器配置。
    Restart,
    /// 接收线程退出；`Some` 为错误。
    Stopped(Option<String>),
}

/// 静默判定阈值（毫秒）。
const IDLE_LIMIT_MS: u64 = 3000;
/// 静默重启次数上限。
const IDLE_RETRIES: u8 = 2;

/// 空闲状态快照。
#[derive(Debug, Clone, Copy, Default)]
struct IdleState {
    /// 答复到达时刻。
    answered_at: Option<u64>,
    /// 发送被拒时刻。
    refused_at: Option<u64>,
    /// 重启次数。
    restarts: u8,
    /// 收到过视频包。
    heard: bool,
    /// 等待服务器重启。
    restart_expected: bool,
    /// 显示器睡眠。
    asleep: bool,
}

/// 空闲判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAction {
    /// 继续接收。
    Continue,
    /// 请求重下发。
    Restart,
    /// 停止流。
    Silent,
}

/// 判定空闲动作。
fn idle_chk(idle: IdleState, now: u64) -> IdleAction {
    let silent = idle
        .refused_at
        .is_some_and(|at| now.saturating_sub(at) > IDLE_LIMIT_MS);
    let unheard = !idle.heard
        && !idle.restart_expected
        && !idle.asleep
        && idle
            .answered_at
            .is_some_and(|at| now.saturating_sub(at) > IDLE_LIMIT_MS);
    if silent {
        return IdleAction::Silent;
    }
    if unheard && idle.restarts >= IDLE_RETRIES {
        return IdleAction::Silent;
    }
    if unheard {
        IdleAction::Restart
    } else {
        IdleAction::Continue
    }
}

/// 媒体流共享控制。
#[derive(Default)]
pub struct MediaControl {
    restart_expected: AtomicBool,
    asleep: AtomicBool,
}

impl MediaControl {
    /// 标记等待重启。
    pub fn expect_restart(&self) {
        self.restart_expected.store(true, Ordering::Relaxed);
    }

    /// 设置显示器睡眠。
    pub fn set_asleep(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::Relaxed);
    }
}

/// 接收线程控制消息。
enum StreamCommand {
    /// 答复到达。
    Answer(Answer),
    /// 同一端口重启，复位接收状态。
    Reuse,
    /// 服务器拒绝。
    Error(String),
    /// 退出。
    Stop,
}

/// 低频接收统计快照。
#[derive(Debug, Clone, Copy, Default)]
pub struct MediaStats {
    /// 已接收 RTP 包。
    pub received: u32,
    /// 已接收视频 RTP 负载字节数。
    pub video_bytes: u64,
    /// 累计丢包；负值表示重复包。
    pub lost: i64,
    /// 损坏访问单元。
    pub damaged: u64,
    /// 同步访问单元。
    pub sync: u64,
    /// 已发送 FIR。
    pub fir: u64,
    /// 已发送 RCTL。
    pub rctl: u64,
    /// 事件队列溢出次数。
    pub overflows: u64,
    /// 关键帧往返时延。
    pub rtt_ms: Option<u64>,
}

/// 媒体协商结果。
#[derive(Clone)]
pub struct MediaSession {
    /// 服务器分配的 UDP 端口。
    pub ports: Ports,
    /// 编码画布与 SSRC。
    pub answer: Answer,
    /// 本地 Offer 材料。
    pub offer: Offer,
}

/// 运行中的 UDP 媒体接收流。
pub struct MediaStream {
    events: Receiver<MediaEvent>,
    commands: Sender<StreamCommand>,
    control: Arc<MediaControl>,
    thread: Option<JoinHandle<()>>,
    audio: Option<AudioLeg>,
    local_port: u16,
    audio_port: u16,
}

impl MediaStream {
    /// 绑定协商端口并启动接收线程。
    pub fn start(
        session: MediaSession,
        local_ip: IpAddr,
        remote_ip: IpAddr,
        wake: Option<Wake>,
        audio_out: Option<Sender<AudioPacket>>,
    ) -> Result<Self> {
        if !session.ports.video.enabled || session.ports.video.port == 0 {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr("视频端口未启用", "Video port not enabled").into(),
            ));
        }
        let port = session.ports.video.port;
        let key = *session.offer.video_receive();
        let send_key = *session.offer.video_send();
        let video_ssrc = session.offer.video_ssrc();
        let ssrc = session.answer.ssrc;
        let height = session.answer.height;
        let requested_bands = session.offer.band_cnt();
        let bands = slct_bands(requested_bands, session.answer.tiles_per_frame);
        if bands > 1 && (ssrc == 0 || height == 0) {
            return Err(SessionError::Unsupported(
                mirrorage_core::locale::tr(
                    "多条带答复缺少 SSRC 或高度",
                    "Multi-band answer lacks SSRC or height",
                )
                .into(),
            ));
        }
        let socket = opn_leg(local_ip, remote_ip, port, 4 << 20)?;
        let audio = if let Some(output) = audio_out
            && session.ports.audio.enabled
            && session.ports.audio.port != 0
        {
            match AudioLeg::strt(&session, local_ip, remote_ip, output) {
                Ok(leg) => Some(leg),
                Err(error) => {
                    mirrorage_core::loc!(
                        eprintln,
                        "打开音频 UDP 端口失败: {error}",
                        "Failed to open audio UDP port: {error}"
                    );
                    None
                }
            }
        } else {
            None
        };

        let (sender, events) = bounded(32);
        let emitter = MediaEmitter {
            sender,
            discard: events.clone(),
            wake,
        };
        let (commands, command_events) = bounded(8);
        let control = Arc::new(MediaControl::default());
        let thread_control = Arc::clone(&control);
        let thread = thread::Builder::new()
            .name("mirrorage-media".into())
            .spawn(move || {
                receive_loop(ReceiveContext {
                    socket,
                    key,
                    send_key,
                    video_ssrc,
                    ssrc,
                    height,
                    requested_bands,
                    bands,
                    commands: command_events,
                    control: thread_control,
                    emitter,
                });
            })?;

        Ok(Self {
            events,
            commands,
            control,
            thread: Some(thread),
            audio,
            local_port: port,
            audio_port: session.ports.audio.port,
        })
    }

    /// 读取下一个媒体事件。
    pub fn recv(&self) -> Option<MediaEvent> {
        self.events.recv().ok()
    }

    /// 非阻塞读取。
    pub fn try_recv(&self) -> Option<MediaEvent> {
        self.events.try_recv().ok()
    }

    /// 本地绑定的 UDP 端口。
    pub const fn local_port(&self) -> u16 {
        self.local_port
    }

    /// 共享控制状态。
    pub fn control(&self) -> &Arc<MediaControl> {
        &self.control
    }

    /// 标记等待重启。
    pub fn expect_restart(&self) {
        self.control.expect_restart();
    }

    /// 设置显示器睡眠。
    pub fn set_displays_asleep(&self, asleep: bool) {
        self.control.set_asleep(asleep);
    }

    /// 处理服务器答复。
    pub fn on_answer(&self, answer: Answer) {
        let _ = self.commands.try_send(StreamCommand::Answer(answer));
    }

    /// 同端口重启接收。
    pub fn reuse_ports(&self, ports: &Ports) -> Result<()> {
        if ports.video.port != self.local_port || ports.audio.port != self.audio_port {
            return Err(SessionError::Unsupported(mirrorage_core::loc!(
                format,
                "媒体端口从视频 {} 音频 {} 迁移到视频 {} 音频 {}",
                "Media ports migrated from video {} audio {} to video {} audio {}",
                self.local_port,
                self.audio_port,
                ports.video.port,
                ports.audio.port
            )));
        }
        let _ = self.commands.try_send(StreamCommand::Reuse);
        Ok(())
    }

    /// 终止媒体流。
    pub fn reject(&self, reason: String) {
        let _ = self.commands.try_send(StreamCommand::Error(reason));
    }

    /// 请求停止并等待线程退出。
    pub fn stop(&mut self) {
        let _ = self.commands.try_send(StreamCommand::Stop);
        drop(self.audio.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 绑定媒体 UDP 端口。
pub(crate) fn opn_leg(
    local: IpAddr,
    remote: IpAddr,
    port: u16,
    buffer: usize,
) -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind(SocketAddr::new(local, port))?;
    socket.connect(SocketAddr::new(remote, port))?;
    socket.set_read_timeout(Some(Duration::from_millis(20)))?;
    let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(buffer);
    Ok(socket)
}

impl Drop for MediaStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 媒体接收线程参数。
struct ReceiveContext {
    socket: UdpSocket,
    key: [u8; 46],
    send_key: [u8; 46],
    video_ssrc: u32,
    ssrc: u32,
    height: u32,
    requested_bands: u8,
    bands: u8,
    commands: Receiver<StreamCommand>,
    control: Arc<MediaControl>,
    emitter: MediaEmitter,
}

/// 媒体接收状态。
struct MediaReceiver {
    assembler: HevcAssembler,
    srtcp: SrtcpReceiver,
    stats: [ReceptionStats; 4],
    video_bytes: u64,
    requested_bands: u8,
    rtcp: SrtcpSender,
    last_keyframe: Option<u64>,
    last_report: Option<u64>,
    fir_sent: u64,
    rate: RateFeedback,
    last_feedback: u64,
    feedback: Vec<u8>,
    rctl_sent: u64,
    pending: Vec<VideoEvent>,
    overflows: u64,
    last_stats: u64,
    idle: IdleState,
    restart_sent: bool,
}

impl MediaReceiver {
    fn new(height: u32, receive_key: &[u8; 46], send_key: &[u8; 46], server_ssrc: u32) -> Self {
        let mut assembler = HevcAssembler::new(height);
        if server_ssrc != 0 {
            assembler.expect_ssrc(server_ssrc);
        }
        Self {
            assembler,
            srtcp: SrtcpReceiver::new(receive_key),
            stats: Default::default(),
            video_bytes: 0,
            requested_bands: 1,
            rtcp: SrtcpSender::new(send_key),
            last_keyframe: None,
            last_report: None,
            fir_sent: 0,
            rate: RateFeedback::new(),
            last_feedback: 0,
            feedback: Vec::with_capacity(32),
            rctl_sent: 0,
            pending: Vec::new(),
            overflows: 0,
            last_stats: 0,
            idle: IdleState::default(),
            restart_sent: false,
        }
    }

    /// 复位接收状态。
    fn reuse(&mut self, receive_key: &[u8; 46], server_ssrc: u32, height: u32, bands: u8) {
        self.assembler = HevcAssembler::new(height);
        if server_ssrc != 0 {
            self.assembler.cfg_bands(server_ssrc, bands);
        }
        self.srtcp = SrtcpReceiver::new(receive_key);
        self.stats = Default::default();
        self.video_bytes = 0;
        self.last_keyframe = None;
        self.rate.restart();
        self.idle = IdleState::default();
        self.restart_sent = false;
    }

    /// 记录视频包到达。
    fn heard(&mut self) {
        self.idle.heard = true;
        self.idle.refused_at = None;
        self.idle.restarts = 0;
        self.idle.restart_expected = false;
        self.restart_sent = false;
    }

    /// 同步控制标记。
    fn sync_control(&mut self, control: &MediaControl) {
        if control.restart_expected.swap(false, Ordering::Relaxed) {
            self.idle.restart_expected = true;
            self.idle.refused_at = None;
            self.idle.answered_at = None;
            self.idle.heard = false;
        }
        self.idle.asleep = control.asleep.load(Ordering::Relaxed);
    }

    /// 记录并组包一个视频 RTP 包。
    fn push(
        &mut self,
        packet: &mirrorage_media::RtpPacket<'_>,
        now: u64,
        server_ssrc: u32,
        emitter: &MediaEmitter,
    ) {
        let index = if server_ssrc == 0 {
            0
        } else {
            packet.ssrc.wrapping_sub(server_ssrc) as usize
        };
        if index >= usize::from(self.assembler.band_cnt()) {
            return;
        }
        self.stats[index].record(packet.sequence, packet.timestamp, now, VIDEO_CLOCK_RATE);
        self.video_bytes += packet.payload.len() as u64;
        self.rate
            .record(packet.ssrc, packet.sequence, packet.timestamp, now);
        let mut events = std::mem::take(&mut self.pending);
        self.assembler
            .push(packet, now, &mut |event| events.push(event));
        let delivered = self.deliver(&mut events, now, emitter);
        self.pending = events;
        if delivered {
            self.rate.mark_video_arrived();
        }
    }

    /// 交付组包事件；队列满时丢弃积压并请求同步帧。
    fn deliver(&mut self, events: &mut Vec<VideoEvent>, _now: u64, emitter: &MediaEmitter) -> bool {
        let mut delivered_au = false;
        for mut event in events.drain(..) {
            if matches!(&event, VideoEvent::Format(_)) {
                let message = MediaEvent::Video(event);
                if let Err(returned) = emitter.try_emit(message) {
                    if emitter.discard_pending() > 0 {
                        self.assembler.request_sync();
                        self.overflows += 1;
                    }
                    emitter.emit_control(*returned);
                }
                continue;
            }
            let is_access_unit = if let VideoEvent::AccessUnit(unit) = &mut event {
                if unit.sync {
                    self.last_keyframe = None;
                }
                unit.sender_time = self.stats[0].sr_tm(unit.timestamp, unit.clock_rate);
                unit.sent_ms = unit
                    .sender_time
                    .and_then(|sender| self.stats[0].lm(sender, mirrorage_media::tcp_now_ms()));
                true
            } else {
                false
            };
            if emitter.try_emit(MediaEvent::Video(event)).is_err() {
                emitter.discard_pending();
                self.assembler.request_sync();
                self.overflows += 1;
                break;
            }
            delivered_au |= is_access_unit;
        }
        events.clear();
        delivered_au
    }

    /// 处理服务器 RTCP。
    fn on_rtcp(
        &mut self,
        datagram: &mut [u8],
        socket: &UdpSocket,
        local_ssrc: u32,
        server_ssrc: u32,
        now: u64,
    ) {
        let Ok(Some(packet)) = self.srtcp.unprotect(datagram) else {
            return;
        };
        sender_reports(packet, |ssrc, report| {
            let index = ssrc.wrapping_sub(server_ssrc) as usize;
            if index < usize::from(self.assembler.band_cnt()) {
                self.stats[index].observe_sender_report(report, now);
            }
        });
        if self.assembler.wt_sync() && self.stats.iter().any(ReceptionStats::started) {
            self.send_keyframe_request(socket, local_ssrc, server_ssrc, now);
        }
    }

    /// 周期检查重排、发送接收报告、RCTL 与关键帧请求。
    fn tick(
        &mut self,
        now: u64,
        socket: &UdpSocket,
        local_ssrc: u32,
        server_ssrc: u32,
        emitter: &MediaEmitter,
    ) -> bool {
        let mut events = std::mem::take(&mut self.pending);
        self.assembler.tick(now, &mut |event| events.push(event));
        let delivered = self.deliver(&mut events, now, emitter);
        self.pending = events;
        if delivered {
            self.rate.mark_video_arrived();
        }
        if self
            .last_report
            .is_none_or(|last| now.saturating_sub(last) >= 1000)
        {
            self.last_report = Some(now);
            let packet = self.rx_report(local_ssrc, server_ssrc, now);
            if let Ok(protected) = self.rtcp.protect(&packet) {
                let _ = socket.send(&protected);
            }
        }
        // 与 Go 基线一致：每 50 ms 发送一次 RCTL 带宽反馈。
        if now.saturating_sub(self.last_feedback) >= 50 {
            self.last_feedback = now;
            self.feedback.clear();
            if self.rate.append_report(&mut self.feedback, local_ssrc, now)
                && let Ok(protected) = self.rtcp.protect(&self.feedback)
                && socket.send(&protected).is_ok()
            {
                self.rctl_sent += 1;
            }
        }
        if self.assembler.needs_keyframe() {
            self.send_keyframe_request(socket, local_ssrc, server_ssrc, now);
        }
        // 低频统计：每 5 秒一次，避免每包路径打印。
        if now.saturating_sub(self.last_stats) >= 5000
            && self.stats.iter().any(ReceptionStats::started)
        {
            self.last_stats = now;
            let (damaged, sync) = self.assembler.counters();
            let _ = emitter.try_emit(MediaEvent::Stats(MediaStats {
                received: self.stats.iter().map(ReceptionStats::received).sum(),
                video_bytes: self.video_bytes,
                lost: self.stats.iter().map(ReceptionStats::lost).sum(),
                damaged,
                sync,
                fir: self.fir_sent,
                rctl: self.rctl_sent,
                overflows: self.overflows,
                rtt_ms: self.stats[0].keyframe_rtt_ms(),
            }));
        }
        self.check_idle(now, emitter)
    }

    /// 空闲判定。
    fn check_idle(&mut self, now: u64, emitter: &MediaEmitter) -> bool {
        match idle_chk(self.idle, now) {
            IdleAction::Continue => true,
            IdleAction::Restart => {
                self.idle.answered_at = None;
                self.idle.restarts += 1;
                self.restart_sent = true;
                emitter.emit_control(MediaEvent::Restart);
                true
            }
            IdleAction::Silent => {
                emitter.emit_control(MediaEvent::Stopped(Some(
                    mirrorage_core::locale::tr("媒体静默", "Media silent").into(),
                )));
                false
            }
        }
    }

    /// 限频发送接收报告和 FIR。
    fn send_keyframe_request(
        &mut self,
        socket: &UdpSocket,
        local_ssrc: u32,
        server_ssrc: u32,
        now: u64,
    ) {
        if self
            .last_keyframe
            .is_some_and(|last| now.saturating_sub(last) < 250)
        {
            return;
        }
        self.last_keyframe = Some(now);
        for stats in self.stats.iter_mut() {
            stats.note_keyframe(now);
        }
        let mut packet = self.rx_report(local_ssrc, server_ssrc, now);
        packet.extend_from_slice(&[0x80, 192, 0, 1]);
        packet.extend_from_slice(&local_ssrc.to_be_bytes());
        if let Ok(protected) = self.rtcp.protect(&packet)
            && socket.send(&protected).is_ok()
        {
            self.fir_sent += 1;
        }
    }

    /// 生成各条带的接收报告。
    fn rx_report(&mut self, local: u32, remote: u32, now: u64) -> Vec<u8> {
        let mut packet = receiver_report(local, None, remote, now);
        for (index, stats) in self.stats[..usize::from(self.assembler.band_cnt())]
            .iter_mut()
            .enumerate()
        {
            if stats.started() {
                stats.report_block(&mut packet, remote.wrapping_add(index as u32), now);
                packet[0] += 1;
            }
        }
        let words = (packet.len() / 4 - 1) as u16;
        packet[2..4].copy_from_slice(&words.to_be_bytes());
        packet
    }
}

/// 选择媒体条带数。
fn slct_bands(requested: u8, answered: u32) -> u8 {
    if (1..=u32::from(requested)).contains(&answered) {
        answered as u8
    } else {
        requested
    }
}

/// 接收循环。
fn receive_loop(context: ReceiveContext) {
    let ReceiveContext {
        socket,
        key,
        send_key,
        video_ssrc,
        mut ssrc,
        height,
        requested_bands,
        bands,
        commands,
        control,
        emitter,
    } = context;
    let mut receiver = SrtpReceiver::video(&key);
    let mut state = MediaReceiver::new(height, &key, &send_key, ssrc);
    state.requested_bands = requested_bands;
    if bands > 1 {
        state.assembler.cfg_bands(ssrc, bands);
    }
    // 启动时刻计为答复时刻。
    state.idle.answered_at = Some(0);
    let mut buffer = vec![0_u8; 64 * 1024];
    let started = Instant::now();
    // 按环境变量丢弃启动初期的视频 RTP。
    let drop_first_ms = std::env::var("MIRRORAGE_DROP_VIDEO_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let mut dropped_video = 0_u64;

    loop {
        match socket.recv(&mut buffer) {
            Ok(size) => {
                let now = mirrorage_media::tcp_now_ms();
                if is_rtcp(&buffer[..size]) {
                    state.on_rtcp(&mut buffer[..size], &socket, video_ssrc, ssrc, now);
                } else if let Ok(Some(packet)) = receiver.unprotect(&mut buffer[..size]) {
                    // 注入窗口内丢弃视频包，RTCP 仍交给后续处理。
                    let injected = drop_first_ms > 0
                        && started.elapsed() < Duration::from_millis(drop_first_ms);
                    if injected {
                        dropped_video = dropped_video.saturating_add(1);
                        if dropped_video == 1 {
                            mirrorage_core::loc!(
                                eprintln,
                                "故障注入: 开始丢弃视频 RTP {drop_first_ms} ms",
                                "Fault injection: dropping video RTP for {drop_first_ms} ms"
                            );
                        }
                    } else {
                        state.heard();
                        state.push(&packet, now, ssrc, &emitter);
                    }
                }
                if !state.tick(now, &socket, video_ssrc, ssrc, &emitter) {
                    report_stats(&state);
                    return;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                let now = mirrorage_media::tcp_now_ms();
                if !state.tick(now, &socket, video_ssrc, ssrc, &emitter) {
                    report_stats(&state);
                    return;
                }
            }
            Err(error) if is_refused(&error) => {
                let now = mirrorage_media::tcp_now_ms();
                if state.idle.heard
                    && !state.idle.restart_expected
                    && !state.idle.asleep
                    && state.idle.refused_at.is_none()
                {
                    state.idle.refused_at = Some(now);
                }
            }
            // Windows 关闭套接字时可能返回 ERROR_IO_PENDING。
            Err(error) if error.raw_os_error() == Some(997) => continue,
            Err(error) => {
                emitter.emit_control(MediaEvent::Stopped(Some(error.to_string())));
                return;
            }
        }
        state.sync_control(&control);
        match drain_commands(
            &commands,
            &mut state,
            &mut receiver,
            &key,
            &mut ssrc,
            started,
        ) {
            Ok(true) => {}
            Ok(false) => break,
            Err(cause) => {
                report_stats(&state);
                emitter.emit_control(MediaEvent::Stopped(Some(cause)));
                return;
            }
        }
    }
    if dropped_video > 0 {
        mirrorage_core::loc!(
            eprintln,
            "故障注入: 共丢弃视频 RTP {dropped_video} 个",
            "Fault injection: dropped {dropped_video} video RTP packets"
        );
    }
    report_stats(&state);
    emitter.emit_control(MediaEvent::Stopped(None));
}

/// 判断套接字拒收。
pub(crate) fn is_refused(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(10_054 | 10_061))
        || error.kind() == std::io::ErrorKind::ConnectionRefused
}

/// 处理控制消息。
fn drain_commands(
    commands: &Receiver<StreamCommand>,
    state: &mut MediaReceiver,
    receiver: &mut SrtpReceiver,
    key: &[u8; 46],
    ssrc: &mut u32,
    _started: Instant,
) -> std::result::Result<bool, String> {
    while let Ok(command) = commands.try_recv() {
        match command {
            StreamCommand::Answer(answer) => {
                let height = state.assembler.height();
                let next_ssrc = if answer.ssrc == 0 { *ssrc } else { answer.ssrc };
                let next_height = if answer.height == 0 {
                    height
                } else {
                    answer.height
                };
                let bands = slct_bands(state.requested_bands, answer.tiles_per_frame);
                if next_ssrc != *ssrc
                    || next_height != height
                    || bands != state.assembler.band_cnt()
                {
                    *ssrc = next_ssrc;
                    state.reuse(key, next_ssrc, next_height, bands);
                    *receiver = SrtpReceiver::video(key);
                }
                state.rate.restart();
                state.idle = IdleState {
                    restart_expected: state.idle.restart_expected,
                    asleep: state.idle.asleep,
                    ..IdleState::default()
                };
                state.restart_sent = false;
                state.idle.answered_at = Some(mirrorage_media::tcp_now_ms());
            }
            StreamCommand::Reuse => {
                state.reuse(
                    key,
                    *ssrc,
                    state.assembler.height(),
                    state.assembler.band_cnt(),
                );
                *receiver = SrtpReceiver::video(key);
            }
            StreamCommand::Error(reason) => return Err(reason),
            StreamCommand::Stop => return Ok(false),
        }
    }
    Ok(true)
}

/// 输出接收统计。
fn report_stats(state: &MediaReceiver) {
    let (damaged, syncs) = state.assembler.counters();
    mirrorage_core::loc!(
        eprintln,
        "媒体接收统计: 收包={} 丢包={} 损坏={damaged} 同步={syncs} FIR={} RCTL={} 队列丢弃={} 视频负载字节={} 带标记包={}",
        "Media receive stats: received={} lost={} damaged={damaged} sync={syncs} FIR={} RCTL={} queue dropped={} video payload bytes={} marked packets={}",
        state
            .stats
            .iter()
            .map(ReceptionStats::received)
            .sum::<u32>(),
        state.stats.iter().map(ReceptionStats::lost).sum::<i64>(),
        state.fir_sent,
        state.rctl_sent,
        state.overflows,
        state.video_bytes,
        state.assembler.markers()
    );
}

#[cfg(test)]
mod tests {
    use super::{
        IdleAction, IdleState, MediaEmitter, MediaReceiver, StreamCommand, drain_commands, idle_chk,
    };
    use crossbeam_channel::bounded;
    use mirrorage_media::{RtpPacket, SrtcpReceiver, SrtcpSender};
    use std::net::UdpSocket;
    use std::time::Duration;

    /// 验证同端口答复更新视频源。
    #[test]
    fn ruse_new_ssrc() {
        let key = [0; 46];
        let mut ssrc = 10;
        let mut state = MediaReceiver::new(720, &key, &key, ssrc);
        let mut receiver = mirrorage_media::SrtpReceiver::video(&key);
        let (tx, rx) = bounded(2);
        tx.send(StreamCommand::Reuse).unwrap();
        tx.send(StreamCommand::Answer(mirrorage_protocol::Answer {
            ssrc: 20,
            height: 1080,
            ..Default::default()
        }))
        .unwrap();
        assert!(
            drain_commands(
                &rx,
                &mut state,
                &mut receiver,
                &key,
                &mut ssrc,
                std::time::Instant::now()
            )
            .unwrap()
        );
        assert_eq!(ssrc, 20);
        assert_eq!(state.assembler.height(), 1080);
    }

    /// 验证首包前的接收报告。
    #[test]
    fn rr_bfr_rtp() {
        let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
        sink.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(sink.local_addr().unwrap()).unwrap();
        let (sender, discard) = bounded(1);
        let emitter = MediaEmitter {
            sender,
            discard,
            wake: None,
        };
        let key = [0; 46];
        let mut state = MediaReceiver::new(720, &key, &key, 2);
        let mut receiver = SrtcpReceiver::new(&key);
        let mut packet = [0; 64];

        assert!(state.tick(0, &socket, 1, 2, &emitter));
        assert!(state.tick(999, &socket, 1, 2, &emitter));
        assert_eq!(state.last_report, Some(0));
        assert!(state.tick(1000, &socket, 1, 2, &emitter));
        for _ in 0..2 {
            let (size, _) = sink.recv_from(&mut packet).unwrap();
            assert_eq!(
                receiver.unprotect(&mut packet[..size]).unwrap().unwrap(),
                [0x80, 201, 0, 1, 0, 0, 0, 1]
            );
        }
        state.idle.refused_at = Some(0);
        assert!(!state.tick(4000, &socket, 1, 2, &emitter));
    }

    /// 验证首个同步帧的 FIR 请求。
    #[test]
    fn fir_rtcp() {
        let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
        sink.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(sink.local_addr().unwrap()).unwrap();
        let (sender, discard) = bounded(2);
        let emitter = MediaEmitter {
            sender,
            discard,
            wake: None,
        };
        let key = [0; 46];
        let mut state = MediaReceiver::new(720, &key, &key, 2);
        let mut peer = SrtcpSender::new(&key);
        let report = [
            0x80, 200, 0, 6, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mut packet = RtpPacket {
            marker: true,
            payload_type: 100,
            sequence: 1,
            timestamp: 100,
            ssrc: 2,
            payload: &[2, 1, 1, 2],
        };

        state.on_rtcp(&mut peer.protect(&report).unwrap(), &socket, 1, 2, 0);
        assert_eq!(state.fir_sent, 0);
        state.push(&packet, 10, 2, &emitter);
        let mut invalid = peer.protect(&report).unwrap();
        *invalid.last_mut().unwrap() ^= 1;
        state.on_rtcp(&mut invalid, &socket, 1, 2, 15);
        assert_eq!(state.fir_sent, 0);
        state.on_rtcp(&mut peer.protect(&report).unwrap(), &socket, 1, 2, 20);
        assert_eq!(state.fir_sent, 1);
        let mut reply = [0; 128];
        let size = sink.recv(&mut reply).unwrap();
        let mut receiver = SrtcpReceiver::new(&key);
        let plain = receiver.unprotect(&mut reply[..size]).unwrap().unwrap();
        assert!(plain.ends_with(&[0x80, 192, 0, 1, 0, 0, 0, 1]));
        state.on_rtcp(&mut peer.protect(&report).unwrap(), &socket, 1, 2, 119);
        assert_eq!(state.fir_sent, 1);

        packet.sequence += 1;
        packet.timestamp += 1;
        packet.payload = &[38, 1, 0xaa, 2];
        state.push(&packet, 120, 2, &emitter);
        assert!(!state.assembler.wt_sync());
        state.on_rtcp(&mut peer.protect(&report).unwrap(), &socket, 1, 2, 220);
        assert_eq!(state.fir_sent, 1);
    }

    /// 构造已收到包的状态。
    fn heard() -> IdleState {
        IdleState {
            heard: true,
            ..IdleState::default()
        }
    }

    /// 拒收超时判定。
    #[test]
    fn refused_becomes_silent() {
        let state = IdleState {
            refused_at: Some(1000),
            ..heard()
        };
        assert_eq!(idle_chk(state, 3000), IdleAction::Continue);
        assert_eq!(idle_chk(state, 4002), IdleAction::Silent);
    }

    /// 无包重启与上限判定。
    #[test]
    fn unheard_restarts_then_stops() {
        let state = IdleState {
            heard: false,
            answered_at: Some(500),
            ..IdleState::default()
        };
        assert_eq!(idle_chk(state, 3500), IdleAction::Continue);
        assert_eq!(idle_chk(state, 3502), IdleAction::Restart);
        let retried = IdleState {
            restarts: 2,
            ..state
        };
        assert_eq!(idle_chk(retried, 3502), IdleAction::Silent);
        let expected = IdleState {
            restart_expected: true,
            ..state
        };
        assert_eq!(idle_chk(expected, 9000), IdleAction::Continue);
    }
}
