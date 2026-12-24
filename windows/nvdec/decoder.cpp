#include "head.h"

namespace {

constexpr uint8_t startCode[] = {0, 0, 0, 1};
constexpr size_t packetLimit = std::numeric_limits<int>::max() - AV_INPUT_BUFFER_PADDING_SIZE;

// 选择 D3D11 硬件格式，并在协商点建立可采样的帧池。
AVPixelFormat d3d11fmt(AVCodecContext* context, const AVPixelFormat* formats) {
    for (const AVPixelFormat* candidate = formats; *candidate != AV_PIX_FMT_NONE; ++candidate) {
        if (*candidate != AV_PIX_FMT_D3D11) {
            continue;
        }
        auto* decoder = static_cast<D3D11Decoder*>(context->opaque);
        if (decoder == nullptr) {
            return *candidate;
        }
        if (!decoder->nvdpool(context, *candidate)) {
            return AV_PIX_FMT_NONE;
        }
        return *candidate;
    }
    return AV_PIX_FMT_NONE;
}

// 串行化 FFmpeg 对设备上下文的访问；lock_ctx 直接指向解码器的 SRWLOCK。
static void lockContext(void* context) noexcept {
    AcquireSRWLockExclusive(static_cast<SRWLOCK*>(context));
}

static void unlockContext(void* context) noexcept {
    ReleaseSRWLockExclusive(static_cast<SRWLOCK*>(context));
}

} // namespace


// get_format 回调所需的当前解码器。

// 释放当前解码会话。
D3D11Decoder::~D3D11Decoder() {
    nvdstop();
}

// 释放帧、包、设备与解码器。
void D3D11Decoder::nvdstop() noexcept {
    av_frame_free(&frame_);
    av_packet_free(&packet_);
    avcodec_free_context(&decoder_);
    av_buffer_unref(&deviceRef_);
    poolTexture_ = nullptr;
    sink_ = nullptr;
    user_ = nullptr;
}

// 按适配器序号创建D3D11设备。
static int createdevice(int gpu, ID3D11Device** device, ID3D11DeviceContext** context) noexcept {
    IDXGIFactory1* factory = nullptr;
    if (FAILED(CreateDXGIFactory1(__uuidof(IDXGIFactory1), reinterpret_cast<void**>(&factory)))) {
        return AVERROR_EXTERNAL;
    }
    IDXGIAdapter1* adapter = nullptr;
    const HRESULT enumerate = factory->EnumAdapters1(static_cast<UINT>(gpu), &adapter);
    factory->Release();
    if (FAILED(enumerate)) {
        return AVERROR_EXTERNAL;
    }
    // 记录适配器身份，供核显/独显选择与 LUID 核验。
    DXGI_ADAPTER_DESC1 description = {};
    if (SUCCEEDED(adapter->GetDesc1(&description))) {
        std::fprintf(stderr, "adapter %d: vendor=0x%04x device=0x%04x luid=%08lx:%08lx flags=0x%x\n",
                     gpu, description.VendorId, description.DeviceId,
                     static_cast<unsigned long>(description.AdapterLuid.HighPart),
                     static_cast<unsigned long>(description.AdapterLuid.LowPart),
                     description.Flags);
    }
    // BGRA 支持让硬解输出能直接采样；VIDEO_SUPPORT 是 D3D11VA 的必需标志。
    const UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    // 不限定特性级别，交由驱动选择，与已验证的探测路径保持一致。
    const HRESULT result = D3D11CreateDevice(adapter, D3D_DRIVER_TYPE_UNKNOWN, nullptr, flags,
                                             nullptr, 0, D3D11_SDK_VERSION, device, nullptr, context);
    adapter->Release();
    return FAILED(result) ? AVERROR_EXTERNAL : 0;
}

// 建立D3D11VA设备上下文。
int D3D11Decoder::nvdsetup(ID3D11Device* device, ID3D11DeviceContext* context) noexcept {
    deviceRef_ = av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_D3D11VA);
    if (deviceRef_ == nullptr) {
        return AVERROR(ENOMEM);
    }
    auto* deviceContext = reinterpret_cast<AVHWDeviceContext*>(deviceRef_->data);
    auto* hardware = reinterpret_cast<AVD3D11VADeviceContext*>(deviceContext->hwctx);
    // FFmpeg 接管引用，先增加计数。
    device->AddRef();
    context->AddRef();
    hardware->device = device;
    hardware->device_context = context;
    // 多线程解码期间需要串行化对设备上下文的访问。
    hardware->lock = lockContext;
    hardware->unlock = unlockContext;
    hardware->lock_ctx = &lock_;
    const int status = av_hwdevice_ctx_init(deviceRef_);
    if (status < 0) {
        av_buffer_unref(&deviceRef_);
        return status;
    }
    return 0;
}

