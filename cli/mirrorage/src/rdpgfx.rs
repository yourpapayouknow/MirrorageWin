//! RDPGFX AVC 通道和 GPU 表面合成。

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use crossbeam_channel::Sender;
use ironrdp::core::{ReadCursor, decode, decode_cursor};
use ironrdp::dvc::{DvcClientProcessor, DvcMessage, DvcProcessor};
use ironrdp::graphics::zgfx::Decompressor;
use ironrdp::pdu::geometry::ExclusiveRectangle;
use ironrdp::pdu::{PduResult, decode_err, pdu_other_err};
use ironrdp_egfx::pdu::*;
use mirrorage_win::rdpgpu::{
    AvcBase, AvcDecoder, AvcView, FrameEvent, RdpGpu, Rect, Texture, Viewport,
};

const CAP: CapabilitiesV81Flags =
    CapabilitiesV81Flags::SMALL_CACHE.union(CapabilitiesV81Flags::AVC420_ENABLED);
const CAP107: CapabilitiesV107Flags = CapabilitiesV107Flags::SMALL_CACHE
    .union(CapabilitiesV107Flags::AVC_THIN_CLIENT)
    .union(CapabilitiesV107Flags::SCALEDMAP_DISABLE);
const MAX_BYTES: u64 = 256 << 20;
const CACHE_BYTES: u64 = 16 << 20;
const TIMING_SAMPLES: usize = 4096;

pub(crate) type GfxEvent = (u32, GfxPdu, Option<Instant>);

pub(crate) struct GfxChannel {
    pub tx: Sender<GfxEvent>,
    pub wake: usize,
    measure: bool,
    confirmed: bool,
    zgfx: Decompressor,
    buf: Vec<u8>,
}

impl GfxChannel {
    /// 通过已有图形 PDU 和 ZGFX 实现接收压缩图形命令。
    pub(crate) fn new(tx: Sender<GfxEvent>, wake: usize, measure: bool) -> Self {
        Self {
            tx,
            wake,
            measure,
            confirmed: false,
            zgfx: Decompressor::new(),
            buf: Vec::new(),
        }
    }
}

ironrdp::core::impl_as_any!(GfxChannel);
impl DvcClientProcessor for GfxChannel {}

impl DvcProcessor for GfxChannel {
    fn channel_name(&self) -> &str {
        "Microsoft::Windows::RDS::Graphics"
    }

    fn max_message_size(&self) -> Option<usize> {
        Some(16 << 20)
    }

    fn start(&mut self, _: u32) -> PduResult<Vec<DvcMessage>> {
        self.confirmed = false;
        self.zgfx = Decompressor::new();
        Ok(vec![Box::new(GfxPdu::CapabilitiesAdvertise(
            CapabilitiesAdvertisePdu::from_typed(&[
                CapabilitySet::V8_1 { flags: CAP },
                CapabilitySet::V10_7 { flags: CAP107 },
            ]),
        ))])
    }

    fn process(&mut self, channel: u32, bytes: &[u8]) -> PduResult<Vec<DvcMessage>> {
        self.buf.clear();
        self.zgfx
            .decompress(bytes, &mut self.buf)
            .map_err(|e| decode_err!(e))?;
        let mut reader = ReadCursor::new(&self.buf);
        while !reader.is_empty() {
            let pdu: GfxPdu = decode_cursor(&mut reader).map_err(|e| decode_err!(e))?;
            if let GfxPdu::CapabilitiesConfirm(negotiated) = &pdu {
                let avc = match negotiated.0.parsed().map_err(|e| decode_err!(e))? {
                    Some(CapabilitySet::V8_1 { flags }) => {
                        flags.contains(CapabilitiesV81Flags::AVC420_ENABLED)
                    }
                    Some(CapabilitySet::V10_7 { flags }) => {
                        !flags.contains(CapabilitiesV107Flags::AVC_DISABLED)
                    }
                    _ => false,
                };
                if !avc {
                    return Err(pdu_other_err!(
                        "server RDPGFX profile does not enable AVC hardware decoding"
                    ));
                }
                mirrorage_core::loc!(
                    eprintln,
                    "RDPGFX 已协商 AVC (0x{:08X})",
                    "RDPGFX negotiated AVC (0x{:08X})",
                    negotiated.0.version.0
                );
                self.confirmed = true;
            }
            if self.confirmed {
                let received =
                    (self.measure && matches!(pdu, GfxPdu::EndFrame(_))).then(Instant::now);
                self.tx
                    .try_send((channel, pdu, received))
                    .map_err(|_| pdu_other_err!("RDP graphics queue full or closed"))?;
                mirrorage_win::window::post_media_wake(self.wake);
            }
        }
        Ok(Vec::new())
    }
}

