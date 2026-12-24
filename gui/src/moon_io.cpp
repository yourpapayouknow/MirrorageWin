#include "head.h"
#include "moon_io.h"
#include <windowsx.h>
#include <xaudio2.h>
#include <xinput.h>
#include <mmreg.h>
#include <ks.h>
#include <ksmedia.h>
#include <array>
#include "moon_ptp.h"
#include "moon_ds5.h"
#include "moon_pointer.h"
#include "moon_diag.h"
extern "C" {
#include <opus_multistream.h>
}
namespace mrg {
namespace {
std::atomic<uint64_t> audioPackets{}, audioFrames{}, inputEvents{};
std::atomic<unsigned> activeXinput{};
int opt(const MoonOpts& m, const wchar_t* key, int fallback) {
    auto it=m.advanced.find(key);
    if(it==m.advanced.end()) return fallback;
    if(it->second==L"true") return 1;
    if(it->second==L"false") return 0;
    try {return std::stoi(it->second);}catch(...){ return fallback;}
}
constexpr unsigned queueSlots=16;
struct Audio {
    Microsoft::WRL::ComPtr<IXAudio2> engine;
    IXAudio2MasteringVoice* master=nullptr;
    IXAudio2SourceVoice* voice=nullptr;
    OpusMSDecoder* opus=nullptr;
    unsigned channels=0, samples=0, next=0;
    std::array<std::vector<int16_t>,queueSlots> slots;
    std::vector<int16_t> scratch;
    std::atomic<bool> started{false};
    std::mutex mutex;
    float volume=1;
    bool muteFocus=false, focused=false;
    bool coInit=false;
} audio;
void audioCleanup() {
    std::lock_guard<std::mutex> l(audio.mutex);
    audio.started=false;
    if(audio.voice) {audio.voice->DestroyVoice(); audio.voice=nullptr;}
    if(audio.master) {audio.master->DestroyVoice(); audio.master=nullptr;}
    audio.engine.Reset();
    if(audio.opus) {opus_multistream_decoder_destroy(audio.opus); audio.opus=nullptr;}
    for(auto& slot:audio.slots) slot.clear();
    audio.scratch.clear();
    audio.next=0;
    if(audio.coInit) {CoUninitialize(); audio.coInit=false;}
}
int audioInit(int, const POPUS_MULTISTREAM_CONFIGURATION c, void*, int) {
    if(!c || c->channelCount<1 || c->channelCount>12 || c->samplesPerFrame<=0 || c->sampleRate!=48000) return -1;
    auto co=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
    audio.coInit=SUCCEEDED(co);
    if(FAILED(co) && co!=RPC_E_CHANGED_MODE) return -1;
    int err=OPUS_OK;
    audio.opus=opus_multistream_decoder_create(c->sampleRate,c->channelCount,c->streams,c->coupledStreams,c->mapping,&err);
    if(!audio.opus || err!=OPUS_OK) {audioCleanup(); return -1;}
    auto hr=XAudio2Create(audio.engine.GetAddressOf(),0,XAUDIO2_DEFAULT_PROCESSOR);
    if(FAILED(hr)) {audioCleanup(); return -1;}
    hr=audio.engine->CreateMasteringVoice(&audio.master);
    if(FAILED(hr)) {audioCleanup(); return -1;}
    WAVEFORMATEXTENSIBLE wf{};
    wf.Format.wFormatTag=WAVE_FORMAT_EXTENSIBLE;
    wf.Format.nChannels=static_cast<WORD>(c->channelCount);
    wf.Format.nSamplesPerSec=static_cast<DWORD>(c->sampleRate);
    wf.Format.wBitsPerSample=16;
    wf.Format.nBlockAlign=static_cast<WORD>(wf.Format.nChannels*2);
    wf.Format.nAvgBytesPerSec=wf.Format.nSamplesPerSec*wf.Format.nBlockAlign;
    wf.Format.cbSize=22;
    wf.Samples.wValidBitsPerSample=16;
    switch(c->channelCount) {
    case 1: wf.dwChannelMask=SPEAKER_FRONT_CENTER; break;
    case 2: wf.dwChannelMask=KSAUDIO_SPEAKER_STEREO; break;
    case 6: wf.dwChannelMask=KSAUDIO_SPEAKER_5POINT1; break;
    case 8: wf.dwChannelMask=KSAUDIO_SPEAKER_7POINT1_SURROUND; break;
    case 12: wf.dwChannelMask=KSAUDIO_SPEAKER_7POINT1_SURROUND | SPEAKER_TOP_FRONT_LEFT | SPEAKER_TOP_FRONT_RIGHT | SPEAKER_TOP_BACK_LEFT | SPEAKER_TOP_BACK_RIGHT; break;
    default: audioCleanup(); return -1;
    }
    // WAVE_FORMAT_EXTENSIBLE PCM subformat (avoid optional ksuser import).
    wf.SubFormat={0x00000001,0x0000,0x0010,{0x80,0x00,0x00,0xaa,0x00,0x38,0x9b,0x71}};
    hr=audio.engine->CreateSourceVoice(&audio.voice,&wf.Format,0,1.0f);
    if(FAILED(hr)){audioCleanup();return -1;}
    audio.channels=static_cast<unsigned>(c->channelCount);
    audio.samples=static_cast<unsigned>(c->samplesPerFrame);
    try {
        for(auto& slot:audio.slots) slot.resize(audio.channels*audio.samples);
        audio.scratch.resize(audio.channels*audio.samples);
    }catch(...){audioCleanup();return -1;}
    audio.voice->SetVolume(audio.muteFocus && !audio.focused ? 0.0f : audio.volume);
    return 0;
}
void audioStart(){ std::lock_guard<std::mutex> l(audio.mutex); if(audio.voice && SUCCEEDED(audio.voice->Start())) audio.started=true;}
void audioStop(){std::lock_guard<std::mutex> l(audio.mutex); audio.started=false; if(audio.voice){audio.voice->Stop();audio.voice->FlushSourceBuffers();}}
void audioDecode(char* data,int len){
    std::lock_guard<std::mutex> l(audio.mutex);
    if(!audio.started || !audio.voice || !audio.opus) return;
    XAUDIO2_VOICE_STATE state{};
    audio.voice->GetState(&state,XAUDIO2_VOICE_NOSAMPLESPLAYED);
    const bool full=state.BuffersQueued>=queueSlots;
    auto& slot=full?audio.scratch:audio.slots[audio.next];
    int frames=opus_multistream_decode(audio.opus,reinterpret_cast<const unsigned char*>(data),len,slot.data(),static_cast<int>(audio.samples),0);
    if(frames<=0) return;
    if(data && len>0) ++audioPackets;
    if(full) return; // discard this PCM output but preserve the Opus decoder state
    XAUDIO2_BUFFER b{};
    b.pAudioData=reinterpret_cast<const BYTE*>(slot.data());
    b.AudioBytes=static_cast<UINT32>(frames*audio.channels*sizeof(int16_t));
    if(SUCCEEDED(audio.voice->SubmitSourceBuffer(&b))) {audioFrames+=static_cast<uint64_t>(frames);audio.next=(audio.next+1)%queueSlots;}
}
struct Input {
    std::array<bool,256> keys{},keyExt{},hookHeld{},localKey{};
    unsigned buttons=0;
    int mouseMode=0,lastAbsolute=2,captureMode=0,quitCombo=0;
    int lock=0;
    bool fullscreen=false,stretch=true,nativeDs5=false,hasPreviousPoint=false;
    POINT previousPoint{};
    // MOUSE_MOVE_ABSOLUTE raw reports (for example pen or RDP-backed mice)
    // have their own 0..65535 coordinate space, not relative mickeys.
    HANDLE lastAbsoluteDevice=nullptr;POINT lastAbsolutePixel{};bool haveAbsoluteRaw=false;
    pointer::QuitChord quit;
    bool localMenu=false,menuRelease=false;
    HCURSOR cursor=nullptr;bool cursorVisible=true;
    bool reverse=false,swapButtons=false,swapWinAlt=false,swapFace=false,background=false,multi=true;
    int deadzone=0;
    bool active=false,raw=false,absoluteTouch=true,gamepadMouse=true,clipped=false,nativeTouchpad=false;
    HWND owner=nullptr;HHOOK hook=nullptr;
    std::map<UINT32,POINT> touches;UINT32 fallbackTouch=0;
    unsigned touchButtons=0,ptpButtons=0;ULONGLONG nextPadProbe=0;
    std::array<unsigned,8> padButtons{};
    std::array<ULONGLONG,8> startHeld{},quitHeld{};
    std::array<bool,8> padMouse{};
    std::array<int,8> lastFlags{};
    unsigned short gamepads=0;
    std::array<DWORD,8> packet{};
    std::array<bool,8> padSent{};
} input;
ptp::WindowsPtp precisionPad;
ds5::RawGamepads dualSense;
// Receive-thread callback owns no HWND/GDI resources. Only keep the latest
// bitmap/visibility until the window's existing 16ms timer consumes it.
struct CursorUpdate {bool dirty=false,visible=true;int w=0,h=0,hotX=0,hotY=0;std::vector<BYTE> pixels;};
std::mutex cursorLock; CursorUpdate queuedCursor;
HCURSOR makeCursor(const CursorUpdate& info){
    BITMAPINFO bi{};bi.bmiHeader.biSize=sizeof(BITMAPINFOHEADER);
    bi.bmiHeader.biWidth=info.w;bi.bmiHeader.biHeight=-info.h;bi.bmiHeader.biPlanes=1;
    bi.bmiHeader.biBitCount=32;bi.bmiHeader.biCompression=BI_RGB;
    void* bits=nullptr;HBITMAP color=CreateDIBSection(nullptr,&bi,DIB_RGB_COLORS,&bits,nullptr,0);
    if(!color)return nullptr;
    std::memcpy(bits,info.pixels.data(),info.pixels.size());
    std::vector<BYTE> maskBits(((info.w+15)/16)*2*info.h,0);
    HBITMAP mask=CreateBitmap(info.w,info.h,1,1,maskBits.data());
    ICONINFO ii{};ii.xHotspot=info.hotX;ii.yHotspot=info.hotY;ii.hbmColor=color;ii.hbmMask=mask;
    HCURSOR cursor=mask?static_cast<HCURSOR>(CreateIconIndirect(&ii)):nullptr;
    if(mask)DeleteObject(mask);DeleteObject(color);return cursor;
}
HCURSOR localCursor(){return input.mouseMode==2&&input.cursorVisible?(input.cursor?input.cursor:LoadCursorW(nullptr,IDC_ARROW)):nullptr;}
void updateCursor(HWND h){
    CursorUpdate pending;{std::lock_guard<std::mutex> guard(cursorLock);if(!queuedCursor.dirty)return;
        std::swap(pending,queuedCursor);}
    if(input.mouseMode!=2)return;
    HCURSOR old=nullptr;
    if(!pending.pixels.empty()){if(auto next=makeCursor(pending)){old=input.cursor;input.cursor=next;}}
    input.cursorVisible=pending.visible;
    POINT p{};if(input.active&&!input.localMenu&&GetCursorPos(&p)&&WindowFromPoint(p)==h){
        ScreenToClient(h,&p);RECT r{};GetClientRect(h,&r);if(PtInRect(&r,p))SetCursor(localCursor());}
    if(old){if(GetCursor()==old)SetCursor(LoadCursorW(nullptr,IDC_ARROW));DestroyCursor(old);}
}
void counted(int result){if(result==0) ++inputEvents;}
char modifiers(){char v=0; if(input.keys[VK_LSHIFT]||input.keys[VK_RSHIFT])v|=MODIFIER_SHIFT;if(input.keys[VK_LCONTROL]||input.keys[VK_RCONTROL])v|=MODIFIER_CTRL;if(input.keys[VK_LMENU]||input.keys[VK_RMENU])v|=MODIFIER_ALT;if(input.keys[VK_LWIN]||input.keys[VK_RWIN])v|=MODIFIER_META;return v;}
bool extended(unsigned vk){return vk==VK_RCONTROL||vk==VK_RMENU||vk==VK_INSERT||vk==VK_DELETE||vk==VK_HOME||vk==VK_END||vk==VK_PRIOR||vk==VK_NEXT||vk==VK_LEFT||vk==VK_RIGHT||vk==VK_UP||vk==VK_DOWN||vk==VK_DIVIDE||vk==VK_NUMLOCK||vk==VK_LWIN||vk==VK_RWIN||vk==VK_APPS;}
void keySend(unsigned vk,bool down,bool ext){
    input.keys[vk]=down;input.keyExt[vk]=ext;
    counted(LiSendKeyboardEvent(static_cast<short>(0x8000|vk),down?KEY_ACTION_DOWN:KEY_ACTION_UP,static_cast<char>(modifiers()|(ext?MODIFIER_EXTENDED:0))));
}
unsigned keyCode(WPARAM w, LPARAM l) {
    unsigned vk=static_cast<unsigned>(w);
    if(vk==VK_SHIFT) vk=MapVirtualKeyW((static_cast<UINT>(l)>>16)&0xff,MAPVK_VSC_TO_VK_EX);
    else if(vk==VK_CONTROL)vk=(l&(1l<<24))?VK_RCONTROL:VK_LCONTROL;
    else if(vk==VK_MENU)vk=(l&(1l<<24))?VK_RMENU:VK_LMENU;
    if(input.swapWinAlt) {
        if(vk==VK_LWIN)vk=VK_LMENU;
        else if(vk==VK_RWIN)vk=VK_RMENU;
        else if(vk==VK_LMENU)vk=VK_LWIN;
        else if(vk==VK_RMENU)vk=VK_RWIN;
    }
    return vk;
}
void clip(HWND h){
    if(input.lock==1 || (input.lock==0 && input.mouseMode!=0 && !input.fullscreen)) return;
    RECT r{};GetClientRect(h,&r);
    POINT a={r.left,r.top}, b={r.right,r.bottom};
    ClientToScreen(h,&a);ClientToScreen(h,&b);
    RECT screen={a.x,a.y,b.x,b.y};input.clipped=ClipCursor(&screen)!=FALSE;
}
void pos(HWND h,int x,int y,int w,int height){
    RECT r{};GetClientRect(h,&r);int rw=r.right-r.left,rh=r.bottom-r.top;
    if(rw<=0||rh<=0||w<=0||height<=0)return;
    const auto region=pointer::videoRegion(rw,rh,w,height,input.stretch);
    int vw=region.width,vh=region.height;
    int px=std::clamp(x-region.x,0,vw-1), py=std::clamp(y-region.y,0,vh-1);
    counted(LiSendMousePositionEvent(static_cast<short>(px*32700ll/std::max(1,vw-1)),static_cast<short>(py*32700ll/std::max(1,vh-1)),32701,32701));
}
unsigned allButtons(){
    unsigned mask=input.buttons|input.touchButtons|input.ptpButtons;
    for(auto b:input.padButtons)mask|=b;
    return mask;
}
void changeButtons(unsigned before){
    unsigned after=allButtons();
    for(int i=1;i<=5;++i){
        unsigned b=1u<<i;
        if((before&b)!=(after&b))counted(LiSendMouseButtonEvent(after&b?BUTTON_ACTION_PRESS:BUTTON_ACTION_RELEASE,i));
    }
}
void releaseTouch(){
    if(!input.touches.empty()&&input.absoluteTouch&&(LiGetHostFeatureFlags()&LI_FF_PEN_TOUCH_EVENTS))
        counted(LiSendTouchEvent(LI_TOUCH_EVENT_CANCEL_ALL,0,0,0,0,0,0,LI_ROT_UNKNOWN));
    input.touches.clear();input.fallbackTouch=0;
    auto prior=allButtons();input.touchButtons=0;changeButtons(prior);
}
bool promotedTouch(){
    return (static_cast<ULONG_PTR>(GetMessageExtraInfo())&0xffffff80u)==0xff515780u;
}
bool touchMessage(HWND h,UINT msg,WPARAM wp,int width,int height){
    UINT32 id=GET_POINTERID_WPARAM(wp);
    POINTER_INPUT_TYPE type{};
    if((!GetPointerType(id,&type)||type!=PT_TOUCH)&&input.touches.find(id)==input.touches.end())return false;
    if(!input.active)return true;
    POINTER_TOUCH_INFO t{};
    if(msg==WM_POINTERCAPTURECHANGED||!GetPointerTouchInfo(id,&t)){
        if(input.touches.erase(id)&&input.absoluteTouch&&(LiGetHostFeatureFlags()&LI_FF_PEN_TOUCH_EVENTS))
            counted(LiSendTouchEvent(LI_TOUCH_EVENT_CANCEL,id,0,0,0,0,0,LI_ROT_UNKNOWN));
        if(input.fallbackTouch==id){auto old=allButtons();input.touchButtons=0;input.fallbackTouch=0;changeButtons(old);}
        return true;
    }
    POINT p=t.pointerInfo.ptPixelLocation;ScreenToClient(h,&p);
    bool down=msg==WM_POINTERDOWN,up=msg==WM_POINTERUP||(t.pointerInfo.pointerFlags&POINTER_FLAG_CANCELED)!=0;
    auto old=input.touches.find(id);
    bool had=old!=input.touches.end();
    POINT previous=had?old->second:p;
    if(!down&&!had)return true;
    if(down)SetFocus(h);
    if(up)input.touches.erase(id);else input.touches[id]=p;
    if(input.absoluteTouch&&(LiGetHostFeatureFlags()&LI_FF_PEN_TOUCH_EVENTS)){
        RECT r{};GetClientRect(h,&r);
        if(width<=0||height<=0||r.right<=0||r.bottom<=0)return true;
        const auto region=pointer::videoRegion(r.right,r.bottom,width,height,input.stretch);
        const double vw=region.width,vh=region.height;
        float x=static_cast<float>(std::clamp((p.x-region.x)/vw,0.0,1.0));
        float y=static_cast<float>(std::clamp((p.y-region.y)/vh,0.0,1.0));
        float pressure=t.touchMask&TOUCH_MASK_PRESSURE?std::clamp(t.pressure/1024.0f,0.0f,1.0f):0;
        float major=0,minor=0;
        if(t.touchMask&TOUCH_MASK_CONTACTAREA){
            float contactW=static_cast<float>((t.rcContact.right-t.rcContact.left)/vw);
            float contactH=static_cast<float>((t.rcContact.bottom-t.rcContact.top)/vh);
            major=std::clamp(std::max(contactW,contactH),0.0f,1.0f);minor=std::clamp(std::min(contactW,contactH),0.0f,1.0f);
        }
        uint16_t rot=t.touchMask&TOUCH_MASK_ORIENTATION?static_cast<uint16_t>(t.orientation%360):LI_ROT_UNKNOWN;
        uint8_t evt=t.pointerInfo.pointerFlags&POINTER_FLAG_CANCELED?LI_TOUCH_EVENT_CANCEL:down?LI_TOUCH_EVENT_DOWN:up?LI_TOUCH_EVENT_UP:LI_TOUCH_EVENT_MOVE;
        counted(LiSendTouchEvent(evt,id,x,y,pressure,major,minor,rot));return true;
    }
    // Touch fallback is a single primary mouse drag, never advertised as PTP.
    if(down&&!input.fallbackTouch){
        input.fallbackTouch=id;
        if(input.absoluteTouch)pos(h,p.x,p.y,width,height);
        auto before=allButtons();input.touchButtons=1u<<(input.swapButtons?BUTTON_RIGHT:BUTTON_LEFT);changeButtons(before);
    }else if(input.fallbackTouch==id){
        if(input.absoluteTouch)pos(h,p.x,p.y,width,height);
        else if(!up)counted(LiSendMouseMoveEvent(static_cast<short>(std::clamp(p.x-previous.x,-32768L,32767L)),static_cast<short>(std::clamp(p.y-previous.y,-32768L,32767L))));
        if(up){auto before=allButtons();input.touchButtons=0;input.fallbackTouch=0;changeButtons(before);}
    }
    return true;
}
LRESULT CALLBACK captureSystemKeys(int code,WPARAM msg,LPARAM ptr){
    if(code<0||!input.active||GetForegroundWindow()!=input.owner)return CallNextHookEx(input.hook,code,msg,ptr);
    auto* k=reinterpret_cast<const KBDLLHOOKSTRUCT*>(ptr);
    if(!k||k->vkCode>=256||(k->flags&LLKHF_INJECTED))return CallNextHookEx(input.hook,code,msg,ptr);
    const bool down=msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN;
    const unsigned vk=k->vkCode;
    bool alt=(k->flags&LLKHF_ALTDOWN)!=0;
    bool ctrl=(GetAsyncKeyState(VK_CONTROL)&0x8000)!=0;
    bool win=input.hookHeld[VK_LWIN]||input.hookHeld[VK_RWIN]||(GetAsyncKeyState(VK_LWIN)&0x8000)||(GetAsyncKeyState(VK_RWIN)&0x8000);
    const bool modifier=vk==VK_LWIN||vk==VK_RWIN;
    const bool combo=(alt&&(vk==VK_TAB||vk==VK_ESCAPE||vk==VK_F4||vk==VK_SPACE))||(ctrl&&vk==VK_ESCAPE)||(win&&vk!=VK_LCONTROL&&vk!=VK_RCONTROL&&vk!=VK_LMENU&&vk!=VK_RMENU&&vk!=VK_LSHIFT&&vk!=VK_RSHIFT);
    // Never grab the application's local escape or file-send hotkeys.
    if(((vk=='Q'||vk=='F'||vk=='U'||vk=='O'||vk=='M'||vk=='C')&&alt&&ctrl&&(GetAsyncKeyState(VK_SHIFT)&0x8000))||
       (vk==VK_ESCAPE&&(GetAsyncKeyState(VK_SHIFT)&0x8000)))return CallNextHookEx(input.hook,code,msg,ptr);
    if(!modifier&&!combo&&!input.hookHeld[vk])return CallNextHookEx(input.hook,code,msg,ptr);
    unsigned mapped=keyCode(vk,(k->flags&LLKHF_EXTENDED)?(1L<<24):0);
    if(!mapped||mapped>=256)return CallNextHookEx(input.hook,code,msg,ptr);
    input.hookHeld[vk]=down;keySend(mapped,down,(k->flags&LLKHF_EXTENDED)!=0);
    return 1;
}
void unhook(){
    if(input.hook){UnhookWindowsHookEx(input.hook);input.hook=nullptr;}
    input.hookHeld.fill(false);
}
void forgetController(unsigned i) {
    auto old=allButtons();input.padButtons[i]=0;changeButtons(old);
    input.padSent[i]=false;input.padMouse[i]=false;input.startHeld[i]=input.quitHeld[i]=0;input.lastFlags[i]=0;
}
void padRelease() {
    dualSense.stop();
    const unsigned physical=activeXinput.exchange(0);
    for(unsigned i=0;i<XUSER_MAX_COUNT;++i){
        if(input.gamepads&(1<<i)){
            input.gamepads=static_cast<unsigned short>(input.gamepads&~(1<<i));
            counted(LiSendMultiControllerEvent(static_cast<short>(i),input.gamepads,0,0,0,0,0,0,0));
        }
        if(physical&(1u<<i)){XINPUT_VIBRATION v{};XInputSetState(i,&v);}
    }
    input.padSent.fill(false);
    auto old=allButtons();input.padButtons.fill(0);changeButtons(old);
    input.padMouse.fill(false);input.startHeld.fill(0);input.quitHeld.fill(0);input.lastFlags.fill(0);
}
void releaseLocal() {
    input.quit={};input.localKey.fill(false);input.hasPreviousPoint=false;input.haveAbsoluteRaw=false;
    precisionPad.stop();
    for(unsigned vk=0;vk<input.keys.size();++vk)if(input.keys[vk]) keySend(vk,false,input.keyExt[vk]);
    releaseTouch();auto old=allButtons();input.buttons=0;changeButtons(old);
    input.buttons=0;if(input.clipped){ClipCursor(nullptr);input.clipped=false;}
    if(GetCapture()==input.owner)ReleaseCapture();
}
void focus(HWND h,bool active) {
    if(input.active==active)return;
    input.active=active;input.owner=h;
    {std::lock_guard<std::mutex> l(audio.mutex);audio.focused=active;if(audio.voice && audio.muteFocus)audio.voice->SetVolume(active?audio.volume:0.0f);}
    if(active) {
        if(input.captureMode&&!input.hook){HMODULE module=nullptr;GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,reinterpret_cast<LPCWSTR>(captureSystemKeys),&module);input.hook=SetWindowsHookExW(WH_KEYBOARD_LL,captureSystemKeys,module,0);}
        if(input.mouseMode==0&&!input.raw){RAWINPUTDEVICE d{1,2,0,h};input.raw=RegisterRawInputDevices(&d,1,sizeof(d))!=FALSE;}
        clip(h);
    }else{
        unhook();releaseLocal();
        if(!input.background)padRelease();
    }
}
}
void moonConfigureAudio(AUDIO_RENDERER_CALLBACKS& cb,const MoonOpts& m){
    audioPackets=0;audioFrames=0;
    audio.volume=std::clamp(opt(m,L"playbackVolume",100),0,100)/100.0f;
    audio.muteFocus=opt(m,L"muteonfocusloss",0)!=0;
    audio.focused=false; // an already-backgrounded stream may have no WM_KILLFOCUS to trigger mute
    LiInitializeAudioCallbacks(&cb);
    cb.init=audioInit;cb.start=audioStart;cb.stop=audioStop;cb.cleanup=audioCleanup;
    cb.decodeAndPlaySample=audioDecode;
    cb.capabilities=CAPABILITY_SUPPORTS_ARBITRARY_AUDIO_DURATION;
}
void moonConfigureInput(const MoonOpts& m){
    input=Input{};inputEvents=0;
    input.mouseMode=opt(m,L"mouseMode",0);input.lock=opt(m,L"pointerregionlock",0);
    input.lastAbsolute=input.mouseMode==1?1:2;
    input.stretch=opt(m,L"ignoreaspectratio",1)!=0;input.fullscreen=m.window==2; // mode 1 is borderless work area, including the taskbar is mode 2 only
    input.nativeDs5=opt(m,L"nativeDualSense",0)!=0;
    input.absoluteTouch=opt(m,L"abstouchmode",1)!=0;input.nativeTouchpad=opt(m,L"nativeTouchpad",0)!=0;input.gamepadMouse=opt(m,L"gamepadmouse",1)!=0;
    input.quitCombo=opt(m,L"gamepadquitcombo",0);
    input.captureMode=opt(m,L"capturesyskeys",1);if(input.captureMode==1&&!input.fullscreen)input.captureMode=0;
    input.reverse=opt(m,L"reversescroll",0)!=0;input.swapButtons=opt(m,L"swapmousebuttons",0)!=0;
    input.swapWinAlt=opt(m,L"swapwinaltkeys",0)!=0;input.swapFace=opt(m,L"swapfacebuttons",0)!=0;
    input.background=opt(m,L"backgroundgamepad",0)!=0;input.multi=opt(m,L"multicontroller",1)!=0;
    input.deadzone=std::clamp(opt(m,L"gamepaddeadzone",0),0,30)*32767/100;
}
static void switchPointer(HWND h,WPARAM key){
    int mode=key=='M'?pointer::switchMotion(input.mouseMode,input.lastAbsolute):pointer::switchCursor(input.mouseMode);
    if(mode==input.mouseMode){moonDiagNotice(tr(L"先切换到绝对鼠标模式，才能切换本地或主机光标。",L"Switch to absolute mouse mode before changing cursor type."));return;}
    if(mode)input.lastAbsolute=mode;
    precisionPad.stop();releaseTouch();
    const auto before=allButtons();input.buttons=input.ptpButtons=0;changeButtons(before);
    if(GetCapture()==h)ReleaseCapture();
    if(input.clipped){ClipCursor(nullptr);input.clipped=false;}
    if(input.raw){RAWINPUTDEVICE d{1,2,RIDEV_REMOVE,nullptr};RegisterRawInputDevices(&d,1,sizeof(d));input.raw=false;}
    input.hasPreviousPoint=input.haveAbsoluteRaw=false;input.cursorVisible=true;
    input.mouseMode=mode;input.nextPadProbe=0;
    if(input.active){
        if(!mode){RAWINPUTDEVICE d{1,2,0,h};input.raw=RegisterRawInputDevices(&d,1,sizeof(d))!=FALSE;}
        clip(h);SetCursor(localCursor());
    }
    // This is a live override, like V+: leave the saved per-host preference alone.
    moonDiagNotice(mode==0?tr(L"相对鼠标",L"Relative mouse"):mode==1?tr(L"绝对鼠标 · 主机光标",L"Absolute mouse · host cursor"):tr(L"绝对鼠标 · 本地光标",L"Absolute mouse · local cursor"));
    moonInputConnected(h);
}
bool moonInput(HWND h,UINT msg,WPARAM w,LPARAM l,int width,int height){
    if(input.localMenu||input.menuRelease){
        if(msg==WM_SETCURSOR&&LOWORD(l)==HTCLIENT){SetCursor(LoadCursorW(nullptr,IDC_ARROW));return true;}
        return false;
    }
    if(msg==WM_SETFOCUS){focus(h,true);return false;}
    if(msg==WM_KILLFOCUS){focus(h,false);return false;}
    if(msg==WM_SETCURSOR && LOWORD(l)==HTCLIENT){SetCursor(localCursor());return true;}
    if((msg==WM_INPUT||msg==WM_INPUT_DEVICE_CHANGE)&&(input.active||input.background))dualSense.message(msg,w,l);
    if(!input.active)return false;
    if(msg==WM_POINTERDOWN||msg==WM_POINTERUP||msg==WM_POINTERUPDATE||msg==WM_POINTERCAPTURECHANGED)return touchMessage(h,msg,w,width,height);
    if(msg==WM_INPUT||msg==WM_INPUT_DEVICE_CHANGE)precisionPad.message(msg,w,l);
    if(msg>=WM_MOUSEFIRST&&msg<=WM_MOUSELAST&&(promotedTouch()||precisionPad.suppressMouse()))return true;
    switch(msg){
    case WM_KEYDOWN:case WM_SYSKEYDOWN:case WM_KEYUP:case WM_SYSKEYUP:{
        unsigned vk=keyCode(w,l);
        const bool down=msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN;
        if(w=='M'||w=='C'){
            if(input.localKey[w]){if(!down)input.localKey[w]=false;return true;}
            const char mods=modifiers();
            const bool chord=((mods&MODIFIER_CTRL)||(GetKeyState(VK_CONTROL)&0x8000))&&
                ((mods&MODIFIER_ALT)||(GetKeyState(VK_MENU)&0x8000))&&
                ((mods&MODIFIER_SHIFT)||(GetKeyState(VK_SHIFT)&0x8000));
            if(chord&&down&&!(l&(1L<<30))){input.localKey[w]=true;switchPointer(h,w);return true;}
        }
        if(!down&&(vk==VK_LSHIFT||vk==VK_RSHIFT||w==VK_SHIFT))input.quit.releaseShift();
        if(vk==VK_ESCAPE){
            const bool shift=input.keys[VK_LSHIFT]||input.keys[VK_RSHIFT]||(GetKeyState(VK_SHIFT)&0x8000);
            const auto action=input.quit.escape(down,shift,(l&(1L<<30))!=0);
            if(action==pointer::QuitChord::quit){PostMessageW(h,WM_CLOSE,0,0);return true;}
            if(action==pointer::QuitChord::consume)return true;
        }
        if(vk>0&&vk<256)keySend(vk,msg==WM_KEYDOWN||msg==WM_SYSKEYDOWN,(l&(1l<<24))!=0);
        return true;
    }
    case WM_MOUSEMOVE:
        if(input.mouseMode!=0)pos(h,GET_X_LPARAM(l),GET_Y_LPARAM(l),width,height);
        else if(!input.raw){
            POINT p={GET_X_LPARAM(l),GET_Y_LPARAM(l)};
            if(input.hasPreviousPoint&&(p.x!=input.previousPoint.x||p.y!=input.previousPoint.y))
                counted(LiSendMouseMoveEvent(static_cast<short>(std::clamp(p.x-input.previousPoint.x,-32768L,32767L)),static_cast<short>(std::clamp(p.y-input.previousPoint.y,-32768L,32767L))));
            input.previousPoint=p;input.hasPreviousPoint=true;
        }
        return true;
    case WM_INPUT:{
        RAWINPUT r{};UINT bytes=sizeof(r);
        if(input.mouseMode==0 && !precisionPad.suppressMouse() && GetRawInputData(reinterpret_cast<HRAWINPUT>(l),RID_INPUT,&r,&bytes,sizeof(RAWINPUTHEADER))==bytes && r.header.dwType==RIM_TYPEMOUSE){
            auto& m=r.data.mouse;
            LONG x=m.lLastX,y=m.lLastY;
            if(m.usFlags&MOUSE_MOVE_ABSOLUTE){
                const bool span=(m.usFlags&MOUSE_VIRTUAL_DESKTOP)!=0;
                POINT next={MulDiv(x,std::max(1,GetSystemMetrics(span?SM_CXVIRTUALSCREEN:SM_CXSCREEN)-1),65535),MulDiv(y,std::max(1,GetSystemMetrics(span?SM_CYVIRTUALSCREEN:SM_CYSCREEN)-1),65535)};
                if(input.haveAbsoluteRaw&&input.lastAbsoluteDevice==r.header.hDevice){x=next.x-input.lastAbsolutePixel.x;y=next.y-input.lastAbsolutePixel.y;}
                else{x=y=0;}
                input.haveAbsoluteRaw=true;input.lastAbsoluteDevice=r.header.hDevice;input.lastAbsolutePixel=next;
            }
            if(x||y)counted(LiSendMouseMoveEvent(static_cast<short>(std::clamp(x,-32768L,32767L)),static_cast<short>(std::clamp(y,-32768L,32767L))));
        }
        return false;
    }
    case WM_LBUTTONDOWN:case WM_LBUTTONUP:case WM_RBUTTONDOWN:case WM_RBUTTONUP:
    case WM_MBUTTONDOWN:case WM_MBUTTONUP:case WM_XBUTTONDOWN:case WM_XBUTTONUP:{
        bool down=msg==WM_LBUTTONDOWN||msg==WM_RBUTTONDOWN||msg==WM_MBUTTONDOWN||msg==WM_XBUTTONDOWN;
        int b=(msg==WM_LBUTTONDOWN||msg==WM_LBUTTONUP)?BUTTON_LEFT:(msg==WM_RBUTTONDOWN||msg==WM_RBUTTONUP)?BUTTON_RIGHT:(msg==WM_MBUTTONDOWN||msg==WM_MBUTTONUP)?BUTTON_MIDDLE:GET_XBUTTON_WPARAM(w)==XBUTTON1?BUTTON_X1:BUTTON_X2;
        if(input.swapButtons){if(b==BUTTON_LEFT)b=BUTTON_RIGHT;else if(b==BUTTON_RIGHT)b=BUTTON_LEFT;}
        if(input.mouseMode!=0)pos(h,GET_X_LPARAM(l),GET_Y_LPARAM(l),width,height);
        auto before=allButtons();
        if(down){input.buttons|=1u<<b;SetCapture(h);}else{input.buttons&=~(1u<<b);if(!input.buttons && GetCapture()==h)ReleaseCapture();}changeButtons(before);
        return true;
    }
    case WM_MOUSEWHEEL:case WM_MOUSEHWHEEL:{
        short v=GET_WHEEL_DELTA_WPARAM(w);
        if(input.reverse)v=static_cast<short>(-v);
        counted(msg==WM_MOUSEWHEEL?LiSendHighResScrollEvent(v):LiSendHighResHScrollEvent(v));return true;
    }
    }
    return false;
}
static void updateController(HWND h,unsigned i,int rawFlags,const XINPUT_GAMEPAD& p,DWORD serial,bool move){
    const auto now=GetTickCount64();
    int flags=rawFlags,previous=input.lastFlags[i];
    int combo=PLAY_FLAG|BACK_FLAG|LB_FLAG|RB_FLAG;
    switch(input.quitCombo){
    case 1:case 2:combo=BACK_FLAG|LB_FLAG|RB_FLAG|Y_FLAG;break;
    case 3:combo=PLAY_FLAG|LB_FLAG|RB_FLAG|A_FLAG;break;
    case 4:combo=PLAY_FLAG|LB_FLAG|RB_FLAG|B_FLAG;break;
    case 5:combo=LB_FLAG|RB_FLAG|X_FLAG|Y_FLAG;break;
    case 6:combo=LB_FLAG|RB_FLAG|A_FLAG|B_FLAG;break;
    }
    if(input.active&&flags==combo){
        // Do not clear the HID container in the middle of dispatching a report.
        if(!input.quitHeld[i])PostMessageW(h,WM_CLOSE,0,0);
        input.quitHeld[i]=1;return;
    }else if((flags&combo)!=combo)input.quitHeld[i]=0;
    if(input.gamepadMouse){
        if((flags&PLAY_FLAG)&&!(previous&PLAY_FLAG))input.startHeld[i]=now;
        else if(!(flags&PLAY_FLAG)&&(previous&PLAY_FLAG)){
            if(input.startHeld[i]&&now-input.startHeld[i]>=750){
                input.padMouse[i]=!input.padMouse[i];
                if(input.padMouse[i])counted(LiSendMultiControllerEvent(static_cast<short>(i),input.gamepads,0,0,0,0,0,0,0));
                else {auto prior=allButtons();input.padButtons[i]=0;changeButtons(prior);}
                input.padSent[i]=false;
            }
            input.startHeld[i]=0;
        }
    }
    input.lastFlags[i]=flags;
    if(input.swapFace) {
        flags&=~(A_FLAG|B_FLAG|X_FLAG|Y_FLAG);
        if(rawFlags&A_FLAG)flags|=B_FLAG;
        if(rawFlags&B_FLAG)flags|=A_FLAG;
        if(rawFlags&X_FLAG)flags|=Y_FLAG;
        if(rawFlags&Y_FLAG)flags|=X_FLAG;
    }
    if(input.padMouse[i]){
        // Desktop mode: one stick moves the cursor; A/B/X, shoulders
        // emulate mouse buttons; D-pad emits wheel steps on press.
        auto old=allButtons();
        unsigned mask=0;
        if(flags&A_FLAG)mask|=1u<<BUTTON_LEFT;
        if(flags&B_FLAG)mask|=1u<<BUTTON_RIGHT;
        if(flags&X_FLAG)mask|=1u<<BUTTON_MIDDLE;
        if(flags&LB_FLAG)mask|=1u<<BUTTON_X1;
        if(flags&RB_FLAG)mask|=1u<<BUTTON_X2;
        if(input.swapButtons){auto left=mask&(1u<<BUTTON_LEFT),right=mask&(1u<<BUTTON_RIGHT);mask&=~((1u<<BUTTON_LEFT)|(1u<<BUTTON_RIGHT));if(left)mask|=1u<<BUTTON_RIGHT;if(right)mask|=1u<<BUTTON_LEFT;}
        input.padButtons[i]=mask;changeButtons(old);
        int edges=rawFlags&~previous;
        int direction=input.reverse?-1:1;
        if(edges&UP_FLAG)counted(LiSendScrollEvent(static_cast<signed char>(direction)));
        if(edges&DOWN_FLAG)counted(LiSendScrollEvent(static_cast<signed char>(-direction)));
        if(edges&LEFT_FLAG)counted(LiSendHScrollEvent(static_cast<signed char>(-direction)));
        if(edges&RIGHT_FLAG)counted(LiSendHScrollEvent(static_cast<signed char>(direction)));
        const bool left=abs(static_cast<int>(p.sThumbLX))+abs(static_cast<int>(p.sThumbLY))>=abs(static_cast<int>(p.sThumbRX))+abs(static_cast<int>(p.sThumbRY));
        auto motion=[](short axis){
            int dz=std::max(input.deadzone,4000);
            int v=axis;
            if(abs(v)<=dz)return 0.0;
            double n=(abs(v)-dz)/static_cast<double>(32768-dz);
            return (v<0?-1.0:1.0)*n*n*n*24.0;
        };
        short x=static_cast<short>(motion(left?p.sThumbLX:p.sThumbRX)),y=static_cast<short>(-motion(left?p.sThumbLY:p.sThumbRY));
        if(move&&(x||y))counted(LiSendMouseMoveEvent(x,y));
        return;
    }
    if(input.padSent[i]&&serial==input.packet[i])return;
    input.packet[i]=serial;input.padSent[i]=true;
    auto dz=[](short n){return static_cast<short>(abs(static_cast<int>(n))<=input.deadzone?0:n);};
    counted(LiSendMultiControllerEvent(static_cast<short>(i),input.gamepads,flags,p.bLeftTrigger,p.bRightTrigger,dz(p.sThumbLX),dz(p.sThumbLY),dz(p.sThumbRX),dz(p.sThumbRY)));
}
static void updateDualSense(HWND h,unsigned slot,const ds5::Report& r,DWORD serial,bool move){
    XINPUT_GAMEPAD p{};
    p.bLeftTrigger=r.lt;p.bRightTrigger=r.rt;
    p.sThumbLX=r.lx;p.sThumbLY=r.ly;p.sThumbRX=r.rx;p.sThumbRY=r.ry;
    updateController(h,slot,r.buttons,p,serial,move);
}
void moonInputTick(HWND h){
    updateCursor(h);
    if(input.localMenu)return;
    if(input.menuRelease){
        for(int k:{VK_SHIFT,VK_CONTROL,VK_MENU,VK_ESCAPE,VK_SPACE,VK_RETURN,VK_LBUTTON,VK_MBUTTON,VK_RBUTTON,0x4f,0x46,0x55})
            if(GetAsyncKeyState(k)&0x8000)return;
        input.menuRelease=false;
    }
    focus(h,GetForegroundWindow()==h);
    if(!input.active&&!input.background)return;
    const auto now=GetTickCount64();
    if(now>=input.nextPadProbe&&(input.nativeDs5||(input.active&&input.nativeTouchpad&&input.mouseMode==0))){
        input.nextPadProbe=now+1000;
        if(input.active&&input.nativeTouchpad&&input.mouseMode==0)
            precisionPad.start(h,counted,[](bool down){auto old=allButtons();input.ptpButtons=down?(1u<<(input.swapButtons?BUTTON_RIGHT:BUTTON_LEFT)):0;changeButtons(old);});
        if(input.nativeDs5)dualSense.start(h,input.gamepads,input.multi,input.background,counted,updateDualSense,forgetController);
    }
    dualSense.tickDesktop([&](unsigned i){return input.padMouse[i];});
    for(unsigned i=0;i<XUSER_MAX_COUNT;++i){
        if(!input.multi&&dualSense.hasActive())break;
        if(!input.multi&&input.gamepads&&!(input.gamepads&(1u<<i)))continue;
        XINPUT_STATE state{};
        if(XInputGetState(i,&state)!=ERROR_SUCCESS){
            if(input.gamepads&(1<<i)){
                input.gamepads=static_cast<unsigned short>(input.gamepads&~(1<<i));
                activeXinput.fetch_and(~(1u<<i));
                counted(LiSendMultiControllerEvent(static_cast<short>(i),input.gamepads,0,0,0,0,0,0,0));
            }
            forgetController(i);
            continue;
        }
        if(!(input.gamepads&(1<<i))){
            input.gamepads=static_cast<unsigned short>(input.gamepads|(1<<i));
            activeXinput.fetch_or(1u<<i);
            counted(LiSendControllerArrivalEvent(static_cast<uint8_t>(i),input.gamepads,LI_CTYPE_XBOX,0xf7ff,LI_CCAP_ANALOG_TRIGGERS|LI_CCAP_RUMBLE));
        }
        updateController(h,i,state.Gamepad.wButtons,state.Gamepad,state.dwPacketNumber,true);
    }
}
void moonReleaseInput(){unhook();releaseLocal();padRelease();input.active=false;}
void moonSetLocalMenu(bool active){
    if(input.localMenu==active)return;
    input.localMenu=active;
    if(active){moonReleaseInput();SetCursor(LoadCursorW(nullptr,IDC_ARROW));}
    else input.menuRelease=true;
}
void moonInputConnected(HWND h){
    int mode=input.mouseMode==2?LI_CURSOR_MODE_LOCAL:LI_CURSOR_MODE_VIDEO;
    int result=LiSetCursorMode(mode);
    if(mode==LI_CURSOR_MODE_LOCAL&&result!=LI_CURSOR_MODE_OK){
        moonDiagNotice(result==LI_CURSOR_MODE_ERR_UNSUPPORTED?tr(L"主机未支持光标形状同步；使用本机默认箭头，位置仍按绝对坐标发送。",L"Host cursor sync unsupported. Using the local arrow with absolute coordinates."):tr(L"主机光标同步未建立；使用本机默认箭头。",L"Host cursor sync unavailable. Using the local arrow."));
    }
    focus(h,GetForegroundWindow()==h);
}
void moonCursorUpdate(const LI_CURSOR_UPDATE* update){
    if(!update)return;
    std::lock_guard<std::mutex> guard(cursorLock);
    auto& q=queuedCursor;q.dirty=true;q.visible=(update->flags&LI_CURSOR_UPDATE_FLAG_VISIBLE)!=0;
    if((update->flags&LI_CURSOR_UPDATE_FLAG_SHAPE)&&update->pixels&&update->width&&update->height&&update->width<=256&&update->height<=256&&
       update->pixelDataLength==uint32_t(update->width)*update->height*4){
        q.w=update->width;q.h=update->height;q.hotX=std::clamp(int(update->hotspotX),0,q.w-1);q.hotY=std::clamp(int(update->hotspotY),0,q.h-1);
        q.pixels.assign(update->pixels,update->pixels+update->pixelDataLength);
    }
}
void moonResetInput(){
    dualSense.stop();
    precisionPad.stop();
    unhook();
    if(input.raw){RAWINPUTDEVICE d{1,2,RIDEV_REMOVE,nullptr};RegisterRawInputDevices(&d,1,sizeof(d));}
    if(input.cursor){if(GetCursor()==input.cursor)SetCursor(LoadCursorW(nullptr,IDC_ARROW));DestroyCursor(input.cursor);}
    {std::lock_guard<std::mutex> guard(cursorLock);queuedCursor={};}
    if(input.clipped)ClipCursor(nullptr);input=Input{};
}
void moonControllerRumble(unsigned short controller,unsigned short low,unsigned short high){
    if(controller<XUSER_MAX_COUNT&&(activeXinput.load()&(1u<<controller))){XINPUT_VIBRATION v{low,high};XInputSetState(controller,&v);}
}
void moonIoStats(uint64_t& packets,uint64_t& frames,uint64_t& events){packets=audioPackets.load();frames=audioFrames.load();events=inputEvents.load();}
}

