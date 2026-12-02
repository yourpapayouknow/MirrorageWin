#include "head.h"

namespace mrg {
namespace {

constexpr const wchar_t* kSessOpts[] = {L"共享控制台", L"独立会话"};
constexpr const wchar_t* kChanOpts[] = {L"高清媒体流", L"标准画面"};
constexpr const wchar_t* kBandOpts[] = {L"单条带", L"四并行条带"};
constexpr const wchar_t* kFmtOpts[] = {L"SDR 4:2:0 8bit", L"4:4:4 8bit", L"4:4:4 10bit", L"HDR 4:4:4 10bit"};
constexpr const wchar_t* kQualOpts[] = {L"自适应", L"无损画质", L"高画质", L"中画质", L"低画质"};
constexpr const wchar_t* kWinModeOpts[] = {L"无边框窗口", L"独占全屏", L"窗口化"};
constexpr const wchar_t* kCurModeOpts[] = {L"随视频", L"本机绘制"};
constexpr const wchar_t* kCurStyleOpts[] = {L"跟随Mac", L"内置主题", L"系统光标"};
constexpr const wchar_t* kDispSrcOpts[] = {L"跟随Mac", L"现有显示器", L"新建虚拟屏"};
constexpr const wchar_t* kVscaleOpts[] = {L"0.5x（省带宽）", L"0.8x（均衡）", L"1.0x（清晰）", L"2x（HiDPI）"};
constexpr const wchar_t* kFpsOpts[] = {L"自动", L"30fps", L"60fps"};
constexpr const wchar_t* kVmodeOpts[] = {L"自动", L"远程自适应", L"近场高码率"};
constexpr const wchar_t* kMaxBrOpts[] = {L"默认", L"10Mbps", L"15Mbps", L"20Mbps", L"30Mbps", L"40Mbps"};
constexpr const wchar_t* kProtocol[] = {L"AppleVNC", L"RDP"};
constexpr const wchar_t* kRdpSizing[] = {L"动态分辨率", L"等比适配", L"原始大小（可滚动）"};
enum SetTab { SET_DISP, SET_INTER, SET_AUDIO, SET_XFER, SET_SEC, SET_RDP, SET_LOG, SET_COUNT };
constexpr const wchar_t* kSetTabs[SET_COUNT] = {L"显示", L"交互", L"音频", L"文件", L"安全", L"RDP", L"诊断"};

enum PageId {
    PAGE_HOME = 0,
    PAGE_ALL = 1,
    PAGE_QUICK = 2,
    PAGE_TRUST = 3,
    PAGE_SET = 4,
    PAGE_EDIT = 5,
    PAGE_XFER = 6,
};

struct AppSt {
    UiWindow win = 0;
    UiWidget root = 0;
    UiWidget chrome = 0;
    UiWidget pane = 0;
    UiWidget pages[7]{};
    int curpage = -1;
    int cursub = 0;

    // 标题栏快捷按键
    UiWidget tbPrb = 0;
    UiWidget tbLog = 0;
    UiWidget tbTrst = 0;
    UiWidget tbSet = 0;

    // 左侧导航区
    UiWidget grpHst = 0;
    UiWidget hstbox = 0;
    bool hstOpen = true;
    std::vector<UiWidget> hstrows;
    UiWidget navAll = 0;
    UiWidget grpQck = 0;
    UiWidget qcknav = 0;
    bool qckOpen = true;
    UiWidget navQuick = 0;
    UiWidget navTrust = 0;
    UiWidget navSet = 0;

    // 主机首页（PAGE_HOME）
    UiWidget hmTitle = 0;
    UiWidget hmMore = 0;
    UiWidget hero = 0;
    UiWidget bconn = 0;
    UiWidget tDnld = 0;
    UiWidget tPrb = 0;
    UiWidget tTerm = 0;
    UiWidget tEdit = 0;
    UiWidget tMore = 0;
    UiWidget qckinner = 0;
    UiWidget qcksec = 0;
    UiWidget qckadd = 0;
    std::vector<UiWidget> qcktiles;
    std::vector<UiWidget> qckrms;

    // 全部主机（PAGE_ALL）
    UiWidget allCnt = 0;
    UiWidget badd = 0;
    UiWidget allbox = 0;
    std::vector<UiWidget> allrows;
    std::vector<std::unique_ptr<size_t>> allrowidx;

    // 快速直连（PAGE_QUICK）
    UiWidget qEngine = 0;
    UiWidget qAdp = 0;
    UiWidget prbst = 0;
    UiWidget bprb = 0;
    UiWidget qhost = 0;
    UiWidget qproto = 0;
    UiWidget qpin = 0;
    UiWidget qpinrow = 0;
    UiWidget qport = 0;
    UiWidget quser = 0;
    UiWidget qpass = 0;
    UiWidget qSave = 0;
    UiWidget qGo = 0;

    // 信任主机（PAGE_TRUST）
    UiWidget wlsaf = 0;
    UiWidget bclrcrd = 0;
    UiWidget fpbox = 0;
    std::vector<UiWidget> fprows;

    // 设置子页（PAGE_SET）
    UiWidget setTabs[SET_COUNT]{};
    UiWidget setPages[SET_COUNT]{};
    UiWidget sethost = 0;
    UiWidget settitle = 0;
    struct {
        UiWidget sizing = 0, display = 0, width = 0, height = 0, window = 0, fps = 0;
        UiWidget rsz = 0;
        UiWidget retries = 0, tcp = 0, clipboard = 0, observe = 0, mic = 0, audio = 0;
        UiWidget drive = 0, browse = 0, pin = 0, capture = 0, swap = 0;
    } rd;
    UiWidget cmwinm = 0;
    UiWidget cmadp = 0;
    UiWidget cmqual = 0;
    UiWidget cmchan = 0;
    UiWidget cmband = 0;
    UiWidget cmfmt = 0;
    UiWidget cmvmode = 0;
    UiWidget cmmaxbr = 0;
    UiWidget cmsess = 0;
    UiWidget cmdsrc = 0;
    UiWidget cmvsc = 0;
    UiWidget rvsc = 0;
    UiWidget cmfps = 0;
    UiWidget indisp = 0;
    UiWidget rdisp = 0;
    UiWidget rsz = 0;
    UiWidget rfps = 0;
    UiWidget inw = 0;
    UiWidget inh = 0;
    UiWidget tgfull = 0;

    UiWidget cmcurm = 0;
    UiWidget tgcapkey = 0;
    UiWidget tgaltswp = 0;
    UiWidget cmcurst = 0;
    UiWidget incthm = 0;
    UiWidget bcthm = 0;
    UiWidget bcurimp = 0;
    UiWidget cmaud = 0;
    UiWidget tgsyncv = 0;
    UiWidget tgperf = 0;

    UiWidget tgmin = 0;
    UiWidget tgclip = 0;
    UiWidget tgobs = 0;
    UiWidget tgcurt = 0;
    UiWidget tgdrop = 0;
    UiWidget inldir = 0;
    UiWidget bdir = 0;
    UiWidget inexe = 0;
    UiWidget bexe = 0;
    UiWidget indll = 0;
    UiWidget bdll = 0;

    UiWidget tgtrust = 0;
    UiWidget tgalw = 0;
    UiWidget inret = 0;
    UiWidget indrpd = 0;
    UiWidget inoff = 0;
    UiWidget boff = 0;
    UiWidget btestoff = 0;

    UiWidget bclrlog = 0;
    UiWidget bcpylog = 0;
    UiWidget talog = 0;

    // 编辑主机（PAGE_EDIT）
    UiWidget beditBack = 0;
    UiWidget beditSav = 0;
    UiWidget inname = 0;
    UiWidget inhost = 0;
    UiWidget inproto = 0;
    UiWidget inport = 0;
    UiWidget inuser = 0;
    UiWidget inpass = 0;
    UiWidget tgcred = 0;

    // 文件传输（PAGE_XFER）
    UiWidget bxferBack = 0;
    UiWidget inmsrc = 0;
    UiWidget inldir2 = 0;
    UiWidget bdir2 = 0;
    UiWidget pbdnl = 0;
    UiWidget lbldnl = 0;
    UiWidget bdnl = 0;