struct Surf {
    texture: Texture,
    width: u32,
    height: u32,
    origin: Option<(u32, u32)>,
    avc: Option<AvcDecoder>,
    base: Option<AvcBase>,
    pending: VecDeque<QueuedAvc>,
}

/// 硬解输出对应的区域和子帧类型。
struct QueuedAvc {
    time: i64,
    view: Option<AvcView>,
    rects: Vec<ExclusiveRectangle>,
}

impl Surf {
    /// 校验远端请求的源和目标矩形。
    fn rect(&self, value: ExclusiveRectangle) -> Result<Rect> {
        let rect = Rect {
            left: value.left.into(),
            top: value.top.into(),
            right: value.right.into(),
            bottom: value.bottom.into(),
        };
        mirrorage_core::loc!(
            ensure,
            rect.fits(self.width, self.height),
            "RDP 矩形超出图形表面",
            "RDP rectangle outside graphics surface"
        );
        Ok(rect)
    }
}

struct Cached {
    texture: Texture,
    width: u32,
    height: u32,
}

/// 一个已提交画面的各段客户端耗时。
#[derive(Clone, Copy)]
struct SubmitTiming {
    total: Duration,
    apply: Duration,
    wait: Duration,
    submit: Duration,
}

pub(crate) struct Paint {
    surfaces: BTreeMap<u16, Surf>,
    cache: BTreeMap<u16, Cached>,
    desktop: Texture,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub presents: u64,
    pub decoded: bool,
    frame: Option<u32>,
    received: Option<(Instant, Instant)>,
    submit_times: VecDeque<SubmitTiming>,
    first_submit: Option<Duration>,
    dirty: bool,
    frame_time: Option<Duration>,
    last_present: Option<Instant>,
    covered: bool,
    blank: bool,
    reserve444: bool,
    scroll: Option<(u32, u32)>,
    first_decoder: Option<AvcDecoder>,
    gpu: RdpGpu,
}

impl Paint {
    /// 建立图形会话并在协商前确认本机可建立硬解器。
    pub(crate) fn new(gpu: RdpGpu, width: u32, height: u32) -> Result<Self> {
        let first_decoder = gpu.decoder()?;
        let desktop = gpu.texture(width, height)?;
        let mut paint = Self {
            surfaces: BTreeMap::new(),
            cache: BTreeMap::new(),
            desktop,
            width,
            height,
            frames: 0,
            presents: 0,
            decoded: false,
            frame: None,
            received: None,
            submit_times: VecDeque::new(),
            first_submit: None,
            dirty: false,
            frame_time: None,
            last_present: None,
            covered: false,
            blank: false,
            reserve444: false,
            scroll: None,
            first_decoder: Some(first_decoder),
            gpu,
        };
        paint.clear()?;
        Ok(paint)
    }

