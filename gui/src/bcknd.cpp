#include "head.h"
#include "mrg_locale.h"
#include "moon_backend.h"


namespace mrg {
namespace {

// 按 Windows 命令行规则转义单个参数。
std::wstring qarg(const std::wstring& arg) {
    if (!arg.empty() && arg.find_first_of(L" \t\n\v\"") == std::wstring::npos) return arg;
    std::wstring out = L"\"";
    size_t slashes = 0;
    for (wchar_t ch : arg) {
        if (ch == L'\\') {
            ++slashes;
        } else if (ch == L'"') {
            out.append(slashes * 2 + 1, L'\\');
            out.push_back(L'"');
            slashes = 0;
        } else {
            out.append(slashes, L'\\');
            out.push_back(ch);
            slashes = 0;
        }
    }
    out.append(slashes * 2, L'\\');
    out.push_back(L'"');
    return out;
}

// 追加命令行参数。
void addarg(std::wstring& cmd, const std::wstring& key, const std::wstring& val = {}) {
    if (!cmd.empty()) cmd.push_back(L' ');
    cmd += key;
    if (!val.empty()) {
        cmd.push_back(L' ');
        cmd += qarg(val);
    }
}

// 获取当前可执行文件所在目录。
std::filesystem::path exedir() {
    wchar_t buf[MAX_PATH]{};
    const DWORD len = GetModuleFileNameW(nullptr, buf, MAX_PATH);
    if (len == 0 || len >= MAX_PATH) return std::filesystem::current_path();
    return std::filesystem::path(buf).parent_path();
}

// 从候选路径列表寻找首个存在的文件。
std::wstring pickfil(const std::vector<std::filesystem::path>& cands) {
    std::error_code ec;
    for (const auto& path : cands) {
        if (!path.empty() && std::filesystem::is_regular_file(path, ec)) {
            return std::filesystem::weakly_canonical(path, ec).wstring();
        }
    }
    return {};
}

// 为当前进程补充 FFmpeg 依赖目录到 PATH 尾部。
void prepfmp(const std::wstring& dllpath) {
    wchar_t localbuf[MAX_PATH]{};
    const DWORD llen = GetEnvironmentVariableW(L"LOCALAPPDATA", localbuf, MAX_PATH);
    std::wstring extra;
    std::error_code ec;
    if (llen > 0 && llen < MAX_PATH) {
        const auto dep = std::filesystem::path(localbuf) / L"MirrorageDeps" / L"ffmpeg-rext" / L"bin";
        if (std::filesystem::is_directory(dep, ec)) extra = dep.wstring();
    }
    if (!dllpath.empty()) {
        const auto parent = std::filesystem::path(dllpath).parent_path();
        if (std::filesystem::is_directory(parent, ec)) {
            if (!extra.empty()) extra.push_back(L';');
            extra += parent.wstring();
        }
    }
    if (extra.empty()) return;
    const DWORD curlen = GetEnvironmentVariableW(L"PATH", nullptr, 0);
    std::wstring curpath(curlen, L'\0');
    if (curlen > 0) {
        GetEnvironmentVariableW(L"PATH", curpath.data(), curlen);
        if (!curpath.empty() && curpath.back() == L'\0') curpath.pop_back();
    }
    if (curpath.find(extra) == std::wstring::npos) {
        if (!curpath.empty() && curpath.back() != L';') curpath.push_back(L';');
        curpath += extra;
        SetEnvironmentVariableW(L"PATH", curpath.c_str());
    }
}

// 异步投递字符串消息并在窗口失效时释放载荷。
void postmsg(HWND hwnd, UINT msg, int code, bool ok, const std::wstring& text) {
    if (!hwnd || !IsWindow(hwnd)) return;
    auto* payload = new AsyncMsg{code, ok, text};
    if (!PostMessageW(hwnd, msg, 0, reinterpret_cast<LPARAM>(payload))) {
        delete payload;
    }
}

// 切分并推送管线日志行。
void emitlin(const std::string& raw, HWND hwnd, UINT msg, DWORD fingerprintPid) {
    std::wstring wline = utftow(raw);
    if (!wline.empty() && wline.back() == L'\r') wline.pop_back();
    if (wline.empty()) return;
    constexpr std::wstring_view unknown = L"未知服务器指纹:";
    constexpr std::wstring_view replaced = L"RDP服务器证书已更换:";
    const bool changed = wline.rfind(replaced, 0) == 0;
    if (fingerprintPid && (changed || wline.rfind(unknown, 0) == 0)) {
        const std::wstring fp = trmstr(wline.substr(changed ? replaced.size() : unknown.size()));
        postmsg(hwnd, kMsgSesFpr, static_cast<int>(fingerprintPid), changed, fp);
        return;
    }
    postmsg(hwnd, msg, 0, true, wline);
}

// 通用管道子进程执行器。
bool spwnpip(const std::wstring& exe, const std::wstring& args, bool needin,
             HANDLE& outproc, HANDLE& outread, HANDLE& outin, bool rdp, bool noConsole = false) {
    // RDP 与 AppleVNC 的默认项和指纹分开，Windows 凭据仍由系统提供。
    std::vector<wchar_t> env;
    if (rdp) {
        const auto original = GetEnvironmentStringsW();
        if (!original) return false;
        const auto appdata = L"APPDATA=" + (appdir() / L"rdp").wstring();
        bool inserted = false;
        for (const wchar_t* entry = original; *entry; entry += std::wcslen(entry) + 1) {
            if (!inserted && _wcsicmp(entry, L"APPDATA=") >= 0) {
                env.insert(env.end(), appdata.c_str(), appdata.c_str() + appdata.size() + 1);
                inserted = true;
            }
            if (_wcsnicmp(entry, L"APPDATA=", 8) != 0)
                env.insert(env.end(), entry, entry + std::wcslen(entry) + 1);
        }
        FreeEnvironmentStringsW(original);
        if (!inserted) env.insert(env.end(), appdata.c_str(), appdata.c_str() + appdata.size() + 1);
        env.push_back(0);
    }
    SECURITY_ATTRIBUTES sa{};
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;

    HANDLE rdout = nullptr;
    HANDLE wrout = nullptr;
    if (!CreatePipe(&rdout, &wrout, &sa, 0)) return false;
    SetHandleInformation(rdout, HANDLE_FLAG_INHERIT, 0);

    HANDLE rdin = nullptr;
    HANDLE wrin = nullptr;
    if (needin) {
        if (!CreatePipe(&rdin, &wrin, &sa, 0)) {
            CloseHandle(rdout);
            CloseHandle(wrout);
            return false;
        }
        SetHandleInformation(wrin, HANDLE_FLAG_INHERIT, 0);
    }

    STARTUPINFOW si{};
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = wrout;
    si.hStdError = wrout;
    si.hStdInput = needin ? rdin : GetStdHandle(STD_INPUT_HANDLE);

    std::wstring cmdline = qarg(exe);
    if (!args.empty()) {
        cmdline.push_back(L' ');
        cmdline += args;
    }
    PROCESS_INFORMATION pi{};
    // A console-subsystem program started with CREATE_NO_WINDOW can still get a
    // background conhost. Our native session needs only the inherited pipes.
    // DETACHED_PROCESS creates neither a console nor a terminal host.
    BOOL ok = FALSE;
    if (noConsole && needin) {
        STARTUPINFOEXW sx{}; sx.StartupInfo = si; sx.StartupInfo.cb = sizeof(sx);
        SIZE_T bytes = 0; InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes);
        std::vector<BYTE> storage(bytes);
        sx.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
        if (InitializeProcThreadAttributeList(sx.lpAttributeList, 1, 0, &bytes)) {
            HANDLE pipes[] = {rdin, wrout};
            if (UpdateProcThreadAttribute(sx.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                                          pipes, sizeof(pipes), nullptr, nullptr))
                ok = CreateProcessW(exe.c_str(), cmdline.data(), nullptr, nullptr, TRUE,
                                    DETACHED_PROCESS | EXTENDED_STARTUPINFO_PRESENT, nullptr, nullptr, &sx.StartupInfo, &pi);
            DeleteProcThreadAttributeList(sx.lpAttributeList);
        }
    } else {
        ok = CreateProcessW(exe.c_str(), cmdline.data(), nullptr, nullptr, TRUE,
                            CREATE_NO_WINDOW | (rdp ? CREATE_UNICODE_ENVIRONMENT : 0),
                            rdp ? env.data() : nullptr, nullptr, &si, &pi);
    }
    CloseHandle(wrout);
    if (rdin) CloseHandle(rdin);
    if (!ok) {
        CloseHandle(rdout);
        if (wrin) CloseHandle(wrin);
        return false;
    }
    CloseHandle(pi.hThread);
    outproc = pi.hProcess;
    outread = rdout;
    outin = wrin;
    return true;
}

}  // namespace

