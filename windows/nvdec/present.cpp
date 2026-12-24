#include "head.h"

#include <d3dcompiler.h>

#pragma comment(lib, "d3dcompiler.lib")
#pragma comment(lib, "dxguid.lib")

namespace {

// 顶点着色器：位置取NDC，UV由NDC推导，避免额外顶点属性。
constexpr char vertexSrc[] = R"(
struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};
VSOut main(float4 p : POSITION) {
    VSOut o;
    o.pos = float4(p.xy, 0.0, 1.0);
    o.uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return o;
}
)";

// 公共常量：三行BT.709系数、范围归一化与有效区域比例。
// 以三个float4存放系数，避免float3x3在CBUFFER中的行列布局歧义。
constexpr char commonSrc[] = R"(
cbuffer Params : register(b0) {
    float4 kRowR;   // R 行: Y, Cb, Cr 的系数
    float4 kRowG;
    float4 kRowB;
    float4 kMisc;   // x=黑电平 y=缩放 zw=uv采样比例
};
SamplerState kSampler : register(s0);

// 将 Display P3 转换为 sRGB。
float3 p3rgb(float3 rgb) {
    float3 rgbLin = lerp(rgb / 12.92, pow((rgb + 0.055) / 1.055, 2.4), step(0.04045, rgb));
    float3 mapped = saturate(float3(
        dot(float3(1.22494018, -0.22494018, 0.0), rgbLin),
        dot(float3(-0.04205695, 1.04205695, 0.0), rgbLin),
        dot(float3(-0.01963755, -0.07863605, 1.09827360), rgbLin)
    ));
    return lerp(12.92 * mapped, 1.055 * pow(mapped, 1.0 / 2.4) - 0.055, step(0.0031308, mapped));
}

// ITU-R BT.2100 reference 1000-nit HLG display: inverse OETF, scene-to-display
// OOTF (BT.2020 luma, gamma 1.2), then ST 2084 for the Windows RGB PQ swapchain.
float3 hlgToDisplayPq(float3 v) {
    const float a = 0.17883277, b = 0.28466892, c = 0.55991073;
    float3 scene = lerp(v*v/3.0,(exp((v-c)/a)+b)/12.0,step(0.5,v));
    float ys = dot(scene,float3(0.2627,0.6780,0.0593));
    float3 n = pow(max(0.0,scene * pow(max(0.0,ys),0.2) * 0.1),2610.0/16384.0);
    return pow((3424.0/4096.0 + 2413.0/128.0*n)/(1.0+2392.0/128.0*n),2523.0/32.0);
}

// YUV 到 RGB 的统一转换。
float3 yuv2rgb(float3 yuv) {
    float3 n = float3(saturate(yuv.x * kMisc.y + kMisc.x), yuv.y + kRowG.w, yuv.z + kRowG.w);
    float3 rgb = saturate(float3(dot(kRowR.xyz, n), dot(kRowG.xyz, n), dot(kRowB.xyz, n)));
    [branch] if (kRowR.w > 0.5) {
        return p3rgb(rgb);
    }
    [branch] if (kRowB.w > 0.5) return hlgToDisplayPq(rgb);
    return rgb;
}
)";

// NV12：平面0为亮度 R8，平面1为色度 R8G8。
constexpr char nv12Src[] = R"(
Texture2D<float>  kLuma : register(t0);
Texture2D<float2> kChroma : register(t1);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_TARGET {
    float2 t = uv * kMisc.zw;
    float y = kLuma.SampleLevel(kSampler, t, 0);
    float2 c = kChroma.SampleLevel(kSampler, t, 0) - 0.5;
    return float4(yuv2rgb(float3(y, c)), 1.0);
}
)";

// P010：平面0为亮度 R16，平面1为色度 R16G16，均为10bit在16bit容器内。
constexpr char p010Src[] = R"(
Texture2D<float>  kLuma : register(t0);
Texture2D<float2> kChroma : register(t1);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_TARGET {
    float2 t = uv * kMisc.zw;
    // 采样结果为16bit归一化值；10bit数据左移6位存放，故还原为满量程比例需乘 65535/(64*1023)。
    const float scale = 65535.0 / (64.0 * 1023.0);
    float y = kLuma.SampleLevel(kSampler, t, 0) * scale;
    float2 c = kChroma.SampleLevel(kSampler, t, 0) * scale - 0.5;
    return float4(yuv2rgb(float3(y, c.xy)), 1.0);
}
)";

