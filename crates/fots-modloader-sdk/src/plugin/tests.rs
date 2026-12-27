use super::*;
use crate::plugin::runtime::PluginRuntime;
use core::ffi::CStr;
use core::mem::size_of;
use fots_modloader_abi::{
    ChatSendFn, FOTS_ABI_VERSION, HookApi, HostApi, MainThreadTaskFn, PluginCallbacks,
    PrelaunchUiDrawFn, UiApi, UiChildFn, UiColumnFn, UiTabDrawFn,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct MockHostState {
    logs: Vec<(u32, String, String)>,
    flags: HashMap<String, u8>,
    chat_hud: Vec<(String, String)>,
    callbacks: Option<PluginCallbacks>,
    sync_dll_cb: Option<(
        unsafe extern "C" fn(*const c_char, usize, *mut c_void),
        usize,
    )>,
    ui_tab: Option<(String, UiTabDrawFn, usize)>,
    chat_sink: Option<(ChatSendFn, usize)>,
    main_queue: Vec<(MainThreadTaskFn, usize)>,
}

// SAFETY: Test-only mock state synchronized by `MOCK_HOST` mutex and `MOCK_HOST_TEST_LOCK`.
unsafe impl Send for MockHostState {}

static MOCK_HOST: OnceLock<Mutex<MockHostState>> = OnceLock::new();
static MOCK_HOST_TEST_LOCK: Mutex<()> = Mutex::new(());

fn mock_state() -> &'static Mutex<MockHostState> {
    MOCK_HOST.get_or_init(|| Mutex::new(MockHostState::default()))
}

unsafe extern "C" fn h_create_raw(_: *mut c_void, _: *mut c_void, out: *mut *mut c_void) -> u64 {
    unsafe { *out = 0x1000 as *mut c_void };
    1
}
unsafe extern "C" fn h_create_rva(_: usize, _: u8, _: *mut c_void, out: *mut *mut c_void) -> u64 {
    unsafe { *out = 0x2000 as *mut c_void };
    2
}
unsafe extern "C" fn h_ok(_: u64) -> i32 {
    1
}
unsafe extern "C" fn h_log(level: u32, tag: *const c_char, msg: *const c_char) {
    let t = unsafe { CStr::from_ptr(tag).to_string_lossy().into_owned() };
    let m = unsafe { CStr::from_ptr(msg).to_string_lossy().into_owned() };
    mock_state().lock().unwrap().logs.push((level, t, m));
}
unsafe extern "C" fn h_zero_base() -> usize {
    0
}
unsafe extern "C" fn h_enqueue(cb: MainThreadTaskFn, ud: *mut c_void) -> u8 {
    mock_state()
        .lock()
        .unwrap()
        .main_queue
        .push((cb, ud as usize));
    1
}
unsafe extern "C" fn h_register_callbacks(cbs: *const PluginCallbacks) -> u32 {
    let cbs = unsafe { *cbs };
    let mut s = mock_state().lock().unwrap();
    if let Some(sync_cb) = cbs.on_dll_loaded_sync {
        s.sync_dll_cb = Some((sync_cb, cbs.user_data as usize));
    } else {
        s.callbacks = Some(cbs);
    }
    1
}
unsafe extern "C" fn h_register_ui_tab(
    title: *const c_char,
    cb: UiTabDrawFn,
    ud: *mut c_void,
) -> u32 {
    let t = unsafe { CStr::from_ptr(title).to_string_lossy().into_owned() };
    mock_state().lock().unwrap().ui_tab = Some((t, cb, ud as usize));
    1
}
unsafe extern "C" fn h_set_flag(key: *const c_char, val: u8) {
    let k = unsafe { CStr::from_ptr(key).to_string_lossy().into_owned() };
    mock_state().lock().unwrap().flags.insert(k, val);
}
unsafe extern "C" fn h_get_flag(key: *const c_char) -> u8 {
    let k = unsafe { CStr::from_ptr(key).to_string_lossy().into_owned() };
    mock_state()
        .lock()
        .unwrap()
        .flags
        .get(&k)
        .copied()
        .unwrap_or(0)
}
unsafe extern "C" fn h_show_prelaunch(
    _title: *const c_char,
    _w: u32,
    _h: u32,
    cb: PrelaunchUiDrawFn,
    ud: *mut c_void,
) -> i32 {
    let mut dummy = 0u8;
    let rc = unsafe { cb((&raw mut dummy).cast(), &DUMMY_UI_API, ud) };
    i32::from(rc != 0)
}
unsafe extern "C" fn h_register_chat_sink(cb: ChatSendFn, ud: *mut c_void) {
    mock_state().lock().unwrap().chat_sink = Some((cb, ud as usize));
}
unsafe extern "C" fn h_push_chat(sender: *const c_char, text: *const c_char) {
    let s = unsafe { CStr::from_ptr(sender).to_string_lossy().into_owned() };
    let t = unsafe { CStr::from_ptr(text).to_string_lossy().into_owned() };
    mock_state().lock().unwrap().chat_hud.push((s, t));
}

