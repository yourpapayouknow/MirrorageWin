#pragma once
#include <windows.h>
#include <memory>
#include <string>

namespace mrg {
inline constexpr UINT kMoonMenuAction=WM_APP+516;
enum class MoonMenuAction : WPARAM { Toggle, Close, Stats, Minimize, SendFiles, Usb, Disconnect, QuitApp, SuspendPointer, ResumePointer };
struct MoonStatsView {
    unsigned width{},height{};
    std::wstring fps,latency,bitrate,submit,target;
};
// Window thread only. Nothing here is called by the audio or video decoder.
class MoonStreamVisual {
public:
    MoonStreamVisual();
    ~MoonStreamVisual();
    MoonStreamVisual(const MoonStreamVisual&) = delete;
    MoonStreamVisual& operator=(const MoonStreamVisual&) = delete;
    void waiting(HWND,HDC,const RECT&,const std::wstring& source,bool connected);
    void stats(HWND,MoonStatsView);
    void statsVisible(HWND,bool);
    void notice(HWND,const std::wstring&);
    void position(HWND);
    void firstFrame();
    void close();
private:
    struct Impl;std::unique_ptr<Impl> impl;
};
void moonStyleStreamFrame(HWND);

// Non-activating local UI over the video; actions are posted to the session's window.
class MoonSessionMenu {
public:
    MoonSessionMenu(int placement,bool files,bool usb,bool quitAfter);
    ~MoonSessionMenu();
    void tick(HWND owner,bool enabled,bool stats);
    bool key(HWND,UINT,WPARAM,LPARAM);
    bool pointer(HWND,UINT,WPARAM,LPARAM);
    bool setOpen(HWND,bool);
    bool open() const;
    void close();
private:
    struct Impl;std::unique_ptr<Impl> impl;
};
}
