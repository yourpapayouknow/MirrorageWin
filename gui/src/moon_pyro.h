#pragma once
#include <windows.h>
#include <cstdint>
#include <cstddef>
#include <memory>
#include <string>
namespace mrg {
// Optional experimental PyroWave Vulkan decoder with native CPU readback.
// Instantiated only when the user explicitly selects PyroWave.
class MoonPyroVideo final {
public:
    MoonPyroVideo();
    ~MoonPyroVideo();
    MoonPyroVideo(const MoonPyroVideo&) = delete;
    MoonPyroVideo& operator=(const MoonPyroVideo&) = delete;
    static bool available();
    bool open(HWND window,int width,int height);
    bool submit(const uint8_t* data,size_t size,uint64_t& decoded,uint64_t& presented);
    void paint(HDC dc,const RECT& client);
    void setPresentation(bool stretch, bool vsync);
    std::wstring error() const;
private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};
}
