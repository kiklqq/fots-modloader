//! Universal mod data & log directory resolution owned by `fots-sdk`.
//!
//! Layout convention for a plugin at `Mods\<stem>.dll`:
//! - Data directory: `Mods\data\<stem>\`
//! - Log directory:  `Mods\logs\<stem>\` (default log file `Mods\logs\<stem>\<stem>.log`)
//!
//! Because each plugin links `fots-sdk` as an `rlib`, `GetModuleHandleExW(FROM_ADDRESS)` on
//! a function inside this module resolves to that plugin's own `HMODULE` automatically.

use crate::log;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

const SLOT_ENV_VAR: &str = "FOTS_INSTANCE_SLOT";
static INSTANCE_SLOT: OnceLock<u32> = OnceLock::new();
static HOST_MODS_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Record the canonical `Mods` directory supplied by `fots-modloader` (`HostApi::mods_dir`) so
/// `current_mod_*` helpers resolve under the real `Mods\` tree even when the plugin DLL is loaded
/// from a shadow-copied path.
pub(crate) fn set_host_mods_dir(dir: &Path) {
    if !dir.as_os_str().is_empty() {
        let _ = HOST_MODS_DIR.set(dir.to_path_buf());
    }
}

fn current_mods_dir_and_stem() -> Result<(PathBuf, String), String> {
    let dll_path = current_module_path()?;
    let (inferred_mods, stem) = dll_parent_and_stem(&dll_path);
    let mods_dir = HOST_MODS_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| inferred_mods.to_path_buf());
    Ok((mods_dir, stem.to_string()))
}

/// Claim a process-wide multi-instance slot (`1` for the first running instance, `2` for the second, etc.)
/// using a kernel-scoped named mutex (`Local\FotS_ModLoader_Slot_<N>`) shared across all DLLs in
/// the same process via a PID-tagged process environment variable (`<pid>:<slot>`).
///
/// The mutex handle is intentionally leaked for the process lifetime so Windows automatically
/// releases the slot on process exit (even on crash).
pub fn instance_slot() -> u32 {
    *INSTANCE_SLOT.get_or_init(|| {
        let pid = std::process::id();
        if let Ok(val) = std::env::var(SLOT_ENV_VAR)
            && let Some((p_str, s_str)) = val.split_once(':')
            && p_str.parse::<u32>().ok() == Some(pid)
            && let Ok(slot) = s_str.parse::<u32>()
            && slot >= 1
        {
            return slot;
        }

        let mut claimed = 1u32;
        for slot in 1..=16u32 {
            let name = format!("Local\\FotS_ModLoader_Slot_{slot}\0");
            let wide: Vec<u16> = name.encode_utf16().collect();
            unsafe {
                let h = CreateMutexW(core::ptr::null(), 0, wide.as_ptr());
                if !h.is_null() {
                    if GetLastError() != ERROR_ALREADY_EXISTS {
                        claimed = slot;
                        break;
                    }
                    CloseHandle(h);
                }
            }
        }
        // SAFETY: Called once during single-process slot initialization inside `OnceLock::get_or_init`.
        unsafe {
            std::env::set_var(SLOT_ENV_VAR, format!("{pid}:{claimed}"));
        }
        claimed
    })
}

/// Format the default log filename for a given multi-instance slot (`1` -> `latest.log`, `2` -> `latest-2.log`).
pub fn log_filename_for_slot(slot: u32, custom_filename: Option<&str>) -> String {
    let base = custom_filename.unwrap_or(DEFAULT_LOG_FILENAME);
    if slot <= 1 {
        return base.to_string();
    }
    if let Some((stem, ext)) = base.rsplit_once('.') {
        format!("{stem}-{slot}.{ext}")
    } else {
        format!("{base}-{slot}")
    }
}

fn is_pid_shadow_dir_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 4
        && bytes[..4].eq_ignore_ascii_case(b"pid_")
        && bytes[4..].iter().all(u8::is_ascii_digit)
}