// Y410：以R10G10B10A2视图采样，DXGI规定通道为 r=V, g=Y, b=U。
constexpr char y410Src[] = R"(
Texture2D<float4> kPack : register(t0);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_TARGET {
    float4 p = kPack.SampleLevel(kSampler, uv * kMisc.zw, 0);
    // 采样结果为 r=U, g=Y, b=V（红蓝由V主导，实测确认）。
    float3 yuv = float3(p.g, p.r - 0.5, p.b - 0.5);
    return float4(yuv2rgb(yuv), 1.0);
}
)";

// AYUV：内存布局为 V,U,Y,X（与AV_PIX_FMT_VUYX一致），以R8G8B8A8视图采样得 V,U,Y,X。
constexpr char ayuvSrc[] = R"(
Texture2D<float4> kPack : register(t0);
float4 main(float4 pos : SV_POSITION, float2 uv : TEXCOORD0) : SV_TARGET {
    float4 p = kPack.SampleLevel(kSampler, uv * kMisc.zw, 0);
    float3 yuv = float3(p.b, p.g - 0.5, p.r - 0.5);
    return float4(yuv2rgb(yuv), 1.0);
}
)";

// 编译着色器源码，成功时返回代码块。
ID3DBlob* compile(const char* src, const char* profile) {
    ID3DBlob* blob = nullptr;
    ID3DBlob* error = nullptr;
    const HRESULT compiled = D3DCompile(src, std::strlen(src), nullptr, nullptr, nullptr, "main", profile,
                                        D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &blob, &error);
    if (FAILED(compiled)) {
        if (error != nullptr) {
            std::fprintf(stderr, "shader %s failed: %s\n", profile,
                         static_cast<const char*>(error->GetBufferPointer()));
            error->Release();
        }
        return nullptr;
    }
    return blob;
}

// 编译并创建像素着色器。
int buildps(ID3D11Device* device, const char* src, ID3D11PixelShader** shader) {
    ID3DBlob* blob = compile(src, "ps_5_0");
    if (blob == nullptr) { return AVERROR_EXTERNAL; }
    const HRESULT created = device->CreatePixelShader(blob->GetBufferPointer(), blob->GetBufferSize(),
                                                      nullptr, shader);
    blob->Release();
    return FAILED(created) ? AVERROR_EXTERNAL : 0;
}

// 拼接公共常量与具体着色器。
std::string join(const char* body) {
    return std::string(commonSrc) + body;
}

// 为解码纹理的指定数组切片创建平面SRV；plane 表示取双平面纹理中的哪个平面。
ID3D11ShaderResourceView* makesrv(ID3D11Device* device, ID3D11Texture2D* texture, UINT slice,
                                  DXGI_FORMAT format, UINT plane) {
    D3D11_SHADER_RESOURCE_VIEW_DESC desc{};
    desc.Format = format;
    desc.ViewDimension = D3D11_SRV_DIMENSION_TEXTURE2DARRAY;
    desc.Texture2DArray.MostDetailedMip = 0;
    desc.Texture2DArray.MipLevels = 1;
    // 双平面资源的子资源按平面分组：平面0占 [0, ArraySize)，平面1紧随其后。
    D3D11_TEXTURE2D_DESC texDesc{};
    texture->GetDesc(&texDesc);
    desc.Texture2DArray.FirstArraySlice = slice + (plane == 0 ? 0 : texDesc.ArraySize);
    desc.Texture2DArray.ArraySize = 1;
    ID3D11ShaderResourceView* view = nullptr;
    return SUCCEEDED(device->CreateShaderResourceView(texture, &desc, &view)) ? view : nullptr;
}

} // namespace


// 由色彩空间与范围生成YUV到RGB矩阵；色度以居中偏移(-0.5)形式输入。
NvColor nvdcolors(int space, bool fullRange) noexcept {
    NvColor color{};
    color.sourceSpace = space;
    // space: 0=BT.601, 1=BT.709, 2=BT.2020
    float kr = 0.2126f;
    float kb = 0.0722f;
    if (space == 0) {
        kr = 0.2990f;
        kb = 0.1140f;
    } else if (space == 2) {
        kr = 0.2627f;
        kb = 0.0593f;
    }
    const float kg = 1.0f - kr - kb;
    // RGB = M * (Y, Cb-0.5, Cr-0.5)，与输入通道顺序保持一致。
    const float rows[9] = {1.0f, 0.0f, 2.0f * (1.0f - kr),
                           1.0f, -2.0f * kb * (1.0f - kb) / kg, -2.0f * kr * (1.0f - kr) / kg,
                           1.0f, 2.0f * (1.0f - kb), 0.0f};
    for (int i = 0; i < 9; ++i) { color.matrix[i] = rows[i]; }
    if (fullRange) {
        color.rangeMin = 0.0f;
        color.rangeScale = 1.0f;
    } else {
        color.rangeMin = -16.0f / 219.0f;
        color.rangeScale = 255.0f / 219.0f;
    }
    return color;
}

