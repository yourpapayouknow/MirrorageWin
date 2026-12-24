#pragma once

#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif

// Windows 系统、凭据、通用对话框、DXGI 与桌面合成接口（cfg.cpp / bcknd.cpp / uiext.cpp / app.cpp）
#include <windows.h>
#include <commctrl.h>
#include <dwmapi.h>
#include <dxgi.h>
#include <mmdeviceapi.h>
#include <functiondiscoverykeys_devpkey.h>
#include <shobjidl.h>
#include <wincred.h>
#include <wrl/client.h>

// C++ 标准库（全模块通用）
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <cwchar>
#include <filesystem>
#include <fstream>
#include <limits>
#include <memory>
#include <map>
#include <mutex>
#include <sstream>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

// iwmeiUI 公共组件库、MingCute 矢量图标与 Rust 后端 C ABI 契约
#include "iwmeiui.h"
#include "mrg_rust_abi.h"
#include "icons.h"

// Core UI 内部绘制与窗口控制头（仅 uiext.cpp 启用）
#ifdef MRG_CORE_INTERNALS
#include "controls.h"
#include "display_list.h"
#include "draw_api_context.h"
#include "render_thread.h"
#include "theme.h"
#include "ui_context.h"
#include "ui_window.h"
#endif

#include "mrg_locale.h"

