#pragma once
#include "head.h"
#include "moon_file.h"

namespace mrg {
// All explorer state belongs to a single selected host. Never fetch until requested.
struct MoonFileView {
    UiWidget browse{}, bar{}, items{}, up{}, open{}, save{}, cancel{}, reveal{}, status{};
    std::wstring peer, root, path;
    std::filesystem::path saved;
    std::vector<MoonFileEntry> entries;
    unsigned generation = 0;
    bool busy = false;
    std::shared_ptr<std::atomic<bool>> cancelToken;
    MoonFiles channel;
};
constexpr UINT kMoonFileResult = WM_APP + 219;
void moonFileSelect(MoonFileView&,int index);
void moonFileReset(MoonFileView&, const std::wstring& peer);
void moonFileClick(MoonFileView&, const HostPrf&, HWND, UiWidget);
void moonFileComplete(MoonFileView&, LPARAM);
}
