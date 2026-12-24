// Default mode has no network access. --isolated-loopback requires the project's
// paired loopback Foundation fixture and its pre-published, read-only marker.
#include "head.h"
#include "moon_file.h"
#include <iostream>
#include <filesystem>
#include <fstream>
#include <iterator>
namespace fs=std::filesystem;
using namespace mrg;
namespace {
void expect(bool b,const char* label){if(!b)throw std::runtime_error(label);}
void ok(const MoonReply& r,const char* label){if(!r.ok){std::wcerr<<r.message<<L"\n";throw std::runtime_error(label);}}
std::string bytes(const fs::path& p){std::ifstream f(p,std::ios::binary);return std::string(std::istreambuf_iterator<char>(f),{});}
struct Temp{
    fs::path p;
    Temp(){GUID id{};if(FAILED(CoCreateGuid(&id)))throw std::runtime_error("uuid");wchar_t name[40]{};StringFromGUID2(id,name,40);
        p=fs::temp_directory_path()/(std::wstring(L"Mirrorage-share-")+name);expect(fs::create_directory(p),"new qa folder");}
    ~Temp(){std::error_code ec;fs::remove_all(p,ec);}
};
size_t partials(const fs::path& p){size_t n=0;for(auto& e:fs::directory_iterator(p))if(e.path().extension()==L".part")++n;return n;}
}
int wmain(int argc,wchar_t** argv){
    try{
        Temp t;auto channel=moonFileContext();HostPrf p;p.moon=true;p.host=L"127.0.0.1";p.port=48989;
        MoonFileTransfer cancel{[]{return true;},{}};
        for(int language:{1,2}){
            setLocale(language);
            auto invalid=moonFileSave(channel,p,L"qa-marker",L"../bad",t.p/L"bad");
            expect(!invalid.ok&&invalid.message==tr(L"无效的主机文件",L"Invalid host file"),"relative path validation in both languages");
        }
        expect(!moonFileSaveTree(channel,p,L"qa-marker",L"",t.p/L"CON.txt").ok,"reserved file");
        expect(!moonFileSaveTree(channel,p,L"qa-marker",L"",t.p/L"has:stream").ok,"alternate stream");
        expect(!moonFileSaveTree(channel,p,L"qa-marker",L"",t.p/L"folder",cancel).ok,"cancel before connect");
        expect(fs::is_empty(t.p),"no local side effects");
        if(argc==1){std::cout<<"Offline file guards passed.\n";return 0;}
        expect((argc==2||argc==3)&&std::wstring(argv[1])==L"--isolated-loopback","expected --isolated-loopback [fixture-folder]");
        std::vector<MoonFileEntry> roots,files;
        ok(moonFileRoots(channel,p,roots),"roots");expect(roots.size()==1&&roots[0].id==L"qa-marker","isolated root");
        ok(moonFileList(channel,p,roots[0].id,L"",files),"list");expect(std::any_of(files.begin(),files.end(),[](auto& e){return e.name==L"native-qa.txt"&&!e.directory;}),"marker");
        auto file=t.p/L"saved.txt",tree=t.p/L"saved tree";
        ok(moonFileSave(channel,p,roots[0].id,L"native-qa.txt",file),"single download");
        const std::string marker="Mirrorage native read-only share: 20261223-qa-48989";
        expect(bytes(file)==marker,"original bytes");
        ok(moonFileSaveTree(channel,p,roots[0].id,L"",tree),"save folder");expect(bytes(tree/L"native-qa.txt")==marker,"folder copy bytes");
        if(argc==3){
            auto nested=tree/argv[2]/L"二级目录";
            expect(fs::is_directory(nested/L"空目录")&&fs::is_empty(nested/L"空目录"),"empty nested folder");
            expect(fs::file_size(nested/L"空.txt")==0,"empty file");
            auto large=bytes(nested/L"跨块.bin");expect(large.size()==650000,"multiblock size");
            for(size_t i=0;i<large.size();++i)expect((unsigned char)large[i]==i%251,"multiblock bytes");
            std::cout<<"Nested Unicode paths, empty folder/file and all 650,000 bytes (3 chunks) verified.\n";
        }
        expect(!moonFileSaveTree(channel,p,roots[0].id,L"",tree).ok&&bytes(tree/L"native-qa.txt")==marker,"do not merge");
        expect(!moonFileSave(channel,p,roots[0].id,L"native-qa.txt",file).ok&&bytes(file)==marker,"do not replace");
        expect(!moonFileSaveTree(channel,p,L"unpublished-root",L"",t.p/L"denied").ok&&!fs::exists(t.p/L"denied"),"root permission");
        bool stop=false;MoonFileTransfer midway{[&]{return stop;},[&](uint64_t n,size_t){if(n)stop=true;}};
        expect(!moonFileSaveTree(channel,p,roots[0].id,L"",t.p/L"aborted",midway).ok&&stop&&!fs::exists(t.p/L"aborted"),"cancellation after first chunk");
        expect(partials(t.p)==0,"partial files purged");
        std::cout<<"Live Foundation: roots/list, file + folder bytes, refuse overwrite & unpublished root, cancel and cleanup passed.\n";return 0;
    }catch(const std::exception& e){std::cerr<<"FAILED: "<<e.what()<<'\n';return 1;}
}