    AppCfg cfg;
    std::vector<AdpInfo> adps;
    std::vector<AudDev> auds;
    SessCtx sess;
    bool probing = false;
    bool probeRdp = false;
    // 标题栏探测：成功后按快照自动进入桌面。
    HostPrf probePrf;
    bool probeHold = false;
    // 各主机在线态（0 未知 / 1 在线 / 2 离线）与最近探测时间。
    std::vector<int> hostOnline;
    std::vector<ULONGLONG> hostProbeAt;
    std::wstring seshost;
    int sesport = 0;
    bool sesRdp = false;
    bool sesAutoMin = false;
    std::wstring sesStage;
    bool loading = false;
    std::vector<std::wstring> logs;
};

// 读取单行输入并裁剪空白。
std::wstring getin(UiWidget w) {
    const wchar_t* s = ui_text_input_get_text(w);
    return s ? trmstr(s) : std::wstring{};
}

// 解析正整数区间输入。
int getint(UiWidget w, int fb, int lo, int hi) {
    const std::wstring s = getin(w);
    if (s.empty()) return fb;
    try {
        size_t pos = 0;
        const int v = std::stoi(s, &pos);
        if (pos == s.size() && v >= lo && v <= hi) return v;
    } catch (...) {}
    return fb;
}

// 取得当前选中主机档案引用。
HostPrf& curprf(AppSt& st) {
    if (st.cfg.hosts.empty()) st.cfg.hosts.push_back(defprf());
    if (st.cfg.selidx < 0 || st.cfg.selidx >= static_cast<int>(st.cfg.hosts.size())) {
        st.cfg.selidx = 0;
    }
    return st.cfg.hosts[static_cast<size_t>(st.cfg.selidx)];
}

// 拷贝系统文本到剪贴板。
void cpytxt(HWND owner, const std::wstring& txt) {
    if (txt.empty() || !OpenClipboard(owner)) return;
    EmptyClipboard();
    const size_t bytes = (txt.size() + 1) * sizeof(wchar_t);
    if (HGLOBAL hg = GlobalAlloc(GMEM_MOVEABLE, bytes)) {
        if (void* ptr = GlobalLock(hg)) {
            memcpy(ptr, txt.c_str(), bytes);
            GlobalUnlock(hg);
            SetClipboardData(CF_UNICODETEXT, hg);
        } else {
            GlobalFree(hg);
        }
    }
    CloseClipboard();
}

// 追加日志并同步至日志视口。
void addlog(AppSt& st, const std::wstring& line) {
    if (line.empty()) return;
    st.logs.push_back(line);
    if (st.logs.size() > 120) st.logs.erase(st.logs.begin());
    std::wstring joined;
    for (size_t i = 0; i < st.logs.size(); ++i) {
        if (i > 0) joined.push_back(L'\n');
        joined += st.logs[i];
    }
    if (st.talog) ui_text_area_set_text(st.talog, joined.c_str());
}

void rbdhsts(AppSt& st);
void rbdfps(AppSt& st);
void rbdqck(AppSt& st);
void swpage(AppSt& st, int page);
void swsub(AppSt& st, int sub);
bool svall(AppSt& st, bool savecred);
void strtjob(AppSt& st, int kind, const QuickPrf* qck, const HostPrf* direct = nullptr,
             const std::wstring& directpass = {});
void trgprb(AppSt& st, const HostPrf* direct = nullptr, bool hold = false);
void trgprbhost(AppSt& st, size_t idx);

// 读取主机在线态，会话中的主机视为在线。
int hoststate(const AppSt& st, size_t idx) {
    if (st.sess.running.load() && static_cast<int>(idx) == st.cfg.selidx) return 1;
    return idx < st.hostOnline.size() ? st.hostOnline[idx] : 0;
}

// 对齐在线态向量长度。
void sizests(AppSt& st) {
    st.hostOnline.resize(st.cfg.hosts.size(), 0);
    st.hostProbeAt.resize(st.cfg.hosts.size(), 0);
}

// 刷新主机标题、桌面入口和各页概览指标。
void updsum(AppSt& st) {
    const auto& p = curprf(st);
    const bool hascred = credhas(p.host, p.port);

    if (st.hmTitle) ui_label_set_text(st.hmTitle, p.name.c_str());
    if (st.hero) herowall(st.hero, p.rdp);
    if (st.settitle) ui_label_set_text(st.settitle, p.rdp ? L"RDP设置" : L"AppleVNC设置");
    if (st.sethost) ui_label_set_text(st.sethost, (L"当前主机 · " + p.name).c_str());
    if (st.bconn) {
        const wchar_t* btnTxt = L"进入桌面";
        if (st.sess.running.load()) {
            btnTxt = st.sess.connecting.load() && !st.sesStage.empty() ? st.sesStage.c_str() : L"停止会话";
        }
        ui_label_set_text(st.bconn, btnTxt);
    }

    const std::wstring eng = st.sess.running.load() && st.sess.connecting.load() && !st.sesStage.empty()
                                 ? st.sesStage
                                 : (st.cfg.rustexe.empty() ? L"后端未定位" : L"后端就绪");
    welltxt(st.qEngine, eng);
    const auto adp = std::find_if(st.adps.begin(), st.adps.end(), [&](const AdpInfo& a) { return a.index == st.cfg.adapter; });
    const std::wstring adpn = adp != st.adps.end() ? adp->name : L"默认DXGI适配器";
    welltxt(st.qAdp, adpn);

    const std::wstring csum = (hascred ? L"已存凭据 · " : L"未存凭据 · ") + p.host + L":" + std::to_wstring(p.port);
    welltxt(st.wlsaf, csum);

    navsel(st.navAll, st.curpage == PAGE_ALL, 0);
    navsel(st.navQuick, st.curpage == PAGE_QUICK, 0);
    navsel(st.navTrust, st.curpage == PAGE_TRUST, 0);
    navsel(st.navSet, st.curpage == PAGE_SET, 0);
    for (size_t i = 0; i < st.hstrows.size() && i < st.cfg.hosts.size(); ++i) {
        navsel(st.hstrows[i], st.curpage == PAGE_HOME && static_cast<int>(i) == st.cfg.selidx,
               hoststate(st, i));
    }
}

// 只启用与当前会话模式匹配的选项。
void setdeps(AppSt& st, const HostPrf& p) {
    const bool media = !p.nomedia;
    const bool capture = media && st.cfg.winmode != 2 && !p.observe;
    const bool local = st.cfg.curmode == 1;
    const auto enable = [](UiWidget w, bool on) {
        ui_widget_set_enabled(w, on);
        ui_widget_set_opacity(w, on ? 1.0f : 0.56f);
    };
    for (const auto w : {st.cmwinm, st.cmadp, st.cmband, st.cmfmt, st.cmvmode, st.cmmaxbr, st.tgfull, st.cmaud, st.tgsyncv})
        enable(w, media);
    enable(st.cmqual, !media);
    // 显示源决定出现哪些字段：现有显示器只看ID，虚拟屏看窗口尺寸与倍率。
    const bool virt = p.dispsrc == DISP_VIRT;
    ui_widget_set_visible(st.rvsc, virt);
    ui_widget_set_visible(st.rsz, virt);
    enable(st.cmvsc, virt);
    enable(st.indisp, p.dispsrc == DISP_ID);
    enable(st.cmfps, media && virt);
    ui_widget_set_visible(st.rdisp, p.dispsrc == DISP_ID);
    ui_widget_set_visible(st.rfps, media && virt);
    enable(st.cmcurst, local);
    enable(st.incthm, local && st.cfg.curstyl == 1);
    enable(st.bcthm, local && st.cfg.curstyl == 1);
    enable(st.tgcapkey, capture);
    enable(st.tgaltswp, capture && st.cfg.capkeys);
    enable(st.tgdrop, !p.observe);
    enable(st.indrpd, !p.observe && !p.appldrp);
    for (const auto w : {st.rd.clipboard, st.rd.mic, st.rd.drive, st.rd.browse}) enable(w, !p.rd.observe);
    enable(st.rd.capture, !p.rd.observe && p.rd.winmode != 2);
    enable(st.rd.swap, !p.rd.observe && p.rd.winmode != 2 && p.rd.capkeys);
    // 动态分辨率由窗口决定远端尺寸，固定分辨率与窗口尺寸不再生效。
    const bool rdFixed = p.rd.sizing != 0;
    enable(st.rd.display, rdFixed);
    enable(st.rd.width, rdFixed);
    enable(st.rd.height, rdFixed);
    if (st.tTerm) ui_widget_set_enabled(st.tTerm, !p.rdp);
    if (st.tTerm) ui_widget_set_opacity(st.tTerm, p.rdp ? 0.42f : 1.0f);
    if (st.qcksec) ui_widget_set_visible(st.qcksec, !p.rdp);
}

// 从界面控件回写当前档案与全局配置。
void pullfrm(AppSt& st) {
    if (st.loading) return;
    auto& p = curprf(st);

    if (const auto s = getin(st.inname); !s.empty()) p.name = s;
    const auto host = getin(st.inhost);
    const bool rdp = ui_combobox_get_selected(st.inproto) == 1;
    const int port = getint(st.inport, p.port, 1, 65535);
    const bool endpointChanged = p.host != host || p.port != port || p.rdp != rdp;
    p.host = host;
    p.rdp = rdp;
    p.port = port;
    p.user = getin(st.inuser);
    if (endpointChanged) {
        p.rd.pin.clear();
        ui_text_input_set_text(st.rd.pin, L"");
    }
    p.dispid = getin(st.indisp);

    auto rdsel = [](UiWidget cm, int lo, int hi, int cur) {
        const int idx = ui_combobox_get_selected(cm);
        return (idx >= lo && idx <= hi) ? idx : cur;
    };
    st.cfg.winmode = rdsel(st.cmwinm, 0, 2, st.cfg.winmode);
    const int adp = rdsel(st.cmadp, 0, static_cast<int>(st.adps.size()) - 1, -1);
    if (adp >= 0) st.cfg.adapter = st.adps[static_cast<size_t>(adp)].index;
    p.qual = std::max(0, ui_combobox_get_selected(st.cmqual));
    p.nomedia = ui_combobox_get_selected(st.cmchan) == 1;
    p.bands = ui_combobox_get_selected(st.cmband) == 1 ? 1 : 0;
    // 下标 3 为 HDR 4:4:4 10bit，存储为 pxfmt=2 且 hdr=true。
    const int fmt = std::clamp(ui_combobox_get_selected(st.cmfmt), 0, 3);
    p.pxfmt = fmt == 3 ? 2 : fmt;
    p.sess = std::max(0, ui_combobox_get_selected(st.cmsess));
    p.dispsrc = rdsel(st.cmdsrc, DISP_FOLLOW, DISP_VIRT, p.dispsrc);
    p.vscale = rdsel(st.cmvsc, VSCL_HALF, VSCL_HIDPI, p.vscale);
    const int fps = rdsel(st.cmfps, 0, 2, 0);
    p.maxfps = fps * 30;
    st.cfg.width = getint(st.inw, st.cfg.width, 320, 7680);
    st.cfg.height = getint(st.inh, st.cfg.height, 240, 4320);
    p.hdr = fmt == 3;
    p.vmode = rdsel(st.cmvmode, 0, 2, p.vmode);
    p.maxbr = rdsel(st.cmmaxbr, 0, 5, p.maxbr);
    p.fullrng = ui_toggle_get_on(st.tgfull) != 0;

    st.cfg.curmode = rdsel(st.cmcurm, 0, 1, st.cfg.curmode);
    st.cfg.capkeys = ui_toggle_get_on(st.tgcapkey) != 0;
    st.cfg.altswap = ui_toggle_get_on(st.tgaltswp) != 0;
    st.cfg.curstyl = rdsel(st.cmcurst, 0, 2, st.cfg.curstyl);
    st.cfg.curtheme = getin(st.incthm);
    st.cfg.syncvideo = ui_toggle_get_on(st.tgsyncv) != 0;
    st.cfg.perfovl = ui_toggle_get_on(st.tgperf) != 0;
    const int aud = ui_combobox_get_selected(st.cmaud);
    if (aud == 0) st.cfg.auddev.clear();
    else if (aud > 0 && static_cast<size_t>(aud) <= st.auds.size()) {
        st.cfg.auddev = st.auds[static_cast<size_t>(aud - 1)].id;
    }

    p.automin = ui_toggle_get_on(st.tgmin) != 0;
    p.clipbrd = ui_toggle_get_on(st.tgclip) != 0;
    p.observe = ui_toggle_get_on(st.tgobs) != 0;
    p.curtain = ui_toggle_get_on(st.tgcurt) != 0;
    p.appldrp = ui_toggle_get_on(st.tgdrop) != 0;
    // 传输页打开时以传输页目录为准，避免被设置页旧值覆盖。
    const std::wstring dir2 = getin(st.inldir2);
    p.locdir = (st.curpage == PAGE_XFER && !dir2.empty()) ? dir2 : getin(st.inldir);
    st.cfg.rustexe = getin(st.inexe);
    st.cfg.dllpath = getin(st.indll);

    p.trustnw = ui_toggle_get_on(st.tgtrust) != 0;
    p.alwunv = ui_toggle_get_on(st.tgalw) != 0;
    st.cfg.retries = getint(st.inret, st.cfg.retries, 0, 20);
    p.drppath = getin(st.indrpd);
    st.cfg.offln = getin(st.inoff);

    auto& r = p.rd;
    r.sizing = rdsel(st.rd.sizing, 0, 2, r.sizing);
    r.display = getin(st.rd.display);
    r.width = getint(st.rd.width, r.width, 200, 8192);
    r.height = getint(st.rd.height, r.height, 200, 8192);
    r.winmode = rdsel(st.rd.window, 0, 2, r.winmode);
    r.maxfps = 30 * rdsel(st.rd.fps, 0, 2, 0);
    r.retries = getint(st.rd.retries, r.retries, 0, 20);
    r.clipboard = ui_toggle_get_on(st.rd.clipboard) != 0;
    r.observe = ui_toggle_get_on(st.rd.observe) != 0;
    r.mic = ui_toggle_get_on(st.rd.mic) != 0;
    r.tcp = ui_toggle_get_on(st.rd.tcp) != 0;
    r.capkeys = ui_toggle_get_on(st.rd.capture) != 0;
    r.altswap = ui_toggle_get_on(st.rd.swap) != 0;
    r.drive = getin(st.rd.drive);
    r.pin = getin(st.rd.pin);
    const int rAudio = ui_combobox_get_selected(st.rd.audio);
    if (rAudio == 0) r.audio.clear();
    else if (rAudio > 0 && static_cast<size_t>(rAudio) <= st.auds.size())
        r.audio = st.auds[static_cast<size_t>(rAudio - 1)].id;
}

// 把内存配置同步至所有页与表单控件。
void pushfrm(AppSt& st) {
    st.loading = true;
    const auto& p = curprf(st);

    ui_text_input_set_text(st.inname, p.name.c_str());
    ui_text_input_set_text(st.inhost, p.host.c_str());
    ui_combobox_set_selected(st.inproto, p.rdp ? 1 : 0);
    ui_text_input_set_text(st.inport, std::to_wstring(p.port).c_str());
    ui_text_input_set_text(st.inuser, p.user.c_str());
    ui_text_input_set_text(st.inpass, L"");
    ui_toggle_set_on_immediate(st.tgcred, credhas(p.host, p.port) ? 1 : 0);
    ui_text_input_set_text(st.indisp, p.dispid.c_str());

    ui_text_input_set_text(st.qhost, p.host.c_str());
    ui_combobox_set_selected(st.qproto, p.rdp ? 1 : 0);
    ui_widget_set_visible(st.qpinrow, p.rdp);
    ui_text_input_set_text(st.qpin, L"");
    ui_text_input_set_text(st.qport, std::to_wstring(p.port).c_str());
    ui_text_input_set_text(st.quser, p.user.c_str());
    ui_text_input_set_text(st.qpass, L"");

    const auto adp = std::find_if(st.adps.begin(), st.adps.end(), [&](const AdpInfo& a) { return a.index == st.cfg.adapter; });
    const int adpIdx = adp == st.adps.end() ? 0 : static_cast<int>(adp - st.adps.begin());
    ui_combobox_set_selected(st.cmwinm, st.cfg.winmode);
    ui_combobox_set_selected(st.cmadp, adpIdx);
    ui_combobox_set_selected(st.cmqual, p.qual);
    ui_combobox_set_selected(st.cmchan, p.nomedia ? 1 : 0);
    ui_combobox_set_selected(st.cmband, p.bands == 1 ? 1 : 0);
    ui_combobox_set_selected(st.cmfmt, p.hdr && p.pxfmt == 2 ? 3 : std::clamp(p.pxfmt, 0, 2));
    ui_combobox_set_selected(st.cmvmode, std::clamp(p.vmode, 0, 2));
    ui_combobox_set_selected(st.cmmaxbr, std::clamp(p.maxbr, 0, 5));
    ui_combobox_set_selected(st.cmsess, p.sess);
    ui_combobox_set_selected(st.cmdsrc, p.dispsrc);
    ui_combobox_set_selected(st.cmvsc, std::clamp(p.vscale, static_cast<int>(VSCL_HALF), static_cast<int>(VSCL_HIDPI)));
    ui_combobox_set_selected(st.cmfps, p.maxfps == 30 ? 1 : p.maxfps == 60 ? 2 : 0);
    ui_text_input_set_text(st.inw, std::to_wstring(st.cfg.width).c_str());
    ui_text_input_set_text(st.inh, std::to_wstring(st.cfg.height).c_str());
    ui_toggle_set_on_immediate(st.tgfull, p.fullrng ? 1 : 0);

    ui_combobox_set_selected(st.cmcurm, st.cfg.curmode);
    ui_toggle_set_on_immediate(st.tgcapkey, st.cfg.capkeys ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgaltswp, st.cfg.altswap ? 1 : 0);
    ui_combobox_set_selected(st.cmcurst, st.cfg.curstyl);
    ui_text_input_set_text(st.incthm, st.cfg.curtheme.c_str());
    const auto aud = std::find_if(st.auds.begin(), st.auds.end(), [&](const AudDev& a) { return a.id == st.cfg.auddev; });
    ui_combobox_set_selected(st.cmaud, aud == st.auds.end() ? 0 : static_cast<int>(aud - st.auds.begin()) + 1);
    ui_toggle_set_on_immediate(st.tgsyncv, st.cfg.syncvideo ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgperf, st.cfg.perfovl ? 1 : 0);

    ui_toggle_set_on_immediate(st.tgmin, p.automin ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgclip, p.clipbrd ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgobs, p.observe ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgcurt, p.curtain ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgdrop, p.appldrp ? 1 : 0);
    ui_text_input_set_text(st.inldir, p.locdir.c_str());
    ui_text_input_set_text(st.inldir2, p.locdir.c_str());
    ui_text_input_set_text(st.inmsrc, p.macsrc.c_str());
    ui_text_input_set_text(st.inexe, st.cfg.rustexe.c_str());
    ui_text_input_set_text(st.indll, st.cfg.dllpath.c_str());

    ui_toggle_set_on_immediate(st.tgtrust, p.trustnw ? 1 : 0);
    ui_toggle_set_on_immediate(st.tgalw, p.alwunv ? 1 : 0);
    ui_text_input_set_text(st.inret, std::to_wstring(st.cfg.retries).c_str());
    ui_text_input_set_text(st.indrpd, p.drppath.c_str());
    ui_text_input_set_text(st.inoff, st.cfg.offln.c_str());

    const auto& r = p.rd;
    ui_combobox_set_selected(st.rd.sizing, std::clamp(r.sizing, 0, 2));
    ui_text_input_set_text(st.rd.display, r.display.c_str());
    ui_text_input_set_text(st.rd.width, std::to_wstring(r.width).c_str());
    ui_text_input_set_text(st.rd.height, std::to_wstring(r.height).c_str());
    ui_combobox_set_selected(st.rd.window, std::clamp(r.winmode, 0, 2));
    ui_combobox_set_selected(st.rd.fps, r.maxfps == 30 ? 1 : r.maxfps == 60 ? 2 : 0);
    ui_text_input_set_text(st.rd.retries, std::to_wstring(r.retries).c_str());
    ui_toggle_set_on_immediate(st.rd.clipboard, r.clipboard);
    ui_toggle_set_on_immediate(st.rd.observe, r.observe);
    ui_toggle_set_on_immediate(st.rd.mic, r.mic);
    ui_toggle_set_on_immediate(st.rd.tcp, r.tcp);
    ui_toggle_set_on_immediate(st.rd.capture, r.capkeys);
    ui_toggle_set_on_immediate(st.rd.swap, r.altswap);
    ui_text_input_set_text(st.rd.drive, r.drive.c_str());
    ui_text_input_set_text(st.rd.pin, r.pin.c_str());
    const auto rAudio = std::find_if(st.auds.begin(), st.auds.end(), [&](const AudDev& a) { return a.id == r.audio; });
    ui_combobox_set_selected(st.rd.audio, rAudio == st.auds.end() ? 0 : static_cast<int>(rAudio - st.auds.begin()) + 1);
    setdeps(st, p);
    st.loading = false;
    swsub(st, st.cursub);
    updsum(st);
}

// 持久化配置与凭据。
bool svall(AppSt& st, bool savecred) {
    pullfrm(st);
    const auto& p = curprf(st);
    if (savecred && !p.rdp) {
        const std::wstring pass = getin(st.inpass);
        if (!pass.empty()) credsv(p.host, p.port, pass);
    }
    const bool ok1 = svprfs(st.cfg);
    const bool ok2 = svcfg(st.cfg);
    setdeps(st, p);
    swsub(st, st.cursub);
    rbdhsts(st);
    rbdfps(st);
    updsum(st);
    return ok1 && ok2;
}

// 单实例应用状态，供携带行索引的原生回调访问。
AppSt* g_app = nullptr;

// 读取按钮绑定的主机行索引。
size_t btnrow(void* ud) {
    return ud ? *static_cast<size_t*>(ud) : static_cast<size_t>(-1);
}

// 清除该行主机保存的 Windows 凭据。
void scrwcred(UiWidget, void* ud) {
    auto& state = *g_app;
    const size_t row = btnrow(ud);
    if (!state.cfg.hosts.empty() && row < state.cfg.hosts.size()) {
        const HostPrf& hp = state.cfg.hosts[row];
        if (credhas(hp.host, hp.port)) creddel(hp.host, hp.port);
    }
    rbdhsts(state);
    ui_toast_ex(state.win, L"已清除该主机凭据", 1800, 0, 1, UI_TOAST_ANIM_FADE);
}

// 移除该行主机档案。
void delwhost(UiWidget, void* ud) {
    auto& state = *g_app;
    const size_t row = btnrow(ud);
    if (state.cfg.hosts.size() <= 1 || row >= state.cfg.hosts.size()) return;
    state.cfg.hosts.erase(state.cfg.hosts.begin() + static_cast<ptrdiff_t>(row));
    if (state.cfg.selidx >= static_cast<int>(state.cfg.hosts.size())) {
        state.cfg.selidx = static_cast<int>(state.cfg.hosts.size()) - 1;
    }
    if (row < state.hostOnline.size()) {
        state.hostOnline.erase(state.hostOnline.begin() + static_cast<ptrdiff_t>(row));
        state.hostProbeAt.erase(state.hostProbeAt.begin() + static_cast<ptrdiff_t>(row));
    }
    svall(state, false);
}

// 选中该行主机并回到首页。
void gohost(UiWidget, void* ud) {
    auto& state = *g_app;
    const size_t row = btnrow(ud);
    if (row >= state.cfg.hosts.size()) return;
    state.cfg.selidx = static_cast<int>(row);
    pushfrm(state);
    swpage(state, PAGE_HOME);
}

// 重建侧栏「我的主机」与「全部主机」页面条目。
void rbdhsts(AppSt& st) {
    for (UiWidget w : st.hstrows) {
        ui_widget_remove_child(st.hstbox, w);
        ui_widget_destroy(w);
    }
    st.hstrows.clear();

    for (UiWidget w : st.allrows) {
        ui_widget_remove_child(st.allbox, w);
        ui_widget_destroy(w);
    }
    st.allrows.clear();
    st.allrowidx.clear();

    if (st.allCnt) {
        const std::wstring ctxt = L"已配置主机  " + std::to_wstring(st.cfg.hosts.size());
        ui_label_set_text(st.allCnt, ctxt.c_str());
    }

    sizests(st);
    for (size_t i = 0; i < st.cfg.hosts.size(); ++i) {
        const auto& p = st.cfg.hosts[i];
        const bool sel = (static_cast<int>(i) == st.cfg.selidx);
        const int on = hoststate(st, i);
        const std::wstring addr = p.host + L":" + std::to_wstring(p.port);
        const std::wstring proto = p.rdp ? L"RDP" : L"AppleVNC";
        const bool hascred = credhas(p.host, p.port);
        const std::wstring tip = proto + L" · " + (p.user.empty() ? addr : p.user + L"@" + addr) +
                                 (hascred ? L" · 已存凭据" : L" · 未存凭据");

        const UiWidget srow = navitem(ico::kImac, p.name.c_str(), true, on,
                                      st.curpage == PAGE_HOME && sel);
        ui_widget_set_tooltip(srow, tip.c_str());
        ui_widget_on_click(srow, [](UiWidget clicked, void* ud) {
            auto& state = *static_cast<AppSt*>(ud);
            pullfrm(state);
            for (size_t k = 0; k < state.hstrows.size(); ++k) {
                if (state.hstrows[k] == clicked) {
                    state.cfg.selidx = static_cast<int>(k);
                    break;
                }
            }
            pushfrm(state);
            swpage(state, PAGE_HOME);
        }, &st);
        ui_widget_add_child(st.hstbox, srow);
        st.hstrows.push_back(srow);

        // 全部主机页面单层行卡片，按钮用行索引直接定位。
        const UiWidget act = ui_hbox();
        ui_widget_set_width(act, st.cfg.hosts.size() > 1 ? 140.0f : 104.0f);
        ui_widget_set_gap(act, 4.0f);
        // 按钮通过独立行索引指针定位主机，避免重叠行反推。
        const auto row = st.allrowidx.emplace_back(std::make_unique<size_t>(i)).get();

        // 清除该行主机保存的 Windows 凭据。
        const UiWidget bCred = icoact(ico::kKey, hascred ? L"清除凭据" : L"未存凭据");
        ui_widget_set_enabled(bCred, hascred ? 1 : 0);
        ui_widget_set_opacity(bCred, hascred ? 1.0f : 0.45f);
        ui_widget_on_click(bCred, scrwcred, row);
        ui_widget_add_child(act, bCred);

        // 移除该行主机档案。
        if (st.cfg.hosts.size() > 1) {
            const UiWidget bDel = icoact(ico::kTrash, L"移除该主机档案");
            ui_widget_on_click(bDel, delwhost, row);
            ui_widget_add_child(act, bDel);
        }

        // 选中该行主机并回到首页。
        const UiWidget bGo = icoact(ico::kRightSm, L"进入该主机页面", true);
        ui_widget_on_click(bGo, gohost, row);
        ui_widget_add_child(act, bGo);

        const UiWidget arow = setrow(ico::kImac, p.name.c_str(), act, tip.c_str(), pal::primary);
        ui_widget_add_child(st.allbox, arow);
        st.allrows.push_back(arow);
    }

    // 「全部主机」永远作为分组末行保留
    if (st.navAll) {
        ui_widget_remove_child(st.hstbox, st.navAll);
        ui_widget_add_child(st.hstbox, st.navAll);
    }
    if (st.win) ui_window_relayout(st.win);
}

// 重建「信任主机」页的 known_hosts 指纹条。
void rbdfps(AppSt& st) {
    for (UiWidget w : st.fprows) {
        ui_widget_remove_child(st.fpbox, w);
        ui_widget_destroy(w);
    }
    st.fprows.clear();

    const auto fps = ldhosts();
    if (fps.empty()) {
        const UiWidget empty = setrow(ico::kShield, L"暂无已记录主机指纹", 0,
                                      L"首次连接未知主机时确认即可保存指纹");
        ui_widget_add_child(st.fpbox, empty);
        st.fprows.push_back(empty);
    } else {
        for (size_t i = 0; i < fps.size(); ++i) {
            const auto& item = fps[i];
            const UiWidget act = ui_hbox();
            ui_widget_set_width(act, 224.0f);
            ui_widget_set_gap(act, 6.0f);
            const std::wstring shortHex = item.hex.substr(0, std::min<size_t>(14, item.hex.size())) + L"...";
            const UiWidget wl = wellbox(shortHex.c_str());
            ui_widget_set_expand(wl, 1);
            ui_widget_set_tooltip(wl, item.hex.c_str());
            ui_widget_add_child(act, wl);

            const UiWidget bCp = icoact(ico::kCopy, L"复制完整指纹");
            ui_widget_on_click(bCp, [](UiWidget btn, void* ud) {
                auto& state = *static_cast<AppSt*>(ud);
                const auto fpsNow = ldhosts();
                const auto br = ui_widget_get_rect(btn);
                for (size_t k = 0; k < state.fprows.size() && k < fpsNow.size(); ++k) {
                    const auto rr = ui_widget_get_rect(state.fprows[k]);
                    if (br.top >= rr.top - 2.0f && br.bottom <= rr.bottom + 2.0f) {
                        cpytxt(static_cast<HWND>(ui_window_hwnd(state.win)), fpsNow[k].hex);
                        ui_toast_ex(state.win, L"已复制主机指纹", 1600, 0, 1, UI_TOAST_ANIM_FADE);
                        break;
                    }
                }
            }, &st);
            ui_widget_add_child(act, bCp);

            const UiWidget bRm = icoact(ico::kTrash, L"移除此信任指纹");
            ui_widget_on_click(bRm, [](UiWidget btn, void* ud) {
                auto& state = *static_cast<AppSt*>(ud);
                const auto fpsNow = ldhosts();
                const auto br = ui_widget_get_rect(btn);
                for (size_t k = 0; k < state.fprows.size() && k < fpsNow.size(); ++k) {
                    const auto rr = ui_widget_get_rect(state.fprows[k]);
                    if (br.top >= rr.top - 2.0f && br.bottom <= rr.bottom + 2.0f) {
                        const auto& key = fpsNow[k].key;
                        const size_t col = key.rfind(L':');
                        if (col != std::wstring::npos) {
                            int pt = 5900;
                            try { pt = std::stoi(key.substr(col + 1)); } catch (...) {}
                            rmhost(key.substr(0, col), pt);
                        }
                        rbdfps(state);
                        rbdhsts(state);
                        updsum(state);
                        break;
                    }
                }
            }, &st);
            ui_widget_add_child(act, bRm);

            const UiWidget row = setrow(ico::kShield, item.key.c_str(), act, item.hex.c_str());
            ui_widget_add_child(st.fpbox, row);
            st.fprows.push_back(row);
        }
    }
    if (st.win) ui_window_relayout(st.win);
}

// 重建首页虚线区域内的「快速启动」磁贴。
void rbdqck(AppSt& st) {
    for (UiWidget w : st.qcktiles) {
        ui_widget_remove_child(st.qckinner, w);
        ui_widget_destroy(w);
    }
    st.qcktiles.clear();
    st.qckrms.clear();

    const size_t shown = std::min<size_t>(st.cfg.quicks.size(), 3);
    ui_widget_set_visible(st.qckinner, shown > 0 ? 1 : 0);
    for (size_t i = 0; i < shown; ++i) {
        const auto& q = st.cfg.quicks[i];
        UiWidget rmb = 0;
        const std::wstring tip = q.curtain ? L"黑屏遮罩并自动连接" :
                                 (q.observe ? L"只读观摩模式连接" : L"按预设直连主机桌面");
        const UiWidget tile = qcktile(ico::kFlash, q.name.c_str(), tip.c_str(), rmb);
        ui_widget_on_click(tile, [](UiWidget t, void* ud) {
            auto& state = *static_cast<AppSt*>(ud);
            for (size_t k = 0; k < state.qcktiles.size(); ++k) {
                if (state.qcktiles[k] == t && k < state.cfg.quicks.size()) {
                    const QuickPrf q = state.cfg.quicks[k];
                    strtjob(state, 0, &q);
                    break;
                }
            }
        }, &st);
        ui_widget_on_click(rmb, [](UiWidget rb, void* ud) {
            auto& state = *static_cast<AppSt*>(ud);
            for (size_t k = 0; k < state.qckrms.size(); ++k) {
                if (state.qckrms[k] == rb && k < state.cfg.quicks.size()) {
                    state.cfg.quicks.erase(state.cfg.quicks.begin() + static_cast<ptrdiff_t>(k));
                    svprfs(state.cfg);
                    rbdqck(state);
                    break;
                }
            }
        }, &st);
        ui_widget_add_child(st.qckinner, tile);
        st.qcktiles.push_back(tile);
        st.qckrms.push_back(rmb);
    }
    ui_widget_set_visible(st.qckadd, st.cfg.quicks.size() < 3 ? 1 : 0);
    if (st.win) ui_window_relayout(st.win);
}

// 切换右侧工作区视图。
void swpage(AppSt& st, int page) {
    if (page < 0 || page >= 7) return;
    st.curpage = page;
    for (int i = 0; i < 7; ++i) {
        if (st.pages[i]) ui_widget_set_visible(st.pages[i], i == page ? 1 : 0);
    }
    if (page == PAGE_TRUST) rbdfps(st);
    updsum(st);
    if (st.win) ui_window_relayout(st.win);
}

// 切换「设置」页面下的下划线子页签。
void swsub(AppSt& st, int sub) {
    if (sub < 0 || sub >= SET_COUNT) return;
    const bool rdp = curprf(st).rdp;
    if (sub != SET_LOG && (sub == SET_RDP) != rdp) sub = rdp ? SET_RDP : SET_DISP;
    st.cursub = sub;
    for (int i = 0; i < SET_COUNT; ++i) {
        const bool visible = i == SET_LOG || (i == SET_RDP) == rdp;
        if (st.setTabs[i]) ui_widget_set_visible(st.setTabs[i], visible);
        subsel(st.setTabs[i], i == sub);
        if (st.setPages[i]) ui_widget_set_visible(st.setPages[i], i == sub ? 1 : 0);
    }
    if (st.win) ui_window_relayout(st.win);
}

// 读取临时直连目标，切换端点时不能沿用证书指纹。
HostPrf quickhost(AppSt& st) {
    HostPrf p = curprf(st);
    const auto host = getin(st.qhost);
    const bool rdp = ui_combobox_get_selected(st.qproto) == 1;
    const auto port = getint(st.qport, rdp ? 3389 : 5900, 1, 65535);
    if (p.host != host || p.port != port || p.rdp != rdp) p.rd.pin.clear();
    p.host = host;
    p.port = port;
    p.rdp = rdp;
    p.user = getin(st.quser);
    if (rdp) {
        const auto pin = getin(st.qpin);
        if (!pin.empty()) p.rd.pin = pin;
    }
    return p;
}

// 启动异步能力探测；hold 为真时探测成功后按快照进入桌面。
void trgprb(AppSt& st, const HostPrf* direct, bool hold) {
    if (st.probing) return;
    svall(st, false);
    const auto& p = direct ? *direct : curprf(st);
    if (p.host.empty()) {
        ui_toast_ex(st.win, L"请先填写主机地址", 2200, 0, 3, UI_TOAST_ANIM_FADE);
        return;
    }
    if (st.cfg.rustexe.empty()) {
        pillupd(st.prbst, L"后端未定位", 3);
        ui_toast_ex(st.win, L"请先在诊断中指定后端", 2200, 0, 2, UI_TOAST_ANIM_FADE);
        swpage(st, PAGE_SET);
        swsub(st, SET_LOG);
        return;
    }
    st.probing = true;
    st.probeRdp = p.rdp;
    st.probeHold = hold;
    st.probePrf = p;
    updsum(st);
    pillupd(st.prbst, L"探测中", 0);
    runprb(st.cfg.rustexe, bldprb(p), static_cast<HWND>(ui_window_hwnd(st.win)), p.rdp);
}

// 后台探测指定主机的连通性，结果投递到主窗口更新侧栏在线点。
void trgprbhost(AppSt& st, size_t idx) {
    if (idx >= st.cfg.hosts.size()) return;
    sizests(st);
    // 60 秒内的探测结果直接复用。
    if (st.hostProbeAt[idx] != 0 && GetTickCount64() - st.hostProbeAt[idx] < 60000) return;
    st.hostProbeAt[idx] = GetTickCount64();
    const HostPrf p = st.cfg.hosts[idx];
    if (p.host.empty() || st.cfg.rustexe.empty()) {
        st.hostOnline[idx] = 2;
        return;
    }
    const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    const std::wstring exe = st.cfg.rustexe;
    std::thread([exe, p, idx, hwnd] {
        std::wstring out;
        const bool ok = prbsync(exe, bldprb(p), out, p.rdp);
        if (hwnd) {
            auto* msg = new AsyncMsg{static_cast<int>(idx), ok, {}};
            PostMessageW(hwnd, kMsgHostProbe, ok ? 1 : 0, reinterpret_cast<LPARAM>(msg));
        }
    }).detach();
}

// 启动桌面会话、文件下载或离线测试任务。
void strtjob(AppSt& st, int kind, const QuickPrf* qck, const HostPrf* direct,
             const std::wstring& directpass) {
    if (kind == 0 && st.sess.running.load()) {
        stpproc(st.sess);
        st.sess.connecting = false;
        st.sesStage.clear();
        st.sesAutoMin = false;
        updsum(st);
        return;
    }
    const bool savepass = kind == 0 && !direct && ui_toggle_get_on(st.tgcred) != 0;
    if (!svall(st, savepass)) {
        ui_toast_ex(st.win, L"设置保存失败，无法启动后端", 2400, 0, 3, UI_TOAST_ANIM_FADE);
        return;
    }
    if (st.cfg.rustexe.empty()) {
        ui_toast_ex(st.win, L"请先在诊断中指定后端", 2400, 0, 2, UI_TOAST_ANIM_FADE);
        swpage(st, PAGE_SET);
        swsub(st, SET_LOG);
        return;
    }
    HostPrf p = direct ? *direct : curprf(st);
    if (qck && !p.rdp) {
        p.qual = qck->qual;
        p.sess = qck->sess;
        p.bands = qck->bands;
        p.hdr = qck->hdr;
        p.curtain = qck->curtain;
        p.observe = p.observe || qck->observe;
    }
    const std::wstring pass = direct ? directpass : getin(st.inpass);
    const std::wstring fp = p.rdp ? std::wstring{} : fndfp(p.host, p.port);
    std::wstring args;

    if (kind == 0) {
        if (trmstr(p.host).empty() || trmstr(p.user).empty()) {
            ui_toast_ex(st.win, L"请先完善主机地址与账号", 2200, 0, 3, UI_TOAST_ANIM_FADE);
            swpage(st, direct ? PAGE_QUICK : PAGE_EDIT);
            return;
        }
        if (pass.empty() && !credhas(p.host, p.port)) {
            ui_toast_ex(st.win, L"请先输入或保存登录密码", 2200, 0, 3, UI_TOAST_ANIM_FADE);
            swpage(st, direct ? PAGE_QUICK : PAGE_EDIT);
            return;
        }
        if (!p.rdp && !p.nomedia && trmstr(st.cfg.dllpath).empty()) {
            ui_toast_ex(st.win, L"缺少原生解码桥接库", 2200, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        if (const auto error = vldlive(p); !error.empty()) {
            ui_toast_ex(st.win, error.c_str(), 2800, 0, 3, UI_TOAST_ANIM_FADE);
            swpage(st, PAGE_SET);
            swsub(st, p.rdp ? SET_RDP : SET_DISP);
            return;
        }
        if (!p.rdp && st.cfg.curmode == 1 && st.cfg.curstyl == 1 && !st.cfg.curtheme.empty()) {
            std::error_code ec;
            if (!std::filesystem::is_regular_file(std::filesystem::path(st.cfg.curtheme) / L"theme.json", ec)) {
                ui_toast_ex(st.win, L"光标主题目录缺少theme.json", 2600, 0, 3, UI_TOAST_ANIM_FADE);
                swpage(st, PAGE_SET);
                swsub(st, SET_INTER);
                return;
            }
        }
        args = bldlive(st.cfg, p, pass, fp, savepass);
    } else if (kind == 1) {
        if (p.rdp) return;
        std::error_code ec;
        if (p.observe || p.macsrc.empty() || p.macsrc.front() != L'/' ||
            !std::filesystem::is_directory(p.locdir, ec)) {
            ui_toast_ex(st.win, p.observe ? L"仅观看模式下无法下载" : L"请选择Mac绝对路径和已有本地目录",
                        2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        args = blddnld(st.cfg, p, pass, fp);
        ui_progress_set_value(st.pbdnl, 25.0f);
        mnlbltxt(st.lbldnl, L"正在传输远端文件...");
    } else {
        if (trmstr(st.cfg.offln).empty() || trmstr(st.cfg.dllpath).empty()) {
            ui_toast_ex(st.win, L"请先指定测试码流与桥接库", 2200, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        args = bldoff(st.cfg, st.cfg.offln);
    }

    // 日志只记录操作类型，命令参数可能含密码。
    const wchar_t* jobs[] = {L"[启动] 远程桌面", L"[启动] 文件传输", L"[启动] 离线解码"};
    const bool rdp = kind == 0 && p.rdp;
    addlog(st, rdp ? L"[启动] RDP远程桌面" : jobs[kind]);
    const HWND hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    if (!lchproc(st.sess, st.cfg.rustexe, args, hwnd, kind == 1, rdp)) {
        ui_toast_ex(st.win, L"启动后端进程失败", 2400, 0, 2, UI_TOAST_ANIM_FADE);
        return;
    }
    st.seshost = p.host;
    st.sesport = p.port;
    st.sesRdp = rdp;
    st.sesAutoMin = (kind == 0 && p.automin);
    st.sess.connecting = (kind == 0);
    st.sesStage = (kind == 0) ? L"连接主机中…" : L"";
    // 会话/传输中的主机显示为在线，避免后台探测覆盖。
    if (!direct && st.cfg.selidx >= 0 && static_cast<size_t>(st.cfg.selidx) < st.cfg.hosts.size()) {
        sizests(st);
        st.hostOnline[static_cast<size_t>(st.cfg.selidx)] = 1;
    }
    updsum(st);
}

// 窗口子类化回调：维持 Win11 Acrylic 边界、最小化裁剪并分发异步消息。
LRESULT CALLBACK subprc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR uid, DWORD_PTR dw) {
    auto* st = reinterpret_cast<AppSt*>(dw);
    if (msg == WM_NCDESTROY) {
        RemoveWindowSubclass(hwnd, subprc, uid);
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    if (!st) return DefSubclassProc(hwnd, msg, wp, lp);

    LRESULT tchOut = 0;
    if (hndtch(st->win, hwnd, msg, wp, lp, tchOut)) return tchOut;

    if (msg == WM_SIZE && wp == SIZE_MINIMIZED) {
        trmbg(st->win, true);
    } else if (msg == WM_SHOWWINDOW && wp == FALSE) {
        trmbg(st->win, true);
    } else if (msg == kMsgPrbDone) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        st->probing = false;
        const bool hold = st->probeHold;
        const HostPrf snap = st->probePrf;
        st->probeHold = false;
        if (payload) {
            addlog(*st, L"[探测] " + payload->text);
            pillupd(st->prbst, payload->ok ? L"已就绪" : L"探测失败", payload->ok ? 1 : 3);
            if (st->curpage != PAGE_QUICK || st->probeRdp) {
                ui_toast_ex(st->win, payload->ok ? (st->probeRdp ? L"RDP证书指纹见诊断日志" : L"主机可达")
                                                : L"探测失败，详见日志",
                            2200, 0, payload->ok ? 1 : 3, UI_TOAST_ANIM_FADE);
            }
        }
        updsum(*st);
        rbdhsts(*st);
        // 标题栏探测成功后按快照直接进入桌面。
        if (payload && payload->ok && hold && !st->sess.running.load()) {
            strtjob(*st, 0, nullptr, &snap);
        }
        return 0;
    } else if (msg == kMsgHostProbe) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        if (payload) {
            const size_t idx = static_cast<size_t>(payload->code);
            sizests(*st);
            if (idx < st->hostOnline.size()) st->hostOnline[idx] = wp ? 1 : 2;
        }
        updsum(*st);
        return 0;
    } else if (msg == kMsgSesLog) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        if (payload) {
            addlog(*st, payload->text);
            if (payload->text.rfind(L"[阶段]", 0) == 0 && st->sess.running.load()) {
                if (payload->text.find(L"协商媒体流") != std::wstring::npos) {
                    st->sesStage = L"协商媒体流…";
                } else if (payload->text.find(L"桌面窗口已就绪") != std::wstring::npos) {
                    st->sesStage = L"等待首帧…";
                    st->sess.connecting = false;
                    if (st->sesAutoMin && hwnd && !st->sesRdp) ShowWindow(hwnd, SW_MINIMIZE);
                } else if (payload->text.find(L"首帧已呈现") != std::wstring::npos) {
                    st->sess.connecting = false;
                    st->sesStage.clear();
                    if (st->sesAutoMin && hwnd) ShowWindow(hwnd, SW_MINIMIZE);
                }
                updsum(*st);
            }
        }
        return 0;
    } else if (msg == kMsgSesFpr) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        if (payload && st->sess.running.load() && static_cast<DWORD>(payload->code) == st->sess.pid) {
            if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
            const wchar_t* btns[] = {st->sesRdp ? L"继续连接" : L"信任并保存", L"拒绝连接"};
            std::wstring body;
            if (st->sesRdp) {
                body = payload->ok ? L"这台远程电脑的证书已更换。\n" : L"无法自动验证这台远程电脑的证书。\n";
                body += L"确认是你要连接的电脑后，点击继续连接。\n\n";
                body += st->seshost + L"（端口 " + std::to_wstring(st->sesport) + L"）\nSHA-256\n" + payload->text;
            } else {
                body = L"收到未知主机指纹：\n" + payload->text + L"\n是否写入已知主机列表？";
            }
            const int chosen = ui_msgbox(st->win, st->sesRdp ? L"确认远程电脑" : L"指纹确认",
                                         body.c_str(), btns, 2, st->sesRdp ? 1 : 0, 1,
                                         st->sesRdp ? UI_MSGBOX_ICON_WARNING : UI_MSGBOX_ICON_QUESTION);
            const bool acc = (chosen == 0);
            if (acc && !st->sesRdp) {
                svhost(st->seshost, st->sesport, payload->text);
            }
            const wchar_t* accepted = st->sesRdp ? L"[指纹] 已确认" : L"[指纹] 已信任并保存";
            addlog(*st, sndans(st->sess, acc) ? (acc ? accepted : L"[指纹] 已拒绝") : L"[指纹] 会话已结束");
            if (!acc) stpproc(st->sess);
            rbdfps(*st);
            rbdhsts(*st);
            updsum(*st);
        }
        return 0;
    } else if (msg == kMsgSesEnd) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        st->sess.connecting = false;
        st->sesStage.clear();
        st->sesAutoMin = false;
        if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
        if (payload) {
            if (payload->text == L"download") {
                ui_progress_set_value(st->pbdnl, payload->ok ? 100.0f : 0.0f);
                mnlbltxt(st->lbldnl, payload->ok ? L"文件传输完成" : L"传输结束");
            }
            addlog(*st, L"[退出] code=" + std::to_wstring(payload->code));
            if (!payload->ok) {
                ui_toast_ex(st->win, L"会话已退出，详见设置日志", 2400, 0, 3, UI_TOAST_ANIM_FADE);
            }
        }
        // 会话结束后重新探测当前主机在线态。
        if (!st->cfg.hosts.empty() && st->cfg.selidx >= 0 &&
            static_cast<size_t>(st->cfg.selidx) < st->cfg.hosts.size()) {
            sizests(*st);
            st->hostOnline[static_cast<size_t>(st->cfg.selidx)] = 0;
            st->hostProbeAt[static_cast<size_t>(st->cfg.selidx)] = 0;
            trgprbhost(*st, static_cast<size_t>(st->cfg.selidx));
        }
        updsum(*st);
        return 0;
    }

    const LRESULT res = DefSubclassProc(hwnd, msg, wp, lp);
    // Core UI 在缩放与首次显示揭示时会重置 DWM 边距，这里立即补回全窗 Acrylic 延展。
    if ((msg == WM_SIZE && wp != SIZE_MINIMIZED) ||
        msg == WM_APP + 101 ||
        msg == WM_DWMCOMPOSITIONCHANGED) {
        aplacr(hwnd, true);
    }
    return res;
}

// 构建 240 DIP 左侧设备与导航栏（1:1 对齐网易UU远程）。
UiWidget bldside(AppSt& st) {
    const UiWidget side = ui_vbox();
    ui_widget_set_width(side, 240.0f);
    ui_widget_set_bg_color(side, {0.0f, 0.0f, 0.0f, 0.0f});
    ui_widget_set_padding(side, 8.0f, 10.0f, 8.0f, 10.0f);
    ui_widget_set_gap(side, 4.0f);

    const UiWidget top = ui_vbox();
    ui_widget_set_expand(top, 1);
    ui_widget_set_gap(top, 4.0f);

    st.grpHst = navgrp(ico::kComp, L"我的主机", true);
    ui_widget_add_child(top, st.grpHst);

    st.hstbox = ui_vbox();
    ui_widget_set_gap(st.hstbox, 3.0f);
    st.navAll = navitem(ico::kGridAll, L"全部主机", false, false, false);
    ui_widget_add_child(st.hstbox, st.navAll);
    ui_widget_add_child(top, st.hstbox);

    ui_widget_add_child(top, ui_spacer(8.0f));

    st.grpQck = navgrp(ico::kTools, L"临时直连", true);
    ui_widget_add_child(top, st.grpQck);

    st.qcknav = ui_vbox();
    ui_widget_set_gap(st.qcknav, 3.0f);
    st.navQuick = navitem(ico::kLink, L"临时直连", false, false, false);
    st.navTrust = navitem(ico::kShield, L"信任主机", false, false, false);
    ui_widget_add_child(st.qcknav, st.navQuick);
    ui_widget_add_child(st.qcknav, st.navTrust);
    ui_widget_add_child(top, st.qcknav);
    ui_widget_add_child(side, top);

    const UiWidget div = ui_vbox();
    ui_widget_set_height(div, 1.0f);
    ui_widget_set_bg_color(div, {1.0f, 1.0f, 1.0f, 0.08f});
    ui_widget_add_child(side, div);
    ui_widget_add_child(side, ui_spacer(4.0f));

    st.navSet = navitem(ico::kSetting, L"设置", false, false, false);
    ui_widget_add_child(side, st.navSet);
    return side;
}

// 构建第 0 页：主机首页。
UiWidget bldp0(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 0.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    st.hmTitle = lbl(hdr, L"我的Mac", 22.0f, pal::txtPri, true);
    st.hmMore = icoact(ico::kMore, L"更多操作");
    ui_widget_add_child(hdr, st.hmMore);
    ui_widget_add_child(hdr, ui_spacer(0));
    ui_widget_add_child(page, hdr);

    ui_widget_add_child(page, ui_spacer(12.0f));

    st.hero = mkhero(st.bconn);
    const UiWidget strip = mktools();
    st.tDnld = mktlbtn(ico::kDownld, L"文件传输", L"传输远端文件到本地目录");
    st.tPrb = mktlbtn(ico::kRadar, L"连接测试", L"探测连通与硬件解码能力，通过后直接进入桌面");
    st.tTerm = mktlbtn(ico::kTerm, L"SSH终端", L"打开PowerShell 7 SSH会话");
    st.tEdit = mktlbtn(ico::kEdit, L"编辑配置", L"修改当前主机地址与凭据");
    st.tMore = mktlbtn(ico::kTools, L"", L"更多工具与日志");

    auto addSep = [&]() {
        const UiWidget sep = ui_vbox();
        ui_widget_set_size(sep, 1.0f, 20.0f);
        ui_widget_set_bg_color(sep, {1.0f, 1.0f, 1.0f, 0.10f});
        ui_widget_add_child(strip, sep);
    };
    ui_widget_add_child(strip, st.tDnld);
    addSep();
    ui_widget_add_child(strip, st.tPrb);
    addSep();
    ui_widget_add_child(strip, st.tTerm);
    addSep();
    ui_widget_add_child(strip, st.tEdit);
    addSep();
    ui_widget_add_child(strip, st.tMore);
    ui_widget_add_child(st.hero, strip);
    ui_widget_add_child(page, st.hero);

    st.qcksec = ui_vbox();
    ui_widget_set_gap(st.qcksec, 0.0f);
    ui_widget_add_child(st.qcksec, ui_spacer(20.0f));
    lbl(st.qcksec, L"快速启动", 14.0f, pal::txtPri, true);
    ui_widget_add_child(st.qcksec, ui_spacer(10.0f));
    ui_widget_add_child(st.qcksec, mkdash(st.qckinner, st.qckadd));
    ui_widget_add_child(page, st.qcksec);
    return page;
}

// 构建第 1 页：主机管理（1:1 全部设备列表）。
UiWidget bldp1(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 12.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    lbl(hdr, L"主机管理", 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.badd = bttn(L"+ 添加主机", true);
    ui_widget_set_tooltip(st.badd, L"新建远程主机");
    ui_widget_add_child(hdr, st.badd);
    ui_widget_add_child(page, hdr);

    st.allCnt = lbl(page, L"已配置主机  1", 13.0f, pal::txtSec);

    const UiWidget sc = scrlv();
    st.allbox = ui_vbox();
    ui_widget_set_gap(st.allbox, 10.0f);
    ui_widget_set_padding(st.allbox, 0.0f, 0.0f, 12.0f, 4.0f);
    ui_scroll_set_content(sc, st.allbox);
    ui_widget_add_child(page, sc);
    return page;
}

// 构建第 2 页：快速直连（1:1 远程协助的双卡精简结构）。
UiWidget bldp2(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 14.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    lbl(hdr, L"临时直连", 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.prbst = sttspill(L"待命", 0);
    ui_widget_add_child(hdr, st.prbst);
    ui_widget_add_child(page, hdr);

    const UiWidget c1 = crdgls(false);
    const UiWidget c1h = mkhbox(8.0f);
    ui_widget_set_height(c1h, 36.0f);
    lbl(c1h, L"本机运行环境", 14.0f, pal::txtPri, true);
    ui_widget_add_child(c1h, ui_spacer(0));
    st.bprb = bttn(L"重新探测", false);
    ui_widget_set_tooltip(st.bprb, L"探测当前主机的延迟与解码支持");
    ui_widget_add_child(c1h, st.bprb);
    ui_widget_add_child(c1, c1h);

    const UiWidget c1r = ui_hbox();
    ui_widget_set_gap(c1r, 10.0f);
    st.qEngine = wellbox(L"后端就绪");
    ui_widget_set_expand(st.qEngine, 1);
    st.qAdp = wellbox(L"DXGI适配器");
    ui_widget_set_expand(st.qAdp, 2);
    ui_widget_add_child(c1r, st.qEngine);
    ui_widget_add_child(c1r, st.qAdp);
    ui_widget_add_child(c1, c1r);
    ui_widget_add_child(page, c1);

    const UiWidget c2 = crdgls(true);
    lbl(c2, L"直连目标主机", 14.0f, pal::txtPri, true);

    const UiWidget row1 = ui_hbox();
    ui_widget_set_gap(row1, 10.0f);
    st.qproto = cmbbx(kProtocol, 2);
    ui_widget_set_width(st.qproto, 112.0f);
    st.qhost = txtin(L"IP或主机名");
    ui_widget_set_expand(st.qhost, 2);
    st.qport = txtin(L"端口");
    ui_widget_set_width(st.qport, 90.0f);
    st.quser = txtin(L"登录账号");
    ui_widget_set_expand(st.quser, 1);
    ui_widget_add_child(row1, st.qproto);
    ui_widget_add_child(row1, st.qhost);
    ui_widget_add_child(row1, st.qport);
    ui_widget_add_child(row1, st.quser);
    ui_widget_add_child(c2, row1);

    st.qpinrow = mkhbox(8.0f);
    lbl(st.qpinrow, L"证书指纹", 13.0f, pal::txtSec);
    st.qpin = txtin(L"可选，通常留空");
    ui_widget_set_expand(st.qpin, 1);
    ui_widget_add_child(st.qpinrow, st.qpin);
    ui_widget_add_child(c2, st.qpinrow);

    const UiWidget row2 = mkhbox(10.0f);
    st.qpass = pswdin(L"登录密码");
    ui_widget_set_expand(st.qpass, 1);
    st.qSave = tgglw(L"同步到档案");
    ui_toggle_set_on_immediate(st.qSave, 0);
    ui_widget_set_tooltip(st.qSave, L"连接前写回当前主机档案");
    st.qGo = bttn(L"立即连接", true);
    ui_widget_add_child(row2, st.qpass);
    ui_widget_add_child(row2, st.qSave);
    ui_widget_add_child(row2, st.qGo);
    ui_widget_add_child(c2, row2);
    ui_widget_add_child(page, c2);
    return page;
}

// 构建第 3 页：安全与凭据。
UiWidget bldp3(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 12.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    lbl(hdr, L"信任主机", 22.0f, pal::txtPri, true);
    ui_widget_add_child(page, hdr);

    const UiWidget credBox = mkhbox(8.0f);
    ui_widget_set_width(credBox, 348.0f);
    st.wlsaf = wellbox(L"凭据状态未读取");
    ui_widget_set_expand(st.wlsaf, 1);
    st.bclrcrd = bttn(L"清除凭据", false);
    ui_widget_add_child(credBox, st.wlsaf);
    ui_widget_add_child(credBox, st.bclrcrd);
    ui_widget_add_child(page, setrow(ico::kKey, L"凭据状态", credBox,
                                     L"仅使用Win32凭据管理器加密存放密码"));

    lbl(page, L"已信任主机指纹", 13.0f, pal::txtSec);

    const UiWidget sc = scrlv();
    st.fpbox = ui_vbox();
    ui_widget_set_gap(st.fpbox, 10.0f);
    ui_widget_set_padding(st.fpbox, 0.0f, 0.0f, 12.0f, 4.0f);
    ui_scroll_set_content(sc, st.fpbox);
    ui_widget_add_child(page, sc);
    return page;
}

// 构建第 4 页：设置子页（1:1 网易UU远程设置页：下划线页签 + 单层设置条）。
UiWidget bldp4(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 12.0f);

    const UiWidget hdr = mkhbox(12.0f);
    ui_widget_set_height(hdr, 38.0f);
    st.settitle = lbl(hdr, L"AppleVNC设置", 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.sethost = lbl(hdr, L"", 13.0f, pal::txtSec);
    ui_widget_add_child(page, hdr);

    const UiWidget bar = ui_hbox();
    ui_widget_set_height(bar, 34.0f);
    ui_widget_set_gap(bar, 12.0f);
    for (int i = 0; i < SET_COUNT; ++i) {
        st.setTabs[i] = mksubtab(kSetTabs[i], i == SET_DISP);
        ui_widget_add_child(bar, st.setTabs[i]);
    }
    ui_widget_add_child(page, bar);

    const UiWidget host = ui_vbox();
    ui_widget_set_expand(host, 1);
    ui_widget_add_child(page, host);

    // 复用设置行和滚动页的尺寸。
    const auto list = [&](SetTab tab) {
        const UiWidget sc = scrlv();
        const UiWidget box = ui_vbox();
        ui_widget_set_gap(box, 10.0f);
        ui_widget_set_padding(box, 0.0f, 0.0f, 12.0f, 6.0f);
        ui_scroll_set_content(sc, box);
        st.setPages[tab] = sc;
        ui_widget_add_child(host, sc);
        return box;
    };
    const auto row = [](UiWidget box, const char* svg, const wchar_t* title, UiWidget control,
                        const wchar_t* tip, UiWidget* handle = nullptr) {
        const auto item = setrow(svg, title, control, tip);
        if (handle) *handle = item;
        ui_widget_add_child(box, item);
        return control;
    };
    const auto combo = [&](UiWidget box, const char* svg, const wchar_t* title, const auto& opts,
                           const wchar_t* tip, UiWidget* handle = nullptr) {
        const UiWidget w = cmbbx(opts, static_cast<int>(std::size(opts)));
        ui_widget_set_width(w, 220.0f);
        return row(box, svg, title, w, tip, handle);
    };
    const auto toggle = [&](UiWidget box, const char* svg, const wchar_t* title, const wchar_t* tip) {
        return row(box, svg, title, tgglw(L""), tip);
    };
    const auto field = [&](UiWidget box, const char* svg, const wchar_t* title, const wchar_t* ph,
                           const wchar_t* tip, UiWidget* handle = nullptr) {
        const UiWidget w = txtin(ph);
        ui_widget_set_width(w, 220.0f);
        return row(box, svg, title, w, tip, handle);
    };
    const auto pathrow = [&](UiWidget box, const wchar_t* title, UiWidget& input, UiWidget& browse,
                             const wchar_t* ph, const wchar_t* tip) {
        const UiWidget bx = mkhbox(6.0f);
        ui_widget_set_width(bx, 286.0f);
        input = txtin(ph);
        ui_widget_set_expand(input, 1);
        browse = icoact(ico::kFolder, L"浏览路径");
        ui_widget_add_child(bx, input);
        ui_widget_add_child(bx, browse);
        row(box, ico::kFolder, title, bx, tip);
    };

    // 显示与传输通道。
    const UiWidget display = list(SET_DISP);
    st.cmchan = combo(display, ico::kWifi, L"画面传输", kChanOpts, L"高清使用HEVC，标准使用帧缓冲");
    st.cmwinm = combo(display, ico::kWindow, L"播放窗口模式", kWinModeOpts, L"仅高清媒体流支持无边框和独占全屏");
    st.cmsess = combo(display, ico::kComp, L"远程登录会话", kSessOpts, L"共享当前控制台或请求独立登录会话");
    st.cmdsrc = combo(display, ico::kDisp, L"远端显示源", kDispSrcOpts,
                      L"跟随Mac使用整个桌面；现有显示器共享真实屏幕；新建虚拟屏开独立画布");
    st.indisp = field(display, ico::kDisp, L"显示器ID", L"例如1或76，0为整个桌面",
                      L"现有显示器ID可从连接后的诊断日志查看", &st.rdisp);

    const UiWidget sz = mkhbox(6.0f);
    ui_widget_set_size(sz, 220.0f, 34.0f);
    st.inw = txtin(L"1280");
    st.inh = txtin(L"720");
    for (const auto w : {st.inw, st.inh}) {
        ui_widget_set_height(w, 34.0f);
        ui_widget_set_expand(w, 1);
    }
    ui_widget_add_child(sz, st.inw);
    lbl(sz, L"×", 14.0f, pal::txtSec);
    ui_widget_add_child(sz, st.inh);
    row(display, ico::kMax, L"初始窗口尺寸", sz, L"播放窗口客户区宽高；虚拟屏模式同时作为画布基数", &st.rsz);
    st.cmvsc = combo(display, ico::kDisp, L"缩放倍率", kVscaleOpts,
                     L"按初始窗口尺寸缩放虚拟屏：0.5x省带宽偏糊，1.0x清晰，2x按HiDPI渲染", &st.rvsc);
    st.cmfps = combo(display, ico::kFlash, L"请求帧率", kFpsOpts, L"仅高清虚拟屏，向Mac请求帧率及刷新率", &st.rfps);
    std::vector<std::wstring> adpNames;
    for (const auto& a : st.adps) adpNames.push_back(a.name);
    if (adpNames.empty()) adpNames.push_back(L"默认DXGI适配器");
    st.cmadp = cmbbx(nullptr, 0);
    cmbitms(st.cmadp, adpNames, 0);
    ui_widget_set_width(st.cmadp, 220.0f);
    row(display, ico::kDisp, L"显卡适配器", st.cmadp, L"本地硬解和渲染使用的DXGI适配器");
    st.cmqual = combo(display, ico::kFlash, L"标准画面画质", kQualOpts, L"仅主动选择标准画面时使用");
    st.cmband = combo(display, ico::kGridAll, L"并行条带数", kBandOpts, L"四并行条带需要支持多条带的桥接库");
    st.cmfmt = combo(display, ico::kTools, L"像素格式", kFmtOpts, L"高清媒体流请求的像素格式");
    st.cmvmode = combo(display, ico::kWifi, L"编码模式", kVmodeOpts,
                       L"自动按条带选择；远程自适应适合跨网与无线，近场高码率锁定20~40Mbps");
    st.cmmaxbr = combo(display, ico::kFlash, L"码率上限", kMaxBrOpts,
                       L"限制Apple媒体流最大编码码率，降低公网或无线丢包");
    st.tgfull = toggle(display, ico::kDisp, L"全范围颜色", L"以完整量化范围解释视频颜色");
    st.tgcurt = toggle(display, ico::kLock, L"启动本地幕帘", L"遮挡此电脑的播放画面，按F12切换");

    // 键鼠、剪贴板和观看模式。
    const UiWidget input = list(SET_INTER);
    st.tgobs = toggle(input, ico::kEyeOff, L"仅观看", L"观看远程画面，禁止发送键鼠输入和拖放");
    st.tgcapkey = toggle(input, ico::kKbd, L"转发系统快捷键", L"仅高清无边框或独占全屏时可用");
    st.tgaltswp = toggle(input, ico::kKbd, L"交换Win与Alt", L"仅开启系统快捷键转发时生效");
    st.cmcurm = combo(input, ico::kMouse, L"指针来源", kCurModeOpts, L"由视频流显示光标，或由Windows本机绘制");
    st.cmcurst = combo(input, ico::kCursor, L"光标样式", kCurStyleOpts, L"只在本机绘制模式下生效");
    pathrow(input, L"光标主题目录", st.incthm, st.bcthm, L"使用内置主题",
            L"选择包含theme.json的目录，留空使用内置主题");
    st.bcurimp = bttn(L"选择来源", false);
    row(input, ico::kCursor, L"导入光标主题", st.bcurimp, L"从文件或文件夹导入，随后选择含theme.json的导出子目录");
    st.tgclip = toggle(input, ico::kCopy, L"剪贴板共享", L"启用Windows与Mac之间的Apple剪贴板同步");
    st.tgperf = toggle(input, ico::kRadar, L"性能监控叠加层", L"在远端桌面右上角显示帧率、延迟、码率与卡顿时间线");

    // 高清媒体流的播放端点及视频时钟。
    const UiWidget audio = list(SET_AUDIO);
    std::vector<std::wstring> audioNames{L"系统默认播放设备"};
    for (const auto& a : st.auds) audioNames.push_back(a.name);
    st.cmaud = cmbbx(nullptr, 0);
    cmbitms(st.cmaud, audioNames, 0);
    ui_widget_set_width(st.cmaud, 286.0f);
    row(audio, ico::kTools, L"音频输出设备", st.cmaud, L"高清流音频播放位置，默认跟随Windows多媒体设备");
    st.tgsyncv = toggle(audio, ico::kRefresh, L"随音频同步画面", L"按音频时钟平滑提交视频，可能增加画面延迟");

    // 文件、重连和界面行为。
    const UiWidget transfer = list(SET_XFER);
    st.tgdrop = toggle(transfer, ico::kDownld, L"Apple原生双向拖放", L"需要远端会话支持Apple原生拖放");
    st.indrpd = field(transfer, ico::kFolder, L"兼容投递目录", L"/Users/账号/Desktop", L"原生拖放关闭时使用的Mac侧目标目录");
    pathrow(transfer, L"文件下载目录", st.inldir, st.bdir, L"默认保存文件夹", L"远端文件下载到已有Windows目录");
    st.inret = field(transfer, ico::kRefresh, L"断线重连次数", L"0", L"会话失败后的重连次数，0表示不重连");
    st.tgmin = toggle(transfer, ico::kMin, L"连接后自动最小化", L"连接启动后自动最小化主窗口");

    // 服务器身份验证。
    const UiWidget security = list(SET_SEC);
    st.tgtrust = toggle(security, ico::kShield, L"自动信任新主机", L"首次连接自动保存Apple屏幕共享服务器指纹");
    st.tgalw = toggle(security, ico::kLock, L"允许未验证登录", L"允许无法验证服务器身份的登录方式");

    // Windows 会话只显示发布后端实际采用的 RDP 选项。
    const UiWidget rdp = list(SET_RDP);
    st.rd.sizing = combo(rdp, ico::kDisp, L"桌面缩放", kRdpSizing,
                         L"动态分辨率随窗口调整远端桌面；等比适配固定远端分辨率；原始大小不缩放并可滚动");
    st.rd.display = field(rdp, ico::kDisp, L"远端分辨率", L"留空跟随窗口",
                          L"例如1920x1080，宽高各200至8192；动态分辨率下由窗口自动决定", &st.rd.rsz);
    st.rd.window = combo(rdp, ico::kWindow, L"播放窗口模式", kWinModeOpts, L"窗口化、无边框或独占全屏");
    const UiWidget rdpSize = mkhbox(6.0f);
    ui_widget_set_size(rdpSize, 220.0f, 34.0f);
    st.rd.width = txtin(L"1280");
    st.rd.height = txtin(L"720");
    ui_widget_set_expand(st.rd.width, 1);
    ui_widget_set_expand(st.rd.height, 1);
    ui_widget_add_child(rdpSize, st.rd.width);
    lbl(rdpSize, L"×", 14.0f, pal::txtSec);
    ui_widget_add_child(rdpSize, st.rd.height);
    row(rdp, ico::kMax, L"初始窗口尺寸", rdpSize, L"本地播放窗口客户区宽高；固定分辨率时作为缩放基准", &st.rd.rsz);
    st.rd.fps = combo(rdp, ico::kFlash, L"呈现帧率上限", kFpsOpts, L"限制本机呈现帧率，不更改远端刷新率");
    st.rd.audio = cmbbx(nullptr, 0);
    cmbitms(st.rd.audio, audioNames, 0);
    ui_widget_set_width(st.rd.audio, 286.0f);
    row(rdp, ico::kTools, L"音频输出设备", st.rd.audio, L"选择Windows播放端点");
    st.rd.clipboard = toggle(rdp, ico::kCopy, L"剪贴板重定向", L"允许在两端同步剪贴板");
    st.rd.mic = toggle(rdp, ico::kTools, L"麦克风重定向", L"允许远端会话访问本机麦克风");
    pathrow(rdp, L"共享本地磁盘", st.rd.drive, st.rd.browse, L"C,D,F",
            L"填写须共享的盘符，用逗号分隔。选盘根目录共享整盘，选子目录仍映射为Share。留空关闭。");
    st.rd.observe = toggle(rdp, ico::kEyeOff, L"仅观看", L"关闭键鼠输入和交互重定向");
    st.rd.capture = toggle(rdp, ico::kKbd, L"转发系统快捷键", L"仅在无边框或独占全屏的可控会话中可用");
    st.rd.swap = toggle(rdp, ico::kKbd, L"交换Win与Alt", L"需要开启系统快捷键转发");
    st.rd.tcp = toggle(rdp, ico::kWifi, L"仅使用TCP", L"关闭可靠UDP协商，后续重连默认使用TCP");
    st.rd.retries = field(rdp, ico::kRefresh, L"断线重连次数", L"3", L"0表示不重连");
    st.rd.pin = field(rdp, ico::kShield, L"证书指纹", L"可选，通常留空",
                       L"软件在连接时提示确认。仅需固定某张证书时填写");

    // 诊断工具与后端输出。
    const UiWidget diag = ui_vbox();
    ui_widget_set_expand(diag, 1);
    ui_widget_set_gap(diag, 8.0f);
    st.setPages[SET_LOG] = diag;
    ui_widget_add_child(host, diag);
    pathrow(diag, L"后端", st.inexe, st.bexe, L"mirrorage.exe", L"Windows Rust后端可执行文件");
    pathrow(diag, L"解码桥接库", st.indll, st.bdll, L"mirrorage-nvdec-bridge.dll", L"硬解桥接库绝对路径");
    const UiWidget offBx = mkhbox(6.0f);
    ui_widget_set_width(offBx, 326.0f);
    st.inoff = txtin(L"选择Annex B码流");
    ui_widget_set_expand(st.inoff, 1);
    st.boff = icoact(ico::kFolder, L"选择码流样本");
    st.btestoff = bttn(L"开始测试", false);
    ui_widget_set_width(st.btestoff, 72.0f);
    for (const auto w : {st.inoff, st.boff, st.btestoff}) ui_widget_add_child(offBx, w);
    row(diag, ico::kFlash, L"离线解码测试", offBx, L"在本机播放码流样本");
    const UiWidget lbar = mkhbox(6.0f);
    ui_widget_set_height(lbar, 32.0f);
    lbl(lbar, L"日志", 13.0f, pal::txtSec);
    ui_widget_add_child(lbar, ui_spacer(0));
    st.bcpylog = icoact(ico::kCopy, L"复制全部日志");
    st.bclrlog = icoact(ico::kTrash, L"清空当前日志");
    ui_widget_add_child(lbar, st.bcpylog);
    ui_widget_add_child(lbar, st.bclrlog);
    ui_widget_add_child(diag, lbar);
    st.talog = txtarea(L"暂无日志", true);
    ui_widget_set_expand(st.talog, 1);
    ui_widget_add_child(diag, st.talog);
    return page;
}

// 构建第 5 页：编辑主机详情子页。
UiWidget bldp5(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 12.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    st.beditBack = bttn(L"返回首页", false);
    ui_widget_add_child(hdr, st.beditBack);
    lbl(hdr, L"主机配置详情", 20.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.beditSav = bttn(L"保存配置", true);
    ui_widget_add_child(hdr, st.beditSav);
    ui_widget_add_child(page, hdr);

    const UiWidget sc = scrlv();
    const UiWidget lst = ui_vbox();
    ui_widget_set_gap(lst, 10.0f);
    ui_widget_set_padding(lst, 0.0f, 0.0f, 12.0f, 6.0f);

    auto addIn = [&](const char* svg, const wchar_t* title, UiWidget ctrl, float w, const wchar_t* tip) {
        ui_widget_set_width(ctrl, w);
        ui_widget_add_child(lst, setrow(svg, title, ctrl, tip));
    };
    st.inname = txtin(L"主机名称");
    addIn(ico::kImac, L"档案名称", st.inname, 220.0f, L"侧栏显示的主机名称");
    st.inproto = cmbbx(kProtocol, 2);
    addIn(ico::kComp, L"连接协议", st.inproto, 220.0f, L"AppleVNC 用于 Mac，RDP 用于 Windows");
    st.inhost = txtin(L"IP或主机名");
    addIn(ico::kWifi, L"主机地址", st.inhost, 220.0f, L"远端IP或主机名");
    st.inport = txtin(L"端口");
    addIn(ico::kLink, L"服务端口", st.inport, 220.0f, L"AppleVNC默认5900，RDP默认3389");
    st.inuser = txtin(L"登录账号");
    addIn(ico::kUser, L"登录账号", st.inuser, 220.0f, L"远程系统上的用户名");
    st.inpass = pswdin(L"留空读取已存凭据");
    addIn(ico::kLock, L"登录密码", st.inpass, 220.0f, L"密码不会明文写入INI配置");
    st.tgcred = tgglw(L"");
    ui_widget_add_child(lst, setrow(ico::kKey, L"保存凭据", st.tgcred, L"启用后加密写入系统凭据管理器"));

    ui_scroll_set_content(sc, lst);
    ui_widget_add_child(page, sc);
    return page;
}

// 构建第 6 页：文件传输子页。
UiWidget bldp6(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 14.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    st.bxferBack = bttn(L"返回首页", false);
    ui_widget_add_child(hdr, st.bxferBack);
    lbl(hdr, L"文件传输", 20.0f, pal::txtPri, true);
    ui_widget_add_child(page, hdr);

    st.inmsrc = txtin(L"/Users/账号/Desktop/sample.zip");
    ui_widget_set_width(st.inmsrc, 300.0f);
    ui_widget_add_child(page, setrow(ico::kFileCd, L"Mac源文件路径", st.inmsrc, L"待传输的远端Mac文件完整路径"));

    const UiWidget dirBx = ui_hbox();
    ui_widget_set_width(dirBx, 300.0f);
    ui_widget_set_gap(dirBx, 6.0f);
    st.inldir2 = txtin(L"选择保存目录");
    ui_widget_set_expand(st.inldir2, 1);
    st.bdir2 = icoact(ico::kFolder, L"选择本地目录");
    ui_widget_add_child(dirBx, st.inldir2);
    ui_widget_add_child(dirBx, st.bdir2);
    ui_widget_add_child(page, setrow(ico::kFolder, L"本地保存目录", dirBx, L"传输文件到本地后的存放文件夹"));

    const UiWidget card = crdgls(false);
    const UiWidget top = ui_hbox();
    ui_widget_set_height(top, 36.0f);
    st.lbldnl = lblmono(top, L"准备就绪", 12.0f, pal::txtSec);
    ui_widget_set_expand(st.lbldnl, 1);
    st.bdnl = bttn(L"开始下载", true);
    ui_widget_add_child(top, st.bdnl);
    ui_widget_add_child(card, top);
    st.pbdnl = prgss();
    ui_widget_add_child(card, st.pbdnl);
    ui_widget_add_child(page, card);
    return page;
}

// 绑定全部界面事件与跨控件联动。
void wireev(AppSt& st) {
    // 标题栏探测：成功后直接进入桌面。
    ui_widget_on_click(st.tbPrb, [](UiWidget, void* ud) { trgprb(*static_cast<AppSt*>(ud), nullptr, true); }, &st);
    ui_widget_on_click(st.tbLog, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        swpage(state, PAGE_SET);
        swsub(state, SET_LOG);
    }, &st);
    ui_widget_on_click(st.tbTrst, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_TRUST); }, &st);
    ui_widget_on_click(st.tbSet, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_SET); }, &st);

