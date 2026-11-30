//! RTCP 接收统计、接收报告与发送者报告解析。

use crate::rtp::sequence_newer;

/// 发送端 NTP 时间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SenderTime(u64);

impl SenderTime {
    /// 计算发送端时间差（微秒）。
    pub fn dlt_us(self, other: Self) -> i64 {
        let delta = self.0.wrapping_sub(other.0) as i64;
        ((i128::from(delta) * 1_000_000) / (1_i128 << 32)) as i64
    }

    /// 读取原始 NTP 定点值。
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// RTCP 发送者时钟。
#[derive(Clone, Copy, Debug)]
pub struct SenderReport {
    ntp: u64,
    rtp: u32,
}

impl SenderReport {
    /// 将近邻 RTP 时间戳映射到 NTP。
    pub fn ntp_tm(self, timestamp: i64, rate: u32) -> Option<SenderTime> {
        let delta = i64::from((timestamp as u32).wrapping_sub(self.rtp) as i32);
        if rate == 0 || self.ntp == 0 || delta.unsigned_abs() > u64::from(rate) * 10 {
            return None;
        }
        Some(SenderTime(
            self.ntp
                .wrapping_add_signed((delta << 32) / i64::from(rate)),
        ))
    }
}

/// 单个 SSRC 的接收统计。
#[derive(Debug, Default)]
pub struct ReceptionStats {
    started: bool,
    base_sequence: u32,
    highest_sequence: u32,
    received: u32,
    expected_prior: u32,
    received_prior: u32,
    jitter: f64,
    last_transit: f64,
    last_sender_report: Option<SenderReport>,
    sender_report_at: u64,
    last_packet_at: u64,
    keyframe_at: Option<u64>,
    keyframe_rtt: Option<u64>,
}

impl ReceptionStats {
    /// 是否已收到包。
    pub const fn started(&self) -> bool {
        self.started
    }

    /// 已接收的 RTP 包数。
    pub const fn received(&self) -> u32 {
        self.received
    }

    /// 累计丢包数；负值表示重复包。
    pub fn lost(&self) -> i64 {
        if !self.started {
            return 0;
        }
        let expected = self.highest_sequence.wrapping_sub(self.base_sequence) + 1;
        i64::from(expected) - i64::from(self.received)
    }

    /// 最近收包时间（毫秒）。
    pub const fn last_packet_at(&self) -> u64 {
        self.last_packet_at
    }

    /// 记录一个 RTP 包。
    pub fn record(&mut self, sequence: u16, timestamp: u32, arrival_ms: u64, clock_rate: u32) {
        self.last_packet_at = arrival_ms;
        let transit = arrival_ms as f64 * f64::from(clock_rate) / 1000.0 - f64::from(timestamp);
        if !self.started {
            self.started = true;
            self.base_sequence = u32::from(sequence);
            self.highest_sequence = u32::from(sequence);
            self.received = 1;
            self.last_transit = transit;
            return;
        }
        let highest = self.highest_sequence as u16;
        if sequence_newer(sequence, highest) {
            let mut cycles = self.highest_sequence & !0xffff;
            if sequence < highest {
                cycles += 1 << 16;
            }
            self.highest_sequence = cycles | u32::from(sequence);
        }
        self.received += 1;
        let difference = (transit - self.last_transit).abs();
        self.last_transit = transit;
        if difference < f64::from(clock_rate) * 10.0 {
            self.jitter += (difference - self.jitter) / 16.0;
        }
    }

    /// 记录发送者报告。
    pub fn observe_sender_report(&mut self, report: SenderReport, at_ms: u64) {
        self.last_sender_report = Some(report);
        self.sender_report_at = at_ms;
        // 关键帧请求后 150 ms 内的首个服务器报告视为应答
        if let Some(sent) = self.keyframe_at
            && self.keyframe_rtt.is_none()
        {
            let rtt = at_ms.saturating_sub(sent);
            if rtt <= 150 {
                self.keyframe_rtt = Some(rtt);
            }
        }
    }

    /// 记录关键帧请求时刻。
    pub fn note_keyframe(&mut self, at_ms: u64) {
        if self.keyframe_at.is_none() {
            self.keyframe_at = Some(at_ms);
        }
    }

    /// 读取关键帧往返时延。
    pub const fn keyframe_rtt_ms(&self) -> Option<u64> {
        self.keyframe_rtt
    }

    /// 换算发送端时刻为本地毫秒。
    pub fn lm(&self, sender: SenderTime, now_ms: u64) -> Option<u64> {
        let reference = self.last_sender_report?;
        let rtt = self.keyframe_rtt?;
        let delta = SenderTime(reference.ntp).dlt_us(sender);
        let half = i64::try_from(rtt / 2).ok()?.saturating_mul(1_000);
        let local = i64::try_from(now_ms).ok()?.saturating_mul(1_000) - half + delta;
        u64::try_from(local / 1_000).ok()
    }

    /// 映射收到的 RTP 时间戳。
    pub fn sr_tm(&self, timestamp: i64, rate: u32) -> Option<SenderTime> {
        self.last_sender_report?.ntp_tm(timestamp, rate)
    }

