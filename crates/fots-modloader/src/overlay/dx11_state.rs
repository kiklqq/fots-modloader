//! DX11 GPU frame timer, pipeline state backup/restore, RTV creation, and swapchain probing.

use super::GPU_FRAME_MS_BITS;
use super::tex_blit::NativeTextureBlitter;
use core::ffi::c_void;
use core::mem::size_of;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::{HMODULE, HWND, RECT, S_OK};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    D3D_PRIMITIVE_TOPOLOGY, D3D_SRV_DIMENSION_TEXTURE2D, D3D_SRV_DIMENSION_TEXTURE2DARRAY,
    D3D_SRV_DIMENSION_TEXTURE2DMS, D3D_SRV_DIMENSION_TEXTURE2DMSARRAY,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_FLAG,
    D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP,
    D3D11_QUERY_TIMESTAMP_DISJOINT, D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RTV_DIMENSION_TEXTURE2D,
    D3D11_SDK_VERSION, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_TEX2D_ARRAY_SRV, D3D11_TEX2D_RTV,
    D3D11_TEX2D_SRV, D3D11_TEX2DMS_ARRAY_SRV, D3D11_VIEWPORT, D3D11CreateDeviceAndSwapChain,
    ID3D11BlendState, ID3D11Buffer, ID3D11ClassInstance, ID3D11DepthStencilState,
    ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext, ID3D11DomainShader,
    ID3D11GeometryShader, ID3D11HullShader, ID3D11InputLayout, ID3D11PixelShader, ID3D11Query,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11Resource, ID3D11SamplerState,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8X8_TYPELESS, DXGI_FORMAT_B8G8R8X8_UNORM,
    DXGI_FORMAT_BC1_TYPELESS, DXGI_FORMAT_BC1_UNORM, DXGI_FORMAT_BC2_TYPELESS,
    DXGI_FORMAT_BC2_UNORM, DXGI_FORMAT_BC3_TYPELESS, DXGI_FORMAT_BC3_UNORM,
    DXGI_FORMAT_BC4_TYPELESS, DXGI_FORMAT_BC4_UNORM, DXGI_FORMAT_BC5_TYPELESS,
    DXGI_FORMAT_BC5_UNORM, DXGI_FORMAT_BC6H_TYPELESS, DXGI_FORMAT_BC6H_UF16,
    DXGI_FORMAT_BC7_TYPELESS, DXGI_FORMAT_BC7_UNORM, DXGI_FORMAT_R8_TYPELESS, DXGI_FORMAT_R8_UNORM,
    DXGI_FORMAT_R8G8_TYPELESS, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_TYPELESS,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R16_TYPELESS,
    DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_TYPELESS,
    DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32G32B32A32_FLOAT,
    DXGI_FORMAT_R32G32B32A32_TYPELESS, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HRESULT, IUnknown, Interface};

const SWAPCHAIN_VTABLE_PRESENT: usize = 8;
const SWAPCHAIN_VTABLE_RESIZE_BUFFERS: usize = 13;

/// Maximum number of native DX11 SRVs cached in `egui_directx11::Renderer` before FIFO eviction.
const MAX_NATIVE_TEXTURES: usize = 256;

/// Map Unity's `*_TYPELESS` DXGI texture formats to a concrete SRV-readable format.
/// Returns `None` for already-typed formats so DX11 auto-derives the exact SRV description.
pub(crate) fn resolve_typeless_srv_format(fmt: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match fmt {
        DXGI_FORMAT_R8G8B8A8_TYPELESS => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        DXGI_FORMAT_B8G8R8A8_TYPELESS => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
        DXGI_FORMAT_B8G8R8X8_TYPELESS => Some(DXGI_FORMAT_B8G8R8X8_UNORM),
        DXGI_FORMAT_BC1_TYPELESS => Some(DXGI_FORMAT_BC1_UNORM),
        DXGI_FORMAT_BC2_TYPELESS => Some(DXGI_FORMAT_BC2_UNORM),
        DXGI_FORMAT_BC3_TYPELESS => Some(DXGI_FORMAT_BC3_UNORM),
        DXGI_FORMAT_BC4_TYPELESS => Some(DXGI_FORMAT_BC4_UNORM),
        DXGI_FORMAT_BC5_TYPELESS => Some(DXGI_FORMAT_BC5_UNORM),
        DXGI_FORMAT_BC6H_TYPELESS => Some(DXGI_FORMAT_BC6H_UF16),
        DXGI_FORMAT_BC7_TYPELESS => Some(DXGI_FORMAT_BC7_UNORM),
        DXGI_FORMAT_R16G16B16A16_TYPELESS => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        DXGI_FORMAT_R32G32B32A32_TYPELESS => Some(DXGI_FORMAT_R32G32B32A32_FLOAT),
        DXGI_FORMAT_R8_TYPELESS => Some(DXGI_FORMAT_R8_UNORM),
        DXGI_FORMAT_R8G8_TYPELESS => Some(DXGI_FORMAT_R8G8_UNORM),
        DXGI_FORMAT_R16_TYPELESS => Some(DXGI_FORMAT_R16_UNORM),
        DXGI_FORMAT_R32_TYPELESS => Some(DXGI_FORMAT_R32_FLOAT),
        _ => None,
    }
}

