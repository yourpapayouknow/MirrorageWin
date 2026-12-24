//! `mirrorage-nvdec-bridge.dll` 的 `rnd*` C ABI 安全绑定。

use std::ffi::c_void;
use std::marker::PhantomData;
use std::path::Path;
use std::thread::{self, ThreadId};

use libloading::Library;
use windows::Win32::Foundation::HWND;

use mirrorage_core::annexb::build_parameter_sets_annex_b;

use crate::error::{Result, WinError};

type SessionHandle = *mut c_void;
type OpenFn = unsafe extern "system" fn(HWND, i32, i32, i32, *const u8, usize) -> SessionHandle;
type PushFn = unsafe extern "system" fn(SessionHandle, *const u8, usize, i64, i32) -> i32;
type BandOpen =
    unsafe extern "system" fn(HWND, i32, i32, i32, *const u8, usize, u32) -> SessionHandle;
type BandPush =
    unsafe extern "system" fn(SessionHandle, *const u8, usize, i64, i32, u32, i32) -> i32;
type DrainFn = unsafe extern "system" fn(SessionHandle) -> i32;
type ResetFn = unsafe extern "system" fn(SessionHandle);
type ResizeFn = unsafe extern "system" fn(SessionHandle, u32, u32) -> i32;
type ColorFn = unsafe extern "system" fn(SessionHandle, i32, i32);
type VsyncFn = unsafe extern "system" fn(SessionHandle, i32);
type PresentedFn = unsafe extern "system" fn(SessionHandle) -> u64;
type FormatFn = unsafe extern "system" fn(SessionHandle) -> i32;
type EndFn = unsafe extern "system" fn(SessionHandle);
type DecodeOpenFn = unsafe extern "system" fn(
    i32,
    i32,
    i32,
    *const u8,
    usize,
    Option<FrameSink>,
    *mut c_void,
) -> SessionHandle;
type DecodeFeedFn = unsafe extern "system" fn(SessionHandle, *const u8, usize, i64, i32) -> i32;
type DecodeEndFn = unsafe extern "system" fn(SessionHandle);
type FrameSink = unsafe extern "system" fn(*mut c_void, *const c_void, NvFrameView) -> i32;

/// 原生帧视图，与 `head.h` 的 `NvFrameView` 一致。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NvFrameView {
    /// D3D11 纹理数组。
    pub texture: *mut c_void,
    /// 纹理数组切片。
    pub texture_index: u32,
    /// 帧宽。
    pub width: i32,
    /// 帧高。
    pub height: i32,
    /// FFmpeg 像素格式。
    pub format: i32,
    /// 时间戳。
    pub pts: i64,
}

/// 无窗口解码统计。
#[derive(Debug, Clone, Copy, Default)]
pub struct DecodeStats {
    /// 最近一帧宽度。
    pub width: i32,
    /// 最近一帧高度。
    pub height: i32,
    /// 最近一帧 FFmpeg 像素格式。
    pub format: i32,
}

/// 视频编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// HEVC/H.265。
    Hevc,
    /// H.264/AVC。
    H264,
}

impl Codec {
    /// 桥接 DLL 的编码编号。
    fn raw(self) -> i32 {
        match self {
            Self::Hevc => 0,
            Self::H264 => 1,
        }
    }
}

/// 色彩空间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    /// BT.601。
    Bt601,
    /// BT.709。
    Bt709,
    /// BT.2020。
    Bt2020,
}

impl ColorSpace {
    /// 桥接 DLL 的色彩空间编号。
    fn raw(self) -> i32 {
        match self {
            Self::Bt601 => 0,
            Self::Bt709 => 1,
            Self::Bt2020 => 2,
        }
    }
}

/// 已加载但尚未打开的原生渲染 DLL。
pub struct Renderer {
    library: Library,
    open: OpenFn,
    push: PushFn,
    bands: Option<(BandOpen, BandPush)>,
    drain: DrainFn,
    reset: ResetFn,
    resize: ResizeFn,
    color: ColorFn,
    vsync: VsyncFn,
    presented: PresentedFn,
    format: FormatFn,
    end: EndFn,
}

