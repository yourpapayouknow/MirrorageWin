//! HEVC RTP 组包：单条带 AU 组装、参数集与同步帧。

use std::collections::HashMap;

use crate::rtcp::SenderTime;
use crate::rtp::{RtpPacket, TimestampExtender, sequence_newer, timestamp_newer};

#[path = "bands.rs"]
mod bands;
use bands::BandGroup;
#[path = "playout.rs"]
mod playout;
use playout::{MIN_WAIT_MS, PlayoutClock};

const MAX_ACCESS_UNIT: usize = 32 << 20;
const MAX_NALS_PER_UNIT: usize = 4096;
const MAX_HELD_PACKETS: usize = 16_384;
const VIDEO_CLOCK_RATE: u32 = 24_000;
const NAL_AGGREGATION: u8 = 48;
const NAL_FRAGMENT: u8 = 49;
const NAL_PACI: u8 = 50;
const NAL_VPS: u8 = 32;
const NAL_SPS: u8 = 33;
const NAL_PPS: u8 = 34;

/// 视频编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// HEVC。
    Hevc,
    /// H.264。
    H264,
}

/// 媒体格式事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFormat {
    /// 编码。
    pub codec: VideoCodec,
    /// 条带数。
    pub bands: u8,
    /// 编码画布高度。
    pub height: u32,
    /// VPS/SPS/PPS。
    pub parameter_sets: Vec<Vec<u8>>,
}

/// 访问单元事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoAccessUnit {
    /// 四字节大端长度前缀的 NAL。
    pub data: Vec<u8>,
    /// 独立条带数据。
    pub parts: Vec<BandPart>,
    /// 扩展时间戳。
    pub timestamp: i64,
    /// 发送端时间。
    pub sender_time: Option<SenderTime>,
    /// 时间基。
    pub clock_rate: u32,
    /// 是否同步帧。
    pub sync: bool,
    /// 条带序号。
    pub band: u32,
    /// 条带数。
    pub bands: u32,
    /// 帧号。
    pub frame_id: i64,
    /// 是否帧结束。
    pub frame_end: bool,
    /// 已更新条带位图。
    pub changed_bands: u32,
    /// 是否时间戳不连续。
    pub discontinuity: bool,
    /// 帧首包到达的本机毫秒。
    pub first_ms: Option<u64>,
    /// 组包完成的本机毫秒。
    pub assembled: u64,
    /// 帧首包到达的接收线程毫秒。
    pub first_at: Option<u64>,
    /// 发送端换算后的本地毫秒时刻。
    pub sent_ms: Option<u64>,
}

/// 解码条带数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandPart {
    pub index: u32,
    pub data: Vec<u8>,
    pub sync: bool,
}

/// 视频事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoEvent {
    /// 新格式或参数集。
    Format(VideoFormat),
    /// 可解码访问单元。
    AccessUnit(VideoAccessUnit),
}

/// HEVC 组包器。
pub struct HevcAssembler {
    expected_ssrc: Option<u32>,
    depacketizer: HevcDepacketizer,
    bands: Option<Box<BandGroup>>,
    completed: Vec<AccessUnit>,
    parameter_sets: [Option<Vec<u8>>; 3],
    height: u32,
    timestamps: TimestampExtender,
    clock: PlayoutClock,
    frame_id: i64,
    frame_first: Option<u64>,
    awaiting_sync: bool,
    needs_keyframe: bool,
    discontinuity: bool,
    damaged_units: u64,
    sync_units: u64,
}

impl HevcAssembler {
    /// 创建单条带组包器。
    pub fn new(height: u32) -> Self {
        Self {
            expected_ssrc: None,
            depacketizer: HevcDepacketizer::default(),
            bands: None,
            completed: Vec::new(),
            parameter_sets: [None, None, None],
            height,
            timestamps: TimestampExtender::default(),
            clock: PlayoutClock::default(),
            frame_id: 0,
            frame_first: None,
            awaiting_sync: true,
            needs_keyframe: false,
            discontinuity: true,
            damaged_units: 0,
            sync_units: 0,
        }
    }

