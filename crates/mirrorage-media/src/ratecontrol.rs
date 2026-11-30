//! AVConference RCTL 带宽反馈与单向相对时延（OWRD）估计。

use std::collections::HashMap;

/// 视频 RTP 时基。
const VIDEO_CLOCK_RATE: f64 = 24_000.0;
/// 追踪的视频 SSRC 上限。
const MAX_TRACKED_SSRC: usize = 16;
/// 短期均值权重。
const SHORT_WEIGHT: f64 = 0.1;
/// 长期均值权重。
const LONG_WEIGHT: f64 = 0.0001;
/// 时延尖峰阈值（毫秒）。
const SPURIOUS_LAG: f64 = 30.0;
/// 连续异常后的重置阈值。
const RESET_AFTER: i32 = 30;
/// 时间戳跳跃判定倍数。
const SPIKE_FACTOR: f64 = 10.0;
/// 尖峰回落判定倍数。
const SETTLED_FACTOR: f64 = 1.2;

/// RCTL 带宽反馈状态。
pub struct RateFeedback {
    have_sample: bool,
    sample_timestamp: u32,
    sample_arrival_ms: u64,
    sample_received: u32,
    received: u32,
    delay: OwrdEstimator,
    burst_loss: u32,
    highest: HashMap<u32, u16>,
    video_arrived: bool,
}

impl RateFeedback {
    /// 创建空反馈状态。
    pub fn new() -> Self {
        Self {
            have_sample: false,
            sample_timestamp: 0,
            sample_arrival_ms: 0,
            sample_received: 0,
            received: 0,
            delay: OwrdEstimator::default(),
            burst_loss: 0,
            highest: HashMap::new(),
            video_arrived: false,
        }
    }

    /// 重建反馈状态。
    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// 标记视频已到达；之后才发送反馈。
    pub fn mark_video_arrived(&mut self) {
        self.video_arrived = true;
    }

    /// 记录一个视频 RTP 包。
    pub fn record(&mut self, ssrc: u32, sequence: u16, timestamp: u32, arrival_ms: u64) {
        if let Some(&highest) = self.highest.get(&ssrc) {
            let step = sequence.wrapping_sub(highest);
            if step != 0 && step <= 0x7ffe {
                self.burst_loss = self.burst_loss.max(u32::from(step) - 1);
                self.highest.insert(ssrc, sequence);
            }
        } else {
            if self.highest.len() >= MAX_TRACKED_SSRC {
                self.highest.clear();
            }
            self.highest.insert(ssrc, sequence);
        }
        if !self.have_sample || self.sample_timestamp.wrapping_sub(timestamp) > 0x7fff_fffe {
            self.have_sample = true;
            self.sample_timestamp = timestamp;
            self.sample_arrival_ms = arrival_ms;
            self.sample_received = self.received;
            self.delay
                .sample(timestamp, VIDEO_CLOCK_RATE, arrival_ms as u32);
        }
        self.received += 1;
    }

    /// 追加 32 字节 RCTL APP 包；无样本或视频未到达时不追加。
    pub fn append_report(&mut self, output: &mut Vec<u8>, sender: u32, now_ms: u64) -> bool {
        if !self.have_sample || !self.video_arrived {
            return false;
        }
        output.extend_from_slice(&[0x80, 204, 0, 7]);
        output.extend_from_slice(&sender.to_be_bytes());
        output.extend_from_slice(b"RCTL");
        output.extend_from_slice(&[0x85, 0, 0, 4]);
        output.extend_from_slice(&((self.sample_timestamp >> 8) as u16).to_be_bytes());
        output.extend_from_slice(&[0, 0, 0, 0]);
        let since_arrival = now_ms
            .saturating_sub(self.sample_arrival_ms)
            .min(u64::from(u16::MAX));
        output.extend_from_slice(&(since_arrival as u16).to_be_bytes());
        let clock = (now_ms.saturating_mul(1024) / 1000) as u16;
        output.extend_from_slice(&clock.to_be_bytes());
        let packed_delay =
            saturating_u32(self.delay.value * 8192.0).min(u32::from(u16::MAX)) as u16;
        output.extend_from_slice(&packed_delay.to_be_bytes());
        let packed = ((self.burst_loss.min(15) << 12) | (self.sample_received & 0x0fff)) as u16;
        output.extend_from_slice(&packed.to_be_bytes());
        output.extend_from_slice(&[0, 0]);
        self.burst_loss = 0;
        true
    }
}

