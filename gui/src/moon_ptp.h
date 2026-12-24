#pragma once
// Windows Precision Touchpad Raw Input HID parser adapted from Moonlight V+
// v6.6.1 app/streaming/input/wintouchpad.cpp (GPL-3.0), qiin2333/moonlight-qt.
// The upstream report decoder is retained; SDL/Qt integration is replaced
// with a foreground-only HWND and direct Moonlight common-c wire frames.
#include <hidsdi.h>
#include <hidusage.h>
#include <unordered_map>
#include <functional>
#include <cstddef>
namespace mrg::ptp {
constexpr int MAX_TOUCHPAD_FRAME_CONTACTS=5;
#ifndef HID_USAGE_DIGITIZER_CONTACT_IDENTIFIER
#define HID_USAGE_DIGITIZER_CONTACT_IDENTIFIER ((USAGE) 0x51)
#endif
#ifndef HID_USAGE_DIGITIZER_CONTACT_COUNT
#define HID_USAGE_DIGITIZER_CONTACT_COUNT ((USAGE) 0x54)
#endif
#ifndef HID_USAGE_DIGITIZER_SCAN_TIME
#define HID_USAGE_DIGITIZER_SCAN_TIME ((USAGE) 0x56)
#endif
#ifndef HID_USAGE_DIGITIZER_CONFIDENCE
#define HID_USAGE_DIGITIZER_CONFIDENCE ((USAGE) 0x47)
#endif
#ifndef HID_USAGE_BUTTON_1
#define HID_USAGE_BUTTON_1 ((USAGE) 0x01)
#endif

namespace {

struct RawContact
{
    uint32_t pointerId;
    float x;
    float y;
    float pressure;
    bool touching;
};

struct PartialContact
{
    bool hasTipSwitch = false;
    bool tipSwitch = false;
    bool hasConfidence = false;
    bool confidence = false;
    bool hasPointerId = false;
    bool hasX = false;
    bool hasY = false;
    bool hasPressure = false;
    uint32_t pointerId = 0;
    ULONG x = 0;
    ULONG y = 0;
    LONG xMin = 0;
    LONG xMax = 0;
    LONG yMin = 0;
    LONG yMax = 0;
    ULONG pressure = 0;
    LONG pressureMin = 0;
    LONG pressureMax = 0;
};

struct ParsedReport
{
    bool hasContactCount = false;
    uint32_t contactCount = 0;
    bool hasScanTime = false;
    uint32_t scanTime = 0;
    bool hasButtonState = false;
    bool buttonDown = false;
    std::vector<RawContact> contacts;
};

template <typename T>
static bool capContainsUsage(const T& cap, USAGE usage)
{
    if (cap.IsRange) {
        return usage >= cap.Range.UsageMin && usage <= cap.Range.UsageMax;
    }

    return cap.NotRange.Usage == usage;
}

static float normalizeAxis(ULONG value, LONG minimum, LONG maximum)
{
    if (maximum <= minimum) {
        return 0.0f;
    }

    double normalized = (static_cast<double>(value) - minimum) /
                        (static_cast<double>(maximum) - minimum);
    return static_cast<float>(std::clamp(normalized, 0.0, 1.0));
}

static uint16_t physicalDimensionMm(const HIDP_VALUE_CAPS& cap)
{
    const int64_t physicalExtent = static_cast<int64_t>(cap.PhysicalMax) -
            static_cast<int64_t>(cap.PhysicalMin);
    if (physicalExtent <= 0) {
        return 0;
    }

    // HID unit nibbles encode the unit system followed by exponents for
    // length, mass, time, temperature, current, and luminous intensity.
    // Touchpad X/Y axes are lengths, normally reported in centimetres (SI
    // Linear) or inches (English Linear).
    const ULONG units = cap.Units;
    const ULONG unitSystem = units & 0xF;
    const int lengthExponent = static_cast<int>((units >> 4) & 0xF);
    if ((unitSystem != 1 && unitSystem != 3) || lengthExponent != 1 ||
            (units & ~static_cast<ULONG>(0xFF)) != 0) {
        return 0;
    }

    int unitExponent = static_cast<int>(cap.UnitsExp & 0xF);
    if (unitExponent & 0x8) {
        unitExponent -= 16;
    }

    const double millimetresPerUnit = unitSystem == 1 ? 10.0 : 25.4;
    const double millimetres = static_cast<double>(physicalExtent) *
            std::pow(10.0, unitExponent) * millimetresPerUnit;
    if (!std::isfinite(millimetres) || millimetres <= 0.0) {
        return 0;
    }

    return static_cast<uint16_t>(std::lround(
            std::clamp(millimetres, 1.0, static_cast<double>(UINT16_MAX))));
}

}
class WindowsPtp {
public:
    struct DeviceState
    {
        HANDLE handle = nullptr;
        std::vector<BYTE> preparsedData;
        std::vector<HIDP_BUTTON_CAPS> buttonCaps;
        std::vector<HIDP_VALUE_CAPS> valueCaps;
        uint32_t pendingContactCount = 0;
        bool pendingFrame = false;
        uint32_t pendingScanTime = 0;
        bool pendingHasScanTime = false;
        uint32_t completedScanTime = 0;
        bool completedHasScanTime = false;
        bool buttonDown = false;
        uint16_t widthMm = 0;
        uint16_t heightMm = 0;
        std::map<uint32_t, RawContact> pendingContacts;