    ui_widget_on_click(st.grpHst, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        state.hstOpen = !state.hstOpen;
        navgrpset(state.grpHst, state.hstOpen);
        ui_widget_set_visible(state.hstbox, state.hstOpen ? 1 : 0);
        if (state.win) ui_window_relayout(state.win);
    }, &st);
    ui_widget_on_click(st.grpQck, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        state.qckOpen = !state.qckOpen;
        navgrpset(state.grpQck, state.qckOpen);
        ui_widget_set_visible(state.qcknav, state.qckOpen ? 1 : 0);
        if (state.win) ui_window_relayout(state.win);
    }, &st);

    ui_widget_on_click(st.navAll, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_ALL); }, &st);
    ui_widget_on_click(st.navQuick, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_QUICK); }, &st);
    ui_widget_on_click(st.navTrust, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_TRUST); }, &st);
    ui_widget_on_click(st.navSet, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_SET); }, &st);

    // 首页主行动与 4+1 工具条
    ui_widget_on_click(st.bconn, [](UiWidget, void* ud) { strtjob(*static_cast<AppSt*>(ud), 0, nullptr); }, &st);
    ui_widget_on_click(st.tDnld, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (curprf(state).rdp) {
            swpage(state, PAGE_SET);
            swsub(state, SET_RDP);
            return;
        }
        ui_text_input_set_text(state.inldir2, getin(state.inldir).c_str());
        swpage(state, PAGE_XFER);
    }, &st);
    ui_widget_on_click(st.tPrb, [](UiWidget, void* ud) { trgprb(*static_cast<AppSt*>(ud)); }, &st);
    ui_widget_on_click(st.tTerm, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        pullfrm(state);
        if (curprf(state).rdp) return;
        if (!opnssh(curprf(state))) {
            ui_toast_ex(state.win, L"打开终端失败，请核对地址与用户", 2200, 0, 2, UI_TOAST_ANIM_FADE);
        }
    }, &st);
    ui_widget_on_click(st.tEdit, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_EDIT); }, &st);

    auto openMore = [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const wchar_t* btns[] = {L"探测主机", L"编辑配置", L"查看日志", L"关闭"};
        const int r = ui_msgbox(state.win, L"更多操作", L"选择针对当前主机的操作：", btns, 4, 0, 3, UI_MSGBOX_ICON_INFO);
        if (r == 0) trgprb(state);
        else if (r == 1) swpage(state, PAGE_EDIT);
        else if (r == 2) { swpage(state, PAGE_SET); swsub(state, SET_LOG); }
    };
    ui_widget_on_click(st.hmMore, openMore, &st);
    ui_widget_on_click(st.tMore, openMore, &st);

    // 首页快速启动 + 添加
    ui_widget_on_click(st.qckadd, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const wchar_t* btns[] = {L"低延迟模式", L"高画质模式", L"防窥模式", L"取消"};
        const int r = ui_msgbox(state.win, L"添加快速启动",
                                L"选择要固定到首页的启动预设：\n低延迟为中画质，高画质为无损，防窥遮挡本机画面",
                                btns, 4, 0, 3, UI_MSGBOX_ICON_QUESTION);
        if (r >= 0 && r <= 2) {
            QuickPrf q;
            if (r == 0) { q.name = L"低延迟模式"; q.qual = 3; q.bands = 1; }
            else if (r == 1) { q.name = L"高画质模式"; q.qual = 1; q.bands = 1; q.hdr = true; }
            else { q.name = L"防窥模式"; q.curtain = true; q.bands = 1; }
            state.cfg.quicks.push_back(std::move(q));
            svprfs(state.cfg);
            rbdqck(state);
        }
    }, &st);

    // 全部主机添加
    ui_widget_on_click(st.badd, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        pullfrm(state);
        HostPrf np = defprf();
        np.name = (np.rdp ? L"我的电脑" : L"我的Mac") + std::to_wstring(state.cfg.hosts.size() + 1);
        state.cfg.hosts.push_back(np);
        state.cfg.selidx = static_cast<int>(state.cfg.hosts.size()) - 1;
        svprfs(state.cfg);
        pushfrm(state);
        rbdhsts(state);
        swpage(state, PAGE_EDIT);
    }, &st);

    // 切换协议时替换旧默认端口，保留自定义端口。
    const auto changeProto = [](UiWidget w, int selected, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (state.loading) return;
        const bool quick = w == state.qproto;
        const auto port = quick ? state.qport : state.inport;
        const int previous = selected == 1 ? 5900 : 3389;
        if (getint(port, previous, 1, 65535) == previous)
            ui_text_input_set_text(port, selected == 1 ? L"3389" : L"5900");
        ui_text_input_set_text(quick ? state.qpass : state.inpass, L"");
        if (quick) {
            ui_widget_set_visible(state.qpinrow, selected == 1);
            ui_text_input_set_text(state.qpin, L"");
        } else ui_toggle_set_on_immediate(state.tgcred, 0);
    };
    ui_combobox_on_changed(st.inproto, changeProto, &st);
    ui_combobox_on_changed(st.qproto, changeProto, &st);

    // 快速直连读取自己的协议和目标，不先刷新并清空密码。
    ui_widget_on_click(st.bprb, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const auto p = quickhost(state);
        trgprb(state, &p);
    }, &st);
    ui_widget_on_click(st.qGo, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const auto p = quickhost(state);
        const auto pw = getin(state.qpass);
        if (p.host.empty() || p.user.empty() || getint(state.qport, 0, 1, 65535) == 0) {
            ui_toast_ex(state.win, L"请填写有效的主机地址、端口和账号", 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        if (p.rdp) {
            const auto error = vldlive(p);
            if (!error.empty()) {
                ui_toast_ex(state.win, error.c_str(), 2800, 0, 3, UI_TOAST_ANIM_FADE);
                return;
            }
        }
        if (ui_toggle_get_on(state.qSave) && !state.sess.running.load()) {
            curprf(state) = p;
            pushfrm(state);
        }
        strtjob(state, 0, nullptr, &p, pw);
    }, &st);

    // 信任页清除凭据
    ui_widget_on_click(st.bclrcrd, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        pullfrm(state);
        const auto& p = curprf(state);
        creddel(p.host, p.port);
        ui_toggle_set_on_immediate(state.tgcred, 0);
        updsum(state);
        ui_toast_ex(state.win, L"已移除当前主机保存的凭据", 1800, 0, 1, UI_TOAST_ANIM_FADE);
    }, &st);

    // 设置页签切换与实时保存
    for (int i = 0; i < SET_COUNT; ++i) {
        ui_widget_on_click(st.setTabs[i], [](UiWidget w, void* ud) {
            auto& state = *static_cast<AppSt*>(ud);
            for (int k = 0; k < SET_COUNT; ++k) {
                if (state.setTabs[k] == w) {
                    swsub(state, k);
                    break;
                }
            }
        }, &st);
    }
    auto svImm = [](UiWidget, int, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (!state.loading && !svall(state, false)) {
            ui_toast_ex(state.win, L"设置保存失败", 2000, 0, 3, UI_TOAST_ANIM_FADE);
        }
    };
    const UiWidget setCmb[] = {st.cmwinm, st.cmadp, st.cmqual, st.cmchan, st.cmband,
                               st.cmfmt, st.cmvmode, st.cmmaxbr, st.cmsess, st.cmcurm, st.cmcurst, st.cmdsrc,
                               st.cmvsc, st.cmfps, st.cmaud, st.rd.sizing, st.rd.window,
                               st.rd.fps, st.rd.audio};
    for (UiWidget w : setCmb) ui_combobox_on_changed(w, svImm, &st);
    const UiWidget setTog[] = {st.tgfull, st.tgaltswp, st.tgmin, st.tgclip, st.tgperf,
                               st.tgobs, st.tgcurt, st.tgdrop, st.tgtrust, st.tgalw, st.tgcapkey, st.tgsyncv,
                               st.rd.tcp, st.rd.clipboard, st.rd.observe, st.rd.capture, st.rd.swap, st.rd.mic};
    for (UiWidget w : setTog) ui_toggle_on_changed(w, svImm, &st);
    const auto saveText = [](UiWidget w, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (state.loading) return;
        const bool ok = svall(state, false);
        if (w == state.inldir) ui_text_input_set_text(state.inldir2, curprf(state).locdir.c_str());
        if (w == state.inw) ui_text_input_set_text(w, std::to_wstring(state.cfg.width).c_str());
        if (w == state.inh) ui_text_input_set_text(w, std::to_wstring(state.cfg.height).c_str());
        if (w == state.inret) ui_text_input_set_text(w, std::to_wstring(state.cfg.retries).c_str());
        if (!ok) ui_toast_ex(state.win, L"设置保存失败", 2000, 0, 3, UI_TOAST_ANIM_FADE);
    };
    const UiWidget setText[] = {st.inw, st.inh, st.indisp, st.incthm,
                                st.indrpd, st.inldir, st.inret, st.inexe, st.indll, st.inoff,
                                st.rd.display, st.rd.width, st.rd.height, st.rd.retries, st.rd.drive, st.rd.pin};
    for (const auto w : setText) {
        ui_widget_on_blur(w, saveText, &st);
        ui_widget_on_submit(w, saveText, &st);
    }

    auto onBrw = [](UiWidget btn, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        UiWidget dst = 0;
        bool fld = false;
        const wchar_t* ttl = nullptr;
        if (btn == state.bdir) { dst = state.inldir; fld = true; ttl = L"选择下载保存目录"; }
        else if (btn == state.bdir2) { dst = state.inldir2; fld = true; ttl = L"选择下载保存目录"; }
        else if (btn == state.bexe) { dst = state.inexe; ttl = L"选择 mirrorage.exe"; }
        else if (btn == state.bdll) { dst = state.indll; ttl = L"选择 mirrorage-nvdec-bridge.dll"; }
        else if (btn == state.boff) { dst = state.inoff; ttl = L"选择离线测试码流"; }
        else if (btn == state.bcthm) { dst = state.incthm; fld = true; ttl = L"选择含theme.json的主题目录"; }
        else if (btn == state.rd.browse) { dst = state.rd.drive; fld = true; ttl = L"选择要共享的磁盘根目录或文件夹"; }
        if (!dst) return;
        const auto path = brwsdlg(static_cast<HWND>(ui_window_hwnd(state.win)), fld, ttl);
        if (!path.empty()) {
            ui_text_input_set_text(dst, path.c_str());
            if (dst == state.inldir) ui_text_input_set_text(state.inldir2, path.c_str());
            if (dst == state.inldir2) ui_text_input_set_text(state.inldir, path.c_str());
            svall(state, false);
        }
    };
    ui_widget_on_click(st.bdir, onBrw, &st);
    ui_widget_on_click(st.bdir2, onBrw, &st);
    ui_widget_on_click(st.bexe, onBrw, &st);
    ui_widget_on_click(st.bdll, onBrw, &st);
    ui_widget_on_click(st.boff, onBrw, &st);
    ui_widget_on_click(st.bcthm, onBrw, &st);
    ui_widget_on_click(st.rd.browse, onBrw, &st);

    // 使用同一个后端进程通道导入光标主题，并在诊断页显示结果。
    ui_widget_on_click(st.bcurimp, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (state.sess.running.load()) {
            ui_toast_ex(state.win, L"请先结束当前会话", 2000, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        pullfrm(state);
        if (state.cfg.rustexe.empty()) {
            swsub(state, SET_LOG);
            ui_toast_ex(state.win, L"请先指定后端", 2000, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        const wchar_t* buttons[] = {L"选择文件", L"选择文件夹", L"取消"};
        const int source = ui_msgbox(state.win, L"导入光标主题", L"选择要转换的光标主题来源",
                                    buttons, 3, 0, 2, UI_MSGBOX_ICON_QUESTION);
        if (source != 0 && source != 1) return;
        const HWND hwnd = static_cast<HWND>(ui_window_hwnd(state.win));
        const auto input = brwsdlg(hwnd, source == 1, L"选择光标主题");
        if (input.empty()) return;
        const auto output = brwsdlg(hwnd, true, L"选择空的导出目录");
        if (output.empty()) return;
        std::error_code ec;
        if (!std::filesystem::is_empty(output, ec) || ec) {
            ui_toast_ex(state.win, L"请选择空的导出目录", 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        if (!lchproc(state.sess, state.cfg.rustexe, bldcurimp(input, output), hwnd, false)) {
            ui_toast_ex(state.win, L"无法启动主题导入", 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        addlog(state, L"[启动] 导入光标主题");
        swsub(state, SET_LOG);
    }, &st);

    ui_widget_on_click(st.btestoff, [](UiWidget, void* ud) { strtjob(*static_cast<AppSt*>(ud), 2, nullptr); }, &st);
    ui_widget_on_click(st.bclrlog, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        state.logs.clear();
        ui_text_area_set_text(state.talog, L"");
    }, &st);
    ui_widget_on_click(st.bcpylog, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        std::wstring joined;
        for (size_t i = 0; i < state.logs.size(); ++i) {
            if (i > 0) joined.push_back(L'\n');
            joined += state.logs[i];
        }
        cpytxt(static_cast<HWND>(ui_window_hwnd(state.win)), joined);
        ui_toast_ex(state.win, L"已复制日志", 1500, 0, 1, UI_TOAST_ANIM_FADE);
    }, &st);

    // 编辑页与传输页
    ui_widget_on_click(st.beditBack, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        svall(state, ui_toggle_get_on(state.tgcred) != 0);
        swpage(state, PAGE_HOME);
    }, &st);
    ui_widget_on_click(st.beditSav, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const bool ok = svall(state, ui_toggle_get_on(state.tgcred) != 0);
        ui_toast_ex(state.win, ok ? L"主机配置已保存" : L"保存配置文件失败", 1600, 0, ok ? 1 : 2, UI_TOAST_ANIM_FADE);
        swpage(state, PAGE_HOME);
    }, &st);
    ui_widget_on_click(st.bxferBack, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        curprf(state).macsrc = getin(state.inmsrc);
        curprf(state).locdir = getin(state.inldir2);
        ui_text_input_set_text(state.inldir, curprf(state).locdir.c_str());
        svprfs(state.cfg);
        swpage(state, PAGE_HOME);
    }, &st);
    ui_widget_on_click(st.bdnl, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        curprf(state).macsrc = getin(state.inmsrc);
        curprf(state).locdir = getin(state.inldir2);
        ui_text_input_set_text(state.inldir, curprf(state).locdir.c_str());
        strtjob(state, 1, nullptr);
    }, &st);
}

