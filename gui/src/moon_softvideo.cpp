#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include "moon_softvideo.h"
#include "mrg_locale.h"
#include "moon_pyro.h"
#include <d3d11.h>
#include <dwmapi.h>
#pragma comment(lib,"dwmapi.lib")
#include <dxgi1_2.h>
#include <wrl/client.h>
#include <algorithm>
#pragma comment(lib,"d3d11.lib")
#pragma comment(lib,"dxgi.lib")
#pragma comment(lib,"dxguid.lib")
#include <cstring>
#include <filesystem>
#include <limits>
#include <mutex>
#include <vector>

extern "C" {
#include <libavcodec/avcodec.h>
#include <libavutil/frame.h>
#include <libavutil/error.h>
}
#include "Limelight.h"
#if __has_include(<pyrowave/pyrowave.h>)
#include <pyrowave/pyrowave.h>
#define MRG_HAS_PYRO_SDK 1
#else
#define MRG_HAS_PYRO_SDK 0
#endif

namespace mrg {
namespace {
// Match the runtime shipped alongside Mirrorage, not a system-installed codec.
struct AvApi {
    HMODULE codec{}, util{};
    decltype(&avcodec_version) codecVersion{};
    decltype(&avutil_version) utilVersion{};
    decltype(&avcodec_find_decoder) find{};
    decltype(&avcodec_find_decoder_by_name) findName{};
    decltype(&avcodec_get_hw_config) hwConfig{};
    decltype(&avcodec_alloc_context3) alloc{};
    decltype(&avcodec_free_context) freeContext{};
    decltype(&avcodec_open2) codecOpen{};
    decltype(&av_packet_alloc) allocPacket{};
    decltype(&av_packet_free) freePacket{};
    decltype(&av_new_packet) newPacket{};
    decltype(&av_packet_unref) unrefPacket{};
    decltype(&avcodec_send_packet) send{};
    decltype(&avcodec_receive_frame) receive{};
    decltype(&av_frame_alloc) allocFrame{};
    decltype(&av_frame_free) freeFrame{};
    decltype(&av_frame_unref) unrefFrame{};
    bool ready{};
    AvApi() {
        wchar_t fullName[32768]{};
        const DWORD n=GetModuleFileNameW(nullptr, fullName, ARRAYSIZE(fullName));
        if (!n || n>=ARRAYSIZE(fullName)) return;
        const auto root=std::filesystem::path(fullName).parent_path();
        constexpr DWORD flags=LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
        util=LoadLibraryExW((root/L"avutil-61.dll").c_str(),nullptr,flags);
        codec=LoadLibraryExW((root/L"avcodec-63.dll").c_str(),nullptr,flags);
        if (!util || !codec) return;
#define MRG_LOAD(handle, field, name) field=reinterpret_cast<decltype(field)>(GetProcAddress(handle,#name)); if (!field) return
        MRG_LOAD(codec,codecVersion,avcodec_version);
        MRG_LOAD(util,utilVersion,avutil_version);
        // The same pinned version is required for direct access to AVFrame/AVCodecContext.
        if (codecVersion()!=LIBAVCODEC_VERSION_INT || utilVersion()!=LIBAVUTIL_VERSION_INT) return;
        MRG_LOAD(codec,find,avcodec_find_decoder);
        MRG_LOAD(codec,findName,avcodec_find_decoder_by_name);
        MRG_LOAD(codec,hwConfig,avcodec_get_hw_config);
        MRG_LOAD(codec,alloc,avcodec_alloc_context3);
        MRG_LOAD(codec,freeContext,avcodec_free_context);
        MRG_LOAD(codec,codecOpen,avcodec_open2);
        MRG_LOAD(codec,allocPacket,av_packet_alloc);
        MRG_LOAD(codec,freePacket,av_packet_free);
        MRG_LOAD(codec,newPacket,av_new_packet);
        MRG_LOAD(codec,unrefPacket,av_packet_unref);
        MRG_LOAD(codec,send,avcodec_send_packet);
        MRG_LOAD(codec,receive,avcodec_receive_frame);
        MRG_LOAD(util,allocFrame,av_frame_alloc);
        MRG_LOAD(util,freeFrame,av_frame_free);
        MRG_LOAD(util,unrefFrame,av_frame_unref);
#undef MRG_LOAD
        ready=true;
    }
    ~AvApi() {
        if (codec) FreeLibrary(codec);
        if (util) FreeLibrary(util);
    }
};
std::shared_ptr<AvApi> processAvApi() {
    static const auto instance=std::make_shared<AvApi>();
    return instance;
}

AVCodecID codecFor(int format) {
    if (format & VIDEO_FORMAT_MASK_H264) return AV_CODEC_ID_H264;
    if (format & VIDEO_FORMAT_MASK_H265) return AV_CODEC_ID_HEVC;
    if (format & VIDEO_FORMAT_MASK_AV1) return AV_CODEC_ID_AV1;
    return AV_CODEC_ID_NONE;
}

const AVCodec* softwareDecoder(AvApi& api,int format) {
    const auto id=codecFor(format);
    if (!api.ready || id==AV_CODEC_ID_NONE || (format & VIDEO_FORMAT_MASK_10BIT)) return nullptr;
    // FFmpeg native av1 is hardware-only; use an actual software decoder.
    if (id==AV_CODEC_ID_AV1) {
        const auto* dav1d=api.findName("libdav1d");
        return dav1d ? dav1d : api.findName("libaom-av1");
    }
    return api.find(id);
}

// Match the FFmpeg D3D11 bridge's exact profile/texture contract. In particular,
// AV1 4:4:4 is profile 1, whereas 4:2:0 Main8/Main10 share profile 0.
struct HardwareProfile {
    const GUID* guid;
    DXGI_FORMAT output;
};
constexpr GUID intelH264={0x604F8E68,0x4951,0x4C54,{0x88,0xFE,0xAB,0xD2,0x5C,0x15,0xB3,0xD6}};
constexpr GUID intelHevc444={0x41a5af96,0xe415,0x4b0c,{0x9d,0x03,0x90,0x78,0x58,0xe2,0x3e,0x78}};
constexpr GUID intelHevc44410={0x6a6a81ba,0x912a,0x485d,{0xb5,0x7f,0xcc,0xd2,0xd3,0x7b,0x8d,0x94}};
std::vector<HardwareProfile> hardwareProfiles(int format) {
    switch (format) {
    case VIDEO_FORMAT_H264:
        return {{&D3D11_DECODER_PROFILE_H264_VLD_NOFGT,DXGI_FORMAT_NV12},
                {&D3D11_DECODER_PROFILE_H264_VLD_FGT,DXGI_FORMAT_NV12},{&intelH264,DXGI_FORMAT_NV12}};
    case VIDEO_FORMAT_H265:
        return {{&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN,DXGI_FORMAT_NV12}};
    case VIDEO_FORMAT_H265_MAIN10:
        return {{&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10,DXGI_FORMAT_P010}};
    case VIDEO_FORMAT_H265_REXT8_444:
        return {{&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN_444,DXGI_FORMAT_AYUV},{&intelHevc444,DXGI_FORMAT_AYUV}};
    case VIDEO_FORMAT_H265_REXT10_444:
        return {{&D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10_444,DXGI_FORMAT_Y410},{&intelHevc44410,DXGI_FORMAT_Y410}};
    case VIDEO_FORMAT_AV1_MAIN8:
        return {{&D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0,DXGI_FORMAT_NV12}};
    case VIDEO_FORMAT_AV1_MAIN10:
        return {{&D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0,DXGI_FORMAT_P010}};
    case VIDEO_FORMAT_AV1_HIGH8_444:
        return {{&D3D11_DECODER_PROFILE_AV1_VLD_PROFILE1,DXGI_FORMAT_AYUV}};
    case VIDEO_FORMAT_AV1_HIGH10_444:
        return {{&D3D11_DECODER_PROFILE_AV1_VLD_PROFILE1,DXGI_FORMAT_Y410}};
    default:
        // H.264 high 4:4:4 and PyroWave have no matching D3D11 decode profile in this bridge.
        return {};
    }
}
bool probeHardware(int format,int adapterIndex,int width,int height) {
    if (adapterIndex<0 || width<=0 || height<=0 || width>16384 || height>16384) return false;
    auto api=processAvApi();
    if(!api->ready) return false;
    const auto id=codecFor(format);
    if(id==AV_CODEC_ID_NONE) return false;
    const AVCodec* codec=id==AV_CODEC_ID_AV1 ? api->findName("av1") : api->find(id);
    if(!codec) return false;
    bool hw=false;
    for(int i=0;const AVCodecHWConfig* config=api->hwConfig(codec,i);++i) {
        if(config->pix_fmt==AV_PIX_FMT_D3D11 && config->device_type==AV_HWDEVICE_TYPE_D3D11VA &&
           (config->methods & (AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX | AV_CODEC_HW_CONFIG_METHOD_HW_FRAMES_CTX))) {
            hw=true;break;
        }
    }
    if(!hw) return false;
    const auto profiles=hardwareProfiles(format);
    if(profiles.empty()) return false;
    using Microsoft::WRL::ComPtr;
    ComPtr<IDXGIFactory1> factory;
    ComPtr<IDXGIAdapter1> adapter;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(&factory))) ||
       FAILED(factory->EnumAdapters1(static_cast<UINT>(adapterIndex),&adapter))) return false;
    DXGI_ADAPTER_DESC1 adapterDesc{};
    if(FAILED(adapter->GetDesc1(&adapterDesc)) || (adapterDesc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) return false;
    ComPtr<ID3D11Device> device;
    if(FAILED(D3D11CreateDevice(adapter.Get(),D3D_DRIVER_TYPE_UNKNOWN,nullptr,
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT|D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        nullptr,0,D3D11_SDK_VERSION,&device,nullptr,nullptr))) return false;
    ComPtr<ID3D11VideoDevice> videoDevice;
    if(FAILED(device.As(&videoDevice))) return false;
    const UINT profileCount=videoDevice->GetVideoDecoderProfileCount();
    for(UINT i=0;i<profileCount;++i) {
        GUID offered{};
        if(FAILED(videoDevice->GetVideoDecoderProfile(i,&offered))) continue;
        for(const auto& candidate:profiles) {
            if(!IsEqualGUID(offered,*candidate.guid)) continue;
            BOOL outputSupported=FALSE;
            if(FAILED(videoDevice->CheckVideoDecoderFormat(&offered,candidate.output,&outputSupported)) ||
                !outputSupported) continue;
            D3D11_VIDEO_DECODER_DESC desc{};
            desc.Guid=offered; desc.SampleWidth=static_cast<UINT>(width);
            desc.SampleHeight=static_cast<UINT>(height); desc.OutputFormat=candidate.output;
            UINT count=0;
            if(FAILED(videoDevice->GetVideoDecoderConfigCount(&desc,&count))) continue;
            // Do not rely solely on advertised profile/format: verify driver can
            // instantiate an actual decoder at the requested resolution.
            for(UINT cfg=0;cfg<count;++cfg) {
                D3D11_VIDEO_DECODER_CONFIG config{};
                if(FAILED(videoDevice->GetVideoDecoderConfig(&desc,cfg,&config))) continue;
                if(config.ConfigBitstreamRaw!=1 && !(id==AV_CODEC_ID_H264 && config.ConfigBitstreamRaw==2)) continue;
                ComPtr<ID3D11VideoDecoder> decoder;
                if(SUCCEEDED(videoDevice->CreateVideoDecoder(&desc,&config,&decoder))) return true;
            }
        }
    }
    return false;
}

