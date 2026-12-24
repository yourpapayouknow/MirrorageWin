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
    #[default]
    Auto,
    /// 远程桌面自适应（支持跨网/无线低码率）。
    Remote,
    /// 近场高码率（锁定 20~40 Mbps）。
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
    #[default]
    Windowed,
    /// 无边框窗口。
    Borderless,
    /// 全屏独占。
    Exclusive,
}

/// 窗口尺寸改变时的 RDP 桌面行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RdpSizing {
    /// 修改远端桌面分辨率。
    Dynamic,
    /// 固定远端分辨率，等比缩放到客户区。
    Fit,
    /// 固定远端分辨率，按原像素显示并提供滚动条。
    Actual,
}

/// 鼠标指针行为模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum MouseMode {
    /// 本机指针：显示本地光标，关闭视频内光标。
    Local,
    /// 远程指针：隐藏本地光标，由视频流绘制光标。
    #[default]
    Remote,
}

/// 鼠标指针样式（仅 `local` 行为可选）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum CursorStyle {
    /// 无主题（远程时默认；本地时搬用 Mac 端下发的 0x450 光标）。
    #[default]
    None,
    /// 本机（Windows 当前系统光标）。
    Native,
    /// 默认/主题（加载内置默认或 `--cursor-theme` 导入的主题）。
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
#[command(name = "mirrorage", version, about = "Mirrorage Rust 后端命令行客户端")]
pub struct Options {
    /// Read an interactive Sunshine session from the GUI pipe.
    #[arg(long, conflicts_with_all = ["rdp", "probe", "input", "download"])]
    pub moon_session: bool,
    /// 服务器地址。
    #[arg(long)]
    pub host: Option<String>,
    /// 使用 Rust RDP 客户端和 AVC 硬件解码。
    #[arg(long, conflicts_with_all = ["input", "no_media", "download", "import_cursor_theme"])]
    pub rdp: bool,
    /// 重定向本地盘符（如 C,D）或一个目录（Share）。
    #[arg(
        long,
        requires = "rdp",
        value_name = "DRIVES_OR_DIR",
        conflicts_with = "probe"
    )]
    pub rdp_drive: Option<PathBuf>,
    /// 允许 RDP 会话使用本地麦克风。
    #[arg(long, requires = "rdp", conflicts_with_all = ["probe", "observe"])]
    pub rdp_microphone: bool,
    /// 强制 RDP 仅使用 TCP。
    #[arg(long, requires = "rdp")]
    pub rdp_tcp_only: bool,
    /// 服务器端口。
    #[arg(long, default_value_t = 5900)]
    pub port: u16,
    /// 登录用户名。
    #[arg(long = "user")]
    pub username: Option<String>,
    /// 登录密码；省略时读取 Windows 凭据管理器。
    #[arg(long)]
    pub password: Option<String>,
    /// 认证成功后把密码保存到 Windows 凭据管理器。
    #[arg(long)]
    pub save_password: bool,
    /// 会话失败后的重连次数；0 表示不重连。
    #[arg(long, default_value_t = 0)]
    pub retries: u32,
    /// 信任的服务器指纹。
    #[arg(long)]
    pub fingerprint: Option<String>,
    /// 渲染 DLL 绝对路径；默认使用程序旁的 mirrorage-nvdec-bridge.dll。
    #[arg(long)]
    pub dll: Option<PathBuf>,
    /// 探测服务器协议与认证能力后退出。
    #[arg(long)]
    pub probe: bool,
    /// 跳过 Apple 媒体流，使用标准帧缓冲画面（GDI 兜底）。
    #[arg(long = "no-media")]
    pub no_media: bool,
    /// 标准画面画质。
    #[arg(long, value_enum, requires = "no_media", conflicts_with_all = ["input", "probe"])]
    pub quality: Option<Quality>,
    /// 启动时开启幕帘（本地遮挡画面，F12 切换）。
    #[arg(long)]
    pub curtain: bool,
    /// 拖入文件的 Mac 侧保存目录；省略时只打印路径。
    #[arg(long = "drop-path")]
    pub drop_path: Option<String>,
    /// 启用 Apple 原生双向文件拖放。
    #[arg(long, conflicts_with_all = ["drop_path", "probe", "input", "observe"])]
    pub apple_drop: bool,
    /// 下载 Mac 上的文件或目录。
    #[arg(long, value_name = "MAC_PATH", requires = "download_to", conflicts_with_all = ["probe", "input", "observe"])]
    pub download: Option<String>,
    /// 下载到已有的 Windows 目录。
    #[arg(long, value_name = "DIR", requires = "download")]
    pub download_to: Option<PathBuf>,
    /// 导入光标主题文件或压缩包（KDE/Hyprcursor/Xcursor/Cape/Windows）。
    #[arg(long = "import-cursor-theme", value_name = "PATH", requires = "cursor_theme_out", conflicts_with_all = ["probe", "input", "download", "no_media"])]
    pub import_cursor_theme: Option<PathBuf>,
    /// 光标主题导出目录。
    #[arg(
        long = "cursor-theme-out",
        value_name = "DIR",
        requires = "import_cursor_theme"
    )]
    pub cursor_theme_out: Option<PathBuf>,
    /// DXGI 适配器序号。
    #[arg(long, default_value_t = 0)]
    pub adapter: i32,
    /// 窗口客户区宽度。
    #[arg(long, default_value_t = 1280)]
    pub width: u32,
    /// 窗口客户区高度。
    #[arg(long, default_value_t = 720)]
    pub height: u32,
    /// 交换链渲染比例。
    #[arg(long, value_enum, default_value = "1.0", conflicts_with_all = ["no_media", "probe", "decode_only"])]
    pub render_scale: RenderScale,
    /// RDP 缩放行为。默认动态分辨率，指定 --display 时默认等比适配。
    #[arg(
        long = "rdp-sizing",
        value_enum,
        requires = "rdp",
        conflicts_with = "probe"
    )]
    pub rdp_sizing: Option<RdpSizing>,
    /// 显示窗口模式。
    #[arg(long, value_enum, default_value = "windowed", conflicts_with_all = ["no_media", "probe", "decode_only", "input"])]
    pub window_mode: WindowMode,
    /// 鼠标指针行为：local（本机跟随）或 remote（远程视频内光标）。
    #[arg(long = "mouse-mode", value_enum, default_value = "remote", conflicts_with_all = ["probe", "input"])]
    pub mouse_mode: MouseMode,
    /// 鼠标指针样式（仅 local 行为可选）：none（搬用 Mac 光标）、native（本机系统光标）或 default（主题光标）。
    #[arg(long = "cursor-style", value_enum, default_value = "none", conflicts_with_all = ["probe", "input"])]
    pub cursor_style: CursorStyle,
    /// 本地指针主题目录（包含 theme.json，隐含 --mouse-mode local --cursor-style default）。
    #[arg(long = "cursor-theme", value_name = "DIR", conflicts_with_all = ["probe", "input"])]
    pub cursor_theme: Option<PathBuf>,
    /// 非窗口化（borderless/exclusive）下捕获系统快捷键并转发远端。
    #[arg(long = "capture-system-keys", conflicts_with_all = ["probe", "input", "no_media"])]
    pub capture_system_keys: bool,
    /// 交换 Win 与 Alt 键位（仅开启 --capture-system-keys 时可用）。
    #[arg(long = "swap-win-alt", conflicts_with_all = ["probe", "input", "no_media"])]
    pub swap_win_alt: bool,
    /// 仅观看，不发送输入。
    #[arg(long)]
    pub observe: bool,
    /// 启用远程会话的剪贴板同步。
    #[arg(long)]
    pub clipboard: bool,
    /// 按全范围解释颜色。
    #[arg(long = "full-range")]
    pub full_range: bool,
    /// 运行时长，例如 5s、500ms；0 表示直到关闭窗口。
    #[arg(long, default_value = "0", value_parser = parse_duration)]
    pub duration: Duration,
    /// 离线 Annex B 文件，提供时不连接服务器。
    #[arg(long)]
    pub input: Option<PathBuf>,
    /// 请求虚拟显示器，格式 WxH。
    #[arg(long, value_name = "WxH", conflicts_with = "encode_scale")]
    pub display: Option<String>,
    /// 虚拟显示器密度，2 为 HiDPI。
    #[arg(long, value_parser = display_density, value_name = "1|2", requires = "display", conflicts_with_all = ["no_media", "probe", "input", "download", "encode_scale"])]
    pub display_density: Option<u32>,
    /// 按窗口尺寸的倍率请求 Mac 逻辑屏；省略 --display 时使用。
    #[arg(long, value_parser = enc_scl, value_name = "0.5–1.0", conflicts_with_all = ["no_media", "probe", "input", "download", "display", "display_density"])]
    pub encode_scale: Option<f64>,
    /// Mac 串流请求远端帧率，RDP 限制本地呈现帧率。
    #[arg(long, value_enum, conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub max_fps: Option<VideoRate>,
    /// 按音频时钟平滑视频提交；默认关闭，实测每帧多等音频。
    #[arg(long, conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub sync_video: bool,
    /// 指定音频播放端点；省略时用系统默认设备。
    #[arg(long, value_name = "ID", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub audio_device: Option<String>,
    /// 选择已有显示器的 ID；0 为整个桌面。
    #[arg(long, value_name = "ID", conflicts_with_all = ["display", "input", "probe"])]
    pub display_id: Option<u32>,
    /// 会话选择：share、own 或 cancel。
    #[arg(long, default_value = "share", value_parser = ["share", "own", "cancel"])]
    pub session: String,
    /// 仅解码并统计，不创建窗口。
    #[arg(long = "decode-only")]
    pub decode_only: bool,
    /// 允许无法验证服务器身份的登录方式。
    #[arg(long)]
    pub allow_unverified: bool,
    /// 首次连接时信任并保存服务器指纹。
    #[arg(long = "trust-new")]
    pub trust_new: bool,
    /// 首次遇到不受信任的 RDP 证书或证书更换时，通过标准输入确认。
    #[arg(long, requires = "rdp", conflicts_with_all = ["probe", "allow_unverified", "trust_new"])]
    pub rdp_confirm_fingerprint: bool,
    /// 视频像素格式位图；0 表示 SDR420，0x18 表示 444 8-bit。
    #[arg(long = "pixel-formats", default_value = "0", value_parser = parse_pixel_formats)]
    pub pixel_formats: u32,
    /// 高性能视频条带数。
    #[arg(long, default_value_t = 1)]
    pub bands: u8,
    /// 请求 HDR reference 模式（配合 4:4:4 10-bit）。
    #[arg(long)]
    pub hdr: bool,
    /// 在桌面右上角显示性能监控叠加层。
    #[arg(long = "perf-overlay")]
    pub perf_overlay: bool,
    /// Apple 媒体流编码模式。
    #[arg(long = "video-mode", value_enum, default_value = "auto", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub video_mode: StreamMode,
    /// Apple 媒体流最大码率（Mbps，5~60）。
    #[arg(long = "max-bitrate", value_parser = clap::value_parser!(u32).range(5..=60), value_name = "MBPS", conflicts_with_all = ["no_media", "probe", "input", "download"])]
    pub max_bitrate: Option<u32>,
}

