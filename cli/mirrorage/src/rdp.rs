//! Rust RDP 命令行入口、会话和窗口事件。

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use crossbeam_channel::Sender;
use mirrorage_win::{HudTone, PerfHud};

use crate::perf_hud::{PerfMonitor, SampleInput};
use ironrdp::cliprdr::{
    CliprdrClient,
    backend::{ClipboardMessage, CliprdrBackendFactory},
};
use ironrdp::connector::{self, ClientConnector, Config, Credentials, DesktopSize};
use ironrdp::core::{ReadCursor, WriteBuf, decode_cursor};
use ironrdp::displaycontrol::client::DisplayControlClient;
use ironrdp::displaycontrol::pdu::{DeviceScaleFactor, MonitorLayoutEntry};
use ironrdp::dvc::{DrdynvcClient, encode_dvc_messages};
use ironrdp::graphics::image_processing::PixelFormat;
use ironrdp::graphics::pointer::DecodedPointer;
use ironrdp::pdu::Action;
use ironrdp::pdu::fast_path::{FastPathHeader, FastPathUpdatePdu, UpdateCode};
use ironrdp::pdu::gcc::{ConnectionType, KeyboardType, MultiTransportFlags, RdpVersion};
use ironrdp::pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags, SynchronizeFlags};
use ironrdp::pdu::input::mouse::{MousePdu, PointerFlags};
use ironrdp::pdu::input::mouse_x::{MouseXPdu, PointerXFlags};
use ironrdp::pdu::rdp::capability_sets::{InputFlags, MajorPlatformType, RailSupportLevel};
use ironrdp::pdu::rdp::session_info::ServerAutoReconnect;
use ironrdp::rdpdr::Rdpdr;
use ironrdp::rdpei::contact::{TouchFrameBuilder, TouchPhase};
use ironrdp::rdpei::pdu::{CsReadyFlags, RdpInputProtocolVersion, TouchEventPdu};
use ironrdp::session::image::DecodedImage;
use ironrdp::session::{ActiveStageBuilder, ActiveStageOutput, encode_fastpath_input};
use ironrdp::svc::{ChannelFlags, SvcMessage};
use ironrdp_cliprdr_native::WinClipboard;
use ironrdp_egfx::pdu::{FrameAcknowledgePdu, GfxPdu};
use ironrdp_rdpdr_native::{
    LogicalDrive, LogicalDriveSelection, LogicalDriveSet, RedirectedDrive,
    WindowsRdpdrBackendFactory,
};
use ironrdp_rdpsnd_native::cpal::RdpsndBackend;
use ironrdp_tls::{CertificateValidation, CertificateValidationCallback};
use ironrdp_tokio::{FramedWrite, TokioFramed};
use mirrorage_win::rdpgpu::RdpGpu;
use mirrorage_win::window::post_media_wake;
use mirrorage_win::{Window, WindowEvent};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};

use crate::options::{Options, RdpSizing, RenderScale};
use crate::rdpchan::{self, ClipTx};
use crate::rdpgfx::{GfxChannel, Paint};
use crate::rdpudp::{RELIABLE, Udp};
use crate::rdpview::{KeyAction, Pointer, RdpKeys, desk_size};
use crate::trust;

const TIMEOUT: Duration = Duration::from_secs(20);
const CONFIRM_TIME: Duration = Duration::from_secs(90);

pub(crate) enum Cmd {
    Input(Vec<FastPathInputEvent>),
    Resize(u32, u32, u32),
    Touch(TouchEventPdu),
    Ack(u32, FrameAcknowledgePdu),
    Dvc(u32, Vec<SvcMessage>),
}

#[derive(Debug)]
pub(crate) enum Ui {
    Fingerprint([u8; 32]),
    Pointer(Arc<DecodedPointer>),
    PointerDefault,
    PointerHidden,
}

struct OfflineNla;

impl ironrdp_tokio::NetworkClient for OfflineNla {
    async fn send(
        &mut self,
        _: &connector::sspi::generator::NetworkRequest,
    ) -> connector::ConnectorResult<Vec<u8>> {
        Err(connector::general_err!(
            "external authentication service is unavailable"
        ))
    }
}

