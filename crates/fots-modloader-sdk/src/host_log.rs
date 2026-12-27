//! Host-routed logging helper for plugin DLLs (`Mods/*.dll`).
//!
//! # Windows PE Static Isolation Boundary
//! Each plugin DLL is a separate Windows PE module with its own copy of `fots_modloader_sdk::log` /
//! `fots_modloader_sdk::logging` static globals. Only `modloader.dll` initializes the file logger and live
//! overlay ring buffer; calling `fots_modloader_sdk::log::log_info` directly inside a plugin DLL silently
//! drops log records because that DLL's local logger static is uninitialized!
//!
//! Plugins should instead declare a `static HOST_LOG: HostLog = HostLog::new("my-plugin");`,
//! bind it to `host.log` during `fots_plugin_early_init` / `fots_plugin_init`, and log through
//! [`HostLog::info`], [`HostLog::warn`], [`HostLog::error`], or their `*_tag` variants.

use crate::win_str::to_cstring;
use core::ffi::c_char;
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Log severity constants matching `fots_modloader_abi::LOG_INFO` / `LOG_WARN` / `LOG_ERROR`.
pub const HOST_LOG_INFO: u32 = 0;
pub const HOST_LOG_WARN: u32 = 1;
pub const HOST_LOG_ERROR: u32 = 2;

/// Exact C ABI callback type matching `fots_modloader_abi::HostApi::log`.
pub type FnHostLog = unsafe extern "C" fn(level: u32, tag: *const c_char, msg: *const c_char);

static GLOBAL_HOST_LOG_FN: AtomicUsize = AtomicUsize::new(0);
static GLOBAL_HOST_LOG_TAG: RwLock<String> = RwLock::new(String::new());

/// Bind the process-wide default plugin [`HostLog`] sink and default tag used by `guard_ffi` and
/// the `info!`/`warn!`/`error!` macros.
pub fn attach_global_host_log(default_tag: &str, log_fn: FnHostLog) {
    if let Ok(mut tag) = GLOBAL_HOST_LOG_TAG.write() {
        tag.clear();
        tag.push_str(default_tag);
    }
    GLOBAL_HOST_LOG_FN.store(log_fn as usize, Ordering::Release);
}

/// Detach the process-wide default plugin [`HostLog`] sink (e.g. on plugin shutdown or test end).
pub fn detach_global_host_log() {
    GLOBAL_HOST_LOG_FN.store(0, Ordering::Release);
}

/// Returns `true` if a global plugin host log callback is currently attached.
#[inline]
pub fn is_global_host_log_attached() -> bool {
    GLOBAL_HOST_LOG_FN.load(Ordering::Acquire) != 0
}

/// Emit a record to the attached global plugin host log callback, returning `true` if routed.
pub fn try_log_global(level: u32, tag: Option<&str>, msg: &str) -> bool {
    let raw = GLOBAL_HOST_LOG_FN.load(Ordering::Acquire);
    if raw == 0 {
        return false;
    }
    let resolved_tag = match tag {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => GLOBAL_HOST_LOG_TAG
            .read()
            .ok()
            .filter(|t| !t.is_empty())
            .map(|t| t.clone())
            .unwrap_or_else(|| "plugin".to_string()),
    };
    let tag_c = to_cstring(&resolved_tag);
    let msg_c = to_cstring(msg);
    unsafe {
        let f: FnHostLog = core::mem::transmute(raw);
        f(level, tag_c.as_ptr(), msg_c.as_ptr());
    }
    true
}

/// Route a log message through the attached global [`HostLog`] sink, falling back to
/// `fots_modloader_sdk::log` when running inside the loader itself or in standalone mode.
pub fn log_routed(level: u32, tag: Option<&str>, msg: &str) {
    if try_log_global(level, tag, msg) {
        return;
    }
    let fallback_tag = tag.unwrap_or("plugin");
    match level {
        HOST_LOG_ERROR => crate::log::log_error(fallback_tag, msg),
        HOST_LOG_WARN => crate::log::log_warn(fallback_tag, msg),
        _ => crate::log::log_info(fallback_tag, msg),
    }
}

/// Log an `INFO` message through the active plugin's `HostLog` (with `fots_modloader_sdk::log` fallback).
#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => {
        $crate::host_log::log_routed(
            $crate::host_log::HOST_LOG_INFO,
            ::core::option::Option::None,
            &::std::format!($($arg)*),
        )
    };
}

/// Log a `WARN` message through the active plugin's `HostLog` (with `fots_modloader_sdk::log` fallback).
#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::host_log::log_routed(
            $crate::host_log::HOST_LOG_WARN,
            ::core::option::Option::None,
            &::std::format!($($arg)*),
        )
    };
}

