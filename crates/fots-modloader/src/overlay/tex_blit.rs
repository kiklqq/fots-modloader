//! One-shot DX11 GPU texture blit converting Unity straight-alpha / `*_UNORM_SRGB` sprite
//! atlases into `egui-directx11`-compatible premultiplied sRGB `DXGI_FORMAT_R8G8B8A8_UNORM` SRVs.
//!
//! `egui-directx11` 0.13 binds a non-sRGB `*_UNORM` backbuffer RTV, uses premultiplied alpha
//! (`SrcBlend = ONE, DestBlend = INV_SRC_ALPHA`), and samples mip 0 directly in its pixel shader.
//! Blitting each cached Unity atlas once on cache miss fixes:
//! 1. Double-gamma darkening (`c^2.2`) on Unity `*_UNORM_SRGB` (`BC3_UNORM_SRGB`) textures.
//! 2. Bright edge halos caused by straight-alpha Unity sprites blended with `SrcBlend = ONE`.
//! 3. Aliasing on 1-mip `2048x2048` sprite atlases via alpha-weighted 2x2 box downsampling.

use super::dx11_state::SavedD3D11State;
use core::ffi::c_void;
use core::mem::size_of;
use fots_modloader_sdk::log;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D_SRV_DIMENSION_TEXTURE2D, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BUFFER_DESC, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_TEX2D_RTV, D3D11_TEX2D_SRV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
    ID3D11Buffer, ID3D11ClassInstance, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8X8_UNORM_SRGB,
    DXGI_FORMAT_BC1_UNORM_SRGB, DXGI_FORMAT_BC2_UNORM_SRGB, DXGI_FORMAT_BC3_UNORM_SRGB,
    DXGI_FORMAT_BC7_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_SAMPLE_DESC,
};
use windows::core::{Interface, s};

const MAX_BLIT_DIM_BEFORE_HALVING: u32 = 1024;

const BLIT_HLSL: &str = r#"
Texture2D<float4> g_src : register(t0);

cbuffer BlitParams : register(b0) {
    uint g_is_srgb;
    uint g_scale;
    uint g_src_w;
    uint g_src_h;
};

struct VsOut {
    float4 pos : SV_Position;
};