/// 启动 RDP 会话或执行无凭据握手探测。
pub(crate) fn run(options: &Options, port: u16) -> Result<()> {
    options.vld_view()?;
    mirrorage_core::loc!(
        ensure,
        options.adapter >= 0,
        "--adapter 不能为负数",
        "--adapter must be non-negative"
    );
    mirrorage_core::loc!(
        ensure,
        options.display_density.is_none() || options.display.is_some(),
        "--display-density 需要 --display",
        "--display-density requires --display"
    );
    let host = options.host.clone().context(mirrorage_core::locale::tr(
        "RDP 需要 --host",
        "RDP requires --host",
    ))?;
    mirrorage_core::loc!(
        ensure,
        (200..=8192).contains(&options.width) && (200..=8192).contains(&options.height),
        "RDP 窗口宽高应在 200 到 8192 之间",
        "RDP window dimensions must be 200–8192 pixels"
    );
    let (width, height, scale) = desk_size(options, options.width, options.height, 100, true)?;
    if options.probe {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        return runtime.block_on(async {
            tokio::time::timeout(TIMEOUT, probe(&host, port, config("", "", width, height))).await?
        });
    }
    if options.sync_video {
        mirrorage_core::loc!(
            eprintln,
            "RDP 暂不支持按音频时钟同步视频，使用低延迟呈现",
            "RDP does not support audio-clock video sync; using low-latency presentation"
        );
    }
    if options.render_scale == RenderScale::Reduced {
        mirrorage_core::loc!(
            eprintln,
            "RDP 已弃用 0.8× 渲染比例，使用原生客户区像素",
            "RDP render scale 0.8x is deprecated; using native client-area pixels"
        );
    }

    let user = options
        .username
        .as_deref()
        .context(mirrorage_core::locale::tr(
            "RDP 需要 --user",
            "RDP requires --user",
        ))?;
    let pass = match options.password.clone() {
        Some(pass) => pass,
        None => mirrorage_win::load_password(&host, port)?.context(mirrorage_core::locale::tr(
            "RDP 需要密码或 Windows 凭据",
            "RDP requires a password or Windows credentials",
        ))?,
    };
    let mut cfg = config(user, &pass, width, height);
    set_dpi(&mut cfg, scale);
    cfg.audio_playback_mode = Some(connector::AudioPlaybackMode::Client);
    cfg.enable_audio_capture = options.rdp_microphone;
    let mut pin = options
        .fingerprint
        .as_deref()
        .map(prspin)
        .transpose()?
        .or_else(|| {
            trust::load()
                .get(&format!("{host}:{port}"))
                .and_then(|value| prspin(value).ok())
        });
    let drive = options.rdp_drive.as_deref().map(mkrdpdr).transpose()?;

    let _ = mirrorage_win::window::enable_per_monitor_dpi();
    let retries = options.retries;
    let mut cookie = None;
    let mut connected = false;
    for attempt in 0..=retries {
        match view(
            options,
            attempt == 0 && !options.rdp_tcp_only,
            &host,
            port,
            &cfg,
            &mut pin,
            drive.as_ref(),
            &mut cookie,
            &mut connected,
        ) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < retries && (connected || cookie.is_some()) => {
                let delay = crate::retry_delay(attempt + 1);
                mirrorage_core::loc!(
                    eprintln,
                    "RDP 会话中断: {error:#}，{delay:?} 后重连",
                    "RDP session interrupted: {error:#}; reconnecting in {delay:?}"
                );
                std::thread::sleep(delay);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// 解析单个盘符、盘符列表和浏览器返回的磁盘根目录。
fn drv_set(value: &str) -> Option<LogicalDriveSet> {
    value
        .split([',', '，'])
        .map(|part| match part.trim().as_bytes() {
            [letter] | [letter, b':'] | [letter, b':', b'\\' | b'/'] => {
                LogicalDrive::from_letter(char::from(*letter))
            }
            _ => None,
        })
        .collect()
}

/// 注册选定盘符或沿用原有单目录映射。
fn mkrdpdr(path: &Path) -> Result<WindowsRdpdrBackendFactory> {
    // 已存在的相对目录继续按原范围共享。
    if let Some(selected) = path.to_str().and_then(drv_set)
        && (path.is_absolute() || !path.is_dir())
    {
        let mapped = LogicalDriveSelection::new(selected).mapped();
        let missing = selected.difference(mapped);
        mirrorage_core::loc!(
            ensure,
            missing.is_empty(),
            "RDP 本地盘符不可用: {}",
            "RDP local drive unavailable: {}",
            missing
                .iter()
                .map(|drive| drive.letter())
                .collect::<String>()
        );
        return Ok(WindowsRdpdrBackendFactory::from_drives(
            mapped.iter().map(LogicalDrive::redirected_drive).collect(),
        )?);
    }

    let root = std::path::absolute(path)?;
    mirrorage_core::loc!(
        ensure,
        root.is_dir(),
        "RDP 共享目录不存在: {}",
        "RDP shared directory does not exist: {}",
        root.display()
    );
    Ok(WindowsRdpdrBackendFactory::new(RedirectedDrive::new(
        1, "Share", root, false,
    )?))
}

/// 初始化窗口及 GPU，并把网络和图形处理分配到各自的线程。
#[expect(
    clippy::too_many_arguments,
    reason = "one Windows session with its connection settings"
)]
fn view(
    options: &Options,
    allow_udp: bool,
    host: &str,
    port: u16,
    config: &Config,
    pin: &mut Option<[u8; 32]>,
    drive: Option<&WindowsRdpdrBackendFactory>,
    cookie: &mut Option<ServerAutoReconnect>,
    connected: &mut bool,
) -> Result<()> {
    let sizing = options.rdp_sizing.unwrap_or(if options.display.is_some() {
        RdpSizing::Fit
    } else {
        RdpSizing::Dynamic
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let mode = options.window_mode.to_win();
    use mirrorage_win::window::WindowMode;
    let startup_full = mode == WindowMode::Exclusive;
    let mut window = Window::create_with(
        &format!("Mirrorage RDP — {host}"),
        options.width,
        options.height,
        if startup_full {
            WindowMode::Windowed
        } else {
            mode
        },
        {
            let events = events.clone();
            move |event| events.borrow_mut().push(event)
        },
    )?;
    if startup_full {
        window.toggle_full()?;
    }
    println!("[阶段] 桌面窗口已就绪");
    let mut perf_hud = if options.perf_overlay {
        match PerfHud::create(window.hwnd()) {
            Ok(hud) => Some(hud),
            Err(error) => {
                mirrorage_core::loc!(
                    eprintln,
                    "创建性能叠加层失败: {error}",
                    "Failed to create performance overlay: {error}"
                );
                None
            }
        }
    } else {
        None
    };
    let mut perf_monitor = PerfMonitor::new();
    let mut next_hud_sample = Duration::from_secs(1);
    let mut last_frame_ready = Instant::now();
    let mut prev_presents = 0_u64;
    if !options.observe {
        let _ = window.touch_on(true);
    }
    let (view_width, view_height) = window.size()?;
    let (width, height, scale) =
        desk_size(options, view_width, view_height, window.dpi_pct(), true)?;
    let mut gpu = RdpGpu::open(window.hwnd(), options.adapter, view_width, view_height)?;
    gpu.full_range(options.full_range);
    let mut paint = Paint::new(gpu, width, height)?;
    paint.curtain(options.curtain);
    paint.pace(options.max_fps.map(|fps| fps as u32));
    let mut cursor = Pointer::new(options, &mut window)?;
    let wake = window.wake_handle();
    let (gfx_tx, gfx_rx) = crossbeam_channel::bounded(64);
    let worker_gfx = GfxChannel::new(gfx_tx, wake, !options.duration.is_zero());
    let (cmd_tx, cmd_rx) = mpsc::channel(128);
    let (ui_tx, ui_rx) = crossbeam_channel::bounded(32);
    let (clip_tx, clip_rx) = mpsc::unbounded_channel();
    let clipboard = (options.clipboard && !options.observe)
        .then(|| WinClipboard::with_file_transfer(ClipTx(clip_tx), true))
        .transpose()?;
    let clip_factory = clipboard.as_ref().map(WinClipboard::backend_factory);
    let worker_cmd = cmd_tx.clone();
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let (done_tx, done_rx) = crossbeam_channel::bounded(1);
    let (cookies_tx, cookies_rx) = crossbeam_channel::unbounded();
    let worker_host = host.to_owned();
    let mut worker_cfg = config.clone();
    worker_cfg.desktop_size = DesktopSize {
        width: width as u16,
        height: height as u16,
    };
    set_dpi(&mut worker_cfg, scale);
    let mut worker_pin = *pin;
    let drive = drive.cloned();
    let saved = cookie.clone();
    let unverified = options.allow_unverified;
    let trust_new = options.trust_new;
    let interactive = options.rdp_confirm_fingerprint && options.fingerprint.is_none();
    let confirm = interactive.then(|| stop_rx.clone());
    let audio_device = options.audio_device.clone();
    let thread = std::thread::Builder::new().name("mirrorage-rdp".into()).spawn(move || {
        let result = (|| {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            rt.block_on(async {
                tokio::select! {
                    result = link(&worker_host, port, worker_cfg, &mut worker_pin, unverified, trust_new, confirm, allow_udp, audio_device, drive, saved, cookies_tx, worker_gfx, wake, cmd_rx, worker_cmd, ui_tx, clip_factory, clip_rx) => result,
                    _ = stop_rx.changed() => Ok(()),
                }
            })
        })();
        let _ = done_tx.send(result);
        post_media_wake(wake);
        worker_pin
    })?;

    let mut worker_stopped = false;
    let result = (|| {
        // 保留队列关闭时的网络退出原因。
        let mut enqueue = |command| -> Result<()> {
            match cmd_tx.try_send(command) {
                Ok(()) => Ok(()),
                Err(mpsc::error::TrySendError::Full(_)) => {
                    mirrorage_core::loc!(bail, "RDP 命令队列已满", "RDP command queue full")
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    worker_stopped = true;
                    mirrorage_core::loc!(bail, "RDP 命令队列已关闭", "RDP command queue closed")
                }
            }
        };
        let start = Instant::now();
        let mut pressed = 0;
        let mut got_frame = false;
        let mut fingerprint = None;
        let mut touch = TouchFrameBuilder::new(10);
        let mut curtain = options.curtain;
        let mut f12_down = false;
        let mut keys = RdpKeys::default();
        let mut batch = Vec::new();
        let mut last_layout = (width, height, scale);
        let mut pending = None;
        let mut needs_pan = sizing == RdpSizing::Actual;
        let mut present_ready = false;
        if options.capture_system_keys && !options.observe {
            window.set_capture_system_keys(true);
        }
        while window.pump() {
            let before_size = (paint.width, paint.height);
            if !options.duration.is_zero() && start.elapsed() >= options.duration {
                return Ok(());
            }
            if let Ok(outcome) = done_rx.try_recv() {
                return outcome;
            }
            for (channel, pdu, received) in gfx_rx.try_iter() {
                if let Some(ack) = paint.apply(pdu, received)? {
                    last_frame_ready = Instant::now();
                    perf_monitor.record_ready(None);
                    enqueue(Cmd::Ack(channel, ack))?;
                }
            }

            for update in ui_rx.try_iter() {
                match update {
                    Ui::Fingerprint(value) => fingerprint = Some(value),
                    Ui::Pointer(pointer) => cursor.shape(&mut window, &pointer),
                    Ui::PointerDefault => cursor.reset(&mut window),
                    Ui::PointerHidden => cursor.hide(&mut window),
                }
            }
            if paint.decoded && !got_frame {
                mirrorage_core::loc!(
                    eprintln,
                    "RDP AVC D3D11 硬解首帧已接收",
                    "First RDP AVC D3D11 hardware-decoded frame received"
                );
                println!("[阶段] 首帧已呈现");
                got_frame = true;
                if !options.observe {
                    let _ = cmd_tx.try_send(Cmd::Input(vec![sync_keys(Window::key_locks())]));
                }
                if pin.is_none()
                    && let Some(value) = fingerprint
                {
                    *pin = Some(value);
                    if let Err(error) = trust::save(host, port, &value) {
                        mirrorage_core::loc!(
                            eprintln,
                            "保存 RDP 服务器指纹失败: {error}",
                            "Failed to save RDP server fingerprint: {error}"
                        );
                    }
                }
                if options.save_password
                    && let Credentials::UsernamePassword { password, .. } = &config.credentials
                {
                    mirrorage_win::save_password(host, port, password)?;
                }
            }
            needs_pan |= sizing == RdpSizing::Actual && before_size != (paint.width, paint.height);
            std::mem::swap(&mut batch, &mut *events.borrow_mut());
            for event in batch.drain(..) {
                if let Some(action) = keys.handle(&event, options.swap_win_alt) {
                    match action {
                        KeyAction::Fullscreen => {
                            let full = window.toggle_full()?;
                            window.set_capture_system_keys(
                                options.capture_system_keys
                                    && !options.observe
                                    && (full || mode == WindowMode::Borderless),
                            );
                        }
                        KeyAction::RemoteDelete if !options.observe && got_frame => {
                            let flags = KeyboardFlags::EXTENDED;
                            enqueue(Cmd::Input(vec![
                                FastPathInputEvent::KeyboardEvent(flags, 0x53),
                                FastPathInputEvent::KeyboardEvent(
                                    flags | KeyboardFlags::RELEASE,
                                    0x53,
                                ),
                            ]))?;
                        }
                        KeyAction::RemoteDelete | KeyAction::Consume => {}
                    }
                    continue;
                }
                match event {
                    WindowEvent::Close => return Ok(()),
                    WindowEvent::Resize { .. } | WindowEvent::Dpi => {
                        let (width, height) = window.size()?;
                        if width == 0 || height == 0 {
                            continue;
                        }
                        paint.viewport(width.min(8192), height.min(8192))?;
                        needs_pan |= sizing == RdpSizing::Actual;
                        if width < 200 || height < 200 {
                            continue;
                        }
                        if sizing == RdpSizing::Dynamic
                            && let Ok(layout) = desk_size(
                                options,
                                width.min(8192),
                                height.min(8192),
                                window.dpi_pct(),
                                false,
                            )
                        {
                            pending = (layout != last_layout)
                                .then_some((layout, Instant::now() + Duration::from_millis(120)));
                        }
                    }
                    WindowEvent::Pan => needs_pan |= sizing == RdpSizing::Actual,
                    WindowEvent::Key {
                        virtual_key: 0x7b,
                        down,
                        extended: false,
                        ..
                    } => {
                        if down && !f12_down {
                            curtain = !curtain;
                            paint.curtain(curtain);
                            mirrorage_core::loc!(
                                println,
                                "幕帘: {}",
                                "Curtain: {}",
                                if curtain {
                                    mirrorage_core::locale::tr("开启", "On")
                                } else {
                                    mirrorage_core::locale::tr("关闭", "Off")
                                }
                            );
                        }
                        f12_down = down;
                    }
                    WindowEvent::Touch(points) if !options.observe && got_frame => {
                        let size = window.size()?;
                        let now = start.elapsed().as_micros() as u64;
                        for point in points {
                            if let Some((x, y)) = paint.point(size, point.point, false) {
                                touch.push(
                                    point.id.into(),
                                    tphase(point.phase),
                                    i32::from(x),
                                    i32::from(y),
                                    None,
                                    now,
                                );
                            } else if matches!(
                                point.phase,
                                mirrorage_protocol::touch::TouchPhase::Ended
                                    | mirrorage_protocol::touch::TouchPhase::Cancelled
                            ) {
                                touch.cancel_all(now);
                            }
                        }
                        if let Some(event) = touch.take_event(now) {
                            let _ = cmd_tx.try_send(Cmd::Touch(event));
                        }
                    }
                    WindowEvent::TouchCancel if !options.observe => {
                        let now = start.elapsed().as_micros() as u64;
                        touch.cancel_all(now);
                        if let Some(event) = touch.take_event(now) {
                            let _ = cmd_tx.try_send(Cmd::Touch(event));
                        }
                    }
                    event if !options.observe && got_frame => {
                        let batch =
                            input(event, &window, &paint, &mut pressed, options.swap_win_alt)?;
                        if !batch.is_empty() {
                            enqueue(Cmd::Input(batch))?;
                        }
                    }
                    _ => {}
                }
            }
            if needs_pan {
                let scroll = window.pan(paint.width, paint.height)?;
                paint.scroll(scroll);
                let (width, height) = window.size()?;
                paint.viewport(width.min(8192), height.min(8192))?;
                needs_pan = false;
            }
            if let Some(event) = paint.frame_event()
                && (present_ready || window.wait_on(Duration::ZERO, Some(event))?)
            {
                paint.show()?;
                if paint.presents > prev_presents {
                    prev_presents = paint.presents;
                    perf_monitor.record_present(last_frame_ready, Instant::now());
                }
                present_ready = false;
            }
            if let Some(hud) = &mut perf_hud {
                hud.sync_bounds();
                if start.elapsed() >= next_hud_sample {
                    while start.elapsed() >= next_hud_sample {
                        next_hud_sample += Duration::from_secs(1);
                    }
                    let snapshot = perf_monitor.sample(SampleInput {
                        protocol: "RDP",
                        protocol_tone: HudTone::Normal,
                        codec: "RDPGFX",
                        remote_label: mirrorage_core::locale::tr("远端", "PC"),
                        resolution: (paint.width, paint.height),
                        total_bytes: 0,
                        rtt_ms: None,
                        udp_packets: None,
                        video_losses: 0,
                        is_video: true,
                    });
                    hud.update(&snapshot);
                }
            }
            let mut wait = Duration::MAX;
            if !got_frame {
                wait = (TIMEOUT * 2).checked_sub(start.elapsed()).context(
                    mirrorage_core::locale::tr("未收到 RDP AVC 首帧，请确认服务端使用 RDPGFX AVC，且目标能使用 D3D11 硬解", "No initial RDP AVC frame received. Verify that the server uses RDPGFX AVC and D3D11 hardware decoding is available"),
                )?;
            }
            if !options.duration.is_zero() {
                wait = wait.min(options.duration.saturating_sub(start.elapsed()));
            }
            if let Some(frame) = paint.frame_wait() {
                wait = wait.min(frame);
            }
            if let Some(((width, height, scale), when)) = pending {
                let now = Instant::now();
                if now >= when {
                    if cmd_tx.try_send(Cmd::Resize(width, height, scale)).is_ok() {
                        last_layout = (width, height, scale);
                        pending = None;
                    } else {
                        wait = wait.min(Duration::from_millis(10));
                    }
                } else {
                    wait = wait.min((when - now).max(Duration::from_millis(1)));
                }
            }
            // 消费过的交换链信号保留到下一次提交。
            let event = if present_ready {
                None
            } else {
                paint.frame_event()
            };
            present_ready |= window.wait_on(wait, event)?;
        }
        Ok(())
    })();
    cursor.reset(&mut window);
    *connected |= paint.decoded;
    if paint.decoded {
        mirrorage_core::loc!(
            eprintln,
            "RDP 图形帧完成={}，提交呈现={}",
            "RDP graphics frames completed={}, presented={}",
            paint.frames,
            paint.presents
        );
        paint.log_timing();
    }
    let _ = stop_tx.send(true);
    let worker_pin = thread.join().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "RDP 网络线程失败",
            "RDP network worker failed"
        )
    })?;
    if interactive {
        *pin = worker_pin;
    }
    if let Some(latest) = cookies_rx.try_iter().last() {
        *cookie = Some(latest);
    }
    if worker_stopped && let Ok(outcome) = done_rx.try_recv() {
        return outcome;
    }
    result
}

