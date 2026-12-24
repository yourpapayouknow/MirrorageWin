//! Apple 音频 UDP 接收。

use std::io::{self, ErrorKind};
use std::net::{IpAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crossbeam_channel::{Sender, TrySendError};
use mirrorage_media::audio::{AUDIO_PT, AUDIO_RATE, AudioOrder, AudioPacket};
use mirrorage_media::{
    ReceptionStats, SrtcpReceiver, SrtcpSender, SrtpReceiver, is_rtcp, receiver_report,
    sender_reports,
};

use crate::media::{MediaSession, is_refused, opn_leg};

/// 音频 UDP 接收线程。
pub(crate) struct AudioLeg {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl AudioLeg {
    /// 启动音频接收。
    pub(crate) fn strt(
        session: &MediaSession,
        local: IpAddr,
        remote: IpAddr,
        output: Sender<AudioPacket>,
    ) -> io::Result<Self> {
        let socket = opn_leg(local, remote, session.ports.audio.port, 256 << 10)?;
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::clone(&stop);
        let mut state = AudioRx {
            srtp: SrtpReceiver::new(session.offer.audio_receive(), AUDIO_PT),
            srtcp: SrtcpReceiver::new(session.offer.audio_receive()),
            reports: SrtcpSender::new(session.offer.audio_send()),
            local_ssrc: session.offer.audio_ssrc(),
            source: None,
            order: AudioOrder::default(),
        };
        let worker = thread::Builder::new()
            .name("mirrorage-audio-rx".into())
            .spawn(move || {
                if let Err(error) = state.rcv(&socket, &running, &output) {
                    mirrorage_core::loc!(
                        eprintln,
                        "接收音频失败: {error}",
                        "Audio receive failed: {error}"
                    );
                }
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for AudioLeg {
    /// 停止音频接收。
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// 音频收包与反馈状态。
struct AudioRx {
    srtp: SrtpReceiver,
    srtcp: SrtcpReceiver,
    reports: SrtcpSender,
    local_ssrc: u32,
    source: Option<(u32, ReceptionStats)>,
    order: AudioOrder,
}

impl AudioRx {
    /// 接收音频数据与发送报告。
    fn rcv(
        &mut self,
        socket: &UdpSocket,
        stop: &AtomicBool,
        output: &Sender<AudioPacket>,
    ) -> io::Result<()> {
        let start = Instant::now();
        let mut next_report = 1_000;
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut received = 0_u64;
        let mut undelivered = 0_u64;
        let mut reported_drops = 0_u64;
        let mut previous = None;
        let mut gap_ms = 0_u64;
        let mut burst = 0_u64;
        let mut max_burst = 0_u64;
        self.snd_rpt(socket, 0);
        while !stop.load(Ordering::Relaxed) {
            let result = socket.recv(&mut buffer);
            let now = start.elapsed().as_millis() as u64;
            let mut emit = |packet| {
                if let Err(TrySendError::Full(_)) = output.try_send(packet) {
                    undelivered += 1;
                }
            };
            match result {
                Ok(size) if is_rtcp(&buffer[..size]) => self.rcv_rtcp(&mut buffer[..size], now),
                Ok(size) => {
                    if let Ok(Some(packet)) = self.srtp.unprotect(&mut buffer[..size]) {
                        if let Some(last) = previous.replace(now) {
                            let gap = now.saturating_sub(last);
                            gap_ms = gap_ms.max(gap);
                            burst = if gap < 2 { burst + 1 } else { 1 };
                            max_burst = max_burst.max(burst);
                        }
                        if self
                            .source
                            .as_ref()
                            .is_none_or(|(ssrc, _)| *ssrc != packet.ssrc)
                        {
                            self.source = Some((packet.ssrc, ReceptionStats::default()));
                        }
                        if let Some((_, stats)) = &mut self.source {
                            stats.record(packet.sequence, packet.timestamp, now, AUDIO_RATE);
                        }
                        received += 1;
                        self.order.psh(packet, now, &mut emit);
                    }
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
                        || is_refused(&error)
                        || error.raw_os_error() == Some(997) => {}
                Err(error) => return Err(error),
            }
            self.order.tck(now, &mut emit);
            if now >= next_report {
                if undelivered != reported_drops {
                    mirrorage_core::loc!(
                        eprintln,
                        "音频队列: t={}ms 丢弃={} 最长到包间隔={gap_ms}ms 连续突发={max_burst}",
                        "Audio queue: t={}ms dropped={} max packet gap={gap_ms}ms max burst={max_burst}",
                        now,
                        undelivered - reported_drops
                    );
                    reported_drops = undelivered;
                }
                gap_ms = 0;
                max_burst = 0;
                self.snd_rpt(socket, now);
                next_report = now + 1_000;
            }
        }
        mirrorage_core::loc!(
            println,
            "音频接收: 收包={received} 队列丢弃={undelivered}",
            "Audio receive: packets={received} queue dropped={undelivered}"
        );
        Ok(())
    }

    /// 处理音频发送者报告。
    fn rcv_rtcp(&mut self, datagram: &mut [u8], now: u64) {
        if let Some((source, stats)) = &mut self.source
            && let Ok(Some(packet)) = self.srtcp.unprotect(datagram)
        {
            sender_reports(packet, |ssrc, report| {
                if ssrc == *source {
                    stats.observe_sender_report(report, now);
                    self.order.sr_clk(report);
                }
            });
        }
    }

    /// 发送音频接收报告。
    fn snd_rpt(&mut self, socket: &UdpSocket, now: u64) {
        let (source, stats) = match &mut self.source {
            Some((source, stats)) => (*source, Some(stats)),
            None => (0, None),
        };
        let packet = receiver_report(self.local_ssrc, stats, source, now);
        if let Ok(packet) = self.reports.protect(&packet) {
            let _ = socket.send(&packet);
        }
    }
}
