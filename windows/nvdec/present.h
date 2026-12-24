#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

// DXGI 1.3 提供帧延迟可等待对象（IDXGISwapChain2）。
#include <dxgi1_6.h>
#include "vsr.h"

#include <cstdint>

struct ID3D11Device;
struct ID3D11DeviceContext;
struct ID3D11Texture2D;
struct IDXGISwapChain1;
struct ID3D11RenderTargetView;
struct ID3D11VertexShader;
struct ID3D11PixelShader;
struct ID3D11SamplerState;
struct ID3D11ShaderResourceView;
struct ID3D11Buffer;
struct ID3D11InputLayout;

// 解码纹理布局，决定选用哪个像素着色器。
enum class NvSurface {
    nv12,  // 420 8bit，双平面 R8 / R8G8
    p010,  // 420 10bit，双平面 R16 / R16G16
    ayuv,  // 444 8bit，单平面 BGRA 排列
    y410,  // 444 10bit，单平面 R10G10B10A2（DRM 位序）
};

// 色彩转换参数，由调用方依据码流元数据填写。
struct NvColor {
    int sourceSpace = 1;
    float matrix[9];  // RGB = matrix * (Y, Cb, Cr) 的行主序矩阵
    float rangeMin;   // 有限范围时的黑电平（归一化），全范围取 0
    float rangeScale; // 有限范围时的缩放，全范围取 1
    bool p3ToSrgb = false;
    float chromaOffset = 0.0f;
    bool hlgToPq = false;
};

// 由色彩空间与范围给出转换参数。
NvColor nvdcolors(int space, bool fullRange) noexcept;

// 解码纹理的可呈现描述。
struct NvPresentSrc {
    ID3D11Texture2D* texture;
    uint32_t textureIndex; // 纹理数组元素索引
    int width;             // 有效画面宽
    int height;            // 有效画面高
    NvSurface surface;
    NvColor color;
};

// 持有窗口、交换链与着色资源。线程亲和：必须始终在同一线程使用。
class D3D11Presenter {
public:
    D3D11Presenter() = default;
    ~D3D11Presenter();
    D3D11Presenter(const D3D11Presenter&) = delete;
    D3D11Presenter& operator=(const D3D11Presenter&) = delete;

    // 用已有设备与窗口建立交换链与渲染资源。
    int nvpinit(ID3D11Device* device, ID3D11DeviceContext* context, HWND window) noexcept;

    // 在窗口大小变化后重建交换链缓冲。
    int nvpresize(UINT width, UINT height) noexcept;
    int nvphdr(int mode) noexcept;
    int nvphdrmeta(const DXGI_HDR_METADATA_HDR10* metadata) noexcept;

    // 直接采样解码纹理并呈现一帧。
    int nvppresent(const NvPresentSrc& source) noexcept;

    // 合成条带并呈现整帧。
    int nvpbat(const NvPresentSrc* sources, unsigned count) noexcept;

    // 仅为诊断：在Present前把当前后台缓冲写入BMP。
    int nvpdump(const char* path) noexcept;

    // 读取最近一次呈现的帧数统计。
    uint64_t nvdrawn() const noexcept { return drawn_; }

    // 返回交换链，供诊断回读使用。
    IDXGISwapChain1* nvdchain() const noexcept { return chain_; }

    // 设置是否等待垂直同步。关闭后帧率不受刷新率限制，用于延迟优先场景。
    void nvpvsync(bool enabled) noexcept { vsync_ = enabled; }
    void nvpvsr(bool enabled, unsigned fps) noexcept { if (!enabled || vsrFps_ != fps) vsr_.reset(); vsrEnabled_=enabled; vsrFps_=fps?fps:60; vsrLast_=E_PENDING; }
    void nvpstretch(bool enabled) noexcept { stretch_ = enabled; }

    // 释放全部呈现资源。
    void nvpstop() noexcept;

private:
    // 绘制一个画面条带。
    int nvpdraw(const NvPresentSrc& source, int fullWidth, int fullHeight, int top, bool clear) noexcept;
    int nvpformat(UINT width, UINT height, DXGI_FORMAT format) noexcept;
    int nvpcolorspace(int mode) noexcept;
    // 提交交换链缓冲。
    int nvpflip() noexcept;

    // 懒创建像素着色器、采样器与常量缓冲。
    int nvdshaders() noexcept;

    // 为解码纹理切片创建或复用SRV。
    int nvdsrvs(const NvPresentSrc& source, ID3D11ShaderResourceView** planars) noexcept;

    // 提交色彩常量与有效区域采样比例。
    void nvduniform(const NvColor& color, float uvX, float uvY) noexcept;


    ID3D11Device* device_ = nullptr;
    ID3D11DeviceContext* context_ = nullptr;
    HWND window_ = nullptr;
    IDXGISwapChain1* chain_ = nullptr;
    ID3D11RenderTargetView* target_ = nullptr;
    ID3D11VertexShader* vs_ = nullptr;
    ID3D11PixelShader* psNv12_ = nullptr;
    ID3D11PixelShader* psP010_ = nullptr;
    ID3D11PixelShader* psAyuv_ = nullptr;
    ID3D11PixelShader* psY410_ = nullptr;
    ID3D11SamplerState* sampler_ = nullptr;
    ID3D11Buffer* uniform_ = nullptr;
    ID3D11InputLayout* layout_ = nullptr;
    ID3D11Buffer* vertices_ = nullptr;

    // SRV缓存：按(纹理,切片,平面)复用，避免每帧新建视图。
    ID3D11ShaderResourceView* plane0_ = nullptr;
    ID3D11ShaderResourceView* plane1_ = nullptr;
    ID3D11Texture2D* srvTexture_ = nullptr;
    uint32_t srvIndex_ = 0;
    bool srvSplit_ = false;

    uint64_t drawn_ = 0;
    // 后台缓冲尺寸缓存，避免每帧查询渲染目标。
    UINT outWidth_ = 0;
    UINT outHeight_ = 0;
    // 是否等待垂直同步。
    bool vsync_ = true;
    bool stretch_ = false;
    bool vsrEnabled_ = false;
    UINT vsrFps_ = 60;
    HRESULT vsrLast_ = E_PENDING;
    D3D11Vsr vsr_;
    int hdrMode_ = 0;
    bool hdrMetadataValid_ = false;
    DXGI_HDR_METADATA_HDR10 hdrMetadata_{};
    // 画面比例缓存。
    float scaleX_ = 1.0f;
    float scaleY_ = 1.0f;
    int aspectW_ = 0;
    int aspectH_ = 0;
    bool aspectValid_ = false;
};