/// 生成光标位置、按钮和扫描码的 fast-path 输入。
fn input(
    event: WindowEvent,
    window: &Window,
    paint: &Paint,
    pressed: &mut u32,
    swap_win_alt: bool,
) -> Result<Vec<FastPathInputEvent>> {
    let mut batch = Vec::new();
    match event {
        WindowEvent::Focus(locks) => batch.push(sync_keys(locks)),
        WindowEvent::Key {
            virtual_key,
            down,
            extended,
            scan_code,
        } => key_packets(
            &mut batch,
            virtual_key,
            scan_code,
            extended,
            down,
            swap_win_alt,
        ),
        WindowEvent::Mouse(mouse) => {
            let size = window.size()?;
            let before = *pressed;
            let hit = paint.point(size, (mouse.x, mouse.y), false);
            let Some((x, y)) = hit.or_else(|| {
                (before != 0)
                    .then(|| paint.point(size, (mouse.x, mouse.y), true))
                    .flatten()
            }) else {
                return Ok(batch);
            };
            let buttons = if hit.is_some() {
                mouse.buttons
            } else {
                mouse.buttons & before
            };
            *pressed = buttons;
            batch.push(mouse_pdu(x, y, PointerFlags::MOVE, 0));
            for (bit, button) in [
                (1, PointerFlags::LEFT_BUTTON),
                (2, PointerFlags::RIGHT_BUTTON),
                (4, PointerFlags::MIDDLE_BUTTON_OR_WHEEL),
            ] {
                if (before ^ buttons) & bit != 0 {
                    let flags = if buttons & bit != 0 {
                        button | PointerFlags::DOWN
                    } else {
                        button
                    };
                    batch.push(mouse_pdu(x, y, flags, 0));
                }
            }
            for (bit, button) in [(8, PointerXFlags::BUTTON1), (16, PointerXFlags::BUTTON2)] {
                if (before ^ buttons) & bit != 0 {
                    let flags = if buttons & bit != 0 {
                        button | PointerXFlags::DOWN
                    } else {
                        button
                    };
                    batch.push(FastPathInputEvent::MouseEventEx(MouseXPdu {
                        flags,
                        x_position: x,
                        y_position: y,
                    }));
                }
            }
        }
        WindowEvent::Scroll {
            dx,
            dy,
            point: Some(point),
        } => {
            let Some((x, y)) = paint.point(window.size()?, point, false) else {
                return Ok(batch);
            };
            for (amount, flags) in [
                (dx, PointerFlags::HORIZONTAL_WHEEL),
                (dy, PointerFlags::VERTICAL_WHEEL),
            ] {
                let roll = (amount * 120.0).round().clamp(-256.0, 255.0) as i16;
                if roll != 0 {
                    batch.push(mouse_pdu(x, y, flags, roll));
                }
            }
        }
        _ => {}
    }
    Ok(batch)
}

