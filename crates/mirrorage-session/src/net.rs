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
    let addresses = (options.host.as_str(), options.port).to_socket_addrs()?;
    let deadline = Instant::now() + options.connect_timeout;
    let mut stream = None;
    let mut last_error = None;
    for address in addresses.take(8) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining.min(Duration::from_secs(5))) {
            Ok(candidate) => {
                stream = Some(candidate);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let stream = stream.ok_or_else(|| {
        last_error.unwrap_or_else(|| {
            std::io::Error::new(ErrorKind::TimedOut, "连接超时或主机没有可用地址")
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