// 释放呈现资源。
D3D11Presenter::~D3D11Presenter() {
    nvpstop();
}

// 释放全部GPU资源。
void D3D11Presenter::nvpstop() noexcept {
    vsr_.reset(); vsrEnabled_=false; vsrLast_=E_PENDING;
    if (plane0_ != nullptr) { plane0_->Release(); plane0_ = nullptr; }
    if (plane1_ != nullptr) { plane1_->Release(); plane1_ = nullptr; }
    srvTexture_ = nullptr;
    if (vertices_ != nullptr) { vertices_->Release(); vertices_ = nullptr; }
    if (layout_ != nullptr) { layout_->Release(); layout_ = nullptr; }
    if (uniform_ != nullptr) { uniform_->Release(); uniform_ = nullptr; }
    if (sampler_ != nullptr) { sampler_->Release(); sampler_ = nullptr; }
    if (psNv12_ != nullptr) { psNv12_->Release(); psNv12_ = nullptr; }
    if (psP010_ != nullptr) { psP010_->Release(); psP010_ = nullptr; }
    if (psAyuv_ != nullptr) { psAyuv_->Release(); psAyuv_ = nullptr; }
    if (psY410_ != nullptr) { psY410_->Release(); psY410_ = nullptr; }
    if (vs_ != nullptr) { vs_->Release(); vs_ = nullptr; }
    if (target_ != nullptr) { target_->Release(); target_ = nullptr; }
    if (chain_ != nullptr) { chain_->Release(); chain_ = nullptr; }
    device_ = nullptr;
    context_ = nullptr;
    window_ = nullptr;
    hdrMode_ = 0;
    hdrMetadataValid_ = false;
}

// 编译像素着色器与采样器。
int D3D11Presenter::nvdshaders() noexcept {
    if (psNv12_ != nullptr) {
        return 0;
    }
    ID3DBlob* blob = compile(vertexSrc, "vs_5_0");
    if (blob == nullptr) {
        return AVERROR_EXTERNAL;
    }
    if (FAILED(device_->CreateVertexShader(blob->GetBufferPointer(), blob->GetBufferSize(), nullptr, &vs_))) {
        blob->Release();
        return AVERROR_EXTERNAL;
    }
    D3D11_INPUT_ELEMENT_DESC elements[] = {
        {"POSITION", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 0, D3D11_INPUT_PER_VERTEX_DATA, 0},
    };
    const HRESULT layoutHr = device_->CreateInputLayout(elements, 1, blob->GetBufferPointer(),
                                                        blob->GetBufferSize(), &layout_);
    blob->Release();
    if (layout_ == nullptr) {
        std::fprintf(stderr, "CreateInputLayout hr=0x%08lX\n", static_cast<unsigned long>(layoutHr));
        return AVERROR_EXTERNAL;
    }

    // 覆盖整个NDC的单个大三角形。
    const float triangle[] = {-1.0f, -1.0f, 0.0f,
                              -1.0f, 3.0f, 0.0f,
                              3.0f, -1.0f, 0.0f};
    D3D11_BUFFER_DESC vertexBuffer{};
    vertexBuffer.ByteWidth = sizeof(triangle);
    vertexBuffer.Usage = D3D11_USAGE_IMMUTABLE;
    vertexBuffer.BindFlags = D3D11_BIND_VERTEX_BUFFER;
    D3D11_SUBRESOURCE_DATA vertexData{};
    vertexData.pSysMem = triangle;
    if (FAILED(device_->CreateBuffer(&vertexBuffer, &vertexData, &vertices_))) {
        return AVERROR_EXTERNAL;
    }

    const std::string nv12 = join(nv12Src);
    const std::string p010 = join(p010Src);
    const std::string ayuv = join(ayuvSrc);
    const std::string y410 = join(y410Src);
    if (buildps(device_, nv12.c_str(), &psNv12_) < 0 || buildps(device_, p010.c_str(), &psP010_) < 0 ||
        buildps(device_, ayuv.c_str(), &psAyuv_) < 0 || buildps(device_, y410.c_str(), &psY410_) < 0) {
        return AVERROR_EXTERNAL;
    }

    D3D11_SAMPLER_DESC samp{};
    samp.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR;
    samp.AddressU = D3D11_TEXTURE_ADDRESS_CLAMP;
    samp.AddressV = D3D11_TEXTURE_ADDRESS_CLAMP;
    samp.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    samp.ComparisonFunc = D3D11_COMPARISON_NEVER;
    samp.MaxLOD = D3D11_FLOAT32_MAX;
    if (FAILED(device_->CreateSamplerState(&samp, &sampler_))) {
        return AVERROR_EXTERNAL;
    }

    D3D11_BUFFER_DESC buffer{};
    buffer.ByteWidth = 64;  // 3x3 矩阵(48字节) + kRange + kScale
    buffer.Usage = D3D11_USAGE_DYNAMIC;
    buffer.BindFlags = D3D11_BIND_CONSTANT_BUFFER;
    buffer.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;
    return FAILED(device_->CreateBuffer(&buffer, nullptr, &uniform_)) ? AVERROR_EXTERNAL : 0;
}