impl Default for RateFeedback {
    fn default() -> Self {
        Self::new()
    }
}

/// AVConference OWRD 估计器。
#[derive(Default)]
struct OwrdEstimator {
    send: OwrdClock,
    receive: OwrdClock,
    first_send: f64,
    first_receive: f64,
    short: f64,
    long: f64,
    value: f64,
    spurious: i32,
}

impl OwrdEstimator {
    /// 采样一帧的发送与到达时间。
    fn sample(&mut self, timestamp: u32, clock_rate: f64, arrival_ms: u32) {
        let (send, send_reset) = self.send.relative(timestamp, clock_rate);
        if send_reset {
            self.reset();
        }
        if send < 0.0 {
            return;
        }
        let (receive, receive_reset) = self.receive.relative(arrival_ms, 1000.0);
        if receive_reset {
            self.reset();
        }
        if receive < 0.0 {
            return;
        }
        if self.first_send == 0.0 {
            self.first_send = send;
        }
        if self.first_receive == 0.0 {
            self.first_receive = receive;
        }
        let lag = (receive - self.first_receive) - (send - self.first_send);
        if self.short == 0.0 || self.long == 0.0 {
            self.short = lag;
            self.long = lag;
        }
        if lag - self.short > SPURIOUS_LAG || self.long - lag > SPURIOUS_LAG {
            if self.send.spike || self.receive.spike {
                self.spurious = 0;
                return;
            }
            self.spurious += 1;
            if self.spurious > RESET_AFTER {
                self.reset();
            }
            return;
        }
        self.spurious = 0;
        self.long = (1.0 - LONG_WEIGHT) * self.long + LONG_WEIGHT * lag;
        self.short = (1.0 - SHORT_WEIGHT) * self.short + SHORT_WEIGHT * lag;
        self.value = self.short - self.long;
        if self.value < 0.0 {
            self.long = self.short;
            self.value = 0.0;
        }
    }

    /// 清空均值与时间戳步长，保留 OWRD 结果与回绕计数。
    fn reset(&mut self) {
        for clock in [&mut self.send, &mut self.receive] {
            clock.base = 0;
            clock.last = 0;
            clock.seen = 0;
            clock.step = 0.0;
        }
        self.first_send = 0.0;
        self.first_receive = 0.0;
        self.short = 0.0;
        self.long = 0.0;
    }
}

/// 单个时钟的相对时间与跳跃判定。
#[derive(Default)]
struct OwrdClock {
    base: u32,
    last: u32,
    wraps: u64,
    seen: u32,
    step: f64,
    spike: bool,
    disorder: i32,
    disorder_at: u32,
}

impl OwrdClock {
    /// 计算相对时间；负值表示重复或丢弃，布尔表示需要重置估计器。
    fn relative(&mut self, timestamp: u32, rate: f64) -> (f64, bool) {
        if self.base == 0 {
            self.base = timestamp;
        }
        let relative = timestamp.wrapping_sub(self.base);
        if relative == self.last {
            return (-1.0, false);
        }
        let (dropped, reset) = self.dropped(timestamp);
        if dropped {
            return (-2.0, reset);
        }
        if relative.wrapping_sub(self.last) <= 0x7fff_fffe {
            if relative < self.last {
                self.wraps += 1;
            }
            self.last = relative;
        }
        // AVConference 把每次 32 位回绕按 2^32-1 计。
        let value = (self.wraps as f64 * f64::from(u32::MAX) + f64::from(relative)) / rate;
        (value, reset)
    }

