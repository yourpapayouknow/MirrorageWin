//! 命令行参数。

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};
use clap::{Parser, ValueEnum};
use mirrorage_protocol::encoding::APPLE_METADATA_ENCODINGS;
use mirrorage_protocol::{Encoding, SUPPORTED_ENCODINGS};

/// Apple 标准画面画质。
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Quality {
    Adaptive,
    Full,
    High,
    Medium,
    Low,
}

impl Quality {
    /// 生成画质编码声明。
    pub fn encs(self) -> Vec<Encoding> {
        let preferred: &[Encoding] = match self {
            Self::Adaptive => &[Encoding::MVS, Encoding::APPLE_THOUSANDS],
            Self::Full => &[],
            Self::High => &[Encoding::APPLE_THOUSANDS],
            Self::Medium => &[Encoding::APPLE_GRAY],
            Self::Low => &[Encoding::APPLE_HALFTONE],
        };
        preferred
            .iter()
            .chain(&[Encoding::ZLIB, Encoding::ZRLE])
            .chain(
                APPLE_METADATA_ENCODINGS
                    .iter()
                    .filter(|encoding| SUPPORTED_ENCODINGS.contains(encoding)),
            )
            .copied()
            .collect()
    }
}

/// Apple 视频帧率请求。
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum VideoRate {
    #[value(name = "30")]
    Fps30 = 30,
    #[value(name = "60")]
    Fps60 = 60,
}

/// Apple 媒体流编码策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum StreamMode {
    /// 自动（单条带选 Nearby，多条带选 RemoteDesktop）。
    #[value(help = mirrorage_core::locale::tr("自动（单条带选 Nearby，多条带选 RemoteDesktop）。", "Automatic (Nearby for one band; RemoteDesktop for multiple)."))]
    #[default]
    Auto,
    /// 远程桌面自适应（支持跨网/无线低码率）。
    #[value(help = mirrorage_core::locale::tr("远程桌面自适应（支持跨网/无线低码率）。", "Adaptive remote desktop (low bitrates over routed or wireless networks)."))]
    Remote,
    /// 近场高码率（锁定 20~40 Mbps）。
    #[value(help = mirrorage_core::locale::tr("近场高码率（锁定 20~40 Mbps）。", "High-bitrate local streaming (20–40 Mbps)."))]
    Nearby,
}

impl StreamMode {
    /// 转换为协议层视频模式。
    pub(crate) const fn to_protocol(self) -> mirrorage_protocol::VideoMode {
        match self {
            Self::Auto => mirrorage_protocol::VideoMode::Automatic,
            Self::Remote => mirrorage_protocol::VideoMode::RemoteDesktop,
            Self::Nearby => mirrorage_protocol::VideoMode::Nearby,
        }
    }
}

/// 交换链渲染比例。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum RenderScale {
    #[default]
    #[value(name = "1.0")]
    Full,
    #[value(name = "0.8")]
    Reduced,
}

/// 显示窗口模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum WindowMode {
    /// 窗口化，带边框。
    #[value(help = mirrorage_core::locale::tr("窗口化，带边框。", "Windowed, with a border."))]
    #[default]
    Windowed,
    /// 无边框窗口。
    #[value(help = mirrorage_core::locale::tr("无边框窗口。", "Borderless window."))]
    Borderless,
    /// 全屏独占。
    #[value(help = mirrorage_core::locale::tr("全屏独占。", "Exclusive fullscreen."))]
    Exclusive,
}

/// 窗口尺寸改变时的 RDP 桌面行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RdpSizing {
    /// 修改远端桌面分辨率。
    #[value(help = mirrorage_core::locale::tr("修改远端桌面分辨率。", "Change the remote desktop resolution."))]
    Dynamic,
    /// 固定远端分辨率，等比缩放到客户区。
    #[value(help = mirrorage_core::locale::tr("固定远端分辨率，等比缩放到客户区。", "Fixed remote resolution; aspect-fit to the client area."))]
    Fit,
    /// 固定远端分辨率，按原像素显示并提供滚动条。
    #[value(help = mirrorage_core::locale::tr("固定远端分辨率，按原像素显示并提供滚动条。", "Fixed remote resolution; actual pixels and scrollbars."))]
    Actual,
}

/// 鼠标指针行为模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum MouseMode {
    /// 本机指针：显示本地光标，关闭视频内光标。
    #[value(help = mirrorage_core::locale::tr("本机指针：显示本地光标，关闭视频内光标。", "Local pointer: display the local cursor and disable the stream cursor."))]
    Local,
    /// 远程指针：隐藏本地光标，由视频流绘制光标。
    #[value(help = mirrorage_core::locale::tr("远程指针：隐藏本地光标，由视频流绘制光标。", "Remote pointer: hide the local cursor; draw it in the video stream."))]
    #[default]
    Remote,
}

