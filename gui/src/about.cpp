#define MRG_CORE_INTERNALS
#include "about.h"
#include <array>
#include <winhttp.h>
#include <wincodec.h>
#pragma comment(lib,"winhttp.lib")
#pragma comment(lib,"windowscodecs.lib")

namespace mrg {
namespace {
using Microsoft::WRL::ComPtr;
constexpr size_t kMaxAvatar=2*1024*1024;
using Bytes=std::vector<uint8_t>;
std::filesystem::path avatarPath(){return appdir()/L"iwmei-avatar-78917086.jpg";}
Bytes bundled(){
    const auto exe=GetModuleHandleW(nullptr);
    const auto resource=FindResourceW(exe,L"IWMEI_AVATAR",RT_RCDATA);
    const auto n=resource?SizeofResource(exe,resource):0;
    const auto p=resource?static_cast<const uint8_t*>(LockResource(LoadResource(exe,resource))):nullptr;
    return p&&n&&n<=kMaxAvatar?Bytes(p,p+n):Bytes{};
}
Bytes disk(const std::filesystem::path& path){
    std::ifstream f(path,std::ios::binary|std::ios::ate);
    const auto n=f.tellg();
    if(n<=0||n>static_cast<std::streamoff>(kMaxAvatar))return {};
    Bytes bytes(static_cast<size_t>(n));f.seekg(0);
    if(!f.read(reinterpret_cast<char*>(bytes.data()),n))return {};
    return bytes;
}
bool decode(const Bytes& bytes,Bytes& pixels,int& w,int& h){
    if(bytes.empty()||bytes.size()>kMaxAvatar)return false;
    const auto hr=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
    if(FAILED(hr)&&hr!=RPC_E_CHANGED_MODE)return false;
    struct Apartment{HRESULT hr;~Apartment(){if(SUCCEEDED(hr))CoUninitialize();}} apartment{hr};
    ComPtr<IWICImagingFactory> f;ComPtr<IWICStream> s;ComPtr<IWICBitmapDecoder> d;ComPtr<IWICBitmapFrameDecode> frame;ComPtr<IWICFormatConverter> conv;
    if(FAILED(CoCreateInstance(CLSID_WICImagingFactory,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&f)))||
       FAILED(f->CreateStream(&s))||FAILED(s->InitializeFromMemory(const_cast<BYTE*>(bytes.data()),static_cast<DWORD>(bytes.size())))||
       FAILED(f->CreateDecoderFromStream(s.Get(),nullptr,WICDecodeMetadataCacheOnLoad,&d)))return false;
    UINT count=0,x=0,y=0;GUID kind{};
    if(FAILED(d->GetContainerFormat(&kind))||
       (kind!=GUID_ContainerFormatJpeg&&kind!=GUID_ContainerFormatPng)||
       FAILED(d->GetFrameCount(&count))||count!=1||FAILED(d->GetFrame(0,&frame))||
       FAILED(frame->GetSize(&x,&y))||x<32||y<32||x>2048||y>2048)return false;
    // Rendered at 32 DIP; keep a bounded thumbnail even at 300% DPI.
    ComPtr<IWICBitmapScaler> scale;
    IWICBitmapSource* source=frame.Get();
    constexpr UINT maxSide=96;
    if(std::max(x,y)>maxSide){
        const UINT nx=std::max(1u,static_cast<UINT>((static_cast<uint64_t>(x)*maxSide+std::max(x,y)/2)/std::max(x,y)));
        const UINT ny=std::max(1u,static_cast<UINT>((static_cast<uint64_t>(y)*maxSide+std::max(x,y)/2)/std::max(x,y)));
        if(FAILED(f->CreateBitmapScaler(&scale))||FAILED(scale->Initialize(frame.Get(),nx,ny,WICBitmapInterpolationModeFant)))return false;
        x=nx;y=ny;source=scale.Get();
    }
    if(FAILED(f->CreateFormatConverter(&conv))||FAILED(conv->Initialize(source,GUID_WICPixelFormat32bppPBGRA,
         WICBitmapDitherTypeNone,nullptr,0,WICBitmapPaletteTypeCustom)))return false;
    pixels.resize(static_cast<size_t>(x)*y*4);
    if(FAILED(conv->CopyPixels(nullptr,x*4,static_cast<UINT>(pixels.size()),pixels.data()))){pixels.clear();return false;}
    w=static_cast<int>(x);h=static_cast<int>(y);return true;
}
bool valid(const Bytes& bytes){Bytes pixels;int w=0,h=0;return decode(bytes,pixels,w,h);}
bool storeAvatar(const Bytes& bytes){
    if(!valid(bytes))return false;
    const auto target=avatarPath();
    auto temp=target;temp+=L".tmp-"+std::to_wstring(GetCurrentProcessId())+L"-"+std::to_wstring(GetTickCount64());
    std::error_code ec;std::filesystem::create_directories(target.parent_path(),ec);
    if(ec)return false;
    {
        std::ofstream f(temp,std::ios::binary|std::ios::trunc);
        f.write(reinterpret_cast<const char*>(bytes.data()),static_cast<std::streamsize>(bytes.size()));
        if(!f){f.close();std::filesystem::remove(temp,ec);return false;}
    }
    if(!MoveFileExW(temp.c_str(),target.c_str(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)){
        std::filesystem::remove(temp,ec);return false;
    }
    return true;
}
struct Internet{HINTERNET value=nullptr;~Internet(){if(value)WinHttpCloseHandle(value);}};
Bytes getAvatar(){
    Internet session{WinHttpOpen(L"Mirrorage",WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,WINHTTP_NO_PROXY_NAME,WINHTTP_NO_PROXY_BYPASS,0)};
    if(!session.value||!WinHttpSetTimeouts(session.value,3000,3000,3000,3000))return {};
    Internet connection{WinHttpConnect(session.value,L"avatars.githubusercontent.com",INTERNET_DEFAULT_HTTPS_PORT,0)};
    if(!connection.value)return {};
    Internet request{WinHttpOpenRequest(connection.value,L"GET",L"/u/78917086?v=4",nullptr,WINHTTP_NO_REFERER,WINHTTP_DEFAULT_ACCEPT_TYPES,WINHTTP_FLAG_SECURE)};
    if(!request.value)return {};
    DWORD flags=WINHTTP_DISABLE_COOKIES|WINHTTP_DISABLE_REDIRECTS|WINHTTP_DISABLE_AUTHENTICATION;
    if(!WinHttpSetOption(request.value,WINHTTP_OPTION_DISABLE_FEATURE,&flags,sizeof(flags))||
       !WinHttpSendRequest(request.value,WINHTTP_NO_ADDITIONAL_HEADERS,0,WINHTTP_NO_REQUEST_DATA,0,0,0)||
       !WinHttpReceiveResponse(request.value,nullptr))return {};
    DWORD status=0,n=sizeof(status);
    if(!WinHttpQueryHeaders(request.value,WINHTTP_QUERY_STATUS_CODE|WINHTTP_QUERY_FLAG_NUMBER,WINHTTP_HEADER_NAME_BY_INDEX,&status,&n,WINHTTP_NO_HEADER_INDEX)||status!=200)return {};
    Bytes bytes;std::array<uint8_t,8192> chunk{};const auto start=GetTickCount64();
    for(;;){
        if(GetTickCount64()-start>7000)return {};
        DWORD count=0;if(!WinHttpReadData(request.value,chunk.data(),static_cast<DWORD>(chunk.size()),&count))return {};
        if(!count)break;
        if(bytes.size()+count>kMaxAvatar)return {};
        bytes.insert(bytes.end(),chunk.begin(),chunk.begin()+count);
    }
    return bytes;
}

enum class Source {invalid,bundled,cache};
Source loadPortrait(Bytes& pixels,int& w,int& h){
    if(decode(disk(avatarPath()),pixels,w,h))return Source::cache;
    return decode(bundled(),pixels,w,h)?Source::bundled:Source::invalid;
}
class AboutPicture final: public ui::Widget{
public:
    AboutPicture(bool portrait,float size):portrait_(portrait){fixedW=fixedH=size;}
    ~AboutPicture() override{Release();}
    void Release(){
        if(key_.IsValid())ui::GlobalResourceStore().Remove(key_);
        key_={};attempted_=false;
    }
    void OnDraw(ui::Renderer& r) override{
        if(!portrait_){drawAppIcon(r,rect);return;}
        if(!attempted_){
            attempted_=true;
            auto pixels=std::make_shared<Bytes>();int w=0,h=0;
            if(loadPortrait(*pixels,w,h)!=Source::invalid&&w>0&&h>0&&!pixels->empty()){
                key_=ui::GlobalResourceStore().AddImageShared(ui::ResourceKind::Bitmap,1,w,h,w*4,
                     ui::PixelFormat::BgraPremul,pixels->data(),pixels,true);
                ratio_=static_cast<float>(w)/h;
            }
        }
        if(!key_.IsValid())return;
        const float h=std::min(rect.bottom-rect.top,(rect.right-rect.left)/ratio_),w=h*ratio_;
        const float x=(rect.left+rect.right-w)*.5f,y=(rect.top+rect.bottom-h)*.5f;
        const D2D1_RECT_F dest{x,y,x+w,y+h};
        r.PushRoundedClip(rect,(rect.right-rect.left)*.5f,(rect.bottom-rect.top)*.5f);
        r.DrawImageResource(key_,dest,ui::ImageSampling::HighQualityCubic);
        r.PopRoundedClip();
    }
private:
    bool portrait_,attempted_=false;float ratio_=1;
    ui::ResourceKey key_{};
};
}
UiWidget aboutPicture(bool portrait,float size){
    return ui::GetContext().handles.Insert(std::make_shared<AboutPicture>(portrait,size));
}
void reloadAboutPicture(UiWidget widget){
    if(auto p=dynamic_cast<AboutPicture*>(ui::GetContext().handles.LookupRaw(widget)))p->Release();
}
void releaseAboutPicture(UiWidget widget){reloadAboutPicture(widget);}
bool refreshAboutAvatar(){return storeAvatar(getAvatar());}
int testAboutAvatar(bool live){
    // Called only with isolated APPDATA. Check the same decoder, cache and fallback
    // used by the visible page, then optionally run the official HTTPS transfer.
    std::error_code ec;Bytes pixels;int w=0,h=0;
    if(std::filesystem::exists(avatarPath(),ec)||loadPortrait(pixels,w,h)!=Source::bundled||std::max(w,h)>96)return 196;
    if(storeAvatar(Bytes{0xff,0xd8,0,0})||std::filesystem::exists(avatarPath(),ec))return 197;
    if(!storeAvatar(bundled())||loadPortrait(pixels,w,h)!=Source::cache)return 198;
    const auto before=disk(avatarPath());
    if(storeAvatar(Bytes{})||storeAvatar(Bytes{0xff,0xd8,0,0})||disk(avatarPath())!=before||
       loadPortrait(pixels,w,h)!=Source::cache)return 199;
    if(live&&(!refreshAboutAvatar()||loadPortrait(pixels,w,h)!=Source::cache))return 200;
    return 0;
}
namespace {
bool validGeo(const std::wstring& geo){return geo.size()==2&&geo[0]>=L'A'&&geo[0]<=L'Z'&&geo[1]>=L'A'&&geo[1]<=L'Z';}
}
std::wstring currentGeo(){
    wchar_t geo[16]{};
    // This is Windows' current user's geographic region, independent of
    // UI language and networking. Mainland CN is distinct from HK/MO/TW.
    if(GetUserDefaultGeoName(geo,static_cast<int>(std::size(geo)))>0&&validGeo(geo))return geo;
    const auto id=GetUserGeoID(GEOCLASS_NATION);
    return id!=GEOID_NOT_AVAILABLE&&GetGeoInfoW(id,GEO_ISO2,geo,static_cast<int>(std::size(geo)),0)>0&&validGeo(geo)?geo:L"";
}
namespace {
const wchar_t* legalId(bool privacy,const std::wstring& geo){
    if(!validGeo(geo))return nullptr;
    if(geo==L"CN")return privacy?L"LEGAL_CN_PRIVACY":L"LEGAL_CN_TERMS";
    return privacy?L"LEGAL_INTL_PRIVACY":L"LEGAL_INTL_TERMS";
}
}
std::wstring readLegal(bool privacy,const std::wstring& geo){
    const auto id=legalId(privacy,geo);if(!id)return {};
    const auto exe=GetModuleHandleW(nullptr);const auto r=FindResourceW(exe,id,RT_RCDATA);
    if(!r)return {};
    const auto bytes=SizeofResource(exe,r);
    const auto data=static_cast<const char*>(LockResource(LoadResource(exe,r)));
    if(!data||!bytes||bytes>4*1024*1024)return {};
    std::string content(data,data+bytes);
    if(content.compare(0,3,"\xef\xbb\xbf")==0)content.erase(0,3);
    const int n=MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,content.data(),static_cast<int>(content.size()),nullptr,0);
    if(n<=0)return {};
    std::wstring out(n,L'\0');
    if(!MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,content.data(),static_cast<int>(content.size()),out.data(),n))return {};
    return out;
}
bool testLegalRoutes(){
    const auto exe=GetModuleHandleW(nullptr);
    for(const auto* geo:{L"CN",L"US"})for(bool privacy:{false,true}){
        const auto id=legalId(privacy,geo);if(!id)return false;
        // The loaded executable's Win32 resource lookup omits zero-length
        // RCDATA (ERROR_RESOURCE_NAME_NOT_FOUND), while the PE resource table
        // still preserves the four empty placeholders. Verify runtime behavior
        // here; packaging checks the actual PE datafile resource directory.
        if(!FindResourceW(exe,id,RT_RCDATA) &&
           (GetLastError()!=ERROR_RESOURCE_NAME_NOT_FOUND || !readLegal(privacy,geo).empty()))return false;
    }
    return std::wstring(legalId(false,L"CN"))==L"LEGAL_CN_TERMS"&&
           std::wstring(legalId(true,L"CN"))==L"LEGAL_CN_PRIVACY"&&
           std::wstring(legalId(false,L"US"))==L"LEGAL_INTL_TERMS"&&
           std::wstring(legalId(true,L"HK"))==L"LEGAL_INTL_PRIVACY"&&std::wstring(legalId(false,L"TW"))==L"LEGAL_INTL_TERMS"&&!legalId(false,L"")&&!legalId(false,L"001");
}

}
