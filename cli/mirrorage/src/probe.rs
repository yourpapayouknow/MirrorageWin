//! 服务器探测：TCP/RFB 预检与能力报告。

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::options::Options;

/// 连接与读写超时。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// 连接服务器并输出探测报告。
pub fn run(options: &Options) -> Result<()> {
    let host = options.host.as_deref().context("探测需要 --host")?;
    let address = format!("{host}:{}", options.port);
    let target = address
        .to_socket_addrs()
        .with_context(|| format!("解析 {address}"))?
        .next()
        .context("服务器地址无解析结果")?;
    let mut stream = TcpStream::connect_timeout(&target, PROBE_TIMEOUT)
        .with_context(|| format!("连接 {address}"))?;
    stream
        .set_read_timeout(Some(PROBE_TIMEOUT))
        .context("设置读超时")?;
    stream
        .set_write_timeout(Some(PROBE_TIMEOUT))
        .context("设置写超时")?;
    let report = mirrorage_protocol::probe::probe(&mut stream).context("探测 RFB 服务器")?;
    let types = if report.security_types.is_empty() {
        "无".to_string()
    } else {
        report
            .security_types
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    println!("探测: 版本={} 安全类型={}", report.version, types);
    println!(
        "能力: 账号={} VNC密码={} 无认证={} 控制={} 观察={}",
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
        bail!("服务器未提供可识别的认证方式");
    }
    Ok(())
}

/// 把布尔值格式化为中文。
fn yes(value: bool) -> &'static str {
    if value { "是" } else { "否" }
}
