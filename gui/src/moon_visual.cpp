#include "head.h"
#include "moon_visual.h"
#include <d2d1.h>
#include <dwrite.h>
#include <wincodec.h>
#include <array>
#include <windowsx.h>

namespace mrg {
namespace {
using Microsoft::WRL::ComPtr;
using namespace D2D1;
D2D1_COLOR_F color(UiColor c,float a=1){return {c.r,c.g,c.b,a};}
COLORREF winColor(UiColor c){return RGB(lroundf(c.r*255),lroundf(c.g*255),lroundf(c.b*255));}
int px(float dip,UINT dpi){return static_cast<int>(lround(dip*dpi/96.0));}
float dip(int p,UINT dpi){return p*96.0f/dpi;}
UINT dpiFor(HWND w){auto n=GetDpiForWindow(w);return n?n:96;}
enum Face{Caption,Body,Title,NumFaces};
struct Art {
    ComPtr<ID2D1Factory> d2d;ComPtr<IWICImagingFactory> wic;ComPtr<IDWriteFactory> dw;
    std::array<ComPtr<IDWriteTextFormat>,NumFaces> type;ComPtr<IDWriteInlineObject> ellipsis;
    bool ensure(){
        if(d2d&&wic&&dw&&ellipsis)return true;
        if(!d2d&&FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED,d2d.GetAddressOf())))return false;
        if(!wic&&FAILED(CoCreateInstance(CLSID_WICImagingFactory,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(wic.GetAddressOf()))))return false;
        if(!dw&&FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED,__uuidof(IDWriteFactory),reinterpret_cast<IUnknown**>(dw.GetAddressOf()))))return false;
        constexpr float size[]={12,14,17};
        for(int i=0;i<NumFaces;++i)if(!type[i]){
            if(FAILED(dw->CreateTextFormat(localeEnglish()?L"Segoe UI":L"Microsoft YaHei UI",nullptr,i==Title?DWRITE_FONT_WEIGHT_SEMI_BOLD:DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,DWRITE_FONT_STRETCH_NORMAL,size[i],localeEnglish()?L"en-US":L"zh-CN",type[i].GetAddressOf())))return false;
            type[i]->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            type[i]->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        if(!ellipsis&&FAILED(dw->CreateEllipsisTrimmingSign(type[Body].Get(),ellipsis.GetAddressOf())))return false;
        return true;
    }
};
// WIC software target only for small pieces of chrome, never the video frame.
struct Raster {
    ComPtr<IWICBitmap> image;ComPtr<ID2D1RenderTarget> rt;ComPtr<ID2D1SolidColorBrush> brush;
    HBITMAP bmp{};void* bits{};int w{},h{};UINT dpi{};
    ~Raster(){reset();}
    void reset(){brush.Reset();rt.Reset();image.Reset();if(bmp)DeleteObject(bmp);bmp=nullptr;bits=nullptr;w=h=0;}
    bool prepare(Art& a,int width,int height,UINT d){
        if(!a.ensure()||width<=0||height<=0||width>8192||height>4096)return false;
        if(width==w&&height==h&&d==dpi&&bmp&&rt)return true;
        reset();
        if(FAILED(a.wic->CreateBitmap(width,height,GUID_WICPixelFormat32bppPBGRA,WICBitmapCacheOnLoad,&image)))return false;
        auto props=RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_SOFTWARE,PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM,D2D1_ALPHA_MODE_PREMULTIPLIED),float(d),float(d));
        if(FAILED(a.d2d->CreateWicBitmapRenderTarget(image.Get(),&props,&rt))||
            FAILED(rt->CreateSolidColorBrush(ColorF(ColorF::White),&brush)))return false;
        BITMAPINFO info{};info.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);info.bmiHeader.biWidth=width;info.bmiHeader.biHeight=-height;
        info.bmiHeader.biPlanes=1;info.bmiHeader.biBitCount=32;info.bmiHeader.biCompression=BI_RGB;
        bmp=CreateDIBSection(nullptr,&info,DIB_RGB_COLORS,&bits,nullptr,0);if(!bmp||!bits)return false;
        w=width;h=height;dpi=d;rt->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);return true;
    }
    void start(bool opaque=false){rt->BeginDraw();rt->Clear(opaque?color(pal::night):ColorF(0u,0.f));}
    bool finish(){if(FAILED(rt->EndDraw())){reset();return false;}return SUCCEEDED(image->CopyPixels(nullptr,w*4,w*h*4,static_cast<BYTE*>(bits)));}
    void round(float x,float y,float X,float Y,float r,UiColor fill,float a=1.f){
        brush->SetColor(color(fill,a));rt->FillRoundedRectangle(RoundedRect(RectF(x,y,X,Y),r,r),brush.Get());
    }
    void text(Art& a,const std::wstring& s,float x,float y,float X,float Y,Face face,UiColor c,
              DWRITE_TEXT_ALIGNMENT align=DWRITE_TEXT_ALIGNMENT_LEADING,bool wrap=false) {
        if(s.empty()||X<=x||Y<=y)return;
        ComPtr<IDWriteTextLayout> layout;
        if(FAILED(a.dw->CreateTextLayout(s.c_str(),static_cast<UINT32>(s.size()),a.type[face].Get(),X-x,Y-y,&layout)))return;
        if(wrap)layout->SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        else {DWRITE_TRIMMING trim{DWRITE_TRIMMING_GRANULARITY_CHARACTER};layout->SetTrimming(&trim,a.ellipsis.Get());}
        layout->SetTextAlignment(align);brush->SetColor(color(c));
        rt->DrawTextLayout(Point2F(x,y),layout.Get(),brush.Get(),D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }
};
LRESULT CALLBACK overlayProc(HWND w,UINT m,WPARAM a,LPARAM b){
    if(m==WM_NCHITTEST)return HTTRANSPARENT;
    if(m==WM_MOUSEACTIVATE)return MA_NOACTIVATE;
    if(m==WM_ERASEBKGND)return 1;
    return DefWindowProcW(w,m,a,b);
}
struct Layer {
    HWND wnd{};Raster img;bool dirty=true;std::wstring name;
    WNDPROC proc=overlayProc;void* context=nullptr;
    ~Layer(){close();}
    void close(){if(wnd&&IsWindow(wnd))DestroyWindow(wnd);wnd=nullptr;img.reset();dirty=true;}
    void hide(){if(wnd&&IsWindowVisible(wnd))ShowWindow(wnd,SW_HIDE);}
    bool window(HWND owner){
        if(wnd)return true;
        WNDCLASSW k{};k.hInstance=GetModuleHandleW(nullptr);
        k.lpszClassName=context?L"Mirrorage.MoonSessionMenu":L"Mirrorage.MoonOverlay";
        k.lpfnWndProc=proc;k.hCursor=LoadCursorW(nullptr,IDC_ARROW);
        if(!RegisterClassW(&k)&&GetLastError()!=ERROR_CLASS_ALREADY_EXISTS)return false;
        wnd=CreateWindowExW(WS_EX_LAYERED|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW|(context?0:WS_EX_TRANSPARENT),k.lpszClassName,name.c_str(),WS_POPUP,
            0,0,1,1,owner,nullptr,k.hInstance,context);return wnd!=nullptr;
    }
    template<class F> void display(Art& a,HWND owner,POINT at,int w,int h,UINT dpi,F paint){
        if(w<=0||h<=0){hide();return;}
        if(!window(owner))return;
        if(dirty||w!=img.w||h!=img.h||dpi!=img.dpi){
            if(!img.prepare(a,w,h,dpi)){hide();return;}
            img.start();paint(img,dip(w,dpi),dip(h,dpi));if(!img.finish()){hide();return;}
            auto dc=CreateCompatibleDC(nullptr);if(!dc){hide();return;}
            auto old=SelectObject(dc,img.bmp);SIZE sz{w,h};POINT zero{};BLENDFUNCTION blend{AC_SRC_OVER,0,255,AC_SRC_ALPHA};
            bool ok=UpdateLayeredWindow(wnd,nullptr,&at,&sz,dc,&zero,0,&blend,ULW_ALPHA)!=FALSE;
            SelectObject(dc,old);DeleteDC(dc);if(!ok){hide();return;}
            SetWindowTextW(wnd,name.c_str());dirty=false;
        }else{RECT r{};GetWindowRect(wnd,&r);if(r.left!=at.x||r.top!=at.y)SetWindowPos(wnd,nullptr,at.x,at.y,0,0,SWP_NOZORDER|SWP_NOACTIVATE|SWP_NOSIZE);}
        if(!IsWindowVisible(wnd))ShowWindow(wnd,SW_SHOWNOACTIVATE);
    }
};
}
struct MoonStreamVisual::Impl {
    Art a;Layer hud,note;Raster splash;std::wstring hudLine,msg;
    bool hasStats=false;
    // Text-sized backing only. The common case is one caption-high strip.
    bool sizeText(const std::wstring& str,Face face,int avail,UINT dpi,int inset,int vpad,int& w,int& h){
        if(!a.ensure()||str.empty())return false;
        float limit=std::max(1.f,dip(avail,dpi)-2*inset);
        ComPtr<IDWriteTextLayout> layout;
        if(FAILED(a.dw->CreateTextLayout(str.c_str(),static_cast<UINT32>(str.size()),a.type[face].Get(),limit,256,&layout)))return false;
        layout->SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        DWRITE_TEXT_METRICS m{};if(FAILED(layout->GetMetrics(&m)))return false;
        w=std::min(avail,px(ceilf(m.widthIncludingTrailingWhitespace)+2*inset+1,dpi));
        h=px(ceilf(m.height)+2*vpad,dpi);return w>0&&h>0;
    }
    void pose(HWND owner){
        if(!IsWindowVisible(owner)||IsIconic(owner)||GetForegroundWindow()!=owner){hud.hide();note.hide();return;}
        auto dpi=dpiFor(owner);RECT c{};GetClientRect(owner,&c);POINT origin{};ClientToScreen(owner,&origin);
        int margin=px(12,dpi),avail=c.right-2*margin,high=c.bottom-2*margin;
        if(avail<px(120,dpi)||high<px(48,dpi)){hud.hide();note.hide();return;}
        if(hasStats){
            int w{},h{};
            if(sizeText(hudLine,Caption,avail,dpi,7,3,w,h)&&h<=high){
                hud.display(a,owner,{origin.x+margin,origin.y+margin},w,h,dpi,[&](Raster& s,float W,float H){
                    s.round(0,0,W,H,4,pal::night,.77f);
                    s.text(a,hudLine,7,1,W-6,H-1,Caption,pal::txtPri,DWRITE_TEXT_ALIGNMENT_LEADING,true);
                });
            }else hud.hide();
        }
        if(msg.empty()){note.hide();return;}
        int w{},h{};
        if(!sizeText(msg,Body,std::min(avail,px(430,dpi)),dpi,12,7,w,h)||h>high){note.hide();return;}
        note.display(a,owner,{origin.x+(c.right-w)/2,origin.y+c.bottom-margin-h},w,h,dpi,[&](Raster& s,float W,float H){
            s.round(0,0,W,H,6,pal::ink,.93f);
            s.text(a,msg,12,3,W-11,H-3,Body,pal::txtPri,DWRITE_TEXT_ALIGNMENT_LEADING,true);
        });
    }
};
MoonStreamVisual::MoonStreamVisual():impl(std::make_unique<Impl>()){}
MoonStreamVisual::~MoonStreamVisual()=default;
void MoonStreamVisual::position(HWND w){impl->pose(w);}
void MoonStreamVisual::statsVisible(HWND w,bool show){
    if(!show){impl->hasStats=false;impl->hud.hide();}
    else impl->pose(w);
}
void MoonStreamVisual::firstFrame(){
    impl->splash.reset();if(!impl->hasStats&&impl->msg.empty())impl->a={};
}
void MoonStreamVisual::close(){impl->hud.close();impl->note.close();}
void MoonStreamVisual::notice(HWND w,const std::wstring& text){
    if(impl->msg==text)return;
    impl->msg=text;impl->note.name=text;impl->note.dirty=true;impl->pose(w);
}
void MoonStreamVisual::stats(HWND w,MoonStatsView v){
    std::wstring line;
    auto add=[&](std::wstring metric){if(!metric.empty()){if(!line.empty())line+=L"    ";line+=metric;}};
    if(v.width&&v.height)add(std::to_wstring(v.width)+L"×"+std::to_wstring(v.height));
    if(!v.fps.empty())add(v.fps+L" FPS");
    if(!v.latency.empty())add(L"RTT "+v.latency+L" ms");
    if(!v.bitrate.empty())add(v.bitrate+L" Mbps");
    if(!v.submit.empty())add(tr(L"解码 ",L"Decode ")+v.submit+L" ms");
    if(!v.target.empty())add(L"ABR "+v.target+L" Mbps");
    if(!impl->hasStats||line!=impl->hudLine){
        impl->hasStats=true;impl->hudLine=std::move(line);
        impl->hud.name=tr(L"串流统计 ",L"Streaming stats ")+impl->hudLine;impl->hud.dirty=true;
    }
    impl->pose(w);
}
void MoonStreamVisual::waiting(HWND owner,HDC target,const RECT& r,const std::wstring& source,bool connected){
    auto dcBrush=GetStockObject(DC_BRUSH);SetDCBrushColor(target,winColor(pal::night));FillRect(target,&r,(HBRUSH)dcBrush);
    auto d=dpiFor(owner);int w=std::min<int>(r.right,px(310,d)),h=std::min<int>(r.bottom,px(92,d));
    auto& s=impl->splash;auto& a=impl->a;
    if(!s.prepare(a,w,h,d))return;
    const float W=dip(w,d),mid=dip(h,d)/2;s.start(true);
    s.text(a,connected?tr(L"正在等待首帧",L"Waiting for video"):tr(L"正在连接主机",L"Connecting to host"),4,mid-23,W-4,mid+3,Title,pal::txtPri,DWRITE_TEXT_ALIGNMENT_CENTER);
    s.text(a,source.empty()?L"Sunshine":source,4,mid+5,W-4,mid+25,Caption,pal::txtSec,DWRITE_TEXT_ALIGNMENT_CENTER);
    if(!s.finish())return;
    auto dc=CreateCompatibleDC(target);if(dc){auto old=SelectObject(dc,s.bmp);BitBlt(target,(r.right-w)/2,(r.bottom-h)/2,w,h,dc,0,0,SRCCOPY);SelectObject(dc,old);DeleteDC(dc);}
}
void moonStyleStreamFrame(HWND w){
    BOOL dark=TRUE;DwmSetWindowAttribute(w,20,&dark,sizeof dark);
    auto cap=winColor(pal::night),text=winColor(pal::txtPri),edge=winColor(pal::line);
    DwmSetWindowAttribute(w,35,&cap,sizeof cap);DwmSetWindowAttribute(w,36,&text,sizeof text);DwmSetWindowAttribute(w,34,&edge,sizeof edge);
}