VsOut vs_main(uint id : SV_VertexID) {
    VsOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

float linear_to_srgb_chan(float c) {
    c = saturate(c);
    return (c <= 0.0031308) ? (c * 12.92) : (1.055 * pow(c, 1.0 / 2.4) - 0.055);
}

float3 linear_to_srgb(float3 rgb) {
    return float3(
        linear_to_srgb_chan(rgb.r),
        linear_to_srgb_chan(rgb.g),
        linear_to_srgb_chan(rgb.b)
    );
}

float4 ps_main(VsOut inp) : SV_Target {
    int2 dst_px = int2(inp.pos.xy);
    int2 max_coord = int2(max(int(g_src_w) - 1, 0), max(int(g_src_h) - 1, 0));

    float4 avg;
    if (g_scale <= 1) {
        float4 t = g_src.Load(int3(min(dst_px, max_coord), 0));
        avg = float4(t.rgb * t.a, t.a);
    } else {
        int2 base_px = dst_px * int(g_scale);
        float4 s0 = g_src.Load(int3(min(base_px + int2(0, 0), max_coord), 0));
        float4 s1 = g_src.Load(int3(min(base_px + int2(1, 0), max_coord), 0));
        float4 s2 = g_src.Load(int3(min(base_px + int2(0, 1), max_coord), 0));
        float4 s3 = g_src.Load(int3(min(base_px + int2(1, 1), max_coord), 0));
        // Premultiply before 2x2 averaging so A=0 transparent atlas gutters never bleed RGB.
        avg = 0.25 * (
            float4(s0.rgb * s0.a, s0.a) +
            float4(s1.rgb * s1.a, s1.a) +
            float4(s2.rgb * s2.a, s2.a) +
            float4(s3.rgb * s3.a, s3.a)
        );
    }

    float3 straight = (avg.a > 1e-5) ? saturate(avg.rgb / avg.a) : float3(0.0, 0.0, 0.0);
    float3 out_rgb = (g_is_srgb != 0) ? linear_to_srgb(straight) : straight;
    return float4(out_rgb * avg.a, avg.a);
}
"#;

#[repr(C)]
#[derive(Copy, Clone)]
struct BlitParams {
    is_srgb: u32,
    scale: u32,
    src_w: u32,
    src_h: u32,
}

/// Returns `true` when hardware SRV sampling decodes `sRGB -> Linear` for `fmt`.
pub(crate) fn is_srgb_dxgi_format(fmt: DXGI_FORMAT) -> bool {
    matches!(
        fmt,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
            | DXGI_FORMAT_B8G8R8X8_UNORM_SRGB
            | DXGI_FORMAT_BC1_UNORM_SRGB
            | DXGI_FORMAT_BC2_UNORM_SRGB
            | DXGI_FORMAT_BC3_UNORM_SRGB
            | DXGI_FORMAT_BC7_UNORM_SRGB
    )
}

/// Compute `(out_width, out_height, scale)` for the GPU texture blit.
///
/// Halves even-sized atlases larger than `1024px` (such as Unity's `2048x2048` 1-mip `SpriteAtlas`
/// pages) with an exact 2x2 alpha-weighted box filter so normalized UVs remain bit-exact while
/// eliminating high-frequency shimmer.
pub(crate) fn choose_blit_dimensions(src_w: u32, src_h: u32) -> (u32, u32, u32) {
    let w = src_w.max(1);
    let h = src_h.max(1);
    if (w > MAX_BLIT_DIM_BEFORE_HALVING || h > MAX_BLIT_DIM_BEFORE_HALVING)
        && w >= 2
        && h >= 2
        && w.is_multiple_of(2)
        && h.is_multiple_of(2)
    {
        (w / 2, h / 2, 2)
    } else {
        (w, h, 1)
    }
}

unsafe fn compile_shader(
    entry: windows::core::PCSTR,
    target: windows::core::PCSTR,
) -> Option<ID3DBlob> {
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let hr = D3DCompile(
            BLIT_HLSL.as_ptr() as *const c_void,
            BLIT_HLSL.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        );
        if hr.is_err() {
            if let Some(err_blob) = errors {
                let ptr = err_blob.GetBufferPointer() as *const u8;
                let len = err_blob.GetBufferSize();
                if !ptr.is_null() && len > 0 {
                    let msg = String::from_utf8_lossy(core::slice::from_raw_parts(ptr, len));
                    log::log_warn(
                        "overlay",
                        format!("NativeTextureBlitter D3DCompile failed: {}", msg.trim()),
                    );
                }
            }
            return None;
        }
        code
    }
}

/// Cached DX11 fullscreen-triangle blitter owned by [`super::dx11_state::NativeTextureCache`].
pub(super) struct NativeTextureBlitter {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    rs_state: ID3D11RasterizerState,
    cb: ID3D11Buffer,
}

