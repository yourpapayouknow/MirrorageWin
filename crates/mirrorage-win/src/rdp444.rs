//! AVC444 子帧的 D3D11 合成。

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{BOOL, Interface};

use super::{Picture, RdpGpu, Rect, Texture, gpu_err};
use crate::Result;

/// 硬解样本在 AVC444 更新中的角色。
#[derive(Clone, Copy)]
pub enum AvcView {
    Main,
    AuxV1,
    AuxV2,
}

/// 每个表面保留的主视图及呈现目标。
pub struct AvcBase {
    dims: (u32, u32),
    main: ID3D11RenderTargetView,
    rgb: ID3D11RenderTargetView,
    source: ID3D11ShaderResourceView,
}

struct Planes {
    size: (u32, u32),
    texture: Texture,
    luma: ID3D11ShaderResourceView,
    chroma: ID3D11ShaderResourceView,
}

pub(super) struct Mixer {
    vertex: ID3D11VertexShader,
    main: ID3D11PixelShader,
    aux_v1: ID3D11PixelShader,
    aux_v2: ID3D11PixelShader,
    scissor: ID3D11RasterizerState,
    planes: Option<Planes>,
}

impl Mixer {
    /// 为窗口复用顶点、颜色转换和色度重建着色器。
    pub(super) fn new(dev: &ID3D11Device) -> Result<Self> {
        let vertex = include_bytes!(concat!(env!("OUT_DIR"), "/vertex.cso"));
        let mut vs = None;
        let mut scissor = None;
        unsafe {
            dev.CreateVertexShader(vertex, None, Some(&mut vs))?;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_NONE,
                    DepthClipEnable: BOOL(1),
                    ScissorEnable: BOOL(1),
                    ..Default::default()
                },
                Some(&mut scissor),
            )?;
        }
        Ok(Self {
            vertex: vs.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 RDP 顶点着色器",
                    "RDP vertex shader missing",
                ))
            })?,
            main: pixel(dev, include_bytes!(concat!(env!("OUT_DIR"), "/main.cso")))?,
            aux_v1: pixel(dev, include_bytes!(concat!(env!("OUT_DIR"), "/aux-v1.cso")))?,
            aux_v2: pixel(dev, include_bytes!(concat!(env!("OUT_DIR"), "/aux-v2.cso")))?,
            scissor: scissor.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 RDP 裁剪状态",
                    "RDP scissor state missing",
                ))
            })?,
            planes: None,
        })
    }
}

impl RdpGpu {
    /// 将主视图或辅助视图更新直接渲染到桌面的 GPU 表面。
    pub fn mix444(
        &mut self,
        base: &mut Option<AvcBase>,
        rgb: &Texture,
        picture: &Picture,
        regions: &[Rect],
        view: AvcView,
    ) -> Result<()> {
        if regions.is_empty() {
            return Ok(());
        }
        let size = picture.size();

        if base.is_none() && matches!(view, AvcView::Main) {
            *base = Some(AvcBase::new(&self.dev, &self.context, rgb)?);
        }
        let base = base.as_ref().ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "RDP 辅助视图早于主视图",
                "RDP auxiliary view before main view",
            ))
        })?;
        if !regions
            .iter()
            .all(|r| r.fits(base.dims.0.min(size.0), base.dims.1.min(size.1)))
        {
            return Err(gpu_err(mirrorage_core::locale::tr(
                "RDP AVC444 区域超出视频表面",
                "RDP AVC444 region outside video surface",
            )));
        }

        if self.mix444.is_none() {
            self.mix444 = Some(Mixer::new(&self.dev)?);
        }
        let mixer = self.mix444.as_mut().ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 RDP AVC444 管线",
                "RDP AVC444 pipeline missing",
            ))
        })?;
        if mixer.planes.as_ref().is_none_or(|p| p.size != size) {
            mixer.planes = Some(Planes::new(&self.dev, size)?);
        }
        let planes = mixer.planes.as_ref().ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 RDP NV12 平面视图",
                "RDP NV12 plane views missing",
            ))
        })?;

        let (shader, target, source) = match view {
            AvcView::Main => (&mixer.main, Some(base.main.clone()), None),
            AvcView::AuxV1 => (&mixer.aux_v1, None, Some(base.source.clone())),
            AvcView::AuxV2 => (&mixer.aux_v2, None, Some(base.source.clone())),
        };
        // 复制解码器的当前切片到可采样纹理，保留原 GPU 解码表面。
        unsafe {
            self.context.CopySubresourceRegion(
                &planes.texture,
                0,
                0,
                0,
                0,
                &picture.tex,
                picture.index,
                None,
            );
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&mixer.vertex, None);
            self.context.PSSetShader(shader, None);
            self.context.RSSetState(&mixer.scissor);
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: base.dims.0 as f32,
                Height: base.dims.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            self.context
                .OMSetRenderTargets(Some(&[Some(base.rgb.clone()), target]), None);
            self.context.PSSetShaderResources(
                0,
                Some(&[
                    Some(planes.luma.clone()),
                    Some(planes.chroma.clone()),
                    source,
                ]),
            );
            for rect in regions {
                self.context.RSSetScissorRects(Some(&[RECT {
                    left: rect.left as i32,
                    top: rect.top as i32,
                    right: rect.right as i32,
                    bottom: rect.bottom as i32,
                }]));
                self.context.Draw(3, 0);
            }
            self.context
                .PSSetShaderResources(0, Some(&[None, None, None]));
            self.context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