/// Resolve an owned `ID3D11ShaderResourceView` from an opaque DX11 COM pointer.
///
/// Accepts either a direct `ID3D11ShaderResourceView*` OR a Unity `Texture.GetNativeTexturePtr()`
/// (`ID3D11Texture2D*` / `ID3D11Resource*`), using real COM `QueryInterface` so a non-SRV resource
/// is never blindly bound to `PSSetShaderResources`.
#[cfg(test)]
pub(crate) unsafe fn resolve_srv_from_native_ptr(
    device: &ID3D11Device,
    native_ptr: *mut c_void,
) -> Option<ID3D11ShaderResourceView> {
    unsafe { resolve_srv_with_optional_blit(device, None, None, native_ptr) }
}

unsafe fn resolve_srv_with_optional_blit(
    device: &ID3D11Device,
    ctx: Option<&ID3D11DeviceContext>,
    blitter: Option<&NativeTextureBlitter>,
    native_ptr: *mut c_void,
) -> Option<ID3D11ShaderResourceView> {
    unsafe {
        if native_ptr.is_null() {
            return None;
        }
        let unknown = IUnknown::from_raw_borrowed(&native_ptr)?;

        // 1. Already an ID3D11ShaderResourceView*: QueryInterface validates type and AddRefs safely.
        if let Ok(srv) = unknown.cast::<ID3D11ShaderResourceView>() {
            return Some(srv);
        }

        // 2. Unity DX11 Texture.GetNativeTexturePtr() returns ID3D11Texture2D* (not an SRV!).
        if let Ok(tex2d) = unknown.cast::<ID3D11Texture2D>() {
            let mut desc = core::mem::zeroed();
            tex2d.GetDesc(&mut desc);
            if (desc.BindFlags & (D3D11_BIND_SHADER_RESOURCE.0 as u32)) == 0 {
                return None;
            }
            let resource: ID3D11Resource = tex2d.cast().ok()?;
            let mut srv: Option<ID3D11ShaderResourceView> = None;

            if let Some(typed_fmt) = resolve_typeless_srv_format(desc.Format) {
                let mut srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: typed_fmt,
                    ..Default::default()
                };
                if desc.SampleDesc.Count > 1 {
                    if desc.ArraySize > 1 {
                        srv_desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2DMSARRAY;
                        srv_desc.Anonymous.Texture2DMSArray = D3D11_TEX2DMS_ARRAY_SRV {
                            FirstArraySlice: 0,
                            ArraySize: desc.ArraySize,
                        };
                    } else {
                        srv_desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2DMS;
                    }
                } else if desc.ArraySize > 1 {
                    srv_desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2DARRAY;
                    srv_desc.Anonymous.Texture2DArray = D3D11_TEX2D_ARRAY_SRV {
                        MostDetailedMip: 0,
                        MipLevels: u32::MAX,
                        FirstArraySlice: 0,
                        ArraySize: desc.ArraySize,
                    };
                } else {
                    srv_desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2D;
                    srv_desc.Anonymous.Texture2D = D3D11_TEX2D_SRV {
                        MostDetailedMip: 0,
                        MipLevels: u32::MAX,
                    };
                }
                if device
                    .CreateShaderResourceView(&resource, Some(&srv_desc), Some(&mut srv))
                    .is_err()
                {
                    return None;
                }
            } else if device
                .CreateShaderResourceView(&resource, None, Some(&mut srv))
                .is_err()
            {
                return None;
            }

            let raw_srv = srv?;
            // Convert single-sample 2D Unity textures (e.g. BC3_UNORM_SRGB straight-alpha SpriteAtlases)
            // into premultiplied sRGB R8G8B8A8_UNORM once per cached atlas page for egui-directx11.
            if desc.SampleDesc.Count <= 1
                && desc.ArraySize <= 1
                && let (Some(ctx), Some(blitter)) = (ctx, blitter)
                && let Some(converted) = blitter.blit_texture2d(device, ctx, &raw_srv, &desc)
            {
                return Some(converted);
            }
            return Some(raw_srv);
        }

        // 3. Fallback for any other ID3D11Resource (e.g. Texture1D / Texture3D).
        if let Ok(resource) = unknown.cast::<ID3D11Resource>() {
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            if device
                .CreateShaderResourceView(&resource, None, Some(&mut srv))
                .is_ok()
            {
                return srv;
            }
        }

        None
    }
}

