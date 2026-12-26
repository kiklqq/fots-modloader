//! Synthetic plugin tabs, plugin rows, and log entries used by `ui_preview`.

use core::ffi::c_void;
use fots_modloader_abi::UiApi;
use modloader::log_store::{self, LVL_DEBUG, LVL_ERROR, LVL_INFO, LVL_WARN};
use modloader::plugins::{PhaseStatus, PluginUiRow};
use std::ffi::CString;

fn cstr(s: &str) -> CString {
    CString::new(s).expect("static CString without NUL")
}

pub(super) struct MpPreviewState {
    active_subtab: usize,
    host_port: [u8; 32],
    host_port_len: usize,
    server_addr: [u8; 64],
    server_addr_len: usize,
}

impl Default for MpPreviewState {
    fn default() -> Self {
        let mut host_port = [0u8; 32];
        let port_bytes = b"7777";
        host_port[..port_bytes.len()].copy_from_slice(port_bytes);

        let mut server_addr = [0u8; 64];
        let addr_bytes = b"192.168.1.42:7777";
        server_addr[..addr_bytes.len()].copy_from_slice(addr_bytes);

        Self {
            active_subtab: 0,
            host_port,
            host_port_len: port_bytes.len(),
            server_addr,
            server_addr_len: addr_bytes.len(),
        }
    }
}

pub(super) unsafe extern "C" fn draw_profiler_preview_tab(
    ui: *mut c_void,
    api: *const UiApi,
    _user_data: *mut c_void,
) {
    unsafe {
        let api = &*api;
        let h = cstr("Frame Timing (120-sample ring)");
        let lbl = cstr("Present: 13.89 ms (72.0 FPS) | DX11 GPU: 4.62 ms");
        (api.heading)(ui, h.as_ptr());
        (api.label)(ui, lbl.as_ptr());
        let samples = [
            13.6f32, 13.8, 14.1, 13.9, 13.7, 14.2, 13.8, 13.9, 14.0, 13.8, 13.9, 13.7,
        ];
        (api.sparkline)(ui, samples.as_ptr(), samples.len(), 20.0, 64.0);
    }
}

unsafe extern "C" fn draw_mp_subtab_bar(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) {
    unsafe {
        let api = &*api;
        let state = &mut *(user_data as *mut MpPreviewState);
        for (idx, title) in ["Connect", "Players", "Character", "Chat"]
            .iter()
            .enumerate()
        {
            let ct = cstr(title);
            let selected = u8::from(state.active_subtab == idx);
            if (api.selectable_tab)(ui, ct.as_ptr(), selected) != 0 {
                state.active_subtab = idx;
            }
        }
    }
}

unsafe extern "C" fn draw_mp_host_row(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void) {
    unsafe {
        let api = &*api;
        let state = &mut *(user_data as *mut MpPreviewState);
        let lbl = cstr("Port");
        let btn = cstr("Start Host");
        let _ = (api.text_input)(
            ui,
            lbl.as_ptr(),
            state.host_port.as_mut_ptr(),
            state.host_port.len(),
            &mut state.host_port_len,
        );
        let _ = (api.button)(ui, btn.as_ptr());
    }
}

unsafe extern "C" fn draw_mp_connect_row(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) {
    unsafe {
        let api = &*api;
        let state = &mut *(user_data as *mut MpPreviewState);
        let lbl = cstr("Server");
        let btn_conn = cstr("Connect");
        let btn_disc = cstr("Disconnect");
        let _ = (api.text_input)(
            ui,
            lbl.as_ptr(),
            state.server_addr.as_mut_ptr(),
            state.server_addr.len(),
            &mut state.server_addr_len,
        );
        let _ = (api.button)(ui, btn_conn.as_ptr());
        let _ = (api.button)(ui, btn_disc.as_ptr());
    }
}