/// 构造原生扫描码报文，并处理 Win/Alt 键位交换。
fn key_packets(
    batch: &mut Vec<FastPathInputEvent>,
    virtual_key: u32,
    scan_code: u8,
    extended: bool,
    down: bool,
    swap: bool,
) {
    if virtual_key == 0x13 {
        // Pause 在 RDP fast-path 中需要四个键盘事件。
        if down {
            let ctrl = KeyboardFlags::EXTENDED1;
            let up = KeyboardFlags::RELEASE;
            batch.extend([
                FastPathInputEvent::KeyboardEvent(ctrl, 0x1d),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x45),
                FastPathInputEvent::KeyboardEvent(ctrl | up, 0x1d),
                FastPathInputEvent::KeyboardEvent(up, 0x45),
            ]);
        }
        return;
    }

    let (mapped, extended) = if swap {
        match (virtual_key, extended) {
            (0x12, false) | (0xa4, _) => (0x5b, true),
            (0x12, true) | (0xa5, _) => (0x5c, true),
            (0x5b, _) => (0xa4, false),
            (0x5c, _) => (0xa5, true),
            key => key,
        }
    } else {
        (virtual_key, extended)
    };
    let code = if mapped != virtual_key || scan_code == 0 {
        mirrorage_win::rdpgpu::scancode(mapped)
    } else {
        u32::from(scan_code)
    };
    if code & 0xff == 0 {
        return;
    }
    let mut flags = if down {
        KeyboardFlags::empty()
    } else {
        KeyboardFlags::RELEASE
    };
    if code >> 8 == 0xe1 {
        flags |= KeyboardFlags::EXTENDED1;
    } else if extended || code >> 8 == 0xe0 {
        flags |= KeyboardFlags::EXTENDED;
    }
    batch.push(FastPathInputEvent::KeyboardEvent(flags, code as u8));
}