/// Render-thread cache mapping raw Unity `ID3D11Texture2D*` or `ID3D11ShaderResourceView*`
/// pointers to `egui::TextureId`.
///
/// Validates every COM pointer with `QueryInterface`, creates an owned premultiplied sRGB
/// `ID3D11ShaderResourceView` when given a Unity `Texture2D`, and clears automatically on scene
/// transitions so reused addresses never hit stale SRVs.
#[derive(Default)]
pub(super) struct NativeTextureCache {
    entries: HashMap<usize, Option<egui::TextureId>>,
    order: VecDeque<usize>,
    pending_unregister: Vec<egui::TextureId>,
    blitter: Option<NativeTextureBlitter>,
    blitter_attempted: bool,
}

impl NativeTextureCache {
    pub(super) unsafe fn get_or_register(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        renderer: &mut egui_directx11::Renderer,
        native_ptr: *mut c_void,
    ) -> Option<egui::TextureId> {
        unsafe {
            if native_ptr.is_null() {
                return None;
            }
            let key = native_ptr as usize;
            if let Some(&cached) = self.entries.get(&key) {
                return cached;
            }

            if !self.blitter_attempted {
                self.blitter_attempted = true;
                self.blitter = NativeTextureBlitter::new(device);
            }

            while self.entries.len() >= MAX_NATIVE_TEXTURES {
                if let Some(evicted_key) = self.order.pop_front() {
                    if let Some(Some(evicted_tid)) = self.entries.remove(&evicted_key) {
                        // Defer unregister until after `renderer.render(...)` finishes the current frame.
                        self.pending_unregister.push(evicted_tid);
                    }
                } else {
                    break;
                }
            }

            let resolved = resolve_srv_with_optional_blit(
                device,
                Some(ctx),
                self.blitter.as_ref(),
                native_ptr,
            )
            .map(|owned_srv| renderer.register_user_texture(owned_srv));
            self.entries.insert(key, resolved);
            self.order.push_back(key);
            resolved
        }
    }

    pub(super) fn flush_pending_unregisters(&mut self, renderer: &mut egui_directx11::Renderer) {
        for tid in self.pending_unregister.drain(..) {
            renderer.unregister_user_texture(tid);
        }
    }

    pub(super) fn clear_all(&mut self, renderer: &mut egui_directx11::Renderer) {
        self.flush_pending_unregisters(renderer);
        for (_, maybe_tid) in self.entries.drain() {
            if let Some(tid) = maybe_tid {
                renderer.unregister_user_texture(tid);
            }
        }
        self.order.clear();
    }
}

// --- Triple-Buffered Non-Stalling DX11 GPU Frame Timer ---

struct GpuTimerSlot {
    disjoint: ID3D11Query,
    ts_start: ID3D11Query,
    ts_end: ID3D11Query,
    in_flight: bool,
}

pub(super) struct GpuFrameTimer {
    slots: [GpuTimerSlot; 3],
    write_idx: usize,
    active_slot: Option<usize>,
}

