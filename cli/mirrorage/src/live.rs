//! 在线 Apple 高性能会话与 Windows 上屏。

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crossbeam_channel::{bounded, unbounded};
use mirrorage_media::{VideoAccessUnit, VideoEvent};
use mirrorage_protocol::display::DisplayLayout;
use mirrorage_protocol::input::{
    ENCRYPTED_POINTER, Gesture, GestureState, INPUT_EVENT, enc_ptr, enckey, scrl_whl,
};
use mirrorage_protocol::message::{DRAG_EVENT, fl_drg};
use mirrorage_protocol::pasteboard::DragFile;
use mirrorage_protocol::touch::{HID_REPORT, TouchReport, TouchState};
use mirrorage_protocol::{
    AuthMode, COMMAND_START_RECEIVE, CONTROL_ALLOWED, ClientMessage, Clipboard, Credentials,
    HEARTBEAT, HandshakeError, ITEM_TYPE_FILE, ITEM_TYPE_FOLDER, ItemTotals, MacDate, MediaReply,
    OBSERVE_ONLY, Offer, OfferOptions, PASTEBOARD_CHANGED, POINTER_HIDDEN, POINTER_SHOWN,
    VirtualDisplay, WireItem, clipboard_fetch, data_message, end_message, item_info_message,
    new_item_message, pasteboard_message, posix_mode, start_message, status_name,
};
use mirrorage_session::{
    AppleClient, CoordCmd, MediaCoordinator, MediaEvent, MediaStream, Outbox, SessionChoice,
    SessionError, SessionEvent, SessionOptions,
};
use mirrorage_win::drop_source::{DragCancel, drg_out};
use mirrorage_win::keysym::keysym_for_key;
use mirrorage_win::{
    AudioPlayer, Codec, ColorSpace, FileDrag, FramePresenter, HudTone, PerfHud, RenderSession,
    Renderer, SystemCursor, Window, WindowEvent,
};
use rand::{RngCore, rngs::OsRng};

use crate::perf_hud::{PerfMonitor, SampleInput};

use crate::standard_cursor::StandardCursor;
use crate::trust::{self, prsfpr};
use crate::{
    cursor_theme, default_cursors, download, mac_cursors,
    options::{CursorStyle, MouseMode, Options, RenderScale, VideoRate},
};

/// 媒体时间基，与 Apple 视频 RTP 时间戳一致。
const VIDEO_CLOCK_RATE: i32 = 24_000;

const SERVER_FLAG_OBSERVE_ONLY: u32 = 1;
/// 暂停接入原生触点。
const APPLE_TOUCH_ENABLED: bool = false;