/// 鼠标指针样式（仅 `local` 行为可选）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum CursorStyle {
    /// 无主题（远程时默认；本地时搬用 Mac 端下发的 0x450 光标）。
    #[value(help = mirrorage_core::locale::tr("无主题（远程时默认；本地时搬用 Mac 端下发的 0x450 光标）。", "No theme (remote default; local mode uses the Mac 0x450 cursor)."))]
    #[default]
    None,
    /// 本机（Windows 当前系统光标）。
    #[value(help = mirrorage_core::locale::tr("本机（Windows 当前系统光标）。", "Native Windows cursor."))]
    Native,
    /// 默认/主题（加载内置默认或 `--cursor-theme` 导入的主题）。
    #[value(help = mirrorage_core::locale::tr("默认/主题（加载内置默认或 `--cursor-theme` 导入的主题）。", "Default or custom imported cursor theme."))]
    Default,
}

impl WindowMode {
    /// 转换为窗口层模式。
    pub fn to_win(self) -> mirrorage_win::window::WindowMode {
        match self {
            Self::Windowed => mirrorage_win::window::WindowMode::Windowed,
            Self::Borderless => mirrorage_win::window::WindowMode::Borderless,
            Self::Exclusive => mirrorage_win::window::WindowMode::Exclusive,
        }
    }
}

impl RenderScale {
    /// 计算交换链尺寸。
    pub fn dims(self, width: u32, height: u32) -> (u32, u32) {
        match self {
            Self::Full => (width, height),
            Self::Reduced => {
                let scale = |pixels| ((u64::from(pixels) * 4 / 5) as u32).max(1);
                (scale(width), scale(height))
            }
        }
    }
}