    /// 限定服务器 Answer 中的视频 SSRC。
    pub fn expect_ssrc(&mut self, ssrc: u32) {
        self.expected_ssrc = Some(ssrc);
    }

    /// 配置多条带视频。
    pub fn cfg_bands(&mut self, base: u32, count: u8) {
        self.expect_ssrc(base);
        self.bands = (2..=4)
            .contains(&count)
            .then(|| Box::new(BandGroup::new(base, count)));
    }

    /// 当前视频条带数。
    pub fn band_cnt(&self) -> u8 {
        self.bands.as_ref().map_or(1, |group| group.count)
    }

    /// 当前画布高度。
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// 推入一个 RTP 包并派发事件。
    pub fn push(&mut self, packet: &RtpPacket<'_>, now_ms: u64, emit: &mut impl FnMut(VideoEvent)) {
        if let Some(expected) = self.expected_ssrc
            && packet.ssrc.wrapping_sub(expected) >= u32::from(self.band_cnt())
        {
            return;
        }
        let mut completed = std::mem::take(&mut self.completed);
        if let Some(group) = &mut self.bands {
            if !group.psh(packet, now_ms, &mut completed) {
                self.damaged_units += 1;
                self.request_sync();
            }
        } else {
            self.depacketizer.push(packet, now_ms, &mut completed);
        }
        for unit in completed.drain(..) {
            self.accept(unit, now_ms, emit);
        }
        self.completed = completed;
    }

    /// 周期检查重排与停滞。
    pub fn tick(&mut self, now_ms: u64, emit: &mut impl FnMut(VideoEvent)) {
        let mut completed = std::mem::take(&mut self.completed);
        if let Some(group) = &mut self.bands {
            if !group.tck(now_ms, &self.clock, &mut completed) {
                self.damaged_units += 1;
                self.request_sync();
            }
        } else {
            self.depacketizer.tick(now_ms, &self.clock, &mut completed);
        }
        for unit in completed.drain(..) {
            self.accept(unit, now_ms, emit);
        }
        self.completed = completed;
    }

    /// 是否应请求新的同步帧。
    pub fn needs_keyframe(&self) -> bool {
        self.needs_keyframe
    }

    /// 判断是否等待同步帧。
    pub const fn wt_sync(&self) -> bool {
        self.awaiting_sync
    }

    /// 丢弃后续非同步单元并请求关键帧。
    pub fn request_sync(&mut self) {
        self.awaiting_sync = true;
        self.needs_keyframe = true;
        self.discontinuity = true;
        if let Some(group) = &mut self.bands {
            group.rst();
        }
    }

    /// 损坏与已交付同步访问单元计数。
    pub const fn counters(&self) -> (u64, u64) {
        (self.damaged_units, self.sync_units)
    }

    /// 读取带标记包的计数。
    pub const fn markers(&self) -> u64 {
        self.depacketizer.marker_seen
    }