impl Renderer {
    /// 加载 bridge DLL 并解析全部 `rnd*` 导出。
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(WinError::RelativePath(path.to_path_buf()));
        }
        let library = unsafe { Library::new(path) }?;
        // SAFETY: 导出名与 render.h 的 C ABI 签名一致。
        let (open, push, drain, reset, resize, color, vsync, presented, format, end) = unsafe {
            (
                load_symbol(&library, b"rndopen\0")?,
                load_symbol(&library, b"rndpush\0")?,
                load_symbol(&library, b"rnddrain\0")?,
                load_symbol(&library, b"rndreset\0")?,
                load_symbol(&library, b"rndresize\0")?,
                load_symbol(&library, b"rndcolor\0")?,
                load_symbol(&library, b"rndvsync\0")?,
                load_symbol(&library, b"rndpresented\0")?,
                load_symbol(&library, b"rndformat\0")?,
                load_symbol(&library, b"rndend\0")?,
            )
        };
        let bands = unsafe {
            load_symbol(&library, b"rndbopen\0")
                .ok()
                .zip(load_symbol(&library, b"rndbpush\0").ok())
        };
        Ok(Self {
            library,
            open,
            push,
            bands,
            drain,
            reset,
            resize,
            color,
            vsync,
            presented,
            format,
            end,
        })
    }

    /// 在窗口线程打开渲染会话。
    pub fn open(
        self,
        window: HWND,
        adapter: i32,
        clock_rate: i32,
        codec: Codec,
        parameter_sets: &[Vec<u8>],
    ) -> Result<RenderSession> {
        self.opn_bands(window, adapter, clock_rate, codec, parameter_sets, 1)
    }

    /// 判断多条带呈现能力。
    pub fn has_bands(&self) -> bool {
        self.bands.is_some()
    }

    /// 打开指定条带数的渲染会话。
    pub fn opn_bands(
        self,
        window: HWND,
        adapter: i32,
        clock_rate: i32,
        codec: Codec,
        parameter_sets: &[Vec<u8>],
        count: u8,
    ) -> Result<RenderSession> {
        if window.0.is_null() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "窗口句柄为空",
                "Null window handle",
            )));
        }
        if adapter < 0 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "适配器序号不能为负",
                "Adapter index must be non-negative",
            )));
        }
        if clock_rate <= 0 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "时钟频率必须大于 0",
                "Clock frequency must be positive",
            )));
        }
        let config = build_parameter_sets_annex_b(parameter_sets);
        if config.is_empty() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "缺少视频参数集",
                "Video parameter sets missing",
            )));
        }

        let Self {
            library,
            open,
            push,
            bands,
            drain,
            reset,
            resize,
            color,
            vsync,
            presented,
            format,
            end,
        } = self;
        let (handle, band_push) = if count == 1 {
            (
                unsafe {
                    open(
                        window,
                        adapter,
                        codec.raw(),
                        clock_rate,
                        config.as_ptr(),
                        config.len(),
                    )
                },
                None,
            )
        } else {
            let (open, push) =
                bands.ok_or(WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "渲染 DLL 缺少多条带接口",
                    "Renderer DLL lacks multi-band support",
                )))?;
            let handle = unsafe {
                open(
                    window,
                    adapter,
                    codec.raw(),
                    clock_rate,
                    config.as_ptr(),
                    config.len(),
                    u32::from(count),
                )
            };
            (handle, Some(push))
        };
        if handle.is_null() {
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("rndopen 返回空句柄", "rndopen returned a null handle")
                    .into(),
            ));
        }

        Ok(RenderSession {
            _library: library,
            handle,
            push,
            band_push,
            drain,
            reset,
            resize,
            color,
            vsync,
            presented,
            format,
            end,
            owner: thread::current().id(),
            clock_rate,
            _not_send: PhantomData,
        })
    }
}

/// 已打开的无窗口解码会话；必须在创建它的线程使用。
pub struct DecodeSession {
    _library: Library,
    handle: SessionHandle,
    feed: DecodeFeedFn,
    end: DecodeEndFn,
    owner: ThreadId,
    stats: Box<DecodeStats>,
    clock_rate: i32,
    _not_send: PhantomData<*mut ()>,
}

impl DecodeSession {
    /// 媒体时基分母。
    pub fn clock_rate(&self) -> i32 {
        self.clock_rate
    }

    /// 最近一帧的尺寸与像素格式。
    pub fn stats(&self) -> DecodeStats {
        *self.stats
    }

