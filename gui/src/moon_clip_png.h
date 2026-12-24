#pragma once
#include <windows.h>
#include <wincodec.h>
#include <wrl/client.h>
#include <cstdint>
#include <string>
#include <vector>
#include <cstring>

namespace mrg::moonpng {
using Microsoft::WRL::ComPtr;
constexpr size_t maxInline=65511-10;
constexpr size_t maxPayload=16*1024*1024;
constexpr uint64_t maxPixels=16777216;
struct ComScope {
    HRESULT hr=CoInitializeEx(nullptr,COINIT_APARTMENTTHREADED);
    ~ComScope(){if(SUCCEEDED(hr))CoUninitialize();}
    bool valid()const{return SUCCEEDED(hr)||hr==RPC_E_CHANGED_MODE;}
};
inline ComPtr<IWICImagingFactory> factory(){
    ComPtr<IWICImagingFactory> f;
    CoCreateInstance(CLSID_WICImagingFactory,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(f.GetAddressOf()));
    return f;
}
inline bool dimensions(UINT w,UINT h){
    return w&&h&&w<=8192&&h<=8192&&uint64_t(w)*h<=maxPixels;
}
inline uint32_t big32(const unsigned char* b){
    return uint32_t(b[0])<<24|uint32_t(b[1])<<16|uint32_t(b[2])<<8|b[3];
}
// Restrict both container and pixel dimensions before decompressing untrusted data.
inline bool decode(IWICImagingFactory* f,const std::string& png,ComPtr<IWICBitmapFrameDecode>& frame){
    static constexpr unsigned char sig[]={137,80,78,71,13,10,26,10};
    auto p=reinterpret_cast<const unsigned char*>(png.data());
    if(png.size()<33||png.size()>maxPayload||memcmp(p,sig,8)!=0||big32(p+8)!=13||memcmp(p+12,"IHDR",4)!=0||!dimensions(big32(p+16),big32(p+20)))return false;
    ComPtr<IWICStream> stream;
    ComPtr<IWICBitmapDecoder> decoder;
    if(FAILED(f->CreateStream(stream.GetAddressOf()))||FAILED(stream->InitializeFromMemory(reinterpret_cast<BYTE*>(const_cast<char*>(png.data())),static_cast<DWORD>(png.size())))||FAILED(f->CreateDecoder(GUID_ContainerFormatPng,nullptr,decoder.GetAddressOf()))||FAILED(decoder->Initialize(stream.Get(),WICDecodeMetadataCacheOnLoad))||FAILED(decoder->GetFrame(0,frame.GetAddressOf())))return false;
    UINT w=0,h=0;
    return SUCCEEDED(frame->GetSize(&w,&h))&&dimensions(w,h)&&w==big32(p+16)&&h==big32(p+20);
}
inline bool pixels(IWICImagingFactory* f,IWICBitmapSource* source,std::vector<BYTE>& bgra,UINT& w,UINT& h){
    if(FAILED(source->GetSize(&w,&h))||!dimensions(w,h))return false;
    ComPtr<IWICFormatConverter> conv;
    if(FAILED(f->CreateFormatConverter(conv.GetAddressOf()))||FAILED(conv->Initialize(source,GUID_WICPixelFormat32bppBGRA,WICBitmapDitherTypeNone,nullptr,0,WICBitmapPaletteTypeCustom)))return false;
    bgra.resize(size_t(w)*h*4);
    return SUCCEEDED(conv->CopyPixels(nullptr,w*4,static_cast<UINT>(bgra.size()),bgra.data()));
}
inline bool encode(IWICImagingFactory* f,IWICBitmapSource* source,std::string& out){
    UINT w=0,h=0;
    if(FAILED(source->GetSize(&w,&h))||!dimensions(w,h))return false;
    ComPtr<IStream> stream;
    ComPtr<IWICBitmapEncoder> encoder;
    ComPtr<IWICBitmapFrameEncode> frame;
    ComPtr<IPropertyBag2> properties;
    if(FAILED(CreateStreamOnHGlobal(nullptr,TRUE,stream.GetAddressOf()))||FAILED(f->CreateEncoder(GUID_ContainerFormatPng,nullptr,encoder.GetAddressOf()))||FAILED(encoder->Initialize(stream.Get(),WICBitmapEncoderNoCache))||FAILED(encoder->CreateNewFrame(frame.GetAddressOf(),properties.GetAddressOf()))||FAILED(frame->Initialize(properties.Get()))||FAILED(frame->SetSize(w,h)))return false;
    WICPixelFormatGUID format=GUID_WICPixelFormat32bppBGRA;
    if(FAILED(frame->SetPixelFormat(&format))||FAILED(frame->WriteSource(source,nullptr))||FAILED(frame->Commit())||FAILED(encoder->Commit()))return false;
    STATSTG stat{};
    HGLOBAL mem=nullptr;
    if(FAILED(stream->Stat(&stat,STATFLAG_NONAME))||!stat.cbSize.QuadPart||stat.cbSize.QuadPart>maxPayload||FAILED(GetHGlobalFromStream(stream.Get(),&mem)))return false;
    auto p=GlobalLock(mem);
    if(!p)return false;
    out.assign(static_cast<const char*>(p),static_cast<size_t>(stat.cbSize.QuadPart));
    GlobalUnlock(mem);
    return true;
}
// Clipboard must already be open. Only the foreground opt-in image path calls this.
inline bool read(std::string& out){
    if(IsClipboardFormatAvailable(CF_HDROP))return false;
    ComScope com;
    if(!com.valid())return false;
    auto f=factory();
    if(!f)return false;
    UINT pngFormat=RegisterClipboardFormatW(L"PNG");
    if(pngFormat){
        auto mem=GetClipboardData(pngFormat);
        if(mem){
            const size_t n=GlobalSize(mem);
            auto p=GlobalLock(mem);
            if(p&&n&&n<=maxPayload){
                std::string raw(static_cast<const char*>(p),n);
                GlobalUnlock(mem);
                ComPtr<IWICBitmapFrameDecode> frame;
                // Re-encode validated pixels, stripping metadata and trailing data.
                if(decode(f.Get(),raw,frame)&&encode(f.Get(),frame.Get(),out))return true;
            }else if(p)GlobalUnlock(mem);
        }
    }
    auto bm=static_cast<HBITMAP>(GetClipboardData(CF_BITMAP));
    if(!bm)return false;
    BITMAP desc{};
    if(!GetObjectW(bm,sizeof(desc),&desc)||desc.bmWidth<=0||desc.bmHeight<=0||!dimensions(static_cast<UINT>(desc.bmWidth),static_cast<UINT>(desc.bmHeight)))return false;
    ComPtr<IWICBitmap> source;
    return SUCCEEDED(f->CreateBitmapFromHBITMAP(bm,nullptr,WICBitmapIgnoreAlpha,source.GetAddressOf()))&&encode(f.Get(),source.Get(),out);
}
inline HGLOBAL allocate(const void* p,size_t n){
    HGLOBAL mem=GlobalAlloc(GMEM_MOVEABLE,n);
    if(!mem)return nullptr;
    auto dest=GlobalLock(mem);
    if(!dest){GlobalFree(mem);return nullptr;}
    memcpy(dest,p,n);GlobalUnlock(mem);return mem;
}
// Build canonical PNG and DIBV5 before opening clipboard, so failed validation
// cannot disturb local contents.
inline bool write(HWND owner,const std::string& raw,DWORD expected){
    ComScope com;
    if(!com.valid())return false;
    auto f=factory();
    ComPtr<IWICBitmapFrameDecode> frame;
    std::vector<BYTE> bgra;
    std::string canonical;
    UINT w=0,h=0;
    if(!f||!decode(f.Get(),raw,frame)||!pixels(f.Get(),frame.Get(),bgra,w,h)||!encode(f.Get(),frame.Get(),canonical))return false;
    BITMAPV5HEADER header{};
    header.bV5Size=sizeof(header);header.bV5Width=static_cast<LONG>(w);header.bV5Height=-static_cast<LONG>(h);
    header.bV5Planes=1;header.bV5BitCount=32;header.bV5Compression=BI_BITFIELDS;header.bV5SizeImage=static_cast<DWORD>(bgra.size());
    header.bV5RedMask=0x00ff0000;header.bV5GreenMask=0x0000ff00;header.bV5BlueMask=0x000000ff;header.bV5AlphaMask=0xff000000;header.bV5CSType=LCS_sRGB;
    std::vector<BYTE> dib(sizeof(header)+bgra.size());
    memcpy(dib.data(),&header,sizeof(header));memcpy(dib.data()+sizeof(header),bgra.data(),bgra.size());
    HGLOBAL bitmapMem=allocate(dib.data(),dib.size());
    HGLOBAL pngMem=allocate(canonical.data(),canonical.size());
    bool ok=false;
    if(bitmapMem&&pngMem&&GetForegroundWindow()==owner&&GetClipboardSequenceNumber()==expected&&OpenClipboard(owner)){
        if(GetClipboardSequenceNumber()==expected&&EmptyClipboard()){
            if(SetClipboardData(CF_DIBV5,bitmapMem)){bitmapMem=nullptr;ok=true;}
            UINT format=RegisterClipboardFormatW(L"PNG");
            if(format&&SetClipboardData(format,pngMem)){pngMem=nullptr;ok=true;}
        }
        CloseClipboard();
    }
    if(bitmapMem)GlobalFree(bitmapMem);
    if(pngMem)GlobalFree(pngMem);
    return ok;
}
} // namespace mrg::moonpng
