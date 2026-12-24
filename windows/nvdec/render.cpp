#include "head.h"

#include <d3dcompiler.h>

#pragma comment(lib, "d3dcompiler.lib")
#pragma comment(lib, "dxguid.lib")

// 会话内部状态：设备、解码器与呈现器共享同一个 D3D11 设备。
struct RenderSession::Impl {
    ID3D11Device* device = nullptr;
    ID3D11DeviceContext* context = nullptr;
    D3D11Decoder decoder;
    AVFrame* tracks[4]{};
    unsigned bands = 1;
    D3D11Presenter presenter;
    HWND window = nullptr;
    int colorSpace = 1;
    bool fullRange = false;
    uint64_t presented = 0;
    int lastFormat = -1;
    bool colorLogged = false;
    bool gameStream = false;
    int hdrMode = 0;
    uint64_t decoded = 0;
};

namespace {

// 按 DXGI 适配器序号创建设备，与解码探测路径保持一致。
int createDevice(int adapterIndex, ID3D11Device** device, ID3D11DeviceContext** context) {
    IDXGIFactory1* factory = nullptr;
    if (FAILED(CreateDXGIFactory1(__uuidof(IDXGIFactory1), reinterpret_cast<void**>(&factory)))) {
        return AVERROR_EXTERNAL;
    }
    IDXGIAdapter1* adapter = nullptr;
    const HRESULT enumerated = factory->EnumAdapters1(static_cast<UINT>(adapterIndex), &adapter);
    factory->Release();
    if (FAILED(enumerated)) {
        return AVERROR_EXTERNAL;
    }
    // 记录适配器身份，供核显/独显选择与 LUID 核验。
    DXGI_ADAPTER_DESC1 description = {};
    if (SUCCEEDED(adapter->GetDesc1(&description))) {
        std::fprintf(stderr, "adapter %d: vendor=0x%04x device=0x%04x luid=%08lx:%08lx flags=0x%x\n",
                     adapterIndex, description.VendorId, description.DeviceId,
                     static_cast<unsigned long>(description.AdapterLuid.HighPart),
                     static_cast<unsigned long>(description.AdapterLuid.LowPart),
                     description.Flags);
    }
    const UINT flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    // 不限定特性级别，由驱动选择，与已验证的探测路径保持一致。
    const HRESULT created = D3D11CreateDevice(adapter, D3D_DRIVER_TYPE_UNKNOWN, nullptr, flags,
                                              nullptr, 0, D3D11_SDK_VERSION, device, nullptr, context);
    adapter->Release();
    return FAILED(created) ? AVERROR_EXTERNAL : 0;
}

// 由DXGI纹理格式推断呈现用的表面类型。
bool surfaceOf(int dxgiFormat, NvSurface* out) {
    switch (static_cast<DXGI_FORMAT>(dxgiFormat)) {
        case DXGI_FORMAT_NV12: *out = NvSurface::nv12; return true;
        case DXGI_FORMAT_P010: *out = NvSurface::p010; return true;
        case DXGI_FORMAT_AYUV: *out = NvSurface::ayuv; return true;
        case DXGI_FORMAT_Y410: *out = NvSurface::y410; return true;
        default: return false;
    }
}

// 读取硬解纹理描述。
bool nvsrc(const AVFrame& frame, int space, bool fullRange, NvPresentSrc& source, int& format, int hdrMode) {
    auto* texture = reinterpret_cast<ID3D11Texture2D*>(frame.data[0]);
    if (texture == nullptr) {
        return false;
    }
    D3D11_TEXTURE2D_DESC desc{};
    texture->GetDesc(&desc);
    format = static_cast<int>(desc.Format);
    if (!surfaceOf(format, &source.surface)) {
        return false;
    }
    source.texture = texture;
    source.textureIndex = static_cast<uint32_t>(reinterpret_cast<uintptr_t>(frame.data[1]));
    source.width = frame.width;
    source.height = frame.height;
    // 跟随码流量程，保留显式全范围设置；仅转换采用 sRGB 曲线的 Display P3。
    source.color = nvdcolors(space, fullRange || frame.color_range == AVCOL_RANGE_JPEG);
    source.color.p3ToSrgb = frame.color_primaries == AVCOL_PRI_SMPTE432
        && frame.color_trc == AVCOL_TRC_IEC61966_2_1;
    if (hdrMode != 0) {
        // HDR10 is BT.2020 nonconstant-luminance YCbCr with PQ transfer.
        // Use exact 10-bit studio-swing luma/chroma scales for PQ, leaving the
        // established Apple SDR conversion untouched.
        if (source.surface != NvSurface::p010 && source.surface != NvSurface::y410) return false;
        // Some hosts fall back to PQ when HLG is requested. Use labelled frame metadata first.
        if (frame.color_trc != AVCOL_TRC_UNSPECIFIED && frame.color_trc != AVCOL_TRC_SMPTE2084 &&
            frame.color_trc != AVCOL_TRC_ARIB_STD_B67) return false;
        const bool full = fullRange || frame.color_range == AVCOL_RANGE_JPEG;
        source.color = nvdcolors(2, full);
        source.color.hlgToPq = frame.color_trc == AVCOL_TRC_ARIB_STD_B67 ||
            (frame.color_trc == AVCOL_TRC_UNSPECIFIED && hdrMode == 2);
        source.color.chromaOffset = 0.5f - 512.0f/1023.0f;
        if (!full) {
            source.color.rangeMin = -64.0f/876.0f;
            source.color.rangeScale = 1023.0f/876.0f;
            for (int row = 0; row < 3; ++row) {
                source.color.matrix[3*row+1] *= 1023.0f/896.0f;
                source.color.matrix[3*row+2] *= 1023.0f/896.0f;
            }
        }
    }
    return true;
}

} // namespace