/// 同步远端键盘锁定状态。
fn sync_keys(locks: u8) -> FastPathInputEvent {
    FastPathInputEvent::SyncEvent(SynchronizeFlags::from_bits_truncate(locks))
}

fn tphase(phase: mirrorage_protocol::touch::TouchPhase) -> TouchPhase {
    use mirrorage_protocol::touch::TouchPhase as Local;
    match phase {
        Local::Began => TouchPhase::Started,
        Local::Moved => TouchPhase::Moved,
        Local::Ended => TouchPhase::Ended,
        Local::Cancelled => TouchPhase::Canceled,
    }
}
fn mouse_pdu(x: u16, y: u16, flags: PointerFlags, roll: i16) -> FastPathInputEvent {
    FastPathInputEvent::MouseEvent(MousePdu {
        flags,
        number_of_wheel_rotation_units: roll,
        x_position: x,
        y_position: y,
    })
}

/// 建立 Rust RDP 连接并运行协议事件循环。
// 等待证书确认，并在关闭窗口或超时后停止连接。
fn ask_fpr(value: [u8; 32], changed: bool, stop: &watch::Receiver<bool>) -> bool {
    let fingerprint = mirrorage_protocol::fingerprint_hex(&value);
    let notice = if changed {
        "RDP服务器证书已更换"
    } else {
        "未知服务器指纹"
    };
    let (answer_tx, answer_rx) = std::sync::mpsc::sync_channel(1);
    let reader = std::thread::Builder::new().spawn(move || {
        let _ = answer_tx.send(trust::ask(&format!("{notice}: {fingerprint}")));
    });
    if reader.is_err() {
        return false;
    }
    let deadline = Instant::now() + CONFIRM_TIME;
    while !*stop.borrow() && Instant::now() < deadline {
        match answer_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(accepted) => return accepted && !*stop.borrow(),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
    false
}

/// 判断证书链错误是否可通过明确确认服务器身份处理。
fn cert_review(reason: &str) -> bool {
    matches!(
        reason,
        "invalid peer certificate: UnknownIssuer" | "invalid peer certificate: BadSignature"
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "selected RDP network session arguments"
)]
async fn link(
    host: &str,
    port: u16,
    mut cfg: Config,
    saved_pin: &mut Option<[u8; 32]>,
    unverified: bool,
    trust_new: bool,
    confirm: Option<watch::Receiver<bool>>,
    allow_udp: bool,
    audio_device: Option<String>,
    drive: Option<WindowsRdpdrBackendFactory>,
    cookie: Option<ServerAutoReconnect>,
    cookies: Sender<ServerAutoReconnect>,
    gfx: GfxChannel,
    wake: usize,
    mut commands: mpsc::Receiver<Cmd>,
    cmd_tx: mpsc::Sender<Cmd>,
    ui: Sender<Ui>,
    clipboard: Option<Box<dyn CliprdrBackendFactory + Send>>,
    mut clip_rx: mpsc::UnboundedReceiver<ClipboardMessage>,
) -> Result<()> {
    let tcp = tokio::time::timeout(TIMEOUT, TcpStream::connect((host, port))).await??;
    tcp.set_nodelay(true)?;
    let pin = *saved_pin;
    let mode = if unverified && pin.is_none() && !trust_new {
        CertificateValidation::DangerouslyAcceptInvalidCertificate
    } else {
        CertificateValidation::Strict
    };
    let needs_review = Arc::new(AtomicBool::new(false));
    let interactive = confirm.is_some();
    let callback: Option<CertificateValidationCallback> =
        if pin.is_some() || trust_new || interactive {
            let needs_review = needs_review.clone();
            Some(Arc::new(move |der: &[u8], _: &str, reason: &str| {
                if pin.is_some_and(|expected| cert_fpr(der) == expected)
                    || (pin.is_none() && trust_new)
                {
                    return true;
                }
                // TLS 仍会验证服务端持有私钥，用户确认前不会发起远程登录。
                let review = interactive && cert_review(reason);
                needs_review.store(review, Ordering::Relaxed);
                review
            }))
        } else {
            None
        };
    let mut udp = Udp {
        transport: None,
        enabled: allow_udp,
        peer: tcp.peer_addr()?,
        host: host.to_owned(),
        tls: ironrdp_rdpeudp_tokio::UdpTlsConfig {
            certificate_validation: mode,
            certificate_validation_callback: None,
            certificate_validation_endpoint: format!("{host}:{port}"),
            windows_pin: None,
        },
        attempted: false,
        measurement: None,
        pending: None,
    };
    cfg.multitransport_flags = allow_udp.then_some(
        MultiTransportFlags::TRANSPORT_TYPE_UDP_FECR | MultiTransportFlags::SOFT_SYNC_TCP_TO_UDP,
    );
    let microphone = cfg.enable_audio_capture;
    let mut connector = ClientConnector::new(cfg, tcp.local_addr()?);
    if let Some(cookie) = cookie {
        connector = connector.with_auto_reconnect_cookie(cookie);
    }
    let dvc = DrdynvcClient::new()
        .with_dynamic_channel(gfx)
        .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new())))
        .with_dynamic_channel(ironrdp::rdpei::RdpeiClient::new(
            10,
            CsReadyFlags::empty(),
            RdpInputProtocolVersion::V101,
        ));
    let playback = rdpchan::playback(audio_device.as_deref());
    connector.attach_static_channel(rdpchan::audio(dvc, cmd_tx, microphone, playback.clone()));
    connector.attach_static_channel(ironrdp::rdpsnd::client::Rdpsnd::new(Box::new(
        RdpsndBackend::with_config(playback),
    )));
    let clip_enabled = clipboard.is_some();
    if let Some(clipboard) = clipboard {
        connector.attach_static_channel(CliprdrClient::new(clipboard.build_cliprdr_backend()));
    }
    let drive_enabled = drive.is_some();
    if let Some(drive) = drive {
        let ids = drive.initial_drives();
        let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Mirrorage".into());
        let channel = Rdpdr::new(Box::new(drive.build()), computer).with_drives(Some(ids));
        connector.attach_static_channel(channel);
    }

    let mut framed = TokioFramed::new(tcp);
    let begin = tokio::time::timeout(
        TIMEOUT,
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await??;
    let (tcp, leftover) = framed.into_inner();
    mirrorage_core::loc!(
        ensure,
        leftover.is_empty(),
        "RDP TLS 升级前收到意外数据",
        "unexpected data before the RDP TLS upgrade"
    );
    let (tls, cert) = tokio::time::timeout(TIMEOUT, async {
        if let Some(callback) = callback {
            ironrdp_tls::upgrade_with_certificate_validation_callback(tcp, host, callback).await
        } else {
            ironrdp_tls::upgrade_with_certificate_validation(tcp, host, mode).await
        }
    })
    .await?
    .context(mirrorage_core::locale::tr(
        "RDP TLS 证书或握手校验失败",
        "RDP TLS certificate or handshake validation failed",
    ))?;
    let peer_der = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .context(mirrorage_core::locale::tr(
            "RDP 服务器未发送证书",
            "RDP server did not send a certificate",
        ))?;
    let value = cert_fpr(peer_der.as_ref());
    let changed = pin.is_some_and(|expected| expected != value);
    if let Some(stop) = confirm
        && (changed || needs_review.load(Ordering::Relaxed))
    {
        mirrorage_core::loc!(
            ensure,
            ask_fpr(value, changed, &stop),
            "RDP 服务器证书未获确认",
            "RDP server certificate was not accepted"
        );
        *saved_pin = Some(value);
        if let Err(error) = trust::save(host, port, &value) {
            mirrorage_core::loc!(
                eprintln,
                "保存 RDP 服务器证书失败: {error}",
                "Failed to save RDP server certificate: {error}"
            );
        }
    } else {
        mirrorage_core::loc!(
            ensure,
            !changed,
            "RDP 服务器证书指纹不匹配",
            "RDP server certificate fingerprint mismatch"
        );
    }
    if trust_new && pin.is_none() {
        send_ui(&ui, wake, Ui::Fingerprint(value));
    }
    udp.tls.certificate_validation = CertificateValidation::Strict;
    udp.tls.windows_pin = Some(value);
    udp.tls.certificate_validation_callback =
        Some(Arc::new(move |der, _, _| cert_fpr(der) == value));
    let key = ironrdp_tls::extract_tls_server_public_key(&cert).context(
        mirrorage_core::locale::tr("RDP 证书缺少公钥", "RDP certificate public key missing"),
    )?;
    let ready = ironrdp_tokio::mark_as_upgraded(begin, &mut connector);
    let mut framed = TokioFramed::new(tls);
    let result = tokio::time::timeout(
        TIMEOUT,
        ironrdp_tokio::connect_finalize_with_multitransport(
            ready,
            connector,
            &mut framed,
            &mut OfflineNla,
            host.to_owned().into(),
            key.to_vec(),
            None,
            async |request, soft_sync| Ok(udp.open(request, soft_sync).await),
        ),
    )
    .await??
    .into_connected()?;
    let io = result.io_channel_id;
    let user = result.user_channel_id;
    let mut input_flags = result.input_flags;
    let soft_sync = result.multitransport_soft_sync();
    let activation = result.activation_factory;
    let mut stage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: user,
        io_channel_id: io,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type: result.compression_type,
        enable_server_pointer: true,
        pointer_software_rendering: false,
    }
    .build();
    if udp.transport.is_some() {
        stage.enable_reliable_udp_dvc_tunnel()?;
    }
    let mut cursor = DecodedImage::new(PixelFormat::BgrA32, 1, 1);
    let mut resize = None;
    // 定期释放过期的剪贴板文件锁并结束超时请求。
    let clip_period = Duration::from_secs(5);
    let mut clip_cleanup =
        tokio::time::interval_at(tokio::time::Instant::now() + clip_period, clip_period);
    clip_cleanup.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // 取出 RDPDR 后台文件操作已完成的结果。
    let drive_period = Duration::from_millis(50);
    let mut drive_updates =
        tokio::time::interval_at(tokio::time::Instant::now() + drive_period, drive_period);
    drive_updates.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if let Some((width, height, scale)) = resize
            && let Some(batch) = stage.prepare_resize(width, height, Some(scale), None)
        {
            let batch = batch?;
            let channel = batch.channel_id();
            udp.send(
                &mut stage,
                &mut framed,
                channel,
                batch.into_messages(),
                false,
            )
            .await?;
            resize = None;
        }
        let selected = stage.reliable_udp_dvc_tunnel_in_use();
        let outputs = tokio::select! {
            packet = framed.read_pdu() => {
                let (action, bytes) = packet?;
                old_graphics(action, &bytes, io)?;
                stage.process(&mut cursor, action, &bytes, None)?
            }
            packet = udp.recv(selected) => {
                let payload = udp.packet(packet, selected).await?;
                if udp.transport.is_none() {
                    stage.disable_reliable_udp_dvc_tunnel()?;
                }
                let Some(packet) = payload else { continue };
                let (batch, outputs) = stage.process_dvc_tunnel(&mut cursor, RELIABLE, &packet)?;
                let channel = batch.channel_id();
                udp.send(&mut stage, &mut framed, channel, batch.into_messages(), true).await?;
                outputs
            }
            _ = clip_cleanup.tick(), if clip_enabled => {
                if let Some(client) = stage.get_svc_processor_mut::<CliprdrClient>() {
                    match client.drive_timeouts() {
                        Ok(messages) => {
                            let frame = stage.process_svc_processor_messages(messages)?;
                            if !frame.is_empty() { framed.write_all(&frame).await?; }
                        }
                        Err(error) => mirrorage_core::loc!(eprintln, "RDP 剪贴板超时清理失败: {error}", "RDP clipboard timeout cleanup failed: {error}"),
                    }
                }
                continue;
            }
            _ = drive_updates.tick(), if drive_enabled => {
                if let Some(drive) = stage.get_svc_processor_mut::<Rdpdr>() {
                    let messages = drive.poll_deferred_messages()?;
                    if !messages.is_empty() {
                        let frame = stage.process_svc_messages_by_name(&Rdpdr::NAME, messages)?;
                        framed.write_all(&frame).await?;
                    }
                }
                continue;
            }
            Some(event) = clip_rx.recv() => {
                let frame = rdpchan::clip_frame(&mut stage, event)?;
                if !frame.is_empty() { framed.write_all(&frame).await?; }
                continue;
            }
            command = commands.recv() => {
                match command {
                    Some(Cmd::Input(mut events)) => {
                        events.retain(|event| match event {
                            FastPathInputEvent::MouseEventEx(_) => input_flags.contains(InputFlags::MOUSEX),
                            FastPathInputEvent::MouseEvent(mouse) if mouse.flags.contains(PointerFlags::HORIZONTAL_WHEEL) => {
                                input_flags.contains(InputFlags::TS_MOUSE_HWHEEL)
                            }
                            _ => true,
                        });
                        if !events.is_empty() {
                            for bytes in encode_fastpath_input(&events)? {
                                framed.write_all(&bytes).await?;
                            }
                        }
                    }
                    Some(Cmd::Resize(width, height, scale)) => {
                        resize = Some((width, height, scale));
                    }
                    Some(Cmd::Touch(event)) => {
                        if let Some(batch) = stage.prepare_rdpei_touch(event) {
                            let batch = batch?;
                            let channel = batch.channel_id();
                            udp.send(&mut stage, &mut framed, channel, batch.into_messages(), false).await?;
                        }
                    }
                    Some(Cmd::Ack(channel, ack)) => {
                        let messages = encode_dvc_messages(channel,
                            vec![Box::new(GfxPdu::FrameAcknowledge(ack))], ChannelFlags::empty())?;
                        udp.send(&mut stage, &mut framed, channel, messages, false).await?;
                    }
                    Some(Cmd::Dvc(channel, messages)) => {
                        udp.send(&mut stage, &mut framed, channel, messages, false).await?;
                    }
                    None => return Ok(()),
                }
                continue;
            }
        };
        for update in outputs {
            match update {
                ActiveStageOutput::ResponseFrame(bytes) => framed.write_all(&bytes).await?,
                ActiveStageOutput::Terminate(reason) => {
                    return Err(mirrorage_core::loc!(
                        anyhow::anyhow,
                        "RDP 会话结束: {reason:?}",
                        "RDP session ended: {reason:?}"
                    ));
                }
                ActiveStageOutput::AutoReconnectCookie(cookie) => {
                    let _ = cookies.send(cookie);
                }
                ActiveStageOutput::PointerBitmap(pointer) => {
                    send_ui(&ui, wake, Ui::Pointer(pointer))
                }
                ActiveStageOutput::PointerDefault => send_ui(&ui, wake, Ui::PointerDefault),
                ActiveStageOutput::PointerHidden => send_ui(&ui, wake, Ui::PointerHidden),
                ActiveStageOutput::MultitransportRequest(request) => {
                    let id = request.request_id;
                    let outcome = udp.open(request, soft_sync).await;
                    if let Some(response) = outcome.response_pdu(id, soft_sync) {
                        framed
                            .write_all(&stage.encode_multitransport_response(&response)?)
                            .await?;
                    }
                    if udp.transport.is_some() {
                        stage.enable_reliable_udp_dvc_tunnel()?;
                    }
                }
                ActiveStageOutput::DeactivateAll => {
                    input_flags = tokio::time::timeout(
                        TIMEOUT,
                        reactivate(&mut framed, &activation, &mut stage, io, user),
                    )
                    .await??;
                }
                _ => {}
            }
        }
    }
}

