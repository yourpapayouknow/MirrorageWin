//! HEVC 多条带组帧。

use super::{AccessUnit, BandPart, HevcDepacketizer, MAX_ACCESS_UNIT, PlayoutClock};
use crate::rtp::{RtpPacket, sequence_newer};

const REORDER_WAIT_MS: u64 = 150;
const MAX_UNITS: usize = 32;

/// 条带解码顺序与帧暂存。
pub(super) struct BandGroup {
    base: u32,
    pub(super) count: u8,
    tracks: [HevcDepacketizer; 4],
    completed: Vec<AccessUnit>,
    held: Vec<AccessUnit>,
    next: Option<u16>,
    stalled: Option<u64>,
    frame: Option<AccessUnit>,
    frame_at: u64,
}

impl BandGroup {
    /// 创建多条带组帧器。
    pub(super) fn new(base: u32, count: u8) -> Self {
        Self {
            base,
            count,
            tracks: std::array::from_fn(|_| HevcDepacketizer {
                decode_orders: true,
                ..Default::default()
            }),
            completed: Vec::new(),
            held: Vec::with_capacity(MAX_UNITS),
            next: None,
            stalled: None,
            frame: None,
            frame_at: 0,
        }
    }

    /// 复位多条带帧状态。
    pub(super) fn rst(&mut self) {
        self.next = None;
        self.frame = None;
        self.stalled = None;
        self.held.clear();
    }

    /// 按 SSRC 接收条带包。
    pub(super) fn psh(
        &mut self,
        packet: &RtpPacket<'_>,
        now: u64,
        out: &mut Vec<AccessUnit>,
    ) -> bool {
        let track = packet.ssrc.wrapping_sub(self.base) as usize;
        if track >= usize::from(self.count) {
            return true;
        }
        self.tracks[track].push(packet, now, &mut self.completed);
        self.accptr(track, now, out)
    }

    /// 检查条带重排超时。
    pub(super) fn tck(
        &mut self,
        now: u64,
        clock: &PlayoutClock,
        out: &mut Vec<AccessUnit>,
    ) -> bool {
        for track in 0..usize::from(self.count) {
            self.tracks[track].tick(now, clock, &mut self.completed);
            if !self.accptr(track, now, out) {
                return false;
            }
        }
        !(self
            .stalled
            .is_some_and(|since| now.saturating_sub(since) >= REORDER_WAIT_MS)
            || self.frame.is_some() && now.saturating_sub(self.frame_at) >= REORDER_WAIT_MS)
    }

    /// 接收入序访问单元。
    fn accptr(&mut self, track: usize, now: u64, out: &mut Vec<AccessUnit>) -> bool {
        let mut completed = std::mem::take(&mut self.completed);
        let result = completed.drain(..).all(|mut unit| {
            unit.changed_bands = 1 << track;
            self.hld(unit, now, out)
        });
        self.completed = completed;
        result
    }

    /// 重排条带访问单元。
    fn hld(&mut self, mut unit: AccessUnit, now: u64, out: &mut Vec<AccessUnit>) -> bool {
        if unit.damaged {
            return self.next.is_none();
        }
        let Some(order) = unit.order else {
            return !unit.has_picture;
        };
        if unit.sync && self.next.is_none_or(|next| sequence_newer(order, next)) {
            unit.rebase = self.next.is_some();
            self.next = Some(order);
            self.frame = None;
            self.stalled = None;
            self.held
                .retain(|held| held.order.is_some_and(|value| sequence_newer(value, order)));
        }
        if self
            .next
            .is_some_and(|next| next != order && !sequence_newer(order, next))
        {
            return true;
        }
        if self.held.iter().any(|held| held.order == Some(order)) {
            return true;
        }
        if self.held.len() == MAX_UNITS {
            if self.next.is_some() {
                return false;
            }
            self.held.remove(0);
        }
        if self.next.is_none() && !unit.parameter_sets.is_empty() {
            out.push(AccessUnit {
                data: Vec::new(),
                parameter_sets: std::mem::take(&mut unit.parameter_sets),
                has_picture: false,
                sync: false,
                ..unit
            });
            return true;
        }
        self.held.push(unit);
        let mut progressed = false;
        while let Some(next) = self.next {
            let Some(index) = self.held.iter().position(|unit| unit.order == Some(next)) else {
                break;
            };
            let unit = self.held.swap_remove(index);
            self.next = Some(next.wrapping_add(1));
            progressed = true;
            if !self.join(unit, now, out) {
                return false;
            }
        }
        if self.next.is_none() || self.held.is_empty() {
            self.stalled = None;
        } else if progressed || self.stalled.is_none() {
            self.stalled = Some(now);
        }
        true
    }