// 释放会话资源。
RenderSession::~RenderSession() {
    rndstop();
}

// 释放解码器与呈现器，然后释放设备。
void RenderSession::rndstop() noexcept {
    if (impl_ == nullptr) {
        return;
    }
    for (unsigned i = 0; i < impl_->bands; ++i) {
        av_frame_free(&impl_->tracks[i]);
    }
    impl_->decoder.nvdstop();
    impl_->presenter.nvpstop();
    if (impl_->context != nullptr) {
        impl_->context->Release();
    }
    if (impl_->device != nullptr) {
        impl_->device->Release();
    }
    delete impl_;
    impl_ = nullptr;
}

// 建立设备、呈现器与解码器。
int RenderSession::rndopen(HWND window, int adapterIndex, int codec, int clockRate,
                           const uint8_t* config, size_t configSize, unsigned bands, bool gameStream) noexcept {
    if (window == nullptr || adapterIndex < 0 || clockRate <= 0 ||
        (!gameStream && configSize == 0) || (configSize && !config) || bands == 0 || bands > 4 ||
        codec < 0 || codec > (gameStream ? 2 : 1)) {
        return AVERROR(EINVAL);
    }
    rndstop();
    auto* impl = new (std::nothrow) Impl;
    if (impl == nullptr) {
        return AVERROR(ENOMEM);
    }
    impl_ = impl;
    impl->bands = bands;
    impl->gameStream = gameStream;
    impl->window = window;
    const int created = createDevice(adapterIndex, &impl->device, &impl->context);
    if (created < 0) {
        rndstop();
        return created;
    }
    // 分配条带纹理引用。
    for (unsigned i = 0; bands > 1 && i < bands; ++i) {
        impl->tracks[i] = av_frame_alloc();
        if (impl->tracks[i] == nullptr) {
            rndstop();
            return AVERROR(ENOMEM);
        }
    }
    const int status = impl->decoder.nvdinit(codec == 0 ? NvCodec::hevc : codec == 1 ? NvCodec::avc : NvCodec::av1,
                                             impl->device, impl->context, clockRate,
                                             config, configSize, &RenderSession::onframe, impl, gameStream);
    if (status < 0) {
        std::fprintf(stderr, "decoder init failed=%d (configSize=%zu)\n", status, configSize);
        rndstop();
        return status;
    }
    const int presented = impl->presenter.nvpinit(impl->device, impl->context, window);
    if (presented < 0) {
        std::fprintf(stderr, "presenter init failed=%d\n", presented);
        rndstop();
        return presented;
    }
    std::fprintf(stderr, "render session ready: adapter=%d codec=%d clock=%d bands=%u\n", adapterIndex, codec, clockRate, bands);
    return 0;
}

