//! Windows TCP 统计（`SIO_TCP_INFO`）。

use std::net::TcpStream;
use std::os::windows::io::{AsRawSocket, RawSocket};

use windows::Win32::Networking::WinSock::{SIO_TCP_INFO, SOCKET, TCP_INFO_v0, WSAIoctl};

/// TCP 连接统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TcpStats {
    /// 当前 RTT（微秒）。
    pub rtt_us: u32,
    /// 最小 RTT（微秒）。
    pub min_rtt_us: u32,
    /// 已发送字节。
    pub bytes_out: u64,
    /// 已接收字节。
    pub bytes_in: u64,
    /// 重传字节。
    pub bytes_retrans: u32,
    /// 快速重传次数。
    pub fast_retrans: u32,
    /// 连接时长（毫秒）。
    pub connection_time_ms: u64,
}

/// 读取 TCP 流的统计；系统不支持时返回 `None`。
pub fn tcp_stats(stream: &TcpStream) -> Option<TcpStats> {
    tcp_stats_raw(stream.as_raw_socket())
}

/// 由原始套接字读取统计。
pub fn tcp_stats_raw(socket: RawSocket) -> Option<TcpStats> {
    let version: u32 = 0;
    let mut info = TCP_INFO_v0::default();
    let mut returned = 0_u32;
    let result = unsafe {
        WSAIoctl(
            SOCKET(socket as usize),
            SIO_TCP_INFO,
            Some((&version as *const u32).cast()),
            std::mem::size_of::<u32>() as u32,
            Some((&mut info as *mut TCP_INFO_v0).cast()),
            std::mem::size_of::<TCP_INFO_v0>() as u32,
            &mut returned,
            None,
            None,
        )
    };
    if result != 0 || (returned as usize) < std::mem::size_of::<TCP_INFO_v0>() {
        return None;
    }
    Some(TcpStats {
        rtt_us: info.RttUs,
        min_rtt_us: info.MinRttUs,
        bytes_out: info.BytesOut,
        bytes_in: info.BytesIn,
        bytes_retrans: info.BytesRetrans,
        fast_retrans: info.FastRetrans,
        connection_time_ms: info.ConnectionTimeMs,
    })
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};

    use super::tcp_stats;

    /// 已建立的本地连接可读取 TCP 信息。
    #[test]
    fn reads_tcp_info() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let client = TcpStream::connect(address).expect("connect");
        let (_server, _) = listener.accept().expect("accept");
        assert!(tcp_stats(&client).is_some());
    }
}
