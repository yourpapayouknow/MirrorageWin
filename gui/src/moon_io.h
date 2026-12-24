#pragma once
#include <windows.h>
#include <cstdint>
extern "C" {
#include "Limelight.h"
}
namespace mrg {
struct MoonOpts;
void moonConfigureAudio(AUDIO_RENDERER_CALLBACKS&, const MoonOpts&);
void moonConfigureInput(const MoonOpts&);
bool moonInput(HWND,UINT,WPARAM,LPARAM,int width,int height);
void moonInputTick(HWND);
void moonInputConnected(HWND);
void moonCursorUpdate(const LI_CURSOR_UPDATE*);
void moonSetLocalMenu(bool active);
void moonReleaseInput();
void moonResetInput();
void moonControllerRumble(unsigned short controller,unsigned short low,unsigned short high);
void moonIoStats(uint64_t&,uint64_t&,uint64_t&);
}
namespace mrg {
bool moonStartMicrophone(const MoonOpts&);
void moonStopMicrophone();
struct HostPrf;
void moonStartClipboard(HWND,const HostPrf&);
bool moonOfferSelectedFiles(HWND);
void moonStopClipboard(HWND);
void moonClipboardReceived(const char*,int);
bool moonClipboardTick(HWND);
}
