//! RDP AVC420 硬解与 D3D11 呈现。

use std::mem::ManuallyDrop;
use std::ptr;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::{BOOL, GUID, Interface};

use crate::{Result, WinError};

#[path = "rdp444.rs"]
mod chroma;
pub use chroma::{AvcBase, AvcView};

pub type Texture = ID3D11Texture2D;
pub type FrameEvent = HANDLE;

/// 转换 Win32 虚拟键到硬件扫描码和前缀。
pub fn scancode(vk: u32) -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW};
    unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) }
}

/// 读取当前 Windows 键盘布局的 KLID。
pub fn kbd_layout() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
    let mut units = [0; 9];
    if unsafe { GetKeyboardLayoutNameW(&mut units) }.is_err() {
        return 0;
    }
    u32::from_str_radix(&String::from_utf16_lossy(&units[..8]), 16).unwrap_or(0)
}

// Windows SDK 10.0.26100.0 的 mftransform.h 定义。
const MFT_DECODER_AUTOMATIC_SOFTWARE_FALLBACK: GUID =
    GUID::from_u128(0x41f34f53_1bf6_49ed_b95d_02d2a1d7115a);

const RGB: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const WAITABLE: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

fn gpu_err(message: &str) -> WinError {
    WinError::Renderer(message.to_owned())
}

/// 对应桌面或图形表面中的半开像素矩形。
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Rect {
    /// 验证非空矩形落在纹理内。
    pub fn fits(self, width: u32, height: u32) -> bool {
        self.left < self.right
            && self.top < self.bottom
            && self.right <= width
            && self.bottom <= height
    }
}

/// 同一份桌面几何用于上屏和输入反算。
pub struct Viewport {
    pub source: Rect,
    pub target: Rect,
}

