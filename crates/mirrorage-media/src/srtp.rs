//! SRTP：AES-256-CTR 载荷、HMAC-SHA1 认证与重放窗口。

use std::collections::HashMap;

use aes::Aes256;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use subtle::ConstantTimeEq;

use crate::rtp::{RtpPacket, parse_header, payload_end};
use crate::{MediaStreamError, Result};

const AUTH_TAG_LEN: usize = 10;
const SALT_LEN: usize = 14;
const REPLAY_WORDS: usize = 64;
const REPLAY_SIZE: u64 = (REPLAY_WORDS as u64) * 64;
const MAX_TRACKED_SSRCS: usize = 16;

/// 从 46 字节主密钥派生的单方向密钥。
pub struct Keys {
    cipher: Aes256,
    mac: Hmac<Sha1>,
    salt: [u8; SALT_LEN],
}

impl Keys {
    /// 按标签派生 cipher/auth/salt；视频用 0，RTCP 用 3。
    pub fn new(master: &[u8; 46], label: u8) -> Self {
        let cipher_key: [u8; 32] = derive(master, label);
        let auth_key: [u8; 20] = derive(master, label.wrapping_add(1));
        let salt: [u8; SALT_LEN] = derive(master, label.wrapping_add(2));
        let cipher = Aes256::new_from_slice(&cipher_key).expect(mirrorage_core::locale::tr(
            "固定 AES-256 密钥",
            "Fixed AES-256 key",
        ));
        let mac = <Hmac<Sha1> as Mac>::new_from_slice(&auth_key).expect(
            mirrorage_core::locale::tr("固定 HMAC 密钥", "Fixed HMAC key"),
        );
        Self { cipher, mac, salt }
    }

    /// AES-CTR 原地加/解密。
    pub fn crypt(&self, data: &mut [u8], ssrc: u32, index: u64) {
        let mut iv = [0_u8; 16];
        iv[..SALT_LEN].copy_from_slice(&self.salt);
        for (byte, ssrc_byte) in ssrc.to_be_bytes().iter().enumerate() {
            iv[4 + byte] ^= ssrc_byte;
        }
        for (byte, index_byte) in (index << 16).to_be_bytes().iter().enumerate() {
            iv[8 + byte] ^= index_byte;
        }
        let mut counter = u128::from_be_bytes(iv);
        for chunk in data.chunks_mut(16) {
            let mut block = counter.to_be_bytes();
            self.cipher
                .encrypt_block(GenericArray::from_mut_slice(&mut block));
            for (byte, mask) in chunk.iter_mut().zip(block.iter()) {
                *byte ^= mask;
            }
            counter = counter.wrapping_add(1);
        }
    }

    /// HMAC-SHA1 标签；RTP 带 ROC，RTCP 不带。
    pub fn tag(&self, data: &[u8], rollover: Option<u32>) -> [u8; 20] {
        let mut mac = self.mac.clone();
        mac.update(data);
        if let Some(rollover) = rollover {
            mac.update(&rollover.to_be_bytes());
        }
        let bytes = mac.finalize().into_bytes();
        let mut tag = [0_u8; 20];
        tag.copy_from_slice(&bytes);
        tag
    }
}

/// AES-256-CTR 密钥派生。
fn derive<const N: usize>(master: &[u8; 46], label: u8) -> [u8; N] {
    let cipher = Aes256::new_from_slice(&master[..32]).expect(mirrorage_core::locale::tr(
        "固定 AES-256 主密钥",
        "Fixed AES-256 master key",
    ));
    let mut iv = [0_u8; 16];
    iv[..SALT_LEN].copy_from_slice(&master[32..46]);
    iv[7] ^= label;
    let mut counter = u128::from_be_bytes(iv);
    let mut output = [0_u8; N];
    let mut offset = 0;
    while offset < N {
        let mut block = counter.to_be_bytes();
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut block));
        let take = (N - offset).min(16);
        output[offset..offset + take].copy_from_slice(&block[..take]);
        offset += take;
        counter = counter.wrapping_add(1);
    }
    output
}

/// SRTP 重放窗口。
#[derive(Debug, Clone)]
pub struct ReplayWindow {
    started: bool,
    highest: u64,
    window: [u64; REPLAY_WORDS],
}

