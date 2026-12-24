//! WASAPI 系统音频播放。

use std::path::Path;
use std::ptr::copy_nonoverlapping;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, select_biased};
use mirrorage_media::audio::{AUDIO_CHANNELS, AUDIO_FRAMES, AUDIO_RATE, AudioPacket};
use mirrorage_media::rtcp::SenderTime;
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDCLNT_STREAMOPTIONS_RAW, AudioCategory_Media, AudioClientProperties, IAudioClient,
    IAudioClient2, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{Interface, Owned, PCWSTR, w};

use crate::aac::AacDecoder;
use crate::error::{Result, WinError};

type Pcm = [f32; AUDIO_FRAMES * AUDIO_CHANNELS];
const SILENCE: Pcm = [0.0; AUDIO_FRAMES * AUDIO_CHANNELS];
const BUF_DURATION: i64 = 800_000;
const RAW_FILL_FRAMES: u32 = 2 * AUDIO_FRAMES as u32;
const BUF_WAIT_MS: u32 = 20;
const MAX_GAP: i64 = 4;
const PENDING_PACKETS: usize = 50;
const SILENT_BACKLOG: usize = 4;
const MAX_LIVE_BACKLOG: usize = 12;
const SILENT_PEAK: f32 = 0.001;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const MAX_VIDEO_HOLD_US: i64 = 24_000;
const MAX_CLOCK_AGE: Duration = Duration::from_millis(250);

/// 已提交的音频播放位置。
#[derive(Clone, Copy, Debug)]
struct PlayPoint {
    source: SenderTime,
    at: Instant,
    padding: u32,
}

impl PlayPoint {
    /// 估算视频等待时长。
    fn vdo_wait(self, source: SenderTime, now: Instant) -> Duration {
        let age = now.saturating_duration_since(self.at);
        let delta = source.dlt_us(self.source);
        if age > MAX_CLOCK_AGE || delta.unsigned_abs() > MAX_CLOCK_AGE.as_micros() as u64 {
            return Duration::ZERO;
        }
        let padding = i64::from(self.padding) * 1_000_000 / i64::from(AUDIO_RATE);
        let wait = (delta + padding - age.as_micros() as i64).clamp(0, MAX_VIDEO_HOLD_US);
        Duration::from_micros(wait as u64)
    }
}

/// 音频解码播放线程。
pub struct AudioPlayer {
    packets: Sender<AudioPacket>,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
    point: Option<Arc<Mutex<Option<PlayPoint>>>>,
}

impl AudioPlayer {
    /// 打开默认播放设备；原生 48 kHz 可用时不再重采样。
    pub fn opn(bridge: &Path, sync_video: bool) -> Result<Self> {
        let base = Mix::rate_env().map_or_else(Mix::base, Mix::forced);
        let mix = base;
        Self::opn_mix(bridge, sync_video, mix)
    }

    /// 按指定设备打开默认播放流；`None` 使用系统默认设备。
    pub fn opn_device(bridge: &Path, sync_video: bool, device: Option<String>) -> Result<Self> {
        let base = Mix::rate_env().map_or_else(Mix::base, Mix::forced);
        Self::opn_mix(bridge, sync_video, base.on_device(device))
    }

    /// 按指定设备采样率打开默认播放设备，用于重采样对照。
    pub fn opn_forced(bridge: &Path, sync_video: bool, rate: u32) -> Result<Self> {
        Self::opn_mix(bridge, sync_video, Mix::forced(rate))
    }

