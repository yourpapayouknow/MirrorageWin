#include <winsock2.h>
#include "mrg_locale.h"
#include "moon_usb.h"
#include "moon_usb_transport.h"
#include <roapi.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Data.Json.h>
#include <array>

namespace mrg {
using moon::Bio;using moon::Issue;using moon::require;
bool moonUsbSame(const UsbDevice&,const UsbDevice&);
namespace {
using Check=std::function<void()>;
std::string readExact(BIO* b,size_t count,const Check& check){
    std::string out(count,0);
    for(size_t n=0;n<count;){check();auto r=BIO_read(b,out.data()+n,int(count-n));
        if(r>0)n+=r;else {require(BIO_should_retry(b),tr(L"USB 转发连接已关闭",L"USB forwarding connection closed"));Sleep(10);}}
    return out;
}
void writeAll(BIO* b,const std::string& s,const Check& check){
    for(size_t n=0;n<s.size();){check();auto r=BIO_write(b,s.data()+n,int(s.size()-n));
        if(r>0)n+=r;else {require(BIO_should_retry(b),tr(L"USB 转发连接写入失败",L"USB forwarding write failed"));Sleep(10);}}
}
Bio loopback(){
    Bio local(BIO_new(BIO_s_connect())); require(local && BIO_set_conn_hostname(local.get(),"127.0.0.1")>0 &&
        BIO_set_conn_port(local.get(),"3240")>0 && BIO_do_connect_retry(local.get(),3,25)>0 &&
        BIO_set_nbio(local.get(),1)>0,tr(L"本机 USB/IP 服务未在 127.0.0.1:3240 就绪",L"Local USB/IP service is not ready at 127.0.0.1:3240")); return local;
}
void fresh(const UsbDevice& choice){
    auto now=moonUsbInventory(); require(now.issue.empty(),tr(L"本机 USB/IP 服务或驱动不可用",L"Local USB/IP service or driver is unavailable"));
    auto i=std::find_if(now.devices.begin(),now.devices.end(),[&](const auto& d){return moonUsbSame(d,choice);});
    require(i!=now.devices.end() && i->bound && !i->attached && i->guid==choice.guid,tr(L"设备已移除、更换、被占用或取消授权，请刷新",L"Device removed, replaced, busy or unauthorized. Refresh devices."));
}
struct Flow{
    BIO *from,*to; std::array<char,65536> buf{};size_t at{},end{};
    bool tick(fd_set& r,fd_set& w,bool& advanced){
        auto wait=[&](BIO* b,bool write){int fd=BIO_get_fd(b,nullptr);require(fd>=0,tr(L"USB 套接字无效",L"Invalid USB socket"));
            if(BIO_should_write(b)||(write&&!BIO_should_read(b)))FD_SET(static_cast<SOCKET>(fd),&w);
            else FD_SET(static_cast<SOCKET>(fd),&r);};
        if(at==end){int n=BIO_read(from,buf.data(),int(buf.size()));
            if(n<=0){if(!BIO_should_retry(from))return false;wait(from,false);return true;}
            at=0;end=size_t(n);advanced=true;
        }
        int n=BIO_write(to,buf.data()+at,int(end-at));
        if(n<=0){if(!BIO_should_retry(to))return false;wait(to,true);}
        else{at+=n;advanced=true;}return true;
    }
};
}
bool moonUsbImportFor(const std::string& request,const std::wstring& bus){
    if(!moonUsbBusId(bus)||request.size()!=40 || request.compare(0,8,std::string("\x01\x11\x80\x03\x00\x00\x00\x00",8))!=0)return false;
    auto expected=wtoutf(bus);expected.resize(32,'\0');return request.compare(8,32,expected)==0;
}
bool moonUsbImported(const std::string& reply){return reply==std::string("\x01\x11\x00\x03\x00\x00\x00\x00",8);}
MoonUsbSession::~MoonUsbSession(){stop();}
void MoonUsbSession::stop(){cancel=true;if(worker.joinable())worker.join();}
void MoonUsbSession::report(std::wstring s){std::lock_guard<std::mutex> l(lock);status=std::move(s);}
std::wstring MoonUsbSession::message()const{std::lock_guard<std::mutex> l(lock);return status;}
void MoonUsbSession::start(const std::wstring& peer,const UsbDevice& selected){
    if(running.load())return;stop();cancel=false;running=true;report(tr(L"正在向配对主机申请转发：",L"Requesting USB forwarding from paired host: ")+selected.name);
    try{worker=std::thread([this,peer,selected]{
        struct Apartment{HRESULT h=RoInitialize(RO_INIT_MULTITHREADED);~Apartment(){if(SUCCEEDED(h))RoUninitialize();}} apartment;
        try{
            fresh(selected);require(!cancel,tr(L"USB 转发已停止",L"USB forwarding stopped"));auto host=moon::usbChannel(peer);
            struct Clear{std::string& s;~Clear(){OPENSSL_cleanse(s.data(),s.size());}}clear{host.token};
            require(!cancel,tr(L"USB 转发已停止",L"USB forwarding stopped"));auto local=loopback();
            moon::relayUsb(host.wire.get(),local.get(),selected.bus,[&]{fresh(selected);},
                [&](bool imported){report(imported?tr(L"正在转发：",L"Forwarding: ")+selected.name+tr(L"（本机已接受导入）",L" (local import accepted)"):tr(L"隧道就绪，正在等待主机导入：",L"Tunnel ready; waiting for host to import: ")+selected.name);},cancel,host.token);
            report(cancel?tr(L"USB 转发已停止",L"USB forwarding stopped"):tr(L"USB 转发连接已关闭",L"USB forwarding connection closed"));
        }catch(const Issue& e){report(cancel?tr(L"USB 转发已停止",L"USB forwarding stopped"):e.message);}
         catch(...){report(cancel?tr(L"USB 转发已停止",L"USB forwarding stopped"):tr(L"USB 转发失败：响应格式或本机状态异常",L"USB forwarding failed: invalid response or local state"));}
        running=false;
    });}catch(...){running=false;throw;}
}
void moon::relayUsb(BIO* host,BIO* local,const std::wstring& bus,const std::function<void()>& recheck,
             const std::function<void(bool)>& ready,std::atomic<bool>& cancel,const std::string& token){
    require(moonUsbBusId(bus),tr(L"设备标识无效",L"Invalid device ID"));
    // Setting BIO's connect flag after connect is not sufficient on every provider.
    for(BIO* b:{host,local}){int fd=BIO_get_fd(b,nullptr);u_long nb=1;
        require(fd>=0 && ioctlsocket(static_cast<SOCKET>(fd),FIONBIO,&nb)==0,tr(L"USB 套接字状态异常",L"Invalid USB socket state"));}
    const auto deadline=GetTickCount64()+15000;auto check=[&]{require(!cancel,tr(L"USB 转发已停止",L"USB forwarding stopped"));require(GetTickCount64()<deadline,tr(L"USB 导入握手超时",L"USB import handshake timed out"));};
    std::string hello="{\"op\":\"forward\",\"token\":\""+token+"\",\"busid\":\""+wtoutf(bus)+"\"}\n";
    struct Clear{std::string& s;~Clear(){OPENSSL_cleanse(s.data(),s.size());}}clear{hello};
    writeAll(host,hello,check);std::string line;
    while(line.size()<4096){auto ch=readExact(host,1,check);if(ch=="\n")break;line+=ch;}
    require(line.size()<4096,tr(L"主机 USB 转发响应过长",L"Host USB forwarding response too large"));
    auto ack=winrt::Windows::Data::Json::JsonObject::Parse(utftow(line));
    require(ack.GetNamedString(L"op",L"")==L"ready",tr(L"主机拒绝 USB 转发，请检查主机驱动、占用状态和权限",L"Host refused USB forwarding. Check drivers, device usage and permissions."));
    ready(false);
    // Do not expose a generic usbipd socket to the peer. Only the selected import is allowed.
    auto req=readExact(host,40,check);require(moonUsbImportFor(req,bus),tr(L"主机请求的 USB 设备与授权不符",L"Requested USB device does not match the authorization"));
    recheck();check();writeAll(local,req,check);auto reply=readExact(local,8,check);writeAll(host,reply,check);
    require(moonUsbImported(reply),tr(L"本机 USB/IP 拒绝导入该设备",L"Local USB/IP refused device import"));ready(true);
    Flow upload{local,host},download{host,local};
    while(!cancel){fd_set r{},w{};FD_ZERO(&r);FD_ZERO(&w);bool progress=false;
        if(!upload.tick(r,w,progress)||!download.tick(r,w,progress))break;
        if(!progress){timeval tv{0,100000};require(select(0,&r,&w,nullptr,&tv)!=SOCKET_ERROR,tr(L"USB 数据连接已中断",L"USB data connection interrupted"));}
    }
}
} // namespace mrg
