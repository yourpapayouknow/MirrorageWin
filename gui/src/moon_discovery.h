#pragma once

#include "moon_backend.h"
#include <array>

namespace mrg {
namespace moonlan {
// Offline previews; neither helper sends a packet or launches a browser.
bool makeWakePacket(const std::wstring& address, std::array<unsigned char,102>& packet);
std::wstring managementUrl(std::wstring host, int streamPort);
}
struct MoonLanHost {
    std::wstring name, host;
    int port = 47989;
};
struct MoonLanResult {
    std::vector<MoonLanHost> hosts;
    std::wstring message;
};

// Performs a bounded DNS-SD browse; call on a worker, not the window thread.
MoonLanResult moonDiscoverLan();
// Sends a local LAN magic packet. The UI must get the user's confirmation first.
MoonReply moonWake(const std::wstring& macAddress);
// Opens the selected host's management UI; never revokes access implicitly.
MoonReply moonManagePairing(const std::wstring& host, int streamPort);
}
