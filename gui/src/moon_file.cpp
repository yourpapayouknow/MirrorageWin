// Foundation's user-published, read-only file mapping channel.
#include "head.h"
#include "mrg_locale.h"
#include "moon_file.h"
#include "moon_file_transport.h"
#include <websocket.h>
#include <wincrypt.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Data.Json.h>
#include "picohttpparser.h"
#undef ssize_t
#include <ctime>
#include <set>
namespace mrg {
namespace {
using namespace moon;
using namespace winrt::Windows::Data::Json;
constexpr size_t MaxJson = 8 * 1024 * 1024;
void must(HRESULT hr) { require(SUCCEEDED(hr), tr(L"文件映射 WebSocket 协议错误",L"File sharing WebSocket protocol error")); }
struct WSHandle {
    WEB_SOCKET_HANDLE h{};
    ~WSHandle() {
        if (h) {
            WebSocketAbortHandle(h);
            WebSocketDeleteHandle(h);
        }
    }
};
class WebSocket {
    FileChannel conn;
    WSHandle ws;
    std::string queued;
    std::time_t deadline{};
    size_t read(void *p, size_t cap) {
        if (!queued.empty()) {
            auto n = std::min(cap, queued.size());
            memcpy(p, queued.data(), n);
            queued.erase(0, n);
            return n;
        }
        for (;;) {
            require(std::time(nullptr) <= deadline, tr(L"文件映射接收超时",L"File sharing receive timed out"));
            int n = BIO_read(conn.wire.get(), p, int(cap));
            if (n > 0)
                return size_t(n);
            require(BIO_should_retry(conn.wire.get()) && BIO_wait(conn.wire.get(), deadline, 20) > 0,
                    tr(L"文件映射连接已关闭",L"File sharing connection closed"));
        }
    }
    void write(const void *p, size_t len) {
        size_t off = 0;
        while (off < len) {
            require(std::time(nullptr) <= deadline, tr(L"文件映射发送超时",L"File sharing send timed out"));
            int n = BIO_write(conn.wire.get(), (const char *)p + off, int(std::min<size_t>(len - off, 65536)));
            if (n > 0)
                off += n;
            else
                require(BIO_should_retry(conn.wire.get()) && BIO_wait(conn.wire.get(), deadline, 20) > 0,
                        tr(L"文件映射发送失败",L"File sharing send failed"));
        }
    }
    enum class Received { None, More, Done };
    Received pump(std::string &text) {
        Received r = Received::None;
        for (;;) {
            require(std::time(nullptr) <= deadline, tr(L"文件映射响应超时",L"File sharing response timed out"));
            WEB_SOCKET_BUFFER bufs[4]{};
            ULONG count = 4;
            WEB_SOCKET_ACTION act{};
            WEB_SOCKET_BUFFER_TYPE type{};
            void *ctx{};
            must(WebSocketGetAction(ws.h, WEB_SOCKET_ALL_ACTION_QUEUE, bufs, &count, &act, &type, nullptr, &ctx));
            if (act == WEB_SOCKET_NO_ACTION)
                return r;
            struct Done {
                WEB_SOCKET_HANDLE ws;
                void *ctx;
                ULONG n{};
                ~Done() { WebSocketCompleteAction(ws, ctx, n); }
            } done{ws.h, ctx};
            if (act == WEB_SOCKET_SEND_TO_NETWORK_ACTION) {
                for (ULONG i = 0; i < count; i++) {
                    auto &b = bufs[i].Data;
                    if (b.ulBufferLength)
                        write(b.pbBuffer, b.ulBufferLength);
                    done.n += b.ulBufferLength;
                }
            } else if (act == WEB_SOCKET_RECEIVE_FROM_NETWORK_ACTION) {
                require(count && bufs[0].Data.ulBufferLength, tr(L"文件映射读取请求无效",L"Invalid file sharing read request"));
                done.n = ULONG(read(bufs[0].Data.pbBuffer, bufs[0].Data.ulBufferLength));
            } else if (act == WEB_SOCKET_INDICATE_RECEIVE_COMPLETE_ACTION) {
                require(type == WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE || type == WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE ||
                            type == WEB_SOCKET_PING_PONG_BUFFER_TYPE || type == WEB_SOCKET_UNSOLICITED_PONG_BUFFER_TYPE,
                        tr(L"文件映射主机关闭连接或返回非文本响应",L"Host closed the file sharing connection or returned non-text data"));
                if (type == WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE || type == WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE) {
                    for (ULONG i = 0; i < count; i++) {
                        auto &b = bufs[i].Data;
                        require(b.ulBufferLength <= MaxJson - text.size(), tr(L"文件映射消息过大",L"File sharing message too large"));
                        text.append((char *)b.pbBuffer, b.ulBufferLength);
                    }
                }
                r = type == WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE ? Received::Done : Received::More;
            } else
                require(act == WEB_SOCKET_INDICATE_SEND_COMPLETE_ACTION, tr(L"未知 WebSocket 操作",L"Unknown WebSocket operation"));
        }
    }