pub(super) unsafe extern "C" fn draw_multiplayer_preview_tab(
    ui: *mut c_void,
    api: *const UiApi,
    user_data: *mut c_void,
) {
    unsafe {
        let api = &*api;
        (api.horizontal_begin)(ui, draw_mp_subtab_bar, user_data);
        (api.separator)(ui);

        let host_h = cstr("Host");
        (api.heading)(ui, host_h.as_ptr());
        (api.horizontal_begin)(ui, draw_mp_host_row, user_data);

        (api.separator)(ui);

        let connect_h = cstr("Connect");
        (api.heading)(ui, connect_h.as_ptr());
        (api.horizontal_begin)(ui, draw_mp_connect_row, user_data);

        (api.separator)(ui);

        let status = cstr("Status: ONLINE (Client)");
        (api.colored_label)(ui, 95, 185, 255, status.as_ptr());

        let sync_ok = cstr("World snapshot synchronized (142/142 entities)");
        (api.colored_label)(ui, 130, 225, 185, sync_ok.as_ptr());

        let peer_line =
            cstr("Local Peer: #2 | Peers: 3 | Scene: 4 | Hooks: OK | Addr: 192.168.1.42:7777");
        (api.label)(ui, peer_line.as_ptr());

        let barrier = cstr("Loading Barrier: Idle");
        (api.label)(ui, barrier.as_ptr());

        let counters = cstr("TX: 1842 pkts (118.4 KiB) | RX: 2910 pkts (264.7 KiB) | Stale Ch0: 0");
        (api.label)(ui, counters.as_ptr());
    }
}

pub(super) fn sample_plugins() -> Vec<PluginUiRow> {
    vec![
        PluginUiRow {
            filename: "fots_portable.dll".to_string(),
            name: "portable".to_string(),
            version: "0.2.0".to_string(),
            load_order: -100,
            early_status: PhaseStatus::Ok,
            runtime_status: PhaseStatus::NotRequested,
        },
        PluginUiRow {
            filename: "fots_profiler.dll".to_string(),
            name: "profiler".to_string(),
            version: "0.2.0".to_string(),
            load_order: 10,
            early_status: PhaseStatus::NotRequested,
            runtime_status: PhaseStatus::Ok,
        },
        PluginUiRow {
            filename: "fots_multiplayer.dll".to_string(),
            name: "multiplayer".to_string(),
            version: "0.2.0".to_string(),
            load_order: 50,
            early_status: PhaseStatus::NotRequested,
            runtime_status: PhaseStatus::Ok,
        },
    ]
}

pub(super) fn populate_sample_logs() {
    let ring = log_store::global_ring();
    ring.clear();
    let entries: &[(u64, u32, u8, &str, &str)] = &[
        (
            12,
            4120,
            LVL_INFO,
            "loader",
            "fots-loader starting (log_format=jsonl, dedup=true)",
        ),
        (
            24,
            4120,
            LVL_INFO,
            "plugins",
            "loaded plugin 'portable' v0.2.0 (load_order=-100)",
        ),
        (
            38,
            4120,
            LVL_DEBUG,
            "portable",
            "redirected LocalLow save path -> .\\PortableData\\SaveData",
        ),
        (
            145,
            4120,
            LVL_INFO,
            "loader",
            "GameAssembly.dll verified (sha256 ok) & Il2CppApi ready at 0x7FF954000000",
        ),
        (
            188,
            4120,
            LVL_INFO,
            "plugins",
            "Phase 1 runtime_init OK: profiler",
        ),
        (
            210,
            4120,
            LVL_INFO,
            "plugins",
            "Phase 1 runtime_init OK: multiplayer",
        ),
        (
            320,
            5844,
            LVL_INFO,
            "overlay",
            "DX11 egui overlay initialized (gpu_timer=true, format=B8G8R8A8_UNORM)",
        ),
        (
            1420,
            4120,
            LVL_DEBUG,
            "multiplayer",
            "bound remote avatar proxy #2 -> preset 'Swallow_B'",
        ),
        (
            2890,
            6108,
            LVL_WARN,
            "multiplayer",
            "jitter spike on peer #3 (rtt=118ms, interpolating 2 ticks)",
        ),
        (
            4115,
            5844,
            LVL_DEBUG,
            "profiler",
            "frame window settled: 72.0 FPS avg, 13.89 ms present, 4.62 ms GPU",
        ),
        (
            5602,
            6108,
            LVL_ERROR,
            "multiplayer",
            "stale snapshot chunk #19 rejected (epoch mismatch 3 != 4); requested retransmit",
        ),
        (
            5714,
            6108,
            LVL_INFO,
            "multiplayer",
            "retransmitted chunk #19 applied; world state converged (142/142 entities)",
        ),
        (
            6290,
            4120,
            LVL_WARN,
            "portable",
            "blocked out-of-tree telemetry write to %APPDATA%\\Unity\\Analytics",
        ),
        (
            7012,
            5844,
            LVL_INFO,
            "overlay",
            "registered quick-chat send sink (T hotkey active while mp_connected=1)",
        ),
    ];
    for &(ts, tid, lvl, src, msg) in entries {
        ring.push(ts, tid, lvl, src, msg);
    }
}
