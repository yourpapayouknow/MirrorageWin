#include "head.h"
#include "app_l10n.h"
#include "moon_backend.h"
#include "moon_wire.h"
#include "moon_file_view.h"
#include "moon_usb.h"
#include "about.h"
#include "diagnostics.h"
#include "test_isolation.h"
#include "ui_context.h"

#include "moon_discovery.h"
#include <bcrypt.h>
#include <shellapi.h>
#pragma comment(lib, "bcrypt.lib")

namespace mrg {
namespace {

UiWidget localCombo(const wchar_t* const* opts,int count) {
    if (!opts || count<=0) return cmbbx(nullptr,0);
    std::vector<const wchar_t*> values; values.reserve(count);
    for(int i=0;i<count;++i) values.push_back(tx(opts[i]));
    return cmbbx(values.data(),count);
}

constexpr UINT kMoonDisplayCaps = WM_APP + 217;
constexpr UINT kAvatarUpdated = WM_APP + 234;
constexpr UINT kReleaseDetached = WM_APP + 235;
constexpr UINT_PTR kVisibleHostTimer = 0x4d524701;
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
constexpr const wchar_t* kProtocol[] = {L"AppleVNC", L"RDP", L"Moonlight / Sunshine"};
constexpr const wchar_t* kRdpSizing[] = {L"动态分辨率", L"等比适配", L"原始大小（可滚动）"};
enum SetTab { SET_DISP, SET_INTER, SET_AUDIO, SET_XFER, SET_SEC, SET_RDP, SET_MOON_VIDEO, SET_MOON_DISPLAY, SET_MOON_IO, SET_MOON_NET, SET_COUNT };
constexpr const wchar_t* kSetTabs[SET_COUNT] = {L"显示", L"交互", L"音频", L"文件", L"安全", L"RDP", L"画质", L"显示", L"声音与输入", L"网络与主机"};
enum AppTab { APP_GENERAL, APP_ADVANCED, APP_ABOUT, APP_DIAG, APP_LEGAL, APP_TAB_COUNT };
constexpr int kPollSeconds[]={-1,0,30,60,120,300};

enum PageId {
    PAGE_HOME = 0,
    PAGE_ALL = 1,
    PAGE_QUICK = 2,
    PAGE_TRUST = 3,
    PAGE_SET = 4,
    PAGE_EDIT = 5,
    PAGE_XFER = 6,
    PAGE_APP = 7,
    PAGE_COUNT,
};

struct AppSt {
    UiWindow win = 0;
    UiWidget root = 0;
    UiWidget chrome = 0;
    UiWidget pane = 0;
    UiWidget pages[PAGE_COUNT]{};
    int curpage = -1;
    int cursub = 0;
    std::vector<UiWidget> detached;

    // 标题栏快捷按键
    UiWidget tbSet = 0;
    UiWidget appDiag=0, appBack=0;
    UiWidget appStart=0,appRestore=0,appPoll=0,appRefresh=0,appLang=0;
    UiWidget appTabs[APP_LEGAL]{};
    UiWidget appTerms=0,appPrivacy=0,termsRow=0,privacyRow=0,legalBack=0,legalTitle=0,legalBody=0;
    UiWidget authorLink=0,repoLink=0,contactLink=0,authorRow=0,repoRow=0;
    std::wstring legalGeo, testGeo, lastExternal, testWorkerLocale;
    bool testGeoActive=false;
    UINT pollMs=0;
    UiWidget appPages[APP_TAB_COUNT]{};
    int appSub = APP_GENERAL;
    bool titleMaximized = false;
    bool windowReadyForPersistence=false;
    UiWidget avatar = 0;
    bool avatarPending = false;
    bool isolatedTest = false;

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
    UiWidget bexportlog = 0;
    UiWidget talog = 0;

    // 编辑主机（PAGE_EDIT）
    UiWidget beditBack = 0;
    UiWidget beditSav = 0;
    UiWidget inname = 0;
    UiWidget inhost = 0;
    UiWidget inproto = 0;
    UiWidget discoverMoon = 0, foundRow = 0, foundList = 0, applyFound = 0;
    std::vector<MoonLanHost> foundHosts;
    UINT_PTR discoverGeneration = 0;
    bool discovering = false;
    std::wstring suggestedHost;
    int suggestedPort = 47989;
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