/// 连接、协商媒体并在窗口中呈现。
pub fn run(options: &Options, downloaded: &mut bool) -> Result<()> {
    let dll = options.dll.as_deref().filter(|_| !options.no_media);
    let mut preloaded_renderer = if options.bands > 1
        && let Some(dll) = dll
    {
        let loader = Renderer::load(dll).context(mirrorage_core::locale::tr(
            "检查多条带渲染 DLL",
            "Check multi-band renderer DLL",
        ))?;
        if !loader.has_bands() {
            mirrorage_core::loc!(
                bail,
                "--bands 4 需要带多条带接口的渲染 DLL",
                "--bands 4 requires a renderer DLL with multi-band support"
            );
        }
        Some(loader)
    } else {
        None
    };
    let mut display = match (options.display.as_deref(), options.encode_scale) {
        (Some(value), _) => Some(parse_virtual_display(
            value,
            options.display_density.unwrap_or(1),
        )?),
        (None, Some(scale)) => Some(scale_virtual_display(scale, options.width, options.height)?),
        (None, None) => None,
    };
    if let Some(display) = &mut display {
        display.hdr = options.hdr;
        if let Some(rate) = options.max_fps {
            display.refresh_rate = f64::from(rate as u32);
        }
        if let Some(scale) = options.encode_scale {
            mirrorage_core::loc!(
                println,
                "Mac 源画布请求: {}x{} 倍率={scale} 刷新率={}Hz",
                "Mac source canvas requested: {}x{} scale={scale} refresh={}Hz",
                display.width,
                display.height,
                display.refresh_rate
            );
        }
    }
    let session_choice = parse_session_choice(&options.session);
    let host = options.host.clone().unwrap_or_default();
    let host_key = format!("{host}:{}", options.port);
    let password = match options
        .password
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        Some(password) => password.to_string(),
        None => mirrorage_win::load_password(&host, options.port)
            .context(mirrorage_core::locale::tr(
                "读取已保存密码",
                "Read saved password",
            ))?
            .context(mirrorage_core::locale::tr(
                "需要 --password 或已保存的密码；可用 --save-password 保存",
                "Use --password or a saved password; --save-password saves it",
            ))?,
    };
    let stored_fingerprint = trust::load()
        .get(&host_key)
        .and_then(|value| prsfpr(value).ok());
    let explicit_fingerprint = options.fingerprint.as_deref().map(prsfpr).transpose()?;
    let trusted_fingerprint = explicit_fingerprint.or(stored_fingerprint);
    let mut session = SessionOptions {
        host: host.clone(),
        port: options.port,
        auth: AuthMode::Account,
        credentials: Credentials::new(
            options.username.clone().unwrap_or_default(),
            password.clone(),
        ),
        trusted_fingerprint,
        allow_unverified: options.allow_unverified,
        trust_new: options.trust_new,
        observe: options.observe,
        clipboard: options.clipboard,
        mirror_frames: options.no_media,
        display,
        session_choice,
        client_name: "Mirrorage Rust CLI".into(),
        ..SessionOptions::default()
    };
    if let Some(quality) = options.quality {
        session.encodings = quality.encs();
    }

    println!("[阶段] 正在连接主机...");
    let mut client = connect_with_trust(&session, trusted_fingerprint, trust::confirm).context(
        mirrorage_core::locale::tr("连接 Apple 屏幕共享", "Connect to Apple Screen Sharing"),
    )?;
    if options.download.is_some() && !*downloaded {
        let info = client.server_info();
        if !info.accepts(mirrorage_protocol::filecopy::MESSAGE_TYPE)
            || info.flags & SERVER_FLAG_OBSERVE_ONLY != 0
        {
            mirrorage_core::loc!(
                bail,
                "远端会话未开放 Apple 文件下载",
                "Remote session does not expose Apple file download"
            );
        }
    }
    if options.save_password {
        match mirrorage_win::save_password(&host, options.port, &password) {
            Ok(()) => mirrorage_core::loc!(println, "已保存服务器密码", "Server password saved"),
            Err(error) => mirrorage_core::loc!(
                eprintln,
                "保存服务器密码失败: {error}",
                "Failed to save server password: {error}"
            ),
        }
    }
    let auth = client.auth();
    mirrorage_core::loc!(
        println,
        "认证: {} 指纹={}",
        "Authentication: {} fingerprint={}",
        client.server_info().security_type,
        auth.server_fingerprint
            .map(|fingerprint| mirrorage_protocol::fingerprint_hex(&fingerprint))
            .unwrap_or_else(|| mirrorage_core::locale::tr("无", "None").into())
    );
    if options.trust_new
        && let Some(fingerprint) = auth.server_fingerprint
    {
        match trust::save(&session.host, session.port, &fingerprint) {
            Ok(()) => mirrorage_core::loc!(
                println,
                "已保存服务器指纹: {}",
                "Server fingerprint saved: {}",
                mirrorage_protocol::fingerprint_hex(&fingerprint)
            ),
            Err(error) => mirrorage_core::loc!(
                eprintln,
                "保存服务器指纹失败: {error}",
                "Failed to save server fingerprint: {error}"
            ),
        }
    }
    let local_ip = client.local_addr()?.ip();
    let remote_ip = client.peer_addr()?.ip();
    let apple_scroll = client.server_info().accepts(INPUT_EVENT);
    let apple_touch = APPLE_TOUCH_ENABLED
        && client.server_info().accepts(HID_REPORT)
        && client.server_info().flags & SERVER_FLAG_OBSERVE_ONLY == 0;
    let pointer_key = client
        .server_info()
        .accepts(ENCRYPTED_POINTER)
        .then(|| client.inpt_key());
    let accepts_filecopy = client
        .server_info()
        .accepts(mirrorage_protocol::filecopy::MESSAGE_TYPE);
    let apple_drag = options.apple_drop
        && pointer_key.is_some()
        && client.server_info().accepts(DRAG_EVENT)
        && accepts_filecopy
        && client.server_info().flags & SERVER_FLAG_OBSERVE_ONLY == 0;

    if options.apple_drop && !apple_drag {
        mirrorage_core::loc!(
            bail,
            "远端会话未开放 Apple 原生拖放",
            "Remote session does not expose native Apple drag-and-drop"
        );
    }

    let audio = if let Some(dll) = dll {
        let opened = match std::env::var_os("MIRRORAGE_AUDIO_CONVERT") {
            Some(value) => {
                let rate = value.to_string_lossy().parse().unwrap_or(48_000);
                AudioPlayer::opn_forced(dll, options.sync_video, rate)
            }
            None => AudioPlayer::opn_device(dll, options.sync_video, options.audio_device.clone()),
        };
        match opened {
            Ok(player) => Some(player),
            Err(error) => {
                mirrorage_core::loc!(
                    eprintln,
                    "系统音频不可用: {error}",
                    "System audio unavailable: {error}"
                );
                None
            }
        }
    } else {
        None
    };
    // 媒体光标声明：远程模式随视频发送，本地模式关闭视频内光标并由本机渲染
    let local_cursor = options.mouse_mode == MouseMode::Local || options.cursor_theme.is_some();
    let cursor_style = if options.cursor_theme.is_some() {
        CursorStyle::Default
    } else {
        options.cursor_style
    };
    let cursor_in_video = !local_cursor && std::env::var_os("MIRRORAGE_NO_CURSOR").is_none();
    let offer_options = OfferOptions {
        cursor_in_video,
        maximum_frame_rate: options.max_fps.map_or(0, |rate| rate as u32),
        maximum_bitrate: options
            .max_bitrate
            .map_or(0, |mbps| u64::from(mbps) * 1_000_000),
        fps60: matches!(options.max_fps, Some(VideoRate::Fps60)),
        pixel_formats: options.pixel_formats,
        hdr: options.hdr,
        audio: audio.is_some(),
        tiles_per_frame: options.bands,
        video_mode: options.video_mode.to_protocol(),
        ..OfferOptions::default()
    };
    let offer = Offer::new(offer_options.clone()).context(mirrorage_core::locale::tr(
        "构建媒体 Offer",
        "Build media offer",
    ))?;
    let mut coord = MediaCoordinator::new(offer, client.server_info(), options.clipboard);
    if let Some(display) = session.display {
        coord
            .set_virtual_display(display)
            .context(mirrorage_core::locale::tr(
                "设置虚拟显示器",
                "Set virtual display",
            ))?;
    }
    let mut standard_mode = options.no_media;
    let media_session = if options.no_media {
        mirrorage_core::loc!(
            println,
            "已跳过媒体流，使用标准画面",
            "Media stream skipped; using standard framebuffer"
        );
        None
    } else {
        println!("[阶段] 正在协商媒体流...");
        match client.start_media_stream(&mut coord) {
            Ok(session) => {
                mirrorage_core::loc!(
                    println,
                    "媒体协商: 端口 v={} a={} 画布={}x{} ssrc={:#x} 条带={}",
                    "Media negotiated: ports v={} a={} canvas={}x{} ssrc={:#x} bands={}",
                    session.ports.video.port,
                    session.ports.audio.port,
                    session.answer.width,
                    session.answer.height,
                    session.answer.ssrc,
                    session.answer.tiles_per_frame
                );
                Some(session)
            }
            Err(error) => {
                if coord.is_busy() {
                    mirrorage_core::loc!(
                        eprintln,
                        "媒体协商等待接管: {error}",
                        "Media negotiation awaiting control: {error}"
                    );
                } else {
                    mirrorage_core::loc!(
                        eprintln,
                        "媒体协商失败: {error}；回退到标准画面",
                        "Media negotiation failed: {error}; falling back to standard framebuffer"
                    );
                }
                if let Err(error) = client.enable_frame_mirroring() {
                    mirrorage_core::loc!(
                        eprintln,
                        "回退标准画面失败: {error}",
                        "Fallback to standard framebuffer failed: {error}"
                    );
                }
                standard_mode = true;
                None
            }
        }
    };
    let (framebuffer_width, framebuffer_height) = client.framebuffer().size();
    let mut remote_width = media_session
        .as_ref()
        .map(|session| session.answer.width.max(1))
        .unwrap_or(framebuffer_width.max(1));
    let mut remote_height = media_session
        .as_ref()
        .map(|session| session.answer.height.max(1))
        .unwrap_or(framebuffer_height.max(1));
    let mut presenter =
        standard_mode.then(|| FramePresenter::new(framebuffer_width, framebuffer_height));
    let mut system_cursor: Option<SystemCursor> = None;
    let mut pointer_hidden = false;
    let mut shift_down = false;

    let (window_sender, window_events) = unbounded();
    let title = format!("Mirrorage - {}", options.host.as_deref().unwrap_or("Apple"));
    let mut window = Window::create_with(
        &title,
        options.width,
        options.height,
        options.window_mode.to_win(),
        move |event| {
            let _ = window_sender.send(event);
        },
    )
    .context(mirrorage_core::locale::tr("创建窗口", "Create window"))?;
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
    let mut theme_cursors: HashMap<String, SystemCursor> = HashMap::new();
    if local_cursor || standard_mode {
        if !standard_mode && cursor_style == CursorStyle::Default {
            if let Some(theme_dir) = &options.cursor_theme {
                match cursor_theme::load_theme_cursors(theme_dir, f64::from(window.dpi_scale())) {
                    Ok(bitmaps) => {
                        for (role, bmp) in bitmaps {
                            if let Ok(sys) =
                                SystemCursor::new(bmp.width, bmp.height, bmp.hotspot, &bmp.bgra)
                            {
                                theme_cursors.insert(role, sys);
                            }
                        }
                    }
                    Err(error) => mirrorage_core::loc!(
                        eprintln,
                        "加载主题光标失败: {error}",
                        "Failed to load theme cursor: {error}"
                    ),
                }
            } else {
                theme_cursors = default_cursors::build_default_cursors(window.dpi_scale());
            }
            if let Some(default_sys) = theme_cursors.get("default") {
                window.set_cursor(Some(default_sys.handle()));
            } else {
                window.set_default_cursor();
            }
        } else {
            window.set_default_cursor();
        }
    }
    let wake_handle = window.wake_handle();
    let wake: Arc<dyn Fn() + Send + Sync> =
        Arc::new(move || mirrorage_win::window::post_media_wake(wake_handle));
    let mut media = match media_session {
        Some(session) => Some(
            MediaStream::start(
                session,
                local_ip,
                remote_ip,
                Some(Arc::clone(&wake)),
                audio.as_ref().map(AudioPlayer::sndr),
            )
            .context(mirrorage_core::locale::tr(
                "启动 UDP 媒体流",
                "Start UDP media stream",
            ))?,
        ),
        None => None,
    };

    let (mut control_reader, mut writer) = client.split().context(mirrorage_core::locale::tr(
        "拆分控制通道",
        "Split control channel",
    ))?;
    let control_socket = writer.raw_socket();
    let outbox = Outbox::new();
    let writer_outbox = outbox.clone();
    let writer_thread = std::thread::Builder::new()
        .name("mirrorage-writer".into())
        .spawn(move || {
            let result = writer_outbox.run(|bytes| writer.write_raw(bytes));
            let _ = writer.shutdown();
            result
        })
        .context(mirrorage_core::locale::tr(
            "启动控制写入线程",
            "Start control writer thread",
        ))?;
    if let Some(id) = options.display_id {
        coord
            .select_display(id)
            .context(mirrorage_core::locale::tr("选择显示器", "Select display"))?;
        flush_coord(&mut coord, &outbox, media.as_ref())?;
    }
    if options.clipboard {
        outbox
            .push(clipboard_fetch(1).to_vec(), false)
            .context(mirrorage_core::locale::tr(
                "请求剪贴板",
                "Request clipboard",
            ))?;
    }
    if standard_mode {
        let message = ClientMessage::FramebufferUpdateRequest {
            incremental: false,
            x: 0,
            y: 0,
            width: u16::try_from(framebuffer_width).unwrap_or(u16::MAX),
            height: u16::try_from(framebuffer_height).unwrap_or(u16::MAX),
        }
        .to_bytes()
        .context(mirrorage_core::locale::tr(
            "编码帧缓冲请求",
            "Encode framebuffer request",
        ))?;
        outbox
            .push(message, false)
            .context(mirrorage_core::locale::tr(
                "请求帧缓冲",
                "Request framebuffer",
            ))?;
    }
    let downloads = download::Downloads::default();
    let mac_arrow_rx = if !standard_mode
        && local_cursor
        && cursor_style == CursorStyle::None
        && accepts_filecopy
    {
        Some(mac_cursors::start_prepare(
            downloads.clone(),
            outbox.clone(),
            Arc::clone(&wake),
            window.dpi_scale(),
        ))
    } else {
        None
    };
    let mut download_worker = if !*downloaded
        && let Some((source, directory)) = options
            .download
            .as_deref()
            .zip(options.download_to.as_deref())
    {
        Some(download::strt(
            downloads.clone(),
            source,
            directory,
            outbox.clone(),
            Arc::clone(&wake),
        )?)
    } else {
        None
    };
    let (control_sender, control_events) = bounded(64);
    let control_stop = Arc::new(AtomicBool::new(false));
    let control_stop_thread = Arc::clone(&control_stop);
    let control_wake = Arc::clone(&wake);
    let control_downloads = downloads.clone();
    let control_thread = std::thread::Builder::new()
        .name("mirrorage-control".into())
        .spawn(move || {
            loop {
                let event = match control_reader.read_event() {
                    Ok(SessionEvent::FileCopy(message)) => {
                        let Some(message) = control_downloads.fwd(message) else {
                            continue;
                        };
                        SessionEvent::FileCopy(message)
                    }
                    Ok(event) => event,
                    Err(error) => {
                        if !control_stop_thread.load(Ordering::Relaxed) {
                            control_wake();
                            return Err(error);
                        }
                        break;
                    }
                };
                match control_sender.try_send(event) {
                    Ok(()) => control_wake(),
                    Err(error) if error.is_disconnected() => break,
                    Err(_) => {}
                }
            }
            Ok(())
        })
        .context(mirrorage_core::locale::tr(
            "启动控制读取线程",
            "Start control reader thread",
        ))?;

    let mut renderer: Option<RenderSession> = None;
    let mut pointer = (0_i32, 0_i32);
    let mut drag = DragState {
        key: pointer_key,
        ..DragState::default()
    };
    if apple_drag {
        window.drag_on();
    }
    let mut remote_files = Vec::new();
    let mut drop_src: Option<DragOut> = None;
    let mut gestures = GestureState::default();
    let mut gesture_events = [0_u64; 3];
    let mut touches = TouchState::default();
    let mut touch_layout: Option<DisplayLayout> = None;
    let mut touch_active = false;
    if apple_scroll && let Err(error) = window.gst_on() {
        mirrorage_core::loc!(
            eprintln,
            "触屏手势不可用: {error}",
            "Touchscreen gestures unavailable: {error}"
        );
    }
    let mut sent_buttons = 0_u8;
    let mut observing = options.observe;
    let mut last_status: Option<u16> = None;
    let mut clipboard_seq = mirrorage_win::clipboard_sequence();
    let mut clipboard_echo = 1_u32;
    let mut last_sent_text: Option<String> = None;
    let mut last_sent_png: Option<Vec<u8>> = None;
    let mut last_sent_rtf: Option<Vec<u8>> = None;
    let mut next_clipboard_check = Duration::ZERO;
    let mut upload = None;
    let mut download_result = Ok(());
    let mut gdi_errors = 0_u64;
    let mut paint_requests = 0_u64;
    let mut last_paint_request = Duration::ZERO;
    let mut curtain = options.curtain;
    let mut standard_frames = 0_u64;
    let mut frame_size = (0_u32, 0_u32);
    let mut next_frame_report = Duration::from_secs(5);
    let started = Instant::now();
    let mut stopped = false;
    let mut media_batch = VecDeque::new();
    let mut sync_waits = 0_u64;
    let mut formats = 0_u64;
    let probe = std::env::var_os("MIRRORAGE_PROBE").is_some();
    let mut deferred_submits = 0_u64;
    let mut enc_to_submit: Vec<u64> = Vec::new();
    let mut assemble_ms: Vec<u64> = Vec::new();
    let mut access_units = 0_u64;
    let mut first_access_unit = true;
    let mut decode_errors = 0_u64;
    let mut decoded_frames = 0_u64;
    let mut prior_presents = 0_u64;
    let mut perf_monitor = PerfMonitor::new();
    let mut next_hud_sample = Duration::from_secs(1);
    let mut hud_udp_packets: Option<(u64, u64)> = None;
    let mut hud_video_bytes = 0_u64;
    let mut hud_video_losses = 0_u64;
    let mut hud_rtt_ms: Option<f64> = None;
    let mut first_present_reported = false;

    if options.capture_system_keys {
        window.set_capture_system_keys(true);
    }

    'run: loop {
        if !options.duration.is_zero() && started.elapsed() >= options.duration {
            break;
        }
        if control_thread.is_finished() {
            break;
        }
        if !window.pump() {
            break;
        }
        for event in window_events.try_iter() {
            match event {
                WindowEvent::Close => break 'run,
                WindowEvent::Resize { width, height } => {
                    if let Some(renderer) = &renderer {
                        let (width, height) = options.render_scale.dims(width, height);
                        if let Err(error) = renderer.resize(width, height) {
                            mirrorage_core::loc!(
                                eprintln,
                                "调整交换链失败: {error}",
                                "Failed to resize swap chain: {error}"
                            );
                        }
                    }
                }
                WindowEvent::Mouse(mouse) => {
                    let (window_width, window_height) =
                        window.size().unwrap_or((options.width, options.height));
                    let (x, y) = if standard_mode {
                        let frame = if frame_size.0 != 0 {
                            frame_size
                        } else {
                            (framebuffer_width, framebuffer_height)
                        };
                        map_frame_point(mouse.x, mouse.y, (window_width, window_height), frame)
                    } else {
                        (
                            scale_point(mouse.x, window_width, remote_width),
                            scale_point(mouse.y, window_height, remote_height),
                        )
                    };
                    // 输入坐标按布局缩放反算。
                    let (x, y) = MediaCoordinator::map_input((x, y), coord.input_scale());
                    pointer = (x, y);
                    if !observing && !drag.actv() && drop_src.is_none() {
                        let buttons = (mouse.buttons & 7) as u8;
                        let motion = buttons == sent_buttons;
                        // Apple 菜单跟踪使用与点击相同的指针报文。
                        let message = btn_msg(pointer_key.as_ref(), buttons, (x, y), 0)?;
                        outbox
                            .push(message, motion)
                            .context(mirrorage_core::locale::tr(
                                "发送指针事件",
                                "Send pointer event",
                            ))?;
                        sent_buttons = buttons;
                    }
                }
                WindowEvent::Scroll { dx, dy, .. } => {
                    if !observing {
                        if apple_scroll {
                            if dx != 0.0 || dy != 0.0 {
                                let delta = (-30.0 * f64::from(dx), 30.0 * f64::from(dy));
                                outbox.push(scrl_whl(pointer, delta), false).context(
                                    mirrorage_core::locale::tr(
                                        "发送双轴滚轮事件",
                                        "Send horizontal and vertical scroll event",
                                    ),
                                )?;
                            }
                        } else {
                            send_scroll(&outbox, dy, pointer, sent_buttons);
                        }
                    }
                }
                WindowEvent::Gesture(point, gesture, phase) => {
                    if !observing {
                        let size = window.size().unwrap_or((options.width, options.height));
                        let frame = if standard_mode && frame_size.0 != 0 {
                            frame_size
                        } else {
                            (remote_width, remote_height)
                        };
                        let mapped = map_frame_point(point.0, point.1, size, frame);
                        let mapped = MediaCoordinator::map_input(mapped, coord.input_scale());
                        outbox
                            .push(gestures.gst_msg(mapped, gesture, phase), false)
                            .context(mirrorage_core::locale::tr(
                                "发送触屏手势",
                                "Send touchscreen gesture",
                            ))?;
                        let kind = match gesture {
                            Gesture::Magnify(_) => 0,
                            Gesture::Rotate(_) => 1,
                            Gesture::Pan(_, _) => 2,
                        };
                        gesture_events[kind] += 1;
                    }
                }
                WindowEvent::Touch(batch) => {
                    if touch_active && let Some(layout) = &touch_layout {
                        let size = window.size().unwrap_or((options.width, options.height));
                        let frame = (
                            u32::from(layout.framebuffer_width),
                            u32::from(layout.framebuffer_height),
                        );
                        let updated = batch.into_iter().map(|mut touch| {
                            touch.point =
                                map_frame_point(touch.point.0, touch.point.1, size, frame);
                            touch
                        });
                        snd_touch(&outbox, touches.upd(layout, updated))?;
                    }
                }
                WindowEvent::TouchCancel => snd_touch(&outbox, touches.cncl())?,
                WindowEvent::Key {
                    virtual_key,
                    down,
                    extended,
                    scan_code,
                } => {
                    if virtual_key == 0x10 {
                        shift_down = down;
                    }
                    if virtual_key == 0x1b
                        && let Some(drag) = &drop_src
                    {
                        if down {
                            drag.cancelled.cncl();
                        }
                        continue;
                    }
                    if virtual_key == 0x7B && down && !extended {
                        curtain = !curtain;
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
                        if !curtain && let Some(renderer) = &renderer {
                            let _ = renderer.reset();
                        }
                        if curtain && let Some(presenter) = presenter.as_ref() {
                            let client = window.size().unwrap_or((options.width, options.height));
                            let _ = presenter.clear(window.hwnd(), client);
                        }
                        continue;
                    }
                    if !observing {
                        let keysym = keysym_for_key(
                            virtual_key,
                            extended,
                            shift_down,
                            Window::caps_lock_on(),
                            options.swap_win_alt,
                        );
                        if let Some(message) =
                            kymsg(pointer_key.as_ref(), scan_code, extended, keysym, down).context(
                                mirrorage_core::locale::tr("编码按键事件", "Encode key event"),
                            )?
                        {
                            outbox
                                .push(message, false)
                                .context(mirrorage_core::locale::tr(
                                    "发送按键事件",
                                    "Send key event",
                                ))?;
                        }
                    }
                }
                WindowEvent::NextDisplay => {
                    if let Some(id) = coord.nxt_dspl() {
                        mirrorage_core::loc!(
                            println,
                            "请求切换显示器: ID={id}",
                            "Request display switch: ID={id}"
                        );
                        coord
                            .select_display(id)
                            .context(mirrorage_core::locale::tr("切换显示器", "Switch display"))?;
                        flush_coord(&mut coord, &outbox, media.as_ref())?;
                    }
                }
                WindowEvent::Char(_) | WindowEvent::Focus(_) => {}
                WindowEvent::FilesDropped(paths) => {
                    for path in &paths {
                        mirrorage_core::loc!(
                            println,
                            "拖入文件: {}",
                            "File dropped: {}",
                            path.display()
                        );
                    }
                    if let Some(destination) = &options.drop_path {
                        que_upld(&mut upload, &outbox, destination.clone(), paths);
                    }
                }
                WindowEvent::FileDrag(event) if !observing => {
                    let size = window.size().unwrap_or((options.width, options.height));
                    let frame = if standard_mode && frame_size.0 != 0 {
                        frame_size
                    } else {
                        (remote_width, remote_height)
                    };
                    let scale = coord.input_scale();
                    let map = |(x, y)| {
                        MediaCoordinator::map_input(map_frame_point(x, y, size, frame), scale)
                    };
                    match event {
                        FileDrag::Enter(paths, point) => drag.bgn(&outbox, paths, map(point))?,
                        FileDrag::Move(point) => drag.stp(&outbox, map(point), false)?,
                        FileDrag::Drop(point) => drag.stp(&outbox, map(point), true)?,
                        FileDrag::Leave => drag.cncl(&outbox)?,
                        FileDrag::Files(_) => {}
                    }
                }
                WindowEvent::FileDrag(_) | WindowEvent::Pan | WindowEvent::Dpi => {}
                WindowEvent::Paint => {
                    if standard_mode
                        && (paint_requests == 0
                            || started.elapsed() >= last_paint_request + Duration::from_secs(1))
                    {
                        last_paint_request = started.elapsed();
                        paint_requests += 1;
                        let message = ClientMessage::FramebufferUpdateRequest {
                            incremental: false,
                            x: 0,
                            y: 0,
                            width: u16::try_from(framebuffer_width).unwrap_or(u16::MAX),
                            height: u16::try_from(framebuffer_height).unwrap_or(u16::MAX),
                        }
                        .to_bytes()
                        .context(mirrorage_core::locale::tr(
                            "编码重绘请求",
                            "Encode redraw request",
                        ))?;
                        outbox
                            .push(message, false)
                            .context(mirrorage_core::locale::tr("请求重绘", "Request redraw"))?;
                    }
                }
            }
        }
        if options.clipboard && started.elapsed() >= next_clipboard_check {
            next_clipboard_check = started.elapsed() + Duration::from_millis(500);
            let current = mirrorage_win::clipboard_sequence();
            if current != clipboard_seq {
                clipboard_seq = current;
                match mirrorage_win::read_text() {
                    Ok(Some(text))
                        if !text.is_empty() && Some(&text) != last_sent_text.as_ref() =>
                    {
                        let message =
                            pasteboard_message(&Clipboard::new_text(&text), clipboard_echo)
                                .context(mirrorage_core::locale::tr(
                                    "编码粘贴板",
                                    "Encode clipboard",
                                ))?;
                        clipboard_echo = clipboard_echo.wrapping_add(1);
                        outbox
                            .push(message, false)
                            .context(mirrorage_core::locale::tr("发送粘贴板", "Send clipboard"))?;
                        last_sent_text = Some(text);
                        last_sent_png = None;
                    }
                    Ok(None) => match mirrorage_win::read_rtf() {
                        Ok(Some(rtf)) if Some(&rtf) != last_sent_rtf.as_ref() => {
                            let message =
                                pasteboard_message(&Clipboard::new_rtf(&rtf), clipboard_echo)
                                    .context(mirrorage_core::locale::tr(
                                        "编码 RTF 粘贴板",
                                        "Encode RTF clipboard",
                                    ))?;
                            clipboard_echo = clipboard_echo.wrapping_add(1);
                            outbox
                                .push(message, false)
                                .context(mirrorage_core::locale::tr(
                                    "发送 RTF 粘贴板",
                                    "Send RTF clipboard",
                                ))?;
                            last_sent_rtf = Some(rtf);
                            last_sent_text = None;
                            last_sent_png = None;
                        }
                        Ok(None) => match mirrorage_win::read_image() {
                            Ok(Some((uti, data))) if Some(&data) != last_sent_png.as_ref() => {
                                let message = pasteboard_message(
                                    &Clipboard::new_image(uti, &data),
                                    clipboard_echo,
                                )
                                .context(
                                    mirrorage_core::locale::tr(
                                        "编码图像粘贴板",
                                        "Encode clipboard image",
                                    ),
                                )?;
                                clipboard_echo = clipboard_echo.wrapping_add(1);
                                outbox
                                    .push(message, false)
                                    .context(mirrorage_core::locale::tr(
                                        "发送图像粘贴板",
                                        "Send clipboard image",
                                    ))?;
                                last_sent_png = Some(data);
                                last_sent_text = None;
                                last_sent_rtf = None;
                            }
                            Ok(_) => {}
                            Err(error) => mirrorage_core::loc!(
                                eprintln,
                                "读取剪贴板图像失败: {error}",
                                "Failed to read clipboard image: {error}"
                            ),
                        },
                        Ok(Some(_)) => {}
                        Err(error) => mirrorage_core::loc!(
                            eprintln,
                            "读取剪贴板 RTF 失败: {error}",
                            "Failed to read clipboard RTF: {error}"
                        ),
                    },
                    Ok(Some(_)) => {}
                    Err(error) => mirrorage_core::loc!(
                        eprintln,
                        "读取本地剪贴板失败: {error}",
                        "Failed to read local clipboard: {error}"
                    ),
                }
            }
        }
        if let Some(rx) = &mac_arrow_rx
            && let Ok(bmp) = rx.try_recv()
            && let Ok(sys) = SystemCursor::new(bmp.width, bmp.height, bmp.hotspot, &bmp.bgra)
        {
            if !pointer_hidden && system_cursor.is_none() {
                window.set_cursor(Some(sys.handle()));
            }
            theme_cursors.insert("default".to_owned(), sys);
            mirrorage_core::loc!(
                println,
                "Mac 默认高清 Arrow 光标已就绪",
                "Mac default high-resolution Arrow cursor ready"
            );
        }
        let mut announce_display = None;
        // 控制通道事件：协调器驱动媒体状态机，其余就地处理。
        for event in control_events.try_iter() {
            if let SessionEvent::DisplayLayout(layout) = &event {
                announce_display = Some((
                    u32::from(layout.framebuffer_width).max(1),
                    u32::from(layout.framebuffer_height).max(1),
                    layout.current,
                    layout
                        .displays
                        .iter()
                        .map(|display| display.id)
                        .collect::<Vec<_>>(),
                ));
            }
            if drive_coord(&mut coord, &event, &outbox, media.as_ref())? && media.is_none() {
                restart_media(
                    &mut coord,
                    &mut media,
                    local_ip,
                    remote_ip,
                    &wake,
                    audio.as_ref(),
                )?;
                if media.is_some() {
                    standard_mode = false;
                    presenter = None;
                    if !local_cursor {
                        window.set_cursor(None);
                        system_cursor = None;
                    }
                    mirrorage_core::loc!(println, "媒体流已重建", "Media stream restarted");
                }
            }
            match event {
                SessionEvent::Pasteboard(pasteboard) if options.clipboard => {
                    if let Some(text) = pasteboard.text()
                        && Some(&text) != last_sent_text.as_ref()
                    {
                        match mirrorage_win::write_text(&text) {
                            Ok(()) => {
                                clipboard_seq = mirrorage_win::clipboard_sequence();
                                last_sent_text = Some(text.clone());
                                last_sent_png = None;
                                mirrorage_core::loc!(
                                    println,
                                    "粘贴板已写入本地剪贴板: {} 字符",
                                    "Pasteboard copied to local clipboard: {} characters",
                                    text.chars().count()
                                );
                            }
                            Err(error) => mirrorage_core::loc!(
                                eprintln,
                                "写入本地剪贴板失败: {error}",
                                "Failed to write local clipboard: {error}"
                            ),
                        }
                    } else if let Some(rtf) = pasteboard.rtf() {
                        match mirrorage_win::write_rtf(rtf) {
                            Ok(()) => {
                                clipboard_seq = mirrorage_win::clipboard_sequence();
                                last_sent_rtf = Some(rtf.to_vec());
                                last_sent_text = None;
                                last_sent_png = None;
                                mirrorage_core::loc!(
                                    println,
                                    "粘贴板 RTF 已写入本地剪贴板: {} 字节",
                                    "RTF pasteboard copied to local clipboard: {} bytes",
                                    rtf.len()
                                );
                            }
                            Err(error) => mirrorage_core::loc!(
                                eprintln,
                                "写入剪贴板 RTF 失败: {error}",
                                "Failed to write RTF clipboard: {error}"
                            ),
                        }
                    } else if let Some((uti, data)) = pasteboard.image() {
                        match mirrorage_win::write_image(window.hwnd(), uti, data) {
                            Ok(()) => {
                                clipboard_seq = mirrorage_win::clipboard_sequence();
                                last_sent_png = Some(data.to_vec());
                                last_sent_text = None;
                                mirrorage_core::loc!(
                                    println,
                                    "粘贴板图像已写入本地剪贴板: {uti} {} 字节",
                                    "Image pasteboard copied to local clipboard: {uti} {} bytes",
                                    data.len()
                                );
                            }
                            Err(error) => mirrorage_core::loc!(
                                eprintln,
                                "写入剪贴板图像失败: {error}",
                                "Failed to write clipboard image: {error}"
                            ),
                        }
                    }
                    let flavors: usize =
                        pasteboard.items.iter().map(|item| item.flavors.len()).sum();
                    let bytes: usize = pasteboard
                        .items
                        .iter()
                        .flat_map(|item| &item.flavors)
                        .map(|flavor| flavor.data.len())
                        .sum();
                    mirrorage_core::loc!(
                        println,
                        "粘贴板: 条目={} 表示={flavors} 数据={bytes}",
                        "Pasteboard: items={} formats={flavors} data={bytes}",
                        pasteboard.items.len()
                    );
                }
                SessionEvent::DisplayLayout(layout) if apple_touch => {
                    if touch_layout.as_ref() != Some(&layout) {
                        snd_touch(&outbox, touches.cncl())?;
                        touch_layout = Some(layout);
                    }
                }
                SessionEvent::MediaReply(MediaReply::Answer(answer), _) => {
                    remote_width = answer.width.max(1);
                    remote_height = answer.height.max(1);
                }
                SessionEvent::MediaStream(_) | SessionEvent::MediaReply(_, _) => {}
                SessionEvent::Cursor(cursor) if cursor.width > 0 => {
                    mirrorage_core::loc!(
                        println,
                        "光标: id={} 尺寸={}x{} 热点=({}, {})",
                        "Cursor: id={} size={}x{} hotspot=({}, {})",
                        cursor.cache_id,
                        cursor.width,
                        cursor.height,
                        cursor.hotspot_x,
                        cursor.hotspot_y
                    );
                    if standard_mode || local_cursor {
                        let std_cursor = StandardCursor::fingerprint(
                            cursor.width,
                            cursor.height,
                            cursor.hotspot_x,
                            cursor.hotspot_y,
                            &cursor.pixels,
                        )
                        .and_then(StandardCursor::from_fingerprint);
                        if !standard_mode && cursor_style == CursorStyle::Native {
                            if !pointer_hidden {
                                let native = std_cursor.map_or(
                                    mirrorage_win::NativeCursor::Arrow,
                                    StandardCursor::to_native,
                                );
                                window.set_native_cursor(native);
                            }
                        } else if !standard_mode && cursor_style == CursorStyle::Default {
                            let role = if options.cursor_theme.is_some() {
                                std_cursor.map_or("default", StandardCursor::role_name)
                            } else {
                                default_cursors::default_role_for(std_cursor)
                            };
                            if let Some(sys) = theme_cursors
                                .get(role)
                                .or_else(|| theme_cursors.get("default"))
                                && !pointer_hidden
                            {
                                window.set_cursor(Some(sys.handle()));
                            }
                        } else if !standard_mode
                            && cursor_style == CursorStyle::None
                            && std_cursor == Some(StandardCursor::Arrow)
                            && let Some(sys) = theme_cursors.get("default")
                        {
                            if !pointer_hidden {
                                window.set_cursor(Some(sys.handle()));
                            }
                        } else {
                            let scale = if local_cursor { window.dpi_scale() } else { 1 };
                            match SystemCursor::new_scaled(
                                cursor.width,
                                cursor.height,
                                (u32::from(cursor.hotspot_x), u32::from(cursor.hotspot_y)),
                                &cursor.pixels,
                                scale,
                            ) {
                                Ok(system) => {
                                    if !pointer_hidden {
                                        window.set_cursor(Some(system.handle()));
                                    }
                                    system_cursor = Some(system);
                                }
                                Err(error) => mirrorage_core::loc!(
                                    eprintln,
                                    "创建系统光标失败: {error}",
                                    "Failed to create system cursor: {error}"
                                ),
                            }
                        }
                    }
                }
                SessionEvent::FileCopy(message) => {
                    mirrorage_core::loc!(
                        println,
                        "文件复制: 命令={} 会话={} 负载={} 字节",
                        "File copy: command={} session={} payload={} bytes",
                        message.command,
                        message.session,
                        message.body.len()
                    );
                }
                SessionEvent::DropDestination(id, destination) if !observing => {
                    if let Some(job) = drag.dst(id, destination) {
                        mirrorage_core::loc!(
                            println,
                            "Apple 拖拽落点已确认: {id}",
                            "Apple drag-and-drop target confirmed: {id}"
                        );
                        que_upld(&mut upload, &outbox, job.destination, job.paths);
                    }
                }
                SessionEvent::RemoteDrag(id, clipboard) if apple_drag && !observing && id != 0 => {
                    remote_files.clear();
                    if let Some(clipboard) = clipboard {
                        remote_files.extend(clipboard.drg_fls());
                        mirrorage_core::loc!(
                            println,
                            "Apple 远端拖拽: {} 项文件",
                            "Apple remote drag: {} files",
                            remote_files.len()
                        );
                    }
                }
                SessionEvent::FramePixels {
                    width,
                    height,
                    rect,
                    pixels,
                } if standard_mode => {
                    standard_frames += 1;
                    frame_size = (width, height);
                    if curtain {
                        continue;
                    }
                    let message = ClientMessage::FramebufferUpdateRequest {
                        incremental: true,
                        x: 0,
                        y: 0,
                        width: u16::try_from(width).unwrap_or(u16::MAX),
                        height: u16::try_from(height).unwrap_or(u16::MAX),
                    }
                    .to_bytes()
                    .context(mirrorage_core::locale::tr(
                        "编码帧缓冲请求",
                        "Encode framebuffer request",
                    ))?;
                    outbox
                        .push(message, false)
                        .context(mirrorage_core::locale::tr(
                            "请求下一帧",
                            "Request next frame",
                        ))?;
                    if let Some(presenter) = presenter.as_mut() {
                        presenter.resize(width, height);
                        let client = window.size().unwrap_or((options.width, options.height));
                        if let Err(error) = presenter.present(
                            window.hwnd(),
                            (rect.x, rect.y, rect.width, rect.height),
                            &pixels,
                            client,
                        ) {
                            gdi_errors += 1;
                            if gdi_errors <= 3 {
                                mirrorage_core::loc!(
                                    eprintln,
                                    "GDI 绘制失败: {error}",
                                    "GDI drawing failed: {error}"
                                );
                            }
                        }
                    }
                }
                SessionEvent::AppleStatus(code) => {
                    if code == HEARTBEAT {
                        continue;
                    }
                    if code == PASTEBOARD_CHANGED && options.clipboard {
                        outbox.push(clipboard_fetch(1).to_vec(), false).context(
                            mirrorage_core::locale::tr("请求剪贴板", "Request clipboard"),
                        )?;
                        mirrorage_core::loc!(
                            println,
                            "状态: 粘贴板变更，已重新请求",
                            "Status: clipboard changed; requested again"
                        );
                        continue;
                    }
                    if code == OBSERVE_ONLY {
                        observing = true;
                        drag.pending = None;
                        remote_files.clear();
                        if let Some(drag) = &drop_src {
                            drag.cancelled.cncl();
                        }
                    } else if code == CONTROL_ALLOWED {
                        observing = false;
                    } else if code == POINTER_HIDDEN {
                        pointer_hidden = true;
                        if local_cursor {
                            window.set_cursor(None);
                        }
                    } else if code == POINTER_SHOWN {
                        pointer_hidden = false;
                        if local_cursor {
                            if let Some(system) = &system_cursor {
                                window.set_cursor(Some(system.handle()));
                            } else {
                                window.set_default_cursor();
                            }
                        }
                    }
                    if last_status != Some(code) {
                        last_status = Some(code);
                        mirrorage_core::loc!(
                            println,
                            "状态: {}（{code}）",
                            "Status: {} ({code})",
                            status_name(code).unwrap_or(mirrorage_core::locale::tr(
                                "未知状态",
                                "Unknown status"
                            ))
                        );
                    }
                }
                _ => {}
            }
        }
        if apple_touch {
            let enabled = !observing
                && touch_layout.as_ref().is_some_and(|layout| {
                    !layout.displays.is_empty()
                        && (layout.version <= 2 || layout.session_state & 4 != 0)
                });
            if enabled != touch_active {
                match window.touch_on(enabled) {
                    Ok(()) => {
                        touch_active = enabled;
                        if !enabled {
                            if observing {
                                let _ = touches.cncl();
                            } else {
                                snd_touch(&outbox, touches.cncl())?;
                            }
                        }
                    }
                    Err(error) => {
                        mirrorage_core::loc!(
                            eprintln,
                            "原生触屏不可用: {error}",
                            "Native touchscreen unavailable: {error}"
                        );
                        touch_layout = None;
                    }
                }
            }
        }
        if drop_src
            .as_ref()
            .is_some_and(|drag| drag.worker.is_finished())
            && let Some(drag) = drop_src.take()
        {
            drag.dne();
            window.drg_src(false);
        }
        if !observing
            && drop_src.is_none()
            && sent_buttons & 1 != 0
            && !remote_files.is_empty()
            && window.drg_xit()
        {
            window.drg_src(true);
            sent_buttons &= !1;
            let id = OsRng.next_u32() % 0x7fff_ffff + 1;
            outbox.push(fl_drg(id, &[])?, false)?;
            outbox.push(
                btn_msg(pointer_key.as_ref(), sent_buttons, pointer, 0)?,
                false,
            )?;
            match DragOut::strt(
                window.thrd_id(),
                std::mem::take(&mut remote_files),
                downloads.clone(),
                outbox.clone(),
                Arc::clone(&wake),
            ) {
                Ok(drag) => drop_src = Some(drag),
                Err(error) => {
                    window.drg_src(false);
                    mirrorage_core::loc!(
                        eprintln,
                        "启动 Windows 拖放失败: {error}",
                        "Failed to start Windows drag-and-drop: {error}"
                    );
                }
            }
        }
        if drag.exprd() {
            drag.cncl(&outbox)?;
            mirrorage_core::loc!(
                eprintln,
                "Apple 拖拽未收到远端落点",
                "Apple drag-and-drop target was not received"
            );
        }
        if let Some(stream) = &media {
            while media_batch.len() < 32
                && let Some(event) = stream.try_recv()
            {
                let due = if options.sync_video
                    && !curtain
                    && let Some(audio) = &audio
                    && let MediaEvent::Video(VideoEvent::AccessUnit(unit)) = &event
                    && !unit.discontinuity
                    && let Some(source) = unit.sender_time
                {
                    let now = Instant::now();
                    let wait = audio.vdo_wait(source, now);
                    sync_waits += u64::from(!wait.is_zero());
                    (!wait.is_zero()).then(|| now + wait)
                } else {
                    None
                };
                media_batch.push_back((event, due));
            }
        }
        let may_have_media = media_batch.len() == 32;
        while let Some((_, due)) = media_batch.front() {
            if !curtain && media_batch.len() <= 3 && due.is_some_and(|due| Instant::now() < due) {
                break;
            }
            let (event, held) = media_batch.pop_front().expect(mirrorage_core::locale::tr(
                "媒体队列非空",
                "Media queue must not be empty",
            ));
            match event {
                MediaEvent::Video(VideoEvent::Format(format)) => {
                    formats += 1;
                    mirrorage_core::loc!(
                        println,
                        "视频格式: bands={} height={} 参数集={}",
                        "Video format: bands={} height={} parameter sets={}",
                        format.bands,
                        format.height,
                        format.parameter_sets.len()
                    );
                    if let Some(render) = renderer.take() {
                        prior_presents += render.presented();
                    }
                    let dll = dll.context(mirrorage_core::locale::tr(
                        "高性能画面需要渲染 DLL",
                        "High-performance video requires a renderer DLL",
                    ))?;
                    let loader = match preloaded_renderer.take() {
                        Some(loader) => loader,
                        None => Renderer::load(dll).with_context(|| {
                            mirrorage_core::loc!(format, "加载 {}", "Load {}", dll.display())
                        })?,
                    };
                    let render = loader
                        .opn_bands(
                            window.hwnd(),
                            options.adapter,
                            VIDEO_CLOCK_RATE,
                            Codec::Hevc,
                            &format.parameter_sets,
                            format.bands,
                        )
                        .context(mirrorage_core::locale::tr(
                            "打开渲染会话",
                            "Open render session",
                        ))?;
                    render.set_color(ColorSpace::Bt709, options.full_range);
                    // 垂直同步默认关闭，避免等待刷新周期
                    render.set_vsync(std::env::var_os("MIRRORAGE_VSYNC").is_some());
                    if options.render_scale != RenderScale::Full {
                        let (width, height) = window.size().context(mirrorage_core::locale::tr(
                            "读取渲染窗口尺寸",
                            "Read render-window dimensions",
                        ))?;
                        let (width, height) = options.render_scale.dims(width, height);
                        render
                            .resize(width, height)
                            .context(mirrorage_core::locale::tr(
                                "设置渲染比例",
                                "Set render scale",
                            ))?;
                    }
                    renderer = Some(render);
                    if format.height > 0 {
                        remote_height = format.height;
                    }
                }
                MediaEvent::Video(VideoEvent::AccessUnit(unit)) => {
                    access_units += 1;
                    coord.note_video();
                    if curtain {
                        continue;
                    }
                    if unit.sync
                        && unit.discontinuity
                        && let Some(renderer) = &renderer
                    {
                        let _ = renderer.reset();
                    }
                    if first_access_unit {
                        first_access_unit = false;
                        mirrorage_core::loc!(
                            println,
                            "首个访问单元: {} 字节 pts={} sync={}",
                            "First access unit: {} bytes pts={} sync={}",
                            unit.data.len()
                                + unit.parts.iter().map(|part| part.data.len()).sum::<usize>(),
                            unit.timestamp,
                            unit.sync
                        );
                    }
                    if let Some(renderer) = &renderer {
                        let arrival = Instant::now();
                        perf_monitor.record_ready(unit.first_ms.map(|ms| ms as f64));
                        if probe {
                            let stream = unit.sender_time.map_or(0, |time| time.raw());
                            println!("probe_stream,v,{},{stream}", mirrorage_win::qpc_now());
                        }
                        if held.is_some() {
                            deferred_submits += 1;
                        }
                        // 组包与排队耗时
                        if probe && let Some(elapsed) = unit.first_ms {
                            enc_to_submit.push(elapsed);
                            assemble_ms.push(unit.assembled.saturating_sub(
                                mirrorage_media::tcp_now_ms().saturating_sub(elapsed),
                            ));
                        }
                        match psh_frame(renderer, &unit) {
                            Ok(count) => {
                                let count_u64 = count.max(0) as u64;
                                decoded_frames += count_u64;
                                if count > 0 {
                                    perf_monitor.record_present(arrival, Instant::now());
                                    if !first_present_reported {
                                        first_present_reported = true;
                                        println!("[阶段] 首帧已呈现");
                                    }
                                }
                            }
                            Err(error) => {
                                decode_errors += 1;
                                if decode_errors <= 3 {
                                    mirrorage_core::loc!(
                                        eprintln,
                                        "解码失败: {error}",
                                        "Decode failed: {error}"
                                    );
                                }
                            }
                        }
                    }
                }
                MediaEvent::Stats(stats) => {
                    let received = u64::from(stats.received);
                    let lost = stats.lost.max(0) as u64;
                    hud_udp_packets = Some((received, received + lost));
                    hud_video_bytes = stats.video_bytes;
                    hud_video_losses = lost;
                    hud_rtt_ms = stats.rtt_ms.map(|ms| ms as f64);
                    mirrorage_core::loc!(
                        println,
                        "统计: 收包={} 丢包={} 损坏={} 同步={} FIR={} RCTL={} 队列丢弃={} AU={} 解码={} 上屏={} 失败={} 视频负载字节={} 往返={:?}ms{}",
                        "Statistics: received={} lost={} corrupt={} sync={} FIR={} RCTL={} queue dropped={} AU={} decoded={} presented={} errors={} video payload bytes={} RTT={:?}ms{}",
                        stats.received,
                        stats.lost,
                        stats.damaged,
                        stats.sync,
                        stats.fir,
                        stats.rctl,
                        stats.overflows,
                        access_units,
                        decoded_frames,
                        prior_presents
                            + renderer.as_ref().map(RenderSession::presented).unwrap_or(0),
                        decode_errors,
                        stats.video_bytes,
                        stats.rtt_ms,
                        format_tcp(mirrorage_win::tcp_stats_raw(control_socket))
                    );
                }
                MediaEvent::Restart => {
                    if coord.reconfigure() {
                        mirrorage_core::loc!(
                            println,
                            "媒体静默: 重新下发显示器配置",
                            "Media silent: resending display configuration"
                        );
                        flush_coord(&mut coord, &outbox, media.as_ref())?;
                    }
                }
                MediaEvent::Stopped(error) => {
                    if let Some(error) = &error {
                        mirrorage_core::loc!(
                            eprintln,
                            "媒体流停止: {error}",
                            "Media stream stopped: {error}"
                        );
                    }
                    drop(media.take());
                    for command in coord.on_stopped(error, coord.peer_ms()) {
                        apply_coord(command, &outbox, None)?;
                    }
                    flush_coord(&mut coord, &outbox, None)?;
                    if coord.is_busy() {
                        // 等待占用方释放，稍后在主循环超时重试。
                        continue;
                    }
                    if coord.active() {
                        restart_media(
                            &mut coord,
                            &mut media,
                            local_ip,
                            remote_ip,
                            &wake,
                            audio.as_ref(),
                        )?;
                        if media.is_some() {
                            mirrorage_core::loc!(println, "媒体流已重建", "Media stream restarted");
                            continue;
                        }
                    }
                    stopped = true;
                }
            }
        }
        if stopped {
            break 'run;
        }
        for command in coord.retry_if_elapsed(coord.peer_ms()) {
            apply_coord(command, &outbox, None)?;
        }
        if let Some((width, height, current, displays)) = announce_display {
            mirrorage_core::loc!(
                println,
                "显示器布局: framebuffer={width}x{height} 当前={current} ID={displays:?}",
                "Display layout: framebuffer={width}x{height} current={current} ID={displays:?}"
            );
            if !standard_mode {
                remote_width = width;
                remote_height = height;
            }
        }
        if standard_mode && started.elapsed() >= next_frame_report {
            mirrorage_core::loc!(
                println,
                "标准画面: 帧={standard_frames} 尺寸={}x{} 绘制失败={gdi_errors} 重绘请求={paint_requests}",
                "Standard framebuffer: frames={standard_frames} dimensions={}x{} draw errors={gdi_errors} redraw requests={paint_requests}",
                frame_size.0,
                frame_size.1
            );
            next_frame_report += Duration::from_secs(5);
        }
        if download_worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
            && let Some(worker) = download_worker.take()
        {
            download_result = download::done(worker).map(|()| *downloaded = true);
            if download_result.is_err() {
                break 'run;
            }
        }
        if let Some(hud) = &mut perf_hud {
            hud.sync_bounds();
            if started.elapsed() >= next_hud_sample {
                while started.elapsed() >= next_hud_sample {
                    next_hud_sample += Duration::from_secs(1);
                }
                let tcp = mirrorage_win::tcp_stats_raw(control_socket);
                let tcp_bytes = tcp.map_or(0, |s| s.bytes_in);
                let tcp_rtt_ms = tcp.map(|s| f64::from(s.rtt_us) / 1000.0);
                let snapshot = perf_monitor.sample(SampleInput {
                    protocol: if standard_mode { "VNC" } else { "Apple VNC" },
                    protocol_tone: if standard_mode {
                        HudTone::Warn
                    } else {
                        HudTone::Good
                    },
                    codec: if standard_mode { "Raw" } else { "HEVC" },
                    remote_label: mirrorage_core::locale::tr("组包", "Assemble"),
                    resolution: (remote_width, remote_height),
                    total_bytes: hud_video_bytes + tcp_bytes,
                    rtt_ms: hud_rtt_ms.or(tcp_rtt_ms),
                    udp_packets: if standard_mode { None } else { hud_udp_packets },
                    video_losses: hud_video_losses,
                    is_video: !standard_mode,
                });
                hud.update(&snapshot);
            }
        }
        // 等待窗口消息或媒体期限。
        if let Some(&(_, Some(due))) = media_batch.front() {
            let wait = due.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                window.wait(wait.max(Duration::from_millis(1)))?;
            }
        } else if !may_have_media {
            window.wait(Duration::from_millis(100))?;
        }
    }
    drop(media);
    drop(audio);
    drop(system_cursor);
    control_stop.store(true, Ordering::Relaxed);
    downloads.cls();
    outbox.close();
    if let Some(drag) = drop_src {
        drag.cancelled.cncl();
        drag.dne();
    }
    if let Some(upload) = upload {
        drop(upload.pending);
        let _ = upload.worker.join();
    }
    let _ = writer_thread.join();
    let control_result = control_thread.join().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "控制读线程异常退出",
            "Control reader thread terminated unexpectedly"
        )
    })?;
    if let Some(worker) = download_worker {
        download_result = download::done(worker).map(|()| *downloaded = true);
    }
    let presented = prior_presents + renderer.as_ref().map(RenderSession::presented).unwrap_or(0);
    mirrorage_core::loc!(
        println,
        "probe_hold: 受同步推迟提交={deferred_submits} 请求延后={sync_waits}",
        "probe_hold: sync-deferred submissions={deferred_submits} delayed requests={sync_waits}"
    );
    assemble_ms.sort_unstable();
    if !assemble_ms.is_empty() {
        let mid = assemble_ms.len() / 2;
        let high = (assemble_ms.len() - 1) * 95 / 100;
        mirrorage_core::loc!(
            println,
            "probe_asm: 首包到组包 P50={}ms P95={}ms",
            "probe_asm: first packet to assembly P50={}ms P95={}ms",
            assemble_ms[mid],
            assemble_ms[high]
        );
    }
    enc_to_submit.sort_unstable();
    if !enc_to_submit.is_empty() {
        let pick = |fraction: usize| enc_to_submit[(enc_to_submit.len() - 1) * fraction / 100];
        mirrorage_core::loc!(
            println,
            "probe_enc: 样本={} 首包到提交 P50={}ms P95={}ms 最大={}ms",
            "probe_enc: samples={} first packet to submission P50={}ms P95={}ms max={}ms",
            enc_to_submit.len(),
            pick(50),
            pick(95),
            enc_to_submit[enc_to_submit.len() - 1]
        );
    }
    mirrorage_core::loc!(
        println,
        "媒体统计: 格式={formats} AU={access_units} 解码帧={decoded_frames} 上屏={presented} 解码失败={decode_errors}",
        "Media statistics: formats={formats} AU={access_units} decoded={decoded_frames} presented={presented} decode errors={decode_errors}"
    );
    if options.sync_video {
        mirrorage_core::loc!(
            println,
            "音画同步: 请求延后视频提交={sync_waits}",
            "AV sync: delayed video submissions={sync_waits}"
        );
    }
    let total_gestures = gesture_events.iter().sum::<u64>();
    if total_gestures != 0 {
        let [magnify, rotate, pan] = gesture_events;
        mirrorage_core::loc!(
            println,
            "已发送触屏手势: {total_gestures} 捏合={magnify} 旋转={rotate} 平移={pan}",
            "Touchscreen gestures sent: {total_gestures} pinch={magnify} rotation={rotate} pan={pan}"
        );
    }
    control_result.context(mirrorage_core::locale::tr(
        "控制通道读取失败",
        "Failed to read control channel",
    ))?;
    download_result?;
    if stopped {
        mirrorage_core::loc!(bail, "媒体流已停止", "Media stream stopped");
    }
    Ok(())
}