namespace mrg {

// 远端显示源：跟随Mac整个桌面 / 现有显示器 / 新建虚拟屏。
enum DisplaySrc { DISP_FOLLOW, DISP_ID, DISP_VIRT };

// 虚拟屏缩放倍率：0=0.5x 1=0.8x 2=1.0x 3=2x(HiDPI)。
enum VDsplScale { VSCL_HALF, VSCL_LOW, VSCL_ONE, VSCL_HIDPI };

// RDP 主机独立的会话偏好。
struct RdpOpts {
    int sizing = 0;  // 0=动态分辨率 1=等比适配 2=原像素
    int width = 1280;
    int height = 720;
    int winmode = 2;
    int maxfps = 0;
    int retries = 3;
    bool clipboard = true;
    bool observe = false;
    bool mic = false;
    bool tcp = false;
    bool capkeys = false;
    bool altswap = false;
    std::wstring display;
    std::wstring audio;
    std::wstring drive;
    std::wstring pin;
};

// 单独保存每个 Sunshine 主机的串流参数，不改写 AppleVNC 与 RDP 的偏好。
struct MoonOpts {
    std::wstring app = L"Desktop";
    int appId = 0; // Sunshine application ID; zero for imported name-only profiles.
    std::wstring mac;
    int output = 0;  // 0 Follow host, 1 virtual, 2 physical
    int physicalMode = 0; // 0 Follow host, 1 physical screens off, 2 privacy image
    std::wstring displayTarget;
    int width = 1920, height = 1080, fps = 60, bitrate = 20000;
    int codec = 0, decoder = 0, window = 1, audio = 0;
    bool hdr = false, yuv444 = false, vsync = true, hostAudio = false, stats = false;
    std::map<std::wstring, std::wstring> advanced;
};

// 单个主机的连接档案。
struct HostPrf {
    std::wstring name = L"我的Mac";
    std::wstring host;
    int port = 5900;
    std::wstring user;
    int sess = 0;       // 0=共享控制台 1=独立会话
    int bands = 0;      // 0=单条带 1=四条带
    int pxfmt = 0;      // 0=SDR420 1=444_8 2=444_10
    int qual = 0;       // 0=自适应 1=无损 2=高 3=中 4=低
    bool hdr = false;
    bool fullrng = false;
    bool nomedia = false;
    bool observe = false;
    bool clipbrd = true;
    bool curtain = false;
    bool appldrp = false;
    bool trustnw = false;
    bool alwunv = false;
    bool automin = true;
    int dispsrc = DISP_FOLLOW;
    int vscale = VSCL_ONE;
    int maxfps = 0;
    int vmode = 0;      // 0=自动 1=远程自适应 2=近场高码率
    int maxbr = 0;      // 0=默认 1=10 2=15 3=20 4=30 5=40 Mbps
    std::wstring virtsz;
    std::wstring dispid;
    std::wstring encscale = L"1.0";
    std::wstring drppath;
    std::wstring macsrc;
    std::wstring locdir;
    bool rdp = false;
    RdpOpts rd;
    bool moon = false;
    MoonOpts ml;
};

// 快捷启动场景预设
struct QuickPrf {
    std::wstring name;
    int qual = 0;
    int sess = 0;
    int bands = 0;
    bool hdr = false;
    bool curtain = false;
    bool observe = false;
};

// 全局应用配置
struct AppCfg {
    int language=0;    // 0=系统，1=简体中文，2=English
    int startupPage = 0;  // 0=上次主机，1=全部主机，2=临时直连
    bool restoreMainWindow = false;
    int mainWidth = 920, mainHeight = 680;
    bool mainMaximized = false;
    int hostPollSeconds = -1;  // -1=保留原 Sunshine 60 秒轮询，0=关闭，正数=全主机
    int adapter = 0;
    int width = 1280;
    int height = 720;
    int retries = 0;
    int selidx = 0;
    int winmode = 2;    // 0=无边框窗口 1=强制全屏 2=窗口化
    int curmode = 0;    // 0=远程 1=本地
    bool capkeys = false;
    bool altswap = false;
    int curstyl = 0;    // 0=Mac传来的光标 1=主题 2=Windows系统光标
    bool syncvideo = false;
    bool perfovl = false;
    std::wstring curtheme;
    std::wstring auddev;
    std::wstring rustexe;
    std::wstring dllpath;
    std::wstring offln;
    std::vector<HostPrf> hosts;
    std::vector<QuickPrf> quicks;
};

// 已知主机指纹条目
struct HostFp {
    std::wstring key;
    std::wstring hex;
};

// DXGI 显卡适配器信息
struct AdpInfo {
    int index = 0;
    std::wstring name;
    uint32_t vendor = 0;
    uint32_t device = 0;
};

// Windows 音频输出设备。
struct AudDev {
    std::wstring id;
    std::wstring name;
};

// 异步窗口消息编号
constexpr UINT kMsgPrbDone = WM_APP + 210;
constexpr UINT kMsgSesLog = WM_APP + 211;
constexpr UINT kMsgSesFpr = WM_APP + 212;
constexpr UINT kMsgSesEnd = WM_APP + 213;
constexpr UINT kMsgHostProbe = WM_APP + 214;

// 异步探测与会话回传载荷
struct AsyncMsg {
    int code = 0;
    bool ok = false;
    std::wstring text;
    std::wstring mac{};
};

// 运行中后端进程上下文
struct SessCtx {
    std::mutex mtx;
    HANDLE hproc = nullptr;
    DWORD pid = 0;
    HANDLE hstdin = nullptr;
    std::thread reader;
    std::atomic<bool> running{false};
    std::atomic<bool> stopping{false};
    std::atomic<bool> connecting{false};
    bool isdnld = false;
    bool moonSession = false;
    std::atomic<uint64_t> moonCounters[5]{}; // decoded, presented, audio packets/frames, sent input
};

// cfg.cpp：字符串编解码、Rust 配置同步、主机档案、指纹与凭据管理
std::wstring utftow(const std::string& utf8);
std::string wtoutf(const std::wstring& wide);
std::wstring trmstr(const std::wstring& text);
std::filesystem::path appdir();
HostPrf defprf();
void ldcfg(AppCfg& cfg);
bool svcfg(const AppCfg& cfg);
void ldprfs(AppCfg& cfg);
bool svprfs(const AppCfg& cfg);
std::vector<HostFp> ldhosts();
bool svhost(const std::wstring& host, int port, const std::wstring& hex);
bool rmhost(const std::wstring& host, int port);
std::wstring fndfp(const std::wstring& host, int port);
bool credhas(const std::wstring& host, int port);
bool credsv(const std::wstring& host, int port, const std::wstring& pass);
bool creddel(const std::wstring& host, int port);

// bcknd.cpp：DXGI 枚举、二进制定位、命令构造、异步探测、进程启动与文件选择器
std::vector<AdpInfo> enumadp();
std::vector<AudDev> enumaud();
void fndbin(AppCfg& cfg);
const wchar_t* curarg(const AppCfg& cfg);
std::wstring vldlive(const HostPrf& prf);
std::wstring bldprb(const HostPrf& prf);
std::wstring bldlive(const AppCfg& cfg, const HostPrf& prf, const std::wstring& pass,
                     const std::wstring& fp, bool savepass = false);
std::wstring blddnld(const AppCfg& cfg, const HostPrf& prf, const std::wstring& pass, const std::wstring& fp);
std::wstring bldoff(const AppCfg& cfg, const std::wstring& file);
std::wstring bldcurimp(const std::wstring& src, const std::wstring& dst);
bool prbsync(const std::wstring& exe, const std::wstring& args, std::wstring& out, bool rdp = false);
void runprb(const std::wstring& exe, const std::wstring& args, HWND hwnd, bool rdp = false);
bool lchproc(SessCtx& ctx, const std::wstring& exe, const std::wstring& args, HWND hwnd, bool isdnld, bool rdp = false, bool moon = false);
bool sndans(SessCtx& ctx, bool accept);
void stpproc(SessCtx& ctx);
bool moonRequestDisconnect(SessCtx& ctx);
bool opnssh(const HostPrf& prf);
std::wstring brwsdlg(HWND owner, bool folder, const wchar_t* title);

// uiext.cpp：桌面挂接、Acrylic 亚克力背景、显存裁剪与 1:1 玻璃扩展控件
namespace pal {
inline constexpr auto primary = iwmeiui::palette::rgb(0xFB923C);
inline constexpr auto orangeHi = iwmeiui::palette::rgb(0xFDBA74);
inline constexpr auto orangeInk = iwmeiui::palette::rgb(0xC2410C);
inline constexpr auto orangeMist = iwmeiui::palette::rgb(0x431D0D);
inline constexpr auto night = iwmeiui::palette::rgb(0x141313);
inline constexpr auto ink = iwmeiui::palette::rgb(0x1C1917);
inline constexpr auto surface = iwmeiui::palette::rgb(0x242120);
inline constexpr auto elev = iwmeiui::palette::rgb(0x2E2925);
inline constexpr auto well = iwmeiui::palette::rgb(0x171514);
inline constexpr auto line = iwmeiui::palette::rgb(0x3B332E);
inline constexpr auto rim = iwmeiui::palette::rgb(0x685950);
inline constexpr auto txtPri = iwmeiui::palette::rgb(0xF5F7FA);
inline constexpr auto txtSec = iwmeiui::palette::rgb(0xA8A29E);
inline constexpr auto success = iwmeiui::palette::rgb(0x22C55E);
inline constexpr auto successMist = iwmeiui::palette::rgb(0x123824);
inline constexpr auto error = iwmeiui::palette::rgb(0xF87171);
inline constexpr auto errorMist = iwmeiui::palette::rgb(0x451418);
}  // namespace pal

void atcdsk();
void aplacr(HWND hwnd, bool enabled);
void setcomp(UiWindow win);
bool regwalls();
void settabnav(UiWindow win);
void trmbg(UiWindow win, bool trimws);
bool hndtch(UiWindow win, HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, LRESULT& out);
float scrltst(UiWindow win, float dx, float dy, float deltaDip);
UiWidget mktitle(const wchar_t* appname);
UiWidget mkpane();
UiWidget mkhbox(float gap = 8.0f);
UiWidget crdgls(bool elevated = false);
UiWidget setrow(const char* svg, const wchar_t* title, UiWidget ctrl, const wchar_t* tip, UiColor badgebg = {}, UiWidget leading = 0);
UiWidget navgrp(const char* svg, const wchar_t* title, bool expanded);
void navgrpset(UiWidget hdr, bool expanded);
UiWidget navitem(const char* svg, const wchar_t* title, bool hasdot, int state, bool sel);
void navsel(UiWidget row, bool sel, int state);
UiWidget sttspill(const wchar_t* text, int level);
void pillupd(UiWidget pill, const wchar_t* text, int level);
UiWidget mkhero(UiWidget& cta);
UiWidget moonPoster(const std::wstring& title,const std::wstring& path,bool running,HWND hwnd);
#ifdef MRG_CORE_INTERNALS
bool drawAppIcon(ui::Renderer& renderer,const D2D1_RECT_F& dest);
#endif
bool moonPosterHasArt(UiWidget poster);
void moonPosterSetRunning(UiWidget poster,bool running);
bool testMoonPosterResources();
void herowall(UiWidget hero, int protocol);
UiWidget mktools();
UiWidget mktlbtn(const char* svg, const wchar_t* text, const wchar_t* tip);
UiWidget mkdash(UiWidget& inner, UiWidget& addbtn);
UiWidget mksubtab(const wchar_t* text, bool active);
void subsel(UiWidget tab, bool active);
UiWidget icoact(const char* svg, const wchar_t* tip, bool accent = false);
UiWidget bttn(const wchar_t* text, bool primary);
UiWidget txtin(const wchar_t* placeholder);
UiWidget pswdin(const wchar_t* placeholder);
UiWidget txtarea(const wchar_t* placeholder, bool readonly);
UiWidget cmbbx(const wchar_t* const* items, int count);
void cmbitms(UiWidget box, const std::vector<std::wstring>& items, int sel);
UiWidget tgglw(const wchar_t* text);
UiWidget prgss();
UiWidget scrlv();
UiWidget moonGalleryScroll();
UiWidget lbl(UiWidget parent, const wchar_t* text, float size, UiColor color, bool bold = false);
UiWidget lblmono(UiWidget parent, const wchar_t* text, float size, UiColor color);
void mnlbltxt(UiWidget label, const std::wstring& text);
UiWidget wellbox(const wchar_t* text);
void welltxt(UiWidget box, const std::wstring& text);
UiWidget qcktile(const char* svg, const wchar_t* title, const wchar_t* tip, UiWidget& rmbtn);

// app.cpp & cli：主桌面界面与命令行入口
int runapp(const wchar_t* args);
int runcli(int argc, wchar_t** argv);

}  // namespace mrg