    /// 按指定配置打开默认播放设备。
    pub fn opn_mix(bridge: &Path, sync_video: bool, mix: Mix) -> Result<Self> {
        let bridge = bridge.to_owned();
        let (packets, incoming) = bounded(PENDING_PACKETS);
        let (stop, shutdown) = bounded(1);
        let (ready, opened) = bounded(1);
        let point = sync_video.then(|| Arc::new(Mutex::new(None)));
        let playback = point.clone();
        let thread = thread::Builder::new()
            .name("mirrorage-audio-play".into())
            .spawn(move || match Self::nt(&bridge, mix) {
                Ok((mut output, mut decoder)) => {
                    let _priority = MmAudio::reg();
                    if ready.send(Ok(())).is_ok()
                        && let Err(error) = Self::ply(
                            &mut output,
                            &mut decoder,
                            &incoming,
                            &shutdown,
                            playback.as_deref(),
                        )
                    {
                        mirrorage_core::loc!(
                            eprintln,
                            "播放系统音频失败: {error}",
                            "System audio playback failed: {error}"
                        );
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })
            .map_err(|error| WinError::Audio(error.to_string()))?;
        let player = Self {
            packets,
            stop,
            thread: Some(thread),
            point,
        };
        opened
            .recv()
            .map_err(|error| WinError::Audio(error.to_string()))??;
        Ok(player)
    }

    /// 获取音频包发送端。
    pub fn sndr(&self) -> Sender<AudioPacket> {
        self.packets.clone()
    }

    /// 读取视频等待时长。
    pub fn vdo_wait(&self, source: SenderTime, now: Instant) -> Duration {
        let point = self.point.as_ref().and_then(|point| *point.lock().ok()?);
        point.map_or(Duration::ZERO, |point| point.vdo_wait(source, now))
    }

    /// 打开解码器和播放设备。
    fn nt(bridge: &Path, mix: Mix) -> Result<(Wasapi, AacDecoder)> {
        let decoder = AacDecoder::opn(bridge)?;
        Ok((Wasapi::opn_mix(mix)?, decoder))
    }

    /// 解码并播放音频包。
    fn ply(
        output: &mut Wasapi,
        decoder: &mut AacDecoder,
        incoming: &Receiver<AudioPacket>,
        shutdown: &Receiver<()>,
        playback: Option<&Mutex<Option<PlayPoint>>>,
    ) -> Result<()> {
        let mut previous = None;
        let mut pcm = SILENCE;
        let mut samples = 0_u64;
        let mut skipped = 0_u64;
        let mut errors = 0_u64;
        let mut lost = 0_u64;
        let mut silent_trim = 0_u64;
        let mut late_trim = 0_u64;
        let probe = std::env::var_os("MIRRORAGE_PROBE").is_some();
        let mut tone_on = false;
        loop {
            let packet = select_biased! {
                recv(shutdown) -> _ => break,
                recv(incoming) -> result => match result {
                    Ok(packet) => packet,
                    Err(_) => break,
                },
            };
            let queued = incoming.len();
            let gap = previous.map_or(0, |last| {
                packet
                    .timestamp
                    .saturating_sub(last)
                    .div_euclid(AUDIO_FRAMES as i64)
                    - 1
            });
            previous = Some(packet.timestamp);
            lost += u64::from(packet.lost);
            if packet.start || !(0..=MAX_GAP).contains(&gap) {
                if let Some(playback) = playback
                    && let Ok(mut point) = playback.lock()
                {
                    *point = None;
                }
                output.rst()?;
                decoder.rst();
            } else if queued < SILENT_BACKLOG {
                for _ in 0..gap {
                    skipped += u64::from(output.wrt(&SILENCE)?.is_none());
                }
            }
            match decoder.dcd(&packet.data, &mut pcm) {
                Ok(true) => {
                    if queued >= SILENT_BACKLOG
                        && pcm.iter().all(|sample| sample.abs() <= SILENT_PEAK)
                    {
                        silent_trim += 1;
                        continue;
                    }
                    if queued >= MAX_LIVE_BACKLOG {
                        late_trim += 1;
                        continue;
                    }
                    // 记录测试音 PCM 起点
                    let on = probe && tone(&pcm);
                    let onset = on && !tone_on;
                    tone_on = on;
                    let decoded_at = onset.then(qpc_now);
                    if let Some(at) = decoded_at {
                        // 记录测试音的码流时间戳，用于音画偏差
                        let stream = packet.sender_time.map_or(0, |time| time.raw());
                        println!("probe_stream,a,{at},{stream}");
                    }
                    if let Some(padding) = output.wrt(&pcm)? {
                        if let Some(at) = decoded_at {
                            println!("probe_pcm,{at},{},{padding}", qpc_now());
                        }
                        if let Some(playback) = playback
                            && let Ok(mut point) = playback.lock()
                        {
                            *point = packet.sender_time.map(|source| PlayPoint {
                                source,
                                at: Instant::now(),
                                padding,
                            });
                        }
                        if samples == 0 {
                            mirrorage_core::loc!(
                                println,
                                "系统音频: AAC-ELD，48 kHz 立体声，WASAPI 已输出，设备缓冲={}帧，填充上限={}帧，原始模式={}，设备采样率={}，允许重采样={}",
                                "System audio: AAC-ELD, 48 kHz stereo, WASAPI output, device buffer={} frames, fill limit={} frames, raw mode={}, device sample rate={}, resampling={}",
                                output.capacity,
                                output.max_fill,
                                output.raw,
                                output.rate,
                                output.rate != AUDIO_RATE
                            );
                        }
                        samples += AUDIO_FRAMES as u64;
                    } else {
                        skipped += 1;
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    errors += 1;
                    if errors == 1 {
                        mirrorage_core::loc!(
                            eprintln,
                            "解码音频包失败: {error}",
                            "Audio packet decoding failed: {error}"
                        );
                    }
                    skipped += u64::from(output.wrt(&SILENCE)?.is_none());
                }
            }
        }
        mirrorage_core::loc!(
            println,
            "音频播放: PCM帧={samples} RTP丢包={lost} 缓冲丢弃={skipped} 解码失败={errors} 静音追赶={silent_trim} 过期追赶={late_trim}",
            "Audio playback: PCM frames={samples} RTP lost={lost} buffer dropped={skipped} decode errors={errors} silence catch-up={silent_trim} late catch-up={late_trim}"
        );
        Ok(())
    }
}

impl Drop for AudioPlayer {
    /// 停止播放线程。
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 线程 COM 初始化。
struct Com;

impl Com {
    /// 初始化 COM。
    fn nt() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for Com {
    /// 释放 COM。
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// 音频线程调度注册。
struct MmAudio(HANDLE);

impl MmAudio {
    /// 注册当前音频线程。
    fn reg() -> Option<Self> {
        let mut index = 0;
        // SAFETY: 任务名与索引在调用期间有效。
        unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut index) }
            .ok()
            .map(Self)
    }
}

impl Drop for MmAudio {
    /// 解除当前音频线程注册。
    fn drop(&mut self) {
        // SAFETY: 注册和析构都在播放线程执行。
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

/// 读取 QPC 微秒时间戳。
pub fn qpc_now() -> u64 {
    let (mut counter, mut frequency) = (0, 0);
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    (u128::from(counter as u64) * 10_000_000 / u128::from(frequency as u64)) as u64
}

/// 判定左右声道是否同时存在 997 Hz 与 1499 Hz 测试音。
fn tone(pcm: &Pcm) -> bool {
    [997.0_f32, 1499.0].iter().enumerate().all(|(ch, &hz)| {
        let c = 2.0 * (std::f32::consts::TAU * hz / 48_000.0).cos();
        let (mut now, mut prev) = (0.0, 0.0);
        for frame in pcm.as_chunks::<2>().0 {
            (now, prev) = (frame[ch] + c * now - prev, now);
        }
        now * now + prev * prev - c * now * prev > 3.0
    })
}

/// 播放流配置：设备采样率与是否允许重采样。
#[derive(Clone, Debug)]
pub struct Mix {
    rate: u32,
    convert: bool,
    device: Option<String>,
}

impl Mix {
    /// 指定播放端点；`None` 使用系统默认设备。
    pub fn on_device(mut self, device: Option<String>) -> Self {
        self.device = device;
        self
    }

    /// 按采样率构造强制配置，始终允许引擎重采样。
    pub fn forced(rate: u32) -> Self {
        let rate = (8_000..=384_000).contains(&rate).then_some(rate);
        Self {
            device: None,
            rate: rate.unwrap_or(AUDIO_RATE),
            convert: true,
        }
    }

    /// 读取实验用的原始采样率。
    fn rate_env() -> Option<u32> {
        std::env::var("MIRRORAGE_AUDIO_RATE")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|rate| (8_000..=384_000).contains(rate))
    }

    /// 默认 48 kHz 配置。
    fn base() -> Self {
        Self {
            rate: AUDIO_RATE,
            device: None,
            convert: true,
        }
    }
}

/// 默认共享模式播放流。
struct Wasapi {
    render: IAudioRenderClient,
    client: IAudioClient,
    capacity: u32,
    max_fill: u32,
    raw: bool,
    rate: u32,
    started: bool,
    ready: Owned<HANDLE>,
    _com: Com,
}

impl Wasapi {
    /// 按端点 ID 查找播放设备。
    fn by_id(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice> {
        let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        Ok(unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr()))? })
    }

    /// 按指定配置打开共享模式播放流。
    fn opn_mix(mix: Mix) -> Result<Self> {
        let com = Com::nt()?;
        let format = Self::fmt(mix.rate);
        unsafe {
            let ready = Owned::new(CreateEventW(None, false, false, PCWSTR::null())?);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let endpoint = match mix.device.as_deref() {
                Some(id) => Self::by_id(&enumerator, id)?,
                None => enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?,
            };
            let mut client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
            let flags = Self::flags(mix.convert);
            let init = |client: &IAudioClient| {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    flags,
                    BUF_DURATION,
                    0,
                    &format,
                    None,
                )
            };
            // 请求原始模式；流格式不被设备原生接受时回退到兼容处理
            let properties = AudioClientProperties {
                cbSize: size_of::<AudioClientProperties>() as u32,
                eCategory: AudioCategory_Media,
                Options: AUDCLNT_STREAMOPTIONS_RAW,
                ..Default::default()
            };
            let mut raw = false;
            if client
                .cast::<IAudioClient2>()
                .and_then(|client| client.SetClientProperties(&properties))
                .is_ok()
            {
                match init(&client) {
                    Ok(()) => raw = true,
                    Err(_) => {
                        client = endpoint.Activate(CLSCTX_ALL, None)?;
                    }
                }
            }
            if !raw {
                init(&client)?;
            }
            client.SetEventHandle(*ready)?;
            let capacity = client.GetBufferSize()?;
            Ok(Self {
                render: client.GetService()?,
                capacity,
                max_fill: if raw {
                    capacity.min(RAW_FILL_FRAMES)
                } else {
                    capacity
                },
                raw,
                rate: mix.rate,
                client,
                started: false,
                ready,
                _com: com,
            })
        }
    }

    /// 按采样率构造流格式。
    fn fmt(rate: u32) -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: AUDIO_CHANNELS as u16,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * size_of::<Pcm>() as u32 / AUDIO_FRAMES as u32,
            nBlockAlign: (AUDIO_CHANNELS * size_of::<f32>()) as u16,
            wBitsPerSample: 32,
            cbSize: 0,
        }
    }

