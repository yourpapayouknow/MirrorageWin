#include "../src/moon_pointer.h"
#include <vector>
#include <cstdint>
#include <windows.h>
extern "C" {
#include "Limelight.h"
}
#include "../src/moon_ds5.h"
#include <cstdio>
int main(){
    using mrg::pointer::QuitChord;
    using mrg::pointer::videoRegion;
    QuitChord c;
    if(c.escape(true,false,false)!=c.forward||c.escape(false,false,false)!=c.forward)return 1;
    if(c.escape(true,true,false)!=c.consume||c.escape(true,true,true)!=c.consume)return 2;
    if(c.escape(false,true,false)!=c.consume)return 3;
    c.releaseShift();
    if(c.escape(true,true,false)!=c.consume||c.escape(false,true,false)!=c.consume)return 4;
    if(c.escape(true,true,false)!=c.quit||c.escape(true,true,true)!=c.consume)return 5;
    c={}; // loss of focus / opening local controls
    if(c.escape(true,true,false)!=c.consume)return 6;
    auto stretch=videoRegion(1000,800,1920,1080,true);
    if(stretch.x||stretch.y||stretch.width!=1000||stretch.height!=800)return 7;
    auto letter=videoRegion(1000,800,1920,1080,false);
    if(letter.x||letter.y!=118||letter.width!=1000||letter.height!=563)return 8;
    auto pillar=videoRegion(1000,600,4,3,false);
    if(pillar.x!=100||pillar.y||pillar.width!=800||pillar.height!=600)return 9;
    if(videoRegion(0,700,1920,1080,true).width)return 10;
    using namespace mrg::ds5;
    Report r;
    uint8_t simple[10]={1,0,255,255,0,0x28,0x20,0,7,29};
    if(!parse(simple,sizeof(simple),r)||r.full||r.buttons!=(A_FLAG|PLAY_FLAG)||r.lt!=7||r.rt!=29||r.lx!=-32768||r.ry!=32767)return 11;
    uint8_t usb[64]{};usb[0]=1;usb[8]=0x16;usb[9]=0x10;usb[33]=1;usb[37]=128;usb[53]=0x17;
    if(!parse(usb,sizeof(usb),r)||!r.full||r.bluetooth||r.buttons!=(X_FLAG|LEFT_FLAG|BACK_FLAG)||r.battery!=0x17||!r.touch[0].active||r.touch[1].active)return 12;
    uint8_t bt[78]{};bt[0]=0x31;bt[9]=0x48;bt[34]=bt[38]=128;
    if(!parse(bt,sizeof(bt),r)||!r.full||!r.bluetooth||r.buttons!=B_FLAG||r.touch[0].active||r.touch[1].active)return 13;
    bt[0]=0x34;if(parse(bt,sizeof(bt),r)||parse(simple,sizeof(simple)-1,r))return 14;
    int last=2;using mrg::pointer::switchMotion;using mrg::pointer::switchCursor;
    if(switchMotion(0,last)!=2||switchMotion(1,last)!=0||last!=1||switchMotion(0,last)!=1||
       switchCursor(0)!=0||switchCursor(1)!=2||switchCursor(2)!=1)return 15;
    std::puts("PASS: Shift/double-Esc normal/held/released/focus; stretched/letterboxed coordinates; short, USB and BT DualSense HID reports.");
}
