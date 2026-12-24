// Offline regression only. Real Sunshine pairing, posters and media are checked by the GUI live test.
#include <winsock2.h>
#include <ws2tcpip.h>
#include <tlhelp32.h>
#include "head.h"
#include "moon_backend.h"
#include "moon_wire.h"
#include <roapi.h>
#include <iostream>

namespace fs = std::filesystem;
#define REQUIRE(x) do { if (!(x)) { std::cerr << "failed at line " << __LINE__ << ": " #x "\n"; return 1; } } while (false)

namespace {
struct TempProfile {
    fs::path path;
    ~TempProfile() {
        std::error_code ec;
        if (!path.empty()) fs::remove_all(path, ec);
    }
    bool init() {
        GUID guid{};
        wchar_t name[40]{};
        if (FAILED(CoCreateGuid(&guid)) || !StringFromGUID2(guid, name, 40)) return false;
        auto candidate = fs::temp_directory_path() / (std::wstring(L"MirrorageMoonNativeTest-") + name);
        if (!fs::create_directory(candidate)) return false;
        path = candidate;
        return SetEnvironmentVariableW(L"APPDATA", path.c_str()) && SetEnvironmentVariableW(L"LOCALAPPDATA", path.c_str());
    }
};

bool qtAbsent() {
    HANDLE snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, GetCurrentProcessId());
    if (snapshot == INVALID_HANDLE_VALUE) return false;
    MODULEENTRY32W e{};
    e.dwSize = sizeof(e);
    bool clean = Module32FirstW(snapshot, &e) != FALSE;
    if (clean) do {
        if (_wcsnicmp(e.szModule, L"Qt6", 3) == 0 || _wcsnicmp(e.szModule, L"Qt5", 3) == 0) { clean = false; break; }
    } while (Module32NextW(snapshot, &e));
    CloseHandle(snapshot);
    return clean;
}

// A loopback HTTP peer for the public /serverinfo operation only. It cannot pair or start a session.
struct ProbePeer {
    SOCKET listener = INVALID_SOCKET;
    std::thread worker;
    unsigned short port = 0;
    bool served = false;
    bool start(std::string body) {
        listener = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
        if (listener == INVALID_SOCKET) return false;
        sockaddr_in where{};
        where.sin_family = AF_INET;
        where.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        int len = sizeof(where);
        if (bind(listener, reinterpret_cast<sockaddr*>(&where), len) != 0 ||
            getsockname(listener, reinterpret_cast<sockaddr*>(&where), &len) != 0 ||
            listen(listener, 1) != 0) return false;
        port = ntohs(where.sin_port);
        worker = std::thread([this, body=std::move(body)] {
            fd_set fds; FD_ZERO(&fds); FD_SET(listener, &fds);
            timeval t{6,0};
            if (select(0, &fds, nullptr, nullptr, &t) != 1) return;
            SOCKET c = accept(listener, nullptr, nullptr);
            if (c == INVALID_SOCKET) return;
            DWORD timeout = 3500;
            setsockopt(c, SOL_SOCKET, SO_RCVTIMEO, reinterpret_cast<const char*>(&timeout), sizeof(timeout));
            std::string request;
            char data[1024];
            while (request.size() < 8192 && request.find("\r\n\r\n") == request.npos) {
                const int n = recv(c, data, sizeof(data), 0);
                if (n <= 0) break;
                request.append(data, static_cast<size_t>(n));
            }
            constexpr std::string_view route = "GET /serverinfo";
            served = request.rfind(route, 0) == 0 && request.size() > route.size() &&
                     (request[route.size()] == ' ' || request[route.size()] == '?');
            const auto response = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/xml\r\nContent-Length: " +
                                  std::to_string(body.size()) + "\r\n\r\n" + body;
            size_t done = 0;
            while (done < response.size()) {
                int n = send(c, response.data() + done, static_cast<int>(response.size()-done), 0);
                if (n <= 0) break;
                done += static_cast<size_t>(n);
            }
            shutdown(c, SD_SEND);
            closesocket(c);
        });
        return true;
    }
    bool finish() { if(worker.joinable()) worker.join(); return served; }
    ~ProbePeer() {
        if(worker.joinable()) worker.join();
        if(listener != INVALID_SOCKET) closesocket(listener);
    }
};
}

