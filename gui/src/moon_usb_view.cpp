#include "moon_usb.h"
#include "mrg_locale.h"
#include "moon_identity.h"
#include <array>
#include <future>
#include <roapi.h>

namespace mrg {
void moonUsbBinding(HWND,const UsbDevice&);
namespace {
// Native Win32 controls keep keyboard navigation and accessibility even when styled.
// Colors and metrics follow DESIGN.md without bringing the main UI runtime into a session.
constexpr COLORREF background=RGB(28,25,23), surface=RGB(46,41,37), well=RGB(23,21,20),
    line=RGB(59,51,46), primary=RGB(251,146,60), highlight=RGB(253,186,116),
    text=RGB(245,247,250), muted=RGB(168,162,158), disabled=RGB(112,103,98),
    green=RGB(34,197,94), greenInk=RGB(18,56,36), amberInk=RGB(67,29,13);
enum : int {List=101,Env,Status,Refresh,Bind,Forward,Stop,Heading,Column,Empty,ConfirmBody,ConfirmTitle};
HMENU childId(int id){return reinterpret_cast<HMENU>(static_cast<INT_PTR>(id));}
struct Paint {
    UINT dpi=96;
    HFONT body{},title{},caption{},medium{};
    HBRUSH bg=CreateSolidBrush(background),paper=CreateSolidBrush(well);
    ~Paint(){dropFonts();for(auto brush:{bg,paper})DeleteObject(brush);}
    int scale(int n)const{return MulDiv(n,dpi,96);}
    void dropFonts(){for(auto font:{body,title,caption,medium})if(font)DeleteObject(font);}
    void fonts(HWND h,UINT d){
        dpi=d?d:96;
        auto font=[&](int size,int weight){
            return CreateFontW(-scale(size),0,0,0,weight,FALSE,FALSE,FALSE,DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,CLIP_DEFAULT_PRECIS,CLEARTYPE_QUALITY,DEFAULT_PITCH|FF_DONTCARE,L"Microsoft YaHei UI");
        };
        auto old=std::array<HFONT,4>{body,title,caption,medium};
        body=font(14,FW_NORMAL);title=font(22,FW_BOLD);caption=font(12,FW_NORMAL);medium=font(14,FW_SEMIBOLD);
        EnumChildWindows(h,[](HWND c,LPARAM p)->BOOL{
            auto& s=*reinterpret_cast<Paint*>(p);int id=GetDlgCtrlID(c);
            auto f=id==Heading||id==ConfirmTitle?s.title:id==Column?s.caption:
                id==Refresh||id==Bind||id==Forward||id==Stop||id==IDCANCEL||id==IDOK?s.medium:s.body;
            SendMessageW(c,WM_SETFONT,reinterpret_cast<WPARAM>(f),FALSE);return TRUE;},reinterpret_cast<LPARAM>(this));
        for(auto f:old)if(f)DeleteObject(f);
        if(auto list=GetDlgItem(h,List))SendMessageW(list,LB_SETITEMHEIGHT,0,scale(46));
    }
};
void textAt(HDC dc,RECT r,const std::wstring& str,HFONT f,COLORREF color,UINT flags){
    auto old=SelectObject(dc,f);SetTextColor(dc,color);SetBkMode(dc,TRANSPARENT);
    DrawTextW(dc,str.c_str(),static_cast<int>(str.size()),&r,flags|DT_NOPREFIX);SelectObject(dc,old);
}
void roundFill(HDC dc,RECT r,COLORREF c,COLORREF border,int radius){
    auto b=CreateSolidBrush(c);auto pen=CreatePen(PS_SOLID,1,border);
    auto ob=SelectObject(dc,b),op=SelectObject(dc,pen);
    RoundRect(dc,r.left,r.top,r.right,r.bottom,radius,radius);SelectObject(dc,op);SelectObject(dc,ob);DeleteObject(pen);DeleteObject(b);
}
void setText(HWND h,int id,const std::wstring& t){
    if(auto c=GetDlgItem(h,id)){
        auto len=GetWindowTextLengthW(c);if(len==static_cast<int>(t.size())){
            std::wstring previous(static_cast<size_t>(len)+1,0);
            GetWindowTextW(c,previous.data(),len+1);previous.resize(len);if(previous==t)return;
        }
        SetWindowTextW(c,t.c_str());
    }
}
void enable(HWND h,int id,bool on){if(auto c=GetDlgItem(h,id))if(!!IsWindowEnabled(c)!=on)EnableWindow(c,on);}
void visible(HWND h,int id,bool on){
    if(auto c=GetDlgItem(h,id))if(!!(GetWindowLongPtrW(c,GWL_STYLE)&WS_VISIBLE)!=on)ShowWindow(c,on?SW_SHOWNA:SW_HIDE);
}
void nativeTheme(HWND h){
    auto module=LoadLibraryExW(L"dwmapi.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
    if(module){
        using SetAttr=HRESULT(WINAPI*)(HWND,DWORD,LPCVOID,DWORD);
        auto set=reinterpret_cast<SetAttr>(GetProcAddress(module,"DwmSetWindowAttribute"));
        if(set){BOOL dark=TRUE;set(h,20,&dark,sizeof(dark));DWORD corner=2;set(h,33,&corner,sizeof(corner));
            set(h,34,&line,sizeof(line));set(h,35,&background,sizeof(background));set(h,36,&text,sizeof(text));}
        FreeLibrary(module);
    }
    auto theme=LoadLibraryExW(L"uxtheme.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
    if(theme){
        using Theme=HRESULT(WINAPI*)(HWND,LPCWSTR,LPCWSTR);
        auto set=reinterpret_cast<Theme>(GetProcAddress(theme,"SetWindowTheme"));
        if(set)if(auto list=GetDlgItem(h,List))set(list,L"DarkMode_Explorer",nullptr);
        FreeLibrary(theme);
    }
}
LRESULT CALLBACK hoverProc(HWND c,UINT msg,WPARAM w,LPARAM l){
    auto old=reinterpret_cast<WNDPROC>(GetPropW(c,L"MRG.Usb.PrevButtonProc"));
    if(msg==WM_MOUSEMOVE&&!GetPropW(c,L"MRG.Usb.Hover")){
        SetPropW(c,L"MRG.Usb.Hover",reinterpret_cast<HANDLE>(1));TRACKMOUSEEVENT track{sizeof(track),TME_LEAVE,c,0};TrackMouseEvent(&track);InvalidateRect(c,nullptr,FALSE);
    } else if(msg==WM_MOUSELEAVE){
        RemovePropW(c,L"MRG.Usb.Hover");InvalidateRect(c,nullptr,FALSE);
    } else if(msg==WM_NCDESTROY){
        RemovePropW(c,L"MRG.Usb.Hover");RemovePropW(c,L"MRG.Usb.PrevButtonProc");
    }
    return old?CallWindowProcW(old,c,msg,w,l):DefWindowProcW(c,msg,w,l);
}
HWND control(HWND h,int id,const wchar_t* type,const wchar_t* caption,DWORD styles){
    auto c=CreateWindowExW(0,type,caption,WS_CHILD|WS_VISIBLE|styles,0,0,0,0,h,childId(id),GetModuleHandleW(nullptr),nullptr);
    if(c&&!wcscmp(type,L"BUTTON")){
        auto prev=GetWindowLongPtrW(c,GWLP_WNDPROC);
        if(SetPropW(c,L"MRG.Usb.PrevButtonProc",reinterpret_cast<HANDLE>(prev)))
            SetWindowLongPtrW(c,GWLP_WNDPROC,reinterpret_cast<LONG_PTR>(hoverProc));
    }
    return c;
}
void place(HWND h,int id,int x,int y,int w,int height){
    if(auto c=GetDlgItem(h,id))SetWindowPos(c,nullptr,x,y,std::max(w,0),std::max(height,0),SWP_NOZORDER|SWP_NOACTIVATE);
}
void sized(HWND h,Paint& s,int width,int height){
    auto dpi=s.dpi;RECT rect{0,0,s.scale(width),s.scale(height)};
    auto style=static_cast<DWORD>(GetWindowLongPtrW(h,GWL_STYLE));
    auto ex=static_cast<DWORD>(GetWindowLongPtrW(h,GWL_EXSTYLE));
    AdjustWindowRectExForDpi(&rect,style,FALSE,ex,dpi);
    MONITORINFO mi{sizeof(mi)};GetMonitorInfoW(MonitorFromWindow(h,MONITOR_DEFAULTTONEAREST),&mi);
    auto work=mi.rcWork;
    RECT center=work;if(auto owner=GetWindow(h,GW_OWNER))if(IsWindowVisible(owner))GetWindowRect(owner,&center);
    int w=std::min<int>(rect.right-rect.left,work.right-work.left),hh=std::min<int>(rect.bottom-rect.top,work.bottom-work.top);
    auto x=std::clamp<int>((center.left+center.right-w)/2,work.left,work.right-w);
    auto y=std::clamp<int>((center.top+center.bottom-hh)/2,work.top,work.bottom-hh);
    SetWindowPos(h,nullptr,x,y,w,hh,SWP_NOZORDER|SWP_NOACTIVATE);
}
void layoutManager(HWND h,Paint& p,bool session){
    RECT r{};GetClientRect(h,&r);auto d=[&](int n){return p.scale(n);};
    int x=d(20),width=r.right-2*x,footer=r.bottom-d(58),status=footer-d(60);
    place(h,Heading,x,d(16),width,d(29));
    place(h,Env,x,d(51),width,d(47));
    place(h,Column,x,d(103),width-d(8),d(22));
    const int listTop=d(127),listEnd=status-d(8),row=d(46);
    const int listHeight=std::max(0,listEnd-listTop);
    // Each DIP metric rounds independently at fractional DPIs. Reserve 2 DIP of
    // the list-to-status gap to fit a whole final row rather than lose an entire row.
    place(h,List,x,listTop,width,listHeight<row?listHeight:(listHeight+d(2))/row*row);place(h,Empty,x+d(16),listTop+d(18),width-d(32),d(45));
    place(h,Status,x,status,width,d(52));
    const int b=d(36),gap=d(8);
    // One-line action row, with the same spacing and priorities in settings and the stream.
    int closeWidth=d(68),closeX=r.right-x-closeWidth;
    place(h,IDCANCEL,closeX,footer,closeWidth,b);
    int next=x;
    int w=std::min(d(82),(width-closeWidth-gap*4)/4);
    if(!session)w=d(94);
    for(int id:{Refresh,Bind,Forward,Stop}){
        place(h,id,next,footer,w,b);next+=w+gap;
    }
}
bool drawButton(Paint& p,const DRAWITEMSTRUCT& item){
    auto c=item.hwndItem;auto dc=item.hDC;RECT r=item.rcItem;FillRect(dc,&r,p.bg);
    bool off=(item.itemState&ODS_DISABLED)!=0,pressed=(item.itemState&ODS_SELECTED)!=0,
        hovered=GetPropW(c,L"MRG.Usb.Hover")!=nullptr;
    bool accent=(item.CtlID==Forward||item.CtlID==IDOK);
    if(pressed&&!off){OffsetRect(&r,0,p.scale(1));r.bottom-=p.scale(1);}
    COLORREF fill=accent&&!off?(hovered?highlight:primary):(off?well:(hovered?RGB(65,55,48):surface));
    COLORREF border=(item.itemState&ODS_FOCUS)?highlight:(accent&&!off?fill:line);
    roundFill(dc,r,fill,border,p.scale(36));
    wchar_t buf[100]{};GetWindowTextW(c,buf,100);
    textAt(dc,r,buf,p.medium,off?disabled:accent?background:text,DT_CENTER|DT_SINGLELINE|DT_VCENTER);
    return true;
}
struct Result{UsbInventory inventory;std::wstring action;};
struct View {
    MoonUsbSession* session;std::wstring peer;std::function<bool()> ended;
    UsbInventory inventory;std::wstring action;std::future<Result> pending;Paint paint;
    bool closing=false,wasRunning=false,asking=false,started=false;
};
bool drawDevice(View& v,const DRAWITEMSTRUCT& item){
    auto& p=v.paint;auto dc=item.hDC;RECT r=item.rcItem;
    FillRect(dc,&r,p.paper);if(item.itemID==UINT(-1)||item.itemID>=v.inventory.devices.size())return true;
    auto d=v.inventory.devices[item.itemID];auto dip=[&](int n){return p.scale(n);};
    bool chosen=(item.itemState&ODS_SELECTED)!=0;
    if(chosen){RECT card=r;InflateRect(&card,-dip(3),-dip(2));roundFill(dc,card,surface,(item.itemState&ODS_FOCUS)?primary:line,dip(12));}
    auto label=d.attached?tr(L"使用中",L"In use"):d.bound?tr(L"已授权",L"Authorized"):d.bus.empty()?tr(L"仅查看",L"View only"):tr(L"未授权",L"Unauthorized");
    RECT chip{r.right-dip(localeEnglish()?100:69),r.top+dip(11),r.right-dip(12),r.bottom-dip(11)};
    auto ink=d.attached?amberInk:d.bound?greenInk:surface;auto tint=d.attached?highlight:d.bound?green:muted;
    if(chosen&&!d.bound&&!d.attached)ink=background;
    roundFill(dc,chip,ink,ink,dip(24));textAt(dc,chip,label,p.caption,tint,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
    RECT name{r.left+dip(14),r.top+dip(d.bus.empty()?10:4),chip.left-dip(12),r.top+dip(d.bus.empty()?36:26)};
    textAt(dc,name,d.name,p.body,chosen?highlight:text,DT_LEFT|DT_VCENTER|DT_SINGLELINE|DT_END_ELLIPSIS);
    if(!d.bus.empty()){RECT bus{name.left,r.top+dip(25),name.right,r.bottom-dip(3)};
        textAt(dc,bus,L"USB · "+d.bus,p.caption,muted,DT_LEFT|DT_SINGLELINE|DT_VCENTER);}
    return true;
}
INT_PTR colors(Paint& p,UINT msg,WPARAM w,LPARAM l){
    auto dc=reinterpret_cast<HDC>(w);auto c=reinterpret_cast<HWND>(l);
    if(msg==WM_CTLCOLORDLG)return reinterpret_cast<INT_PTR>(p.bg);
    auto id=GetDlgCtrlID(c);bool empty=id==Empty,list=id==List;auto color=empty||list?well:background;
    SetTextColor(dc,(id==Heading||id==ConfirmTitle)?text:muted);SetBkColor(dc,color);
    SetBkMode(dc,OPAQUE);return reinterpret_cast<INT_PTR>(empty||list?p.paper:p.bg);
}
struct alignas(DWORD) DialogTemplate {std::array<BYTE,96> blob{};
    DialogTemplate(){
        auto t=get();t->style=WS_POPUP|WS_CAPTION|WS_SYSMENU|DS_MODALFRAME|DS_CENTER|DS_SETFONT|WS_CLIPCHILDREN;
        t->cx=280;t->cy=210;
        auto words=reinterpret_cast<WORD*>(blob.data()+sizeof(DLGTEMPLATE));words[3]=9;
        memcpy(words+4,L"Microsoft YaHei UI",sizeof(L"Microsoft YaHei UI"));
    }
    DLGTEMPLATE* get(){return reinterpret_cast<DLGTEMPLATE*>(blob.data());}
};
struct Confirm{
    std::wstring heading,body,accept;std::function<bool()> ended;Paint paint;
};
void confirmLayout(HWND h,Confirm& v){
    auto& p=v.paint;auto d=[&](int n){return p.scale(n);};RECT r{};GetClientRect(h,&r);
    int x=d(20),width=r.right-2*x,fy=r.bottom-d(58);
    place(h,ConfirmTitle,x,d(16),width,d(33));place(h,ConfirmBody,x,d(63),width,fy-d(77));
    place(h,IDOK,r.right-x-d(98),fy,d(98),d(36));
    place(h,IDCANCEL,r.right-x-d(198),fy,d(92),d(36));
}
int confirmHeight(HWND h,Confirm& v){
    auto dc=GetDC(h);auto old=SelectObject(dc,v.paint.body);RECT r{0,0,v.paint.scale(380),0};
    DrawTextW(dc,v.body.c_str(),static_cast<int>(v.body.size()),&r,DT_CALCRECT|DT_WORDBREAK|DT_NOPREFIX);
    SelectObject(dc,old);ReleaseDC(h,dc);
    return std::max(204,160+MulDiv(r.bottom,96,v.paint.dpi));
}
INT_PTR CALLBACK confirmDlg(HWND h,UINT msg,WPARAM w,LPARAM l){
    auto v=reinterpret_cast<Confirm*>(GetWindowLongPtrW(h,DWLP_USER));
    if(msg==WM_INITDIALOG){
        v=reinterpret_cast<Confirm*>(l);SetWindowLongPtrW(h,DWLP_USER,l);SetWindowTextW(h,L"Mirrorage");
        control(h,ConfirmTitle,L"STATIC",v->heading.c_str(),SS_LEFT);control(h,ConfirmBody,L"STATIC",v->body.c_str(),SS_LEFT);
        // Cancel is created first, focused first, and remains the default for Enter on open.
        control(h,IDCANCEL,L"BUTTON",tr(L"取消",L"Cancel"),WS_TABSTOP|BS_OWNERDRAW);
        control(h,IDOK,L"BUTTON",v->accept.c_str(),WS_TABSTOP|BS_OWNERDRAW);
        v->paint.fonts(h,GetDpiForWindow(h));nativeTheme(h);sized(h,v->paint,420,confirmHeight(h,*v));confirmLayout(h,*v);
        SendMessageW(h,DM_SETDEFID,IDCANCEL,0);SetFocus(GetDlgItem(h,IDCANCEL));SetTimer(h,1,150,nullptr);return FALSE;
    }
    if(!v)return FALSE;
    switch(msg){
    case WM_SIZE:confirmLayout(h,*v);return TRUE;
    case WM_DPICHANGED:{v->paint.fonts(h,HIWORD(w));auto r=reinterpret_cast<RECT*>(l);
        SetWindowPos(h,nullptr,r->left,r->top,r->right-r->left,r->bottom-r->top,SWP_NOACTIVATE|SWP_NOZORDER);confirmLayout(h,*v);InvalidateRect(h,nullptr,FALSE);return TRUE;}
    case WM_CTLCOLORDLG:case WM_CTLCOLORSTATIC:return colors(v->paint,msg,w,l);
    case WM_ERASEBKGND:{RECT r{};GetClientRect(h,&r);FillRect(reinterpret_cast<HDC>(w),&r,v->paint.bg);return TRUE;}
    case WM_DRAWITEM:return drawButton(v->paint,*reinterpret_cast<const DRAWITEMSTRUCT*>(l));
    case WM_TIMER:if(v->ended&&v->ended()){EndDialog(h,IDCANCEL);}return TRUE;
    case WM_CLOSE:EndDialog(h,IDCANCEL);return TRUE;
    case WM_COMMAND:if(LOWORD(w)==IDCANCEL){EndDialog(h,IDCANCEL);return TRUE;}
        if(LOWORD(w)==IDOK){EndDialog(h,(v->ended&&v->ended())?IDCANCEL:IDOK);return TRUE;}break;
    }
    return FALSE;
}
bool confirm(HWND owner,const std::wstring& heading,const std::wstring& body,const std::wstring& accept,const std::function<bool()>& ended){
    Confirm query{heading,body,accept,ended};DialogTemplate tpl;
    return DialogBoxIndirectParamW(GetModuleHandleW(nullptr),tpl.get(),owner,confirmDlg,reinterpret_cast<LPARAM>(&query))==IDOK;
}
void begin(HWND h,View& v,const UsbDevice* change=nullptr){
    if(v.pending.valid())return;
    UsbDevice chosen=change?*change:UsbDevice{};
    if(change){
        v.asking=true;
        bool agreed=moonUsbConfirm(h,chosen,L"",v.ended);
        v.asking=false;if(!agreed||(v.ended&&v.ended()))return;
    }
    v.action=change?tr(L"等待系统授权…",L"Waiting for authorization…"):tr(L"正在读取本机设备…",L"Reading local devices…");
    v.pending=std::async(std::launch::async,[h,change=!!change,chosen]{
        struct Apt{HRESULT r=RoInitialize(RO_INIT_MULTITHREADED);~Apt(){if(SUCCEEDED(r))RoUninitialize();}} apartment;
        Result result;
        if(change)try{moonUsbBinding(h,chosen);result.action=chosen.bound?tr(L"已取消设备授权",L"Device authorization removed"):tr(L"设备已授权，可在串流会话中选择转发",L"Device authorized. You can forward it during a stream.");}
            catch(const moon::Issue& e){result.action=e.message;}catch(...){result.action=tr(L"设备授权操作失败",L"Device authorization failed");}
        result.inventory=moonUsbInventory();return result;
    });
}
const UsbDevice* selected(HWND h,const View& v){
    auto n=SendDlgItemMessageW(h,List,LB_GETCURSEL,0,0);
    return n>=0&&size_t(n)<v.inventory.devices.size()?&v.inventory.devices[size_t(n)]:nullptr;
}
bool sameList(const UsbInventory& a,const UsbInventory& b){
    if(a.devices.size()!=b.devices.size())return false;
    for(size_t i=0;i<a.devices.size();++i){
        auto&x=a.devices[i];auto&y=b.devices[i];
        if(x.bus!=y.bus||x.name!=y.name||x.instance!=y.instance||x.guid!=y.guid||x.bound!=y.bound||x.attached!=y.attached)return false;
    }return true;
}
void replaceList(HWND h,View& v,UsbInventory inventory){
    bool changed=!sameList(v.inventory,inventory);auto list=GetDlgItem(h,List);int top=int(SendMessageW(list,LB_GETTOPINDEX,0,0));
    const auto prev=selected(h,v);std::wstring id=prev?prev->instance:L"";
    v.inventory=std::move(inventory);
    if(!changed)return;
    SendMessageW(list,WM_SETREDRAW,FALSE,0);SendMessageW(list,LB_RESETCONTENT,0,0);
    int keep=0,n=0;
    for(auto& d:v.inventory.devices){
        std::wstring accessible=d.name;
        if(!d.bus.empty())accessible+=L" "+d.bus+L" "+(d.attached?tr(L"使用中",L"In use"):d.bound?tr(L"已授权",L"Authorized"):tr(L"未授权",L"Unauthorized"));
        SendMessageW(list,LB_ADDSTRING,0,reinterpret_cast<LPARAM>(accessible.c_str()));
        if(d.instance==id)keep=n;++n;
    }
    if(n){SendMessageW(list,LB_SETCURSEL,keep,0);SendMessageW(list,LB_SETTOPINDEX,std::clamp(top,0,n-1),0);}
    SendMessageW(list,WM_SETREDRAW,TRUE,0);InvalidateRect(list,nullptr,FALSE);
}
void sync(HWND h,View& v){
    bool operating=v.session&&v.session->busy();
    if(v.wasRunning&&!operating&&!v.pending.valid()&&!v.closing&&!v.asking)begin(h,v);
    v.wasRunning=operating;
    if(v.pending.valid()&&v.pending.wait_for(std::chrono::milliseconds(0))==std::future_status::ready){
        auto result=v.pending.get();replaceList(h,v,std::move(result.inventory));v.action=std::move(result.action);v.started=true;
    }
    const bool idle=!v.pending.valid();auto d=selected(h,v);
    auto env=!v.inventory.issue.empty()?v.inventory.issue:(idle?(v.inventory.devices.empty()?tr(L"未发现可转发的设备",L"No devices available for forwarding"):tr(L"USB/IP驱动与服务就绪",L"USB/IP driver and service ready")):tr(L"正在检查本机USB设备…",L"Checking local USB devices…"));
    setText(h,Env,env);
    auto state=v.session?v.session->message():L"";auto tip=v.action.empty()?state:v.action;
    // Keep this area for current operation results, not persistent instructions.
    if(tip.empty())tip=tr(L"就绪",L"Ready");
    setText(h,Status,tip);
    bool empty=v.inventory.devices.empty();
    setText(h,Empty,v.started?tr(L"暂无USB设备",L"No USB devices"):tr(L"正在读取设备列表…",L"Reading device list…"));visible(h,Empty,empty);
    setText(h,Column,tr(L"USB设备    ·    ",L"USB devices    ·    ")+std::to_wstring(v.inventory.devices.size()));
    bool allow=idle&&!v.asking&&v.inventory.issue.empty()&&d&&!d->attached&&!d->bus.empty()&&!operating;
    enable(h,Refresh,idle&&!v.asking);setText(h,Bind,d&&d->bound?tr(L"取消授权",L"Revoke"):tr(L"授权设备",L"Authorize"));
    enable(h,Bind,allow);enable(h,Forward,allow&&d->bound);enable(h,Stop,operating&&!v.asking);
    if((v.ended&&v.ended())||v.closing)if(idle&&!v.asking)EndDialog(h,0);
}
INT_PTR CALLBACK usbDlg(HWND h,UINT msg,WPARAM w,LPARAM l){
    auto v=reinterpret_cast<View*>(GetWindowLongPtrW(h,DWLP_USER));
    try{
        if(msg==WM_INITDIALOG){
            v=reinterpret_cast<View*>(l);SetWindowLongPtrW(h,DWLP_USER,l);SetWindowTextW(h,L"Mirrorage");
            control(h,Heading,L"STATIC",tr(L"本机USB转发",L"Local USB forwarding"),SS_LEFT);
            control(h,Env,L"STATIC",L"",SS_LEFT);control(h,Column,L"STATIC",tr(L"USB设备",L"USB devices"),SS_LEFT);
            control(h,List,L"LISTBOX",L"",WS_VSCROLL|WS_TABSTOP|LBS_OWNERDRAWFIXED|LBS_HASSTRINGS|LBS_NOTIFY|LBS_NOINTEGRALHEIGHT);
            control(h,Empty,L"STATIC",L"",SS_CENTER);control(h,Status,L"STATIC",L"",SS_LEFT);
            for(auto id:{Refresh,Bind})control(h,id,L"BUTTON",id==Refresh?tr(L"刷新",L"Refresh"):tr(L"授权设备",L"Authorize"),WS_TABSTOP|BS_OWNERDRAW);
            if(v->session){control(h,Forward,L"BUTTON",tr(L"开始转发",L"Forward"),WS_TABSTOP|BS_OWNERDRAW);control(h,Stop,L"BUTTON",tr(L"停止转发",L"Stop"),WS_TABSTOP|BS_OWNERDRAW);}
            control(h,IDCANCEL,L"BUTTON",tr(L"关闭",L"Close"),WS_TABSTOP|BS_OWNERDRAW);
            v->paint.fonts(h,GetDpiForWindow(h));nativeTheme(h);sized(h,v->paint,560,484);layoutManager(h,v->paint,!!v->session);
            SendMessageW(h,DM_SETDEFID,IDCANCEL,0);SetFocus(GetDlgItem(h,List));SetTimer(h,1,200,nullptr);begin(h,*v);sync(h,*v);return FALSE;
        }
        if(!v)return FALSE;
        switch(msg){
        case WM_SIZE:layoutManager(h,v->paint,!!v->session);return TRUE;
        case WM_DPICHANGED:{v->paint.fonts(h,HIWORD(w));auto r=reinterpret_cast<RECT*>(l);
            SetWindowPos(h,nullptr,r->left,r->top,r->right-r->left,r->bottom-r->top,SWP_NOZORDER|SWP_NOACTIVATE);layoutManager(h,v->paint,!!v->session);InvalidateRect(h,nullptr,FALSE);return TRUE;}
        case WM_CTLCOLORDLG:case WM_CTLCOLORSTATIC:case WM_CTLCOLORLISTBOX:return colors(v->paint,msg,w,l);
        case WM_ERASEBKGND:{RECT r{};GetClientRect(h,&r);FillRect(reinterpret_cast<HDC>(w),&r,v->paint.bg);return TRUE;}
        case WM_MEASUREITEM:{auto item=reinterpret_cast<MEASUREITEMSTRUCT*>(l);item->itemHeight=v->paint.scale(46);return TRUE;}
        case WM_DRAWITEM:{auto& item=*reinterpret_cast<DRAWITEMSTRUCT*>(l);return item.CtlID==List?drawDevice(*v,item):drawButton(v->paint,item);}
        case WM_TIMER:sync(h,*v);return TRUE;
        case WM_CLOSE:v->closing=true;sync(h,*v);return TRUE;
        case WM_COMMAND:{
            auto which=LOWORD(w);if(which==IDCANCEL){v->closing=true;sync(h,*v);return TRUE;}
            const UsbDevice* d=selected(h,*v);
            if(which==Refresh&&!v->asking)begin(h,*v);
            else if(which==Bind&&d&&!v->asking&&!v->pending.valid()&&!d->attached&&!d->bus.empty()&&v->inventory.issue.empty()&&(!v->session||!v->session->busy())&&(!v->ended||!v->ended()))begin(h,*v,d);
            else if(which==Forward&&v->session&&d&&!v->asking&&!v->pending.valid()&&v->inventory.issue.empty()&&!d->bus.empty()&&d->bound&&!d->attached&&!v->session->busy()&&(!v->ended||!v->ended())){
                UsbDevice chosen=*d;
                v->asking=true;
                bool agreed=moonUsbConfirm(h,chosen,v->peer,v->ended);
                v->asking=false;if(agreed&&(!v->ended||!v->ended())){v->action.clear();v->session->start(v->peer,chosen);}
            } else if(which==Stop&&v->session){v->action.clear();v->session->requestStop();}
            sync(h,*v);return TRUE;
        }}
    }catch(...){if(v){v->asking=false;v->action=tr(L"操作失败，请刷新设备",L"Operation failed. Refresh devices and try again.");setText(h,Status,v->action);}return TRUE;}
    return FALSE;
}
}
bool moonUsbConfirm(HWND owner,const UsbDevice& chosen,const std::wstring& peer,const std::function<bool()>& ended){
    std::wstring body=chosen.name+tr(L"（",L" (")+chosen.bus+tr(L"）\n\n",L")\n\n");
    if(!peer.empty()){
        body+=tr(L"目标：",L"Target: ")+peer+tr(L"\n\n转发期间，本机可能无法使用此设备。结束串流时自动停止转发。",L"\n\nYour PC may lose access to the device while forwarding. Forwarding stops when the stream ends.");
        return confirm(owner,tr(L"开始本次转发？",L"Start forwarding?"),body,tr(L"开始转发",L"Forward"),ended);
    }
    body+=chosen.bound?tr(L"取消系统USB/IP共享授权，设备将保持在本机。",L"Remove system USB/IP sharing permission. The device remains on this PC."):
        tr(L"此授权会持续保留，且能够访问本机USB/IP服务的机器也可能导入该设备。请仅在受信的网络中使用。",L"This permission persists. Other computers that can reach your USB/IP service may import the device. Use trusted networks only.");
    return confirm(owner,chosen.bound?tr(L"取消设备授权？",L"Revoke device authorization?"):tr(L"授权共享设备？",L"Authorize device sharing?"),body,chosen.bound?tr(L"取消授权",L"Revoke"):tr(L"授权设备",L"Authorize"),ended);
}
void moonUsbMenu(HWND owner,MoonUsbSession* s,const std::wstring& peer,std::function<bool()> ended){
    View v{s,peer,std::move(ended)};DialogTemplate tpl;
    DialogBoxIndirectParamW(GetModuleHandleW(nullptr),tpl.get(),owner,usbDlg,reinterpret_cast<LPARAM>(&v));
}
} // namespace mrg
