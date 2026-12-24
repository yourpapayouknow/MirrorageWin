#include "head.h"
#include "mrg_locale.h"
#include "moon_backend.h"
#include <winhttp.h>
#include <xmllite.h>
#include <shlwapi.h>
#include <array>
#include <charconv>
#include <map>
#include <set>
#include <optional>

namespace mrg {
namespace {
using Microsoft::WRL::ComPtr;
MoonReply fail(const std::wstring &why) {
    MoonReply r;
    r.message = why;
    return r;
}
struct WinHandle {
    HANDLE h = nullptr;
    ~WinHandle() {
        if (h && h != INVALID_HANDLE_VALUE)
            CloseHandle(h);
    }
};
struct HttpHandle {
    HINTERNET h;
    ~HttpHandle() {
        if (h)
            WinHttpCloseHandle(h);
    }
};

bool parsePeer(const std::wstring &peer, std::wstring &host, INTERNET_PORT &port) {
    if (peer.empty() || peer.size() > 256 || peer.front() == L'-' ||
        peer.find_first_of(L" /\\@?#\t\r\n\"") != std::wstring::npos)
        return false;
    std::wstring ps;
    if (peer.front() == L'[') {
        auto close = peer.find(L']');
        if (close == peer.npos || close <= 1)
            return false;
        host = peer.substr(1, close - 1);
        if (close + 1 < peer.size()) {
            if (peer[close + 1] != L':' || close + 2 == peer.size())
                return false;
            ps = peer.substr(close + 2);
        }
    } else {
        auto colon = peer.find(L':');
        if (colon != peer.npos && colon == peer.rfind(L':')) {
            host = peer.substr(0, colon);
            ps = peer.substr(colon + 1);
            if (ps.empty())
                return false;
        } else
            host = peer;
    }
    if (host.empty() || host.front() == L'-')
        return false;
    for (wchar_t ch : host)
        if (!(iswalnum(ch) || ch == L'.' || ch == L'-' || ch == L'_' || ch == L':' || ch == L'%'))
            return false;
    port = 47989;
    if (!ps.empty()) {
        if (ps.size() > 5 || ps.find_first_not_of(L"0123456789") != ps.npos)
            return false;
        const unsigned long p = wcstoul(ps.c_str(), nullptr, 10);
        if (!p || p > 65535)
            return false;
        port = static_cast<INTERNET_PORT>(p);
    }
    return true;
}

MoonReply readServerInfo(const std::vector<BYTE> &data) {
    if (data.empty())
        return fail(tr(L"服务端返回空数据",L"Server returned no data"));
    ComPtr<IStream> in;
    in.Attach(SHCreateMemStream(data.data(), static_cast<UINT>(data.size())));
    ComPtr<IXmlReader> xml;
    if (!in ||
        FAILED(CreateXmlReader(__uuidof(IXmlReader), reinterpret_cast<void **>(xml.GetAddressOf()), nullptr)))
        return fail(tr(L"无法读取服务端 XML",L"Cannot read server XML"));
    if (FAILED(xml->SetProperty(XmlReaderProperty_DtdProcessing, DtdProcessing_Prohibit)) ||
        FAILED(xml->SetProperty(XmlReaderProperty_MaxElementDepth, 16)) || FAILED(xml->SetInput(in.Get())))
        return fail(tr(L"无法安全解析服务端 XML",L"Cannot safely parse server XML"));
    std::map<std::wstring, std::wstring> fields;
    bool validRoot = false;
    std::wstring field;
    XmlNodeType type;
    HRESULT hr;
    while ((hr = xml->Read(&type)) == S_OK) {
        UINT depth = 0, n = 0;
        const wchar_t *ptr = nullptr;
        if (FAILED(xml->GetDepth(&depth)))
            return fail(tr(L"服务端 XML 格式有误",L"Malformed server XML"));
        if (type == XmlNodeType_Element) {
            if (FAILED(xml->GetLocalName(&ptr, &n)))
                return fail(tr(L"服务端 XML 缺少节点名",L"Server XML is missing node names"));
            std::wstring name(ptr, n);
            if (depth == 0) {
                if (name != L"root" || xml->MoveToAttributeByName(L"status_code", nullptr) != S_OK ||
                    FAILED(xml->GetValue(&ptr, &n)) || std::wstring_view(ptr, n) != L"200")
                    return fail(tr(L"响应不是可用的 Sunshine / GameStream 服务",L"Response is not a usable Sunshine/GameStream service"));
                validRoot = true;
                xml->MoveToElement();
            } else if (depth == 1)
                field = name;
        }
        if ((type == XmlNodeType_Text || type == XmlNodeType_CDATA) && depth == 2 && !field.empty() &&
            SUCCEEDED(xml->GetValue(&ptr, &n)))
            fields[field].append(ptr, n);
        if (type == XmlNodeType_EndElement && depth == 1)
            field.clear();
    }
    if (FAILED(hr) || !validRoot || fields[L"uniqueid"].empty() || fields[L"appversion"].empty() ||
        fields[L"hostname"].empty())
        return fail(tr(L"响应缺少 GameStream 主机信息，请检查地址和 HTTP 端口",L"GameStream host information missing. Check the address and HTTP port."));
    MoonReply r;
    r.ok = true;
    r.supportsPhysicalModes = fields[L"FoundationPhysicalScreenModes"] == L"1";
    r.serverName = fields[L"hostname"];
    r.serverId = fields[L"uniqueid"];
    r.state = fields[L"state"];
    const auto mac = fields[L"mac"];
    bool validMac = mac.size() == 17;
    for (size_t i = 0; validMac && i < mac.size(); ++i)
        validMac = (i % 3 == 2) ? (mac[i] == L':' || mac[i] == L'-') : (iswxdigit(mac[i]) != 0);
    if (validMac && mac.find_first_of(L"123456789aAbBcCdDeEfF") != mac.npos)
        r.macAddress = mac;
    const auto &game = fields[L"currentgame"];
    if (!game.empty() && game.size() <= 10 && game.find_first_not_of(L"0123456789") == game.npos) {
        const auto id = _wcstoui64(game.c_str(), nullptr, 10);
        if (id <= INT_MAX) r.currentGame = static_cast<int>(id);
    }
    r.message = r.serverName + tr(L" 在线 · GameStream ",L" Online · GameStream ") + fields[L"appversion"];
    if (!r.state.empty())
        r.message += L" · " + r.state;
    return r;
}

// Inverse of CommandLineToArgvW. No shell or parsing of user-entered commands.
}
std::wstring moonPeer(const std::wstring &host, int port) {
    auto h = trmstr(host);
    if (h.empty() || port < 1 || port > 65535)
        return {};
    if (h.find(L':') != h.npos && h.front() != L'[')
        h = L"[" + h + L"]";
    if (port != 47989)
        h += L":" + std::to_wstring(port);
    std::wstring name;
    INTERNET_PORT p;
    return parsePeer(h, name, p) ? h : std::wstring();
}

MoonReply moonProbe(const std::wstring &peer) {
    std::wstring host;
    INTERNET_PORT port;
    if (!parsePeer(peer, host, port))
        return fail(tr(L"无效的主机地址或端口",L"Invalid host address or port"));
    HttpHandle session{WinHttpOpen(L"Mirrorage/Moonlight", WINHTTP_ACCESS_TYPE_NO_PROXY,
                                   WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0)};
    if (!session.h)
        return fail(tr(L"无法初始化 Windows 网络库",L"Cannot initialize Windows networking"));
    WinHttpSetTimeouts(session.h, 3500, 3500, 3500, 5000);
    HttpHandle conn{WinHttpConnect(session.h, host.c_str(), port, 0)};
    if (!conn.h)
        return fail(tr(L"无效的 Sunshine 主机",L"Invalid Sunshine host"));
    HttpHandle req{WinHttpOpenRequest(conn.h, L"GET", L"/serverinfo", nullptr, WINHTTP_NO_REFERER,
                                      WINHTTP_DEFAULT_ACCEPT_TYPES, 0)};
    DWORD disable = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
    if (!req.h || !WinHttpSetOption(req.h, WINHTTP_OPTION_DISABLE_FEATURE, &disable, sizeof(disable)) ||
        !WinHttpSendRequest(req.h, WINHTTP_NO_ADDITIONAL_HEADERS, 0, nullptr, 0, 0, 0) ||
        !WinHttpReceiveResponse(req.h, nullptr))
        return fail(tr(L"无法连接 ",L"Cannot connect to ") + peer + tr(L"；请核对主机地址、Sunshine HTTP 端口和防火墙",L"; check host address, Sunshine HTTP port and firewall"));
    DWORD status = 0, n = sizeof(status);
    if (!WinHttpQueryHeaders(req.h, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, nullptr, &status,
                             &n, nullptr) ||
        status != 200)
        return fail(tr(L"Sunshine HTTP 状态：",L"Sunshine HTTP status: ") + std::to_wstring(status));
    std::array<BYTE, 4096> buf;
    std::vector<BYTE> all;
    const auto until = GetTickCount64() + 6000;
    for (;;) {
        DWORD got = 0;
        if (GetTickCount64() > until ||
            !WinHttpReadData(req.h, buf.data(), static_cast<DWORD>(buf.size()), &got))
            return fail(tr(L"读取能力信息超时",L"Capability query timed out"));
        if (!got)
            break;
        if (all.size() + got > 65536)
            return fail(tr(L"服务端能力响应过大",L"Server capability response too large"));
        all.insert(all.end(), buf.begin(), buf.begin() + got);
    }
    return readServerInfo(all);
}

std::wstring moonValidate(const HostPrf &p) {
    const auto &m = p.ml;
    if (moonPeer(p.host, p.port).empty())
        return tr(L"请输入有效 Sunshine 主机地址和端口",L"Enter a valid Sunshine host address and port");
    if (m.physicalMode < 0 || m.physicalMode > 2 || (m.physicalMode > 0 && !moonPhysicalModeApiAvailable()))
        return tr(L"此引擎不支持所选的主机物理显示模式",L"This engine does not support the selected host display mode");
    if (m.physicalMode != 0 && m.output == 2)
        return tr(L"熄屏或隐私画面必须使用主机虚拟屏，请取消选择物理显示器",L"Screen blanking or privacy requires a virtual display. Deselect physical display.");
    if (m.output < 0 || m.output > 2)
        return tr(L"无效的显示器模式",L"Invalid display mode");
    if (m.output != 0 && !moonDisplayApiAvailable())
        return tr(L"此引擎缺少显示器选择接口；请更新引擎或改为跟随主机",L"Display selection is unavailable. Update the engine or select Follow host.");
    if (m.output == 2 && (m.displayTarget.empty() || m.displayTarget.size() > 1024 ||
                          std::any_of(m.displayTarget.begin(), m.displayTarget.end(),
                                      [](wchar_t c) { return c < 32 || c == 127; })))
        return tr(L"请重新选择有效的远端物理显示器",L"Select a valid remote physical display again");
    if (m.appId < 0 || (m.appId > 0 && !moonAppIdApiAvailable()))
        return tr(L"此引擎无法按所选应用 ID 启动，请更新专用引擎",L"The engine cannot launch the selected app ID. Update the streaming engine.");
    if (m.app.empty() || m.app.size() > 512 || (m.appId == 0 && m.app.front() == L'-') ||
        m.app.find_first_of(L"\r\n") != m.app.npos)
        return tr(L"请选择远端应用",L"Select a remote app");
    if (m.width < 128 || m.width > 16384 || m.height < 128 || m.height > 16384 || m.fps < 10 || m.fps > 480 ||
        m.bitrate < 500 || m.bitrate > 800000)
        return tr(L"分辨率 / FPS / 码率超出 V+ 范围",L"Resolution, FPS or bitrate exceeds V+ limits");
    if (m.codec < 0 || m.codec > 4 || m.decoder < 0 || m.decoder > 2 || m.window < 0 || m.window > 2 ||
        m.audio < 0 || m.audio > 3)
        return tr(L"无效的 Moonlight 会话设置",L"Invalid Moonlight session settings");
    return {};
}
std::wstring moonStreamArgs(const HostPrf &p) { return moonValidate(p).empty() ? std::wstring(tr(L"内置 Sunshine 串流",L"Built-in Sunshine streaming")) : std::wstring{}; }
} // namespace mrg
