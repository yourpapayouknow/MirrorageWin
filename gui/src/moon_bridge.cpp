// A versioned, process-local transport plugin loaded only by a Sunshine session
// in the existing Rust backend. There is precisely one session per process.
#include "head.h"
#include "moon_backend.h"
#include "moon_stream.h"
#include "moon_wire.h"
#include <roapi.h>
namespace {std::atomic<bool> stopping{false};}
extern "C" __declspec(dllexport) int mrg_moon_run_v1(const char* buf,size_t len,wchar_t* msg,size_t cap) noexcept {
    auto error=[&](std::wstring_view t){if(msg&&cap){auto n=std::min(cap-1,t.size());t.copy(msg,n);msg[n]=0;}};
    if(!buf||!len||len>65536){error(mrg::tr(L"无效的串流配置",L"Invalid streaming configuration"));return -1;}
    struct Apartment {HRESULT h=RoInitialize(RO_INIT_MULTITHREADED);~Apartment(){if(SUCCEEDED(h))RoUninitialize();}} apartment;
    try {auto p=mrg::moonDecodeSession(std::string(buf,len));auto bad=mrg::moonValidate(p);
        if(!bad.empty()){error(bad);return -1;}if(stopping.load())return 0;
        std::wstring why;int result=mrg::moonRunNative(p,nullptr,stopping,why);error(why);return result;
    }catch(...){error(mrg::tr(L"串流配置无效或本机资源不足",L"Invalid streaming configuration or insufficient local resources"));return -1;}
}
extern "C" __declspec(dllexport) void mrg_moon_stop_v1() noexcept {stopping.store(true);mrg::moonInterruptNative();}
extern "C" __declspec(dllexport) void mrg_moon_stats_v1(uint64_t* out) noexcept {
    if(!out)return;auto s=mrg::moonNativeStats();out[0]=s.decoded;out[1]=s.presented;out[2]=s.audioPackets;out[3]=s.audioFrames;out[4]=s.inputEvents;
}