impl AvcBase {
    /// 为当前桌面表面创建主视图缓存。
    fn new(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, rgb: &Texture) -> Result<Self> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { rgb.GetDesc(&mut desc) };
        desc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
        desc.BindFlags = (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32;
        let mut tex = None;
        unsafe { dev.CreateTexture2D(&desc, None, Some(&mut tex))? };
        let tex = tex.ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 RDP AVC444 主纹理",
                "RDP AVC444 main texture missing",
            ))
        })?;
        let main = rtv(dev, &tex)?;
        let mut source = None;
        unsafe {
            ctx.ClearRenderTargetView(&main, &[0.; 4]);
            dev.CreateShaderResourceView(&tex, None, Some(&mut source))?;
        }
        Ok(Self {
            dims: (desc.Width, desc.Height),
            main,
            rgb: rtv(dev, rgb)?,
            source: source.ok_or_else(|| {
                gpu_err(mirrorage_core::locale::tr(
                    "缺少 RDP AVC444 主视图",
                    "RDP AVC444 main view missing",
                ))
            })?,
        })
    }
}

impl Planes {
    /// 创建 GPU 上可单独采样的 NV12 两个平面。
    fn new(dev: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let mut tex = None;
        unsafe {
            dev.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut tex),
            )?;
        }
        let texture = tex.ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 RDP 样本纹理",
                "RDP sample texture missing",
            ))
        })?;
        let dev: ID3D11Device3 = dev.cast()?;
        let luma = plane(&dev, &texture, DXGI_FORMAT_R8_UNORM, 0)?;
        let chroma = plane(&dev, &texture, DXGI_FORMAT_R8G8_UNORM, 1)?;
        Ok(Self {
            size,
            texture,
            luma,
            chroma,
        })
    }
}

/// 绑定 NV12 的指定平面。
fn plane(
    dev: &ID3D11Device3,
    texture: &Texture,
    format: DXGI_FORMAT,
    plane: u32,
) -> Result<ID3D11ShaderResourceView> {
    let mut view = None;
    unsafe {
        dev.CreateShaderResourceView1(
            texture,
            Some(&D3D11_SHADER_RESOURCE_VIEW_DESC1 {
                Format: format,
                ViewDimension: windows::Win32::Graphics::Direct3D::D3D_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC1_0 {
                    Texture2D: D3D11_TEX2D_SRV1 {
                        MostDetailedMip: 0,
                        MipLevels: 1,
                        PlaneSlice: plane,
                    },
                },
            }),
            Some(&mut view),
        )?;
    }
    Ok(view
        .ok_or_else(|| {
            gpu_err(mirrorage_core::locale::tr(
                "缺少 RDP NV12 着色器资源视图",
                "RDP NV12 shader resource view missing",
            ))
        })?
        .cast()?)
}

/// 获取纹理的颜色输出视图。
fn rtv(dev: &ID3D11Device, texture: &Texture) -> Result<ID3D11RenderTargetView> {
    let mut view = None;
    unsafe { dev.CreateRenderTargetView(texture, None, Some(&mut view))? };
    view.ok_or_else(|| {
        gpu_err(mirrorage_core::locale::tr(
            "缺少 RDP 渲染目标视图",
            "RDP render target view missing",
        ))
    })
}

/// 从预编译字节码创建像素着色器。
fn pixel(dev: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11PixelShader> {
    let mut pixel = None;
    unsafe { dev.CreatePixelShader(bytes, None, Some(&mut pixel))? };
    pixel.ok_or_else(|| {
        gpu_err(mirrorage_core::locale::tr(
            "缺少 RDP 像素着色器",
            "RDP pixel shader missing",
        ))
    })
}
