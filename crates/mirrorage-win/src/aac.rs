//! FFmpeg AAC-ELD 解码。

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{copy_nonoverlapping, null, null_mut};
use std::slice;

use libloading::{Library, os::windows::Library as WinLibrary};
use mirrorage_media::audio::{AUDIO_CHANNELS, AUDIO_CONFIG, AUDIO_FRAMES, AUDIO_RATE};

use crate::error::{Result, WinError};
use crate::nvdec::load_symbol;

const AV_SAMPLE_FMT_FLTP: i32 = 8;
const AV_PKT_DATA_NEW_EXTRADATA: i32 = 1;
const AVERROR_EAGAIN: i32 = -11;

/// libavcodec 63 的 AVPacket 前缀。
#[repr(C)]
struct Packet {
    buf: *mut c_void,
    pts: i64,
    dts: i64,
    data: *mut u8,
}

/// libavutil 61 的 AVFrame 前缀。
#[repr(C)]
struct Frame {
    data: [*const u8; 8],
    linesize: [i32; 8],
    extended_data: *mut *mut u8,
    width: i32,
    height: i32,
    nb_samples: i32,
    format: i32,
}

type Free<T> = unsafe extern "C" fn(*mut *mut T);

/// 已打开的音频解码器。
pub(crate) struct AacDecoder {
    ctx: *mut c_void,
    packet: *mut Packet,
    frame: *mut Frame,
    config_pending: bool,
    new_packet: unsafe extern "C" fn(*mut Packet, i32) -> i32,
    side_data: unsafe extern "C" fn(*mut Packet, i32, usize) -> *mut u8,
    unref: unsafe extern "C" fn(*mut Packet),
    send: unsafe extern "C" fn(*mut c_void, *const Packet) -> i32,
    receive: unsafe extern "C" fn(*mut c_void, *mut Frame) -> i32,
    flush: unsafe extern "C" fn(*mut c_void),
    free_ctx: Free<c_void>,
    free_packet: Free<Packet>,
    free_frame: Free<Frame>,
    _codec: Library,
    _util: Library,
}