/// Mirrorage Rust 后端命令行参数。
#[derive(Debug, Parser)]
#[command(name = "mirrorage", version, about = mirrorage_core::locale::tr("Mirrorage Rust 后端命令行客户端", "Mirrorage Rust backend command-line client"))]
pub struct Options {
    /// Read an interactive Sunshine session from the GUI pipe.
    #[arg(help = mirrorage_core::locale::tr("从 GUI 管道读取 Sunshine 交互式会话。", "Read an interactive Sunshine session from the GUI pipe."), long, conflicts_with_all = ["rdp", "probe", "input", "download"])]
    pub moon_session: bool,
    /// 服务器地址。
    #[arg(help = mirrorage_core::locale::tr("服务器地址。", "Server address."), long)]
    pub host: Option<String>,
    /// 使用 Rust RDP 客户端和 AVC 硬件解码。
    #[arg(help = mirrorage_core::locale::tr("使用 Rust RDP 客户端和 AVC 硬件解码。", "Use Rust RDP and AVC hardware decoding."), long, conflicts_with_all = ["input", "no_media", "download", "import_cursor_theme"])]
    pub rdp: bool,
    /// 重定向本地盘符（如 C,D）或一个目录（Share）。
    #[arg(help = mirrorage_core::locale::tr("重定向本地盘符（如 C,D）或一个目录（Share）。", "Redirect local drive letters (e.g. C,D) or a directory (Share)."),
        long,
        requires = "rdp",
        value_name = "DRIVES_OR_DIR",
        conflicts_with = "probe"
    )]
    pub rdp_drive: Option<PathBuf>,
    /// 允许 RDP 会话使用本地麦克风。
    #[arg(help = mirrorage_core::locale::tr("允许 RDP 会话使用本地麦克风。", "Allow the local microphone in RDP sessions."), long, requires = "rdp", conflicts_with_all = ["probe", "observe"])]
    pub rdp_microphone: bool,
    /// 强制 RDP 仅使用 TCP。
    #[arg(help = mirrorage_core::locale::tr("强制 RDP 仅使用 TCP。", "Force RDP to use TCP only."), long, requires = "rdp")]
    pub rdp_tcp_only: bool,
    /// 服务器端口。
    #[arg(help = mirrorage_core::locale::tr("服务器端口。", "Server port."), long, default_value_t = 5900)]
    pub port: u16,
    /// 登录用户名。
    #[arg(help = mirrorage_core::locale::tr("登录用户名。", "Login username."), long = "user")]
    pub username: Option<String>,
    /// 登录密码；省略时读取 Windows 凭据管理器。
    #[arg(help = mirrorage_core::locale::tr("登录密码；省略时读取 Windows 凭据管理器。", "Login password; use Windows Credential Manager if omitted."), long)]
    pub password: Option<String>,
    /// 认证成功后把密码保存到 Windows 凭据管理器。
    #[arg(help = mirrorage_core::locale::tr("认证成功后把密码保存到 Windows 凭据管理器。", "Save the password to Windows Credential Manager after authentication."), long)]
    pub save_password: bool,
    /// 会话失败后的重连次数；0 表示不重连。
    #[arg(help = mirrorage_core::locale::tr("会话失败后的重连次数；0 表示不重连。", "Reconnect attempts after a session failure; 0 disables reconnection."), long, default_value_t = 0)]
    pub retries: u32,
    /// 信任的服务器指纹。
    #[arg(help = mirrorage_core::locale::tr("信任的服务器指纹。", "Trusted server fingerprint."), long)]
    pub fingerprint: Option<String>,
    /// 渲染 DLL 绝对路径；默认使用程序旁的 mirrorage-nvdec-bridge.dll。
    #[arg(help = mirrorage_core::locale::tr("渲染 DLL 绝对路径；默认使用程序旁的 mirrorage-nvdec-bridge.dll。", "Absolute renderer DLL path; defaults to mirrorage-nvdec-bridge.dll beside the program."), long)]
    pub dll: Option<PathBuf>,
    /// 探测服务器协议与认证能力后退出。
    #[arg(help = mirrorage_core::locale::tr("探测服务器协议与认证能力后退出。", "Probe the server protocol and authentication capabilities, then exit."), long)]
    pub probe: bool,
    /// 跳过 Apple 媒体流，使用标准帧缓冲画面（GDI 兜底）。
    #[arg(help = mirrorage_core::locale::tr("跳过 Apple 媒体流，使用标准帧缓冲画面（GDI 兜底）。", "Skip Apple media streaming and use the standard framebuffer (GDI fallback)."), long = "no-media")]
    pub no_media: bool,
    /// 标准画面画质。
    #[arg(help = mirrorage_core::locale::tr("标准画面画质。", "Standard framebuffer image quality."), long, value_enum, requires = "no_media", conflicts_with_all = ["input", "probe"])]
    pub quality: Option<Quality>,
    /// 启动时开启幕帘（本地遮挡画面，F12 切换）。
    #[arg(help = mirrorage_core::locale::tr("启动时开启幕帘（本地遮挡画面，F12 切换）。", "Enable curtain mode at startup (mask local video; toggle with F12)."), long)]
    pub curtain: bool,
    /// 拖入文件的 Mac 侧保存目录；省略时只打印路径。
    #[arg(help = mirrorage_core::locale::tr("拖入文件的 Mac 侧保存目录；省略时只打印路径。", "Mac destination for dropped files; print paths only if omitted."), long = "drop-path")]
    pub drop_path: Option<String>,
    /// 启用 Apple 原生双向文件拖放。
    #[arg(help = mirrorage_core::locale::tr("启用 Apple 原生双向文件拖放。", "Enable bidirectional native Apple file drag-and-drop."), long, conflicts_with_all = ["drop_path", "probe", "input", "observe"])]
    pub apple_drop: bool,
    /// 下载 Mac 上的文件或目录。
    #[arg(help = mirrorage_core::locale::tr("下载 Mac 上的文件或目录。", "Download a file or directory from the Mac."), long, value_name = "MAC_PATH", requires = "download_to", conflicts_with_all = ["probe", "input", "observe"])]
    pub download: Option<String>,
    /// 下载到已有的 Windows 目录。
    #[arg(help = mirrorage_core::locale::tr("下载到已有的 Windows 目录。", "Download into an existing Windows directory."), long, value_name = "DIR", requires = "download")]
    pub download_to: Option<PathBuf>,
    /// 导入光标主题文件或压缩包（KDE/Hyprcursor/Xcursor/Cape/Windows）。
    #[arg(help = mirrorage_core::locale::tr("导入光标主题文件或压缩包（KDE/Hyprcursor/Xcursor/Cape/Windows）。", "Import a cursor theme file or archive (KDE/Hyprcursor/Xcursor/Cape/Windows)."), long = "import-cursor-theme", value_name = "PATH", requires = "cursor_theme_out", conflicts_with_all = ["probe", "input", "download", "no_media"])]
    pub import_cursor_theme: Option<PathBuf>,
    /// 光标主题导出目录。
    #[arg(help = mirrorage_core::locale::tr("光标主题导出目录。", "Cursor theme export directory."),
        long = "cursor-theme-out",
        value_name = "DIR",
        requires = "import_cursor_theme"
    )]
    pub cursor_theme_out: Option<PathBuf>,
    /// DXGI 适配器序号。
    #[arg(help = mirrorage_core::locale::tr("DXGI 适配器序号。", "DXGI adapter index."), long, default_value_t = 0)]
    pub adapter: i32,
    /// 窗口客户区宽度。
    #[arg(help = mirrorage_core::locale::tr("窗口客户区宽度。", "Window client-area width."), long, default_value_t = 1280)]
    pub width: u32,
    /// 窗口客户区高度。
    #[arg(help = mirrorage_core::locale::tr("窗口客户区高度。", "Window client-area height."), long, default_value_t = 720)]
    pub height: u32,
    /// 交换链渲染比例。
    #[arg(help = mirrorage_core::locale::tr("交换链渲染比例。", "Swap-chain rendering scale."), long, value_enum, default_value = "1.0", conflicts_with_all = ["no_media", "probe", "decode_only"])]
    pub render_scale: RenderScale,
    /// RDP 缩放行为。默认动态分辨率，指定 --display 时默认等比适配。
    #[arg(help = mirrorage_core::locale::tr("RDP 缩放行为。默认动态分辨率，指定 --display 时默认等比适配。", "RDP scaling; defaults to dynamic resolution or aspect-fit with --display."),
        long = "rdp-sizing",
        value_enum,
        requires = "rdp",
        conflicts_with = "probe"
    )]
    pub rdp_sizing: Option<RdpSizing>,
    /// 显示窗口模式。
    #[arg(help = mirrorage_core::locale::tr("显示窗口模式。", "Display window mode."), long, value_enum, default_value = "windowed", conflicts_with_all = ["no_media", "probe", "decode_only", "input"])]
    pub window_mode: WindowMode,
    /// 鼠标指针行为：local（本机跟随）或 remote（远程视频内光标）。
    #[arg(help = mirrorage_core::locale::tr("鼠标指针行为：local（本机跟随）或 remote（远程视频内光标）。", "Pointer behavior: local cursor or remote cursor drawn in the stream."), long = "mouse-mode", value_enum, default_value = "remote", conflicts_with_all = ["probe", "input"])]
    pub mouse_mode: MouseMode,
    /// 鼠标指针样式（仅 local 行为可选）：none（搬用 Mac 光标）、native（本机系统光标）或 default（主题光标）。
    #[arg(help = mirrorage_core::locale::tr("鼠标指针样式（仅 local 行为可选）：none（搬用 Mac 光标）、native（本机系统光标）或 default（主题光标）。", "Local cursor: none (Mac), native (Windows), or default (theme)."), long = "cursor-style", value_enum, default_value = "none", conflicts_with_all = ["probe", "input"])]
    pub cursor_style: CursorStyle,
    /// 本地指针主题目录（包含 theme.json，隐含 --mouse-mode local --cursor-style default）。
    #[arg(help = mirrorage_core::locale::tr("本地指针主题目录（包含 theme.json，隐含 --mouse-mode local --cursor-style default）。", "Local cursor-theme directory with theme.json; implies --mouse-mode local --cursor-style default."), long = "cursor-theme", value_name = "DIR", conflicts_with_all = ["probe", "input"])]
    pub cursor_theme: Option<PathBuf>,
    /// 非窗口化（borderless/exclusive）下捕获系统快捷键并转发远端。
    #[arg(help = mirrorage_core::locale::tr("非窗口化（borderless/exclusive）下捕获系统快捷键并转发远端。", "Capture system shortcuts in borderless/exclusive mode and forward to server."), long = "capture-system-keys", conflicts_with_all = ["probe", "input", "no_media"])]
    pub capture_system_keys: bool,
    /// 交换 Win 与 Alt 键位（仅开启 --capture-system-keys 时可用）。
    #[arg(help = mirrorage_core::locale::tr("交换 Win 与 Alt 键位（仅开启 --capture-system-keys 时可用）。", "Swap Win and Alt keys (requires --capture-system-keys)."), long = "swap-win-alt", conflicts_with_all = ["probe", "input", "no_media"])]
    pub swap_win_alt: bool,
    /// 仅观看，不发送输入。
    #[arg(help = mirrorage_core::locale::tr("仅观看，不发送输入。", "Observe only, without sending input."), long)]
    pub observe: bool,
    /// 启用远程会话的剪贴板同步。
    #[arg(help = mirrorage_core::locale::tr("启用远程会话的剪贴板同步。", "Enable clipboard synchronization."), long)]
    pub clipboard: bool,
    /// 按全范围解释颜色。
    #[arg(help = mirrorage_core::locale::tr("按全范围解释颜色。", "Interpret colors as full range."), long = "full-range")]
    pub full_range: bool,
    /// 运行时长，例如 5s、500ms；0 表示直到关闭窗口。
    #[arg(help = mirrorage_core::locale::tr("运行时长，例如 5s、500ms；0 表示直到关闭窗口。", "Duration, e.g. 5s or 500ms; 0 runs until the window closes."), long, default_value = "0", value_parser = parse_duration)]
    pub duration: Duration,
    /// 离线 Annex B 文件，提供时不连接服务器。
    #[arg(help = mirrorage_core::locale::tr("离线 Annex B 文件，提供时不连接服务器。", "Offline Annex B file; disables the server connection."), long)]
    pub input: Option<PathBuf>,
    /// 请求虚拟显示器，格式 WxH。
    #[arg(help = mirrorage_core::locale::tr("请求虚拟显示器，格式 WxH。", "Request a virtual display in WxH format."), long, value_name = "WxH", conflicts_with = "encode_scale")]
    pub display: Option<String>,
    /// 虚拟显示器密度，2 为 HiDPI。
    #[arg(help = mirrorage_core::locale::tr("虚拟显示器密度，2 为 HiDPI。", "Virtual display density; 2 is HiDPI."), long, value_parser = display_density, value_name = "1|2", requires = "display", conflicts_with_all = ["no_media", "probe", "input", "download", "encode_scale"])]
    pub display_density: Option<u32>,
    /// 按窗口尺寸的倍率请求 Mac 逻辑屏；省略 --display 时使用。
    #[arg(help = mirrorage_core::locale::tr("按窗口尺寸的倍率请求 Mac 逻辑屏；省略 --display 时使用。", "Request a Mac logical screen as a fraction of the window when --display is omitted."), long, value_parser = enc_scl, value_name = "0.5–1.0", conflicts_with_all = ["no_media", "probe", "input", "download", "display", "display_density"])]
    pub encode_scale: Option<f64>,
    /// Mac 串流请求远端帧率，RDP 限制本地呈现帧率。
    #[arg(help = mirrorage_core::locale::tr("Mac 串流请求远端帧率，RDP 限制本地呈现帧率。", "Request Mac stream frame rate or limit local RDP presentation frame rate."), long, value_enum, conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub max_fps: Option<VideoRate>,
    /// 按音频时钟平滑视频提交；默认关闭，实测每帧多等音频。
    #[arg(help = mirrorage_core::locale::tr("按音频时钟平滑视频提交；默认关闭，实测每帧多等音频。", "Smooth video submission against the audio clock; off by default."), long, conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub sync_video: bool,
    /// 指定音频播放端点；省略时用系统默认设备。
    #[arg(help = mirrorage_core::locale::tr("指定音频播放端点；省略时用系统默认设备。", "Audio playback endpoint; defaults to the system device."), long, value_name = "ID", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub audio_device: Option<String>,
    /// 选择已有显示器的 ID；0 为整个桌面。
    #[arg(help = mirrorage_core::locale::tr("选择已有显示器的 ID；0 为整个桌面。", "Existing display ID; 0 represents the whole desktop."), long, value_name = "ID", conflicts_with_all = ["display", "input", "probe"])]
    pub display_id: Option<u32>,
    /// 会话选择：share、own 或 cancel。
    #[arg(help = mirrorage_core::locale::tr("会话选择：share、own 或 cancel。", "Session selection: share, own, or cancel."), long, default_value = "share", value_parser = ["share", "own", "cancel"])]
    pub session: String,
    /// 仅解码并统计，不创建窗口。
    #[arg(help = mirrorage_core::locale::tr("仅解码并统计，不创建窗口。", "Decode and report statistics without creating a window."), long = "decode-only")]
    pub decode_only: bool,
    /// 允许无法验证服务器身份的登录方式。
    #[arg(help = mirrorage_core::locale::tr("允许无法验证服务器身份的登录方式。", "Permit login methods that cannot verify the server identity."), long)]
    pub allow_unverified: bool,
    /// 首次连接时信任并保存服务器指纹。
    #[arg(help = mirrorage_core::locale::tr("首次连接时信任并保存服务器指纹。", "Trust and save the server fingerprint on first connection."), long = "trust-new")]
    pub trust_new: bool,
    /// 首次遇到不受信任的 RDP 证书或证书更换时，通过标准输入确认。
    #[arg(help = mirrorage_core::locale::tr("首次遇到不受信任的 RDP 证书或证书更换时，通过标准输入确认。", "Confirm an untrusted or changed RDP server certificate through stdin."), long, requires = "rdp", conflicts_with_all = ["probe", "allow_unverified", "trust_new"])]
    pub rdp_confirm_fingerprint: bool,
    /// 视频像素格式位图；0 表示 SDR420，0x18 表示 444 8-bit。
    #[arg(help = mirrorage_core::locale::tr("视频像素格式位图；0 表示 SDR420，0x18 表示 444 8-bit。", "Video pixel-format bitmap; 0 means SDR420, 0x18 means 444 8-bit."), long = "pixel-formats", default_value = "0", value_parser = parse_pixel_formats)]
    pub pixel_formats: u32,
    /// 高性能视频条带数。
    #[arg(help = mirrorage_core::locale::tr("高性能视频条带数。", "High-performance video band count."), long, default_value_t = 1)]
    pub bands: u8,
    /// 请求 HDR reference 模式（配合 4:4:4 10-bit）。
    #[arg(help = mirrorage_core::locale::tr("请求 HDR reference 模式（配合 4:4:4 10-bit）。", "Request HDR reference mode with 4:4:4 10-bit."), long)]
    pub hdr: bool,
    /// 在桌面右上角显示性能监控叠加层。
    #[arg(help = mirrorage_core::locale::tr("在桌面右上角显示性能监控叠加层。", "Show the performance overlay in the top-right corner of the desktop."), long = "perf-overlay")]
    pub perf_overlay: bool,
    /// Apple 媒体流编码模式。
    #[arg(help = mirrorage_core::locale::tr("Apple 媒体流编码模式。", "Apple media-stream encoding mode."), long = "video-mode", value_enum, default_value = "auto", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub video_mode: StreamMode,
    /// Apple 媒体流最大码率（Mbps，5~60）。
    #[arg(help = mirrorage_core::locale::tr("Apple 媒体流最大码率（Mbps，5~60）。", "Maximum Apple media-stream bitrate (Mbps, 5–60)."), long = "max-bitrate", value_parser = clap::value_parser!(u32).range(5..=60), value_name = "MBPS", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub max_bitrate: Option<u32>,
}