    /// 合并完整 HEVC 帧。
    fn join(&mut self, mut unit: AccessUnit, now: u64, out: &mut Vec<AccessUnit>) -> bool {
        if !unit.has_picture {
            if !unit.parameter_sets.is_empty() {
                out.push(unit);
            }
            return true;
        }
        if let Some(frame) = &mut self.frame {
            if frame.timestamp != unit.timestamp
                || frame
                    .parts
                    .iter()
                    .map(|part| part.data.len())
                    .sum::<usize>()
                    + unit.data.len()
                    > MAX_ACCESS_UNIT
                || frame.parts.len() == MAX_UNITS
            {
                return false;
            }
            frame.parts.push(BandPart {
                index: unit.changed_bands.trailing_zeros(),
                data: std::mem::take(&mut unit.data),
                sync: unit.sync,
            });
            frame.parameter_sets.append(&mut unit.parameter_sets);
            frame.changed_bands |= unit.changed_bands;
            frame.sync |= unit.sync;
            frame.frame_end = unit.frame_end;
        } else {
            self.frame_at = now;
            unit.parts.push(BandPart {
                index: unit.changed_bands.trailing_zeros(),
                data: std::mem::take(&mut unit.data),
                sync: unit.sync,
            });
            self.frame = Some(unit);
        }
        if self.frame.as_ref().is_some_and(|frame| frame.frame_end) {
            out.extend(self.frame.take());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{HevcAssembler, RtpPacket, VideoEvent};

    /// 验证回绕后的条带顺序与整帧输出。
    #[test]
    fn band_order() {
        let mut assembler = HevcAssembler::new(1080);
        assembler.cfg_bands(10, 4);
        let mut output = Vec::new();
        for (band, order, tail) in [
            (0, 65534_u16, 0x10),
            (2, 0, 0x14),
            (1, 65535, 0x18),
            (3, 1, 0x1e),
        ] {
            let [hi, lo] = order.to_be_bytes();
            let header = if band == 0 { 0x26 } else { 0x02 };
            let packet = RtpPacket {
                marker: true,
                payload_type: 100,
                sequence: 5,
                timestamp: 91,
                ssrc: 10 + band,
                payload: &[header, 1, hi, lo, tail],
            };
            assembler.push(&packet, 5, &mut |event| output.push(event));
        }
        let [VideoEvent::AccessUnit(frame)] = output.as_slice() else {
            panic!("缺少完整条带帧");
        };
        assert_eq!(frame.bands, 4);
        assert_eq!(frame.changed_bands, 0b1111);
        assert_eq!(
            frame
                .parts
                .iter()
                .map(|part| part.index)
                .collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert_eq!(
            frame
                .parts
                .iter()
                .map(|part| part.data[6])
                .collect::<Vec<_>>(),
            [0x10, 0x18, 0x14, 0x1e]
        );
        assert!(frame.sync && frame.frame_end);
    }

    /// 验证后续同步帧跨过条带缺口。
    #[test]
    fn bnd_rsync() {
        let mut assembler = HevcAssembler::new(1080);
        assembler.cfg_bands(10, 4);
        let mut output = Vec::new();
        let mut sequence = [0; 4];
        let mut push = |band: usize, donl: u16, ts, key, end| {
            sequence[band] += 1;
            let [hi, lo] = donl.to_be_bytes();
            let packet = RtpPacket {
                marker: true,
                payload_type: 100,
                sequence: sequence[band],
                timestamp: ts,
                ssrc: 10 + band as u32,
                payload: &[
                    if key { 0x26 } else { 0x02 },
                    1,
                    hi,
                    lo,
                    if end { 2 } else { 0 },
                ],
            };
            assembler.push(&packet, u64::from(ts), &mut |event| output.push(event));
        };
        for (origin, ts) in [(10, 100), (18, 200), (26, 300)] {
            for band in 0..4 {
                push(band, origin + band as u16, ts, band == 0, band == 3);
            }
            push(0, origin + 4, ts + 1, false, false);
        }
        assert_eq!(assembler.counters(), (0, 3));
        assert!(!assembler.needs_keyframe());
        assert_eq!(output.len(), 3);
        for (event, ts) in output.iter().zip([100, 200, 300]) {
            assert!(
                matches!(event, VideoEvent::AccessUnit(frame) if frame.timestamp == ts && frame.discontinuity)
            );
        }
    }
}
