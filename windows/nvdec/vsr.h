// D3D11 video-processor super-resolution. Vendor extension ABI follows
// Moonlight V+ 6.6.1 (d3d11va.cpp). Uses only the installed GPU driver.
#pragma once
#include <d3d11_1.h>
#include <dxgi1_4.h>
#include <wrl/client.h>

class D3D11Vsr {
    template<class T> using Ptr = Microsoft::WRL::ComPtr<T>;
    Ptr<ID3D11VideoDevice> vd_;
    Ptr<ID3D11VideoContext1> vc_;
    Ptr<ID3D11VideoProcessorEnumerator> en_;
    Ptr<ID3D11VideoProcessor> vp_;
    Ptr<ID3D11Texture2D> input_;
    Ptr<ID3D11VideoProcessorInputView> inputView_;
    Ptr<ID3D11VideoProcessorOutputView> outputView_;
    ID3D11Texture2D* back_ = nullptr; // held by outputView_; cleared before resize
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC last_{};
    DXGI_FORMAT inFormat_ = DXGI_FORMAT_UNKNOWN, outFormat_ = DXGI_FORMAT_UNKNOWN;
    DXGI_COLOR_SPACE_TYPE inSpace_{}, outSpace_{};
    HRESULT status_ = E_PENDING;
    UINT vendor_ = 0;
    UINT frame_ = 0;

