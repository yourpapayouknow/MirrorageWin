#include "head.h"

namespace {

struct Stream {
    D3D11Decoder decoder;
    NvFrameSink frameSink = nullptr;
    void* frameUser = nullptr;
    int frames = 0;
};

// 统计帧描述并转交给调用方，不复制像素。
int countfrm(void* user, const AVFrame& frame) noexcept {
    auto& stream = *static_cast<Stream*>(user);
    ++stream.frames;
    if (stream.frameSink == nullptr) {
        return 0;
    }
    // D3D11 帧的 data[0] 是纹理指针，data[1] 是数组元素索引。
    NvFrameView view = {};
    view.texture = reinterpret_cast<ID3D11Texture2D*>(frame.data[0]);
    view.textureIndex = static_cast<uint32_t>(reinterpret_cast<uintptr_t>(frame.data[1]));
    view.width = frame.width;
    view.height = frame.height;
    view.format = frame.format;
    view.pts = frame.pts;
    return stream.frameSink(stream.frameUser, frame, view);
}

} // namespace

// 打开一个原生解码器，并把解码帧转交给调用方回调。
extern "C" __declspec(dllexport) Stream* nvdopen(int codec, int gpu, int clockRate,
                                                  const uint8_t* config, size_t size,
                                                  NvFrameSink sink, void* user) noexcept {
    if (codec != 0 && codec != 1) {
        return nullptr;
    }
    auto* stream = new (std::nothrow) Stream;
    if (stream == nullptr) {
        return nullptr;
    }
    stream->frameSink = sink;
    stream->frameUser = user;
    const int status = stream->decoder.nvdinit(codec == 0 ? NvCodec::hevc : NvCodec::avc,
                                               gpu, clockRate, config, size, countfrm, stream);
    if (status < 0) {
        delete stream;
        return nullptr;
    }
    return stream;
}

// 送入一个压缩访问单元，返回本次产出的硬件帧数。
extern "C" __declspec(dllexport) int nvdfeed(Stream* stream, const uint8_t* data, size_t size,
                                             int64_t pts, int flags) noexcept {
    if (stream == nullptr) {
        return AVERROR(EINVAL);
    }
    stream->frames = 0;
    if ((flags & 2) != 0) {
        stream->decoder.nvdreset();
    }
    const int status = data == nullptr ? stream->decoder.nvddrain() :
        stream->decoder.nvdpush(data, size, pts, (flags & 1) != 0);
    return status < 0 ? status : stream->frames;
}

// 返回帧池纹理数组，供上层建立采样视图。
extern "C" __declspec(dllexport) ID3D11Texture2D* nvdtexture(Stream* stream) noexcept {
    return stream == nullptr ? nullptr : stream->decoder.nvdtexture();
}

// 读取调用方上一次交付中返回的帧描述。
extern "C" __declspec(dllexport) void nvdinfo(const AVFrame* frame, NvFrameInfo* info) noexcept {
    if (frame == nullptr || info == nullptr) {
        return;
    }
    const auto* hardware = frame->hw_frames_ctx == nullptr
        ? nullptr
        : reinterpret_cast<const AVHWFramesContext*>(frame->hw_frames_ctx->data);
    info->width = frame->width;
    info->height = frame->height;
    info->format = frame->format;
    info->pts = frame->pts;
    info->hwDeviceType = hardware == nullptr || hardware->device_ctx == nullptr
        ? -1
        : static_cast<int>(hardware->device_ctx->type);
}

// 为回调内拿到的帧增加一个引用，供调用方在回调之后继续使用。
extern "C" __declspec(dllexport) AVFrame* nvdclone(const AVFrame* frame) noexcept {
    return frame == nullptr ? nullptr : av_frame_clone(frame);
}

// 释放 nvdclone 产生的引用。
extern "C" __declspec(dllexport) void nvdunref(AVFrame* frame) noexcept {
    av_frame_free(&frame);
}

// 释放解码器与设备引用。
extern "C" __declspec(dllexport) void nvdend(Stream* stream) noexcept {
    delete stream;
}

// 创建呈现会话，解码与上屏都在DLL内完成。
extern "C" __declspec(dllexport) RenderSession* rndopen(HWND window, int adapterIndex, int codec,
                                                        int clockRate, const uint8_t* config,
                                                        size_t size) noexcept {
    if (window == nullptr) {
        return nullptr;
    }
    auto* session = new (std::nothrow) RenderSession;
    if (session == nullptr) {
        return nullptr;
    }
    if (session->rndopen(window, adapterIndex, codec, clockRate, config, size) < 0) {
        delete session;
        return nullptr;
    }
    return session;
}