impl Options {
    /// 校验 Mac 串流和 RDP 共用的输入及光标设置。
    pub(crate) fn vld_view(&self) -> Result<()> {
        if self.mouse_mode == MouseMode::Remote
            && (self.cursor_style != CursorStyle::None || self.cursor_theme.is_some())
        {
            bail!("远程指针行为下光标样式只能为 none");
        }
        if self.capture_system_keys && self.window_mode == WindowMode::Windowed {
            bail!("窗口化模式下不可捕获系统快捷键，请使用 --window-mode borderless 或 exclusive");
        }
        if self.swap_win_alt && !self.capture_system_keys {
            bail!("--swap-win-alt 仅在开启 --capture-system-keys 时可用");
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
            bail!("高性能会话的 --bands 支持 1 或 4");
        }
        if self.video_mode == StreamMode::Nearby && self.bands != 1 {
            bail!("--video-mode nearby 只支持 --bands 1");
        }
        if self.input.is_none() && self.decode_only {
            bail!("--decode-only 仅用于离线输入");
        }
        if self.display.is_some() && self.input.is_some() {
            bail!("--display 仅用于在线会话");
        }
        if self.max_fps.is_some() && self.display.is_none() && self.encode_scale.is_none() {
            bail!("--max-fps 需要 --display 或 --encode-scale");
        }
        if let Some(path) = &self.download {
            if !path.starts_with('/') || path.contains('\0') {
                bail!("--download 需要 Mac 绝对路径");
            }
            if self.observe {
                bail!("观察模式不可下载文件");
            }
        }
        if self.input.is_none() && self.host.is_none() {
            bail!("必须提供 --host 或 --input");
        }
        if self.probe {
            if self.input.is_some() {
                bail!("--probe 仅用于在线探测");
            }
            return Ok(());
        }
        if let Some(dll) = &self.dll {
            if !dll.is_absolute() {
                bail!("--dll 必须是绝对路径");
            }
        } else if self.input.is_some() || !self.no_media {
            bail!("将 mirrorage-nvdec-bridge.dll 放在程序旁，或提供 --dll 的绝对路径");
        }
        if self.adapter < 0 {
            bail!("--adapter 不能为负数");
        }
        if self.width == 0 || self.height == 0 {
            bail!("窗口尺寸必须大于 0");
        }
        if self.input.is_none() && self.username.as_deref().unwrap_or("").is_empty() {
            bail!("Apple 账号登录需要 --user");
        }
        Ok(())
    }
}