/// 提交一帧的解码数据。
fn psh_frame(renderer: &RenderSession, unit: &VideoAccessUnit) -> mirrorage_win::Result<i32> {
    if unit.parts.is_empty() {
        return renderer.push(&unit.data, unit.timestamp, unit.sync);
    }
    let mut presented = 0;
    for (index, part) in unit.parts.iter().enumerate() {
        presented += renderer.psh_band(
            &part.data,
            unit.timestamp,
            part.sync,
            part.index,
            index + 1 == unit.parts.len(),
        )?;
    }
    Ok(presented)
}

/// 发送触点更新。
fn snd_touch(outbox: &Outbox, reports: [Option<TouchReport>; 2]) -> Result<()> {
    for report in reports.into_iter().flatten() {
        outbox
            .push(report.bytes.to_vec(), report.motion)
            .context(mirrorage_core::locale::tr(
                "发送原生触点",
                "Send native touch contacts",
            ))?;
    }
    Ok(())
}

/// 格式化 TCP 统计为统计行后缀；系统不支持时为空。
fn format_tcp(stats: Option<mirrorage_win::TcpStats>) -> String {
    let Some(stats) = stats else {
        return String::new();
    };
    mirrorage_core::loc!(
        format,
        " TCP RTT={:.1}ms 最小={:.1}ms 收={}KiB 发={}KiB 重传={}B",
        " TCP RTT={:.1}ms min={:.1}ms received={}KiB sent={}KiB retransmitted={}B",
        f64::from(stats.rtt_us) / 1000.0,
        f64::from(stats.min_rtt_us) / 1000.0,
        stats.bytes_in / 1024,
        stats.bytes_out / 1024,
        stats.bytes_retrans
    )
}

