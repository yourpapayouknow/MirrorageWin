#define WIN32_LEAN_AND_MEAN
#ifndef UNICODE
#define UNICODE
#endif
#include <winsock2.h>
#include "mrg_locale.h"
#include <ws2tcpip.h>
#include <windows.h>
#include <windns.h>
#include <iphlpapi.h>
#include <shellapi.h>
#include <algorithm>
#include <array>
#include <chrono>
#include <condition_variable>
#include <cwctype>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <thread>
#include "moon_discovery.h"

namespace mrg {
namespace {
constexpr wchar_t service[] = L"_nvstream._tcp.local";
std::wstring noDot(std::wstring value) {
    if (!value.empty() && value.back() == L'.') value.pop_back();
    return value;
}
std::wstring lower(std::wstring s) {
    std::transform(s.begin(),s.end(),s.begin(),[](wchar_t c){return static_cast<wchar_t>(towlower(c));});
    return s;
}
bool serviceInstance(const std::wstring& s) {
    static const std::wstring suffix = L"." + std::wstring(service);
    return s.size() > suffix.size() && s.size() <= 255 &&
        _wcsicmp(s.c_str() + s.size()-suffix.size(),suffix.c_str()) == 0;
}
bool safeName(const std::wstring& name) {
    if(name.empty() || name.size()>253) return false;
    size_t length=0;
    for(wchar_t c:name) {
        if(c==L'.') { if(!length || length>63) return false; length=0; continue; }
        if(!iswalnum(c) && c!=L'-' && c!=L'_') return false;
        ++length;
    }
    return length && length<=63;
}
bool safeIpv6(std::wstring text) {
    const auto percent = text.find(L'%');
    if (percent != text.npos) {
        const auto index=text.substr(percent+1);
        if (index.empty() || index.size()>10 || index.find_first_not_of(L"0123456789")!=index.npos) return false;
        text.resize(percent);
    }
    IN6_ADDR ip{};
    return InetPtonW(AF_INET6, text.c_str(), &ip) == 1;
}
std::wstring readRecordName(const wchar_t *p, DWORD charset) {
    if (!p) return {};
    if (charset != DnsCharSetUtf8 && charset != DnsCharSetAnsi) return noDot(p);
    const auto bytes = reinterpret_cast<const char*>(p);
    wchar_t wide[DNS_MAX_NAME_BUFFER_LENGTH]{};
    if (!MultiByteToWideChar(charset == DnsCharSetUtf8 ? CP_UTF8 : CP_ACP,0,bytes,-1,wide,DNS_MAX_NAME_BUFFER_LENGTH)) return {};
    return noDot(wide);
}

struct Net {
    WSADATA data{};
    int result = WSAStartup(MAKEWORD(2,2), &data);
    ~Net() { if (!result) WSACleanup(); }
};
struct Scan {
    std::mutex mutex;
    std::condition_variable changed;
    std::map<std::wstring,std::wstring> names;
    std::map<std::wstring,MoonLanHost> found;
    size_t pending=0;
    DWORD error=ERROR_SUCCESS;
};
void add(Scan& s, const std::wstring& instance, std::wstring address, int port) {
    if (!serviceInstance(instance) || !(safeName(address)||safeIpv6(address)) || address.front()==L'-' || !port) return;
    const auto key = lower(instance);
    if (!s.found.count(key) && s.found.size() >= 64) return;
    const auto label = instance.substr(0,instance.size()-std::size(service));
    if (label.empty() || std::any_of(label.begin(),label.end(),[](wchar_t c){return c<32 || c==127;})) return;
    s.found[key] = {label, std::move(address), port};
}
struct Browse {
    std::shared_ptr<Scan> state;
    DNS_SERVICE_BROWSE_REQUEST request{};
    DNS_SERVICE_CANCEL cancel{};
};
void WINAPI onBrowse(DWORD status, void* context, PDNS_RECORD records) {
    auto token = static_cast<std::shared_ptr<Browse>*>(context);
    const auto owner=*token;
    if (status == ERROR_SUCCESS) {
        auto& s=*owner->state;
        std::lock_guard<std::mutex> guard(s.mutex);
        for (auto* r=records;r;r=r->pNext) {
            if (!r->dwTtl) continue;
            const auto name=readRecordName(r->pName,r->Flags.S.CharSet);
            if (r->wType==DNS_TYPE_PTR && _wcsicmp(name.c_str(),service)==0) {
                auto instance=readRecordName(r->Data.PTR.pNameHost,r->Flags.S.CharSet);
                if (serviceInstance(instance) && s.names.size()<64) s.names.emplace(lower(instance),instance);
            } else if (r->wType==DNS_TYPE_SRV) {
                add(s,name,readRecordName(r->Data.SRV.pNameTarget,r->Flags.S.CharSet),r->Data.SRV.wPort);
            }
        }
    } else if (status!=ERROR_CANCELLED) {
        std::lock_guard<std::mutex> lock(owner->state->mutex);
        owner->state->error=status;
    }
    if(records) DnsRecordListFree(records,DnsFreeRecordList);
    // Windows guarantees a final ERROR_CANCELLED after DnsServiceBrowseCancel.
    if(status==ERROR_CANCELLED) delete token;
}
struct Resolve {
    std::shared_ptr<Scan> state;
    std::wstring instance;
    DNS_SERVICE_RESOLVE_REQUEST request{};
    DNS_SERVICE_CANCEL cancel{};
    bool done=false;
};
void WINAPI onResolve(DWORD status,void* context,PDNS_SERVICE_INSTANCE result) {
    std::unique_ptr<std::shared_ptr<Resolve>> token(static_cast<std::shared_ptr<Resolve>*>(context));
    auto op=*token;
    {
        std::lock_guard<std::mutex> lock(op->state->mutex);
        if (status==ERROR_SUCCESS && result) {
            wchar_t v4[INET_ADDRSTRLEN]{};
            std::wstring host;
            if (result->ip4Address && InetNtopW(AF_INET,result->ip4Address,v4,std::size(v4))) host=v4;
            else if (result->pszHostName) host=noDot(result->pszHostName);
            add(*op->state,op->instance,std::move(host),result->wPort);
        }
        op->done=true;
        --op->state->pending;
    }
    if (result) DnsServiceFreeInstance(result);
    op->state->changed.notify_all();
}
MoonReply reply(bool ok,std::wstring message) { MoonReply r; r.ok=ok; r.message=std::move(message); return r; }
int nibble(wchar_t c) {
    if(c>=L'0' && c<=L'9') return c-L'0';
    if(c>=L'a' && c<=L'f') return c-L'a'+10;
    if(c>=L'A' && c<=L'F') return c-L'A'+10;
    return -1;
}
}
namespace moonlan {
bool makeWakePacket(const std::wstring& input,std::array<unsigned char,102>& packet) {
    std::array<unsigned char,6> mac{};
    if (input.size()!=12 && input.size()!=17) return false;
    for(size_t i=0;i<mac.size();++i) {
        const auto p=input.size()==12?i*2:i*3;
        if(p && input.size()==17 && (input[p-1]!=input[2] || (input[2]!=L':' && input[2]!=L'-'))) return false;
        const int h=nibble(input[p]),l=nibble(input[p+1]);
        if(h<0 || l<0) return false;
        mac[i]=static_cast<unsigned char>(h*16+l);
    }
    if ((mac[0]&1) || std::all_of(mac.begin(),mac.end(),[](auto v){return v==0;})) return false;
    std::fill_n(packet.begin(),6,static_cast<unsigned char>(0xff));
    for (size_t i=0;i<16;++i) std::copy(mac.begin(),mac.end(),packet.begin()+6+i*6);
    return true;
}
std::wstring managementUrl(std::wstring host, int streamPort) {
    if (streamPort<1 || streamPort>=65535 || host.empty() || host.size()>255) return {};
    if (host.front()==L'[' && host.back()==L']') {
        host=host.substr(1,host.size()-2); if(!safeIpv6(host)) return {};
    }
    if (host.find(L':')!=host.npos) {
        if(!safeIpv6(host)) return {};
        auto zone=host.find(L'%'); if(zone!=host.npos) host.replace(zone,1,L"%25");
        host=L"["+host+L"]";
    } else if (!safeName(host) || host.front()==L'-') return {};
    return L"https://"+host+L":"+std::to_wstring(streamPort+1)+L"/";
}
}

MoonLanResult moonDiscoverLan() {
    Net network;
    if (network.result) return {{},tr(L"Windows 套接字初始化失败，可手动添加主机。",L"Windows networking initialization failed. Add the host manually.")};
    auto scan=std::make_shared<Scan>();
    auto browse=std::make_shared<Browse>();
    browse->state=scan;
    auto& b=browse->request;
    b.Version=DNS_QUERY_REQUEST_VERSION1; b.QueryName=service;
    b.pBrowseCallback=onBrowse; b.pQueryContext=new std::shared_ptr<Browse>(browse);
    const auto status=DnsServiceBrowse(&b,&browse->cancel);
    if (status!=DNS_REQUEST_PENDING) {
        delete static_cast<std::shared_ptr<Browse>*>(b.pQueryContext);
        return {{},tr(L"Windows mDNS 服务未能开始发现（",L"Windows mDNS discovery could not start (")+std::to_wstring(status)+tr(L"），可手动添加主机。",L"). Add the host manually.")};
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(2500));
    DnsServiceBrowseCancel(&browse->cancel);
    std::vector<std::shared_ptr<Resolve>> resolves;
    {
        std::lock_guard<std::mutex> lock(scan->mutex);
        for(const auto& [key,name]:scan->names) {
            if(scan->found.count(key)) continue;
            auto r=std::make_shared<Resolve>();
            r->state=scan; r->instance=name; resolves.push_back(r);
        }
        scan->pending=resolves.size();
    }
    for(auto& r:resolves) {
        r->request.Version=DNS_QUERY_REQUEST_VERSION1; r->request.QueryName=r->instance.data();
        r->request.pQueryContext=new std::shared_ptr<Resolve>(r); r->request.pResolveCompletionCallback=onResolve;
        auto code=DnsServiceResolve(&r->request,&r->cancel);
        if(code!=DNS_REQUEST_PENDING) onResolve(code,r->request.pQueryContext,nullptr);
    }
    MoonLanResult out;
    std::vector<std::shared_ptr<Resolve>> unfinished;
    {
        std::unique_lock<std::mutex> lock(scan->mutex);
        scan->changed.wait_for(lock,std::chrono::seconds(2),[&]{return !scan->pending;});
        for (const auto& r:resolves) if(!r->done) unfinished.push_back(r);
        for (const auto& e:scan->found) out.hosts.push_back(e.second);
        if (out.hosts.empty() && scan->error) out.message=tr(L"发现服务返回错误 ",L"Discovery service returned error ")+std::to_wstring(scan->error)+tr(L"；可手动添加主机。",L"; add the host manually.");
    }
    for(auto& r:unfinished) DnsServiceResolveCancel(&r->cancel);
    if(out.message.empty()) out.message=out.hosts.empty()?tr(L"此局域网没有发现 Sunshine 广播。可输入主机地址和端口手动添加。",L"No Sunshine broadcasts detected on this network. Enter the host address and port manually."):tr(L"找到 ",L"Found ")+std::to_wstring(out.hosts.size())+tr(L" 台广播串流服务的主机。",L" hosts advertising streaming services.");
    return out;
}

MoonReply moonWake(const std::wstring& macAddress) {
    std::array<unsigned char,102> packet{};
    if(!moonlan::makeWakePacket(macAddress,packet)) return reply(false,tr(L"需要主机网卡的有效单播 MAC，例如 02:11:22:33:44:55。",L"A valid unicast host MAC is required, e.g. 02:11:22:33:44:55."));
    Net net;
    if(net.result) return reply(false,tr(L"Windows 套接字初始化失败。",L"Windows networking initialization failed."));
    ULONG size=0;
    constexpr ULONG flags=GAA_FLAG_SKIP_ANYCAST|GAA_FLAG_SKIP_MULTICAST|GAA_FLAG_SKIP_DNS_SERVER;
    if(GetAdaptersAddresses(AF_INET,flags,nullptr,nullptr,&size)!=ERROR_BUFFER_OVERFLOW || !size) return reply(false,tr(L"没有找到可用的 IPv4 局域网接口。",L"No available IPv4 LAN interface."));
    std::vector<unsigned char> buffer(size);
    auto* adapter=reinterpret_cast<IP_ADAPTER_ADDRESSES*>(buffer.data());
    if(GetAdaptersAddresses(AF_INET,flags,nullptr,adapter,&size)!=NO_ERROR) return reply(false,tr(L"读取局域网接口失败。",L"Cannot read LAN interfaces."));
    int sent=0;
    std::set<ULONG> destinations;
    for(auto *a=adapter;a;a=a->Next) {
        if(a->OperStatus!=IfOperStatusUp || (a->IfType!=IF_TYPE_ETHERNET_CSMACD && a->IfType!=IF_TYPE_IEEE80211)) continue;
        for(auto *u=a->FirstUnicastAddress;u;u=u->Next) {
            if(!u->Address.lpSockaddr || u->Address.lpSockaddr->sa_family!=AF_INET || !u->OnLinkPrefixLength || u->OnLinkPrefixLength>30) continue;
            const auto* local=reinterpret_cast<const sockaddr_in*>(u->Address.lpSockaddr);
            const ULONG mask=0xffffffffUL << (32-u->OnLinkPrefixLength);
            const ULONG address=htonl(ntohl(local->sin_addr.s_addr) | ~mask);
            if(destinations.count(address)) continue;
            SOCKET sock=socket(AF_INET,SOCK_DGRAM,IPPROTO_UDP); if(sock==INVALID_SOCKET) continue;
            int yes=1;
            sockaddr_in source=*local; source.sin_port=0;
            sockaddr_in target{}; target.sin_family=AF_INET; target.sin_port=htons(9); target.sin_addr.s_addr=address;
            if(setsockopt(sock,SOL_SOCKET,SO_BROADCAST,reinterpret_cast<char*>(&yes),sizeof(yes))==0 &&
               bind(sock,reinterpret_cast<const sockaddr*>(&source),sizeof(source))==0 &&
               sendto(sock,reinterpret_cast<const char*>(packet.data()),static_cast<int>(packet.size()),0,reinterpret_cast<sockaddr*>(&target),sizeof(target))==static_cast<int>(packet.size())) {
                ++sent; destinations.insert(address);
            }
            closesocket(sock);
        }
    }
    return sent?reply(true,tr(L"已向局域网发送唤醒包。主机上线后请刷新连接状态。",L"Wake packet sent. Refresh host status after it wakes.")):reply(false,tr(L"没有可发送唤醒包的有线或无线局域网接口。",L"No Ethernet or Wi-Fi LAN interface can send wake packets."));
}
MoonReply moonManagePairing(const std::wstring& host,int streamPort) {
    const auto url=moonlan::managementUrl(host,streamPort);
    if(url.empty()) return reply(false,tr(L"主机地址或端口无效。",L"Invalid host address or port."));
    auto result=ShellExecuteW(nullptr,L"open",url.c_str(),nullptr,nullptr,SW_SHOWNORMAL);
    if (reinterpret_cast<INT_PTR>(result)<=32) return reply(false,tr(L"无法打开 Sunshine 管理页面：",L"Cannot open Sunshine administration: ")+url);
    return reply(true,tr(L"已打开 Sunshine 管理页。请登录并只撤销此客户端；如果主机禁止远程管理，请在主机上操作。",L"Sunshine administration page opened. Sign in and revoke this client only; if remote management is disabled, use the host PC."));
}
}