bool drawBitmap(HDC dc,const RECT& area, const std::vector<uint32_t>& rgb,int width,int height,bool stretch) {
    if (rgb.empty() || width<=0 || height<=0 || area.right<=area.left || area.bottom<=area.top) return false;
    int dw=area.right-area.left,dh=area.bottom-area.top;
    if (!stretch && int64_t(dw)*height<=int64_t(dh)*width)
        dh=std::max(1,static_cast<int>(int64_t(dw)*height/width));
    else if (!stretch)
        dw=std::max(1,static_cast<int>(int64_t(dh)*width/height));
    const int x=area.left+(area.right-area.left-dw)/2,y=area.top+(area.bottom-area.top-dh)/2;
    // Fill only letterbox bars; avoid blanking then drawing the full viewport.
    HBRUSH black=static_cast<HBRUSH>(GetStockObject(BLACK_BRUSH));
    RECT bars[]={{area.left,area.top,area.right,y},{area.left,y+dh,area.right,area.bottom},
                 {area.left,y,x,y+dh},{x+dw,y,area.right,y+dh}};
    for (const auto& bar:bars) if (bar.right>bar.left && bar.bottom>bar.top) FillRect(dc,&bar,black);
    BITMAPINFO info{};
    info.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth=width; info.bmiHeader.biHeight=-height; info.bmiHeader.biPlanes=1;
    info.bmiHeader.biBitCount=32; info.bmiHeader.biCompression=BI_RGB;
    SetStretchBltMode(dc,COLORONCOLOR);
    const int rv=StretchDIBits(dc,x,y,dw,dh,0,0,width,height,rgb.data(),&info,DIB_RGB_COLORS,SRCCOPY);
    return rv>0;
}