/// Resolve the logical `Mods` root directory for a plugin DLL path.
///
/// When `fots-modloader` loads a plugin from its per-process shadow directory
/// (`<mods_dir>\data\sdk\runtime\plugins\pid_<pid>\<stem>.dll`), strip that shadow suffix so
/// data and log paths still resolve under `<mods_dir>\data\<stem>` and `<mods_dir>\logs\<stem>`.
pub fn mods_dir_for_dll(dll_path: &Path) -> &Path {
    let parent = dll_path.parent().unwrap_or_else(|| Path::new("."));
    let Some(pid_name) = parent.file_name().and_then(|s| s.to_str()) else {
        return parent;
    };
    if !is_pid_shadow_dir_name(pid_name) {
        return parent;
    }

    let mut cur = parent;
    for expected in ["plugins", "runtime", "sdk", "data"] {
        let Some(up) = cur.parent() else {
            return parent;
        };
        let Some(name) = up.file_name().and_then(|s| s.to_str()) else {
            return parent;
        };
        if !name.eq_ignore_ascii_case(expected) {
            return parent;
        }
        cur = up;
    }

    cur.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(parent)
}

fn dll_parent_and_stem(dll_path: &Path) -> (&Path, &str) {
    let parent = mods_dir_for_dll(dll_path);
    let stem = dll_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("mod");
    (parent, stem)
}

/// Compute the data directory for a plugin DLL (`Mods\<stem>.dll` -> `Mods\data\<stem>`).
pub fn mod_data_dir_for_dll(dll_path: &Path) -> PathBuf {
    let (parent, stem) = dll_parent_and_stem(dll_path);
    parent.join("data").join(stem)
}

/// Compute the log directory for a plugin DLL (`Mods\<stem>.dll` -> `Mods\logs\<stem>`).
pub fn mod_log_dir_for_dll(dll_path: &Path) -> PathBuf {
    let (parent, stem) = dll_parent_and_stem(dll_path);
    parent.join("logs").join(stem)
}

/// Default log filename inside `Mods\logs\<name>\`.
pub const DEFAULT_LOG_FILENAME: &str = "latest.log";

/// Compute the default log file path (`Mods\<stem>.dll` -> `Mods\logs\<stem>\latest.log` for slot 1,
/// or `latest-2.log` when a second game instance is running simultaneously).
pub fn mod_log_file_for_dll(dll_path: &Path, filename: Option<&str>) -> PathBuf {
    let file = filename.unwrap_or(DEFAULT_LOG_FILENAME);
    mod_log_dir_for_dll(dll_path).join(file)
}

/// Compute the slot-aware log file path for the current running process.
pub fn current_mod_log_file_for_slot(dll_path: &Path, filename: Option<&str>) -> PathBuf {
    let file = log_filename_for_slot(instance_slot(), filename);
    mod_log_dir_for_dll(dll_path).join(file)
}

/// Compute the SDK's own log file path (`Mods\logs\sdk\latest.log` or `latest-2.log`) from a `Mods` directory.
pub fn sdk_log_file_in_mods(mods_dir: &Path) -> PathBuf {
    mods_dir
        .join("logs")
        .join("sdk")
        .join(log_filename_for_slot(instance_slot(), None))
}

/// Backward-compatible alias for [`mod_data_dir_for_dll`].
pub fn mod_dir_for_dll(dll_path: &Path) -> PathBuf {
    mod_data_dir_for_dll(dll_path)
}

/// Resolve the full path of the module (DLL or EXE) containing this `fots-sdk` instance.
pub fn current_module_path() -> Result<PathBuf, String> {
    let mut module: HMODULE = core::ptr::null_mut();
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            current_module_path as *const u16,
            &mut module,
        )
    };
    if ok == 0 || module.is_null() {
        return Err("GetModuleHandleExW(FROM_ADDRESS) failed".to_string());
    }

    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err("GetModuleFileNameW failed for current module".to_string());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Resolve the calling plugin's data directory (`Mods\data\<dll_stem>`).
pub fn current_mod_data_dir() -> Result<PathBuf, String> {
    let (mods_dir, stem) = current_mods_dir_and_stem()?;
    Ok(mods_dir.join("data").join(stem))
}

/// Backward-compatible alias for [`current_mod_data_dir`].
pub fn current_mod_dir() -> Result<PathBuf, String> {
    current_mod_data_dir()
}