// 接收硬解纹理。
int RenderSession::onframe(void* user, const AVFrame& frame) noexcept {
    auto& impl = *static_cast<Impl*>(user);
    ++impl.decoded;
    if (!impl.colorLogged) {
        std::fprintf(stderr, "video color: primaries=%d transfer=%d matrix=%d range=%d\n",
                     frame.color_primaries, frame.color_trc, frame.colorspace, frame.color_range);
        impl.colorLogged = true;
    }
    if (impl.bands > 1) {
        const auto band = static_cast<unsigned>(frame.pts & 3);
        if (frame.pts == AV_NOPTS_VALUE || band >= impl.bands) {
            return AVERROR_INVALIDDATA;
        }
        auto* track = impl.tracks[band];
        av_frame_unref(track);
        const int stored = av_frame_ref(track, &frame);
        if (stored < 0 || (frame.pts & 4) == 0) {
            return stored;
        }
        NvPresentSrc sources[4]{};
        for (unsigned i = 0; i < impl.bands; ++i) {
            if (impl.tracks[i]->data[0] == nullptr) {
                return 0;
            }
            if (!nvsrc(*impl.tracks[i], impl.colorSpace, impl.fullRange, sources[i], impl.lastFormat, impl.hdrMode)) {
                return AVERROR(ENOSYS);
            }
        }
        const int status = impl.presenter.nvpbat(sources, impl.bands);
        if (status == 0) {
            if (impl.presented == 0) {
                std::fprintf(stderr, "first composite: width=%d heights=%d,%d,%d,%d\n",
                             sources[0].width, sources[0].height, sources[1].height,
                             sources[2].height, sources[3].height);
            }
            ++impl.presented;
        }
        return status;
    }
    NvPresentSrc source{};
    if (!nvsrc(frame, impl.colorSpace, impl.fullRange, source, impl.lastFormat, impl.hdrMode)) {
        return AVERROR(ENOSYS);
    }
    const auto before = impl.presenter.nvdrawn();
    const int status = impl.presenter.nvppresent(source);
    if (status == 0 && (!impl.gameStream || (IsWindowVisible(impl.window) && !IsIconic(impl.window) && impl.presenter.nvdrawn() > before))) {
        ++impl.presented;
    }
    return status;
}

// 提交访问单元并呈现。
int RenderSession::rndpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept {
    return rndbpush(data, size, pts, sync, 0, true);
}

// 解码并在帧边界呈现条带。
int RenderSession::rndbpush(const uint8_t* data, size_t size, int64_t pts, bool sync,
                            unsigned band, bool frameEnd) noexcept {
    if (impl_ == nullptr || band >= impl_->bands) {
        return AVERROR(EINVAL);
    }
    const uint64_t before = impl_->presented;
    if (impl_->bands > 1) {
        if (pts < 0 || pts > (INT64_MAX >> 3)) {
            return AVERROR(EINVAL);
        }
        pts = (pts << 3) | (frameEnd ? 4 : 0) | band;
    }
    const int status = impl_->decoder.nvdpush(data, size, pts, sync);
    return status < 0 ? status : static_cast<int>(impl_->presented - before);
}

