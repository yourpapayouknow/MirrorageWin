#pragma once
#include <windows.h>
#include <cstdint>
#include <cstddef>
#include <memory>
#include <string>
namespace mrg {
class MoonSoftVideo final {
public:
    MoonSoftVideo();
    ~MoonSoftVideo();
    MoonSoftVideo(const MoonSoftVideo&) = delete;
    MoonSoftVideo& operator=(const MoonSoftVideo&) = delete;
    static bool availableCodec(int videoFormat);
    static bool supportsHardware(int videoFormat,int adapter,int width,int height);
    static bool supports(int videoFormat);
    bool open(HWND window, int videoFormat, int width, int height);
    bool submit(const uint8_t* data, size_t size, int64_t pts, bool idr, uint64_t& decoded, uint64_t& presented);
    void paint(HDC dc, const RECT& client);
    void setPresentation(bool stretch, bool vsync);
    std::wstring error() const;
private:
    friend class MoonPyroVideo;
    bool openRaw(HWND window);
    bool presentPlanes(uint8_t* y,uint8_t* u,uint8_t* v,int width,int height,uint64_t& presented);
    struct Impl;
    std::unique_ptr<Impl> impl_;
};
}