    /// 追加一个接收报告块。
    pub fn report_block(&mut self, output: &mut Vec<u8>, ssrc: u32, now_ms: u64) {
        let expected = self.highest_sequence.wrapping_sub(self.base_sequence) + 1;
        let lost = i64::from(expected) - i64::from(self.received);
        let lost = lost.clamp(-0x80_0000, 0x7f_ffff);
        let expected_interval = expected.wrapping_sub(self.expected_prior);
        let received_interval = self.received.wrapping_sub(self.received_prior);
        self.expected_prior = expected;
        self.received_prior = self.received;
        let fraction = if expected_interval > received_interval {
            ((u64::from(expected_interval - received_interval) * 256)
                / u64::from(expected_interval)) as u32
        } else {
            0
        };
        let delay = if self.sender_report_at == 0 {
            0
        } else {
            now_ms
                .saturating_sub(self.sender_report_at)
                .saturating_mul(65_536)
                .saturating_div(1000)
                .min(u64::from(u32::MAX)) as u32
        };
        output.extend_from_slice(&ssrc.to_be_bytes());
        output.extend_from_slice(&((fraction << 24) | (lost as u32 & 0x00ff_ffff)).to_be_bytes());
        output.extend_from_slice(&self.highest_sequence.to_be_bytes());
        output.extend_from_slice(&(self.jitter as u64 as u32).to_be_bytes());
        let middle = self
            .last_sender_report
            .map_or(0, |report| (report.ntp >> 16) as u32);
        output.extend_from_slice(&middle.to_be_bytes());
        output.extend_from_slice(&delay.to_be_bytes());
    }
}

/// 构造一条 receiver report；有统计时附带一个报告块。
pub fn receiver_report(
    sender_ssrc: u32,
    stats: Option<&mut ReceptionStats>,
    source_ssrc: u32,
    now_ms: u64,
) -> Vec<u8> {
    let mut output = Vec::with_capacity(32);
    let count = u8::from(stats.is_some());
    output.extend_from_slice(&[0x80 | count, 201, 0, 0]);
    output.extend_from_slice(&sender_ssrc.to_be_bytes());
    if let Some(stats) = stats {
        stats.report_block(&mut output, source_ssrc, now_ms);
    }
    let length = (output.len() / 4 - 1) as u16;
    output[2..4].copy_from_slice(&length.to_be_bytes());
    output
}

/// 遍历 RTCP 复合包中的发送者报告。
pub fn sender_reports(compound: &[u8], mut emit: impl FnMut(u32, SenderReport)) {
    let mut data = compound;
    while data.len() >= 8 {
        let length = 4 * (usize::from(u16::from_be_bytes([data[2], data[3]])) + 1);
        if length > data.len() {
            return;
        }
        let packet = &data[..length];
        if packet[1] == 200 && packet.len() >= 28 {
            emit(
                u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]),
                SenderReport {
                    ntp: u64::from_be_bytes(packet[8..16].try_into().unwrap()),
                    rtp: u32::from_be_bytes(packet[16..20].try_into().unwrap()),
                },
            );
        }
        data = &data[length..];
    }
}

#[cfg(test)]
mod tests {
    use super::{ReceptionStats, receiver_report, sender_reports};

    #[test]
    fn reports_cumulative_loss_and_highest_sequence() {
        let mut stats = ReceptionStats::default();
        stats.record(1, 100, 0, 24_000);
        stats.record(3, 300, 10, 24_000);
        let mut output = Vec::new();
        stats.report_block(&mut output, 0x1122_3344, 20);
        assert_eq!(output.len(), 24);
        assert_eq!(&output[..4], &0x1122_3344_u32.to_be_bytes());
        assert_eq!(output[4], 85);
        assert_eq!(&output[5..8], &[0, 0, 1]);
        assert_eq!(&output[8..12], &3_u32.to_be_bytes());
    }

    #[test]
    fn builds_receiver_report_lengths() {
        let mut stats = ReceptionStats::default();
        stats.record(1, 100, 0, 24_000);
        let with_block = receiver_report(9, Some(&mut stats), 7, 100);
        assert_eq!(with_block[0], 0x81);
        assert_eq!(u16::from_be_bytes([with_block[2], with_block[3]]), 7);
        let empty = receiver_report(9, None, 7, 100);
        assert_eq!(empty[0], 0x80);
        assert_eq!(u16::from_be_bytes([empty[2], empty[3]]), 1);
    }

    #[test]
    fn sr_ntp_map() {
        let mut report = vec![0x81, 200, 0, 6];
        report.extend_from_slice(&9_u32.to_be_bytes());
        report.extend_from_slice(&0x1234_5678_u32.to_be_bytes());
        report.extend_from_slice(&0x9abc_def0_u32.to_be_bytes());
        report.extend_from_slice(&123_u32.to_be_bytes());
        report.extend_from_slice(&0_u32.to_be_bytes());
        report.extend_from_slice(&0_u32.to_be_bytes());
        let mut seen = Vec::new();
        sender_reports(&report, |ssrc, report| {
            seen.push((ssrc, report));
        });
        let [(ssrc, audio)] = seen[..] else {
            panic!("缺少发送者报告")
        };
        assert_eq!(ssrc, 9);
        assert_eq!(audio.ntp, 0x1234_5678_9abc_def0);
        let video = super::SenderReport {
            rtp: u32::MAX - 239,
            ..audio
        };
        let audio_time = audio.ntp_tm(603, 48_000).unwrap();
        let video_time = video.ntp_tm(i64::from(u32::MAX) + 1, 24_000).unwrap();
        assert_eq!(video_time, audio_time);
        assert_eq!(
            audio.ntp_tm(48_603, 48_000).unwrap().dlt_us(video_time),
            1_000_000
        );
        assert!(video.ntp_tm(1_000_000, 24_000).is_none());
        let mut stats = ReceptionStats::default();
        stats.record(1, 123, 1000, 48_000);
        stats.observe_sender_report(audio, 1000);
        let response = receiver_report(1, Some(&mut stats), 9, 1500);
        assert_eq!(response[24..28], 0x5678_9abc_u32.to_be_bytes());
    }
}