impl Viewport {
    /// 智能缩放等比适配，原始大小模式按滚动位置截取。
    pub fn new(frame: (u32, u32), client: (u32, u32), scroll: Option<(u32, u32)>) -> Self {
        if let Some((x, y)) = scroll {
            let width = frame.0.min(client.0);
            let height = frame.1.min(client.1);
            let x = x.min(frame.0 - width);
            let y = y.min(frame.1 - height);
            let source = Rect {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            };
            let target = Rect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            return Self { source, target };
        }
        let (x, y, width, height) = crate::gdi::viewport(frame, client);
        let (x, y) = (x as u32, y as u32);
        let source = Rect {
            left: 0,
            top: 0,
            right: frame.0,
            bottom: frame.1,
        };
        let target = Rect {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        Self { source, target }
    }

    /// 将客户端坐标映射回远端桌面像素。
    pub fn point(&self, x: i32, y: i32, clamp: bool) -> Option<(u16, u16)> {
        let map = |point: i32, start: u32, end: u32, first: u32, last: u32| {
            if start == end
                || first == last
                || (!clamp && !(start as i32..end as i32).contains(&point))
            {
                return None;
            }
            let offset = point.clamp(start as i32, end as i32 - 1) as u32 - start;
            let scaled = u64::from(offset) * u64::from(last - first - 1)
                / u64::from((end - start - 1).max(1));
            u16::try_from(u64::from(first) + scaled).ok()
        };
        Some((
            map(
                x,
                self.target.left,
                self.target.right,
                self.source.left,
                self.source.right,
            )?,
            map(
                y,
                self.target.top,
                self.target.bottom,
                self.source.top,
                self.source.bottom,
            )?,
        ))
    }
}

struct Media;

impl Media {
    /// 初始化本线程的 COM 和 Media Foundation。
    fn start() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// 独占窗口线程上的硬件设备和交换链。
pub struct RdpGpu {
    dev: ID3D11Device,
    context: ID3D11DeviceContext,
    video: ID3D11VideoDevice,
    video_ctx: ID3D11VideoContext,
    manager: IMFDXGIDeviceManager,
    chain: IDXGISwapChain2,
    ready: HANDLE,
    width: u32,
    height: u32,
    scaled: Option<Convert>,
    full_range: bool,
    mix444: Option<chroma::Mixer>,
    _media: Media,
}

impl RdpGpu {
    /// 在硬件适配器上创建解码和呈现所用的同一个 D3D11 设备。
    pub fn open(hwnd: HWND, adapter: i32, width: u32, height: u32) -> Result<Self> {
        let media = Media::start()?;
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory1()?;
            let ordinal = u32::try_from(adapter).map_err(|_| {
                WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "DXGI 适配器序号",
                    "DXGI adapter index",
                ))
            })?;
            let selected = factory.EnumAdapters1(ordinal)?;
            if selected.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                return Err(gpu_err(mirrorage_core::locale::tr(
                    "RDP 需要硬件 GPU 适配器",
                    "RDP requires a hardware GPU adapter",
                )));
            }
            let (mut dev, mut context) = (None, None);
            D3D11CreateDevice(
                &selected,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut context),
            )?;
            let dev: ID3D11Device = dev.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 D3D11 设备",
                    "D3D11 device missing",
                ))
            })?;
            let context: ID3D11DeviceContext = context.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 D3D11 上下文",
                    "D3D11 context missing",
                ))
            })?;
            let video: ID3D11VideoDevice = dev.cast()?;
            let profile = D3D11_DECODER_PROFILE_H264_VLD_NOFGT;
            let supported = (0..video.GetVideoDecoderProfileCount()).any(|index| {
                video
                    .GetVideoDecoderProfile(index)
                    .is_ok_and(|item| item == profile)
            });
            if !supported
                || !video
                    .CheckVideoDecoderFormat(&profile, DXGI_FORMAT_NV12)?
                    .as_bool()
            {
                return Err(gpu_err(mirrorage_core::locale::tr(
                    "所选 D3D11 适配器没有 H.264 NV12 硬件解码器",
                    "selected D3D11 adapter has no H.264 NV12 hardware decoder",
                )));
            }
            let video_ctx = context.cast()?;
            let multithread: ID3D11Multithread = context.cast()?;
            let _ = multithread.SetMultithreadProtected(true);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: RGB,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: WAITABLE.0 as u32,
                ..Default::default()
            };
            let chain: IDXGISwapChain2 = factory
                .CreateSwapChainForHwnd(&dev, hwnd, &desc, None, None)?
                .cast()?;
            chain.SetMaximumFrameLatency(1)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 Media Foundation DXGI 设备管理器",
                    "Media Foundation DXGI device manager missing",
                ))
            })?;
            manager.ResetDevice(&dev, token)?;
            let ready = chain.GetFrameLatencyWaitableObject();
            if ready.is_invalid() {
                return Err(gpu_err(mirrorage_core::locale::tr(
                    "DXGI 帧延迟事件不可用",
                    "DXGI frame latency event unavailable",
                )));
            }
            Ok(Self {
                dev,
                context,
                video,
                video_ctx,
                manager,
                chain,
                ready,
                width,
                height,
                scaled: None,
                full_range: false,
                mix444: None,
                _media: media,
            })
        }
    }

    /// 创建供 GPU 填色、复制和呈现的 BGRA 表面。
    pub fn texture(&self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "RDP 图形表面尺寸",
                "RDP surface dimensions",
            )));
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: RGB,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let mut tex = None;
        unsafe {
            self.dev.CreateTexture2D(&desc, None, Some(&mut tex))?;
        }
        tex.ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 D3D11 纹理",
                "D3D11 texture missing",
            ))
        })
    }

    /// 按窗口呈现尺寸调整交换链。
    pub fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "RDP 桌面尺寸",
                "RDP desktop dimensions",
            )));
        }
        if (width, height) != (self.width, self.height) {
            unsafe {
                self.chain.ResizeBuffers(0, width, height, RGB, WAITABLE)?;
            }
            self.width = width;
            self.height = height;
            self.scaled = None;
        }
        Ok(())
    }

    /// 通过 D3D11 矩形清除命令填色。
    pub fn fill(&self, tex: &ID3D11Texture2D, rect: Rect, bgra: [u8; 4]) -> Result<()> {
        let mut view = None;
        let ctx: ID3D11DeviceContext1 = self.context.cast()?;
        let color = [bgra[2], bgra[1], bgra[0], bgra[3]].map(|v| f32::from(v) / 255.0);
        let rect = RECT {
            left: rect.left as i32,
            top: rect.top as i32,
            right: rect.right as i32,
            bottom: rect.bottom as i32,
        };
        unsafe {
            self.dev
                .CreateRenderTargetView(tex, None, Some(&mut view))?;
            let view = view.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 D3D11 渲染目标视图",
                    "D3D11 render target view missing",
                ))
            })?;
            ctx.ClearView(&view, &color, Some(&[rect]));
        }
        Ok(())
    }

    /// 复制 GPU 表面区域。调用者提供已校验的源和目标坐标。
    pub fn copy(
        &self,
        src: &ID3D11Texture2D,
        dst: &ID3D11Texture2D,
        rect: Rect,
        x: u32,
        y: u32,
    ) -> Result<()> {
        let region = D3D11_BOX {
            left: rect.left,
            top: rect.top,
            front: 0,
            right: rect.right,
            bottom: rect.bottom,
            back: 1,
        };
        unsafe {
            if src == dst {
                // 同纹理复制经一块临时 GPU 纹理处理重叠。
                let width = rect.right - rect.left;
                let height = rect.bottom - rect.top;
                let tmp = self.texture(width, height)?;
                self.context
                    .CopySubresourceRegion(&tmp, 0, 0, 0, 0, src, 0, Some(&region));
                self.context
                    .CopySubresourceRegion(dst, 0, x, y, 0, &tmp, 0, None);
            } else {
                self.context
                    .CopySubresourceRegion(dst, 0, x, y, 0, src, 0, Some(&region));
            }
        }
        Ok(())
    }

    /// 上传服务端已经解开的原始 BGRA 区域。
    pub fn upload(&self, dst: &ID3D11Texture2D, rect: Rect, data: &[u8]) -> Result<()> {
        let pitch = (rect.right - rect.left) * 4;
        if data.len() != (pitch * (rect.bottom - rect.top)) as usize {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "RDP 原始位图长度",
                "RDP raw bitmap length",
            )));
        }
        let region = D3D11_BOX {
            left: rect.left,
            top: rect.top,
            front: 0,
            right: rect.right,
            bottom: rect.bottom,
            back: 1,
        };
        unsafe {
            self.context
                .UpdateSubresource(dst, 0, Some(&region), data.as_ptr().cast(), pitch, 0);
        }
        Ok(())
    }

    /// 返回交换链可接收下一帧的事件。
    pub fn frame_event(&self) -> FrameEvent {
        self.ready
    }

    /// 交换链就绪后复制或缩放 GPU 桌面并提交。
    pub fn present(&mut self, desktop: &ID3D11Texture2D, scroll: Option<(u32, u32)>) -> Result<()> {
        unsafe {
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            desktop.GetDesc(&mut desc);
            let source = (desc.Width, desc.Height);
            let client = (self.width, self.height);
            let Viewport {
                source: crop,
                target: view,
            } = Viewport::new(source, client, scroll);
            let target = (view.right - view.left, view.bottom - view.top);
            if source == client && source == target {
                self.context.CopyResource(&back, desktop);
            } else {
                if target != client {
                    self.fill(
                        &back,
                        Rect {
                            left: 0,
                            top: 0,
                            right: client.0,
                            bottom: client.1,
                        },
                        [0, 0, 0, 255],
                    )?;
                }
                if scroll.is_some() || source == target {
                    self.copy(desktop, &back, crop, view.left, view.top)?;
                    self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
                    return Ok(());
                }
                if self
                    .scaled
                    .as_ref()
                    .is_none_or(|state| state.size != source || state.target != target)
                {
                    self.scaled = Some(self.converter(
                        source,
                        target,
                        Some(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709),
                    )?);
                }
                let scale = self.scaled.as_ref().ok_or_else(|| {
                    gpu_err(mirrorage_core::locale::tr(
                        "缺少 D3D11 缩放器",
                        "D3D11 scaler missing",
                    ))
                })?;
                self.blit(scale, desktop, 0)?;
                self.copy(
                    &scale.texture,
                    &back,
                    Rect {
                        left: 0,
                        top: 0,
                        right: target.0,
                        bottom: target.1,
                    },
                    view.left,
                    view.top,
                )?;
            }
            self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }

    /// 按图形设置覆盖视频输入范围。
    pub fn full_range(&mut self, enabled: bool) {
        self.full_range = enabled;
    }

    /// 建立硬件 AVC420 解码器并绑定同一设备。
    pub fn decoder(&self) -> Result<AvcDecoder> {
        unsafe {
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let attrs = mft.GetAttributes()?;
            if attrs.GetUINT32(&MF_SA_D3D11_AWARE)? == 0 {
                return Err(gpu_err(mirrorage_core::locale::tr(
                    "H.264 转换器不支持 D3D11",
                    "H.264 transform is not D3D11-aware",
                )));
            }
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            attrs.SetUINT32(&MFT_DECODER_AUTOMATIC_SOFTWARE_FALLBACK, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, self.manager.as_raw() as usize)?;
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            mft.SetInputType(0, &input, 0)?;
            pick_nv12(&mft)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(AvcDecoder {
                mft,
                clock: 0,
                convert: None,
            })
        }
    }

    /// 在视频处理器中从 NV12 解码表面转换到 GPU BGRA 纹理。
    pub fn convert(&self, decoder: &mut AvcDecoder, picture: &Picture) -> Result<ID3D11Texture2D> {
        let size = picture.size();
        if decoder
            .convert
            .as_ref()
            .is_none_or(|state| state.size != size)
        {
            let color = self
                .full_range
                .then_some(DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709);
            decoder.convert = Some(self.converter(size, size, color)?);
        }
        let state = decoder.convert.as_ref().ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 D3D11 转换器",
                "D3D11 converter missing",
            ))
        })?;
        self.blit(state, &picture.tex, picture.index)?;
        Ok(state.texture.clone())
    }

    /// 建立可复用的同设备视频处理器和输出纹理。
    fn converter(
        &self,
        input: (u32, u32),
        output: (u32, u32),
        color: Option<DXGI_COLOR_SPACE_TYPE>,
    ) -> Result<Convert> {
        let rate = DXGI_RATIONAL {
            Numerator: 60,
            Denominator: 1,
        };
        let texture = self.texture(output.0, output.1)?;
        unsafe {
            let enumerator =
                self.video
                    .CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                        InputFrameRate: rate,
                        InputWidth: input.0,
                        InputHeight: input.1,
                        OutputFrameRate: rate,
                        OutputWidth: output.0,
                        OutputHeight: output.1,
                        Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
                    })?;
            let processor = self.video.CreateVideoProcessor(&enumerator, 0)?;
            let rect = RECT {
                right: output.0 as i32,
                bottom: output.1 as i32,
                ..Default::default()
            };
            self.video_ctx
                .VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&rect));
            if let Some(color) = color {
                let ctx: ID3D11VideoContext1 = self.video_ctx.cast()?;
                ctx.VideoProcessorSetStreamColorSpace1(&processor, 0, color);
                ctx.VideoProcessorSetOutputColorSpace1(
                    &processor,
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                );
            }
            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            let mut view = None;
            self.video.CreateVideoProcessorOutputView(
                &texture,
                &enumerator,
                &out_desc,
                Some(&mut view),
            )?;
            Ok(Convert {
                size: input,
                target: output,
                texture,
                processor,
                enumerator,
                output: view.ok_or_else(|| {
                    gpu_err(mirrorage_core::locale::tr(
                        "缺少 D3D11 视频处理器输出视图",
                        "D3D11 video processor output view missing",
                    ))
                })?,
            })
        }
    }

    /// 用视频处理器完成 GPU 色彩转换或缩放。
    fn blit(&self, state: &Convert, texture: &Texture, slice: u32) -> Result<()> {
        let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: slice,
                },
            },
        };
        let mut view = None;
        unsafe {
            self.video.CreateVideoProcessorInputView(
                texture,
                &state.enumerator,
                &input_desc,
                Some(&mut view),
            )?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: BOOL(1),
                pInputSurface: ManuallyDrop::new(view),
                ..Default::default()
            };
            let result = self.video_ctx.VideoProcessorBlt(
                &state.processor,
                &state.output,
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result?;
        }
        Ok(())
    }
}