bool convert(const AVFrame& frame,std::vector<uint32_t>& pixels) {
    const int w=frame.width,h=frame.height;
    if (w<=0 || h<=0 || w>16384 || h>16384 || size_t(w)*h>size_t(8192)*8192) return false;
    const auto fmt=static_cast<AVPixelFormat>(frame.format);
    int xShift{},yShift{}; bool nv12=false;
    switch(fmt) {
    case AV_PIX_FMT_YUV420P: case AV_PIX_FMT_YUVJ420P: xShift=1; yShift=1; break;
    case AV_PIX_FMT_YUV422P: case AV_PIX_FMT_YUVJ422P: xShift=1; break;
    case AV_PIX_FMT_YUV444P: case AV_PIX_FMT_YUVJ444P: break;
    case AV_PIX_FMT_NV12: xShift=1; yShift=1; nv12=true; break;
    default: return false; // no false advertising of high bit depth or HDR
    }
    if (!frame.data[0] || !frame.data[1] || (!nv12 && !frame.data[2])) return false;
    const bool fullRange=frame.color_range==AVCOL_RANGE_JPEG ||
        fmt==AV_PIX_FMT_YUVJ420P || fmt==AV_PIX_FMT_YUVJ422P || fmt==AV_PIX_FMT_YUVJ444P;
    // Integer form of the limited/full-range YCbCr matrix, choosing the encoded coefficients.
    // Default to BT.709 for undefined HD streams and BT.601 for SD.
    double kr=.2126,kb=.0722;
    switch(frame.colorspace) {
    case AVCOL_SPC_BT470BG: case AVCOL_SPC_SMPTE170M: case AVCOL_SPC_FCC: kr=.299; kb=.114; break;
    case AVCOL_SPC_BT2020_NCL: kr=.2627; kb=.0593; break;
    case AVCOL_SPC_UNSPECIFIED: if(h<720) { kr=.299;kb=.114; } break;
    default: break;
    }
    const double cScale=fullRange?1.0:255.0/224.0;
    const double kg=1.0-kr-kb;
    const int ys=fullRange?256:298,yo=fullRange?0:16;
    const int rV=int(256*cScale*2*(1-kr)+.5), bU=int(256*cScale*2*(1-kb)+.5);
    const int gU=int(256*cScale*2*kb*(1-kb)/kg+.5),gV=int(256*cScale*2*kr*(1-kr)/kg+.5);
    pixels.resize(size_t(w)*h);
    auto byte=[](int val){return static_cast<uint32_t>(std::clamp(val>>8,0,255));};
    for(int y=0;y<h;++y) {
        const auto* l=frame.data[0]+ptrdiff_t(y)*frame.linesize[0];
        const auto* u=frame.data[1]+ptrdiff_t(y>>yShift)*frame.linesize[1];
        const auto* v=nv12?nullptr:frame.data[2]+ptrdiff_t(y>>yShift)*frame.linesize[2];
        auto* row=pixels.data()+size_t(y)*w;
        for(int x=0;x<w;++x) {
            const int i=x>>xShift, cu=int(u[nv12?2*i:i])-128,cv=int(nv12?u[2*i+1]:v[i])-128;
            const int yy=(int(l[x])-yo)*ys+128;
            row[x]=0xff000000u | (byte(yy+rV*cv)<<16) | (byte(yy-gU*cu-gV*cv)<<8) | byte(yy+bU*cu);
        }
    }
    return true;
}
} // namespace