// Optional microphone and text clipboard extensions. No device is opened and no
// clipboard is accessed until a user opted-in stream has negotiated support.
#include <audioclient.h>
#include <future>
#include <chrono>
#include <opus.h>
extern "C" {
extern uint16_t MicPortNumber;
extern uint32_t EncryptionFeaturesEnabled;
int sendMicrophoneOpusData(const unsigned char*,int);
}
namespace mrg {
namespace {
std::thread micThread;
HANDLE micStop=nullptr;
std::atomic<uint64_t> micPackets{};
constexpr uint32_t micEncryptionFeature=0x08; // SS_ENC_MICROPHONE in V+ common-c
bool enabled(const MoonOpts& m,const wchar_t* key){
    auto i=m.advanced.find(key);
    return i!=m.advanced.end()&&(i->second==L"true"||i->second==L"1");
}
struct CloseHandleOnExit {
    HANDLE h=nullptr;
    ~CloseHandleOnExit(){if(h)CloseHandle(h);}
};
struct MicCom {
    HRESULT result=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
    ~MicCom(){if(SUCCEEDED(result))CoUninitialize();}
};
struct MicEncoder {
    OpusEncoder* ptr=nullptr;
    MicEncoder(){int e;ptr=opus_encoder_create(48000,1,OPUS_APPLICATION_VOIP,&e);if(ptr)opus_encoder_ctl(ptr,OPUS_SET_BITRATE(64000));}
    ~MicEncoder(){if(ptr)opus_encoder_destroy(ptr);}
};
void captureMic(HANDLE stop,std::promise<bool> ready){
    MicCom com;
    if(FAILED(com.result)){ready.set_value(false);return;}
    using Microsoft::WRL::ComPtr;
    ComPtr<IMMDeviceEnumerator> enumerator;
    ComPtr<IMMDevice> endpoint;
    ComPtr<IAudioClient> client;
    ComPtr<IAudioCaptureClient> capture;
    CloseHandleOnExit event{CreateEventW(nullptr,FALSE,FALSE,nullptr)};
    MicEncoder encoder;
    auto hr=CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,IID_PPV_ARGS(enumerator.GetAddressOf()));
    if(SUCCEEDED(hr))hr=enumerator->GetDefaultAudioEndpoint(eCapture,eCommunications,endpoint.GetAddressOf());
    if(SUCCEEDED(hr))hr=endpoint->Activate(__uuidof(IAudioClient),CLSCTX_ALL,nullptr,reinterpret_cast<void**>(client.GetAddressOf()));
    WAVEFORMATEX wf{};
    wf.wFormatTag=WAVE_FORMAT_PCM;wf.nChannels=1;wf.nSamplesPerSec=48000;wf.wBitsPerSample=16;wf.nBlockAlign=2;wf.nAvgBytesPerSec=96000;
    if(SUCCEEDED(hr))hr=client->Initialize(AUDCLNT_SHAREMODE_SHARED,AUDCLNT_STREAMFLAGS_EVENTCALLBACK|AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM|AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,400000,0,&wf,nullptr);
    if(SUCCEEDED(hr)&&event.h)hr=client->SetEventHandle(event.h);
    if(SUCCEEDED(hr))hr=client->GetService(IID_PPV_ARGS(capture.GetAddressOf()));
    if(SUCCEEDED(hr)&&encoder.ptr&&event.h)hr=client->Start();
    else hr=E_FAIL;
    ready.set_value(SUCCEEDED(hr));
    if(FAILED(hr))return;
    struct StopClient {IAudioClient* c;~StopClient(){c->Stop();}} clientStop{client.Get()};
    std::array<opus_int16,960> frame{};
    size_t used=0;
    std::array<unsigned char,4000> encoded{};
    HANDLE handles[]={stop,event.h};
    while(WaitForMultipleObjects(2,handles,FALSE,INFINITE)==WAIT_OBJECT_0+1){
        UINT32 n=0;
        while(SUCCEEDED(capture->GetNextPacketSize(&n))&&n){
            if(WaitForSingleObject(stop,0)==WAIT_OBJECT_0)return;
            BYTE* data=nullptr;DWORD flags=0;
            if(FAILED(capture->GetBuffer(&data,&n,&flags,nullptr,nullptr)))return;
            if(flags&AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY)used=0;
            auto pcm=reinterpret_cast<const opus_int16*>(data);
            for(UINT32 i=0;i<n;++i){
                if(WaitForSingleObject(stop,0)==WAIT_OBJECT_0){capture->ReleaseBuffer(n);return;}
                frame[used++]=(flags&AUDCLNT_BUFFERFLAGS_SILENT)||!pcm?0:pcm[i];
                if(used!=frame.size())continue;
                int bytes=opus_encode(encoder.ptr,frame.data(),static_cast<int>(frame.size()),encoded.data(),static_cast<opus_int32>(encoded.size()));
                used=0;
                if(bytes>0){
                    if(sendMicrophoneOpusData(encoded.data(),bytes)!=0){capture->ReleaseBuffer(n);return;}
                    ++micPackets;
                }
            }
            capture->ReleaseBuffer(n);
        }
    }
}
}
bool moonStartMicrophone(const MoonOpts& m){
    micPackets=0;
    if(!enabled(m,L"microphone"))return true;
    // Fail closed rather than sending personal audio in plaintext to a host
    // lacking the encrypted microphone extension.
    if(!MicPortNumber||!(EncryptionFeaturesEnabled&micEncryptionFeature))return false;
    if(micThread.joinable())return false;
    micStop=CreateEventW(nullptr,TRUE,FALSE,nullptr);
    if(!micStop)return false;
    try{
        std::promise<bool> started;
        auto result=started.get_future();
        micThread=std::thread(captureMic,micStop,std::move(started));
        if(result.get())return true;
    }catch(...){}
    moonStopMicrophone();
    return false;
}
void moonStopMicrophone(){
    if(micStop)SetEvent(micStop);
    if(micThread.joinable())micThread.join();
    if(micStop){CloseHandle(micStop);micStop=nullptr;}
}

} // namespace mrg
#include "moon_clipboard_native.h"