// 按原始 DXGI 顺序枚举图形适配器。
std::vector<AdpInfo> enumadp() {
    std::vector<AdpInfo> list;
    IDXGIFactory1* factory = nullptr;
    if (FAILED(CreateDXGIFactory1(__uuidof(IDXGIFactory1), reinterpret_cast<void**>(&factory))) || !factory) {
        return list;
    }
    for (UINT idx = 0;; ++idx) {
        IDXGIAdapter1* adp = nullptr;
        if (factory->EnumAdapters1(idx, &adp) == DXGI_ERROR_NOT_FOUND) break;
        if (adp) {
            DXGI_ADAPTER_DESC1 desc{};
            if (SUCCEEDED(adp->GetDesc1(&desc))) {
                list.push_back({static_cast<int>(idx), desc.Description, desc.VendorId, desc.DeviceId});
            }
            adp->Release();
        }
    }
    factory->Release();
    return list;
}

// 枚举活动的 Windows 播放端点，保存后端接受的端点 ID。
std::vector<AudDev> enumaud() {
    using Microsoft::WRL::ComPtr;
    std::vector<AudDev> list;
    ComPtr<IMMDeviceEnumerator> enumerator;
    ComPtr<IMMDeviceCollection> devices;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_INPROC_SERVER,
                                IID_PPV_ARGS(&enumerator))) ||
        FAILED(enumerator->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE, &devices))) return list;
    UINT count = 0;
    if (FAILED(devices->GetCount(&count))) return list;
    for (UINT i = 0; i < count; ++i) {
        ComPtr<IMMDevice> device;
        LPWSTR id = nullptr;
        if (FAILED(devices->Item(i, &device)) || FAILED(device->GetId(&id))) continue;
        AudDev entry{id, id};
        CoTaskMemFree(id);
        ComPtr<IPropertyStore> props;
        PROPVARIANT value{};
        if (SUCCEEDED(device->OpenPropertyStore(STGM_READ, &props)) &&
            SUCCEEDED(props->GetValue(PKEY_Device_FriendlyName, &value)) &&
            value.vt == VT_LPWSTR && value.pwszVal) entry.name = value.pwszVal;
        PropVariantClear(&value);
        list.push_back(std::move(entry));
    }
    return list;
}

