//! 性能监控叠加层采样与状态统计（对齐 open-screen-sharing DebugInfoMonitor）。

use std::collections::VecDeque;
use std::time::Instant;

use mirrorage_win::{HudRow, HudTone, PerfHudSnapshot};

/// 卡顿阈值（秒）。
const STUTTER_SECONDS: f64 = 0.05;
/// 时间线柱数（60 格 × 5 秒 = 5 分钟）。
const TIMELINE_SPANS: usize = 60;
const SPAN_SECONDS: u8 = 5;

#[derive(Debug, Clone, Copy, Default)]
struct Span {
    lateness: Option<f32>,
    stutters: u64,
    seconds: u8,
}

/// 采样输入参数。
#[derive(Debug, Clone, Copy)]
pub(crate) struct SampleInput<'a> {
    pub protocol: &'a str,
    pub protocol_tone: HudTone,
    pub codec: &'a str,
    pub remote_label: &'a str,
    pub resolution: (u32, u32),
    pub total_bytes: u64,
    pub rtt_ms: Option<f64>,
    pub udp_packets: Option<(u64, u64)>,
    pub video_losses: u64,
    pub is_video: bool,
}

/// 1 秒窗口性能监控器。
pub(crate) struct PerfMonitor {
    window_start: Instant,
    ready: u64,
    shown: u64,
    device_delays_ms: Vec<f64>,
    remote_delays_ms: Vec<f64>,
    last_present: Option<Instant>,
    lateness_s: Option<f64>,
    hitches: u64,
    remote_ms: Option<f64>,
    device_ms: Option<f64>,
    prev_bytes: Option<u64>,
    prev_packets: Option<(u64, u64)>,
    prev_losses: u64,
    timeline: VecDeque<Span>,
}

impl PerfMonitor {
    /// 创建监控器。
    pub(crate) fn new() -> Self {
        Self {
            window_start: Instant::now(),
            ready: 0,
            shown: 0,
            device_delays_ms: Vec::with_capacity(128),
            remote_delays_ms: Vec::with_capacity(128),
            last_present: None,
            lateness_s: None,
            hitches: 0,
            remote_ms: None,
            device_ms: None,
            prev_bytes: None,
            prev_packets: None,
            prev_losses: 0,
            timeline: VecDeque::with_capacity(TIMELINE_SPANS),
        }
    }

    /// 记录一帧到达客户端。
    pub(crate) fn record_ready(&mut self, remote_ms: Option<f64>) {
        self.ready += 1;
        if let Some(ms) = remote_ms
            && ms.is_finite()
            && ms >= 0.0
        {
            self.remote_delays_ms.push(ms);
        }
    }

    /// 记录一帧完成呈现。
    pub(crate) fn record_present(&mut self, arrival: Instant, presented_at: Instant) {
        self.shown += 1;
        let delay_s = presented_at
            .saturating_duration_since(arrival)
            .as_secs_f64();
        self.device_delays_ms.push(delay_s * 1000.0);
        let mut late_s = delay_s;
        if let Some(prev) = self.last_present {
            let interval = presented_at.saturating_duration_since(prev).as_secs_f64();
            if interval > STUTTER_SECONDS {
                late_s = late_s.max(interval);
            }
        }
        self.last_present = Some(presented_at);
        self.lateness_s = Some(self.lateness_s.map_or(late_s, |cur| cur.max(late_s)));
        if late_s > STUTTER_SECONDS {
            self.hitches += 1;
        }
    }

