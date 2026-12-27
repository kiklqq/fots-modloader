//! Pure-Rust IL2CPP SDK for Flight of the Swallow (`Unity 2021.3.45f2`, metadata v31).
//!
//! New mods should import [`prelude::*`], implement [`plugin::Plugin`], and call
//! [`export_plugin!`] so the entire mod crate compiles with `#![deny(unsafe_code)]`.
//! Advanced low-level bindings remain accessible via [`raw`] (and legacy top-level re-exports).

pub mod bootstrap;
pub mod error;
pub mod game;
#[rustfmt::skip]
pub mod generated;
pub mod hooks;
pub mod host_log;
pub mod il2cpp;
pub mod log;
pub mod logging;
pub mod mod_dir;
pub mod plugin;
pub mod prelude;
pub mod queue;
pub mod raw;
pub mod safety;
pub mod ui;
pub mod unity;
pub mod win_str;

/// Internal macro-support items used exclusively by [`export_plugin!`]. Do not use directly.
#[doc(hidden)]
pub mod __private {
    pub use crate::plugin::Plugin;
    pub use crate::plugin::runtime::{PluginRuntime, const_cstr_buf};
    pub use fots_modloader_abi::{FOTS_ABI_VERSION, HostApi, PluginInfo};
}

pub use bootstrap::{BootstrapConfig, LifecycleCallbacks};
pub use error::{HookError, SdkError};
pub use fots_modloader_il2cpp::{Il2CppApi, Il2CppObject, MethodInfo, Quaternion, Scene, Vector3};
pub use hooks::{HookGroup, HookGuard, HookHandle, HookManager};
pub use host_log::{
    FnHostLog, HOST_LOG_ERROR, HOST_LOG_INFO, HOST_LOG_WARN, HostLog, attach_global_host_log,
    detach_global_host_log, is_global_host_log_attached,
};
pub use il2cpp::{
    CachedMethod, CachedRvaMethod, DictEntry, GcHandle, Il2CppArray, Il2CppClassRef, Il2CppDict,
    Il2CppList, Il2CppString, Il2CppType, IntoInvokeArg, InvokeArg, ThreadAttachGuard,
    create_il2cpp_string, format_il2cpp_exception, invoke_dynamic_instance, invoke_dynamic_static,
    invoke_raw, read_il2cpp_string, read_object_collection, read_ptr, read_string_field,
    unbox_value, write_ref_field,
};
pub use logging::{
    ExternalLogSink, LOG_LEVEL_DEBUG, LOG_LEVEL_ERROR, LOG_LEVEL_INFO, LOG_LEVEL_TRACE,
    LOG_LEVEL_WARN, Level, LogConfig, LogFormat, LogRotation, SdkLogConfig, apply_sdk_config,
    clear_mod_level, dedup_enabled, effective_level, elapsed_ms, emergency_log_line, flush_sync,
    format_jsonl_line, format_sdk_config, init_tracing, is_initialized, load_or_create_sdk_config,
    log_format, log_structured, parse_level, parse_sdk_config, prepare_log_file, save_sdk_config,
    sdk_config_path, set_dedup_enabled, set_log_format, set_max_level, set_mod_level,
};
pub use mod_dir::{
    DEFAULT_LOG_FILENAME, current_mod_data_dir, current_mod_dir, current_mod_log_dir,
    current_mod_log_file, current_module_path, ensure_current_mod_data_dir, ensure_current_mod_dir,
    ensure_current_mod_log_dir, init_mod_log, mod_data_dir_for_dll, mod_dir_for_dll,
    mod_log_dir_for_dll, mod_log_file_for_dll, sdk_log_file_in_mods,
};
pub use queue::{MainThreadQueue, drain_main_thread, enqueue_main_thread};
pub use safety::{guard_ffi, install_veh, remove_veh};
pub use unity::{
    Behaviour, Component, GameManager, GameObject, Object, PlayerManager, ProtoCharacter,
    Resources, Transform, is_unity_object_alive,
};
pub use win_str::{to_cstring, wide_nul};

#[cfg(test)]
mod tests {
    use crate::generated::{offsets, rvas, types};

    #[test]
    fn key_generated_constants_match_verified_rvas_and_offsets() {
        assert_eq!(rvas::proto::game_manager::UPDATE.rva, 0x848930);
        const { assert!(!rvas::proto::game_manager::UPDATE.icf_shared) };
        assert_eq!(rvas::proto::game_manager::GET_INSTANCE.rva, 0x849990);
        assert_eq!(rvas::proto::game_manager::IS_DEBUG_MODE.rva, 0x83E7A0);
        assert_eq!(rvas::proto::game_manager::GET_DOWN.rva, 0x849970);
        assert_eq!(offsets::proto::game_manager::instance::LOCAL_PLAYER, 0x370);
        assert_eq!(offsets::proto::player_manager::instance::DEBUG_MODE, 0x4ED);
        assert_eq!(
            rvas::unity_engine::game_object::GET_COMPONENT_A2.rva,
            0x2B21420
        );
        assert_eq!(
            rvas::unity_engine::object::FIND_OBJECTS_OF_TYPE_A2.rva,
            0x2B24CE0
        );
        assert_eq!(
            rvas::unity_scene_management::scene_manager::INTERNAL_SCENE_LOADED.rva,
            0x2B2BE80
        );
        assert_eq!(
            rvas::unity_scene_management::scene_manager::INTERNAL_SCENE_UNLOADED.rva,
            0x2B2BF20
        );
        assert_eq!(
            rvas::unity_scene_management::scene_manager::INTERNAL_ACTIVE_SCENE_CHANGED.rva,
            0x2B2BDE0
        );
        assert_eq!(
            rvas::unity_engine::application::INTERNAL_APPLICATION_QUIT.rva,
            0x2AE2320
        );
        assert_eq!(rvas::proto::game_manager::SAVE_SCENE.rva, 0x42D2C0);
        const { assert!(rvas::proto::game_manager::SAVE_SCENE.icf_shared) };
        assert_eq!(types::proto::CHARACTER.namespace, "Proto");
        assert_eq!(types::proto::CHARACTER.name, "Character");
    }
}
