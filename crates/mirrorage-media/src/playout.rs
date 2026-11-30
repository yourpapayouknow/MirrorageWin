//! 视频重排时钟。

pub(super) const MIN_WAIT_MS: u64 = 100;
const MAX_WAIT_US: i64 = 500_000;
const DISPLAY_US: i64 = 4_000;
const WINDOW_US: i64 = 2_000_000;
const ALLOWANCE_US: i64 = 4_000;
const US_PER_MS: i64 = 1_000;

/// 视频播放时钟。
#[derive(Default)]
pub(super) struct PlayoutClock {
    anchor: Option<(i64, i64)>,
    latest: i64,
    target: i64,
    window: Option<i64>,
    offsets: Vec<i64>,
}

impl PlayoutClock {
    /// 记录完整画面的到达时间。
    pub(super) fn nt(&mut self, timestamp: i64, now: u64) {
        let now = (now as i64) * US_PER_MS;
        if let Some((origin, at)) = &mut self.anchor
            && (timestamp >= self.latest || us(self.latest - timestamp) <= MAX_WAIT_US)
        {
            if timestamp > self.latest {
                let limit = us(timestamp - self.latest) / 100;
                *at += (self.target - *at).clamp(-limit, limit);
                self.latest = timestamp;
            }
            let step = us(timestamp - *origin);
            if *at + step - now <= MAX_WAIT_US {
                let offset = now - step;
                let window = *self.window.get_or_insert(now);
                if self.offsets.len() < 512 {
                    self.offsets.push(offset);
                }
                if now - window >= WINDOW_US {
                    let index = (self.offsets.len() - 1) * 95 / 100;
                    self.target = *self.offsets.select_nth_unstable(index).1 + ALLOWANCE_US;
                    self.offsets.clear();
                    self.offsets.push(offset);
                    self.window = Some(now);
                }
                return;
            }
        }
        self.anchor = Some((timestamp, now));
        self.latest = timestamp;
        self.target = now;
        self.window = None;
        self.offsets.clear();
    }

    /// 判断是否超过 RTP 重排期限。
    pub(super) fn exprd(&self, timestamp: u32, since: u64, newer: bool, now: u64) -> bool {
        let since = (since as i64) * US_PER_MS;
        let floor = since + MIN_WAIT_MS as i64 * US_PER_MS;
        let limit = since + MAX_WAIT_US;
        let deadline = match self.anchor {
            Some((origin, at)) => {
                let delta = timestamp.wrapping_sub(self.latest as u32) as i32;
                let extended = self.latest + i64::from(delta);
                (at + us(extended - origin) + DISPLAY_US).clamp(floor, limit)
            }
            None if newer => floor,
            None => limit,
        };
        (now as i64) * US_PER_MS >= deadline
    }
}

/// 转换视频 RTP 间隔。
fn us(ticks: i64) -> i64 {
    ticks * 1_000_000 / i64::from(super::VIDEO_CLOCK_RATE)
}

#[cfg(test)]
mod tests {
    use super::PlayoutClock;

    /// 验证不同时钟状态下的重排期限。
    #[test]
    fn rtp_ddln() {
        let mut clock = PlayoutClock::default();
        assert!(!clock.exprd(100, 0, false, 499));
        assert!(clock.exprd(100, 0, false, 500));
        assert!(clock.exprd(100, 0, true, 100));
        clock.nt(i64::from(u32::MAX) - 1_199, 0);
        assert!(!clock.exprd(3600, 0, true, 203));
        assert!(clock.exprd(3600, 0, true, 212));
        assert!(clock.exprd(24_000, 0, true, 500));
    }
}