struct MoonSoftVideo::Impl {
    std::shared_ptr<AvApi> owner=processAvApi();
    AvApi& api=*owner;
    HWND hwnd{};
    bool stretch{}, vsync{};
    AVCodecContext* ctx{};
    AVPacket* pkt{};
    AVFrame* frame{};
    mutable std::mutex mutex;
    std::wstring detail;
    struct Frame { std::vector<uint32_t> pixels; int width{},height{}; };
    std::shared_ptr<Frame> current, scratch;
    bool render(const AVFrame& input,uint64_t& presented) {
        // Never hold a cache mutex across window/GDI calls. WM_PAINT takes a
        // shared immutable snapshot, and conversion only uses an unshared buffer.
        if (!scratch || scratch.use_count()!=1) scratch=std::make_shared<Frame>();
        const bool converted=convert(input,scratch->pixels);
        scratch->width=input.width; scratch->height=input.height;
        if (!converted) return fail(tr(L"软件解码器输出了不受支持的像素格式",L"Software decoder produced an unsupported pixel format"));
        std::shared_ptr<const Impl::Frame> latest;
        {
            std::lock_guard<std::mutex> lock(mutex);
            current.swap(scratch);
            latest=current;
        }
        if (IsWindowVisible(hwnd) && !IsIconic(hwnd)) {
            HDC dc=GetDC(hwnd);
            if (dc) {
                RECT rect{};
                if (GetClientRect(hwnd,&rect) && drawBitmap(dc,rect,latest->pixels,latest->width,latest->height,stretch)) {
                    ++presented;
                    if (vsync) DwmFlush(); // synchronize the actual GDI submit, not WM_PAINT redraws
                }
                ReleaseDC(hwnd,dc);
            }
        }
        return true;
    }
    ~Impl() {
        if (frame) api.freeFrame(&frame);
        if (pkt) api.freePacket(&pkt);
        if (ctx) api.freeContext(&ctx);
    }
    bool fail(const wchar_t* reason) {
        std::lock_guard<std::mutex> lock(mutex);
        detail=reason;
        return false;
    }
};