#[inline]
unsafe fn get_query_data_raw<T>(
    ctx: &ID3D11DeviceContext,
    query: &ID3D11Query,
    out: &mut T,
) -> HRESULT {
    unsafe {
        (Interface::vtable(ctx).GetData)(
            Interface::as_raw(ctx),
            Interface::as_raw(query),
            out as *mut T as *mut c_void,
            size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    }
}

impl GpuFrameTimer {
    pub(super) fn new(device: &ID3D11Device) -> windows::core::Result<Self> {
        let make_slot = || -> windows::core::Result<GpuTimerSlot> {
            let mut disjoint = None;
            let mut ts_start = None;
            let mut ts_end = None;
            unsafe {
                device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: D3D11_QUERY_TIMESTAMP_DISJOINT,
                        MiscFlags: 0,
                    },
                    Some(&mut disjoint),
                )?;
                device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: D3D11_QUERY_TIMESTAMP,
                        MiscFlags: 0,
                    },
                    Some(&mut ts_start),
                )?;
                device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: D3D11_QUERY_TIMESTAMP,
                        MiscFlags: 0,
                    },
                    Some(&mut ts_end),
                )?;
            }
            Ok(GpuTimerSlot {
                disjoint: disjoint.unwrap(),
                ts_start: ts_start.unwrap(),
                ts_end: ts_end.unwrap(),
                in_flight: false,
            })
        };

        Ok(Self {
            slots: [make_slot()?, make_slot()?, make_slot()?],
            write_idx: 0,
            active_slot: None,
        })
    }

    pub(super) fn on_present(&mut self, ctx: &ID3D11DeviceContext) {
        unsafe {
            if let Some(prev) = self.active_slot.take() {
                let slot = &mut self.slots[prev];
                ctx.End(&slot.ts_end);
                ctx.End(&slot.disjoint);
                slot.in_flight = true;
            }

            let read_idx = (self.write_idx + 1) % 3;
            if self.slots[read_idx].in_flight {
                let slot = &mut self.slots[read_idx];
                let mut disjoint_data = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
                let hr_d = get_query_data_raw(ctx, &slot.disjoint, &mut disjoint_data);
                if hr_d == S_OK {
                    let mut t_start: u64 = 0;
                    let mut t_end: u64 = 0;
                    let hr_s = get_query_data_raw(ctx, &slot.ts_start, &mut t_start);
                    let hr_e = get_query_data_raw(ctx, &slot.ts_end, &mut t_end);
                    if hr_s == S_OK && hr_e == S_OK {
                        slot.in_flight = false;
                        if !disjoint_data.Disjoint.as_bool()
                            && disjoint_data.Frequency > 0
                            && t_end >= t_start
                        {
                            let ms = (((t_end - t_start) as f64) * 1000.0
                                / (disjoint_data.Frequency as f64))
                                as f32;
                            GPU_FRAME_MS_BITS.store(ms.to_bits(), Ordering::Relaxed);
                        }
                    }
                }
            }

            let cur_idx = self.write_idx;
            if !self.slots[cur_idx].in_flight {
                let slot = &self.slots[cur_idx];
                ctx.Begin(&slot.disjoint);
                ctx.End(&slot.ts_start);
                self.active_slot = Some(cur_idx);
            }
            self.write_idx = (self.write_idx + 1) % 3;
        }
    }
}

// --- D3D11 Pipeline State Backup / Restore ---

pub(super) struct SavedD3D11State {
    scissor_count: u32,
    scissors: [RECT; 16],
    viewport_count: u32,
    viewports: [D3D11_VIEWPORT; 16],
    rs_state: Option<ID3D11RasterizerState>,
    blend_state: Option<ID3D11BlendState>,
    blend_factor: [f32; 4],
    sample_mask: u32,
    ds_state: Option<ID3D11DepthStencilState>,
    stencil_ref: u32,
    rtvs: [Option<ID3D11RenderTargetView>; 8],
    dsv: Option<ID3D11DepthStencilView>,
    ps_srv: [Option<ID3D11ShaderResourceView>; 1],
    ps_sampler: [Option<ID3D11SamplerState>; 1],
    ps_cb: [Option<ID3D11Buffer>; 1],
    ps: Option<ID3D11PixelShader>,
    vs: Option<ID3D11VertexShader>,
    gs: Option<ID3D11GeometryShader>,
    hs: Option<ID3D11HullShader>,
    ds: Option<ID3D11DomainShader>,
    topology: D3D_PRIMITIVE_TOPOLOGY,
    index_buffer: Option<ID3D11Buffer>,
    index_format: DXGI_FORMAT,
    index_offset: u32,
    vb: [Option<ID3D11Buffer>; 1],
    vb_stride: [u32; 1],
    vb_offset: [u32; 1],
    input_layout: Option<ID3D11InputLayout>,
}