/// FileCopy 发送分块。
const FILE_COPY_CHUNK: usize = 64 << 10;
/// 目录节点标志。
const NODE_FLAG_DIRECTORY: u16 = 0x0010;

/// 待发送条目。
struct PlannedItem {
    source: std::path::PathBuf,
    name: String,
    is_dir: bool,
    level: u16,
    size: u64,
    modified: MacDate,
}

/// 读取修改时间为 Mac 日期。
fn mac_modified(metadata: &std::fs::Metadata) -> MacDate {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| MacDate::from_unix(duration.as_secs() as i64, duration.subsec_nanos()))
        .unwrap_or(MacDate::ZERO)
}

/// 递归收集目录内容（深度优先，目录先于内容）。
fn collect_directory(
    directory: &std::path::Path,
    level: u16,
    items: &mut Vec<PlannedItem>,
    totals: &mut ItemTotals,
) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .with_context(|| {
            mirrorage_core::loc!(
                format,
                "读取目录 {}",
                "Read directory {}",
                directory.display()
            )
        })?
        .collect::<std::io::Result<Vec<_>>>()
        .with_context(|| {
            mirrorage_core::loc!(
                format,
                "读取目录 {}",
                "Read directory {}",
                directory.display()
            )
        })?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = entry.metadata().with_context(|| {
            mirrorage_core::loc!(format, "读取元数据 {}", "Read metadata {}", path.display())
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if metadata.is_dir() {
            items.push(PlannedItem {
                source: path.clone(),
                name,
                is_dir: true,
                level,
                size: 0,
                modified: mac_modified(&metadata),
            });
            totals.folders += 1;
            collect_directory(&path, level + 1, items, totals)?;
        } else if metadata.is_file() {
            items.push(PlannedItem {
                source: path,
                name,
                is_dir: false,
                level,
                size: metadata.len(),
                modified: mac_modified(&metadata),
            });
            totals.files += 1;
            totals.logical += metadata.len();
            totals.physical += (metadata.len() + 4095) & !4095;
        }
    }
    Ok(())
}

