#pragma once
#include <string>
#include <vector>
#include <windows.h>

namespace mrg {
struct HostPrf;
struct SessCtx;
struct MoonDisplay {
    std::wstring name, target;
};
struct MoonReply {
    bool ok = false;
    std::wstring message;
    std::vector<int> appIds; // aligned with apps; zero for older engines
    std::vector<std::wstring> apps;
    std::vector<std::wstring> appArtPaths; // per app, empty if no cached host artwork
    bool pairingRequired = false; // host explicitly reports this identity as unpaired
    std::wstring serverName, serverId, state, macAddress;
    bool supportsPhysicalModes = false;
    int currentGame = -1;
    std::vector<MoonDisplay> displays;
};
std::wstring moonPeer(const std::wstring &host, int port);
MoonReply moonProbe(const std::wstring &peer);
MoonReply moonPair(const std::wstring &peer, const std::wstring &pin);
MoonReply moonApps(const std::wstring &peer, bool fetchArt = true);
// Cached host gallery; only an explicit update replaces already fetched covers/catalog.
MoonReply moonGallery(const std::wstring &peer, bool update);
MoonReply moonCheckPair(const std::wstring &peer);
bool moonPhysicalModeApiAvailable();
bool moonAppIdApiAvailable();
bool moonDisplayApiAvailable();
MoonReply moonDisplays(const std::wstring &peer);
MoonReply moonQuit(const std::wstring &peer,int expectedAppId=0);
MoonReply moonPrepare(const HostPrf &profile);
MoonReply moonStart(SessCtx &session, const HostPrf &profile, HWND parent, const std::wstring& backend = {});
std::wstring moonValidate(const HostPrf &profile);
} // namespace mrg
