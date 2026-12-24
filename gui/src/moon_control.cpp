// In-process Sunshine/V+ control plane; no shell, Qt or external client.
#include "head.h"
#include "mrg_locale.h"
#include "moon_control.h"
#include "moon_identity.h"
#include "moon_file_transport.h"
#include "moon_usb_transport.h"
#include <winrt/Windows.Foundation.h>
#include <openssl/http.h>
#include "picohttpparser.h"
#undef ssize_t
#include <openssl/err.h>
#include <xmllite.h>
#include <shlwapi.h>
#include <winrt/Windows.Data.Json.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <charconv>
#include <set>
#include <ctime>
#include <future>
namespace mrg {
namespace {
using namespace moon;
using Map = std::map<Bytes, Bytes>;
struct Xml {
    Map fields;
    std::vector<Map> apps;
};
struct Unpaired {};
int integer(const Bytes &s, int fallback = -1) {
    int v = 0;
    auto r = std::from_chars(s.data(), s.data() + s.size(), v);
    return r.ec == std::errc() && r.ptr == s.data() + s.size() ? v : fallback;
}
Bytes encode(const Bytes &s) {
    Bytes v;
    for (unsigned char c : s) {
        if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '-' || c == '_' ||
            c == '.' || c == '~')
            v += char(c);
        else {
            const char *t = "0123456789ABCDEF";
            v += '%';
            v += t[c >> 4];
            v += t[c & 15];
        }
    }
    return v;
}
MoonReply ok(std::wstring m) {
    MoonReply r;
    r.ok = true;
    r.message = std::move(m);
    return r;
}
template <class F> MoonReply safely(F &&f) {
    try {
        return f();
    } catch (const Unpaired &) {
        MoonReply r;
        r.pairingRequired = true;
        r.message = tr(L"此主机需要在配置页完成 PIN 配对",L"Pair this host with a PIN in host setup first");
        return r;
    } catch (const Issue &e) {
        MoonReply r;
        r.message = e.message;
        return r;
    } catch (...) {
        MoonReply r;
        r.message = tr(L"Sunshine 响应格式错误或本机资源不足",L"Malformed Sunshine response or insufficient local resources");
        return r;
    }
}
Xml parse(const Bytes &data) {
    require(!data.empty() && data.size() < 4200000, tr(L"Sunshine 响应长度无效",L"Invalid Sunshine response length"));
    Microsoft::WRL::ComPtr<IStream> in;
    in.Attach(SHCreateMemStream((const BYTE *)data.data(), UINT(data.size())));
    Microsoft::WRL::ComPtr<IXmlReader> x;
    require(in && SUCCEEDED(CreateXmlReader(__uuidof(IXmlReader), (void **)x.GetAddressOf(), nullptr)) &&
                SUCCEEDED(x->SetProperty(XmlReaderProperty_DtdProcessing, DtdProcessing_Prohibit)) &&
                SUCCEEDED(x->SetProperty(XmlReaderProperty_MaxElementDepth, 16)) && SUCCEEDED(x->SetInput(in.Get())),
            tr(L"无法初始化 XML 读取器",L"Cannot initialize XML reader"));
    Xml result;
    std::vector<Bytes> path;
    bool root = false;
    HRESULT hr;
    XmlNodeType t;
    while ((hr = x->Read(&t)) == S_OK) {
        const wchar_t *v = nullptr;
        UINT n = 0, d = 0;
        require(SUCCEEDED(x->GetDepth(&d)) && d < 16, tr(L"主机响应嵌套过深",L"Host response nesting too deep"));
        if (t == XmlNodeType_Element) {
            require(SUCCEEDED(x->GetLocalName(&v, &n)), tr(L"无效 XML 标签",L"Invalid XML tag"));
            path.resize(d + 1);
            path[d] = wtoutf(std::wstring(v, n));
            if (d == 0) {
                require(!root && path[d] == "root" && x->MoveToAttributeByName(L"status_code", nullptr) == S_OK &&
                            SUCCEEDED(x->GetValue(&v, &n)),
                        tr(L"响应不是 GameStream 服务",L"Response is not a GameStream service"));
                std::wstring code(v, n);
                root = true;
                if (code == L"401" || code == L"403")
                    throw Unpaired();
                if (code != L"200")
                    throw Issue(tr(L"Sunshine 返回状态 ",L"Sunshine returned status ") + code);
                x->MoveToElement();
            }
            if (d == 1 && path[1] == "App") {
                require(result.apps.size() < 4096, tr(L"主机应用数过多",L"Too many host applications"));
                result.apps.emplace_back();
            }
        } else if ((t == XmlNodeType_Text || t == XmlNodeType_CDATA) && SUCCEEDED(x->GetValue(&v, &n))) {
            if (d == 2 && path.size() >= 2)
                result.fields[path[1]] += wtoutf(std::wstring(v, n));
            if (d == 3 && path.size() >= 3 && path[1] == "App" && !result.apps.empty())
                result.apps.back()[path[2]] += wtoutf(std::wstring(v, n));
        }
    }
    require(root && hr == S_FALSE, tr(L"Sunshine XML 返回不完整",L"Incomplete Sunshine XML response"));
    return result;
}
// The pinned leaf, proven during PIN pairing, is this peer's trust anchor.
// Verify it inside the TLS handshake, before sending HTTP or client identity.
int verifyPinned(X509_STORE_CTX *store, void *arg) {
    auto x = X509_STORE_CTX_get0_cert(store);
    if (x && arg && X509_cmp(x, (X509 *)arg) == 0 && X509_cmp_current_time(X509_get0_notBefore(x)) < 0 &&
        X509_cmp_current_time(X509_get0_notAfter(x)) > 0) {
        X509_STORE_CTX_set_error(store, X509_V_OK);
        return 1;
    }
    X509_STORE_CTX_set_error(store, X509_V_ERR_CERT_REJECTED);
    return 0;
}
struct Endpoint {
    Bytes host;
    int port = 47989;
};
Endpoint endpoint(const std::wstring &peer) {
    std::wstring h = peer, port;
    require(!peer.empty() && peer.size() <= 260, tr(L"无效主机地址",L"Invalid host address"));
    if (h.front() == L'[') {
        auto p = h.find(L']');
        require(p != h.npos, tr(L"无效 IPv6 地址",L"Invalid IPv6 address"));
        if (p + 1 < h.size()) {
            require(h[p + 1] == L':', tr(L"无效端口",L"Invalid port"));
            port = h.substr(p + 2);
            require(!port.empty(), tr(L"无效端口",L"Invalid port"));
        }
        h = h.substr(1, p - 1);
    } else if (auto p = h.find(L':'); p != h.npos && p == h.rfind(L':')) {
        port = h.substr(p + 1);
        h.resize(p);
        require(!port.empty(), tr(L"无效端口",L"Invalid port"));
    }
    int p = port.empty() ? 47989 : integer(wtoutf(port));
    require(!h.empty() && h.front() != L'-' && p > 0 && p <= 65535 &&
                std::all_of(h.begin(), h.end(),
                            [](wchar_t c) {
                                return iswalnum(c) || c == L':' || c == L'.' || c == L'-' || c == L'_' || c == L'%';
                            }),
            tr(L"无效主机地址或端口",L"Invalid host address or port"));
    return {wtoutf(h), p};
}
Bio dial(const Endpoint &ep, int port, const Identity &id, X509 *pin, int seconds) {
    ERR_clear_error();
    Ptr<SSL_CTX, SSL_CTX_free> tls;
    Bio wire;
    auto host = ep.host.find(':') != Bytes::npos ? "[" + ep.host + "]" : ep.host;
    if (pin) {
        tls.reset(SSL_CTX_new(TLS_client_method()));
        require(!!tls && SSL_CTX_set_min_proto_version(tls.get(), TLS1_2_VERSION) > 0 &&
                    SSL_CTX_use_certificate(tls.get(), id.cert.get()) == 1 &&
                    SSL_CTX_use_PrivateKey(tls.get(), id.key.get()) == 1,
                tr(L"无法初始化身份验证 TLS",L"Could not initialize TLS for authentication"));
        SSL_CTX_set_verify(tls.get(), SSL_VERIFY_PEER, nullptr);
        SSL_CTX_set_cert_verify_callback(tls.get(), verifyPinned, pin);
        wire.reset(BIO_new_ssl_connect(tls.get()));
    } else
        wire.reset(BIO_new(BIO_s_connect()));
    require(!!wire && BIO_set_conn_hostname(wire.get(), host.c_str()) > 0 &&
                BIO_set_conn_port(wire.get(), std::to_string(port).c_str()) > 0,
            tr(L"无法初始化主机连接",L"Could not initialize host connection"));
    require(BIO_do_connect_retry(wire.get(), std::min(seconds, 7), 50) > 0, tr(L"无法连接主机或主机固定证书验证失败",L"Unable to connect or verify the pinned host certificate"));
    BIO_set_nbio(wire.get(), 1); // limit response waits, including fragmented reads
    if (pin) {
        SSL *s = nullptr;
        BIO_get_ssl(wire.get(), &s);
        require(s && SSL_get_verify_result(s) == X509_V_OK && SSL_get0_peer_certificate(s) &&
                    X509_cmp(pin, SSL_get0_peer_certificate(s)) == 0,
                tr(L"主机固定证书验证失败",L"Pinned host certificate verification failed"));
    }
    return wire;
}
Bytes request(const Endpoint &ep, int port, const Identity &id, X509 *pin, const Bytes &path, int seconds, size_t max) {
    auto deadline = std::time(nullptr) + seconds;
    auto wire = dial(ep, port, id, pin, seconds);
    auto host = ep.host.find(':') != Bytes::npos ? "[" + ep.host + "]" : ep.host;
    // Use HTTP/1.0 with Connection: close; never follow a redirect.
    auto req = std::unique_ptr<OSSL_HTTP_REQ_CTX, decltype(&OSSL_HTTP_REQ_CTX_free)>(
        OSSL_HTTP_REQ_CTX_new(wire.get(), wire.get(), 16384), OSSL_HTTP_REQ_CTX_free);
    require(req && OSSL_HTTP_REQ_CTX_set_request_line(req.get(), 0, nullptr, nullptr, path.c_str()) &&
                OSSL_HTTP_REQ_CTX_add1_header(req.get(), "Host", (host + ":" + std::to_string(port)).c_str()) &&
                OSSL_HTTP_REQ_CTX_add1_header(req.get(), "Connection", "close") &&
                OSSL_HTTP_REQ_CTX_set_expected(req.get(), nullptr, 0, seconds, 0) &&
                OSSL_HTTP_REQ_CTX_set1_req(req.get(), nullptr, nullptr, nullptr),
            tr(L"无法创建主机请求",L"Cannot create host request"));
    OSSL_HTTP_REQ_CTX_set_max_response_length(req.get(), static_cast<unsigned long>(max));
    auto *body = OSSL_HTTP_REQ_CTX_exchange(req.get());
    require(body, tr(L"Sunshine 请求失败、超时或拒绝了该功能",L"Sunshine request failed, timed out or feature was denied"));
    auto expected = OSSL_HTTP_REQ_CTX_get_resp_len(req.get());
    require(expected <= max, tr(L"主机响应过大",L"Host response too large"));
    Bytes out;
    char buf[16384];
    while (!expected || out.size() < expected) {
        require(std::time(nullptr) <= deadline, tr(L"读取主机响应超时",L"Host response timed out"));
        auto remaining = expected ? expected - out.size() : sizeof(buf);
        int n = BIO_read(body, buf, int(std::min<size_t>(sizeof(buf), remaining)));
        if (n > 0) {
            require(out.size() + n <= max, tr(L"主机响应过大",L"Host response too large"));
            out.append(buf, n);
            continue;
        }
        if (BIO_should_retry(body)) {
            require(BIO_wait(body, deadline, 50) > 0, tr(L"读取主机响应超时",L"Host response timed out"));
            continue;
        }
        break;
    }
    require(!out.empty() && (!expected || out.size() == expected), tr(L"主机响应不完整",L"Incomplete host response"));
    return out;
}
struct Client {
    Endpoint ep;
    std::shared_ptr<const Identity> id;
    int https = 0;
    Map info;
    Bytes uuid;
    Cert pin;
    explicit Client(const std::wstring &peer) : ep(endpoint(peer)), id(identity()) {
        info = xml("serverinfo", "", false).fields;
        uuid = info["uniqueid"];
        require(!uuid.empty() && !info["appversion"].empty(), tr(L"无效主机信息",L"Invalid host information"));
        https = integer(info["HttpsPort"], ep.port - 5);
        require(https > 0 && https <= 65535, tr(L"无效 HTTPS 端口",L"Invalid HTTPS port"));
        pin = pinFor(uuid);
    }
    Bytes get(const Bytes &verb, const Bytes &args, bool secure = true, int secs = 8, size_t limit = 2 * 1024 * 1024) {
        if (secure && !pin)
            throw Unpaired();
        wchar_t computer[MAX_COMPUTERNAME_LENGTH + 1]{};
        DWORD n = DWORD(std::size(computer));
        if (!GetComputerNameW(computer, &n))
            wcscpy_s(computer, L"Mirrorage");
        return request(ep, secure ? https : ep.port, *id, secure ? pin.get() : nullptr,
                       "/" + verb + "?uniqueid=" + id->uid + "&uuid=" + hex(random(16)) +
                           "&clientname=" + encode(wtoutf(computer)) + (args.empty() ? "" : "&" + args),
                       secs, limit);
    }
    Xml xml(const Bytes &verb, const Bytes &args, bool secure = true, int secs = 8) {
        return parse(get(verb, args, secure, secs));
    }
    void auth(int timeout = 8) {
        if (!pin)
            throw Unpaired();
        info = xml("serverinfo", "", true, timeout).fields;
        require(info["uniqueid"] == uuid, tr(L"配对主机身份与当前主机不符",L"Paired identity does not match this host"));
        if (info["PairStatus"] != "1")
            throw Unpaired();
    }
    int current() {
        const auto &state = info["state"];
        auto ends = [&](const Bytes &s) {
            return state.size() >= s.size() && state.compare(state.size() - s.size(), s.size(), s) == 0;
        };
        if (ends("_SERVER_FREE"))
            return 0;
        require(ends("_SERVER_BUSY"), tr(L"主机应用状态未知",L"Unknown host application state"));
        const int id = integer(info["currentgame"]);
        require(id > 0, tr(L"主机返回无效应用编号",L"Invalid application ID returned by host"));
        return id;
    }
};
bool png(const Bytes &s) {
    return s.size() > 32 && s.compare(0, 8, "\x89PNG\r\n\x1a\n", 8) == 0 && s.compare(12, 4, "IHDR") == 0;
}
std::filesystem::path coverPath(Client &c, int id, const Bytes &name) {
    return privateRoot() / L"boxart" / hex(digest(c.uuid)) /
           (std::to_string(id) + "-" + hex(digest(name)).substr(0, 16) + ".png");
}
std::wstring art(Client &c, int id, const Bytes &name, bool update) {
    const auto file = coverPath(c, id, name);
    std::error_code ec;
    const std::wstring previous = std::filesystem::is_regular_file(file, ec) ? file.wstring() : L"";
    if (!update && !previous.empty())
        return previous;
    try {
        auto image =
            c.get("appasset", "appid=" + std::to_string(id) + "&AssetType=2&AssetIdx=0", true, 4, 8 * 1024 * 1024);
        if (!png(image))
            return previous;
        atomicWrite(file, image);
        return file.wstring();
    } catch (...) {
        return previous;
    }
}
MoonReply catalog(Client &c, bool fetch, bool useCache = false, bool update = false) {
    const auto file = privateRoot() / L"boxart" / hex(digest(c.uuid)) / L"applist.xml";
    Xml list;
    bool loaded = false;
    if (useCache && !update) {
        std::ifstream f(file, std::ios::binary | std::ios::ate);
        const auto size = f.tellg();
        if (size > 0 && size <= 2 * 1024 * 1024) {
            Bytes raw(static_cast<size_t>(size), '\0');
            f.seekg(0);
            if (f.read(raw.data(), static_cast<std::streamsize>(size))) {
                try { list = parse(raw); loaded = true; } catch (...) { /* re-fetch a damaged cache */ }
            }
        }
    }
    Bytes fresh;
    if (!loaded) { fresh = c.get("applist", ""); list = parse(fresh); }
    MoonReply reply = ok(tr(L"已配对",L"Paired"));
    reply.serverId = utftow(c.uuid);
    reply.supportsPhysicalModes = c.info["FoundationPhysicalScreenModes"] == "1";
    reply.currentGame = c.current();
    std::set<int> seen;
    for (auto &item : list.apps) {
        int id = integer(item["ID"]);
        auto title = item["AppTitle"];
        require(id > 0 && !title.empty() && seen.insert(id).second, tr(L"主机应用 ID 或名称无效",L"Invalid host app ID or name"));
        reply.appIds.push_back(id);
        reply.apps.push_back(utftow(title));
        std::error_code ec;
        auto cover = coverPath(c,id,title);
        reply.appArtPaths.push_back(std::filesystem::is_regular_file(cover,ec) ? cover.wstring() : L"");
    }
    if (useCache && !loaded) { try { atomicWrite(file,fresh); } catch (...) { /* still usable this session */ } }
    if (fetch) {
        auto until = GetTickCount64() + 10000;
        for (size_t i = 0; i < reply.apps.size() && GetTickCount64() < until;) {
            std::vector<std::pair<size_t,std::future<std::wstring>>> batch;
            size_t base = i;
            for (; i < reply.apps.size() && i < base + 4; ++i) {
                // The cache paths were checked above. Only an explicit refresh
                // or a missing file needs a worker and another cover lookup.
                if (!update && !reply.appArtPaths[i].empty())
                    continue;
                auto name = wtoutf(reply.apps[i]);
                int id = reply.appIds[i];
                batch.emplace_back(i, std::async(std::launch::async, [&c, id, name, update] { return art(c, id, name, update); }));
            }
            for (auto &[index, result] : batch)
                reply.appArtPaths[index] = result.get();
        }
    }
    reply.message += L" · " + std::to_wstring(reply.apps.size()) + tr(L" 个应用",L" apps");
    return reply;
}
} // namespace
bool moonPhysicalModeApiAvailable() { return true; }
bool moonDisplayApiAvailable() { return true; }
bool moonAppIdApiAvailable() { return true; }
MoonReply moonGallery(const std::wstring &peer, bool update) {
    return safely([&] { Client c(peer); c.auth(); return catalog(c,true,true,update); });
}
MoonReply moonCheckPair(const std::wstring &peer) {
    return safely([&] { Client c(peer); c.auth(); auto r=ok(tr(L"已配对",L"Paired"));
        r.serverId=utftow(c.uuid); r.currentGame=c.current();
        r.supportsPhysicalModes=c.info["FoundationPhysicalScreenModes"]=="1"; return r; });
}
MoonReply moonApps(const std::wstring &peer, bool fetch) {
    return safely([&] {
        Client c(peer);
        c.auth();
        return catalog(c, fetch);
    });
}
MoonReply moonPair(const std::wstring &peer, const std::wstring &pin) {
    return safely([&] {
        using namespace moon;
        require(pin.size() == 4 && pin.find_first_not_of(L"0123456789") == pin.npos, tr(L"需要四位数字 PIN",L"A four-digit PIN is required"));
        Client c(peer);
        if (c.pin) {
            try {
                c.auth();
                auto r=ok(tr(L"已配对",L"Paired"));r.serverId=utftow(c.uuid);return r;
            } catch (const Unpaired &) {
            }
        }
        require(integer(c.info["appversion"].substr(0, c.info["appversion"].find('.'))) >= 7,
                tr(L"本机配对仅支持 Sunshine / GameStream 第 7 代及以上",L"Local pairing requires Sunshine/GameStream generation 7 or later"));
        auto salt = random(16), key = digest(salt + wtoutf(pin)).substr(0, 16);
        auto stage = [&](const Bytes &query, bool secure = false, int secs = 8) {
            auto r = c.xml("pair", "devicename=roth&updateState=1&" + query, secure, secs);
            require(r.fields["paired"] == "1", tr(L"主机拒绝配对，请在 Sunshine 管理页确认 PIN",L"Host rejected pairing. Confirm the PIN in Sunshine settings."));
            return r.fields;
        };
        auto serverPem = unhex(
            stage("phrase=getservercert&salt=" + hex(salt) + "&clientcert=" + hex(c.id->pem), false, 120)["plaincert"]);
        auto candidate = parseCert(serverPem);
        require(!!candidate && (!c.pin || X509_cmp(c.pin.get(), candidate.get()) == 0),
                tr(L"主机证书无效或与已有身份不符",L"Host certificate is invalid or differs from the saved identity"));
        auto challenge = random(16);
        auto serverResponse =
            aes(unhex(stage("clientchallenge=" + hex(aes(challenge, key, true)))["challengeresponse"]), key, false);
        require(serverResponse.size() == 48, tr(L"不完整的配对挑战",L"Incomplete pairing challenge"));
        auto secret = random(16);
        auto answer = digest(serverResponse.substr(32, 16) + certSignature(c.id->cert.get()) + secret);
        auto signedSecret = unhex(stage("serverchallengeresp=" + hex(aes(answer, key, true)))["pairingsecret"]);
        require(signedSecret.size() > 16 &&
                    verify(candidate.get(), signedSecret.substr(0, 16), signedSecret.substr(16)),
                tr(L"配对失败：主机签名验证失败",L"Pairing failed: host signature verification failed"));
        auto want = digest(challenge + certSignature(candidate.get()) + signedSecret.substr(0, 16));
        require(CRYPTO_memcmp(want.data(), serverResponse.data(), 32) == 0, tr(L"PIN 不一致，配对已终止",L"PIN mismatch. Pairing cancelled."));
        stage("clientpairingsecret=" + hex(secret + sign(c.id->key.get(), secret)));
        c.pin = std::move(candidate);
        stage("phrase=pairchallenge", true);
        c.auth();
        savePin(c.uuid, serverPem);
        auto r=ok(tr(L"已配对",L"Paired"));r.serverId=utftow(c.uuid);return r;
    });
}
MoonReply moonQuit(const std::wstring &peer,int expectedAppId) {
    return safely([&] {
        Client c(peer);
        c.auth();
        const auto original = c.current();
        if(expectedAppId>0 && original!=0 && original!=expectedAppId){
            auto r=ok(tr(L"原串流应用已结束，保留主机上运行的其他应用",L"Original app ended; other host apps remain running"));
            r.currentGame=original;return r;
        }
        if (original != 0) {
            auto ack = c.xml("cancel", "", true, 5);
            require(ack.fields["cancel"] == "1", tr(L"主机拒绝退出当前应用",L"Host refused to quit the current app"));
            // Foundation acknowledges before its encoder and process terminate. Do not resend cancel.
            const auto deadline = GetTickCount64() + 5000;
            for (;;) {
                auto now = GetTickCount64();
                require(now < deadline, tr(L"主机已接受退出请求，等待应用结束超时",L"Host accepted quit request but the app did not exit in time"));
                c.auth(static_cast<int>(std::min<ULONGLONG>(2, (deadline - now + 999) / 1000)));
                const auto active = c.current();
                if (!active)
                    break;
                require(active == original, tr(L"主机正在运行另一应用，保留现有会话",L"Another app is running. Existing session retained."));
                Sleep(120);
            }
        }
        auto r = ok(tr(L"远端应用已退出",L"Remote app exited"));
        r.currentGame = 0;
        return r;
    });
}
MoonReply moonDisplays(const std::wstring &peer) {
    return safely([&] {
        Client c(peer);
        c.auth();
        auto raw = c.get("displays", "");
        using namespace winrt::Windows::Data::Json;
        if (!raw.empty() && raw.front() == '<') {
            try {
                parse(raw);
            } catch (const Issue &e) {
                if (e.message == L"Sunshine 返回状态 404" || e.message == L"Sunshine returned status 404")
                    throw Issue(tr(L"此主机未提供物理显示器列表，可选择跟随主机",L"Host provides no physical display list. Select Follow host."));
                throw;
            }
            throw Issue(tr(L"主机显示器列表格式无效",L"Invalid host display list"));
        }
        struct Ro {
            HRESULT hr = RoInitialize(RO_INIT_MULTITHREADED);
            ~Ro() {
                if (SUCCEEDED(hr))
                    RoUninitialize();
            }
        } apartment;
        require(SUCCEEDED(apartment.hr) || apartment.hr == RPC_E_CHANGED_MODE, tr(L"Windows JSON 服务不可用",L"Windows JSON services unavailable"));
        auto obj = JsonObject::Parse(utftow(raw));
        require(obj.GetNamedNumber(L"status_code", 0) == 200, tr(L"主机未提供显示器列表",L"Host does not provide a display list"));
        auto r = ok(tr(L"已读取主机显示器",L"Host displays loaded"));
        for (auto it : obj.GetNamedArray(L"displays")) {
            auto d = it.GetObject();
            auto n = d.GetNamedString(L"display_name", L"");
            auto f = d.GetNamedString(L"friendly_name", L"");
            auto t = d.GetNamedString(L"device_id", L"");
            if (t.empty())
                t = n.empty() ? f : n;
            if (t.empty())
                continue;
            r.displays.push_back({std::wstring(f.empty() ? n : f), std::wstring(t)});
        }
        return r;
    });
}
MoonReply moonLaunch(const HostPrf &p, int width, int height, int fps, uint32_t audio, int pad,
                     const std::string &extra, MoonLaunch &out) {
    return safely([&] {
        using namespace moon;
        auto msg = moonValidate(p);
        require(msg.empty(), tr(L"主机串流配置无效",L"Invalid host streaming configuration"));
        Client c(moonPeer(p.host, p.port));
        c.auth();
        int id = p.ml.appId;
        if (!id) {
            auto r = catalog(c, false);
            for (size_t i = 0; i < r.apps.size(); ++i)
                if (r.apps[i] == p.ml.app) {
                    require(!id, tr(L"应用名称重复，请重新选择应用",L"Duplicate app name. Choose the app again."));
                    id = r.appIds[i];
                }
        }
        require(id > 0, tr(L"未找到指定的主机应用",L"Requested host app not found"));
        auto running = c.current();
        require(running == 0 || running == id, tr(L"另一应用正在运行，请先结束该会话",L"Another app is running. End that session first."));
        auto &m = p.ml;
        auto get = [&](const wchar_t *key, Bytes fallback) {
            auto i = m.advanced.find(key);
            return i == m.advanced.end() ? fallback : wtoutf(i->second);
        };
        auto on = [&](const wchar_t *key, bool fallback) {
            auto v = get(key, fallback ? "true" : "false");
            return v == "true" || v == "1";
        };
        auto num = [&](const wchar_t *key, int fallback, int lo, int hi) {
            return std::clamp(integer(get(key, ""), fallback), lo, hi);
        };
        int w = width, h = height, f = fps;
        if (on(L"remoteresolution", false)) {
            w = num(L"remotewidth", w, 128, 16384);
            h = num(L"remoteheight", h, 128, 16384);
        }
        if (on(L"remotefps", false))
            f = num(L"remotefpsrate", f, 1, 512);
        MoonLaunch next;
        next.address = c.ep.host;
        next.serverInfoAppVersion = c.info["appversion"];
        next.serverInfoGfeVersion = c.info["GfeVersion"];
        next.serverCodecModeSupport = uint32_t(integer(c.info["ServerCodecModeSupport"], 0));
        auto key = random(16), iv = random(4);
        memcpy(next.remoteInputAesKey.data(), key.data(), 16);
        memcpy(next.remoteInputAesIv.data(), iv.data(), 4);
        uint32_t keyId = 0;
        for (unsigned char b : iv)
            keyId = keyId * 256 + b;
        Bytes q = "appid=" + std::to_string(id) + "&mode=" + std::to_string(w) + "x" + std::to_string(h) + "x" +
                  std::to_string(f) + "&additionalStates=1&sops=" + (on(L"gameopts", true) ? "1" : "0") +
                  "&rikey=" + hex(key) + "&rikeyid=" + std::to_string(static_cast<int32_t>(keyId)) +
                  "&localAudioPlayMode=" + (m.hostAudio ? "1" : "0") + "&surroundAudioInfo=" + std::to_string(audio) +
                  "&remoteControllersBitmap=" + std::to_string(pad) + "&gcmap=" + std::to_string(pad) + "&gcpersist=0";
        if (m.hdr)
            q += "&hdrMode=" + std::to_string(num(L"hdrmode", 1, 1, 2)) +
                 "&clientHdrCapVersion=0&clientHdrCapSupportedFlagsInUint32=0&clientHdrCapMetaDataId=NV_STATIC_"
                 "METADATA_TYPE_1&clientHdrCapDisplayData=0x0x0x0x0x0x0x0";
        if (m.physicalMode) {
            require(c.info["FoundationPhysicalScreenModes"] == "1", tr(L"此主机未提供物理显示模式扩展",L"Host does not support the physical display mode extension"));
            q += m.physicalMode == 1 ? "&physicalScreenMode=off" : "&physicalScreenMode=artwork";
        } else {
            int mode = num(L"screencombinationmode", -1, -1, 4);
            if (mode >= 0)
                q += "&customScreenMode=" + std::to_string(mode);
            if (m.output == 1)
                q += "&useVdd=1";
            if (m.output == 2)
                q += "&useVdd=0&display_name=" + encode(wtoutf(m.displayTarget));
        }
        if (m.hdr && num(L"hdrbrightnessmode", 0, 0, 2) == 2)
            q += "&maxBrightness=" + encode(get(L"hdrmaxbrightness", "1000")) +
                 "&minBrightness=" + encode(get(L"hdrminbrightness", "0.001")) +
                 "&maxAverageBrightness=" + encode(get(L"hdrmaxaveragebrightness", "400"));
        require(extra.find_first_of("\r\n #") == Bytes::npos && (extra.empty() || extra.front() == '&'),
                tr(L"串流协商参数无效",L"Invalid stream negotiation parameters"));
        auto response = c.xml(running ? "resume" : "launch", q + extra, true, 120);
        next.rtspSessionUrl = response.fields["sessionUrl0"];
        require(!next.rtspSessionUrl.empty(), tr(L"主机缺少串流会话地址",L"Host returned no stream session address"));
        out = std::move(next);
        return ok(running ? tr(L"已恢复串流会话",L"Stream session resumed") : tr(L"主机已启动串流会话",L"Host started a stream session"));
    });
}
namespace {
std::shared_ptr<Client> extensionPeer(const std::wstring &peer) {
    // Reuse the identity and per-host pin established by this client, never a URL supplied by an extension payload.
    static std::mutex lock;
    static std::map<std::wstring, std::shared_ptr<Client>> clients;
    {
        std::lock_guard<std::mutex> guard(lock);
        auto found = clients.find(peer);
        if (found != clients.end())
            return found->second;
    }
    auto c = std::make_shared<Client>(peer);
    c->auth();
    std::lock_guard<std::mutex> guard(lock);
    if (clients.size() >= 16)
        clients.erase(clients.begin());
    clients[peer] = c;
    return c;
}
bool token(const Bytes &s, size_t min, size_t max, bool lowerHex = false) {
    return s.size() >= min && s.size() <= max && std::all_of(s.begin(), s.end(), [&](unsigned char c) {
               return (c >= '0' && c <= '9') || (c >= 'a' && c <= (lowerHex ? 'f' : 'z')) ||
                      (!lowerHex && ((c >= 'A' && c <= 'Z') || c == '-' || c == '_'));
           });
}
struct WireReply {
    int status{};
    Map headers;
    Bytes body;
};
WireReply extensionRequest(const Client &c, const Bytes &path, bool post, const Bytes &payload, const Map &headers,
                           size_t limit, int seconds, bool shareCapability = false) {
    auto deadline = std::time(nullptr) + seconds;
    auto wire = dial(c.ep, c.https, *c.id, c.pin.get(), seconds);
    auto authority =
        (c.ep.host.find(':') == Bytes::npos ? c.ep.host : "[" + c.ep.host + "]") + ":" + std::to_string(c.https);
    Bytes req = Bytes(post ? "POST " : "GET ") + path + " HTTP/1.1\r\nHost: " + authority + "\r\nConnection: close\r\n";
    for (auto &[key, value] : headers)
        req += key + ": " + value + "\r\n";
    if (post)
        req += "Content-Length: " + std::to_string(payload.size()) + "\r\n";
    req += "\r\n";
    auto put = [&](const Bytes &s) {
        for (size_t i = 0; i < s.size();) {
            require(std::time(nullptr) <= deadline, tr(L"主机扩展发送超时",L"Host extension send timed out"));
            int n = BIO_write(wire.get(), s.data() + i, int(std::min<size_t>(s.size() - i, 65536)));
            if (n > 0) {
                i += n;
                continue;
            }
            require(BIO_should_retry(wire.get()) && BIO_wait(wire.get(), deadline, 20) > 0, tr(L"主机扩展写入失败",L"Host extension write failed"));
        }
    };
    put(req);
    if (post)
        put(payload);
    auto read = [&](char *dest, int cap) {
        for (;;) {
            require(std::time(nullptr) <= deadline, tr(L"主机扩展读取超时",L"Host extension read timed out"));
            int n = BIO_read(wire.get(), dest, cap);
            if (n > 0)
                return n;
            if (!BIO_should_retry(wire.get()))
                return 0;
            require(BIO_wait(wire.get(), deadline, 20) > 0, tr(L"主机扩展读取超时",L"Host extension read timed out"));
        }
    };
    Bytes header;
    std::array<char, 16384> buf{};
    std::array<phr_header, 96> fields{};
    int ver = 0, status = 0, off = -2;
    const char *msg = nullptr;
    size_t mlen = 0, prev = 0, num = 0;
    while (off == -2) {
        int n = read(buf.data(), int(buf.size()));
        require(n > 0, tr(L"主机扩展响应缺少状态行",L"Host extension response lacks a status line"));
        header.append(buf.data(), n);
        num = fields.size();
        off = phr_parse_response(header.data(), header.size(), &ver, &status, &msg, &mlen, fields.data(), &num, prev);
        prev = header.size();
        require(off != -1 && (off != -2 || header.size() < 32768) && (off < 0 || off < 32768), tr(L"主机扩展 HTTP 头无效",L"Invalid host extension HTTP header"));
    }
    require(off >= 0, tr(L"主机扩展响应无效",L"Invalid host extension response"));
    if(shareCapability && (status==404 || status==501))throw Issue(tr(L"此主机没有 Foundation 共享文件接口",L"Host lacks Foundation file sharing support"));
    if(shareCapability && (status==401 || status==403))throw Issue(tr(L"主机拒绝访问共享文件，请检查配对与主机端授权",L"Host denied file sharing access. Check pairing and host permissions."));
    if (status < 200 || status >= 300)
        throw Issue(tr(L"主机扩展 HTTP ",L"Host extension HTTP ") + std::to_wstring(status));
    WireReply out;
    out.status = status;
    for (size_t i = 0; i < num; i++) {
        auto &f = fields[i];
        require(f.name != nullptr, tr(L"主机扩展响应头无效",L"Invalid host extension response header"));
        Bytes key(f.name, f.name_len), val(f.value, f.value_len);
        for (auto &b : key)
            b = char(tolower((unsigned char)b));
        if (key == "content-length" || key == "transfer-encoding" || key == "content-type") {
            require(out.headers.emplace(key, val).second, tr(L"主机返回重复长度或类型",L"Host returned duplicate length or content type"));
        }
    }
    if (status == 204 || status == 205)
        return out;
    auto clen = out.headers.find("content-length"), te = out.headers.find("transfer-encoding");
    size_t length = 0;
    if (clen != out.headers.end()) {
        auto &x = clen->second;
        auto r = std::from_chars(x.data(), x.data() + x.size(), length);
        require(r.ec == std::errc() && r.ptr == x.data() + x.size() && length <= limit && te == out.headers.end(),
                tr(L"主机扩展响应长度超限",L"Host extension response length exceeds limit"));
    }
    if (te != out.headers.end())
        require(_stricmp(te->second.c_str(), "chunked") == 0, tr(L"不支持的传输编码",L"Unsupported transfer encoding"));
    phr_chunked_decoder decoder{};
    decoder.consume_trailer = 1;
    auto piece = [&](char *bytes, size_t n) {
        bool done = false;
        if (te != out.headers.end()) {
            auto r = phr_decode_chunked(&decoder, bytes, &n);
            require(r != -1, tr(L"主机分块编码无效",L"Invalid host chunk encoding"));
            done = r >= 0;
        }
        if (clen != out.headers.end()) {
            n = std::min(n, length - out.body.size());
            done = n + out.body.size() == length;
        }
        require(n <= limit - out.body.size(), tr(L"主机扩展响应过大",L"Host extension response too large"));
        out.body.append(bytes, n);
        return done;
    };
    if (piece(header.data() + off, header.size() - off))
        return out;
    for (;;) {
        int n = read(buf.data(), int(buf.size()));
        if (n == 0) {
            require(clen == out.headers.end() && te == out.headers.end(), tr(L"主机扩展响应提前中断",L"Host extension response ended early"));
            break;
        }
        if (piece(buf.data(), n))
            break;
    }
    return out;
}
} // namespace
MoonReply moonAbr(const std::wstring &peer, const std::string &path, const std::string &json, std::string &response) {
    response.clear();
    return safely([&] {
        auto p = path.empty() || path.front() == '/' ? path : "/" + path;
        bool get = p == "/api/abr/capabilities";
        require(get || p == "/api/abr" || p == "/api/abr/feedback", tr(L"无效 ABR 接口",L"Invalid ABR endpoint"));
        require(json.size() <= 16384 && (get ? json.empty() : !json.empty()), tr(L"无效 ABR 数据",L"Invalid ABR data"));
        auto c = extensionPeer(peer);
        auto r = extensionRequest(*c, p, !get, json, {{"Content-Type", "application/json"}}, 65536, 2);
        response = std::move(r.body);
        return ok(tr(L"ABR 已响应",L"ABR response received"));
    });
}
bool moonClipboardBlobUpload(const std::wstring &peer, const std::string &mime, const std::string &bytes,
                             std::string &id, std::wstring &error) {
    id.clear();
    auto r = safely([&] {
        require((mime == "image/png" || mime == "text/plain" || mime == "application/x-moonlight-file-offer+json") &&
                    !bytes.empty() && bytes.size() <= 16 * 1024 * 1024,
                tr(L"剪贴板类型或大小不支持",L"Unsupported clipboard type or size"));
        auto c = extensionPeer(peer);
        auto out =
            extensionRequest(*c, "/api/v1/clipboard/blob", true, bytes,
                             {{"Content-Type", "application/octet-stream"}, {"X-Clipboard-Mime", mime}}, 16384, 30);
        struct Ro {
            HRESULT hr = RoInitialize(RO_INIT_MULTITHREADED);
            ~Ro() {
                if (SUCCEEDED(hr))
                    RoUninitialize();
            }
        } ro;
        auto j = winrt::Windows::Data::Json::JsonObject::Parse(utftow(out.body));
        id = wtoutf(std::wstring(j.GetNamedString(L"id", L"")));
        require(token(id, 1, 128), tr(L"无效剪贴板数据标识",L"Invalid clipboard data ID"));
        return ok(L"");
    });
    if (!r.ok)
        id.clear();
    error = r.message;
    return r.ok;
}
bool moonClipboardBlobFetch(const std::wstring &peer, const std::string &id, size_t size, std::string &bytes,
                            std::wstring &error) {
    bytes.clear();
    auto r = safely([&] {
        require(token(id, 1, 128) && size > 0 && size <= 16 * 1024 * 1024, tr(L"无效剪贴板数据引用",L"Invalid clipboard data reference"));
        auto c = extensionPeer(peer);
        auto out = extensionRequest(*c, "/api/v1/clipboard/blob/" + id, false, "", {}, size, 30);
        require(out.body.size() == size, tr(L"剪贴板数据长度与声明不符",L"Clipboard data length does not match its declaration"));
        bytes = std::move(out.body);
        return ok(L"");
    });
    error = r.message;
    return r.ok;
}
bool moonClipboardFileChunk(const std::wstring &peer, const std::string &ticket, const std::string &bytes,
                            const std::string &status, std::wstring &error) {
    auto r = safely([&] {
        require(token(ticket, 32, 32, true) && bytes.size() <= 4 * 1024 * 1024, tr(L"文件传输票据或大小无效",L"Invalid file transfer ticket or size"));
        Map h{{"Content-Type", "application/octet-stream"}};
        if (!status.empty()) {
            require(bytes.empty() &&
                        (status == "not_found" || status == "gone" || status == "changed" || status == "range"),
                    tr(L"无效分块传输状态",L"Invalid chunk transfer state"));
            h["X-File-Transfer-Error"] = status;
        }
        auto c = extensionPeer(peer);
        extensionRequest(*c, "/api/v1/file-transfer/chunk/" + ticket, true, bytes, h, 16384, 30);
        return ok(L"");
    });
    error = r.message;
    return r.ok;
}