    struct {
        struct Opt { std::wstring key; UiWidget widget; int kind, initial, lo, hi; };
        std::vector<Opt> options;
        UiWidget mac{}, wake{}, revoke{}, output{}, targets{}, findDisplays{}, displayStatus{}, resetOutput{};
        UiWidget fecMode{}, fecValue{}, fecValueRow{};
        UiWidget physical{}, outputRow{}, targetsRow{}, physicalStatus{}, checkPhysical{};
        bool physicalApi=false, physicalKnown=false, physicalSupported=false;
        std::vector<MoonDisplay> screens;
        int displayApi = -1;
        UiWidget panel{}, state{}, grid{}, refresh{}, pair{}, quit{}, edit{}, pairBox{}, pairStatus{}, disconnect{};
        struct Gallery { MoonReply data; unsigned pending=0; bool attempted=false; };
        std::map<std::wstring,Gallery> galleries;
        unsigned galleryTicket=0;
        std::vector<UiWidget> rows, cards;
        std::vector<std::wstring> art;
        int currentGame=-1, columns=0;
        bool gridDirty=true;
        bool saveOnPair=false;
        std::wstring verifiedPeer;
        UiWidget width{}, height{}, fps{}, bitrate{}, codec{}, decoder{}, window{}, audio{};
        UiWidget hdr{}, yuv444{}, vsync{}, hostAudio{}, stats{};
        UiWidget userRow{}, passRow{}, credRow{}, sepDnld{}, sepTerm{};
        std::vector<std::wstring> names;
        std::vector<int> appIds;
        std::wstring peer;
        bool busy = false;
        unsigned generation = 0;
        bool lastAppsOk = false;
        bool probeOk = false;
    } ml;
    MoonFileView moonFiles;
    AppCfg cfg;
    std::unique_ptr<HostPrf> draft;
    int editedMoonHost=-1;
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
};

// 读取单行输入并裁剪空白。
std::wstring getin(UiWidget w) {
    const wchar_t* s = ui_text_input_get_text(w);
    return s ? trmstr(s) : std::wstring{};
}

// 解析正整数区间输入。
int boundedInt(const std::wstring& s, int fb, int lo, int hi) {
    if (s.empty()) return fb;
    try {
        size_t pos = 0;
        const int v = std::stoi(s, &pos);
        if (pos == s.size() && v >= lo && v <= hi) return v;
    } catch (...) {}
    return fb;
}

int getint(UiWidget w,int fb,int lo,int hi){return boundedInt(getin(w),fb,lo,hi);}

int moonNumber(UiWidget w, int previous, int lo, int hi) {
    const auto value = getint(w,previous,lo,hi);
    const auto shown = std::to_wstring(value);
    if(getin(w)!=shown) ui_text_input_set_text(w,shown.c_str());
    return value;
}

// 取得当前选中主机档案引用。
HostPrf& curprf(AppSt& st) {
    if (st.draft) return *st.draft;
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

// 复用现有后台日志入口，但只记录已识别的结构化安全事件。
void refreshLog(AppSt& st) {
    if(st.talog)ui_text_area_set_text(st.talog,diagnostics::recentLogs().c_str());
}
void logEvent(AppSt& st,diagnostics::Event event,int code=0){
    if(diagnostics::record(event,code)&&st.curpage==PAGE_APP&&st.appSub==APP_DIAG)refreshLog(st);
}
void addlog(AppSt& st, const std::wstring& line) {
    if(diagnostics::recordLine(line)&&st.curpage==PAGE_APP&&st.appSub==APP_DIAG)refreshLog(st);
}

enum class MoonAction { configure, pair, status, quit, displays };
void loadGallery(AppSt& st,bool update=false);
void moonAction(AppSt& st,MoonAction action);
void rbdhsts(AppSt& st);
void rbdfps(AppSt& st);
void rbdqck(AppSt& st);
void swpage(AppSt& st, int page);
void swsub(AppSt& st, int sub);
void swapp(AppSt& st, int sub);
bool svall(AppSt& st, bool savecred);
void strtjob(AppSt& st, int kind, const QuickPrf* qck, const HostPrf* direct = nullptr,
             const std::wstring& directpass = {});
void trgprb(AppSt& st, const HostPrf* direct = nullptr, bool hold = false);
void trgprbhost(AppSt& st, size_t idx,bool force=false);
void scheduleHostPolling(AppSt& st);
void saveMainWindow(AppSt& st);
constexpr int startPage(int choice){return choice==1?PAGE_ALL:choice==2?PAGE_QUICK:PAGE_HOME;}
std::wstring probeKey(const HostPrf& p) {
    return std::to_wstring(p.moon?2:p.rdp?1:0)+L"|"+std::to_wstring(p.port)+L"|"+p.host;
}

// 读取主机在线态，会话中的主机视为在线。
int hoststate(const AppSt& st, size_t idx) {
    if (idx < st.cfg.hosts.size() && st.sess.running.load()) {
        const auto& p=st.cfg.hosts[idx];
        if (p.host==st.seshost && p.port==st.sesport && p.moon==st.sess.moonSession && p.rdp==st.sesRdp)
            return 1;
    }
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
    moonFileReset(st.moonFiles,p.moon?moonPeer(p.host,p.port):L"");
    const bool hascred = credhas(p.host, p.port);

    if (st.hmTitle) ui_label_set_text(st.hmTitle, p.name.c_str());
    if (st.hero) herowall(st.hero, p.moon ? 2 : p.rdp ? 1 : 0);
    if (st.settitle) ui_label_set_text(st.settitle, p.moon ? tr(L"Moonlight设置",L"Moonlight settings") : p.rdp ? tx(L"RDP设置") : tx(L"AppleVNC设置"));
    if (st.sethost) ui_label_set_text(st.sethost, p.name.c_str());
    if(st.ml.disconnect)ui_widget_set_visible(st.ml.disconnect,p.moon && st.sess.running.load() && st.sess.moonSession && p.host==st.seshost && p.port==st.sesport);
    if (st.bconn) {
        const wchar_t* btnTxt = tx(L"进入桌面");
        if (st.sess.running.load()) {
            btnTxt = st.sess.connecting.load() && !st.sesStage.empty() ? st.sesStage.c_str() : tx(L"停止会话");
        }
        ui_label_set_text(st.bconn, btnTxt);
    }

    const std::wstring eng = st.sess.running.load() && st.sess.connecting.load() && !st.sesStage.empty()
                                 ? st.sesStage
                                 : (st.cfg.rustexe.empty() ? tx(L"后端未定位") : tx(L"后端就绪"));
    welltxt(st.qEngine, eng);
    const auto adp = std::find_if(st.adps.begin(), st.adps.end(), [&](const AdpInfo& a) { return a.index == st.cfg.adapter; });
    const std::wstring adpn = adp != st.adps.end() ? adp->name : tx(L"默认DXGI适配器");
    welltxt(st.qAdp, adpn);

    const std::wstring csum = p.moon ? tx(L"Moonlight 使用配对证书 · ") + p.host : (hascred ? tx(L"已存凭据 · ") : tx(L"未存凭据 · ")) + p.host + L":" + std::to_wstring(p.port);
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

// 局域网查找只填充「添加主机」草稿；它本身不是建档入口。
bool moonAddForm(const AppSt& st) {
    return st.curpage==PAGE_EDIT && st.draft && st.editedMoonHost<0 && ui_combobox_get_selected(st.inproto)==2;
}

void syncLookup(AppSt& st) {
    const bool show=moonAddForm(st);
    ui_widget_set_visible(st.discoverMoon,show);
    ui_widget_set_enabled(st.discoverMoon,show && !st.discovering && !st.ml.busy);
    ui_widget_set_visible(st.foundRow,show && !st.foundHosts.empty());
    ui_widget_set_enabled(st.applyFound,!st.ml.busy);
}

void resetLookup(AppSt& st) {
    ++st.discoverGeneration;
    st.discovering=false;
    st.foundHosts.clear();
    syncLookup(st);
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
    const auto& moon = st.ml;
    const auto chosen = [&](const wchar_t* key, const wchar_t* normal=L"false") {
        const auto it=p.ml.advanced.find(key); return it==p.ml.advanced.end()?std::wstring(normal):it->second;
    };
    const auto on=[&](const wchar_t* key) {const auto value=chosen(key);return value==L"true" || value==L"1";};
    enable(moon.width,!on(L"followScreenResolution"));
    enable(moon.height,!on(L"followScreenResolution"));
    enable(moon.fps,!on(L"followScreenFps"));
    for(const auto& o:moon.options) {
        bool active=true;
        if (o.key==L"screencombinationmode") active=p.ml.physicalMode==0; // A forced privacy/physical mode owns the remote display policy.
        else if (o.key==L"remotewidth"||o.key==L"remoteheight") active=on(L"remoteresolution");
        else if(o.key==L"remotefpsrate") active=on(L"remotefps");
        else if(o.key==L"streamresolutionscaleratio") active=on(L"streamresolutionscale");
        else if(o.key==L"hdrmode"||o.key==L"hdrbrightnessmode") active=p.ml.hdr;
        else if(o.key==L"hdrmaxbrightness"||o.key==L"hdrminbrightness"||o.key==L"hdrmaxaveragebrightness")
            active=p.ml.hdr && chosen(L"hdrbrightnessmode",L"0")==L"2";
        else if(o.key==L"dualSenseHapticsMode" || o.key==L"dualSenseBtHapticsGain") active=false; // HD/PCM output has no native transport yet.
        enable(o.widget,active);
    }
    const bool physicalAllowed=moon.physicalApi && moon.lastAppsOk && moon.physicalKnown && moon.physicalSupported;
    const bool overrideOutput=p.ml.physicalMode>0;
    enable(moon.physical,physicalAllowed && !moon.busy);
    enable(moon.checkPhysical,moon.physicalApi && !moon.busy);
    ui_widget_set_visible(moon.outputRow,!overrideOutput);
    ui_widget_set_visible(moon.targetsRow,!overrideOutput);
    ui_widget_set_visible(moon.resetOutput,(moon.displayApi==0 && p.ml.output!=0) || (overrideOutput && !physicalAllowed));
    iwmeiui::tooltip(moon.physicalStatus,overrideOutput?
        tx(L"已选择虚拟输出，连接时会改变远端物理屏状态。"):!moon.physicalApi?
        tx(L"跟随主机。此模式需要兼容的服务端。"):!moon.lastAppsOk||!moon.physicalKnown?
        tx(L"默认保持主机屏幕。配对后可检查主机能力。"):!moon.physicalSupported?
        tx(L"当前主机没有提供物理屏控制扩展。"):tx(L"该主机支持熄屏或显示隐私画面，开启会强制使用虚拟屏。"));
    ui_label_set_text(moon.physicalStatus,overrideOutput?tr(L"虚拟屏输出",L"Virtual output"):
        !moon.physicalApi?tr(L"扩展不可用",L"Unavailable"):
        !moon.lastAppsOk||!moon.physicalKnown?tr(L"待核对",L"Not checked"):
        !moon.physicalSupported?tr(L"主机不支持",L"Unsupported"):tr(L"支持",L"Supported"));
    ui_widget_set_enabled(moon.output,moon.displayApi==1);
    ui_widget_set_enabled(moon.findDisplays,moon.displayApi==1 && moon.lastAppsOk && !moon.busy);
    ui_widget_set_enabled(moon.targets,moon.displayApi==1 && p.ml.output==2 && !moon.screens.empty());
    ui_widget_set_visible(moon.fecValueRow,ui_combobox_get_selected(moon.fecMode)==2);
    if (st.tTerm) ui_widget_set_enabled(st.tTerm, !p.rdp);
    if (st.tTerm) ui_widget_set_opacity(st.tTerm, p.rdp ? 0.42f : 1.0f);
    if (st.qcksec) ui_widget_set_visible(st.qcksec, !p.rdp && !p.moon);
    ui_widget_set_visible(st.ml.panel, p.moon);
    ui_widget_set_visible(st.hero, !p.moon);
    ui_widget_set_visible(st.ml.pairBox,p.moon);
    syncLookup(st);
    ui_widget_set_visible(st.ml.quit,p.moon && st.ml.currentGame>0);
    for (auto row : {st.ml.userRow, st.ml.passRow, st.ml.credRow, st.tTerm, st.tDnld, st.ml.sepTerm, st.ml.sepDnld})
        ui_widget_set_visible(row, !p.moon);
    ui_widget_set_enabled(st.bclrcrd, !p.moon);
}

// 从界面控件回写当前档案与全局配置。
void pullfrm(AppSt& st) {
    if (st.loading) return;
    auto& p = curprf(st);

    if (const auto s = getin(st.inname); !s.empty()) p.name = s;
    const auto host = getin(st.inhost);
    const bool rdp = ui_combobox_get_selected(st.inproto) == 1;
    const bool moon = ui_combobox_get_selected(st.inproto) == 2;
    const int port = getint(st.inport, p.port, 1, 65535);
    const bool endpointChanged = p.host != host || p.port != port || p.rdp != rdp || p.moon != moon;
    p.host = host;
    p.rdp = rdp;
    p.moon = moon;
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

    if (p.moon) {
        auto& m = p.ml;
        m.mac = getin(st.ml.mac);
        if (st.ml.displayApi==1) {
            m.output=rdsel(st.ml.output,0,2,m.output);
            const auto idx=ui_combobox_get_selected(st.ml.targets);
            if(m.output==2 && idx>0 && static_cast<size_t>(idx)<=st.ml.screens.size())m.displayTarget=st.ml.screens[static_cast<size_t>(idx-1)].target;
            else if(m.output==2 && idx==0 && !st.ml.screens.empty())m.displayTarget.clear();
        }
        const int previousMode=m.physicalMode;
        if (st.ml.physicalApi && st.ml.lastAppsOk && st.ml.physicalKnown && st.ml.physicalSupported)
            m.physicalMode=rdsel(st.ml.physical,0,2,m.physicalMode);
        if(m.physicalMode>0 || previousMode!=m.physicalMode){
            m.output=m.physicalMode>0?1:0; m.displayTarget.clear();
            st.loading=true; ui_combobox_set_selected(st.ml.output,m.output); st.loading=false;
        }
        const auto fecMode=ui_combobox_get_selected(st.ml.fecMode);
        const auto oldFec=m.advanced.find(L"fixedFecPercentage");int savedFec=20;
        if(oldFec!=m.advanced.end())savedFec=boundedInt(oldFec->second,20,0,100);
        const auto fec=moonNumber(st.ml.fecValue,std::clamp(savedFec,0,100),0,100);
        m.advanced[L"fixedFecPercentage"]=std::to_wstring(fec);
        m.advanced[L"fecPercentage"]=std::to_wstring(fecMode==0?-2:fecMode==1?-1:fec);
        m.width = moonNumber(st.ml.width, m.width, 128, 16384);
        m.height = moonNumber(st.ml.height, m.height, 128, 16384);
        m.fps = moonNumber(st.ml.fps, m.fps, 10, 480);
        m.bitrate = moonNumber(st.ml.bitrate, m.bitrate, 500, 800000);
        m.codec = rdsel(st.ml.codec, 0, 4, m.codec);
        m.decoder = rdsel(st.ml.decoder, 0, 2, m.decoder);
        m.window = rdsel(st.ml.window, 0, 2, m.window);
        m.audio = rdsel(st.ml.audio, 0, 3, m.audio);
        m.hdr = ui_toggle_get_on(st.ml.hdr) != 0;
        m.yuv444 = ui_toggle_get_on(st.ml.yuv444) != 0;
        m.vsync = ui_toggle_get_on(st.ml.vsync) != 0;
        m.hostAudio = ui_toggle_get_on(st.ml.hostAudio) != 0;
        m.stats = ui_toggle_get_on(st.ml.stats) != 0;
        for (const auto& o : st.ml.options) {
            if (o.kind == 0) m.advanced[o.key] = ui_toggle_get_on(o.widget) ? L"true" : L"false";
            else if (o.kind == 1) {
                int previous=o.initial;const auto it=m.advanced.find(o.key);
                if(it!=m.advanced.end())previous=boundedInt(it->second,o.initial,o.lo,o.hi);
                int val=moonNumber(o.widget,std::clamp(previous,o.lo,o.hi),o.lo,o.hi);
                if (o.key==L"packetsize" && val!=0 && val<1024) {
                    val=previous>=1024 && previous<=65504 ? previous : 0;
                    ui_text_input_set_text(o.widget,std::to_wstring(val).c_str());
                    ui_toast_ex(st.win,tx(L"包大小请输入 0 或 1024 至 65504 字节；已保留原值"),2400,0,2,UI_TOAST_ANIM_FADE);
                }
                if(o.key==L"packetsize" && val>0 && val%16!=0){
                    val=val/16*16;ui_text_input_set_text(o.widget,std::to_wstring(val).c_str());
                }
                m.advanced[o.key] = std::to_wstring(val);
            }
            else if(o.kind==3) {
                const auto text=getin(o.widget);
                wchar_t* end=nullptr;
                const double val=std::wcstod(text.c_str(),&end);
                const double floor=o.key==L"hdrminbrightness"?0.0:1.0;
                if(!text.empty() && text.size()<=24 && text.find_first_not_of(L"0123456789.")==std::wstring::npos &&
                    end==text.c_str()+text.size() && std::isfinite(val) && val>=floor && val<=o.hi) m.advanced[o.key]=text;
                else {
                    const auto old=m.advanced.find(o.key);
                    const std::wstring fallback=o.key==L"hdrminbrightness"?L"0.001":std::to_wstring(o.initial);
                    ui_text_input_set_text(o.widget,(old==m.advanced.end()?fallback:old->second).c_str());
                    ui_toast_ex(st.win,tx(L"请输入范围内的亮度数值，已保留原值"),2400,0,2,UI_TOAST_ANIM_FADE);
                }
            } else {
                const int i=ui_combobox_get_selected(o.widget);
                // V+ removed gamepad exit combination #1; real values are 0,2,3,4,5,6.
                m.advanced[o.key]=std::to_wstring(o.key==L"gamepadquitcombo"&&i>0?i+1:o.lo+i);
            }
        }
    }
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

// The title is presentation only. Enhanced Sunshine launches use the stable host app ID.
struct MoonNameLess {
    bool operator()(const std::wstring& a,const std::wstring& b) const {
        return CompareStringOrdinal(a.c_str(),-1,b.c_str(),-1,TRUE)==CSTR_LESS_THAN;
    }
};
bool sameAppName(const std::wstring& a,const std::wstring& b) {
    return CompareStringOrdinal(a.c_str(),-1,b.c_str(),-1,TRUE)==CSTR_EQUAL;
}
int savedMoonApp(const AppSt& st,const MoonOpts& saved) {
    const auto& u=st.ml;
    int selected=-1;
    for(size_t i=0;i<u.names.size();++i) {
        if(saved.appId>0 && u.appIds[i]==saved.appId)return static_cast<int>(i);
        if(saved.appId==0 && !saved.app.empty() && sameAppName(saved.app,u.names[i])){
            if(selected>=0)return -1;
            selected=static_cast<int>(i);
        }
    }
    return selected;
}
// Only actionable status (loading, empty or error) occupies gallery space.
void galleryStatus(AppSt& st, const wchar_t* text) {
    ui_label_set_text(st.ml.state,text ? text : L"");
    ui_widget_set_visible(st.ml.state,text && *text);
}

void selectMoonApp(AppSt& st,int row) {
    if(st.loading || !curprf(st).moon || row<0 || static_cast<size_t>(row)>st.ml.names.size())return;
    auto& m=curprf(st).ml;
    m.app.clear();m.appId=0;
    if(row>0){
        const size_t i=static_cast<size_t>(row-1);
        const auto& name=st.ml.names[i];
        if(st.ml.appIds[i]==0 && std::count_if(st.ml.names.begin(),st.ml.names.end(),
                 [&](const auto& item){return sameAppName(item,name);})>1) {
            // No unambiguous launch target in legacy catalogs.
            galleryStatus(st,tx(L"主机返回了同名应用且缺少应用 ID，无法区分。"));
        }else{m.app=name;m.appId=st.ml.appIds[i];}
    }
    if(!st.draft)svprfs(st.cfg);
}
// CoreUI's destroy releases one handle, not its descendants. The row is
// detached immediately, but its handles live until the current click returns.
void detachOwned(AppSt& st,UiWidget parent,UiWidget child) {
    if(!child)return;
    ui_widget_remove_child(parent,child);
    if(st.detached.empty())PostMessageW(static_cast<HWND>(ui_window_hwnd(st.win)),kReleaseDetached,0,0);
    st.detached.push_back(child);
}
void releaseOwned(ui::Widget* widget) {
    if(!widget)return;
    auto& handles=ui::GetContext().handles;
    for(const auto& child:widget->Children())releaseOwned(child.get());
    if(const auto h=handles.FindHandle(widget))handles.Remove(h);
}
void releaseDetached(AppSt& st){
    auto old=std::move(st.detached);st.detached.clear();
    for(const auto h:old){
        auto root=ui::GetContext().handles.Lookup(h);
        if(root)releaseOwned(root.get());
    }
}
void clearMoonGrid(AppSt& st){
    auto& u=st.ml;
    for(const auto row:u.rows)detachOwned(st,u.grid,row);
    u.rows.clear();u.cards.clear();u.gridDirty=true;
}
void rebuildMoonGrid(AppSt& st,bool force=true) {
    auto& u=st.ml;
    if(!u.grid)return;
    if(st.curpage!=PAGE_HOME||!curprf(st).moon){u.gridDirty=true;if(u.names.empty())clearMoonGrid(st);return;}
    RECT rc{};const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    GetClientRect(hwnd,&rc);
    const int cols=std::max(1,static_cast<int>(((rc.right-rc.left)*96.0/std::max(96u,GetDpiForWindow(hwnd))-340)/144));
    if(!force && !u.gridDirty && cols==u.columns)return;
    u.columns=cols;clearMoonGrid(st);u.gridDirty=false;
    std::map<std::wstring,int,MoonNameLess> counts;
    for(auto& name:u.names)++counts[name];
    for(size_t i=0;i<u.names.size();++i){
        if(i%cols==0){auto row=mkhbox(12);ui_widget_set_height(row,204);ui_widget_add_child(u.grid,row);u.rows.push_back(row);}
        const auto id=u.appIds[i];
        const auto title=counts[u.names[i]]>1&&id>0?u.names[i]+L" · #"+std::to_wstring(id):u.names[i];
        const bool running=id>0 && id==u.currentGame;
        auto card=moonPoster(title,i<u.art.size()?u.art[i]:L"",running,hwnd);
        ui_widget_set_id(card,("moon-app-"+std::to_string(id)).c_str());
        iwmeiui::tooltip(card,((running?tx(L"继续串流："):tx(L"开始串流："))+title).c_str());
        ui_widget_set_enabled(card,id>0 || counts[u.names[i]]==1);
        ui_widget_on_click(card,[](UiWidget w,void* ud){
            auto& state=*static_cast<AppSt*>(ud);auto& m=state.ml;
            if(state.curpage!=PAGE_HOME||!curprf(state).moon||!m.lastAppsOk||m.peer!=moonPeer(curprf(state).host,curprf(state).port))return;
            if(state.sess.running.load()){ui_toast_ex(state.win,tx(L"请先断开当前串流会话"),2500,0,2,UI_TOAST_ANIM_FADE);return;}
            auto it=std::find(m.cards.begin(),m.cards.end(),w);if(it==m.cards.end())return;
            selectMoonApp(state,1+static_cast<int>(it-m.cards.begin()));
            if(!curprf(state).ml.app.empty())strtjob(state,0,nullptr);
        },&st);
        ui_widget_add_child(u.rows.back(),card);u.cards.push_back(card);
    }
    ui_widget_set_visible(u.quit,u.currentGame>0);
    ui_window_relayout(st.win);
}
void setMoonRunning(AppSt& st,int game){
    auto& u=st.ml;
    const int previous=u.currentGame;if(game==previous)return;
    u.currentGame=game;
    if(u.gridDirty||u.cards.size()!=u.appIds.size()){rebuildMoonGrid(st);return;}
    for(size_t i=0;i<u.cards.size();++i){
        const int id=u.appIds[i];
        if(id<=0||(id!=previous&&id!=game))continue;
        const bool active=id==game;
        moonPosterSetRunning(u.cards[i],active);
        const auto& name=u.names[i];
        const auto duplicate=std::count_if(u.names.begin(),u.names.end(),[&](const auto& other){return sameAppName(name,other);})>1;
        const auto title=duplicate?name+L" · #"+std::to_wstring(id):name;
        iwmeiui::tooltip(u.cards[i],((active?tx(L"继续串流："):tx(L"开始串流："))+title).c_str());
    }
    ui_widget_set_visible(u.quit,game>0);ui_window_relayout(st.win);
}
void acceptMoonCatalog(AppSt& st,const MoonReply& r) {
    auto& u=st.ml;
    auto& m=curprf(st).ml;
    u.names=r.apps; u.appIds=r.appIds;
    u.appIds.resize(u.names.size(),0);
    u.art=r.appArtPaths;u.currentGame=r.currentGame;
    const int selected=savedMoonApp(st,m);
    if(selected>=0){
        const size_t i=static_cast<size_t>(selected);
        m.app=u.names[i]; m.appId=u.appIds[i];
    }else{
        m.app.clear(); m.appId=0;
    }
    galleryStatus(st,u.names.empty()?tx(L"主机未发布应用，请先在 Sunshine 添加桌面或游戏。"):nullptr);
    u.lastAppsOk=true;u.verifiedPeer=u.peer;
    rebuildMoonGrid(st);
    if(!st.draft)svprfs(st.cfg);
}

// 把内存配置同步至所有页与表单控件。
void pushMoonScreens(AppSt& st,const MoonOpts& m){
    auto& ui=st.ml;int selected=0;
    std::vector<std::wstring> labels{tx(L"请选择显示器")};
    for(size_t i=0;i<ui.screens.size();++i){
        labels.push_back(ui.screens[i].name);
        if(ui.screens[i].target==m.displayTarget)selected=static_cast<int>(i)+1;
    }
    cmbitms(ui.targets,labels,selected);
}
void pushfrm(AppSt& st) {
    st.loading = true;
    const auto& p = curprf(st);

    ui_combobox_set_selected(st.appLang,st.cfg.language);
    ui_combobox_set_selected(st.appStart,st.cfg.startupPage);
    ui_toggle_set_on_immediate(st.appRestore,st.cfg.restoreMainWindow?1:0);
    for(int i=0;i<static_cast<int>(std::size(kPollSeconds));++i)if(kPollSeconds[i]==st.cfg.hostPollSeconds)ui_combobox_set_selected(st.appPoll,i);
    auto& ui = st.ml;
    const auto& m = p.ml;
    const auto peer = p.moon ? moonPeer(p.host, p.port) : std::wstring{};
    if (ui.peer != peer) {
        clearMoonGrid(st);
        ++ui.generation;
        ui.busy = false;
        ui.peer = peer;
        ui.names.clear(); ui.appIds.clear(); ui.art.clear();ui.currentGame=-1;ui.verifiedPeer.clear();ui.saveOnPair=false;ui.lastAppsOk=false; ui.physicalKnown=false; ui.physicalSupported=false;
        ui.screens.clear();
        ui_label_set_text(ui.displayStatus,tr(L"待读取",L"Not loaded"));
        if (!m.displayTarget.empty()) ui.screens.push_back({m.displayTarget,m.displayTarget});
        const auto it=ui.galleries.find(peer);
        const bool cached=it!=ui.galleries.end() && it->second.data.ok;
        if(cached){
            const auto& r=it->second.data;
            ui.names=r.apps;ui.appIds=r.appIds;ui.appIds.resize(ui.names.size());ui.art=r.appArtPaths;
            ui.currentGame=r.currentGame;ui.lastAppsOk=true;ui.verifiedPeer=peer;
            ui.physicalKnown=true;ui.physicalSupported=r.supportsPhysicalModes;
        }
        galleryStatus(st,cached ? (ui.names.empty()?tx(L"主机未发布应用，请先在 Sunshine 添加桌面或游戏。"):nullptr) :
            (it!=ui.galleries.end() && !it->second.pending && it->second.attempted ? it->second.data.message.c_str() : tx(L"正在读取主机应用…")));
        ui_label_set_text(ui.pairStatus,tx(L"待验证"));
        rebuildMoonGrid(st);
        for (auto b : {ui.pair, ui.refresh, ui.quit}) ui_widget_set_enabled(b, true);
    }
    for (const auto& v : {std::make_pair(ui.width, m.width), {ui.height, m.height}, {ui.fps, m.fps}, {ui.bitrate, m.bitrate}})
        ui_text_input_set_text(v.first, std::to_wstring(v.second).c_str());
    for (const auto& v : {std::make_pair(ui.codec, m.codec), {ui.decoder, m.decoder}, {ui.window, m.window}, {ui.audio, m.audio}})
        ui_combobox_set_selected(v.first, v.second);
    for (const auto& v : {std::make_pair(ui.hdr, m.hdr), {ui.yuv444, m.yuv444}, {ui.vsync, m.vsync}, {ui.hostAudio,m.hostAudio}, {ui.stats,m.stats}})
        ui_toggle_set_on_immediate(v.first, v.second);
    pushMoonScreens(st,m);
    ui_combobox_set_selected(ui.output,std::clamp(m.output,0,2));
    ui_combobox_set_selected(ui.physical,std::clamp(m.physicalMode,0,2));
    auto numeric=[&](const wchar_t* key,int base,int lo,int hi) {
        auto it=m.advanced.find(key); if(it==m.advanced.end())return base;
        try {return std::clamp(std::stoi(it->second),lo,hi);} catch(...) {return base;}
    };
    const auto fec=numeric(L"fecPercentage",-2,-2,100);
    ui_combobox_set_selected(ui.fecMode,fec==-2?0:fec==-1?1:2);
    ui_text_input_set_text(ui.fecValue,std::to_wstring(fec>=0?fec:numeric(L"fixedFecPercentage",20,0,100)).c_str());
    ui_text_input_set_text(ui.mac, m.mac.c_str());
    for (const auto& o : ui.options) {
        int val = o.initial;
        const auto v = m.advanced.find(o.key);
        if(o.kind==3) {
            const std::wstring fallback=o.key==L"hdrminbrightness"?L"0.001":std::to_wstring(o.initial);
            ui_text_input_set_text(o.widget,(v==m.advanced.end()?fallback:v->second).c_str());
            continue;
        }
        if (v != m.advanced.end()) {
            if (o.kind == 0) val = v->second == L"true" || v->second == L"1";
            else try { val = std::clamp(std::stoi(v->second),o.lo,o.key==L"gamepadquitcombo"?6:o.hi); } catch (...) {}
        }
        if (o.kind == 0) ui_toggle_set_on_immediate(o.widget,val);
        else if (o.kind == 1) ui_text_input_set_text(o.widget,std::to_wstring(val).c_str());
        else ui_combobox_set_selected(o.widget,o.key==L"gamepadquitcombo"&&val>0?std::max(1,val-1):val-o.lo);
    }
    for (auto w : {st.quser, st.qpass}) ui_widget_set_visible(w, !p.moon);
    iwmeiui::tooltip(st.qGo,p.moon?tx(L"打开已添加主机的应用列表"):nullptr);
    ui_text_input_set_text(st.inname, p.name.c_str());
    ui_text_input_set_text(st.inhost, p.host.c_str());
    ui_combobox_set_selected(st.inproto, p.moon ? 2 : p.rdp ? 1 : 0);
    ui_text_input_set_text(st.inport, std::to_wstring(p.port).c_str());
    ui_text_input_set_text(st.inuser, p.user.c_str());
    ui_text_input_set_text(st.inpass, L"");
    ui_toggle_set_on_immediate(st.tgcred, credhas(p.host, p.port) ? 1 : 0);
    ui_text_input_set_text(st.indisp, p.dispid.c_str());

    ui_text_input_set_text(st.qhost, p.host.c_str());
    ui_combobox_set_selected(st.qproto, p.moon ? 2 : p.rdp ? 1 : 0);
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
    if (st.draft) return true;
    const auto& p = curprf(st);
    if (savecred && !p.rdp && !p.moon) {
        const std::wstring pass = getin(st.inpass);
        if (!pass.empty()) credsv(p.host, p.port, pass);
    }
    const bool ok1 = svprfs(st.cfg);
    const bool ok2 = svcfg(st.cfg);
    if(!ok1||!ok2)logEvent(st,diagnostics::ConfigError);
    setdeps(st, p);
    swsub(st, st.cursub);
    rbdhsts(st);
    rbdfps(st);
    updsum(st);
    return ok1 && ok2;
}

bool saveHostEdit(AppSt& st,bool savecred) {
    if (!st.draft) return svall(st,savecred);
    pullfrm(st);
    const int previous=st.cfg.selidx;
    if(st.editedMoonHost>=0){
        const auto index=static_cast<size_t>(st.editedMoonHost);
        if(index>=st.cfg.hosts.size())return false;
        auto old=std::move(st.cfg.hosts[index]);st.cfg.hosts[index]=std::move(*st.draft);st.draft.reset();
        st.cfg.selidx=st.editedMoonHost;
        if(svall(st,savecred)){
            if(probeKey(old)!=probeKey(st.cfg.hosts[index])){
                sizests(st);st.hostOnline[index]=0;st.hostProbeAt[index]=0;
                if(old.moon)st.ml.galleries.erase(moonPeer(old.host,old.port));
            }
            st.editedMoonHost=-1;return true;
        }
        st.draft=std::make_unique<HostPrf>(std::move(st.cfg.hosts[index]));
        st.cfg.hosts[index]=std::move(old);st.cfg.selidx=previous;rbdhsts(st);return false;
    }
    st.cfg.hosts.push_back(std::move(*st.draft));
    st.draft.reset();
    st.cfg.selidx=static_cast<int>(st.cfg.hosts.size())-1;
    if (svall(st,savecred)) return true;
    st.draft=std::make_unique<HostPrf>(std::move(st.cfg.hosts.back()));
    st.cfg.hosts.pop_back();
    st.cfg.selidx=previous;
    rbdhsts(st); return false;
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
    ui_toast_ex(state.win, tx(L"已清除该主机凭据"), 1800, 0, 1, UI_TOAST_ANIM_FADE);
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
    pushfrm(state);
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

void clearAllRows(AppSt& st){
    for(const auto w:st.allrows)detachOwned(st,st.allbox,w);
    st.allrows.clear();st.allrowidx.clear();
}
// 重建侧栏「我的主机」与当前可见的「全部主机」。
void rbdhsts(AppSt& st) {
    // Configuration changes may retire a peer; disk catalog/cover cache remains.
    for(auto it=st.ml.galleries.begin();it!=st.ml.galleries.end();){
        const bool retained=std::any_of(st.cfg.hosts.begin(),st.cfg.hosts.end(),[&](const HostPrf& host){return host.moon&&moonPeer(host.host,host.port)==it->first;});
        if(retained)++it;else it=st.ml.galleries.erase(it);
    }
    for (UiWidget w : st.hstrows) {
        detachOwned(st,st.hstbox,w);
    }
    st.hstrows.clear();

    clearAllRows(st);

    if (st.allCnt) {
        const std::wstring ctxt = tx(L"已配置主机  ") + std::to_wstring(st.cfg.hosts.size());
        ui_label_set_text(st.allCnt, ctxt.c_str());
    }

    sizests(st);
    for (size_t i = 0; i < st.cfg.hosts.size(); ++i) {
        const auto& p = st.cfg.hosts[i];
        const bool sel = (static_cast<int>(i) == st.cfg.selidx);
        const int on = hoststate(st, i);
        const std::wstring addr = p.host + L":" + std::to_wstring(p.port);
        const std::wstring proto = p.moon ? L"Moonlight" : p.rdp ? L"RDP" : L"AppleVNC";
        const bool hascred = credhas(p.host, p.port);
        const std::wstring tip = proto + L" · " + (p.moon || p.user.empty() ? addr : p.user + L"@" + addr) +
                                 (p.moon ? tx(L" · PIN 配对") : hascred ? tx(L" · 已存凭据") : tx(L" · 未存凭据"));

        const UiWidget srow = navitem((p.moon || p.rdp) ? ico::kComp : ico::kImac, p.name.c_str(), true, on,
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
        if(st.curpage!=PAGE_ALL)continue;

        // 全部主机页面单层行卡片，按钮用行索引直接定位。
        const UiWidget act = ui_hbox();
        ui_widget_set_width(act, st.cfg.hosts.size() > 1 ? 140.0f : 104.0f);
        ui_widget_set_gap(act, 4.0f);
        // 按钮通过独立行索引指针定位主机，避免重叠行反推。
        const auto row = st.allrowidx.emplace_back(std::make_unique<size_t>(i)).get();

        // 清除该行主机保存的 Windows 凭据。
        const UiWidget bCred = icoact(ico::kKey, hascred ? tx(L"清除凭据") : tx(L"未存凭据"));
        ui_widget_set_enabled(bCred, hascred ? 1 : 0);
        ui_widget_set_opacity(bCred, hascred ? 1.0f : 0.45f);
        ui_widget_on_click(bCred, scrwcred, row);
        ui_widget_add_child(act, bCred);
        if (p.moon) ui_widget_set_visible(bCred, false);

        // 移除该行主机档案。
        if (st.cfg.hosts.size() > 1) {
            const UiWidget bDel = icoact(ico::kTrash, tx(L"移除该主机档案"));
            ui_widget_on_click(bDel, delwhost, row);
            ui_widget_add_child(act, bDel);
        }

        // 选中该行主机并回到首页。
        const UiWidget bGo = icoact(ico::kRightSm, tx(L"进入该主机页面"), true);
        ui_widget_on_click(bGo, gohost, row);
        ui_widget_add_child(act, bGo);

        const UiWidget arow = setrow((p.moon || p.rdp) ? ico::kComp : ico::kImac, p.name.c_str(), act, tip.c_str(), pal::primary);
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

void clearTrustRows(AppSt& st){
    for(const auto w:st.fprows)detachOwned(st,st.fpbox,w);
    st.fprows.clear();
}
// Only the visible trust page needs its list or certificate text layouts.
void rbdfps(AppSt& st) {
    clearTrustRows(st);
    if(st.curpage!=PAGE_TRUST)return;

    const auto fps = ldhosts();
    if (fps.empty()) {
        const UiWidget empty = setrow(ico::kShield, tx(L"暂无已记录主机指纹"), 0,
                                      tx(L"首次连接未知主机时确认即可保存指纹"));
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

            const UiWidget bCp = icoact(ico::kCopy, tx(L"复制完整指纹"));
            ui_widget_on_click(bCp, [](UiWidget btn, void* ud) {
                auto& state = *static_cast<AppSt*>(ud);
                const auto fpsNow = ldhosts();
                const auto br = ui_widget_get_rect(btn);
                for (size_t k = 0; k < state.fprows.size() && k < fpsNow.size(); ++k) {
                    const auto rr = ui_widget_get_rect(state.fprows[k]);
                    if (br.top >= rr.top - 2.0f && br.bottom <= rr.bottom + 2.0f) {
                        cpytxt(static_cast<HWND>(ui_window_hwnd(state.win)), fpsNow[k].hex);
                        ui_toast_ex(state.win, tx(L"已复制主机指纹"), 1600, 0, 1, UI_TOAST_ANIM_FADE);
                        break;
                    }
                }
            }, &st);
            ui_widget_add_child(act, bCp);

            const UiWidget bRm = icoact(ico::kTrash, tx(L"移除此信任指纹"));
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
        detachOwned(st,st.qckinner,w);
    }
    st.qcktiles.clear();
    st.qckrms.clear();

    const size_t shown = std::min<size_t>(st.cfg.quicks.size(), 3);
    ui_widget_set_visible(st.qckinner, shown > 0 ? 1 : 0);
    for (size_t i = 0; i < shown; ++i) {
        const auto& q = st.cfg.quicks[i];
        UiWidget rmb = 0;
        const std::wstring tip = q.curtain ? tx(L"黑屏遮罩并自动连接") :
                                 (q.observe ? tx(L"只读观摩模式连接") : tx(L"按预设直连主机桌面"));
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
void releaseAppDocument(AppSt& st){
    if(st.appSub==APP_LEGAL&&st.legalBody){detachOwned(st,st.appPages[APP_LEGAL],st.legalBody);st.legalBody=0;}
    if(st.appSub==APP_DIAG&&st.talog){detachOwned(st,st.appPages[APP_DIAG],st.talog);st.talog=0;}
    if(st.appSub==APP_ABOUT&&st.avatar)releaseAboutPicture(st.avatar);
}
void swpage(AppSt& st, int page) {
    if (page < 0 || page >= PAGE_COUNT) return;
    if(st.curpage==PAGE_APP&&page!=PAGE_APP)releaseAppDocument(st);
    if(st.curpage==PAGE_ALL&&page!=PAGE_ALL)clearAllRows(st);
    if(st.curpage==PAGE_TRUST&&page!=PAGE_TRUST)clearTrustRows(st);
    if(page==PAGE_EDIT && st.curpage!=PAGE_EDIT && st.ml.busy){
        ++st.ml.generation;st.ml.busy=false;st.ml.saveOnPair=false;
        for(auto w:{st.ml.refresh,st.ml.pair,st.beditSav})ui_widget_set_enabled(w,true);
    }
    if(st.curpage==PAGE_EDIT && page!=PAGE_EDIT && st.ml.busy){
        ++st.ml.generation; st.ml.busy=false;st.ml.saveOnPair=false;
        ui_label_set_text(st.ml.pairStatus,tx(L"待验证"));
        for(auto b:{st.ml.refresh,st.ml.pair,st.beditSav})ui_widget_set_enabled(b,true);
    }
    if(st.curpage==PAGE_EDIT && page!=PAGE_EDIT) resetLookup(st);
    if(st.curpage==PAGE_ALL && page!=PAGE_ALL) st.suggestedHost.clear();
    if(st.curpage==PAGE_EDIT && page!=PAGE_EDIT)
        for(auto w:{st.inhost,st.inport,st.inproto,st.beditSav,st.ml.pair})ui_widget_set_enabled(w,true);
    if (st.curpage==PAGE_EDIT && page!=PAGE_EDIT && st.draft) {
        st.draft.reset(); st.editedMoonHost=-1;pushfrm(st);
    }
    if(page==PAGE_EDIT && !st.draft && curprf(st).moon){
        st.editedMoonHost=st.cfg.selidx;
        st.draft=std::make_unique<HostPrf>(curprf(st));
    }
    st.curpage = page;
    syncLookup(st);
    for (int i = 0; i < PAGE_COUNT; ++i) {
        if (st.pages[i]) ui_widget_set_visible(st.pages[i], i == page ? 1 : 0);
    }
    if(page==PAGE_HOME && !st.draft && st.cfg.selidx>=0){
        trgprbhost(st,static_cast<size_t>(st.cfg.selidx));
        if(curprf(st).moon){loadGallery(st);if(st.ml.gridDirty)rebuildMoonGrid(st);}
    }
    if(page==PAGE_EDIT && curprf(st).moon && !st.ml.busy){
        const auto ep=moonPeer(getin(st.inhost),getint(st.inport,0,1,65535));
        ui_label_set_text(st.ml.pairStatus,!ep.empty()&&ep==st.ml.verifiedPeer?tx(L"已配对"):tx(L"待验证"));
    }
    if (page == PAGE_TRUST) rbdfps(st);
    if(page==PAGE_ALL&&st.allrows.empty())rbdhsts(st);
    updsum(st);
    if (st.win) ui_window_relayout(st.win);
}

// 切换「设置」页面下的下划线子页签。
void swsub(AppSt& st, int sub) {
    if (sub < 0 || sub >= SET_COUNT) return;
    const auto& p = curprf(st);
    const auto allowed = [&](int t) {
        return p.moon ? (t >= SET_MOON_VIDEO && t <= SET_MOON_NET) : p.rdp ? t == SET_RDP : t < SET_RDP;
    };
    if (!allowed(sub)) sub = p.moon ? SET_MOON_VIDEO : p.rdp ? SET_RDP : SET_DISP;
    st.cursub = sub;
    if (sub==SET_MOON_DISPLAY && st.ml.displayApi==-1) {
        st.ml.displayApi=-2;
        const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
        std::thread([hwnd]{ PostMessageW(hwnd,kMoonDisplayCaps,(moonDisplayApiAvailable()?1:0)|(moonPhysicalModeApiAvailable()?2:0),0); }).detach();
    }
    for (int i = 0; i < SET_COUNT; ++i) {
        const bool visible = allowed(i);
        if (st.setTabs[i]) ui_widget_set_visible(st.setTabs[i], visible);
        subsel(st.setTabs[i], i == sub);
        if (st.setPages[i]) ui_widget_set_visible(st.setPages[i], i == sub ? 1 : 0);
    }
    if (st.win) ui_window_relayout(st.win);
}


void swapp(AppSt& st, int sub) {
    if(sub<0 || sub>=APP_TAB_COUNT) return;
    const bool aboutOpened=sub==APP_ABOUT && (st.curpage!=PAGE_APP || st.appSub!=APP_ABOUT);
    if(st.curpage==PAGE_APP&&st.appSub!=sub)releaseAppDocument(st);
    st.appSub=sub;
    if(st.curpage!=PAGE_APP) swpage(st,PAGE_APP);
    for(int i=0;i<APP_TAB_COUNT;++i){
        ui_widget_set_visible(st.appPages[i],i==sub);
        if(i<APP_LEGAL)subsel(st.appTabs[i],i==(sub==APP_LEGAL?APP_ABOUT:sub));
    }
    if(aboutOpened && st.avatar && !st.avatarPending && !st.isolatedTest){
        reloadAboutPicture(st.avatar);
        st.avatarPending=true;
        const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
        std::thread([hwnd]{const bool ok=refreshAboutAvatar(); PostMessageW(hwnd,kAvatarUpdated,ok?1:0,0);}).detach();
    }
    if(sub==APP_DIAG){
        if(!st.talog){st.talog=txtarea(tr(L"暂无日志",L"No logs"),true);ui_widget_set_expand(st.talog,1);ui_widget_add_child(st.appPages[APP_DIAG],st.talog);}
        refreshLog(st);
    }
    if(st.win) ui_window_relayout(st.win);
}

constexpr UINT kMoonResult = WM_APP + 215;
constexpr UINT kMoonDiscoverDone = WM_APP + 216;
constexpr UINT kGalleryResult = WM_APP + 226;
struct GalleryEvent { std::wstring peer; unsigned ticket; bool update; MoonReply reply; };
void loadGallery(AppSt& st,bool update) {
    const auto peer=moonPeer(curprf(st).host,curprf(st).port);
    if(!curprf(st).moon || peer.empty() || st.draft)return;
    auto& g=st.ml.galleries[peer];
    ui_widget_set_enabled(st.ml.refresh,!g.pending);
    if(!update && g.data.ok && (!st.ml.lastAppsOk || st.ml.names!=g.data.apps ||
        st.ml.appIds!=g.data.appIds || st.ml.currentGame!=g.data.currentGame || st.ml.art!=g.data.appArtPaths))
        acceptMoonCatalog(st,g.data);
    if(g.pending || (!update && g.attempted))return;
    g.attempted=true;
    const unsigned ticket=g.pending=++st.ml.galleryTicket;
    ui_widget_set_enabled(st.ml.refresh,false);
    if(!g.data.ok)galleryStatus(st,tx(L"正在读取主机应用…"));
    const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    std::thread([hwnd,peer,ticket,update]{
        auto event=std::make_unique<GalleryEvent>(GalleryEvent{peer,ticket,update,moonGallery(peer,update)});
        if(PostMessageW(hwnd,kGalleryResult,0,reinterpret_cast<LPARAM>(event.get())))event.release();
    }).detach();
}
struct MoonEvent { unsigned generation; std::wstring peer; MoonAction action; MoonReply reply; };

void moonAction(AppSt& st, MoonAction action) {
    const bool configuring=(action==MoonAction::configure||action==MoonAction::pair);
    if(st.ml.busy || (configuring ? st.curpage!=PAGE_EDIT || ui_combobox_get_selected(st.inproto)!=2 : !curprf(st).moon))return;
    const auto& p=curprf(st);
    const auto peer=configuring?moonPeer(getin(st.inhost),getint(st.inport,0,1,65535)):moonPeer(p.host,p.port);
    if(peer!=st.ml.peer){st.ml.lastAppsOk=false;st.ml.verifiedPeer.clear();st.ml.names.clear();st.ml.appIds.clear();st.ml.art.clear();st.ml.currentGame=-1;clearMoonGrid(st);}
    st.ml.peer=peer;
    if (peer.empty()) { ui_toast_ex(st.win,tx(L"请填写有效主机地址与端口"),2500,0,3,UI_TOAST_ANIM_FADE); return; }
    const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    std::wstring pin, prompt = tx(L"正在读取应用…");
    if(action==MoonAction::configure)prompt=tx(L"验证中…");
    if (action == MoonAction::pair) {
        unsigned random = 0;
        if (BCryptGenRandom(nullptr, reinterpret_cast<PUCHAR>(&random), sizeof(random), BCRYPT_USE_SYSTEM_PREFERRED_RNG) < 0) {
            ui_toast_ex(st.win,tx(L"系统无法生成配对 PIN"),2200,0,3,UI_TOAST_ANIM_FADE);
            return;
        }
        pin = std::to_wstring(10000 + random % 10000).substr(1);
        prompt = tr(L"PIN：",L"PIN: ") + pin;
    } else if (action == MoonAction::displays) prompt = tx(L"正在读取远端物理显示器…");
    else if (action == MoonAction::quit) prompt = tx(L"正在结束远端应用…");
    if(configuring)ui_label_set_text(st.ml.pairStatus,prompt.c_str());
    else if(action==MoonAction::displays)ui_label_set_text(st.ml.displayStatus,prompt.c_str());
    else if(action!=MoonAction::status)galleryStatus(st,prompt.c_str());
    if(configuring){ui_widget_set_enabled(st.beditSav,false);ui_widget_set_enabled(st.inhost,false);ui_widget_set_enabled(st.inport,false);ui_widget_set_enabled(st.inproto,false);}
    if(action==MoonAction::status && st.cursub==SET_MOON_DISPLAY)
        ui_label_set_text(st.ml.physicalStatus,tr(L"核对中…",L"Checking…"));
    st.ml.busy = true;
    for (auto b : {st.ml.pair,st.ml.refresh,st.ml.quit,st.ml.findDisplays}) ui_widget_set_enabled(b,false);
    ui_widget_set_enabled(st.ml.checkPhysical,false);
    const auto generation = ++st.ml.generation;
    std::thread([peer, pin, hwnd, action, generation] {
        auto reply = action==MoonAction::configure||action==MoonAction::status?moonCheckPair(peer):
                     action==MoonAction::pair?moonPair(peer,pin):
                     action==MoonAction::displays?moonDisplays(peer):moonQuit(peer);
        auto msg=std::make_unique<MoonEvent>(MoonEvent{generation,peer,action,std::move(reply)});
        if (PostMessageW(hwnd,kMoonResult,0,reinterpret_cast<LPARAM>(msg.get()))) msg.release();
    }).detach();
}

// 读取临时直连目标，切换端点时不能沿用证书指纹。
HostPrf quickhost(AppSt& st) {
    HostPrf p = curprf(st);
    const auto host = getin(st.qhost);
    const bool rdp = ui_combobox_get_selected(st.qproto) == 1;
    const bool moon = ui_combobox_get_selected(st.qproto) == 2;
    const auto port = getint(st.qport, moon ? 47989 : rdp ? 3389 : 5900, 1, 65535);
    if (p.host != host || p.port != port || p.rdp != rdp || p.moon != moon) {
        p.rd.pin.clear();
        if (moon) p.ml = MoonOpts{};
    }
    p.host = host;
    p.port = port;
    p.rdp = rdp;
    p.moon = moon;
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
        ui_toast_ex(st.win, tx(L"请先填写主机地址"), 2200, 0, 3, UI_TOAST_ANIM_FADE);
        return;
    }
    if (!p.moon && st.cfg.rustexe.empty()) {
        pillupd(st.prbst, tx(L"后端未定位"), 3);
        ui_toast_ex(st.win, tx(L"请先在应用设置中指定后端"), 2200, 0, 2, UI_TOAST_ANIM_FADE);
        swapp(st, APP_ADVANCED);
        return;
    }
    st.probing = true;
    st.probeRdp = p.rdp;
    st.probeHold = hold;
    st.probePrf = p;
    updsum(st);
    pillupd(st.prbst, tx(L"探测中"), 0);
    if (p.moon) {
        const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
        std::thread([hwnd,peer=moonPeer(p.host,p.port)] {
            const auto r = moonProbe(peer);
            auto m = std::make_unique<AsyncMsg>(AsyncMsg{0,r.ok,r.message,r.macAddress});
            if (PostMessageW(hwnd,kMsgPrbDone,0,reinterpret_cast<LPARAM>(m.get()))) m.release();
        }).detach();
        return;
    }
    runprb(st.cfg.rustexe, bldprb(p), static_cast<HWND>(ui_window_hwnd(st.win)), p.rdp);
}

// 后台探测指定主机的连通性，结果投递到主窗口更新侧栏在线点。
struct HostProbeEvent { size_t index; std::wstring key,serverId; bool online; int currentGame; };
void trgprbhost(AppSt& st, size_t idx,bool force) {
    if (idx >= st.cfg.hosts.size()) return;
    sizests(st);
    // Keep the original 60-second cache unless the user requests a new
    // interval or an explicit refresh. A 10-second guard limits repeated clicks.
    const auto throttle=force?10000u:static_cast<unsigned>(st.cfg.hostPollSeconds>0?std::min(st.cfg.hostPollSeconds,60)*1000:60000);
    if(st.hostProbeAt[idx] && GetTickCount64()-st.hostProbeAt[idx]<throttle)return;
    st.hostProbeAt[idx] = GetTickCount64();
    const HostPrf p = st.cfg.hosts[idx];
    if (p.host.empty() || (!p.moon && st.cfg.rustexe.empty())) {
        st.hostOnline[idx] = 2;
        return;
    }
    const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
    const std::wstring exe = st.cfg.rustexe;
    std::thread([exe, p, idx, hwnd] {
        std::wstring out;
        MoonReply info;
        const bool ok=p.moon ? (info=moonProbe(moonPeer(p.host,p.port))).ok : prbsync(exe,bldprb(p),out,p.rdp);
        constexpr std::wstring_view freeSuffix=L"_SERVER_FREE";
        const int game=info.state.size()>=freeSuffix.size() &&
                       info.state.compare(info.state.size()-freeSuffix.size(),freeSuffix.size(),freeSuffix)==0 ? 0 : info.currentGame;
        if (hwnd) {
            auto msg=std::make_unique<HostProbeEvent>(HostProbeEvent{idx,probeKey(p),std::move(info.serverId),ok,game});
            if(PostMessageW(hwnd,kMsgHostProbe,ok?1:0,reinterpret_cast<LPARAM>(msg.get())))msg.release();
        }
    }).detach();
}

void scheduleHostPolling(AppSt& st){
    const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    KillTimer(hwnd,kVisibleHostTimer);st.pollMs=0;
    const auto seconds=st.cfg.hostPollSeconds;
    if(seconds!=0){const auto interval=static_cast<UINT>((seconds<0?60:seconds)*1000);
        if(SetTimer(hwnd,kVisibleHostTimer,interval,nullptr))st.pollMs=interval;
    }
}
void saveMainWindow(AppSt& st){
    const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    if(!hwnd||!st.cfg.restoreMainWindow||IsIconic(hwnd))return;
    st.cfg.mainMaximized=IsZoomed(hwnd)!=FALSE;
    if(!st.cfg.mainMaximized){
        RECT rect{};if(GetClientRect(hwnd,&rect)){
            const auto dpi=std::max(96u,GetDpiForWindow(hwnd));
            if(rect.right>0&&rect.bottom>0){
                st.cfg.mainWidth=std::clamp(MulDiv(rect.right,96,static_cast<int>(dpi)),860,8192);
                st.cfg.mainHeight=std::clamp(MulDiv(rect.bottom,96,static_cast<int>(dpi)),620,8192);
            }
        }
    }
}
// 启动桌面会话、文件下载或离线测试任务。
void strtjob(AppSt& st, int kind, const QuickPrf* qck, const HostPrf* direct,
             const std::wstring& directpass) {
    if (kind == 0 && st.sess.running.load()) {
        if(st.sess.moonSession)moonRequestDisconnect(st.sess); else stpproc(st.sess);
        st.sess.connecting = false;
        st.sesStage.clear();
        st.sesAutoMin = false;
        updsum(st);
        return;
    }
    const bool savepass = kind == 0 && !direct && ui_toggle_get_on(st.tgcred) != 0;
    if (!svall(st, savepass)) {
        ui_toast_ex(st.win, tx(L"设置保存失败，无法启动后端"), 2400, 0, 3, UI_TOAST_ANIM_FADE);
        return;
    }
    const HostPrf& target = direct ? *direct : curprf(st);
    if (kind == 0 && target.moon) {
        if (target.host.empty()) { swpage(st,direct ? PAGE_QUICK : PAGE_EDIT); return; }
        if (const auto error = moonValidate(target); !error.empty()) {
            ui_toast_ex(st.win,error.c_str(),3500,0,3,UI_TOAST_ANIM_FADE); return;
        }
        const auto hwnd = static_cast<HWND>(ui_window_hwnd(st.win));
        auto ready = moonStart(st.sess,target,hwnd,st.cfg.rustexe);
        if (!ready.ok) {
            ui_toast_ex(st.win,ready.message.c_str(),4600,0,3,UI_TOAST_ANIM_FADE);
            logEvent(st,diagnostics::LaunchError); return;
        }
        st.seshost = target.host; st.sesport = target.port;
        st.sesAutoMin = false; st.sesRdp = false; st.sess.connecting = false;
        st.sesStage.clear();
        logEvent(st,diagnostics::LaunchMoon);
        updsum(st);
        return;
    }
    if (st.cfg.rustexe.empty()) {
        logEvent(st,diagnostics::BackendMissing);
        ui_toast_ex(st.win, tx(L"请先在应用设置中指定后端"), 2400, 0, 2, UI_TOAST_ANIM_FADE);
        swapp(st, APP_ADVANCED);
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
            ui_toast_ex(st.win, tx(L"请先完善主机地址与账号"), 2200, 0, 3, UI_TOAST_ANIM_FADE);
            swpage(st, direct ? PAGE_QUICK : PAGE_EDIT);
            return;
        }
        if (pass.empty() && !credhas(p.host, p.port)) {
            ui_toast_ex(st.win, tx(L"请先输入或保存登录密码"), 2200, 0, 3, UI_TOAST_ANIM_FADE);
            swpage(st, direct ? PAGE_QUICK : PAGE_EDIT);
            return;
        }
        if (!p.rdp && !p.nomedia && trmstr(st.cfg.dllpath).empty()) {
            ui_toast_ex(st.win, tx(L"缺少原生解码桥接库"), 2200, 0, 3, UI_TOAST_ANIM_FADE);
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
                ui_toast_ex(st.win, tx(L"光标主题目录缺少theme.json"), 2600, 0, 3, UI_TOAST_ANIM_FADE);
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
            ui_toast_ex(st.win, p.observe ? tx(L"仅观看模式下无法下载") : tx(L"请选择Mac绝对路径和已有本地目录"),
                        2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        args = blddnld(st.cfg, p, pass, fp);
        ui_progress_set_value(st.pbdnl, 25.0f);
        mnlbltxt(st.lbldnl, tx(L"正在传输远端文件..."));
    } else {
        if (trmstr(st.cfg.offln).empty() || trmstr(st.cfg.dllpath).empty()) {
            ui_toast_ex(st.win, tx(L"请先指定测试码流与桥接库"), 2200, 0, 3, UI_TOAST_ANIM_FADE);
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
        logEvent(st,diagnostics::LaunchError);
        ui_toast_ex(st.win, tx(L"启动后端进程失败"), 2400, 0, 2, UI_TOAST_ANIM_FADE);
        return;
    }
    st.seshost = p.host;
    st.sesport = p.port;
    st.sesRdp = rdp;
    st.sesAutoMin = (kind == 0 && p.automin);
    st.sess.connecting = (kind == 0);
    st.sesStage = (kind == 0) ? tx(L"连接主机中…") : L"";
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
    if (msg==kAvatarUpdated){
        st->avatarPending=false;
        if(wp && st->avatar){reloadAboutPicture(st->avatar);ui_window_relayout(st->win);InvalidateRect(hwnd,nullptr,FALSE);}
        return 0;
    }
    if (msg == WM_NCDESTROY) {
        if(st)releaseDetached(*st);
        RemoveWindowSubclass(hwnd, subprc, uid);
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    if (!st) return DefSubclassProc(hwnd, msg, wp, lp);
    if(msg==kReleaseDetached){releaseDetached(*st);return 0;}

    LRESULT tchOut = 0;
    if (hndtch(st->win, hwnd, msg, wp, lp, tchOut)) return tchOut;

    if (msg == WM_SIZE && wp == SIZE_MINIMIZED) {
        trmbg(st->win, true);
    } else if (msg == WM_SHOWWINDOW && wp == FALSE) {
        trmbg(st->win, true);
    } else if(msg==kMoonFileResult){
        moonFileComplete(st->moonFiles,lp);ui_window_relayout(st->win);return 0;
    } else if (msg == kMoonDisplayCaps) {
        st->ml.displayApi=(wp&1)?1:0; st->ml.physicalApi=(wp&2)!=0;
        ui_label_set_text(st->ml.displayStatus,(wp&1)?tr(L"待读取",L"Not loaded"):
            tr(L"显示器列表不可用",L"Display list unavailable"));
        setdeps(*st,curprf(*st));
        return 0;
    } else if (msg == kMoonDiscoverDone) {
        std::unique_ptr<MoonLanResult> result(reinterpret_cast<MoonLanResult*>(lp));
        if (wp!=st->discoverGeneration || !moonAddForm(*st)) return 0;
        st->discovering=false;
        if (result) {
            st->foundHosts=std::move(result->hosts);
            std::vector<std::wstring> labels;
            for (const auto& h : st->foundHosts)
                labels.push_back(h.name + L" · " + moonPeer(h.host,h.port));
            cmbitms(st->foundList,labels,0);
            if (labels.empty()) ui_toast_ex(st->win,result->message.c_str(),3200,0,0,UI_TOAST_ANIM_FADE);
        }
        syncLookup(*st);
        ui_window_relayout(st->win);
        return 0;
    } else if (msg == kGalleryResult) {
        std::unique_ptr<GalleryEvent> e(reinterpret_cast<GalleryEvent*>(lp));
        if(!e)return 0;
        auto it=st->ml.galleries.find(e->peer);
        if(it==st->ml.galleries.end() || it->second.pending!=e->ticket)return 0;
        auto& g=it->second;g.pending=0;
        const bool ok=e->reply.ok;
        if(ok || !g.data.ok || e->reply.pairingRequired)g.data=std::move(e->reply);
        if(st->ml.peer!=e->peer || !curprf(*st).moon || st->draft)return 0;
        ui_widget_set_enabled(st->ml.refresh,!st->ml.busy);
        if(ok){
            acceptMoonCatalog(*st,g.data);
            st->ml.physicalKnown=true;st->ml.physicalSupported=g.data.supportsPhysicalModes;
            setdeps(*st,curprf(*st));
        }else{
            if(!g.data.ok){
                st->ml.verifiedPeer.clear();st->ml.lastAppsOk=false;st->ml.physicalKnown=false;st->ml.physicalSupported=false;
                st->ml.names.clear();st->ml.appIds.clear();st->ml.art.clear();st->ml.currentGame=-1;rebuildMoonGrid(*st);
                galleryStatus(*st,g.data.message.c_str());
            }else if(e->update)ui_toast_ex(st->win,(tx(L"更新失败，保留上次应用与封面：")+e->reply.message).c_str(),3200,0,2,UI_TOAST_ANIM_FADE);
        }
        logEvent(*st,ok?diagnostics::AppsOk:diagnostics::AppsError);return 0;
    } else if (msg == kMoonResult) {
        std::unique_ptr<MoonEvent> ev(reinterpret_cast<MoonEvent*>(lp));
        if (!ev || ev->generation != st->ml.generation || st->ml.peer != ev->peer) return 0;
        st->ml.busy = false;
        const bool configuring=ev->action==MoonAction::pair||ev->action==MoonAction::configure;
        if(configuring)for(auto w:{st->inhost,st->inport,st->inproto,st->beditSav})ui_widget_set_enabled(w,true);
        for (auto b : {st->ml.pair,st->ml.refresh,st->ml.quit}) ui_widget_set_enabled(b,true);
        setdeps(*st,curprf(*st));
        auto& r = ev->reply;
        if (ev->action==MoonAction::displays) {
            ui_label_set_text(st->ml.displayStatus,r.message.c_str());
            if (r.ok) {
                st->ml.screens=std::move(r.displays);
                auto& m=curprf(*st).ml;
                // A changed monitor list must not silently switch to the first physical display.
                if(m.output==2 && !m.displayTarget.empty() && std::none_of(st->ml.screens.begin(),st->ml.screens.end(),[&](const MoonDisplay& d){return d.target==m.displayTarget;})){
                    m.displayTarget.clear();svprfs(st->cfg);
                    ui_label_set_text(st->ml.displayStatus,tx(L"原显示器已离线，请重新选择"));
                }
                st->loading=true;pushMoonScreens(*st,m);st->loading=false;
                setdeps(*st,curprf(*st));
            }
            logEvent(*st,r.ok?diagnostics::DisplaysOk:diagnostics::DisplaysError);
            return 0;
        }
        if(configuring){
            if(st->curpage!=PAGE_EDIT || ui_combobox_get_selected(st->inproto)!=2 ||
               moonPeer(getin(st->inhost),getint(st->inport,0,1,65535))!=ev->peer)return 0;
            ui_widget_set_visible(st->ml.pairBox,true);
            if(!r.ok && ev->action==MoonAction::configure && r.pairingRequired){moonAction(*st,MoonAction::pair);return 0;}
            ui_label_set_text(st->ml.pairStatus,r.ok?tx(L"已配对"):tx(L"验证失败"));
            logEvent(*st,r.ok?diagnostics::PairOk:diagnostics::PairError);
            if(!r.ok)ui_toast_ex(st->win,r.message.c_str(),4300,0,3,UI_TOAST_ANIM_FADE);
            if(r.ok){
                auto g=st->ml.galleries.find(ev->peer);
                // Also allow an initial failed listing to recover after explicit re-pairing.
                if(g!=st->ml.galleries.end() && (!g->second.data.ok || g->second.data.serverId!=r.serverId)){
                    st->ml.galleries.erase(g);st->ml.lastAppsOk=false;
                    st->ml.names.clear();st->ml.appIds.clear();st->ml.art.clear();st->ml.currentGame=-1;
                    rebuildMoonGrid(*st);
                }
            }
            st->ml.verifiedPeer=r.ok?ev->peer:L"";
            const bool save=r.ok&&st->ml.saveOnPair;st->ml.saveOnPair=false;
            if(save){
                if(saveHostEdit(*st,false)){pushfrm(*st);swpage(*st,PAGE_HOME);}
                else ui_toast_ex(st->win,tx(L"保存主机配置失败，可重试"),2500,0,3,UI_TOAST_ANIM_FADE);
            }
            return 0;
        }
        if(r.ok && r.currentGame>=0){
            auto it=st->ml.galleries.find(ev->peer);
            if(it!=st->ml.galleries.end() && it->second.data.ok)it->second.data.currentGame=r.currentGame;
            setMoonRunning(*st,r.currentGame);
        }
        if(ev->action==MoonAction::quit)galleryStatus(*st,r.ok?nullptr:r.message.c_str());
        logEvent(*st,ev->action==MoonAction::quit?(r.ok?diagnostics::QuitOk:diagnostics::QuitError):(r.ok?diagnostics::StatusOk:diagnostics::StatusError));
        if (ev->action == MoonAction::status) {
            st->ml.physicalKnown=r.ok; st->ml.physicalSupported=r.ok && r.supportsPhysicalModes;
        }
        setdeps(*st,curprf(*st));
        if(!r.ok && ev->action==MoonAction::status && st->cursub==SET_MOON_DISPLAY){
            ui_label_set_text(st->ml.physicalStatus,tr(L"核对失败",L"Check failed"));
            iwmeiui::tooltip(st->ml.physicalStatus,r.message.c_str());
        }
        return 0;
    } else if (msg == kMsgPrbDone) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        st->probing = false;
        const bool hold = st->probeHold;
        const HostPrf snap = st->probePrf;
        st->probeHold = false;
        if (payload) {
            if (snap.moon) {
                st->ml.probeOk = payload->ok;
                bool changed = false;
                for (auto& p : st->cfg.hosts) {
                    if (p.moon && p.host==snap.host && p.port==snap.port && p.ml.mac.empty() && !payload->mac.empty()) {
                        p.ml.mac=payload->mac; changed=true;
                    }
                }
                if (changed) {
                    svprfs(st->cfg);
                    ui_text_input_set_text(st->ml.mac,curprf(*st).ml.mac.c_str());
                }
                if (curprf(*st).moon && curprf(*st).host == snap.host && curprf(*st).port == snap.port)
                    galleryStatus(*st,payload->text.c_str());
            }
            logEvent(*st,payload->ok?diagnostics::ProbeOk:diagnostics::ProbeError);
            pillupd(st->prbst, payload->ok ? tx(L"已就绪") : tx(L"探测失败"), payload->ok ? 1 : 3);
            if (st->curpage != PAGE_QUICK || st->probeRdp) {
                ui_toast_ex(st->win, payload->ok ? (st->probeRdp ? tx(L"RDP 主机可达") : tx(L"主机可达"))
                                                : tx(L"探测失败，详见日志"),
                            2200, 0, payload->ok ? 1 : 3, UI_TOAST_ANIM_FADE);
            }
        }
        updsum(*st);
        rbdhsts(*st);
        // 标题栏探测成功后按快照直接进入桌面。
        if (payload && payload->ok && hold && !st->sess.running.load()) {
            if(snap.moon)swpage(*st,PAGE_HOME);else strtjob(*st, 0, nullptr, &snap);
        }
        return 0;
    } else if (msg == kMsgHostProbe) {
        std::unique_ptr<HostProbeEvent> payload(reinterpret_cast<HostProbeEvent*>(lp));
        if (payload) {
            const size_t idx = payload->index;
            sizests(*st);
            if (idx < st->cfg.hosts.size() && probeKey(st->cfg.hosts[idx])==payload->key){
                const auto& host=st->cfg.hosts[idx];
                st->hostOnline[idx] = payload->online ? 1 : 2;
                if(host.moon && payload->online && payload->currentGame>=0){
                    auto peer=moonPeer(host.host,host.port);
                    auto it=st->ml.galleries.find(peer);
                    if(it!=st->ml.galleries.end() && it->second.data.ok && it->second.data.serverId==payload->serverId){
                        it->second.data.currentGame=payload->currentGame;
                        if(st->ml.peer==peer && !st->draft && st->ml.currentGame!=payload->currentGame){
                            setMoonRunning(*st,payload->currentGame);
                        }
                    }
                }
            }
        }
        updsum(*st);
        return 0;
    } else if (msg == kMsgSesLog) {
        std::unique_ptr<AsyncMsg> payload(reinterpret_cast<AsyncMsg*>(lp));
        if (payload) {
            if(st->isolatedTest&&(payload->text==L"MRG_SUNSHINE_UI_LANGUAGE=en"||payload->text==L"MRG_SUNSHINE_UI_LANGUAGE=zh-CN"))st->testWorkerLocale=payload->text.substr(payload->text.find(L'=')+1);
            addlog(*st, payload->text);
            if (payload->text.rfind(L"[阶段]", 0) == 0 && st->sess.running.load()) {
                if (payload->text.find(L"协商媒体流") != std::wstring::npos) {
                    st->sesStage = tx(L"协商媒体流…");
                } else if (payload->text.find(L"桌面窗口已就绪") != std::wstring::npos) {
                    st->sesStage = tx(L"等待首帧…");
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
            const wchar_t* btns[] = {st->sesRdp ? tx(L"继续连接") : tx(L"信任并保存"), tx(L"拒绝连接")};
            std::wstring body;
            if (st->sesRdp) {
                body = payload->ok ? tx(L"这台远程电脑的证书已更换。\n") : tx(L"无法自动验证这台远程电脑的证书。\n");
                body += tx(L"确认是你要连接的电脑后，点击继续连接。\n\n");
                body += st->seshost + tx(L"（端口 ") + std::to_wstring(st->sesport) + tr(L"）\nSHA-256\n",L")\nSHA-256\n") + payload->text;
            } else {
                body = tx(L"收到未知主机指纹：\n") + payload->text + tx(L"\n是否写入已知主机列表？");
            }
            const int chosen = ui_msgbox(st->win, st->sesRdp ? tx(L"确认远程电脑") : tx(L"指纹确认"),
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
                mnlbltxt(st->lbldnl, payload->ok ? tx(L"文件传输完成") : tx(L"传输结束"));
            }
            logEvent(*st,payload->ok?diagnostics::ExitOk:diagnostics::ExitError,payload->code);
            if (!payload->ok) {
                ui_toast_ex(st->win, tx(L"会话已退出，详见设置日志"), 2400, 0, 3, UI_TOAST_ANIM_FADE);
            }
        }
        // The user may have selected another host while this session was running.
        sizests(*st);
        for(size_t i=0;i<st->cfg.hosts.size();++i){
            const auto& p=st->cfg.hosts[i];
            if(p.host!=st->seshost || p.port!=st->sesport || p.rdp!=st->sesRdp)continue;
            st->hostProbeAt[i]=0;trgprbhost(*st,i);
        }
        updsum(*st);
        return 0;
    }

    if(msg==WM_TIMER && wp==kVisibleHostTimer){
        if(st->cfg.hostPollSeconds!=0 && !IsIconic(hwnd)&&IsWindowVisible(hwnd))
            for(size_t i=0;i<st->cfg.hosts.size();++i)if(st->cfg.hostPollSeconds>0||st->cfg.hosts[i].moon)trgprbhost(*st,i);
        return 0;
    }
    const LRESULT res = DefSubclassProc(hwnd, msg, wp, lp);
    if(msg==WM_SIZE || msg==WM_WINDOWPOSCHANGED){
        if(st->windowReadyForPersistence)saveMainWindow(*st);
        const bool maximized=IsZoomed(hwnd)!=FALSE;
        if(maximized!=st->titleMaximized){
            st->titleMaximized=maximized;
            const auto button=ui_widget_find_by_id(st->chrome,"_caption_max");
            ui_titlebar_caption_button_set_svg(button,maximized?ico::kRestore:ico::kMax);
            ui_widget_set_tooltip(button,maximized?tx(L"还原窗口"):tx(L"最大化"));
            InvalidateRect(hwnd,nullptr,FALSE);
        }
    }
    // Core UI 在缩放与首次显示揭示时会重置 DWM 边距，这里立即补回全窗 Acrylic 延展。
    if ((msg == WM_SIZE && wp != SIZE_MINIMIZED) ||
        msg == WM_APP + 101 ||
        msg == WM_DWMCOMPOSITIONCHANGED) {
        aplacr(hwnd, true);
        if(msg==WM_SIZE && st->curpage==PAGE_HOME && curprf(*st).moon && st->ml.grid)rebuildMoonGrid(*st,false);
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

    st.grpHst = navgrp(ico::kComp, tx(L"我的主机"), true);
    ui_widget_add_child(top, st.grpHst);

    st.hstbox = ui_vbox();
    ui_widget_set_gap(st.hstbox, 3.0f);
    st.navAll = navitem(ico::kGridAll, tx(L"全部主机"), false, false, false);
    ui_widget_add_child(st.hstbox, st.navAll);
    ui_widget_add_child(top, st.hstbox);

    ui_widget_add_child(top, ui_spacer(8.0f));

    st.grpQck = navgrp(ico::kTools,tr(L"工具",L"Tools"),true);
    ui_widget_add_child(top, st.grpQck);

    st.qcknav = ui_vbox();
    ui_widget_set_gap(st.qcknav, 3.0f);
    st.navQuick = navitem(ico::kLink, tx(L"临时直连"), false, false, false);
    st.navTrust = navitem(ico::kShield, tx(L"信任主机"), false, false, false);
    ui_widget_add_child(st.qcknav, st.navQuick);
    ui_widget_add_child(st.qcknav, st.navTrust);
    ui_widget_add_child(top, st.qcknav);
    ui_widget_add_child(side, top);

    const UiWidget div = ui_vbox();
    ui_widget_set_height(div, 1.0f);
    ui_widget_set_bg_color(div, {1.0f, 1.0f, 1.0f, 0.08f});
    ui_widget_add_child(side, div);
    ui_widget_add_child(side, ui_spacer(4.0f));

    st.navSet = navitem(ico::kSetting, tx(L"设置"), false, false, false);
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
    st.hmTitle = lbl(hdr, tx(L"我的Mac"), 22.0f, pal::txtPri, true);
    st.hmMore = icoact(ico::kMore, tx(L"更多操作"));
    ui_widget_add_child(hdr, st.hmMore);
    ui_widget_add_child(hdr, ui_spacer(0));
    ui_widget_add_child(page, hdr);

    ui_widget_add_child(page, ui_spacer(12.0f));

    st.hero = mkhero(st.bconn);
    const UiWidget strip = mktools();
    st.tDnld = mktlbtn(ico::kDownld, tx(L"文件传输"), tx(L"传输远端文件到本地目录"));
    st.tPrb = mktlbtn(ico::kRadar, tx(L"连接测试"), tx(L"探测连通与硬件解码能力，通过后直接进入桌面"));
    st.tTerm = mktlbtn(ico::kTerm, tx(L"SSH终端"), tx(L"打开PowerShell 7 SSH会话"));
    st.tEdit = mktlbtn(ico::kEdit, tx(L"编辑配置"), tx(L"修改当前主机地址与凭据"));
    st.tMore = mktlbtn(ico::kTools, L"", tx(L"更多工具与日志"));

    auto addSep = [&]() {
        const UiWidget sep = ui_vbox();
        ui_widget_set_size(sep, 1.0f, 20.0f);
        ui_widget_set_bg_color(sep, {1.0f, 1.0f, 1.0f, 0.10f});
        ui_widget_add_child(strip, sep);
        return sep;
    };
    ui_widget_add_child(strip, st.tDnld);
    st.ml.sepDnld = addSep();
    ui_widget_add_child(strip, st.tPrb);
    addSep();
    ui_widget_add_child(strip, st.tTerm);
    st.ml.sepTerm = addSep();
    ui_widget_add_child(strip, st.tEdit);
    addSep();
    ui_widget_add_child(strip, st.tMore);
    ui_widget_add_child(st.hero, strip);
    ui_widget_add_child(page, st.hero);

    auto& u = st.ml;
    u.panel = ui_vbox();
    ui_widget_set_expand(u.panel,1);ui_widget_set_gap(u.panel,12);
    auto top=mkhbox(8);
    lbl(top,tx(L"应用"),17,pal::txtPri,true);ui_widget_add_child(top,ui_spacer(0));
    u.refresh=bttn(tx(L"更新"),false);u.edit=bttn(tx(L"主机配置"),false);
    u.disconnect=bttn(tx(L"断开串流"),false);u.quit=bttn(tx(L"结束远端应用"),false);
    for(auto w:{u.refresh,u.edit,u.disconnect,u.quit})ui_widget_add_child(top,w);
    ui_widget_add_child(u.panel,top);
    u.state=lbl(u.panel,tx(L"正在读取主机应用…"),12,pal::txtSec);
    auto scroll=moonGalleryScroll();u.grid=ui_vbox();ui_widget_set_gap(u.grid,12);
    ui_scroll_set_content(scroll,u.grid);ui_widget_add_child(u.panel,scroll);
    ui_widget_add_child(page,u.panel);

    st.qcksec = ui_vbox();
    ui_widget_set_gap(st.qcksec, 0.0f);
    ui_widget_add_child(st.qcksec, ui_spacer(20.0f));
    lbl(st.qcksec, tx(L"快速启动"), 14.0f, pal::txtPri, true);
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
    lbl(hdr, tx(L"主机管理"), 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.badd = bttn(tx(L"+ 添加主机"), true);
    ui_widget_set_tooltip(st.badd, tx(L"新建远程主机"));
    ui_widget_add_child(hdr, st.badd);
    ui_widget_add_child(page, hdr);

    st.allCnt = lbl(page, tx(L"已配置主机  1"), 13.0f, pal::txtSec);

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
    lbl(hdr, tx(L"临时直连"), 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.prbst = sttspill(tx(L"待命"), 0);
    ui_widget_add_child(hdr, st.prbst);
    ui_widget_add_child(page, hdr);

    const UiWidget c1 = crdgls(false);
    const UiWidget c1h = mkhbox(8.0f);
    ui_widget_set_height(c1h, 36.0f);
    lbl(c1h, tx(L"本机运行环境"), 14.0f, pal::txtPri, true);
    ui_widget_add_child(c1h, ui_spacer(0));
    st.bprb = bttn(tx(L"重新探测"), false);
    ui_widget_set_tooltip(st.bprb, tx(L"探测当前主机的延迟与解码支持"));
    ui_widget_add_child(c1h, st.bprb);
    ui_widget_add_child(c1, c1h);

    const UiWidget c1r = ui_hbox();
    ui_widget_set_gap(c1r, 10.0f);
    st.qEngine = wellbox(tx(L"后端就绪"));
    ui_widget_set_expand(st.qEngine, 1);
    st.qAdp = wellbox(tx(L"DXGI适配器"));
    ui_widget_set_expand(st.qAdp, 2);
    ui_widget_add_child(c1r, st.qEngine);
    ui_widget_add_child(c1r, st.qAdp);
    ui_widget_add_child(c1, c1r);
    ui_widget_add_child(page, c1);

    const UiWidget c2 = crdgls(true);
    lbl(c2, tx(L"直连目标主机"), 14.0f, pal::txtPri, true);

    const UiWidget row1 = ui_hbox();
    ui_widget_set_gap(row1, 10.0f);
    st.qproto = localCombo(kProtocol, static_cast<int>(std::size(kProtocol)));
    ui_widget_set_width(st.qproto, 178.0f);
    st.qhost = txtin(tx(L"IP或主机名"));
    ui_widget_set_expand(st.qhost, 2);
    st.qport = txtin(tx(L"端口"));
    ui_widget_set_width(st.qport, 90.0f);
    st.quser = txtin(tx(L"登录账号"));
    ui_widget_set_expand(st.quser, 1);
    ui_widget_add_child(row1, st.qproto);
    ui_widget_add_child(row1, st.qhost);
    ui_widget_add_child(row1, st.qport);
    ui_widget_add_child(row1, st.quser);
    ui_widget_add_child(c2, row1);

    st.qpinrow = mkhbox(8.0f);
    lbl(st.qpinrow, tx(L"证书指纹"), 13.0f, pal::txtSec);
    st.qpin = txtin(tx(L"可选，通常留空"));
    ui_widget_set_expand(st.qpin, 1);
    ui_widget_add_child(st.qpinrow, st.qpin);
    ui_widget_add_child(c2, st.qpinrow);

    const UiWidget row2 = mkhbox(10.0f);
    st.qpass = pswdin(tx(L"登录密码"));
    ui_widget_set_expand(st.qpass, 1);
    st.qSave = tgglw(tx(L"同步到档案"));
    ui_toggle_set_on_immediate(st.qSave, 0);
    ui_widget_set_tooltip(st.qSave, tx(L"连接前写回当前主机档案"));
    st.qGo = bttn(tx(L"立即连接"), true);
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
    lbl(hdr, tx(L"信任主机"), 22.0f, pal::txtPri, true);
    ui_widget_add_child(page, hdr);

    const UiWidget credBox = mkhbox(8.0f);
    ui_widget_set_width(credBox, 348.0f);
    st.wlsaf = wellbox(tx(L"凭据状态未读取"));
    ui_widget_set_expand(st.wlsaf, 1);
    st.bclrcrd = bttn(tx(L"清除凭据"), false);
    ui_widget_add_child(credBox, st.wlsaf);
    ui_widget_add_child(credBox, st.bclrcrd);
    ui_widget_add_child(page, setrow(ico::kKey, tx(L"凭据状态"), credBox,
                                     tx(L"仅使用Win32凭据管理器加密存放密码")));

    lbl(page, tx(L"已信任主机指纹"), 13.0f, pal::txtSec);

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
    st.settitle = lbl(hdr, tx(L"AppleVNC设置"), 22.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.sethost = lbl(hdr, L"", 13.0f, pal::txtSec);
    ui_widget_add_child(page, hdr);

    const UiWidget bar = ui_hbox();
    ui_widget_set_height(bar, 34.0f);
    ui_widget_set_gap(bar, 12.0f);
    for (int i = 0; i < SET_COUNT; ++i) {
        st.setTabs[i] = mksubtab(tx(kSetTabs[i]), i == SET_DISP);
        if(i>=SET_MOON_VIDEO && i<=SET_MOON_NET) iwmeiui::tooltip(st.setTabs[i],tx(L"此主机的串流参数在下次连接时生效"));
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
        ui_widget_set_gap(box, 8.0f);
        ui_widget_set_padding(box, 0.0f, 0.0f, 12.0f, 4.0f);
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
        const UiWidget w = localCombo(opts, static_cast<int>(std::size(opts)));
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
        browse = icoact(ico::kFolder, tx(L"浏览路径"));
        ui_widget_add_child(bx, input);
        ui_widget_add_child(bx, browse);
        row(box, ico::kFolder, title, bx, tip);
    };

    // 显示与传输通道。
    const UiWidget display = list(SET_DISP);
    st.cmchan = combo(display, ico::kWifi, tx(L"画面传输"), kChanOpts, tx(L"高清使用HEVC，标准使用帧缓冲"));
    st.cmwinm = combo(display, ico::kWindow, tx(L"播放窗口模式"), kWinModeOpts, tx(L"仅高清媒体流支持无边框和独占全屏"));
    st.cmsess = combo(display, ico::kComp, tx(L"远程登录会话"), kSessOpts, tx(L"共享当前控制台或请求独立登录会话"));
    st.cmdsrc = combo(display, ico::kDisp, tx(L"远端显示源"), kDispSrcOpts,
                      tx(L"跟随Mac使用整个桌面；现有显示器共享真实屏幕；新建虚拟屏开独立画布"));
    st.indisp = field(display, ico::kDisp, tx(L"显示器ID"), tx(L"例如1或76，0为整个桌面"),
                      tx(L"现有显示器ID可从连接后的诊断日志查看"), &st.rdisp);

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
    row(display, ico::kMax, tx(L"初始窗口尺寸"), sz, tx(L"播放窗口客户区宽高；虚拟屏模式同时作为画布基数"), &st.rsz);
    st.cmvsc = combo(display, ico::kDisp, tx(L"缩放倍率"), kVscaleOpts,
                     tx(L"按初始窗口尺寸缩放虚拟屏：0.5x省带宽偏糊，1.0x清晰，2x按HiDPI渲染"), &st.rvsc);
    st.cmfps = combo(display, ico::kFlash, tx(L"请求帧率"), kFpsOpts, tx(L"仅高清虚拟屏，向Mac请求帧率及刷新率"), &st.rfps);
    std::vector<std::wstring> adpNames;
    for (const auto& a : st.adps) adpNames.push_back(a.name);
    if (adpNames.empty()) adpNames.push_back(tx(L"默认DXGI适配器"));
    st.cmadp = localCombo(nullptr, 0);
    cmbitms(st.cmadp, adpNames, 0);
    ui_widget_set_width(st.cmadp, 220.0f);
    row(display, ico::kDisp, tx(L"显卡适配器"), st.cmadp, tx(L"本地硬解和渲染使用的DXGI适配器"));
    st.cmqual = combo(display, ico::kFlash, tx(L"标准画面画质"), kQualOpts, tx(L"仅主动选择标准画面时使用"));
    st.cmband = combo(display, ico::kGridAll, tx(L"并行条带数"), kBandOpts, tx(L"四并行条带需要支持多条带的桥接库"));
    st.cmfmt = combo(display, ico::kTools, tx(L"像素格式"), kFmtOpts, tx(L"高清媒体流请求的像素格式"));
    st.cmvmode = combo(display, ico::kWifi, tx(L"编码模式"), kVmodeOpts,
                       tx(L"自动按条带选择；远程自适应适合跨网与无线，近场高码率锁定20~40Mbps"));
    st.cmmaxbr = combo(display, ico::kFlash, tx(L"码率上限"), kMaxBrOpts,
                       tx(L"限制Apple媒体流最大编码码率，降低公网或无线丢包"));
    st.tgfull = toggle(display, ico::kDisp, tx(L"全范围颜色"), tx(L"以完整量化范围解释视频颜色"));
    st.tgcurt = toggle(display, ico::kLock, tx(L"启动本地幕帘"), tx(L"遮挡此电脑的播放画面，按F12切换"));

    // 键鼠、剪贴板和观看模式。
    const UiWidget input = list(SET_INTER);
    st.tgobs = toggle(input, ico::kEyeOff, tx(L"仅观看"), tx(L"观看远程画面，禁止发送键鼠输入和拖放"));
    st.tgcapkey = toggle(input, ico::kKbd, tx(L"转发系统快捷键"), tx(L"仅高清无边框或独占全屏时可用"));
    st.tgaltswp = toggle(input, ico::kKbd, tx(L"交换Win与Alt"), tx(L"仅开启系统快捷键转发时生效"));
    st.cmcurm = combo(input, ico::kMouse, tx(L"指针来源"), kCurModeOpts, tx(L"由视频流显示光标，或由Windows本机绘制"));
    st.cmcurst = combo(input, ico::kCursor, tx(L"光标样式"), kCurStyleOpts, tx(L"只在本机绘制模式下生效"));
    pathrow(input, tx(L"光标主题目录"), st.incthm, st.bcthm, tx(L"使用内置主题"),
            tx(L"选择包含theme.json的目录，留空使用内置主题"));
    st.bcurimp = bttn(tx(L"选择来源"), false);
    row(input, ico::kCursor, tx(L"导入光标主题"), st.bcurimp, tx(L"从文件或文件夹导入，随后选择含theme.json的导出子目录"));
    st.tgclip = toggle(input, ico::kCopy, tx(L"剪贴板共享"), tx(L"启用Windows与Mac之间的Apple剪贴板同步"));
    st.tgperf = toggle(input, ico::kRadar, tx(L"性能监控叠加层"), tx(L"在远端桌面右上角显示帧率、延迟、码率与卡顿时间线"));

    // 高清媒体流的播放端点及视频时钟。
    const UiWidget audio = list(SET_AUDIO);
    std::vector<std::wstring> audioNames{tx(L"系统默认播放设备")};
    for (const auto& a : st.auds) audioNames.push_back(a.name);
    st.cmaud = localCombo(nullptr, 0);
    cmbitms(st.cmaud, audioNames, 0);
    ui_widget_set_width(st.cmaud, 286.0f);
    row(audio, ico::kTools, tx(L"音频输出设备"), st.cmaud, tx(L"高清流音频播放位置，默认跟随Windows多媒体设备"));
    st.tgsyncv = toggle(audio, ico::kRefresh, tx(L"随音频同步画面"), tx(L"按音频时钟平滑提交视频，可能增加画面延迟"));

    // 文件、重连和界面行为。
    const UiWidget transfer = list(SET_XFER);
    st.tgdrop = toggle(transfer, ico::kDownld, tx(L"Apple原生双向拖放"), tx(L"需要远端会话支持Apple原生拖放"));
    st.indrpd = field(transfer, ico::kFolder, tx(L"兼容投递目录"), tx(L"/Users/账号/Desktop"), tx(L"原生拖放关闭时使用的Mac侧目标目录"));
    pathrow(transfer, tx(L"文件下载目录"), st.inldir, st.bdir, tx(L"默认保存文件夹"), tx(L"远端文件下载到已有Windows目录"));
    st.inret = field(transfer, ico::kRefresh, tx(L"断线重连次数"), L"0", tx(L"会话失败后的重连次数，0表示不重连"));
    st.tgmin = toggle(transfer, ico::kMin, tx(L"连接后自动最小化"), tx(L"连接启动后自动最小化主窗口"));

    // 服务器身份验证。
    const UiWidget security = list(SET_SEC);
    st.tgtrust = toggle(security, ico::kShield, tx(L"自动信任新主机"), tx(L"首次连接自动保存Apple屏幕共享服务器指纹"));
    st.tgalw = toggle(security, ico::kLock, tx(L"允许未验证登录"), tx(L"允许无法验证服务器身份的登录方式"));

    // Moonlight 每台主机独立设置；各项使用 V+ 原生参数的取值。
    auto& u = st.ml;
    const UiWidget mv = list(SET_MOON_VIDEO), md = list(SET_MOON_DISPLAY), mi = list(SET_MOON_IO), mn = list(SET_MOON_NET);

    constexpr const wchar_t* codecs[] = {L"自动",L"H.264",L"HEVC",L"AV1",L"PyroWave"};
    constexpr const wchar_t* decoders[] = {L"自动",L"硬件解码",L"软件解码"};
    constexpr const wchar_t* windows[] = {L"窗口化",L"无边框（保留任务栏）",L"全屏（覆盖任务栏）"};
    constexpr const wchar_t* layouts[] = {L"立体声",L"5.1 环绕",L"7.1 环绕",L"7.1.4 全景声"};
    auto res = mkhbox(6.0f); ui_widget_set_size(res,220.0f,34.0f);
    u.width = txtin(tx(L"宽")); u.height = txtin(tx(L"高"));
    ui_widget_set_expand(u.width,1); ui_widget_set_expand(u.height,1);
    ui_widget_add_child(res,u.width); lbl(res,L"×",14,pal::txtSec); ui_widget_add_child(res,u.height);
    row(mv,ico::kDisp,tx(L"串流分辨率"),res,tx(L"客户端请求的画面尺寸（像素）"));
    u.fps = field(mv,ico::kFlash,tx(L"帧率"),L"60",tx(L"每秒 10 至 480 帧"));
    u.bitrate = field(mv,ico::kWifi,tx(L"视频码率（Kbps）"),L"20000",tx(L"500 至 800000 Kbps，例如 20000 为 20 Mbps"));
    u.codec = combo(mv,ico::kComp,tx(L"视频编码"),codecs,tx(L"须主机编码器兼容；实验性 PyroWave 另需本机可选模块和专用服务端"));
    u.decoder = combo(mv,ico::kComp,tx(L"解码器"),decoders,tx(L"优先使用显卡解码以降低功耗"));
    u.window = combo(mv,ico::kWindow,tx(L"显示模式"),windows,tx(L"本地播放窗口"));
    u.hdr = toggle(mv,ico::kDisp,L"HDR",tx(L"需要 HDR 显示器和兼容的主机、编码与解码器"));
    u.yuv444 = toggle(mv,ico::kDisp,L"YUV 4:4:4",tx(L"提高文字细节；需要两端硬件支持"));
    u.vsync = toggle(mv,ico::kDisp,tx(L"垂直同步"),tx(L"减少画面撕裂"));
    u.stats = toggle(mv,ico::kTools,tx(L"性能统计"),tx(L"在会话中显示串流指标"));

    u.audio = combo(mi,ico::kTools,tx(L"声道布局"),layouts,tx(L"多声道播放需要本机及服务端支持"));
    u.hostAudio = toggle(mi,ico::kTools,tx(L"主机同时播放声音"),tx(L"关闭后只在客户端播放"));
    const auto flag = [&](UiWidget box,const wchar_t* key,const wchar_t* title,const wchar_t* tip,bool initial=false) {
        u.options.push_back({key,toggle(box,ico::kTools,title,tip),0,initial,0,1});
    };
    const auto number = [&](UiWidget box,const wchar_t* key,const wchar_t* title,const wchar_t* tip,int initial,int lo,int hi) {
        u.options.push_back({key,field(box,ico::kTools,title,std::to_wstring(initial).c_str(),tip),1,initial,lo,hi});
    };
    const auto choice = [&](UiWidget box,const wchar_t* key,const wchar_t* title,const auto& opts,const wchar_t* tip,int initial,int lo=0) {
        u.options.push_back({key,combo(box,ico::kTools,title,opts,tip),2,initial,lo,lo + static_cast<int>(std::size(opts)) - 1});
    };
    flag(mv,L"framepacing",tx(L"帧间隔平滑"),tx(L"优先保持均匀的画面间隔"));
    flag(mv,L"videoenhancement",tx(L"视频超分辨率"),tx(L"NVIDIA 或 Intel 显卡硬解放大 4:2:0 画面时使用。RTX 超分需在显卡驱动中开启；其余情况显示原画"));
    lbl(md,tx(L"本机显示"),14,pal::txtPri,true);
    flag(md,L"followScreenResolution",tx(L"跟随本机分辨率"),tx(L"以当前本地屏幕覆盖手动宽高"));
    flag(md,L"followScreenFps",tx(L"跟随本机刷新率"),tx(L"以当前本地屏幕覆盖手动帧率"));
    lbl(md,tx(L"远端显示"),14,pal::txtPri,true);
    constexpr const wchar_t* physicalModes[]={L"跟随主机",L"关闭物理屏",L"显示隐私画面"};
    u.physical=combo(md,ico::kDisp,tx(L"主机物理屏状态"),physicalModes,tx(L"默认不修改；熄屏和隐私画面只在连接期间请求，强制使用虚拟屏"));
    auto physical=mkhbox(4);ui_widget_set_width(physical,220);
    u.physicalStatus=lbl(physical,tr(L"待核对",L"Not checked"),12,pal::txtSec);
    ui_widget_add_child(physical,ui_spacer(0));
    u.checkPhysical=bttn(tr(L"核对",L"Check"),false);ui_widget_add_child(physical,u.checkPhysical);
    row(md,ico::kRadar,tr(L"主机能力",L"Host capability"),physical,tr(L"核对配对状态和物理屏控制能力",L"Check pairing and physical display control"));
    constexpr const wchar_t* outputModes[]={L"跟随主机",L"请求虚拟显示器",L"指定物理显示器"};
    u.output=combo(md,ico::kDisp,tx(L"串流显示目标"),outputModes,tx(L"虚拟显示需要主机提供虚拟显示驱动，选择物理显示前请先读取列表"),&u.outputRow);
    auto screens=mkhbox(5.0f);
    ui_widget_set_width(screens,288.0f);
    u.targets=localCombo(nullptr,0); ui_widget_set_expand(u.targets,1);
    u.findDisplays=bttn(tx(L"读取列表"),false);
    ui_widget_add_child(screens,u.targets); ui_widget_add_child(screens,u.findDisplays);
    row(md,ico::kDisp,tx(L"物理显示器"),screens,tx(L"从已配对主机读取可用显示器"),&u.targetsRow);
    u.displayStatus=lbl(md,tr(L"检索显示器功能…",L"Checking displays…"),12,pal::txtSec);
    u.resetOutput=bttn(tx(L"恢复跟随主机"),false); ui_widget_add_child(md,u.resetOutput);
    constexpr const wchar_t* displayPolicy[] = {L"跟随主机",L"保持现状",L"确保启用",L"作为主屏",L"仅使用此屏",L"作为副屏"};
    choice(md,L"screencombinationmode",tx(L"主机屏幕组合"),displayPolicy,tx(L"指定主机上选中显示器的启用方式；仅在兼容的 Sunshine 衍生服务端上生效"),-1,-1);
    flag(md,L"remoteresolution",tx(L"指定主机分辨率"),tx(L"独立请求远端桌面尺寸"));
    number(md,L"remotewidth",tx(L"主机宽度"),tx(L"指定主机分辨率时生效"),1920,128,16384);
    number(md,L"remoteheight",tx(L"主机高度"),tx(L"指定主机分辨率时生效"),1080,128,16384);
    flag(md,L"remotefps",tx(L"指定主机刷新率"),tx(L"独立请求远端显示刷新率"));
    number(md,L"remotefpsrate",tx(L"主机刷新率"),tx(L"指定主机刷新率时生效"),60,1,512);
    flag(md,L"streamresolutionscale",tx(L"缩放串流画面"),tx(L"保持远端桌面尺寸，调整传输分辨率"));
    number(md,L"streamresolutionscaleratio",tx(L"串流缩放（%）"),tx(L"缩放启用后生效：20% 至 100%"),100,20,100);
    flag(md,L"ignoreaspectratio",tx(L"拉伸填满播放窗口"),tx(L"关闭时保持画面宽高比，剩余区域留黑"),true);
    flag(md,L"keepawake",tx(L"保持客户端唤醒"),tx(L"串流中保持系统唤醒"),true);
    constexpr const wchar_t* hdrFormats[] = {L"HDR10 / PQ",L"HLG"};
    choice(mv,L"hdrmode",tx(L"HDR 信号"),hdrFormats,tx(L"需要启用 Windows HDR、匹配的硬件解码器及兼容主机"),1,1);
    constexpr const wchar_t* brightness[]={L"跟随主机",L"从本地屏幕读取",L"手动指定"};
    choice(mv,L"hdrbrightnessmode",tx(L"HDR 亮度来源"),brightness,tx(L"提供给兼容服务端以匹配本地显示器的亮度范围"),0);
    auto luminance=[&](const wchar_t* key,const wchar_t* title,const wchar_t* placeholder,int upper,int def) {
        u.options.push_back({key,field(mv,ico::kDisp,title,placeholder,tx(L"单位 nit；最低亮度 ≤ 最大平均亮度 ≤ 峰值亮度")),3,def,0,upper});
    };
    luminance(L"hdrmaxbrightness",tx(L"峰值亮度"),L"1000",10000,1000);
    luminance(L"hdrminbrightness",tx(L"最低亮度"),L"0.001",100,0);
    luminance(L"hdrmaxaveragebrightness",tx(L"最大平均亮度"),L"1000",10000,1000);
    flag(mv,L"gameopts",tx(L"游戏启动优化"),tx(L"由服务端决定是否应用可用的游戏优化"),true);
    constexpr const wchar_t* mouseModes[] = {L"相对鼠标",L"绝对坐标／视频光标",L"绝对坐标／本地光标"};
    choice(mi,L"mouseMode",tx(L"鼠标模式"),mouseModes,tx(L"下次连接默认使用所选模式。串流中 Ctrl+Alt+Shift+M 切换相对与绝对，Ctrl+Alt+Shift+C 切换绝对模式的光标来源"),0);
    constexpr const wchar_t* pointerLocks[] = {L"自动",L"关闭",L"始终锁定"};
    choice(mi,L"pointerregionlock",tx(L"锁定光标范围"),pointerLocks,tx(L"控制光标是否保持在播放窗口内"),0);
    flag(mi,L"abstouchmode",tx(L"绝对触控"),tx(L"将触屏按下位置映射到远端屏幕"),true);
    flag(mi,L"swapwinaltkeys",tx(L"交换 Win 与 Alt"),tx(L"改变远端键盘映射"));
    flag(mi,L"reversescroll",tx(L"反转滚动"),tx(L"改变滚轮滚动方向"));
    flag(mi,L"swapmousebuttons",tx(L"交换鼠标左右键"),tx(L"适用于左手鼠标"));
    flag(mi,L"microphone",tx(L"麦克风回传"),tx(L"需服务端提供兼容的麦克风回传通道"));
    number(mi,L"playbackVolume",tx(L"播放音量（%）"),tx(L"本地串流音量"),100,0,100);
    flag(mi,L"muteonfocusloss",tx(L"失焦静音"),tx(L"切换到其他窗口时静音"));
    flag(mi,L"textClipboardSync",tx(L"共享文本剪贴板"),tx(L"允许与当前配对主机双向同步文本；需要服务端支持"));
    flag(mi,L"imageClipboardSync",tx(L"共享图片剪贴板"),tx(L"允许与当前配对主机双向同步 PNG 图片；需要服务端支持"));
    flag(mi,L"fileClipboardSync",tx(L"发送选定文件"),tx(L"在会话菜单中选择文件发送，不会自动传输剪贴板中的文件"),false);
    constexpr const wchar_t* menu[] = {L"关闭",L"浮动按钮",L"上边缘",L"右边缘",L"左边缘"};
    choice(mi,L"overlaymenuplacement",tx(L"会话菜单"),menu,tx(L"设置串流中的菜单入口；Ctrl+Alt+Shift+O 可打开会话菜单"),1);
    constexpr const wchar_t* keys[] = {L"关闭",L"仅全屏",L"始终"};
    choice(mi,L"capturesyskeys",tx(L"转发系统快捷键"),keys,tx(L"控制 Windows 等系统快捷键的发送目标"),1);
    flag(mi,L"nativeTouchpad",tx(L"原生触摸板"),tx(L"需要支持该扩展的服务端"));
    flag(mi,L"multicontroller",tx(L"多个手柄"),tx(L"分别传递各已连接手柄"),true);
    flag(mi,L"backgroundgamepad",tx(L"后台手柄输入"),tx(L"串流窗口失焦后继续接收手柄输入"));
    flag(mi,L"gamepadmouse",tx(L"手柄模拟鼠标"),tx(L"允许用手柄操作桌面"),true);
    flag(mi,L"swapfacebuttons",tx(L"交换手柄面键"),tx(L"交换手柄 AB／XY 按键"));
    constexpr const wchar_t* dualSense[] = {L"原生设备",L"模拟"};
    choice(mi,L"dualSenseHapticsMode",tx(L"DualSense 触觉反馈"),dualSense,tx(L"当前仅支持普通振动，尚无原生高清触觉输出"),0);
    flag(mi,L"nativeDualSense",tx(L"原生 DualSense 输入"),tx(L"直接读取 USB 或蓝牙手柄的按键、摇杆和触点；使用 DS4Windows 时建议关闭"));
    number(mi,L"dualSenseBtHapticsGain",tx(L"蓝牙触觉增益（%）"),tx(L"需要蓝牙高清触觉输出，当前不可用"),200,50,400);
    number(mi,L"gamepaddeadzone",tx(L"手柄死区（%）"),tx(L"忽略摇杆中心的小幅漂移"),0,0,30);
    constexpr const wchar_t* quitCombos[]={L"Start + Select + L1 + R1",L"Select + L1 + R1 + Y",L"Start + L1 + R1 + A",L"Start + L1 + R1 + B",L"L1 + R1 + X + Y",L"L1 + R1 + A + B"};
    choice(mi,L"gamepadquitcombo",tx(L"手柄断开组合键"),quitCombos,tx(L"选择用于结束本地串流的组合键"),0);
    flag(mn,L"usbforwarding",tx(L"允许本机 USB 转发"),tx(L"串流中按 Ctrl+Alt+Shift+U 选择设备；仅适用于启用了 USB 转发的 Foundation Sunshine 主机"));
    auto usbManage=bttn(tx(L"管理设备"),false);
    row(mn,ico::kTools,tx(L"本机 USB 设备"),usbManage,tx(L"授权或取消指定设备；使用系统 usbipd-win 驱动"));
    ui_widget_on_click(usbManage,[](UiWidget,void* ud){auto& st=*static_cast<AppSt*>(ud);moonUsbMenu(static_cast<HWND>(ui_window_hwnd(st.win)));},&st);
    lbl(mn,tx(L"网络"),14,pal::txtPri,true);
    flag(mn,L"quitAppAfter",tx(L"断开时结束远端应用"),tx(L"默认保留主机应用，以便下次继续；仅主动断开时适用"));
    flag(mn,L"connectionWarnings",tx(L"提示网络丢帧"),tx(L"串流出现持续丢帧时在画面中提示"),true);
    flag(mn,L"configurationWarnings",tx(L"提示配置降级"),tx(L"所选的可选功能无法启用时在画面中说明"),true);
    flag(mn,L"detectNetworkBlocking",tx(L"使用公共端口诊断"),tx(L"连接失败时访问 qt.conntest.moonlight-stream.org，核对本地网络是否拦截串流端口"),false);
    flag(mn,L"sunshineabr",tx(L"自适应码率（ABR）"),tx(L"由兼容服务端配合调整码率"));
    constexpr const wchar_t* fecModes[]={L"跟随主机",L"自适应",L"固定比例"};
    u.fecMode=combo(mn,ico::kWifi,tx(L"丢包保护（FEC）"),fecModes,tx(L"可委托主机、按网络自适应或选择固定冗余"));
    u.fecValue=field(mn,ico::kWifi,tx(L"冗余比例（%）"),L"20",tx(L"0 至 100；0 表示关闭 FEC"),&u.fecValueRow);
    number(mn,L"packetsize",tx(L"数据包字节数（0 自动）"),tx(L"自定义为 1024 至 65504 字节，按 16 字节对齐"),0,0,65507);
    lbl(mn,tx(L"主机管理"),14,pal::txtPri,true);
    auto& fv=st.moonFiles;
    fv.browse=bttn(tx(L"浏览"),false);
    row(mn,ico::kFolder,tx(L"主机共享文件"),fv.browse,tx(L"读取此主机通过 Foundation Sunshine 发布的只读目录"));
    fv.bar=mkhbox(6.0f);fv.items=localCombo(nullptr,0);ui_widget_set_expand(fv.items,1);
    fv.up=bttn(tx(L"上一级"),false);fv.open=bttn(tx(L"进入目录"),false);fv.save=bttn(tx(L"保存到…"),false);fv.cancel=bttn(tx(L"取消下载"),false);
    for(auto w:{fv.items,fv.up,fv.open,fv.save,fv.cancel})ui_widget_add_child(fv.bar,w);
    ui_widget_set_visible(fv.cancel,false);
    ui_combobox_on_changed(fv.items,[](UiWidget,int i,void* u){moonFileSelect(*static_cast<MoonFileView*>(u),i);},&fv);
    ui_widget_add_child(mn,fv.bar);fv.status=lbl(mn,L"",12,pal::txtSec);
    fv.reveal=bttn(tx(L"在资源管理器中显示"),false);ui_widget_add_child(mn,fv.reveal);ui_widget_set_visible(fv.reveal,false);
    ui_widget_set_visible(fv.bar,false);ui_widget_set_visible(fv.status,false);
    u.mac = field(mn,ico::kWifi,tx(L"网络唤醒 MAC"),tx(L"例如 02:11:22:33:44:55"),tx(L"探测到有效地址会自动填入；仅用于唤醒该主机"));
    u.wake = bttn(tx(L"发送唤醒包"),false);
    row(mn,ico::kWifi,tx(L"网络唤醒"),u.wake,tx(L"主机须开启 Wake-on-LAN，网络须允许唤醒广播"));
    u.revoke = bttn(tx(L"管理配对"),false);
    row(mn,ico::kShield,tx(L"已授权客户端"),u.revoke,tx(L"在此主机的 Sunshine 管理页面撤销指定客户端"));
    // Windows 会话只显示发布后端实际采用的 RDP 选项。
    const UiWidget rdp = list(SET_RDP);
    st.rd.sizing = combo(rdp, ico::kDisp, tx(L"桌面缩放"), kRdpSizing,
                         tx(L"动态分辨率随窗口调整远端桌面；等比适配固定远端分辨率；原始大小不缩放并可滚动"));
    st.rd.display = field(rdp, ico::kDisp, tx(L"远端分辨率"), tx(L"留空跟随窗口"),
                          tx(L"例如1920x1080，宽高各200至8192；动态分辨率下由窗口自动决定"), &st.rd.rsz);
    st.rd.window = combo(rdp, ico::kWindow, tx(L"播放窗口模式"), kWinModeOpts, tx(L"窗口化、无边框或独占全屏"));
    const UiWidget rdpSize = mkhbox(6.0f);
    ui_widget_set_size(rdpSize, 220.0f, 34.0f);
    st.rd.width = txtin(L"1280");
    st.rd.height = txtin(L"720");
    ui_widget_set_expand(st.rd.width, 1);
    ui_widget_set_expand(st.rd.height, 1);
    ui_widget_add_child(rdpSize, st.rd.width);
    lbl(rdpSize, L"×", 14.0f, pal::txtSec);
    ui_widget_add_child(rdpSize, st.rd.height);
    row(rdp, ico::kMax, tx(L"初始窗口尺寸"), rdpSize, tx(L"本地播放窗口客户区宽高；固定分辨率时作为缩放基准"), &st.rd.rsz);
    st.rd.fps = combo(rdp, ico::kFlash, tx(L"呈现帧率上限"), kFpsOpts, tx(L"限制本机呈现帧率，不更改远端刷新率"));
    st.rd.audio = localCombo(nullptr, 0);
    cmbitms(st.rd.audio, audioNames, 0);
    ui_widget_set_width(st.rd.audio, 286.0f);
    row(rdp, ico::kTools, tx(L"音频输出设备"), st.rd.audio, tx(L"选择Windows播放端点"));
    st.rd.clipboard = toggle(rdp, ico::kCopy, tx(L"剪贴板重定向"), tx(L"允许在两端同步剪贴板"));
    st.rd.mic = toggle(rdp, ico::kTools, tx(L"麦克风重定向"), tx(L"允许远端会话访问本机麦克风"));
    pathrow(rdp, tx(L"共享本地磁盘"), st.rd.drive, st.rd.browse, L"C,D,F",
            tx(L"填写须共享的盘符，用逗号分隔。选盘根目录共享整盘，选子目录仍映射为Share。留空关闭。"));
    st.rd.observe = toggle(rdp, ico::kEyeOff, tx(L"仅观看"), tx(L"关闭键鼠输入和交互重定向"));
    st.rd.capture = toggle(rdp, ico::kKbd, tx(L"转发系统快捷键"), tx(L"仅在无边框或独占全屏的可控会话中可用"));
    st.rd.swap = toggle(rdp, ico::kKbd, tx(L"交换Win与Alt"), tx(L"需要开启系统快捷键转发"));
    st.rd.tcp = toggle(rdp, ico::kWifi, tx(L"仅使用TCP"), tx(L"关闭可靠UDP协商，后续重连默认使用TCP"));
    st.rd.retries = field(rdp, ico::kRefresh, tx(L"断线重连次数"), L"3", tx(L"0表示不重连"));
    st.rd.pin = field(rdp, ico::kShield, tx(L"证书指纹"), tx(L"可选，通常留空"),
                       tx(L"软件在连接时提示确认。仅需固定某张证书时填写"));

    return page;
}

// 应用设置复用主机设置的页签和单层条目。
UiWidget bldAppSettings(AppSt& st) {
    const auto page=ui_vbox();ui_widget_set_expand(page,1);ui_widget_set_gap(page,12);
    const auto header=mkhbox(12);ui_widget_set_height(header,38);
    lbl(header,tr(L"应用设置",L"App settings"),22,pal::txtPri,true);ui_widget_add_child(page,header);
    const auto tabs=ui_hbox();ui_widget_set_height(tabs,34);ui_widget_set_gap(tabs,12);
    const wchar_t* titles[]={tr(L"常规",L"General"),tr(L"高级",L"Advanced"),tr(L"关于",L"About"),tr(L"诊断",L"Diagnostics")};
    for(int i=0;i<APP_LEGAL;++i){st.appTabs[i]=mksubtab(titles[i],i==APP_GENERAL);ui_widget_add_child(tabs,st.appTabs[i]);}
    st.appDiag=st.appTabs[APP_DIAG];st.appBack=st.appTabs[APP_ABOUT];ui_widget_add_child(page,tabs);
    const auto host=ui_vbox();ui_widget_set_expand(host,1);ui_widget_add_child(page,host);
    const auto list=[&](AppTab sub){
        const auto sc=scrlv(),box=ui_vbox();ui_widget_set_gap(box,8);ui_widget_set_padding(box,0,0,12,4);
        ui_scroll_set_content(sc,box);st.appPages[sub]=sc;ui_widget_add_child(host,sc);
        ui_widget_set_visible(sc,sub==APP_GENERAL);return box;
    };
    const auto add=[&](UiWidget box,const char* svg,const wchar_t* title,UiWidget control,const wchar_t* tip,UiWidget leading=0){
        const auto row=setrow(svg,title,control,tip,{},leading);ui_widget_add_child(box,row);return row;
    };
    const auto general=list(APP_GENERAL);
    const wchar_t* languages[]={tr(L"跟随系统",L"System"),L"简体中文",L"English"};
    const wchar_t* starts[]={tr(L"上次主机",L"Last host"),tr(L"全部主机",L"All hosts"),tr(L"临时直连",L"Quick connect")};
    const wchar_t* polls[]={tr(L"仅Sunshine",L"Sunshine only"),tr(L"关闭",L"Off"),tr(L"全部·30秒",L"All · 30s"),
        tr(L"全部·60秒",L"All · 60s"),tr(L"全部·2分钟",L"All · 2min"),tr(L"全部·5分钟",L"All · 5min")};
    st.appLang=localCombo(languages,3);ui_widget_set_width(st.appLang,220);
    add(general,ico::kSetting,tr(L"界面语言",L"Language"),st.appLang,tr(L"下次启动时生效",L"Applies on the next launch."));
    st.appStart=localCombo(starts,3);ui_widget_set_width(st.appStart,220);
    add(general,ico::kGridAll,tr(L"启动页",L"Start page"),st.appStart,tr(L"下次启动进入所选页面",L"Page shown when the app starts."));
    st.appRestore=tgglw(L"");
    add(general,ico::kWindow,tr(L"恢复窗口大小",L"Remember window size"),st.appRestore,tr(L"恢复上次主窗口尺寸和最大化状态",L"Restore the main window size and maximized state."));
    st.appPoll=localCombo(polls,6);ui_widget_set_width(st.appPoll,220);
    add(general,ico::kRadar,tr(L"后台巡检",L"Background checks"),st.appPoll,tr(L"默认每60秒仅检查Sunshine在线状态，最小化时暂停",L"By default, check Sunshine hosts every 60 seconds. Pauses when minimized."));
    st.appRefresh=bttn(tr(L"刷新全部",L"Refresh all"),false);
    add(general,ico::kRefresh,tr(L"主机在线状态",L"Host availability"),st.appRefresh,tr(L"手动刷新所有已配置主机",L"Manually check all configured hosts."));
    const auto advanced=list(APP_ADVANCED);
    const auto path=[&](const wchar_t* title, UiWidget& input, UiWidget& browse,const wchar_t* placeholder,const wchar_t* tip,bool test=false){
        const auto control=mkhbox(4);ui_widget_set_width(control,320.0f);
        input=txtin(placeholder);ui_widget_set_expand(input,1);
        browse=icoact(ico::kFolder,tr(L"浏览路径",L"Browse path"));
        ui_widget_add_child(control,input);ui_widget_add_child(control,browse);
        if(test){st.btestoff=bttn(tr(L"测试",L"Test"),false);ui_widget_add_child(control,st.btestoff);}
        add(advanced,ico::kFolder,title,control,tip);
    };
    path(tr(L"后端程序",L"Backend"),st.inexe,st.bexe,L"mirrorage.exe",tr(L"Rust后端可执行文件",L"Rust backend executable."));
    path(tr(L"解码桥接库",L"Decoder bridge"),st.indll,st.bdll,L"mirrorage-nvdec-bridge.dll",tr(L"硬件解码桥接库路径",L"Path to the hardware decoding bridge."));
    path(tr(L"离线解码",L"Offline decoding"),st.inoff,st.boff,tr(L"选择码流",L"Select a stream"),tr(L"选择本地Annex B码流测试解码",L"Test decoding with a local Annex B bitstream."),true);
    const auto about=list(APP_ABOUT);
    // Single-layer identity card: app identity on the left, links on the right.
    const auto identityInfo=mkhbox(16);ui_widget_set_expand(identityInfo,1);
    ui_widget_add_child(identityInfo,aboutPicture(false,88));
    const auto brand=ui_vbox();ui_widget_set_gap(brand,8);ui_widget_set_expand(brand,1);
    lbl(brand,L"Mirrorage",28,pal::txtPri,true);
    lbl(brand,(L"v"+diagnostics::version()).c_str(),16,pal::txtSec);
    ui_widget_add_child(identityInfo,brand);
    const auto links=ui_vbox();ui_widget_set_size(links,208,88);ui_widget_set_gap(links,8);
    const auto link=[&](UiWidget picture,const wchar_t* text,UiWidget& action,const wchar_t* tip){
        const auto r=mkhbox(8);ui_widget_set_height(r,40);
        ui_widget_add_child(r,picture);
        const auto name=lbl(r,text,14,pal::txtPri);ui_widget_set_expand(name,1);
        action=icoact(ico::kLink,tip);ui_widget_add_child(r,action);iwmeiui::tooltip(r,tip);
        ui_widget_add_child(links,r);return r;
    };
    st.avatar=aboutPicture(true,32);
    st.authorRow=link(st.avatar,L"iwmei",st.authorLink,tr(L"作者主页",L"Author's GitHub profile"));
    st.repoRow=link(aboutPicture(false,32),L"MirrorageWin",st.repoLink,tr(L"项目仓库",L"Project repository"));
    const auto identity=setrow(nullptr,nullptr,links,nullptr,{},identityInfo);
    ui_widget_set_height(identity,112);ui_widget_set_gap(identity,16);ui_widget_set_padding(identity,16,12,16,12);
    ui_widget_add_child(about,identity);
    st.appTerms=icoact(ico::kRightSm,tr(L"查看用户协议",L"Read terms"));
    st.termsRow=add(about,ico::kFileCd,tr(L"用户协议",L"Terms of use"),st.appTerms,tr(L"读取用户协议",L"Read terms of use"));
    st.appPrivacy=icoact(ico::kRightSm,tr(L"查看隐私政策",L"Read privacy policy"));
    st.privacyRow=add(about,ico::kShield,tr(L"隐私政策",L"Privacy policy"),st.appPrivacy,tr(L"读取隐私政策",L"Read privacy policy"));
    const auto contact=mkhbox(4);
    lbl(contact,L"realyourpapa@gmail.com",14,pal::txtPri);
    st.contactLink=icoact(ico::kLink,tr(L"发送邮件",L"Send email"));ui_widget_add_child(contact,st.contactLink);
    add(about,ico::kUser,tr(L"联系邮箱",L"Contact"),contact,tr(L"发送邮件给开发者",L"Send an email to the developer"));
    lbl(about,L"© 2026 iwmei. All rights reserved.",12,pal::txtSec);
    const auto diag=ui_vbox();ui_widget_set_expand(diag,1);ui_widget_set_gap(diag,4);
    st.appPages[APP_DIAG]=diag;ui_widget_add_child(host,diag);ui_widget_set_visible(diag,false);
    const auto details=ui_vbox();ui_widget_set_gap(details,4);ui_widget_set_padding(details,16,4,16,4);
    std::wistringstream lines(diagnostics::fields());std::wstring line;
    while(std::getline(lines,line)){
        if(!line.empty()&&line.back()==L'\r')line.pop_back();
        auto colon=line.find(L'：');if(colon==std::wstring::npos)colon=line.find(L':');
        if(colon==std::wstring::npos)continue;
        const auto r=mkhbox(4);ui_widget_set_height(r,20);
        const auto label=lbl(r,line.substr(0,colon).c_str(),12,pal::txtSec);ui_widget_set_width(label,144);
        auto value=trmstr(line.substr(colon+1));const auto shown=lblmono(r,value.c_str(),12,pal::txtPri);ui_widget_set_expand(shown,1);
        ui_widget_add_child(details,r);
    }
    ui_widget_add_child(diag,details);
    const auto logbar=mkhbox(4);ui_widget_set_height(logbar,36);
    const auto logTitle=lbl(logbar,tr(L"日志",L"Logs"),14,pal::txtPri,true);
    iwmeiui::tooltip(logTitle,tr(L"最近300条记录",L"Latest 300 entries"));
    ui_widget_add_child(logbar,ui_spacer(0));
    st.bexportlog=bttn(tr(L"导出",L"Export"),false);
    st.bcpylog=icoact(ico::kCopy,tr(L"复制日志",L"Copy logs"));
    st.bclrlog=icoact(ico::kTrash,tr(L"清空日志",L"Clear logs"));
    for(const auto w:{st.bexportlog,st.bcpylog,st.bclrlog})ui_widget_add_child(logbar,w);
    ui_widget_add_child(diag,logbar);

    const auto legal=ui_vbox();ui_widget_set_expand(legal,1);ui_widget_set_gap(legal,4);
    const auto legalHdr=mkhbox(4);ui_widget_set_height(legalHdr,36);
    st.legalBack=icoact(ico::kLeftSm,tr(L"返回",L"Back"));ui_widget_add_child(legalHdr,st.legalBack);
    st.legalTitle=lbl(legalHdr,L"",22,pal::txtPri,true);ui_widget_add_child(legal,legalHdr);

    ui_widget_set_visible(legal,false);st.appPages[APP_LEGAL]=legal;ui_widget_add_child(host,legal);
    return page;
}

// 构建第 5 页：编辑主机详情子页。
UiWidget bldp5(AppSt& st) {
    const UiWidget page = ui_vbox();
    ui_widget_set_expand(page, 1);
    ui_widget_set_gap(page, 12.0f);

    const UiWidget hdr = mkhbox(10.0f);
    ui_widget_set_height(hdr, 44.0f);
    st.beditBack = bttn(tx(L"返回首页"), false);
    ui_widget_add_child(hdr, st.beditBack);
    lbl(hdr, tx(L"主机配置详情"), 20.0f, pal::txtPri, true);
    ui_widget_add_child(hdr, ui_spacer(0));
    st.beditSav = bttn(tx(L"保存配置"), true);
    ui_widget_add_child(hdr, st.beditSav);
    ui_widget_add_child(page, hdr);

    const UiWidget sc = scrlv();
    const UiWidget lst = ui_vbox();
    ui_widget_set_gap(lst, 10.0f);
    ui_widget_set_padding(lst, 0.0f, 0.0f, 12.0f, 6.0f);

    auto addIn = [&](const char* svg, const wchar_t* title, UiWidget ctrl, float w, const wchar_t* tip) {
        ui_widget_set_width(ctrl, w);
        auto row = setrow(svg, title, ctrl, tip);
        ui_widget_add_child(lst, row);
        return row;
    };
    st.inname = txtin(tx(L"主机名称"));
    addIn(ico::kImac, tx(L"档案名称"), st.inname, 220.0f, tx(L"侧栏显示的主机名称"));
    st.inproto = localCombo(kProtocol, static_cast<int>(std::size(kProtocol)));
    addIn(ico::kComp, tx(L"连接协议"), st.inproto, 220.0f, tx(L"Moonlight 支持 Sunshine 和兼容服务端"));
    st.inhost = txtin(tx(L"IP或主机名"));
    auto address = mkhbox(8);
    ui_widget_set_expand(st.inhost,1);
    st.discoverMoon=bttn(tx(L"查找"),false);
    ui_widget_set_width(st.discoverMoon,56);
    ui_widget_set_tooltip(st.discoverMoon,tx(L"查找局域网内的 Sunshine 主机"));
    ui_widget_add_child(address,st.inhost);
    ui_widget_add_child(address,st.discoverMoon);
    addIn(ico::kWifi, tx(L"主机地址"), address, 220.0f, tx(L"输入远端 IP 或主机名"));
    auto found=mkhbox(8);
    st.foundList=localCombo(nullptr,0);
    ui_widget_set_expand(st.foundList,1);
    st.applyFound=bttn(tx(L"填入"),false);
    ui_widget_set_width(st.applyFound,56);
    ui_widget_add_child(found,st.foundList);
    ui_widget_add_child(found,st.applyFound);
    st.foundRow=addIn(ico::kWifi,tx(L"附近主机"),found,220.0f,tx(L"将所选主机的地址和端口填入当前配置"));
    ui_widget_set_visible(st.foundRow,false);
    st.inport = txtin(tx(L"端口"));
    addIn(ico::kLink, tx(L"服务端口"), st.inport, 220.0f, L"AppleVNC 5900，RDP 3389，Sunshine 47989");
    auto pairing=mkhbox(8);
    st.ml.pairStatus=lbl(pairing,tx(L"待验证"),14,pal::txtSec);
    ui_widget_set_expand(st.ml.pairStatus,1);
    st.ml.pair=bttn(tx(L"验证配对"),false);
    ui_widget_set_width(st.ml.pair,86);
    ui_widget_add_child(pairing,st.ml.pair);
    st.ml.pairBox=addIn(ico::kKey,tx(L"Sunshine 配对"),pairing,220.0f,tx(L"验证主机身份；首次连接时，在 Sunshine 管理页输入此处显示的 PIN。"));
    st.inuser = txtin(tx(L"登录账号"));
    st.ml.userRow = addIn(ico::kUser, tx(L"登录账号"), st.inuser, 220.0f, tx(L"远程系统上的用户名"));
    st.inpass = pswdin(tx(L"留空读取已存凭据"));
    st.ml.passRow = addIn(ico::kLock, tx(L"登录密码"), st.inpass, 220.0f, tx(L"密码不会明文写入INI配置"));
    st.tgcred = tgglw(L"");
    st.ml.credRow = setrow(ico::kKey, tx(L"保存凭据"), st.tgcred, tx(L"启用后加密写入系统凭据管理器"));
    ui_widget_add_child(lst, st.ml.credRow);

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
    st.bxferBack = bttn(tx(L"返回首页"), false);
    ui_widget_add_child(hdr, st.bxferBack);
    lbl(hdr, tx(L"文件传输"), 20.0f, pal::txtPri, true);
    ui_widget_add_child(page, hdr);

    st.inmsrc = txtin(tr(L"/Users/账号/Desktop/sample.zip",L"/Users/account/Desktop/sample.zip"));
    ui_widget_set_width(st.inmsrc, 300.0f);
    ui_widget_add_child(page, setrow(ico::kFileCd, tx(L"Mac源文件路径"), st.inmsrc, tx(L"待传输的远端Mac文件完整路径")));

    const UiWidget dirBx = ui_hbox();
    ui_widget_set_width(dirBx, 300.0f);
    ui_widget_set_gap(dirBx, 6.0f);
    st.inldir2 = txtin(tx(L"选择保存目录"));
    ui_widget_set_expand(st.inldir2, 1);
    st.bdir2 = icoact(ico::kFolder, tx(L"选择本地目录"));
    ui_widget_add_child(dirBx, st.inldir2);
    ui_widget_add_child(dirBx, st.bdir2);
    ui_widget_add_child(page, setrow(ico::kFolder, tx(L"本地保存目录"), dirBx, tx(L"传输文件到本地后的存放文件夹")));

    const UiWidget card = crdgls(false);
    const UiWidget top = ui_hbox();
    ui_widget_set_height(top, 36.0f);
    st.lbldnl = lblmono(top, tx(L"准备就绪"), 12.0f, pal::txtSec);
    ui_widget_set_expand(st.lbldnl, 1);
    st.bdnl = bttn(tx(L"开始下载"), true);
    ui_widget_add_child(top, st.bdnl);
    ui_widget_add_child(card, top);
    st.pbdnl = prgss();
    ui_widget_add_child(card, st.pbdnl);
    ui_widget_add_child(page, card);
    return page;
}

// 绑定全部界面事件与跨控件联动。
void promptLocaleRestart(AppSt& st){
    if(st.sess.running.load()||st.ml.busy||st.discovering||st.probing){
        ui_toast_ex(st.win,tr(L"语言将在下次启动生效",L"Language will change on the next launch."),2200,0,2,UI_TOAST_ANIM_FADE);return;
    }
    const wchar_t* choices[]={tr(L"立即重启",L"Restart now"),tr(L"稍后",L"Later")};
    if(ui_msgbox(st.win,tr(L"切换语言",L"Change language"),tr(L"重启后生效",L"Restart to apply the selected language."),choices,2,0,1,UI_MSGBOX_ICON_QUESTION)!=0)return;
    wchar_t exe[32768]{};const auto n=GetModuleFileNameW(nullptr,exe,32768);
    if(!n||n>=32768)return;
    std::wstring cmd=L"\""+std::wstring(exe)+L"\"";STARTUPINFOW si{};si.cb=sizeof(si);PROCESS_INFORMATION pi{};
    if(!CreateProcessW(exe,cmd.data(),nullptr,nullptr,FALSE,0,nullptr,nullptr,&si,&pi)){
        ui_toast_ex(st.win,tr(L"重启失败",L"Restart failed"),2200,0,2,UI_TOAST_ANIM_FADE);return;
    }
    CloseHandle(pi.hThread);CloseHandle(pi.hProcess);
    PostMessageW(static_cast<HWND>(ui_window_hwnd(st.win)),WM_CLOSE,0,0);
}
void saveGlobalPaths(AppSt& st){
    st.cfg.rustexe=getin(st.inexe);st.cfg.dllpath=getin(st.indll);st.cfg.offln=getin(st.inoff);
    if(!svprfs(st.cfg)||!svcfg(st.cfg)){
        logEvent(st,diagnostics::ConfigError);
        ui_toast_ex(st.win,tx(L"应用设置保存失败"),2000,0,3,UI_TOAST_ANIM_FADE);
    }
    updsum(st);
}
void wireev(AppSt& st) {
    ui_widget_on_click(st.ml.resetOutput,[](UiWidget,void* ud){
        auto& state=*static_cast<AppSt*>(ud); auto& p=curprf(state);
        p.ml.output=0; p.ml.physicalMode=0; p.ml.displayTarget.clear();
        state.loading=true; ui_combobox_set_selected(state.ml.output,0); ui_combobox_set_selected(state.ml.physical,0); state.loading=false;
        svall(state,false);
    },&st);
    for(auto w:{st.moonFiles.browse,st.moonFiles.up,st.moonFiles.open,st.moonFiles.save,st.moonFiles.cancel,st.moonFiles.reveal})
        ui_widget_on_click(w,[](UiWidget w,void* ud){auto& st=*static_cast<AppSt*>(ud);moonFileClick(st.moonFiles,curprf(st),static_cast<HWND>(ui_window_hwnd(st.win)),w);ui_window_relayout(st.win);},&st);
    ui_widget_on_click(st.ml.checkPhysical,[](UiWidget,void* ud){moonAction(*static_cast<AppSt*>(ud),MoonAction::status);},&st);
    ui_widget_on_click(st.ml.findDisplays, [](UiWidget,void* ud){moonAction(*static_cast<AppSt*>(ud),MoonAction::displays);},&st);
    ui_widget_on_click(st.ml.edit,[](UiWidget,void* ud){swpage(*static_cast<AppSt*>(ud),PAGE_EDIT);},&st);
    ui_widget_on_click(st.ml.disconnect,[](UiWidget,void* ud){
        auto& s=*static_cast<AppSt*>(ud);const auto& p=curprf(s);
        if(s.sess.running.load()&&s.sess.moonSession&&p.moon&&p.host==s.seshost&&p.port==s.sesport)moonRequestDisconnect(s.sess);
    },&st);
    const auto hostAction = [](UiWidget btn, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (btn == state.ml.quit) {
            const wchar_t* options[] = {tx(L"结束远端应用"),tx(L"取消")};
            if (ui_msgbox(state.win,tx(L"结束远端应用？"),tx(L"这会关闭主机上正在串流的应用，未保存的进度可能丢失。只想断开本机时，请关闭串流窗口。"),options,2,1,1,UI_MSGBOX_ICON_WARNING) != 0) return;
        }
        if(btn==state.ml.refresh)loadGallery(state,true);
        else moonAction(state, btn == state.ml.pair ? MoonAction::configure : MoonAction::quit);
    };
    for (auto btn : {st.ml.pair, st.ml.refresh, st.ml.quit}) ui_widget_on_click(btn,hostAction,&st);
    ui_widget_on_click(st.tbSet,[](UiWidget,void* ud){swapp(*static_cast<AppSt*>(ud),APP_GENERAL);},&st);
    for(auto w:st.appTabs)ui_widget_on_click(w,[](UiWidget tab,void* ud){auto& s=*static_cast<AppSt*>(ud);for(int i=0;i<APP_LEGAL;++i)if(s.appTabs[i]==tab){swapp(s,i);break;}},&st);
    ui_widget_on_click(st.legalBack,[](UiWidget,void* ud){swapp(*static_cast<AppSt*>(ud),APP_ABOUT);},&st);
    for(const auto w:{st.authorLink,st.authorRow,st.repoLink,st.repoRow,st.contactLink})ui_widget_on_click(w,[](UiWidget button,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        const wchar_t* url=button==state.contactLink?L"mailto:realyourpapa@gmail.com":
            button==state.authorLink||button==state.authorRow?L"https://github.com/yourpapayouknow":L"https://github.com/yourpapayouknow/MirrorageWin";
        if(state.isolatedTest){state.lastExternal=url;return;}
        if(reinterpret_cast<INT_PTR>(ShellExecuteW(nullptr,L"open",url,nullptr,nullptr,SW_SHOWNORMAL))<=32)
            ui_toast_ex(state.win,tx(L"无法打开链接"),2000,0,2,UI_TOAST_ANIM_FADE);
    },&st);
    for(const auto w:{st.appTerms,st.appPrivacy,st.termsRow,st.privacyRow})ui_widget_on_click(w,[](UiWidget button,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        const bool privacy=button==state.appPrivacy||button==state.privacyRow;
        state.legalGeo=state.isolatedTest&&state.testGeoActive?state.testGeo:currentGeo();
        const auto title=privacy?tr(L"隐私政策",L"Privacy policy"):tr(L"用户协议",L"Terms of use");
        auto text=readLegal(privacy,state.legalGeo);
        if(text.empty())text=state.legalGeo.empty()?tr(L"无法读取地区设置",L"Unable to read the region setting."):tr(L"本文书暂留空",L"This document is not yet available.");
        if(!state.legalBody){state.legalBody=txtarea(L"",true);ui_widget_set_font_size(state.legalBody,14);ui_widget_set_expand(state.legalBody,1);ui_widget_add_child(state.appPages[APP_LEGAL],state.legalBody);}
        ui_label_set_text(state.legalTitle,title);ui_text_area_set_text(state.legalBody,text.c_str());
        ui_text_area_set_selection(state.legalBody,0,0);
        swapp(state,APP_LEGAL);
    },&st);
    const auto prefChanged=[](UiWidget,int,void* ud){
        auto& state=*static_cast<AppSt*>(ud);if(state.loading)return;
        const auto priorStart=state.cfg.startupPage,priorPoll=state.cfg.hostPollSeconds,priorLang=state.cfg.language;
        const bool priorRestore=state.cfg.restoreMainWindow;
        const int lang=ui_combobox_get_selected(state.appLang);if(lang>=0&&lang<=2)state.cfg.language=lang;
        const int start=ui_combobox_get_selected(state.appStart);if(start>=0&&start<=2)state.cfg.startupPage=start;
        state.cfg.restoreMainWindow=ui_toggle_get_on(state.appRestore)!=0;
        if(state.cfg.restoreMainWindow)saveMainWindow(state);
        const int poll=ui_combobox_get_selected(state.appPoll);
        if(poll>=0&&poll<static_cast<int>(std::size(kPollSeconds)))state.cfg.hostPollSeconds=kPollSeconds[poll];
        if(!svprfs(state.cfg)){
            state.cfg.startupPage=priorStart;state.cfg.hostPollSeconds=priorPoll;state.cfg.restoreMainWindow=priorRestore;state.cfg.language=priorLang;
            state.loading=true;ui_combobox_set_selected(state.appLang,priorLang);ui_combobox_set_selected(state.appStart,priorStart);ui_toggle_set_on_immediate(state.appRestore,priorRestore);
            for(int i=0;i<static_cast<int>(std::size(kPollSeconds));++i)if(kPollSeconds[i]==priorPoll)ui_combobox_set_selected(state.appPoll,i);
            state.loading=false;
            ui_toast_ex(state.win,tx(L"应用设置保存失败"),2200,0,2,UI_TOAST_ANIM_FADE);return;
        }
        if(priorPoll!=state.cfg.hostPollSeconds)scheduleHostPolling(state);
        if(priorLang!=state.cfg.language&&!state.isolatedTest && (state.cfg.language==2||(state.cfg.language==0&&sysEnglish()))!=localeEnglish())promptLocaleRestart(state);
    };
    ui_combobox_on_changed(st.appLang,prefChanged,&st);ui_combobox_on_changed(st.appStart,prefChanged,&st);ui_combobox_on_changed(st.appPoll,prefChanged,&st);
    ui_toggle_on_changed(st.appRestore,prefChanged,&st);
    ui_widget_on_click(st.appRefresh,[](UiWidget,void* u){
        auto& state=*static_cast<AppSt*>(u);
        for(size_t i=0;i<state.cfg.hosts.size();++i)trgprbhost(state,i,true);
        ui_toast_ex(state.win,tx(L"已请求更新主机在线状态"),1800,0,1,UI_TOAST_ANIM_FADE);
    },&st);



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
    ui_widget_on_click(st.navSet, [](UiWidget, void* ud) {
        auto& state=*static_cast<AppSt*>(ud);
        const bool fromSunshine=state.curpage==PAGE_HOME && curprf(state).moon;
        swpage(state,PAGE_SET);
        if(fromSunshine)swsub(state,SET_MOON_VIDEO);
    }, &st);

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
        if (curprf(state).rdp || curprf(state).moon) return;
        if (!opnssh(curprf(state))) {
            ui_toast_ex(state.win, tx(L"打开终端失败，请核对地址与用户"), 2200, 0, 2, UI_TOAST_ANIM_FADE);
        }
    }, &st);
    ui_widget_on_click(st.tEdit, [](UiWidget, void* ud) { swpage(*static_cast<AppSt*>(ud), PAGE_EDIT); }, &st);

    auto openMore = [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const wchar_t* btns[] = {tx(L"探测主机"), tx(L"编辑配置"), tx(L"查看日志"), tr(L"关闭",L"Close")};
        const int r = ui_msgbox(state.win, tx(L"更多操作"), tx(L"选择针对当前主机的操作："), btns, 4, 0, 3, UI_MSGBOX_ICON_INFO);
        if (r == 0) trgprb(state);
        else if (r == 1) swpage(state, PAGE_EDIT);
        else if (r == 2) { swapp(state, APP_DIAG); }
    };
    ui_widget_on_click(st.hmMore, openMore, &st);
    ui_widget_on_click(st.tMore, openMore, &st);

    // 首页快速启动 + 添加
    ui_widget_on_click(st.qckadd, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const wchar_t* btns[] = {tx(L"低延迟模式"), tx(L"高画质模式"), tx(L"防窥模式"), tx(L"取消")};
        const int r = ui_msgbox(state.win, tx(L"添加快速启动"),
                                tx(L"选择要固定到首页的启动预设：\n低延迟为中画质，高画质为无损，防窥遮挡本机画面"),
                                btns, 4, 0, 3, UI_MSGBOX_ICON_QUESTION);
        if (r >= 0 && r <= 2) {
            QuickPrf q;
            if (r == 0) { q.name = tx(L"低延迟模式"); q.qual = 3; q.bands = 1; }
            else if (r == 1) { q.name = tx(L"高画质模式"); q.qual = 1; q.bands = 1; q.hdr = true; }
            else { q.name = tx(L"防窥模式"); q.curtain = true; q.bands = 1; }
            state.cfg.quicks.push_back(std::move(q));
            svprfs(state.cfg);
            rbdqck(state);
        }
    }, &st);

    ui_widget_on_click(st.discoverMoon,[](UiWidget,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        if (!moonAddForm(state) || state.discovering || state.ml.busy) return;
        state.discovering=true;
        state.foundHosts.clear();
        syncLookup(state);
        ui_toast_ex(state.win,tx(L"正在查找局域网主机…"),1400,0,0,UI_TOAST_ANIM_FADE);
        ui_window_relayout(state.win);
        const auto hwnd=static_cast<HWND>(ui_window_hwnd(state.win));
        const auto generation=++state.discoverGeneration;
        std::thread([hwnd,generation] {
            auto r=std::make_unique<MoonLanResult>(moonDiscoverLan());
            if (PostMessageW(hwnd,kMoonDiscoverDone,generation,reinterpret_cast<LPARAM>(r.get()))) r.release();
        }).detach();
    },&st);
    ui_widget_on_click(st.applyFound,[](UiWidget,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        if (!moonAddForm(state) || state.ml.busy) return;
        int index=ui_combobox_get_selected(state.foundList);
        if (index<0 || static_cast<size_t>(index)>=state.foundHosts.size()) return;
        const auto& found=state.foundHosts[static_cast<size_t>(index)];
        const auto peer=moonPeer(found.host,found.port);
        if (peer.empty()) return;
        for (size_t i=0;i<state.cfg.hosts.size();++i) {
            const auto& p=state.cfg.hosts[i];
            if (p.moon && moonPeer(p.host,p.port)==peer) {
                state.cfg.selidx=static_cast<int>(i);
                swpage(state,PAGE_HOME); return;
            }
        }
        const auto name=getin(state.inname);
        if(name.empty() || name==L"Sunshine 主机" || name==tx(L"Sunshine 主机"))
            ui_text_input_set_text(state.inname,(found.name.empty()?found.host:found.name).c_str());
        ui_text_input_set_text(state.inhost,found.host.c_str());
        ui_text_input_set_text(state.inport,std::to_wstring(found.port).c_str());
        ui_label_set_text(state.ml.pairStatus,state.ml.verifiedPeer==peer?tx(L"已配对"):tx(L"待验证"));
        resetLookup(state);
        ui_window_relayout(state.win);
    },&st);
    // 所有协议都从同一个「添加主机」按钮创建草稿。
    ui_widget_on_click(st.badd, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        pullfrm(state);
        HostPrf np = defprf();
        np.name = (np.rdp ? tx(L"我的电脑") : tx(L"我的Mac")) + std::to_wstring(state.cfg.hosts.size() + 1);
        if (!state.suggestedHost.empty()) {
            np.moon=true; np.rdp=false; np.host=state.suggestedHost; np.port=state.suggestedPort; np.name=np.host;
        }
        state.editedMoonHost=-1;
        state.draft=std::make_unique<HostPrf>(std::move(np));
        pushfrm(state);
        swpage(state, PAGE_EDIT);
    },&st);

    // 切换协议时替换旧默认端口，保留自定义端口。
    const auto changeProto = [](UiWidget w, int selected, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (state.loading) return;
        const bool quick = w == state.qproto;
        const auto port = quick ? state.qport : state.inport;
        const int n = getint(port, 0, 1, 65535);
        if (!n || n == 5900 || n == 3389 || n == 47989)
            ui_text_input_set_text(port, selected == 2 ? L"47989" : selected == 1 ? L"3389" : L"5900");
        if (quick) {
            for (auto x : {state.quser, state.qpass}) ui_widget_set_visible(x, selected != 2);
            iwmeiui::tooltip(state.qGo,selected==2?tx(L"打开已添加主机的应用列表"):nullptr);
        } else {
            if(selected==2 && state.curpage==PAGE_EDIT && !state.draft){
                state.editedMoonHost=state.cfg.selidx;
                state.draft=std::make_unique<HostPrf>(curprf(state));
            }
            if(state.draft){state.draft->moon=selected==2;state.draft->rdp=selected==1;}
            resetLookup(state);
            ui_widget_set_visible(state.ml.pairBox,selected==2);
            for (auto x : {state.ml.userRow, state.ml.passRow, state.ml.credRow}) ui_widget_set_visible(x, selected != 2);
            if (selected==2 && state.editedMoonHost<0 && getin(state.inname)==tx(L"我的Mac")+std::to_wstring(state.cfg.hosts.size()+1))
                ui_text_input_set_text(state.inname, tx(L"Sunshine 主机"));
        }
        ui_window_relayout(state.win);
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
        if (p.host.empty() || (!p.moon && p.user.empty()) || getint(state.qport, 0, 1, 65535) == 0) {
            ui_toast_ex(state.win, tx(L"请填写有效的主机地址、端口和账号"), 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        if(p.moon){
            auto peer=moonPeer(p.host,p.port);
            if(peer.empty()){ui_toast_ex(state.win,tx(L"请填写有效的 Sunshine 地址与端口"),2200,0,3,UI_TOAST_ANIM_FADE);return;}
            for(size_t i=0;i<state.cfg.hosts.size();++i){
                const auto& hp=state.cfg.hosts[i];
                if(hp.moon&&moonPeer(hp.host,hp.port)==peer){state.cfg.selidx=static_cast<int>(i);pushfrm(state);swpage(state,PAGE_HOME);return;}
            }
            // 快速直连不是第二个建档入口；地址留给随后明确点击「添加主机」的用户。
            state.suggestedHost=p.host; state.suggestedPort=p.port;
            swpage(state,PAGE_ALL);
            ui_toast_ex(state.win,tx(L"请点击「添加主机」完成配对"),2600,0,0,UI_TOAST_ANIM_FADE);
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
        ui_toast_ex(state.win, tx(L"已移除当前主机保存的凭据"), 1800, 0, 1, UI_TOAST_ANIM_FADE);
    }, &st);

    ui_widget_on_click(st.ml.wake, [](UiWidget,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        const auto mac = getin(state.ml.mac);
        if (mac.empty()) { ui_toast_ex(state.win,tx(L"请先探测主机或填写 MAC 地址"),2500,0,3,UI_TOAST_ANIM_FADE); return; }
        const wchar_t* buttons[] = {tx(L"发送"),tx(L"取消")};
        const auto note = tx(L"向当前局域网发送唤醒包，目标地址：") + mac;
        if (ui_msgbox(state.win,tx(L"唤醒主机？"),note.c_str(),buttons,2,1,1,UI_MSGBOX_ICON_QUESTION)!=0) return;
        auto r = moonWake(mac);
        ui_toast_ex(state.win,r.message.c_str(),3200,0,r.ok?1:3,UI_TOAST_ANIM_FADE);
    },&st);
    ui_widget_on_click(st.ml.revoke, [](UiWidget,void* ud){
        auto& state=*static_cast<AppSt*>(ud);
        const auto& p=curprf(state);
        auto r=moonManagePairing(p.host,p.port);
        ui_toast_ex(state.win,r.message.c_str(),3200,0,r.ok?1:3,UI_TOAST_ANIM_FADE);
    },&st);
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
            ui_toast_ex(state.win, tx(L"设置保存失败"), 2000, 0, 3, UI_TOAST_ANIM_FADE);
        }
    };
    const UiWidget setCmb[] = {st.cmwinm, st.cmadp, st.cmqual, st.cmchan, st.cmband,
                               st.cmfmt, st.cmvmode, st.cmmaxbr, st.cmsess, st.cmcurm, st.cmcurst, st.cmdsrc,
                               st.cmvsc, st.cmfps, st.cmaud, st.rd.sizing, st.rd.window,
                               st.rd.fps, st.rd.audio, st.ml.codec, st.ml.decoder, st.ml.window, st.ml.audio, st.ml.output, st.ml.targets, st.ml.physical, st.ml.fecMode};
    for (UiWidget w : setCmb) ui_combobox_on_changed(w, svImm, &st);
    const UiWidget setTog[] = {st.tgfull, st.tgaltswp, st.tgmin, st.tgclip, st.tgperf,
                               st.tgobs, st.tgcurt, st.tgdrop, st.tgtrust, st.tgalw, st.tgcapkey, st.tgsyncv,
                               st.rd.tcp, st.rd.clipboard, st.rd.observe, st.rd.capture, st.rd.swap, st.rd.mic, st.ml.hdr, st.ml.yuv444, st.ml.vsync, st.ml.stats, st.ml.hostAudio};
    for (UiWidget w : setTog) ui_toggle_on_changed(w, svImm, &st);
    const auto saveText = [](UiWidget w, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (state.loading) return;
        const bool ok = svall(state, false);
        if (w == state.inldir) ui_text_input_set_text(state.inldir2, curprf(state).locdir.c_str());
        if (w == state.inw) ui_text_input_set_text(w, std::to_wstring(state.cfg.width).c_str());
        if (w == state.inh) ui_text_input_set_text(w, std::to_wstring(state.cfg.height).c_str());
        if (w == state.inret) ui_text_input_set_text(w, std::to_wstring(state.cfg.retries).c_str());
        if (!ok) ui_toast_ex(state.win, tx(L"设置保存失败"), 2000, 0, 3, UI_TOAST_ANIM_FADE);
    };
    const UiWidget setText[] = {st.inw, st.inh, st.indisp, st.incthm,
                                st.indrpd, st.inldir, st.inret,
                                st.rd.display, st.rd.width, st.rd.height, st.rd.retries, st.rd.drive, st.rd.pin, st.ml.width, st.ml.height, st.ml.fps, st.ml.bitrate, st.ml.mac, st.ml.fecValue};
    for (const auto w : setText) {
        ui_widget_on_blur(w, saveText, &st);
        ui_widget_on_submit(w, saveText, &st);
    }

    const auto saveGlobalText=[](UiWidget,void* ud){auto& state=*static_cast<AppSt*>(ud);if(!state.loading)saveGlobalPaths(state);};
    for(auto w:{st.inexe,st.indll,st.inoff}){ui_widget_on_blur(w,saveGlobalText,&st);ui_widget_on_submit(w,saveGlobalText,&st);}
    for (const auto& o : st.ml.options) {
        if (o.kind == 0) ui_toggle_on_changed(o.widget,svImm,&st);
        else if (o.kind == 2) ui_combobox_on_changed(o.widget,svImm,&st);
        else { ui_widget_on_blur(o.widget,saveText,&st); ui_widget_on_submit(o.widget,saveText,&st); }
    }
    auto onBrw = [](UiWidget btn, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        UiWidget dst = 0;
        bool fld = false;
        const wchar_t* ttl = nullptr;
        if (btn == state.bdir) { dst = state.inldir; fld = true; ttl = tx(L"选择下载保存目录"); }
        else if (btn == state.bdir2) { dst = state.inldir2; fld = true; ttl = tx(L"选择下载保存目录"); }
        else if (btn == state.bexe) { dst = state.inexe; ttl = tx(L"选择 mirrorage.exe"); }
        else if (btn == state.bdll) { dst = state.indll; ttl = tx(L"选择 mirrorage-nvdec-bridge.dll"); }
        else if (btn == state.boff) { dst = state.inoff; ttl = tx(L"选择离线测试码流"); }
        else if (btn == state.bcthm) { dst = state.incthm; fld = true; ttl = tx(L"选择含theme.json的主题目录"); }
        else if (btn == state.rd.browse) { dst = state.rd.drive; fld = true; ttl = tx(L"选择要共享的磁盘根目录或文件夹"); }
        if (!dst) return;
        const auto path = brwsdlg(static_cast<HWND>(ui_window_hwnd(state.win)), fld, ttl);
        if (!path.empty()) {
            ui_text_input_set_text(dst, path.c_str());
            if (dst == state.inldir) ui_text_input_set_text(state.inldir2, path.c_str());
            if (dst == state.inldir2) ui_text_input_set_text(state.inldir, path.c_str());
            if(dst==state.inexe||dst==state.indll||dst==state.inoff)saveGlobalPaths(state);else svall(state,false);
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
            ui_toast_ex(state.win, tx(L"请先结束当前会话"), 2000, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        pullfrm(state);
        if (state.cfg.rustexe.empty()) {
            swapp(state, APP_ADVANCED);
            ui_toast_ex(state.win, tx(L"请先指定后端"), 2000, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        const wchar_t* buttons[] = {tx(L"选择文件"), tx(L"选择文件夹"), tx(L"取消")};
        const int source = ui_msgbox(state.win, tx(L"导入光标主题"), tx(L"选择要转换的光标主题来源"),
                                    buttons, 3, 0, 2, UI_MSGBOX_ICON_QUESTION);
        if (source != 0 && source != 1) return;
        const HWND hwnd = static_cast<HWND>(ui_window_hwnd(state.win));
        const auto input = brwsdlg(hwnd, source == 1, tx(L"选择光标主题"));
        if (input.empty()) return;
        const auto output = brwsdlg(hwnd, true, tx(L"选择空的导出目录"));
        if (output.empty()) return;
        std::error_code ec;
        if (!std::filesystem::is_empty(output, ec) || ec) {
            ui_toast_ex(state.win, tx(L"请选择空的导出目录"), 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        if (!lchproc(state.sess, state.cfg.rustexe, bldcurimp(input, output), hwnd, false)) {
            ui_toast_ex(state.win, tx(L"无法启动主题导入"), 2400, 0, 3, UI_TOAST_ANIM_FADE);
            return;
        }
        addlog(state, L"[启动] 导入光标主题");
        swapp(state, APP_DIAG);
    }, &st);

    ui_widget_on_click(st.btestoff, [](UiWidget, void* ud) { strtjob(*static_cast<AppSt*>(ud), 2, nullptr); }, &st);
    ui_widget_on_click(st.bclrlog, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        const wchar_t* buttons[]={tx(L"清空"),tx(L"取消")};
        if(ui_msgbox(state.win,tx(L"清空诊断日志"),tx(L"清空本机保存的诊断与日志？已导出的文件将保留。"),buttons,2,1,1,UI_MSGBOX_ICON_WARNING)!=0)return;
        if(!diagnostics::clear()){ui_toast_ex(state.win,tx(L"清空日志失败"),1800,0,3,UI_TOAST_ANIM_FADE);return;}
        refreshLog(state);
    }, &st);
    ui_widget_on_click(st.bexportlog, [](UiWidget,void* ud){diagnostics::exportLogs(static_cast<AppSt*>(ud)->win);},&st);
    ui_widget_on_click(st.bcpylog, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        cpytxt(static_cast<HWND>(ui_window_hwnd(state.win)), diagnostics::recentLogs());
        ui_toast_ex(state.win, tx(L"已复制日志"), 1500, 0, 1, UI_TOAST_ANIM_FADE);
    }, &st);

    // 编辑页与传输页
    ui_widget_on_click(st.beditBack, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (!state.draft && ui_combobox_get_selected(state.inproto)!=2) svall(state, ui_toggle_get_on(state.tgcred) != 0);
        swpage(state, PAGE_HOME);
        pushfrm(state);
    }, &st);
    ui_widget_on_click(st.beditSav, [](UiWidget, void* ud) {
        auto& state = *static_cast<AppSt*>(ud);
        if (ui_combobox_get_selected(state.inproto)==2 && moonPeer(getin(state.inhost),getint(state.inport,0,1,65535)).empty()) {
            ui_toast_ex(state.win,tx(L"请填写有效的 Sunshine 地址与服务端口"),2500,0,3,UI_TOAST_ANIM_FADE); return;
        }
        if(ui_combobox_get_selected(state.inproto)==2 &&
           state.ml.verifiedPeer!=moonPeer(getin(state.inhost),getint(state.inport,0,1,65535))){
            state.ml.saveOnPair=true;moonAction(state,MoonAction::configure);return;
        }
        const bool ok = saveHostEdit(state, ui_toggle_get_on(state.tgcred) != 0);
        pushfrm(state);
        ui_toast_ex(state.win, ok ? tx(L"主机配置已保存") : tx(L"保存配置文件失败"), 1600, 0, ok ? 1 : 2, UI_TOAST_ANIM_FADE);
        if (ok) swpage(state, PAGE_HOME);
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
    ui_widget_set_tooltip(st.tbSet, tx(L"应用设置"));
    ui_widget_set_id(st.tbSet,"app-settings");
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
    st.pages[PAGE_APP] = bldAppSettings(st);
    for (int i = 0; i < PAGE_COUNT; ++i) ui_widget_add_child(st.pane, st.pages[i]);
    ui_widget_add_child(split, st.pane);
    ui_widget_add_child(st.root, split);

    wireev(st);
    rbdhsts(st);
    rbdfps(st);
    rbdqck(st);
    pushfrm(st);
    swsub(st, SET_DISP);
    swpage(st,startPage(st.cfg.startupPage));
    // 启动后探测各主机在线态，填充侧栏圆点。
    for (size_t i = 0; i < st.cfg.hosts.size(); ++i) trgprbhost(st, i);
    scheduleHostPolling(st);
    return st.root;
}

// 自动化验证窗口边框、页面切换、快速启动预设、档案与凭据闭环。
int testMoonGui(AppSt& st) {
    swpage(st,PAGE_ALL);
    const auto before = st.cfg.hosts.size();
    if (ui_debug_click(st.win,st.badd) || !st.draft || st.cfg.hosts.size()!=before || st.curpage!=PAGE_EDIT ||
        ui_debug_widget_is_visible(st.discoverMoon) || ui_debug_combo_select(st.win,st.inproto,2) ||
        !ui_debug_widget_is_visible(st.discoverMoon)) return 50;
    if (ui_debug_click(st.win,st.beditBack) || st.draft || st.cfg.hosts.size() != before) return 67;
    AppCfg canceled; ldprfs(canceled);
    if (canceled.hosts.size()!=before) return 68;
    swpage(st,PAGE_ALL);
    if (ui_debug_click(st.win,st.badd) || !st.draft || ui_debug_combo_select(st.win,st.inproto,2)) return 69;
    // 走正式消息/选择回调，固定结果只验证填表和取消语义；真实发现另外测试。
    auto discovery=std::make_unique<MoonLanResult>();
    discovery->hosts.push_back({L"测试主机",L"127.0.0.1",48889});
    SendMessageW(static_cast<HWND>(ui_window_hwnd(st.win)),kMoonDiscoverDone,st.discoverGeneration,reinterpret_cast<LPARAM>(discovery.release()));
    if(!ui_debug_widget_is_visible(st.foundRow) || ui_debug_click(st.win,st.applyFound) ||
        getin(st.inhost)!=L"127.0.0.1" || getint(st.inport,0,1,65535)!=48889 ||
        st.cfg.hosts.size()!=before || !st.draft || ui_debug_widget_is_visible(st.foundRow)) return 92;
    if (!curprf(st).moon || curprf(st).rdp ||
        ui_widget_get_visible(st.ml.passRow)) return 51;
    ui_text_input_set_text(st.inhost,L"127.0.0.1");
    wchar_t envPort[12]{};
    const DWORD len=GetEnvironmentVariableW(L"MIRRORAGE_TEST_SUNSHINE_PORT",envPort,12);
    const bool live=(len>0 && len<12);
    ui_text_input_set_text(st.inname,live?tr(L"本机Sunshine",L"Local Sunshine"):L"Moonlight smoke");
    ui_text_input_set_text(st.inport,live?envPort:L"48889");
    const int testPort=getint(st.inport,0,1,65535);
    if (!testPort) return 60;
    auto wait=[&](auto pending,ULONGLONG ms){
        const auto end=GetTickCount64()+ms;
        while(pending() && GetTickCount64()<end){ui_debug_pump();Sleep(15);}
        return !pending();
    };
    auto shot=[&](const wchar_t* key){
        wchar_t path[32768]{};const auto n=GetEnvironmentVariableW(key,path,32768);
        if(!n)return true;
        ui_window_relayout(st.win);ui_debug_pump();
        return n<32768 && std::filesystem::path(path).is_absolute() && ui_debug_screenshot(st.win,path)==0;
    };
    if(!ui_widget_get_visible(st.ml.pairBox) || !shot(L"MIRRORAGE_TEST_PAIR_PAGE_PNG"))return 80;
    if(live){
        bool pinShot=false;
        if(ui_debug_click(st.win,st.beditSav))return 81;
        if(!wait([&]{
            wchar_t status[256]{};
            ui_widget_get_text(st.ml.pairStatus,status,256);
            if(!pinShot && st.curpage==PAGE_EDIT && std::wstring_view(status).rfind(tr(L"PIN：",L"PIN: "),0)==0){
                pinShot=shot(L"MIRRORAGE_TEST_PAIR_PIN_PNG");
            }
            const auto g=st.ml.galleries.find(st.ml.peer);
            return st.ml.busy || (g!=st.ml.galleries.end() && g->second.pending);
        },210000) || st.curpage!=PAGE_HOME)return 81;
        if(!st.ml.lastAppsOk || st.ml.cards.empty() || st.ml.cards.size()!=st.ml.names.size())return 82;
        const auto peer=st.ml.peer;
        const auto titles=st.ml.names,art=st.ml.art;
        const auto current=st.cfg.selidx;
        const auto ticket=st.ml.galleryTicket;
        const auto cards=st.ml.cards;
        if(ui_debug_click(st.win,st.navSet) || st.cursub!=SET_MOON_VIDEO ||
           ui_debug_click(st.win,st.hstrows[current]) || st.ml.cards!=cards || st.ml.galleryTicket!=ticket)return 94;
        if(current>0 && (ui_debug_click(st.win,st.hstrows[current-1]) ||
           ui_debug_click(st.win,st.hstrows[current]) || st.ml.names!=titles || st.ml.art!=art ||
           st.ml.galleryTicket!=ticket))return 95;
        if(ui_debug_click(st.win,st.ml.refresh) || st.ml.galleryTicket!=ticket+1 ||
           st.ml.names!=titles || st.ml.art!=art ||
           !wait([&]{return st.ml.galleries.at(peer).pending;},52000) || !st.ml.lastAppsOk)return 96;
        if(ui_widget_get_visible(st.ml.state) || !shot(L"MIRRORAGE_TEST_GALLERY_PNG") || !shot(L"MIRRORAGE_TEST_PROBE_PNG"))return 83;
        if(GetEnvironmentVariableW(L"MIRRORAGE_TEST_HOVER_PNG",nullptr,0)){
            if(ui_debug_hover(st.win,st.ml.cards.front()))return 91;
            const auto until=GetTickCount64()+700;
            wait([&]{return GetTickCount64()<until;},1000);
            if(!shot(L"MIRRORAGE_TEST_HOVER_PNG"))return 92;
            if(ui_debug_mouse_move(st.win,-1.0f,-1.0f))return 93;
            ui_debug_pump();
            if(!shot(L"MIRRORAGE_TEST_LEAVE_PNG"))return 93;
        }
        wchar_t title[256]{};DWORD n=GetEnvironmentVariableW(L"MIRRORAGE_TEST_MOON_APP",title,256);
        if(n){
            auto it=std::find(st.ml.names.begin(),st.ml.names.end(),title);
            if(n>=256 || it==st.ml.names.end())return 84;
            const auto idx=static_cast<size_t>(it-st.ml.names.begin());
            if(idx>=st.ml.art.size() || st.ml.art[idx].empty() || !std::filesystem::is_regular_file(st.ml.art[idx]))return 85;
            // Optional live acceptance: operate the visible input settings, then read
            // back this host after navigating away. Only reachable in the isolated self-test.
            wchar_t testMouse[8]{};
            if (GetEnvironmentVariableW(L"MIRRORAGE_TEST_MOUSE_MODE",testMouse,8)) {
                if (testMouse[0]<L'0'||testMouse[0]>L'2'||testMouse[1]) return 111;
                const int mode=testMouse[0]-L'0';
                if (ui_debug_click(st.win,st.navSet) || ui_debug_click(st.win,st.setTabs[SET_MOON_IO])) return 112;
                auto it=std::find_if(st.ml.options.begin(),st.ml.options.end(),[](const auto& o){return o.key==L"mouseMode";});
                if (it==st.ml.options.end() || ui_debug_combo_select(st.win,it->widget,mode)) return 113;
                if(current>0 && ui_debug_click(st.win,st.hstrows[current-1])) return 114;
                if(ui_debug_click(st.win,st.hstrows[current]) || ui_debug_click(st.win,st.navSet) ||
                   ui_debug_click(st.win,st.setTabs[SET_MOON_IO]) || ui_combobox_get_selected(it->widget)!=mode) return 115;
                AppCfg saved;ldprfs(saved);
                if(saved.selidx<0||size_t(saved.selidx)>=saved.hosts.size())return 116;
                const auto& opts=saved.hosts[saved.selidx].ml.advanced;
                auto old=opts.find(L"mouseMode");
                if(old==opts.end()||old->second!=std::to_wstring(mode)||
                   ui_debug_click(st.win,st.hstrows[current]))return 117;
                ui_window_relayout(st.win);ui_debug_pump();
                if(!shot(L"MIRRORAGE_TEST_GALLERY_PNG"))return 118;
            }
            // QA stream settings are applied to this isolated temporary profile only.
            ui_text_input_set_text(st.ml.width,L"1280");ui_text_input_set_text(st.ml.height,L"720");
            ui_text_input_set_text(st.ml.fps,L"30");ui_text_input_set_text(st.ml.bitrate,L"6000");
            ui_combobox_set_selected(st.ml.window,0);ui_toggle_set_on_immediate(st.ml.hostAudio,1);
            if(!moonPosterHasArt(st.ml.cards[idx]))return 89;
            // A live process can be an error dialog. Only the host confirming the selected
            // ID proves that the card launched the session. Never take over an occupied host.
            const auto peer=st.ml.peer;
            const int appId=st.ml.appIds[idx];
            const auto beforeLaunch=moonProbe(peer);
            if(appId<=0 || !beforeLaunch.ok || beforeLaunch.currentGame!=0)return 90;
            std::ofstream report;
            wchar_t reportPath[32768]{};
            const auto reportN=GetEnvironmentVariableW(L"MIRRORAGE_TEST_STREAM_REPORT",reportPath,32768);
            if(reportN && reportN<32768 && std::filesystem::path(reportPath).is_absolute())
                report.open(std::filesystem::path(reportPath),std::ios::trunc);
            if(report)report<<"selected app id="<<appId<<"\n";
            if(report)ui_toggle_set_on_immediate(st.ml.stats,1);
            diagnostics::clear(); // the isolated test must not include earlier configuration or pairing events
            // The action goes through the real rendered button, never a direct engine invocation.
            if(ui_debug_click(st.win,st.ml.cards[idx]) || !st.sess.running.load() || !st.sess.moonSession)return 86;
            bool observed=false;
            ULONGLONG observedAt=0, nextPoll=0;
            const auto until=GetTickCount64()+35000;
            int lastHost=-2;
            while(st.sess.running.load() && GetTickCount64()<until){
                ui_debug_pump();
                const auto now=GetTickCount64();
                if(now>=nextPoll){
                    const auto state=moonProbe(peer); nextPoll=now+900;
                    if(state.currentGame!=lastHost && report)report<<"host currentgame="<<state.currentGame<<"\n";
                    lastHost=state.currentGame;
                    if(state.ok && state.currentGame==appId && !observed){observed=true;observedAt=now;}
                }
                if(observed && st.sess.moonCounters[1].load()>0 && st.sess.moonCounters[3].load()>0 && now>=observedAt+(report?3000:2000) && (!report||!st.testWorkerLocale.empty()))break;
                Sleep(30);
            }
            const bool stillRunning=st.sess.running.load();
            const auto& frames=st.sess.moonCounters;
            if(report)report<<"native Rust session alive="<<stillRunning<<"; host confirmed target="<<observed<<'\n'
                <<"video decoded="<<frames[0].load()<<"; video presented="<<frames[1].load()<<'\n'
                <<"audio packets="<<frames[2].load()<<"; audio frames="<<frames[3].load()<<'\n'
                <<"input events sent="<<frames[4].load()<<'\n'
                <<"worker locale="<<(st.testWorkerLocale==L"en"?"en":st.testWorkerLocale==L"zh-CN"?"zh-CN":"")<<'\n';
            if(stillRunning)stpproc(st.sess);
            if(!stillRunning || !observed || frames[1].load()==0 || frames[3].load()==0)return 87;
            if(report&&st.testWorkerLocale!=(localeEnglish()?L"en":L"zh-CN"))return 206;
            ui_debug_pump();wait([&]{return st.ml.busy;},52000);
        }
    } else {
        // Invalid/different endpoints must not save. Inject authentication only for the offline fixture.
        ui_text_input_set_text(st.inhost,L"");
        if(ui_debug_click(st.win,st.beditSav)||!st.draft||st.curpage!=PAGE_EDIT)return 88;
        ui_text_input_set_text(st.inhost,L"127.0.0.1");
        st.ml.verifiedPeer=moonPeer(getin(st.inhost),testPort);
        if(ui_debug_click(st.win,st.beditSav) || st.curpage!=PAGE_HOME)return 52;
        ++st.ml.generation;st.ml.busy=false;st.ml.galleries[st.ml.peer].pending=0;
        // The real lookup for this deliberately offline fixture is now stale.
    }
    if(!ui_widget_get_visible(st.ml.panel) || ui_widget_get_visible(st.hero)||ui_widget_get_visible(st.qcksec))return 52;
    // Simulate the authenticated list response in the isolated GUI test only.
    // Cover UTF-8 titles, case-insensitive collisions, renamed IDs, removed apps and old engines.
    const std::wstring unicode=L"画板 🎮 / Édition";
    MoonReply catalog; catalog.apps={unicode,L"桌面",L"桌面",L"Steam",L"steam"};catalog.appIds={901,12,44,81,92};
    acceptMoonCatalog(st,catalog);
    selectMoonApp(st,3);
    if(curprf(st).ml.appId!=44 || curprf(st).ml.app!=L"桌面")return 71;
    MoonReply renamed; renamed.apps={L"画板 🎮 / Édition",L"桌面 (新)",L"桌面"};renamed.appIds={901,44,12};
    acceptMoonCatalog(st,renamed);
    if(curprf(st).ml.appId!=44 || curprf(st).ml.app!=L"桌面 (新)" || st.ml.cards.size()!=3)return 72;
    MoonReply old;old.apps={L"Desktop",L"desktop"}; acceptMoonCatalog(st,old);
    if(!curprf(st).ml.app.empty() || curprf(st).ml.appId!=0 || st.ml.cards.size()!=2)return 73;
    selectMoonApp(st,2);
    if(!curprf(st).ml.app.empty() || curprf(st).ml.appId!=0 || ui_widget_get_enabled(st.ml.cards[1]))return 74;
    MoonReply valid;valid.apps={L"Desktop",unicode}; valid.appIds={10,901};acceptMoonCatalog(st,valid);
    selectMoonApp(st,2);
    if(!live){
        // Post fixture responses through the same path as the real native worker.
        const auto peer=st.ml.peer;const auto current=st.cfg.selidx;
        auto reply=[&](MoonReply r){
            auto& g=st.ml.galleries.at(peer);
            auto e=std::make_unique<GalleryEvent>(GalleryEvent{peer,g.pending,true,std::move(r)});
            SendMessageW(static_cast<HWND>(ui_window_hwnd(st.win)),kGalleryResult,0,reinterpret_cast<LPARAM>(e.release()));
        };
        valid.ok=true;reply(valid);
        const auto ticket=st.ml.galleryTicket;
        const auto cards=st.ml.cards;
        if(ui_debug_click(st.win,st.navSet) || st.cursub!=SET_MOON_VIDEO ||
           ui_debug_click(st.win,st.hstrows[current]) || st.ml.cards!=cards || st.ml.galleryTicket!=ticket)return 94;
        if(current>0 && (ui_debug_click(st.win,st.hstrows[current-1]) ||
           !st.ml.cards.empty() || ui_debug_click(st.win,st.hstrows[current]) ||
           st.ml.names!=valid.apps || st.ml.galleryTicket!=ticket))return 95;
        const auto beforeRefresh=st.ml.cards;
        if(ui_debug_click(st.win,st.ml.refresh) || st.ml.galleryTicket!=ticket+1 || st.ml.cards!=beforeRefresh)return 96;
        MoonReply offline;offline.message=L"离线";reply(offline);
        if(!st.ml.lastAppsOk || st.ml.cards!=beforeRefresh || st.ml.names!=valid.apps)return 97;
        // Two different Sunshine hosts may publish the SAME app ID with different titles/art.
        auto other=curprf(st);other.host=L"127.0.0.2";other.name=L"隔离的第二台主机";
        auto second=moonPeer(other.host,other.port);auto& alt=st.ml.galleries[second];
        alt.attempted=true;alt.data.ok=true;alt.data.apps={L"另一台主机的桌面"};alt.data.appIds={901};
        const auto another=st.cfg.hosts.size();st.cfg.hosts.push_back(other);sizests(st);
        st.hostProbeAt[another]=GetTickCount64();rbdhsts(st);
        const auto confirmed=st.ml.galleryTicket;
        if(ui_debug_click(st.win,st.hstrows.at(another)) || st.ml.names!=alt.data.apps ||
           st.ml.appIds!=alt.data.appIds || st.ml.galleryTicket!=confirmed ||
           ui_debug_click(st.win,st.hstrows.at(current)) || st.ml.names!=valid.apps || st.ml.galleryTicket!=confirmed)return 98;
        st.cfg.hosts.pop_back();st.ml.galleries.erase(second);sizests(st);rbdhsts(st);
        selectMoonApp(st,2);
    }
    {
        auto& ui=st.ml; auto& m=curprf(st).ml;
        const int display=ui.displayApi;const bool phys=ui.physicalApi;
        ui.displayApi=1;ui.physicalApi=true;ui.physicalKnown=true;ui.physicalSupported=false;
        setdeps(st,curprf(st)); if(ui_widget_get_enabled(ui.physical) || m.physicalMode!=0)return 75;
        ui.physicalSupported=true;setdeps(st,curprf(st));if(!ui_widget_get_enabled(ui.physical))return 76;
        ui_combobox_set_selected(ui.physical,2); if(!svall(st,false) || m.physicalMode!=2 || m.output!=1 ||
                  ui_widget_get_visible(ui.targetsRow)||!m.displayTarget.empty())return 77;
        AppCfg reload; ldprfs(reload); if(reload.hosts[st.cfg.selidx].ml.physicalMode!=2)return 78;
        ui_combobox_set_selected(ui.physical,0);if(!svall(st,false) || m.output!=0 || m.physicalMode!=0)return 79;
        ui.physicalApi=phys;ui.displayApi=display;
    }
    if (ui_debug_click(st.win,st.navSet) || !ui_widget_get_visible(st.setPages[SET_MOON_VIDEO]) ||
        ui_widget_get_visible(st.setTabs[SET_RDP])) return 53;
    ui_text_input_set_text(st.ml.bitrate,L"43000");
    ui_combobox_set_selected(st.ml.codec,2);
    ui_toggle_set_on_immediate(st.ml.hdr,1);
    if (!svall(st,false)) return 54;
    if (ui_debug_click(st.win,st.setTabs[SET_MOON_IO]) || !ui_widget_get_visible(st.setPages[SET_MOON_IO])) return 55;
    for (const auto& o : st.ml.options) if (o.key == L"sunshineabr") ui_toggle_set_on_immediate(o.widget,1);
    if (!svall(st,false)) return 56;

    if (!live) {
        // Looking up a new monitor list must not point a saved profile at an unrelated monitor.
        auto& m=curprf(st).ml;auto& u=st.ml;const auto keep=m;int api=u.displayApi;u.displayApi=1;
        m.output=2;m.displayTarget=L"removed-display";st.loading=true;ui_combobox_set_selected(u.output,2);st.loading=false;
        MoonReply r;r.ok=true;r.displays={{L"主屏",L"id-main"},{L"副屏",L"id-other"}};
        auto e=std::make_unique<MoonEvent>(MoonEvent{u.generation,u.peer,MoonAction::displays,std::move(r)});
        SendMessageW(static_cast<HWND>(ui_window_hwnd(st.win)),kMoonResult,0,reinterpret_cast<LPARAM>(e.release()));
        if(!m.displayTarget.empty() || ui_combobox_get_selected(u.targets)!=0 || moonValidate(curprf(st)).empty())return 141;
        ui_combobox_set_selected(u.targets,2);if(!svall(st,false) || m.displayTarget!=L"id-other")return 142;
        m=keep;u.displayApi=api;u.screens.clear();pushfrm(st);
    }
    if (!live) {
        // Exercise the UI readers for EVERY advanced control, not just defaults; reload the file and
        // cross the very same versioned request boundary used by the Rust worker's native DLL.
        auto& u=st.ml;
        const auto prior=curprf(st);
        const auto selected=st.cfg.selidx;
        HostPrf second=prior;second.host=L"127.0.0.3";second.name=L"独立设置";
        second.ml=MoonOpts{};second.ml.advanced[L"mouseMode"]=L"0";
        st.cfg.hosts.push_back(second);
        std::map<std::wstring,std::wstring> expected;
        for(const auto& o:u.options){
            if(o.kind==0){const bool v=!o.initial;ui_toggle_set_on_immediate(o.widget,v);expected[o.key]=v?L"true":L"false";}
            if(o.kind==1){int v=o.initial==o.hi?o.lo:o.hi;if(o.key==L"packetsize")v=1232;
                auto t=std::to_wstring(v);ui_text_input_set_text(o.widget,t.c_str());expected[o.key]=t;}
            if(o.kind==2){const int v=(o.initial==o.lo?o.hi:o.lo);ui_combobox_set_selected(o.widget,v-o.lo);
                expected[o.key]=std::to_wstring(o.key==L"gamepadquitcombo"&&v>0?v+1:v);}
            if(o.kind==3){const std::wstring t=o.key==L"hdrminbrightness"?L"0.05":o.key==L"hdrmaxbrightness"?L"820":L"455";
                ui_text_input_set_text(o.widget,t.c_str());expected[o.key]=t;}
        }
        ui_combobox_set_selected(u.fecMode,2);ui_text_input_set_text(u.fecValue,L"43");
        expected[L"fecPercentage"]=expected[L"fixedFecPercentage"]=L"43";
        ui_text_input_set_text(u.width,L"1928");ui_text_input_set_text(u.height,L"1088");
        ui_text_input_set_text(u.fps,L"120");ui_text_input_set_text(u.bitrate,L"33333");
        ui_combobox_set_selected(u.codec,3);ui_combobox_set_selected(u.decoder,1);
        ui_combobox_set_selected(u.window,2);ui_combobox_set_selected(u.audio,2);
        ui_toggle_set_on_immediate(u.hdr,1);ui_toggle_set_on_immediate(u.yuv444,1);
        ui_toggle_set_on_immediate(u.vsync,0);ui_toggle_set_on_immediate(u.stats,1);ui_toggle_set_on_immediate(u.hostAudio,1);
        if(!svall(st,false))return 131;
        AppCfg saved;ldprfs(saved);
        if(saved.hosts.size()!=st.cfg.hosts.size() || saved.hosts.back().ml.advanced!=second.ml.advanced)return 132;
        const auto& reloaded=saved.hosts[selected];const auto decoded=moonDecodeSession(moonEncodeSession(reloaded));
        const auto& wire=decoded.ml;
        if(wire.advanced!=expected || wire.width!=1928 || wire.height!=1088 || wire.bitrate!=33333 ||
           wire.fps!=120 || wire.codec!=3 || wire.decoder!=1 || wire.window!=2 || wire.audio!=2 ||
           !wire.hdr || !wire.yuv444 || wire.vsync || !wire.stats || !wire.hostAudio || decoded.name!=prior.name ||
           !moonPrepare(decoded).ok)return 133;
        // Switch to a different host and exercise the actual mouse dropdown callback (no manual svall).
        st.cfg.selidx=static_cast<int>(st.cfg.hosts.size())-1;pushfrm(st);
        auto mouse=std::find_if(u.options.begin(),u.options.end(),[](const auto& o){return o.key==L"mouseMode";});
        if(mouse==u.options.end() || ui_combobox_get_selected(mouse->widget)!=0 ||
           ui_debug_combo_select(st.win,mouse->widget,1))return 134;
        AppCfg independent;ldprfs(independent);
        if(independent.hosts.back().ml.advanced.at(L"mouseMode")!=L"1" || independent.hosts[selected].ml.advanced!=expected)return 135;
        st.cfg.selidx=selected;pushfrm(st);
        if(ui_combobox_get_selected(mouse->widget)!=2)return 136;
        for(const auto& o:u.options){
            if(o.kind==0 && bool(ui_toggle_get_on(o.widget))!=(expected[o.key]==L"true"))return 137;
            if((o.kind==1||o.kind==3) && getin(o.widget)!=expected[o.key])return 138;
            if(o.kind==2){
                int i=ui_combobox_get_selected(o.widget),v=o.key==L"gamepadquitcombo"&&i>0?i+1:o.lo+i;
                if(std::to_wstring(v)!=expected[o.key])return 139;
            }
        }
        st.cfg.hosts.pop_back();st.cfg.hosts[selected]=prior;pushfrm(st);if(!svall(st,false))return 140;
    }
    const auto moonIndex = st.cfg.selidx;
    st.cfg.selidx = moonIndex-1; pushfrm(st);
    if (ui_widget_get_visible(st.setTabs[SET_MOON_IO]) || curprf(st).moon) return 57;
    st.cfg.selidx = moonIndex; pushfrm(st);
    AppCfg roundtrip; ldprfs(roundtrip);
    if (roundtrip.hosts.size() <= static_cast<size_t>(moonIndex)) return 58;
    const auto& testMoon = roundtrip.hosts[moonIndex];
    const auto abr = testMoon.ml.advanced.find(L"sunshineabr");
    if (!testMoon.moon || testMoon.port!=testPort || testMoon.host!=L"127.0.0.1" || testMoon.ml.app!=unicode || testMoon.ml.appId!=901 ||
        testMoon.ml.bitrate!=43000 || testMoon.ml.codec!=2 || !testMoon.ml.hdr ||
        abr==testMoon.ml.advanced.end() || abr->second != L"true") return 59;
    swpage(st,PAGE_EDIT);if(!st.draft || st.editedMoonHost!=moonIndex)return 90;
    ui_text_input_set_text(st.inhost,L"other.invalid");pullfrm(st);
    swpage(st,PAGE_ALL);if(st.draft || curprf(st).host!=L"127.0.0.1" || st.cfg.hosts.size()!=roundtrip.hosts.size())return 91;

    return 0;
}

bool verifyRestart(AppSt& st){
    const auto exe=std::filesystem::path([]{wchar_t path[32768]{};GetModuleFileNameW(nullptr,path,32768);return std::wstring(path);}());
    if(exe.empty())return false;
    const auto& c=st.cfg;
    std::wstring cmd=L"\""+exe.wstring()+L"\" --self-test-app-restart="+std::to_wstring(c.startupPage)+L","+
        std::to_wstring(c.restoreMainWindow)+L","+std::to_wstring(c.mainMaximized)+L","+
        std::to_wstring(c.mainWidth)+L","+std::to_wstring(c.mainHeight)+L","+std::to_wstring(c.hostPollSeconds)+L","+std::to_wstring(c.language);
    auto marker=appdir()/L"app-restart.marker";{std::ofstream file(marker);file<<"isolated";}
    STARTUPINFOW si{};si.cb=sizeof(si);PROCESS_INFORMATION pi{};
    if(!CreateProcessW(exe.c_str(),cmd.data(),nullptr,nullptr,FALSE,0,nullptr,nullptr,&si,&pi))return false;
    CloseHandle(pi.hThread);
    DWORD code=1;
    if(WaitForSingleObject(pi.hProcess,30000)==WAIT_OBJECT_0)GetExitCodeProcess(pi.hProcess,&code);
    else {TerminateProcess(pi.hProcess,179);WaitForSingleObject(pi.hProcess,2000);}
    CloseHandle(pi.hProcess);
    std::error_code ec;std::filesystem::remove(marker,ec);
    return code==0;
}
int verifyRestartChild(AppSt& st,const std::wstring& args,bool startupMaximize){
    int page=-1,restore=0,max=0,w=0,h=0,poll=0,language=-1;wchar_t rest=0;
    const auto eq=args.find(L'=');
    if(eq==std::wstring::npos||swscanf_s(args.c_str()+eq+1,L"%d,%d,%d,%d,%d,%d,%d%c",&page,&restore,&max,&w,&h,&poll,&language,&rest,1)!=7)return 180;
    if(st.cfg.startupPage!=page||st.curpage!=startPage(page)||st.cfg.restoreMainWindow!=bool(restore)||
       st.cfg.hostPollSeconds!=poll||st.pollMs!=static_cast<UINT>(poll<0?60000:poll*1000)||st.cfg.language!=language)return 181;
    const bool english=language==2||(language==0&&sysEnglish());
    wchar_t active[16]{};GetEnvironmentVariableW(L"MIRRORAGE_UI_LANGUAGE",active,16);
    if(localeEnglish()!=english || std::wstring_view(active)!=(english?L"en":L"zh-CN"))return 196;
    wchar_t text[128]{};ui_widget_get_text(st.settitle,text,128);
    const auto& host=curprf(st);
    if(std::wstring_view(text)!=(host.moon?tr(L"Moonlight设置",L"Moonlight settings"):host.rdp?tx(L"RDP设置"):tx(L"AppleVNC设置")))return 197;
    if(restore&&(st.cfg.mainWidth!=w||st.cfg.mainHeight!=h||st.cfg.mainMaximized!=bool(max)))return 182;
    const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    ui_window_show_immediate(st.win);ShowWindow(hwnd,SW_RESTORE);ui_debug_pump();
    RECT rc{};GetClientRect(hwnd,&rc);const auto dpi=std::max(96u,GetDpiForWindow(hwnd));
    if(std::abs(MulDiv(rc.right,96,static_cast<int>(dpi))-(restore?w:920))>2||
       std::abs(MulDiv(rc.bottom,96,static_cast<int>(dpi))-(restore?h:680))>2)return 183;
    if(startupMaximize)ShowWindow(hwnd,SW_MAXIMIZE);
    ui_debug_pump();
    return bool(IsZoomed(hwnd))==bool(restore&&max)&&st.titleMaximized==bool(restore&&max)?0:184;
}
bool testDetachedRows(AppSt& st){
    std::vector<std::pair<UiWidget,std::weak_ptr<ui::Widget>>> retired;
    const auto visit=[&](auto&& walk,ui::Widget* w)->void{
        if(!w)return;
        const auto id=ui::GetContext().handles.FindHandle(w);
        if(id)retired.emplace_back(id,w->weak_from_this());
        for(const auto& child:w->Children())walk(walk,child.get());
    };
    for(int i=0;i<20;++i){
        swpage(st,PAGE_ALL);
        for(const auto row:st.hstrows)visit(visit,ui::GetContext().handles.LookupRaw(row));
        for(const auto row:st.allrows)visit(visit,ui::GetContext().handles.LookupRaw(row));
        rbdhsts(st);
        swpage(st,PAGE_TRUST);
        for(const auto row:st.fprows)visit(visit,ui::GetContext().handles.LookupRaw(row));
        rbdfps(st);
        for(const auto row:st.qcktiles)visit(visit,ui::GetContext().handles.LookupRaw(row));
        rbdqck(st);
        swapp(st,APP_GENERAL);
        ui_debug_pump();
        if(!st.allrows.empty()||!st.fprows.empty())return false;
    }
    if(retired.empty()||!st.detached.empty())return false;
    for(const auto& old:retired)
        if(ui::GetContext().handles.LookupRaw(old.first)||!old.second.expired())return false;
    return true;
}
int testGlobalGui(AppSt& st,bool liveAvatar=false) {
    const auto hwnd=static_cast<HWND>(ui_window_hwnd(st.win));
    const auto shot=[&](const wchar_t* key){
        wchar_t path[32768]{};
        const auto n=GetEnvironmentVariableW(key,path,32768);
        if(!n)return true;
        ui_window_relayout(st.win);
        // The DComp render thread may still present the previous page while
        // the new layout is being published. Let both frame pumps complete.
        const auto until=GetTickCount64()+240;
        do{ui_debug_pump();Sleep(12);}while(GetTickCount64()<until);
        return n<32768&&std::filesystem::path(path).is_absolute()&&ui_debug_screenshot(st.win,path)==0;
    };
    // Real controls in an isolated profile, including actual native maximize
    // and WM_NCLBUTTONDBLCLK/ShowWindow paths.
    if(const auto avatar=testAboutAvatar(liveAvatar))return avatar;
    if(!testLegalRoutes())return 195;
    swpage(st,PAGE_HOME);ShowWindow(hwnd,SW_RESTORE);st.windowReadyForPersistence=true;
    if(!shot(L"MIRRORAGE_TEST_HERO_PNG"))return 152;
    if(ui_debug_click(st.win,st.tbSet)||st.curpage!=PAGE_APP||!ui_debug_widget_is_visible(st.appPages[APP_GENERAL]))return 153;
    if(!shot(L"MIRRORAGE_TEST_GLOBAL_PNG"))return 155;
    if(ui_debug_click(st.win,st.appTabs[APP_ADVANCED])||!shot(L"MIRRORAGE_TEST_ADVANCED_PNG"))return 198;
    ui_window_set_size(st.win,860,620);ui_debug_pump();
    if(!shot(L"MIRRORAGE_TEST_MIN_ADVANCED_PNG"))return 199;
    ui_window_set_size(st.win,920,680);ui_debug_pump();
    if(ui_debug_click(st.win,st.appTabs[APP_ABOUT]))return 154;
    if(!ui_debug_widget_is_visible(st.avatar)||!ui_debug_widget_is_visible(st.appDiag))return 154;
    if(!shot(L"MIRRORAGE_TEST_ABOUT_PNG"))return 155;
    for(const auto& pair:std::initializer_list<std::pair<UiWidget,const wchar_t*>>{
        {st.authorLink,L"https://github.com/yourpapayouknow"},{st.repoLink,L"https://github.com/yourpapayouknow/MirrorageWin"},
        {st.contactLink,L"mailto:realyourpapa@gmail.com"}}){
        if(ui_debug_click(st.win,pair.first)||st.lastExternal!=pair.second)return 170;
    }
    st.testGeoActive=true;
    for(const auto* geo:{L"CN",L"US",L"HK",L"TW",L""})for(const auto w:{st.appTerms,st.appPrivacy}){
        st.testGeo=geo;
        if(ui_debug_click(st.win,w)||st.appSub!=APP_LEGAL||st.legalGeo!=geo||!ui_debug_widget_is_visible(st.appPages[APP_LEGAL]))return 171;
        if(w==st.appTerms && (st.testGeo==L"CN"||st.testGeo==L"US"||st.testGeo.empty()) && !shot(st.testGeo==L"CN"?L"MIRRORAGE_TEST_LEGAL_CN_PNG":st.testGeo.empty()?L"MIRRORAGE_TEST_LEGAL_UNKNOWN_PNG":L"MIRRORAGE_TEST_LEGAL_INTL_PNG"))return 172;
        const std::wstring legalText=ui_text_area_get_text(st.legalBody);
        auto expected=readLegal(w==st.appPrivacy,st.testGeo);
        if(expected.empty())expected=st.testGeo.empty()?tr(L"无法读取地区设置",L"Unable to read the region setting."):tr(L"本文书暂留空",L"This document is not yet available.");
        if(legalText!=expected)return 194;
        wchar_t heading[128]{};ui_widget_get_text(st.legalTitle,heading,128);
        if(std::wstring_view(heading)!=(w==st.appPrivacy?tr(L"隐私政策",L"Privacy policy"):tr(L"用户协议",L"Terms of use")))return 200;
        if(st.testGeo==L"CN"||st.testGeo==L"US"){
            const auto* top=w==st.appPrivacy?(st.testGeo==L"CN"?L"MIRRORAGE_TEST_PRIVACY_CN_PNG":L"MIRRORAGE_TEST_PRIVACY_INTL_PNG"):L"";
            if(*top&&!shot(top))return 201;
            ui_text_area_set_selection(st.legalBody,static_cast<int>(legalText.size()),static_cast<int>(legalText.size()));
            const auto* last=w==st.appPrivacy?(st.testGeo==L"CN"?L"MIRRORAGE_TEST_PRIVACY_CN_END_PNG":L"MIRRORAGE_TEST_PRIVACY_INTL_END_PNG"):(st.testGeo==L"CN"?L"MIRRORAGE_TEST_LEGAL_CN_END_PNG":L"MIRRORAGE_TEST_LEGAL_INTL_END_PNG");
            if(!shot(last))return 202;
        }
        const auto retiredBody=st.legalBody;std::weak_ptr<ui::Widget> body=ui::GetContext().handles.Lookup(retiredBody);
        if(ui_debug_click(st.win,st.legalBack)||st.appSub!=APP_ABOUT)return 173;
        ui_debug_pump();
        if(st.legalBody||ui::GetContext().handles.LookupRaw(retiredBody)||!body.expired())return 208;
    }
    st.testGeo.clear();st.testGeoActive=false;const auto actualGeo=currentGeo();
    if(actualGeo.empty()||ui_debug_click(st.win,st.appTerms)||st.legalGeo!=actualGeo||
       ui_debug_click(st.win,st.legalBack))return 174;
    if(ui_debug_click(st.win,st.appDiag)||st.appSub!=APP_DIAG||!ui_debug_widget_is_visible(st.appPages[APP_DIAG]))return 156;
    if(!shot(L"MIRRORAGE_TEST_DIAGNOSTICS_PNG"))return 157;
    diagnostics::record(diagnostics::Start);diagnostics::record(diagnostics::ProbeError,7);diagnostics::record(diagnostics::ExitError,42);refreshLog(st);
    if(!shot(L"MIRRORAGE_TEST_DIAG_LOGS_PNG"))return 175;
    diagnostics::clear();refreshLog(st);
    const auto retiredLog=st.talog;std::weak_ptr<ui::Widget> log=ui::GetContext().handles.Lookup(retiredLog);
    if(ui_debug_click(st.win,st.appBack)||st.appSub!=APP_ABOUT||!ui_debug_widget_is_visible(st.appPages[APP_ABOUT]))return 158;
    ui_debug_pump();
    if(st.talog||ui::GetContext().handles.LookupRaw(retiredLog)||!log.expired())return 209;
    if(ui_debug_click(st.win,st.navSet)||st.curpage!=PAGE_SET||ui_widget_get_visible(st.pages[PAGE_APP])||!ui_widget_get_visible(st.pages[PAGE_SET]))return 159;
    if(!shot(L"MIRRORAGE_TEST_APPLE_SETTINGS_PNG"))return 203;
    if(ui_debug_click(st.win,st.tbSet)||st.curpage!=PAGE_APP||!ui_debug_widget_is_visible(st.appPages[APP_GENERAL]))return 160;
    const auto maxb=ui_widget_find_by_id(st.chrome,"_caption_max");
    if(IsZoomed(hwnd)||st.titleMaximized||ui_debug_click(st.win,maxb)||!IsZoomed(hwnd)||!st.titleMaximized)return 161;
    if(!shot(L"MIRRORAGE_TEST_MAX_PNG"))return 162;
    if(ui_debug_click(st.win,maxb)||IsZoomed(hwnd)||st.titleMaximized)return 163;
    if(!shot(L"MIRRORAGE_TEST_RESTORE_PNG"))return 164;
    const auto bar=ui_widget_get_rect(st.chrome);
    const float scale=GetDpiForWindow(hwnd)/96.0f;POINT cap{(LONG)((bar.left+80)*scale),(LONG)((bar.top+bar.bottom)*.5f*scale)};
    if(!ClientToScreen(hwnd,&cap))return 165;
    SendMessageW(hwnd,WM_NCLBUTTONDBLCLK,HTCAPTION|ui::kSimInputMark,MAKELPARAM(cap.x,cap.y));ui_debug_pump();
    if(!IsZoomed(hwnd)||!st.titleMaximized)return 166;
    ShowWindow(hwnd,SW_RESTORE);ui_debug_pump();
    if(IsZoomed(hwnd)||st.titleMaximized)return 167;
    ShowWindow(hwnd,SW_MAXIMIZE);ui_debug_pump();
    if(!IsZoomed(hwnd)||!st.titleMaximized)return 168;
    ShowWindow(hwnd,SW_RESTORE);ui_debug_pump();
    if(IsZoomed(hwnd)||st.titleMaximized)return 169;
    // Invoke the real timer callback only with synthetic blank hosts; no
    // network connection is possible. Verify default behavior, off, every
    // selectable interval and the independent manual refresh path.
    const auto oldHosts=st.cfg.hosts;const auto before=st.cfg.hosts.size();
    HostPrf synthetic;synthetic.name=L"测试Sunshine";synthetic.moon=true;synthetic.port=47989;
    st.cfg.hosts.push_back(synthetic);synthetic.moon=false;synthetic.rdp=true;synthetic.port=3389;st.cfg.hosts.push_back(synthetic);
    sizests(st);if(!svprfs(st.cfg))return 188;
    const auto oldIndex=st.cfg.selidx;
    st.cfg.selidx=static_cast<int>(before);pushfrm(st);swpage(st,PAGE_SET);swsub(st,SET_MOON_VIDEO);
    if(!shot(L"MIRRORAGE_TEST_MOON_SETTINGS_PNG"))return 204;
    st.cfg.selidx=static_cast<int>(before+1);pushfrm(st);swsub(st,SET_RDP);
    if(!shot(L"MIRRORAGE_TEST_RDP_SETTINGS_PNG"))return 205;
    st.cfg.selidx=oldIndex;pushfrm(st);swapp(st,APP_GENERAL);
    for(int i=0;i<static_cast<int>(std::size(kPollSeconds));++i){
        if(ui_debug_combo_select(st.win,st.appPoll,i))return 188;
        AppCfg reloaded;ldprfs(reloaded);
        const int seconds=kPollSeconds[i];
        if(reloaded.hostPollSeconds!=seconds||st.pollMs!=static_cast<UINT>(seconds<0?60000:seconds*1000))return 189;
        std::fill(st.hostProbeAt.begin(),st.hostProbeAt.end(),0);
        SendMessageW(hwnd,WM_TIMER,kVisibleHostTimer,0);
        if(bool(st.hostProbeAt[before])!=(seconds!=0)||bool(st.hostProbeAt[before+1])!=(seconds>0))return 190;
        if(seconds==0){
            if(ui_debug_click(st.win,st.appRefresh)||!st.hostProbeAt[before]||!st.hostProbeAt[before+1])return 191;
        }
        if(reloaded.hosts.size()!=before+2||reloaded.hosts[before].moon!=true||
           reloaded.hosts[before].port!=47989||!reloaded.hosts[before+1].rdp)return 192;
    }
    if(ui_debug_click(st.win,st.navTrust)||st.curpage!=PAGE_TRUST||ui_debug_click(st.win,st.tbSet)||st.curpage!=PAGE_APP)return 193;
    st.cfg.hosts=oldHosts;sizests(st);rbdhsts(st);pushfrm(st);
    if(!testDetachedRows(st))return 207;
    if(ui_debug_combo_select(st.win,st.appPoll,0)||ui_debug_combo_select(st.win,st.appLang,0)||!svprfs(st.cfg)||!verifyRestart(st))return 176;
    if(ui_debug_combo_select(st.win,st.appStart,1)||ui_debug_combo_select(st.win,st.appPoll,1)||ui_debug_combo_select(st.win,st.appLang,1)||st.pollMs||!verifyRestart(st))return 177;
    if(ui_debug_combo_select(st.win,st.appStart,2)||ui_debug_combo_select(st.win,st.appPoll,2)||ui_debug_combo_select(st.win,st.appLang,2)||st.pollMs!=30000||
       ui_debug_click(st.win,st.appRestore)||!st.cfg.restoreMainWindow)return 178;
    ui_window_set_size(st.win,1000,700);ui_debug_pump();saveMainWindow(st);
    if(!svprfs(st.cfg)||!verifyRestart(st))return 179;
    if(ui_debug_click(st.win,maxb)||!IsZoomed(hwnd))return 185;
    saveMainWindow(st);
    if(!svprfs(st.cfg)||!verifyRestart(st))return 186;
    ShowWindow(hwnd,SW_RESTORE);ui_debug_pump();
    return 0;
}

int tstui(AppSt& st) {
    if(!testMoonPosterResources())return 210;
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
    if (ui_debug_click(st.win, st.tbSet) || !ui_widget_get_visible(st.pages[PAGE_APP]) || !ui_debug_widget_is_visible(st.appPages[APP_GENERAL])) return 16;

    if (ui_debug_click(st.win, st.navAll)) return 17;
    if (ui_debug_click(st.win, st.badd) || !st.draft) return 18;
    const auto testAddress = L"mirrorage-smoke-" + std::to_wstring(GetCurrentProcessId()) + L"-" + std::to_wstring(GetTickCount64()) + L".invalid";
    const wchar_t* testHost = testAddress.c_str();
    struct SmokeCredential {
        std::wstring host; ~SmokeCredential(){ creddel(host,5901); }
    } cleanCred{testAddress};
    ui_text_input_set_text(st.inhost, testHost);
    ui_text_input_set_text(st.inport, L"5901");
    ui_text_input_set_text(st.inuser, L"example");
    ui_text_input_set_text(st.inpass, L"t3st-p@ss");
    ui_toggle_set_on_immediate(st.tgcred, 1);
    if (!saveHostEdit(st, true)) return 19;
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
    if (int result = testMoonGui(st)) return result;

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
    const std::wstring wargs = args ? trmstr(args) : std::wstring{};
    // Set up a fresh profile before constructing any widgets or probing old hosts.
    struct IsolatedProfile {
        std::wstring original; std::filesystem::path dir;
        bool activate() {
            wchar_t old[32768]{};
            const auto n = GetEnvironmentVariableW(L"APPDATA",old,32768);
            if (n>=32768) return false;
            original.assign(old,n);
            const auto candidate=std::filesystem::temp_directory_path() /
                (L"mrg-moon-ui-" + std::to_wstring(GetCurrentProcessId()) + L"-" + std::to_wstring(GetTickCount64()));
            std::error_code ec;
            if (!std::filesystem::create_directory(candidate,ec) || ec) return false;
            dir=candidate;
            return SetEnvironmentVariableW(L"APPDATA",dir.c_str())!=FALSE;
        }
        ~IsolatedProfile() {
            if (dir.empty()) return;
            SetEnvironmentVariableW(L"APPDATA",original.empty()?nullptr:original.c_str());
            std::error_code ec;
            for (const auto* f : {L"gui_profiles.ini",L"config",L"diagnostics.log",L"iwmei-avatar-78917086.jpg",L"app-restart.marker"}) std::filesystem::remove(dir/L"Mirrorage"/f,ec);
            std::filesystem::remove(dir/L"Mirrorage",ec);
            std::filesystem::remove(dir,ec);
        }
    } isolated;
    if ((wargs==L"--self-test" || wargs==L"--self-test-global" || wargs==L"--self-test-global-en" || wargs==L"--self-test-moon" || wargs==L"--self-test-moon-en" || wargs==L"--self-test-about-avatar-live" || wargs.rfind(L"--screenshot-moon-add=",0)==0) && !isolated.activate()) return 65;
    const bool restartTest=wargs.rfind(L"--self-test-app-restart=",0)==0;
    if(restartTest){
        wchar_t roaming[32768]{};const auto n=GetEnvironmentVariableW(L"APPDATA",roaming,32768);
        if(!n||n>=32768)return 187;
        std::error_code ec;const std::filesystem::path dir(roaming);
        const auto actual=std::filesystem::weakly_canonical(dir,ec);
        if(ec||!dir.is_absolute()||dir.filename().wstring().rfind(L"mrg-moon-ui-",0)!=0||
           actual.parent_path()!=std::filesystem::weakly_canonical(std::filesystem::temp_directory_path())||
           !std::filesystem::is_regular_file(actual/L"Mirrorage"/L"app-restart.marker"))return 187;
    }
    if(wargs.rfind(L"--self-test",0)==0)SetEnvironmentVariableW(L"UI_CORE_TEST_ISOLATE",L"1");
    if(wargs.empty()){diagnostics::prune();diagnostics::record(diagnostics::Start);}
    if(wargs.rfind(L"--self-test",0)!=0)atcdsk();
    if (ui_init_with_theme(UI_THEME_DARK) != 0) return 1;
    const bool haveWalls = regwalls();

    AppSt st;
    st.isolatedTest=wargs.rfind(L"--self-test",0)==0;
    g_app = &st;
    ldprfs(st.cfg);
    if(st.isolatedTest&&!restartTest)st.cfg.language=wargs.find(L"-en")!=std::wstring::npos?2:1;
    setLocale(st.cfg.language);
    if(st.isolatedTest&&!restartTest&&st.cfg.hosts.size()==1&&st.cfg.hosts.front().host.empty())st.cfg.hosts.front().name=tr(L"我的Mac",L"My Mac");
    const bool startupMaximize=st.cfg.restoreMainWindow&&st.cfg.mainMaximized;
    fndbin(st.cfg);
    st.adps = enumadp();
    st.auds = enumaud();
    if (!st.cfg.auddev.empty() &&
        std::none_of(st.auds.begin(), st.auds.end(), [&](const AudDev& a) { return a.id == st.cfg.auddev; })) {
        st.auds.push_back({st.cfg.auddev,tr(L"已保存设备（当前不可用）",L"Saved device (unavailable)")});
    }

    UiWindowConfig cfg{};
    cfg.title = L"Mirrorage";
    cfg.width=920;cfg.height=680;
    if(st.cfg.restoreMainWindow){
        RECT work{};SystemParametersInfoW(SPI_GETWORKAREA,0,&work,0);
        const auto dpi=std::max(96u,GetDpiForSystem());
        const auto availableW=std::max(860,MulDiv(work.right-work.left,96,static_cast<int>(dpi)));
        const auto availableH=std::max(620,MulDiv(work.bottom-work.top,96,static_cast<int>(dpi)));
        cfg.width=std::clamp(st.cfg.mainWidth,860,availableW);
        cfg.height=std::clamp(st.cfg.mainHeight,620,availableH);
    }
    cfg.system_frame = 0;
    cfg.resizable = 1;
    cfg.skip_animation = 1;
    st.win = ui_window_create(&cfg);
    if (!st.win) {
        ui_shutdown();
        return 2;
    }

    ui_window_set_default_font(st.win,localeEnglish()?L"Segoe UI":L"Microsoft YaHei UI");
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
        saveMainWindow(state);
        if(state.cfg.restoreMainWindow)svprfs(state.cfg);
        if(state.curpage==PAGE_APP&&state.appSub==APP_ADVANCED)saveGlobalPaths(state);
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
    if(restartTest){
        ui_window_prepare_rt(st.win);res=verifyRestartChild(st,wargs,startupMaximize);
    } else if (wargs == L"--self-test-moon"||wargs==L"--self-test-moon-en") {
        ui_window_prepare_rt(st.win);
        res=testMoonGui(st);
    } else if(wargs==L"--self-test-global" || wargs==L"--self-test-global-en" || wargs==L"--self-test-about-avatar-live"){
        ui_window_prepare_rt(st.win);
        res=testGlobalGui(st,wargs==L"--self-test-about-avatar-live");
    } else if (wargs == L"--self-test") {
        ui_window_prepare_rt(st.win);
        res = haveWalls ? tstui(st) : 38;
    } else if (wargs.rfind(L"--screenshot", 0) == 0) {
        int pg = 0;
        std::wstring out;
        int sub = -1;
        const std::pair<const wchar_t*,int> moonPages[] = {
            {L"--screenshot-moon-video=",SET_MOON_VIDEO}, {L"--screenshot-moon-display=",SET_MOON_DISPLAY},
            {L"--screenshot-moon-input=",SET_MOON_IO}, {L"--screenshot-moon-network=",SET_MOON_NET}
        };
        for (const auto& entry : moonPages) {
            const std::wstring prefix=entry.first;
            if (wargs.rfind(prefix,0)==0) { pg=PAGE_SET; sub=entry.second; out=wargs.substr(prefix.size()); break; }
        }
        if (sub>=0 && !curprf(st).moon) {
            ui_shutdown(); return 64;
        }
        if (wargs.rfind(L"--screenshot-moon-add=",0)==0) {
            swpage(st,PAGE_ALL);
            ui_window_prepare_rt(st.win);
            if (ui_debug_click(st.win,st.badd) || ui_debug_combo_select(st.win,st.inproto,2)) { ui_shutdown(); return 66; }
            pg=PAGE_EDIT;
            out=wargs.substr(std::wstring(L"--screenshot-moon-add=").size());
        }
        else if (sub>=0) swsub(st,sub);
        else if (wargs.rfind(L"--screenshot=", 0) == 0) {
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
        if(startupMaximize)ShowWindow(hwnd,SW_MAXIMIZE);
        st.windowReadyForPersistence=true;
        res = ui_run();
    }
    ui_shutdown();
    return res;
}

}  // namespace mrg