    /// 接受一个完成的访问单元。
    fn accept(&mut self, unit: AccessUnit, now: u64, emit: &mut impl FnMut(VideoEvent)) {
        let mut parameters_changed = false;
        for set in unit.parameter_sets {
            let Some(kind) = set.first().map(|byte| (byte >> 1) & 0x3f) else {
                continue;
            };
            let index = match kind {
                NAL_VPS => 0,
                NAL_SPS => 1,
                NAL_PPS => 2,
                _ => continue,
            };
            if self.parameter_sets[index].as_deref() != Some(set.as_slice()) {
                self.parameter_sets[index] = Some(set);
                parameters_changed = true;
            }
        }
        if parameters_changed && self.parameter_sets.iter().all(Option::is_some) {
            emit(VideoEvent::Format(VideoFormat {
                codec: VideoCodec::Hevc,
                bands: self.band_cnt(),
                height: self.height,
                parameter_sets: self.parameter_sets.iter().flatten().cloned().collect(),
            }));
        }

        if unit.damaged {
            self.damaged_units += 1;
            self.request_sync();
            return;
        }
        if self.awaiting_sync {
            if unit.sync {
                self.awaiting_sync = false;
                self.needs_keyframe = false;
                self.discontinuity = true;
            } else {
                return;
            }
        }
        if !unit.has_picture || unit.data.is_empty() && unit.parts.is_empty() {
            return;
        }
        self.discontinuity |= unit.rebase;
        self.frame_id += 1;
        let first = self.frame_first.replace(now);
        if unit.sync {
            self.sync_units += 1;
        }
        let timestamp = self.timestamps.extend(unit.timestamp);
        self.clock.nt(timestamp, now);
        emit(VideoEvent::AccessUnit(VideoAccessUnit {
            data: unit.data,
            parts: unit.parts,
            timestamp,
            sender_time: None,
            clock_rate: VIDEO_CLOCK_RATE,
            sync: unit.sync,
            band: 0,
            bands: u32::from(self.band_cnt()),
            frame_id: self.frame_id,
            frame_end: true,
            changed_bands: unit.changed_bands,
            discontinuity: self.discontinuity,
            first_ms: first.map(|at| now.saturating_sub(at)),
            first_at: first,
            assembled: now,
            sent_ms: None,
        }));
        self.discontinuity = false;
    }
}

/// 单个 Access Unit 的构建结果。
struct AccessUnit {
    timestamp: u32,
    order: Option<u16>,
    data: Vec<u8>,
    parameter_sets: Vec<Vec<u8>>,
    sync: bool,
    has_picture: bool,
    frame_end: bool,
    changed_bands: u32,
    parts: Vec<BandPart>,
    damaged: bool,
    rebase: bool,
}

struct HeldPacket {
    payload: Vec<u8>,
    timestamp: u32,
    marker: bool,
    arrival: u64,
}

/// 单 SSRC 的 HEVC 去包器。
#[derive(Default)]
struct HevcDepacketizer {
    decode_orders: bool,
    decode_order: Option<u16>,
    next_sequence: Option<u16>,
    held: HashMap<u16, HeldPacket>,
    gap_since: u64,
    newest_held: u32,
    last_packet_at: u64,
    current_timestamp: Option<u32>,
    nal_units: Vec<u8>,
    count: usize,
    damaged: bool,
    in_fragment: bool,
    fragment_start: usize,
    marker_seen: u64,
}

impl HevcDepacketizer {
    /// 推入一个包。
    fn push(&mut self, packet: &RtpPacket<'_>, now: u64, out: &mut Vec<AccessUnit>) {
        let next = self.next_sequence.unwrap_or(packet.sequence);
        self.next_sequence = Some(next);
        if packet.sequence != next {
            if !sequence_newer(packet.sequence, next) {
                return;
            }
            if self.held.contains_key(&packet.sequence) {
                return;
            }
            if self.held.is_empty() {
                self.gap_since = now;
                self.newest_held = packet.timestamp;
            } else if timestamp_newer(packet.timestamp, self.newest_held) {
                self.newest_held = packet.timestamp;
            }
            self.held.insert(
                packet.sequence,
                HeldPacket {
                    payload: packet.payload.to_vec(),
                    timestamp: packet.timestamp,
                    marker: packet.marker,
                    arrival: now,
                },
            );
            if self.held.len() > MAX_HELD_PACKETS {
                self.skip_gap(now, out);
            }
            return;
        }
        self.process(packet.payload, packet.timestamp, packet.marker, now, out);
        self.next_sequence = Some(next.wrapping_add(1));
        self.drain_held(now, out);
    }

