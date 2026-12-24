//! RTP 头解析与序号/时间戳辅助。

use crate::{MediaStreamError, Result};

/// RTP 头字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpHeader {
    /// 标记位。
    pub marker: bool,
    /// 负载类型。
    pub payload_type: u8,
    /// 序号。
    pub sequence: u16,
    /// 时间戳。
    pub timestamp: u32,
    /// SSRC。
    pub ssrc: u32,
    /// 负载起始偏移。
    pub payload_offset: usize,
    /// 是否带填充。
    pub padding: bool,
}

/// 解析后的 RTP 包。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpPacket<'a> {
    /// 标记位。
    pub marker: bool,
    /// 负载类型。
    pub payload_type: u8,
    /// 序号。
    pub sequence: u16,
    /// 时间戳。
    pub timestamp: u32,
    /// SSRC。
    pub ssrc: u32,
    /// 去填充后的负载。
    pub payload: &'a [u8],
}

/// 是否为 RTCP 包。
pub const fn is_rtcp(data: &[u8]) -> bool {
    data.len() >= 2 && data[1] >= 192 && data[1] <= 223
}

/// 解析 RTP 头。
pub fn parse_header(data: &[u8]) -> Result<RtpHeader> {
    if data.len() < 12 {
        return Err(MediaStreamError::Rtp(
            mirrorage_core::locale::tr("短于 12 字节", "Shorter than 12 bytes").into(),
        ));
    }
    if data[0] >> 6 != 2 {
        return Err(MediaStreamError::Rtp(mirrorage_core::loc!(
            format,
            "版本 {}，期望 2",
            "Version {}, expected 2",
            data[0] >> 6
        )));
    }
    if is_rtcp(data) {
        return Err(MediaStreamError::Rtp(
            mirrorage_core::locale::tr("收到 RTCP 包", "Received RTCP packet").into(),
        ));
    }
    let mut offset = 12 + 4 * usize::from(data[0] & 0x0f);
    if data[0] & 0x10 != 0 {
        if data.len() < offset + 4 {
            return Err(MediaStreamError::Rtp(
                mirrorage_core::locale::tr("扩展头被截断", "Extension header truncated").into(),
            ));
        }
        let words = usize::from(u16::from_be_bytes([data[offset + 2], data[offset + 3]]));
        offset += 4 + words * 4;
    }
    if offset > data.len() {
        return Err(MediaStreamError::Rtp(
            mirrorage_core::locale::tr("头长度越过包", "Header length exceeds packet boundary")
                .into(),
        ));
    }
    Ok(RtpHeader {
        marker: data[1] & 0x80 != 0,
        payload_type: data[1] & 0x7f,
        sequence: u16::from_be_bytes([data[2], data[3]]),
        timestamp: u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
        ssrc: u32::from_be_bytes([data[8], data[9], data[10], data[11]]),
        payload_offset: offset,
        padding: data[0] & 0x20 != 0,
    })
}

/// 计算去填充后的负载结束位置。
pub fn payload_end(data: &[u8], header: &RtpHeader) -> Result<usize> {
    let mut end = data.len();
    if header.padding {
        if end == header.payload_offset {
            return Err(MediaStreamError::Rtp(
                mirrorage_core::locale::tr("填充包没有负载", "Padding packet has no payload")
                    .into(),
            ));
        }
        let padding = usize::from(data[end - 1]);
        if padding == 0 || padding > end - header.payload_offset {
            return Err(MediaStreamError::Rtp(
                mirrorage_core::locale::tr("填充长度非法", "Invalid padding length").into(),
            ));
        }
        end -= padding;
    }
    Ok(end)
}

/// 序号 `a` 是否新于 `b`。
pub const fn sequence_newer(a: u16, b: u16) -> bool {
    a != b && a.wrapping_sub(b) < 0x8000
}

/// 时间戳 `a` 是否新于 `b`。
pub const fn timestamp_newer(a: u32, b: u32) -> bool {
    a != b && a.wrapping_sub(b) < 0x8000_0000
}

/// RTP 时间戳扩展。
#[derive(Debug, Default)]
pub(crate) struct TimestampExtender {
    started: bool,
    last: u32,
    value: i64,
}

impl TimestampExtender {
    /// 扩展 RTP 时间戳。
    pub(crate) fn extend(&mut self, timestamp: u32) -> i64 {
        if !self.started {
            self.started = true;
            self.last = timestamp;
            self.value = i64::from(timestamp);
            return self.value;
        }
        self.value += i64::from(timestamp.wrapping_sub(self.last) as i32);
        self.last = timestamp;
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_header, payload_end, sequence_newer};

    fn packet() -> Vec<u8> {
        let mut data = vec![0x80, 0xe4, 0, 9, 0, 0, 0, 10, 0, 0, 0, 11];
        data.extend_from_slice(b"payload");
        data
    }

    #[test]
    fn parses_base_header() {
        let data = packet();
        let header = parse_header(&data).expect("头");
        assert!(header.marker);
        assert_eq!(header.payload_type, 100);
        assert_eq!(header.sequence, 9);
        assert_eq!(header.timestamp, 10);
        assert_eq!(header.ssrc, 11);
        assert_eq!(header.payload_offset, 12);
        assert_eq!(&data[header.payload_offset..], b"payload");
    }

    #[test]
    fn handles_extension_and_padding() {
        let mut data = vec![0xb0, 0x64, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3];
        data.extend_from_slice(&[0xbe, 0xde, 0, 1, 1, 2, 3, 4]);
        data.extend_from_slice(b"hi\x00\x02");
        let header = parse_header(&data).expect("扩展");
        assert_eq!(header.payload_offset, 20);
        assert_eq!(payload_end(&data, &header).expect("填充"), 22);
        assert_eq!(&data[20..22], b"hi");
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(parse_header(&[0xc0; 12]).is_err());
        assert!(parse_header(&[0x80; 11]).is_err());
        assert!(parse_header(&[0x80, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    }

    #[test]
    fn compares_wrapped_sequences() {
        assert!(sequence_newer(1, 65535));
        assert!(!sequence_newer(65535, 1));
        assert!(!sequence_newer(7, 7));
    }
}