impl Options {
    /// 校验 Mac 串流和 RDP 共用的输入及光标设置。
    pub(crate) fn vld_view(&self) -> Result<()> {
        if self.mouse_mode == MouseMode::Remote
            && (self.cursor_style != CursorStyle::None || self.cursor_theme.is_some())
        {
            mirrorage_core::loc!(
                bail,
                "远程指针行为下光标样式只能为 none",
                "Remote pointer mode requires cursor style none"
            );
        }
        if self.capture_system_keys && self.window_mode == WindowMode::Windowed {
            mirrorage_core::loc!(
                bail,
                "窗口化模式下不可捕获系统快捷键，请使用 --window-mode borderless 或 exclusive",
                "System shortcuts cannot be captured in windowed mode; use --window-mode borderless or exclusive"
            );
        }
        if self.swap_win_alt && !self.capture_system_keys {
            mirrorage_core::loc!(
                bail,
                "--swap-win-alt 仅在开启 --capture-system-keys 时可用",
                "--swap-win-alt requires --capture-system-keys"
            );
        }
        Ok(())
    }

    /// 校验参数组合。
    pub fn validate(&self) -> Result<()> {
        if self.import_cursor_theme.is_some() {
            return Ok(());
        }
        self.vld_view()?;
        if !matches!(self.bands, 1 | 4)
            || (self.no_media || self.input.is_some() || self.probe) && self.bands != 1
        {
            mirrorage_core::loc!(
                bail,
                "高性能会话的 --bands 支持 1 或 4",
                "High-performance sessions support --bands 1 or 4"
            );
        }
        if self.video_mode == StreamMode::Nearby && self.bands != 1 {
            mirrorage_core::loc!(
                bail,
                "--video-mode nearby 只支持 --bands 1",
                "--video-mode nearby only supports --bands 1"
            );
        }
        if self.input.is_none() && self.decode_only {
            mirrorage_core::loc!(
                bail,
                "--decode-only 仅用于离线输入",
                "--decode-only is only valid for offline input"
            );
        }
        if self.display.is_some() && self.input.is_some() {
            mirrorage_core::loc!(
                bail,
                "--display 仅用于在线会话",
                "--display is only valid for live sessions"
            );
        }
        if self.max_fps.is_some() && self.display.is_none() && self.encode_scale.is_none() {
            mirrorage_core::loc!(
                bail,
                "--max-fps 需要 --display 或 --encode-scale",
                "--max-fps requires --display or --encode-scale"
            );
        }
        if let Some(path) = &self.download {
            if !path.starts_with('/') || path.contains('\0') {
                mirrorage_core::loc!(
                    bail,
                    "--download 需要 Mac 绝对路径",
                    "--download requires an absolute Mac path"
                );
            }
            if self.observe {
                mirrorage_core::loc!(
                    bail,
                    "观察模式不可下载文件",
                    "Cannot download files in observe-only mode"
                );
            }
        }
        if self.input.is_none() && self.host.is_none() {
            mirrorage_core::loc!(
                bail,
                "必须提供 --host 或 --input",
                "Specify --host or --input"
            );
        }
        if self.probe {
            if self.input.is_some() {
                mirrorage_core::loc!(
                    bail,
                    "--probe 仅用于在线探测",
                    "--probe is only valid for live probing"
                );
            }
            return Ok(());
        }
        if let Some(dll) = &self.dll {
            if !dll.is_absolute() {
                mirrorage_core::loc!(
                    bail,
                    "--dll 必须是绝对路径",
                    "--dll must be an absolute path"
                );
            }
        } else if self.input.is_some() || !self.no_media {
            mirrorage_core::loc!(
                bail,
                "将 mirrorage-nvdec-bridge.dll 放在程序旁，或提供 --dll 的绝对路径",
                "Place mirrorage-nvdec-bridge.dll beside the executable or specify an absolute --dll path"
            );
        }
        if self.adapter < 0 {
            mirrorage_core::loc!(
                bail,
                "--adapter 不能为负数",
                "--adapter must be non-negative"
            );
        }
        if self.width == 0 || self.height == 0 {
            mirrorage_core::loc!(
                bail,
                "窗口尺寸必须大于 0",
                "Window dimensions must be positive"
            );
        }
        if self.input.is_none() && self.username.as_deref().unwrap_or("").is_empty() {
            mirrorage_core::loc!(
                bail,
                "Apple 账号登录需要 --user",
                "Apple account login requires --user"
            );
        }
        Ok(())
    }
}