  public:
    explicit WebSocket(const std::wstring &peer) : conn(fileChannel(peer)) {
        deadline = std::time(nullptr) + 8;
        must(WebSocketCreateClientHandle(nullptr, 0, &ws.h));
        char host[] = "Host";
        WEB_SOCKET_HTTP_HEADER initial{host, 4, conn.authority.data(), ULONG(conn.authority.size())};
        WEB_SOCKET_HTTP_HEADER *add{};
        ULONG n = 0;
        must(WebSocketBeginClientHandshake(ws.h, nullptr, 0, nullptr, 0, &initial, 1, &add, &n));
        Bytes request = "GET " + conn.target + " HTTP/1.1\r\nHost: " + conn.authority + "\r\n";
        for (ULONG i = 0; i < n; i++) {
            if (add[i].ulNameLength == 4 && !_strnicmp(add[i].pcName, "host", 4))
                continue;
            request.append(add[i].pcName, add[i].ulNameLength)
                .append(": ")
                .append(add[i].pcValue, add[i].ulValueLength)
                .append("\r\n");
        }
        request += "\r\n";
        write(request.data(), request.size());
        Bytes response;
        char buf[4096];
        int pos = -2, minor = 0, status = 0;
        const char *msg{};
        size_t msgSize = 0;
        phr_header ph[64]{};
        size_t sz = 64;
        while (pos == -2) {
            auto last = response.size();
            require(last < 32768, tr(L"文件映射响应头过长",L"File sharing response headers too large"));
            response.append(buf, read(buf, sizeof buf));
            sz = 64;
            pos = phr_parse_response(response.data(), response.size(), &minor, &status, &msg, &msgSize, ph, &sz, last);
        }
        require(pos > 0 && status == 101 && minor >= 1, tr(L"主机拒绝文件映射会话",L"Host refused a file sharing session"));
        std::vector<WEB_SOCKET_HTTP_HEADER> result;
        for (size_t i = 0; i < sz; i++) {
            require(ph[i].name && ph[i].value, tr(L"文件映射升级响应无效",L"Invalid file sharing upgrade response"));
            result.push_back({const_cast<char *>(ph[i].name), ULONG(ph[i].name_len), const_cast<char *>(ph[i].value),
                              ULONG(ph[i].value_len)});
        }
        must(WebSocketEndClientHandshake(ws.h, result.data(), ULONG(result.size()), nullptr, nullptr, nullptr));
        queued = response.substr(pos);
    }
    const Bytes &client() const { return conn.client; }
    JsonObject exchange(const JsonObject &data) {
        auto bytes = wtoutf(std::wstring(data.Stringify()));
        require(!bytes.empty() && bytes.size() < MaxJson, tr(L"文件映射请求过长",L"File sharing request too large"));
        deadline = std::time(nullptr) + 10;
        WEB_SOCKET_BUFFER b{};
        b.Data.pbBuffer = (BYTE *)bytes.data();
        b.Data.ulBufferLength = ULONG(bytes.size());
        must(WebSocketSend(ws.h, WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, &b, nullptr));
        std::string response;
        pump(response);
        do {
            must(WebSocketReceive(ws.h, nullptr, nullptr));
        } while (pump(response) != Received::Done);
        return JsonObject::Parse(utftow(response));
    }
};
void put(JsonObject &j, const wchar_t *k, const std::wstring &s) {
    j.SetNamedValue(k, JsonValue::CreateStringValue(s));
}
void num(JsonObject &j, const wchar_t *k, double n) { j.SetNamedValue(k, JsonValue::CreateNumberValue(n)); }
bool valid(const std::wstring &text) {
    return !text.empty() && text.size() <= 1024 &&
           std::none_of(text.begin(), text.end(), [](wchar_t c) { return c < 32 || c == 127; });
}
bool simple(const std::wstring &s) { return valid(s) && s != L"." && s != L".." && s.find_first_of(L"/\\:") == s.npos; }
bool pathok(const std::wstring &s, bool empty) {
    if (s.empty())
        return empty;
    if (s.size() > 8192)
        return false;
    size_t p = 0;
    for (;;) {
        auto n = s.find(L'/', p);
        if (!simple(s.substr(p, n == s.npos ? s.npos : n - p)))
            return false;
        if (n == s.npos)
            return true;
        p = n + 1;
    }
}
uint64_t filesize(const JsonObject &j) {
    auto n = j.GetNamedNumber(L"size", -1);
    require(n >= 0 && n <= 9007199254740991. && n == std::floor(n), tr(L"主机返回无效文件大小",L"Host returned an invalid file size"));
    return uint64_t(n);
}
class Session {
    WebSocket ws;
    double seq = 0;

