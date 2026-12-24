#pragma once
#include <atomic>
#include <cstdint>
#include <string>
#include <windows.h>
namespace mrg {
struct HostPrf;
struct MoonStreamStats { uint64_t decoded{}, presented{}, audioPackets{}, audioFrames{}, inputEvents{}; };
MoonStreamStats moonNativeStats();
int moonRunNative(const HostPrf&, HWND parent, std::atomic<bool>& stopping, std::wstring& error);
void moonInterruptNative();
}