    /// 提交一个长度前缀访问单元，返回本次解码帧数。
    pub fn feed(&self, data: &[u8], pts: i64, sync: bool) -> Result<i32> {
        self.ensure_thread()?;
        if data.is_empty() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "访问单元为空",
                "Empty access unit",
            )));
        }
        let flags = if sync { 1 } else { 0 };
        let result = unsafe { (self.feed)(self.handle, data.as_ptr(), data.len(), pts, flags) };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "nvdfeed 失败: {result}",
                "nvdfeed failed: {result}"
            )));
        }
        Ok(result)
    }

    /// 结束输入并解码剩余帧。
    pub fn drain(&self) -> Result<i32> {
        self.ensure_thread()?;
        let result = unsafe { (self.feed)(self.handle, std::ptr::null(), 0, 0, 0) };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "nvddrain 失败: {result}",
                "nvddrain failed: {result}"
            )));
        }
        Ok(result)
    }

    /// 校验调用线程。
    fn ensure_thread(&self) -> Result<()> {
        if thread::current().id() == self.owner {
            Ok(())
        } else {
            Err(WinError::WrongThread)
        }
    }

    /// 调用 `nvdend` 并清空句柄。
    fn release(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.end)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

impl Drop for DecodeSession {
    fn drop(&mut self) {
        self.release();
    }
}

/// 已加载但尚未打开的原生解码 DLL。
pub struct Decoder {
    library: Library,
    open: DecodeOpenFn,
    feed: DecodeFeedFn,
    end: DecodeEndFn,
}

impl Decoder {
    /// 加载 bridge DLL 并解析 `nvd*` 导出。
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(WinError::RelativePath(path.to_path_buf()));
        }
        let library = unsafe { Library::new(path) }?;
        // SAFETY: 导出名与 bridge.cpp 的 C ABI 签名一致。
        let (open, feed, end) = unsafe {
            (
                load_symbol(&library, b"nvdopen\0")?,
                load_symbol(&library, b"nvdfeed\0")?,
                load_symbol(&library, b"nvdend\0")?,
            )
        };
        Ok(Self {
            library,
            open,
            feed,
            end,
        })
    }

    /// 打开无窗口解码会话。
    pub fn open(
        self,
        adapter: i32,
        clock_rate: i32,
        codec: Codec,
        parameter_sets: &[Vec<u8>],
    ) -> Result<DecodeSession> {
        if adapter < 0 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "适配器序号不能为负",
                "Adapter index must be non-negative",
            )));
        }
        if clock_rate <= 0 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "时钟频率必须大于 0",
                "Clock frequency must be positive",
            )));
        }
        let config = build_parameter_sets_annex_b(parameter_sets);
        if config.is_empty() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "缺少视频参数集",
                "Video parameter sets missing",
            )));
        }

        let Self {
            library,
            open,
            feed,
            end,
        } = self;
        let mut stats = Box::new(DecodeStats::default());
        let user = (&mut *stats as *mut DecodeStats).cast::<c_void>();
        let handle = unsafe {
            open(
                codec.raw(),
                adapter,
                clock_rate,
                config.as_ptr(),
                config.len(),
                Some(decode_sink),
                user,
            )
        };
        if handle.is_null() {
            return Err(WinError::Renderer(
                mirrorage_core::locale::tr("nvdopen 返回空句柄", "nvdopen returned a null handle")
                    .into(),
            ));
        }
        Ok(DecodeSession {
            _library: library,
            handle,
            feed,
            end,
            owner: thread::current().id(),
            stats,
            clock_rate,
            _not_send: PhantomData,
        })
    }
}

/// 记录最近一帧的尺寸与像素格式。
unsafe extern "system" fn decode_sink(
    user: *mut c_void,
    _frame: *const c_void,
    view: NvFrameView,
) -> i32 {
    if !user.is_null() {
        // SAFETY: user 指向 DecodeSession 持有的 DecodeStats。
        let stats = unsafe { &mut *user.cast::<DecodeStats>() };
        stats.width = view.width;
        stats.height = view.height;
        stats.format = view.format;
    }
    0
}

/// 已打开的渲染会话；必须在创建它的窗口线程使用。
pub struct RenderSession {
    _library: Library,
    handle: SessionHandle,
    push: PushFn,
    band_push: Option<BandPush>,
    drain: DrainFn,
    reset: ResetFn,
    resize: ResizeFn,
    color: ColorFn,
    vsync: VsyncFn,
    presented: PresentedFn,
    format: FormatFn,
    end: EndFn,
    owner: ThreadId,
    clock_rate: i32,
    _not_send: PhantomData<*mut ()>,
}