    /// 组合服务器的表面、缓存和帧命令。
    pub(crate) fn apply(
        &mut self,
        command: GfxPdu,
        received: Option<Instant>,
    ) -> Result<Option<FrameAcknowledgePdu>> {
        match command {
            GfxPdu::CapabilitiesConfirm(pdu) => {
                self.reserve444 = pdu.0.version == CapabilityVersion::V10_7;
            }
            GfxPdu::ResetGraphics(pdu) => {
                let desktop = self.gpu.texture(pdu.width, pdu.height)?;
                if (self.width, self.height) != (pdu.width, pdu.height) {
                    mirrorage_core::loc!(
                        eprintln,
                        "RDP 远端桌面尺寸 {}x{}",
                        "RDP remote desktop size {}x{}",
                        pdu.width,
                        pdu.height
                    );
                }

                self.surfaces.clear();
                self.cache.clear();
                self.frame = None;
                self.received = None;
                self.desktop = desktop;
                self.blank = self.covered;
                self.width = pdu.width;
                self.height = pdu.height;
                self.clear()?;
            }
            GfxPdu::CreateSurface(pdu) => {
                let width = u32::from(pdu.width);
                let height = u32::from(pdu.height);
                let sum: u64 = self
                    .surfaces
                    .values()
                    .map(|s| bytes(s.width, s.height))
                    .sum();
                mirrorage_core::loc!(
                    ensure,
                    (sum + bytes(width, height)) * (1 + u64::from(self.reserve444)) <= MAX_BYTES
                        && self.surfaces.len() < 256,
                    "RDP 图形表面超过资源上限",
                    "RDP graphics surface budget exceeded"
                );
                let texture = self.gpu.texture(width, height)?;
                self.gpu
                    .fill(&texture, whole(width, height), [0, 0, 0, 255])?;
                self.surfaces.insert(
                    pdu.surface_id,
                    Surf {
                        texture,
                        width,
                        height,
                        origin: None,
                        avc: None,
                        base: None,
                        pending: VecDeque::new(),
                    },
                );
            }
            GfxPdu::DeleteSurface(pdu) => {
                self.surfaces.remove(&pdu.surface_id);
                self.dirty = true;
            }
            GfxPdu::MapSurfaceToOutput(pdu) => {
                let surface =
                    self.surfaces
                        .get_mut(&pdu.surface_id)
                        .context(mirrorage_core::locale::tr(
                            "缺少 RDP 图形表面",
                            "missing RDP surface",
                        ))?;
                surface.origin = Some((pdu.output_origin_x, pdu.output_origin_y));
                self.dirty = true;
            }
            GfxPdu::WireToSurface1(pdu) => {
                let surface =
                    self.surfaces
                        .get_mut(&pdu.surface_id)
                        .context(mirrorage_core::locale::tr(
                            "缺少 RDP 图形表面",
                            "missing RDP surface",
                        ))?;
                match pdu.codec_id {
                    Codec1Type::Avc420 => {
                        self.decoded |= Self::avc(
                            &mut self.gpu,
                            &mut self.first_decoder,
                            surface,
                            decode(&pdu.bitmap_data)?,
                            None,
                        )?;
                    }
                    Codec1Type::Avc444 | Codec1Type::Avc444v2 => {
                        let stream: Avc444BitmapStream<'_> = decode(&pdu.bitmap_data)?;
                        let aux = if pdu.codec_id == Codec1Type::Avc444 {
                            AvcView::AuxV1
                        } else {
                            AvcView::AuxV2
                        };
                        let first = if stream.encoding == Encoding::CHROMA {
                            aux
                        } else {
                            AvcView::Main
                        };
                        self.decoded |= Self::avc(
                            &mut self.gpu,
                            &mut self.first_decoder,
                            surface,
                            stream.stream1,
                            Some(first),
                        )?;
                        if let Some(stream) = stream.stream2 {
                            self.decoded |= Self::avc(
                                &mut self.gpu,
                                &mut self.first_decoder,
                                surface,
                                stream,
                                Some(aux),
                            )?;
                        }
                    }
                    Codec1Type::Uncompressed => {
                        let rect = surface.rect(pdu.destination_rectangle)?;
                        self.gpu.upload(&surface.texture, rect, &pdu.bitmap_data)?;
                    }
                    codec => mirrorage_core::loc!(
                        bail,
                        "RDP 服务器发送了不支持的图形编码 {codec:?}",
                        "RDP server sent unsupported graphics codec {codec:?}"
                    ),
                }
                self.dirty = true;
            }
            GfxPdu::DeleteEncodingContext(pdu) => {
                if let Some(surface) = self.surfaces.get_mut(&pdu.surface_id) {
                    surface.avc = None;
                    surface.base = None;
                    surface.pending.clear();
                }
            }
            GfxPdu::SolidFill(pdu) => {
                let surface = self.surface(pdu.surface_id)?;
                let color = pdu.fill_pixel;
                for rect in pdu.rectangles {
                    self.gpu.fill(
                        &surface.texture,
                        surface.rect(rect)?,
                        [color.b, color.g, color.r, color.xa],
                    )?;
                }
                self.dirty = true;
            }
            GfxPdu::SurfaceToSurface(pdu) => {
                let src = self.surface(pdu.source_surface_id)?;
                let dst = self.surface(pdu.destination_surface_id)?;
                let rect = src.rect(pdu.source_rectangle)?;
                for point in pdu.destination_points {
                    self.copy(&src.texture, dst, rect, point)?;
                }
                self.dirty = true;
            }
            GfxPdu::SurfaceToCache(pdu) => {
                let src = self.surface(pdu.surface_id)?;
                let rect = src.rect(pdu.source_rectangle)?;
                let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                let sum: u64 = self
                    .cache
                    .iter()
                    .filter(|(slot, _)| **slot != pdu.cache_slot)
                    .map(|(_, item)| bytes(item.width, item.height))
                    .sum();
                mirrorage_core::loc!(
                    ensure,
                    sum + bytes(width, height) <= CACHE_BYTES && pdu.cache_slot < 4096,
                    "RDP 图形缓存超过上限",
                    "RDP graphics cache budget exceeded"
                );
                let texture = self.gpu.texture(width, height)?;
                self.gpu.copy(&src.texture, &texture, rect, 0, 0)?;
                self.cache.insert(
                    pdu.cache_slot,
                    Cached {
                        texture,
                        width,
                        height,
                    },
                );
            }
            GfxPdu::CacheToSurface(pdu) => {
                let cached =
                    self.cache
                        .get(&pdu.cache_slot)
                        .context(mirrorage_core::locale::tr(
                            "缺少 RDP 缓存槽",
                            "missing RDP cache slot",
                        ))?;
                let dst = self.surface(pdu.surface_id)?;
                let rect = whole(cached.width, cached.height);
                for point in pdu.destination_points {
                    self.copy(&cached.texture, dst, rect, point)?;
                }
                self.dirty = true;
            }
            GfxPdu::EvictCacheEntry(pdu) => {
                self.cache.remove(&pdu.cache_slot);
            }
            GfxPdu::StartFrame(pdu) => {
                mirrorage_core::loc!(
                    ensure,
                    self.frame.replace(pdu.frame_id).is_none(),
                    "RDP 图形帧嵌套",
                    "nested RDP graphics frame"
                );
            }
            GfxPdu::EndFrame(pdu) => {
                mirrorage_core::loc!(
                    ensure,
                    self.frame.take() == Some(pdu.frame_id),
                    "RDP 图形帧不匹配",
                    "mismatched RDP graphics frame"
                );
                self.frames = self.frames.wrapping_add(1);
                if self.dirty && !self.covered {
                    self.received = received.map(|received| (received, Instant::now()));
                }
                return Ok(Some(FrameAcknowledgePdu {
                    queue_depth: QueueDepth::Unavailable,
                    frame_id: pdu.frame_id,
                    total_frames_decoded: self.frames,
                }));
            }
            command => mirrorage_core::loc!(
                bail,
                "RDP 服务器发送了协商配置范围之外的图形命令: {:?}",
                "RDP server sent a graphics command outside the negotiated profile: {:?}",
                std::mem::discriminant(&command)
            ),
        }
        Ok(None)
    }