// 组装整窗控件树。
UiWidget bldui(AppSt& st) {
    st.root = ui_vbox();
    ui_widget_set_bg_color(st.root, {pal::night.r, pal::night.g, pal::night.b, 0.42f});
    ui_widget_set_gap(st.root, 0.0f);

    st.chrome = mktitle(L"Mirrorage");
    st.tbSet = ui_titlebar_add_caption_button(st.chrome, L"");
    ui_titlebar_caption_button_set_svg(st.tbSet, ico::kMenu);
    ui_widget_set_tooltip(st.tbSet, L"设置");
    st.tbTrst = ui_titlebar_add_caption_button(st.chrome, L"");
    ui_titlebar_caption_button_set_svg(st.tbTrst, ico::kUser);
    ui_widget_set_tooltip(st.tbTrst, L"信任主机");
    st.tbLog = ui_titlebar_add_caption_button(st.chrome, L"");
    ui_titlebar_caption_button_set_svg(st.tbLog, ico::kNotif);
    ui_widget_set_tooltip(st.tbLog, L"查看日志");
    st.tbPrb = ui_titlebar_add_caption_button(st.chrome, L"");
    ui_titlebar_caption_button_set_svg(st.tbPrb, ico::kRadar);
    ui_widget_set_tooltip(st.tbPrb, L"探测主机");
    ui_widget_add_child(st.root, st.chrome);

    const UiWidget split = ui_hbox();
    ui_widget_set_expand(split, 1);
    ui_widget_set_gap(split, 0.0f);
    ui_widget_add_child(split, bldside(st));

    st.pane = mkpane();
    st.pages[PAGE_HOME] = bldp0(st);
    st.pages[PAGE_ALL] = bldp1(st);
    st.pages[PAGE_QUICK] = bldp2(st);
    st.pages[PAGE_TRUST] = bldp3(st);
    st.pages[PAGE_SET] = bldp4(st);
    st.pages[PAGE_EDIT] = bldp5(st);
    st.pages[PAGE_XFER] = bldp6(st);
    for (int i = 0; i < 7; ++i) ui_widget_add_child(st.pane, st.pages[i]);
    ui_widget_add_child(split, st.pane);
    ui_widget_add_child(st.root, split);

    wireev(st);
    rbdhsts(st);
    rbdfps(st);
    rbdqck(st);
    pushfrm(st);
    swsub(st, SET_DISP);
    swpage(st, PAGE_HOME);
    // 启动后探测各主机在线态，填充侧栏圆点。
    for (size_t i = 0; i < st.cfg.hosts.size(); ++i) trgprbhost(st, i);
    return st.root;
}