int main() {
    using namespace mrg;
    // A successful positive operation cannot have relied on a detached or hidden executable.
    PROCESS_MITIGATION_CHILD_PROCESS_POLICY pol{};
    pol.NoChildProcessCreation = 1;
    REQUIRE(SetProcessMitigationPolicy(ProcessChildProcessPolicy, &pol, sizeof(pol)));
    REQUIRE(qtAbsent());
    TempProfile home;
    REQUIRE(home.init());
    REQUIRE(fs::is_empty(home.path));

    REQUIRE(moonPeer(L" 192.0.2.9 ", 47989) == L"192.0.2.9");
    REQUIRE(moonPeer(L"fe80::1", 48189) == L"[fe80::1]:48189");
    REQUIRE(moonPeer(L"https://bad.invalid", 47989).empty());
    REQUIRE(moonPeer(L"-quit", 47989).empty());
    REQUIRE(!moonProbe(L"127.0.0.1:65536").ok);
    for(int language:{1,2}){
        setLocale(language);
        HostPrf invalid;invalid.host.clear();
        REQUIRE(moonValidate(invalid)==tr(L"请输入有效 Sunshine 主机地址和端口",L"Enter a valid Sunshine host address and port"));
        REQUIRE(moonProbe(L"127.0.0.1:65536").message==tr(L"无效的主机地址或端口",L"Invalid host address or port"));
    }
    REQUIRE(!moonPair(L"127.0.0.1:65536", L"123X").ok);

    HostPrf a;
    a.moon = true; a.host = L"127.0.0.1"; a.port = 47989;
    a.ml.app = L"桌面 🎮"; a.ml.appId = 42;
    {struct Apartment {HRESULT r=RoInitialize(RO_INIT_MULTITHREADED);~Apartment(){if(SUCCEEDED(r))RoUninitialize();}} apt;
     a.name=L"客厅游戏机";REQUIRE(moonDecodeSession(moonEncodeSession(a)).name==a.name);
     auto legacy=a;legacy.name.clear();auto oldRequest=moonEncodeSession(legacy);
     REQUIRE(oldRequest.find("hostLabel")==std::string::npos && moonDecodeSession(oldRequest).name==legacy.host);}
    REQUIRE(moonPrepare(a).ok);
    REQUIRE(moonPrepare(a).ok); // parameter validation has no side effects
    HostPrf bad = a;
    bad.ml.width = 2;
    REQUIRE(!moonValidate(bad).empty() && !moonPrepare(bad).ok);
    SessCtx idle;
    REQUIRE(!moonStart(idle, bad, nullptr).ok);
    stpproc(idle);
    REQUIRE(!idle.running.load() && !idle.reader.joinable() && idle.hproc == nullptr);
    bad = a; bad.ml.physicalMode = 2; bad.ml.output = 2; bad.ml.displayTarget = L"fixture";
    REQUIRE(!moonPrepare(bad).ok);
    bad = a; bad.ml.advanced[L"unknown"] = L"true";
    REQUIRE(!moonPrepare(bad).ok);
    bad = a; bad.ml.hdr = true; bad.ml.advanced = {{L"hdrbrightnessmode",L"2"}, {L"hdrmaxbrightness",L"400"}, {L"hdrmaxaveragebrightness",L"600"}};
    REQUIRE(!moonPrepare(bad).ok);
    REQUIRE(!fs::exists(home.path / L"Mirrorage" / L"Engines")); // no Qt extraction or implicit installation

    // Old per-host values are persisted by Mirrorage, independently of which features the host supports.
    a.ml.advanced = {{L"playbackVolume", L"42"}, {L"mouseMode", L"2"}};
    a.ml.physicalMode=1; a.ml.bitrate=18000; a.ml.fps=90; a.ml.audio=1;
    HostPrf other=a; other.host=L"localhost"; other.ml.appId=77; other.ml.advanced[L"playbackVolume"]=L"17";
    HostPrf apple; apple.host=L"mac.example"; apple.port=5900; apple.clipbrd=false; apple.curtain=true;
    HostPrf rdp; rdp.rdp=true; rdp.host=L"rdp.example"; rdp.port=3389; rdp.rd.mic=true;
    AppCfg save; save.hosts={a, other, apple, rdp}; REQUIRE(svprfs(save));
    AppCfg loaded; ldprfs(loaded); REQUIRE(loaded.hosts.size()==4);
    const auto &one=loaded.hosts[0], &two=loaded.hosts[1];
    REQUIRE(one.moon && !one.rdp && one.ml.app == a.ml.app && one.ml.appId==42 && one.ml.physicalMode==1);
    REQUIRE(one.ml.advanced==a.ml.advanced && one.ml.fps==90 && one.ml.bitrate==18000 && one.ml.audio==1);
    REQUIRE(two.ml.advanced==other.ml.advanced && two.ml.appId==77);
    REQUIRE(!loaded.hosts[2].moon && !loaded.hosts[2].rdp && loaded.hosts[2].curtain && !loaded.hosts[2].clipbrd);
    REQUIRE(!loaded.hosts[3].moon && loaded.hosts[3].rdp && loaded.hosts[3].rd.mic);

    WSADATA ws{}; REQUIRE(WSAStartup(MAKEWORD(2,2), &ws)==0);
    struct EndSockets { ~EndSockets() { WSACleanup(); } } endSockets;
    ProbePeer known;
    REQUIRE(known.start(u8"<?xml version=\"1.0\" encoding=\"UTF-8\"?><root status_code=\"200\">"
        "<hostname>客厅 PC</hostname><uniqueid>fixture-1</uniqueid><appversion>7.1.0.0</appversion>"
        "<GfeVersion>3.23.0.74</GfeVersion><state>SUNSHINE_SERVER_FREE</state><currentgame>0</currentgame>"
        "<PairStatus>0</PairStatus><HttpsPort>47984</HttpsPort><mac>02:11:22:33:44:55</mac></root>"));
    auto info=moonProbe(moonPeer(L"127.0.0.1",known.port));
    REQUIRE(known.finish() && info.ok && info.serverName==L"客厅 PC" && info.serverId==L"fixture-1" && info.currentGame==0);
    // Real Sunshine application IDs are non-negative signed 32-bit values, often ten digits.
    // An out-of-range or malformed ID stays unknown; it must never wrap to zero/free.
    for (const auto& c : std::vector<std::pair<std::string,int>>{{"1191261554",1191261554},{"2147483647",INT_MAX},
            {"2147483648",-1},{"9999999999",-1},{"1191261554x",-1},{"-1",-1}}) {
        ProbePeer boundary;
        const auto xml=std::string("<root status_code=\"200\"><hostname>QA</hostname><uniqueid>qa</uniqueid>")+
             "<appversion>7.1</appversion><state>SUNSHINE_SERVER_BUSY</state><currentgame>"+c.first+"</currentgame></root>";
        REQUIRE(boundary.start(xml)); const auto result=moonProbe(moonPeer(L"127.0.0.1",boundary.port));
        REQUIRE(boundary.finish() && result.ok && result.currentGame==c.second);
    }
    ProbePeer malformed; REQUIRE(malformed.start("<root status_code=\"200\"></root>"));
    REQUIRE(!moonProbe(moonPeer(L"127.0.0.1", malformed.port)).ok && malformed.finish());
    REQUIRE(qtAbsent());
    std::puts("Native backend offline: child creation prohibited, own profile, loopback probe, validation and isolation passed.");
    return 0;
}