unsafe extern "C" fn noop_text(_: *mut c_void, _: *const c_char) {}
unsafe extern "C" fn noop_colored(_: *mut c_void, _: u8, _: u8, _: u8, _: *const c_char) {}
unsafe extern "C" fn noop_void(_: *mut c_void) {}
unsafe extern "C" fn noop_btn(_: *mut c_void, _: *const c_char) -> u8 {
    0
}
unsafe extern "C" fn noop_chk(_: *mut c_void, _: *const c_char, _: *mut u8) -> u8 {
    0
}
unsafe extern "C" fn noop_f32(_: *mut c_void, _: *const c_char, _: *mut f32, _: f32, _: f32) -> u8 {
    0
}
unsafe extern "C" fn noop_i32(_: *mut c_void, _: *const c_char, _: *mut i32, _: i32, _: i32) -> u8 {
    0
}
unsafe extern "C" fn noop_txt(
    _: *mut c_void,
    _: *const c_char,
    _: *mut u8,
    _: usize,
    _: *mut usize,
) -> u8 {
    0
}
unsafe extern "C" fn noop_spark(_: *mut c_void, _: *const f32, _: usize, _: f32, _: f32) {}
unsafe extern "C" fn noop_prog(_: *mut c_void, _: f32, _: *const c_char) {}
unsafe extern "C" fn noop_child(_: *mut c_void, _: UiChildFn, _: *mut c_void) {}
unsafe extern "C" fn noop_col(
    _: *mut c_void,
    _: *const c_char,
    _: u8,
    _: UiChildFn,
    _: *mut c_void,
) {
}
unsafe extern "C" fn noop_ms() -> f32 {
    0.0
}
unsafe extern "C" fn noop_tab(_: *mut c_void, _: *const c_char, _: u8) -> u8 {
    0
}
unsafe extern "C" fn noop_combo(
    _: *mut c_void,
    _: *const c_char,
    _: *const *const c_char,
    _: usize,
    _: *mut usize,
) -> u8 {
    0
}
unsafe extern "C" fn noop_tex(
    _: *mut c_void,
    _: *mut c_void,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
    _: f32,
) {
}
unsafe extern "C" fn noop_cols(_: *mut c_void, _: usize, _: UiColumnFn, _: *mut c_void) {}

static DUMMY_UI_API: UiApi = UiApi {
    heading: noop_text,
    label: noop_text,
    colored_label: noop_colored,
    separator: noop_void,
    button: noop_btn,
    checkbox: noop_chk,
    slider_f32: noop_f32,
    slider_i32: noop_i32,
    text_input: noop_txt,
    sparkline: noop_spark,
    progress_bar: noop_prog,
    horizontal_begin: noop_child,
    collapsing: noop_col,
    gpu_frame_ms: noop_ms,
    present_frame_ms: noop_ms,
    selectable_tab: noop_tab,
    combo_box: noop_combo,
    draw_native_texture: noop_tex,
    columns: noop_cols,
    card_begin: noop_child,
};