/// 本地拖拽状态。
#[derive(Default)]
struct DragState {
    key: Option<[u8; 16]>,
    id: u32,
    pending: Option<LocalDrag>,
}

/// 拖拽中的本地文件。
struct LocalDrag {
    paths: Vec<PathBuf>,
    point: (i32, i32),
    ended: Option<Instant>,
}

impl DragState {
    /// 发送文件拖拽公告。
    fn bgn(&mut self, outbox: &Outbox, paths: Vec<PathBuf>, point: (i32, i32)) -> Result<()> {
        self.cncl(outbox)?;
        let names = paths
            .iter()
            .map(|path| path.file_name().and_then(|name| name.to_str()))
            .collect::<Option<Vec<_>>>();
        let Some(names) = names.filter(|names| !names.is_empty()) else {
            return Ok(());
        };
        self.id = OsRng.next_u32() % 0x7fff_ffff + 1;
        let message = match fl_drg(self.id, &names) {
            Ok(message) => message,
            Err(error) => {
                mirrorage_core::loc!(
                    eprintln,
                    "编码 Apple 拖拽失败: {error}",
                    "Failed to encode Apple drag-and-drop: {error}"
                );
                return Ok(());
            }
        };
        outbox.push(btn_msg(self.key.as_ref(), 1, point, 1)?, false)?;
        outbox.push(message, false)?;
        self.pending = Some(LocalDrag {
            paths,
            point,
            ended: None,
        });
        mirrorage_core::loc!(
            println,
            "Apple 本地拖拽已开始: {}",
            "Apple local drag started: {}",
            self.id
        );
        Ok(())
    }

