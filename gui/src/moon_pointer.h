#pragma once
#include <algorithm>
#include <cmath>

namespace mrg::pointer {
inline int switchMotion(int mode,int& lastAbsolute) {
    if(mode==0)return lastAbsolute==1?1:2;
    lastAbsolute=mode;return 0;
}
inline int switchCursor(int mode) {return mode==1?2:mode==2?1:0;}
struct Region { int x=0, y=0, width=0, height=0; };
inline Region videoRegion(int clientW,int clientH,int videoW,int videoH,bool stretch) {
    if(clientW<=0||clientH<=0||videoW<=0||videoH<=0)return {};
    if(stretch)return {0,0,clientW,clientH};
    const auto k=std::min(double(clientW)/videoW,double(clientH)/videoH);
    const int w=std::clamp(static_cast<int>(std::lround(videoW*k)),1,clientW);
    const int h=std::clamp(static_cast<int>(std::lround(videoH*k)),1,clientH);
    return {(clientW-w)/2,(clientH-h)/2,w,h};
}
// Consume an entire physical Esc press (including autorepeat and key-up).
// Two independent presses with Shift continuously held close the local session.
struct QuitChord {
    bool armed=false, escHeld=false;
    enum Event { forward, consume, quit };
    Event escape(bool down,bool shift,bool repeat) {
        if(escHeld){if(!down)escHeld=false;return consume;}
        if(!shift||!down||repeat)return forward;
        escHeld=true;armed=!armed;return armed?consume:quit;
    }
    void releaseShift(){armed=false;}
};
}