// 按适配器序号创建设备并初始化。
int D3D11Decoder::nvdinit(NvCodec codec, int gpu, int clockRate, const uint8_t* config,
                          size_t configSize, NvSink sink, void* user) noexcept {
    if (gpu < 0) {
        return AVERROR(EINVAL);
    }
    ID3D11Device* device = nullptr;
    ID3D11DeviceContext* context = nullptr;
    const int created = createdevice(gpu, &device, &context);
    if (created < 0) {
        return created;
    }
    const int status = nvdinit(codec, device, context, clockRate, config, configSize, sink, user);
    device->Release();
    context->Release();
    return status;
}

// 使用调用方设备初始化解码器。
int D3D11Decoder::nvdinit(NvCodec codec, ID3D11Device* device, ID3D11DeviceContext* context,
                          int clockRate, const uint8_t* config, size_t configSize,
                          NvSink sink, void* user, bool gameStream) noexcept {
    if (device == nullptr || context == nullptr || clockRate <= 0 || sink == nullptr ||
        (!gameStream && configSize == 0) || (configSize != 0 && config == nullptr) || configSize > packetLimit) {
        return AVERROR(EINVAL);
    }
    // avcodec_find_decoder(AV_CODEC_ID_AV1) prefers libdav1d when the static
    // software decoder is present; this bridge must select native AV1 D3D11VA.
    const AVCodec* implementation = codec == NvCodec::av1
        ? avcodec_find_decoder_by_name("av1")
        : avcodec_find_decoder(codec == NvCodec::hevc ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264);
    if (implementation == nullptr) {
        return AVERROR_DECODER_NOT_FOUND;
    }
    nvdstop();
    const int deviceStatus = nvdsetup(device, context);
    if (deviceStatus < 0) {
        return deviceStatus;
    }
    decoder_ = avcodec_alloc_context3(implementation);
    packet_ = av_packet_alloc();
    frame_ = av_frame_alloc();
    if (decoder_ == nullptr || packet_ == nullptr || frame_ == nullptr) {
        nvdstop();
        return AVERROR(ENOMEM);
    }
    if (configSize) {
        decoder_->extradata = static_cast<uint8_t*>(av_mallocz(configSize + AV_INPUT_BUFFER_PADDING_SIZE));
        if (decoder_->extradata == nullptr) {
            nvdstop();
            return AVERROR(ENOMEM);
        }
        std::memcpy(decoder_->extradata, config, configSize);
        decoder_->extradata_size = static_cast<int>(configSize);
    }
    if (gameStream) decoder_->flags |= AV_CODEC_FLAG_LOW_DELAY;
    decoder_->pkt_timebase = {1, clockRate};
    decoder_->thread_count = 1;
    decoder_->get_format = d3d11fmt;
    // 由 FFmpeg 依据设备上下文自动建立帧池，get_format 内记录。
    decoder_->hw_device_ctx = av_buffer_ref(deviceRef_);
    decoder_->opaque = this;
    const int status = avcodec_open2(decoder_, implementation, nullptr);
    if (status < 0) {
        nvdstop();
        return status;
    }
    sink_ = sink;
    user_ = user;
    return 0;
}