    /// 完成当前 1 秒窗口采样并生成 HUD 快照。
    pub(crate) fn sample(&mut self, input: SampleInput<'_>) -> PerfHudSnapshot {
        let now = Instant::now();
        let elapsed = now
            .saturating_duration_since(self.window_start)
            .as_secs_f64();
        let measured = self.prev_bytes.is_some() && elapsed > 0.05;

        let bits_per_sec = if measured && let Some(prev) = self.prev_bytes {
            let added = input.total_bytes.saturating_sub(prev);
            Some((added as f64) * 8.0 / elapsed)
        } else {
            None
        };

        let loss_ratio = if let Some((recv, exp)) = input.udp_packets {
            let (d_recv, d_exp) = match self.prev_packets {
                Some((pr, pe)) if recv >= pr && exp >= pe => (recv - pr, exp - pe),
                _ => (recv, exp),
            };
            (d_exp > 0).then(|| (d_exp.saturating_sub(d_recv)) as f64 / d_exp as f64)
        } else {
            None
        };

        let delta_losses = input.video_losses.saturating_sub(self.prev_losses);

        if !self.device_delays_ms.is_empty() {
            let sum: f64 = self.device_delays_ms.iter().sum();
            self.device_ms = Some(sum / self.device_delays_ms.len() as f64);
        }
        if !self.remote_delays_ms.is_empty() {
            let sum: f64 = self.remote_delays_ms.iter().sum();
            self.remote_ms = Some(sum / self.remote_delays_ms.len() as f64);
        }

        let ready_fps = measured.then(|| self.ready as f64 / elapsed);
        let shown_fps = measured.then(|| self.shown as f64 / elapsed);
        let network_ms = input.rtt_ms.map(|rtt| rtt / 2.0);
        let total_latency = match (self.remote_ms, network_ms, self.device_ms) {
            (Some(r), Some(n), Some(d)) => Some(r + n + d),
            (None, Some(n), Some(d)) => Some(n + d),
            (Some(r), None, Some(d)) => Some(r + d),
            _ => None,
        };

        if measured {
            let need_new = self
                .timeline
                .back()
                .is_none_or(|span| span.seconds >= SPAN_SECONDS);
            if need_new {
                if self.timeline.len() == TIMELINE_SPANS {
                    self.timeline.pop_front();
                }
                self.timeline.push_back(Span::default());
            }
            if let Some(span) = self.timeline.back_mut() {
                span.seconds += 1;
                span.stutters += self.hitches.max(delta_losses);
                if let Some(late) = self.lateness_s {
                    let late_f32 = late as f32;
                    span.lateness = Some(span.lateness.map_or(late_f32, |cur| cur.max(late_f32)));
                }
            }
        }

        let stutters: u64 = self.timeline.iter().map(|s| s.stutters).sum();
        let drops_frames =
            input.is_video && matches!((ready_fps, shown_fps), (Some(r), Some(s)) if r - s > 1.0);

        let mut rows = Vec::with_capacity(7);
        rows.push(HudRow {
            label: mirrorage_core::locale::tr("延迟", "Latency").into(),
            value: fmt_ms(total_latency),
            tone: tone_of(total_latency, 100.0, 200.0),
        });
        rows.push(HudRow {
            label: format!("  {}", input.remote_label),
            value: fmt_ms(self.remote_ms),
            tone: tone_of(self.remote_ms, 50.0, 100.0),
        });
        rows.push(HudRow {
            label: mirrorage_core::locale::tr("  网络", "  Network").into(),
            value: fmt_ms(network_ms),
            tone: tone_of(network_ms, 25.0, 50.0),
        });
        rows.push(HudRow {
            label: mirrorage_core::locale::tr("  本机", "  This PC").into(),
            value: fmt_ms(self.device_ms),
            tone: tone_of(self.device_ms, 2000.0 / 60.0, STUTTER_SECONDS * 1000.0),
        });
        rows.push(HudRow {
            label: mirrorage_core::locale::tr("码率", "Bitrate").into(),
            value: fmt_bitrate(bits_per_sec),
            tone: HudTone::Normal,
        });
        if input.udp_packets.is_some() {
            rows.push(HudRow {
                label: mirrorage_core::locale::tr("丢包率", "Packet Loss").into(),
                value: loss_ratio.map_or_else(|| "—".into(), |v| format!("{:.1}%", v * 100.0)),
                tone: tone_of(loss_ratio, 0.01, 0.05),
            });
        }
        rows.push(HudRow {
            label: mirrorage_core::locale::tr("卡顿", "Stutters").into(),
            value: stutters.to_string(),
            tone: tone_of(Some(stutters as f64), 1.0, 10.0),
        });

        let resolution = if input.resolution.0 > 0 && input.resolution.1 > 0 {
            format!("{}x{}", input.resolution.0, input.resolution.1)
        } else {
            "—".into()
        };
        let fps_text = shown_fps.map_or_else(|| "—".into(), |fps| format!("{fps:.0} fps"));
        let timeline = self.timeline.iter().map(|s| s.lateness).collect();

        // 重置当前 1 秒窗口计数器。
        self.window_start = now;
        self.ready = 0;
        self.shown = 0;
        self.device_delays_ms.clear();
        self.remote_delays_ms.clear();
        self.lateness_s = None;
        self.hitches = 0;
        self.prev_bytes = Some(input.total_bytes);
        self.prev_packets = input.udp_packets;
        self.prev_losses = input.video_losses;

        PerfHudSnapshot {
            protocol: input.protocol.into(),
            protocol_tone: input.protocol_tone,
            codec: input.codec.into(),
            resolution,
            fps_text,
            fps_tone: if drops_frames {
                HudTone::Warn
            } else {
                HudTone::Normal
            },
            rows,
            timeline,
            stutter_threshold: STUTTER_SECONDS as f32,
        }
    }
}

fn fmt_ms(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |ms| format!("{ms:.1} ms"))
}

fn fmt_bitrate(bps: Option<f64>) -> String {
    let Some(bps) = bps else {
        return "—".into();
    };
    if bps >= 1_000_000.0 {
        format!("{:.1} Mbps", bps / 1_000_000.0)
    } else if bps >= 1_000.0 {
        format!("{:.0} kbps", bps / 1_000.0)
    } else {
        format!("{bps:.0} bps")
    }
}

fn tone_of(value: Option<f64>, warning: f64, severe: f64) -> HudTone {
    let Some(v) = value else {
        return HudTone::Normal;
    };
    if v >= severe {
        HudTone::Severe
    } else if v >= warning {
        HudTone::Warn
    } else {
        HudTone::Normal
    }
}