/// 处理改变远端分辨率时产生的 RDP 重新激活。
async fn reactivate<S: ironrdp_tokio::FramedRead + FramedWrite>(
    framed: &mut ironrdp_tokio::Framed<S>,
    factory: &connector::connection_activation::ConnectionActivationFactory,
    stage: &mut ironrdp::session::ActiveStage,
    io: u16,
    user: u16,
) -> Result<InputFlags> {
    use connector::connection_activation::ConnectionActivationState;

    let mut sequence = factory.create();
    let mut buffer = WriteBuf::new();
    loop {
        ironrdp_tokio::single_sequence_step(framed, &mut sequence, &mut buffer).await?;
        match sequence.connection_activation_state() {
            ConnectionActivationState::Finalized {
                share_id,
                static_channel_chunk_size,
                input_flags,
                ..
            } => {
                mirrorage_core::loc!(
                    ensure,
                    stage.reactivate(io, user, share_id, true, false, static_channel_chunk_size),
                    "RDP 通道块大小无效",
                    "invalid RDP channel chunk size"
                );
                return Ok(input_flags);
            }
            ConnectionActivationState::Redirected { .. } => {
                mirrorage_core::loc!(bail, "RDP 服务器重定向了会话", "RDP redirected the session")
            }
            _ => {}
        }
    }
}