    /// 在交换链就绪后合成并提交待呈现的画面。
    pub(crate) fn show(&mut self) -> Result<()> {
        if self.covered {
            self.clear()?;
            self.gpu.present(&self.desktop, self.scroll)?;
            self.blank = false;
            return Ok(());
        }
        let timing = self
            .received
            .take()
            .map(|(received, applied)| (received, applied, Instant::now()));
        let mut mapped = self
            .surfaces
            .values()
            .filter(|surface| surface.origin.is_some());
        if let Some(surface) = mapped.next()
            && mapped.next().is_none()
            && surface.origin == Some((0, 0))
            && (surface.width, surface.height) == (self.width, self.height)
        {
            self.gpu.present(&surface.texture, self.scroll)?;
        } else {
            self.clear()?;
            for surface in self.surfaces.values() {
                let Some((x, y)) = surface.origin else {
                    continue;
                };
                let width = surface.width.min(self.width.saturating_sub(x));
                let height = surface.height.min(self.height.saturating_sub(y));
                if width > 0 && height > 0 {
                    self.gpu
                        .copy(&surface.texture, &self.desktop, whole(width, height), x, y)?;
                }
            }
            self.gpu.present(&self.desktop, self.scroll)?;
        }
        self.dirty = false;
        self.presents += 1;
        if let Some((received, applied, started)) = timing {
            let finished = Instant::now();
            let total = finished - received;
            self.first_submit.get_or_insert(total);
            if self.submit_times.len() == TIMING_SAMPLES {
                self.submit_times.pop_front();
            }
            self.submit_times.push_back(SubmitTiming {
                total,
                apply: applied - received,
                wait: started - applied,
                submit: finished - started,
            });
        }
        if self.frame_time.is_some() {
            self.last_present = Some(Instant::now());
        }
        Ok(())
    }

