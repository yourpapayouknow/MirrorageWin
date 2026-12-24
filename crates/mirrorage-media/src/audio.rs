//! Apple 系统音频组包。

use std::collections::HashMap;

use crate::rtcp::{SenderReport, SenderTime};
use crate::rtp::{RtpPacket, TimestampExtender, sequence_newer};

pub const AUDIO_PT: u8 = 101;
pub const AUDIO_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: usize = 2;
pub const AUDIO_FRAMES: usize = 480;
pub const AUDIO_CONFIG: [u8; 4] = [0xf8, 0xe6, 0x50, 0x00];
const REORDER_MS: u64 = 20;
const MAX_HELD: usize = 32;

/// AAC-ELD 音频包。
#[derive(Debug)]
pub struct AudioPacket {
    pub data: Vec<u8>,
    pub timestamp: i64,
    pub lost: u16,
    pub start: bool,
    /// 发送端时间。
    pub sender_time: Option<SenderTime>,
}

/// 待排序的 RTP 负载。
struct Held {
    data: Vec<u8>,
    timestamp: u32,
}

/// 音频重排与时间戳扩展。
#[derive(Default)]
pub struct AudioOrder {
    source: Option<u32>,
    next: u16,
    start: bool,
    held: HashMap<u16, Held>,
    held_since: u64,
    timestamps: TimestampExtender,
    report: Option<SenderReport>,
}

impl AudioOrder {
    /// 接收音频 RTP 包。
    pub fn psh(&mut self, packet: RtpPacket<'_>, now: u64, emit: &mut impl FnMut(AudioPacket)) {
        if packet.payload_type != AUDIO_PT || packet.payload.is_empty() {
            return;
        }
        if self.source != Some(packet.ssrc) {
            while !self.held.is_empty() {
                self.skp(now, emit);
            }
            self.source = Some(packet.ssrc);
            self.next = packet.sequence;
            self.timestamps = TimestampExtender::default();
            self.report = None;
            self.start = true;
        }
        if packet.sequence == self.next {
            self.dlvr(packet.payload.to_vec(), packet.timestamp, 0, emit);
            self.drn(now, emit);
        } else if sequence_newer(packet.sequence, self.next) {
            if self.held.is_empty() {
                self.held_since = now;
            }
            self.held.entry(packet.sequence).or_insert_with(|| Held {
                data: packet.payload.to_vec(),
                timestamp: packet.timestamp,
            });
            if self.held.len() > MAX_HELD {
                self.skp(now, emit);
            }
        }
    }

    /// 更新音频发送端时钟。
    pub fn sr_clk(&mut self, report: SenderReport) {
        self.report = Some(report);
    }

    /// 跳过超时缺包。
    pub fn tck(&mut self, now: u64, emit: &mut impl FnMut(AudioPacket)) {
        if now.saturating_sub(self.held_since) >= REORDER_MS {
            self.skp(now, emit);
        }
    }

    /// 跳到最近的已收包。
    fn skp(&mut self, now: u64, emit: &mut impl FnMut(AudioPacket)) {
        let Some(sequence) = self
            .held
            .keys()
            .copied()
            .min_by_key(|s| s.wrapping_sub(self.next))
        else {
            return;
        };
        let held = self
            .held
            .remove(&sequence)
            .expect(mirrorage_core::locale::tr(
                "已找到待排序包",
                "Reordered packet found",
            ));
        let lost = sequence.wrapping_sub(self.next);
        self.next = sequence;
        self.dlvr(held.data, held.timestamp, lost, emit);
        self.drn(now, emit);
    }

    /// 交付连续音频包。
    fn drn(&mut self, now: u64, emit: &mut impl FnMut(AudioPacket)) {
        while let Some(held) = self.held.remove(&self.next) {
            self.dlvr(held.data, held.timestamp, 0, emit);
        }
        self.held_since = now;
    }

    /// 交付单个音频包。
    fn dlvr(
        &mut self,
        data: Vec<u8>,
        timestamp: u32,
        lost: u16,
        emit: &mut impl FnMut(AudioPacket),
    ) {
        self.next = self.next.wrapping_add(1);
        let timestamp = self.timestamps.extend(timestamp);
        emit(AudioPacket {
            data,
            timestamp,
            lost,
            start: std::mem::take(&mut self.start),
            sender_time: self
                .report
                .and_then(|report| report.ntp_tm(timestamp, AUDIO_RATE)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证重排、回绕、缺包和音源切换。
    #[test]
    fn aud_reorder() {
        let mut order = AudioOrder::default();
        let mut output = Vec::new();
        let mut emit = |packet: AudioPacket| {
            output.push((packet.data[0], packet.timestamp, packet.lost, packet.start));
        };
        let mut push = |seq, time, ssrc, value, arrival| {
            order.psh(
                RtpPacket {
                    marker: false,
                    payload_type: AUDIO_PT,
                    sequence: seq,
                    timestamp: time,
                    ssrc,
                    payload: &[value],
                },
                arrival,
                &mut emit,
            );
        };
        push(65534, u32::MAX - 479, 1, 1, 0);
        push(0, 480, 1, 3, 7);
        push(65535, 0, 1, 2, 8);
        push(2, 1440, 1, 4, 20);
        order.tck(39, &mut emit);
        assert_eq!(order.held.len(), 1);
        order.tck(40, &mut emit);
        assert!(order.held.is_empty());
        order.psh(
            RtpPacket {
                marker: false,
                payload_type: AUDIO_PT,
                sequence: 9,
                timestamp: 7,
                ssrc: 2,
                payload: &[5],
            },
            45,
            &mut emit,
        );
        let wrap = i64::from(u32::MAX) + 1;
        assert_eq!(
            output,
            [
                (1, wrap - 480, 0, true),
                (2, wrap, 0, false),
                (3, wrap + 480, 0, false),
                (4, wrap + 1440, 1, false),
                (5, 7, 0, true)
            ]
        );
    }
}
