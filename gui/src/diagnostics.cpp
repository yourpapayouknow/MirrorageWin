#include "diagnostics.h"
#include "mrg_locale.h"
#include <deque>
#include <winver.h>
#include <cerrno>

namespace mrg::diagnostics {
namespace {
constexpr DWORD maxBytes=10*1024*1024;
constexpr long long day=24LL*60*60*10000000;
std::mutex recentLock;
std::map<std::pair<int,int>,ULONGLONG> recent;
struct Spec {const wchar_t* level;const wchar_t* module;const wchar_t* name;const wchar_t* description;const wchar_t* english;bool code=false;};
constexpr Spec specs[]={
    {L"INFO",L"app",L"APP_START",L"应用已启动",L"Application started"},
    {L"ERROR",L"config",L"CONFIG_SAVE",L"配置保存失败",L"Failed to save configuration"},
    {L"WARN",L"backend",L"BACKEND_MISSING",L"后端未定位",L"Backend not located"},
    {L"INFO",L"applevnc",L"SESSION_START",L"启动远程桌面",L"Remote desktop started"},
    {L"INFO",L"rdp",L"SESSION_START",L"启动 RDP 远程桌面",L"RDP session started"},
    {L"INFO",L"moonlight",L"SESSION_START",L"启动 Sunshine 串流",L"Sunshine stream started"},
    {L"INFO",L"file",L"TRANSFER_START",L"启动文件传输",L"File transfer started"},
    {L"INFO",L"video",L"DECODE_TEST",L"启动离线解码测试",L"Offline decode test started"},
    {L"INFO",L"cursor",L"IMPORT_START",L"启动光标主题导入",L"Cursor theme import started"},
    {L"ERROR",L"backend",L"START_FAILED",L"后端进程启动失败",L"Backend process launch failed"},
    {L"INFO",L"session",L"CONNECT",L"正在连接主机",L"Connecting to host"},
    {L"INFO",L"session",L"NEGOTIATE",L"正在协商媒体流",L"Negotiating media streams"},
    {L"INFO",L"session",L"WINDOW_READY",L"桌面窗口已就绪",L"Desktop window ready"},
    {L"INFO",L"video",L"FIRST_FRAME",L"首帧已呈现",L"First frame presented"},
    {L"INFO",L"session",L"SESSION_END",L"会话已结束",L"Session ended",true},
    {L"ERROR",L"session",L"SESSION_FAILED",L"会话异常退出",L"Session ended abnormally",true},
    {L"INFO",L"network",L"PROBE_OK",L"连接探测成功",L"Connection probe succeeded"},
    {L"WARN",L"network",L"PROBE_FAILED",L"连接探测失败",L"Connection probe failed"},
    {L"INFO",L"moonlight",L"PAIR_OK",L"主机认证成功",L"Host authentication succeeded"},
    {L"ERROR",L"moonlight",L"PAIR_FAILED",L"主机认证失败",L"Host authentication failed"},
    {L"INFO",L"moonlight",L"APPS_OK",L"已获取应用目录",L"Application catalog loaded"},
    {L"WARN",L"moonlight",L"APPS_FAILED",L"应用目录获取失败",L"Application catalog could not be loaded"},
    {L"INFO",L"moonlight",L"DISPLAYS_OK",L"已读取显示器列表",L"Display list loaded"},
    {L"WARN",L"moonlight",L"DISPLAYS_FAILED",L"显示器列表获取失败",L"Display list could not be loaded"},
    {L"INFO",L"moonlight",L"STATUS_OK",L"主机状态已获取",L"Host status retrieved"},
    {L"WARN",L"moonlight",L"STATUS_FAILED",L"主机状态获取失败",L"Host status unavailable"},
    {L"INFO",L"moonlight",L"QUIT_OK",L"主机应用已退出",L"Host application exited"},
    {L"WARN",L"moonlight",L"QUIT_FAILED",L"退出主机应用失败",L"Host app quit failed"},
    {L"INFO",L"security",L"CERT_ACCEPTED",L"已确认主机证书",L"Host certificate accepted"},
    {L"INFO",L"security",L"CERT_REJECTED",L"已拒绝主机证书",L"Host certificate rejected"},
    {L"WARN",L"security",L"CERT_ENDED",L"证书确认时会话已结束",L"Session ended during certificate confirmation"},
    {L"ERROR",L"security",L"AUTH_FAILED",L"认证或凭据操作失败",L"Authentication or credential operation failed"},
    {L"WARN",L"network",L"CONNECTION_ERROR",L"连接或协商发生异常",L"Connection or media negotiation error"},
    {L"WARN",L"clipboard",L"CLIPBOARD_FAILED",L"剪贴板同步失败",L"Clipboard synchronization failed"},
    {L"WARN",L"file",L"FILE_FAILED",L"文件操作失败",L"File operation failed"},
    {L"ERROR",L"video",L"DECODE_FAILED",L"视频解码或呈现失败",L"Video decoding or presentation failed"},
    {L"WARN",L"audio",L"AUDIO_FAILED",L"音频或麦克风异常",L"Audio or microphone error"},
    {L"WARN",L"input",L"HOOK_FAILED",L"输入捕获操作失败",L"Input capture failed"},
    {L"WARN",L"session",L"FALLBACK",L"发生可恢复异常，已尝试兼容路径",L"Recoverable error; compatibility path attempted"},
    {L"ERROR",L"backend",L"WORKER_ERROR",L"后端报告错误（原始信息省略）",L"Backend reported an error (original details omitted)"},
    {L"INFO",L"moonlight",L"VIDEO_READY",L"视频流已协商",L"Video stream negotiated"},
    {L"INFO",L"moonlight",L"APP_QUIT",L"已确认主机应用退出",L"Host application exit verified"}
};
static_assert(std::size(specs)==MoonQuit+1);
struct Entry {long long time=0; std::wstring iso; Event event=Start; int code=0;};
struct Handle {
    HANDLE h=INVALID_HANDLE_VALUE;
    ~Handle(){if(h!=INVALID_HANDLE_VALUE)CloseHandle(h);}
};
long long ticks(const FILETIME& t){return (static_cast<long long>(t.dwHighDateTime)<<32)|t.dwLowDateTime;}
long long now(){FILETIME t{};GetSystemTimeAsFileTime(&t);return ticks(t);}
Entry stamped(Event event,int code){
    FILETIME ft{};GetSystemTimeAsFileTime(&ft);SYSTEMTIME utc{},local{};FileTimeToSystemTime(&ft,&utc);
    int offset=0;local=utc;
    if(SystemTimeToTzSpecificLocalTimeEx(nullptr,&utc,&local)){
        FILETIME lt{},ut{};if(SystemTimeToFileTime(&local,&lt)&&SystemTimeToFileTime(&utc,&ut))
            offset=static_cast<int>((ticks(lt)-ticks(ut))/600000000LL);
    }
    wchar_t s[40]{};swprintf_s(s,L"%04u-%02u-%02uT%02u:%02u:%02u.%03u%c%02d:%02d",
        local.wYear,local.wMonth,local.wDay,local.wHour,local.wMinute,local.wSecond,local.wMilliseconds,
        offset<0?L'-':L'+',abs(offset)/60,abs(offset)%60);
    return {ticks(ft),s,event,code};
}
// The timestamp is checked lexically and converted to UTC for rolling retention.
// Only exact ISO 8601 fields (including offset), no arbitrary prefixes.
long long parseTime(std::wstring_view s){
    if(s.size()!=29||s[4]!=L'-'||s[7]!=L'-'||s[10]!=L'T'||s[13]!=L':'||s[16]!=L':'||
       s[19]!=L'.'||(s[23]!=L'+'&&s[23]!=L'-')||s[26]!=L':')return 0;
    auto number=[&](size_t off,size_t n){int v=0;for(size_t i=off;i<off+n;++i){if(s[i]<L'0'||s[i]>L'9')return -1;v=v*10+s[i]-L'0';}return v;};
    int y=number(0,4),m=number(5,2),d=number(8,2),h=number(11,2),min=number(14,2),
        sec=number(17,2),ms=number(20,3),oh=number(24,2),om=number(27,2);
    if(y<2000||m<=0||m>12||d<=0||d>31||h<0||h>23||min<0||min>59||sec<0||sec>59||
        ms<0||oh<0||oh>14||om<0||om>59||(oh==14&&om))return 0;
    SYSTEMTIME st{WORD(y),WORD(m),0,WORD(d),WORD(h),WORD(min),WORD(sec),WORD(ms)};
    FILETIME ft{};if(!SystemTimeToFileTime(&st,&ft))return 0;
    return ticks(ft)-(s[23]==L'-'?-1LL:1LL)*(oh*60+om)*600000000LL;
}
std::wstring formatted(const Entry& e,bool display=false){
    const Spec& s=specs[e.event];
    return e.iso+L"\t"+s.level+L"\t"+s.module+L"\t"+s.name+
        (s.code?L"="+std::to_wstring(e.code):L"")+L"\t"+(display?tr(s.description,s.english):s.description);
}
bool signedInteger(std::wstring_view v,int& result){
    if(v.empty()||v.size()>11)return false;
    size_t n=v.front()==L'-'?1:0;if(n==v.size())return false;
    for(;n<v.size();++n)if(v[n]<L'0'||v[n]>L'9')return false;
    try{auto p=std::stoll(std::wstring(v));if(p<INT_MIN||p>INT_MAX)return false;result=static_cast<int>(p);return true;}catch(...){return false;}
}
bool parse(std::wstring_view s,Entry& e,long long current){
    const auto p1=s.find(L'\t'),p2=s.find(L'\t',p1+1),p3=s.find(L'\t',p2+1),p4=s.find(L'\t',p3+1);
    if(p1!=29||p2==s.npos||p3==s.npos||p4==s.npos)return false;
    const auto t=parseTime(s.substr(0,p1));if(!t||t<current-7*day||t>current+600000000LL)return false;
    const auto level=s.substr(p1+1,p2-p1-1),module=s.substr(p2+1,p3-p2-1),event=s.substr(p3+1,p4-p3-1);
    for(int i=0;i<=MoonQuit;++i){
        const Spec& spec=specs[i];if(level!=spec.level||module!=spec.module)continue;
        std::wstring_view name(spec.name);
        int code=0;
        if(spec.code) {
            if(event.substr(0,name.size())!=name||event.size()<=name.size()||event[name.size()]!=L'='||
                !signedInteger(event.substr(name.size()+1),code))continue;
        }else if(event!=name)continue;
        // History is never trusted: the stored summary (including anything
        // appended to it) is discarded and recreated from the typed event.
        e={t,std::wstring(s.substr(0,p1)),static_cast<Event>(i),code};return true;
    }
    return false;
}
std::filesystem::path path(){return appdir()/L"diagnostics.log";}
bool openStore(Handle& file){
    std::error_code ec;auto p=path();std::filesystem::create_directories(p.parent_path(),ec);
    if(ec)return false;
    for(int attempt=0;attempt<100;++attempt){
        file.h=CreateFileW(p.c_str(),GENERIC_READ|GENERIC_WRITE,0,nullptr,OPEN_ALWAYS,FILE_ATTRIBUTE_NORMAL,nullptr);
        if(file.h!=INVALID_HANDLE_VALUE)return true;
        if(GetLastError()!=ERROR_SHARING_VIOLATION)return false;Sleep(5);
    }
    return false;
}
bool readStore(const Handle& file,std::deque<Entry>& rows,std::string& original){
    LARGE_INTEGER size{};if(!GetFileSizeEx(file.h,&size)||size.QuadPart<0)return false;
    // Read only the bounded tail even for a corrupt/oversized historical file.
    LARGE_INTEGER start{};start.QuadPart=std::max(0LL,size.QuadPart-maxBytes);
    if(!SetFilePointerEx(file.h,start,nullptr,FILE_BEGIN))return false;
    original.resize(static_cast<size_t>(size.QuadPart-start.QuadPart));
    DWORD got=0;if(!original.empty()&&(!ReadFile(file.h,original.data(),static_cast<DWORD>(original.size()),&got,nullptr)||got!=original.size()))return false;
    size_t b=0;
    if(start.QuadPart){const auto n=original.find('\n');b=n==std::string::npos?original.size():n+1;}
    const auto t=now();
    while(b<original.size()){
        size_t n=original.find('\n',b);if(n==std::string::npos)break; // unfinished crash record
        if(n-b<4096){Entry e;if(parse(utftow(original.substr(b,n-b)),e,t))rows.push_back(std::move(e));}
        b=n+1;
    }
    std::stable_sort(rows.begin(),rows.end(),[](const Entry& a,const Entry& b){return a.time<b.time;});
    if(start.QuadPart)original.assign(1,'\0'); // force truncate even if no valid historical records remain
    return true;
}
bool writeStore(const Handle& f,const std::deque<Entry>& rows,const std::string& original){
    std::vector<std::string> encoded;size_t bytes=0;encoded.reserve(rows.size());
    for(const auto& row:rows){encoded.push_back(wtoutf(formatted(row))+ "\n");bytes+=encoded.back().size();}
    size_t first=0;while(bytes>maxBytes&&first<encoded.size())bytes-=encoded[first++].size();
    std::string body;body.reserve(bytes);
    for(;first<encoded.size();++first)body+=encoded[first];
    if(body==original)return true;
    LARGE_INTEGER beginning{};
    if(!SetFilePointerEx(f.h,beginning,nullptr,FILE_BEGIN))return false;
    DWORD written=0;
    if(!body.empty()&&(!WriteFile(f.h,body.data(),static_cast<DWORD>(body.size()),&written,nullptr)||written!=body.size()))return false;
    return SetEndOfFile(f.h)!=FALSE;
}
bool read(std::deque<Entry>& rows){
    Handle f;std::string original;if(!openStore(f)||!readStore(f,rows,original))return false;
    return true;
}
std::wstring logs(const std::deque<Entry>& rows,size_t limit){
    std::wstring out;size_t n=0;
    for(auto it=rows.rbegin();it!=rows.rend()&&n<limit;++it,++n)out+=formatted(*it,true)+L"\r\n";
    return out.empty()?tr(L"暂无日志",L"No logs"):out;
}
std::wstring fieldVersion(std::wstring* revision=nullptr){
    wchar_t exe[32768]{};GetModuleFileNameW(nullptr,exe,static_cast<DWORD>(std::size(exe)));
    DWORD handle=0;DWORD bytes=GetFileVersionInfoSizeW(exe,&handle);
    if(bytes){
        std::vector<BYTE> v(bytes);VS_FIXEDFILEINFO* info=nullptr;UINT n=0;
        if(GetFileVersionInfoW(exe,0,bytes,v.data())&&VerQueryValueW(v.data(),L"\\",reinterpret_cast<void**>(&info),&n)&&n>=sizeof(*info)&&info->dwSignature==0xfeef04bd){
            if(revision)*revision=std::to_wstring(LOWORD(info->dwFileVersionLS));
            return std::to_wstring(HIWORD(info->dwFileVersionMS))+L"."+std::to_wstring(LOWORD(info->dwFileVersionMS))+L"."+std::to_wstring(HIWORD(info->dwFileVersionLS));
        }
    }
    if(revision)*revision=tr(L"不可用",L"Unavailable");
    return tr(L"不可用",L"Unavailable");
}
}
std::wstring version(){return fieldVersion();}
std::wstring fields(){
    std::wstring rev;const auto ver=fieldVersion(&rev);
    std::wstring os=tr(L"不可用",L"Unavailable");OSVERSIONINFOW v{};v.dwOSVersionInfoSize=sizeof(v);
    using RtlVersion=LONG(WINAPI*)(OSVERSIONINFOW*);
    const auto rtl=reinterpret_cast<RtlVersion>(GetProcAddress(GetModuleHandleW(L"ntdll.dll"),"RtlGetVersion"));
    if(rtl&&rtl(&v)==0)os=std::to_wstring(v.dwMajorVersion)+L"."+std::to_wstring(v.dwMinorVersion)+L"."+std::to_wstring(v.dwBuildNumber);
    SYSTEM_INFO sys{};GetNativeSystemInfo(&sys);const wchar_t* arch=tr(L"不可用",L"Unavailable");
    switch(sys.wProcessorArchitecture){case PROCESSOR_ARCHITECTURE_AMD64:arch=L"x64";break;case PROCESSOR_ARCHITECTURE_ARM64:arch=L"ARM64";break;case PROCESSOR_ARCHITECTURE_INTEL:arch=L"x86";break;case PROCESSOR_ARCHITECTURE_ARM:arch=L"ARM";break;}
    return tr(L"应用名称：Mirrorage\r\n应用版本：",L"App name: Mirrorage\r\nApp version: ")+ver+
        tr(L"\r\n构建号：",L"\r\nBuild number: ")+rev+
        tr(L"\r\n运行平台：Windows\r\n系统版本：",L"\r\nRuntime platform: Windows\r\nOS version: ")+os+
        tr(L"\r\nCPU架构：",L"\r\nCPU architecture: ")+arch+
        tr(L"\r\n应用语言：简体中文（zh-CN）",L"\r\nApp language: English (en)");
}
bool prune(){
    Handle f;std::deque<Entry> rows;std::string old;
    return openStore(f)&&readStore(f,rows,old)&&writeStore(f,rows,old);
}
bool clear(){
    std::lock_guard<std::mutex> guard(recentLock);recent.clear();
    Handle f;
    return openStore(f)&&writeStore(f,{}," ");
}
bool record(Event event,int code){
    if(event<Start||event>MoonQuit)return false;if(!specs[event].code)code=0;
    // Avoid touching the disk on every failing frame or audio packet. The
    // file-level check below still governs independent process writers.
    const bool throttled=std::wcscmp(specs[event].level,L"INFO")!=0;
    std::unique_lock<std::mutex> guard(recentLock);
    if(throttled){
        const auto stamp=GetTickCount64();auto key=std::make_pair(int(event),code);
        auto it=recent.find(key);if(it!=recent.end()&&stamp-it->second<5000)return false;
        if(recent.size()>=256)recent.clear();recent[key]=stamp;
    }
    Handle f;std::deque<Entry> rows;std::string old;
    if(!openStore(f)||!readStore(f,rows,old))return false;
    Entry entry=stamped(event,code);
    // Rate limit repeated warnings from a failed frame/packet.
    for(auto it=rows.rbegin();throttled&&it!=rows.rend()&&entry.time-it->time<5*10000000LL;++it){
        if(it->event==event&&it->code==code){writeStore(f,rows,old);return false;}
    }
    rows.push_back(std::move(entry));
    return writeStore(f,rows,old);
}
bool recordLine(std::wstring_view s){
    // Whitelist operation types rather than trying to recognize every possible
    // password, host, account, URL, clipboard, path or request representation.
    auto prefix=[&](std::wstring_view token){return s.substr(0,token.size())==token;};
    auto has=[&](std::wstring_view token){return s.find(token)!=s.npos;};
    constexpr std::pair<std::wstring_view,Event> direct[]={
        {L"[启动] 远程桌面",LaunchDesktop},{L"[启动] RDP远程桌面",LaunchRdp},
        {L"[启动] 文件传输",LaunchTransfer},{L"[启动] 离线解码",LaunchDecode},
        {L"[启动] 导入光标主题",LaunchCursor},{L"[Moonlight] 启动 ",LaunchMoon},
        {L"[阶段] 正在连接主机",Connect},{L"[阶段] 正在协商媒体流",Negotiate},
        {L"[阶段] 桌面窗口已就绪",WindowReady},{L"[阶段] 首帧已呈现",FirstFrame},
        {L"[指纹] 已拒绝",CertDenied},{L"[指纹] 会话已结束",CertEnded},{L"[指纹] 已",CertAccepted},
        {L"MRG_SUNSHINE_VIDEO ",MoonVideo},{L"MRG_SUNSHINE_APP_QUIT ",MoonQuit},
        {L"MRG_SUNSHINE_WARNING ",AudioError},{L"MRG_SUNSHINE_VSR status=fallback",Fallback},
        {L"媒体协商失败",Fallback},{L"媒体失败",Fallback},{L"媒体忙",Fallback},
        {L"读取本地剪贴板失败",ClipboardError},{L"写入本地剪贴板",ClipboardError},
        {L"读取剪贴板",ClipboardError},{L"RDP 剪贴板",ClipboardError},
        {L"发送文件失败",FileError},{L"接收 Apple 拖出文件失败",FileError},{L"Apple 拖出失败",FileError},
        {L"保存服务器密码失败",AuthError},{L"保存服务器指纹失败",AuthError},{L"保存 RDP 服务器",AuthError},
        {L"会话失败",NetworkError},{L"RDP UDP 协商失败",NetworkError},
        {L"解码失败",DecodeError},{L"GDI 绘制失败",DecodeError},{L"调整交换链失败",DecodeError},
        {L"播放系统音频失败",AudioError},{L"解码音频包失败",AudioError},
        {L"接收音频失败",AudioError},{L"打开音频 UDP 端口失败",AudioError},
        {L"安装系统快捷键钩子失败",HookError},{L"创建系统光标失败",HookError}
        ,{L"[Stage] Connecting",Connect},{L"[Stage] Negotiating",Negotiate}
        ,{L"[Stage] Desktop window",WindowReady},{L"[Stage] First frame",FirstFrame}
        ,{L"Session failed",NetworkError},{L"RDP UDP negotiation failed",NetworkError}
        ,{L"Failed to save password",AuthError},{L"Failed to save server fingerprint",AuthError}
        ,{L"Failed to read clipboard",ClipboardError},{L"Failed to write clipboard",ClipboardError}
        ,{L"File transfer failed",FileError},{L"Failed to send file",FileError}
        ,{L"Decode failed",DecodeError},{L"Audio decode failed",AudioError},{L"Audio playback failed",AudioError}
        // Match the actual English worker messages before generic error fallback.
        ,{L"Media negotiation failed",Fallback},{L"Media failed",Fallback},{L"Media busy",Fallback}
        ,{L"Failed to read local clipboard",ClipboardError},{L"Failed to write local clipboard",ClipboardError}
        ,{L"RDP clipboard",ClipboardError}
        ,{L"Failed to receive Apple drag-out files",FileError},{L"Apple drag-out failed",FileError}
        ,{L"Failed to save server password",AuthError},{L"Failed to save RDP server",AuthError}
        ,{L"GDI drawing failed",DecodeError},{L"Failed to resize swap chain",DecodeError}
        ,{L"System audio playback failed",AudioError},{L"Audio packet decoding failed",AudioError}
        ,{L"Audio receive failed",AudioError},{L"Failed to open audio UDP port",AudioError}
        ,{L"Failed to install system shortcut hook",HookError},{L"Failed to create system cursor",HookError}
    };
    for(auto pair:direct)if(prefix(pair.first))return record(pair.second);
    if(prefix(L"[退出] code=")){int code=0;if(signedInteger(s.substr(10),code))return record(code==0?ExitOk:ExitError,code);return record(ExitError);}
    if(prefix(L"Error:")||prefix(L"ERROR")||prefix(L"错误:")||has(L"失败")||has(L"failed"))return record(WorkerError);
    if(prefix(L"WARN")||prefix(L"警告"))return record(Fallback);
    return false; // ignore debug/unknown output, do not collect user content
}
std::wstring recentLogs(size_t limit){
    std::deque<Entry> rows;return read(rows)?logs(rows,limit):tr(L"日志暂时不可读取",L"Logs are temporarily unavailable");
}
bool prepareExport(Export& out){
    std::deque<Entry> rows;
    if(!read(rows))return false;
    out.metadata=fields();
    out.range=rows.empty()?tr(L"暂无日志",L"No logs"):rows.front().iso+tr(L" 至 ",L" to ")+rows.back().iso;
    out.utf8=wtoutf(out.metadata+tr(L"\r\n日志时间范围：",L"\r\nLog time range: ")+out.range+L"\r\n\r\n"+logs(rows,SIZE_MAX));
    return true;
}
ExportResult saveExport(const Export& data,const std::filesystem::path& dest){
    if(dest.empty())return ExportResult::Cancelled;
    if(!dest.is_absolute()||data.utf8.empty())return ExportResult::Failed;
    std::error_code ec;const auto target=std::filesystem::weakly_canonical(dest,ec);if(ec)return ExportResult::Failed;
    // Protect both our roaming settings and local runtime/paired identities,
    // including paths reached through directory aliases.
    const auto privateDestination=[&](const std::filesystem::path& dir){
        const auto base=std::filesystem::weakly_canonical(dir,ec);if(ec)return true;
        auto a=base.begin(),b=target.begin();
        for(;a!=base.end()&&b!=target.end()&&_wcsicmp(a->c_str(),b->c_str())==0;++a,++b){}
        return a==base.end();
    };
    if(privateDestination(appdir()))return ExportResult::Failed;
    wchar_t local[32768]{};
    const DWORD n=GetEnvironmentVariableW(L"LOCALAPPDATA",local,static_cast<DWORD>(std::size(local)));
    if(n&&n<std::size(local)&&std::filesystem::path(local).is_absolute()&&
       privateDestination(std::filesystem::path(local)/L"Mirrorage"))return ExportResult::Failed;
    if(std::filesystem::equivalent(dest,diagnostics::path(),ec))return ExportResult::Failed;
    wchar_t temporary[MAX_PATH]{};
    if(!GetTempFileNameW(dest.parent_path().c_str(),L"mrg",0,temporary))return ExportResult::Failed;
    std::ofstream out(std::filesystem::path(temporary),std::ios::binary|std::ios::trunc);
    if(out){out.write(data.utf8.data(),static_cast<std::streamsize>(data.utf8.size()));out.close();}
    // The native picker has confirmed replacement. Keep existing files intact
    // if writing the temporary fails; move only a complete UTF-8 document.
    if(!out||!MoveFileExW(temporary,dest.c_str(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)){
        DeleteFileW(temporary);return ExportResult::Failed;
    }
    return ExportResult::Saved;
}
void exportLogs(UiWindow win){
    Export data;
    if(!prepareExport(data)){ui_toast_ex(win,tr(L"无法读取日志，导出失败",L"Unable to read logs. Export failed."),2100,0,3,UI_TOAST_ANIM_FADE);return;}
    const auto preview=data.metadata+tr(L"\r\n日志时间范围：",L"\r\nLog time range: ")+data.range+
        tr(L"\r\n\r\n即将导出经脱敏的 UTF-8 文本，仅保存到你选择的位置。",L"\r\n\r\nExport sanitized UTF-8 text to your selected location.");
    const wchar_t* buttons[]={tr(L"选择保存位置",L"Save as"),tr(L"取消",L"Cancel")};
    if(ui_msgbox(win,tr(L"导出诊断与日志",L"Export diagnostics and logs"),preview.c_str(),buttons,2,0,1,UI_MSGBOX_ICON_QUESTION)!=0)return;
    Microsoft::WRL::ComPtr<IFileSaveDialog> dlg;
    auto failure=[&]{ui_toast_ex(win,tr(L"导出失败，请选择可写入的位置",L"Export failed. Choose a writable location."),2600,0,3,UI_TOAST_ANIM_FADE);};
    if(FAILED(CoCreateInstance(CLSID_FileSaveDialog,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&dlg)))){failure();return;}
    FILEOPENDIALOGOPTIONS options=0;COMDLG_FILTERSPEC type{tr(L"UTF-8 文本",L"UTF-8 text"),L"*.txt"};
    if(FAILED(dlg->GetOptions(&options))||FAILED(dlg->SetOptions(options|FOS_FORCEFILESYSTEM|FOS_PATHMUSTEXIST|FOS_OVERWRITEPROMPT|FOS_NOCHANGEDIR|FOS_DONTADDTORECENT))||
       FAILED(dlg->SetFileTypes(1,&type))||FAILED(dlg->SetDefaultExtension(L"txt"))||FAILED(dlg->SetFileName(L"Mirrorage-diagnostics.txt"))||
       FAILED(dlg->SetTitle(tr(L"导出诊断与日志",L"Export diagnostics and logs")))||
       FAILED(dlg->SetOkButtonLabel(tr(L"保存",L"Save")))){failure();return;}
    const auto result=dlg->Show(static_cast<HWND>(ui_window_hwnd(win)));
    if(result==HRESULT_FROM_WIN32(ERROR_CANCELLED))return;if(FAILED(result)){failure();return;}
    Microsoft::WRL::ComPtr<IShellItem> item;PWSTR path=nullptr;
    if(FAILED(dlg->GetResult(&item))||FAILED(item->GetDisplayName(SIGDN_FILESYSPATH,&path))){failure();return;}
    std::filesystem::path dest(path);CoTaskMemFree(path);
    if(saveExport(data,dest)!=ExportResult::Saved){failure();return;}
    ui_toast_ex(win,tr(L"已导出诊断与日志",L"Diagnostics and logs exported"),1800,0,1,UI_TOAST_ANIM_FADE);
}
}