        PHIDP_PREPARSED_DATA preparsed() const
        {
            return reinterpret_cast<PHIDP_PREPARSED_DATA>(
                    const_cast<BYTE*>(preparsedData.data()));
        }
    };
    bool available() {
        UINT n=0;
        if(GetRawInputDeviceList(nullptr,&n,sizeof(RAWINPUTDEVICELIST))==0&&n&&n<=4096){
            std::vector<RAWINPUTDEVICELIST> list(n);
            if(GetRawInputDeviceList(list.data(),&n,sizeof(RAWINPUTDEVICELIST))!=UINT(-1)){
                for(UINT i=0;i<n;++i){
                    if(list[i].dwType!=RIM_TYPEHID)continue;
                    RID_DEVICE_INFO info{sizeof(info)};UINT bytes=sizeof(info);
                    if(GetRawInputDeviceInfoW(list[i].hDevice,RIDI_DEVICEINFO,&info,&bytes)==UINT(-1))continue;
                    if(info.hid.usUsagePage==HID_USAGE_PAGE_DIGITIZER&&info.hid.usUsage==HID_USAGE_DIGITIZER_TOUCH_PAD)return true;
                }
            }
        }
        UINT count=0;
        if(GetPointerDevices(&count,nullptr)&&count&&count<=4096){
            std::vector<POINTER_DEVICE_INFO> list(count);
            if(GetPointerDevices(&count,list.data())){
                for(UINT i=0;i<count;++i)if(list[i].pointerDeviceType==POINTER_DEVICE_TYPE_TOUCH_PAD)return true;
            }
        }
        return false;
    }
    bool start(HWND w,std::function<void(int)> sink,std::function<void(bool)> mouseButton) {
        if(window)return true;
        auto flags=LiGetHostFeatureFlags();
        frameMode=(flags&LI_FF_TOUCHPAD_FRAME_EVENTS)!=0;
        individualMode=(flags&LI_FF_TOUCHPAD_EVENTS)!=0;
        if((!frameMode&&!individualMode)||!available())return false;
        RAWINPUTDEVICE device{HID_USAGE_PAGE_DIGITIZER,HID_USAGE_DIGITIZER_TOUCH_PAD,RIDEV_DEVNOTIFY,w};
        if(!RegisterRawInputDevices(&device,1,sizeof(device)))return false;
        window=w;reportResult=std::move(sink);fallbackButton=std::move(mouseButton);
        return true;
    }
    void stop(){
        if(!window)return;
        cancel();
        RAWINPUTDEVICE device{HID_USAGE_PAGE_DIGITIZER,HID_USAGE_DIGITIZER_TOUCH_PAD,RIDEV_REMOVE,nullptr};
        RegisterRawInputDevices(&device,1,sizeof(device));
        devices.clear();window=nullptr;reportResult={};fallbackButton={};
    }
    bool suppressMouse()const{
        if(!window||(!frameMode&&!individualMode)||!lastFrame||GetTickCount64()-lastFrame>150)return false;
        INPUT_MESSAGE_SOURCE src{};
        return GetCurrentInputMessageSource(&src)&&src.deviceType==IMDT_TOUCHPAD;
    }
    void message(UINT msg,WPARAM w,LPARAM l){
        if(!window||GetForegroundWindow()!=window)return;
        if(msg==WM_INPUT)handleRawInput(reinterpret_cast<HRAWINPUT>(l));
        else if(msg==WM_INPUT_DEVICE_CHANGE){
            auto id=reinterpret_cast<uintptr_t>(reinterpret_cast<HANDLE>(l));
            if(w==GIDC_REMOVAL&&activeDevice==id)cancel();
            devices.erase(id);
        }
    }
private:
    HWND window=nullptr;
    bool frameMode=false,individualMode=false,fallbackDown=false;
    uint64_t activeDevice=0,lastFrame=0;
    uint16_t padWidth=0,padHeight=0;
    std::map<uint32_t,RawContact> active;
    std::function<void(int)> reportResult;
    std::function<void(bool)> fallbackButton;
    std::unordered_map<uintptr_t,std::unique_ptr<DeviceState>> devices;
    void mouse(bool down){
        if(fallbackDown==down)return;
        fallbackDown=down;if(fallbackButton)fallbackButton(down);
    }
    void emit(const std::vector<std::pair<int,RawContact>>& v,bool button){
        for(size_t begin=0;begin<v.size();begin+=MAX_TOUCHPAD_FRAME_CONTACTS){
            size_t n=std::min(size_t(MAX_TOUCHPAD_FRAME_CONTACTS),v.size()-begin);
            std::array<uint8_t,MAX_TOUCHPAD_FRAME_CONTACTS> kinds{};
            std::array<uint32_t,MAX_TOUCHPAD_FRAME_CONTACTS> ids{};
            std::array<float,MAX_TOUCHPAD_FRAME_CONTACTS> x{},y{},pressure{};
            for(size_t i=0;i<n;++i){const auto& c=v[begin+i];kinds[i]=static_cast<uint8_t>(c.first);ids[i]=c.second.pointerId;x[i]=c.second.x;y[i]=c.second.y;pressure[i]=c.second.pressure;}
            uint8_t b=button?LI_TOUCHPAD_BUTTON_PRIMARY:0;
            if(frameMode){
                int rc=LiSendTouchpadFrameEvent(static_cast<uint8_t>(n),kinds.data(),ids.data(),x.data(),y.data(),pressure.data(),LI_ROT_UNKNOWN,padWidth,padHeight,b);
                if(reportResult)reportResult(rc);
                if(rc!=LI_ERR_UNSUPPORTED)continue;
                frameMode=false;
            }
            if(individualMode)for(size_t i=0;i<n;++i){
                int rc=LiSendTouchpadEvent(kinds[i],ids[i],x[i],y[i],pressure[i],0,0,LI_ROT_UNKNOWN,padWidth,padHeight,b);
                if(reportResult)reportResult(rc);
                if(rc==LI_ERR_UNSUPPORTED){individualMode=false;break;}
            }
        }
    }
    void cancel(){
        std::vector<std::pair<int,RawContact>> changes;
        for(auto const& c:active)changes.emplace_back(LI_TOUCH_EVENT_CANCEL,c.second);
        emit(changes,false);active.clear();mouse(false);activeDevice=0;lastFrame=0;
    }
    void handleFrame(uint64_t deviceId,const uint32_t* ids,const float* x,const float* y,const float* pressure,const uint8_t* touching,int count,bool whole,bool button,uint16_t width,uint16_t height){
        if(!frameMode&&!individualMode)return;
        bool hasContact=false;
        for(int i=0;i<count;++i)if(touching[i])hasContact=true;
        if(activeDevice&&activeDevice!=deviceId){
            if(!hasContact&&!button)return;
            cancel();
        }
        if(!activeDevice&&!hasContact&&!button)return;
        activeDevice=deviceId;lastFrame=GetTickCount64();padWidth=width;padHeight=height;
        if(fallbackDown&&!button)mouse(false);
        else if(button&&!fallbackDown&&!(whole?hasContact:!active.empty()))mouse(true);
        if(!whole){
            std::vector<std::pair<int,RawContact>> changes;
            for(auto const& c:active)changes.emplace_back(LI_TOUCH_EVENT_MOVE,c.second);
            emit(changes,button&&!fallbackDown);if(active.empty()&&!button)activeDevice=0;return;
        }
        std::map<uint32_t,RawContact> next;
        std::vector<std::pair<int,RawContact>> ups,downMove;
        for(int i=0;i<count&&i<MAX_TOUCHPAD_FRAME_CONTACTS;++i)if(touching[i]){
            RawContact contact{ids[i],x[i],y[i],pressure[i],true};
            next.emplace(ids[i],contact);
            downMove.emplace_back(active.count(ids[i])?LI_TOUCH_EVENT_MOVE:LI_TOUCH_EVENT_DOWN,contact);
        }
        for(auto const& c:active)if(!next.count(c.first))ups.emplace_back(LI_TOUCH_EVENT_UP,c.second);
        emit(ups,button&&!fallbackDown);emit(downMove,button&&!fallbackDown);
        active=std::move(next);if(active.empty()&&!button)activeDevice=0;
    }
    std::unique_ptr<DeviceState> createDeviceState(HANDLE device)
    {
        UINT preparsedSize = 0;
        UINT queried = GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA,
                                              nullptr, &preparsedSize);
        if (queried == static_cast<UINT>(-1) || preparsedSize == 0 || preparsedSize > 65536) {
            return nullptr;
        }