    /// 转发拖拽位置与释放。
    fn stp(&mut self, outbox: &Outbox, point: (i32, i32), release: bool) -> Result<()> {
        if let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.ended.is_none())
        {
            if point != pending.point || release {
                if release {
                    outbox.push(btn_msg(self.key.as_ref(), 1, point, 0)?, false)?;
                }
                outbox.push(
                    pointer_message(u8::from(!release), point.0, point.1)?,
                    !release,
                )?;
            }
            pending.point = point;
            pending.ended = release.then(Instant::now);
        }
        Ok(())
    }

    /// 取消远端拖拽。
    fn cncl(&mut self, outbox: &Outbox) -> Result<()> {
        if let Some(pending) = self.pending.take() {
            outbox.push(fl_drg(self.id, &[])?, false)?;
            if pending.ended.is_none() {
                outbox.push(btn_msg(self.key.as_ref(), 0, pending.point, 1)?, false)?;
            }
        }
        Ok(())
    }

    /// 匹配远端落点。
    fn dst(&mut self, id: u32, path: Vec<u8>) -> Option<UploadJob> {
        if id != self.id || self.pending.as_ref()?.ended.is_none() {
            return None;
        }
        let destination = String::from_utf8(path).ok()?;
        if !destination.starts_with('/') || destination.contains('\0') {
            return None;
        }
        Some(UploadJob {
            destination,
            paths: self.pending.take()?.paths,
        })
    }

    /// 检查拖拽是否进行中。
    fn actv(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|drag| drag.ended.is_none())
    }

    /// 检查拖拽落点超时。
    fn exprd(&self) -> bool {
        self.pending
            .as_ref()
            .and_then(|drag| drag.ended)
            .is_some_and(|ended| ended.elapsed() >= Duration::from_secs(8))
    }
}

/// 文件上传请求。
struct UploadJob {
    destination: String,
    paths: Vec<PathBuf>,
}

/// 串行文件上传线程。
struct Upload {
    pending: crossbeam_channel::Sender<UploadJob>,
    worker: std::thread::JoinHandle<()>,
}

