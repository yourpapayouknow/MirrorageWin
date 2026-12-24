//! 服务器探测：TCP/RFB 预检与能力报告。

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::options::Options;

/// 连接与读写超时。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// 连接服务器并输出探测报告。
pub fn run(options: &Options) -> Result<()> {
    let host = options.host.as_deref().context(mirrorage_core::locale::tr(
        "探测需要 --host",
        "Probing requires --host",
    ))?;
    let address = format!("{host}:{}", options.port);
    let target = address
        .to_socket_addrs()
        .with_context(|| mirrorage_core::loc!(format, "解析 {address}", "Resolve {address}"))?
        .next()
        .context(mirrorage_core::locale::tr(
            "服务器地址无解析结果",
            "Server address could not be resolved",
        ))?;
    let mut stream = TcpStream::connect_timeout(&target, PROBE_TIMEOUT)
        .with_context(|| mirrorage_core::loc!(format, "连接 {address}", "Connect to {address}"))?;
    stream
        .set_read_timeout(Some(PROBE_TIMEOUT))
        .context(mirrorage_core::locale::tr("设置读超时", "Set read timeout"))?;
    stream
        .set_write_timeout(Some(PROBE_TIMEOUT))
        .context(mirrorage_core::locale::tr(
            "设置写超时",
            "Set write timeout",
        ))?;
    let report = mirrorage_protocol::probe::probe(&mut stream).context(
        mirrorage_core::locale::tr("探测 RFB 服务器", "Probe RFB server"),
    )?;
    let types = if report.security_types.is_empty() {
        mirrorage_core::locale::tr("无", "None").to_string()
    } else {
        report
            .security_types
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    mirrorage_core::loc!(
        println,
        "探测: 版本={} 安全类型={}",
        "Probe: version={} security types={}",
        report.version,
        types
    );
    mirrorage_core::loc!(
        println,
        "能力: 账号={} VNC密码={} 无认证={} 控制={} 观察={}",
        "Capabilities: account={} VNC password={} no authentication={} control={} observe={}",
        yes(report.supports_account),
        yes(report.supports_vnc_password),
        yes(report.supports_no_password),
        yes(report.supports_control),
        yes(report.supports_observe)
    );
    if !report.supports_account
        && !report.supports_vnc_password
        && !report.supports_no_password
        && !report.supports_control
        && !report.supports_observe
    {
        mirrorage_core::loc!(
            bail,
            "服务器未提供可识别的认证方式",
            "Server offered no recognized authentication method"
        );
    }
    Ok(())
}

/// 把布尔值格式化为中文。
fn yes(value: bool) -> &'static str {
    if value {
        mirrorage_core::locale::tr("是", "Yes")
    } else {
        mirrorage_core::locale::tr("否", "No")
    }
}
