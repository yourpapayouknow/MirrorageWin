#include "head.h"

namespace mrg {
namespace {

// 构造主机端口索引键。
std::wstring hostkey(const std::wstring& host, int port) {
    return host + L":" + std::to_wstring(port);
}

// 构造凭据管理器目标名。
std::wstring credtgt(const std::wstring& host, int port) {
    return L"Mirrorage/" + hostkey(host, port);
}

// 原子写入 UTF-8 文本文件。
bool wrtatom(const std::filesystem::path& path, const std::string& data) {
    std::error_code ec;
    std::filesystem::create_directories(path.parent_path(), ec);
    auto tmp = path;
    tmp += L".tmp";
    {
        std::ofstream out(tmp, std::ios::binary | std::ios::trunc);
        if (!out.is_open()) return false;
        out.write(data.data(), static_cast<std::streamsize>(data.size()));
        if (!out.good()) return false;
    }
    return MoveFileExW(tmp.c_str(), path.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) != 0;
}

// 解析整数配置项。
bool prsintl(const std::wstring& text, int& out) {
    try {
        size_t pos = 0;
        const int val = std::stoi(text, &pos);
        if (pos != text.size()) return false;
        out = val;
        return true;
    } catch (...) {
        return false;
    }
}

// 解析布尔配置项。
bool prsbool(const std::wstring& text, bool& out) {
    if (text == L"true" || text == L"1") { out = true; return true; }
    if (text == L"false" || text == L"0") { out = false; return true; }
    return false;
}

// 过滤配置文件中的换行字符。
std::string clnval(const std::wstring& val) {
    std::string utf8 = wtoutf(val);
    utf8.erase(std::remove_if(utf8.begin(), utf8.end(), [](char ch) {
        return ch == '\r' || ch == '\n';
    }), utf8.end());
    return utf8;
}

}  // namespace

// 将 UTF-8 字符串转换为宽字符串。
std::wstring utftow(const std::string& utf8) {
    if (utf8.empty()) return {};
    const int need = MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
    if (need <= 0) return {};
    std::wstring out(static_cast<size_t>(need), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), out.data(), need);
    return out;
}

// 将宽字符串转换为 UTF-8 字符串。
std::string wtoutf(const std::wstring& wide) {
    if (wide.empty()) return {};
    const int need = WideCharToMultiByte(CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), nullptr, 0, nullptr, nullptr);
    if (need <= 0) return {};
    std::string out(static_cast<size_t>(need), '\0');
    WideCharToMultiByte(CP_UTF8, 0, wide.data(), static_cast<int>(wide.size()), out.data(), need, nullptr, nullptr);
    return out;
}

// 裁剪字符串首尾空白。
std::wstring trmstr(const std::wstring& text) {
    const size_t beg = text.find_first_not_of(L" \t\r\n");
    if (beg == std::wstring::npos) return {};
    const size_t end = text.find_last_not_of(L" \t\r\n");
    return text.substr(beg, end - beg + 1);
}

// 返回 Mirrorage 用户数据目录。
std::filesystem::path appdir() {
    wchar_t buf[MAX_PATH]{};
    const DWORD len = GetEnvironmentVariableW(L"APPDATA", buf, MAX_PATH);
    if (len > 0 && len < MAX_PATH) {
        return std::filesystem::path(buf) / L"Mirrorage";
    }
    return std::filesystem::current_path() / L".mirrorage";
}

// 返回当前指针模式允许的样式参数。
const wchar_t* curarg(const AppCfg& cfg) {
    if (cfg.curmode != 1) return L"none";
    if (cfg.curstyl == 1) return L"default";
    if (cfg.curstyl == 2) return L"native";
    return L"none";
}