    /// 打印客户端收到帧结束命令到 DXGI 提交返回的耗时。
    pub(crate) fn log_timing(&mut self) {
        if self.submit_times.is_empty() {
            return;
        }
        let samples = self.submit_times.make_contiguous();
        samples.sort_unstable_by_key(|sample| sample.total);
        let millis = |time: Duration| time.as_secs_f64() * 1000.0;
        let n = samples.len();
        let slowest = samples[n - 1];
        eprintln!(
            "RDP EndFrame-to-DXGI samples={n} p50_ms={:.3} p95_ms={:.3} max_ms={:.3}",
            millis(samples[(n * 50).div_ceil(100) - 1].total),
            millis(samples[(n * 95).div_ceil(100) - 1].total),
            millis(slowest.total),
        );
        eprintln!(
            "RDP DXGI first_ms={:.3} slowest_apply_ms={:.3} slowest_wait_ms={:.3} slowest_submit_ms={:.3}",
            millis(self.first_submit.unwrap_or_default()),
            millis(slowest.apply),
            millis(slowest.wait),
            millis(slowest.submit),
        );
    }

    /// 将压缩画面交给硬解器，保留对应的局部更新区域。
    fn avc(
        gpu: &mut RdpGpu,
        first_decoder: &mut Option<AvcDecoder>,
        surface: &mut Surf,
        avc: Avc420BitmapStream<'_>,
        view: Option<AvcView>,
    ) -> Result<bool> {
        if surface.avc.is_none() {
            surface.avc = Some(first_decoder.take().map_or_else(|| gpu.decoder(), Ok)?);
        }
        let decoder = surface.avc.as_mut().context(mirrorage_core::locale::tr(
            "缺少 RDP AVC420 解码器",
            "missing RDP AVC420 decoder",
        ))?;
        let time = decoder.push(avc.data)?;
        mirrorage_core::loc!(
            ensure,
            surface.pending.len() < 8,
            "RDP AVC 解码队列积压",
            "RDP AVC decoder backlog"
        );
        surface.pending.push_back(QueuedAvc {
            time,
            view,
            rects: avc.rectangles,
        });
        let mut decoded = false;
        while let Some(picture) = decoder.pull()? {
            let index = surface
                .pending
                .iter()
                .position(|queued| queued.time == picture.time)
                .context(mirrorage_core::locale::tr(
                    "RDP AVC 画面与已提交帧不匹配",
                    "RDP AVC picture does not match submitted frame",
                ))?;
            let QueuedAvc { view, rects, .. } =
                surface
                    .pending
                    .remove(index)
                    .context(mirrorage_core::locale::tr(
                        "缺少 RDP AVC 区域",
                        "missing RDP AVC region",
                    ))?;
            let (width, height) = picture.size();
            let regions: Vec<_> = rects
                .into_iter()
                .map(|rect| Rect {
                    left: rect.left.into(),
                    top: rect.top.into(),
                    right: rect.right.into(),
                    bottom: rect.bottom.into(),
                })
                .collect();
            mirrorage_core::loc!(
                ensure,
                regions
                    .iter()
                    .all(|r| r.fits(surface.width.min(width), surface.height.min(height))),
                "RDP AVC 区域超出解码画面",
                "RDP AVC region outside decoded picture"
            );
            let visible = !regions.is_empty();
            if let Some(view) = view {
                gpu.mix444(
                    &mut surface.base,
                    &surface.texture,
                    &picture,
                    &regions,
                    view,
                )?;
            } else {
                let converted = gpu.convert(decoder, &picture)?;
                for rect in regions {
                    gpu.copy(&converted, &surface.texture, rect, rect.left, rect.top)?;
                }
            }
            decoded |= visible;
        }
        Ok(decoded)
    }

