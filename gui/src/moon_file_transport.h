#pragma once
#include "moon_identity.h"
namespace mrg::moon {
struct FileChannel {
    std::shared_ptr<const void> keepAlive;
    Bio wire;
    Bytes authority, target, client;
};
FileChannel fileChannel(const std::wstring &peer);
} // namespace mrg::moon