  public:
    std::vector<MoonFileEntry> roots;
    bool healthy=true;
    explicit Session(const HostPrf &p) : ws(moonPeer(p.host, p.port)) {
        JsonObject in;
        put(in, L"type", L"hello");
        num(in, L"version", 1);
        put(in, L"endpoint", L"client");
        put(in, L"client_uuid", utftow(ws.client()));
        in.SetNamedValue(L"mappings", JsonArray{});
        auto r = ws.exchange(in);
        require(r.GetNamedString(L"type", L"") == L"hello", tr(L"主机未确认文件映射协议",L"Host did not confirm the file sharing protocol"));
        auto a = r.GetNamedArray(L"mappings");
        require(a.Size() <= 4096, tr(L"主机发布的映射过多",L"Host published too many shares"));
        std::set<std::wstring> used;
        for (auto item : a) {
            auto j = item.GetObject();
            std::wstring id(j.GetNamedString(L"id"));
            std::wstring name(j.GetNamedString(L"name", id));
            require(valid(id) && valid(name) && used.insert(id).second, tr(L"主机发布的映射无效",L"Host published invalid shares"));
            roots.push_back({id, name, true, 0});
        }
    }
    JsonObject rpc(const wchar_t *op, const std::wstring &root, const std::wstring &path, uint64_t off = 0,
                   size_t len = 0) {
        require(std::any_of(roots.begin(), roots.end(), [&](auto &e) { return e.id == root; }), tr(L"主机未发布该共享",L"This share is no longer available on the host"));
        JsonObject in;
        put(in, L"type", op);
        put(in, L"mapping", root);
        put(in, L"path", path);
        num(in, L"id", ++seq);
        if (len) {
            num(in, L"offset", double(off));
            num(in, L"length", double(len));
        }
        JsonObject r{nullptr};
        try{r=ws.exchange(in);}catch(...){healthy=false;throw;}
        require(r.GetNamedNumber(L"id", -1) == seq && r.GetNamedString(L"type", L"") == L"result" &&
                    r.GetNamedBoolean(L"ok", true),
                tr(L"主机拒绝文件映射请求",L"Host refused the file sharing request"));
        return r;
    }
};
template <class T> MoonReply guarded(T f) {
    MoonReply r;
    // C++/WinRT caches agile JSON activation factories across worker calls.
    // Keep the process MTA alive until shutdown, including when individual UI jobs finish.
    struct ProcessMta {
        CO_MTA_USAGE_COOKIE cookie{};
        HRESULT hr=CoIncrementMTAUsage(&cookie);
        ~ProcessMta(){if(SUCCEEDED(hr))CoDecrementMTAUsage(cookie);}
    };
    static ProcessMta mta;
    struct Ro {
        HRESULT h = RoInitialize(RO_INIT_MULTITHREADED);
        ~Ro() {
            if (SUCCEEDED(h))
                RoUninitialize();
        }
    } ro;
    try {
        require(SUCCEEDED(mta.hr),tr(L"无法保持共享文件运行环境",L"Could not initialize the file sharing runtime"));
        require(SUCCEEDED(ro.h) || ro.h == RPC_E_CHANGED_MODE, tr(L"无法初始化文件映射",L"Could not initialize file sharing"));
        f();
        r.ok = true;
    } catch (const Issue &e) {
        r.message = e.message;
    } catch (...) {
        r.message = tr(L"文件映射返回无效数据或连接失败",L"Invalid file sharing data or connection failed");
    }
    return r;
}
} // namespace
struct MoonFileContext {
    std::mutex mutex;
    std::wstring peer;
    std::unique_ptr<Session> session;
};
MoonFiles moonFileContext(){return std::make_shared<MoonFileContext>();}
namespace {
struct FileLease {
    std::unique_lock<std::mutex> lock;
    Session& s;
};
FileLease lease(const MoonFiles& c,const HostPrf& p){
    require(c!=nullptr,tr(L"共享浏览上下文已关闭",L"The shared browsing session has closed"));
    std::unique_lock<std::mutex> lock(c->mutex);
    auto key=moonPeer(p.host,p.port);
    if(c->peer!=key||!c->session||!c->session->healthy){
        c->session.reset();c->peer=key;c->session=std::make_unique<Session>(p);
    }
    return {std::move(lock),*c->session};
}
} // namespace
MoonReply moonFileRoots(const MoonFiles& channel,const HostPrf &p, std::vector<MoonFileEntry> &out) {
    out.clear();
    return guarded([&] {
        auto use=lease(channel,p);
        out = use.s.roots;
    });
}
namespace {
std::vector<MoonFileEntry> list(Session& s,const std::wstring& root,const std::wstring& dir) {
    auto a=s.rpc(L"list",root,dir).GetNamedArray(L"entries");
    require(a.Size()<=32768,tr(L"目录返回的项目过多",L"Too many items in this folder"));
    std::vector<MoonFileEntry> temp;
    std::set<std::wstring> used;
    for(auto item:a){
        auto j=item.GetObject();
        std::wstring name(j.GetNamedString(L"name"));
        require(simple(name)&&used.insert(name).second,tr(L"主机返回无效或重复文件名",L"Host returned invalid or duplicate filenames"));
        auto kind=j.GetNamedString(L"kind");
        bool isDir=kind==L"directory";
        if(!isDir&&kind!=L"file")continue; // do not follow links or unknown types
        temp.push_back({dir.empty()?name:dir+L"/"+name,name,isDir,isDir?0:filesize(j)});
    }
    return temp;
}
bool winLeaf(const std::wstring& name){
    if(!simple(name)||name.size()>255||name.back()==L'.'||name.back()==L' '||
       name.find_first_of(L"<>\"|?*")!=name.npos)return false;
    auto key=name.substr(0,name.find(L'.'));
    while(!key.empty()&&key.back()==L' ')key.pop_back();
    for(auto& c:key)if(c>=L'a'&&c<=L'z')c-=L'a'-L'A';
    if(key==L"CON"||key==L"PRN"||key==L"AUX"||key==L"NUL"||key==L"CONIN$"||key==L"CONOUT$"||key==L"CLOCK$")return false;
    return !(key.size()==4&&(key.substr(0,3)==L"COM"||key.substr(0,3)==L"LPT")&&
        (wcschr(L"0123456789\u00b9\u00b2\u00b3",key.back())!=nullptr));
}
void checkCancel(const MoonFileTransfer& t){require(!t.cancelled||!t.cancelled(),tr(L"已取消下载",L"Download cancelled"));}
// Keep a ledger of only the files and directories that this operation created.
// On errors or cancellation we never recurse over an unrelated or pre-existing directory.
struct Transfer {
    const MoonFileTransfer& hooks;
    uint64_t bytes{};
    size_t files{}, entries{};
    std::vector<std::pair<std::filesystem::path,bool>> owned;
    explicit Transfer(const MoonFileTransfer& h):hooks(h){}
    ~Transfer(){for(auto i=owned.rbegin();i!=owned.rend();++i){if(i->second)RemoveDirectoryW(i->first.c_str());else DeleteFileW(i->first.c_str());}}
    void check()const{checkCancel(hooks);}
    void notify()const{if(hooks.progress)hooks.progress(bytes,files);}
    void directory(const std::filesystem::path& path){
        check();owned.emplace_back(path,true);
        if(!CreateDirectoryW(path.c_str(),nullptr)){owned.pop_back();require(false,tr(L"本机无法创建新目录，可能存在同名项目或磁盘空间不足",L"Could not create local folder. Check for duplicate names and available disk space."));}
    }
    void read(Session& s,const std::wstring& root,const std::wstring& rel,const std::filesystem::path& dest,uint64_t size){
        check();
        std::error_code ec;
        auto space=std::filesystem::space(dest.parent_path(),ec);
        require(!ec&&space.available>=size,tr(L"所选目录空间不足或不可访问",L"Not enough free space or the selected folder is inaccessible"));
        owned.emplace_back(dest,false);
        struct Output {HANDLE h;~Output(){if(h!=INVALID_HANDLE_VALUE)CloseHandle(h);}}
            f{CreateFileW(dest.c_str(),GENERIC_WRITE,0,nullptr,CREATE_NEW,FILE_ATTRIBUTE_NORMAL,nullptr)};
        if(f.h==INVALID_HANDLE_VALUE){owned.pop_back();require(false,tr(L"无法创建本地文件，请检查重名、文件名及权限",L"Cannot create local file. Check filename, duplicates and permissions."));}
        constexpr size_t chunk=256*1024;
        for(uint64_t pos=0;pos<size;){
            check();auto len=size_t(std::min<uint64_t>(chunk,size-pos));
            auto block=s.rpc(L"read",root,rel,pos,len);
            auto b64=std::wstring(block.GetNamedString(L"data"));
            require(!b64.empty()&&b64.size()<=4*((len+2)/3),tr(L"主机文件已更改或返回了无效分块",L"Host file changed or returned an invalid chunk"));
            DWORD n=DWORD(len),nw{};std::vector<BYTE> b(len);
            require(CryptStringToBinaryW(b64.data(),DWORD(b64.size()),CRYPT_STRING_BASE64|CRYPT_STRING_STRICT,
                b.data(),&n,nullptr,nullptr)&&n&&n<=len,tr(L"文件分块编码错误",L"Invalid file chunk encoding"));
            require(WriteFile(f.h,b.data(),n,&nw,nullptr)&&nw==n,tr(L"本地文件写入失败",L"Local file write failed"));
            pos+=n;bytes+=n;notify();
        }
        require(FlushFileBuffers(f.h),tr(L"本地文件写入失败",L"Local file write failed"));
        ++files;notify();
    }
    void copyDir(Session& s,const std::wstring& root,const std::wstring& rel,const std::filesystem::path& local,unsigned depth){
        check();require(depth<48,tr(L"目录层级过深，已取消保存；请选择较小的子目录",L"Folder nesting is too deep. Select a smaller subfolder."));
        auto children=list(s,root,rel);
        require(entries<=50000 && children.size()<=50000-entries,tr(L"目录超过五万项，请选择较小的子目录",L"Folder exceeds 50,000 items. Select a smaller subfolder."));entries+=children.size();
        for(const auto& e:children){
            check();require(winLeaf(e.name)&&pathok(e.id,false),tr(L"目录含 Windows 无法安全保存的文件名，请单独另存",L"Folder contains names Windows cannot safely save. Save individual files."));
            auto dest=local/e.name;
            if(e.directory){directory(dest);copyDir(s,root,e.id,dest,depth+1);}
            else read(s,root,e.id,dest,e.size);
        }
    }
};
void target(const std::filesystem::path& dest){
    require(dest.is_absolute()&&winLeaf(dest.filename().wstring())&&std::filesystem::is_directory(dest.parent_path()),tr(L"请选择有效的保存位置",L"Select a valid destination"));
    require(!std::filesystem::exists(dest),tr(L"目标已存在，请另选位置或文件名",L"Destination exists. Choose another location or name."));
}
std::filesystem::path stage(const std::filesystem::path& dest){
    return dest.parent_path()/(L".Mirrorage-"+utftow(hex(random(16)))+L".part");
}
void publish(Transfer& t,const std::filesystem::path& tmp,const std::filesystem::path& dest){
    t.check();
    require(MoveFileExW(tmp.c_str(),dest.c_str(),MOVEFILE_WRITE_THROUGH),tr(L"目标已存在或无法完成保存",L"Destination exists or saving could not complete"));
    t.owned.clear();
}
} // namespace
MoonReply moonFileList(const MoonFiles& channel,const HostPrf& p,const std::wstring& root,const std::wstring& dir,std::vector<MoonFileEntry>& out){
    out.clear();return guarded([&]{require(pathok(dir,true),tr(L"无效的主机目录",L"Invalid host folder"));auto use=lease(channel,p);out=list(use.s,root,dir);});
}
MoonReply moonFileSave(const MoonFiles& channel,const HostPrf& p,const std::wstring& root,const std::wstring& source,const std::filesystem::path& dest,const MoonFileTransfer& hooks){
    return guarded([&]{
        require(pathok(source,false),tr(L"无效的主机文件",L"Invalid host file"));target(dest);checkCancel(hooks);
        auto use=lease(channel,p);auto& s=use.s;auto stat=s.rpc(L"stat",root,source);
        require(stat.GetNamedString(L"kind")==L"file",tr(L"所选项目不是文件",L"Selected item is not a file"));
        auto temp=stage(dest);Transfer t(hooks);t.read(s,root,source,temp,filesize(stat));publish(t,temp,dest);
    });
}
MoonReply moonFileSaveTree(const MoonFiles& channel,const HostPrf& p,const std::wstring& root,const std::wstring& dir,const std::filesystem::path& dest,const MoonFileTransfer& hooks){
    return guarded([&]{
        require(pathok(dir,true),tr(L"无效的主机目录",L"Invalid host folder"));target(dest);checkCancel(hooks);auto use=lease(channel,p);auto& s=use.s;
        auto temp=stage(dest);Transfer t(hooks);t.directory(temp);t.copyDir(s,root,dir,temp,0);publish(t,temp,dest);
    });
}
} // namespace mrg