fn make_mock_host_api() -> HostApi {
    HostApi {
        abi_version: FOTS_ABI_VERSION,
        struct_size: size_of::<HostApi>() as u32,
        exe_dir: c"C:\\Game".as_ptr(),
        mods_dir: c"C:\\Game\\Mods".as_ptr(),
        hooks: HookApi {
            create_raw: h_create_raw,
            create_rva: h_create_rva,
            enable: h_ok,
            disable: h_ok,
            remove: h_ok,
        },
        log: h_log,
        game_assembly_base: h_zero_base,
        unity_player_base: h_zero_base,
        enqueue_main_thread: h_enqueue,
        register_callbacks: h_register_callbacks,
        register_ui_tab: h_register_ui_tab,
        set_shared_flag: h_set_flag,
        get_shared_flag: h_get_flag,
        show_prelaunch_ui: h_show_prelaunch,
        register_chat_sink: h_register_chat_sink,
        push_chat_line: h_push_chat,
    }
}

fn drain_mock_main_queue() {
    let items = core::mem::take(&mut mock_state().lock().unwrap().main_queue);
    for (cb, ud) in items {
        unsafe { cb(ud as *mut c_void) };
    }
}

static EARLY_CALLS: AtomicU32 = AtomicU32::new(0);
static UPDATE_CALLS: AtomicU32 = AtomicU32::new(0);
static SCENE_CALLS: AtomicU32 = AtomicU32::new(0);
static UI_CALLS: AtomicU32 = AtomicU32::new(0);
static CHAT_CALLS: AtomicU32 = AtomicU32::new(0);
static SHUTDOWN_CALLS: AtomicU32 = AtomicU32::new(0);

struct SamplePlugin {
    trigger_reentrant_scene_and_ui: bool,
    last_chat: String,
}

impl Plugin for SamplePlugin {
    const META: PluginMeta = PluginMeta::new("Sample", "0.1.0")
        .load_order(-10)
        .with_early_init()
        .with_ui_tab("Sample Tab")
        .with_chat_sink();

    fn early_init(ctx: &EarlyContext) -> Result<(), Box<dyn std::error::Error>> {
        EARLY_CALLS.fetch_add(1, Ordering::Relaxed);
        unsafe extern "C" fn on_dll(_: *const c_char, _: usize, _: *mut c_void) {}
        unsafe {
            ctx.register_sync_dll_hook(on_dll, core::ptr::null_mut());
        }
        assert!(ctx.show_prelaunch_ui("Pre", 320, 200, |ui| {
            ui.label("hello");
            true
        }));
        Ok(())
    }

    fn init(ctx: &PluginContext) -> Result<Self, Box<dyn std::error::Error>> {
        ctx.info("sample init");
        ctx.set_shared_flag("sample_ready", 1);
        ctx.push_chat_line(None, "Sandy says: Hello!");
        Ok(Self {
            trigger_reentrant_scene_and_ui: true,
            last_chat: String::new(),
        })
    }

    fn on_update(&mut self, _game: &MainThread, _dt_secs: f32, _ctx: &PluginContext) {
        UPDATE_CALLS.fetch_add(1, Ordering::Relaxed);
        if self.trigger_reentrant_scene_and_ui {
            self.trigger_reentrant_scene_and_ui = false;
            // Simulate re-entrant scene callback AND concurrent DX11 Present `on_ui` while holding
            // the plugin Mutex: neither may deadlock!
            let (cbs, tab) = {
                let s = mock_state().lock().unwrap();
                (s.callbacks, s.ui_tab.clone())
            };
            if let Some(cbs) = cbs
                && let Some(on_scene) = cbs.on_scene_loaded
            {
                unsafe { on_scene(7, 0, cbs.user_data) };
            }
            if let Some((_, draw_ui, ud)) = tab {
                let mut dummy = 0u8;
                unsafe { draw_ui((&raw mut dummy).cast(), &DUMMY_UI_API, ud as *mut c_void) };
            }
        }
    }

