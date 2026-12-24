#include "moon_file_view.h"
#include "mrg_locale.h"
#include "moon_backend.h"
#include <shlobj.h>
namespace mrg {
namespace {
enum class Op { roots, list, save, tree, progress };
struct Result {
    unsigned generation{};
    Op op{};
    std::wstring root, path;
    std::filesystem::path dest;
    std::vector<MoonFileEntry> entries;
    MoonReply reply;
};
std::filesystem::path chooseNewFile(HWND parent,std::wstring name){
    using Microsoft::WRL::ComPtr;
    ComPtr<IFileSaveDialog> d; if(FAILED(CoCreateInstance(CLSID_FileSaveDialog,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&d))))return {};
    FILEOPENDIALOGOPTIONS opts{}; if(FAILED(d->GetOptions(&opts))||FAILED(d->SetOptions(opts|FOS_FORCEFILESYSTEM|FOS_PATHMUSTEXIST|FOS_NOREADONLYRETURN)))return {};
    d->SetTitle(tr(L"另存主机共享文件（选择新文件名）",L"Save host file as"));
    for(auto& c:name)if(c<32 || wcschr(L"<>:\"/\\|?*",c))c=L'_';
    d->SetFileName(name.c_str());
    if(FAILED(d->Show(parent)))return {};
    ComPtr<IShellItem> item;if(FAILED(d->GetResult(&item)))return {};
    PWSTR tmp=nullptr;if(FAILED(item->GetDisplayName(SIGDN_FILESYSPATH,&tmp)))return {};
    std::filesystem::path path(tmp);CoTaskMemFree(tmp);return path;
}
void setBusy(MoonFileView& u,bool busy){
    u.busy=busy; if(!busy)u.cancelToken.reset();
    if(u.browse)ui_widget_set_enabled(u.browse,!busy);
    if(u.up)ui_widget_set_enabled(u.up,!busy&&!u.root.empty());
    if(u.items)ui_widget_set_enabled(u.items,!busy&&!u.entries.empty());
    if(u.cancel){ui_widget_set_visible(u.cancel,u.cancelToken!=nullptr);ui_widget_set_enabled(u.cancel,u.cancelToken!=nullptr);}
    moonFileSelect(u,u.items?ui_combobox_get_selected(u.items):-1);
}
void post(HWND hwnd,std::unique_ptr<Result> r){
    if(PostMessageW(hwnd,kMoonFileResult,0,reinterpret_cast<LPARAM>(r.get())))r.release();
}
void run(MoonFileView& u,const HostPrf& source,HWND hwnd,Op op,std::wstring root={},std::wstring path={},std::filesystem::path dest={}){
    const auto generation=++u.generation;
    if(!u.channel)u.channel=moonFileContext();
    auto channel=u.channel;
    const bool saving=op==Op::save||op==Op::tree;
    auto cancel=saving?std::make_shared<std::atomic<bool>>(false):nullptr;u.cancelToken=cancel;
    HostPrf p;p.moon=true;p.host=source.host;p.port=source.port;
    ui_widget_set_visible(u.status,true);ui_label_set_text(u.status,saving?tr(L"正在下载…",L"Downloading…"):tr(L"正在读取主机目录…",L"Reading host folder…"));setBusy(u,true);
    std::thread([p=std::move(p),generation,hwnd,op,cancel,channel,root=std::move(root),path=std::move(path),dest=std::move(dest)](){
        auto r=std::make_unique<Result>();r->generation=generation;r->op=op;r->root=root;r->path=path;r->dest=dest;
        auto com=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
        try {
            if(op==Op::roots)r->reply=moonFileRoots(channel,p,r->entries);
            else if(op==Op::list)r->reply=moonFileList(channel,p,root,path,r->entries);
            else{
                ULONGLONG last{};size_t count{};
                MoonFileTransfer t{[&]{return cancel->load();},[&](uint64_t n,size_t f){
                    count=f;
                    auto now=GetTickCount64();if(now-last<250)return;last=now;
                    auto tick=std::make_unique<Result>();tick->op=Op::progress;tick->generation=generation;
                    tick->reply.message=tr(L"正在下载：",L"Downloading: ")+std::to_wstring(f)+tr(L" 个文件已完成，已接收 ",L" files completed, received ")+std::to_wstring(n/1024)+L" KiB";post(hwnd,std::move(tick));
                }};
                r->reply=op==Op::tree?moonFileSaveTree(channel,p,root,path,dest,t):moonFileSave(channel,p,root,path,dest,t);
                if(r->reply.ok)r->reply.message=tr(L"已保存 ",L"Saved ")+std::to_wstring(count)+tr(L" 个文件至 ",L" files to ")+dest.wstring();
            }
        }catch(...){r->reply.ok=false;r->reply.message=tr(L"读取主机共享文件失败",L"Unable to read host files");}
        if(SUCCEEDED(com))CoUninitialize();post(hwnd,std::move(r));
    }).detach();
}
}
void moonFileSelect(MoonFileView& u,int index){
    const bool selected=!u.busy&&index>=0&&size_t(index)<u.entries.size();
    if(u.open)ui_widget_set_enabled(u.open,selected&&u.entries[size_t(index)].directory);
    if(u.save)ui_widget_set_enabled(u.save,selected);
}
void moonFileReset(MoonFileView& u,const std::wstring& peer){
    if(u.peer==peer)return;
    if(u.cancelToken)u.cancelToken->store(true);
    if(u.reveal)ui_widget_set_visible(u.reveal,false);u.saved.clear();
    ++u.generation;u.channel.reset();u.peer=peer;u.root.clear();u.path.clear();u.entries.clear();setBusy(u,false);
    if(u.bar)ui_widget_set_visible(u.bar,false);
    if(u.status)ui_widget_set_visible(u.status,false);
}
void moonFileClick(MoonFileView& u,const HostPrf& p,HWND hwnd,UiWidget w){
    if(!p.moon || !hwnd)return;
    moonFileReset(u,moonPeer(p.host,p.port));
    if(w==u.cancel&&u.cancelToken){u.cancelToken->store(true);ui_widget_set_enabled(u.cancel,false);ui_label_set_text(u.status,tr(L"正在取消下载…",L"Cancelling download…"));return;}
    if(w==u.reveal&&!u.saved.empty()){
        PIDLIST_ABSOLUTE id=nullptr;
        if(SUCCEEDED(SHParseDisplayName(u.saved.c_str(),nullptr,&id,0,nullptr))){SHOpenFolderAndSelectItems(id,0,nullptr,0);CoTaskMemFree(id);}
        else ui_label_set_text(u.status,tr(L"保存位置已移动或删除",L"Saved location moved or deleted"));
        return;
    }
    if(u.busy)return;
    if(w==u.browse){run(u,p,hwnd,Op::roots);return;}
    if(w==u.up){
        if(u.root.empty())return;
        if(u.path.empty()){run(u,p,hwnd,Op::roots);return;}
        auto pos=u.path.rfind(L'/');
        run(u,p,hwnd,Op::list,u.root,pos==u.path.npos?L"":u.path.substr(0,pos));return;
    }
    const int i=ui_combobox_get_selected(u.items);
    if((w!=u.open&&w!=u.save)||i<0||size_t(i)>=u.entries.size())return;
    const auto entry=u.entries.at(size_t(i));
    auto root=u.root.empty()?entry.id:u.root;
    auto path=u.root.empty()?std::wstring():entry.id;
    if(w==u.open){if(entry.directory)run(u,p,hwnd,Op::list,root,path);return;}
    std::filesystem::path dest;
    if(entry.directory){
        auto parent=brwsdlg(hwnd,true,tr(L"保存整个共享目录：选择本地父文件夹",L"Select a local parent folder"));if(parent.empty())return;
        // A mapping display name is not a path. Only use a basename; validate again in the transfer layer.
        auto name=entry.name;
        for(auto& c:name)if(c<32||wcschr(L"<>:\"/\\|?*",c))c=L'_';
        if(name.empty()||name==L"."||name==L"..")name=tr(L"共享文件",L"Shared files");
        dest=std::filesystem::path(parent)/name;
    }else{
        dest=chooseNewFile(hwnd,entry.name);if(dest.empty())return;
    }
    run(u,p,hwnd,entry.directory?Op::tree:Op::save,root,path,dest);
}
void moonFileComplete(MoonFileView& u,LPARAM lp){
    std::unique_ptr<Result> r(reinterpret_cast<Result*>(lp));if(!r||r->generation!=u.generation)return;
    if(r->op==Op::progress){if(u.cancelToken&&!u.cancelToken->load())ui_label_set_text(u.status,r->reply.message.c_str());return;}
    if(r->reply.ok&&(r->op==Op::list||r->op==Op::roots)){
        u.root=std::move(r->root);u.path=std::move(r->path);u.entries=std::move(r->entries);
        std::vector<std::wstring> text;for(auto& e:u.entries)text.emplace_back((u.root.empty()||e.directory?L"▸ ":L"")+e.name);
        cmbitms(u.items,text,text.empty()?-1:0);ui_widget_set_visible(u.bar,true);
        auto label=u.root.empty()?tr(L"已共享的目录",L"Shared folders"):L"/"+u.path;
        if(text.empty())label+=tr(L" · 空",L" · Empty");
        ui_label_set_text(u.status,label.c_str());
    }else {
        if(r->reply.ok&&(r->op==Op::tree||r->op==Op::save)){u.saved=r->dest;if(u.reveal)ui_widget_set_visible(u.reveal,true);}
        ui_label_set_text(u.status,r->reply.message.empty()?(r->reply.ok?tr(L"已保存",L"Saved"):tr(L"主机未提供共享文件",L"Host provides no shared files")):r->reply.message.c_str());}
    setBusy(u,false);
}
}
