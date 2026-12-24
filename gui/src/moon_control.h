#pragma once
#include "moon_backend.h"
#include <array>
#include <cstdint>
namespace mrg {
struct MoonLaunch {
    std::string address, serverInfoAppVersion, serverInfoGfeVersion, rtspSessionUrl;
    uint32_t serverCodecModeSupport{};
    std::array<uint8_t, 16> remoteInputAesKey{}, remoteInputAesIv{};
};
MoonReply moonLaunch(const HostPrf &, int width, int height, int fps, uint32_t surroundAudioInfo, int gamepadMask,
                     const std::string &extraLaunchQuery, MoonLaunch &);
MoonReply moonAbr(const std::wstring &peer, const std::string &path, const std::string &json, std::string &response);
bool moonClipboardBlobUpload(const std::wstring &peer, const std::string &mime, const std::string &bytes,
                             std::string &id, std::wstring &error);
bool moonClipboardBlobFetch(const std::wstring &peer, const std::string &id, size_t size, std::string &bytes,
                            std::wstring &error);
bool moonClipboardFileChunk(const std::wstring &peer, const std::string &ticket, const std::string &bytes,
                            const std::string &status, std::wstring &error);
} // namespace mrg