    /// 判定时间戳跳跃并更新步长。
    fn dropped(&mut self, timestamp: u32) -> (bool, bool) {
        if self.seen == 0 {
            self.seen = timestamp;
            return (false, false);
        }
        let step = timestamp.wrapping_sub(self.seen);
        let mut dropped = false;
        let mut reset = false;
        if self.step > 0.0 {
            if step >= 0x7fff_ffff {
                dropped = true;
                reset = self.out_of_order(timestamp);
            } else if f64::from(step) > self.step * SPIKE_FACTOR {
                self.spike = true;
                self.disorder = 0;
                dropped = true;
                reset = self.out_of_order(timestamp);
            } else {
                if self.spike && f64::from(step) < self.step * SETTLED_FACTOR {
                    reset = true;
                }
                self.disorder = 0;
                self.seen = timestamp;
                self.spike = false;
            }
        }
        if self.step == 0.0 {
            self.step = f64::from(step);
        } else {
            self.step = 0.9 * self.step + 0.1 * f64::from(step);
        }
        (dropped, reset)
    }

    /// 记录乱序并判断是否超过重置阈值。
    fn out_of_order(&mut self, timestamp: u32) -> bool {
        if timestamp.wrapping_sub(self.disorder_at) <= 0x7fff_fffe {
            self.disorder += 1;
        } else {
            self.disorder = 0;
        }
        self.disorder_at = timestamp;
        self.disorder > RESET_AFTER
    }
}

/// 与 AVConference 一致的饱和转换。
fn saturating_u32(value: f64) -> u32 {
    // NaN 与负值都归零，保持与 Go saturatingUint32 相同。
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        value as u32
    }
}

#[cfg(test)]
mod tests {
    use super::RateFeedback;

    /// AVConference 序列化注释中的参考向量。
    #[test]
    fn rctl_matches_reference_layout() {
        let mut feedback = RateFeedback::new();
        feedback.have_sample = true;
        feedback.sample_timestamp = 0x0012_3400;
        feedback.sample_arrival_ms = 0;
        feedback.sample_received = 0x567;
        feedback.burst_loss = 3;
        feedback.video_arrived = true;
        feedback.delay.value = 1024.0 / 8192.0;
        let mut output = Vec::new();
        assert!(feedback.append_report(&mut output, 0x0102_0304, 126));
        let expected = [
            0x80, 0xcc, 0x00, 0x07, 0x01, 0x02, 0x03, 0x04, b'R', b'C', b'T', b'L', 0x85, 0x00,
            0x00, 0x04, 0x12, 0x34, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x00, 0x81, 0x04, 0x00,
            0x35, 0x67, 0x00, 0x00,
        ];
        assert_eq!(output, expected);
        assert_eq!(feedback.burst_loss, 0);
    }

    /// 序号跳跃累计为突发丢失，并在打包字段的高 4 位体现。
    #[test]
    fn records_burst_loss_between_sequence_steps() {
        let mut feedback = RateFeedback::new();
        feedback.record(7, 100, 1000, 0);
        feedback.record(7, 104, 2000, 10);
        feedback.mark_video_arrived();
        let mut output = Vec::new();
        assert!(feedback.append_report(&mut output, 1, 10));
        let packed = u16::from_be_bytes([output[28], output[29]]);
        assert_eq!(packed >> 12, 3);
    }

    /// 同一时间戳只采样一次，接收计数仍逐包递增。
    #[test]
    fn samples_once_per_timestamp() {
        let mut feedback = RateFeedback::new();
        feedback.record(1, 1, 1000, 0);
        let sampled = feedback.sample_timestamp;
        feedback.record(1, 2, 1000, 10);
        assert_eq!(feedback.sample_timestamp, sampled);
        assert_eq!(feedback.received, 2);
    }

    /// 视频到达前不发送反馈。
    #[test]
    fn holds_feedback_until_video_arrives() {
        let mut feedback = RateFeedback::new();
        feedback.record(1, 1, 1000, 0);
        let mut output = Vec::new();
        assert!(!feedback.append_report(&mut output, 1, 0));
        feedback.mark_video_arrived();
        assert!(feedback.append_report(&mut output, 1, 0));
    }
}
