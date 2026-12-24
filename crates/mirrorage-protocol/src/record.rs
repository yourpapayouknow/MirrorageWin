//! Apple enc1103 加密记录层。
//!
//! 认证后服务器发送 36 字节重钥块：u32 代数 + AES-128-ECB 包裹的 key/iv。
//! 从加密切换开始，双向消息均为：
//! `u16 BE 密文长度 || AES-128-CBC(u16 BE 正文长度 || 正文 || 填充 || SHA1(u32 BE 序号 || 前序字节))`。

use std::io::{self, Read};

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use cbc::{Decryptor, Encryptor};
use sha1::{Digest, Sha1};
use subtle::ConstantTimeEq;

const MAC_LEN: usize = 20;
const BLOCK: usize = 16;
const REKEY_LEN: usize = 36;
const MAX_RECORD: usize = 65_520;
const MAX_BODY: usize = MAX_RECORD - 2 - MAC_LEN;
const RECV_WINDOW: u32 = 6;

type CbcEnc = Encryptor<Aes128>;
type CbcDec = Decryptor<Aes128>;

/// 记录层错误。
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// 重钥块长度非法。
    #[error("{_mrg_l0}{0}{_mrg_l1}{REKEY_LEN}", _mrg_l0 = mirrorage_core::locale::tr("记录密钥长度 ", "Record key length "), _mrg_l1 = mirrorage_core::locale::tr("，期望 ", ", expected "))]
    InvalidRekeyLength(usize),
    /// 单条记录过长。
    #[error("{_mrg_l0}{0}{_mrg_l1}{MAX_BODY}", _mrg_l0 = mirrorage_core::locale::tr("记录正文 ", "Record body "), _mrg_l1 = mirrorage_core::locale::tr(" 字节超过 ", " bytes exceeds "))]
    BodyTooLarge(usize),
}

/// 从重钥块解包出的记录密钥。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordKeys {
    /// AES-128 密钥。
    pub key: [u8; 16],
    /// CBC 初始向量。
    pub iv: [u8; 16],
}

impl RecordKeys {
    /// 使用认证密钥解包 36 字节重钥块。
    pub fn unwrap(blob: &[u8], auth_key: &[u8; 16]) -> Result<Self, RecordError> {
        if blob.len() != REKEY_LEN {
            return Err(RecordError::InvalidRekeyLength(blob.len()));
        }
        let cipher = Aes128::new(GenericArray::from_slice(auth_key));
        let mut key = [0_u8; 16];
        let mut iv = [0_u8; 16];
        key.copy_from_slice(&blob[4..20]);
        iv.copy_from_slice(&blob[20..36]);
        cipher.decrypt_block(GenericArray::from_mut_slice(&mut key));
        cipher.decrypt_block(GenericArray::from_mut_slice(&mut iv));
        Ok(Self { key, iv })
    }

    /// 重钥代数。
    pub fn generation(blob: &[u8]) -> Option<u32> {
        (blob.len() == REKEY_LEN).then(|| u32::from_be_bytes([blob[0], blob[1], blob[2], blob[3]]))
    }
}

/// 出站记录封包器。
pub struct RecordSealer {
    cbc: CbcEnc,
    sequence: u32,
}

impl RecordSealer {
    /// 创建从序号 0 开始的封包器。
    pub fn new(keys: &RecordKeys) -> Self {
        Self::with_sequence(keys, 0)
    }

    /// 创建指定序号的封包器。
    pub fn with_sequence(keys: &RecordKeys, sequence: u32) -> Self {
        Self {
            cbc: CbcEnc::new(&keys.key.into(), &keys.iv.into()),
            sequence,
        }
    }

    /// 当前发送序号。
    pub const fn sequence(&self) -> u32 {
        self.sequence
    }