        auto state = std::make_unique<DeviceState>();
        state->handle = device;
        state->preparsedData.resize(preparsedSize);
        UINT copiedSize = preparsedSize;
        UINT copied = GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA,
                                             state->preparsedData.data(), &copiedSize);
        if (copied == static_cast<UINT>(-1) || copied == 0 ||
                copied != copiedSize || copied > state->preparsedData.size()) {
            return nullptr;
        }
        state->preparsedData.resize(copied);

        HIDP_CAPS caps = {};
        if (HidP_GetCaps(state->preparsed(), &caps) != HIDP_STATUS_SUCCESS ||
                caps.UsagePage != HID_USAGE_PAGE_DIGITIZER ||
                caps.Usage != HID_USAGE_DIGITIZER_TOUCH_PAD) {
            return nullptr;
        }

        if (caps.NumberInputButtonCaps > 0) {
            USHORT buttonCapsLength = caps.NumberInputButtonCaps;
            state->buttonCaps.resize(buttonCapsLength);
            if (HidP_GetButtonCaps(HidP_Input, state->buttonCaps.data(),
                                   &buttonCapsLength, state->preparsed()) != HIDP_STATUS_SUCCESS) {
                return nullptr;
            }
            state->buttonCaps.resize(buttonCapsLength);
        }

