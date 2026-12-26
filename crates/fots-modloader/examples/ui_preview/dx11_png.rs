//! Offscreen DX11 render target capture, backdrop painting, and zero-dependency PNG encoder.

use egui::{Color32, LayerId, Order, Pos2, Rect, Vec2};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

pub(super) const WIDTH: u32 = 1100;
pub(super) const HEIGHT: u32 = 660;
const CLEAR_RGBA: [f32; 4] = [0.063, 0.071, 0.094, 1.0]; // #101218

pub(super) struct OffscreenDx11 {
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    rt_tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    staging_tex: ID3D11Texture2D,
    renderer: egui_directx11::Renderer,
}

impl OffscreenDx11 {
    pub(super) fn new(width: u32, height: u32) -> Result<Self, String> {
        unsafe {
            let feature_levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;

            let mut hr = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            );
            if hr.is_err() {
                hr = D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                );
            }
            hr.map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

            let device = device.ok_or_else(|| "D3D11 device missing".to_string())?;
            let context = context.ok_or_else(|| "D3D11 context missing".to_string())?;

            let rt_desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut rt_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&rt_desc, None, Some(&mut rt_tex))
                .map_err(|e| format!("CreateTexture2D (RT) failed: {e}"))?;
            let rt_tex = rt_tex.ok_or_else(|| "RT texture missing".to_string())?;

            let mut rtv: Option<ID3D11RenderTargetView> = None;
            device
                .CreateRenderTargetView(&rt_tex, None, Some(&mut rtv))
                .map_err(|e| format!("CreateRenderTargetView failed: {e}"))?;
            let rtv = rtv.ok_or_else(|| "RTV missing".to_string())?;

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..rt_desc
            };
            let mut staging_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging_tex))
                .map_err(|e| format!("CreateTexture2D (staging) failed: {e}"))?;
            let staging_tex = staging_tex.ok_or_else(|| "staging texture missing".to_string())?;

            let renderer = egui_directx11::Renderer::new(&device)
                .map_err(|e| format!("egui_directx11::Renderer::new failed: {e}"))?;

            Ok(Self {
                _device: device,
                context,
                rt_tex,
                rtv,
                staging_tex,
                renderer,
            })
        }
    }

    pub(super) fn render_and_capture(
        &mut self,
        ctx: &egui::Context,
        full_output: egui::FullOutput,
        readback: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let (renderer_output, _platform_output, _viewport_output) =
            egui_directx11::split_output(full_output);

        unsafe {
            self.context.ClearRenderTargetView(&self.rtv, &CLEAR_RGBA);
            self.renderer
                .render(&self.context, &self.rtv, ctx, renderer_output)
                .map_err(|e| format!("egui_directx11::Renderer::render failed: {e}"))?;

            if !readback {
                return Ok(None);
            }

            self.context.CopyResource(&self.staging_tex, &self.rt_tex);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Map staging texture failed: {e}"))?;

            let mut rgba = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
            let src_base = mapped.pData as *const u8;
            let row_pitch = mapped.RowPitch as usize;
            for y in 0..(HEIGHT as usize) {
                let src_row =
                    core::slice::from_raw_parts(src_base.add(y * row_pitch), (WIDTH as usize) * 4);
                let dst_row = &mut rgba[y * (WIDTH as usize) * 4..(y + 1) * (WIDTH as usize) * 4];
                for x in 0..(WIDTH as usize) {
                    let s = x * 4;
                    dst_row[s] = src_row[s + 2]; // R
                    dst_row[s + 1] = src_row[s + 1]; // G
                    dst_row[s + 2] = src_row[s]; // B
                    dst_row[s + 3] = 255; // Opaque final framebuffer
                }
            }
            self.context.Unmap(&self.staging_tex, 0);
            Ok(Some(rgba))
        }
    }
}

/// Paint a subtle dark game-like backdrop so translucent window chrome & borders are clearly visible.
pub(super) fn paint_game_backdrop(ctx: &egui::Context) {
    let painter = ctx.layer_painter(LayerId::new(Order::Background, egui::Id::new("preview_bg")));
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH as f32, HEIGHT as f32));
    let bands = 24usize;
    let band_h = screen.height() / (bands as f32);
    for i in 0..bands {
        let t = (i as f32) / ((bands - 1) as f32);
        let r = (36.0 + (16.0 - 36.0) * t).round() as u8;
        let g = (31.0 + (18.0 - 31.0) * t).round() as u8;
        let b = (42.0 + (26.0 - 42.0) * t).round() as u8;
        let rect = Rect::from_min_max(
            Pos2::new(0.0, (i as f32) * band_h),
            Pos2::new(screen.right(), ((i + 1) as f32) * band_h + 1.0),
        );
        painter.rect_filled(rect, 0.0, Color32::from_rgb(r, g, b));
    }
    // Subtle dark architectural silhouette strips to reveal alpha translucency cleanly.
    painter.rect_filled(
        Rect::from_min_max(
            Pos2::new(0.0, 480.0),
            Pos2::new(WIDTH as f32, HEIGHT as f32),
        ),
        0.0,
        Color32::from_rgba_unmultiplied(10, 12, 18, 120),
    );
    painter.rect_filled(
        Rect::from_min_max(Pos2::new(620.0, 90.0), Pos2::new(980.0, 480.0)),
        4.0,
        Color32::from_rgba_unmultiplied(52, 46, 66, 42),
    );
}

// --- Zero-dependency uncompressed PNG encoder (valid 8-bit RGBA PNG) ---

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(payload);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

pub(super) fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((height as usize) * (stride + 1));
    for y in 0..(height as usize) {
        raw.push(0u8); // PNG filter type 0 (None)
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid
    let mut offset = 0usize;
    while offset < raw.len() {
        let chunk_len = (raw.len() - offset).min(65535);
        let is_final = offset + chunk_len == raw.len();
        zlib.push(u8::from(is_final));
        let len_u16 = chunk_len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}