impl AacDecoder {
    /// 加载并打开 AAC 解码器。
    pub(crate) fn opn(bridge: &Path) -> Result<Self> {
        if !bridge.is_absolute() {
            return Err(WinError::RelativePath(bridge.to_path_buf()));
        }
        let _bridge = unsafe { Library::new(bridge) }?;
        let codec = Library::from(WinLibrary::open_already_loaded("avcodec-63.dll")?);
        let util = Library::from(WinLibrary::open_already_loaded("avutil-61.dll")?);
        unsafe {
            let codec_ver: unsafe extern "C" fn() -> u32 =
                load_symbol(&codec, b"avcodec_version\0")?;
            let util_ver: unsafe extern "C" fn() -> u32 = load_symbol(&util, b"avutil_version\0")?;
            if codec_ver() >> 16 != 63 || util_ver() >> 16 != 61 {
                return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "FFmpeg 音频 ABI 不匹配",
                    "FFmpeg audio ABI mismatch",
                )));
            }
            let dec_find: unsafe extern "C" fn(*const i8) -> *const c_void =
                load_symbol(&codec, b"avcodec_find_decoder_by_name\0")?;
            let decoder = dec_find(c"aac".as_ptr());
            if decoder.is_null() {
                return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "FFmpeg 构建缺少 AAC 解码器",
                    "FFmpeg build lacks an AAC decoder",
                )));
            }
            let ctx_alloc: unsafe extern "C" fn(*const c_void) -> *mut c_void =
                load_symbol(&codec, b"avcodec_alloc_context3\0")?;
            let pkt_alloc: unsafe extern "C" fn() -> *mut Packet =
                load_symbol(&codec, b"av_packet_alloc\0")?;
            let frm_alloc: unsafe extern "C" fn() -> *mut Frame =
                load_symbol(&util, b"av_frame_alloc\0")?;
            let ctx_open: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> i32 =
                load_symbol(&codec, b"avcodec_open2\0")?;
            let set_opt: unsafe extern "C" fn(*mut c_void, *const i8, i64, i32) -> i32 =
                load_symbol(&util, b"av_opt_set_int\0")?;
            let mut result = Self {
                ctx: null_mut(),
                packet: null_mut(),
                frame: null_mut(),
                config_pending: true,
                new_packet: load_symbol(&codec, b"av_new_packet\0")?,
                side_data: load_symbol(&codec, b"av_packet_new_side_data\0")?,
                unref: load_symbol(&codec, b"av_packet_unref\0")?,
                send: load_symbol(&codec, b"avcodec_send_packet\0")?,
                receive: load_symbol(&codec, b"avcodec_receive_frame\0")?,
                flush: load_symbol(&codec, b"avcodec_flush_buffers\0")?,
                free_ctx: load_symbol(&codec, b"avcodec_free_context\0")?,
                free_packet: load_symbol(&codec, b"av_packet_free\0")?,
                free_frame: load_symbol(&util, b"av_frame_free\0")?,
                _codec: codec,
                _util: util,
            };
            result.ctx = ctx_alloc(decoder);
            result.packet = pkt_alloc();
            result.frame = frm_alloc();
            if result.ctx.is_null() || result.packet.is_null() || result.frame.is_null() {
                return Err(WinError::Audio(
                    mirrorage_core::locale::tr(
                        "分配解码器缓冲区失败",
                        "Failed to allocate decoder buffer",
                    )
                    .into(),
                ));
            }
            aac_chk(set_opt(
                result.ctx,
                c"ar".as_ptr(),
                i64::from(AUDIO_RATE),
                0,
            ))?;
            aac_chk(ctx_open(result.ctx, decoder, null_mut()))?;
            Ok(result)
        }
    }

    /// 清空跨帧解码状态。
    pub(crate) fn rst(&mut self) {
        unsafe { (self.flush)(self.ctx) };
        self.config_pending = true;
    }

    /// 解码并交错立体声样本。
    pub(crate) fn dcd(
        &mut self,
        data: &[u8],
        pcm: &mut [f32; AUDIO_FRAMES * AUDIO_CHANNELS],
    ) -> Result<bool> {
        let size = i32::try_from(data.len()).map_err(|_| {
            WinError::InvalidArgument(mirrorage_core::locale::tr(
                "音频包过大",
                "Audio packet too large",
            ))
        })?;
        if size == 0 {
            return Ok(false);
        }
        unsafe {
            (self.unref)(self.packet);
            aac_chk((self.new_packet)(self.packet, size))?;
            copy_nonoverlapping(data.as_ptr(), (*self.packet).data, data.len());
            if self.config_pending {
                let extra =
                    (self.side_data)(self.packet, AV_PKT_DATA_NEW_EXTRADATA, AUDIO_CONFIG.len());
                if extra.is_null() {
                    return Err(WinError::Audio(
                        mirrorage_core::locale::tr(
                            "分配音频配置失败",
                            "Failed to allocate audio configuration",
                        )
                        .into(),
                    ));
                }
                copy_nonoverlapping(AUDIO_CONFIG.as_ptr(), extra, AUDIO_CONFIG.len());
            }
            let sent = (self.send)(self.ctx, self.packet);
            (self.unref)(self.packet);
            aac_chk(sent)?;
            match (self.receive)(self.ctx, self.frame) {
                AVERROR_EAGAIN => return Ok(false),
                code => aac_chk(code)?,
            }
            self.config_pending = false;
            let frame = &*self.frame;
            if frame.nb_samples != AUDIO_FRAMES as i32
                || frame.format != AV_SAMPLE_FMT_FLTP
                || frame.linesize[0] < (AUDIO_FRAMES * size_of::<f32>()) as i32
                || frame.data[..AUDIO_CHANNELS].contains(&null())
            {
                return Err(WinError::InvalidArgument(mirrorage_core::locale::tr(
                    "AAC-ELD 输出格式异常",
                    "Unexpected AAC-ELD output format",
                )));
            }
            let left = slice::from_raw_parts(frame.data[0].cast::<f32>(), AUDIO_FRAMES);
            let right = slice::from_raw_parts(frame.data[1].cast::<f32>(), AUDIO_FRAMES);
            for ((left, right), sample) in left
                .iter()
                .zip(right)
                .zip(pcm.as_chunks_mut::<AUDIO_CHANNELS>().0)
            {
                *sample = [*left, *right];
            }
        }
        Ok(true)
    }
}

impl Drop for AacDecoder {
    /// 释放解码器缓冲区。
    fn drop(&mut self) {
        unsafe {
            (self.free_frame)(&mut self.frame);
            (self.free_packet)(&mut self.packet);
            (self.free_ctx)(&mut self.ctx);
        }
    }
}

/// 检查解码器返回码。
fn aac_chk(code: i32) -> Result<()> {
    if code < 0 {
        return Err(WinError::Audio(mirrorage_core::loc!(
            format,
            "AAC 解码失败: {code}",
            "AAC decode failed: {code}"
        )));
    }
    Ok(())
}
