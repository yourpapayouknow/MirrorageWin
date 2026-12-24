#include "head.h"
#include "moon_backend.h"
#include "moon_control.h"
#include "moon_stream.h"
#include "moon_usb.h"
#include "moon_io.h"
#include "moon_abr.h"
#include "moon_diag.h"
#include "moon_visual.h"
#include "moon_pyro.h"
#include <roapi.h>
#include "moon_softvideo.h"
#include <Limelight.h>
#include <xinput.h>
#include <dxgi1_6.h>
#include <condition_variable>
#include <cstdarg>
#include <iomanip>
#include <locale>

namespace mrg {
namespace {
constexpr UINT refresh = WM_APP + 513;
std::atomic<uint64_t> ndecoded{0}, nshown{0};
struct Bridge {
    HMODULE dll{};
    void* (*open)(HWND,int,int,int,const uint8_t*,size_t){};
    int (*push)(void*,const uint8_t*,size_t,int64_t,int){};
    void (*end)(void*){};
    void (*vsync)(void*,int){};
    void (*vsr)(void*,int,unsigned){};
    int (*probeVsr)(int,int,int,int,int,int){};
    void (*stretch)(void*,int){};
    void (*color)(void*,int,int){};
    int (*resize)(void*,unsigned,unsigned){};
    decltype(open) gsopen{};decltype(push) gspush{};
    int (*hdr)(void*,int){};int (*meta)(void*,const DXGI_HDR_METADATA_HDR10*){};
    uint64_t (*decoded)(void*){};void* renderer{};
    void close(){ if(renderer){end(renderer); renderer=nullptr;} }
    ~Bridge(){close(); if(dll) FreeLibrary(dll);}
    bool load(){
        wchar_t exe[32768]; const auto n=GetModuleFileNameW(nullptr,exe,32768);
        if(!n || n>=32768) return false;
        auto path=std::filesystem::path(exe).parent_path()/L"mirrorage-nvdec-bridge.dll";
        dll=LoadLibraryExW(path.c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if(!dll) return false;
#define MRG_BIND(field, name) field=reinterpret_cast<decltype(field)>(GetProcAddress(dll,name)); if(!field) return false
        MRG_BIND(open,"rndopen"); MRG_BIND(push,"rndpush"); MRG_BIND(end,"rndend");
        MRG_BIND(stretch,"rndstretch"); MRG_BIND(vsync,"rndvsync"); MRG_BIND(color,"rndcolor"); MRG_BIND(resize,"rndresize");
#undef MRG_BIND
        probeVsr=reinterpret_cast<decltype(probeVsr)>(GetProcAddress(dll,"rndvsrprobe"));
        vsr=reinterpret_cast<decltype(vsr)>(GetProcAddress(dll,"rndvsr"));
        gsopen=reinterpret_cast<decltype(gsopen)>(GetProcAddress(dll,"rndgsopen"));
        gspush=reinterpret_cast<decltype(gspush)>(GetProcAddress(dll,"rndgspush"));
        hdr=reinterpret_cast<decltype(hdr)>(GetProcAddress(dll,"rndhdr"));meta=reinterpret_cast<decltype(meta)>(GetProcAddress(dll,"rndhdrmeta"));
        decoded=reinterpret_cast<decltype(decoded)>(GetProcAddress(dll,"rndgsdecoded"));
        if(!gsopen||!gspush){gsopen=nullptr;gspush=nullptr;}
        return true;
    }
};
struct Session {
    MoonUsbSession usb;
    std::unique_ptr<MoonSessionMenu> menu;
    std::atomic<bool> forceQuit{false},gracefulExit{false};
    bool showStats=false;
    MoonStreamVisual visual; HWND wnd{};ULONGLONG lastHud{};uint64_t prevHudFrames{};MoonAbr abr;
    const HostPrf& p;
    std::atomic<bool>& stopping;
    std::atomic<bool> done{false},requested{false},connected{false},connecting{false};
    std::mutex em; std::wstring err;
    std::atomic<uint64_t> renderUs{0},renderSamples{0};std::atomic<bool> micFallback{false};
    uint64_t lastPerfUs=0,lastPerfSamples=0,lastBytes=0;
    std::atomic<int> failedStage{-1},failedCode{0};
    std::atomic<int> width{0},height{0};
    std::atomic<unsigned> dimensions{0};
    int format=0; unsigned appliedDimensions=0;
    bool firstFrameSeen=false;bool pacing=false,paceStarted=false;uint32_t paceRtp=0;std::chrono::steady_clock::time_point paceAt{};int fps=60;
    bool bridgeReady=false; int appliedHdr=-1;
    Bridge bridge; MoonSoftVideo soft;std::unique_ptr<MoonPyroVideo> pyro;std::atomic<bool> isPyro{false};
    std::atomic<bool> software{false};
    std::vector<int> adapters; size_t adapter=0;
    std::vector<uint8_t> au,headers,packet;
    std::mutex wakeMu; std::condition_variable wakeCv;
    Session(const HostPrf& prof,std::atomic<bool>& flag):p(prof),stopping(flag){}
    void fail(std::wstring why){ {std::lock_guard<std::mutex> lock(em);if(err.empty())err=std::move(why);} request();}
    void request(){requested=true; wakeCv.notify_all(); if(wnd)PostMessageW(wnd,refresh,0,0);}
    void disconnect(bool quit=false){if(quit)forceQuit=true;gracefulExit=true;request();}
    bool cancelled()const{return stopping||requested;}
};
Session* active{}; std::mutex activeMu;
std::atomic<bool> occupied{false};
int opt(const MoonOpts& m,const wchar_t* key,int def){
    auto it=m.advanced.find(key); if(it==m.advanced.end())return def;
    if(it->second==L"true")return 1;if(it->second==L"false")return 0;
    wchar_t* e{}; long v=wcstol(it->second.c_str(),&e,10);
    return e!=it->second.c_str() && *e==0 ? static_cast<int>(v):def;
}
void enumerateAdapters(Session& s){
    Microsoft::WRL::ComPtr<IDXGIFactory1> factory;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(factory.GetAddressOf()))))return;
    for(UINT i=0;;++i){Microsoft::WRL::ComPtr<IDXGIAdapter1> adapter;
        if(FAILED(factory->EnumAdapters1(i,adapter.GetAddressOf())))break;
        DXGI_ADAPTER_DESC1 d{}; if(SUCCEEDED(adapter->GetDesc1(&d))&&!(d.Flags&DXGI_ADAPTER_FLAG_SOFTWARE))s.adapters.push_back(i);
    }
}
// Preserve Annex B configuration for FFmpeg's extradata. The existing Mirrorage
// bridge consumes length-prefixed NALUs; a packet boundary need not be a NAL boundary.
size_t prefix(const std::vector<uint8_t>& b,size_t i){
    if(i+3>b.size()||b[i]||b[i+1])return 0;
    if(b[i+2]==1)return 3;
    return i+4<=b.size()&&b[i+2]==0&&b[i+3]==1?4:0;
}
bool convert(const std::vector<uint8_t>& au,std::vector<uint8_t>& out){
    out.clear(); size_t i=0;
    while(i<au.size()&&!prefix(au,i)){if(au[i]!=0)return false;++i;}
    while(i<au.size()){
        const size_t start=i+prefix(au,i);i=start;
        while(i<au.size()&&!prefix(au,i))++i;
        const size_t len=i-start; if(!len||len>UINT32_MAX)return false;
        out.push_back(uint8_t(len>>24));out.push_back(uint8_t(len>>16));out.push_back(uint8_t(len>>8));out.push_back(uint8_t(len));
        out.insert(out.end(),au.begin()+start,au.begin()+i);
    }
    return !out.empty();
}
int videoSetup(int fmt,int w,int h,int,void* ctx,int){
    auto& s=*static_cast<Session*>(ctx);
    s.format=fmt; s.width=w;s.height=h;
    const bool stretch=opt(s.p.ml,L"ignoreaspectratio",1)!=0;
    s.soft.setPresentation(stretch,s.p.ml.vsync);
    if(s.p.ml.codec==4){
        if(fmt!=VIDEO_FORMAT_PYROWAVE){s.fail(tr(L"服务端没有协商 PyroWave。请选择标准编码。",L"The host did not negotiate PyroWave. Select a standard codec."));return -1;}
        s.pyro=std::make_unique<MoonPyroVideo>();s.pyro->setPresentation(stretch,s.p.ml.vsync);if(!s.pyro->open(s.wnd,w,h)){s.fail(s.pyro->error());return -1;}
        if(opt(s.p.ml,L"videoenhancement",0)) std::fprintf(stderr,"MRG_SUNSHINE_VSR status=fallback reason=vulkan-renderer\n");
        s.isPyro.store(true);return 0;
    }
    s.bridgeReady = s.p.ml.decoder!=2 && s.bridge.load() && (s.bridge.gsopen || (fmt&(VIDEO_FORMAT_MASK_H264|VIDEO_FORMAT_MASK_H265)));
    if(!(MoonSoftVideo::availableCodec(fmt))){s.fail(tr(L"主机返回的编码未安装对应解码器，协商格式：",L"The negotiated codec has no installed decoder. Format: ")+std::to_wstring(fmt));return -1;}
    int actual=(fmt&VIDEO_FORMAT_MASK_AV1)?3:((fmt&VIDEO_FORMAT_MASK_H265)?2:1);
    if(s.p.ml.codec>=1&&s.p.ml.codec<=3&&s.p.ml.codec!=actual){s.fail(tr(L"主机没有协商请求的编码；请选择自动、或切换主机编码器。",L"The host did not negotiate the requested codec. Select Auto or change the host encoder."));return -1;}
    if(s.p.ml.hdr&&!(fmt&VIDEO_FORMAT_MASK_10BIT)){s.fail(tr(L"主机没有协商 10 位视频，无法按 HDR 串流。",L"The host did not negotiate 10-bit video for HDR streaming."));return -1;}
    std::fprintf(stderr,"MRG_SUNSHINE_VIDEO format=0x%x width=%d height=%d\n",fmt,w,h);
    if(s.bridgeReady){
        if(s.adapters.empty()) enumerateAdapters(s);
        if(opt(s.p.ml,L"videoenhancement",0)&&s.bridge.probeVsr&&s.adapters.size()>1&&!s.p.ml.yuv444){
            std::stable_partition(s.adapters.begin(),s.adapters.end(),[&](int id){
                return MoonSoftVideo::supportsHardware(fmt,id,w,h) &&
                    s.bridge.probeVsr(id,w,h,s.fps,(fmt&VIDEO_FORMAT_MASK_10BIT)!=0,s.p.ml.hdr)!=0;
            });
        }
    }
    if(!s.bridgeReady||s.adapters.empty()){
        if(s.p.ml.decoder==1 || s.p.ml.hdr || !s.soft.open(s.wnd,fmt,w,h)){s.fail(tr(L"没有可用的原生视频解码器：",L"No native video decoder available: ")+s.soft.error());return -1;}
        s.software=true;
        if(opt(s.p.ml,L"videoenhancement",0)) std::fprintf(stderr,"MRG_SUNSHINE_VSR status=fallback reason=software-decoder\n");
    }
    return 0;
}
int submitInner(Session& s,PDECODE_UNIT du){
    if(s.cancelled())return DR_OK;
    constexpr size_t limit=32*1024*1024;
    if(!du||du->fullLength<=0||size_t(du->fullLength)>limit)return DR_NEED_IDR;
    s.au.clear();s.headers.clear();s.au.reserve(du->fullLength);
    for(PLENTRY p=du->bufferList;p;p=p->next){
        if(!p->data||p->length<=0||size_t(p->length)>limit-s.au.size())return DR_NEED_IDR;
        s.au.insert(s.au.end(),p->data,p->data+p->length);
        if(p->bufferType!=BUFFER_TYPE_PICDATA)s.headers.insert(s.headers.end(),p->data,p->data+p->length);
    }
    if(s.au.size()!=size_t(du->fullLength))return DR_NEED_IDR;
    const bool key=du->frameType==FRAME_TYPE_IDR;
    // Smooth arrival jitter using the sender's 90kHz RTP presentation clock, never a busy wait.
    // Skip pacing altogether whenever late: do not add a frame queue or drop decoder references.
    if(s.pacing){
        using Clock=std::chrono::steady_clock;using namespace std::chrono;
        auto now=Clock::now();int64_t dt=int32_t(du->rtpTimestamp-s.paceRtp);
        auto expected=s.paceAt+microseconds(dt*1000000/90000);
        auto maxHold=microseconds(1000000/std::max(1,s.fps));
        if(!s.paceStarted||dt<0||dt>90000||expected<now-maxHold||expected>now+maxHold){
            expected=now;s.paceStarted=true;
        }else if(expected>now){
            std::unique_lock<std::mutex> lock(s.wakeMu);
            s.wakeCv.wait_until(lock,expected,[&]{return s.cancelled();});
            if(s.cancelled())return DR_OK;
        }
        s.paceRtp=du->rtpTimestamp;s.paceAt=expected;
    }
    if(s.isPyro){uint64_t decoded=0,shown=0;if(!s.pyro->submit(s.au.data(),s.au.size(),decoded,shown)){s.fail(s.pyro->error());return DR_NEED_IDR;}ndecoded+=decoded;nshown+=shown;return DR_OK;}
    if(!s.software){
        if(!s.bridge.gsopen&&!convert(s.au,s.packet))return DR_NEED_IDR;
        for(;;){
            if(!s.bridge.renderer){
                if(!key||(!s.bridge.gsopen&&s.headers.empty()))return DR_NEED_IDR;
                if(s.adapter>=s.adapters.size())break;
                int codec=(s.format&VIDEO_FORMAT_MASK_AV1)?2:((s.format&VIDEO_FORMAT_MASK_H265)?0:1);
                auto op=s.bridge.gsopen?s.bridge.gsopen:s.bridge.open;
                s.bridge.renderer=op(s.wnd,s.adapters[s.adapter],codec,90000,s.headers.data(),s.headers.size());
                if(!s.bridge.renderer){++s.adapter;continue;}
                s.bridge.vsync(s.bridge.renderer,s.p.ml.vsync);
                if(opt(s.p.ml,L"videoenhancement",0)) {
                    if(s.bridge.vsr) s.bridge.vsr(s.bridge.renderer,1,static_cast<unsigned>(s.fps));
                    else std::fprintf(stderr,"MRG_SUNSHINE_VSR status=fallback reason=no-bridge-entry\n");
                }
                s.bridge.stretch(s.bridge.renderer,opt(s.p.ml,L"ignoreaspectratio",1));
                s.appliedDimensions=0;s.appliedHdr=-1;
            }
            unsigned dims=s.dimensions;
            if(dims && dims!=s.appliedDimensions){
                s.bridge.resize(s.bridge.renderer,LOWORD(dims),HIWORD(dims)); s.appliedDimensions=dims;
            }
            int hdr=du->hdrActive&&s.p.ml.hdr?opt(s.p.ml,L"hdrmode",1):0;
            if(hdr!=s.appliedHdr){
                if((hdr||s.appliedHdr>0)&&(!s.bridge.hdr||s.bridge.hdr(s.bridge.renderer,hdr)<0)){s.fail(tr(L"目标显示器无法呈现请求的 HDR 格式。",L"The display cannot present the requested HDR format."));return DR_OK;}
                if(hdr==1&&s.bridge.meta){SS_HDR_METADATA data{};if(LiGetHdrMetadata(&data)){
                    DXGI_HDR_METADATA_HDR10 m{};
                    const auto pair=[](UINT16(&out)[2],const auto& in){out[0]=in.x;out[1]=in.y;};
                    pair(m.RedPrimary,data.displayPrimaries[0]);pair(m.GreenPrimary,data.displayPrimaries[1]);pair(m.BluePrimary,data.displayPrimaries[2]);pair(m.WhitePoint,data.whitePoint);
                    m.MaxMasteringLuminance=data.maxDisplayLuminance;m.MinMasteringLuminance=data.minDisplayLuminance;m.MaxContentLightLevel=data.maxContentLightLevel;m.MaxFrameAverageLightLevel=data.maxFrameAverageLightLevel;
                    s.bridge.meta(s.bridge.renderer,&m);
                }}
                s.appliedHdr=hdr;
            }
            s.bridge.color(s.bridge.renderer,hdr?COLORSPACE_REC_2020:du->colorspace,0);
            auto before=s.bridge.decoded?s.bridge.decoded(s.bridge.renderer):0;
            auto& packet=s.bridge.gsopen?s.au:s.packet;auto feed=s.bridge.gspush?s.bridge.gspush:s.bridge.push;
            auto count=feed(s.bridge.renderer,packet.data(),packet.size(),du->rtpTimestamp,key);
            if(s.bridge.decoded)ndecoded+=s.bridge.decoded(s.bridge.renderer)-before;
            if(count>=0){nshown+=count;if(!s.bridge.decoded)ndecoded+=count;return DR_OK;}
            // A damaged predicted frame warrants a key frame, not a permanent GPU switch.
            if(!key)return DR_NEED_IDR;
            s.bridge.close();++s.adapter;
        }
        if(s.p.ml.decoder==1||s.p.ml.hdr||!s.soft.open(s.wnd,s.format,s.width,s.height)){
            s.fail(tr(L"显卡未能解码当前格式：",L"The GPU could not decode the current format: ")+s.soft.error());return DR_OK;
        }
        s.software=true;
        if(opt(s.p.ml,L"videoenhancement",0)) std::fprintf(stderr,"MRG_SUNSHINE_VSR status=fallback reason=software-decoder\n");
    }
    uint64_t frames=0, decoded=0;
    if(!s.soft.submit(s.au.data(),s.au.size(),du->rtpTimestamp,key,decoded,frames)){
        if(key)s.fail(tr(L"原生视频解码失败：",L"Native video decoding failed: ")+s.soft.error());
        return DR_NEED_IDR;
    }
    ndecoded+=decoded;nshown+=frames;return DR_OK;
}
int submit(PDECODE_UNIT du){
    auto* s=active; if(!s)return DR_OK;
    try{
        auto a=std::chrono::steady_clock::now();auto result=submitInner(*s,du);
        if(result==DR_OK&&!s->cancelled()){
            s->renderUs.fetch_add(std::chrono::duration_cast<std::chrono::microseconds>(std::chrono::steady_clock::now()-a).count(),std::memory_order_relaxed);
            s->renderSamples.fetch_add(1,std::memory_order_relaxed);
        }
        return result;
    }catch(...){s->fail(tr(L"串流视频缓冲区分配失败",L"Unable to allocate streaming video buffers"));return DR_OK;}
}
void terminated(int code){
    std::lock_guard<std::mutex> lock(activeMu);
    if(!active)return;
    if(code&&!active->cancelled()) active->fail(tr(L"主机中断了串流，错误码 ",L"The host interrupted the stream. Error ")+std::to_wstring(code)); else active->request();
}
void stageFailed(int stage,int code){if(active){active->failedStage=stage;active->failedCode=code;}}
void diagnostic(const char* format,...){
    // Verbose RTSP logs may contain session material. Keep them out of UI and persistent logs.
    (void)format;
}
LRESULT CALLBACK streamProc(HWND wnd,UINT msg,WPARAM wp,LPARAM lp){
    Session* s=reinterpret_cast<Session*>(GetWindowLongPtrW(wnd,GWLP_USERDATA));
    if(msg==WM_NCCREATE){s=static_cast<Session*>(reinterpret_cast<CREATESTRUCTW*>(lp)->lpCreateParams);SetWindowLongPtrW(wnd,GWLP_USERDATA,reinterpret_cast<LONG_PTR>(s));}
    if(!s)return DefWindowProcW(wnd,msg,wp,lp);
    switch(msg){
    case WM_CLOSE:s->disconnect();return 0;
    case kMoonMenuAction:{
        auto action=static_cast<MoonMenuAction>(wp);
        if(!s->menu)return 0;
        if(action==MoonMenuAction::Close||s->cancelled()||!s->connected){
            s->menu->setOpen(wnd,false);moonSetLocalMenu(false);return 0;
        }
        if(action==MoonMenuAction::Toggle){
            bool open=!s->menu->open();
            if(open)moonSetLocalMenu(true);
            if(!s->menu->setOpen(wnd,open)||!open)moonSetLocalMenu(false);
            return 0;
        }
        if(action==MoonMenuAction::SuspendPointer){moonSetLocalMenu(true);return 0;}
        if(action==MoonMenuAction::ResumePointer){moonSetLocalMenu(false);return 0;}
        s->menu->setOpen(wnd,false);
        if(action==MoonMenuAction::Stats){s->showStats=!s->showStats;s->lastHud=0;s->visual.statsVisible(wnd,s->showStats);}
        if(action==MoonMenuAction::Minimize)ShowWindow(wnd,SW_MINIMIZE);
        if(action==MoonMenuAction::Usb&&opt(s->p.ml,L"usbforwarding",0)){
            moonSetLocalMenu(true);moonUsbMenu(wnd,&s->usb,moonPeer(s->p.host,s->p.port),[s]{return s->done||s->cancelled()||!s->connected;});}
        if(action==MoonMenuAction::SendFiles&&opt(s->p.ml,L"fileClipboardSync",0)){moonSetLocalMenu(true);moonOfferSelectedFiles(wnd);}
        if(action==MoonMenuAction::Disconnect||action==MoonMenuAction::QuitApp)s->disconnect(action==MoonMenuAction::QuitApp);
        moonSetLocalMenu(false);return 0;}
    case WM_SYSCOMMAND:
        if((wp&0xfff0)==0x1e20){if(s->connected&&!s->cancelled()&&opt(s->p.ml,L"usbforwarding",0)){
            moonSetLocalMenu(true);moonUsbMenu(wnd,&s->usb,moonPeer(s->p.host,s->p.port),[s]{return s->done||s->cancelled()||!s->connected;});moonSetLocalMenu(false);}return 0;}
        if((wp&0xfff0)==0x1e10){if(s->connected&&opt(s->p.ml,L"fileClipboardSync",0)){moonSetLocalMenu(true);moonOfferSelectedFiles(wnd);moonSetLocalMenu(false);}return 0;}
        break;
    case WM_SIZE:if(wp!=SIZE_MINIMIZED)s->dimensions=MAKELONG(LOWORD(lp),HIWORD(lp));s->visual.position(wnd);return 0;
    case WM_MOVE:case WM_SHOWWINDOW:case WM_ACTIVATE:
        s->visual.position(wnd);break;
    case WM_DPICHANGED:{
        auto r=reinterpret_cast<RECT*>(lp);
        if(s->p.ml.window!=0){
            MONITORINFO mon{sizeof(mon)};
            if(GetMonitorInfoW(MonitorFromRect(r,MONITOR_DEFAULTTONEAREST),&mon)){
                RECT bounds=s->p.ml.window==2?mon.rcMonitor:mon.rcWork;
                SetWindowPos(wnd,nullptr,bounds.left,bounds.top,bounds.right-bounds.left,bounds.bottom-bounds.top,SWP_NOZORDER|SWP_NOACTIVATE);}
        }else SetWindowPos(wnd,nullptr,r->left,r->top,r->right-r->left,r->bottom-r->top,SWP_NOZORDER|SWP_NOACTIVATE);
        s->visual.position(wnd);return 0;}
    case WM_TIMER:
        if(!s->firstFrameSeen && nshown.load()){s->firstFrameSeen=true;s->visual.firstFrame();}
        if(s->menu)s->menu->tick(wnd,s->connected&&!s->cancelled()&&s->firstFrameSeen,s->showStats);
        moonDiagTick(s->visual);
        if(s->connected&&!s->cancelled()){
            moonInputTick(wnd);moonClipboardTick(wnd);s->abr.tick(ndecoded.load());
            auto now=GetTickCount64();
            if(s->showStats && now-s->lastHud>=1000){
                const auto elapsed=s->lastHud?now-s->lastHud:0;
                const auto f=nshown.load(),bytes=LiGetRTPVideoBytesReceived(),us=s->renderUs.load(),samples=s->renderSamples.load();
                MoonStatsView v;v.width=s->width.load();v.height=s->height.load();
                if(elapsed)v.fps=std::to_wstring(1000*(f-s->prevHudFrames)/elapsed);
                uint32_t rtt=0,variance=0;
                if(LiGetEstimatedRttInfo(&rtt,&variance))v.latency=std::to_wstring(rtt);
                if(elapsed&&bytes>=s->lastBytes){
                    auto tenth=(bytes-s->lastBytes)*80/elapsed/1000;
                    v.bitrate=std::to_wstring(tenth/10)+L"."+std::to_wstring(tenth%10);}
                if(samples>s->lastPerfSamples&&us>=s->lastPerfUs){
                    auto tenth=(us-s->lastPerfUs)/(samples-s->lastPerfSamples)/100;
                    v.submit=std::to_wstring(tenth/10)+L"."+std::to_wstring(tenth%10);}
                if(s->abr.active())v.target=std::to_wstring(s->abr.currentBitrateKbps()/1000);
                s->lastPerfUs=us;s->lastPerfSamples=samples;s->lastBytes=bytes;s->prevHudFrames=f;s->lastHud=now;
                s->visual.stats(wnd,std::move(v));
            }
        }
        if(s->stopping)s->disconnect();
        return 0;
    case WM_ERASEBKGND:return 1;
    case WM_PAINT:{
        PAINTSTRUCT ps{};auto dc=BeginPaint(wnd,&ps);RECT r{};GetClientRect(wnd,&r);
        if(s->isPyro&&nshown.load())s->pyro->paint(dc,r);
        else if(s->software&&nshown.load())s->soft.paint(dc,r);
        else if(!nshown.load())s->visual.waiting(wnd,dc,r,s->p.name,s->connected);
        EndPaint(wnd,&ps);return 0;
    }
    case WM_KEYDOWN:case WM_SYSKEYDOWN:
        if(s->menu&&s->menu->key(wnd,msg,wp,lp))return 0;
        if(wp=='U'&&s->connected&&opt(s->p.ml,L"usbforwarding",0)&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)){
            if(!(lp&(1L<<30)))PostMessageW(wnd,WM_SYSCOMMAND,0x1e20,0);return 0;}
        if(wp=='F'&&s->connected&&opt(s->p.ml,L"fileClipboardSync",0)&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)){
            if(!(lp&(1L<<30)))PostMessageW(wnd,WM_SYSCOMMAND,0x1e10,0);return 0;
        }
        if(wp=='Q'&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)){s->disconnect();return 0;}
        break;
    case WM_APP+514:if(s->menu)s->menu->close();moonReleaseInput();moonStopClipboard(wnd);return 0;
    case WM_APP+515:
        moonInputConnected(wnd);
        moonStartClipboard(wnd,s->p);
        if(!nshown.load())InvalidateRect(wnd,nullptr,FALSE);
        return 0;
    case refresh:return 0;
    }
    if(s->connected&&!s->cancelled()){
        if(s->menu&&s->menu->pointer(wnd,msg,wp,lp))return 0;
        if(moonInput(wnd,msg,wp,lp,s->width,s->height))return 0;
    }
    return DefWindowProcW(wnd,msg,wp,lp);
}
HWND makeWindow(Session& s,HWND parent){
    const wchar_t* klass=L"Mirrorage.NativeMoonStream"; WNDCLASSEXW c{sizeof(c)};
    c.lpfnWndProc=streamProc; c.hInstance=GetModuleHandleW(nullptr);c.hCursor=LoadCursorW(nullptr,IDC_ARROW);
    c.hIcon=LoadIconW(c.hInstance,MAKEINTRESOURCEW(101));c.lpszClassName=klass;
    if(!RegisterClassExW(&c)&&GetLastError()!=ERROR_CLASS_ALREADY_EXISTS)return nullptr;
    MONITORINFO mon{sizeof(mon)}; if(!GetMonitorInfoW(MonitorFromWindow(parent,MONITOR_DEFAULTTOPRIMARY),&mon))return nullptr;
    const auto& r=s.p.ml.window==2?mon.rcMonitor:mon.rcWork;
    DWORD style=s.p.ml.window==0?WS_OVERLAPPEDWINDOW:WS_POPUP;
    const int mw=r.right-r.left,mh=r.bottom-r.top;
    int w=mw,h=mh;
    if(s.p.ml.window==0){w=std::min(s.p.ml.width,static_cast<int>(mw*.86));h=std::min(s.p.ml.height,static_cast<int>(mh*.86));}
    auto label=s.p.ml.app+L" · "+s.p.name+L" | Mirrorage";
    return CreateWindowExW(WS_EX_APPWINDOW,klass,label.c_str(),style,r.left+(mw-w)/2,r.top+(mh-h)/2,w,h,nullptr,nullptr,c.hInstance,&s);
}
bool hdrDisplay(HWND window,DXGI_OUTPUT_DESC1* info=nullptr){
    HMONITOR wanted=MonitorFromWindow(window,MONITOR_DEFAULTTOPRIMARY);
    Microsoft::WRL::ComPtr<IDXGIFactory1> fac;
    if(FAILED(CreateDXGIFactory1(IID_PPV_ARGS(fac.GetAddressOf()))))return false;
    for(UINT i=0;;++i){
        Microsoft::WRL::ComPtr<IDXGIAdapter1> gpu;if(FAILED(fac->EnumAdapters1(i,gpu.GetAddressOf())))break;
        for(UINT n=0;;++n){
            Microsoft::WRL::ComPtr<IDXGIOutput> out; if(FAILED(gpu->EnumOutputs(n,out.GetAddressOf())))break;
            Microsoft::WRL::ComPtr<IDXGIOutput6> o6;if(FAILED(out.As(&o6)))continue;
            DXGI_OUTPUT_DESC1 d{};if(SUCCEEDED(o6->GetDesc1(&d))&&d.Monitor==wanted){
                if(info) *info=d;
                return d.ColorSpace==DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
            }
        }
    }
    return false;
}
int videoMask(Session& s,int w,int h){
    const auto& m=s.p.ml;if(m.codec==4)return (!m.hdr&&!m.yuv444&&m.decoder!=2&&MoonPyroVideo::available())?VIDEO_FORMAT_PYROWAVE:0;
    if(m.decoder!=2)enumerateAdapters(s);
    auto hw=[&](int fmt){return m.decoder!=2&&std::any_of(s.adapters.begin(),s.adapters.end(),[&](int a){return MoonSoftVideo::supportsHardware(fmt,a,w,h);});};
    int mask=0;bool hwOlder=false,av1hw=false;
    for(int family=1;family<=3;++family){
        if(m.codec&&m.codec!=family)continue;
        if(m.hdr&&(family==1||m.decoder==2))continue;
        int f=family==1?(m.yuv444?VIDEO_FORMAT_H264_HIGH8_444:VIDEO_FORMAT_H264):
              family==2?(m.hdr?(m.yuv444?VIDEO_FORMAT_H265_REXT10_444:VIDEO_FORMAT_H265_MAIN10):(m.yuv444?VIDEO_FORMAT_H265_REXT8_444:VIDEO_FORMAT_H265)):
                        (m.hdr?(m.yuv444?VIDEO_FORMAT_AV1_HIGH10_444:VIDEO_FORMAT_AV1_MAIN10):(m.yuv444?VIDEO_FORMAT_AV1_HIGH8_444:VIDEO_FORMAT_AV1_MAIN8));
        bool gpu=hw(f);if(family==3)av1hw=gpu;else hwOlder|=gpu;
        if(gpu||(!m.hdr&&m.decoder!=1&&MoonSoftVideo::supports(f)))mask|=f;
    }
    // Prefer an older codec decoded in hardware over CPU AV1 on a low-power laptop.
    if(!m.codec&&hwOlder&&!av1hw)mask&=~VIDEO_FORMAT_MASK_AV1;
    return mask;
}
void network(Session& s){
    struct Apartment {HRESULT hr=RoInitialize(RO_INIT_MULTITHREADED);~Apartment(){if(SUCCEEDED(hr))RoUninitialize();}} apartment;
    const MoonOpts& m=s.p.ml;
    STREAM_CONFIGURATION cfg{};LiInitializeStreamConfiguration(&cfg);
    cfg.width=m.width;cfg.height=m.height;cfg.fps=m.fps;cfg.bitrate=m.bitrate;
    {
        MONITORINFOEXW mi{};mi.cbSize=sizeof(mi);DEVMODEW dm{};dm.dmSize=sizeof(dm);
        if(GetMonitorInfoW(MonitorFromWindow(s.wnd,MONITOR_DEFAULTTOPRIMARY),&mi)&&EnumDisplaySettingsW(mi.szDevice,ENUM_CURRENT_SETTINGS,&dm)){
            if(dm.dmDisplayFrequency>1)cfg.clientRefreshRateX100=static_cast<int>(dm.dmDisplayFrequency)*100;
            if(opt(m,L"followScreenResolution",0)){cfg.width=dm.dmPelsWidth;cfg.height=dm.dmPelsHeight;}
            if(opt(m,L"followScreenFps",0)&&dm.dmDisplayFrequency>1)cfg.fps=dm.dmDisplayFrequency;
        }
    }
    const int baseWidth=cfg.width,baseHeight=cfg.height;
    if(opt(m,L"streamresolutionscale",0)){int pct=std::clamp(opt(m,L"streamresolutionscaleratio",100),20,100);cfg.width=std::max(128,cfg.width*pct/200*2);cfg.height=std::max(128,cfg.height*pct/200*2);}
    const int formats=videoMask(s,cfg.width,cfg.height);
    if(!formats&&m.codec==4){s.fail(tr(L"PyroWave 实验模式需要可选编解码模块及 Vulkan 显卡；当前支持 SDR、4:2:0。",L"Experimental PyroWave mode requires the optional codec module and a Vulkan GPU; SDR 4:2:0 only."));return;}
    if(!formats){s.fail(m.hdr?tr(L"HDR 需要匹配的 10 位硬件解码和 HDR 显示器。",L"HDR requires compatible 10-bit hardware decoding and an HDR display."):tr(L"当前解码方式不支持所选编码或尺寸。请改用自动。",L"The selected decoder cannot handle this codec or resolution. Select Auto."));return;}
    s.pacing=opt(m,L"framepacing",0)!=0;s.fps=cfg.fps;
    int packet=opt(m,L"packetsize",0);cfg.packetSize=packet?std::clamp(packet,256,65504)/16*16:1392;
    // common-c caps AUTO for a remote host, overwriting an explicitly selected MTU.
    cfg.streamingRemotely=packet?STREAM_CFG_LOCAL:STREAM_CFG_AUTO;cfg.encryptionFlags=ENCFLG_ALL;
    cfg.enableMic=opt(m,L"microphone",0)!=0;if(m.codec==4)cfg.colorRange=COLOR_RANGE_FULL;cfg.supportedVideoFormats=formats;cfg.hdrMode=m.hdr?opt(m,L"hdrmode",1):0;cfg.colorSpace=m.hdr?COLORSPACE_REC_2020:COLORSPACE_REC_709;
    cfg.videoFecPercentage=std::clamp(opt(m,L"fecPercentage",-2),-2,100);
    if(cfg.videoFecPercentage>=0)cfg.videoFecPercentage=std::clamp(opt(m,L"fixedFecPercentage",cfg.videoFecPercentage),0,100);
    static const int audioCfg[]{AUDIO_CONFIGURATION_STEREO,AUDIO_CONFIGURATION_51_SURROUND,AUDIO_CONFIGURATION_71_SURROUND,static_cast<int>(AUDIO_CONFIGURATION_714_SURROUND)};
    cfg.audioConfiguration=audioCfg[std::clamp(m.audio,0,3)];
    s.width=cfg.width;s.height=cfg.height;
    int gamepads=0;for(DWORD i=0;i<4;i++){XINPUT_STATE st{};if(XInputGetState(i,&st)==ERROR_SUCCESS)gamepads|=1<<i;}
    MoonLaunch response;
    if(s.cancelled())return;
    std::string query=LiGetLaunchUrlQueryParameters();
    if(m.hdr&&opt(m,L"hdrbrightnessmode",0)==1){
        DXGI_OUTPUT_DESC1 d{};
        if(hdrDisplay(s.wnd,&d)&&d.MaxLuminance>0&&d.MinLuminance>=0&&d.MaxFullFrameLuminance>0&&
           d.MinLuminance<=d.MaxFullFrameLuminance&&d.MaxFullFrameLuminance<=d.MaxLuminance){
            std::ostringstream nits;nits.imbue(std::locale::classic());nits<<std::fixed<<std::setprecision(6)
                <<"&maxBrightness="<<d.MaxLuminance<<"&minBrightness="<<d.MinLuminance
                <<"&maxAverageBrightness="<<d.MaxFullFrameLuminance;
            query+=nits.str();
        }else moonDiagNotice(tr(L"本机屏幕未报告有效 HDR 亮度；本次使用主机亮度。",L"The display did not report valid HDR luminance. Using host luminance."));
    }
    auto launched=moonLaunch(s.p,baseWidth,baseHeight,cfg.fps,SURROUNDAUDIOINFO_FROM_AUDIO_CONFIGURATION(cfg.audioConfiguration),gamepads,query,response);
    if(!launched.ok){s.fail(launched.message);return;}
    if(s.cancelled())return;
    SERVER_INFORMATION si{};LiInitializeServerInformation(&si);
    si.address=response.address.c_str();si.serverInfoAppVersion=response.serverInfoAppVersion.c_str();
    si.serverInfoGfeVersion=response.serverInfoGfeVersion.empty()?nullptr:response.serverInfoGfeVersion.c_str();
    si.rtspSessionUrl=response.rtspSessionUrl.empty()?nullptr:response.rtspSessionUrl.c_str();
    si.serverCodecModeSupport=response.serverCodecModeSupport;
    std::memcpy(cfg.remoteInputAesKey,response.remoteInputAesKey.data(),16);std::memcpy(cfg.remoteInputAesIv,response.remoteInputAesIv.data(),16);
    DECODER_RENDERER_CALLBACKS dr{};LiInitializeVideoCallbacks(&dr);dr.setup=videoSetup;dr.submitDecodeUnit=submit;if(m.codec==4)dr.capabilities|=CAPABILITY_PYROWAVE;
    AUDIO_RENDERER_CALLBACKS ar{};LiInitializeAudioCallbacks(&ar);moonConfigureAudio(ar,m);
    CONNECTION_LISTENER_CALLBACKS cl{};LiInitializeConnectionCallbacks(&cl);cl.connectionTerminated=terminated;cl.connectionStatusUpdate=moonDiagQuality;cl.stageFailed=stageFailed;cl.logMessage=diagnostic;cl.rumble=moonControllerRumble; if(opt(m,L"textClipboardSync",0)||opt(m,L"imageClipboardSync",0)||opt(m,L"fileClipboardSync",0))cl.clipboardData=moonClipboardReceived;
    cl.cursorUpdate=moonCursorUpdate;
    s.connecting=true;int rc=LiStartConnection(&si,&cfg,&cl,&dr,&ar,&s,0,&s,0);s.connecting=false;
    SecureZeroMemory(cfg.remoteInputAesKey,sizeof(cfg.remoteInputAesKey));SecureZeroMemory(response.remoteInputAesKey.data(),16);
    if(rc){if(!s.cancelled()){auto stage=s.failedStage.load();std::string a=stage>=0?LiGetStageName(stage):"session";s.fail(tr(L"原生串流连接失败：",L"Native streaming connection failed: ")+std::wstring(a.begin(),a.end())+L" ("+std::to_wstring(rc)+L")");}return;}
    s.abr.start(moonPeer(s.p.host,s.p.port),cfg.bitrate,opt(m,L"sunshineabr",0)!=0);
    s.connected=true;
    if(cfg.enableMic&&!moonStartMicrophone(m)){
        s.micFallback=true;moonDiagNotice(tr(L"无法建立加密麦克风连接；本次仅播放主机声音。",L"Encrypted microphone connection failed. Host audio only."));
        // The optional microphone must fail closed without breaking ordinary Sunshine playback.
        std::fputs("MRG_SUNSHINE_WARNING Microphone unavailable; continuing with microphone OFF.",stderr);std::fputc(10,stderr);
    }
    SendMessageW(s.wnd,WM_APP+515,0,0);
    const auto start=GetTickCount64();
    {std::unique_lock<std::mutex> lock(s.wakeMu);while(!s.cancelled()){
        s.wakeCv.wait_for(lock,std::chrono::milliseconds(100));
        if(!nshown.load()&&GetTickCount64()-start>20000){s.fail(tr(L"主机会话已建立，20 秒内未能显示第一帧。",L"The host session is established, but no frame appeared within 20 seconds."));break;}
    }}
    // Let the window thread release all forwarded keys before the transport shuts down.
    s.connected=false;
    SendMessageW(s.wnd,WM_APP+514,0,0);
    s.usb.stop();
    moonStopMicrophone();
    LiStopConnection();s.abr.stop();
    bool clean;{std::lock_guard<std::mutex> lock(s.em);clean=s.err.empty();}
    if(clean&&(s.gracefulExit||s.stopping)&&(s.forceQuit||opt(m,L"quitAppAfter",0))){
        auto q=moonQuit(moonPeer(s.p.host,s.p.port),m.appId);
        if(!q.ok)s.fail(tr(L"串流已关闭，主机应用仍在运行：",L"Stream closed; the host application is still running: ")+q.message);
        else if(q.currentGame==0)std::fputs("MRG_SUNSHINE_APP_QUIT verified\n",stderr);
    }
}
} // namespace
MoonStreamStats moonNativeStats(){
    MoonStreamStats st;st.decoded=ndecoded;st.presented=nshown;moonIoStats(st.audioPackets,st.audioFrames,st.inputEvents);return st;
}
void moonInterruptNative(){
    std::lock_guard<std::mutex> lock(activeMu);
    if(active){active->disconnect();if(active->connecting)LiInterruptConnection();}
}
int moonRunNative(const HostPrf& profile,HWND parent,std::atomic<bool>& stopping,std::wstring& error){
    // Existing isolated stream-test mode: report the actual DLL locale only to the test log.
    if(GetEnvironmentVariableW(L"MIRRORAGE_TEST_STREAM_REPORT",nullptr,0))
        std::fputs(localeEnglish()?"MRG_SUNSHINE_UI_LANGUAGE=en\n":"MRG_SUNSHINE_UI_LANGUAGE=zh-CN\n",stderr);
    bool expected=false;if(!occupied.compare_exchange_strong(expected,true)){error=tr(L"已有本地串流会话",L"A local streaming session is already active");return -1;}
    struct Busy{~Busy(){occupied=false;}} busy;
    ndecoded=0;nshown=0;Session s(profile,stopping);
    s.showStats=profile.ml.stats;s.menu=std::make_unique<MoonSessionMenu>(opt(profile.ml,L"overlaymenuplacement",1),opt(profile.ml,L"fileClipboardSync",0)!=0,opt(profile.ml,L"usbforwarding",0)!=0,opt(profile.ml,L"quitAppAfter",0)!=0);
    moonResetInput();moonConfigureInput(profile.ml);
    s.wnd=makeWindow(s,parent);if(!s.wnd){error=tr(L"无法创建 Mirrorage 串流窗口",L"Unable to create the Mirrorage stream window");return -1;}
    if(profile.ml.hdr&&!hdrDisplay(s.wnd)){DestroyWindow(s.wnd);error=tr(L"串流窗口所在显示器没有启用 Windows HDR。",L"Windows HDR is disabled on the streaming display.");return -1;}
    {std::lock_guard<std::mutex> lock(activeMu);active=&s;}
    if(opt(profile.ml,L"fileClipboardSync",0))if(auto menu=GetSystemMenu(s.wnd,FALSE)){
        AppendMenuW(menu,MF_SEPARATOR,0,nullptr);AppendMenuW(menu,MF_STRING,0x1e10,tr(L"发送选定文件…  Ctrl+Alt+Shift+F",L"Send files…  Ctrl+Alt+Shift+F"));
    }
    if(opt(profile.ml,L"usbforwarding",0))if(auto menu=GetSystemMenu(s.wnd,FALSE))
        AppendMenuW(menu,MF_STRING,0x1e20,tr(L"本机 USB 转发…  Ctrl+Alt+Shift+U",L"USB forwarding…  Ctrl+Alt+Shift+U"));
    moonStyleStreamFrame(s.wnd);moonDiagBegin(s.wnd,profile.ml);
    ShowWindow(s.wnd,SW_SHOWNORMAL);UpdateWindow(s.wnd);
    SetTimer(s.wnd,1,16,nullptr);
    if(opt(profile.ml,L"keepawake",1))SetThreadExecutionState(ES_CONTINUOUS|ES_DISPLAY_REQUIRED|ES_SYSTEM_REQUIRED);
    std::thread transport([&]{try{network(s);}catch(...){s.fail(tr(L"原生串流初始化失败",L"Native streaming initialization failed"));}
        s.done=true;PostMessageW(s.wnd,refresh,0,0);});
    while(!s.done){
        MsgWaitForMultipleObjectsEx(0,nullptr,100,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
        MSG msg{};while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
            if(msg.message==WM_QUIT)s.disconnect();else {TranslateMessage(&msg);DispatchMessageW(&msg);}
        }
        if(s.cancelled()&&s.connecting)LiInterruptConnection();
    }
    s.usb.stop();transport.join();{std::lock_guard<std::mutex> lock(activeMu);active=nullptr;}
    KillTimer(s.wnd,1);moonDiagEnd();s.visual.close();moonResetInput();s.bridge.close();DestroyWindow(s.wnd);
    SetThreadExecutionState(ES_CONTINUOUS);
    error=s.err;
    if(!error.empty()&&(s.failedStage.load()>=0||s.failedCode.load()!=0))error+=moonDiagPorts(s.failedStage.load(),s.failedCode.load(),opt(profile.ml,L"detectNetworkBlocking",0)!=0);
    return error.empty()?0:-1;
}
} // namespace mrg
