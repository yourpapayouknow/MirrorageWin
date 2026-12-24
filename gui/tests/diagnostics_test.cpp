#include "../src/diagnostics.h"
#include <cstdio>
using namespace mrg;
namespace d=mrg::diagnostics;

static std::string contents(const std::filesystem::path& p){
    std::ifstream in(p,std::ios::binary);return {std::istreambuf_iterator<char>(in),{}};
}
int wmain(int argc,wchar_t** argv){
    if(argc==2&&wcscmp(argv[1],L"--writer")==0){
        // Different process, inherited isolated APPDATA, production writer.
        return d::record(d::AppsOk)&&d::record(d::ExitOk,GetCurrentProcessId())?0:20;
    }
    setLocale(1);
    auto root=std::filesystem::temp_directory_path()/(L"mrg-diag-test-"+std::to_wstring(GetCurrentProcessId())+L"-"+std::to_wstring(GetTickCount64()));
    std::error_code ec;if(!std::filesystem::create_directory(root,ec))return 1;
    SetEnvironmentVariableW(L"APPDATA",root.c_str());
    auto path=appdir()/L"diagnostics.log";
    // Explicit cleanup is scoped to our private new fixture, never real logs.
    const auto exported=root/L"export.txt";
    struct Cleanup{std::filesystem::path p,r,x;~Cleanup(){std::error_code e;std::filesystem::remove(p,e);std::filesystem::remove(x,e);std::filesystem::remove(p.parent_path(),e);std::filesystem::remove(r,e);}} cleanup{path,root,exported};
    if(!d::prune()||d::recentLogs()!=L"暂无日志")return 2;
    if(!d::record(d::Start))return 3;
    const std::wstring secret=L"secret-55 email=abc@foo.example password=abc Cookie: xx C:\\Users\\secret-55\\path.txt request_body={x} token=abcdef";
    if(!d::recordLine(L"解码失败: "+secret)||!d::record(d::Fallback)||!d::record(d::ExitError,-2147467259))return 4;
    auto bytes=contents(path);auto view=d::recentLogs();
    if(view.find(L"ERROR")==view.npos||view.find(L"WARN")==view.npos||view.find(L"INFO")==view.npos||
        view.find(L"-2147467259")==view.npos||view.find(L"SESSION_FAILED")>view.find(L"APP_START")||
        bytes.find("secret-55")!=bytes.npos)return 5;
    auto first=bytes.substr(0,bytes.find('\n'));
    auto stale=first;stale.replace(0,29,"2001-01-01T00:00:00.000+00:00");
    auto poison=first.substr(0,first.rfind('\t')+1)+wtoutf(secret);
    {std::ofstream f(path,std::ios::app|std::ios::binary);f<<stale<<"\n"<<poison<<"\n"<<wtoutf(secret)<<"\n";}
    view=d::recentLogs();
    if(view.find(L"2001-01-01")!=view.npos||view.find(L"secret-55")!=view.npos)return 6;
    d::Export snapshot;
    if(!d::prepareExport(snapshot)||snapshot.range.find(L" 至 ")==snapshot.range.npos||
       d::saveExport(snapshot,exported)!=d::ExportResult::Saved||contents(exported)!=snapshot.utf8||
       contents(exported).find("secret-55")!=std::string::npos||
       contents(exported).find("2001-01-01")!=std::string::npos||snapshot.utf8.find("APP_START")==std::string::npos)return 14;
    const auto before=contents(path);
    if(d::saveExport(snapshot,{})!=d::ExportResult::Cancelled||
       d::saveExport(snapshot,path)!=d::ExportResult::Failed||
       d::saveExport(snapshot,root/L"missing-directory"/L"log.txt")!=d::ExportResult::Failed||
       contents(path)!=before)return 15;
    // Test only synthetic local data, not the real user's paired identity.
    {
        const auto local=root/L"local", app=local/L"Mirrorage", sunshine=app/L"Sunshine";
        const auto identity=sunshine/L"identity.dpapi", validDest=local/L"Export-ok.txt";
        if(!SetEnvironmentVariableW(L"LOCALAPPDATA",local.c_str())||
           !std::filesystem::create_directories(sunshine,ec))return 25;
        struct LocalCleanup{
            const std::filesystem::path identity,validDest,sunshine,app,local;
            ~LocalCleanup(){std::error_code e;for(const auto& p:{identity,validDest,sunshine,app,local})std::filesystem::remove(p,e);}
        } localCleanup{identity,validDest,sunshine,app,local};
        {std::ofstream f(identity,std::ios::binary);f<<"synthetic identity fixture";}
        if(d::saveExport(snapshot,identity)!=d::ExportResult::Failed||
           contents(identity)!="synthetic identity fixture"||
           d::saveExport(snapshot,validDest)!=d::ExportResult::Saved||
           contents(validDest)!=snapshot.utf8)return 26;
    }
    // Read the same historical rows in English; machine fields remain stable
    // while localized descriptions and exported metadata change.
    setLocale(2);
    view=d::recentLogs();
    if(view.find(L"Application started")==view.npos||view.find(L"Video decoding or presentation failed")==view.npos||
       view.find(L"APP_START")==view.npos||view.find(L"应用已启动")!=view.npos||view.find(L"secret-55")!=view.npos)return 17;
    if(!d::prepareExport(snapshot)||snapshot.range.find(L" to ")==snapshot.range.npos||
       snapshot.metadata.find(L"App language: English (en)")==snapshot.metadata.npos||
       snapshot.metadata.find(L"OS version:")==snapshot.metadata.npos||
       d::saveExport(snapshot,exported)!=d::ExportResult::Saved||
       contents(exported).find("Video decoding or presentation failed")==std::string::npos||
       contents(path)!=before)return 18;
    setLocale(1);
    if(!d::prune()||(bytes=contents(path)).find("secret-55")!=bytes.npos||bytes.find("2001-01-01")!=bytes.npos)return 7;
    // Seed an oversized legacy log file. The production lock/pruner should
    // retain its newest valid tail and discard older/unknown rows.
    {std::ofstream f(path,std::ios::binary|std::ios::trunc);
      f<<first<<"\n";std::string bad(500,'x');
      for(int i=0;i<21000;++i)f<<bad<<"\n";
      f<<first<<"\n";}
    constexpr size_t ceiling=10*1024*1024;
    if(std::filesystem::file_size(path)<=ceiling)return 8;
    DWORD pid=GetCurrentProcessId();(void)pid;
    wchar_t exe[32768];GetModuleFileNameW(nullptr,exe,32768);
    std::vector<HANDLE> children;
    for(int j=0;j<4;++j){
        STARTUPINFOW si{sizeof(si)};PROCESS_INFORMATION pi{};std::wstring cmd=L"\""+std::wstring(exe)+L"\" --writer";
        if(!CreateProcessW(exe,cmd.data(),nullptr,nullptr,FALSE,CREATE_NO_WINDOW,nullptr,nullptr,&si,&pi))return 9;
        CloseHandle(pi.hThread);children.push_back(pi.hProcess);
    }
    bool ok=true;
    for(auto h:children){DWORD code=100;WaitForSingleObject(h,60000);GetExitCodeProcess(h,&code);CloseHandle(h);ok=ok&&code==0;}
    if(!ok||std::filesystem::file_size(path)>ceiling)return 10;
    view=d::recentLogs();
    if(view.find(L"APPS_OK")==view.npos||view.find(L"APP_START")==view.npos||view.find(L"xxxx")!=view.npos)return 11;
    if(!d::clear()||!contents(path).empty()||d::recentLogs()!=L"暂无日志")return 12;
    if(!d::prepareExport(snapshot)||snapshot.range!=L"暂无日志"||
       d::saveExport(snapshot,exported)!=d::ExportResult::Saved||contents(exported)!=snapshot.utf8)return 16;
    const auto meta=d::fields();
    size_t offset=0;
    for(auto line:{L"应用名称：",L"应用版本：",L"构建号：",L"运行平台：",L"系统版本：",L"CPU架构：",L"应用语言："}){
        auto next=meta.find(line,offset);if(next==meta.npos)return 13;offset=next+1;
    }
    // A localized worker message must retain its same event classification,
    // regardless of display language, without retaining raw arguments.
    struct Case{const wchar_t* zh;const wchar_t* en;const wchar_t* event;};
    const Case cases[]={
        {L"媒体协商失败",L"Media negotiation failed",L"FALLBACK"},
        {L"媒体失败",L"Media failed",L"FALLBACK"},
        {L"媒体忙",L"Media busy",L"FALLBACK"},
        {L"读取本地剪贴板失败",L"Failed to read local clipboard",L"CLIPBOARD_FAILED"},
        {L"写入本地剪贴板失败",L"Failed to write local clipboard",L"CLIPBOARD_FAILED"},
        {L"读取剪贴板失败",L"Failed to read clipboard",L"CLIPBOARD_FAILED"},
        {L"RDP 剪贴板",L"RDP clipboard",L"CLIPBOARD_FAILED"},
        {L"发送文件失败",L"Failed to send file",L"FILE_FAILED"},
        {L"接收 Apple 拖出文件失败",L"Failed to receive Apple drag-out files",L"FILE_FAILED"},
        {L"Apple 拖出失败",L"Apple drag-out failed",L"FILE_FAILED"},
        {L"保存服务器密码失败",L"Failed to save server password",L"AUTH_FAILED"},
        {L"保存服务器指纹失败",L"Failed to save server fingerprint",L"AUTH_FAILED"},
        {L"保存 RDP 服务器失败",L"Failed to save RDP server",L"AUTH_FAILED"},
        {L"会话失败",L"Session failed",L"CONNECTION_ERROR"},
        {L"RDP UDP 协商失败",L"RDP UDP negotiation failed",L"CONNECTION_ERROR"},
        {L"解码失败",L"Decode failed",L"DECODE_FAILED"},
        {L"GDI 绘制失败",L"GDI drawing failed",L"DECODE_FAILED"},
        {L"调整交换链失败",L"Failed to resize swap chain",L"DECODE_FAILED"},
        {L"播放系统音频失败",L"System audio playback failed",L"AUDIO_FAILED"},
        {L"解码音频包失败",L"Audio packet decoding failed",L"AUDIO_FAILED"},
        {L"接收音频失败",L"Audio receive failed",L"AUDIO_FAILED"},
        {L"打开音频 UDP 端口失败",L"Failed to open audio UDP port",L"AUDIO_FAILED"},
        {L"安装系统快捷键钩子失败",L"Failed to install system shortcut hook",L"HOOK_FAILED"},
        {L"创建系统光标失败",L"Failed to create system cursor",L"HOOK_FAILED"},
        // Security tokens intentionally remain canonical in the English worker.
        {L"[指纹] 已拒绝",L"[指纹] 已拒绝",L"CERT_REJECTED"},
        {L"[指纹] 会话已结束",L"[指纹] 会话已结束",L"CERT_ENDED"},
        {L"[指纹] 已确认",L"[指纹] 已确认",L"CERT_ACCEPTED"}
    };
    for(const auto& c:cases){
        std::string canonical;
        for(int language:{1,2}){
            setLocale(language);
            if(!d::clear()||!d::recordLine(std::wstring(language==1?c.zh:c.en)+L": "+secret))return 19;
            auto stored=contents(path);
            std::string marker="\t"+wtoutf(c.event)+"\t";
            if(stored.find(marker)==stored.npos||stored.find("secret-55")!=stored.npos||
               stored.find("WORKER_ERROR")!=stored.npos)return 21;
            auto safe=stored.substr(stored.find('\t'));
            if(language==1)canonical=safe;else if(safe!=canonical)return 22;
            if(!d::prepareExport(snapshot)||snapshot.utf8.find(marker)==snapshot.utf8.npos||
               snapshot.utf8.find("secret-55")!=snapshot.utf8.npos)return 23;
        }
    }
    if(!d::clear()||d::recordLine(L"Unknown debug: "+secret)||!contents(path).empty())return 24;
    setLocale(1);
    std::puts("PASS: three levels, numerical errors, newest first, write/read/export sanitization, expiry/startup, oversized/concurrent cleanup, empty/clear/export, ordered fields, cancelled/failed export preserved source.");
    return 0;
}
