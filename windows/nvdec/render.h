#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <dxgi1_5.h>

#include <cstddef>
#include <cstdint>

struct AVFrame;

// 呈现会话：在 DLL 内完成解码与上屏，像素不经过调用方。
// 所有函数必须在同一线程调用，且该线程负责窗口消息循环。
class RenderSession {
public:
    RenderSession() = default;
    ~RenderSession();
    RenderSession(const RenderSession&) = delete;
    RenderSession& operator=(const RenderSession&) = delete;

    // 创建 D3D11 设备、交换链与解码器。
    // adapterIndex 为 DXGI 适配器序号，codec 0=HEVC 1=H264。
    // config 为 Annex B 参数集，clockRate 为时间基分母。
    int rndopen(HWND window, int adapterIndex, int codec, int clockRate,
                const uint8_t* config, size_t configSize, unsigned bands = 1, bool gameStream = false) noexcept;

    // 提交一个条带访问单元。
    int rndbpush(const uint8_t* data, size_t size, int64_t pts, bool sync,
                 unsigned band, bool frameEnd) noexcept;

    // 提交一个四字节大端长度前缀的访问单元并呈现产出的帧。
    // 返回本次产出并呈现的帧数，负值为错误。
    int rndpush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept;
    int rndgspush(const uint8_t* data, size_t size, int64_t pts, bool sync) noexcept;
    int rndhdr(int mode) noexcept;
    int rndhdrmeta(const DXGI_HDR_METADATA_HDR10* metadata) noexcept;
    uint64_t rndgsdecoded() const noexcept;

    // 结束输入并呈现剩余帧。
    int rnddrain() noexcept;

    // 丢弃参考帧，保留设备与窗口。
    void rndreset() noexcept;

    // 窗口尺寸变化后重建交换链。
    int rndresize(unsigned width, unsigned height) noexcept;

    // 设置色彩空间与范围：space 0=BT.601 1=BT.709 2=BT.2020。
    void rndcolor(int space, bool fullRange) noexcept;

    // 释放全部 GPU 资源。
    void rndstop() noexcept;

    // 已呈现帧数。
    uint64_t rndpresented() const noexcept;

    // 最近一帧的解码纹理格式，用于诊断。
    int rndformat() const noexcept;

    // 是否启用垂直同步等待。
    void rndvsync(bool enabled) noexcept;
    void rndstretch(bool enabled) noexcept;
    void rndvsr(bool enabled, unsigned fps) noexcept;

private:
    // 解码回调：在回调内直接呈现该帧。
    static int onframe(void* user, const AVFrame& frame) noexcept;

    struct Impl;
    Impl* impl_ = nullptr;
};