/// Windows 文件拖放线程。
struct DragOut {
    cancelled: Arc<DragCancel>,
    worker: std::thread::JoinHandle<Result<bool>>,
}

impl DragOut {
    /// 启动 Windows 文件拖放。
    fn strt(
        owner: u32,
        files: Vec<DragFile>,
        downloads: download::Downloads,
        outbox: Outbox,
        wake: mirrorage_session::media::Wake,
    ) -> Result<Self> {
        let cancelled = Arc::new(DragCancel::default());
        let cancel = Arc::clone(&cancelled);
        let worker = std::thread::Builder::new()
            .name("mirrorage-drop-source".into())
            .spawn(move || {
                let result = (|| {
                    let stage = download::Stage::new(&std::env::temp_dir())?;
                    let directory = stage.pth().to_owned();
                    let dropped = drg_out(owner, cancel, move || {
                        let incoming = files
                            .iter()
                            .map(|file| downloads.ftch(&file.path, &directory, &outbox))
                            .collect::<Result<Vec<_>>>();
                        incoming.map_err(|error| {
                            let message = format!("{error:#}");
                            mirrorage_core::loc!(
                                eprintln,
                                "接收 Apple 拖出文件失败: {message}",
                                "Failed to receive Apple drag-out files: {message}"
                            );
                            message
                        })
                    })?;
                    Ok(dropped)
                })();
                wake();
                result
            })?;
        Ok(Self { cancelled, worker })
    }

    /// 收取拖放结果。
    fn dne(self) {
        match self.worker.join() {
            Ok(Ok(true)) => mirrorage_core::loc!(
                println,
                "Apple 拖出落盘完成",
                "Apple drag-out saved successfully"
            ),
            Ok(Ok(false)) => {
                mirrorage_core::loc!(println, "Apple 拖出已取消", "Apple drag-out cancelled")
            }
            Ok(Err(error)) => mirrorage_core::loc!(
                eprintln,
                "Apple 拖出失败: {error:#}",
                "Apple drag-out failed: {error:#}"
            ),
            Err(_) => mirrorage_core::loc!(
                eprintln,
                "Apple 拖放线程异常退出",
                "Apple drag-and-drop thread terminated unexpectedly"
            ),
        }
    }
}

/// 提交文件上传。
fn que_upld(
    upload: &mut Option<Upload>,
    outbox: &Outbox,
    destination: String,
    paths: Vec<PathBuf>,
) {
    if upload.is_none() {
        match strt_upld(outbox.clone()) {
            Ok(worker) => *upload = Some(worker),
            Err(error) => mirrorage_core::loc!(
                eprintln,
                "启动上传线程失败: {error}",
                "Failed to start upload thread: {error}"
            ),
        }
    }
    if let Some(upload) = upload
        && let Err(error) = upload.pending.try_send(UploadJob { destination, paths })
    {
        mirrorage_core::loc!(
            eprintln,
            "提交上传任务失败: {error}",
            "Failed to submit upload: {error}"
        );
    }
}

/// 启动文件上传线程。
fn strt_upld(outbox: Outbox) -> std::io::Result<Upload> {
    let (pending, queue) = bounded::<UploadJob>(8);
    let worker = std::thread::Builder::new()
        .name("mirrorage-upload".into())
        .spawn(move || {
            let mut session = 2_u32;
            for UploadJob { destination, paths } in queue {
                for path in paths {
                    if let Err(error) = send_drop_path(&outbox, &destination, &path, session) {
                        if let Ok(stop) = mirrorage_protocol::filecopy::session_state_message(
                            mirrorage_protocol::filecopy::COMMAND_STOP,
                            session,
                        ) {
                            let _ = outbox.push(stop, false);
                        }
                        mirrorage_core::loc!(
                            eprintln,
                            "发送文件失败: {error}",
                            "Failed to send file: {error}"
                        );
                    }
                    session = session.wrapping_add(2).max(2);
                }
            }
        })?;
    Ok(Upload { pending, worker })
}

/// 通过 FileCopy 0x22 发送路径（文件或目录树）。
fn send_drop_path(
    outbox: &Outbox,
    destination: &str,
    path: &std::path::Path,
    session: u32,
) -> Result<()> {
    let metadata = std::fs::metadata(path)
        .with_context(|| mirrorage_core::loc!(format, "读取 {}", "Read {}", path.display()))?;
    let root_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .context(mirrorage_core::locale::tr("名称非法", "Invalid name"))?
        .to_string();
    let mut items = Vec::new();
    let mut totals = ItemTotals::default();
    if metadata.is_dir() {
        items.push(PlannedItem {
            source: path.to_path_buf(),
            name: root_name.clone(),
            is_dir: true,
            level: 0,
            size: 0,
            modified: mac_modified(&metadata),
        });
        totals.folders = 1;
        collect_directory(path, 1, &mut items, &mut totals)?;
    } else if metadata.is_file() {
        items.push(PlannedItem {
            source: path.to_path_buf(),
            name: root_name.clone(),
            is_dir: false,
            level: 0,
            size: metadata.len(),
            modified: mac_modified(&metadata),
        });
        totals.single_file = true;
        totals.files = 1;
        totals.logical = metadata.len();
        totals.physical = (metadata.len() + 4095) & !4095;
    } else {
        mirrorage_core::loc!(
            bail,
            "不支持的文件类型: {}",
            "Unsupported file type: {}",
            path.display()
        );
    }
    let mut item_messages = Vec::with_capacity(items.len());
    for planned in &items {
        let item_type = if planned.is_dir {
            ITEM_TYPE_FOLDER
        } else {
            ITEM_TYPE_FILE
        };
        let mut item = WireItem::new(item_type, planned.name.as_bytes().to_vec());
        item.level = planned.level;
        item.data_size = if planned.is_dir { 0 } else { planned.size };
        item.mode = posix_mode(if planned.is_dir { 0o755 } else { 0o644 }, item_type);
        if planned.is_dir {
            item.node_flags = NODE_FLAG_DIRECTORY;
        }
        item.created = planned.modified;
        item.modified = planned.modified;
        item.attributes_modified = planned.modified;
        item.accessed = planned.modified;
        item_messages.push(new_item_message(session, &item).context(
            mirrorage_core::locale::tr("编码物品记录", "Encode item record"),
        )?);
    }
    outbox.push(
        start_message(COMMAND_START_RECEIVE, session, 0, destination).context(
            mirrorage_core::locale::tr("编码 FileCopy 启动", "Encode FileCopy startup"),
        )?,
        false,
    )?;
    outbox.push(
        item_info_message(session, &totals).context(mirrorage_core::locale::tr(
            "编码物品统计",
            "Encode item metadata",
        ))?,
        false,
    )?;
    let mut buffer = [0_u8; FILE_COPY_CHUNK];
    for (planned, message) in items.iter().zip(item_messages) {
        outbox.push(message, false)?;
        if !planned.is_dir && planned.size > 0 {
            let mut file = std::fs::File::open(&planned.source).with_context(|| {
                mirrorage_core::loc!(format, "打开 {}", "Open {}", planned.source.display())
            })?;
            let mut remaining = planned.size;
            while remaining > 0 {
                let count = remaining.min(buffer.len() as u64) as usize;
                let chunk = &mut buffer[..count];
                file.read_exact(chunk).with_context(|| {
                    mirrorage_core::loc!(format, "读取 {}", "Read {}", planned.source.display())
                })?;
                outbox.push_wait(data_message(session, chunk).context(
                    mirrorage_core::locale::tr("编码文件数据", "Encode file data"),
                )?)?;
                remaining -= count as u64;
            }
        }
    }
    outbox.push(
        end_message(session, 0).context(mirrorage_core::locale::tr("编码结束", "Encode end"))?,
        false,
    )?;
    mirrorage_core::loc!(
        println,
        "已发送: {root_name} -> {destination}:{session}（{} 项）",
        "Sent: {root_name} -> {destination}:{session} ({} items)",
        items.len()
    );
    Ok(())
}

/// 把窗口坐标映射到保持宽高比的帧坐标。
fn map_frame_point(x: i32, y: i32, client: (u32, u32), frame: (u32, u32)) -> (i32, i32) {
    let (view_x, view_y, view_width, view_height) = mirrorage_win::gdi::viewport(frame, client);
    if view_width == 0 || view_height == 0 {
        return (0, 0);
    }
    let frame_width = i64::from(frame.0.max(1));
    let frame_height = i64::from(frame.1.max(1));
    let mapped_x = (i64::from(x) - i64::from(view_x)) * frame_width / i64::from(view_width);
    let mapped_y = (i64::from(y) - i64::from(view_y)) * frame_height / i64::from(view_height);
    (
        mapped_x.clamp(0, frame_width - 1) as i32,
        mapped_y.clamp(0, frame_height - 1) as i32,
    )
}