    /// 把一条消息追加为记录。
    pub fn seal_into(&mut self, output: &mut Vec<u8>, body: &[u8]) -> Result<(), RecordError> {
        if body.len() > MAX_BODY {
            return Err(RecordError::BodyTooLarge(body.len()));
        }
        let padding = (BLOCK - (2 + body.len() + MAC_LEN) % BLOCK) % BLOCK;
        let size = 2 + body.len() + padding + MAC_LEN;
        let start = output.len();
        output.reserve(2 + size);
        output.extend_from_slice(&(size as u16).to_be_bytes());
        let plain_start = output.len();
        output.extend_from_slice(&(body.len() as u16).to_be_bytes());
        output.extend_from_slice(body);
        output.resize(start + 2 + size - MAC_LEN, 0);

        let checksum_start = output.len();
        let digest = mac(self.sequence, &output[plain_start..checksum_start]);
        output.extend_from_slice(&digest);
        for block in output[plain_start..].as_chunks_mut::<BLOCK>().0 {
            self.cbc
                .encrypt_block_mut(GenericArray::from_mut_slice(block));
        }
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }

    /// 封包一条消息并返回独立缓冲。
    pub fn seal(&mut self, body: &[u8]) -> Result<Vec<u8>, RecordError> {
        let mut output = Vec::new();
        self.seal_into(&mut output, body)?;
        Ok(output)
    }
}

/// 一条已解包记录。
#[derive(Debug)]
pub enum Opened<'a> {
    /// 通过完整性校验的正文。
    Message(&'a [u8]),
    /// 记录已解密但序号窗口内没有匹配的 MAC；CBC 状态已推进。
    BadMac,
}

/// 入站记录拆包器。
pub struct RecordOpener {
    cbc: CbcDec,
    sequence: u32,
    buffer: Vec<u8>,
}

impl RecordOpener {
    /// 创建从序号 0 开始的拆包器。
    pub fn new(keys: &RecordKeys) -> Self {
        Self {
            cbc: CbcDec::new(&keys.key.into(), &keys.iv.into()),
            sequence: 0,
            buffer: Vec::with_capacity(MAX_RECORD),
        }
    }

    /// 当前接收序号。
    pub const fn sequence(&self) -> u32 {
        self.sequence
    }

    /// 读取并解包一条记录。
    pub fn read<'a>(&'a mut self, reader: &mut impl Read) -> io::Result<Opened<'a>> {
        let mut header = [0_u8; 2];
        reader.read_exact(&mut header)?;
        let size = usize::from(u16::from_be_bytes(header));
        if !(32..=MAX_RECORD).contains(&size) || !size.is_multiple_of(BLOCK) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                mirrorage_core::loc!(
                    format,
                    "记录长度 {size} 非法",
                    "Invalid record length {size}"
                ),
            ));
        }
        self.buffer.resize(size, 0);
        reader.read_exact(&mut self.buffer)?;
        for block in self.buffer.as_chunks_mut::<BLOCK>().0 {
            self.cbc
                .decrypt_block_mut(GenericArray::from_mut_slice(block));
        }

        let expected = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        let checksum_offset = size - MAC_LEN;
        let (plain, received) = self.buffer.split_at(checksum_offset);
        let mut matched = None;
        let first = expected.saturating_sub(1);
        for sequence in first..expected.saturating_add(RECV_WINDOW) {
            if mac(sequence, plain).as_slice().ct_eq(received).unwrap_u8() == 1 {
                matched = Some(sequence);
                break;
            }
        }
        let Some(sequence) = matched else {
            return Ok(Opened::BadMac);
        };
        self.sequence = sequence.wrapping_add(1);
        let body_length = usize::from(u16::from_be_bytes([plain[0], plain[1]]));
        if body_length > plain.len() - 2 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                mirrorage_core::loc!(
                    format,
                    "记录正文 {body_length} 字节越过记录边界",
                    "Record body {body_length} bytes exceeds record boundary"
                ),
            ));
        }
        Ok(Opened::Message(&plain[2..2 + body_length]))
    }
}

