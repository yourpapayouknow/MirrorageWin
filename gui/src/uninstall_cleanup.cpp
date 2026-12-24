// This executable lives only in the MSI Binary table; it is not installed.
// All paths are built from Windows Known Folders, never from a selected
// install directory, a host profile, an environment variable or a user file.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shlobj.h>
#include <wincred.h>
#include <winioctl.h>
#include <filesystem>
#include <string>
#include <string_view>
#include <vector>
#include <cstdio>
#include <fstream>
#include <memory>
#include <cstring>

namespace fs=std::filesystem;
namespace {
using View=std::wstring_view;
struct Result {unsigned errors{};bool ok()const{return errors==0;}void fail(){++errors;}};
bool missing(DWORD code){return code==ERROR_FILE_NOT_FOUND||code==ERROR_PATH_NOT_FOUND;}
bool same(View a,View b){return CompareStringOrdinal(a.data(),int(a.size()),b.data(),int(b.size()),TRUE)==CSTR_EQUAL;}
bool starts(View a,View b){return a.size()>=b.size()&&same(a.substr(0,b.size()),b);}
bool ends(View a,View b){return a.size()>=b.size()&&same(a.substr(a.size()-b.size()),b);}
bool digits(View s){if(s.empty())return false;for(auto c:s)if(c<L'0'||c>L'9')return false;return true;}
bool hex(View s,size_t n){if(s.size()!=n)return false;for(auto c:s)if(!((c>=L'0'&&c<=L'9')||(c>=L'a'&&c<=L'f')||(c>=L'A'&&c<=L'F')))return false;return true;}
bool alnum(View s){if(s.empty())return false;for(auto c:s)if(!((c>=L'0'&&c<=L'9')||(c>=L'a'&&c<=L'z')||(c>=L'A'&&c<=L'Z')))return false;return true;}
bool pairDigits(View s){auto dash=s.find(L'-');return dash!=s.npos&&digits(s.substr(0,dash))&&digits(s.substr(dash+1));}
bool atomicSuffix(View name,View base){
    return same(name,base)||(name.size()==base.size()+21&&starts(name,base)&&name[base.size()]==L'.'&&
        hex(name.substr(base.size()+1,16),16)&&ends(name,L".tmp"));
}
View stripAtomic(View name){
    if(name.size()>21&&ends(name,L".tmp")&&name[name.size()-21]==L'.'&&hex(name.substr(name.size()-20,16),16))
        return name.substr(0,name.size()-21);
    return name;
}
// Directory lock does not share deletion, keeping every checked ancestor in
// place while its children are examined. Never follow a junction or symlink.
struct Folder {
    fs::path path;Result& result;HANDLE handle=INVALID_HANDLE_VALUE;
    Folder(fs::path p,Result& r):path(std::move(p)),result(r){
        handle=CreateFileW(path.c_str(),FILE_READ_ATTRIBUTES,FILE_SHARE_READ|FILE_SHARE_WRITE,nullptr,
            OPEN_EXISTING,FILE_FLAG_BACKUP_SEMANTICS|FILE_FLAG_OPEN_REPARSE_POINT,nullptr);
        if(handle==INVALID_HANDLE_VALUE){if(!missing(GetLastError()))result.fail();return;}
        FILE_ATTRIBUTE_TAG_INFO info{};
        if(!GetFileInformationByHandleEx(handle,FileAttributeTagInfo,&info,sizeof(info))||
           !(info.FileAttributes&FILE_ATTRIBUTE_DIRECTORY)||(info.FileAttributes&FILE_ATTRIBUTE_REPARSE_POINT)){
            result.fail();CloseHandle(handle);handle=INVALID_HANDLE_VALUE;
        }
    }
    ~Folder(){close();}
    Folder(const Folder&)=delete;Folder& operator=(const Folder&)=delete;
    bool open()const{return handle!=INVALID_HANDLE_VALUE;}
    void close(){if(open()){CloseHandle(handle);handle=INVALID_HANDLE_VALUE;}}
    void removeEmpty(){
        if(!open())return;close();
        if(!RemoveDirectoryW(path.c_str())){
            const DWORD e=GetLastError();
            if(e!=ERROR_DIR_NOT_EMPTY&&!missing(e))result.fail();
        }
    }
    std::vector<std::wstring> entries(){
        std::vector<std::wstring> names;if(!open())return names;
        WIN32_FIND_DATAW f{};HANDLE find=FindFirstFileW((path/L"*").c_str(),&f);
        if(find==INVALID_HANDLE_VALUE){if(!missing(GetLastError()))result.fail();return names;}
        do{if(wcscmp(f.cFileName,L".")&&wcscmp(f.cFileName,L".."))names.emplace_back(f.cFileName);}while(FindNextFileW(find,&f));
        if(GetLastError()!=ERROR_NO_MORE_FILES)result.fail();FindClose(find);return names;
    }
    void file(View name){
        if(!open())return;
        const auto p=path/std::wstring(name);const DWORD attr=GetFileAttributesW(p.c_str());
        if(attr==INVALID_FILE_ATTRIBUTES){if(!missing(GetLastError()))result.fail();return;}
        // A named file can never authorize deletion of a directory tree.
        if(attr&FILE_ATTRIBUTE_DIRECTORY)return;
        // DeleteFile on the final symbolic link deletes only that link.
        if(!DeleteFileW(p.c_str())&&!missing(GetLastError()))result.fail();
    }
};
void ownedFiles(Folder& f){
    if(!f.open())return;
    for(auto n:{L"config",L"config.tmp",L"gui_profiles.ini",L"gui_profiles.ini.tmp",
        L"known_hosts",L"known_hosts.tmp",L"diagnostics.log",L"moon-menu-position",L"moon-menu-position.tmp",
        L"iwmei-avatar-78917086.jpg"})f.file(n);
    constexpr View prefix=L"iwmei-avatar-78917086.jpg.tmp-";
    for(const auto& s:f.entries())if(starts(s,prefix)&&pairDigits(View(s).substr(prefix.size())))f.file(s);
}
void roaming(const fs::path& base,Result& r){
    Folder root(base/L"Mirrorage",r);if(!root.open())return;
    ownedFiles(root);
    Folder rdp(root.path/L"rdp",r);
    if(rdp.open()){
        Folder trust(rdp.path/L"Mirrorage",r);ownedFiles(trust);trust.removeEmpty();
        rdp.removeEmpty();
    }
    root.removeEmpty();
}
void sunshine(Folder& local,Result& r){
    Folder root(local.path/L"Sunshine",r);if(!root.open())return;
    root.file(L"identity.dpapi");root.file(L"identity.lock");
    for(auto& n:root.entries())if(atomicSuffix(n,L"identity.dpapi"))root.file(n);
    Folder hosts(root.path/L"hosts",r);
    if(hosts.open()){
        for(auto& n:hosts.entries()){auto s=stripAtomic(n);if(s.size()==68&&ends(s,L".pem")&&hex(s.substr(0,64),64))hosts.file(n);}
        hosts.removeEmpty();
    }
    Folder box(root.path/L"boxart",r);
    if(box.open()){
        for(auto& n:box.entries())if(hex(n,64)){
            Folder peer(box.path/n,r);if(!peer.open())continue;
            for(auto& f:peer.entries()){
                View s=stripAtomic(f);auto dash=s.find(L'-');
                if(same(s,L"applist.xml")||(dash!=s.npos&&s.size()==dash+21&&digits(s.substr(0,dash))&&
                   hex(s.substr(dash+1,16),16)&&ends(s,L".png")))peer.file(f);
            }
            peer.removeEmpty();
        }
        box.removeEmpty();
    }
    root.removeEmpty();
}
// Only app-created private transient staging folders may be walked recursively.
// The prefix and numeric suffix are checked by the caller; regular user-selected
// export/download folders are never traversed.
void temporaryTree(const fs::path& path,Result& r,unsigned depth=0){
    if(depth>64){r.fail();return;}
    Folder d(path,r);if(!d.open())return;
    for(auto& name:d.entries()){
        auto p=d.path/name;DWORD a=GetFileAttributesW(p.c_str());
        if(a==INVALID_FILE_ATTRIBUTES){if(!missing(GetLastError()))r.fail();continue;}
        if(a&FILE_ATTRIBUTE_DIRECTORY){
            if(a&FILE_ATTRIBUTE_REPARSE_POINT){r.fail();continue;}
            temporaryTree(p,r,depth+1);
        }else d.file(name);
    }
    d.removeEmpty();
}
void cursors(Folder& local,Result& r){
    Folder root(local.path/L"RemoteCursors",r);if(!root.open())return;
    for(auto& name:root.entries()){
        View n=name;
        if(ends(n,L"@5x")&&alnum(n.substr(0,n.size()-3))){
            Folder cache(root.path/name,r);cache.file(L"arrow.png");cache.file(L"arrow.json");cache.removeEmpty();
        }else if(starts(n,L"dl-")&&digits(n.substr(3)))temporaryTree(root.path/name,r);
    }
    root.removeEmpty();
}
void legacy(Folder& local,Result& r){
    // Older wrapper's private engine settings contain migrated pairing secrets.
    // Do not recursively erase any manually provisioned third-party engine.
    Folder engines(local.path/L"Engines",r);if(!engines.open())return;
    Folder vp(engines.path/L"MoonlightVPlus",r);
    if(vp.open()){
        Folder settings(vp.path/L"Moonlight Game Streaming Project",r);
        settings.file(L"Moonlight.ini");settings.file(L"Moonlight.ini.lock");
        settings.removeEmpty();vp.removeEmpty();
    }
    engines.removeEmpty();
}
void localData(const fs::path& base,Result& r){
    Folder root(base/L"Mirrorage",r);if(!root.open())return;
    sunshine(root,r);cursors(root,r);legacy(root,r);root.removeEmpty();
}
void tempStaging(const fs::path& path,Result& r){
    Folder temp(path,r);if(!temp.open())return;
    constexpr View prefix=L".mirrorage-download-";
    for(auto& n:temp.entries())if(starts(n,prefix)&&pairDigits(View(n).substr(prefix.size())))
        temporaryTree(temp.path/n,r);
    // Never remove the Windows/user Temp directory itself.
}
bool ownCredential(View name,View prefix){
    if(!starts(name,prefix))return false;
    View key=name.substr(prefix.size());auto colon=key.rfind(L':');
    if(colon==key.npos||!colon)return false;
    const auto port=key.substr(colon+1);if(port.size()>5||!digits(port))return false;
    unsigned n=0;for(auto c:port)n=n*10+unsigned(c-L'0');return n>0&&n<=65535;
}
void credentials(const std::wstring& prefix,Result& r){
    DWORD count=0;PCREDENTIALW* list=nullptr;
    if(!CredEnumerateW((prefix+L"*").c_str(),0,&count,&list)){
        if(GetLastError()!=ERROR_NOT_FOUND)r.fail();return;
    }
    for(DWORD i=0;i<count;++i){
        auto c=list[i];
        // Never inspect the credential blob or account username.
        if(c&&c->Type==CRED_TYPE_GENERIC&&c->TargetName&&ownCredential(c->TargetName,prefix)&&
           !CredDeleteW(c->TargetName,CRED_TYPE_GENERIC,0)&&GetLastError()!=ERROR_NOT_FOUND)r.fail();
    }
    CredFree(list);
}
void removeEmptyKey(const wchar_t* path,Result& r){
    HKEY key{};LONG e=RegOpenKeyExW(HKEY_CURRENT_USER,path,0,KEY_QUERY_VALUE|KEY_ENUMERATE_SUB_KEYS|KEY_WOW64_64KEY,&key);
    if(e==ERROR_FILE_NOT_FOUND||e==ERROR_PATH_NOT_FOUND)return;
    if(e!=ERROR_SUCCESS){r.fail();return;}
    DWORD keys=0,values=0;e=RegQueryInfoKeyW(key,nullptr,nullptr,nullptr,&keys,nullptr,nullptr,&values,nullptr,nullptr,nullptr,nullptr);
    RegCloseKey(key);if(e!=ERROR_SUCCESS){r.fail();return;}
    if(!keys&&!values){
        e=RegDeleteKeyExW(HKEY_CURRENT_USER,path,KEY_WOW64_64KEY,0);
        if(e!=ERROR_SUCCESS&&e!=ERROR_FILE_NOT_FOUND)r.fail();
    }
}
fs::path known(REFKNOWNFOLDERID id){
    PWSTR p=nullptr;fs::path result;
    if(SUCCEEDED(SHGetKnownFolderPath(id,KF_FLAG_DONT_VERIFY,nullptr,&p))&&p)result=p;
    CoTaskMemFree(p);return result;
}
bool safeBase(const fs::path& p){return p.is_absolute()&&p.has_relative_path()&&!p.filename().empty();}
bool interactiveUser(){
    HANDLE token=nullptr;if(!OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&token))return false;
    DWORD count=0;GetTokenInformation(token,TokenUser,nullptr,0,&count);std::vector<BYTE> bytes(count);
    const bool ok=count&&GetTokenInformation(token,TokenUser,bytes.data(),count,&count);CloseHandle(token);
    if(!ok)return false;auto sid=reinterpret_cast<TOKEN_USER*>(bytes.data())->User.Sid;
    // The per-user MSI impersonates its installing user. If an unusual
    // deployment executes our child as a service identity, fail closed.
    return !IsWellKnownSid(sid,WinLocalSystemSid)&&!IsWellKnownSid(sid,WinLocalServiceSid)&&!IsWellKnownSid(sid,WinNetworkServiceSid);
}
void cleanup(const fs::path& roam,const fs::path& local,Result& r){
    if(!safeBase(roam)||!safeBase(local)){r.fail();return;}
    roaming(roam,r);localData(local,r);tempStaging(local/L"Temp",r);
}
}