// GameStream access units are already Annex B or complete AV1 OBUs.
extern "C" __declspec(dllexport) RenderSession* rndgsopen(HWND window, int adapter, int codec,
                                                        int clock, const uint8_t* config, size_t size) noexcept {
    auto* session = new (std::nothrow) RenderSession;
    if (session && session->rndopen(window, adapter, codec, clock, config, size, 1, true) < 0) {
        delete session;
        return nullptr;
    }
    return session;
}
extern "C" __declspec(dllexport) int rndgspush(RenderSession* session, const uint8_t* data,
                                               size_t size, int64_t pts, int flags) noexcept {
    return session ? session->rndgspush(data,size,pts,(flags&1)!=0) : AVERROR(EINVAL);
}
extern "C" __declspec(dllexport) uint64_t rndgsdecoded(RenderSession* session) noexcept {
    return session ? session->rndgsdecoded() : 0;
}
extern "C" __declspec(dllexport) int rndhdr(RenderSession* session, int mode) noexcept {
    return session ? session->rndhdr(mode) : AVERROR(EINVAL);
}
extern "C" __declspec(dllexport) int rndhdrmeta(RenderSession* session,const DXGI_HDR_METADATA_HDR10* metadata) noexcept {
    return session ? session->rndhdrmeta(metadata) : AVERROR(EINVAL);
}

// 提交访问单元并返回呈现帧数。
extern "C" __declspec(dllexport) int rndpush(RenderSession* session, const uint8_t* data,
                                             size_t size, int64_t pts, int flags) noexcept {
    return session == nullptr ? AVERROR(EINVAL) :
        session->rndpush(data, size, pts, (flags & 1) != 0);
}

// 打开共享设备的多条带呈现会话。
extern "C" __declspec(dllexport) RenderSession* rndbopen(HWND window, int adapter, int codec,
                                                        int clock, const uint8_t* config,
                                                        size_t size, unsigned bands) noexcept {
    auto* session = new (std::nothrow) RenderSession;
    if (session != nullptr && session->rndopen(window, adapter, codec, clock, config, size, bands) < 0) {
        delete session;
        return nullptr;
    }
    return session;
}

// 提交条带与帧边界。
extern "C" __declspec(dllexport) int rndbpush(RenderSession* session, const uint8_t* data,
                                             size_t size, int64_t pts, int flags,
                                             unsigned band, int frameEnd) noexcept {
    return session == nullptr ? AVERROR(EINVAL) :
        session->rndbpush(data, size, pts, (flags & 1) != 0, band, frameEnd != 0);
}

// 结束输入并呈现剩余帧。
extern "C" __declspec(dllexport) int rnddrain(RenderSession* session) noexcept {
    return session == nullptr ? AVERROR(EINVAL) : session->rnddrain();
}

// 丢弃参考帧。
extern "C" __declspec(dllexport) void rndreset(RenderSession* session) noexcept {
    if (session != nullptr) {
        session->rndreset();
    }
}

// 窗口尺寸变化后重建交换链。
extern "C" __declspec(dllexport) int rndresize(RenderSession* session, unsigned width,
                                               unsigned height) noexcept {
    return session == nullptr ? AVERROR(EINVAL) : session->rndresize(width, height);
}

// 更新色彩空间与范围。
extern "C" __declspec(dllexport) void rndcolor(RenderSession* session, int space,
                                               int fullRange) noexcept {
    if (session != nullptr) {
        session->rndcolor(space, fullRange != 0);
    }
}

// 控制垂直同步。
extern "C" __declspec(dllexport) void rndvsync(RenderSession* session, int enabled) noexcept {
    if (session != nullptr) {
        session->rndvsync(enabled != 0);
    }
}

extern "C" __declspec(dllexport) void rndvsr(RenderSession* session, int enabled, unsigned fps) noexcept {
    if (session) session->rndvsr(enabled != 0,fps);
}

extern "C" __declspec(dllexport) void rndstretch(RenderSession* session, int enabled) noexcept {
    if (session) session->rndstretch(enabled != 0);
}

// 返回已呈现帧数。
extern "C" __declspec(dllexport) uint64_t rndpresented(RenderSession* session) noexcept {
    return session == nullptr ? 0 : session->rndpresented();
}

// 返回最近一帧的解码纹理格式。
extern "C" __declspec(dllexport) int rndformat(RenderSession* session) noexcept {
    return session == nullptr ? -1 : session->rndformat();
}

// 释放呈现会话。
extern "C" __declspec(dllexport) void rndend(RenderSession* session) noexcept {
    delete session;
}