/// 计算记录 MAC。
fn mac(sequence: u32, data: &[u8]) -> [u8; MAC_LEN] {
    let mut hash = Sha1::new();
    hash.update(sequence.to_be_bytes());
    hash.update(data);
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::{Opened, RecordKeys, RecordOpener, RecordSealer};
    use aes::Aes128;
    use aes::cipher::generic_array::GenericArray;
    use aes::cipher::{BlockEncrypt, KeyInit};

    fn rekey() -> ([u8; 16], [u8; 36]) {
        let wrap = [7_u8; 16];
        let cipher = Aes128::new(GenericArray::from_slice(&wrap));
        let mut blob = [0_u8; 36];
        blob[3] = 1;
        blob[4..20].fill(11);
        blob[20..36].fill(13);
        for block in blob[4..].as_chunks_mut::<16>().0 {
            cipher.encrypt_block(GenericArray::from_mut_slice(block));
        }
        (wrap, blob)
    }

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
    fn round_trip_keeps_chaining_and_counters() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        let mut tx = RecordSealer::new(&keys);
        let mut rx = RecordOpener::new(&keys);
        let messages: [&[u8]; 4] = [b"", b"hello", &[0xab; 33], &[1_u8; 300]];
        let mut wire = Vec::new();
        for message in messages {
            tx.seal_into(&mut wire, message).expect("封包");
        }
        let mut cursor = std::io::Cursor::new(wire);
        for message in messages {
            match rx.read(&mut cursor).expect("拆包") {
                Opened::Message(body) => assert_eq!(body, message),
                Opened::BadMac => panic!("MAC 不匹配"),
            }
        }
    }

    #[test]
    fn tolerates_skipped_sequence_numbers() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        let mut tx = RecordSealer::with_sequence(&keys, 3);
        let mut rx = RecordOpener::new(&keys);
        let record = tx.seal(b"skip").expect("封包");
        let mut cursor = std::io::Cursor::new(record);
        assert!(matches!(
            rx.read(&mut cursor).expect("拆包"),
            Opened::Message(body) if body == b"skip"
        ));
        assert_eq!(rx.sequence(), 4);
    }

    #[test]
    fn unwraps_key_blob() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        assert_eq!(keys.key, [11_u8; 16]);
        assert_eq!(keys.iv, [13_u8; 16]);
        assert_eq!(RecordKeys::generation(&blob), Some(1));
    }

    #[test]
    fn matches_reference_wire_vector() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        let mut sealer = RecordSealer::new(&keys);
        assert_eq!(
            hex(&sealer.seal(b"first").expect("first")),
            "002059e92f16bd23e13fd68461c3ffc81be10065f982b42f7b028e136a5d01baec01"
        );
        assert_eq!(
            hex(&sealer.seal(b"second record").expect("second")),
            "00303e638c0b36c5c5c406ba9343ee5bd28696d208edd362a13548eb7be73eec72baecfdb554bdef4831d839adf99659aca5"
        );
    }

    #[test]
    fn rejects_tampering_and_bad_lengths() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        let mut tx = RecordSealer::new(&keys);
        let mut rx = RecordOpener::new(&keys);
        let mut wire = tx.seal(b"not authentic").expect("封包");
        wire[4] ^= 128;
        let mut cursor = std::io::Cursor::new(wire);
        assert!(matches!(
            rx.read(&mut cursor).expect("拆包"),
            Opened::BadMac
        ));

        let mut short = std::io::Cursor::new(vec![0_u8, 31]);
        assert!(rx.read(&mut short).is_err());
        assert!(RecordKeys::unwrap(&[0_u8; 35], &wrap).is_err());
    }

    #[test]
    fn decodes_reference_ciphertext() {
        let (wrap, blob) = rekey();
        let keys = RecordKeys::unwrap(&blob, &wrap).expect("解包");
        let mut rx = RecordOpener::new(&keys);
        let wire = unhex("002059e92f16bd23e13fd68461c3ffc81be10065f982b42f7b028e136a5d01baec01");
        let mut cursor = std::io::Cursor::new(wire);
        assert!(matches!(
            rx.read(&mut cursor).expect("拆包"),
            Opened::Message(body) if body == b"first"
        ));
    }
}