    /// 共享流初始化标志。
    fn flags(convert: bool) -> u32 {
        if convert {
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        } else {
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        }
    }

    /// 提交一块 PCM。
    fn wrt(&mut self, pcm: &Pcm) -> Result<Option<u32>> {
        let frames = AUDIO_FRAMES as u32;
        unsafe {
            let start = Instant::now();
            let mut padding = loop {
                let padding = self.client.GetCurrentPadding()?;
                if self.max_fill.saturating_sub(padding) >= frames {
                    break padding;
                }
                let remaining = BUF_WAIT_MS.saturating_sub(start.elapsed().as_millis() as u32);
                if remaining == 0 {
                    return Ok(None);
                }
                match WaitForSingleObject(*self.ready, remaining) {
                    WAIT_TIMEOUT => return Ok(None),
                    WAIT_FAILED => return Err(windows::core::Error::from_thread().into()),
                    _ => {}
                }
            };
            if !self.started && self.max_fill >= 3 * frames {
                let prefill = 2 * frames;
                self.render.GetBuffer(prefill)?;
                self.render.ReleaseBuffer(
                    prefill,
                    windows::Win32::Media::Audio::AUDCLNT_BUFFERFLAGS_SILENT.0 as u32,
                )?;
                padding += prefill;
            }
            let destination = self.render.GetBuffer(frames)?;
            copy_nonoverlapping(pcm.as_ptr().cast::<u8>(), destination, size_of::<Pcm>());
            self.render.ReleaseBuffer(frames, 0)?;
            if !self.started {
                self.client.Start()?;
                self.started = true;
            }
            Ok(Some(padding))
        }
    }