impl RenderSession {
    /// 媒体时基分母。
    pub fn clock_rate(&self) -> i32 {
        self.clock_rate
    }

    /// 提交一个长度前缀访问单元，返回本次呈现帧数。
    pub fn push(&self, data: &[u8], pts: i64, sync: bool) -> Result<i32> {
        self.ensure_thread()?;
        if data.is_empty() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "访问单元为空",
                "Empty access unit",
            )));
        }
        let flags = if sync { 1 } else { 0 };
        let result = unsafe { (self.push)(self.handle, data.as_ptr(), data.len(), pts, flags) };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "rndpush 失败: {result}",
                "rndpush failed: {result}"
            )));
        }
        Ok(result)
    }

    /// 提交视频条带。
    pub fn psh_band(&self, data: &[u8], pts: i64, sync: bool, band: u32, end: bool) -> Result<i32> {
        self.ensure_thread()?;
        if data.is_empty() {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "视频条带为空",
                "Empty video band",
            )));
        }
        let push = self
            .band_push
            .ok_or(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "未启用多条带解码",
                "Multi-band decoding is disabled",
            )))?;
        let result = unsafe {
            push(
                self.handle,
                data.as_ptr(),
                data.len(),
                pts,
                i32::from(sync),
                band,
                i32::from(end),
            )
        };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "rndbpush 失败: {result}",
                "rndbpush failed: {result}"
            )));
        }
        Ok(result)
    }

    /// 结束输入并呈现剩余帧。
    pub fn drain(&self) -> Result<i32> {
        self.ensure_thread()?;
        let result = unsafe { (self.drain)(self.handle) };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "rnddrain 失败: {result}",
                "rnddrain failed: {result}"
            )));
        }
        Ok(result)
    }

    /// 丢弃参考帧，保留设备与窗口。
    pub fn reset(&self) -> Result<()> {
        self.ensure_thread()?;
        unsafe { (self.reset)(self.handle) };
        Ok(())
    }

    /// 窗口尺寸变化后重建交换链。
    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        self.ensure_thread()?;
        if width == 0 || height == 0 {
            return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                "交换链尺寸必须大于 0",
                "Swap-chain dimensions must be positive",
            )));
        }
        let result = unsafe { (self.resize)(self.handle, width, height) };
        if result < 0 {
            return Err(WinError::Renderer(mirrorage_core::loc!(
                format,
                "rndresize 失败: {result}",
                "rndresize failed: {result}"
            )));
        }
        Ok(())
    }

    /// 设置色彩空间与范围。
    pub fn set_color(&self, space: ColorSpace, full_range: bool) {
        let full_range = if full_range { 1 } else { 0 };
        unsafe { (self.color)(self.handle, space.raw(), full_range) };
    }

    /// 控制垂直同步。
    pub fn set_vsync(&self, enabled: bool) {
        let enabled = if enabled { 1 } else { 0 };
        unsafe { (self.vsync)(self.handle, enabled) };
    }

    /// 已呈现帧数。
    pub fn presented(&self) -> u64 {
        unsafe { (self.presented)(self.handle) }
    }

    /// 最近一帧的解码纹理格式。
    pub fn format(&self) -> i32 {
        unsafe { (self.format)(self.handle) }
    }

    /// 释放原生会话。
    pub fn close(&mut self) -> Result<()> {
        self.ensure_thread()?;
        self.release();
        Ok(())
    }

    /// 校验窗口线程。
    fn ensure_thread(&self) -> Result<()> {
        if thread::current().id() == self.owner {
            Ok(())
        } else {
            Err(WinError::WrongThread)
        }
    }

    /// 调用 `rndend` 并清空句柄。
    fn release(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.end)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

impl Drop for RenderSession {
    fn drop(&mut self) {
        self.release();
    }
}

/// 读取 DLL 导出并复制函数指针。
pub(crate) unsafe fn load_symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T> {
    // SAFETY: 调用方保证 T 与 DLL 导出签名一致。
    let symbol = unsafe { library.get::<T>(name) }?;
    Ok(*symbol)
}

#[cfg(test)]
mod tests {
    use super::Renderer;
    use crate::error::WinError;

    #[test]
    fn rejects_relative_dll_path() {
        let result = Renderer::load(std::path::Path::new("mirrorage-nvdec-bridge.dll"));
        assert!(matches!(result, Err(WinError::RelativePath(_))));
    }
}