MoonSoftVideo::MoonSoftVideo():impl_(std::make_unique<Impl>()) {}
MoonSoftVideo::~MoonSoftVideo()=default;
void MoonSoftVideo::setPresentation(bool stretch,bool vsync) { impl_->stretch=stretch;impl_->vsync=vsync; }

bool MoonSoftVideo::availableCodec(int videoFormat) {
    auto api=processAvApi();
    const auto id=codecFor(videoFormat);
    return api->ready && id!=AV_CODEC_ID_NONE && api->find(id)!=nullptr;
}
bool MoonSoftVideo::supportsHardware(int videoFormat,int adapter,int width,int height) {
    return probeHardware(videoFormat,adapter,width,height);
}
bool MoonSoftVideo::supports(int videoFormat) {
    return softwareDecoder(*processAvApi(),videoFormat)!=nullptr;
}

bool MoonSoftVideo::open(HWND window,int videoFormat,int width,int height) {
    auto& i=*impl_;
    if (i.ctx || !window || width<=0 || height<=0) return i.fail(tr(L"无效的软件渲染器初始化",L"Invalid software renderer initialization"));
    if (!i.api.ready) return i.fail(tr(L"软件解码所需 FFmpeg 运行库缺失或不兼容",L"Software decoder FFmpeg runtime is missing or incompatible"));
    const auto id=codecFor(videoFormat);
    if (id==AV_CODEC_ID_NONE || (videoFormat & VIDEO_FORMAT_MASK_10BIT)) return i.fail(tr(L"所选视频格式需要其他渲染器",L"Selected video format requires a different renderer"));
    const AVCodec* codec=softwareDecoder(i.api,videoFormat);
    if (!codec) return i.fail(tr(L"此 FFmpeg 构建缺少协商所需的视频解码器",L"Packaged FFmpeg does not include the negotiated video decoder"));
    i.ctx=i.api.alloc(codec);
    i.pkt=i.api.allocPacket();
    i.frame=i.api.allocFrame();
    if (!i.ctx || !i.pkt || !i.frame) return i.fail(tr(L"无法分配软件解码器",L"Unable to allocate software decoder"));
    i.ctx->width=width;
    i.ctx->height=height;
    i.ctx->thread_count=std::clamp<int>(GetActiveProcessorCount(ALL_PROCESSOR_GROUPS),1,4);
    i.ctx->thread_type=FF_THREAD_SLICE;
    i.ctx->flags|=AV_CODEC_FLAG_LOW_DELAY;
    i.ctx->pkt_timebase=AVRational{1,1000000};
    i.hwnd=window;
    if (i.api.codecOpen(i.ctx,codec,nullptr)<0) return i.fail(tr(L"无法打开协商的软件解码器",L"Unable to open negotiated software decoder"));
    return true;
}