int RenderSession::rndgspush(const uint8_t* data,size_t size,int64_t pts,bool sync) noexcept {
    if (!impl_ || !impl_->gameStream) return AVERROR(EINVAL);
    const auto before=impl_->presented;
    const int status=impl_->decoder.nvdrawpush(data,size,pts,sync);
    return status<0?status:static_cast<int>(impl_->presented-before);
}
uint64_t RenderSession::rndgsdecoded() const noexcept {
    return impl_ ? impl_->decoded : 0;
}
int RenderSession::rndhdr(int mode) noexcept {
    if (!impl_ || !impl_->gameStream) return AVERROR(EINVAL);
    if (mode < 0 || mode > 2) return AVERROR(EINVAL);
    const int status = impl_->presenter.nvphdr(mode ? 1 : 0);
    if (status >= 0) impl_->hdrMode = mode;
    return status;
}
int RenderSession::rndhdrmeta(const DXGI_HDR_METADATA_HDR10* metadata) noexcept {
    if (!impl_ || !impl_->gameStream) return AVERROR(EINVAL);
    return impl_->presenter.nvphdrmeta(metadata);
}

// 结束输入并呈现剩余帧。
int RenderSession::rnddrain() noexcept {
    if (impl_ == nullptr) {
        return AVERROR(EINVAL);
    }
    const uint64_t before = impl_->presented;
    const int status = impl_->decoder.nvddrain();
    return status < 0 ? status : static_cast<int>(impl_->presented - before);
}

// 丢弃参考帧。
void RenderSession::rndreset() noexcept {
    if (impl_ != nullptr) {
        for (unsigned i = 0; i < impl_->bands; ++i) {
            if (impl_->tracks[i] != nullptr) {
                av_frame_unref(impl_->tracks[i]);
            }
        }
        impl_->decoder.nvdreset();
    }
}

// 重建交换链缓冲。
int RenderSession::rndresize(unsigned width, unsigned height) noexcept {
    return impl_ == nullptr ? AVERROR(EINVAL) : impl_->presenter.nvpresize(width, height);
}

// 更新色彩参数。
void RenderSession::rndcolor(int space, bool fullRange) noexcept {
    if (impl_ != nullptr) {
        impl_->colorSpace = space;
        impl_->fullRange = fullRange;
    }
}

// 返回已呈现帧数。
uint64_t RenderSession::rndpresented() const noexcept {
    return impl_ == nullptr ? 0 : impl_->presented;
}

// 返回最近一帧的纹理格式。
int RenderSession::rndformat() const noexcept {
    return impl_ == nullptr ? -1 : impl_->lastFormat;
}

// 控制垂直同步。
// Only used when enhancement is explicitly requested on a multi-GPU system.
// Match the same DXGI adapter ordinal, device flags and driver extension as the actual session.
extern "C" __declspec(dllexport) int rndvsrprobe(int adapter, int w, int h, int fps, int tenBit, int hdr) noexcept {
    if(adapter<0||w<=0||h<=0||fps<=0) return 0;
    Microsoft::WRL::ComPtr<ID3D11Device> device; Microsoft::WRL::ComPtr<ID3D11DeviceContext> ctx;
    if(createDevice(adapter,&device,&ctx)<0) return 0;
    return D3D11Vsr::probe(device.Get(),ctx.Get(),static_cast<UINT>(w),static_cast<UINT>(h),static_cast<UINT>(fps),tenBit!=0,hdr!=0)==S_OK;
}

void RenderSession::rndvsr(bool enabled, unsigned fps) noexcept {
    if (impl_) impl_->presenter.nvpvsr(enabled,fps);
}

void RenderSession::rndstretch(bool enabled) noexcept {
    if (impl_) impl_->presenter.nvpstretch(enabled);
}

void RenderSession::rndvsync(bool enabled) noexcept {
    if (impl_ != nullptr) {
        impl_->presenter.nvpvsync(enabled);
    }
}
