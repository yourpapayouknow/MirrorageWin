#include "moon_discovery.h"
#include <cstdio>

int main() {
    using namespace mrg::moonlan;
    std::array<unsigned char,102> packet{};
    const std::array<unsigned char,6> mac{2,17,34,51,68,85};
    for (auto format:{L"02:11:22:33:44:55",L"02-11-22-33-44-55",L"021122334455"}) {
        if (!makeWakePacket(format,packet)) return 1;
        for(size_t i=0;i<6;++i) if(packet[i]!=255) return 2;
        for(size_t i=0;i<96;++i) if(packet[i+6]!=mac[i%6]) return 3;
    }
    for(auto invalid:{L"",L"00-00-00-00-00-00",L"ff-ff-ff-ff-ff-ff",L"01:11:22:33:44:55",L"02:11-22:33:44:55",L"02:11:22:33:44:G5"})
        if(makeWakePacket(invalid,packet)) return 4;
    if(managementUrl(L"localhost",47989)!=L"https://localhost:47990/" ||
       managementUrl(L"[::1]",48989)!=L"https://[::1]:48990/" ||
       managementUrl(L"fe80::1%12",49989)!=L"https://[fe80::1%2512]:49990/") return 5;
    for(auto bad:{L"user@host",L"foo/route",L"foo?a",L"foo#frag",L"foo&x",L"[abc]",L"foo..x",L"-abc",L"host:443",L"::ffff:invalid"})
        if(!managementUrl(bad,47989).empty()) return 6;
    if(!managementUrl(L"localhost",65535).empty() || !managementUrl(L"localhost",0).empty()) return 7;
    std::puts("Magic packet bytes, MAC and management URL validation passed (offline).");
    return 0;
}
