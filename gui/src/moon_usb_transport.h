#pragma once
#include "moon_identity.h"
#include <atomic>
#include <functional>
namespace mrg::moon {
struct UsbChannel { std::shared_ptr<const void> keepAlive; Bio wire; Bytes token; };
UsbChannel usbChannel(const std::wstring& peer);
void relayUsb(BIO* host,BIO* local,const std::wstring& bus,const std::function<void()>& recheck,
              const std::function<void(bool)>& ready,std::atomic<bool>& cancel,const std::string& token);
}
