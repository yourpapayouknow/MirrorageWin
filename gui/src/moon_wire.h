#pragma once
#include <string>
namespace mrg {
struct HostPrf;
std::string moonEncodeSession(const HostPrf&);
HostPrf moonDecodeSession(const std::string&);
}
