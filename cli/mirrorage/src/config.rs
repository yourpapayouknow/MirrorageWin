//! 命令行配置文件：`%APPDATA%\Mirrorage\config`。

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::parser::ValueSource;
use clap::{ArgMatches, ValueEnum};

use crate::options::{CursorStyle, MouseMode, Options, RenderScale, WindowMode};

/// 配置项；缺省字段保持 `None`。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// 默认服务器地址。
    pub host: Option<String>,
    /// 默认端口。
    pub port: Option<u16>,
    /// 默认用户名。
    pub user: Option<String>,
    /// 默认 bridge DLL。
    pub dll: Option<PathBuf>,
    /// 默认 DXGI 适配器。
    pub adapter: Option<i32>,
    /// 默认窗口宽度。
    pub width: Option<u32>,
    /// 默认窗口高度。
    pub height: Option<u32>,
    /// 默认启用剪贴板。
    pub clipboard: Option<bool>,
    /// 默认仅观看。
    pub observe: Option<bool>,
    /// 默认重连次数。
    pub retries: Option<u32>,
    /// 默认鼠标指针行为。
    pub mouse_mode: Option<MouseMode>,
    /// 默认鼠标指针样式。
    pub cursor_style: Option<CursorStyle>,
    /// 默认捕获系统快捷键。
    pub capture_system_keys: Option<bool>,
    /// 默认交换 Win 与 Alt。
    pub swap_win_alt: Option<bool>,
    /// Mac 串流与 RDP 共用的窗口模式。
    pub window_mode: Option<WindowMode>,
    /// Mac 串流与 RDP 共用的呈现比例。
    pub render_scale: Option<RenderScale>,
    /// Mac 串流与 RDP 共用的播放端点。
    pub audio_device: Option<String>,
    /// 是否显示性能监控叠加层。
    pub perf_overlay: Option<bool>,
}

/// 配置文件路径。
pub fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|appdata| PathBuf::from(appdata).join("Mirrorage").join("config"))
}

/// 读取配置文件；不存在时返回空配置。
pub fn load() -> Result<Config> {
    let Some(path) = path() else {
        return Ok(Config::default());
    };
    match fs::read_to_string(&path) {
        Ok(text) => parse(&text)
            .with_context(|| mirrorage_core::loc!(format, "解析 {}", "Parse {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(error)
            .with_context(|| mirrorage_core::loc!(format, "读取 {}", "Read {}", path.display())),
    }
}

/// 解析 `key=value` 配置；`#` 开头为注释。
fn parse(text: &str) -> Result<Config> {
    let mut config = Config::default();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            mirrorage_core::loc!(bail, "第 {} 行缺少 '='", "Line {}: missing '='", index + 1);
        };
        let value = value.trim();
        match key.trim() {
            "host" => config.host = Some(value.to_string()),
            "port" => config.port = Some(parse_value(value, index)?),
            "user" => config.user = Some(value.to_string()),
            "dll" => config.dll = Some(PathBuf::from(value)),
            "adapter" => config.adapter = Some(parse_value(value, index)?),
            "width" => config.width = Some(parse_value(value, index)?),
            "height" => config.height = Some(parse_value(value, index)?),
            "clipboard" => config.clipboard = Some(parse_bool(value, index)?),
            "observe" => config.observe = Some(parse_bool(value, index)?),
            "retries" => config.retries = Some(parse_value(value, index)?),
            "mouse-mode" => config.mouse_mode = Some(parse_mouse_mode(value, index)?),
            "cursor-style" => config.cursor_style = Some(parse_cursor_style(value, index)?),
            "capture-system-keys" => config.capture_system_keys = Some(parse_bool(value, index)?),
            "swap-win-alt" => config.swap_win_alt = Some(parse_bool(value, index)?),
            "window-mode" => {
                config.window_mode = Some(WindowMode::from_str(value, false).map_err(|error| {
                    mirrorage_core::loc!(
                        anyhow::anyhow,
                        "第 {} 行窗口模式无效: {error}",
                        "Line {}: invalid window mode: {error}",
                        index + 1
                    )
                })?)
            }
            "render-scale" => {
                config.render_scale =
                    Some(RenderScale::from_str(value, false).map_err(|error| {
                        mirrorage_core::loc!(
                            anyhow::anyhow,
                            "第 {} 行呈现比例无效: {error}",
                            "Line {}: invalid render scale: {error}",
                            index + 1
                        )
                    })?)
            }
            "audio-device" => config.audio_device = Some(value.to_string()),
            "perf-overlay" => config.perf_overlay = Some(parse_bool(value, index)?),
            unknown => mirrorage_core::loc!(
                bail,
                "第 {} 行未知配置项 {unknown}",
                "Line {}: unknown config key {unknown}",
                index + 1
            ),
        }
    }
    Ok(config)
}

/// 解析数值配置。
fn parse_value<T: std::str::FromStr>(value: &str, index: usize) -> Result<T> {
    value.parse().map_err(|_| {
        mirrorage_core::loc!(
            anyhow::anyhow,
            "第 {} 行数值非法: {value}",
            "Line {}: invalid number: {value}",
            index + 1
        )
    })
}