// 建立交换链与渲染目标。
int D3D11Presenter::nvpinit(ID3D11Device* device, ID3D11DeviceContext* context, HWND window) noexcept {
    if (device == nullptr || context == nullptr || window == nullptr) {
        return AVERROR(EINVAL);
    }
    nvpstop();
    device_ = device;
    context_ = context;
    window_ = window;
    IDXGIDevice* dxgiDevice = nullptr;
    HRESULT hr = device->QueryInterface(__uuidof(IDXGIDevice), reinterpret_cast<void**>(&dxgiDevice));
    if (FAILED(hr)) {
        std::fprintf(stderr, "QueryInterface IDXGIDevice hr=0x%08lX\n", static_cast<unsigned long>(hr));
        return AVERROR_EXTERNAL;
    }
    IDXGIAdapter* adapter = nullptr;
    hr = dxgiDevice->GetAdapter(&adapter);
    IDXGIFactory2* factory = nullptr;
    if (SUCCEEDED(hr)) {
        hr = adapter->GetParent(__uuidof(IDXGIFactory2), reinterpret_cast<void**>(&factory));
    }
    if (adapter != nullptr) { adapter->Release(); }
    dxgiDevice->Release();
    if (factory == nullptr) {
        std::fprintf(stderr, "GetParent IDXGIFactory2 hr=0x%08lX\n", static_cast<unsigned long>(hr));
        return AVERROR_EXTERNAL;
    }

    RECT client{};
    GetClientRect(window, &client);
    const UINT width = static_cast<UINT>(client.right - client.left);
    const UINT height = static_cast<UINT>(client.bottom - client.top);

    DXGI_SWAP_CHAIN_DESC1 desc{};
    desc.Width = width == 0 ? 1 : width;
    desc.Height = height == 0 ? 1 : height;
    desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.SampleDesc.Count = 1;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.BufferCount = 2;
    desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
    desc.Scaling = DXGI_SCALING_STRETCH;
    desc.Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    const HRESULT created = factory->CreateSwapChainForHwnd(device, window, &desc, nullptr, nullptr, &chain_);
    factory->MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER);
    factory->Release();
    if (FAILED(created)) {
        std::fprintf(stderr, "swapchain failed hr=0x%08lX\n", static_cast<unsigned long>(created));
        chain_ = nullptr;
        return AVERROR_EXTERNAL;
    }
    IDXGISwapChain2* chain2 = nullptr;
    if (SUCCEEDED(chain_->QueryInterface(__uuidof(IDXGISwapChain2), reinterpret_cast<void**>(&chain2)))) {
        chain2->SetMaximumFrameLatency(1);
        chain2->Release();
    }
    const int shaderStatus = nvdshaders();
    if (shaderStatus < 0) {
        std::fprintf(stderr, "nvdshaders failed=%d\n", shaderStatus);
    }
    return shaderStatus;
}

// 窗口尺寸变化后重建缓冲。
int D3D11Presenter::nvpformat(UINT width, UINT height, DXGI_FORMAT format) noexcept {
    if (chain_ == nullptr || width == 0 || height == 0) {
        return AVERROR(EINVAL);
    }
    if (target_ != nullptr) {
        target_->Release();
        target_ = nullptr;
    }
    vsr_.reset(); vsrLast_=E_PENDING;
    // 尺寸缓存随缓冲重建失效。
    outWidth_ = 0;
    outHeight_ = 0;
    aspectValid_ = false;
    context_->OMSetRenderTargets(0, nullptr, nullptr);
    context_->Flush();
    if (FAILED(chain_->ResizeBuffers(0, width, height, format,
                                     DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT))) {
        return AVERROR_EXTERNAL;
    }
    return 0;
}

