#include "head.h"
#include "moon_wire.h"
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Data.Json.h>
namespace mrg {
using namespace winrt::Windows::Data::Json;
namespace {
template<typename T> struct Field { const wchar_t* name; T MoonOpts::*value; };
#define MRG_FIELD(k) {L ## #k,&MoonOpts::k}
constexpr Field<int> ns[]={MRG_FIELD(appId),MRG_FIELD(width),MRG_FIELD(height),MRG_FIELD(fps),MRG_FIELD(bitrate),
  MRG_FIELD(output),MRG_FIELD(physicalMode),MRG_FIELD(codec),MRG_FIELD(decoder),MRG_FIELD(window),MRG_FIELD(audio)};
constexpr Field<bool> bs[]={MRG_FIELD(hdr),MRG_FIELD(yuv444),MRG_FIELD(vsync),MRG_FIELD(hostAudio),MRG_FIELD(stats)};
constexpr Field<std::wstring> ss[]={MRG_FIELD(app),MRG_FIELD(displayTarget)};
#undef MRG_FIELD
}
// Only settings travel through the anonymous pipe. Never forward identity material.
std::string moonEncodeSession(const HostPrf& p) {
    const auto& m=p.ml; JsonObject o,opts;
    o.SetNamedValue(L"version",JsonValue::CreateNumberValue(1));
    o.SetNamedValue(L"host",JsonValue::CreateStringValue(p.host));
    if(!p.name.empty())o.SetNamedValue(L"hostLabel",JsonValue::CreateStringValue(p.name));
    o.SetNamedValue(L"port",JsonValue::CreateNumberValue(p.port));
    for(auto f:ns)o.SetNamedValue(f.name,JsonValue::CreateNumberValue(m.*f.value));
    for(auto f:bs)o.SetNamedValue(f.name,JsonValue::CreateBooleanValue(m.*f.value));
    for(auto f:ss)o.SetNamedValue(f.name,JsonValue::CreateStringValue(m.*f.value));
    for(const auto& kv:m.advanced)opts.SetNamedValue(kv.first,JsonValue::CreateStringValue(kv.second));
    o.SetNamedValue(L"advanced",opts);return winrt::to_string(o.Stringify());
}
HostPrf moonDecodeSession(const std::string& wire) {
    if(wire.empty() || wire.size()>65536)throw std::invalid_argument("invalid session length");
    auto o=JsonObject::Parse(winrt::to_hstring(wire));HostPrf p;p.moon=true;auto& m=p.ml;
    auto number=[&](const wchar_t* key){double n=o.GetNamedNumber(key);
        if(!std::isfinite(n)||n<INT_MIN||n>INT_MAX||std::trunc(n)!=n)throw std::invalid_argument("invalid integer");
        return static_cast<int>(n);};
    if(number(L"version")!=1)throw std::invalid_argument("unsupported protocol");
    p.host=o.GetNamedString(L"host").c_str();p.port=number(L"port");
    // Older requests have no alias. Never inherit the Apple profile default.
    p.name=o.GetNamedString(L"hostLabel",L"").c_str();if(p.name.empty())p.name=p.host;
    for(auto f:ns)m.*f.value=number(f.name);
    for(auto f:bs)m.*f.value=o.GetNamedBoolean(f.name);
    for(auto f:ss)m.*f.value=o.GetNamedString(f.name).c_str();
    for(auto&& kv:o.GetNamedObject(L"advanced"))m.advanced.emplace(kv.Key().c_str(),kv.Value().GetString().c_str());
    return p;
}
}