    /// 处理已按序到达的负载。
    fn process(
        &mut self,
        payload: &[u8],
        timestamp: u32,
        marker: bool,
        arrival: u64,
        out: &mut Vec<AccessUnit>,
    ) {
        if self
            .current_timestamp
            .is_some_and(|current| current != timestamp)
        {
            self.finish(out);
        }
        if self.current_timestamp.is_none() {
            self.current_timestamp = Some(timestamp);
        }
        self.last_packet_at = self.last_packet_at.max(arrival);
        if !self.process_hevc(payload) {
            self.damaged = true;
        }
        if marker {
            self.marker_seen += 1;
            self.finish(out);
        }
    }

    /// 清空当前 AU 并产出结果。
    fn finish(&mut self, out: &mut Vec<AccessUnit>) {
        let Some(timestamp) = self.current_timestamp.take() else {
            return;
        };
        let order = self.decode_order.take();
        let damaged = self.damaged || self.in_fragment;
        if damaged || self.count == 0 {
            if damaged {
                out.push(AccessUnit {
                    timestamp,
                    order,
                    data: Vec::new(),
                    parameter_sets: Vec::new(),
                    sync: false,
                    has_picture: false,
                    frame_end: false,
                    changed_bands: 0,
                    parts: Vec::new(),
                    damaged: true,
                    rebase: false,
                });
            }
            self.nal_units.clear();
            self.count = 0;
            self.damaged = false;
            self.in_fragment = false;
            return;
        }

        let mut parameter_sets = Vec::new();
        let mut offset = 0;
        while offset < self.nal_units.len() {
            let length =
                u32::from_be_bytes(self.nal_units[offset..offset + 4].try_into().unwrap()) as usize;
            let nal = &self.nal_units[offset + 4..offset + 4 + length];
            if is_parameter_set(nal) {
                parameter_sets.push(nal.to_vec());
            }
            offset += 4 + length;
        }

        let data = if parameter_sets.is_empty() {
            std::mem::take(&mut self.nal_units)
        } else {
            let mut data = Vec::new();
            let mut offset = 0;
            while offset < self.nal_units.len() {
                let length =
                    u32::from_be_bytes(self.nal_units[offset..offset + 4].try_into().unwrap())
                        as usize;
                let nal = &self.nal_units[offset + 4..offset + 4 + length];
                if !is_parameter_set(nal) {
                    data.extend_from_slice(&self.nal_units[offset..offset + 4 + length]);
                }
                offset += 4 + length;
            }
            self.nal_units.clear();
            data
        };
        let (sync, has_picture, frame_end) = scan_nals(&data);
        out.push(AccessUnit {
            timestamp,
            order,
            data,
            parameter_sets,
            sync,
            has_picture,
            frame_end,
            changed_bands: 1,
            parts: Vec::new(),
            damaged: false,
            rebase: false,
        });
        self.count = 0;
        self.damaged = false;
        self.in_fragment = false;
    }

    /// 按序处理已持有的包。
    fn drain_held(&mut self, now: u64, out: &mut Vec<AccessUnit>) {
        while let Some(next) = self.next_sequence {
            let Some(held) = self.held.remove(&next) else {
                self.gap_since = now;
                break;
            };
            self.process(
                &held.payload,
                held.timestamp,
                held.marker,
                held.arrival,
                out,
            );
            self.next_sequence = Some(next.wrapping_add(1));
        }
    }

    /// 放弃缺失序号并处理最低的持有包。
    fn skip_gap(&mut self, now: u64, out: &mut Vec<AccessUnit>) {
        let Some(lowest) = self.frst_hld() else {
            return;
        };
        self.damaged = true;
        self.drop_fragment();
        self.next_sequence = Some(lowest);
        self.drain_held(now, out);
    }

    /// 定位最早的待重排包。
    fn frst_hld(&self) -> Option<u16> {
        let next = self.next_sequence?;
        self.held
            .keys()
            .copied()
            .min_by_key(|seq| seq.wrapping_sub(next))
    }