impl Drop for RdpGpu {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.ready);
        }
    }
}

struct Convert {
    size: (u32, u32),
    target: (u32, u32),
    texture: ID3D11Texture2D,
    processor: ID3D11VideoProcessor,
    enumerator: ID3D11VideoProcessorEnumerator,
    output: ID3D11VideoProcessorOutputView,
}

/// 硬解后的 GPU 图片。保留样本直到 GPU 消费纹理。
pub struct Picture {
    pub time: i64,
    tex: ID3D11Texture2D,
    size: (u32, u32),
    index: u32,
    _sample: IMFSample,
}

impl Picture {
    /// 返回解码表面的尺寸。
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}
pub struct AvcDecoder {
    mft: IMFTransform,
    clock: i64,
    convert: Option<Convert>,
}

impl AvcDecoder {
    /// 提交 Annex B 访问单元并返回和输出样本配对的序号。
    pub fn push(&mut self, bytes: &[u8]) -> Result<i64> {
        if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "RDP H.264 访问单元大小",
                "RDP H.264 access unit size",
            )));
        }
        let time = self.clock;
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut output = ptr::null_mut();
            buffer.Lock(&mut output, None, None)?;
            ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(166_667)?;
            self.mft.ProcessInput(0, &sample, 0)?;
        }
        self.clock += 166_667;
        Ok(time)
    }

    /// 获取硬解纹理。CPU 样本直接作为错误返回。
    pub fn pull(&mut self) -> Result<Option<Picture>> {
        unsafe {
            for _ in 0..2 {
                let mut output = MFT_OUTPUT_DATA_BUFFER::default();
                let result = self
                    .mft
                    .ProcessOutput(0, std::slice::from_mut(&mut output), &mut 0);
                let sample = ManuallyDrop::take(&mut output.pSample);
                ManuallyDrop::drop(&mut output.pEvents);
                if let Err(error) = result {
                    if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                        return Ok(None);
                    }
                    if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                        pick_nv12(&self.mft)?;
                        self.convert = None;
                        continue;
                    }
                    return Err(error.into());
                }
                let sample = sample.ok_or_else(|| {
                    gpu_err(mirrorage_core::locale::tr(
                        "H.264 转换器未返回样本",
                        "H.264 transform returned no sample",
                    ))
                })?;
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast().map_err(|_| {
                    gpu_err(mirrorage_core::locale::tr(
                        "H.264 输出非 GPU 资源，软件解码已禁用",
                        "H.264 output was not a GPU resource; software decoding is disabled",
                    ))
                })?;
                let mut raw = ptr::null_mut();
                buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                if raw.is_null() {
                    return Err(gpu_err(mirrorage_core::locale::tr(
                        "H.264 DXGI 缓冲区未返回纹理",
                        "H.264 DXGI buffer returned no texture",
                    )));
                }
                let tex = ID3D11Texture2D::from_raw(raw);
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut desc);
                if desc.BindFlags & D3D11_BIND_DECODER.0 as u32 == 0 {
                    return Err(gpu_err(mirrorage_core::locale::tr(
                        "H.264 输出非 D3D11 解码器表面",
                        "H.264 output was not a D3D11 decoder surface",
                    )));
                }
                if desc.Format != DXGI_FORMAT_NV12 || desc.Width == 0 || desc.Height == 0 {
                    return Err(gpu_err(mirrorage_core::locale::tr(
                        "H.264 硬解输出未返回 NV12 纹理",
                        "hardware H.264 output did not return an NV12 texture",
                    )));
                }
                return Ok(Some(Picture {
                    time: sample.GetSampleTime()?,
                    tex,
                    size: (desc.Width, desc.Height),
                    index: buffer.GetSubresourceIndex()?,
                    _sample: sample,
                }));
            }
        }
        Err(gpu_err(mirrorage_core::locale::tr(
            "H.264 输出类型反复变更",
            "H.264 output type changed repeatedly",
        )))
    }
}

/// 只接受 NV12 输出类型。
fn pick_nv12(mft: &IMFTransform) -> Result<()> {
    unsafe {
        for index in 0..64 {
            let media = mft.GetOutputAvailableType(0, index)?;
            if media.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                mft.SetOutputType(0, &media, 0)?;
                return Ok(());
            }
        }
    }
    Err(gpu_err(mirrorage_core::locale::tr(
        "H.264 转换器未提供 NV12",
        "H.264 transform does not offer NV12",
    )))
}

#[cfg(test)]
mod tests {
    use super::Viewport;

    /// 检查等比黑边与原始像素滚动的输入映射。
    #[test]
    fn view_map() {
        let fit = Viewport::new((1920, 1080), (800, 600), None);
        assert_eq!(fit.point(0, 74, false), None);
        assert_eq!(fit.point(0, 75, false), Some((0, 0)));
        assert_eq!(fit.point(799, 524, false), Some((1919, 1079)));
        let actual = Viewport::new((1920, 1080), (800, 600), Some((2000, 2000)));
        assert_eq!(actual.point(0, 0, false), Some((1120, 480)));
        assert_eq!(actual.point(799, 599, false), Some((1919, 1079)));
    }
}