// 生成默认主机档案。读取配置时按档案的语言设置取默认名，
// 不改变当前进程及子进程的语言。
static const wchar_t* defaultHostName(int language) {
    const bool english = language == 2 || (language != 1 && sysEnglish());
    return english ? L"My Mac" : L"我的Mac";
}
static HostPrf defaultProfileFor(int language) {
    HostPrf p; p.name = defaultHostName(language); return p;
}
HostPrf defprf() {
    HostPrf p; p.name = tr(L"我的Mac",L"My Mac"); return p;
}

// 读取 Rust 命令行兼容配置文件。
void ldcfg(AppCfg& cfg) {
    const auto path = appdir() / L"config";
    std::ifstream in(path, std::ios::binary);
    if (!in.is_open()) return;
    if (cfg.hosts.empty()) cfg.hosts.push_back(defaultProfileFor(cfg.language));
    HostPrf& prf = cfg.hosts.front();

    std::string line;
    while (std::getline(in, line)) {
        const std::wstring wline = trmstr(utftow(line));
        if (wline.empty() || wline[0] == L'#') continue;
        const size_t eq = wline.find(L'=');
        if (eq == std::wstring::npos) continue;
        const std::wstring key = trmstr(wline.substr(0, eq));
        const std::wstring val = trmstr(wline.substr(eq + 1));
        if (key == L"host" && !val.empty()) prf.host = val;
        else if (key == L"port") { int v = 0; if (prsintl(val, v) && v > 0 && v <= 65535) prf.port = v; }
        else if (key == L"user" && !val.empty()) prf.user = val;
        else if (key == L"dll" && !val.empty()) cfg.dllpath = val;
        else if (key == L"adapter") { int v = 0; if (prsintl(val, v) && v >= 0) cfg.adapter = v; }
        else if (key == L"width") { int v = 0; if (prsintl(val, v) && v > 0) cfg.width = v; }
        else if (key == L"height") { int v = 0; if (prsintl(val, v) && v > 0) cfg.height = v; }
        else if (key == L"clipboard") prsbool(val, prf.clipbrd);
        else if (key == L"observe") prsbool(val, prf.observe);
        else if (key == L"retries") { int v = 0; if (prsintl(val, v) && v >= 0) cfg.retries = v; }
        else if (key == L"mouse-mode") cfg.curmode = val == L"local" ? 1 : 0;
        else if (key == L"cursor-style") cfg.curstyl = val == L"default" ? 1 : val == L"native" ? 2 : 0;
        else if (key == L"capture-system-keys") prsbool(val, cfg.capkeys);
        else if (key == L"swap-win-alt") prsbool(val, cfg.altswap);
    }
}

// 保存 Rust 命令行兼容配置文件。
bool svcfg(const AppCfg& cfg) {
    if (cfg.hosts.empty()) return false;
    const int idx = (cfg.selidx >= 0 && cfg.selidx < static_cast<int>(cfg.hosts.size())) ? cfg.selidx : 0;
    const HostPrf& prf = cfg.hosts[static_cast<size_t>(idx)];
    if (prf.rdp || prf.moon) return true;
    std::ostringstream ss;
    ss << "# Mirrorage config\n";
    if (!trmstr(prf.host).empty()) ss << "host=" << clnval(trmstr(prf.host)) << "\n";
    if (prf.port > 0 && prf.port <= 65535) ss << "port=" << prf.port << "\n";
    if (!trmstr(prf.user).empty()) ss << "user=" << clnval(trmstr(prf.user)) << "\n";
    if (!trmstr(cfg.dllpath).empty()) ss << "dll=" << clnval(trmstr(cfg.dllpath)) << "\n";
    ss << "adapter=" << std::max(0, cfg.adapter) << "\n";
    ss << "width=" << std::max(320, cfg.width) << "\n";
    ss << "height=" << std::max(240, cfg.height) << "\n";
    ss << "clipboard=" << (prf.clipbrd ? "true" : "false") << "\n";
    ss << "observe=" << (prf.observe ? "true" : "false") << "\n";
    ss << "retries=" << std::max(0, cfg.retries) << "\n";
    ss << "mouse-mode=" << (cfg.curmode == 1 ? "local" : "remote") << "\n";
    ss << "cursor-style=" << wtoutf(curarg(cfg)) << "\n";
    return wrtatom(appdir() / L"config", ss.str());
}