// 自动定位 Rust 后端程序与原生解码桥接库。
void fndbin(AppCfg& cfg) {
    std::error_code ec;
    const auto base = exedir();
    if (cfg.rustexe.empty() || !std::filesystem::is_regular_file(cfg.rustexe, ec)) {
        cfg.rustexe = pickfil({
            base / L"mirrorage.exe",
            base.parent_path() / L"mirrorage.exe",
        });
    }
    if (cfg.dllpath.empty() || !std::filesystem::is_regular_file(cfg.dllpath, ec)) {
        std::vector<std::filesystem::path> dllcands;
        if (!cfg.rustexe.empty()) {
            const auto rdir = std::filesystem::path(cfg.rustexe).parent_path();
            dllcands.push_back(rdir / L"mirrorage-nvdec-bridge.dll");
            dllcands.push_back(rdir.parent_path() / L"native-build-rext" / L"mirrorage-nvdec-bridge.dll");
        }
        dllcands.push_back(base / L"mirrorage-nvdec-bridge.dll");
        cfg.dllpath = pickfil(dllcands);
    }
}

// 构造服务器能力探测参数。
std::wstring bldprb(const HostPrf& prf) {
    std::wstring cmd;
    if (prf.rdp) addarg(cmd, L"--rdp");
    addarg(cmd, L"--probe");
    addarg(cmd, L"--host", trmstr(prf.host));
    addarg(cmd, L"--port", std::to_wstring(prf.port));
    return cmd;
}