fn send_ui(ui: &Sender<Ui>, wake: usize, message: Ui) {
    let _ = ui.try_send(message);
    post_media_wake(wake);
}

/// 阻止传统像素更新进入软件图形处理。
fn old_graphics(action: Action, bytes: &[u8], io: u16) -> Result<()> {
    if action == Action::FastPath {
        let mut reader = ReadCursor::new(bytes);
        let _: FastPathHeader = decode_cursor(&mut reader)?;
        while !reader.is_empty() {
            let update: FastPathUpdatePdu<'_> = decode_cursor(&mut reader)?;
            if matches!(
                update.update_code,
                UpdateCode::Bitmap
                    | UpdateCode::Palette
                    | UpdateCode::SurfaceCommands
                    | UpdateCode::Orders
            ) {
                mirrorage_core::loc!(
                    bail,
                    "服务器发送了传统 RDP 图形，客户端只接受 RDPGFX AVC420",
                    "Server sent legacy RDP graphics; client only accepts RDPGFX AVC420"
                );
            }
        }
    } else if let Ok(pdu) = ironrdp::pdu::mcs::decode_send_data_indication(bytes)
        && pdu.channel_id == io
        && pdu.user_data.get(2).is_some_and(|ty| ty & 0xf == 7)
        && pdu.user_data.get(14) == Some(&2)
    {
        // 主通道 Share Data 的 pduType2 为 Update 时拒绝旧画面路径。
        mirrorage_core::loc!(
            bail,
            "服务器发送了慢路径位图，客户端只接受 RDPGFX AVC420",
            "Server sent slow-path bitmap; client only accepts RDPGFX AVC420"
        );
    }
    Ok(())
}

/// 只协商 TLS，打印服务端证书指纹供用户核对。
async fn probe(host: &str, port: u16, cfg: Config) -> Result<()> {
    let tcp = TcpStream::connect((host, port)).await?;
    let mut connector = ClientConnector::new(cfg, tcp.local_addr()?);
    let mut framed = TokioFramed::new(tcp);
    ironrdp_tokio::connect_begin(&mut framed, &mut connector).await?;
    let (tcp, _) = framed.into_inner();
    ironrdp_tls::upgrade_with_certificate_validation_callback(
        tcp,
        host,
        Arc::new(|der, _, _| {
            println!(
                "RDP TLS SHA-256 {}",
                mirrorage_protocol::fingerprint_hex(&cert_fpr(der))
            );
            true
        }),
    )
    .await?;
    Ok(())
}

