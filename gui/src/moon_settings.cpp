#include "head.h"
#include "moon_backend.h"
#include "moon_wire.h"
#include <map>
#include <charconv>
#include <locale>

namespace mrg {
namespace {
struct Setting {
    const char *key;
    double low, high;
    const char *normal;
    bool decimal = false;
};
constexpr Setting schema[] = {
    {"connectionWarnings", 0, 1, "true"},
    {"configurationWarnings", 0, 1, "true"},
    {"detectNetworkBlocking", 0, 1, "false"},
    {"sunshineabr", 0, 1, "false"},
    {"fecPercentage", -2, 100, "-2"},
    {"fixedFecPercentage", 0, 100, "20"},
    {"microphone", 0, 1, "false"},
    {"fileClipboardSync", 0, 1, "false"},
    {"textClipboardSync", 0, 1, "false"},
    {"imageClipboardSync", 0, 1, "false"},
    {"screencombinationmode", -1, 4, "-1"},
    {"remoteresolution", 0, 1, "false"},
    {"remotewidth", 128, 16384, "1920"},
    {"remoteheight", 128, 16384, "1080"},
    {"remotefps", 0, 1, "false"},
    {"remotefpsrate", 1, 512, "60"},
    {"followScreenResolution", 0, 1, "false"},
    {"followScreenFps", 0, 1, "false"},
    {"framepacing", 0, 1, "false"},
    {"videoenhancement", 0, 1, "false"},
    {"streamresolutionscale", 0, 1, "false"},
    {"streamresolutionscaleratio", 20, 100, "100"},
    {"nativeTouchpad", 0, 1, "false"},
    {"abstouchmode", 0, 1, "true"},
    {"multicontroller", 0, 1, "true"},
    {"backgroundgamepad", 0, 1, "false"},
    {"gamepadmouse", 0, 1, "true"},
    {"swapfacebuttons", 0, 1, "false"},
    {"playbackVolume", 0, 100, "100"},
    {"muteonfocusloss", 0, 1, "false"},
    {"overlaymenuplacement", 0, 4, "1"},
    {"capturesyskeys", 0, 2, "1"},
    {"packetsize", 0, 65507, "0"},
    {"hdrmode", 1, 2, "1"},
    {"hdrbrightnessmode", 0, 2, "0"},
    {"hdrmaxbrightness", 1, 10000, "1000", true},
    {"hdrminbrightness", 0, 100, "0.001", true},
    {"hdrmaxaveragebrightness", 1, 10000, "1000", true},
    {"usbforwarding", 0, 1, "false"},
    {"mouseMode", 0, 2, "0"},
    {"pointerregionlock", 0, 2, "0"},
    {"nativeDualSense", 0, 1, "false"},
    {"dualSenseHapticsMode", 0, 1, "0"},
    {"dualSenseBtHapticsGain", 50, 400, "200"},
    {"ignoreaspectratio", 0, 1, "true"},
    {"keepawake", 0, 1, "true"},
    {"quitAppAfter", 0, 1, "false"},
    {"swapwinaltkeys", 0, 1, "false"},
    {"reversescroll", 0, 1, "false"},
    {"gamepaddeadzone", 0, 30, "0"},
    {"gamepadquitcombo", 0, 6, "0"},
    {"swapmousebuttons", 0, 1, "false"},
    {"gameopts", 0, 1, "true"},
};
MoonReply status(bool ok, std::wstring msg) {
    MoonReply r;
    r.ok = ok;
    r.message = std::move(msg);
    return r;
}
bool valid(const std::string &s, const Setting &a) {
    if (s.empty() || s.size() > 24)
        return false;
    if (std::string_view(a.normal) == "false" || std::string_view(a.normal) == "true")
        return s == "false" || s == "true" || s == "0" || s == "1";
    double d = 0;
    if (a.decimal) {
        std::istringstream input(s);
        input.imbue(std::locale::classic());
        input >> std::noskipws >> d;
        if (!input.eof() || input.fail() || !std::isfinite(d))
            return false;
    } else {
        int n = 0;
        auto res = std::from_chars(s.data(), s.data() + s.size(), n);
        if (res.ec != std::errc{} || res.ptr != s.data() + s.size())
            return false;
        d = n;
    }
    if (std::string_view(a.key) == "packetsize" && d > 0 && d < 1024)
        return false;
    return d >= a.low && d <= a.high;
}
} // namespace
MoonReply moonPrepare(const HostPrf &p) {
    const auto bad = moonValidate(p);
    if (!bad.empty())
        return status(false, bad);
    std::map<std::string, std::string> values;
    for (const auto &item : schema) {
        const std::string key = item.key;
        const auto it = p.ml.advanced.find(utftow(key));
        const auto val = it == p.ml.advanced.end() ? std::string(item.normal) : wtoutf(it->second);
        if (!valid(val, item))
            return status(false, tr(L"Moonlight 参数无效：",L"Invalid Moonlight option: ") + utftow(key));
        values[key] = val;
    }
    for (const auto &kv : p.ml.advanced)
        if (values.find(wtoutf(kv.first)) == values.end())
            return status(false, tr(L"未知 Moonlight 参数：",L"Unknown Moonlight option: ") + kv.first);
    if (p.ml.hdr && values.at("hdrbrightnessmode") == "2") {
        const auto brightness = [&](const char *key) {
            std::istringstream in(values.at(key));
            in.imbue(std::locale::classic());
            double value = 0;
            in >> value; // syntax and bounds were checked against the schema above
            return value;
        };
        const auto average = brightness("hdrmaxaveragebrightness");
        if (brightness("hdrminbrightness") > average || average > brightness("hdrmaxbrightness"))
            return status(false, tr(L"HDR 手动亮度须满足：最低亮度 ≤ 最大全屏平均亮度 ≤ 峰值亮度",L"HDR brightness must satisfy minimum ≤ full-frame average maximum ≤ peak"));
    }
    return status(true, tr(L"设置已验证",L"Settings verified"));
}

// Pairing stays in this process. Long-lived streams use the same bundled Rust
// backend as Apple/RDP. Only public session settings go through its stdin.
MoonReply moonStart(SessCtx& ctx, const HostPrf& profile, HWND parent, const std::wstring& backend) {
    if (ctx.running.load()) return status(false,tr(L"已有会话，请先断开",L"Disconnect the current session first"));
    auto prepared=moonPrepare(profile);if(!prepared.ok)return prepared;
    // Use the first-party worker from this exact package with its native module.
    // Legacy global rustexe often points into an older installation. The explicit
    // path is a source-tree/developer fallback only when no bundled pair exists.
    std::wstring exe;wchar_t path[32768]{};auto pathLen=GetModuleFileNameW(nullptr,path,32768);
    if(pathLen && pathLen<32768){
        auto base=std::filesystem::path(path).parent_path();std::error_code ec;
        if(std::filesystem::is_regular_file(base/L"mirrorage.exe",ec) &&
           std::filesystem::is_regular_file(base/L"mirrorage-moon.dll",ec))exe=(base/L"mirrorage.exe").wstring();
    }
    if(exe.empty()&&!backend.empty()){
        std::filesystem::path candidate(backend);std::error_code ec;
        if(candidate.is_absolute()&&std::filesystem::is_regular_file(candidate,ec)&&
           std::filesystem::is_regular_file(candidate.parent_path()/L"mirrorage-moon.dll",ec))exe=backend;
    }
    if(exe.empty())return status(false,tr(L"未找到配套的 Mirrorage 串流后端，请完整解压程序包",L"Mirrorage streaming backend not found. Extract the complete package."));
    std::string request;
    try {request=moonEncodeSession(profile)+"\n";} catch(...){return status(false,tr(L"无法编码 Sunshine 会话设置",L"Cannot encode Sunshine session settings"));}
    if(request.size()>65537 || !lchproc(ctx,exe,L"--moon-session",parent,false,false,true))
        return status(false,tr(L"无法启动 Mirrorage 串流后端",L"Cannot launch Mirrorage streaming backend"));
    bool sent=false;
    {
        std::lock_guard<std::mutex> lock(ctx.mtx);DWORD n=0;
        sent=ctx.hstdin && WriteFile(ctx.hstdin,request.data(),static_cast<DWORD>(request.size()),&n,nullptr) && n==request.size();
    }
    if(!sent){stpproc(ctx);return status(false,tr(L"无法向 Mirrorage 后端传送配置",L"Cannot send settings to Mirrorage backend"));}
    return status(true,tr(L"正在连接 Sunshine",L"Connecting to Sunshine"));
}
} // namespace mrg
