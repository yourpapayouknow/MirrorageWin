//! Mirrorage Rust 命令行入口。

mod config;
mod cursor_theme;
mod default_cursors;
mod download;
mod live;
mod mac_cursors;
mod moon;
mod offline;
mod options;
mod perf_hud;
mod probe;
mod rdp;
mod rdpchan;
mod rdpgfx;
mod rdpudp;
mod rdpview;
mod standard_cursor;
mod trust;

use std::time::Duration;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};

use crate::options::Options;

fn main() -> Result<()> {
    let matches = Options::command().get_matches();
    let mut options = Options::from_arg_matches(&matches)?;
    if options.moon_session {
        return moon::run();
    }
    config::apply(&mut options, &matches);
    if options.rdp {
        let port = if matches.value_source("port") == Some(clap::parser::ValueSource::DefaultValue)
            && options.port == 5900
        {
            3389
        } else {
            options.port
        };
        if matches.value_source("retries") == Some(clap::parser::ValueSource::DefaultValue)
            && options.retries == 0
        {
            options.retries = 3;
        }
        return rdp::run(&options, port);
    }
    if options.dll.is_none() && !options.probe && (!options.no_media || options.input.is_some()) {
        let bridge = std::env::current_exe()?.with_file_name("mirrorage-nvdec-bridge.dll");
        if bridge.is_file() {
            options.dll = Some(bridge);
        }
    }
    options.validate()?;
    if let (Some(source), Some(destination)) =
        (&options.import_cursor_theme, &options.cursor_theme_out)
    {
        let count = cursor_theme::import_cursor_theme(source, destination)?;
        mirrorage_core::loc!(
            println,
            "已导入 {count} 套光标主题至 {}",
            "Imported {count} cursor themes into {}",
            destination.display()
        );
        return Ok(());
    }
    if options.probe {
        return probe::run(&options);
    }
    let _ = mirrorage_win::window::enable_per_monitor_dpi();
    match &options.input {
        Some(input) => offline::run(&options, input),
        None => run_live(&options),
    }
}

/// 运行在线会话，按指数退避重连。
fn run_live(options: &Options) -> Result<()> {
    let mut attempt = 0_u32;
    let mut downloaded = false;
    loop {
        match live::run(options, &mut downloaded) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < options.retries => {
                attempt += 1;
                let delay = retry_delay(attempt);
                mirrorage_core::loc!(
                    eprintln,
                    "会话失败: {error:#}；{delay:?} 后进行第 {attempt} 次重连",
                    "Session failed: {error:#}; reconnect attempt {attempt} in {delay:?}"
                );
                std::thread::sleep(delay);
            }
            Err(error) => return Err(error),
        }
    }
}

/// 第 `attempt` 次重连前的等待时间（指数退避，上限 30 秒）。
fn retry_delay(attempt: u32) -> Duration {
    Duration::from_secs((1_u64 << attempt.min(5)).min(30))
}

#[cfg(test)]
mod tests {
    use super::retry_delay;
    use std::time::Duration;

    /// 退避时间按指数增长并有上限。
    #[test]
    fn backs_off_exponentially() {
        assert_eq!(retry_delay(1), Duration::from_secs(2));
        assert_eq!(retry_delay(2), Duration::from_secs(4));
        assert_eq!(retry_delay(3), Duration::from_secs(8));
        assert_eq!(retry_delay(4), Duration::from_secs(16));
        assert_eq!(retry_delay(5), Duration::from_secs(30));
        assert_eq!(retry_delay(9), Duration::from_secs(30));
    }
}