impl Default for ReplayWindow {
    fn default() -> Self {
        Self {
            started: false,
            highest: 0,
            window: [0; REPLAY_WORDS],
        }
    }
}

impl ReplayWindow {
    /// 是否接受该索引。
    pub fn check(&self, index: u64) -> bool {
        if !self.started || index > self.highest {
            return true;
        }
        let distance = self.highest - index;
        if distance >= REPLAY_SIZE {
            return false;
        }
        self.window[(distance / 64) as usize] & (1 << (distance % 64)) == 0
    }

    /// 标记已接受。
    pub fn accept(&mut self, index: u64) {
        if !self.started {
            self.started = true;
            self.highest = index;
            self.window = [0; REPLAY_WORDS];
            self.window[0] = 1;
            return;
        }
        if index > self.highest {
            let shift = index - self.highest;
            if shift >= REPLAY_SIZE {
                self.window = [0; REPLAY_WORDS];
            } else {
                let words = (shift / 64) as usize;
                let bits = (shift % 64) as u32;
                for position in (0..REPLAY_WORDS).rev() {
                    let value = if position >= words {
                        let mut value = self.window[position - words] << bits;
                        if bits != 0 && position > words {
                            value |= self.window[position - words - 1] >> (64 - bits);
                        }
                        value
                    } else {
                        0
                    };
                    self.window[position] = value;
                }
            }
            self.window[0] |= 1;
            self.highest = index;
            return;
        }
        let distance = self.highest - index;
        if distance < REPLAY_SIZE {
            self.window[(distance / 64) as usize] |= 1 << (distance % 64);
        }
    }

    /// 由 16 位序号估算扩展索引。
    pub fn estimate_index(&self, sequence: u16) -> u64 {
        if !self.started {
            return u64::from(sequence);
        }
        let mut rollover = (self.highest >> 16) as u32;
        let highest_sequence = self.highest as u16;
        let sequence = i32::from(sequence);
        let highest = i32::from(highest_sequence);
        if highest_sequence < 0x8000 {
            if sequence - highest > 0x8000 && rollover > 0 {
                rollover -= 1;
            }
        } else if highest - 0x8000 > sequence {
            rollover += 1;
        }
        (u64::from(rollover) << 16) | (sequence as u64 & 0xffff)
    }
}

/// SRTP 接收器。
pub struct SrtpReceiver {
    keys: Keys,
    payload_type: u8,
    replays: HashMap<u32, ReplayWindow>,
}

impl SrtpReceiver {
    /// 创建接收器。
    pub fn new(master: &[u8; 46], payload_type: u8) -> Self {
        Self {
            keys: Keys::new(master, 0),
            payload_type,
            replays: HashMap::new(),
        }
    }

    /// 视频接收器（PT 100）。
    pub fn video(master: &[u8; 46]) -> Self {
        Self::new(master, 100)
    }

    /// 原地校验、解密并去填充；重放或非法包返回 `None`。
    pub fn unprotect<'a>(&mut self, datagram: &'a mut [u8]) -> Result<Option<RtpPacket<'a>>> {
        if datagram.len() < 12 + AUTH_TAG_LEN {
            return Ok(None);
        }
        let body_len = datagram.len() - AUTH_TAG_LEN;
        let header = match parse_header(&datagram[..body_len]) {
            Ok(header) => header,
            Err(_) => return Ok(None),
        };
        if header.payload_type != self.payload_type {
            return Ok(None);
        }
        if !self.replays.contains_key(&header.ssrc) && self.replays.len() >= MAX_TRACKED_SSRCS {
            self.replays.clear();
        }
        let replay = self.replays.entry(header.ssrc).or_default();
        let index = replay.estimate_index(header.sequence);
        if !replay.check(index) {
            return Ok(None);
        }
        let tag = self
            .keys
            .tag(&datagram[..body_len], Some((index >> 16) as u32));
        if tag[..AUTH_TAG_LEN].ct_eq(&datagram[body_len..]).unwrap_u8() != 1 {
            return Err(MediaStreamError::Authentication);
        }
        replay.accept(index);
        self.keys.crypt(
            &mut datagram[header.payload_offset..body_len],
            header.ssrc,
            index,
        );
        let end = payload_end(&datagram[..body_len], &header)?;
        Ok(Some(RtpPacket {
            marker: header.marker,
            payload_type: header.payload_type,
            sequence: header.sequence,
            timestamp: header.timestamp,
            ssrc: header.ssrc,
            payload: &datagram[header.payload_offset..end],
        }))
    }
}