/// 解析布尔配置。
fn parse_bool(value: &str, index: usize) -> Result<bool> {
    match value {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => mirrorage_core::loc!(
            bail,
            "第 {} 行布尔值非法: {value}",
            "Line {}: invalid boolean: {value}",
            index + 1
        ),
    }
}

/// 解析鼠标指针模式。
fn parse_mouse_mode(value: &str, index: usize) -> Result<MouseMode> {
    match value {
        "local" => Ok(MouseMode::Local),
        "remote" => Ok(MouseMode::Remote),
        _ => mirrorage_core::loc!(
            bail,
            "第 {} 行鼠标模式非法: {value}",
            "Line {}: invalid mouse mode: {value}",
            index + 1
        ),
    }
}

/// 解析鼠标指针样式。
fn parse_cursor_style(value: &str, index: usize) -> Result<CursorStyle> {
    match value {
        "none" => Ok(CursorStyle::None),
        "native" => Ok(CursorStyle::Native),
        "default" => Ok(CursorStyle::Default),
        _ => mirrorage_core::loc!(
            bail,
            "第 {} 行光标样式非法: {value}",
            "Line {}: invalid cursor style: {value}",
            index + 1
        ),
    }
}

/// 把配置合并到选项；命令行显式值优先。
pub fn apply(options: &mut Options, matches: &ArgMatches) {
    let config = match load() {
        Ok(config) => config,
        Err(error) => {
            mirrorage_core::loc!(
                eprintln,
                "配置文件无效: {error}",
                "Invalid configuration file: {error}"
            );
            Config::default()
        }
    };
    let explicit = |id: &str| matches.value_source(id) == Some(ValueSource::CommandLine);
    if !explicit("host")
        && let Some(value) = config.host
    {
        options.host = Some(value);
    }
    if !explicit("port")
        && let Some(value) = config.port
    {
        options.port = value;
    }
    if !explicit("username")
        && let Some(value) = config.user
    {
        options.username = Some(value);
    }
    if !explicit("dll")
        && let Some(value) = config.dll
    {
        options.dll = Some(value);
    }
    if !explicit("adapter")
        && let Some(value) = config.adapter
    {
        options.adapter = value;
    }
    if !explicit("width")
        && let Some(value) = config.width
    {
        options.width = value;
    }
    if !explicit("height")
        && let Some(value) = config.height
    {
        options.height = value;
    }
    if !explicit("clipboard")
        && let Some(value) = config.clipboard
    {
        options.clipboard = value;
    }
    if !explicit("observe")
        && let Some(value) = config.observe
    {
        options.observe = value;
    }
    if !explicit("retries")
        && let Some(value) = config.retries
    {
        options.retries = value;
    }
    if !explicit("mouse_mode")
        && let Some(value) = config.mouse_mode
    {
        options.mouse_mode = value;
    }
    if !explicit("cursor_style")
        && let Some(value) = config.cursor_style
    {
        options.cursor_style = value;
    }
    if !explicit("capture_system_keys")
        && let Some(value) = config.capture_system_keys
    {
        options.capture_system_keys = value;
    }
    if !explicit("swap_win_alt")
        && let Some(value) = config.swap_win_alt
    {
        options.swap_win_alt = value;
    }
    if !explicit("perf_overlay")
        && let Some(value) = config.perf_overlay
    {
        options.perf_overlay = value;
    }
    if !explicit("window_mode")
        && let Some(value) = config.window_mode
    {
        options.window_mode = value;
    }
    if !explicit("render_scale")
        && let Some(value) = config.render_scale
    {
        options.render_scale = value;
    }
    if !explicit("audio_device")
        && let Some(value) = config.audio_device
    {
        options.audio_device = Some(value);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Config, parse};
    use crate::options::{CursorStyle, MouseMode};

    /// 解析完整配置与注释。
    #[test]
    fn parses_keys_and_comments() {
        let config = parse(
            "# 默认连接\nhost=10.1.1.1\nport=5900\nuser=mac\ndll=C:\\x.dll\n\
             adapter=1\nwidth=1920\nheight=1200\nclipboard=true\nobserve=0\nretries=3\n\
             mouse-mode=local\ncursor-style=native\ncapture-system-keys=true\nswap-win-alt=1\n",
        )
        .expect("解析");
        assert_eq!(
            config,
            Config {
                host: Some("10.1.1.1".into()),
                port: Some(5900),
                user: Some("mac".into()),
                dll: Some(PathBuf::from("C:\\x.dll")),
                adapter: Some(1),
                width: Some(1920),
                height: Some(1200),
                clipboard: Some(true),
                observe: Some(false),
                retries: Some(3),
                mouse_mode: Some(MouseMode::Local),
                cursor_style: Some(CursorStyle::Native),
                capture_system_keys: Some(true),
                swap_win_alt: Some(true),
                ..Config::default()
            }
        );
    }

    /// 未知键与非法值返回错误。
    #[test]
    fn rejects_unknown_and_invalid() {
        assert!(parse("colour=red").is_err());
        assert!(parse("port=abc").is_err());
        assert!(parse("flag=maybe").is_err());
        assert!(parse("host").is_err());
    }
}