    /// 周期检查重排与停滞。
    fn tick(&mut self, now: u64, clock: &PlayoutClock, out: &mut Vec<AccessUnit>) {
        if !self.held.is_empty() {
            if now.saturating_sub(self.gap_since) < MIN_WAIT_MS {
                return;
            }
            let timestamp = self
                .current_timestamp
                .or_else(|| self.frst_hld().map(|seq| self.held[&seq].timestamp));
            if let Some(timestamp) = timestamp
                && clock.exprd(
                    timestamp,
                    self.gap_since,
                    timestamp_newer(self.newest_held, timestamp),
                    now,
                )
            {
                self.skip_gap(now, out);
            }
        } else if let Some(timestamp) = self.current_timestamp
            && clock.exprd(timestamp, self.last_packet_at, false, now)
        {
            self.damaged = true;
            self.finish(out);
        }
    }

    /// 解析 HEVC RTP 负载。
    fn process_hevc(&mut self, payload: &[u8]) -> bool {
        if payload.len() < 3 {
            return false;
        }
        let nal_type = (payload[0] >> 1) & 0x3f;
        match nal_type {
            0..=47 => {
                self.drop_fragment();
                let Some(body) = self.ord_bdy(&payload[2..], true) else {
                    return false;
                };
                self.append_nal(&payload[..2], body)
            }
            NAL_AGGREGATION => {
                self.drop_fragment();
                let Some(mut body) = self.ord_bdy(&payload[2..], true) else {
                    return false;
                };
                while !body.is_empty() {
                    if body.len() < 2 {
                        return false;
                    }
                    let size = usize::from(u16::from_be_bytes([body[0], body[1]]));
                    if size == 0 || body.len() < 2 + size {
                        return false;
                    }
                    if !self.append_nal(&[], &body[2..2 + size]) {
                        return false;
                    }
                    body = &body[2 + size..];
                }
                true
            }
            NAL_FRAGMENT => {
                let fragment = payload[2];
                let start = fragment & 0x80 != 0;
                let end = fragment & 0x40 != 0;
                let Some(body) = self.ord_bdy(&payload[3..], start) else {
                    return false;
                };
                if start {
                    let header = [payload[0] & 0x81 | (fragment & 0x3f) << 1, payload[1]];
                    self.start_fragment(header);
                } else if !self.in_fragment {
                    return false;
                }
                self.continue_fragment(body, end)
            }
            NAL_PACI => true,
            _ => false,
        }
    }

    /// 读取条带解码顺序。
    fn ord_bdy<'a>(&mut self, body: &'a [u8], first: bool) -> Option<&'a [u8]> {
        if !self.decode_orders {
            return Some(body);
        }
        let (order, payload) = body.split_first_chunk::<2>()?;
        if first {
            self.decode_order.get_or_insert(u16::from_be_bytes(*order));
        }
        Some(payload)
    }

    /// 追加完整 NAL。
    fn append_nal(&mut self, header: &[u8], body: &[u8]) -> bool {
        let length = header.len() + body.len();
        if length == 0 || self.count >= MAX_NALS_PER_UNIT {
            return false;
        }
        self.nal_units
            .extend_from_slice(&(length as u32).to_be_bytes());
        self.nal_units.extend_from_slice(header);
        self.nal_units.extend_from_slice(body);
        self.count += 1;
        true
    }

    /// 开始分片 NAL。
    fn start_fragment(&mut self, header: [u8; 2]) {
        self.drop_fragment();
        self.fragment_start = self.nal_units.len();
        self.nal_units.extend_from_slice(&[0, 0, 0, 0]);
        self.nal_units.extend_from_slice(&header);
        self.in_fragment = true;
    }

    /// 追加分片并可在结束时定稿。
    fn continue_fragment(&mut self, body: &[u8], end: bool) -> bool {
        if self.nal_units.len() - self.fragment_start - 4 + body.len() > MAX_ACCESS_UNIT {
            self.drop_fragment();
            return false;
        }
        self.nal_units.extend_from_slice(body);
        if !end {
            return true;
        }
        self.in_fragment = false;
        let length = self.nal_units.len() - self.fragment_start - 4;
        if self.count >= MAX_NALS_PER_UNIT {
            self.nal_units.truncate(self.fragment_start);
            return false;
        }
        self.nal_units[self.fragment_start..self.fragment_start + 4]
            .copy_from_slice(&(length as u32).to_be_bytes());
        self.count += 1;
        true
    }

    /// 丢弃未完成分片。
    fn drop_fragment(&mut self) {
        if self.in_fragment {
            self.nal_units.truncate(self.fragment_start);
            self.in_fragment = false;
        }
    }
}