// 自动化验证窗口边框、页面切换、快速启动预设、档案与凭据闭环。
int tstui(AppSt& st) {
    const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    if (!hwnd || (GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_CAPTION)) return 10;

    // 测试无框文字仍可点击，不启动远端连接。
    bool clicked = false;
    ui_widget_on_click(st.bconn, [](UiWidget, void* ud) { *static_cast<bool*>(ud) = true; }, &clicked);
    const int clickResult = ui_debug_click(st.win, st.bconn);
    ui_widget_on_click(st.bconn, nullptr, nullptr);
    if (clickResult || !clicked) return 39;

    wchar_t oldenv[MAX_PATH]{};
    const DWORD oldlen = GetEnvironmentVariableW(L"APPDATA", oldenv, MAX_PATH);
    const auto tmp = std::filesystem::temp_directory_path() /
                     (L"mrg-gui-test-" + std::to_wstring(GetCurrentProcessId()));
    std::error_code ec;
    std::filesystem::create_directories(tmp / L"Mirrorage", ec);
    SetEnvironmentVariableW(L"APPDATA", tmp.c_str());

    AppCfg defc;
    ldprfs(defc);
    if (defc.winmode != 2 || defc.curmode != 0 || defc.capkeys || defc.altswap || defc.curstyl != 0) return 33;
    {
        std::ofstream legacy(appdir() / L"gui_profiles.ini");
        legacy << "[host]\nvirtsz=1920x1080@30\ndispid=76\n";
    }
    AppCfg migrated;
    ldprfs(migrated);
    const auto& host = migrated.hosts.front();
    if (host.dispsrc != DISP_VIRT || host.virtsz != L"1920x1080" || host.maxfps != 30 ||
        host.dispid != L"76")
        return 40;
    st.cfg = AppCfg{};
    st.cfg.hosts.push_back(defprf());
    st.cfg.winmode = 0;
    pushfrm(st);

    if (ui_debug_click(st.win, st.navAll) || !ui_widget_get_visible(st.pages[PAGE_ALL])) return 11;
    if (ui_debug_click(st.win, st.navQuick) || !ui_widget_get_visible(st.pages[PAGE_QUICK])) return 12;
    if (ui_debug_click(st.win, st.navTrust) || !ui_widget_get_visible(st.pages[PAGE_TRUST])) return 13;
    if (ui_debug_click(st.win, st.navSet) || !ui_widget_get_visible(st.pages[PAGE_SET])) return 14;
    // 跟随Mac与现有显示器下不出现虚拟屏字段。
    curprf(st).dispsrc = DISP_FOLLOW;
    pushfrm(st);
    if (ui_widget_get_visible(st.rdisp) || ui_widget_get_visible(st.rvsc) ||
        ui_widget_get_visible(st.rsz)) return 46;
    // 现有显示器只出现显示器ID。
    curprf(st).dispsrc = DISP_ID;
    pushfrm(st);
    if (!ui_widget_get_visible(st.rdisp) || ui_widget_get_visible(st.rvsc) ||
        ui_widget_get_visible(st.rsz)) return 47;
    // 新建虚拟屏出现窗口尺寸与缩放倍率。
    curprf(st).dispsrc = DISP_VIRT;
    pushfrm(st);
    if (ui_widget_get_visible(st.rdisp) || !ui_widget_get_visible(st.rvsc) ||
        !ui_widget_get_visible(st.rsz) || !ui_widget_get_visible(st.rfps)) return 48;
    if (scrltst(st.win, 520.0f, 360.0f, 90.0f) <= 0.0f) return 31;
    if (scrltst(st.win, 520.0f, 360.0f, -90.0f) != 0.0f) return 32;
    if (ui_debug_click(st.win, st.setTabs[SET_INTER]) || !ui_widget_get_visible(st.setPages[SET_INTER])) return 34;
    if (ui_widget_get_enabled(st.tgaltswp) || ui_widget_get_enabled(st.cmcurst)) return 44;
    if (ui_debug_click(st.win, st.tgcapkey)) return 41;
    if (!ui_widget_get_enabled(st.tgaltswp)) return 45;
    if (ui_debug_click(st.win, st.tgaltswp)) return 35;
    AppCfg immload;
    ldprfs(immload);
    if (!immload.capkeys || !immload.altswap) return 36;
    ui_combobox_set_selected(st.cmcurm, 1);
    ui_combobox_set_selected(st.cmcurst, 2);
    if (ui_debug_click(st.win, st.setTabs[SET_AUDIO]) || !ui_widget_get_visible(st.setPages[SET_AUDIO]) ||
        ui_debug_click(st.win, st.tgsyncv)) return 42;
    if (ui_debug_click(st.win, st.setTabs[SET_XFER]) || !ui_widget_get_visible(st.setPages[SET_XFER])) return 15;
    if (ui_debug_click(st.win, st.setTabs[SET_LOG]) || !ui_widget_get_visible(st.setPages[SET_LOG])) return 16;

    if (ui_debug_click(st.win, st.navAll)) return 17;
    if (ui_debug_click(st.win, st.badd) || st.cfg.hosts.size() < 2) return 18;
    const wchar_t* testHost = L"smoke.example.invalid";
    ui_text_input_set_text(st.inhost, testHost);
    ui_text_input_set_text(st.inport, L"5901");
    ui_text_input_set_text(st.inuser, L"example");
    ui_text_input_set_text(st.inpass, L"t3st-p@ss");
    ui_toggle_set_on_immediate(st.tgcred, 1);
    if (!svall(st, true)) return 19;
    if (!credhas(testHost, 5901)) return 20;
    if (!svhost(testHost, 5901, L"deadbeef")) return 21;
    if (fndfp(testHost, 5901) != L"deadbeef") return 22;

    st.cfg.quicks.push_back({L"极速测试", 3, 0, 1, false, false, false});
    svprfs(st.cfg);
    rbdqck(st);
    AppCfg reloaded;
    ldprfs(reloaded);
    if (reloaded.hosts.size() != st.cfg.hosts.size() || reloaded.quicks.size() != st.cfg.quicks.size()) return 23;
    if (reloaded.winmode != 0 || reloaded.curmode != 1 || !reloaded.capkeys ||
        !reloaded.altswap || reloaded.curstyl != 2 || !reloaded.syncvideo) return 37;
    AppCfg shared;
    ldcfg(shared);
    if (shared.curmode != 1 || shared.curstyl != 2 || shared.capkeys || shared.altswap) return 43;
    // 验证协议专属页签、配置和 AppleVNC 共享默认值。
    auto& windows = curprf(st);
    windows.rdp = true;
    windows.port = 3389;
    windows.rd.tcp = true;
    windows.rd.display = L"1920x1080";
    windows.rd.pin = std::wstring(64, L'A');
    pushfrm(st);
    swpage(st, PAGE_SET);
    swsub(st, SET_DISP);
    if (!ui_widget_get_visible(st.setPages[SET_RDP]) || ui_widget_get_visible(st.setTabs[SET_DISP]) ||
        ui_widget_get_visible(st.setPages[SET_DISP]) || !svall(st, false)) return 48;
    AppCfg prefs;
    ldprfs(prefs);
    AppCfg apple;
    ldcfg(apple);
    const auto& saved = prefs.hosts[static_cast<size_t>(prefs.selidx)];
    if (!saved.rdp || saved.port != 3389 || !saved.rd.tcp || saved.rd.display != L"1920x1080" ||
        saved.rd.pin != std::wstring(64, L'A') || apple.hosts.front().port != 5901) return 49;
    creddel(testHost, 5901);

    const auto bar = ui_widget_get_rect(st.chrome);
    const float scale = GetDpiForWindow(hwnd) / 96.0f;
    POINT cap{(LONG)((bar.left + 80) * scale), (LONG)((bar.top + bar.bottom) * 0.5f * scale)};
    if (!ClientToScreen(hwnd, &cap) ||
        SendMessageW(hwnd, WM_NCHITTEST, 0, MAKELPARAM(cap.x, cap.y)) != HTCAPTION) return 24;
    POINT edge{1, (LONG)(120 * scale)};
    if (!ClientToScreen(hwnd, &edge) ||
        SendMessageW(hwnd, WM_NCHITTEST, 0, MAKELPARAM(edge.x, edge.y)) != HTLEFT) return 25;

    const auto minb = ui_widget_find_by_id(st.chrome, "_caption_min");
    const auto maxb = ui_widget_find_by_id(st.chrome, "_caption_max");
    const auto clsb = ui_widget_find_by_id(st.chrome, "_caption_close");
    if (ui_debug_click(st.win, maxb) || !IsZoomed(hwnd)) return 26;
    if (ui_debug_click(st.win, maxb) || IsZoomed(hwnd)) return 27;
    if (ui_debug_click(st.win, minb) || !IsIconic(hwnd)) return 28;
    ShowWindow(hwnd, SW_RESTORE);
    if (ui_debug_click(st.win, clsb)) return 29;
    ui_debug_pump();

    if (oldlen > 0 && oldlen < MAX_PATH) SetEnvironmentVariableW(L"APPDATA", oldenv);
    std::filesystem::remove_all(tmp, ec);
    return IsWindow(hwnd) ? 30 : 0;
}

}  // namespace

