#pragma once
#include <string>
#include <windows.h>
namespace mrg {
struct MoonOpts;
class MoonStreamVisual;
void moonDiagBegin(HWND,const MoonOpts&);  // window thread, once per session
void moonDiagQuality(int);                 // native transport callback
void moonDiagNotice(const wchar_t*);       // optional configuration downgrade
void moonDiagTick(MoonStreamVisual&);                       // existing window timer; no worker
void moonDiagEnd();                        // window thread
std::wstring moonDiagPorts(int failedStage,int terminationCode,bool publicTest);
}