bool MoonSoftVideo::submit(const uint8_t* data,size_t size,int64_t pts,bool idr,uint64_t& decoded,uint64_t& presented) {
    auto& i=*impl_;
    if (!i.ctx || !data || !size || size>size_t(INT_MAX)) return i.fail(tr(L"无效的软件视频访问单元",L"Invalid software video access unit"));
    if (i.api.newPacket(i.pkt,static_cast<int>(size))<0) return i.fail(tr(L"无法分配视频数据包",L"Unable to allocate video packet"));
    memcpy(i.pkt->data,data,size);
    i.pkt->pts=pts;
    i.pkt->flags=idr?AV_PKT_FLAG_KEY:0;
    const int sent=i.api.send(i.ctx,i.pkt);
    i.api.unrefPacket(i.pkt);
    if (sent<0) return i.fail(tr(L"软件解码器拒绝访问单元",L"Software decoder rejected access unit"));
    int status{};
    while ((status=i.api.receive(i.ctx,i.frame))>=0) {
        ++decoded;
        const bool shown=i.render(*i.frame,presented);
        i.api.unrefFrame(i.frame);
        if (!shown) return false;
    }
    if (status!=AVERROR(EAGAIN) && status!=AVERROR_EOF) return i.fail(tr(L"软件解码器无法输出视频帧",L"Software decoder could not produce a video frame"));
    return true;
}
bool MoonSoftVideo::openRaw(HWND window) {
    auto& i=*impl_;
    if (i.ctx || i.hwnd || !window) return i.fail(tr(L"无效的原始视频渲染器初始化",L"Invalid raw video renderer initialization"));
    i.hwnd=window;
    return true;
}
bool MoonSoftVideo::presentPlanes(uint8_t* y,uint8_t* u,uint8_t* v,int width,int height,uint64_t& presented) {
    auto& i=*impl_;
    if (!i.hwnd || i.ctx || width<=0 || height<=0 || (width&1) || (height&1)) return false;
    AVFrame frame{};
    frame.format=AV_PIX_FMT_YUV420P; frame.width=width; frame.height=height;
    frame.data[0]=y; frame.data[1]=u; frame.data[2]=v;
    frame.linesize[0]=width; frame.linesize[1]=width/2; frame.linesize[2]=width/2;
    frame.color_range=AVCOL_RANGE_JPEG; frame.colorspace=AVCOL_SPC_BT709;
    frame.color_primaries=AVCOL_PRI_BT709; frame.color_trc=AVCOL_TRC_BT709;
    return i.render(frame,presented);
}
void MoonSoftVideo::paint(HDC dc,const RECT& client) {
    auto& i=*impl_;
    std::shared_ptr<const Impl::Frame> latest;
    {
        std::lock_guard<std::mutex> lock(i.mutex);
        latest=i.current;
    }
    if (!latest || !drawBitmap(dc,client,latest->pixels,latest->width,latest->height,i.stretch))
        FillRect(dc,&client,static_cast<HBRUSH>(GetStockObject(BLACK_BRUSH)));
}
std::wstring MoonSoftVideo::error() const {
    std::lock_guard<std::mutex> lock(impl_->mutex);
    return impl_->detail;
}
} // namespace mrg