impl SavedD3D11State {
    pub(super) unsafe fn capture(ctx: &ID3D11DeviceContext) -> Self {
        unsafe {
            let mut scissor_count = 16u32;
            let mut scissors = [RECT::default(); 16];
            ctx.RSGetScissorRects(&mut scissor_count, Some(scissors.as_mut_ptr()));

            let mut viewport_count = 16u32;
            let mut viewports = [D3D11_VIEWPORT::default(); 16];
            ctx.RSGetViewports(&mut viewport_count, Some(viewports.as_mut_ptr()));

            let rs_state = ctx.RSGetState().ok();

            let mut blend_state = None;
            let mut blend_factor = [0.0f32; 4];
            let mut sample_mask = 0u32;
            ctx.OMGetBlendState(
                Some(&mut blend_state),
                Some(&mut blend_factor),
                Some(&mut sample_mask),
            );

            let mut ds_state = None;
            let mut stencil_ref = 0u32;
            ctx.OMGetDepthStencilState(Some(&mut ds_state), Some(&mut stencil_ref));

            let mut rtvs: [Option<ID3D11RenderTargetView>; 8] = Default::default();
            let mut dsv = None;
            ctx.OMGetRenderTargets(Some(&mut rtvs), Some(&mut dsv));

            let mut ps_srv: [Option<ID3D11ShaderResourceView>; 1] = [None];
            ctx.PSGetShaderResources(0, Some(&mut ps_srv));

            let mut ps_sampler: [Option<ID3D11SamplerState>; 1] = [None];
            ctx.PSGetSamplers(0, Some(&mut ps_sampler));

            let mut ps_cb: [Option<ID3D11Buffer>; 1] = [None];
            ctx.PSGetConstantBuffers(0, Some(&mut ps_cb));

            let mut ps = None;
            let mut ps_ci_cnt = 0u32;
            ctx.PSGetShader(&mut ps, None, Some(&mut ps_ci_cnt));

            let mut vs = None;
            let mut vs_ci_cnt = 0u32;
            ctx.VSGetShader(&mut vs, None, Some(&mut vs_ci_cnt));

            let mut gs = None;
            let mut gs_ci_cnt = 0u32;
            ctx.GSGetShader(&mut gs, None, Some(&mut gs_ci_cnt));

            let mut hs = None;
            let mut hs_ci_cnt = 0u32;
            ctx.HSGetShader(&mut hs, None, Some(&mut hs_ci_cnt));

            let mut ds = None;
            let mut ds_ci_cnt = 0u32;
            ctx.DSGetShader(&mut ds, None, Some(&mut ds_ci_cnt));

            let topology = ctx.IAGetPrimitiveTopology();

            let mut index_buffer = None;
            let mut index_format = DXGI_FORMAT::default();
            let mut index_offset = 0u32;
            ctx.IAGetIndexBuffer(
                Some(&mut index_buffer),
                Some(&mut index_format),
                Some(&mut index_offset),
            );

            let mut vb: [Option<ID3D11Buffer>; 1] = [None];
            let mut vb_stride = [0u32; 1];
            let mut vb_offset = [0u32; 1];
            ctx.IAGetVertexBuffers(
                0,
                1,
                Some(vb.as_mut_ptr()),
                Some(vb_stride.as_mut_ptr()),
                Some(vb_offset.as_mut_ptr()),
            );

            let input_layout = ctx.IAGetInputLayout().ok();

            Self {
                scissor_count,
                scissors,
                viewport_count,
                viewports,
                rs_state,
                blend_state,
                blend_factor,
                sample_mask,
                ds_state,
                stencil_ref,
                rtvs,
                dsv,
                ps_srv,
                ps_sampler,
                ps_cb,
                ps,
                vs,
                gs,
                hs,
                ds,
                topology,
                index_buffer,
                index_format,
                index_offset,
                vb,
                vb_stride,
                vb_offset,
                input_layout,
            }
        }
    }