// 读取图形前端主机档案与扩展设置。
void ldprfs(AppCfg& cfg) {
    const auto path = appdir() / L"gui_profiles.ini";
    std::ifstream in(path, std::ios::binary);
    if (!in.is_open()) {
        ldcfg(cfg);
        if (cfg.hosts.empty()) cfg.hosts.push_back(defaultProfileFor(cfg.language));
        return;
    }
    cfg.hosts.clear();
    cfg.quicks.clear();
    std::vector<bool> explicitHostName;
    int sec = 0;  // 0=none, 1=global, 2=host, 3=preset
    std::string line;
    while (std::getline(in, line)) {
        const std::wstring wline = trmstr(utftow(line));
        if (wline.empty() || wline[0] == L'#') continue;
        if (wline == L"[global]") { sec = 1; continue; }
        if (wline == L"[host]") {
            sec = 2;
            cfg.hosts.push_back(defaultProfileFor(cfg.language));
            explicitHostName.push_back(false);
            cfg.hosts.back().dispsrc = -1;
            continue;
        }
        if (wline == L"[preset]") { sec = 3; cfg.quicks.push_back({}); continue; }
        const size_t eq = wline.find(L'=');
        if (eq == std::wstring::npos) continue;
        const std::wstring key = trmstr(wline.substr(0, eq));
        const std::wstring val = trmstr(wline.substr(eq + 1));
        if (sec == 1) {
            if (key == L"adapter") prsintl(val, cfg.adapter);
            else if (key == L"width") prsintl(val, cfg.width);
            else if (key == L"height") prsintl(val, cfg.height);
            else if (key == L"retries") prsintl(val, cfg.retries);
            else if (key == L"selidx") prsintl(val, cfg.selidx);
            else if (key == L"winmode") prsintl(val, cfg.winmode);
            else if (key == L"curmode") prsintl(val, cfg.curmode);
            else if (key == L"capkeys") prsbool(val, cfg.capkeys);
            else if (key == L"altswap") prsbool(val, cfg.altswap);
            else if (key == L"curstyl") prsintl(val, cfg.curstyl);
            else if (key == L"syncvideo") prsbool(val, cfg.syncvideo);
            else if (key == L"perfovl") prsbool(val, cfg.perfovl);
            else if (key == L"curtheme") cfg.curtheme = val;
            else if (key == L"auddev") cfg.auddev = val;
            else if (key == L"rustexe") cfg.rustexe = val;
            else if (key == L"dllpath") cfg.dllpath = val;
            else if (key == L"offln") cfg.offln = val;
            else if (key == L"language") prsintl(val,cfg.language);
            else if (key == L"startup-page") prsintl(val,cfg.startupPage);
            else if (key == L"restore-main-window") prsbool(val,cfg.restoreMainWindow);
            else if (key == L"main-width") prsintl(val,cfg.mainWidth);
            else if (key == L"main-height") prsintl(val,cfg.mainHeight);
            else if (key == L"main-maximized") prsbool(val,cfg.mainMaximized);
            else if (key == L"host-poll-seconds") prsintl(val,cfg.hostPollSeconds);
        } else if (sec == 2 && !cfg.hosts.empty()) {
            HostPrf& p = cfg.hosts.back();
            if (key == L"name") { p.name = val; explicitHostName.back() = true; }
            else if (key == L"host") p.host = val;
            else if (key == L"port") prsintl(val, p.port);
            else if (key == L"user") p.user = val;
            else if (key == L"sess") prsintl(val, p.sess);
            else if (key == L"bands") prsintl(val, p.bands);
            else if (key == L"pxfmt") prsintl(val, p.pxfmt);
            else if (key == L"qual") prsintl(val, p.qual);
            else if (key == L"hdr") prsbool(val, p.hdr);
            else if (key == L"fullrng") prsbool(val, p.fullrng);
            else if (key == L"nomedia") prsbool(val, p.nomedia);
            else if (key == L"observe") prsbool(val, p.observe);
            else if (key == L"clipbrd") prsbool(val, p.clipbrd);
            else if (key == L"curtain") prsbool(val, p.curtain);
            else if (key == L"appldrp") prsbool(val, p.appldrp);
            else if (key == L"trustnw") prsbool(val, p.trustnw);
            else if (key == L"alwunv") prsbool(val, p.alwunv);
            else if (key == L"automin") prsbool(val, p.automin);
            else if (key == L"dispsrc") prsintl(val, p.dispsrc);
            else if (key == L"vscale") prsintl(val, p.vscale);
            else if (key == L"maxfps") prsintl(val, p.maxfps);
            else if (key == L"vmode") prsintl(val, p.vmode);
            else if (key == L"maxbr") prsintl(val, p.maxbr);
            else if (key == L"virtsz") p.virtsz = val;
            else if (key == L"dispid") p.dispid = val;
            else if (key == L"encscale") p.encscale = val;
            else if (key == L"drppath") p.drppath = val;
            else if (key == L"macsrc") p.macsrc = val;
            else if (key == L"locdir") p.locdir = val;
            else if (key == L"protocol") { p.rdp = val == L"rdp"; p.moon = val == L"moonlight"; }
            else if (key == L"moon-output") prsintl(val, p.ml.output);
            else if (key == L"moon-physical-mode") prsintl(val,p.ml.physicalMode);
            else if (key == L"moon-display-target") p.ml.displayTarget = val;
            else if (key == L"moon-mac") p.ml.mac = val;
            else if (key == L"moon-app") p.ml.app = val;
            else if (key == L"moon-app-id") { prsintl(val,p.ml.appId); p.ml.appId=std::max(0,p.ml.appId); }
            else if (key == L"moon-width") prsintl(val, p.ml.width);
            else if (key == L"moon-height") prsintl(val, p.ml.height);
            else if (key == L"moon-fps") prsintl(val, p.ml.fps);
            else if (key == L"moon-bitrate") prsintl(val, p.ml.bitrate);
            else if (key == L"moon-codec") prsintl(val, p.ml.codec);
            else if (key == L"moon-decoder") prsintl(val, p.ml.decoder);
            else if (key == L"moon-window") prsintl(val, p.ml.window);
            else if (key == L"moon-audio") prsintl(val, p.ml.audio);
            else if (key == L"moon-hdr") prsbool(val, p.ml.hdr);
            else if (key == L"moon-yuv444") prsbool(val, p.ml.yuv444);
            else if (key == L"moon-vsync") prsbool(val, p.ml.vsync);
            else if (key == L"moon-hostAudio") prsbool(val, p.ml.hostAudio);
            else if (key == L"moon-stats") prsbool(val, p.ml.stats);
            else if (key.rfind(L"moon-option-", 0) == 0 && key.size() > 12) p.ml.advanced.emplace(key.substr(12), val);
            else if (key == L"rdp-sizing") prsintl(val, p.rd.sizing);
            else if (key == L"rdp-width") prsintl(val, p.rd.width);
            else if (key == L"rdp-height") prsintl(val, p.rd.height);
            else if (key == L"rdp-window") prsintl(val, p.rd.winmode);
            else if (key == L"rdp-maxfps") prsintl(val, p.rd.maxfps);
            else if (key == L"rdp-retries") prsintl(val, p.rd.retries);
            else if (key == L"rdp-clipboard") prsbool(val, p.rd.clipboard);
            else if (key == L"rdp-observe") prsbool(val, p.rd.observe);
            else if (key == L"rdp-mic") prsbool(val, p.rd.mic);
            else if (key == L"rdp-tcp") prsbool(val, p.rd.tcp);
            else if (key == L"rdp-capkeys") prsbool(val, p.rd.capkeys);
            else if (key == L"rdp-altswap") prsbool(val, p.rd.altswap);
            else if (key == L"rdp-display") p.rd.display = val;
            else if (key == L"rdp-audio") p.rd.audio = val;
            else if (key == L"rdp-drive") p.rd.drive = val;
            else if (key == L"rdp-pin") p.rd.pin = val;
        } else if (sec == 3 && !cfg.quicks.empty()) {
            QuickPrf& q = cfg.quicks.back();
            if (key == L"name") q.name = val;
            else if (key == L"qual") prsintl(val, q.qual);
            else if (key == L"sess") prsintl(val, q.sess);
            else if (key == L"bands") prsintl(val, q.bands);
            else if (key == L"hdr") prsbool(val, q.hdr);
            else if (key == L"curtain") prsbool(val, q.curtain);
            else if (key == L"observe") prsbool(val, q.observe);
        }
    }
    if (cfg.hosts.empty()) ldcfg(cfg);
    if (cfg.hosts.empty()) cfg.hosts.push_back(defaultProfileFor(cfg.language));
    if (cfg.selidx < 0 || cfg.selidx >= static_cast<int>(cfg.hosts.size())) cfg.selidx = 0;
    if (cfg.winmode < 0 || cfg.winmode > 2) cfg.winmode = 2;
    if (cfg.curmode < 0 || cfg.curmode > 1) cfg.curmode = 0;
    if (cfg.curstyl < 0 || cfg.curstyl > 2) cfg.curstyl = 0;
    if(cfg.language<0||cfg.language>2)cfg.language=0;
    for (size_t i = 0; i < explicitHostName.size(); ++i)
        if (!explicitHostName[i]) cfg.hosts[i].name = defaultHostName(cfg.language);
    if(cfg.startupPage<0||cfg.startupPage>2)cfg.startupPage=0;
    if(cfg.hostPollSeconds!=-1&&cfg.hostPollSeconds!=0&&cfg.hostPollSeconds!=30&&cfg.hostPollSeconds!=60&&cfg.hostPollSeconds!=120&&cfg.hostPollSeconds!=300)cfg.hostPollSeconds=-1;
    cfg.mainWidth=std::clamp(cfg.mainWidth,860,8192);cfg.mainHeight=std::clamp(cfg.mainHeight,620,8192);
    // 旧档案根据已填字段推断显示源，并拆分旧分辨率输入中的刷新率。
    for (auto& p : cfg.hosts) {
        // 旧四值映射：2=虚拟屏指定尺寸，3=虚拟屏跟随窗口，越界按已填字段推断。
        if (p.dispsrc == 3) {
            p.dispsrc = DISP_VIRT;
            const double old = std::wcstod(p.encscale.c_str(), nullptr);
            p.vscale = old <= 0.55 ? VSCL_HALF : old < 0.9 ? VSCL_LOW : VSCL_ONE;
        } else if (p.dispsrc == 2) {
            p.dispsrc = DISP_VIRT;
        } else if (p.dispsrc < DISP_FOLLOW || p.dispsrc > DISP_VIRT) {
            if (!p.virtsz.empty()) p.dispsrc = DISP_VIRT;
            else if (!p.dispid.empty() && p.dispid != L"0") p.dispsrc = DISP_ID;
            else p.dispsrc = DISP_FOLLOW;
        }
        if (p.vscale < VSCL_HALF || p.vscale > VSCL_HIDPI) p.vscale = VSCL_ONE;
        // 旧 RDP 缩放四值（0自动 1动态 2等比 3原像素）迁移为三值（0动态 1等比 2原像素）。
        if (p.rd.sizing >= 3) p.rd.sizing = 2;
        else if (p.rd.sizing <= 1) p.rd.sizing = p.rd.display.empty() ? 0 : 1;
        else p.rd.sizing = 1;
        const auto rate = p.virtsz.find(L'@');
        if (rate != std::wstring::npos) {
            int fps = 0;
            if (prsintl(p.virtsz.substr(rate + 1), fps) && (fps == 30 || fps == 60)) {
                if (p.maxfps == 0) p.maxfps = fps;
                p.virtsz = p.virtsz.substr(0, rate);
            }
        }
    }
}