    HRESULT setExtension() noexcept {
        if (vendor_ == 0x10de) {
            constexpr GUID nvidiaPpe = {0xd43ce1b3,0x1f4b,0x48ac,{0xba,0xee,0xc3,0xc2,0x53,0x75,0xe6,0xf7}};
            struct { UINT version, method, enable; } req{1,2,1};
            return vc_->VideoProcessorSetStreamExtension(vp_.Get(),0,&nvidiaPpe,sizeof(req),&req);
        }
        if (vendor_ == 0x8086) {
            constexpr GUID intelVpe = {0xedd1d4b9,0x8659,0x4cbc,{0xa4,0xd6,0x98,0x31,0xa2,0x16,0x3a,0xc3}};
            UINT param = 3;
            struct { UINT fn; void* value; } req{1,&param};
            HRESULT hr = vc_->VideoProcessorSetOutputExtension(vp_.Get(),&intelVpe,sizeof(req),&req);
            if (FAILED(hr)) return hr;
            req.fn=0x20; param=1;
            hr=vc_->VideoProcessorSetOutputExtension(vp_.Get(),&intelVpe,sizeof(req),&req);
            if (FAILED(hr)) return hr;
            req.fn=0x37; param=2;
            return vc_->VideoProcessorSetStreamExtension(vp_.Get(),0,&intelVpe,sizeof(req),&req);
        }
        return DXGI_ERROR_UNSUPPORTED;
    }
    HRESULT init(ID3D11Device* dev, ID3D11DeviceContext* ctx, bool probeOnly=false) noexcept {
        Ptr<IDXGIDevice> dx; Ptr<IDXGIAdapter> adapter; DXGI_ADAPTER_DESC a{};
        HRESULT hr=dev->QueryInterface(IID_PPV_ARGS(&dx)); if (FAILED(hr)) return hr;
        hr=dx->GetAdapter(&adapter); if (FAILED(hr)) return hr;
        hr=adapter->GetDesc(&a); if (FAILED(hr)) return hr;
        vendor_=a.VendorId;
        if (vendor_ != 0x10de && vendor_ != 0x8086) return DXGI_ERROR_UNSUPPORTED;
        hr=dev->QueryInterface(IID_PPV_ARGS(&vd_)); if (FAILED(hr)) return hr;
        hr=ctx->QueryInterface(IID_PPV_ARGS(&vc_)); if (FAILED(hr)) return hr;
        hr=vd_->CreateVideoProcessorEnumerator(&last_,&en_); if (FAILED(hr)) return hr;
        Ptr<ID3D11VideoProcessorEnumerator1> en1;
        hr=en_.As(&en1); if (FAILED(hr)) return hr;
        BOOL supported=FALSE;
        hr=en1->CheckVideoProcessorFormatConversion(inFormat_,inSpace_,outFormat_,outSpace_,&supported);
        if (FAILED(hr) || !supported) return FAILED(hr) ? hr : DXGI_ERROR_UNSUPPORTED;
        hr=vd_->CreateVideoProcessor(en_.Get(),0,&vp_); if (FAILED(hr)) return hr;
        hr=setExtension(); if(hr != S_OK) return FAILED(hr) ? hr : DXGI_ERROR_UNSUPPORTED;
        if (probeOnly) return S_OK;
        // V+ also requests the VP's supported denoise/detail enhancement filters.
        // Query the actual CAPS *bits* (filter enum values are indices) and valid range.
        D3D11_VIDEO_PROCESSOR_CAPS caps{};
        if (SUCCEEDED(en_->GetVideoProcessorCaps(&caps))) {
            const auto filter=[&](D3D11_VIDEO_PROCESSOR_FILTER f,UINT bit,int level) {
                D3D11_VIDEO_PROCESSOR_FILTER_RANGE range{};
                if (!(caps.FilterCaps&bit) || FAILED(en_->GetVideoProcessorFilterRange(f,&range))) return;
                int value=level<range.Minimum?range.Minimum:level>range.Maximum?range.Maximum:level;
                vc_->VideoProcessorSetStreamFilter(vp_.Get(),0,f,TRUE,value);
            };
            filter(D3D11_VIDEO_PROCESSOR_FILTER_NOISE_REDUCTION,D3D11_VIDEO_PROCESSOR_FILTER_CAPS_NOISE_REDUCTION,30);
            filter(D3D11_VIDEO_PROCESSOR_FILTER_EDGE_ENHANCEMENT,D3D11_VIDEO_PROCESSOR_FILTER_CAPS_EDGE_ENHANCEMENT,20);
        }
        // Isolate the decode texture array from the video processor. No CPU readback.
        D3D11_TEXTURE2D_DESC d{};
        d.Width=(last_.InputWidth+1u)&~1u; d.Height=(last_.InputHeight+1u)&~1u;
        d.ArraySize=d.MipLevels=d.SampleDesc.Count=1; d.Format=inFormat_; d.Usage=D3D11_USAGE_DEFAULT;
        hr=dev->CreateTexture2D(&d,nullptr,&input_); if(FAILED(hr)) return hr;
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC iv{}; iv.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
        hr=vd_->CreateVideoProcessorInputView(input_.Get(),en_.Get(),&iv,&inputView_); if(FAILED(hr)) return hr;
        vc_->VideoProcessorSetStreamFrameFormat(vp_.Get(),0,D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
        vc_->VideoProcessorSetStreamColorSpace1(vp_.Get(),0,inSpace_);
        vc_->VideoProcessorSetOutputColorSpace1(vp_.Get(),outSpace_);
        RECT src{0,0,LONG(last_.InputWidth),LONG(last_.InputHeight)};
        vc_->VideoProcessorSetStreamSourceRect(vp_.Get(),0,TRUE,&src);
        D3D11_VIDEO_COLOR bg{}; bg.RGBA.A=1.0f;
        vc_->VideoProcessorSetOutputBackgroundColor(vp_.Get(),FALSE,&bg);
        return S_OK;
    }
public:
    static HRESULT probe(ID3D11Device* dev, ID3D11DeviceContext* ctx, UINT w, UINT h, UINT fps, bool tenBit, bool hdr) noexcept {
        if (!dev||!ctx||!w||!h||!fps||w>16384||h>16384) return E_INVALIDARG;
        D3D11Vsr v;
        v.last_.InputWidth=w; v.last_.InputHeight=h;
        v.last_.OutputWidth=w<8192?w*2:w; v.last_.OutputHeight=h<8192?h*2:h;
        v.last_.InputFrameRate={fps,1}; v.last_.OutputFrameRate={fps,1};
        v.last_.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        v.last_.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        v.inFormat_=tenBit?DXGI_FORMAT_P010:DXGI_FORMAT_NV12;
        v.outFormat_=hdr?DXGI_FORMAT_R10G10B10A2_UNORM:DXGI_FORMAT_B8G8R8A8_UNORM;
        v.inSpace_=hdr?DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020:DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
        v.outSpace_=hdr?DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020:DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
        return v.init(dev,ctx,true);
    }
    UINT vendor() const noexcept { return vendor_; }
    void reset() noexcept { *this=D3D11Vsr{}; }
    HRESULT blit(ID3D11Device* dev, ID3D11DeviceContext* ctx, ID3D11Texture2D* src, UINT slice,
                 UINT w, UINT h, ID3D11Texture2D* dest, const RECT& r,
                 DXGI_COLOR_SPACE_TYPE in, DXGI_COLOR_SPACE_TYPE out, UINT fps) noexcept {
        if (!dev||!ctx||!src||!dest||!w||!h||!fps) return E_INVALIDARG;
        if (r.right-r.left<=LONG(w) && r.bottom-r.top<=LONG(h)) return S_FALSE;
        D3D11_TEXTURE2D_DESC s{},d{}; src->GetDesc(&s); dest->GetDesc(&d);
        if ((s.Format!=DXGI_FORMAT_NV12&&s.Format!=DXGI_FORMAT_P010) || s.SampleDesc.Count!=1 ||
            (w+1u)/2u*2u>s.Width || (h+1u)/2u*2u>s.Height || slice>=s.ArraySize ||
            r.left<0 || r.top<0 || r.right>LONG(d.Width) || r.bottom>LONG(d.Height)) return E_INVALIDARG;
        if (last_.InputWidth!=w||last_.InputHeight!=h||last_.OutputWidth!=d.Width||last_.OutputHeight!=d.Height||
            inFormat_!=s.Format||outFormat_!=d.Format||inSpace_!=in||outSpace_!=out||last_.InputFrameRate.Numerator!=fps) {
            reset();
            last_.InputWidth=w; last_.InputHeight=h; last_.OutputWidth=d.Width; last_.OutputHeight=d.Height;
            last_.InputFrameRate={fps,1}; last_.OutputFrameRate={fps,1}; last_.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
            last_.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
            inFormat_=s.Format; outFormat_=d.Format; inSpace_=in; outSpace_=out;
            status_=init(dev,ctx);
        }
        if (status_!=S_OK) return status_;
        if (back_!=dest) {
            outputView_.Reset(); back_=nullptr;
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ov{}; ov.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
            status_=vd_->CreateVideoProcessorOutputView(dest,en_.Get(),&ov,&outputView_);
            if(FAILED(status_)) return status_;
            back_=dest;
        }
        D3D11_BOX box{0,0,0,(w+1u)&~1u,(h+1u)&~1u,1};
        ctx->CopySubresourceRegion(input_.Get(),0,0,0,0,src,D3D11CalcSubresource(0,slice,s.MipLevels),&box);
        vc_->VideoProcessorSetStreamDestRect(vp_.Get(),0,TRUE,&r);
        D3D11_VIDEO_PROCESSOR_STREAM st{}; st.Enable=TRUE; st.pInputSurface=inputView_.Get(); st.InputFrameOrField=frame_;
        ctx->OMSetRenderTargets(0,nullptr,nullptr);
        status_=vc_->VideoProcessorBlt(vp_.Get(),outputView_.Get(),frame_++,1,&st);
        return status_;
    }
};