/// Log an `ERROR` message through the active plugin's `HostLog` (with `fots_modloader_sdk::log` fallback).
#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => {
        $crate::host_log::log_routed(
            $crate::host_log::HOST_LOG_ERROR,
            ::core::option::Option::None,
            &::std::format!($($arg)*),
        )
    };
}

/// Per-plugin logger proxy routing records to `modloader.dll`'s `HostApi::log` callback.
///
/// Safe to store in a `static` inside a plugin DLL; unattached calls are silent no-ops so offline
/// unit tests never fail or dereference null function pointers.
pub struct HostLog {
    default_tag: &'static str,
    log_fn: AtomicUsize,
}

impl HostLog {
    /// Create a detached `HostLog` with a default tag (e.g. `"multiplayer"`, `"spawner"`).
    pub const fn new(default_tag: &'static str) -> Self {
        Self {
            default_tag,
            log_fn: AtomicUsize::new(0),
        }
    }

    /// Bind this logger to `HostApi::log`.
    #[inline]
    pub fn attach(&self, log_fn: FnHostLog) {
        self.log_fn.store(log_fn as usize, Ordering::Release);
    }

    /// Clear the bound callback (e.g. during plugin shutdown or test teardown).
    #[inline]
    pub fn detach(&self) {
        self.log_fn.store(0, Ordering::Release);
    }

    /// Returns `true` if a host log callback is currently attached.
    #[inline]
    pub fn is_attached(&self) -> bool {
        self.log_fn.load(Ordering::Acquire) != 0
    }

    /// Emit a log line with an explicit `level` (`HOST_LOG_INFO/WARN/ERROR`) and custom `tag`.
    pub fn log_with_tag(&self, level: u32, tag: &str, msg: impl AsRef<str>) {
        let raw = self.log_fn.load(Ordering::Acquire);
        if raw == 0 {
            return;
        }
        let tag_c = to_cstring(tag);
        let msg_c = to_cstring(msg.as_ref());
        unsafe {
            let f: FnHostLog = core::mem::transmute(raw);
            f(level, tag_c.as_ptr(), msg_c.as_ptr());
        }
    }

    /// Log at INFO level using the default tag.
    #[inline]
    pub fn info(&self, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_INFO, self.default_tag, msg);
    }

    /// Log at WARN level using the default tag.
    #[inline]
    pub fn warn(&self, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_WARN, self.default_tag, msg);
    }

    /// Log at ERROR level using the default tag.
    #[inline]
    pub fn error(&self, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_ERROR, self.default_tag, msg);
    }

    /// Log at INFO level with a sub-component tag (e.g. `"mp-sync"`, `"mp-avatar"`).
    #[inline]
    pub fn info_tag(&self, tag: &str, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_INFO, tag, msg);
    }

    /// Log at WARN level with a sub-component tag.
    #[inline]
    pub fn warn_tag(&self, tag: &str, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_WARN, tag, msg);
    }

    /// Log at ERROR level with a sub-component tag.
    #[inline]
    pub fn error_tag(&self, tag: &str, msg: impl AsRef<str>) {
        self.log_with_tag(HOST_LOG_ERROR, tag, msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;
    use std::sync::{Mutex, OnceLock};

    static CAPTURED: OnceLock<Mutex<Vec<(u32, String, String)>>> = OnceLock::new();

    unsafe extern "C" fn capture_log(level: u32, tag: *const c_char, msg: *const c_char) {
        unsafe {
            let t = CStr::from_ptr(tag).to_string_lossy().into_owned();
            let m = CStr::from_ptr(msg).to_string_lossy().into_owned();
            CAPTURED
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push((level, t, m));
        }
    }

    #[test]
    fn host_log_routes_levels_tags_and_ignores_detached_calls() {
        let log = HostLog::new("test-mod");
        assert!(!log.is_attached());
        // Must safely no-op while detached.
        log.info("dropped while detached");

        CAPTURED
            .get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap()
            .clear();

        log.attach(capture_log);
        assert!(log.is_attached());
        log.info("hello");
        log.warn_tag("sub-tag", "careful\0nul");
        log.error("boom");
        log.detach();
        assert!(!log.is_attached());
        log.error("dropped after detach");

        let rows = CAPTURED.get().unwrap().lock().unwrap().clone();
        assert_eq!(
            rows,
            vec![
                (HOST_LOG_INFO, "test-mod".to_string(), "hello".to_string()),
                (
                    HOST_LOG_WARN,
                    "sub-tag".to_string(),
                    "careful nul".to_string()
                ),
                (HOST_LOG_ERROR, "test-mod".to_string(), "boom".to_string()),
            ]
        );
    }
}