// 保存图形前端主机档案与扩展设置。
bool svprfs(const AppCfg& cfg) {
    std::ostringstream ss;
    ss << "# Mirrorage GUI profiles\n[global]\n";
    ss << "adapter=" << std::max(0, cfg.adapter) << "\n";
    ss << "width=" << std::max(320, cfg.width) << "\n";
    ss << "height=" << std::max(240, cfg.height) << "\n";
    ss << "retries=" << std::max(0, cfg.retries) << "\n";
    ss << "selidx=" << cfg.selidx << "\n";
    ss << "winmode=" << cfg.winmode << "\n";
    ss << "curmode=" << cfg.curmode << "\n";
    ss << "capkeys=" << (cfg.capkeys ? 1 : 0) << "\n";
    ss << "altswap=" << (cfg.altswap ? 1 : 0) << "\n";
    ss << "curstyl=" << cfg.curstyl << "\n";
    ss << "syncvideo=" << (cfg.syncvideo ? 1 : 0) << "\n";
    ss << "perfovl=" << (cfg.perfovl ? 1 : 0) << "\n";
    ss << "curtheme=" << clnval(cfg.curtheme) << "\n";
    ss << "auddev=" << clnval(cfg.auddev) << "\n";
    ss << "rustexe=" << clnval(cfg.rustexe) << "\n";
    ss << "dllpath=" << clnval(cfg.dllpath) << "\n";
    ss << "offln=" << clnval(cfg.offln) << "\n";
    ss << "language=" << cfg.language << "\n";
    ss << "startup-page=" << cfg.startupPage << "\n";
    ss << "restore-main-window=" << (cfg.restoreMainWindow?1:0) << "\n";
    ss << "main-width=" << cfg.mainWidth << "\n";
    ss << "main-height=" << cfg.mainHeight << "\n";
    ss << "main-maximized=" << (cfg.mainMaximized?1:0) << "\n";
    ss << "host-poll-seconds=" << cfg.hostPollSeconds << "\n";
    for (const auto& p : cfg.hosts) {
        ss << "\n[host]\n";
        ss << "name=" << clnval(p.name) << "\n";
        ss << "host=" << clnval(p.host) << "\n";
        ss << "port=" << p.port << "\n";
        ss << "user=" << clnval(p.user) << "\n";
        ss << "sess=" << p.sess << "\n";
        ss << "bands=" << p.bands << "\n";
        ss << "pxfmt=" << p.pxfmt << "\n";
        ss << "qual=" << p.qual << "\n";
        ss << "hdr=" << (p.hdr ? 1 : 0) << "\n";
        ss << "fullrng=" << (p.fullrng ? 1 : 0) << "\n";
        ss << "nomedia=" << (p.nomedia ? 1 : 0) << "\n";
        ss << "observe=" << (p.observe ? 1 : 0) << "\n";
        ss << "clipbrd=" << (p.clipbrd ? 1 : 0) << "\n";
        ss << "curtain=" << (p.curtain ? 1 : 0) << "\n";
        ss << "appldrp=" << (p.appldrp ? 1 : 0) << "\n";
        ss << "trustnw=" << (p.trustnw ? 1 : 0) << "\n";
        ss << "alwunv=" << (p.alwunv ? 1 : 0) << "\n";
        ss << "automin=" << (p.automin ? 1 : 0) << "\n";
        ss << "dispsrc=" << p.dispsrc << "\n";
        ss << "vscale=" << p.vscale << "\n";
        ss << "maxfps=" << p.maxfps << "\n";
        ss << "vmode=" << p.vmode << "\n";
        ss << "maxbr=" << p.maxbr << "\n";
        ss << "virtsz=" << clnval(p.virtsz) << "\n";
        ss << "dispid=" << clnval(p.dispid) << "\n";
        ss << "encscale=" << clnval(p.encscale) << "\n";
        ss << "drppath=" << clnval(p.drppath) << "\n";
        ss << "macsrc=" << clnval(p.macsrc) << "\n";
        ss << "locdir=" << clnval(p.locdir) << "\n";
        if (p.moon) {
            ss << "protocol=moonlight\nmoon-app=" << clnval(p.ml.app) << "\nmoon-app-id=" << p.ml.appId << "\n";
            ss << "moon-physical-mode=" << p.ml.physicalMode << "\n";
            ss << "moon-output=" << p.ml.output << "\nmoon-display-target=" << clnval(p.ml.displayTarget) << "\n";
            ss << "moon-mac=" << clnval(p.ml.mac) << "\n";
            ss << "moon-width=" << p.ml.width << "\n";
            ss << "moon-height=" << p.ml.height << "\n";
            ss << "moon-fps=" << p.ml.fps << "\n";
            ss << "moon-bitrate=" << p.ml.bitrate << "\n";
            ss << "moon-codec=" << p.ml.codec << "\n";
            ss << "moon-decoder=" << p.ml.decoder << "\n";
            ss << "moon-window=" << p.ml.window << "\n";
            ss << "moon-audio=" << p.ml.audio << "\n";
            ss << "moon-hdr=" << p.ml.hdr << "\n";
            ss << "moon-yuv444=" << p.ml.yuv444 << "\n";
            ss << "moon-vsync=" << p.ml.vsync << "\n";
            ss << "moon-hostAudio=" << p.ml.hostAudio << "\n";
            ss << "moon-stats=" << p.ml.stats << "\n";
            for (const auto& entry : p.ml.advanced) ss << "moon-option-" << clnval(entry.first) << "=" << clnval(entry.second) << "\n";
        } else if (p.rdp) {
            const auto& r = p.rd;
            ss << "protocol=rdp\n";
            ss << "rdp-sizing=" << r.sizing << "\n";
            ss << "rdp-width=" << r.width << "\n";
            ss << "rdp-height=" << r.height << "\n";
            ss << "rdp-window=" << r.winmode << "\n";
            ss << "rdp-maxfps=" << r.maxfps << "\n";
            ss << "rdp-retries=" << r.retries << "\n";
            ss << "rdp-clipboard=" << r.clipboard << "\n";
            ss << "rdp-observe=" << r.observe << "\n";
            ss << "rdp-mic=" << r.mic << "\n";
            ss << "rdp-tcp=" << r.tcp << "\n";
            ss << "rdp-capkeys=" << r.capkeys << "\n";
            ss << "rdp-altswap=" << r.altswap << "\n";
            ss << "rdp-display=" << clnval(r.display) << "\n";
            ss << "rdp-audio=" << clnval(r.audio) << "\n";
            ss << "rdp-drive=" << clnval(r.drive) << "\n";
            ss << "rdp-pin=" << clnval(r.pin) << "\n";
        }
    }
    for (const auto& q : cfg.quicks) {
        if (trmstr(q.name).empty()) continue;
        ss << "\n[preset]\n";
        ss << "name=" << clnval(q.name) << "\n";
        ss << "qual=" << q.qual << "\n";
        ss << "sess=" << q.sess << "\n";
        ss << "bands=" << q.bands << "\n";
        ss << "hdr=" << (q.hdr ? 1 : 0) << "\n";
        ss << "curtain=" << (q.curtain ? 1 : 0) << "\n";
        ss << "observe=" << (q.observe ? 1 : 0) << "\n";
    }
    return wrtatom(appdir() / L"gui_profiles.ini", ss.str());
}