int D3D11Presenter::nvpcolorspace(int mode) noexcept {
    IDXGISwapChain3* sc3 = nullptr;
    if (FAILED(chain_->QueryInterface(IID_PPV_ARGS(&sc3)))) return AVERROR(ENOSYS);
    const auto space = mode == 1 ? DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 : DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
    UINT flags = 0;
    HRESULT status = sc3->CheckColorSpaceSupport(space, &flags);
    if (SUCCEEDED(status)) {
        status = (flags & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT) ? sc3->SetColorSpace1(space) : E_NOTIMPL;
    }
    sc3->Release();
    return SUCCEEDED(status) ? 0 : AVERROR(ENOSYS);
}

int D3D11Presenter::nvphdrmeta(const DXGI_HDR_METADATA_HDR10* metadata) noexcept {
    if (!chain_ || (metadata && hdrMode_ != 1)) return AVERROR(EINVAL);
    IDXGISwapChain4* sc4 = nullptr;
    if (FAILED(chain_->QueryInterface(IID_PPV_ARGS(&sc4)))) return AVERROR(ENOSYS);
    DXGI_HDR_METADATA_HDR10 copy{};
    if (metadata) copy = *metadata;
    const HRESULT status = sc4->SetHDRMetaData(metadata ? DXGI_HDR_METADATA_TYPE_HDR10 : DXGI_HDR_METADATA_TYPE_NONE,
        metadata ? sizeof(copy) : 0, metadata ? &copy : nullptr);
    sc4->Release();
    if (FAILED(status)) return AVERROR_EXTERNAL;
    hdrMetadataValid_ = metadata != nullptr;
    hdrMetadata_ = copy;
    return 0;
}

int D3D11Presenter::nvphdr(int mode) noexcept {
    if (!chain_ || (mode != 0 && mode != 1)) return AVERROR(EINVAL);
    if (mode == hdrMode_) return 0;
    if (mode == 1) {
        // Avoid tagging PQ video when the actual containing display is in SDR mode.
        IDXGIOutput* output = nullptr;
        IDXGIOutput6* hdrOutput = nullptr;
        DXGI_OUTPUT_DESC1 desc{};
        bool enabled = false;
        if (SUCCEEDED(chain_->GetContainingOutput(&output))) {
            if (SUCCEEDED(output->QueryInterface(IID_PPV_ARGS(&hdrOutput)))) {
                enabled = SUCCEEDED(hdrOutput->GetDesc1(&desc)) && desc.BitsPerColor >= 10 &&
                    desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                hdrOutput->Release();
            }
            output->Release();
        }
        if (!enabled) return AVERROR(ENOSYS);
    }
    DXGI_SWAP_CHAIN_DESC1 before{};
    if (FAILED(chain_->GetDesc1(&before))) return AVERROR_EXTERNAL;
    const auto nextFormat = mode == 1 ? DXGI_FORMAT_R10G10B10A2_UNORM : DXGI_FORMAT_B8G8R8A8_UNORM;
    const bool oldMetadataValid = hdrMetadataValid_;
    const auto oldMetadata = hdrMetadata_;
    if (mode == 0 && hdrMetadataValid_) nvphdrmeta(nullptr);
    int status = nvpformat(before.Width, before.Height, nextFormat);
    if (status >= 0) status = nvpcolorspace(mode);
    if (status < 0) {
        nvpformat(before.Width, before.Height, before.Format);
        nvpcolorspace(hdrMode_);
        if (oldMetadataValid) nvphdrmeta(&oldMetadata);
        return status;
    }
    hdrMode_ = mode;
    return 0;
}

int D3D11Presenter::nvpresize(UINT width, UINT height) noexcept {
    const int status = nvpformat(width,height,DXGI_FORMAT_UNKNOWN);
    if (status < 0 || hdrMode_ == 0) return status; // legacy SDR path unchanged
    const int colors = nvpcolorspace(hdrMode_);
    if (colors < 0) return colors;
    if (hdrMetadataValid_) return nvphdrmeta(&hdrMetadata_);
    return 0;
}

