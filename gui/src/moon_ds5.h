#pragma once
// DualSense input report layout based on the official SDL HIDAPI PS5 driver:
// https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_ps5.c
// Implemented directly with Win32 HID Raw Input; SDL is not linked or executed.
#include <functional>
#include <array>
#include <unordered_map>
namespace mrg::ds5 {
struct Contact {uint8_t id=0;bool active=false;float x=0,y=0;};
struct Report {
    bool full=false,bluetooth=false;
    int buttons=0;
    uint8_t lt=0,rt=0,battery=0;
    short lx=0,ly=0,rx=0,ry=0;
    std::array<Contact,2> touch{};
};
inline short axis(uint8_t value,bool invert=false){
    int n=int(value)*257-32768;
    return static_cast<short>(invert?std::clamp(-n,-32768,32767):n);
}
inline bool parse(const uint8_t* raw,size_t size,Report& out){
    if(!raw||size<10)return false;
    out={};
    bool full=raw[0]==0x31||(raw[0]==0x01&&size>=64&&size!=78);
    size_t off=raw[0]==0x31?2:1;
    if(raw[0]!=0x01&&raw[0]!=0x31)return false;
    if(full&&size<off+54)return false;
    auto p=raw+off;
    out.full=full;out.bluetooth=raw[0]==0x31;
    out.lx=axis(p[0]);out.ly=axis(p[1],true);out.rx=axis(p[2]);out.ry=axis(p[3],true);
    out.lt=p[full?4:7];out.rt=p[full?5:8];
    const auto* b=p+(full?7:4);
    constexpr int hat[]={UP_FLAG,UP_FLAG|RIGHT_FLAG,RIGHT_FLAG,RIGHT_FLAG|DOWN_FLAG,DOWN_FLAG,DOWN_FLAG|LEFT_FLAG,LEFT_FLAG,LEFT_FLAG|UP_FLAG};
    if((b[0]&15)<8)out.buttons|=hat[b[0]&15];
    if(b[0]&0x10)out.buttons|=X_FLAG;
    if(b[0]&0x20)out.buttons|=A_FLAG;
    if(b[0]&0x40)out.buttons|=B_FLAG;
    if(b[0]&0x80)out.buttons|=Y_FLAG;
    if(b[1]&1)out.buttons|=LB_FLAG;
    if(b[1]&2)out.buttons|=RB_FLAG;
    if(b[1]&0x10)out.buttons|=BACK_FLAG;
    if(b[1]&0x20)out.buttons|=PLAY_FLAG;
    if(b[1]&0x40)out.buttons|=LS_CLK_FLAG;
    if(b[1]&0x80)out.buttons|=RS_CLK_FLAG;
    if(b[1]&4&&!out.lt)out.lt=255;
    if(b[1]&8&&!out.rt)out.rt=255;
    if(b[2]&1)out.buttons|=SPECIAL_FLAG;
    if(b[2]&2)out.buttons|=TOUCHPAD_FLAG;
    if(full){
        if(b[2]&4)out.buttons|=MISC_FLAG;
        if(b[2]&0x10)out.buttons|=PADDLE1_FLAG;
        if(b[2]&0x20)out.buttons|=PADDLE2_FLAG;
        if(b[2]&0x40)out.buttons|=PADDLE3_FLAG;
        if(b[2]&0x80)out.buttons|=PADDLE4_FLAG;
        for(size_t i=0;i<out.touch.size();++i){
            auto a=p+32+4*i;
            out.touch[i]={static_cast<uint8_t>(a[0]&127),(a[0]&128)==0,
                std::clamp((a[1]|((a[2]&15)<<8))/1920.0f,0.0f,1.0f),
                std::clamp(((a[2]>>4)|(a[3]<<4))/1070.0f,0.0f,1.0f)};
        }
        out.battery=p[52];
    }
    return true;
}
inline bool recognized(HANDLE device){
    RID_DEVICE_INFO info{sizeof(info)};UINT bytes=sizeof(info);
    return GetRawInputDeviceInfoW(device,RIDI_DEVICEINFO,&info,&bytes)!=UINT(-1)&&info.dwType==RIM_TYPEHID&&info.hid.dwVendorId==0x054c&&(info.hid.dwProductId==0x0ce6||info.hid.dwProductId==0x0df2)&&info.hid.usUsagePage==1&&(info.hid.usUsage==4||info.hid.usUsage==5);
}
class RawGamepads {
    struct State {
        unsigned slot=0;bool arrived=false,full=false;
        uint8_t battery=255;std::array<Contact,2> touch{};
        Report last{};DWORD serial=0;
    };
    HWND window=nullptr;
    unsigned short* mask=nullptr;
    bool multi=true;
    bool background=false;
    std::function<void(int)> counted;
    std::function<void(HWND,unsigned,const Report&,DWORD,bool)> deliver;
    std::function<void(unsigned)> detached;
    std::unordered_map<HANDLE,State> pads;
    void cancelContacts(State& s){
        if(LiGetHostFeatureFlags()&LI_FF_CONTROLLER_TOUCH_EVENTS)
            for(auto& c:s.touch)if(c.active)counted(LiSendControllerTouchEvent(static_cast<uint8_t>(s.slot),LI_TOUCH_EVENT_CANCEL,c.id,0,0,0));
        s.touch={};
    }
    void release(State& s){
        if(!s.arrived)return;
        cancelContacts(s);detached(s.slot);
        *mask=static_cast<unsigned short>(*mask&~(1u<<s.slot));
        counted(LiSendMultiControllerEvent(static_cast<short>(s.slot),*mask,0,0,0,0,0,0,0));
    }
    void consume(HANDLE device,const Report& report){
        auto it=pads.find(device);
        if(it==pads.end()){
            if(!multi&&(*mask||!pads.empty()))return;
            unsigned slot=multi?4u:0u; // in single-controller mode the first native pad is Player 1
            while(slot<8&&(*mask&(1u<<slot)))++slot;
            if(slot==8)return;
            State added;added.slot=slot;it=pads.emplace(device,added).first;
        }
        State& s=it->second;
        if(!s.arrived||(!s.full&&report.full)){
            s.arrived=true;s.full=report.full;
            *mask=static_cast<unsigned short>(*mask|(1u<<s.slot));
            uint16_t caps=LI_CCAP_ANALOG_TRIGGERS|LI_CCAP_DUALSENSE_IDENTITY;
            uint32_t buttons=0xf7ff|TOUCHPAD_FLAG;
            if(report.full){caps|=LI_CCAP_BATTERY_STATE|LI_CCAP_TOUCHPAD;buttons|=MISC_FLAG|PADDLE1_FLAG|PADDLE2_FLAG|PADDLE3_FLAG|PADDLE4_FLAG;}
            // No native haptics/gyro advertised until an actual output/sensor
            // implementation and physical-device acceptance are available.
            counted(LiSendControllerArrivalEvent(static_cast<uint8_t>(s.slot),*mask,LI_CTYPE_PS,buttons,caps));
        }
        s.last=report;deliver(window,s.slot,report,++s.serial,false);
        if(!report.full)return;
        if(LiGetHostFeatureFlags()&LI_FF_CONTROLLER_TOUCH_EVENTS){
            for(auto& prev:s.touch)if(prev.active){
                bool exists=false;
                for(const auto& c:report.touch)if(c.active&&c.id==prev.id)exists=true;
                if(!exists)counted(LiSendControllerTouchEvent(static_cast<uint8_t>(s.slot),LI_TOUCH_EVENT_UP,prev.id,prev.x,prev.y,0));
            }
            for(const auto& c:report.touch)if(c.active){
                bool was=false;
                for(const auto& prev:s.touch)if(prev.active&&prev.id==c.id)was=true;
                counted(LiSendControllerTouchEvent(static_cast<uint8_t>(s.slot),was?LI_TOUCH_EVENT_MOVE:LI_TOUCH_EVENT_DOWN,c.id,c.x,c.y,1));
            }
            s.touch=report.touch;
        }
        if(s.battery!=report.battery){
            s.battery=report.battery;
            int state=report.battery>>4,level=report.battery&15;
            uint8_t kind=state==0?LI_BATTERY_STATE_DISCHARGING:state==1?LI_BATTERY_STATE_CHARGING:state==2?LI_BATTERY_STATE_FULL:LI_BATTERY_STATE_UNKNOWN;
            uint8_t pct=state==2?100:state<=1?static_cast<uint8_t>(std::min(100,level*10+5)):LI_BATTERY_PERCENTAGE_UNKNOWN;
            counted(LiSendControllerBatteryEvent(static_cast<uint8_t>(s.slot),kind,pct));
        }
    }
public:
    bool available()const{
        UINT n=0;if(GetRawInputDeviceList(nullptr,&n,sizeof(RAWINPUTDEVICELIST))!=0||!n||n>4096)return false;
        std::vector<RAWINPUTDEVICELIST> list(n);
        if(GetRawInputDeviceList(list.data(),&n,sizeof(RAWINPUTDEVICELIST))==UINT(-1))return false;
        for(UINT i=0;i<n;++i)if(list[i].dwType==RIM_TYPEHID&&recognized(list[i].hDevice))return true;
        return false;
    }
    bool start(HWND h,unsigned short& gameMask,bool many,bool bg,std::function<void(int)> sink,
               std::function<void(HWND,unsigned,const Report&,DWORD,bool)> consumer,std::function<void(unsigned)> removed){
        if(window)return true;
        if(!available())return false;
        const DWORD flags=RIDEV_DEVNOTIFY|(bg?RIDEV_INPUTSINK:0);
        RAWINPUTDEVICE d[]={{1,4,flags,h},{1,5,flags,h}};
        if(!RegisterRawInputDevices(d,2,sizeof(d[0])))return false;
        window=h;mask=&gameMask;multi=many;background=bg;counted=std::move(sink);deliver=std::move(consumer);detached=std::move(removed);
        return true;
    }
    void stop(){
        if(!window)return;
        for(auto& pair:pads)release(pair.second);
        pads.clear();
        RAWINPUTDEVICE d[]={{1,4,RIDEV_REMOVE,nullptr},{1,5,RIDEV_REMOVE,nullptr}};
        RegisterRawInputDevices(d,2,sizeof(d[0]));window=nullptr;mask=nullptr;counted={};deliver={};detached={};
    }
    bool hasActive()const{return !pads.empty();}
    template<class Desktop> void tickDesktop(Desktop check){
        for(auto& item:pads){auto& s=item.second;if(s.arrived&&check(s.slot))deliver(window,s.slot,s.last,s.serial,true);}
    }
    void message(UINT msg,WPARAM w,LPARAM l){
        if(!window)return;
        if(msg==WM_INPUT_DEVICE_CHANGE){
            if(w==GIDC_REMOVAL){auto it=pads.find(reinterpret_cast<HANDLE>(l));
                if(it!=pads.end()){release(it->second);pads.erase(it);}}
            return;
        }
        if(msg!=WM_INPUT||(!background&&GetForegroundWindow()!=window))return;
        auto handle=reinterpret_cast<HRAWINPUT>(l);RAWINPUTHEADER header{};UINT bytes=sizeof(header);
        if(GetRawInputData(handle,RID_HEADER,&header,&bytes,sizeof(header))!=sizeof(header)||
           header.dwType!=RIM_TYPEHID||!recognized(header.hDevice))return;
        bytes=0;
        if(GetRawInputData(handle,RID_INPUT,nullptr,&bytes,sizeof(header))!=0||bytes<offsetof(RAWINPUT,data.hid.bRawData)||bytes>65536)return;
        std::vector<BYTE> data(bytes);
        if(GetRawInputData(handle,RID_INPUT,data.data(),&bytes,sizeof(header))!=data.size())return;
        auto* hid=&reinterpret_cast<RAWINPUT*>(data.data())->data.hid;
        if(!hid->dwSizeHid||hid->dwCount>(bytes-offsetof(RAWINPUT,data.hid.bRawData))/hid->dwSizeHid)return;
        for(DWORD i=0;i<hid->dwCount;i++){
            Report r{};if(parse(hid->bRawData+i*hid->dwSizeHid,hid->dwSizeHid,r))consume(header.hDevice,r);
        }
    }
};
}