/// 是否为参数集 NAL。
fn is_parameter_set(nal: &[u8]) -> bool {
    matches!(
        nal.first().map(|byte| (byte >> 1) & 0x3f),
        Some(NAL_VPS | NAL_SPS | NAL_PPS)
    )
}

/// 扫描长度前缀 NAL。
fn scan_nals(data: &[u8]) -> (bool, bool, bool) {
    let mut sync = false;
    let mut picture = false;
    let mut frame_end = false;
    let mut offset = 0;
    while offset + 4 <= data.len() {
        let length = u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
        if offset + 4 + length > data.len() || length == 0 {
            break;
        }
        let nal = &data[offset + 4..offset + 4 + length];
        let nal_type = (nal[0] >> 1) & 0x3f;
        if (16..=23).contains(&nal_type) {
            sync = true;
        }
        if nal_type < 32 && nal.len() >= 3 {
            picture = true;
            frame_end = nal[nal.len() - 1] & 2 != 0;
        }
        offset += 4 + length;
    }
    (sync, picture, frame_end)
}

#[cfg(test)]
mod tests {
    use super::{HevcAssembler, VideoEvent};
    use crate::rtp::RtpPacket;

    fn nal(nal_type: u8, body: &[u8]) -> Vec<u8> {
        let mut payload = vec![nal_type << 1, 1];
        payload.extend_from_slice(body);
        payload
    }

    fn push(
        assembler: &mut HevcAssembler,
        payload: &[u8],
        sequence: u16,
        timestamp: u32,
        marker: bool,
        events: &mut Vec<VideoEvent>,
    ) {
        let packet = RtpPacket {
            marker,
            payload_type: 100,
            sequence,
            timestamp,
            ssrc: 9,
            payload,
        };
        assembler.push(&packet, 0, &mut |event| events.push(event));
    }

    #[test]
    fn assembles_parameter_sets_and_idr() {
        let mut assembler = HevcAssembler::new(720);
        let mut events = Vec::new();
        let vps = nal(32, &[0x11]);
        let sps = nal(33, &[0x22]);
        let pps = nal(34, &[0x33]);
        let idr = nal(19, &[0xaa, 0x02]);
        push(&mut assembler, &vps, 1, 100, false, &mut events);
        push(&mut assembler, &sps, 2, 100, false, &mut events);
        push(&mut assembler, &pps, 3, 100, false, &mut events);
        push(&mut assembler, &idr, 4, 100, true, &mut events);
        assert!(matches!(
            &events[0],
            VideoEvent::Format(format) if format.parameter_sets.len() == 3 && format.height == 720
        ));
        let VideoEvent::AccessUnit(unit) = &events[1] else {
            panic!("缺少访问单元");
        };
        assert!(unit.sync);
        assert_eq!(unit.timestamp, 100);
        assert_eq!(unit.clock_rate, 24_000);
        assert_eq!(unit.bands, 1);
        assert!(unit.frame_end);
        assert_eq!(&unit.data[..], [0, 0, 0, 4, 0x26, 1, 0xaa, 0x02]);
    }