// 校验活动显示源，备用字段可保留其旧值。
std::wstring vldlive(const HostPrf& prf) {
    if (prf.moon) return moonValidate(prf);
    const auto uintval = [](const std::wstring& value, bool positive) {
        if (value.empty() || value.find_first_not_of(L"0123456789") != std::wstring::npos) return false;
        try {
            const auto n = std::stoull(value);
            return n <= UINT32_MAX && (!positive || n > 0);
        } catch (const std::out_of_range&) {
            return false;
        }
    };
    if (prf.rdp) {
        const auto& r = prf.rd;
        if (!r.display.empty()) {
            const auto x = r.display.find_first_of(L"xX");
            if (x == std::wstring::npos || !uintval(r.display.substr(0, x), true) ||
                !uintval(r.display.substr(x + 1), true)) return tr(L"RDP分辨率应为宽x高，例如1920x1080",L"Use width×height for RDP resolution, e.g. 1920x1080");
            const auto w = std::stoull(r.display.substr(0, x));
            const auto h = std::stoull(r.display.substr(x + 1));
            if (w < 200 || w > 8192 || h < 200 || h > 8192) return tr(L"RDP分辨率宽高须在200至8192之间",L"RDP width and height must be 200–8192");
        }
        if (!r.pin.empty()) {
            std::wstring hex = r.pin;
            hex.erase(std::remove(hex.begin(), hex.end(), L':'), hex.end());
            if (hex.size() != 64 || hex.find_first_not_of(L"0123456789ABCDEFabcdef") != std::wstring::npos)
                return tr(L"RDP证书指纹须为64位SHA-256十六进制",L"RDP certificate fingerprint must be 64 SHA-256 hex digits");
        }
        return {};
    }
    if (prf.dispsrc == DISP_ID && !uintval(prf.dispid, false)) return tr(L"请输入有效的显示器ID",L"Enter a valid display ID");
    if (prf.dispsrc == DISP_VIRT && prf.nomedia) return tr(L"标准画面不支持虚拟屏，请改用现有显示器",L"Standard quality does not support virtual displays. Select an existing display.");
    return {};
}

