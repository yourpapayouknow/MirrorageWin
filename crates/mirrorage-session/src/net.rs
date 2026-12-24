//! TCP 连接建立。

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use socket2::{SockRef, TcpKeepalive};

use crate::error::{Result, SessionError};
use crate::options::SessionOptions;

/// 解析地址并按总超时连接第一个可用地址。
pub(crate) fn connect_tcp(options: &SessionOptions) -> Result<TcpStream> {
    options.validate().map_err(SessionError::InvalidOptions)?;
    let mut addresses: Vec<_> = (options.host.as_str(), options.port)
        .to_socket_addrs()?
        .take(8)
        .collect();
    // 优先尝试 IPv4，避免不可达 IPv6 地址在多地址场景下长时间阻塞。
    addresses.sort_by_key(|addr| u8::from(addr.is_ipv6()));
    let per_attempt = if addresses.len() > 1 {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(5)
    };
    let deadline = Instant::now() + options.connect_timeout;
    let mut stream = None;
    let mut last_error = None;
    for address in addresses {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining.min(per_attempt)) {
            Ok(candidate) => {
                stream = Some(candidate);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let stream = stream.ok_or_else(|| {
        last_error.unwrap_or_else(|| {
            std::io::Error::new(
                ErrorKind::TimedOut,
                mirrorage_core::locale::tr(
                    "连接超时或主机没有可用地址",
                    "Connection timed out or host has no usable address",
                ),
            )
        })
    })?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(options.write_timeout))?;
    stream.set_read_timeout(Some(options.handshake_timeout))?;
    // 控制通道保活：空闲 30 秒后每 10 秒探测，防止 NAT/防火墙断开。
    let socket = SockRef::from(&stream);
    socket.set_keepalive(true)?;
    socket.set_tcp_keepalive(
        &TcpKeepalive::new()
            .with_time(Duration::from_secs(30))
            .with_interval(Duration::from_secs(10)),
    )?;
    Ok(stream)
}
