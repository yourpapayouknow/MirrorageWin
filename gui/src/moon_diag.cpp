#include "head.h"
#include "moon_diag.h"
#include "moon_visual.h"
#include <Limelight.h>
namespace mrg {
namespace {
struct State {
    HWND owner{}; bool quality{},configuration{};
    ULONGLONG nextUpdate{},until{}; std::wstring notice;
    std::atomic<int> status{CONN_STATUS_OKAY};std::mutex mu;
} s;
bool option(const MoonOpts& o,const wchar_t* key,bool def){
    auto i=o.advanced.find(key);return i==o.advanced.end()?def:(i->second==L"true"||i->second==L"1");
}
std::wstring ports(unsigned f) {
    char buf[192]{}; LiStringifyPortFlags(f,", ",buf,sizeof(buf));
    return std::wstring(buf,buf+std::char_traits<char>::length(buf));
}
}
void moonDiagBegin(HWND w,const MoonOpts& m){
    moonDiagEnd();s.owner=w;s.quality=option(m,L"connectionWarnings",true);
    s.configuration=option(m,L"configurationWarnings",true);s.nextUpdate=0;
    s.status=CONN_STATUS_OKAY;
}
void moonDiagQuality(int status){s.status.store(status,std::memory_order_relaxed);}
void moonDiagNotice(const wchar_t* message){
    if(!message)return;std::lock_guard<std::mutex> guard(s.mu);s.notice=message;s.until=GetTickCount64()+7000;
}
void moonDiagTick(MoonStreamVisual& visual){
    const auto now=GetTickCount64();if(!s.owner||now<s.nextUpdate)return;s.nextUpdate=now+200;
    std::wstring t;
    if(GetForegroundWindow()==s.owner&&!IsIconic(s.owner)){
        if(s.quality&&s.status.load(std::memory_order_relaxed)==CONN_STATUS_POOR)t=tr(L"网络丢帧较多，建议降低码率",L"High packet loss. Lower the bitrate.");
        if(t.empty()&&s.configuration){std::lock_guard<std::mutex> g(s.mu);if(now<s.until)t=s.notice;}
    }
    visual.notice(s.owner,t);
}
void moonDiagEnd(){
    s.owner=nullptr;std::lock_guard<std::mutex> g(s.mu);s.notice.clear();s.until=0;
}
std::wstring moonDiagPorts(int stage,int code,bool publicTest){
    const unsigned suspected=stage>=0?LiGetPortFlagsFromStage(stage):LiGetPortFlagsFromTerminationErrorCode(code);
    if(!suspected)return {};
    std::wstring result=tr(L"；相关默认端口：",L"; related default ports: ")+ports(suspected);
    // Disabled by default. The setting explicitly names this public reference host.
    // No address, credentials or other data from the paired PC is sent.
    if(publicTest){
        unsigned failed=LiTestClientConnectivity("qt.conntest.moonlight-stream.org",443,suspected);
        if(failed==ML_TEST_RESULT_INCONCLUSIVE)result+=tr(L"；公共诊断服务不可用，无法定位拦截位置",L"; the public test service is unavailable");
        else if(failed)result+=tr(L"；本机到公共测试端点的阻塞端口：",L"; blocked ports from this PC: ")+ports(failed);
        else result+=tr(L"；本机到公共测试端点畅通，请核对实际主机与中间网络",L"; the public test endpoint is reachable. Check the host and network path");
    }
    return result;
}
}