// 写入本帧常量：色彩矩阵、范围归一化与有效区域采样比例。
void D3D11Presenter::nvduniform(const NvColor& color, float uvX, float uvY) noexcept {
    D3D11_MAPPED_SUBRESOURCE map{};
    if (FAILED(context_->Map(uniform_, 0, D3D11_MAP_WRITE_DISCARD, 0, &map))) {
        return;
    }
    auto* data = static_cast<float*>(map.pData);
    std::memset(data, 0, 64);
    // 三行系数各占一个float4，行主序直接写入，无布局歧义。
    for (int row = 0; row < 3; ++row) {
        for (int col = 0; col < 3; ++col) {
            data[row * 4 + col] = color.matrix[row * 3 + col];
        }
    }
    data[12] = color.rangeMin;
    data[13] = color.rangeScale;
    data[14] = uvX;
    data[15] = uvY;
    data[3] = color.p3ToSrgb ? 1.0f : 0.0f;
    data[7] = color.chromaOffset;
    data[11] = color.hlgToPq ? 1.0f : 0.0f;
    context_->Unmap(uniform_, 0);
}

// 诊断用：在Present之前回读后台缓冲，避免Flip模型交换后取到空缓冲。
int D3D11Presenter::nvpdump(const char* path) noexcept {
    if (chain_ == nullptr || path == nullptr) {
        return AVERROR(EINVAL);
    }
    ID3D11Texture2D* back = nullptr;
    if (FAILED(chain_->GetBuffer(0, __uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&back)))) {
        return AVERROR_EXTERNAL;
    }
    D3D11_TEXTURE2D_DESC desc{};
    back->GetDesc(&desc);
    D3D11_TEXTURE2D_DESC staging = desc;
    staging.Usage = D3D11_USAGE_STAGING;
    staging.BindFlags = 0;
    staging.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
    staging.MiscFlags = 0;
    ID3D11Texture2D* copy = nullptr;
    int result = AVERROR_EXTERNAL;
    if (SUCCEEDED(device_->CreateTexture2D(&staging, nullptr, &copy))) {
        context_->CopyResource(copy, back);
        D3D11_MAPPED_SUBRESOURCE map{};
        if (SUCCEEDED(context_->Map(copy, 0, D3D11_MAP_READ, 0, &map))) {
            const UINT width = desc.Width;
            const UINT height = desc.Height;
            const UINT rowBytes = width * 4;
            const UINT imageBytes = rowBytes * height;
            const UINT fileSize = 54 + imageBytes;
            FILE* file = nullptr;
            if (fopen_s(&file, path, "wb") == 0 && file != nullptr) {
                uint8_t header[54] = {0};
                header[0] = 'B';
                header[1] = 'M';
                std::memcpy(header + 2, &fileSize, 4);
                const uint32_t offset = 54;
                std::memcpy(header + 10, &offset, 4);
                const uint32_t infoSize = 40;
                std::memcpy(header + 14, &infoSize, 4);
                const int32_t w = static_cast<int32_t>(width);
                const int32_t h = -static_cast<int32_t>(height);  // 负值表示自上而下
                std::memcpy(header + 18, &w, 4);
                std::memcpy(header + 22, &h, 4);
                const uint16_t planes = 1;
                const uint16_t bits = 32;
                std::memcpy(header + 26, &planes, 2);
                std::memcpy(header + 28, &bits, 2);
                fwrite(header, 1, 54, file);
                fwrite(map.pData, 1, rowBytes * height, file);
                fclose(file);
                result = 0;
            }
            context_->Unmap(copy, 0);
        }
        copy->Release();
    }
    back->Release();
    return result;
}

// 直接采样解码纹理并呈现。
int D3D11Presenter::nvppresent(const NvPresentSrc& source) noexcept {
    // Only GameStream requests VSR. Preserve the original rendering path exactly when off.
    if (vsrEnabled_ && device_ && context_ && chain_ && source.texture && source.width>0 && source.height>0) {
        HRESULT hr=DXGI_ERROR_UNSUPPORTED;
        const bool full=source.color.rangeMin==0.0f;
        if ((source.surface==NvSurface::nv12 || source.surface==NvSurface::p010) &&
            !source.color.hlgToPq && !source.color.p3ToSrgb && !(hdrMode_ && full)) {
            Microsoft::WRL::ComPtr<ID3D11Texture2D> back;
            hr=chain_->GetBuffer(0,IID_PPV_ARGS(&back));
            if (SUCCEEDED(hr)) {
                D3D11_TEXTURE2D_DESC d{}; back->GetDesc(&d);
                LONG w=static_cast<LONG>(d.Width), h=static_cast<LONG>(d.Height);
                if (!stretch_) {
                    if (int64_t(w)*source.height>int64_t(h)*source.width) w=MulDiv(h,source.width,source.height);
                    else h=MulDiv(w,source.height,source.width);
                }
                const LONG l=(static_cast<LONG>(d.Width)-w)/2,t=(static_cast<LONG>(d.Height)-h)/2;
                const RECT rect{l,t,l+w,t+h};
                auto in=full?DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709:DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
                if (source.color.sourceSpace==0) in=full?DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601:DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601;
                if (source.color.sourceSpace==2) in=full?DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020:DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020;
                if (hdrMode_) in=DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020;
                const auto out=hdrMode_?DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020:DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
                hr=vsr_.blit(device_,context_,source.texture,source.textureIndex,source.width,source.height,back.Get(),rect,in,out,vsrFps_);
            }
        }
        if (vsrLast_!=hr) {
            std::fprintf(stderr,"MRG_SUNSHINE_VSR status=%s hr=0x%08lx vendor=0x%04x\n",
                hr==S_OK?"driver-blit":hr==S_FALSE?"no-upscale":"fallback",static_cast<unsigned long>(hr),vsr_.vendor());
            vsrLast_=hr;
        }
        if (hr==S_OK) return nvpflip();
    }
    const int drawn = nvpdraw(source, source.width, source.height, 0, false);
    return drawn < 0 ? drawn : nvpflip();
}

