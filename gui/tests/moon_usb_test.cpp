// Offline exercise: ephemeral loopback peers impersonate the already authenticated transport
// and local USB/IP daemon. No service discovery, system settings, bindings, USB devices or credentials.
#include <winsock2.h>
#include "moon_usb.h"
#include "moon_usb_transport.h"
#include <roapi.h>
#include <future>
#include <iostream>
using namespace mrg;
namespace {
void ck(bool x,const char*s){if(!x)throw std::runtime_error(s);}
struct S{SOCKET fd=INVALID_SOCKET;~S(){if(fd!=INVALID_SOCKET)closesocket(fd);}};
struct Pair{
    S a,b; Pair(){
        S srv{socket(AF_INET,SOCK_STREAM,IPPROTO_TCP)};sockaddr_in addr{};addr.sin_family=AF_INET;addr.sin_addr.s_addr=htonl(INADDR_LOOPBACK);
        ck(bind(srv.fd,(sockaddr*)&addr,sizeof(addr))==0&&listen(srv.fd,1)==0,"loopback listen");int n=sizeof(addr);
        ck(getsockname(srv.fd,(sockaddr*)&addr,&n)==0,"getsockname");b.fd=socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);
        ck(connect(b.fd,(sockaddr*)&addr,n)==0,"connect");a.fd=accept(srv.fd,nullptr,nullptr);ck(a.fd!=INVALID_SOCKET,"accept");
        int ms=2500;setsockopt(b.fd,SOL_SOCKET,SO_RCVTIMEO,(char*)&ms,sizeof(ms));setsockopt(b.fd,SOL_SOCKET,SO_SNDTIMEO,(char*)&ms,sizeof(ms));}
};
void sendstr(SOCKET s,const std::string& x){size_t p=0;while(p<x.size()){int n=send(s,x.data()+p,int(x.size()-p),0);ck(n>0,"send");p+=n;}}
std::string readn(SOCKET s,size_t len){std::string x(len,0);size_t p=0;while(p<len){int n=recv(s,x.data()+p,int(len-p),0);ck(n>0,"recv");p+=n;}return x;}
void exercise(int scenario){
    Pair host,local;std::atomic<bool> cancel{false};std::atomic<int> states{0},checks{0};
    auto worker=std::async(std::launch::async,[&]{
        RoInitialize(RO_INIT_MULTITHREADED);int result=1;
        try{moon::Bio h(BIO_new_socket(int(host.a.fd),BIO_NOCLOSE)),l(BIO_new_socket(int(local.a.fd),BIO_NOCLOSE));
            moon::relayUsb(h.get(),l.get(),L"1-2",[&]{++checks;},[&](bool ok){states+=ok?2:1;},cancel,std::string(64,'a'));result=0;
        }catch(...){}RoUninitialize();return result;});
    struct Cleanup{std::atomic<bool>& c;~Cleanup(){c=true;}}guard{cancel};
    auto hi=std::string("{\"op\":\"forward\",\"token\":\"")+std::string(64,'a')+"\",\"busid\":\"1-2\"}\n";
    ck(readn(host.b.fd,hi.size())==hi,"exact Foundation request");
    if(scenario==3){cancel=true;ck(worker.get()!=0 && states==0,"cancel during handshake");return;}
    if(scenario==4){sendstr(host.b.fd,"{\"op\":\"error\"}\n");ck(worker.get()!=0 && states==0,"host rejected forward");return;}
    std::string bus=scenario==1?"1-5":"1-2";bus.resize(32,'\0');
    std::string req=std::string("\x01\x11\x80\x03\x00\x00\x00\x00",8)+bus;
    sendstr(host.b.fd,"{\"op\":");sendstr(host.b.fd,"\"ready\"}\n"+req);
    if(scenario==1){ck(worker.get()!=0&&checks==0&&states==1,"reject import of different device");u_long bytes=1;ck(ioctlsocket(local.b.fd,FIONREAD,&bytes)==0 && bytes==0,"wrong device gets no bytes");return;}
    ck(readn(local.b.fd,40)==req&&checks==1,"validated selected device");
    auto rep=std::string("\x01\x11\x00\x03\x00\x00\x00\x00",8);if(scenario==2)rep[7]=1;
    sendstr(local.b.fd,rep);ck(readn(host.b.fd,8)==rep,"import reply");if(scenario==2){ck(worker.get()!=0&&states==1,"reject failed import");return;}
    std::string up(128*1024+7,'x'),down(16*1024+33,'z');sendstr(local.b.fd,up);ck(readn(host.b.fd,up.size())==up,"forward from USB");
    sendstr(host.b.fd,down);ck(readn(local.b.fd,down.size())==down,"forward to USB");ck(states==3,"ready vs import status");
    if(scenario==5)shutdown(local.b.fd,SD_BOTH);else cancel=true;
    ck(worker.wait_for(std::chrono::seconds(2))==std::future_status::ready&&worker.get()==0,"stop or peer disconnect");
}
void dialogSmoke(){
    // A private, non-input desktop exercises the real manager without interrupting the user.
    std::wstring name=L"MirrorageUsbQa-"+std::to_wstring(GetCurrentProcessId());
    auto desktop=CreateDesktopW(name.c_str(),nullptr,nullptr,0,GENERIC_ALL,nullptr);ck(desktop!=nullptr,"private desktop");
    std::promise<DWORD> tid;auto got=tid.get_future();
    auto job=std::async(std::launch::async,[&]{
        if(!SetThreadDesktop(desktop)){tid.set_value(0);return;}
        RoInitialize(RO_INIT_SINGLETHREADED);tid.set_value(GetCurrentThreadId());moonUsbMenu(nullptr);RoUninitialize();
    });
    auto thread=got.get();ck(thread!=0,"dialog thread desktop");bool ok=false;HWND dlg=nullptr;
    auto deadline=GetTickCount64()+15000;
    while(GetTickCount64()<deadline){
        EnumThreadWindows(thread,[](HWND h,LPARAM p)->BOOL{if(GetDlgItem(h,101)){*(HWND*)p=h;return FALSE;}return TRUE;},(LPARAM)&dlg);
        if(dlg&&IsWindowEnabled(GetDlgItem(dlg,104))){auto n=SendDlgItemMessageW(dlg,101,LB_GETCOUNT,0,0);
            wchar_t env[400]{},heading[100]{},refresh[100]{},close[100]{};
            SendDlgItemMessageW(dlg,102,WM_GETTEXT,400,(LPARAM)env);
            SendDlgItemMessageW(dlg,108,WM_GETTEXT,100,(LPARAM)heading);
            SendDlgItemMessageW(dlg,104,WM_GETTEXT,100,(LPARAM)refresh);
            SendDlgItemMessageW(dlg,IDCANCEL,WM_GETTEXT,100,(LPARAM)close);
            ok=n>=0&&env[0]&&GetDlgItem(dlg,105)&&!GetDlgItem(dlg,106)&&
                std::wstring(heading)==tr(L"本机USB转发",L"Local USB forwarding")&&
                std::wstring(refresh)==tr(L"刷新",L"Refresh")&&std::wstring(close)==tr(L"关闭",L"Close");break;}
        if(job.wait_for(std::chrono::milliseconds(25))==std::future_status::ready)break;
    }
    if(dlg)PostMessageW(dlg,WM_CLOSE,0,0);ck(job.wait_for(std::chrono::seconds(10))==std::future_status::ready,"close manager");job.get();CloseDesktop(desktop);
    ck(ok,"real manager inventory/read-only actions");std::cout<<"USB OK: actual settings dialog loaded and closed on private desktop; no binding requested\n";
}
bool capture(HWND h,const std::string& file){
    RECT rect{};GetClientRect(h,&rect);LONG width=rect.right,height=rect.bottom;
    if(width<=0||height<=0)return false;
    auto screen=GetDC(h),canvas=CreateCompatibleDC(screen);BITMAPINFO info{};
    info.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);info.bmiHeader.biWidth=width;info.bmiHeader.biHeight=-height;
    info.bmiHeader.biPlanes=1;info.bmiHeader.biBitCount=32;info.bmiHeader.biCompression=BI_RGB;
    void* bits=nullptr;auto bitmap=CreateDIBSection(canvas,&info,DIB_RGB_COLORS,&bits,nullptr,0);
    bool ok=false;if(bitmap&&bits){
        auto old=SelectObject(canvas,bitmap);PatBlt(canvas,0,0,width,height,BLACKNESS);
        SendMessageW(h,WM_ERASEBKGND,reinterpret_cast<WPARAM>(canvas),0);
        RECT outer{};GetWindowRect(h,&outer);POINT origin{};ClientToScreen(h,&origin);
        SetViewportOrgEx(canvas,outer.left-origin.x,outer.top-origin.y,nullptr);
        // Render the actual Win32 client area and child controls, not a manual mock.
        SendMessageW(h,WM_PRINT,reinterpret_cast<WPARAM>(canvas),PRF_CLIENT|PRF_CHILDREN|PRF_ERASEBKGND);
        GdiFlush();BITMAPFILEHEADER header{};header.bfType=0x4d42;header.bfOffBits=sizeof(header)+sizeof(BITMAPINFOHEADER);
        DWORD bytes=static_cast<DWORD>(width*height*4);header.bfSize=header.bfOffBits+bytes;
        std::ofstream out(std::filesystem::u8path(file),std::ios::binary);
        out.write(reinterpret_cast<char*>(&header),sizeof(header));out.write(reinterpret_cast<char*>(&info.bmiHeader),sizeof(info.bmiHeader));
        out.write(reinterpret_cast<char*>(bits),bytes);ok=out.good();SelectObject(canvas,old);DeleteObject(bitmap);
    }
    DeleteDC(canvas);ReleaseDC(h,screen);return ok;
}
void dialogVisual(const std::string& directory,bool confirmationsOnly=false){
    auto previous=SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    struct RestoreDpi{DPI_AWARENESS_CONTEXT context;~RestoreDpi(){if(context)SetThreadDpiAwarenessContext(context);}} restore{previous};
    std::wstring desktopName=L"MirrorageUsbVisual-"+std::to_wstring(GetCurrentProcessId());
    auto desktop=CreateDesktopW(desktopName.c_str(),nullptr,nullptr,0,GENERIC_ALL,nullptr);
    ck(desktop!=nullptr,"private desktop");MoonUsbSession simulation;
    const char* names[]={"usb-settings","usb-session","usb-authorize","usb-forward","usb-revoke"};
    for(int i=confirmationsOnly?2:0;i<5;++i){
        std::promise<DWORD> tid;auto got=tid.get_future();std::atomic<bool> accepted{false};
        auto job=std::async(std::launch::async,[&]{
            if(!SetThreadDesktop(desktop)){tid.set_value(0);return;}
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            RoInitialize(RO_INIT_SINGLETHREADED);tid.set_value(GetCurrentThreadId());
            if(i<2)moonUsbMenu(nullptr,i==1?&simulation:nullptr,i==1?L"test.local":L"");
            else {UsbDevice d{L"1-2",L"test",tr(L"测试用USB外设",L"Test USB device"),L"",i==4,false};
                accepted=moonUsbConfirm(nullptr,d,i==3?tr(L"测试主机 · 192.0.2.1",L"Test host · 192.0.2.1"):L"");}
            RoUninitialize();
        });
        auto thread=got.get();ck(thread!=0,"dialog thread desktop");HWND dlg=nullptr;bool ok=false;
        auto deadline=GetTickCount64()+12000;
        while(GetTickCount64()<deadline){
            EnumThreadWindows(thread,[](HWND h,LPARAM p)->BOOL{
                if(GetDlgItem(h,IDCANCEL)&&IsWindowVisible(h)){*(HWND*)p=h;return FALSE;}return TRUE;},(LPARAM)&dlg);
            if(dlg&&(i>=2||IsWindowEnabled(GetDlgItem(dlg,104)))){
                RECT client{};GetClientRect(dlg,&client);ok=true;
                EnumChildWindows(dlg,[](HWND c,LPARAM p)->BOOL{
                    if(!(GetWindowLongPtrW(c,GWL_STYLE)&WS_VISIBLE))return TRUE;
                    auto h=GetParent(c);RECT client{},child{};GetClientRect(h,&client);GetWindowRect(c,&child);MapWindowPoints(nullptr,h,reinterpret_cast<POINT*>(&child),2);
                    if(child.right>client.right||child.bottom>client.bottom||child.left<0||child.top<0||child.right<=child.left||child.bottom<=child.top)*reinterpret_cast<bool*>(p)=false;
                    return TRUE;},reinterpret_cast<LPARAM>(&ok));
                if(i>=2)ok=ok&&LOWORD(SendMessageW(dlg,DM_GETDEFID,0,0))==IDCANCEL;
                if(i==1)ok=ok&&GetDlgItem(dlg,106)&&GetDlgItem(dlg,107)&&!IsWindowEnabled(GetDlgItem(dlg,107));
                auto childText=[&](int id){wchar_t buf[200]{};SendDlgItemMessageW(dlg,id,WM_GETTEXT,200,reinterpret_cast<LPARAM>(buf));return std::wstring(buf);};
                ok=ok&&childText(IDCANCEL)==(i<2?tr(L"关闭",L"Close"):tr(L"取消",L"Cancel"));
                if(i<2)ok=ok&&childText(104)==tr(L"刷新",L"Refresh")&&childText(108)==tr(L"本机USB转发",L"Local USB forwarding");
                else ok=ok&&childText(IDOK)==(i==2?tr(L"授权设备",L"Authorize"):i==3?tr(L"开始转发",L"Forward"):tr(L"取消授权",L"Revoke"));
                ok=capture(dlg,directory+"/"+names[i]+".bmp")&&ok;break;
            }
            if(job.wait_for(std::chrono::milliseconds(25))==std::future_status::ready)break;
        }
        if(dlg)PostMessageW(dlg,WM_KEYDOWN,VK_ESCAPE,0);
        // No binding is ever invoked; ensure window closure even if navigation fails.
        if(job.wait_for(std::chrono::seconds(2))!=std::future_status::ready){ok=false;if(dlg)PostMessageW(dlg,WM_CLOSE,0,0);}
        ck(job.wait_for(std::chrono::seconds(10))==std::future_status::ready,"visual dialog could not close");job.get();
        ck(ok&&!accepted,"USB visual bounds/default/escape");std::cout<<names[i]<<": actual window rendered; keyboard Escape closed safely\n";
    }
    CloseDesktop(desktop);
}
}
int main(int argc,char** argv){
    WSADATA data{};WSAStartup(MAKEWORD(2,2),&data);RoInitialize(RO_INIT_MULTITHREADED);
    try{
        if(argc==2 && std::string(argv[1])=="--dialog-smoke"){dialogSmoke();return 0;}
        if(argc==3 && std::string(argv[1])=="--dialog-visual"){dialogVisual(argv[2]);return 0;}
        if(argc==3 && std::string(argv[1])=="--dialog-confirm-visual"){dialogVisual(argv[2],true);return 0;}
        if(argc==2 && std::string(argv[1])=="--preflight"){auto r=moonUsbInventory();std::cout<<"read-only local inventory: "<<r.devices.size()<<" entries; "<<(r.issue.empty()?"USB/IP ready":"system prerequisite missing")<<"\n";return 0;}
        for(auto x:{L"",L"1-2;test",L"1-",L"-1",L"0-1",L"12-1000",L"1-2-3",L"1-?"})ck(!moonUsbBusId(x),"bad bus id");
        ck(moonUsbBusId(L"1-3")&&moonUsbBusId(L"25-120"),"valid bus ids");
        auto p=moonUsbParseDevices(LR"({"Devices":[{"Description":"key","BusId":"1-2","InstanceId":"USB\\VID_0001","PersistedGuid":"abcd","ClientIPAddress":null},{"BusId":null,"InstanceId":"stale"},{"BusId":"1-3","InstanceId":"USB\\VID_0002","ClientIPAddress":"127.0.0.1"},{"BusId":"1-2","InstanceId":"duplicate"}]})");
        ck(p.devices.size()==2&&p.devices[0].bound&&!p.devices[0].attached&&!p.devices[1].bound&&p.devices[1].attached,"usbipd state");
        for(int i=0;i<=5;i++)exercise(i);
        std::cout<<"USB OK: inventory, device identity gate, pinned-channel handoff framing, bidirectional bytes, rejection, cancel, remote disconnect\n";
    }catch(const std::exception& e){std::cerr<<e.what()<<"\n";return 1;}
    RoUninitialize();WSACleanup();return 0;
}
