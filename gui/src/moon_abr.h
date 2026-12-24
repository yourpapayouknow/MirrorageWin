#pragma once
#include <cstdint>
#include <memory>
#include <string>
namespace mrg {
// Owns one bounded ABR HTTPS worker for one running GameStream connection.
// start/tick/stop are called by the connection owner, not renderer/network callbacks.
class MoonAbr final {
public:
    MoonAbr();
    ~MoonAbr();
    MoonAbr(const MoonAbr&) = delete;
    MoonAbr& operator=(const MoonAbr&) = delete;
    void start(const std::wstring& peer, int maxBitrateKbps, bool enabled);
    void tick(uint64_t decodedFrames);
    void stop();
    bool active() const noexcept;
    int currentBitrateKbps() const noexcept;
private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};
}