// 读取已知主机指纹列表。
std::vector<HostFp> ldhosts() {
    std::vector<HostFp> list;
    std::ifstream in(appdir() / L"known_hosts", std::ios::binary);
    if (!in.is_open()) return list;
    std::string line;
    while (std::getline(in, line)) {
        const std::wstring wline = trmstr(utftow(line));
        if (wline.empty() || wline[0] == L'#') continue;
        std::wistringstream iss(wline);
        HostFp item;
        if (iss >> item.key >> item.hex) list.push_back(std::move(item));
    }
    return list;
}

// 写入或更新指定主机指纹。
bool svhost(const std::wstring& host, int port, const std::wstring& hex) {
    if (host.empty() || hex.empty()) return false;
    auto list = ldhosts();
    const std::wstring target = hostkey(host, port);
    bool updated = false;
    for (auto& item : list) {
        if (item.key == target) {
            item.hex = hex;
            updated = true;
            break;
        }
    }
    if (!updated) list.push_back({target, hex});
    std::ostringstream ss;
    ss << "# Mirrorage known hosts\n";
    for (const auto& item : list) {
        ss << wtoutf(item.key) << " " << wtoutf(item.hex) << "\n";
    }
    return wrtatom(appdir() / L"known_hosts", ss.str());
}

// 从已知列表移除主机指纹。
bool rmhost(const std::wstring& host, int port) {
    auto list = ldhosts();
    const std::wstring target = hostkey(host, port);
    const auto oldsz = list.size();
    list.erase(std::remove_if(list.begin(), list.end(), [&](const HostFp& item) {
        return item.key == target;
    }), list.end());
    if (list.size() == oldsz) return true;
    std::ostringstream ss;
    ss << "# Mirrorage known hosts\n";
    for (const auto& item : list) {
        ss << wtoutf(item.key) << " " << wtoutf(item.hex) << "\n";
    }
    return wrtatom(appdir() / L"known_hosts", ss.str());
}

