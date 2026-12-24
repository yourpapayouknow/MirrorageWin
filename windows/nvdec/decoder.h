#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <cstddef>
#include <cstdint>

struct AVCodecContext;
struct AVFrame;
struct AVPacket;
struct AVBufferRef;
struct ID3D11Device;
struct ID3D11DeviceContext;
struct ID3D11Texture2D;

enum class NvCodec { hevc, avc, av1 };

// 接收借用的硬件帧。帧仅在回调期间有效。
using NvSink = int (*)(void*, const AVFrame&) noexcept;

// 回调帧的纹理视图描述，供上层在回调内采样。
// 纹理数组的元素索引即 textureIndex。
struct NvFrameView {
    ID3D11Texture2D* texture;
    uint32_t textureIndex;
    int width;
    int height;
    int format;
    int64_t pts;
};

// 由调用方实现，在解码器线程内同步接收借用帧。
using NvFrameSink = int (*)(void* user, const AVFrame& frame, const NvFrameView& view) noexcept;

// 回调携带的帧描述，供上层在回调内使用而不复制像素。
struct NvFrameInfo {
    int width;
    int height;
    int format;
    int64_t pts;
    int hwDeviceType;
};

// 由会话线程独占使用。输出回调不可重入解码器。
class D3D11Decoder {
public:
    D3D11Decoder() = default;
    ~D3D11Decoder();
    D3D11Decoder(const D3D11Decoder&) = delete;
    D3D11Decoder& operator=(const D3D11Decoder&) = delete;

    // 通过选定的D3D11设备打开解码器并载入Annex B参数集。
    int nvdinit(NvCodec codec, int gpu, int clockRate, const uint8_t* config,
                size_t configSize, NvSink sink, void* user) noexcept;

    // 使用调用方提供的D3D11设备与上下文打开解码器。
    int nvdinit(NvCodec codec, ID3D11Device* device, ID3D11DeviceContext* context,
                int clockRate, const uint8_t* config, size_t configSize,
                NvSink sink, void* user, bool gameStream = false) noexcept;

    // 接收Mirrorage的四字节大端长度前缀访问单元。
    int nvdpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept;
    // GameStream uses Annex B H26x or complete AV1 OBU, not length prefixes.
    int nvdrawpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept;

    // 取出流结束时延迟输出的帧。
    int nvddrain() noexcept;

    // 在媒体不连续时丢弃参考帧，保留设备和解码配置。
    void nvdreset() noexcept;

    // 结束会话并释放设备引用。
    void nvdstop() noexcept;

    // 返回解码器帧池的纹理数组，供上层建立采样视图。
    ID3D11Texture2D* nvdtexture() const noexcept { return poolTexture_; }

    // 返回最近一帧的纹理数组元素索引。
    uint32_t nvdindex() const noexcept { return lastIndex_; }

    // 在 get_format 内建立可采样的帧池。
    bool nvdpool(AVCodecContext* context, int format) noexcept;

private:
    // 提交一个包并同步交付可用硬件帧。
    int nvdsend(const AVPacket* packet) noexcept;

    // 建立设备上下文。
    int nvdsetup(ID3D11Device* device, ID3D11DeviceContext* context) noexcept;

    AVCodecContext* decoder_ = nullptr;
    AVPacket* packet_ = nullptr;
    AVFrame* frame_ = nullptr;
    AVBufferRef* deviceRef_ = nullptr;
    NvSink sink_ = nullptr;
    void* user_ = nullptr;
    ID3D11Texture2D* poolTexture_ = nullptr;
    uint32_t lastIndex_ = 0;
    SRWLOCK lock_ = SRWLOCK_INIT;
};