// 构造在线桌面会话参数。
std::wstring bldlive(const AppCfg& cfg, const HostPrf& prf, const std::wstring& pass,
                     const std::wstring& fp, bool savepass) {
    if (prf.moon) return {};  // Sunshine uses a versioned stdin profile instead of argv.
    std::wstring cmd;
    if (prf.rdp) addarg(cmd, L"--rdp");
    addarg(cmd, L"--host", trmstr(prf.host));
    addarg(cmd, L"--port", std::to_wstring(prf.port));
    addarg(cmd, L"--user", trmstr(prf.user));
    if (!pass.empty()) addarg(cmd, L"--password", pass);
    static constexpr const wchar_t* kModes[] = {L"borderless", L"exclusive", L"windowed"};
    if (prf.rdp) {
        const auto& r = prf.rd;
        static constexpr const wchar_t* kSizing[] = {L"dynamic", L"fit", L"actual"};
        addarg(cmd, L"--window-mode", kModes[std::clamp(r.winmode, 0, 2)]);
        addarg(cmd, L"--adapter", std::to_wstring(std::max(0, cfg.adapter)));
        addarg(cmd, L"--width", std::to_wstring(std::clamp(r.width, 200, 8192)));
        addarg(cmd, L"--height", std::to_wstring(std::clamp(r.height, 200, 8192)));
        addarg(cmd, L"--retries", std::to_wstring(std::max(0, r.retries)));
        addarg(cmd, L"--rdp-sizing", kSizing[std::clamp(r.sizing, 0, 2)]);
        if (!r.display.empty()) addarg(cmd, L"--display", r.display);
        if (!r.audio.empty()) addarg(cmd, L"--audio-device", r.audio);
        if (!r.pin.empty()) addarg(cmd, L"--fingerprint", r.pin);
        else addarg(cmd, L"--rdp-confirm-fingerprint");
        if (r.maxfps == 30 || r.maxfps == 60) addarg(cmd, L"--max-fps", std::to_wstring(r.maxfps));
        if (r.tcp) addarg(cmd, L"--rdp-tcp-only");
        if (r.observe) addarg(cmd, L"--observe");
        else {
            if (!r.drive.empty()) addarg(cmd, L"--rdp-drive", r.drive);
            if (r.clipboard) addarg(cmd, L"--clipboard");
            if (r.mic) addarg(cmd, L"--rdp-microphone");
            if (r.winmode >= 0 && r.winmode < 2 && r.capkeys) {
                addarg(cmd, L"--capture-system-keys");
                if (r.altswap) addarg(cmd, L"--swap-win-alt");
            }
        }
        if (savepass && !pass.empty()) addarg(cmd, L"--save-password");
        if (cfg.perfovl) addarg(cmd, L"--perf-overlay");
        return cmd;
    }
    if (!fp.empty()) addarg(cmd, L"--fingerprint", fp);
    else if (prf.trustnw) addarg(cmd, L"--trust-new");
    if (prf.alwunv) addarg(cmd, L"--allow-unverified");
    addarg(cmd, L"--session", prf.sess == 1 ? L"own" : L"share");
    addarg(cmd, L"--adapter", std::to_wstring(std::max(0, cfg.adapter)));
    addarg(cmd, L"--width", std::to_wstring(std::max(320, cfg.width)));
    addarg(cmd, L"--height", std::to_wstring(std::max(240, cfg.height)));
    addarg(cmd, L"--retries", std::to_wstring(std::max(0, cfg.retries)));
    addarg(cmd, L"--mouse-mode", cfg.curmode == 1 ? L"local" : L"remote");
    addarg(cmd, L"--cursor-style", curarg(cfg));
    if (cfg.curmode == 1 && cfg.curstyl == 1 && !cfg.curtheme.empty()) {
        addarg(cmd, L"--cursor-theme", cfg.curtheme);
    }

    if (prf.nomedia) {
        static constexpr const wchar_t* kQuals[] = {L"adaptive", L"full", L"high", L"medium", L"low"};
        const int qi = (prf.qual >= 0 && prf.qual < 5) ? prf.qual : 0;
        addarg(cmd, L"--no-media");
        addarg(cmd, L"--quality", kQuals[qi]);
    } else {
        addarg(cmd, L"--window-mode", kModes[std::clamp(cfg.winmode, 0, 2)]);
        if (cfg.winmode >= 0 && cfg.winmode < 2 && cfg.capkeys && !prf.observe) {
            addarg(cmd, L"--capture-system-keys");
            if (cfg.altswap) addarg(cmd, L"--swap-win-alt");
        }
        if (!cfg.auddev.empty()) addarg(cmd, L"--audio-device", cfg.auddev);
        if (cfg.syncvideo) addarg(cmd, L"--sync-video");
        if (!trmstr(cfg.dllpath).empty()) addarg(cmd, L"--dll", trmstr(cfg.dllpath));
        addarg(cmd, L"--bands", prf.bands == 1 ? L"4" : L"1");
        static constexpr const wchar_t* kFmts[] = {L"0", L"0x18", L"0x38"};
        const int fi = (prf.pxfmt >= 0 && prf.pxfmt < 3) ? prf.pxfmt : 0;
        addarg(cmd, L"--pixel-formats", kFmts[fi]);
        // HDR 仅与 4:4:4 10bit 组合下发。
        if (prf.hdr && fi == 2) addarg(cmd, L"--hdr");
        if (prf.fullrng) addarg(cmd, L"--full-range");
        if (prf.vmode == 1) addarg(cmd, L"--video-mode", L"remote");
        else if (prf.vmode == 2 && prf.bands == 0) addarg(cmd, L"--video-mode", L"nearby");
        static constexpr int kBitrates[] = {0, 10, 15, 20, 30, 40};
        const int bri = (prf.maxbr >= 0 && prf.maxbr < 6) ? prf.maxbr : 0;
        if (kBitrates[bri] > 0) addarg(cmd, L"--max-bitrate", std::to_wstring(kBitrates[bri]));
    }

    if (prf.observe) addarg(cmd, L"--observe");
    if (prf.clipbrd) addarg(cmd, L"--clipboard");
    if (prf.curtain) addarg(cmd, L"--curtain");
    if (!prf.observe) {
        if (prf.appldrp) addarg(cmd, L"--apple-drop");
        else if (!prf.drppath.empty()) addarg(cmd, L"--drop-path", prf.drppath);
    }

    if (prf.dispsrc == DISP_VIRT) {
        // 倍率基于初始窗口尺寸；2x 走窗口/2 逻辑尺寸 + 2 倍密度实现 HiDPI。
        const int vw = std::max(2, cfg.width & ~1);
        const int vh = std::max(2, cfg.height & ~1);
        if (prf.vscale == VSCL_HIDPI) {
            addarg(cmd, L"--display", std::to_wstring(std::max(2, vw / 2)) + L"x" + std::to_wstring(std::max(2, vh / 2)));
            addarg(cmd, L"--display-density", L"2");
        } else {
            static constexpr const wchar_t* kSc[] = {L"0.5", L"0.8", L"1.0", L"2"};
            const int vi = std::clamp(prf.vscale, static_cast<int>(VSCL_HALF), static_cast<int>(VSCL_HIDPI));
            addarg(cmd, L"--encode-scale", kSc[vi]);
        }
    } else if (prf.dispsrc == DISP_ID) {
        addarg(cmd, L"--display-id", prf.dispid);
    } else if (prf.dispsrc == DISP_FOLLOW) {
        // 跟随Mac：选中合并后的整个桌面。
        addarg(cmd, L"--display-id", L"0");
    }
    if (!prf.nomedia && prf.dispsrc == DISP_VIRT &&
        (prf.maxfps == 30 || prf.maxfps == 60)) addarg(cmd, L"--max-fps", std::to_wstring(prf.maxfps));
    if (cfg.perfovl) addarg(cmd, L"--perf-overlay");
    return cmd;
}