        USHORT valueCapsLength = caps.NumberInputValueCaps;
        if (valueCapsLength == 0) {
            return nullptr;
        }
        state->valueCaps.resize(valueCapsLength);
        if (HidP_GetValueCaps(HidP_Input, state->valueCaps.data(),
                              &valueCapsLength, state->preparsed()) != HIDP_STATUS_SUCCESS) {
            return nullptr;
        }
        state->valueCaps.resize(valueCapsLength);

        for (const HIDP_VALUE_CAPS& cap : state->valueCaps) {
            if (cap.UsagePage != HID_USAGE_PAGE_GENERIC || cap.LinkCollection == 0) {
                continue;
            }

            if (state->widthMm == 0 && capContainsUsage(cap, HID_USAGE_GENERIC_X)) {
                state->widthMm = physicalDimensionMm(cap);
            }
            if (state->heightMm == 0 && capContainsUsage(cap, HID_USAGE_GENERIC_Y)) {
                state->heightMm = physicalDimensionMm(cap);
            }
        }

        return state;
    }

    DeviceState* getDeviceState(HANDLE device)
    {
        uintptr_t key = reinterpret_cast<uintptr_t>(device);
        auto existing = devices.find(key);
        if (existing != devices.end()) {
            return existing->second.get();
        }

        std::unique_ptr<DeviceState> state = createDeviceState(device);
        DeviceState* result = state.get();
        // Cache failures too. Otherwise an unsupported device would repeat the
        // full HID capability query for every raw input report.
        devices.emplace(key, std::move(state));
        return result;
    }

    bool parseReport(DeviceState& device, const BYTE* report,
                     ULONG reportLength, ParsedReport& parsed)
    {
        std::map<USHORT, PartialContact> partialContacts;
        bool anyValue = false;

        for (const HIDP_BUTTON_CAPS& cap : device.buttonCaps) {
            if (cap.ReportID != 0 &&
                    (reportLength == 0 || report[0] != cap.ReportID)) {
                continue;
            }

            const bool isTouchpadButton = cap.UsagePage == HID_USAGE_PAGE_BUTTON &&
                    capContainsUsage(cap, HID_USAGE_BUTTON_1);
            const bool isTipSwitch = cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                    cap.LinkCollection != 0 &&
                    capContainsUsage(cap, HID_USAGE_DIGITIZER_TIP_SWITCH);
            const bool isConfidence = cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                    cap.LinkCollection != 0 &&
                    capContainsUsage(cap, HID_USAGE_DIGITIZER_CONFIDENCE);
            if (!isTouchpadButton && !isTipSwitch && !isConfidence) {
                continue;
            }

            USAGE usages[16];
            ULONG usageCount = static_cast<ULONG>(std::size(usages));
            NTSTATUS status = HidP_GetUsages(
                    HidP_Input, cap.UsagePage, cap.LinkCollection,
                    usages, &usageCount, device.preparsed(),
                    reinterpret_cast<PCHAR>(const_cast<BYTE*>(report)), reportLength);
            if (status != HIDP_STATUS_SUCCESS) {
                continue;
            }

            auto isPressed = [&](USAGE usage) {
                return std::find(usages, usages + usageCount, usage) !=
                        usages + usageCount;
            };
            anyValue = true;
            if (isTouchpadButton) {
                parsed.hasButtonState = true;
                parsed.buttonDown = isPressed(HID_USAGE_BUTTON_1);
            }
            if (isTipSwitch) {
                PartialContact& partial = partialContacts[cap.LinkCollection];
                partial.hasTipSwitch = true;
                partial.tipSwitch = isPressed(HID_USAGE_DIGITIZER_TIP_SWITCH);
            }
            if (isConfidence) {
                PartialContact& partial = partialContacts[cap.LinkCollection];
                partial.hasConfidence = true;
                partial.confidence = isPressed(HID_USAGE_DIGITIZER_CONFIDENCE);
            }
        }

        for (const HIDP_VALUE_CAPS& cap : device.valueCaps) {
            if (cap.ReportID != 0 &&
                    (reportLength == 0 || report[0] != cap.ReportID)) {
                continue;
            }

            auto parseUsage = [&](USAGE usage) {
                if (!capContainsUsage(cap, usage)) {
                    return;
                }

                ULONG value = 0;
                if (HidP_GetUsageValue(HidP_Input, cap.UsagePage,
                                       cap.LinkCollection, usage, &value,
                                       device.preparsed(),
                                       reinterpret_cast<PCHAR>(const_cast<BYTE*>(report)),
                                       reportLength) != HIDP_STATUS_SUCCESS) {
                    return;
                }

                anyValue = true;
                if (cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                        usage == HID_USAGE_DIGITIZER_CONTACT_COUNT) {
                    parsed.hasContactCount = true;
                    parsed.contactCount = value;
                }
                else if (cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                         usage == HID_USAGE_DIGITIZER_SCAN_TIME) {
                    parsed.hasScanTime = true;
                    parsed.scanTime = value;
                }
                else if (cap.LinkCollection != 0) {
                    PartialContact& partial = partialContacts[cap.LinkCollection];
                    if (cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                            usage == HID_USAGE_DIGITIZER_CONTACT_IDENTIFIER) {
                        partial.hasPointerId = true;
                        partial.pointerId = value;
                    }
                    else if (cap.UsagePage == HID_USAGE_PAGE_DIGITIZER &&
                             usage == HID_USAGE_DIGITIZER_TIP_PRESSURE) {
                        partial.hasPressure = true;
                        partial.pressure = value;
                        partial.pressureMin = cap.LogicalMin;
                        partial.pressureMax = cap.LogicalMax;
                    }
                    else if (cap.UsagePage == HID_USAGE_PAGE_GENERIC &&
                             usage == HID_USAGE_GENERIC_X) {
                        partial.hasX = true;
                        partial.x = value;
                        partial.xMin = cap.LogicalMin;
                        partial.xMax = cap.LogicalMax;
                    }
                    else if (cap.UsagePage == HID_USAGE_PAGE_GENERIC &&
                             usage == HID_USAGE_GENERIC_Y) {
                        partial.hasY = true;
                        partial.y = value;
                        partial.yMin = cap.LogicalMin;
                        partial.yMax = cap.LogicalMax;
                    }
                }
            };

            if (cap.UsagePage == HID_USAGE_PAGE_DIGITIZER) {
                if (cap.LinkCollection == 0) {
                    parseUsage(HID_USAGE_DIGITIZER_CONTACT_COUNT);
                    parseUsage(HID_USAGE_DIGITIZER_SCAN_TIME);
                }
                else {
                    parseUsage(HID_USAGE_DIGITIZER_CONTACT_IDENTIFIER);
                    parseUsage(HID_USAGE_DIGITIZER_TIP_PRESSURE);
                }
            }
            else if (cap.UsagePage == HID_USAGE_PAGE_GENERIC &&
                     cap.LinkCollection != 0) {
                parseUsage(HID_USAGE_GENERIC_X);
                parseUsage(HID_USAGE_GENERIC_Y);
            }
        }

        for (const auto& entry : partialContacts) {
            const PartialContact& partial = entry.second;
            if (!partial.hasPointerId || !partial.hasX || !partial.hasY) {
                continue;
            }

            // Contacts rejected by Tip Switch or Confidence still participate
            // in Contact Count and frame completion so an Up event is emitted.
            parsed.contacts.push_back({
                partial.pointerId,
                normalizeAxis(partial.x, partial.xMin, partial.xMax),
                normalizeAxis(partial.y, partial.yMin, partial.yMax),
                partial.hasPressure ?
                    normalizeAxis(partial.pressure, partial.pressureMin, partial.pressureMax) :
                    0.0f,
                (!partial.hasTipSwitch || partial.tipSwitch) &&
                    (!partial.hasConfidence || partial.confidence),
            });
        }

        return anyValue;
    }

    void consumeReport(DeviceState& device, const BYTE* report, ULONG reportLength)
    {
        ParsedReport parsed;
        if (!parseReport(device, report, reportLength, parsed)) {
            return;
        }

        if (parsed.hasButtonState) {
            device.buttonDown = parsed.buttonDown;
        }

        auto forwardButtonState = [&]() {
            handleFrame(
                    reinterpret_cast<uint64_t>(device.handle),
                    nullptr, nullptr, nullptr, nullptr, nullptr, 0,
                    false, device.buttonDown, device.widthMm, device.heightMm);
        };

        if (!parsed.hasContactCount && !device.pendingFrame) {
            if (parsed.hasButtonState) {
                forwardButtonState();
            }
            return;
        }

        const bool samePendingScan = device.pendingFrame &&
                (!parsed.hasScanTime || !device.pendingHasScanTime ||
                 parsed.scanTime == device.pendingScanTime);
        const bool sameCompletedScan = !device.pendingFrame &&
                parsed.hasScanTime && device.completedHasScanTime &&
                parsed.scanTime == device.completedScanTime;
        const bool zeroCountContinuation = parsed.hasContactCount &&
                parsed.contactCount == 0 && samePendingScan;

        // Ignore continuation reports that arrive after the local five-contact
        // limit completed this scan. A real all-up frame has a new scan time.
        if (parsed.hasContactCount && parsed.contactCount == 0 && sameCompletedScan) {
            if (parsed.hasButtonState) {
                forwardButtonState();
            }
            return;
        }

        bool startsNewFrame = !device.pendingFrame && parsed.hasContactCount;
        if (parsed.hasContactCount && parsed.hasScanTime && device.pendingHasScanTime &&
                parsed.scanTime != device.pendingScanTime) {
            startsNewFrame = true;
        }
        if (startsNewFrame) {
            device.pendingContacts.clear();
            device.pendingContactCount = parsed.contactCount;
            device.pendingFrame = true;
            device.pendingHasScanTime = parsed.hasScanTime;
            device.pendingScanTime = parsed.scanTime;
        }
        else if (parsed.hasContactCount && !zeroCountContinuation) {
            device.pendingContactCount = parsed.contactCount;
        }

        const size_t expectedContacts = std::min<size_t>(
                device.pendingContactCount, MAX_TOUCHPAD_FRAME_CONTACTS);
        for (const RawContact& contact : parsed.contacts) {
            // Parallel reports leave the logical collections after Contact
            // Count invalid. Hybrid reports use all collections until the
            // total declared by the first report has been accumulated.
            if (device.pendingContacts.size() >= expectedContacts) {
                break;
            }

            // Contact IDs are unique within a hardware frame. Keeping the
            // first occurrence prevents an unused parallel-report slot (often
            // zero-filled with Contact ID 0 and Tip clear) from overwriting the
            // real first contact, which also commonly uses ID 0.
            device.pendingContacts.emplace(contact.pointerId, contact);
        }

        if (expectedContacts == 0 ||
                device.pendingContacts.size() >= expectedContacts) {
            std::vector<uint32_t> pointerIds;
            std::vector<float> x;
            std::vector<float> y;
            std::vector<float> pressure;
            std::vector<uint8_t> touching;
            size_t count = expectedContacts;
            pointerIds.reserve(count);
            x.reserve(count);
            y.reserve(count);
            pressure.reserve(count);
            touching.reserve(count);

            for (const auto& entry : device.pendingContacts) {
                if (pointerIds.size() >= count) {
                    break;
                }
                pointerIds.push_back(entry.second.pointerId);
                x.push_back(entry.second.x);
                y.push_back(entry.second.y);
                pressure.push_back(entry.second.pressure);
                touching.push_back(entry.second.touching ? 1 : 0);
            }

            handleFrame(
                    reinterpret_cast<uint64_t>(device.handle),
                    pointerIds.data(), x.data(), y.data(), pressure.data(),
                    touching.data(),
                    static_cast<int>(pointerIds.size()), true,
                    device.buttonDown, device.widthMm, device.heightMm);
            device.completedHasScanTime = device.pendingHasScanTime;
            device.completedScanTime = device.pendingScanTime;
            device.pendingContacts.clear();
            device.pendingContactCount = 0;
            device.pendingFrame = false;
            device.pendingHasScanTime = false;
        }
    }

    void handleRawInput(HRAWINPUT rawInputHandle)
    {
        RAWINPUTHEADER header = {};
        UINT headerSize = sizeof(header);
        UINT headerBytes = GetRawInputData(rawInputHandle, RID_HEADER, &header,
                                           &headerSize, sizeof(header));
        if (headerBytes != sizeof(header) || header.dwType != RIM_TYPEHID) {
            return;
        }

        DeviceState* device = getDeviceState(header.hDevice);
        if (!device) {
            return;
        }

        UINT rawInputSize = 0;
        if (GetRawInputData(rawInputHandle, RID_INPUT, nullptr, &rawInputSize,
                            sizeof(RAWINPUTHEADER)) != 0 || rawInputSize == 0 || rawInputSize > 65536) {
            return;
        }

        std::vector<BYTE> rawInputData(rawInputSize);
        UINT copiedSize = rawInputSize;
        UINT copied = GetRawInputData(rawInputHandle, RID_INPUT, rawInputData.data(),
                                      &copiedSize, sizeof(RAWINPUTHEADER));
        if (copied == static_cast<UINT>(-1) || copied != copiedSize) {
            return;
        }

        constexpr size_t rawHidDataOffset =
                offsetof(RAWINPUT, data) + offsetof(RAWHID, bRawData);
        if (copiedSize < rawHidDataOffset) {
            return;
        }

        RAWINPUT* rawInput = reinterpret_cast<RAWINPUT*>(rawInputData.data());
        if (rawInput->header.dwType != RIM_TYPEHID ||
                rawInput->data.hid.dwSizeHid == 0 ||
                rawInput->data.hid.dwCount == 0) {
            return;
        }

        const size_t availableReportBytes = copiedSize - rawHidDataOffset;
        if (rawInput->data.hid.dwCount >
                availableReportBytes / rawInput->data.hid.dwSizeHid) {
            return;
        }

        const BYTE* report = rawInput->data.hid.bRawData;
        for (DWORD i = 0; i < rawInput->data.hid.dwCount; i++) {
            consumeReport(*device, report, rawInput->data.hid.dwSizeHid);
            report += rawInput->data.hid.dwSizeHid;
        }
    }

};
}