    #[test]
    fn waits_for_sync_before_delivering() {
        let mut assembler = HevcAssembler::new(720);
        let mut events = Vec::new();
        let p = nal(1, &[0x01, 0x02]);
        let idr = nal(19, &[0xaa, 0x02]);
        push(&mut assembler, &p, 1, 100, true, &mut events);
        assert!(events.is_empty());
        push(&mut assembler, &idr, 2, 101, true, &mut events);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, VideoEvent::AccessUnit(_)))
        );
    }

    #[test]
    fn reassembles_fragmented_nal() {
        let mut assembler = HevcAssembler::new(720);
        let mut events = Vec::new();
        let vps = nal(32, &[0x11]);
        let sps = nal(33, &[0x22]);
        let pps = nal(34, &[0x33]);
        push(&mut assembler, &vps, 1, 100, false, &mut events);
        push(&mut assembler, &sps, 2, 100, false, &mut events);
        push(&mut assembler, &pps, 3, 100, false, &mut events);

        let mut start = vec![(49_u8) << 1, 1, 0x80 | 19];
        start.extend_from_slice(&[0xaa]);
        let middle = vec![(49_u8) << 1, 1, 19, 0xbb];
        let mut end = vec![(49_u8) << 1, 1, 0x40 | 19];
        end.extend_from_slice(&[0x02]);
        push(&mut assembler, &start, 4, 100, false, &mut events);
        push(&mut assembler, &middle, 5, 100, false, &mut events);
        push(&mut assembler, &end, 6, 100, true, &mut events);
        let unit = events
            .iter()
            .find_map(|event| match event {
                VideoEvent::AccessUnit(unit) => Some(unit),
                _ => None,
            })
            .expect("访问单元");
        assert_eq!(unit.data, [0, 0, 0, 5, 0x26, 1, 0xaa, 0xbb, 0x02]);
    }

    #[test]
    fn reorders_packets_and_flags_damage() {
        let mut assembler = HevcAssembler::new(720);
        let mut events = Vec::new();
        let vps = nal(32, &[0x11]);
        let sps = nal(33, &[0x22]);
        let pps = nal(34, &[0x33]);
        let idr = nal(19, &[0xaa, 0x02]);
        push(&mut assembler, &vps, 1, 100, false, &mut events);
        push(&mut assembler, &idr, 4, 100, true, &mut events);
        push(&mut assembler, &sps, 2, 100, false, &mut events);
        push(&mut assembler, &pps, 3, 100, false, &mut events);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, VideoEvent::AccessUnit(_)))
        );

        let mut damaged = Vec::new();
        let mut assembler = HevcAssembler::new(720);
        push(&mut assembler, &vps, 10, 200, false, &mut damaged);
        push(&mut assembler, &idr, 12, 200, true, &mut damaged);
        assembler.tick(499, &mut |event| damaged.push(event));
        assert!(!assembler.needs_keyframe());
        assembler.tick(500, &mut |event| damaged.push(event));
        assert!(assembler.needs_keyframe());
    }

    /// 验证迟到分片可重组帧。
    #[test]
    fn lt_rtp() {
        let mut assembler = HevcAssembler::new(720);
        let mut frames = Vec::new();
        let idr = nal(19, &[1, 2]);
        push(&mut assembler, &idr, 1, 100, true, &mut frames);
        push(
            &mut assembler,
            &[98, 1, 0x81, 0xaa],
            2,
            500,
            false,
            &mut frames,
        );
        push(
            &mut assembler,
            &[98, 1, 0x41, 0xcc],
            4,
            500,
            true,
            &mut frames,
        );
        assembler.tick(80, &mut |event| frames.push(event));
        assert!(!assembler.needs_keyframe());
        push(
            &mut assembler,
            &[98, 1, 1, 0xbb],
            3,
            500,
            false,
            &mut frames,
        );
        assert_eq!(assembler.counters(), (0, 1));
        let Some(VideoEvent::AccessUnit(frame)) = frames.last() else {
            panic!("缺少恢复帧")
        };
        assert_eq!(frame.timestamp, 500);
        assert!(frame.data.ends_with(&[0xaa, 0xbb, 0xcc]));
    }
}