/// Resolve and create the calling plugin's data directory (`Mods\data\<dll_stem>`).
pub fn ensure_current_mod_data_dir() -> Result<PathBuf, String> {
    let dir = current_mod_data_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create mod data directory {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Backward-compatible alias for [`ensure_current_mod_data_dir`].
pub fn ensure_current_mod_dir() -> Result<PathBuf, String> {
    ensure_current_mod_data_dir()
}

/// Resolve the calling plugin's log directory (`Mods\logs\<dll_stem>`).
pub fn current_mod_log_dir() -> Result<PathBuf, String> {
    let (mods_dir, stem) = current_mods_dir_and_stem()?;
    Ok(mods_dir.join("logs").join(stem))
}

/// Resolve and create the calling plugin's log directory (`Mods\logs\<dll_stem>`).
pub fn ensure_current_mod_log_dir() -> Result<PathBuf, String> {
    let dir = current_mod_log_dir()?;
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create mod log directory {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Resolve a log file inside the calling plugin's log directory (`Mods\logs\<dll_stem>\<file>`),
/// automatically suffixed (`latest-2.log`) when multiple game instances run simultaneously.
pub fn current_mod_log_file(filename: Option<&str>) -> Result<PathBuf, String> {
    let file = log_filename_for_slot(instance_slot(), filename);
    Ok(current_mod_log_dir()?.join(file))
}

/// Initialize `fots_modloader_sdk::log` for the calling plugin at `Mods\logs\<dll_stem>\<file>`
/// (defaults to `<dll_stem>.log`), creating `Mods\logs\<dll_stem>\` automatically.
pub fn init_mod_log(filename: Option<&str>) -> Result<PathBuf, String> {
    let path = current_mod_log_file(filename)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create log dir {}: {e}", parent.display()))?;
    }
    log::init_log(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_log_dirs_follow_mods_layout() {
        let dll = Path::new(r"C:\Games\Mods\portable.dll");
        assert_eq!(
            mod_data_dir_for_dll(dll),
            PathBuf::from(r"C:\Games\Mods\data\portable")
        );
        assert_eq!(
            mod_log_dir_for_dll(dll),
            PathBuf::from(r"C:\Games\Mods\logs\portable")
        );
        assert_eq!(
            mod_log_file_for_dll(dll, None),
            PathBuf::from(r"C:\Games\Mods\logs\portable\latest.log")
        );
        let expected_sdk_log = PathBuf::from(r"C:\Games\Mods\logs\sdk")
            .join(log_filename_for_slot(instance_slot(), None));
        assert_eq!(
            sdk_log_file_in_mods(Path::new(r"C:\Games\Mods")),
            expected_sdk_log
        );
        assert_eq!(log_filename_for_slot(1, None), "latest.log");
        assert_eq!(log_filename_for_slot(2, None), "latest-2.log");
        assert_eq!(log_filename_for_slot(3, Some("events.log")), "events-3.log");
        assert_eq!(
            mod_log_file_for_dll(dll, Some("events.log")),
            PathBuf::from(r"C:\Games\Mods\logs\portable\events.log")
        );
    }

    #[test]
    fn shadow_copied_dll_unwraps_to_real_mods_dir() {
        let shadow_dll =
            Path::new(r"C:\Games\FotS\Mods\data\sdk\runtime\plugins\pid_20916\portable.dll");
        assert_eq!(
            mods_dir_for_dll(shadow_dll),
            Path::new(r"C:\Games\FotS\Mods")
        );
        assert_eq!(
            mod_data_dir_for_dll(shadow_dll),
            PathBuf::from(r"C:\Games\FotS\Mods\data\portable")
        );
        assert_eq!(
            mod_log_dir_for_dll(shadow_dll),
            PathBuf::from(r"C:\Games\FotS\Mods\logs\portable")
        );
        assert_eq!(
            mod_log_file_for_dll(shadow_dll, None),
            PathBuf::from(r"C:\Games\FotS\Mods\logs\portable\latest.log")
        );

        let non_pid = Path::new(r"C:\Games\Mods\data\sdk\runtime\plugins\pid_abc\portable.dll");
        assert_eq!(
            mods_dir_for_dll(non_pid),
            Path::new(r"C:\Games\Mods\data\sdk\runtime\plugins\pid_abc")
        );

        let wrong_parent =
            Path::new(r"C:\Games\Mods\other\sdk\runtime\plugins\pid_42\portable.dll");
        assert_eq!(
            mods_dir_for_dll(wrong_parent),
            Path::new(r"C:\Games\Mods\other\sdk\runtime\plugins\pid_42")
        );
    }

    #[test]
    fn current_mod_dirs_resolve_for_test_binary() {
        let data = current_mod_data_dir().expect("data dir");
        let logs = current_mod_log_dir().expect("log dir");
        assert!(data.to_string_lossy().contains("data"));
        assert!(logs.to_string_lossy().contains("logs"));
    }
}