// 构造文件下载会话参数。
std::wstring blddnld(const AppCfg& cfg, const HostPrf& prf, const std::wstring& pass, const std::wstring& fp) {
    std::wstring cmd;
    addarg(cmd, L"--host", trmstr(prf.host));
    addarg(cmd, L"--port", std::to_wstring(prf.port));
    addarg(cmd, L"--user", trmstr(prf.user));
    if (!pass.empty()) addarg(cmd, L"--password", pass);
    if (!fp.empty()) addarg(cmd, L"--fingerprint", fp);
    else if (prf.trustnw) addarg(cmd, L"--trust-new");
    if (prf.alwunv) addarg(cmd, L"--allow-unverified");
    addarg(cmd, L"--no-media");
    addarg(cmd, L"--download", trmstr(prf.macsrc));
    addarg(cmd, L"--download-to", trmstr(prf.locdir));
    addarg(cmd, L"--width", std::to_wstring(std::max(320, cfg.width)));
    addarg(cmd, L"--height", std::to_wstring(std::max(240, cfg.height)));
    return cmd;
}

// 构造离线码流解码上屏参数。
std::wstring bldoff(const AppCfg& cfg, const std::wstring& file) {
    std::wstring cmd;
    addarg(cmd, L"--input", trmstr(file));
    if (!trmstr(cfg.dllpath).empty()) addarg(cmd, L"--dll", trmstr(cfg.dllpath));
    addarg(cmd, L"--adapter", std::to_wstring(std::max(0, cfg.adapter)));
    addarg(cmd, L"--width", std::to_wstring(std::max(320, cfg.width)));
    addarg(cmd, L"--height", std::to_wstring(std::max(240, cfg.height)));
    return cmd;
}

// 构造一次性光标主题导入命令。
std::wstring bldcurimp(const std::wstring& src, const std::wstring& dst) {
    std::wstring cmd;
    addarg(cmd, L"--import-cursor-theme", src);
    addarg(cmd, L"--cursor-theme-out", dst);
    return cmd;
}

