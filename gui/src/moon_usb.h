#pragma once
#include "head.h"
#include <functional>
namespace mrg {
struct UsbDevice { std::wstring bus, instance, name, guid; bool bound=false, attached=false; };
struct UsbInventory { std::vector<UsbDevice> devices; std::wstring issue; };
UsbInventory moonUsbInventory();  // Read only. No installation or service/driver activation.
bool moonUsbBusId(const std::wstring& value);
UsbInventory moonUsbParseDevices(const std::wstring& state);
bool moonUsbImportFor(const std::string& request,const std::wstring& bus);
bool moonUsbImported(const std::string& reply);
// Explicitly selected session device only. Destroying a session always cancels the worker.
class MoonUsbSession {
    std::thread worker; std::atomic<bool> cancel{false}, running{false};
    mutable std::mutex lock; std::wstring status;
public:
    ~MoonUsbSession();
    void requestStop(){cancel=true;}
    void stop();
    void start(const std::wstring& peer, const UsbDevice& chosen);
    bool busy() const {return running.load();}
    std::wstring message() const;
    void report(std::wstring);
};
void moonUsbMenu(HWND owner, MoonUsbSession* session=nullptr, const std::wstring& peer={}, std::function<bool()> ended={});
// Presents the user's explicit approval only; never changes device state by itself.
bool moonUsbConfirm(HWND owner,const UsbDevice& chosen,const std::wstring& peer={},const std::function<bool()>& ended={});
} // namespace mrg