    /// 设置窗口端交换链尺寸，远端帧尺寸和输入坐标保持独立。
    pub(crate) fn viewport(&mut self, width: u32, height: u32) -> Result<()> {
        self.gpu.resize(width, height)?;
        self.dirty = true;
        self.blank = self.covered;
        Ok(())
    }

    /// 更新原始大小模式的桌面裁剪。
    pub(crate) fn scroll(&mut self, scroll: (u32, u32)) {
        if self.scroll != Some(scroll) {
            self.scroll = Some(scroll);
            self.dirty = true;
        }
    }

    /// 复用 GPU 呈现的桌面几何来映射输入。
    pub(crate) fn point(
        &self,
        size: (u32, u32),
        point: (i32, i32),
        clamp: bool,
    ) -> Option<(u16, u16)> {
        Viewport::new((self.width, self.height), size, self.scroll).point(point.0, point.1, clamp)
    }

    /// 只限制本地呈现节奏，仍按顺序解码参考帧和应用图形更新。
    pub(crate) fn pace(&mut self, fps: Option<u32>) {
        self.frame_time = fps.map(|fps| Duration::from_secs_f64(1.0 / f64::from(fps)));
    }

    pub(crate) fn frame_wait(&self) -> Option<Duration> {
        if self.covered || !self.pending() {
            return None;
        }
        (self.last_present? + self.frame_time?).checked_duration_since(Instant::now())
    }

    /// 仅在有画面可提交时订阅交换链事件。
    pub(crate) fn frame_event(&self) -> Option<FrameEvent> {
        (self.pending() && self.frame_wait().is_none()).then(|| self.gpu.frame_event())
    }

    /// 检查当前是否有待提交的完整画面或幕帘。
    fn pending(&self) -> bool {
        if self.covered {
            self.blank
        } else {
            self.dirty && self.decoded && self.frame.is_none()
        }
    }

    /// 切换本地黑幕并保留解码器与远端桌面状态。
    pub(crate) fn curtain(&mut self, enabled: bool) {
        if self.covered != enabled {
            self.covered = enabled;
            self.received = None;
            self.blank = enabled;
            self.dirty = true;
        }
    }

    fn surface(&self, id: u16) -> Result<&Surf> {
        self.surfaces.get(&id).context(mirrorage_core::locale::tr(
            "缺少 RDP 图形表面",
            "missing RDP surface",
        ))
    }

    fn clear(&mut self) -> Result<()> {
        self.gpu
            .fill(
                &self.desktop,
                whole(self.width, self.height),
                [0, 0, 0, 255],
            )
            .map_err(Into::into)
    }

    fn copy(&self, src: &Texture, dst: &Surf, rect: Rect, point: Point) -> Result<()> {
        let (x, y) = (u32::from(point.x), u32::from(point.y));
        mirrorage_core::loc!(
            ensure,
            x + rect.right - rect.left <= dst.width && y + rect.bottom - rect.top <= dst.height,
            "RDP 图形复制超出目标范围",
            "RDP graphics copy exceeds target"
        );
        self.gpu
            .copy(src, &dst.texture, rect, x, y)
            .map_err(Into::into)
    }
}

fn bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4
}

fn whole(width: u32, height: u32) -> Rect {
    Rect {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    }
}