/// 解析 Mac 源画布倍率。
fn enc_scl(value: &str) -> Result<f64, String> {
    let scale: f64 = value.parse().map_err(|_| "编码倍率必须是数字".to_owned())?;
    if (0.5..=1.0).contains(&scale) {
        Ok(scale)
    } else {
        Err("编码倍率必须在 0.5 到 1.0 之间".into())
    }
}

/// 解析虚拟显示器密度。
fn display_density(value: &str) -> Result<u32, String> {
    match value {
        "1" => Ok(1),
        "2" => Ok(2),
        _ => Err("显示器密度只能是 1 或 2".into()),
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
        .ok_or_else(|| "时长缺少单位".to_string())?;
    let (number, unit) = value.split_at(unit_index);
    if number.is_empty() {
        return Err("时长数值为空".into());
    }
    let number: u64 = number.parse().map_err(|_| "时长数值非法".to_string())?;
    let multiplier = match unit {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        _ => return Err("时长单位只支持 ms、s、m、h".into()),
    };

    number
        .checked_mul(multiplier)
        .map(Duration::from_millis)
        .ok_or_else(|| "时长溢出".into())
}

/// 解析像素格式位图，支持十进制与 `0x` 十六进制。
fn parse_pixel_formats(value: &str) -> Result<u32, String> {
    let value = value.trim();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).map_err(|_| "像素格式必须是十六进制数".to_string())
    } else {
        value
            .parse()
            .map_err(|_| "像素格式必须是十进制或 0x 十六进制".to_string())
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
