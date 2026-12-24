#pragma once
#include "head.h"

namespace mrg::diagnostics {
// Persist only these application events; never persist untrusted free text.
enum Event { Start, ConfigError, BackendMissing, LaunchDesktop, LaunchRdp, LaunchMoon,
    LaunchTransfer, LaunchDecode, LaunchCursor, LaunchError, Connect, Negotiate,
    WindowReady, FirstFrame, ExitOk, ExitError, ProbeOk, ProbeError, PairOk, PairError,
    AppsOk, AppsError, DisplaysOk, DisplaysError, StatusOk, StatusError, QuitOk, QuitError,
    CertAccepted, CertDenied, CertEnded, AuthError, NetworkError, ClipboardError, FileError,
    DecodeError, AudioError, HookError, Fallback, WorkerError, MoonVideo, MoonQuit };

std::wstring version();
std::wstring fields();
// Store and views share the same whitelist. Return true only for a new event.
bool record(Event event, int code=0);
bool recordLine(std::wstring_view raw);
bool prune();
bool clear();
std::wstring recentLogs(size_t limit=300);
struct Export {std::wstring metadata,range;std::string utf8;};
enum class ExportResult { Saved, Cancelled, Failed };
bool prepareExport(Export& out);
ExportResult saveExport(const Export&,const std::filesystem::path&);
void exportLogs(UiWindow win);
}