    pub(super) unsafe fn restore(self, ctx: &ID3D11DeviceContext) {
        unsafe {
            let empty_ci: &[Option<ID3D11ClassInstance>] = &[];
            ctx.RSSetScissorRects(Some(&self.scissors[..self.scissor_count as usize]));
            ctx.RSSetViewports(Some(&self.viewports[..self.viewport_count as usize]));
            ctx.RSSetState(self.rs_state.as_ref());
            ctx.OMSetBlendState(
                self.blend_state.as_ref(),
                Some(&self.blend_factor),
                self.sample_mask,
            );
            ctx.OMSetDepthStencilState(self.ds_state.as_ref(), self.stencil_ref);
            ctx.OMSetRenderTargets(Some(&self.rtvs), self.dsv.as_ref());
            ctx.PSSetShaderResources(0, Some(&self.ps_srv));
            ctx.PSSetSamplers(0, Some(&self.ps_sampler));
            ctx.PSSetConstantBuffers(0, Some(&self.ps_cb));
            ctx.PSSetShader(self.ps.as_ref(), Some(empty_ci));
            ctx.VSSetShader(self.vs.as_ref(), Some(empty_ci));
            ctx.GSSetShader(self.gs.as_ref(), Some(empty_ci));
            ctx.HSSetShader(self.hs.as_ref(), Some(empty_ci));
            ctx.DSSetShader(self.ds.as_ref(), Some(empty_ci));
            ctx.IASetPrimitiveTopology(self.topology);
            ctx.IASetIndexBuffer(
                self.index_buffer.as_ref(),
                self.index_format,
                self.index_offset,
            );
            ctx.IASetVertexBuffers(
                0,
                1,
                Some(self.vb.as_ptr()),
                Some(self.vb_stride.as_ptr()),
                Some(self.vb_offset.as_ptr()),
            );
            ctx.IASetInputLayout(self.input_layout.as_ref());
        }
    }
}

pub(super) unsafe fn create_backbuffer_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain,
) -> windows::core::Result<ID3D11RenderTargetView> {
    unsafe {
        let back_buffer: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
        let mut tex_desc = core::mem::zeroed();
        back_buffer.GetDesc(&mut tex_desc);

        let non_srgb_format = match tex_desc.Format {
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
            _ => None,
        };

        let mut rtv = None;
        if let Some(fmt) = non_srgb_format {
            let mut rtv_desc = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: fmt,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            rtv_desc.Anonymous.Texture2D = D3D11_TEX2D_RTV { MipSlice: 0 };
            device.CreateRenderTargetView(&back_buffer, Some(&rtv_desc), Some(&mut rtv))?;
        } else {
            device.CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))?;
        }
        Ok(rtv.unwrap())
    }
}

/// Create a windowed DX11 device, context, and swapchain (hardware with WARP fallback).
pub(crate) unsafe fn create_dx11_device_and_swapchain(
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<(IDXGISwapChain, ID3D11Device, ID3D11DeviceContext), String> {
    unsafe {
        let sd = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 1,
            BufferDesc: DXGI_MODE_DESC {
                Width: width.max(1),
                Height: height.max(1),
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: hwnd,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };

        let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
        let mut swap_chain: Option<IDXGISwapChain> = None;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;

        let mut hr = D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&sd),
            Some(&mut swap_chain),
            Some(&mut device),
            None,
            Some(&mut context),
        );
        if hr.is_err() {
            hr = D3D11CreateDeviceAndSwapChain(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&sd),
                Some(&mut swap_chain),
                Some(&mut device),
                None,
                Some(&mut context),
            );
        }
        hr.map_err(|e| format!("D3D11CreateDeviceAndSwapChain failed: {e}"))?;

        let swap_chain = swap_chain.ok_or_else(|| "IDXGISwapChain was null".to_string())?;
        let device = device.ok_or_else(|| "ID3D11Device was null".to_string())?;
        let context = context.ok_or_else(|| "ID3D11DeviceContext was null".to_string())?;
        Ok((swap_chain, device, context))
    }
}