#ifndef MRG_CLEANUP_TEST
int WINAPI wWinMain(HINSTANCE,HINSTANCE,PWSTR command,int){
    if(!command||wcscmp(command,L"--final-uninstall"))return ERROR_INVALID_PARAMETER;
    if(!interactiveUser())return ERROR_ACCESS_DENIED;
    Result result;
    try{
        auto roam=known(FOLDERID_RoamingAppData),local=known(FOLDERID_LocalAppData);
        if(!safeBase(roam)||!safeBase(local))return ERROR_INVALID_DATA;
        cleanup(roam,local,result);
        // Drag-out staging follows the user's actual Windows TEMP location.
        // When it is redirected, clean only our numeric staging names there.
        wchar_t temp[32768]{};DWORD n=GetTempPathW(static_cast<DWORD>(std::size(temp)),temp);
        if(n&&n<std::size(temp)){
            fs::path p(temp);if(p.filename().empty())p=p.parent_path();
            if(safeBase(p)&&!same(p.wstring(),(local/L"Temp").wstring()))tempStaging(p,result);
        }
        credentials(L"Mirrorage/",result);
        removeEmptyKey(L"Software\\Mirrorage\\Installer",result);
        removeEmptyKey(L"Software\\Mirrorage",result);
    }catch(...){return ERROR_GEN_FAILURE;}
    return result.ok()?0:ERROR_GEN_FAILURE;
}
#else
// The test variant is never put into the release MSI. A fresh synthetic root
// and a unique credential prefix are mandatory for all test deletions.
namespace {
void write(const fs::path& p){fs::create_directories(p.parent_path());std::ofstream f(p,std::ios::binary);f<<"fixture";if(!f)throw 1;}
bool credExists(const std::wstring& name){PCREDENTIALW c=nullptr;if(!CredReadW(name.c_str(),CRED_TYPE_GENERIC,0,&c))return false;CredFree(c);return true;}
bool addCred(std::wstring name){BYTE value=0;CREDENTIALW c{};c.Type=CRED_TYPE_GENERIC;c.TargetName=name.data();c.CredentialBlob=&value;c.CredentialBlobSize=1;c.Persist=CRED_PERSIST_SESSION;return CredWriteW(&c,0)!=0;}
bool junction(const fs::path& path,const fs::path& target){
    if(!CreateDirectoryW(path.c_str(),nullptr))return false;
    // NTFS junctions can be created by an ordinary user without changing
    // developer mode or system policies. The target is our isolated fixture.
    struct Reparse {
        DWORD tag;WORD data,reserved,subOffset,subLen,printOffset,printLen;
        wchar_t names[32768];
    };
    const auto substitute=L"\\??\\"+target.wstring(),print=target.wstring();
    const size_t bytes=(substitute.size()+1+print.size()+1)*sizeof(wchar_t);
    if(bytes+8>MAXIMUM_REPARSE_DATA_BUFFER_SIZE){RemoveDirectoryW(path.c_str());return false;}
    auto buffer=std::make_unique<Reparse>();
    buffer->tag=IO_REPARSE_TAG_MOUNT_POINT;buffer->subLen=static_cast<WORD>(substitute.size()*sizeof(wchar_t));
    buffer->printOffset=static_cast<WORD>(buffer->subLen+sizeof(wchar_t));
    buffer->printLen=static_cast<WORD>(print.size()*sizeof(wchar_t));buffer->data=static_cast<WORD>(8+bytes);
    memcpy(buffer->names,substitute.c_str(),buffer->subLen+sizeof(wchar_t));
    memcpy(reinterpret_cast<BYTE*>(buffer->names)+buffer->printOffset,print.c_str(),buffer->printLen+sizeof(wchar_t));
    HANDLE h=CreateFileW(path.c_str(),GENERIC_WRITE,0,nullptr,OPEN_EXISTING,FILE_FLAG_OPEN_REPARSE_POINT|FILE_FLAG_BACKUP_SEMANTICS,nullptr);
    DWORD done=0;bool ok=h!=INVALID_HANDLE_VALUE&&DeviceIoControl(h,FSCTL_SET_REPARSE_POINT,buffer.get(),buffer->data+8,
        nullptr,0,&done,nullptr);if(h!=INVALID_HANDLE_VALUE)CloseHandle(h);
    if(!ok)RemoveDirectoryW(path.c_str());return ok;
}
}
int wmain(){
    try{
        const auto base=fs::temp_directory_path()/(L"mrg-cleanup-fixture-"+std::to_wstring(GetCurrentProcessId())+L"-"+std::to_wstring(GetTickCount64()));
        if(!fs::create_directory(base))return 1;
        const auto roam=base/L"Roaming",loc=base/L"Local",r=roam/L"Mirrorage",l=loc/L"Mirrorage",user=base/L"Personal";
        const auto id=std::wstring(64,L'a'),hash=std::wstring(16,L'b');
        const std::vector<fs::path> owned{
            r/L"gui_profiles.ini",r/L"gui_profiles.ini.tmp",r/L"config",r/L"known_hosts",r/L"known_hosts.tmp",
            r/L"diagnostics.log",r/L"moon-menu-position",r/L"moon-menu-position.tmp",r/L"iwmei-avatar-78917086.jpg",
            r/L"iwmei-avatar-78917086.jpg.tmp-123-456",r/L"rdp/Mirrorage/known_hosts",l/L"Sunshine/identity.dpapi",
            l/L"Sunshine/identity.lock",l/L"Sunshine"/(L"identity.dpapi."+hash+L".tmp"),
            l/L"Sunshine/hosts"/(id+L".pem"),l/L"Sunshine/hosts"/(id+L".pem."+hash+L".tmp"),
            l/L"Sunshine/boxart"/id/L"applist.xml",l/L"Sunshine/boxart"/id/(L"42-"+hash+L".png"),
            l/L"Sunshine/boxart"/id/(L"42-"+hash+L".png."+hash+L".tmp"),l/L"RemoteCursors/26A10@5x/arrow.png",
            l/L"RemoteCursors/26A10@5x/arrow.json",l/L"RemoteCursors/dl-123/nested/CursorAsset",
            l/L"Engines/MoonlightVPlus/Moonlight Game Streaming Project/Moonlight.ini",
            loc/L"Temp/.mirrorage-download-123-4/a.partial"};
        const std::vector<fs::path> retained{r/L"Export.txt",l/L"Downloads/report.pdf",l/L"Sunshine/boxart"/id/L"MyNotes.txt",
            l/L"Engines/MoonlightVPlus/Personal.txt",loc/L"MirrorageDeps/ffmpeg-rext/bin/third-party.dll",user/L"shared.docx",
            loc/L"Temp/another-app/data",loc/L"Temp/.mirrorage-download-abc-4/data"};
        for(auto& p:owned)write(p);for(auto& p:retained)write(p);
        // A file symlink to a personal file is either safely deleted as a link
        // or creation is unavailable on this Windows policy. Never grant extra privileges.
        const auto link=r/L"config.tmp";
        const bool symbolic=CreateSymbolicLinkW(link.c_str(),retained.back().c_str(),2)!=0;
        const auto escape=l/L"Sunshine/boxart"/std::wstring(64,L'c');
        // A recognized/cache-shaped junction must be refused, not followed.
        const auto personal=user/L"applist.xml";write(personal);
        const bool linked=junction(escape,user);
        if(!linked)return 3;
        // Real process file lock must produce a failure rather than silently
        // claiming clean removal or shutting down an unrelated process.
        const auto locked=r/L"diagnostics.log";
        HANDLE hold=CreateFileW(locked.c_str(),GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,0,nullptr);
        if(hold==INVALID_HANDLE_VALUE)return 4;
        Result blocked;cleanup(roam,loc,blocked);
        bool ok=!blocked.ok()&&fs::exists(locked)&&fs::exists(personal)&&fs::exists(escape);
        if(symbolic)ok=ok&&!fs::exists(link)&&fs::exists(retained.back());
        CloseHandle(hold);ok=ok&&RemoveDirectoryW(escape.c_str())!=FALSE;
        Result result;cleanup(roam,loc,result);
        ok=ok&&result.ok()&&fs::exists(personal);for(auto& p:owned)ok=ok&&!fs::exists(p);for(auto& p:retained)ok=ok&&fs::is_regular_file(p);
        Result second;cleanup(roam,loc,second);ok=ok&&second.ok();
        auto prefix=L"MRG-Cleanup-Fixture-"+std::to_wstring(GetCurrentProcessId())+L"/";
        auto mine=prefix+L"server:5900",unrelated=prefix+L"unowned",other=prefix+L"outside:65536";
        struct CredGuard{std::vector<std::wstring> names;~CredGuard(){for(auto& n:names)CredDeleteW(n.c_str(),CRED_TYPE_GENERIC,0);}} guard{{mine,unrelated,other}};
        bool cred=addCred(mine)&&addCred(unrelated)&&addCred(other);
        if(cred){Result c;credentials(prefix,c);ok=ok&&c.ok()&&!credExists(mine)&&credExists(unrelated)&&credExists(other);}
        else ok=false;
        // Cleanup only the test fixture we created ourselves and validated.
        std::error_code ec;const auto check=fs::weakly_canonical(base,ec);
        if(!ec&&check.parent_path()==fs::weakly_canonical(fs::temp_directory_path())&&starts(check.filename().wstring(),L"mrg-cleanup-fixture-"))
            fs::remove_all(check,ec);
        if(!ok||ec)return 2;
        std::puts("PASS: exact product paths, historical identities and caches, temp staging, unrelated user files, real NTFS junction blocked, locked file detected, idempotence and synthetic credential isolation.");
        return 0;
    }catch(...){return 1;}
}
#endif
