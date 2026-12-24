#include "moon_usb.h"
#include "mrg_locale.h"
#include "moon_identity.h"
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Data.Json.h>
#include <setupapi.h>
#include <shellapi.h>
#include <shlobj.h>
#include <set>

namespace mrg {
using moon::require;
namespace {
struct Handle {HANDLE h{};~Handle(){if(h && h!=INVALID_HANDLE_VALUE) CloseHandle(h);} };
struct Service {SC_HANDLE h{};~Service(){if(h) CloseServiceHandle(h);} };
std::wstring cli(){
    // A custom MSI location is authoritative only when registered as the Windows service.
    // Never search PATH or the working directory for an executable later passed to UAC.
    Service scm{OpenSCManagerW(nullptr,nullptr,SC_MANAGER_CONNECT)};
    Service svc{scm.h?OpenServiceW(scm.h,L"usbipd",SERVICE_QUERY_CONFIG):nullptr};
    DWORD bytes=0;if(svc.h)QueryServiceConfigW(svc.h,nullptr,0,&bytes);
    if(bytes && bytes<65536){
        std::vector<BYTE> data(bytes);auto cfg=reinterpret_cast<QUERY_SERVICE_CONFIGW*>(data.data());
        if(QueryServiceConfigW(svc.h,cfg,bytes,&bytes) && cfg->lpBinaryPathName){
            int count=0;auto argv=CommandLineToArgvW(cfg->lpBinaryPathName,&count);
            std::filesystem::path registered;if(argv){if(count>0)registered=argv[0];LocalFree(argv);}
            if(registered.is_absolute() && registered.native().rfind(L"\\\\",0)!=0 &&
               _wcsicmp(registered.filename().c_str(),L"usbipd.exe")==0 &&
               GetFileAttributesW(registered.c_str())!=INVALID_FILE_ATTRIBUTES)return registered.wstring();
        }
    }
    PWSTR dir=nullptr;
    require(SUCCEEDED(SHGetKnownFolderPath(FOLDERID_ProgramFiles,0,nullptr,&dir)),tr(L"无法定位系统程序目录",L"Cannot locate the system programs directory"));
    auto path=std::filesystem::path(dir)/L"usbipd-win"/L"usbipd.exe";
    CoTaskMemFree(dir); return path.wstring();
}
bool started(const wchar_t* name){
    Service scm{OpenSCManagerW(nullptr,nullptr,SC_MANAGER_CONNECT)};
    Service svc{scm.h?OpenServiceW(scm.h,name,SERVICE_QUERY_STATUS):nullptr};
    SERVICE_STATUS s{};return svc.h && QueryServiceStatus(svc.h,&s) && s.dwCurrentState==SERVICE_RUNNING;
}
std::wstring state(const std::wstring& exe){
    SECURITY_ATTRIBUTES sa{sizeof(sa),nullptr,TRUE};Handle rd,wr,nul;
    require(CreatePipe(&rd.h,&wr.h,&sa,0)&&SetHandleInformation(rd.h,HANDLE_FLAG_INHERIT,0),tr(L"读取 USB 设备状态失败",L"Failed to read USB device status"));
    nul.h=CreateFileW(L"NUL",GENERIC_READ|GENERIC_WRITE,FILE_SHARE_READ|FILE_SHARE_WRITE,&sa,OPEN_EXISTING,0,nullptr);
    require(nul.h!=INVALID_HANDLE_VALUE,tr(L"无法初始化本地设备查询",L"Cannot initialize local device query"));
    SIZE_T size=0; InitializeProcThreadAttributeList(nullptr,1,0,&size);
    std::vector<BYTE> buf(size);auto attrs=reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(buf.data());
    require(InitializeProcThreadAttributeList(attrs,1,0,&size)!=0,tr(L"初始化设备查询失败",L"Device query initialization failed"));
    struct Guard{LPPROC_THREAD_ATTRIBUTE_LIST a; ~Guard(){DeleteProcThreadAttributeList(a);}} guard{attrs};
    HANDLE allowed[]={wr.h,nul.h};require(UpdateProcThreadAttribute(attrs,0,PROC_THREAD_ATTRIBUTE_HANDLE_LIST,allowed,sizeof(allowed),nullptr,nullptr)!=0,tr(L"初始化设备查询失败",L"Device query initialization failed"));
    STARTUPINFOEXW si{};si.StartupInfo.cb=sizeof(si);si.StartupInfo.dwFlags=STARTF_USESTDHANDLES;
    si.StartupInfo.hStdOutput=wr.h;si.StartupInfo.hStdError=nul.h;si.StartupInfo.hStdInput=nul.h;si.lpAttributeList=attrs;
    PROCESS_INFORMATION pi{};std::wstring args=L"\""+exe+L"\" state";
    require(CreateProcessW(exe.c_str(),args.data(),nullptr,nullptr,TRUE,CREATE_NO_WINDOW|EXTENDED_STARTUPINFO_PRESENT,nullptr,nullptr,&si.StartupInfo,&pi)!=0,tr(L"无法启动 usbipd-win 设备查询",L"Could not start usbipd-win device query"));
    Handle proc{pi.hProcess},thread{pi.hThread};CloseHandle(wr.h);wr.h=nullptr;
    const auto deadline=GetTickCount64()+8000;std::string json;char block[8192];
    for(;;){
        DWORD av=0,n=0;
        if(PeekNamedPipe(rd.h,nullptr,0,nullptr,&av,nullptr)&&av){
            if(!ReadFile(rd.h,block,std::min<DWORD>(av,sizeof(block)),&n,nullptr)) break;
            json.append(block,n);
        } else if(WaitForSingleObject(proc.h,20)==WAIT_OBJECT_0){
            if(!PeekNamedPipe(rd.h,nullptr,0,nullptr,&av,nullptr)||!av)break;
        }
        if(GetTickCount64()>deadline || json.size()>1024*1024){TerminateProcess(proc.h,1);throw moon::Issue(tr(L"USB 设备查询超时或超出大小限制",L"USB device query timed out or exceeded size limit"));}
    }
    DWORD code=1;require(GetExitCodeProcess(proc.h,&code) && code==0,tr(L"usbipd state 失败，请检查 usbipd-win 版本",L"usbipd state failed. Check your usbipd-win version."));
    if(json.compare(0,3,"\xef\xbb\xbf")==0) json.erase(0,3);
    return utftow(json);
}
std::vector<UsbDevice> visibleUsb(){
    std::vector<UsbDevice> r;
    auto set=SetupDiGetClassDevsW(nullptr,L"USB",nullptr,DIGCF_PRESENT|DIGCF_ALLCLASSES);
    if(set==INVALID_HANDLE_VALUE)return r;
    struct Set{HDEVINFO h;~Set(){SetupDiDestroyDeviceInfoList(h);}}owner{set};
    for(DWORD i=0;i<1024;++i){SP_DEVINFO_DATA d{};d.cbSize=sizeof(d);
        if(!SetupDiEnumDeviceInfo(set,i,&d))break;
        wchar_t id[512]{}, name[512]{};
        if(!SetupDiGetDeviceInstanceIdW(set,&d,id,512,nullptr) || wcsncmp(id,L"USB\\VID_",8)!=0)continue;
        if(!SetupDiGetDeviceRegistryPropertyW(set,&d,SPDRP_FRIENDLYNAME,nullptr,(BYTE*)name,sizeof(name),nullptr))
            SetupDiGetDeviceRegistryPropertyW(set,&d,SPDRP_DEVICEDESC,nullptr,(BYTE*)name,sizeof(name),nullptr);
        r.push_back({L"",id,name[0]?name:tr(L"USB 设备",L"USB device")});
    } return r;
}
}
bool moonUsbBusId(const std::wstring& v){
    auto pos=v.find(L'-'); return pos>0 && pos<=3 && v.size()>pos+1 && v.size()<=pos+4 &&
        v.find_first_not_of(L"0123456789")==pos && v.find_first_not_of(L"0123456789",pos+1)==v.npos &&
        v.front()!=L'0' && v[pos+1]!=L'0';
}
UsbInventory moonUsbParseDevices(const std::wstring& in){
    require(in.size()<=1024*1024,tr(L"USB 设备表过大",L"USB device list too large"));using namespace winrt::Windows::Data::Json;
    UsbInventory out;std::set<std::wstring> seen;
    auto j=JsonObject::Parse(in).GetNamedArray(L"Devices");require(j.Size()<=1024,tr(L"USB 设备数量异常",L"Unexpected USB device count"));
    for(auto v:j){auto o=v.GetObject();auto str=[&](const wchar_t* key){
        if(!o.HasKey(key))return std::wstring(); auto e=o.Lookup(key);return e.ValueType()==JsonValueType::String?std::wstring(e.GetString()):std::wstring();};
        auto bus=str(L"BusId"),id=str(L"InstanceId");if(!moonUsbBusId(bus)||id.empty()||!seen.insert(bus).second)continue;
        auto guid=str(L"PersistedGuid"),name=str(L"Description");
        out.devices.push_back({bus,id,name.empty()?tr(L"USB 设备",L"USB device"):name,guid,!guid.empty(),!str(L"ClientIPAddress").empty()});
    }return out;
}
UsbInventory moonUsbInventory(){
    try{auto exe=cli();
        if(GetFileAttributesW(exe.c_str())==INVALID_FILE_ATTRIBUTES)return {visibleUsb(),tr(L"仅可查看：本机缺少 usbipd-win，未安装或启动任何服务",L"View only: usbipd-win is missing. No services were installed or started.")};
        auto out=moonUsbParseDevices(state(exe)); if(!started(L"usbipd")||!started(L"VBoxUSBMon"))
            out.issue=tr(L"仅可查看：usbipd 服务或 VBoxUSBMon 驱动未运行",L"View only: usbipd service or VBoxUSBMon driver is not running"); return out;
    }catch(const moon::Issue& e){return {{},e.message};}catch(...){return {{},tr(L"无法读取 usbipd-win 设备列表",L"Cannot read usbipd-win device list")};}
}
bool moonUsbSame(const UsbDevice& a,const UsbDevice& b){return a.bus==b.bus && _wcsicmp(a.instance.c_str(),b.instance.c_str())==0;}
void moonUsbBinding(HWND parent,const UsbDevice& selected){
    auto now=moonUsbInventory();require(now.issue.empty(),tr(L"本机 USB 转发环境不可用",L"Local USB forwarding is unavailable"));
    auto it=std::find_if(now.devices.begin(),now.devices.end(),[&](const auto& d){return moonUsbSame(d,selected);});
    require(it!=now.devices.end()&&it->bound==selected.bound&&!it->attached,tr(L"设备已更换、占用或状态变化，请刷新",L"Device changed, busy or replaced. Refresh devices."));
    const bool bind=!it->bound;const auto exe=cli();
    std::wstring args;
    if(bind) args=L"bind --busid "+it->bus;
    else {GUID guid{};std::wstring g=it->guid;
        if(g.size()==36)g=L"{"+g+L"}";
        require(g.size()==38 && SUCCEEDED(CLSIDFromString(g.c_str(),&guid)),tr(L"设备绑定标识无效",L"Invalid device binding ID"));
        wchar_t canonical[40]{};StringFromGUID2(guid,canonical,40);args=L"unbind --guid "+std::wstring(canonical+1,36);
    }
    SHELLEXECUTEINFOW sh{sizeof(sh)};sh.fMask=SEE_MASK_NOCLOSEPROCESS|SEE_MASK_NOASYNC;sh.hwnd=parent;sh.lpVerb=L"runas";sh.lpFile=exe.c_str();sh.lpParameters=args.c_str();sh.nShow=SW_HIDE;
    require(ShellExecuteExW(&sh)!=0,tr(L"已取消授权，或 usbipd-win 无法启动",L"Authorization cancelled or usbipd-win could not start"));Handle process{sh.hProcess};
    require(process.h&&WaitForSingleObject(process.h,8000)==WAIT_OBJECT_0,tr(L"操作仍在进行，请稍后刷新查看",L"Operation in progress. Refresh shortly."));
    DWORD code=1;require(GetExitCodeProcess(process.h,&code)&&code==0,tr(L"usbipd-win 设备操作失败",L"usbipd-win device operation failed"));
    now=moonUsbInventory();it=std::find_if(now.devices.begin(),now.devices.end(),[&](const auto& d){return moonUsbSame(d,selected);});
    require(now.issue.empty()&&it!=now.devices.end()&&it->bound==bind,tr(L"设备状态未确认，请刷新",L"Device state unconfirmed. Refresh devices."));
}
} // namespace mrg