/// SRTP 发送器；用于反馈与测试。
pub struct SrtpSender {
    keys: Keys,
    ssrc: u32,
    payload_type: u8,
    index: u64,
}

impl SrtpSender {
    /// 创建发送器。
    pub fn new(master: &[u8; 46], ssrc: u32, payload_type: u8) -> Self {
        Self::with_index(master, ssrc, payload_type, 0)
    }

    /// 从指定扩展序号开始。
    pub fn with_index(master: &[u8; 46], ssrc: u32, payload_type: u8, index: u64) -> Self {
        Self {
            keys: Keys::new(master, 0),
            ssrc,
            payload_type,
            index,
        }
    }

    /// 保护一个 RTP 包。
    pub fn protect(&mut self, payload: &[u8], timestamp: u32, marker: bool) -> Result<Vec<u8>> {
        if payload.len() > 65_000 {
            return Err(MediaStreamError::Srtp(
                mirrorage_core::locale::tr("RTP 负载过大", "RTP payload too large").into(),
            ));
        }
        let mut output = Vec::with_capacity(12 + payload.len() + AUTH_TAG_LEN);
        output.push(0x80);
        output.push(self.payload_type | if marker { 0x80 } else { 0 });
        output.extend_from_slice(&(self.index as u16).to_be_bytes());
        output.extend_from_slice(&timestamp.to_be_bytes());
        output.extend_from_slice(&self.ssrc.to_be_bytes());
        output.extend_from_slice(payload);
        self.keys.crypt(&mut output[12..], self.ssrc, self.index);
        let tag = self.keys.tag(&output, Some((self.index >> 16) as u32));
        output.extend_from_slice(&tag[..AUTH_TAG_LEN]);
        self.index += 1;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::{Keys, ReplayWindow, SrtpReceiver, SrtpSender, derive};
    use crate::MediaStreamError;

    fn hex(data: &[u8]) -> String {
        data.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn unhex(data: &str) -> Vec<u8> {
        data.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn derives_reference_key() {
        let master = [17_u8; 46];
        assert_eq!(
            hex(&derive::<32>(&master, 0)),
            "494c11ea796f09aa97fe4ccbe45617a3930f1b7f8f739ff2388cfde3bc3d5c37"
        );
    }

    #[test]
    fn decrypts_reference_srtp_vector() {
        let master = [17_u8; 46];
        let mut wire = unhex(
            "80e4ffff0000007b00000009816d5ea38aba09c2fa61cd4baa0f790874bd629471a8777e707c469247ea",
        );
        let packet = SrtpReceiver::video(&master)
            .unprotect(&mut wire)
            .expect("解包")
            .expect("包");
        assert_eq!(packet.payload, b"private HEVC payload");
        assert_eq!(packet.ssrc, 9);
        assert_eq!(packet.timestamp, 123);
    }

    #[test]
    fn handles_rollover_replay_and_tampering() {
        let master = [17_u8; 46];
        let mut sender = SrtpSender::with_index(&master, 9, 100, 65_535);
        let mut receiver = SrtpReceiver::video(&master);
        for _ in 0..3 {
            let mut wire = sender
                .protect(b"private HEVC payload", 123, false)
                .expect("保护");
            let packet = receiver.unprotect(&mut wire).expect("解包").expect("包");
            assert_eq!(packet.payload, b"private HEVC payload");
            let mut replay = wire;
            assert!(receiver.unprotect(&mut replay).expect("重放").is_none());
        }

        let mut tampered = sender
            .protect(b"private HEVC payload", 123, false)
            .expect("保护");
        let last = tampered.len() - 11;
        tampered[last] ^= 1;
        assert!(matches!(
            receiver.unprotect(&mut tampered),
            Err(MediaStreamError::Authentication)
        ));
    }

    #[test]
    fn replay_window_tracks_order() {
        let mut window = ReplayWindow::default();
        assert!(window.check(10));
        window.accept(10);
        assert!(window.check(11));
        assert!(!window.check(10));
        window.accept(11);
        assert!(window.check(9));
        assert_eq!(window.estimate_index(12), 12);
        assert_eq!(Keys::new(&[1_u8; 46], 0).tag(b"x", None).len(), 20);
    }
}