// 记录协商出的帧池纹理数组；绑定标志沿用驱动报告的默认值。
bool D3D11Decoder::nvdpool(AVCodecContext* context, int format) noexcept {
    const AVPixelFormat hardwareFormat = static_cast<AVPixelFormat>(format);
    av_buffer_unref(&context->hw_frames_ctx);
    const int status = avcodec_get_hw_frames_parameters(context, deviceRef_, hardwareFormat,
                                                        &context->hw_frames_ctx);
    if (status < 0) {
        std::fprintf(stderr, "get_hw_frames_parameters failed=%d\n", status);
        return false;
    }
    // 按协商结果初始化帧池，创建解码与采样共用的纹理数组。
    const int initStatus = av_hwframe_ctx_init(context->hw_frames_ctx);
    if (initStatus < 0) {
        std::fprintf(stderr, "hwframe_ctx_init failed=%d\n", initStatus);
        av_buffer_unref(&context->hw_frames_ctx);
        return false;
    }
    auto* framesContext = reinterpret_cast<AVHWFramesContext*>(context->hw_frames_ctx->data);
    auto* framesHardware = reinterpret_cast<AVD3D11VAFramesContext*>(framesContext->hwctx);
    // 默认绑定已包含 SHADER_RESOURCE，额外追加会与驱动的解码绑定冲突。
    std::fprintf(stderr, "pool: sw=%d w=%d h=%d initial=%d bind=0x%x\n", framesContext->sw_format,
                 framesContext->width, framesContext->height, framesContext->initial_pool_size,
                 framesHardware->BindFlags);
    return true;
}

// 复制压缩数据并将NAL长度前缀转换为Annex B起始码。
int D3D11Decoder::nvdpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept {
    if (decoder_ == nullptr || data == nullptr || size <= sizeof(startCode) || size > packetLimit) {
        return AVERROR(EINVAL);
    }
    int status = av_new_packet(packet_, static_cast<int>(size));
    if (status < 0) {
        return status;
    }
    size_t offset = 0;
    while (offset < size) {
        const size_t remaining = size - offset;
        if (remaining <= sizeof(startCode)) {
            av_packet_unref(packet_);
            return AVERROR_INVALIDDATA;
        }
        const uint8_t* prefix = data + offset;
        const uint32_t length = (uint32_t{prefix[0]} << 24) | (uint32_t{prefix[1]} << 16) |
                                (uint32_t{prefix[2]} << 8) | prefix[3];
        if (length == 0 || length > remaining - sizeof(startCode)) {
            av_packet_unref(packet_);
            return AVERROR_INVALIDDATA;
        }
        std::memcpy(packet_->data + offset, startCode, sizeof(startCode));
        offset += sizeof(startCode);
        std::memcpy(packet_->data + offset, data + offset, length);
        offset += length;
    }
    packet_->pts = pts;
    packet_->flags = sync ? AV_PKT_FLAG_KEY : 0;
    status = nvdsend(packet_);
    av_packet_unref(packet_);
    return status;
}

int D3D11Decoder::nvdrawpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept {
    if (decoder_ == nullptr || data == nullptr || size == 0 || size > packetLimit) return AVERROR(EINVAL);
    int status = av_new_packet(packet_, static_cast<int>(size));
    if (status < 0) return status;
    std::memcpy(packet_->data, data, size);
    packet_->pts = pts;
    packet_->flags = sync ? AV_PKT_FLAG_KEY : 0;
    status = nvdsend(packet_);
    av_packet_unref(packet_);
    return status;
}

// 交付直接引用的D3D11纹理帧并及时释放解码表面。
int D3D11Decoder::nvdsend(const AVPacket* packet) noexcept {
    int status = avcodec_send_packet(decoder_, packet);
    if (status < 0) {
        std::fprintf(stderr, "send_packet failed=%d\n", status);
        return status;
    }
    while ((status = avcodec_receive_frame(decoder_, frame_)) >= 0) {
        const bool hardware = frame_->format == AV_PIX_FMT_D3D11 && frame_->data[0] != nullptr;
        if (!hardware) {
            std::fprintf(stderr, "unexpected frame format=%d data0=%p\n",
                         frame_->format, frame_->data[0]);
        } else {
            // data[1] 是纹理数组中的元素索引。
            lastIndex_ = static_cast<uint32_t>(reinterpret_cast<uintptr_t>(frame_->data[1]));
        }
        status = hardware ? sink_(user_, *frame_) : AVERROR(ENOSYS);
        av_frame_unref(frame_);
        if (status < 0) {
            return status;
        }
    }
    return status == AVERROR(EAGAIN) || status == AVERROR_EOF ? 0 : status;
}

// 结束输入后交付缓存的最后几帧。
int D3D11Decoder::nvddrain() noexcept {
    return decoder_ == nullptr ? AVERROR(EINVAL) : nvdsend(nullptr);
}

// 复用当前设备并清除旧画面引用。
void D3D11Decoder::nvdreset() noexcept {
    if (decoder_ != nullptr) {
        avcodec_flush_buffers(decoder_);
    }
}
