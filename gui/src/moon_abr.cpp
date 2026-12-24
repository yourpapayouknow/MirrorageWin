#ifndef NOMINMAX
#define NOMINMAX
#endif
#include "mrg_locale.h"
#include "moon_abr.h"
#include "moon_control.h"
#include "moon_diag.h"
#include "Limelight.h"
#include <winrt/Windows.Data.Json.h>
#include <roapi.h>
#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <limits>
#include <sstream>
#include <locale>
#include <mutex>
#include <optional>
#include <thread>

namespace mrg {
namespace {
using namespace winrt::Windows::Data::Json;
using Clock = std::chrono::steady_clock;
constexpr auto feedbackInterval = std::chrono::seconds(3);

struct Sample {
    RTP_VIDEO_STATS packets{};
    uint64_t decoded{};
    uint32_t rtt{};
    Clock::time_point when{};
};

std::optional<JsonObject> parseObject(const std::string& raw) {
    try {
        // Get a fresh factory for this session's COM apartment, rather than
        // retaining a C++/WinRT static activation factory across worker teardown.
        winrt::hstring className{L"Windows.Data.Json.JsonObject"};
        IJsonObjectStatics factory{nullptr};
        winrt::check_hresult(RoGetActivationFactory(
            reinterpret_cast<HSTRING>(winrt::get_abi(className)),
            reinterpret_cast<const IID&>(winrt::guid_of<IJsonObjectStatics>()),
            winrt::put_abi(factory)));
        return factory.Parse(winrt::to_hstring(raw));
    } catch (...) {}
    return {};
}
bool flag(const JsonObject &o,const wchar_t* key) {
    try { return o.GetNamedBoolean(key, false); }
    catch (...) { return false; }
}
int integer(const JsonObject &o,const wchar_t* key,int fallback=0) {
    try {
        const double val=o.GetNamedNumber(key, fallback);
        if (std::isfinite(val) && val>0 && val<=std::numeric_limits<int>::max())
            return static_cast<int>(val);
    } catch (...) {}
    return fallback;
}
std::string configureBody(int cap) {
    return R"({"enabled":true,"minBitrate":0,"maxBitrate":)" + std::to_string(cap) + R"(,"mode":"balanced"})";
}
// Adapted from the Sunshine ABR wire contract used by Moonlight V+
// qiin2333/moonlight-qt v6.6.1 app/backend/nvhttp.cpp and app/streaming/session.cpp.
// Counter arithmetic intentionally uses unsigned wraparound (RTP counters are uint32).
std::optional<std::string> feedbackBody(const Sample& prev,const Sample& cur,int rate) {
    const double seconds=std::chrono::duration<double>(cur.when-prev.when).count();
    if (seconds<=0.0 || cur.decoded<prev.decoded) return {};
    const auto& a=prev.packets; const auto& b=cur.packets;
    const uint64_t video=uint32_t(b.packetCountVideo-a.packetCountVideo);
    const uint64_t fec=uint32_t(b.packetCountFec-a.packetCountFec);
    const uint64_t fecFailed=uint32_t(b.packetCountFecFailed-a.packetCountFecFailed);
    const uint64_t oos=uint32_t(b.packetCountOOS-a.packetCountOOS);
    const uint64_t invalid=uint32_t(b.packetCountInvalid-a.packetCountInvalid);
    const uint64_t fecInvalid=uint32_t(b.packetCountFecInvalid-a.packetCountFecInvalid);
    // Use the upstream loss indicator estimate based on actual common-c counters.
    // It is not exact per-packet loss: OOS/invalid and FEC failures can overlap.
    const uint64_t total=video+fec;
    const double loss=total ? std::min(100.0,double(fecFailed+oos+invalid+fecInvalid)*100.0/double(total)) : 0.0;
    const auto dropped=std::min<uint64_t>(fecFailed+oos+invalid,std::numeric_limits<int>::max());
    const double fps=double(cur.decoded-prev.decoded)/seconds;
    std::ostringstream body;
    body.imbue(std::locale::classic());
    body << "{\"packetLoss\":" << loss
         << ",\"rttMs\":" << cur.rtt
         << ",\"decodeFps\":" << fps
         << ",\"droppedFrames\":" << dropped
         << ",\"currentBitrate\":" << rate << "}";
    return body.str();
}
} // namespace

struct MoonAbr::Impl {
    std::thread worker;
    std::mutex mutex;
    std::condition_variable cv;
    std::optional<Sample> pending;
    std::atomic<bool> enabled{false},stopping{true};
    std::atomic<int> currentRate{0};
    Clock::time_point nextSample{};
    std::wstring peer;
    int cap{};
    bool request(const std::string& path,const std::string& body,std::string& response) {
        return moonAbr(peer,path,body,response).ok;
    }