// 同步执行服务器探测并返回文本结果。
bool prbsync(const std::wstring& exe, const std::wstring& args, std::wstring& out, bool rdp) {
    out.clear();
    HANDLE hproc = nullptr;
    HANDLE hread = nullptr;
    HANDLE hin = nullptr;
    if (!spwnpip(exe, args, false, hproc, hread, hin, rdp)) {
        out = tr(L"无法启动后端执行程序",L"Cannot launch backend executable");
        return false;
    }
    std::string raw;
    char buf[1024]{};
    DWORD nread = 0;
    while (ReadFile(hread, buf, sizeof(buf), &nread, nullptr) && nread > 0) {
        raw.append(buf, nread);
    }
    CloseHandle(hread);
    WaitForSingleObject(hproc, INFINITE);
    DWORD exitc = 1;
    GetExitCodeProcess(hproc, &exitc);
    CloseHandle(hproc);
    out = trmstr(utftow(raw));
    return exitc == 0;
}

// 异步执行服务器能力探测并投递到主窗口。
void runprb(const std::wstring& exe, const std::wstring& args, HWND hwnd, bool rdp) {
    std::thread([exe, args, hwnd, rdp]() {
        std::wstring out;
        const bool ok = prbsync(exe, args, out, rdp);
        postmsg(hwnd, kMsgPrbDone, ok ? 0 : 1, ok, out);
    }).detach();
}

// 启动后端流进程并监听日志与指纹确认。
bool lchproc(SessCtx& ctx, const std::wstring& exe, const std::wstring& args, HWND hwnd, bool isdnld, bool rdp, bool moon) {
    stpproc(ctx);
    prepfmp(L"");
    HANDLE hproc = nullptr;
    HANDLE hread = nullptr;
    HANDLE hstdin = nullptr;
    if (!spwnpip(exe, args, true, hproc, hread, hstdin, rdp, moon)) return false;
    const DWORD pid = GetProcessId(hproc);

    {
        std::lock_guard<std::mutex> lock(ctx.mtx);
        ctx.hproc = hproc;
        ctx.pid = pid;
        ctx.hstdin = hstdin;
        ctx.isdnld = isdnld;
        ctx.moonSession = moon;
        if(moon) for(auto& c:ctx.moonCounters)c.store(0);
        ctx.stopping = false;
        ctx.running = true;
    }

    ctx.reader = std::thread([&ctx, hproc, hread, hwnd, isdnld, moon, fingerprintPid = pid]() {
        std::string buf;
        char chunk[1024]{};
        DWORD nread = 0;
        for (;;) {
            if (!ReadFile(hread, chunk, sizeof(chunk), &nread, nullptr) || nread == 0) break;
            buf.append(chunk, nread);
            size_t pos = 0;
            while ((pos = buf.find('\n')) != std::string::npos) {
                const auto line=buf.substr(0,pos);
                if(moon && line.rfind("MRG_SUNSHINE_STATS ",0)==0){
                    std::istringstream in(line.substr(19));uint64_t v;
                    for(auto& c:ctx.moonCounters)if(in>>v)c.store(v);
                } else emitlin(line,hwnd,kMsgSesLog,moon ? 0 : fingerprintPid);
                buf.erase(0, pos + 1);
            }
            if (buf.find(" [y/N]") != std::string::npos) {
                emitlin(buf, hwnd, kMsgSesLog, fingerprintPid);
                buf.clear();
            }
        }
        if (!buf.empty()) emitlin(buf, hwnd, kMsgSesLog, fingerprintPid);
        CloseHandle(hread);

        WaitForSingleObject(hproc, INFINITE);
        DWORD code = 0;
        GetExitCodeProcess(hproc, &code);
        {
            std::lock_guard<std::mutex> lock(ctx.mtx);
            if (ctx.hstdin) {
                CloseHandle(ctx.hstdin);
                ctx.hstdin = nullptr;
            }
            CloseHandle(ctx.hproc);
            ctx.hproc = nullptr;
            ctx.running = false;
        }
        postmsg(hwnd, kMsgSesEnd, static_cast<int>(code), moon ? code == 0 : (!ctx.stopping && code == 0),
                isdnld ? L"download" : L"session");
    });
    return true;
}