/// 把窗口坐标线性映射到远端画布。
fn scale_point(value: i32, window: u32, remote: u32) -> i32 {
    if window == 0 || remote == 0 {
        return value;
    }
    let scaled = i64::from(value) * i64::from(remote) / i64::from(window);
    scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// 编码指针事件。
fn pointer_message(buttons: u8, x: i32, y: i32) -> Result<Vec<u8>> {
    ClientMessage::PointerEvent {
        buttons,
        x: x.clamp(0, i32::from(u16::MAX)) as u16,
        y: y.clamp(0, i32::from(u16::MAX)) as u16,
    }
    .to_bytes()
    .context(mirrorage_core::locale::tr(
        "编码指针事件",
        "Encode pointer event",
    ))
}

/// 优先使用 Apple 加密指针报文。
fn btn_msg(key: Option<&[u8; 16]>, buttons: u8, point: (i32, i32), clicks: u8) -> Result<Vec<u8>> {
    match key {
        Some(key) => Ok(enc_ptr(key, buttons, point, clicks)?.to_vec()),
        None => pointer_message(buttons, point.0, point.1),
    }
}

/// 按 Mac ANSI 键位编码标点和数字行，其他键使用标准 RFB 字符事件。
fn kymsg(
    key: Option<&[u8; 16]>,
    scan: u8,
    extended: bool,
    keysym: Option<u32>,
    down: bool,
) -> Result<Option<Vec<u8>>> {
    if let Some(key) = key
        && !extended
    {
        // 用 Win32 扫描码选择 Mac 键位。按住 Shift 不改变这个对应关系。
        let mac = match scan {
            0x02..=0x0d => {
                const NUM_ROW: [u16; 12] = [18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 27, 24];
                Some(NUM_ROW[usize::from(scan - 0x02)])
            }
            0x1a => Some(33), // [
            0x1b => Some(30), // ]
            0x27 => Some(41), // ;
            0x28 => Some(39), // '
            0x29 => Some(50), // grave
            0x2b => Some(42), // backslash
            0x33 => Some(43), // ,
            0x34 => Some(47), // .
            0x35 => Some(44), // /
            _ => None,
        };
        if let Some(mac) = mac {
            const VOID_KEYSYM: u32 = 0x00ff_ffff;
            return Ok(Some(
                enckey(key, mac, keysym.unwrap_or(VOID_KEYSYM), down)?.to_vec(),
            ));
        }
    }
    keysym
        .map(|keysym| ClientMessage::KeyEvent { down, keysym }.to_bytes())
        .transpose()
        .map_err(Into::into)
}

/// 发送滚轮按钮点击。
fn send_scroll(outbox: &Outbox, dy: f32, pointer: (i32, i32), active: u8) {
    let steps = dy.round() as i32;
    if steps == 0 {
        return;
    }
    let button = if steps > 0 { 8 } else { 16 };
    for _ in 0..steps.unsigned_abs().min(20) {
        for buttons in [button, active] {
            if let Ok(message) = pointer_message(buttons, pointer.0, pointer.1) {
                let _ = outbox.push(message, false);
            }
        }
    }
}

/// 连接；未知指纹时交互确认、保存并重试。
fn connect_with_trust(
    session: &SessionOptions,
    mut trusted: Option<[u8; 32]>,
    mut confirm: impl FnMut(&str) -> bool,
) -> std::result::Result<AppleClient<std::net::TcpStream>, SessionError> {
    loop {
        let mut options = session.clone();
        options.trusted_fingerprint = trusted;
        match AppleClient::connect(&options) {
            Ok(client) => return Ok(client),
            Err(SessionError::Handshake(HandshakeError::FingerprintUnknown(hex))) => {
                if !confirm(&hex) {
                    return Err(SessionError::Unsupported(
                        mirrorage_core::locale::tr(
                            "已取消服务器指纹信任",
                            "Server fingerprint trust cancelled",
                        )
                        .into(),
                    ));
                }
                let fingerprint =
                    prsfpr(&hex).map_err(|error| SessionError::Unsupported(error.to_string()))?;
                if let Err(error) = trust::save(&session.host, session.port, &fingerprint) {
                    mirrorage_core::loc!(
                        eprintln,
                        "保存服务器指纹失败: {error}",
                        "Failed to save server fingerprint: {error}"
                    );
                }
                trusted = Some(fingerprint);
            }
            Err(error) => return Err(error),
        }
    }
}

/// 解析会话选择策略。
fn parse_session_choice(value: &str) -> SessionChoice {
    match value {
        "own" => SessionChoice::OwnSession,
        "cancel" => SessionChoice::Cancel,
        _ => SessionChoice::ShareConsole,
    }
}

/// 解析 `WxH` 虚拟显示器尺寸。
/// 用协调器记录的会话重建媒体流。
fn restart_media(
    coord: &mut MediaCoordinator,
    media: &mut Option<MediaStream>,
    local_ip: std::net::IpAddr,
    remote_ip: std::net::IpAddr,
    wake: &Arc<dyn Fn() + Send + Sync>,
    audio: Option<&AudioPlayer>,
) -> Result<()> {
    let Some(session) = coord.session() else {
        return Ok(());
    };
    let stream = MediaStream::start(
        session,
        local_ip,
        remote_ip,
        Some(Arc::clone(wake)),
        audio.map(AudioPlayer::sndr),
    )
    .context(mirrorage_core::locale::tr(
        "重建 UDP 媒体流",
        "Recreate UDP media stream",
    ))?;
    *media = Some(stream);
    Ok(())
}

/// 把会话事件交给协调器并执行输出。
fn drive_coord(
    coord: &mut MediaCoordinator,
    event: &SessionEvent,
    outbox: &Outbox,
    media: Option<&MediaStream>,
) -> Result<bool> {
    match coord.drive_event(event, coord.peer_ms()) {
        Ok(commands) => {
            let mut answered = false;
            for command in commands {
                match command {
                    CoordCmd::Abort(reason) if media.is_none() => {
                        mirrorage_core::loc!(
                            eprintln,
                            "媒体协商失败: {reason}",
                            "Media negotiation failed: {reason}"
                        );
                        for command in coord.on_stopped(Some(reason), coord.peer_ms()) {
                            apply_coord(command, outbox, None)?;
                        }
                    }
                    other => {
                        answered |= matches!(other, CoordCmd::Answer(_));
                        apply_coord(other, outbox, media)?;
                    }
                }
            }
            for command in coord.flush_query() {
                apply_coord(command, outbox, media)?;
            }
            flush_coord(coord, outbox, media)?;
            Ok(answered)
        }
        Err(error) => {
            mirrorage_core::loc!(
                eprintln,
                "媒体状态机: {error}",
                "Media state machine: {error}"
            );
            Ok(false)
        }
    }
}

/// 执行协调器积压的待发送命令（转发需要可变媒体流的命令）。
fn flush_coord(
    coord: &mut MediaCoordinator,
    outbox: &Outbox,
    media: Option<&MediaStream>,
) -> Result<()> {
    for command in coord.take_staged() {
        apply_coord(command, outbox, media)?;
    }
    Ok(())
}

/// 执行单条协调器命令。
fn apply_coord(command: CoordCmd, outbox: &Outbox, media: Option<&MediaStream>) -> Result<()> {
    match command {
        CoordCmd::Send(bytes) => outbox
            .push(bytes, false)
            .context(mirrorage_core::locale::tr(
                "推送媒体状态命令",
                "Push media state command",
            ))?,
        CoordCmd::ReusePorts(ports) => {
            if let Some(stream) = media {
                stream
                    .reuse_ports(&ports)
                    .context(mirrorage_core::locale::tr(
                        "复用媒体端口",
                        "Reuse media ports",
                    ))?;
                mirrorage_core::loc!(
                    println,
                    "媒体端口复用: {}",
                    "Media port reuse: {}",
                    ports.video.port
                );
            }
        }
        CoordCmd::Answer(answer) => {
            if let Some(stream) = media {
                stream.on_answer(answer);
            }
        }
        CoordCmd::Abort(reason) => {
            if let Some(stream) = media {
                stream.reject(reason);
            }
        }
    }
    Ok(())
}

pub(crate) fn parse_virtual_display(value: &str, density: u32) -> Result<VirtualDisplay> {
    let (width, height) = value
        .split_once('x')
        .or_else(|| value.split_once('X'))
        .ok_or_else(|| {
            mirrorage_core::loc!(
                anyhow::anyhow,
                "--display 需要 WxH 格式",
                "--display requires WxH format"
            )
        })?;
    let width: u32 = width.parse().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "--display 宽度无效",
            "Invalid --display width"
        )
    })?;
    let height: u32 = height.parse().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "--display 高度无效",
            "Invalid --display height"
        )
    })?;
    VirtualDisplay::new(width, height, density)
        .map_err(|error| anyhow::anyhow!("--display: {error}"))
}

/// 按窗口尺寸与倍率生成虚拟显示器请求。
pub(crate) fn scale_virtual_display(scale: f64, width: u32, height: u32) -> Result<VirtualDisplay> {
    let scaled = |side: u32| {
        ((f64::from(side) * scale).round() as u32 & !1)
            .max(2)
            .min(side)
    };
    VirtualDisplay::new(scaled(width), scaled(height), 1)
        .map_err(|error| anyhow::anyhow!("--encode-scale: {error}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        DragState, Outbox, kymsg, parse_virtual_display, prsfpr, scale_point, scale_virtual_display,
    };

    /// 验证拖拽落点与会话号绑定。
    #[test]
    fn drg_dst_id() {
        let outbox = Outbox::new();
        let mut drag = DragState::default();
        let path = PathBuf::from("sample.txt");
        drag.bgn(&outbox, vec![path.clone()], (12, 24))
            .expect("拖拽公告");
        let id = drag.id;
        assert!(drag.dst(id, b"/folder".to_vec()).is_none());
        drag.stp(&outbox, (13, 25), true).expect("拖拽释放");
        assert!(drag.dst(id + 1, b"/folder".to_vec()).is_none());
        assert!(drag.dst(id, b"other".to_vec()).is_none());
        let job = drag.dst(id, b"/folder".to_vec()).expect("拖拽落点");
        assert_eq!(job.destination, "/folder");
        assert_eq!(job.paths, [path]);
        assert!(drag.dst(id, b"/folder".to_vec()).is_none());
    }

    #[test]
    fn scales_window_to_remote_canvas() {
        assert_eq!(scale_point(640, 1280, 2560), 1280);
        assert_eq!(scale_point(0, 0, 100), 0);
        assert_eq!(scale_point(-5, 100, 50), -2);
    }

    /// 验证分号、其他标点和 Shift 数字键的 Mac 键位，以及标准 RFB 回退。
    #[test]
    fn mckeywire() {
        let key = [0x11; 16];
        let cases = [
            (0x27, b';', true, "10032c8d12f73839fadfb975a821b75b1eb6"),
            (0x27, b';', false, "10031ca075b95b2d7380811df6f1cbe9ec2c"),
            (0x33, b',', true, "10035f71ed62e9798037457f4100a62f8b4c"),
            (0x34, b'>', true, "10037a49f5a4fec979348415e0fc5e253df0"),
            (0x35, b'/', true, "1003d35b58122502747adcaa19ba58dd042b"),
            (0x02, b'!', true, "1003e71ca979ace76345e8b8608285b38970"),
        ];
        for (scan, symbol, down, expected) in cases {
            let message = kymsg(Some(&key), scan, false, Some(u32::from(symbol)), down)
                .unwrap()
                .unwrap();
            assert_eq!(
                message
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
                expected
            );
        }

        let fallback = [4, 1, 0, 0, 0, 0, 0, b';'];
        assert_eq!(
            kymsg(None, 0x27, false, Some(u32::from(b';')), true).unwrap(),
            Some(fallback.to_vec())
        );
        assert_eq!(
            kymsg(Some(&key), 0x27, true, Some(u32::from(b';')), true).unwrap(),
            Some(fallback.to_vec())
        );
        assert!(kymsg(Some(&key), 0, false, None, true).unwrap().is_none());
    }

    #[test]
    fn parses_fingerprint_with_separators() {
        let text = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:\
                    AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
        let fingerprint = prsfpr(text).expect("指纹");
        assert_eq!(fingerprint[0], 0xaa);
        assert_eq!(fingerprint[31], 0x99);
        assert!(prsfpr("00").is_err());
    }

    #[test]
    fn parses_virtual_display() {
        let display = parse_virtual_display("1920x1200", 1).expect("显示器");
        assert_eq!(
            (display.width, display.height, display.density),
            (1920, 1200, 1)
        );
        assert!(parse_virtual_display("1920", 1).is_err());
        assert!(parse_virtual_display("0x1200", 1).is_err());
    }

    /// 验证 HiDPI 密度与线上像素尺寸。
    #[test]
    fn hidpi_disp_dims() {
        let display = parse_virtual_display("1440x960", 2).expect("显示器");
        assert_eq!((display.width, display.height), (1440, 960));
        assert_eq!(display.density, 2);
        assert_eq!(
            (display.maximum_width, display.maximum_height),
            (2880, 1920)
        );
    }

    /// 验证源画布与线上像素尺寸。
    #[test]
    fn enc_scl_dims() {
        for (scale, width, height) in [
            (0.5, 1260_u32, 840_u32),
            (0.65, 1638, 1092),
            (0.8, 2016, 1344),
            (1.0, 2520, 1680),
        ] {
            let display = scale_virtual_display(scale, 2520, 1680).expect("显示器");
            let message = mirrorage_protocol::virtual_display_message(&display).unwrap();
            assert_eq!(
                &message[0xa8..0xb0],
                &[width.to_be_bytes(), height.to_be_bytes()].concat()
            );
            assert_eq!(
                (display.maximum_width, display.maximum_height),
                (width, height)
            );
        }
    }
}