/// 解析 Mac 源画布倍率。
fn enc_scl(value: &str) -> Result<f64, String> {
    let scale: f64 = value.parse().map_err(|_| {
        mirrorage_core::locale::tr("编码倍率必须是数字", "Encoding scale must be numeric")
            .to_owned()
    })?;
    if (0.5..=1.0).contains(&scale) {
        Ok(scale)
    } else {
        Err(mirrorage_core::locale::tr(
            "编码倍率必须在 0.5 到 1.0 之间",
            "Encoding scale must be between 0.5 and 1.0",
        )
        .into())
    }
}

/// 解析虚拟显示器密度。
fn display_density(value: &str) -> Result<u32, String> {
    match value {
        "1" => Ok(1),
        "2" => Ok(2),
        _ => Err(mirrorage_core::locale::tr(
            "显示器密度只能是 1 或 2",
            "Display density must be 1 or 2",
        )
        .into()),
    }
}

/// 解析带单位的时长。
fn parse_duration(value: &str) -> Result<Duration, String> {
    let value = value.trim();
    if value == "0" {
        return Ok(Duration::ZERO);
    }

    let unit_index = value
        .find(|character: char| !character.is_ascii_digit())
        .ok_or_else(|| {
            mirrorage_core::locale::tr("时长缺少单位", "Duration unit missing").to_string()
        })?;
    let (number, unit) = value.split_at(unit_index);
    if number.is_empty() {
        return Err(mirrorage_core::locale::tr("时长数值为空", "Empty duration").into());
    }
    let number: u64 = number
        .parse()
        .map_err(|_| mirrorage_core::locale::tr("时长数值非法", "Invalid duration").to_string())?;
    let multiplier = match unit {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        _ => {
            return Err(mirrorage_core::locale::tr(
                "时长单位只支持 ms、s、m、h",
                "Duration units must be ms, s, m or h",
            )
            .into());
        }
    };

    number
        .checked_mul(multiplier)
        .map(Duration::from_millis)
        .ok_or_else(|| mirrorage_core::locale::tr("时长溢出", "Duration overflow").into())
}