// 向子进程标准输入写入指纹信任确认。
bool sndans(SessCtx& ctx, bool accept) {
    std::lock_guard<std::mutex> lock(ctx.mtx);
    if (!ctx.hstdin) return false;
    const char* resp = accept ? "y\n" : "n\n";
    DWORD written = 0;
    return WriteFile(ctx.hstdin, resp, 2, &written, nullptr) != 0;
}

// 在 PowerShell 7 窗口打开主机 SSH 终端。
bool opnssh(const HostPrf& prf) {
    auto safe = [](const std::wstring& s) {
        std::wstring out;
        for (wchar_t ch : s) {
            if ((ch >= L'a' && ch <= L'z') || (ch >= L'A' && ch <= L'Z') ||
                (ch >= L'0' && ch <= L'9') || ch == L'.' || ch == L'-' ||
                ch == L'_' || ch == L':') {
                out.push_back(ch);
            }
        }
        return out;
    };
    const std::wstring h = safe(trmstr(prf.host));
    const std::wstring u = safe(trmstr(prf.user));
    if (h.empty() || u.empty()) return false;
    std::wstring cmd = L"pwsh.exe -NoLogo -NoProfile -NoExit -Command \"ssh " +
                       u + L"@" + h + L"\"";
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    if (!CreateProcessW(nullptr, cmd.data(), nullptr, nullptr, FALSE,
                        CREATE_NEW_CONSOLE, nullptr, nullptr, &si, &pi)) {
        return false;
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return true;
}

// Close the anonymous control pipe without killing the worker. Moonlight must
// still release input, stop its connection and optionally quit the host app.
bool moonRequestDisconnect(SessCtx& ctx) {
    std::lock_guard<std::mutex> lock(ctx.mtx);
    if(!ctx.moonSession||!ctx.running.load()||!ctx.hproc)return false;
    ctx.stopping=true;
    if(ctx.hstdin){CloseHandle(ctx.hstdin);ctx.hstdin=nullptr;}
    return true;
}

// 停止运行中后端进程并回收读取线程。
void stpproc(SessCtx& ctx) {
    {
        std::lock_guard<std::mutex> lock(ctx.mtx);
        ctx.stopping = true;
        if (ctx.hproc && ctx.moonSession) {
            // Closing stdin requests a graceful local disconnect in the Rust backend.
            if(ctx.hstdin){CloseHandle(ctx.hstdin);ctx.hstdin=nullptr;}
            // The verified remote cancel exchange may spend up to 26 seconds
            // on authenticated requests and host application teardown.
            if(WaitForSingleObject(ctx.hproc,45000)==WAIT_TIMEOUT)TerminateProcess(ctx.hproc,ERROR_TIMEOUT);
        } else if(ctx.hproc) TerminateProcess(ctx.hproc,0);
        if (ctx.hstdin) {
            CloseHandle(ctx.hstdin);
            ctx.hstdin = nullptr;
        }
    }
    if (ctx.reader.joinable()) ctx.reader.join();
}

// 打开原生文件或目录选择对话框。
std::wstring brwsdlg(HWND owner, bool folder, const wchar_t* title) {
    const HRESULT init = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    IFileOpenDialog* dlg = nullptr;
    std::wstring result;
    if (SUCCEEDED(CoCreateInstance(CLSID_FileOpenDialog, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&dlg))) && dlg) {
        DWORD opts = 0;
        if (SUCCEEDED(dlg->GetOptions(&opts))) {
            opts |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            if (folder) opts |= FOS_PICKFOLDERS;
            else opts |= FOS_FILEMUSTEXIST;
            dlg->SetOptions(opts);
        }
        if (title) dlg->SetTitle(title);
        if (SUCCEEDED(dlg->Show(owner))) {
            IShellItem* item = nullptr;
            if (SUCCEEDED(dlg->GetResult(&item)) && item) {
                PWSTR path = nullptr;
                if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &path)) && path) {
                    result = path;
                    CoTaskMemFree(path);
                }
                item->Release();
            }
        }
        dlg->Release();
    }
    if (SUCCEEDED(init)) CoUninitialize();
    return result;
}

}  // namespace mrg