// 初始化并启动桌面端 GUI 或执行自动化自检与分页截图。
int runapp(const wchar_t* args) {
    atcdsk();
    if (ui_init_with_theme(UI_THEME_DARK) != 0) return 1;
    const bool haveWalls = regwalls();

    AppSt st;
    g_app = &st;
    ldprfs(st.cfg);
    fndbin(st.cfg);
    st.adps = enumadp();
    st.auds = enumaud();
    if (!st.cfg.auddev.empty() &&
        std::none_of(st.auds.begin(), st.auds.end(), [&](const AudDev& a) { return a.id == st.cfg.auddev; })) {
        st.auds.push_back({st.cfg.auddev, L"已保存设备（当前不可用）"});
    }

    UiWindowConfig cfg{};
    cfg.title = L"Mirrorage";
    cfg.width = 920;
    cfg.height = 680;
    cfg.system_frame = 0;
    cfg.resizable = 1;
    cfg.skip_animation = 1;
    st.win = ui_window_create(&cfg);
    if (!st.win) {
        ui_shutdown();
        return 2;
    }

    ui_window_set_default_font(st.win, L"Microsoft YaHei UI");
    ui_theme_set_accent(pal::primary);
    ui_window_set_background_mode(st.win, 1);
    setcomp(st.win);
    settabnav(st.win);
    ui_window_set_min_size(st.win, 860, 620);
    ui_window_set_root(st.win, bldui(st));

    const HWND hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    if (hwnd) {
        aplacr(hwnd, true);
        SetWindowSubclass(hwnd, subprc, 1, reinterpret_cast<DWORD_PTR>(&st));
    }
    ui_window_on_close(st.win, [](UiWindow, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        stpproc(state.sess);
        // 传输页输入未点返回时也要落盘。
        if (!state.loading && state.curpage == PAGE_XFER) {
            auto& p = curprf(state);
            p.macsrc = getin(state.inmsrc);
            const auto dir = getin(state.inldir2);
            if (!dir.empty()) p.locdir = dir;
            svprfs(state.cfg);
        }
    }, &st);

    int res = 0;
    const std::wstring wargs = args ? trmstr(args) : std::wstring{};
    if (wargs == L"--self-test") {
        ui_window_prepare_rt(st.win);
        res = haveWalls ? tstui(st) : 38;
    } else if (wargs.rfind(L"--screenshot", 0) == 0) {
        int pg = 0;
        std::wstring out;
        if (wargs.rfind(L"--screenshot=", 0) == 0) {
            out = wargs.substr(13);
        } else if (wargs.size() > 14 && wargs[12] >= L'0' && wargs[12] <= L'6' && wargs[13] == L'=') {
            pg = wargs[12] - L'0';
            out = wargs.substr(14);
        }
        if (out.size() >= 2 && out.front() == L'"' && out.back() == L'"') {
            out = out.substr(1, out.size() - 2);
        }
        swpage(st, pg);
        ui_window_prepare_rt(st.win);
        res = ui_debug_screenshot(st.win, out.c_str());
    } else {
        ui_window_show_immediate(st.win);
        res = ui_run();
    }
    ui_shutdown();
    return res;
}

}  // namespace mrg