    void run() noexcept {
        struct Apartment { HRESULT hr=RoInitialize(RO_INIT_MULTITHREADED); ~Apartment(){if(SUCCEEDED(hr)) RoUninitialize();} } apartment;
        if (FAILED(apartment.hr)) return;
        bool cleanup=false; // set if an enable request might have changed the server
        try {
            std::string raw;
            if (stopping.load()) return;
            const bool reached=request("api/abr/capabilities","",raw);
            const auto caps=reached ? parseObject(raw) : std::nullopt;
            if (!caps || !flag(*caps,L"supported") || stopping.load()) {
                if (!stopping.load()) moonDiagNotice(tr(L"主机未提供自适应码率，本次沿用设定码率",L"Host adaptive bitrate unavailable. Using the configured bitrate."));
                return;
            }
            const int hostCap=integer(*caps,L"hostMaxBitrate",cap);
            const int maxRate=std::min(cap,hostCap);
            const auto body=configureBody(maxRate);
            if (stopping.load()) return;
            cleanup=true; // even a timed-out enable may have taken effect
            const bool configured=request("api/abr",body,raw);
            const auto config=configured ? parseObject(raw) : std::nullopt;
            if (config && flag(*config,L"success")) {
                currentRate.store(integer(*config,L"initialBitrate",maxRate));
                {
                    std::lock_guard<std::mutex> lock(mutex);
                    if (!stopping.load()) enabled.store(true);
                }
                std::optional<Sample> previous;
                unsigned failures=0;
                while (!stopping.load()) {
                    std::optional<Sample> item;
                    {
                        std::unique_lock<std::mutex> lock(mutex);
                        cv.wait(lock,[&]{return stopping.load() || pending.has_value();});
                        if (stopping.load()) break;
                        item=std::move(pending); pending.reset();
                    }
                    if (!previous) { previous=item; continue; }
                    const auto metrics=feedbackBody(*previous,*item,currentRate.load());
                    previous=item;
                    if (!metrics || stopping.load()) continue;
                    if (request("api/abr/feedback",*metrics,raw)) {
                        const auto info=parseObject(raw);
                        if (info) { currentRate.store(integer(*info,L"newBitrate",currentRate.load())); failures=0; continue; }
                    }
                    if (++failures==3 && !stopping.load()) moonDiagNotice(tr(L"主机连续三次未确认码率反馈，正在重试",L"The host has not confirmed bitrate feedback. Retrying."));
                }
            } else {
                if (!stopping.load()) moonDiagNotice(tr(L"主机未确认开启自适应码率",L"The host did not confirm adaptive bitrate."));
                // An explicit boolean false means the host rejected the change.
                // Empty/malformed response is ambiguous, so still disable on exit.
                if (config) { try { cleanup=config->GetNamedBoolean(L"success"); } catch (...) {} }
            }
        } catch (...) { /* An optional host feature cannot terminate the stream. */ }
        enabled.store(false);
        if (cleanup) {
            try {
                std::string raw;
                request("api/abr",R"({"enabled":false})",raw);
            } catch (...) {}
        }
    }
};
MoonAbr::MoonAbr():impl_(std::make_unique<Impl>()) {}
MoonAbr::~MoonAbr(){ stop(); }

void MoonAbr::start(const std::wstring& peer,int maxBitrateKbps,bool enabled) {
    stop();
    if (!enabled || peer.empty() || maxBitrateKbps<=0) return;
    auto& i=*impl_;
    i.peer=peer; i.cap=maxBitrateKbps; i.currentRate.store(maxBitrateKbps); i.nextSample={};
    i.stopping.store(false);
    try { i.worker=std::thread([&i]{i.run();}); }
    catch (...) { i.stopping.store(true); i.currentRate.store(0); }
}
void MoonAbr::tick(uint64_t decodedFrames) {
    auto& i=*impl_;
    if (!i.enabled.load() || i.stopping.load()) return;
    const auto now=Clock::now();
    if (now<i.nextSample) return;
    i.nextSample=now+feedbackInterval;
    const RTP_VIDEO_STATS* stats=LiGetRTPVideoStats();
    if (!stats) return;
    Sample sample{};
    sample.packets=*stats;
    sample.decoded=decodedFrames;
    sample.when=now;
    uint32_t variance=0;
    LiGetEstimatedRttInfo(&sample.rtt,&variance);
    {
        std::lock_guard<std::mutex> lock(i.mutex);
        i.pending=sample; // replace stale pending cumulative snapshot; no task queue
    }
    i.cv.notify_one();
}
void MoonAbr::stop() {
    auto& i=*impl_;
    {
        // Match waiter predicate and notification under the same mutex.
        std::lock_guard<std::mutex> lock(i.mutex);
        i.enabled.store(false); i.stopping.store(true);
    }
    i.cv.notify_one();
    if (i.worker.joinable()) i.worker.join(); // only bounded HTTPS calls are outstanding
    {
        std::lock_guard<std::mutex> lock(i.mutex);
        i.pending.reset();
    }
    i.currentRate.store(0);
}
bool MoonAbr::active() const noexcept { return impl_->enabled.load(); }
int MoonAbr::currentBitrateKbps() const noexcept { return impl_->currentRate.load(); }
} // namespace mrg