// 合成条带并呈现整帧。
int D3D11Presenter::nvpbat(const NvPresentSrc* sources, unsigned count) noexcept {
    int totalHeight = 0;
    for (unsigned i = 0; i < count; ++i) {
        totalHeight += sources[i].height;
    }
    int top = 0;
    for (unsigned i = 0; i < count; ++i) {
        const int drawn = nvpdraw(sources[i], sources[0].width, totalHeight, top, i == 0);
        if (drawn < 0) {
            return drawn;
        }
        top += sources[i].height;
    }
    return nvpflip();
}

// 绘制一个画面条带。
int D3D11Presenter::nvpdraw(const NvPresentSrc& source, int fullWidth, int fullHeight, int top, bool clear) noexcept {
    if (chain_ == nullptr || source.texture == nullptr || psNv12_ == nullptr || fullWidth <= 0 || fullHeight <= 0) {
        return AVERROR(EINVAL);
    }
    const bool split = source.surface == NvSurface::nv12 || source.surface == NvSurface::p010;
    if (srvTexture_ != source.texture || srvIndex_ != source.textureIndex || srvSplit_ != split) {
        if (plane0_ != nullptr) { plane0_->Release(); plane0_ = nullptr; }
        if (plane1_ != nullptr) { plane1_->Release(); plane1_ = nullptr; }
        srvTexture_ = nullptr;

        if (split) {
            const DXGI_FORMAT luma = source.surface == NvSurface::nv12 ? DXGI_FORMAT_R8_UNORM
                                                                      : DXGI_FORMAT_R16_UNORM;
            const DXGI_FORMAT chroma = source.surface == NvSurface::nv12 ? DXGI_FORMAT_R8G8_UNORM
                                                                        : DXGI_FORMAT_R16G16_UNORM;
            // 视图格式本身决定平面：R8/R16 取亮度，R8G8/R16G16 取色度；切片即数组元素。
            plane0_ = makesrv(device_, source.texture, source.textureIndex, luma, 0);
            plane1_ = makesrv(device_, source.texture, source.textureIndex, chroma, 0);
        } else {
            // 两者都使用与自身同格式组的UNORM视图，保证可创建SRV。
            const DXGI_FORMAT format = source.surface == NvSurface::ayuv ? DXGI_FORMAT_R8G8B8A8_UNORM
                                                                       : DXGI_FORMAT_R10G10B10A2_UNORM;
            plane0_ = makesrv(device_, source.texture, source.textureIndex, format, 0);
        }
        if (plane0_ == nullptr || (split && plane1_ == nullptr)) {
            return AVERROR_EXTERNAL;
        }
        srvTexture_ = source.texture;
        srvIndex_ = source.textureIndex;
        srvSplit_ = split;
    }

    if (target_ == nullptr) {
        ID3D11Texture2D* back = nullptr;
        if (FAILED(chain_->GetBuffer(0, __uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&back)))) {
            return AVERROR_EXTERNAL;
        }
        const HRESULT made = device_->CreateRenderTargetView(back, nullptr, &target_);
        back->Release();
        if (FAILED(made)) {
            return AVERROR_EXTERNAL;
        }
    }

    D3D11_TEXTURE2D_DESC bufferDesc{};
    source.texture->GetDesc(&bufferDesc);
    // 窗口尺寸只在缓冲区变化时读取，避免每帧查询。
    if (outWidth_ == 0 || outHeight_ == 0) {
        ID3D11Resource* resource = nullptr;
        target_->GetResource(&resource);
        if (resource != nullptr) {
            D3D11_TEXTURE2D_DESC outDesc{};
            static_cast<ID3D11Texture2D*>(resource)->GetDesc(&outDesc);
            outWidth_ = outDesc.Width;
            outHeight_ = outDesc.Height;
            resource->Release();
        }
    }
    if (outWidth_ == 0 || outHeight_ == 0) {
        return AVERROR_EXTERNAL;
    }
    const UINT outWidth = outWidth_;
    const UINT outHeight = outHeight_;

    // 纹理按宏块对齐，采样时裁剪到有效区域。
    const float uvX = source.width > 0 ? static_cast<float>(source.width) / static_cast<float>(bufferDesc.Width) : 1.0f;
    const float uvY = source.height > 0 ? static_cast<float>(source.height) / static_cast<float>(bufferDesc.Height) : 1.0f;
    nvduniform(source.color, uvX, uvY);

    // 保持画面比例，四周以黑边填充；比例只在尺寸变化时重算。
    if (!aspectValid_ || aspectW_ != fullWidth || aspectH_ != fullHeight) {
        scaleX_ = 1.0f;
        scaleY_ = 1.0f;
        const float srcAspect = static_cast<float>(fullWidth) / static_cast<float>(fullHeight);
        const float dstAspect = static_cast<float>(outWidth) / static_cast<float>(outHeight);
        if (srcAspect > dstAspect) {
            scaleY_ = dstAspect / srcAspect;
        } else {
            scaleX_ = srcAspect / dstAspect;
        }
        aspectW_ = fullWidth;
        aspectH_ = fullHeight;
        aspectValid_ = true;
    }
    const float scaleX = stretch_ ? 1.0f : scaleX_;
    const float scaleY = stretch_ ? 1.0f : scaleY_;
    // 通过视口实现等比显示，UV 仍覆盖整幅纹理。
    const float width = static_cast<float>(outWidth);
    const float height = static_cast<float>(outHeight);
    const float scaledHeight = height * scaleY;
    const D3D11_VIEWPORT viewport{width * (1.0f - scaleX) * 0.5f,
                                  height * (1.0f - scaleY) * 0.5f + scaledHeight * static_cast<float>(top) / static_cast<float>(fullHeight),
                                  width * scaleX, scaledHeight * static_cast<float>(source.height) / static_cast<float>(fullHeight), 0.0f, 1.0f};
    context_->RSSetViewports(1, &viewport);

    ID3D11RenderTargetView* targets[1] = {target_};
    // Flip-discard does not preserve letterbox pixels from the previous frame.
    if (clear || (top == 0 && (scaleX < 1.0f || scaleY < 1.0f))) {
        const float black[4] = {0.0f, 0.0f, 0.0f, 1.0f};
        context_->ClearRenderTargetView(target_, black);
    }
    context_->OMSetRenderTargets(1, targets, nullptr);
    ID3D11ShaderResourceView* views[2] = {plane0_, plane1_};
    context_->PSSetShaderResources(0, split ? 2 : 1, views);
    context_->PSSetSamplers(0, 1, &sampler_);
    context_->PSSetConstantBuffers(0, 1, &uniform_);
    context_->VSSetConstantBuffers(0, 1, &uniform_);
    context_->IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11PixelShader* pixel = psNv12_;
    switch (source.surface) {
        case NvSurface::nv12: pixel = psNv12_; break;
        case NvSurface::p010: pixel = psP010_; break;
        case NvSurface::ayuv: pixel = psAyuv_; break;
        case NvSurface::y410: pixel = psY410_; break;
    }
    const UINT stride = 3 * sizeof(float);
    const UINT offset = 0;
    context_->IASetInputLayout(layout_);
    context_->IASetVertexBuffers(0, 1, &vertices_, &stride, &offset);
    context_->PSSetShader(pixel, nullptr, 0);
    context_->VSSetShader(vs_, nullptr, 0);
    context_->Draw(3, 0);

    ID3D11ShaderResourceView* none[2] = {nullptr, nullptr};
    context_->PSSetShaderResources(0, 2, none);
    return 0;
}

// 提交交换链缓冲。
int D3D11Presenter::nvpflip() noexcept {
    const HRESULT presented = chain_->Present(vsync_ ? 1 : 0, 0);
    if (presented == S_OK) ++drawn_;
    return FAILED(presented) ? AVERROR_EXTERNAL : 0;
}