namespace moon {
UsbChannel usbChannel(const std::wstring& peer) {
    auto c=extensionPeer(peer);
    auto r=extensionRequest(*c,"/api/v1/usb-forwarding",false,"",{},4096,5);
    auto j=winrt::Windows::Data::Json::JsonObject::Parse(utftow(r.body));
    require(j.GetNamedNumber(L"version",-1)==1,tr(L"主机的 USB 转发协议版本不受支持",L"Unsupported host USB forwarding protocol version"));
    require(j.GetNamedBoolean(L"enabled",false) && j.GetNamedBoolean(L"available",false),
            tr(L"主机未启用 USB 转发或接收服务不可用",L"USB forwarding is disabled on the host or its receiver is unavailable"));
    double port=j.GetNamedNumber(L"port",0);
    auto tok=wtoutf(std::wstring(j.GetNamedString(L"token",L"")));
    require(port>=1 && port<=65535 && std::floor(port)==port && tok.size()==64 &&
            tok.find_first_not_of("0123456789abcdefABCDEF")==Bytes::npos,tr(L"主机的 USB 转发凭据无效",L"Invalid host USB forwarding credentials"));
    return {c,dial(c->ep,static_cast<int>(port),*c->id,c->pin.get(),5),std::move(tok)};
}
FileChannel fileChannel(const std::wstring &peer) {
    auto c = extensionPeer(peer);
    auto cap = extensionRequest(*c, "/api/v1/file-mapping/capability?client_uuid=" + encode(c->id->uid), false, "", {},
                                65536, 5, true);
    auto j = winrt::Windows::Data::Json::JsonObject::Parse(utftow(cap.body));
    require(j.GetNamedBoolean(L"enabled", false) && j.GetNamedBoolean(L"listening", false),tr(L"主机未启用文件映射",L"File sharing is disabled on the host"));
    require(j.GetNamedString(L"error", L"")!=L"file mapping session token rate limited",tr(L"主机限制重复打开共享，请稍后重试",L"Host limits repeated share opens. Try again shortly."));
    require(j.GetNamedBoolean(L"ok",false),tr(L"主机拒绝建立共享会话，请检查配对与主机端权限",L"Host refused the file sharing session. Check pairing and permissions."));
    int port = int(j.GetNamedNumber(L"port", 0));
    auto target = wtoutf(std::wstring(j.GetNamedString(L"session_endpoint", L"/api/v1/file-mapping/session")));
    auto full = j.GetNamedString(L"session_url", L"");
    Bytes query;
    if (!full.empty()) {
        winrt::Windows::Foundation::Uri uri(full);
        require(uri.SchemeName() == L"wss" && uri.UserName().empty() && uri.Password().empty() &&
                    uri.Fragment().empty(),
                tr(L"主机返回了无效的安全会话地址",L"Host returned an invalid secure session address"));
        auto h = wtoutf(std::wstring(uri.Host()));
        if (h.size() >= 2 && h.front() == '[' && h.back() == ']')
            h = h.substr(1, h.size() - 2);
        require(_stricmp(h.c_str(), c->ep.host.c_str()) == 0, tr(L"文件映射拒绝连接另一台主机",L"File sharing refused to connect to a different host"));
        port = uri.Port();
        if (port < 0)
            port = 443;
        target = wtoutf(std::wstring(uri.Path()));
        query = wtoutf(std::wstring(uri.Query()));
    }
    if (target.empty())
        target = "/api/v1/file-mapping/session";
    if (target.front() != '/')
        target = "/" + target;
    require(target == "/api/v1/file-mapping/session" && port > 0 && port <= 65535 && query.size() <= 2048 &&
                query.find_first_of("\r\n #") == Bytes::npos,
            tr(L"无效文件映射服务地址",L"Invalid file sharing service address"));
    auto tok = wtoutf(std::wstring(j.GetNamedString(L"session_token", L"")));
    if (query.empty() && !tok.empty())
        query = "?token=" + encode(tok);
    if (!query.empty())
        require(query.rfind("?token=", 0) == 0 && query.find('&') == Bytes::npos && query.size() <= 2048,
                tr(L"文件映射凭证参数无效",L"Invalid file sharing credential parameters"));
    auto cid = wtoutf(std::wstring(j.GetNamedString(L"client_uuid", L"")));
    if (cid.empty())
        cid = c->id->uid;
    require(!cid.empty() && cid.size() <= 128, tr(L"文件映射客户端无效",L"Invalid file sharing client"));
    auto h = c->ep.host.find(':') == Bytes::npos ? c->ep.host : "[" + c->ep.host + "]";
    return {c, dial(c->ep, port, *c->id, c->pin.get(), 5), h + ":" + std::to_string(port), target + query, cid};
}
} // namespace moon
} // namespace mrg