namespace mrg {
#if MRG_HAS_PYRO_SDK
namespace {
// Only the optional, standalone PyroWave C ABI is loaded; the old V+/Qt tree
// and libplacebo renderer are never searched or linked.
struct PyroApi {
    HMODULE module{};
    decltype(&pyrowave_get_api_version) version{};
    decltype(&pyrowave_create_default_device) createDefault{};
    decltype(&pyrowave_device_destroy) destroyDevice{};
    decltype(&pyrowave_decoder_create) createDecoder{};
    decltype(&pyrowave_decoder_destroy) destroyDecoder{};
    decltype(&pyrowave_decoder_clear) clear{};
    decltype(&pyrowave_decoder_push_packet) push{};
    decltype(&pyrowave_decoder_decode_is_ready) readyFrame{};
    decltype(&pyrowave_decoder_get_color_metadata) metadata{};
    decltype(&pyrowave_decoder_decode_cpu_buffer_synchronous) readCpu{};
    decltype(&pyrowave_decoder_device_prefers_fragment_path) fragment{};
    bool ready{};
    std::wstring problem;
    PyroApi() {
        wchar_t path[32768]{};
        const DWORD n=GetModuleFileNameW(nullptr,path,ARRAYSIZE(path));
        if (!n || n>=ARRAYSIZE(path)) { problem=tr(L"无法确定 PyroWave 模块目录",L"Unable to locate the PyroWave module directory"); return; }
        const auto sdk=std::filesystem::path(path).parent_path()/L"libpyrowave-shared-101.dll";
        module=LoadLibraryExW(sdk.c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if (!module) { problem=tr(L"可选 PyroWave 解码模块未安装",L"Optional PyroWave decoder module is not installed"); return; }
#define MRG_PY_LOAD(member,name) member=reinterpret_cast<decltype(member)>(GetProcAddress(module,#name)); if(!member){problem=tr(L"PyroWave 模块接口不兼容",L"Incompatible PyroWave module interface");return;}
        MRG_PY_LOAD(version,pyrowave_get_api_version);
        uint32_t major{},minor{},patch{};
        version(&major,&minor,&patch);
        if (major!=PYROWAVE_API_VERSION_MAJOR || minor!=PYROWAVE_API_VERSION_MINOR || patch!=PYROWAVE_API_VERSION_PATCH) {
            problem=tr(L"PyroWave 模块版本不匹配",L"PyroWave module version mismatch"); return;
        }
        MRG_PY_LOAD(createDefault,pyrowave_create_default_device);
        MRG_PY_LOAD(destroyDevice,pyrowave_device_destroy);
        MRG_PY_LOAD(createDecoder,pyrowave_decoder_create);
        MRG_PY_LOAD(destroyDecoder,pyrowave_decoder_destroy);
        MRG_PY_LOAD(clear,pyrowave_decoder_clear);
        MRG_PY_LOAD(push,pyrowave_decoder_push_packet);
        MRG_PY_LOAD(readyFrame,pyrowave_decoder_decode_is_ready);
        MRG_PY_LOAD(metadata,pyrowave_decoder_get_color_metadata);
        MRG_PY_LOAD(readCpu,pyrowave_decoder_decode_cpu_buffer_synchronous);
        MRG_PY_LOAD(fragment,pyrowave_decoder_device_prefers_fragment_path);
#undef MRG_PY_LOAD
        ready=true;
    }
    ~PyroApi(){if(module) FreeLibrary(module);}
};
} // namespace
#endif
struct MoonPyroVideo::Impl {
    MoonSoftVideo surface;
    mutable std::mutex mutex;
    std::wstring detail;
#if MRG_HAS_PYRO_SDK
    std::unique_ptr<PyroApi> api;
    pyrowave_device device{};
    pyrowave_decoder decoder{};
    std::vector<uint8_t> planes;
    pyrowave_cpu_buffer buffer{};
    ~Impl(){
        if(api && decoder) api->destroyDecoder(decoder);
        if(api && device) api->destroyDevice(device);
    }
#endif
    bool fail(const std::wstring& reason) {
        std::lock_guard<std::mutex> lock(mutex);
        detail=reason; return false;
    }
};
MoonPyroVideo::MoonPyroVideo():impl_(std::make_unique<Impl>()){}
MoonPyroVideo::~MoonPyroVideo()=default;
bool MoonPyroVideo::available() {
#if MRG_HAS_PYRO_SDK
    PyroApi api;
    if(!api.ready) return false;
    pyrowave_device device{};
    const auto status=api.createDefault(&device);
    const bool valid=status==PYROWAVE_SUCCESS && device!=nullptr;
    if(device) api.destroyDevice(device);
    return valid;
#else
    return false;
#endif
}
bool MoonPyroVideo::open(HWND window,int width,int height) {
    auto& i=*impl_;
#if MRG_HAS_PYRO_SDK
    if(i.device || i.decoder || !window || width<=0 || height<=0 ||
       width>16384 || height>16384 || (width&1) || (height&1) || size_t(width)*height>size_t(8192)*8192)
        return i.fail(tr(L"PyroWave 分辨率必须为有效偶数像素尺寸",L"PyroWave requires valid even-numbered dimensions"));
    i.api=std::make_unique<PyroApi>();
    if(!i.api->ready) return i.fail(i.api->problem);
    if(i.api->createDefault(&i.device)!=PYROWAVE_SUCCESS || !i.device)
        return i.fail(tr(L"PyroWave 需要兼容 Vulkan 设备及驱动",L"PyroWave requires a compatible Vulkan device and driver"));
    pyrowave_decoder_create_info params{};
    params.device=i.device;params.width=width;params.height=height;
    params.chroma=PYROWAVE_CHROMA_SUBSAMPLING_420;
    params.fragment_path=i.api->fragment(i.device);
    if(i.api->createDecoder(&params,&i.decoder)!=PYROWAVE_SUCCESS || !i.decoder)
        return i.fail(tr(L"无法创建 PyroWave Vulkan 解码器",L"Unable to create the PyroWave Vulkan decoder"));
    const size_t luma=size_t(width)*height,chroma=luma/4;
    i.planes.resize(luma+2*chroma);
    i.buffer.data[0]=i.planes.data();
    i.buffer.data[1]=i.planes.data()+luma;
    i.buffer.data[2]=i.planes.data()+luma+chroma;
    i.buffer.row_stride_in_bytes[0]=size_t(width);
    i.buffer.row_stride_in_bytes[1]=i.buffer.row_stride_in_bytes[2]=size_t(width/2);
    i.buffer.plane_size_in_bytes[0]=luma;
    i.buffer.plane_size_in_bytes[1]=i.buffer.plane_size_in_bytes[2]=chroma;
    i.buffer.width=width;i.buffer.height=height;
    i.buffer.format=PYROWAVE_CPU_BUFFER_FORMAT_YUV420P;
    if(!i.surface.openRaw(window)) return i.fail(i.surface.error());
    return true;
#else
    (void)window;(void)width;(void)height;
    return i.fail(tr(L"构建时缺少可选 PyroWave SDK",L"Optional PyroWave SDK is not included in this build"));
#endif
}
bool MoonPyroVideo::submit(const uint8_t* data,size_t size,uint64_t& decoded,uint64_t& presented) {
    auto& i=*impl_;
#if MRG_HAS_PYRO_SDK
    if(!i.decoder || !data || !size || size>128*1024*1024) return i.fail(tr(L"PyroWave 视频帧尺寸无效",L"Invalid PyroWave frame size"));
    // GameStream common-c already reassembles one complete frame's codec payload.
    // Independent frames are accepted exactly as in upstream V+.
    i.api->clear(i.decoder);
    if(i.api->push(i.decoder,data,size)!=PYROWAVE_SUCCESS || !i.api->readyFrame(i.decoder,false))
        return i.fail(tr(L"PyroWave 视频帧不完整",L"Incomplete PyroWave frame"));
    pyrowave_color_metadata color{};
    if(!i.api->metadata(i.decoder,&color) ||
       color.primaries!=PYROWAVE_COLOR_PRIMARIES_BT709 || color.transfer!=PYROWAVE_TRANSFER_BT709 ||
       color.transform!=PYROWAVE_YCBCR_BT709 || color.range!=PYROWAVE_YCBCR_FULL || color.chroma_siting>1)
        return i.fail(tr(L"当前可选 PyroWave 路径只支持 SDR BT.709 全范围",L"The optional PyroWave path supports only SDR BT.709 full range"));
    if(i.api->readCpu(i.decoder,&i.buffer)!=PYROWAVE_SUCCESS) return i.fail(tr(L"PyroWave Vulkan 解码或回读失败",L"PyroWave Vulkan decoding or readback failed"));
    ++decoded;
    if(!i.surface.presentPlanes(static_cast<uint8_t*>(i.buffer.data[0]),static_cast<uint8_t*>(i.buffer.data[1]),
        static_cast<uint8_t*>(i.buffer.data[2]),i.buffer.width,i.buffer.height,presented))
        return i.fail(i.surface.error());
    return true;
#else
    (void)data;(void)size;(void)decoded;(void)presented;
    return i.fail(tr(L"构建时缺少可选 PyroWave SDK",L"Optional PyroWave SDK is not included in this build"));
#endif
}
void MoonPyroVideo::setPresentation(bool stretch,bool vsync) { impl_->surface.setPresentation(stretch,vsync); }
void MoonPyroVideo::paint(HDC dc,const RECT& client) { impl_->surface.paint(dc,client); }
std::wstring MoonPyroVideo::error() const { std::lock_guard<std::mutex> lock(impl_->mutex);return impl_->detail; }
} // namespace mrg

