#pragma once
#include "moon_clip_png.h"
#include "moon_control.h"
#include "moon_backend.h"
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Data.Json.h>
#include <bcrypt.h>
#include <condition_variable>
#include <deque>
#include <chrono>

namespace mrg {
namespace {
using namespace winrt::Windows::Data::Json;
using Clock=std::chrono::steady_clock;
constexpr size_t clipMax=65511-10;
bool setting(const MoonOpts& m,const wchar_t* key){auto i=m.advanced.find(key);return i!=m.advanced.end()&&(i->second==L"true"||i->second==L"1");}
struct SelectedFile {
    HANDLE handle=INVALID_HANDLE_VALUE;
    std::wstring name;
    BY_HANDLE_FILE_INFORMATION info{};
    uint64_t size=0;
    ~SelectedFile(){if(handle!=INVALID_HANDLE_VALUE)CloseHandle(handle);}
};
struct FileOffer {
    std::string id;
    std::vector<std::shared_ptr<SelectedFile>> files;
    Clock::time_point expiry;
};
struct Job {uint8_t kind=0;std::string payload;uint64_t revision=0;};
enum: uint8_t {SendLargePng=10,FetchPng=11,SendChunk=12};
struct Clipboard {
    std::mutex lock;
    std::condition_variable changed;
    bool active=false, text=false, image=false, file=false, wasForeground=false;
    HWND owner=nullptr;
    std::wstring peer;
    DWORD sequence=0;
    uint64_t revision=0;
    uint8_t pendingKind=0;
    std::string pending;
    std::deque<Job> jobs;
    std::thread worker;
    std::shared_ptr<FileOffer> offer;
} clipState;
std::string frame(uint8_t kind,const std::string& bytes){
    if(bytes.empty()||bytes.size()>clipMax)return {};
    std::string result(10,'\0');result[0]=1;result[1]=static_cast<char>(kind);
    uint32_t n=static_cast<uint32_t>(bytes.size());memcpy(result.data()+6,&n,sizeof(n));result+=bytes;return result;
}
bool sendFrame(uint8_t kind,const std::string& bytes){auto f=frame(kind,bytes);return !f.empty()&&LiSendClipboardData(f.data(),static_cast<int>(f.size()))==0;}
bool safeId(std::string_view id,size_t required=0,bool hex=false){
    if(id.empty()||id.size()>128||(required&&id.size()!=required))return false;
    for(char c:id)if(hex?!(c>='0'&&c<='9')&&!(c>='a'&&c<='f'):!(c>='0'&&c<='9')&&!(c>='a'&&c<='z')&&!(c>='A'&&c<='Z')&&c!='-'&&c!='_')return false;
    return true;
}
bool jsonInt(JsonObject const& j,const wchar_t* key,uint64_t max,uint64_t& out){
    double v=j.GetNamedNumber(key,-1);
    if(!std::isfinite(v)||v<0||v>static_cast<double>(max)||std::floor(v)!=v)return false;
    out=static_cast<uint64_t>(v);return true;
}
std::wstring toWide(const std::string& text){
    if(text.empty()||memchr(text.data(),0,text.size()))return {};
    const int count=MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,text.data(),static_cast<int>(text.size()),nullptr,0);
    if(count<=0)return {};
    std::wstring out(static_cast<size_t>(count),L'\0');
    if(MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,text.data(),static_cast<int>(text.size()),out.data(),count)!=count)return {};
    return out;
}
bool writeText(HWND h,const std::wstring& text,DWORD expected){
    if(text.empty())return false;
    auto mem=moonpng::allocate(text.c_str(),(text.size()+1)*sizeof(wchar_t));
    if(!mem)return false;
    bool ok=false;
    if(GetForegroundWindow()==h&&GetClipboardSequenceNumber()==expected&&OpenClipboard(h)){
        if(GetClipboardSequenceNumber()==expected&&EmptyClipboard()&&SetClipboardData(CF_UNICODETEXT,mem)){ok=true;mem=nullptr;}
        CloseClipboard();
    }
    if(mem)GlobalFree(mem);
    return ok;
}
bool readText(std::string& utf8){
    // Clipboard already opened by the foreground polling path.
    if(IsClipboardFormatAvailable(CF_HDROP)||IsClipboardFormatAvailable(CF_DIB)||IsClipboardFormatAvailable(CF_BITMAP)||IsClipboardFormatAvailable(CF_DIBV5))return false;
    auto mem=GetClipboardData(CF_UNICODETEXT);
    if(!mem)return false;
    auto p=static_cast<const wchar_t*>(GlobalLock(mem));
    if(!p)return false;
    const size_t cap=GlobalSize(mem)/sizeof(wchar_t);
    size_t n=0;
    while(n<cap&&n<=clipMax&&p[n])++n;
    bool ok=false;
    if(n&&n<cap&&n<=clipMax){
        const int bytes=WideCharToMultiByte(CP_UTF8,WC_ERR_INVALID_CHARS,p,static_cast<int>(n),nullptr,0,nullptr,nullptr);
        if(bytes>0&&bytes<=static_cast<int>(clipMax)){
            utf8.resize(static_cast<size_t>(bytes));ok=WideCharToMultiByte(CP_UTF8,WC_ERR_INVALID_CHARS,p,static_cast<int>(n),utf8.data(),bytes,nullptr,nullptr)==bytes;
        }
    }
    GlobalUnlock(mem);return ok;
}
bool stillCurrent(uint64_t rev){
    return clipState.active&&clipState.revision==rev&&clipState.owner==GetForegroundWindow()&&clipState.sequence==GetClipboardSequenceNumber();
}
void workPng(const Job& job,const std::wstring& peer){
    std::wstring error;
    if(job.kind==SendLargePng){
        std::string id;
        if(!moonClipboardBlobUpload(peer,"image/png",job.payload,id,error)||!safeId(id))return;
        JsonObject ref;
        ref.SetNamedValue(L"id",JsonValue::CreateStringValue(winrt::to_hstring(id)));
        ref.SetNamedValue(L"mime",JsonValue::CreateStringValue(L"image/png"));
        ref.SetNamedValue(L"size",JsonValue::CreateNumberValue(static_cast<double>(job.payload.size())));
        auto json=winrt::to_string(ref.Stringify());
        std::lock_guard<std::mutex> l(clipState.lock);
        if(stillCurrent(job.revision))sendFrame(LI_CLIPBOARD_KIND_REF,json);
    }else{
        JsonObject ref=JsonObject::Parse(winrt::to_hstring(job.payload));
        if(ref.GetNamedString(L"mime",L"")!=L"image/png")return;
        auto id=winrt::to_string(ref.GetNamedString(L"id",L""));
        uint64_t n=0;
        if(!safeId(id)||!jsonInt(ref,L"size",moonpng::maxPayload,n)||!n)return;
        std::string png;
        if(!moonClipboardBlobFetch(peer,id,static_cast<size_t>(n),png,error)||png.size()!=n)return;
        std::lock_guard<std::mutex> l(clipState.lock);
        if(stillCurrent(job.revision)){clipState.pendingKind=LI_CLIPBOARD_KIND_PNG;clipState.pending=std::move(png);}
    }
}
void workFile(const Job& job,const std::wstring& peer){
    JsonObject pull=JsonObject::Parse(winrt::to_hstring(job.payload));
    std::string id=winrt::to_string(pull.GetNamedString(L"id",L"")),ticket=winrt::to_string(pull.GetNamedString(L"ticket",L""));
    uint64_t index=0,offset=0,length=0;
    if(!safeId(id,64,true)||!safeId(ticket,32,true)||!jsonInt(pull,L"index",31,index)||!jsonInt(pull,L"offset",9007199254740991ULL,offset)||!jsonInt(pull,L"length",4*1024*1024,length)||!length)return;
    std::shared_ptr<FileOffer> offer;
    {
        std::lock_guard<std::mutex> l(clipState.lock);
        if(!clipState.active||!clipState.file)return;
        offer=clipState.offer;
    }
    std::string status,bytes;
    if(!offer||offer->id!=id||Clock::now()>offer->expiry||index>=offer->files.size())status="not_found";
    else{
        auto f=offer->files[static_cast<size_t>(index)];
        BY_HANDLE_FILE_INFORMATION now{};
        if(!GetFileInformationByHandle(f->handle,&now))status="gone";
        else if(now.nFileSizeHigh!=f->info.nFileSizeHigh||now.nFileSizeLow!=f->info.nFileSizeLow||CompareFileTime(&now.ftLastWriteTime,&f->info.ftLastWriteTime)!=0)status="changed";
        else if(offset>f->size)status="range";
        else{
            LARGE_INTEGER pos{};pos.QuadPart=static_cast<LONGLONG>(offset);
            DWORD count=static_cast<DWORD>(std::min(length,f->size-offset)),read=0;
            bytes.resize(count);
            if(!SetFilePointerEx(f->handle,pos,nullptr,FILE_BEGIN)||(count&&(!ReadFile(f->handle,bytes.data(),count,&read,nullptr)||read!=count))){status="gone";bytes.clear();}
        }
    }
    {
        std::lock_guard<std::mutex> l(clipState.lock);
        if(!clipState.active||!clipState.file)return;
    }
    std::wstring error;
    moonClipboardFileChunk(peer,ticket,bytes,status,error);
}
void clipboardWorker(){
    try {
        winrt::init_apartment(winrt::apartment_type::multi_threaded);
        struct Apartment {~Apartment(){winrt::uninit_apartment();}} apartment;
        for(;;){
            Job job;
            std::wstring peer;
            {
                std::unique_lock<std::mutex> l(clipState.lock);
                clipState.changed.wait(l,[]{return !clipState.active||!clipState.jobs.empty();});
                if(!clipState.active)return;
                job=std::move(clipState.jobs.front());clipState.jobs.pop_front();
                peer=clipState.peer;
                if(job.kind!=SendChunk&&!stillCurrent(job.revision))continue;
            }
            try{if(job.kind==SendChunk)workFile(job,peer);else workPng(job,peer);}catch(...){}
        }
    }catch(...){}
}
void queueJob(Job job){
    // Called with state lock: cap both queued bytes and outstanding RPC count.
    if(clipState.jobs.size()>=8)return;
    if(job.kind!=SendChunk){
        clipState.jobs.erase(std::remove_if(clipState.jobs.begin(),clipState.jobs.end(),[](const Job& j){return j.kind!=SendChunk;}),clipState.jobs.end());
    }
    clipState.jobs.push_back(std::move(job));clipState.changed.notify_one();
}
}
void moonStartClipboard(HWND h,const HostPrf& p){
    std::lock_guard<std::mutex> l(clipState.lock);
    const auto flags=LiGetHostFeatureFlags();
    clipState.text=setting(p.ml,L"textClipboardSync")&&(flags&LI_FF_CLIPBOARD_TEXT)!=0;
    clipState.image=setting(p.ml,L"imageClipboardSync")&&(flags&LI_FF_CLIPBOARD_IMAGE)!=0;
    // V+ file offers use the negotiated clipboard extension; there is no
    // separate file feature bit in this pinned protocol core.
    clipState.file=setting(p.ml,L"fileClipboardSync")&&(flags&LI_FF_CLIPBOARD_TEXT)!=0;
    clipState.active=clipState.text||clipState.image||clipState.file;
    clipState.pendingKind=0;clipState.pending.clear();clipState.offer.reset();clipState.jobs.clear();++clipState.revision;
    clipState.owner=h;clipState.peer=moonPeer(p.host,p.port);
    clipState.wasForeground=GetForegroundWindow()==h;
    if(clipState.text||clipState.image)clipState.sequence=GetClipboardSequenceNumber();
    if(clipState.active&&!clipState.worker.joinable()){
        try{clipState.worker=std::thread(clipboardWorker);}catch(...){clipState.active=false;}
    }
}
void moonStopClipboard(HWND){
    {
        std::lock_guard<std::mutex> l(clipState.lock);
        clipState.active=false;clipState.pendingKind=0;clipState.pending.clear();clipState.jobs.clear();clipState.offer.reset();++clipState.revision;clipState.changed.notify_all();
    }
    if(clipState.worker.joinable())clipState.worker.join();
}
void moonClipboardReceived(const char* data,int length){
    if(!data||length<10||length>65511||data[0]!=1)return;
    uint32_t n=0;memcpy(&n,data+6,sizeof(n));
    if(!n||n!=static_cast<uint32_t>(length-10))return;
    const uint8_t kind=static_cast<uint8_t>(data[1]);
    std::lock_guard<std::mutex> l(clipState.lock);
    if(!clipState.active)return;
    if(kind==5&&clipState.file&&clipState.offer){
        if(n<=4096)queueJob({SendChunk,std::string(data+10,n),0});
        return;
    }
    if(GetForegroundWindow()!=clipState.owner)return;
    if((kind==LI_CLIPBOARD_KIND_TEXT&&!clipState.text)||((kind==LI_CLIPBOARD_KIND_PNG||kind==LI_CLIPBOARD_KIND_REF)&&!clipState.image))return;
    if(kind!=LI_CLIPBOARD_KIND_TEXT&&kind!=LI_CLIPBOARD_KIND_PNG&&kind!=LI_CLIPBOARD_KIND_REF)return;
    ++clipState.revision;clipState.pendingKind=0;clipState.pending.clear();
    if(kind==LI_CLIPBOARD_KIND_REF){
        if(n<=4096)queueJob({FetchPng,std::string(data+10,n),clipState.revision});
    }else{
        clipState.pendingKind=kind;clipState.pending.assign(data+10,n);
    }
}
bool moonClipboardTick(HWND h){
    std::string incoming;
    uint8_t kind=0;
    bool localChange=false,allowImage=false,allowText=false;
    uint64_t rev=0;DWORD expected=0;
    {
        std::lock_guard<std::mutex> l(clipState.lock);
        if(!clipState.active)return false;
        if(clipState.offer&&Clock::now()>clipState.offer->expiry)clipState.offer.reset();
        if(!clipState.text&&!clipState.image)return false;
        DWORD seq=GetClipboardSequenceNumber();
        if(GetForegroundWindow()!=h||!clipState.wasForeground){
            clipState.wasForeground=GetForegroundWindow()==h;clipState.pendingKind=0;clipState.pending.clear();clipState.sequence=seq;++clipState.revision;return false;
        }
        localChange=seq!=clipState.sequence;
        if(localChange){clipState.sequence=seq;++clipState.revision;}
        kind=clipState.pendingKind;incoming=std::move(clipState.pending);clipState.pendingKind=0;
        rev=clipState.revision;expected=clipState.sequence;allowImage=clipState.image;allowText=clipState.text;
    }
    if(localChange){
        std::string bytes;
        if(!OpenClipboard(h))return false;
        const bool isImage=allowImage&&moonpng::read(bytes);
        const bool isText=!isImage&&allowText&&readText(bytes);
        CloseClipboard();
        // Large binary transfer is deferred to a worker, keeping the render
        // message loop responsive. Revision protects against stale uploads.
        if(isImage&&bytes.size()>clipMax){
            std::lock_guard<std::mutex> l(clipState.lock);
            if(stillCurrent(rev))queueJob({SendLargePng,std::move(bytes),rev});
            return true;
        }
        if((isText||isImage)&&GetForegroundWindow()==h)return sendFrame(isImage?LI_CLIPBOARD_KIND_PNG:LI_CLIPBOARD_KIND_TEXT,bytes);
        return false;
    }
    bool applied=false;
    if(kind==LI_CLIPBOARD_KIND_TEXT&&allowText)applied=writeText(h,toWide(incoming),expected);
    else if(kind==LI_CLIPBOARD_KIND_PNG&&allowImage)applied=moonpng::write(h,incoming,expected);
    if(applied){
        std::lock_guard<std::mutex> l(clipState.lock);
        clipState.sequence=GetClipboardSequenceNumber();
    }
    return applied;
}
bool moonOfferSelectedFiles(HWND owner){
    {
        std::lock_guard<std::mutex> l(clipState.lock);
        if(!clipState.active||!clipState.file||clipState.owner!=owner)return false;
    }
    moonpng::ComScope scope;
    if(!scope.valid())return false;
    Microsoft::WRL::ComPtr<IFileOpenDialog> dialog;
    if(FAILED(CoCreateInstance(CLSID_FileOpenDialog,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(dialog.GetAddressOf()))))return false;
    FILEOPENDIALOGOPTIONS flags{};
    if(FAILED(dialog->GetOptions(&flags))||FAILED(dialog->SetOptions(flags|FOS_FORCEFILESYSTEM|FOS_FILEMUSTEXIST|FOS_ALLOWMULTISELECT|FOS_NOCHANGEDIR|FOS_DONTADDTORECENT)))return false;
    dialog->SetTitle(tr(L"选择要发送到当前串流主机的本地文件",L"Select local files to send to the streaming host"));
    if(FAILED(dialog->Show(owner)))return false;
    Microsoft::WRL::ComPtr<IShellItemArray> chosen;
    if(FAILED(dialog->GetResults(chosen.GetAddressOf())))return false;
    DWORD count=0;
    if(FAILED(chosen->GetCount(&count))||!count||count>32)return false;
    auto offer=std::make_shared<FileOffer>();
    std::array<unsigned char,32> entropy{};
    if(BCryptGenRandom(nullptr,entropy.data(),static_cast<ULONG>(entropy.size()),BCRYPT_USE_SYSTEM_PREFERRED_RNG)!=0)return false;
    constexpr char digits[]="0123456789abcdef";
    for(auto b:entropy){offer->id+=digits[b>>4];offer->id+=digits[b&15];}
    offer->expiry=Clock::now()+std::chrono::hours(1);
    uint64_t total=0;
    for(DWORD i=0;i<count;++i){
        Microsoft::WRL::ComPtr<IShellItem> item;
        if(FAILED(chosen->GetItemAt(i,item.GetAddressOf())))return false;
        PWSTR p=nullptr;
        if(FAILED(item->GetDisplayName(SIGDN_FILESYSPATH,&p)))return false;
        std::filesystem::path path(p);CoTaskMemFree(p);
        wchar_t volume[MAX_PATH]{};
        if(!GetVolumePathNameW(path.c_str(),volume,MAX_PATH))return false;
        auto type=GetDriveTypeW(volume);
        if(type!=DRIVE_FIXED&&type!=DRIVE_REMOVABLE)return false;
        auto selected=std::make_shared<SelectedFile>();
        selected->name=path.filename().wstring();
        if(selected->name.empty()||selected->name.size()>259)return false;
        for(auto const& file:offer->files)if(CompareStringOrdinal(file->name.c_str(),-1,selected->name.c_str(),-1,TRUE)==CSTR_EQUAL)return false;
        // Retain the exact selected handle. No remote path is accepted and no
        // later reopen can follow a replaced junction or symlink.
        selected->handle=CreateFileW(path.c_str(),GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
        if(selected->handle==INVALID_HANDLE_VALUE||GetFileType(selected->handle)!=FILE_TYPE_DISK||!GetFileInformationByHandle(selected->handle,&selected->info)||(selected->info.dwFileAttributes&(FILE_ATTRIBUTE_DIRECTORY|FILE_ATTRIBUTE_REPARSE_POINT)))return false;
        selected->size=(uint64_t(selected->info.nFileSizeHigh)<<32)|selected->info.nFileSizeLow;
        if(selected->size>9007199254740991ULL-total)return false;
        total+=selected->size;offer->files.push_back(std::move(selected));
    }
    try{
        JsonArray array;
        for(auto const& f:offer->files){
            JsonObject value;
            value.SetNamedValue(L"path",JsonValue::CreateStringValue(f->name));
            value.SetNamedValue(L"size",JsonValue::CreateNumberValue(static_cast<double>(f->size)));
            value.SetNamedValue(L"dir",JsonValue::CreateBooleanValue(false));
            ULARGE_INTEGER ft{};ft.HighPart=f->info.ftLastWriteTime.dwHighDateTime;ft.LowPart=f->info.ftLastWriteTime.dwLowDateTime;
            value.SetNamedValue(L"mtime",JsonValue::CreateNumberValue(ft.QuadPart>=116444736000000000ULL?static_cast<double>((ft.QuadPart-116444736000000000ULL)/10000000):0));
            array.Append(value);
        }
        JsonObject json;
        json.SetNamedValue(L"version",JsonValue::CreateNumberValue(2));
        json.SetNamedValue(L"id",JsonValue::CreateStringValue(winrt::to_hstring(offer->id)));
        json.SetNamedValue(L"type",JsonValue::CreateStringValue(L"files"));
        json.SetNamedValue(L"source",JsonValue::CreateStringValue(L"send"));
        json.SetNamedValue(L"total_size",JsonValue::CreateNumberValue(static_cast<double>(total)));
        json.SetNamedValue(L"expires_in",JsonValue::CreateNumberValue(3600));
        json.SetNamedValue(L"files",array);
        const auto bytes=winrt::to_string(json.Stringify());
        {
            std::lock_guard<std::mutex> l(clipState.lock);
            if(!clipState.active||!clipState.file)return false;
            clipState.offer=offer;
        }
        if(sendFrame(4,bytes))return true;
    }catch(...){}
    std::lock_guard<std::mutex> l(clipState.lock);
    if(clipState.offer==offer)clipState.offer.reset();
    return false;
}
}