/// 解析像素格式位图，支持十进制与 `0x` 十六进制。
fn parse_pixel_formats(value: &str) -> Result<u32, String> {
    let value = value.trim();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).map_err(|_| {
            mirrorage_core::locale::tr(
                "像素格式必须是十六进制数",
                "Pixel format must be a hexadecimal number",
            )
            .to_string()
        })
    } else {
        value.parse().map_err(|_| {
            mirrorage_core::locale::tr(
                "像素格式必须是十进制或 0x 十六进制",
                "Pixel format must be decimal or 0x hexadecimal",
            )
            .to_string()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Options, Quality, RenderScale, VideoRate, parse_duration, parse_pixel_formats};
    use clap::Parser;
    use std::time::Duration;

    #[test]
    fn parses_zero_and_units() {
        assert_eq!(parse_duration("0"), Ok(Duration::ZERO));
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("5s"), Ok(Duration::from_secs(5)));
        assert_eq!(parse_duration("2m"), Ok(Duration::from_secs(120)));
        assert_eq!(parse_duration("1h"), Ok(Duration::from_secs(3_600)));
    }

    #[test]
    fn rejects_missing_or_invalid_units() {
        assert!(parse_duration("5").is_err());
        assert!(parse_duration("s").is_err());
        assert!(parse_duration("5x").is_err());
        assert!(parse_duration("abc").is_err());
    }

    #[test]
    fn parses_pixel_formats_decimal_and_hex() {
        assert_eq!(parse_pixel_formats("0"), Ok(0));
        assert_eq!(parse_pixel_formats("24"), Ok(24));
        assert_eq!(parse_pixel_formats("0x18"), Ok(0x18));
        assert!(parse_pixel_formats("0xzz").is_err());
    }

    /// 验证显示器 ID 与互斥选项。
    #[test]
    fn dspl_id_args() {
        let args = Options::try_parse_from(["mirrorage", "--display-id", "0"]).unwrap();
        assert_eq!(args.display_id, Some(0));
        for other in [
            &["--display", "1280x720"][..],
            &["--probe"],
            &["--input", "test.hevc"],
        ] {
            let args = ["mirrorage", "--display-id", "76"]
                .into_iter()
                .chain(other.iter().copied());
            assert!(Options::try_parse_from(args).is_err());
        }
    }

    /// 验证标准画面无需渲染 DLL。
    #[test]
    fn std_wtht_dll() {
        let args =
            Options::try_parse_from(["mirrorage", "--host", "mac", "--user", "mac", "--no-media"])
                .unwrap();
        assert!(args.validate().is_ok());
    }

    /// 验证帧率请求和渲染比例。
    #[test]
    fn vdo_prf_args() {
        let args = Options::try_parse_from([
            "mirrorage",
            "--display",
            "2520x1680",
            "--max-fps",
            "30",
            "--render-scale",
            "0.8",
        ])
        .unwrap();
        assert!(matches!(args.max_fps, Some(VideoRate::Fps30)));
        assert_eq!(args.render_scale.dims(2520, 1680), (2016, 1344));
        assert_eq!(args.render_scale.dims(1, 1), (1, 1));
        assert_eq!(RenderScale::Full.dims(2520, 1680), (2520, 1680));
        assert!(
            Options::try_parse_from(["mirrorage", "--max-fps", "30"])
                .unwrap()
                .validate()
                .is_err()
        );
        assert!(
            Options::try_parse_from(["mirrorage", "--display", "2520x1680", "--max-fps", "50"])
                .is_err()
        );
        assert!(
            Options::try_parse_from(["mirrorage", "--no-media", "--render-scale", "0.8"]).is_err()
        );
    }

    /// 验证编码倍率范围与选项组合。
    #[test]
    fn enc_scl_args() {
        let args = Options::try_parse_from(["mirrorage", "--encode-scale", "0.65", "--sync-video"])
            .unwrap();
        assert_eq!(args.encode_scale, Some(0.65));
        assert!(
            Options::try_parse_from([
                "mirrorage",
                "--display",
                "2520x1680",
                "--encode-scale",
                "0.5"
            ])
            .is_err()
        );
        assert!(args.sync_video);
        for invalid in ["0.49", "1.01", "NaN", "inf"] {
            assert!(
                Options::try_parse_from([
                    "mirrorage",
                    "--display",
                    "2520x1680",
                    "--encode-scale",
                    invalid
                ])
                .is_err()
            );
        }
        assert_eq!(
            Options::try_parse_from(["mirrorage", "--encode-scale", "0.8"])
                .unwrap()
                .encode_scale,
            Some(0.8)
        );
        assert!(
            Options::try_parse_from([
                "mirrorage",
                "--display",
                "2520x1680",
                "--encode-scale",
                "0.8",
                "--no-media"
            ])
            .is_err()
        );
    }

    /// 验证各画质的编码顺序。
    #[test]
    fn qlty_encs() {
        for (quality, prefix) in [
            (Quality::Adaptive, &[1011, 1002, 6, 16][..]),
            (Quality::Full, &[6, 16]),
            (Quality::High, &[1002, 6, 16]),
            (Quality::Medium, &[1001, 6, 16]),
            (Quality::Low, &[1000, 6, 16]),
        ] {
            let advertised = quality.encs();
            let ids = advertised
                .iter()
                .map(|encoding| encoding.0)
                .collect::<Vec<_>>();
            assert_eq!(&ids[..prefix.len()], prefix);
            assert_eq!(
                &advertised[prefix.len()..],
                &[
                    super::Encoding::CURSOR_IMAGE,
                    super::Encoding::DISPLAY_INFO,
                    super::Encoding::DISPLAY_LAYOUT
                ],
            );
        }
        assert!(Options::try_parse_from(["mirrorage", "--quality", "low"]).is_err());
    }

    #[test]
    fn mouse_mode_and_cursor_style_validation() {
        let mut opts = Options::try_parse_from([
            "mirrorage",
            "--host",
            "10.1.1.1",
            "--user",
            "mac",
            "--dll",
            "C:\\bridge.dll",
            "--mouse-mode",
            "remote",
            "--cursor-style",
            "native",
        ])
        .expect("parse");
        assert!(opts.validate().is_err());
        opts.mouse_mode = super::MouseMode::Local;
        assert!(opts.validate().is_ok());
    }

    #[test]
    fn capture_system_keys_and_swap_win_alt_validation() {
        let mut opts = Options::try_parse_from([
            "mirrorage",
            "--host",
            "10.1.1.1",
            "--user",
            "mac",
            "--dll",
            "C:\\bridge.dll",
            "--capture-system-keys",
        ])
        .expect("parse");
        // 窗口化模式禁止开启系统快捷键捕获
        assert!(opts.validate().is_err());

        opts.window_mode = super::WindowMode::Borderless;
        assert!(opts.validate().is_ok());

        opts.capture_system_keys = false;
        opts.swap_win_alt = true;
        // 未开启捕获时禁止交换 Win/Alt
        assert!(opts.validate().is_err());

        opts.capture_system_keys = true;
        assert!(opts.validate().is_ok());
    }
}