impl NativeTextureBlitter {
    pub(super) unsafe fn new(device: &ID3D11Device) -> Option<Self> {
        unsafe {
            let vs_blob = compile_shader(s!("vs_main"), s!("vs_4_0"))?;
            let ps_blob = compile_shader(s!("ps_main"), s!("ps_4_0"))?;

            let vs_bytes = core::slice::from_raw_parts(
                vs_blob.GetBufferPointer() as *const u8,
                vs_blob.GetBufferSize(),
            );
            let ps_bytes = core::slice::from_raw_parts(
                ps_blob.GetBufferPointer() as *const u8,
                ps_blob.GetBufferSize(),
            );

            let mut vs: Option<ID3D11VertexShader> = None;
            device
                .CreateVertexShader(vs_bytes, None, Some(&mut vs))
                .ok()?;
            let mut ps: Option<ID3D11PixelShader> = None;
            device
                .CreatePixelShader(ps_bytes, None, Some(&mut ps))
                .ok()?;

            let rs_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: false.into(),
                ScissorEnable: false.into(),
                ..Default::default()
            };
            let mut rs_state: Option<ID3D11RasterizerState> = None;
            device
                .CreateRasterizerState(&rs_desc, Some(&mut rs_state))
                .ok()?;

            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<BlitParams>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut cb: Option<ID3D11Buffer> = None;
            device.CreateBuffer(&cb_desc, None, Some(&mut cb)).ok()?;

            Some(Self {
                vs: vs?,
                ps: ps?,
                rs_state: rs_state?,
                cb: cb?,
            })
        }
    }

    /// Blit a 2D Unity texture SRV into a freshly allocated premultiplied sRGB `R8G8B8A8_UNORM`
    /// texture, preserving and restoring the caller's entire DX11 pipeline state.
    pub(super) unsafe fn blit_texture2d(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src_srv: &ID3D11ShaderResourceView,
        src_desc: &D3D11_TEXTURE2D_DESC,
    ) -> Option<ID3D11ShaderResourceView> {
        unsafe {
            let (out_w, out_h, scale) = choose_blit_dimensions(src_desc.Width, src_desc.Height);
            let is_srgb = is_srgb_dxgi_format(src_desc.Format);
            let srv = self.blit_with_explicit_dims(
                device,
                ctx,
                src_srv,
                src_desc.Width,
                src_desc.Height,
                out_w,
                out_h,
                scale,
                is_srgb,
            )?;
            log::log_info(
                "overlay",
                format!(
                    "converted Unity texture {}x{} (fmt={:?}, srgb={}) -> {}x{} R8G8B8A8_UNORM premul (scale={})",
                    src_desc.Width, src_desc.Height, src_desc.Format, is_srgb, out_w, out_h, scale
                ),
            );
            Some(srv)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn blit_with_explicit_dims(
        &self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        src_srv: &ID3D11ShaderResourceView,
        src_w: u32,
        src_h: u32,
        out_w: u32,
        out_h: u32,
        scale: u32,
        is_srgb: bool,
    ) -> Option<ID3D11ShaderResourceView> {
        unsafe {
            let out_desc = D3D11_TEXTURE2D_DESC {
                Width: out_w.max(1),
                Height: out_h.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut out_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&out_desc, None, Some(&mut out_tex))
                .ok()?;
            let out_tex = out_tex?;

            let rtv_desc = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_RENDER_TARGET_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_RTV { MipSlice: 0 },
                },
            };
            let mut out_rtv: Option<ID3D11RenderTargetView> = None;
            device
                .CreateRenderTargetView(&out_tex, Some(&rtv_desc), Some(&mut out_rtv))
                .ok()?;
            let out_rtv = out_rtv?;

            let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                Anonymous:
                    windows::Win32::Graphics::Direct3D11::D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_SRV {
                            MostDetailedMip: 0,
                            MipLevels: 1,
                        },
                    },
            };
            let mut out_srv: Option<ID3D11ShaderResourceView> = None;
            device
                .CreateShaderResourceView(&out_tex, Some(&srv_desc), Some(&mut out_srv))
                .ok()?;
            let out_srv = out_srv?;

            let params = BlitParams {
                is_srgb: u32::from(is_srgb),
                scale: scale.max(1),
                src_w: src_w.max(1),
                src_h: src_h.max(1),
            };

            let saved = SavedD3D11State::capture(ctx);

            ctx.UpdateSubresource(
                &self.cb,
                0,
                None,
                (&params as *const BlitParams) as *const c_void,
                0,
                0,
            );

            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: out_w.max(1) as f32,
                Height: out_h.max(1) as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            let empty_ci: &[Option<ID3D11ClassInstance>] = &[];
            let rtv_bind = [Some(out_rtv)];
            let srv_bind = [Some(src_srv.clone())];
            let cb_bind = [Some(self.cb.clone())];

            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, Some(empty_ci));
            ctx.PSSetShader(&self.ps, Some(empty_ci));
            ctx.GSSetShader(None, Some(empty_ci));
            ctx.HSSetShader(None, Some(empty_ci));
            ctx.DSSetShader(None, Some(empty_ci));
            ctx.RSSetState(&self.rs_state);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.OMSetRenderTargets(Some(&rtv_bind), None);
            ctx.PSSetShaderResources(0, Some(&srv_bind));
            ctx.PSSetConstantBuffers(0, Some(&cb_bind));

            ctx.Draw(3, 0);

            // Unbind SRV & RTV before restoring Unity's state to prevent D3D11 resource hazards.
            let empty_srv: [Option<ID3D11ShaderResourceView>; 1] = [None];
            let empty_rtv: [Option<ID3D11RenderTargetView>; 1] = [None];
            ctx.PSSetShaderResources(0, Some(&empty_srv));
            ctx.OMSetRenderTargets(Some(&empty_rtv), None);

            saved.restore(ctx);

            // Keep `out_tex` alive via `out_srv`'s internal COM reference.
            let _ = out_tex.as_raw();
            Some(out_srv)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_USAGE_STAGING, D3D11CreateDevice,
        ID3D11Resource,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_BC3_TYPELESS, DXGI_FORMAT_BC3_UNORM, DXGI_FORMAT_R8G8B8A8_TYPELESS,
    };

    unsafe fn make_warp_device() -> (ID3D11Device, ID3D11DeviceContext) {
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let mut device: Option<ID3D11Device> = None;
            let mut ctx: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .expect("WARP D3D11CreateDevice failed");
            (device.unwrap(), ctx.unwrap())
        }
    }

    unsafe fn readback_srv_rgba(
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        srv: &ID3D11ShaderResourceView,
        width: u32,
        height: u32,
    ) -> Vec<[u8; 4]> {
        unsafe {
            let res: ID3D11Resource = srv.GetResource().expect("GetResource");
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .expect("staging CreateTexture2D");
            let staging = staging.unwrap();
            let staging_res: ID3D11Resource = staging.cast().unwrap();
            ctx.CopyResource(&staging_res, &res);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .expect("Map staging");
            let mut out = Vec::with_capacity((width * height) as usize);
            let base = mapped.pData as *const u8;
            for y in 0..height {
                let row = base.add((y * mapped.RowPitch) as usize);
                for x in 0..width {
                    let px = row.add((x * 4) as usize);
                    out.push([*px, *px.add(1), *px.add(2), *px.add(3)]);
                }
            }
            ctx.Unmap(&staging_res, 0);
            out
        }
    }

    #[test]
    fn srgb_and_dimension_helpers_handle_unity_atlas_formats() {
        assert!(is_srgb_dxgi_format(DXGI_FORMAT_BC3_UNORM_SRGB));
        assert!(is_srgb_dxgi_format(DXGI_FORMAT_BC7_UNORM_SRGB));
        assert!(is_srgb_dxgi_format(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB));
        assert!(!is_srgb_dxgi_format(DXGI_FORMAT_BC3_UNORM));
        assert!(!is_srgb_dxgi_format(DXGI_FORMAT_BC3_TYPELESS));
        assert!(!is_srgb_dxgi_format(DXGI_FORMAT_R8G8B8A8_UNORM));
        assert!(!is_srgb_dxgi_format(DXGI_FORMAT_R8G8B8A8_TYPELESS));

        assert_eq!(choose_blit_dimensions(2048, 2048), (1024, 1024, 2));
        assert_eq!(choose_blit_dimensions(1024, 1024), (1024, 1024, 1));
        assert_eq!(choose_blit_dimensions(512, 256), (512, 256, 1));
    }

    #[test]
    fn warp_blit_preserves_srgb_brightness_and_premultiplies_straight_alpha() {
        unsafe {
            let (device, ctx) = make_warp_device();
            let blitter =
                NativeTextureBlitter::new(&device).expect("NativeTextureBlitter::new failed");

            // 2x2 sRGB texture:
            // [0,0] opaque dark leather (0x59, 0x38, 0x26, 0xFF)
            // [1,0] semi-transparent white straight-alpha edge (0xFF, 0xFF, 0xFF, 0x20)
            // [0,1] fully transparent white gutter (0xFF, 0xFF, 0xFF, 0x00)
            // [1,1] mid-tone red leather (0xB0, 0x24, 0x24, 0x80)
            let pixels: [[u8; 4]; 4] = [
                [0x59, 0x38, 0x26, 0xFF],
                [0xFF, 0xFF, 0xFF, 0x20],
                [0xFF, 0xFF, 0xFF, 0x00],
                [0xB0, 0x24, 0x24, 0x80],
            ];
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 2,
                Height: 2,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: pixels.as_ptr() as *const c_void,
                SysMemPitch: 8,
                SysMemSlicePitch: 16,
            };
            let mut src_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&desc, Some(&init), Some(&mut src_tex))
                .expect("CreateTexture2D sRGB");
            let src_tex = src_tex.unwrap();
            let mut src_srv: Option<ID3D11ShaderResourceView> = None;
            device
                .CreateShaderResourceView(&src_tex, None, Some(&mut src_srv))
                .expect("CreateShaderResourceView sRGB");
            let src_srv = src_srv.unwrap();

            let out_srv = blitter
                .blit_texture2d(&device, &ctx, &src_srv, &desc)
                .expect("blit_texture2d failed");
            let got = readback_srv_rgba(&device, &ctx, &out_srv, 2, 2);

            // [0,0] Dark leather must keep sRGB brightness (not crushed to 0x19!).
            for ch in 0..4 {
                assert!(
                    got[0][ch].abs_diff(pixels[0][ch]) <= 2,
                    "sRGB opaque dark leather channel {ch} mismatch: got {:?}, expected {:?}",
                    got[0],
                    pixels[0]
                );
            }
            // [1,0] Semi-transparent straight-alpha white must be premultiplied to ~0x20.
            for ch in 0..4 {
                assert!(
                    got[1][ch].abs_diff(0x20) <= 2,
                    "premultiplied edge channel {ch} mismatch: got {:?}",
                    got[1]
                );
            }
            // [0,1] Transparent white gutter must become (0, 0, 0, 0) (zero white halo).
            assert_eq!(got[2], [0, 0, 0, 0]);
            // [1,1] Mid-tone red @ 50% alpha must be premultiplied (~0x58, ~0x12, ~0x12, 0x80).
            assert!(got[3][0].abs_diff(0x58) <= 3, "got {:?}", got[3]);
            assert!(got[3][1].abs_diff(0x12) <= 3, "got {:?}", got[3]);
            assert!(got[3][3].abs_diff(0x80) <= 2, "got {:?}", got[3]);
        }
    }

    #[test]
    fn warp_blit_2x2_box_downsample_has_zero_transparent_gutter_bleed() {
        unsafe {
            let (device, ctx) = make_warp_device();
            let blitter =
                NativeTextureBlitter::new(&device).expect("NativeTextureBlitter::new failed");

            // 2x2 block: 1 opaque dark leather texel + 3 transparent white gutter texels.
            // Alpha-weighted 2x2 downsampling to 1x1 must yield alpha=0.25 and dark leather RGB * 0.25
            // with ZERO white bleed from the 3 (255, 255, 255, 0) neighbors.
            let pixels: [[u8; 4]; 4] = [
                [0x59, 0x38, 0x26, 0xFF],
                [0xFF, 0xFF, 0xFF, 0x00],
                [0xFF, 0xFF, 0xFF, 0x00],
                [0xFF, 0xFF, 0xFF, 0x00],
            ];
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 2,
                Height: 2,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: pixels.as_ptr() as *const c_void,
                SysMemPitch: 8,
                SysMemSlicePitch: 16,
            };
            let mut src_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&desc, Some(&init), Some(&mut src_tex))
                .expect("CreateTexture2D");
            let src_tex = src_tex.unwrap();
            let mut src_srv: Option<ID3D11ShaderResourceView> = None;
            device
                .CreateShaderResourceView(&src_tex, None, Some(&mut src_srv))
                .expect("CreateShaderResourceView");
            let src_srv = src_srv.unwrap();

            let out_srv = blitter
                .blit_with_explicit_dims(&device, &ctx, &src_srv, 2, 2, 1, 1, 2, true)
                .expect("2x2 downsample blit failed");
            let got = readback_srv_rgba(&device, &ctx, &out_srv, 1, 1);

            // Expected premultiplied RGB: [0x59, 0x38, 0x26] * 0.25 = [22, 14, 9], alpha = 64.
            assert!(
                got[0][0].abs_diff(22) <= 2,
                "white gutter bleed! got {:?}",
                got[0]
            );
            assert!(
                got[0][1].abs_diff(14) <= 2,
                "white gutter bleed! got {:?}",
                got[0]
            );
            assert!(
                got[0][2].abs_diff(9) <= 2,
                "white gutter bleed! got {:?}",
                got[0]
            );
            assert!(got[0][3].abs_diff(64) <= 2, "got {:?}", got[0]);
        }
    }
}