// 查询指定主机的已信任指纹。
std::wstring fndfp(const std::wstring& host, int port) {
    const std::wstring target = hostkey(host, port);
    for (const auto& item : ldhosts()) {
        if (item.key == target) return item.hex;
    }
    return {};
}

// 检查 Windows 凭据管理器中是否已保存密码。
bool credhas(const std::wstring& host, int port) {
    if (host.empty()) return false;
    const std::wstring target = credtgt(host, port);
    PCREDENTIALW cred = nullptr;
    if (!CredReadW(target.c_str(), CRED_TYPE_GENERIC, 0, &cred)) return false;
    CredFree(cred);
    return true;
}

// 将登录密码写入 Windows 凭据管理器。
bool credsv(const std::wstring& host, int port, const std::wstring& pass) {
    if (host.empty() || pass.empty()) return false;
    const size_t bytes = pass.size() * sizeof(wchar_t);
    if (bytes > CRED_MAX_CREDENTIAL_BLOB_SIZE) return false;
    const std::wstring target = credtgt(host, port);
    std::wstring copy = pass;
    CREDENTIALW cred{};
    cred.Type = CRED_TYPE_GENERIC;
    cred.TargetName = const_cast<LPWSTR>(target.c_str());
    cred.CredentialBlobSize = static_cast<DWORD>(bytes);
    cred.CredentialBlob = reinterpret_cast<LPBYTE>(copy.data());
    cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
    const BOOL ok = CredWriteW(&cred, 0);
    SecureZeroMemory(copy.data(), bytes);
    return ok != 0;
}

// 删除 Windows 凭据管理器中的已存密码。
bool creddel(const std::wstring& host, int port) {
    if (host.empty()) return false;
    const std::wstring target = credtgt(host, port);
    if (CredDeleteW(target.c_str(), CRED_TYPE_GENERIC, 0)) return true;
    return GetLastError() == ERROR_NOT_FOUND;
}

}  // namespace mrg