pub(super) unsafe fn probe_swapchain_vtable() -> Result<(*mut c_void, *mut c_void), String> {
    unsafe {
        let class_name: Vec<u16> = crate::wide_nul("STATIC");
        let window_name: Vec<u16> = crate::wide_nul("fots_loader_dx11_probe");
        let dummy_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_name.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| format!("CreateWindowExW dummy failed: {e}"))?;

        let result = match create_dx11_device_and_swapchain(dummy_hwnd, 64, 64) {
            Ok((sc, device, context)) => {
                let vtable = *(sc.as_raw() as *const *const *mut c_void);
                let present_ptr = *vtable.add(SWAPCHAIN_VTABLE_PRESENT);
                let resize_ptr = *vtable.add(SWAPCHAIN_VTABLE_RESIZE_BUFFERS);
                drop(sc);
                drop(context);
                drop(device);
                Ok((present_ptr, resize_ptr))
            }
            Err(e) => Err(e),
        };

        let _ = DestroyWindow(dummy_hwnd);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice,
    };

    #[test]
    fn typeless_format_mapping_covers_common_unity_formats() {
        assert_eq!(
            resolve_typeless_srv_format(DXGI_FORMAT_R8G8B8A8_TYPELESS),
            Some(DXGI_FORMAT_R8G8B8A8_UNORM)
        );
        assert_eq!(
            resolve_typeless_srv_format(DXGI_FORMAT_B8G8R8A8_TYPELESS),
            Some(DXGI_FORMAT_B8G8R8A8_UNORM)
        );
        assert_eq!(
            resolve_typeless_srv_format(DXGI_FORMAT_BC7_TYPELESS),
            Some(DXGI_FORMAT_BC7_UNORM)
        );
        assert_eq!(
            resolve_typeless_srv_format(DXGI_FORMAT_R8G8B8A8_UNORM),
            None
        );
    }

    #[test]
    fn native_texture_resolver_converts_unity_texture2d_and_typeless_to_valid_srv() {
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let mut device: Option<ID3D11Device> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .expect("WARP D3D11CreateDevice failed");
            let device = device.expect("WARP device was null");

            // 1. Standard Unity Texture2D (ID3D11Texture2D* with BIND_SHADER_RESOURCE) -> valid SRV.
            let make_tex = |fmt: DXGI_FORMAT, bind_flags: u32| -> ID3D11Texture2D {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: 16,
                    Height: 16,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: fmt,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: bind_flags,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut tex: Option<ID3D11Texture2D> = None;
                device
                    .CreateTexture2D(&desc, None, Some(&mut tex))
                    .expect("CreateTexture2D failed");
                tex.expect("ID3D11Texture2D was null")
            };

            let rgba_tex = make_tex(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D11_BIND_SHADER_RESOURCE.0 as u32,
            );
            let resolved_from_tex = resolve_srv_from_native_ptr(&device, rgba_tex.as_raw());
            assert!(
                resolved_from_tex.is_some(),
                "ID3D11Texture2D* (Unity GetNativeTexturePtr) must resolve to a valid SRV"
            );

            // 2. Direct ID3D11ShaderResourceView* passthrough succeeds via QueryInterface.
            let direct_srv = resolved_from_tex.unwrap();
            let resolved_from_srv = resolve_srv_from_native_ptr(&device, direct_srv.as_raw());
            assert!(
                resolved_from_srv.is_some(),
                "direct ID3D11ShaderResourceView* must pass through QueryInterface"
            );

            // 3. Unity TYPELESS Texture2D -> valid typed SRV.
            let typeless_tex = make_tex(
                DXGI_FORMAT_R8G8B8A8_TYPELESS,
                D3D11_BIND_SHADER_RESOURCE.0 as u32,
            );
            let resolved_typeless = resolve_srv_from_native_ptr(&device, typeless_tex.as_raw());
            assert!(
                resolved_typeless.is_some(),
                "TYPELESS ID3D11Texture2D* must resolve via explicit typed SRV desc"
            );

            // 4. Non-SRV-bindable Texture2D -> returns None cleanly without crashing.
            let rt_only_tex = make_tex(
                DXGI_FORMAT_R8G8B8A8_UNORM,
                D3D11_BIND_RENDER_TARGET.0 as u32,
            );
            assert!(
                resolve_srv_from_native_ptr(&device, rt_only_tex.as_raw()).is_none(),
                "texture without D3D11_BIND_SHADER_RESOURCE must be rejected safely"
            );

            // 5. Null pointer -> None.
            assert!(resolve_srv_from_native_ptr(&device, core::ptr::null_mut()).is_none());
        }
    }
}