struct MoonSessionMenu::Impl {
    struct Row{MoonMenuAction action;std::wstring label;};
    Art a;Layer layer;
    HWND owner{};
    int placement=0,highlight=-1,firstRow=0,visibleRows=0;
    bool files=false,usb=false,quitAfter=false,shown=false,stats=false,enabled=false,dragging=false,dragMoved=false;
    bool edgeArmed=true,edgeTriggered=false;
    ULONGLONG closedAt{};
    float relativeX=1.f,relativeY=0.f;
    POINT press{},pressOrigin{},anchor{};
    std::vector<Row> rows;
    void command(MoonMenuAction id){if(owner)PostMessageW(owner,kMoonMenuAction,static_cast<WPARAM>(id),0);}
    static LRESULT CALLBACK proc(HWND w,UINT m,WPARAM wp,LPARAM lp){
        auto* s=reinterpret_cast<Impl*>(GetWindowLongPtrW(w,GWLP_USERDATA));
        if(m==WM_NCCREATE){s=static_cast<Impl*>(reinterpret_cast<CREATESTRUCTW*>(lp)->lpCreateParams);SetWindowLongPtrW(w,GWLP_USERDATA,reinterpret_cast<LONG_PTR>(s));}
        if(!s)return DefWindowProcW(w,m,wp,lp);
        if(m==WM_MOUSEACTIVATE)return MA_NOACTIVATE;
        if(m==WM_ERASEBKGND)return 1;
        if(m==WM_SETCURSOR){SetCursor(LoadCursorW(nullptr,IDC_ARROW));return TRUE;}
        if(m==WM_MOUSEMOVE){
            if(s->dragging){
                POINT cursor{};GetCursorPos(&cursor);
                int dx=cursor.x-s->press.x,dy=cursor.y-s->press.y;
                if(abs(dx)>GetSystemMetrics(SM_CXDRAG)||abs(dy)>GetSystemMetrics(SM_CYDRAG))s->dragMoved=true;
                if(s->dragMoved){
                    auto dpi=dpiFor(s->owner);auto box=s->bounds();
                    const LONG x=std::max<LONG>(1,box.right-box.left-px(44,dpi)),y=std::max<LONG>(1,box.bottom-box.top-px(24,dpi));
                    s->relativeX=std::clamp(float(s->pressOrigin.x+dx-box.left)/x,0.f,1.f);
                    s->relativeY=std::clamp(float(s->pressOrigin.y+dy-box.top)/y,0.f,1.f);
                    s->layout();
                }
            }else if(s->shown){
                TRACKMOUSEEVENT t{sizeof(t),TME_LEAVE,w,0};TrackMouseEvent(&t);
                auto i=s->row(GET_Y_LPARAM(lp));if(i!=s->highlight){s->highlight=i;s->layer.dirty=true;s->layout();}
            }
            return 0;
        }
        if(m==WM_MOUSELEAVE&&s->shown){
            s->highlight=-1;s->layer.dirty=true;s->layout();
            if(s->edgeTriggered)s->command(MoonMenuAction::Close);
            return 0;
        }
        if(m==WM_MOUSEWHEEL&&s->shown){
            s->firstRow=std::clamp(s->firstRow-(GET_WHEEL_DELTA_WPARAM(wp)>0?1:-1),0,
                std::max(0,int(s->rows.size())-s->visibleRows));
            s->highlight=-1;s->layer.dirty=true;s->layout();return 0;
        }
        if(m==WM_LBUTTONDOWN){
            if(!s->shown){s->dragging=true;s->dragMoved=false;GetCursorPos(&s->press);
                RECT r{};GetWindowRect(w,&r);s->pressOrigin={r.left,r.top};
                s->command(MoonMenuAction::SuspendPointer);SetCapture(w);}
            return 0;
        }
        if(m==WM_LBUTTONUP){
            if(s->dragging){s->dragging=false;if(GetCapture()==w)ReleaseCapture();
                if(s->dragMoved)s->remember();
                s->command(s->dragMoved?MoonMenuAction::ResumePointer:MoonMenuAction::Toggle);}
            else if(s->shown){int i=s->row(GET_Y_LPARAM(lp));if(i>=0)s->command(s->rows[size_t(i)].action);}
            return 0;
        }
        if(m==WM_CAPTURECHANGED&&s->dragging){s->dragging=false;s->command(MoonMenuAction::ResumePointer);return 0;}
        return DefWindowProcW(w,m,wp,lp);
    }
    RECT bounds() const {
        RECT r{};GetClientRect(owner,&r);POINT origin{};ClientToScreen(owner,&origin);
        int margin=px(10,dpiFor(owner));return {origin.x+margin,origin.y+margin,origin.x+r.right-margin,origin.y+r.bottom-margin};
    }
    void restore(){
        if(placement!=1)return;
        try {
            std::ifstream in(appdir()/L"moon-menu-position");int x{},y{};
            if((in>>x>>y)&&x>=0&&x<=10000&&y>=0&&y<=10000){relativeX=float(x)/10000.f;relativeY=float(y)/10000.f;}
        }catch(...){}
    }
    void remember(){
        // Save only after an explicit drag. This is local device UI state, not a host profile.
        try {
            auto path=appdir()/L"moon-menu-position";
            auto tmp=path;tmp+=L".tmp";
            {std::ofstream out(tmp,std::ios::trunc);out<<lround(relativeX*10000.f)<<' '<<lround(relativeY*10000.f);
             out.close();if(!out){DeleteFileW(tmp.c_str());return;}}
            if(!MoveFileExW(tmp.c_str(),path.c_str(),MOVEFILE_REPLACE_EXISTING))DeleteFileW(tmp.c_str());
        }catch(...){}
    }
    void buildRows(){
        rows={{MoonMenuAction::Stats,stats?tr(L"隐藏性能统计",L"Hide statistics"):tr(L"显示性能统计",L"Show statistics")},
              {MoonMenuAction::Minimize,tr(L"最小化",L"Minimize")}};
        if(usb)rows.push_back({MoonMenuAction::Usb,tr(L"本机 USB 转发",L"USB forwarding")});
        if(files)rows.push_back({MoonMenuAction::SendFiles,tr(L"发送选定文件",L"Send files")});
        if(!quitAfter)rows.push_back({MoonMenuAction::Disconnect,tr(L"断开连接",L"Disconnect")});
        rows.push_back({MoonMenuAction::QuitApp,tr(L"断开并退出主机应用",L"Quit host app")});
    }
    int row(int y)const{int index=int((dip(y,dpiFor(owner))-4)/32);
        return y>=px(4,dpiFor(owner))&&index>=0&&index<visibleRows&&size_t(firstRow+index)<rows.size()?firstRow+index:-1;}
    void layout(){
        if(!owner||!enabled||!placement||(!shown&&placement!=1)){layer.hide();return;}
        const auto dpi=dpiFor(owner);const auto r=bounds();
        const int avail=static_cast<int>(r.right-r.left),high=static_cast<int>(r.bottom-r.top);
        int count=shown?std::min(int(rows.size()),std::max(0,int((dip(high,dpi)-8)/32))):0;
        if(count!=visibleRows){visibleRows=count;layer.dirty=true;}
        firstRow=std::clamp(firstRow,0,std::max(0,int(rows.size())-visibleRows));
        if(shown&&!visibleRows){layer.hide();return;}
        int w=shown?px(190,dpi):px(44,dpi),h=shown?px(float(visibleRows*32+8),dpi):px(24,dpi);
        if(avail<px(140,dpi)||high<h){layer.hide();return;}w=std::min(w,avail);
        POINT at{r.left,r.top};
        // Floating button defaults to top-right and preserves its relative position while dragging/resizing.
        if(placement==1){
            auto bx=r.left+long(lround(relativeX*std::max(0,avail-px(44,dpi))));
            auto by=r.top+long(lround(relativeY*std::max(0,high-px(24,dpi))));
            at.x=shown?std::clamp(bx+px(44,dpi)-w,r.left,r.right-w):bx;
            at.y=shown?std::clamp(by+px(29,dpi),r.top,r.bottom-h):by;
        }else if(placement==2)at.x=edgeTriggered?std::clamp(anchor.x-w/2,r.left,r.right-w):r.left+(avail-w)/2;
        else {at.x=placement==3?r.right-w:r.left;at.y=edgeTriggered?std::clamp(anchor.y-h/2,r.top,r.bottom-h):r.top+(high-h)/2;}
        layer.display(a,owner,at,w,h,dpi,[&](Raster& s,float W,float H){
            if(!shown){
                s.round(0,0,W,H,5,pal::night,.84f);
                s.text(a,tr(L"菜单",L"Menu"),0,0,W,H,Caption,pal::txtPri,DWRITE_TEXT_ALIGNMENT_CENTER);return;
            }
            s.round(0,0,W,H,8,pal::ink,.98f);
            for(int i=0;i<visibleRows;++i){float y=4+32.f*i;
                if(firstRow+i==highlight)s.round(4,y,W-4,y+32,5,pal::elev);
                s.text(a,rows[size_t(firstRow+i)].label,13,y,W-10,y+32,Body,pal::txtPri);
            }
            if(visibleRows<int(rows.size())){
                float length=H-12,top=6+length*firstRow/rows.size(),bottom=top+length*visibleRows/rows.size();
                s.round(W-4,top,W-2,bottom,1,pal::rim);
            }
        });
    }
};
MoonSessionMenu::MoonSessionMenu(int placement,bool files,bool usb,bool quitAfter):impl(std::make_unique<Impl>()){
    impl->placement=std::clamp(placement,0,4);impl->files=files;impl->usb=usb;impl->quitAfter=quitAfter;
    impl->layer.context=impl.get();impl->layer.proc=Impl::proc;impl->layer.name=tr(L"串流菜单",L"Streaming menu");
    impl->restore();
}
MoonSessionMenu::~MoonSessionMenu()=default;
void MoonSessionMenu::close(){auto& m=*impl;m.enabled=false;m.shown=false;m.dragging=false;m.layer.close();}
bool MoonSessionMenu::open()const{return impl->shown;}
bool MoonSessionMenu::setOpen(HWND owner,bool open){
    auto& m=*impl;if(open&&(!m.placement||!m.enabled))return false;
    m.owner=owner;m.shown=open;m.highlight=-1;m.firstRow=0;m.closedAt=GetTickCount64();m.edgeArmed=false;m.layer.dirty=true;
    if(!open)m.edgeTriggered=false;
    m.buildRows();m.layout();if(open&&!IsWindowVisible(m.layer.wnd)){m.shown=false;return false;}return true;
}
void MoonSessionMenu::tick(HWND owner,bool enabled,bool stats){
    auto& m=*impl;m.owner=owner;
    enabled=enabled&&m.placement&&GetForegroundWindow()==owner&&!IsIconic(owner)&&IsWindowVisible(owner);
    if(!enabled){
        if(m.enabled&&(m.shown||m.dragging)){m.shown=false;m.dragging=false;m.command(MoonMenuAction::Close);}
        m.enabled=false;m.layer.hide();return;
    }
    m.enabled=true;
    if(stats!=m.stats){m.stats=stats;m.buildRows();m.layer.dirty=true;}
    m.layout();
}
bool MoonSessionMenu::pointer(HWND owner,UINT msg,WPARAM wp,LPARAM lp){
    auto& m=*impl;
    if(!m.enabled||!m.placement)return false;
    if(m.shown){
        if(msg==WM_LBUTTONDOWN||msg==WM_RBUTTONDOWN||msg==WM_MBUTTONDOWN||msg==WM_XBUTTONDOWN||msg==WM_POINTERDOWN){
            m.command(MoonMenuAction::Close);return true;
        }
        return false;
    }
    if(m.placement==1||msg!=WM_MOUSEMOVE||wp&(MK_LBUTTON|MK_RBUTTON|MK_MBUTTON|MK_XBUTTON1|MK_XBUTTON2))return false;
    RECT r{};GetClientRect(owner,&r);
    int x=GET_X_LPARAM(lp),y=GET_Y_LPARAM(lp),g=px(5,dpiFor(owner));
    bool inside=x>=0&&y>=0&&x<r.right&&y<r.bottom;
    bool atEdge=inside&&(m.placement==2?y<g:m.placement==3?x>=r.right-g:x<g);
    if(!atEdge)m.edgeArmed=true;
    if(m.edgeArmed&&atEdge&&GetTickCount64()-m.closedAt>500){
        m.edgeArmed=false;m.edgeTriggered=true;m.anchor={x,y};ClientToScreen(owner,&m.anchor);
        m.command(MoonMenuAction::Toggle);return true;
    }
    return false;
}
bool MoonSessionMenu::key(HWND,UINT msg,WPARAM key,LPARAM lp){
    auto& m=*impl;
    if(!m.enabled||!m.placement)return false;
    if(msg!=WM_KEYDOWN&&msg!=WM_SYSKEYDOWN)return false;
    if(key=='O'&&(GetKeyState(VK_CONTROL)&0x8000)&&(GetKeyState(VK_SHIFT)&0x8000)&&(GetKeyState(VK_MENU)&0x8000)){
        if(!(lp&(1L<<30))){m.edgeTriggered=false;m.command(MoonMenuAction::Toggle);}return true;
    }
    if(!m.shown)return false;
    if(key==VK_ESCAPE){m.command(MoonMenuAction::Close);return true;}
    if(key==VK_UP||key==VK_DOWN||key==VK_TAB){
        if(!m.rows.empty()){
            int n=int(m.rows.size()),step=key==VK_UP|| (key==VK_TAB&&(GetKeyState(VK_SHIFT)&0x8000))?-1:1;
            m.highlight=m.highlight<0?(step>0?0:n-1):(m.highlight+step+n)%n;
            m.firstRow=std::clamp(m.firstRow,std::max(0,m.highlight-m.visibleRows+1),m.highlight);
            m.layer.dirty=true;m.layout();
        }
        return true;
    }
    if(key==VK_RETURN&&m.highlight>=0)m.command(m.rows[size_t(m.highlight)].action);
    return true;
}
}