/// 解析 RDP 指纹，仅接受十六进制字符及冒号分隔符。
fn prspin(value: &str) -> Result<[u8; 32]> {
    mirrorage_core::loc!(
        ensure,
        value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b':'),
        "RDP 指纹须为 SHA-256 十六进制",
        "RDP fingerprint must be SHA-256 hexadecimal"
    );
    trust::prsfpr(value).context(mirrorage_core::locale::tr(
        "RDP 指纹须为 SHA-256 十六进制",
        "RDP fingerprint must be SHA-256 hexadecimal",
    ))
}

/// 计算 DER 证书的 SHA-256 指纹。
fn cert_fpr(der: &[u8]) -> [u8; 32] {
    Sha256::digest(der).into()
}

/// 使连接握手中的 DPI 与动态显示布局保持一致。
fn set_dpi(config: &mut Config, scale: u32) {
    let scale = MonitorLayoutEntry::adjust_desktop_scale_factor(scale);
    config.desktop_scale_factor = scale;
    config.device_scale_factor = Some(DeviceScaleFactor::from_desktop_scale_factor(scale).value());
}

/// 请求现代单屏 RDP、NLA 和动态图形通道。
#[allow(deprecated)]
fn config(user: &str, pass: &str, width: u32, height: u32) -> Config {
    let (domain, user) = user
        .split_once('\\')
        .map_or((None, user), |(domain, user)| {
            (Some(domain.to_owned()), user)
        });
    Config {
        desktop_size: DesktopSize {
            width: width as u16,
            height: height as u16,
        },
        monitor_layout: None,
        desktop_scale_factor: 100,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: false,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        credentials: Credentials::UsernamePassword {
            username: user.into(),
            password: pass.into(),
        },
        domain,
        client_build: 0,
        client_name: "Mirrorage".into(),
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: mirrorage_win::rdpgpu::kbd_layout(),
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: None,
        dig_product_id: String::new(),
        client_dir: String::new(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform: MajorPlatformType::WINDOWS,
        hardware_id: None,
        request_data: None,
        autologon: false,
        enable_audio_playback: false,
        enable_audio_capture: false,
        audio_playback_mode: Some(connector::AudioPlaybackMode::Disabled),
        performance_flags: Default::default(),
        license_cache: None,
        timezone_info: Default::default(),
        compression_type: None,
        enable_server_pointer: true,
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: true,
        rdp_version: RdpVersion::V10_12,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 无法建立信任链的证书可提示确认，其他错误仍按 TLS 校验处理。
    #[test]
    fn cert_prompt() {
        assert!(cert_review("invalid peer certificate: UnknownIssuer"));
        assert!(cert_review("invalid peer certificate: BadSignature"));
        assert!(!cert_review("invalid peer certificate: Expired"));
        assert!(!cert_review("invalid peer certificate: Revoked"));
    }

    /// 盘符列表生成原生盘符名，旧目录保持 Share。
    #[test]
    fn rdp_drives() {
        let selected = drv_set(r"d， C:\, D:, f").unwrap();
        assert_eq!(
            selected
                .iter()
                .map(LogicalDrive::letter)
                .collect::<String>(),
            "CDF"
        );
        assert!(drv_set(r"C:\Share Test,D").is_none());
        assert!(drv_set("C,,D").is_none());

        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let root = format!("{system}\\");
        let factory = mkrdpdr(Path::new(&root)).unwrap();
        let drive = LogicalDrive::from_letter(system.chars().next().unwrap()).unwrap();
        assert_eq!(
            factory.initial_drives(),
            vec![(drive.device_id(), drive.display_name())]
        );
        let factory = mkrdpdr(&std::env::temp_dir()).unwrap();
        assert_eq!(factory.initial_drives(), vec![(1, "Share".into())]);
    }

    /// 校验 RDP 指纹的常用格式及非法字符。
    #[test]
    fn pin_fmt() {
        let plain = "AB".repeat(32);
        let separated = format!("aB:{}", "Cd:".repeat(31));
        assert_eq!(prspin(&plain).unwrap(), [0xab; 32]);
        let mut expected = [0xcd; 32];
        expected[0] = 0xab;
        assert_eq!(prspin(&separated).unwrap(), expected);
        assert!(prspin(&format!("{plain} ")).is_err());
        assert!(prspin("AB").is_err());
    }

    /// 核对首次连接和动态布局使用相同的桌面与设备缩放。
    #[test]
    fn dpi_pair() {
        use ironrdp::displaycontrol::pdu::DisplayControlMonitorLayout;

        let mut cfg = config("", "", 1024, 768);
        for scale in [99, 100, 125, 140, 150, 180, 200, 501] {
            set_dpi(&mut cfg, scale);
            let layout = DisplayControlMonitorLayout::new_single_primary_monitor(
                1024,
                768,
                Some(scale),
                None,
            )
            .unwrap();
            let monitor = &layout.monitors()[0];
            assert_eq!(
                Some(cfg.desktop_scale_factor),
                monitor.desktop_scale_factor()
            );
            assert_eq!(
                cfg.device_scale_factor,
                monitor.device_scale_factor().map(|factor| factor.value())
            );
        }
    }

    /// 保留右 Shift 与小键盘导航键的原生位置。
    #[test]
    fn native_keys() {
        let key_packet = |vk, code, ext, down, swap| {
            let mut batch = Vec::new();
            key_packets(&mut batch, vk, code, ext, down, swap);
            batch.pop()
        };
        for (vk, code, ext) in [(0x10, 0x36, false), (0x23, 0x4f, false), (0x23, 0x4f, true)] {
            let flags = if ext {
                KeyboardFlags::EXTENDED
            } else {
                KeyboardFlags::empty()
            };
            assert!(matches!(
                key_packet(vk, code, ext, true, false),
                Some(FastPathInputEvent::KeyboardEvent(actual, scan)) if actual == flags && scan == code
            ));
            assert!(matches!(
                key_packet(vk, code, ext, false, false),
                Some(FastPathInputEvent::KeyboardEvent(actual, scan))
                    if actual == flags | KeyboardFlags::RELEASE && scan == code
            ));
        }
        assert!(matches!(
            key_packet(0x12, 0x38, false, true, true),
            Some(FastPathInputEvent::KeyboardEvent(
                KeyboardFlags::EXTENDED,
                0x5b
            ))
        ));
    }

    /// 验证 Pause 的四个 fast-path 事件和本地释放抑制。
    #[test]
    fn pause_events() {
        let mut events = Vec::new();
        key_packets(&mut events, 0x13, 0x45, false, true, false);
        key_packets(&mut events, 0x13, 0x45, false, false, false);
        let ctrl = KeyboardFlags::EXTENDED1;
        let up = KeyboardFlags::RELEASE;
        assert_eq!(
            events,
            [
                FastPathInputEvent::KeyboardEvent(ctrl, 0x1d),
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x45),
                FastPathInputEvent::KeyboardEvent(ctrl | up, 0x1d),
                FastPathInputEvent::KeyboardEvent(up, 0x45),
            ]
        );
    }
}
