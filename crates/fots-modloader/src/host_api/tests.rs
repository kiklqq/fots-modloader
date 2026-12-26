use super::*;
use std::sync::atomic::AtomicU32;

extern "C" fn dummy_detour() {}

#[test]
fn shared_flag_roundtrip_via_ffi() {
    let host = unsafe { &*host_api_ptr() };
    let key = CString::new("suppress_client_ai").unwrap();
    let unset_key = CString::new("nonexistent_flag_key").unwrap();

    unsafe {
        assert_eq!((host.get_shared_flag)(unset_key.as_ptr()), 0);
        (host.set_shared_flag)(key.as_ptr(), 1);
        assert_eq!((host.get_shared_flag)(key.as_ptr()), 1);
        (host.set_shared_flag)(key.as_ptr(), 42);
        assert_eq!((host.get_shared_flag)(key.as_ptr()), 42);
        (host.set_shared_flag)(key.as_ptr(), 0);
        assert_eq!((host.get_shared_flag)(key.as_ptr()), 0);
        assert_eq!((host.get_shared_flag)(core::ptr::null()), 0);
    }
}

#[test]
fn hook_api_rejects_icf_shared_rva() {
    set_game_assembly_base(0x1_8000_0000);
    let hooks = hook_api();
    let mut orig: *mut c_void = core::ptr::null_mut();

    let handle = unsafe {
        (hooks.create_rva)(
            0x42D2C0,
            1,
            dummy_detour as *mut c_void,
            &mut orig as *mut *mut c_void,
        )
    };
    assert_eq!(handle, 0, "HookApi::create_rva must reject icf_shared = 1");
    assert!(orig.is_null());

    let zero_rva_handle = unsafe {
        (hooks.create_rva)(
            0,
            0,
            dummy_detour as *mut c_void,
            &mut orig as *mut *mut c_void,
        )
    };
    assert_eq!(
        zero_rva_handle, 0,
        "HookApi::create_rva must reject rva = 0"
    );
}

static RAW_ORIG_ADDR: AtomicUsize = AtomicUsize::new(0);

#[inline(never)]
extern "C" fn sample_target(a: i32, b: i32) -> i32 {
    let x = core::hint::black_box(a);
    let y = core::hint::black_box(b);
    x.wrapping_add(y)
}

extern "C" fn sample_detour(a: i32, b: i32) -> i32 {
    let orig: extern "C" fn(i32, i32) -> i32 =
        unsafe { core::mem::transmute(RAW_ORIG_ADDR.load(Ordering::Acquire)) };
    orig(a, b) + 50
}

#[test]
fn hook_api_raw_create_enable_disable_remove_roundtrip() {
    let hooks = hook_api();
    assert_eq!(sample_target(4, 6), 10);

    let mut orig: *mut c_void = core::ptr::null_mut();
    let handle = unsafe {
        (hooks.create_raw)(
            sample_target as *mut c_void,
            sample_detour as *mut c_void,
            &mut orig,
        )
    };
    assert_ne!(handle, 0);
    assert!(!orig.is_null());
    RAW_ORIG_ADDR.store(orig as usize, Ordering::Release);

    unsafe {
        assert_eq!((hooks.enable)(handle), 1);
        assert_eq!(sample_target(4, 6), 60);
        assert_eq!((hooks.disable)(handle), 1);
        assert_eq!(sample_target(4, 6), 10);
        assert_eq!((hooks.remove)(handle), 1);
        assert_eq!((hooks.remove)(handle), 0);
    }
}

#[test]
fn main_thread_queue_ffi_enqueue_and_drain() {
    unsafe extern "C" fn set_flag_task(user_data: *mut c_void) {
        unsafe {
            let slot = &*(user_data as *const AtomicU32);
            slot.store(99, Ordering::Release);
        }
    }

    let host = unsafe { &*host_api_ptr() };
    let flag = AtomicU32::new(0);
    let ok = unsafe {
        (host.enqueue_main_thread)(set_flag_task, (&flag as *const AtomicU32) as *mut c_void)
    };
    assert_eq!(ok, 1);
    let drained = queue::drain_main_thread();
    assert!(drained >= 1);
    assert_eq!(flag.load(Ordering::Acquire), 99);
}

#[test]
fn lifecycle_broadcaster_reverses_quit_order_and_guards_callbacks() {
    static QUIT_ORDER: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();

    unsafe extern "C" fn cb_quit_push(user_data: *mut c_void) {
        let tag = user_data as usize as u32;
        QUIT_ORDER
            .get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .push(tag);
    }

    let host = unsafe { &*host_api_ptr() };

    let cb1 = PluginCallbacks {
        user_data: core::ptr::without_provenance_mut(1),
        on_application_quit: Some(cb_quit_push),
        ..Default::default()
    };
    let cb2 = PluginCallbacks {
        user_data: core::ptr::without_provenance_mut(2),
        on_application_quit: Some(cb_quit_push),
        ..Default::default()
    };
    let cb3 = PluginCallbacks {
        user_data: core::ptr::without_provenance_mut(3),
        on_application_quit: Some(cb_quit_push),
        ..Default::default()
    };

    unsafe {
        assert_ne!((host.register_callbacks)(&cb1), 0);
        assert_ne!((host.register_callbacks)(&cb2), 0);
        assert_ne!((host.register_callbacks)(&cb3), 0);
    }

    broadcast_application_quit();
    let order = QUIT_ORDER
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap()
        .clone();
    assert_eq!(
        order,
        vec![3, 2, 1],
        "quit must fire in reverse registration order"
    );

    // Verify guard_ffi panic boundary returns default without unwinding.
    let recovered = guard_ffi("test_isolated_panic", 77u32, || -> u32 {
        panic!("synthetic panic");
    });
    assert_eq!(recovered, 77);
}

#[test]
fn host_log_routes_plugin_messages_into_live_ring_buffer() {
    let host = unsafe { &*host_api_ptr() };
    let tag = CString::new("portable").unwrap();
    let msg = CString::new("ffi-ring-probe-123").unwrap();
    let before = crate::log_store::latest_seq();

    unsafe {
        (host.log)(LOG_WARN, tag.as_ptr(), msg.as_ptr());
    }

    let after = crate::log_store::latest_seq();
    assert!(after > before, "HostApi::log must increment ring sequence");
    let snap = crate::log_store::global_ring().snapshot();
    let hit = snap
        .iter()
        .rev()
        .find(|e| e.message == "ffi-ring-probe-123")
        .expect("HostApi::log message missing from live ring buffer");
    assert_eq!(hit.source, "portable");
    assert_eq!(hit.level, crate::log_store::LVL_WARN);
}