    /// 复位播放缓冲区。
    fn rst(&mut self) -> Result<()> {
        if self.started {
            unsafe {
                self.client.Stop()?;
                self.client.Reset()?;
            }
            self.started = false;
        }
        Ok(())
    }
}

impl Drop for Wasapi {
    /// 停止播放设备。
    fn drop(&mut self) {
        if self.started {
            let _ = unsafe { self.client.Stop() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirrorage_media::sender_reports;

    /// 验证长时模拟的同步等待及回退。
    #[test]
    fn av_hold() {
        let origin = Instant::now();
        let mut plain = [0; 28];
        plain[..4].copy_from_slice(&[0x80, 200, 0, 6]);
        let mut baseline_gap = 0;
        let mut timed_gap = 0;
        for second in 0_u64..600 {
            plain[8..16].copy_from_slice(&((1_000 + second) << 32).to_be_bytes());
            sender_reports(&plain, |_, report| {
                let audio = report.ntp_tm(0, AUDIO_RATE).unwrap();
                let video = report.ntp_tm(480, 24_000).unwrap();
                let clock = PlayPoint {
                    source: audio,
                    at: origin + Duration::from_secs(second),
                    padding: 480,
                };
                let now = clock.at + Duration::from_millis(6 + second % 24);
                let ideal = clock.at + Duration::from_millis(30);
                let hold = clock.vdo_wait(video, now);
                assert!(hold <= Duration::from_millis(24));
                baseline_gap += ideal.duration_since(now).as_micros();
                timed_gap += ideal.duration_since(now + hold).as_micros();
                assert_eq!(clock.vdo_wait(audio, ideal), Duration::ZERO);
                assert_eq!(
                    clock.vdo_wait(video, clock.at + Duration::from_millis(251)),
                    Duration::ZERO
                );
                assert_eq!(
                    clock.vdo_wait(report.ntp_tm(24_000, 24_000).unwrap(), clock.at),
                    Duration::ZERO
                );
            });
        }
        assert!(timed_gap <= 600);
        assert!(baseline_gap > 7_000_000);
    }
}
