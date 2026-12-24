//! SRTCP 收发：RTCP 复合包保护与标签。

use std::collections::HashMap;

use subtle::ConstantTimeEq;

use crate::srtp::{Keys, ReplayWindow};
use crate::{MediaStreamError, Result};

const AUTH_TAG_LEN: usize = 10;
const MAX_TRACKED_SSRCS: usize = 16;

/// SRTCP 发送器。
pub struct SrtcpSender {
    keys: Keys,
    index: u32,
}

/// SRTCP 接收器。
pub struct SrtcpReceiver {
    keys: Keys,
    replays: HashMap<u32, ReplayWindow>,
}

impl SrtcpSender {
    /// 创建 RTCP 发送器；主密钥应使用本端发送方向的 46 字节密钥。
    pub fn new(master: &[u8; 46]) -> Self {
        Self {
            keys: Keys::new(master, 3),
            index: 0,
        }
    }

    /// 保护一个 RTCP 复合包。
    pub fn protect(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        if packet.len() < 8 || packet.len() > 4096 || !packet.len().is_multiple_of(4) {
            return Err(MediaStreamError::Srtp(
                mirrorage_core::locale::tr("RTCP 包长度非法", "Invalid RTCP packet length").into(),
            ));
        }
        if self.index >= 0x7fff_ffff {
            return Err(MediaStreamError::Srtp(
                mirrorage_core::locale::tr("SRTCP 序号耗尽", "SRTCP sequence exhausted").into(),
            ));
        }
        let ssrc = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
        let mut output = packet.to_vec();
        self.keys
            .crypt(&mut output[8..], ssrc, u64::from(self.index));
        output.extend_from_slice(&(self.index | 0x8000_0000).to_be_bytes());
        let tag = self.keys.tag(&output, None);
        output.extend_from_slice(&tag[..AUTH_TAG_LEN]);
        self.index += 1;
        Ok(output)
    }
}

impl SrtcpReceiver {
    /// 创建 RTCP 接收器；主密钥应使用本端接收方向的 46 字节密钥。
    pub fn new(master: &[u8; 46]) -> Self {
        Self {
            keys: Keys::new(master, 3),
            replays: HashMap::new(),
        }
    }

    /// 校验、解密并返回 RTCP 复合包；重放或非法包返回 `None`。
    pub fn unprotect<'a>(&mut self, datagram: &'a mut [u8]) -> Result<Option<&'a [u8]>> {
        if datagram.len() < 8 + 4 + AUTH_TAG_LEN {
            return Ok(None);
        }
        let end = datagram.len() - AUTH_TAG_LEN;
        let tag = self.keys.tag(&datagram[..end], None);
        if tag[..AUTH_TAG_LEN].ct_eq(&datagram[end..]).unwrap_u8() != 1 {
            return Err(MediaStreamError::Authentication);
        }
        let ssrc = u32::from_be_bytes([datagram[4], datagram[5], datagram[6], datagram[7]]);
        let word = u32::from_be_bytes([
            datagram[end - 4],
            datagram[end - 3],
            datagram[end - 2],
            datagram[end - 1],
        ]);
        let index = u64::from(word & 0x7fff_ffff);
        if !self.replays.contains_key(&ssrc) && self.replays.len() >= MAX_TRACKED_SSRCS {
            self.replays.clear();
        }
        let replay = self.replays.entry(ssrc).or_default();
        if !replay.check(index) {
            return Ok(None);
        }
        replay.accept(index);
        if word & 0x8000_0000 != 0 {
            self.keys.crypt(&mut datagram[8..end - 4], ssrc, index);
        }
        Ok(Some(&datagram[..end - 4]))
    }
}

#[cfg(test)]
mod tests {
    use super::{SrtcpReceiver, SrtcpSender};

    fn hex(data: &[u8]) -> String {
        data.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn matches_reference_srtcp_vectors() {
        let master = [17_u8; 46];
        let mut report = vec![0x81, 201, 0, 7];
        for value in [9_u32, 0x0102_0304, 0, 65_537, 0, 0, 0] {
            report.extend_from_slice(&value.to_be_bytes());
        }
        let mut sender = SrtcpSender::new(&master);
        assert_eq!(
            hex(&sender.protect(&report).expect("保护")),
            "81c90007000000097be70f45aaf3e99d678710634668ab4caacbd5ebd74f89b180000000e941f8bec2ad94141187"
        );
        assert_eq!(
            hex(&sender.protect(&report).expect("保护")),
            "81c9000700000009a5b04caf4da30d7f9680c2c2374def3687b0ca148af1f82780000001ff1e794c6b17fc263066"
        );
    }

    #[test]
    fn rejects_invalid_rtcp() {
        let mut sender = SrtcpSender::new(&[1_u8; 46]);
        assert!(sender.protect(&[0x80, 201, 0]).is_err());
        assert!(sender.protect(&[0x80, 201, 0, 1, 0, 0, 0, 1]).is_ok());
    }

    #[test]
    fn round_trips_and_rejects_replay() {
        let master = [17_u8; 46];
        let mut sender = SrtcpSender::new(&master);
        let mut receiver = SrtcpReceiver::new(&master);
        let report = [0x80, 201, 0, 1, 0, 0, 0, 9];
        let mut wire = sender.protect(&report).expect("保护");
        assert_eq!(
            receiver.unprotect(&mut wire).expect("解包"),
            Some(report.as_slice())
        );
        let mut replay = wire;
        assert!(receiver.unprotect(&mut replay).expect("重放").is_none());
    }
}