    fn on_scene_loaded(&mut self, _scene_handle: i32, _mode: i32, _game: &MainThread) {
        SCENE_CALLS.fetch_add(1, Ordering::Relaxed);
    }

    fn on_ui(&mut self, ui: &mut Ui<'_>, _ctx: &PluginContext) {
        UI_CALLS.fetch_add(1, Ordering::Relaxed);
        ui.label(&self.last_chat);
    }

    fn on_chat(&mut self, text: &str, _game: &MainThread, _ctx: &PluginContext) {
        CHAT_CALLS.fetch_add(1, Ordering::Relaxed);
        self.last_chat = text.to_string();
    }

    fn shutdown(&mut self, _ctx: &PluginContext) {
        SHUTDOWN_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

struct FailingPlugin;

impl Plugin for FailingPlugin {
    const META: PluginMeta = PluginMeta::new("Failing", "0.1.0");

    fn init(_ctx: &PluginContext) -> Result<Self, Box<dyn std::error::Error>> {
        Err("boom".into())
    }
}

static SAMPLE_RT: PluginRuntime<SamplePlugin> = PluginRuntime::new();
static FAILING_RT: PluginRuntime<FailingPlugin> = PluginRuntime::new();

#[test]
fn plugin_runtime_validates_abi_handles_reentrancy_trylock_chat_and_once_shutdown() {
    let _guard = MOCK_HOST_TEST_LOCK.lock().unwrap();
    *mock_state().lock().unwrap() = MockHostState::default();
    EARLY_CALLS.store(0, Ordering::Relaxed);
    UPDATE_CALLS.store(0, Ordering::Relaxed);
    SCENE_CALLS.store(0, Ordering::Relaxed);
    UI_CALLS.store(0, Ordering::Relaxed);
    CHAT_CALLS.store(0, Ordering::Relaxed);
    SHUTDOWN_CALLS.store(0, Ordering::Relaxed);

    // Invalid ABI / null host must return -1.
    assert_eq!(unsafe { FAILING_RT.runtime_init(core::ptr::null()) }, -1);
    let mut bad_host = make_mock_host_api();
    bad_host.abi_version = 999;
    assert_eq!(unsafe { FAILING_RT.runtime_init(&bad_host) }, -1);

    // Failing Plugin::init returns -1 and logs error via HostLog.
    let host = make_mock_host_api();
    assert_eq!(unsafe { FAILING_RT.runtime_init(&host) }, -1);

    // Full happy path on SamplePlugin: early_init -> runtime_init -> update (with re-entrancy +
    // try_lock contention) -> normal scene -> normal UI -> chat via main-thread queue -> shutdown x2.
    assert_eq!(unsafe { SAMPLE_RT.early_init(&host) }, 0);
    assert_eq!(EARLY_CALLS.load(Ordering::Relaxed), 1);
    assert!(mock_state().lock().unwrap().sync_dll_cb.is_some());

    assert_eq!(unsafe { SAMPLE_RT.runtime_init(&host) }, 0);
    assert_eq!(
        mock_state()
            .lock()
            .unwrap()
            .flags
            .get("sample_ready")
            .copied(),
        Some(1)
    );
    assert_eq!(
        mock_state().lock().unwrap().chat_hud,
        vec![(String::new(), "Sandy says: Hello!".to_string())]
    );

    // Global guard_ffi panic routes to HostLog when attached!
    let recovered = crate::safety::guard_ffi("test_panic", -42, || -> i32 {
        panic!("routed panic payload");
    });
    assert_eq!(recovered, -42);
    assert!(
        mock_state()
            .lock()
            .unwrap()
            .logs
            .iter()
            .any(|(lvl, tag, msg)| *lvl == HOST_LOG_ERROR
                && tag == "guard_ffi"
                && msg.contains("routed panic payload"))
    );

    let (cbs, tab, chat) = {
        let s = mock_state().lock().unwrap();
        (
            s.callbacks.unwrap(),
            s.ui_tab.clone().unwrap(),
            s.chat_sink.unwrap(),
        )
    };
    assert_eq!(tab.0, "Sample Tab");

    // 1. Update triggers re-entrant scene + contended UI: both must safely skip without deadlock!
    unsafe { (cbs.on_update.unwrap())(core::ptr::null_mut(), 0.016, cbs.user_data) };
    assert_eq!(UPDATE_CALLS.load(Ordering::Relaxed), 1);
    assert_eq!(
        SCENE_CALLS.load(Ordering::Relaxed),
        0,
        "re-entrant main-thread callback must skip instead of deadlocking"
    );
    assert_eq!(
        UI_CALLS.load(Ordering::Relaxed),
        0,
        "contended DX11 Present on_ui must skip via try_lock instead of stalling"
    );

    // 2. Non-reentrant scene & uncontended UI execute normally.
    unsafe { (cbs.on_scene_loaded.unwrap())(9, 0, cbs.user_data) };
    assert_eq!(SCENE_CALLS.load(Ordering::Relaxed), 1);
    let mut dummy = 0u8;
    unsafe { (tab.1)((&raw mut dummy).cast(), &DUMMY_UI_API, tab.2 as *mut c_void) };
    assert_eq!(UI_CALLS.load(Ordering::Relaxed), 1);

    // 3. Chat sink dispatches safely through enqueue_main_thread.
    unsafe { (chat.0)(c"/me waves".as_ptr(), chat.1 as *mut c_void) };
    assert_eq!(CHAT_CALLS.load(Ordering::Relaxed), 0);
    drain_mock_main_queue();
    assert_eq!(CHAT_CALLS.load(Ordering::Relaxed), 1);

    // 4. Shutdown is strictly at-most-once even when called from both quit hook and DLL shutdown.
    unsafe { (cbs.on_application_quit.unwrap())(cbs.user_data) };
    SAMPLE_RT.shutdown();
    assert_eq!(SHUTDOWN_CALLS.load(Ordering::Relaxed), 1);
}

#[test]
fn plugin_meta_flags_and_mod_data_dir_work_cleanly() {
    let default_meta = PluginMeta::new("Demo", "1.0.0");
    assert_eq!(default_meta.flags(), PLUGIN_FLAG_RUNTIME_INIT);

    let early_only = PluginMeta::new("Portable", "0.1.0")
        .load_order(-100)
        .with_early_init()
        .without_runtime_init();
    assert_eq!(early_only.load_order, -100);
    assert_eq!(early_only.flags(), PLUGIN_FLAG_EARLY_INIT);

    let both = PluginMeta::new("Full", "0.1.0")
        .with_early_init()
        .with_ui_tab("Full")
        .with_chat_sink();
    assert_eq!(
        both.flags(),
        PLUGIN_FLAG_EARLY_INIT | PLUGIN_FLAG_RUNTIME_INIT
    );
    assert_eq!(both.ui_tab, Some("Full"));
    assert!(both.chat_sink);

    // Non-early plugin's `early_init` shim returns 0 cleanly as a no-op.
    let _guard = MOCK_HOST_TEST_LOCK.lock().unwrap();
    let host = make_mock_host_api();
    assert_eq!(unsafe { FAILING_RT.early_init(&host) }, 0);

    // `PluginContext::mod_data_dir` creates `<mods_dir>/data/<subdir>`.
    let temp_mods =
        std::env::temp_dir().join(format!("fots_sdk_plugin_ctx_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_mods);
    let mods_c = crate::win_str::to_cstring(&temp_mods.to_string_lossy());
    let mut tmp_host = host;
    tmp_host.mods_dir = mods_c.as_ptr();
    let ctx = unsafe { PluginContext::from_host(tmp_host, "test") };
    let data_dir = ctx.mod_data_dir("demo_mod").expect("mod_data_dir failed");
    assert!(data_dir.is_dir());
    assert!(data_dir.ends_with(Path::new("data").join("demo_mod")));
    let _ = std::fs::remove_dir_all(&temp_mods);
}
