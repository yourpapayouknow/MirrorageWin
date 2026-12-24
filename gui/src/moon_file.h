#pragma once
#include "moon_backend.h"
#include <filesystem>
#include <cstdint>
#include <functional>
#include <memory>
namespace mrg {
struct MoonFileContext;
using MoonFiles = std::shared_ptr<MoonFileContext>;
MoonFiles moonFileContext();
struct MoonFileEntry { std::wstring id,name; bool directory=false; uint64_t size=0; };
struct MoonFileTransfer {
    std::function<bool()> cancelled;
    std::function<void(uint64_t,size_t)> progress; // acquired bytes, completed files
};
MoonReply moonFileRoots(const MoonFiles&,const HostPrf&,std::vector<MoonFileEntry>&);
MoonReply moonFileList(const MoonFiles&,const HostPrf&,const std::wstring& rootId,const std::wstring& relativeDir,std::vector<MoonFileEntry>&);
MoonReply moonFileSave(const MoonFiles&,const HostPrf&,const std::wstring& rootId,const std::wstring& relativeFile,const std::filesystem::path& explicitAbsoluteDestination,const MoonFileTransfer& = {});
// The destination is a new local directory. Never merge, overwrite, or send a write RPC to the host.
MoonReply moonFileSaveTree(const MoonFiles&,const HostPrf&,const std::wstring& rootId,const std::wstring& relativeDir,const std::filesystem::path& explicitAbsoluteDestination,const MoonFileTransfer& = {});
}
