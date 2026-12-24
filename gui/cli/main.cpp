#include "head.h"
#include "moon_backend.h"

namespace mrg {
namespace {

// 真实控制台用 Unicode 输出；重定向到文件/管道时保留 UTF-8。
void printMoonLine(const std::wstring& text, bool error = false) {
    const auto handle = GetStdHandle(error ? STD_ERROR_HANDLE : STD_OUTPUT_HANDLE);
    DWORD mode = 0, written = 0;
    const std::wstring line = text + L"\n";
    if (handle != INVALID_HANDLE_VALUE && GetConsoleMode(handle, &mode) &&
        WriteConsoleW(handle, line.data(), static_cast<DWORD>(line.size()), &written, nullptr)) {
        return;
    }
    const auto utf8 = wtoutf(line);
    std::fwrite(utf8.data(), 1, utf8.size(), error ? stderr : stdout);
}

// 输出 CLI 使用说明。
void prtuse() {
    printMoonLine(tr(L"用法: mirrorage-gui-cli <命令> [参数]\n"
                     L"  --self-test                 校验配置读写、DXGI 枚举与命令构造\n"
                     L"  --list-adapters             列出 DXGI 显卡序号\n"
                     L"  --list-hosts                列出已保存主机档案与指纹\n"
                     L"  --show-config               打印当前后端可执行文件与配置摘要\n"
                     L"  --probe <host> [port]       执行一次同步能力探测\n"
                     L"  --moon-probe <host[:port]>  读取 Sunshine 在线状态\n"
                     L"  --moon-list <host[:port]>   列出已配对主机的应用",
                     L"Usage: mirrorage-gui-cli <command> [arguments]\n"
                     L"  --self-test                 Test settings, DXGI enumeration and command construction\n"
                     L"  --list-adapters             List DXGI graphics adapters\n"
                     L"  --list-hosts                List saved hosts and fingerprints\n"
                     L"  --show-config               Show backend executable and configuration\n"
                     L"  --probe <host> [port]       Test host connectivity and capabilities\n"
                     L"  --moon-probe <host[:port]>  Check Sunshine host status\n"
                     L"  --moon-list <host[:port]>   List applications on a paired host"));
}

void selectCliLanguage() {
    wchar_t language[16]{};
    const auto length = GetEnvironmentVariableW(L"MIRRORAGE_UI_LANGUAGE",language,16);
    if (length > 0 && length < 16) {
        if (lstrcmpiW(language,L"en")==0 || lstrcmpiW(language,L"en-US")==0) { setLocale(2); return; }
        if (lstrcmpiW(language,L"zh")==0 || lstrcmpiW(language,L"zh-CN")==0) { setLocale(1); return; }
    }
    AppCfg cfg;
    ldprfs(cfg);
    setLocale(cfg.language);
}

// 运行 CLI 业务自检。
int cliself() {
    const auto adps = enumadp();
    if (adps.empty()) {
        printMoonLine(tr(L"未检测到DXGI显卡",L"No DXGI graphics adapter found"), true);
        return 1;
    }
    AppCfg cfg;
    cfg.hosts.push_back(defprf());
    fndbin(cfg);
    auto& host = cfg.hosts.front();
    if (!host.host.empty() || !host.user.empty()) return 15;
    host.host = L"screen.example.invalid";
    host.user = L"example";
    cfg.winmode = 1;
    cfg.curmode = 1;
    cfg.curstyl = 1;
    cfg.curtheme = L"C:\\Cursor Themes\\0";
    cfg.capkeys = true;
    cfg.altswap = true;
    cfg.syncvideo = true;
    cfg.auddev = L"endpoint-id";
    cfg.width = 1920;
    cfg.height = 1200;
    host.dispsrc = DISP_VIRT;
    host.vscale = VSCL_HIDPI;
    host.maxfps = 60;
    host.pxfmt = 2;
    host.hdr = true;
    const auto has = [](const std::wstring& args, const wchar_t* value) {
        return args.find(value) != std::wstring::npos;
    };
    // 校验组合参数与备用字段过滤。
    const auto live = bldlive(cfg, host, L"", L"");
    for (const auto arg : {L"--host screen.example.invalid", L"--window-mode exclusive", L"--mouse-mode local",
                           L"--cursor-style default", L"--cursor-theme \"C:\\Cursor Themes\\0\"", L"--capture-system-keys",
                           L"--swap-win-alt", L"--sync-video", L"--audio-device endpoint-id",
                           L"--display 960x600", L"--display-density 2", L"--width 1920", L"--height 1200", L"--max-fps 60", L"--pixel-formats 0x38", L"--hdr"}) {
        if (!has(live, arg)) return 2;
    }
    // 虚拟屏请求不应再附带显示器选择。
    if (!vldlive(host).empty() || has(live, L"--display-id")) return 4;
    // 0.8x 走 encode-scale。
    host.vscale = VSCL_LOW;
    if (!vldlive(host).empty() || !has(bldlive(cfg, host, L"", L""), L"--encode-scale 0.8")) return 5;
    // 0.5x 与 1.0x 均合法。
    host.vscale = VSCL_HALF;
    if (!has(bldlive(cfg, host, L"", L""), L"--encode-scale 0.5")) return 6;
    host.dispsrc = DISP_ID;
    host.dispid = L"0";
    host.nomedia = true;
    host.observe = true;
    host.appldrp = true;
    host.drppath = L"/Users/mac/Downloads";
    cfg.curmode = 0;
    const auto standard = bldlive(cfg, host, L"", L"");
    if (!has(standard, L"--cursor-style none") || !has(standard, L"--no-media") ||
        !has(standard, L"--display-id 0") || !vldlive(host).empty()) return 7;
    for (const auto arg : {L"--window-mode", L"--capture-system-keys", L"--swap-win-alt",
                           L"--sync-video", L"--audio-device", L"--cursor-theme", L"--hdr", L"--max-fps",
                           L"--display-density", L"--apple-drop", L"--drop-path"}) {
        if (has(standard, arg)) return 8;
    }
    const std::wstring prb = bldprb(host);
    if (prb.find(L"--probe") == std::wstring::npos) return 3;
    host.rdp = true;
    host.port = 3389;
    host.rd.sizing = 1;
    host.rd.display = L"1920x1080";
    host.rd.maxfps = 60;
    host.rd.tcp = true;
    host.rd.mic = true;
    host.rd.drive = L"C:\\Share Test";
    host.rd.pin = std::wstring(64, L'A');
    const auto rdp = bldlive(cfg, host, L"test-password", L"do-not-use", true);
    for (const auto arg : {L"--rdp --host", L"--port 3389", L"--rdp-sizing fit", L"--display 1920x1080",
                           L"--rdp-tcp-only", L"--rdp-microphone", L"--rdp-drive \"C:\\Share Test\"",
                           L"--clipboard", L"--max-fps 60", L"--save-password", L"--fingerprint AAA"}) {
        if (!has(rdp, arg)) return 9;
    }
    for (const auto arg : {L"--no-media", L"--pixel-formats", L"--dll", L"--sync-video", L"--cursor-theme",
                           L"--observe", L"--allow-unverified", L"--trust-new", L"--rdp-confirm-fingerprint", L"do-not-use"}) {
        if (has(rdp, arg)) return 10;
    }
    if (!has(bldprb(host), L"--rdp --probe") || has(prb, L"--rdp")) return 11;
    host.rd.pin.clear();
    if (!has(bldlive(cfg, host, L"", L""), L"--rdp-confirm-fingerprint") ||
        has(bldprb(host), L"--rdp-confirm-fingerprint") || has(standard, L"--rdp-confirm-fingerprint")) return 14;
    host.rd.drive = L"C,D,F,L";
    if (!vldlive(host).empty() || !has(bldlive(cfg, host, L"", L""), L"--rdp-drive C,D,F,L")) return 16;
    host.rd.observe = true;
    const auto view = bldlive(cfg, host, L"", L"");
    if (!vldlive(host).empty() || !has(view, L"--observe") || has(view, L"--rdp-drive") ||
        has(view, L"--clipboard") || has(view, L"--rdp-microphone")) return 12;
    host.rd.pin = L"invalid";
    if (vldlive(host).empty()) return 13;
    std::wprintf(L"CLI self-test passed (adapters=%zu)\n", adps.size());
    return 0;
}

}  // namespace

// CLI 参数解析与业务分派入口。
int runcli(int argc, wchar_t** argv) {
    selectCliLanguage();
    if (argc < 2) {
        prtuse();
        return 2;
    }
    const std::wstring cmd = argv[1];
    if (cmd == L"--moon-probe" || cmd == L"--moon-list") {
        if (argc != 3 || trmstr(argv[2]).empty()) {
            printMoonLine(tr(L"需要一个主机地址，可带端口，例如 127.0.0.1:47989。",L"Enter a host address, optionally with a port, e.g. 127.0.0.1:47989."), true);
            return 2;
        }
        const bool probe = cmd == L"--moon-probe";
        const auto reply = probe ? moonProbe(argv[2]) : moonApps(argv[2]);
        if (!reply.ok) {
            printMoonLine(reply.message, true);
            return 1;
        }
        if (probe || reply.apps.empty()) printMoonLine(reply.message);
        else for (const auto& app : reply.apps) printMoonLine(app);
        return 0;
    }
    if (cmd == L"--self-test") return cliself();
    if (cmd == L"--list-adapters") {
        for (const auto& a : enumadp()) {
            std::wprintf(L"%d: %ls (0x%04x:0x%04x)\n", a.index, a.name.c_str(), a.vendor, a.device);
        }
        return 0;
    }
    if (cmd == L"--list-hosts") {
        AppCfg cfg;
        ldprfs(cfg);
        for (size_t i = 0; i < cfg.hosts.size(); ++i) {
            const auto& p = cfg.hosts[i];
            const std::wstring fp = fndfp(p.host, p.port);
            std::wprintf(L"[%zu] %ls (%ls:%d, user=%ls, fp=%ls)\n",
                         i, p.name.c_str(), p.host.c_str(), p.port, p.user.c_str(),
                         fp.empty() ? L"none" : fp.c_str());
        }
        return 0;
    }
    if (cmd == L"--show-config") {
        AppCfg cfg;
        ldprfs(cfg);
        fndbin(cfg);
        std::wprintf(L"rustexe=%ls\ndllpath=%ls\nadapter=%d\nsize=%dx%d\nretries=%d\n",
                     cfg.rustexe.c_str(), cfg.dllpath.c_str(),
                     cfg.adapter, cfg.width, cfg.height, cfg.retries);
        return 0;
    }
    if (cmd == L"--probe") {
        if (argc < 3) {
            printMoonLine(tr(L"缺少主机参数",L"Host argument is missing"),true);
            return 2;
        }
        AppCfg cfg;
        ldprfs(cfg);
        fndbin(cfg);
        if (cfg.rustexe.empty()) {
            printMoonLine(tr(L"未找到mirrorage.exe",L"mirrorage.exe not found"),true);
            return 1;
        }
        HostPrf p = defprf();
        p.host = argv[2];
        if (argc >= 4) p.port = std::stoi(argv[3]);
        std::wstring out;
        const bool ok = prbsync(cfg.rustexe, bldprb(p), out);
        std::wprintf(L"%ls\n", out.c_str());
        return ok ? 0 : 1;
    }
    prtuse();
    return 2;
}

}  // namespace mrg

// 命令行工具入口。
int wmain(int argc, wchar_t** argv) {
    return mrg::runcli(argc, argv);
}
