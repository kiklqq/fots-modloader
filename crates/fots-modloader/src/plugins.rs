//! Plugin discovery, ABI validation, deterministic load ordering, and two-phase lifecycle.

use crate::wide_nul;
use core::ffi::CStr;
use fots_modloader_abi::{
    EXPORT_EARLY_INIT, EXPORT_PLUGIN_INFO, EXPORT_RUNTIME_INIT, EXPORT_SHUTDOWN, FOTS_ABI_VERSION,
    FnPluginEarlyInit, FnPluginInfo, FnPluginInit, FnPluginShutdown, HostApi,
    PLUGIN_FLAG_EARLY_INIT, PLUGIN_FLAG_RUNTIME_INIT,
};
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};
use windows_sys::Win32::Foundation::{FreeLibrary, GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDll {
    pub filename: String,
    pub filename_lower: String,
    pub path: PathBuf,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PhaseStatus {
    NotRequested,
    Pending,
    Ok,
    Failed(i32),
    MissingExport,
}

impl PhaseStatus {
    pub fn as_str(self) -> String {
        match self {
            PhaseStatus::NotRequested => "-".to_string(),
            PhaseStatus::Pending => "pending".to_string(),
            PhaseStatus::Ok => "ok".to_string(),
            PhaseStatus::Failed(rc) => format!("err({rc})"),
            PhaseStatus::MissingExport => "missing export".to_string(),
        }
    }
}

pub struct LoadedPlugin {
    pub filename: String,
    pub path: PathBuf,
    pub module: usize,
    pub name: String,
    pub version: String,
    pub load_order: i32,
    pub flags: u32,
    pub early_init_fn: Option<FnPluginEarlyInit>,
    pub runtime_init_fn: Option<FnPluginInit>,
    pub shutdown_fn: Option<FnPluginShutdown>,
    pub early_status: PhaseStatus,
    pub runtime_status: PhaseStatus,
}

/// Immutable snapshot of a loaded plugin row for the DX11 overlay render thread.
#[derive(Debug, Clone)]
pub struct PluginUiRow {
    pub filename: String,
    pub name: String,
    pub version: String,
    pub load_order: i32,
    pub early_status: PhaseStatus,
    pub runtime_status: PhaseStatus,
}

static PLUGINS: OnceLock<RwLock<Vec<LoadedPlugin>>> = OnceLock::new();
static SHUTDOWN_DONE: AtomicBool = AtomicBool::new(false);

fn plugins_store() -> &'static RwLock<Vec<LoadedPlugin>> {
    PLUGINS.get_or_init(|| RwLock::new(Vec::new()))
}

fn scan_dir_for_dlls(dir: &Path, map: &mut HashMap<String, DiscoveredDll>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = fname.to_ascii_lowercase();
        if !lower.ends_with(".dll") {
            continue;
        }
        map.insert(
            lower.clone(),
            DiscoveredDll {
                filename: fname.to_string(),
                filename_lower: lower,
                path,
            },
        );
    }
}

/// Discover `*.dll` files in `<loaderDir>\Mods` and `<exeDir>\Mods`.
///
/// Creates `loader_mods_dir` if missing. Deduplicates by lowercase filename with
/// `exe_mods_dir` taking precedence when the same filename exists in both directories.
pub fn discover_dll_candidates(loader_mods_dir: &Path, exe_mods_dir: &Path) -> Vec<DiscoveredDll> {
    if !loader_mods_dir.exists()
        && let Err(e) = fs::create_dir_all(loader_mods_dir)
    {
        log::log_warn(
            "plugins",
            format!(
                "failed to create loader Mods directory {}: {e}",
                loader_mods_dir.display()
            ),
        );
    }

    let mut dedup: HashMap<String, DiscoveredDll> = HashMap::new();
    scan_dir_for_dlls(loader_mods_dir, &mut dedup);
    scan_dir_for_dlls(exe_mods_dir, &mut dedup);

    let mut list: Vec<DiscoveredDll> = dedup.into_values().collect();
    list.sort_by(|a, b| a.filename_lower.cmp(&b.filename_lower));
    list
}

/// Sort plugins deterministically by `(load_order, filename_lower)` ascending.
pub fn sort_plugins(plugins: &mut [LoadedPlugin]) {
    plugins.sort_by(|a, b| {
        a.load_order.cmp(&b.load_order).then_with(|| {
            a.filename
                .to_ascii_lowercase()
                .cmp(&b.filename.to_ascii_lowercase())
        })
    });
}

/// Root directory holding per-process shadow-copied plugin DLLs (`<mods_dir>/data/sdk/runtime/plugins`).
pub fn plugin_shadow_root(mods_dir: &Path) -> PathBuf {
    mods_dir
        .join("data")
        .join("sdk")
        .join("runtime")
        .join("plugins")
}

/// Per-process shadow directory (`<mods_dir>/data/sdk/runtime/plugins/pid_<pid>`).
pub fn plugin_shadow_dir_for_pid(mods_dir: &Path, pid: u32) -> PathBuf {
    plugin_shadow_root(mods_dir).join(format!("pid_{pid}"))
}

fn is_pid_shadow_dir_name(name: &str) -> bool {
    name.strip_prefix("pid_")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Best-effort cleanup of stale sibling `pid_*` shadow directories under `shadow_root`.
///
/// Leaves `pid_<current_pid>`, any non-`pid_<digits>` entries, and any directory whose files are
/// currently locked by another live game instance untouched. Returns the number of stale
/// directories removed.
pub fn cleanup_stale_shadow_dirs(shadow_root: &Path, current_pid: u32) -> usize {
    let Ok(entries) = fs::read_dir(shadow_root) else {
        return 0;
    };
    let current_name = format!("pid_{current_pid}");
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name == current_name || !is_pid_shadow_dir_name(&name) {
            continue;
        }
        if fs::remove_dir_all(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Copy a discovered plugin DLL into `shadow_dir/<filename>` so `LoadLibraryW` never locks the
/// original `Mods/<filename>` file on Windows.
pub fn shadow_copy_plugin_dll(
    src: &Path,
    shadow_dir: &Path,
    filename: &str,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(shadow_dir)?;
    let dst = shadow_dir.join(filename);
    fs::copy(src, &dst)?;
    Ok(dst)
}

/// Discover, shadow-copy, `LoadLibraryW`, validate `fots_plugin_info`, and sort all valid plugins.
pub fn discover_and_load(loader_mods_dir: &Path, exe_mods_dir: &Path) -> usize {
    let candidates = discover_dll_candidates(loader_mods_dir, exe_mods_dir);
    log::log_info(
        "plugins",
        format!(
            "discovered {} DLL candidate(s) (loader_mods={}, exe_mods={})",
            candidates.len(),
            loader_mods_dir.display(),
            exe_mods_dir.display()
        ),
    );

    let current_pid = std::process::id();
    let shadow_root = plugin_shadow_root(loader_mods_dir);
    let swept = cleanup_stale_shadow_dirs(&shadow_root, current_pid);
    if swept > 0 {
        log::log_info(
            "plugins",
            format!(
                "cleaned up {swept} stale plugin shadow director{} under {}",
                if swept == 1 { "y" } else { "ies" },
                shadow_root.display()
            ),
        );
    }
    let shadow_dir = plugin_shadow_dir_for_pid(loader_mods_dir, current_pid);

    let mut loaded = Vec::new();
    for cand in candidates {
        match unsafe { probe_and_load_one(&cand, &shadow_dir) } {
            Ok(Some(plugin)) => {
                log::log_info(
                    "plugins",
                    format!(
                        "loaded plugin '{}' v{} (file={}, load_order={}, flags=0x{:X})",
                        plugin.name,
                        plugin.version,
                        plugin.filename,
                        plugin.load_order,
                        plugin.flags
                    ),
                );
                loaded.push(plugin);
            }
            Ok(None) => {
                log::log_info(
                    "plugins",
                    format!("skipping non-plugin DLL: {}", cand.path.display()),
                );
            }
            Err(reason) => {
                log::log_warn(
                    "plugins",
                    format!("skipping DLL {}: {reason}", cand.path.display()),
                );
            }
        }
    }

    sort_plugins(&mut loaded);
    let count = loaded.len();
    let mut store = plugins_store().write().unwrap_or_else(|e| e.into_inner());
    *store = loaded;
    count
}

unsafe fn probe_and_load_one(
    cand: &DiscoveredDll,
    shadow_dir: &Path,
) -> Result<Option<LoadedPlugin>, String> {
    unsafe {
        let (load_path, loaded_from_shadow) = match shadow_copy_plugin_dll(
            &cand.path,
            shadow_dir,
            &cand.filename,
        ) {
            Ok(shadow_path) => (shadow_path, true),
            Err(e) => {
                log::log_warn(
                    "plugins",
                    format!(
                        "shadow-copy failed for {} -> {}: {e}; falling back to direct LoadLibraryW",
                        cand.path.display(),
                        shadow_dir.display()
                    ),
                );
                (cand.path.clone(), false)
            }
        };

        let path_str = load_path.to_string_lossy();
        let path_w = wide_nul(&path_str);
        let hmod: HMODULE = LoadLibraryW(path_w.as_ptr());
        if hmod.is_null() {
            let err = GetLastError();
            if loaded_from_shadow {
                let _ = fs::remove_file(&load_path);
            }
            return Err(format!("LoadLibraryW failed (Win32 error {err})"));
        }

        let Some(info_proc) = GetProcAddress(hmod, EXPORT_PLUGIN_INFO.as_ptr()) else {
            FreeLibrary(hmod);
            if loaded_from_shadow {
                let _ = fs::remove_file(&load_path);
            }
            return Ok(None);
        };

        let fn_info: FnPluginInfo = core::mem::transmute(info_proc);
        let info_ptr = guard_ffi(
            &format!("fots_plugin_info:{}", cand.filename),
            core::ptr::null(),
            || fn_info(),
        );
        if info_ptr.is_null() {
            FreeLibrary(hmod);
            if loaded_from_shadow {
                let _ = fs::remove_file(&load_path);
            }
            return Err("fots_plugin_info returned null".to_string());
        }

        let info = *info_ptr;
        if info.abi_version != FOTS_ABI_VERSION {
            FreeLibrary(hmod);
            if loaded_from_shadow {
                let _ = fs::remove_file(&load_path);
            }
            return Err(format!(
                "ABI version mismatch: plugin={}, loader={}",
                info.abi_version, FOTS_ABI_VERSION
            ));
        }

        let name = if info.name.is_null() {
            cand.filename.clone()
        } else {
            CStr::from_ptr(info.name).to_string_lossy().into_owned()
        };
        let version = if info.version.is_null() {
            "0.0.0".to_string()
        } else {
            CStr::from_ptr(info.version).to_string_lossy().into_owned()
        };

        let early_init_fn: Option<FnPluginEarlyInit> =
            GetProcAddress(hmod, EXPORT_EARLY_INIT.as_ptr()).map(|p| core::mem::transmute(p));
        let runtime_init_fn: Option<FnPluginInit> =
            GetProcAddress(hmod, EXPORT_RUNTIME_INIT.as_ptr()).map(|p| core::mem::transmute(p));
        let shutdown_fn: Option<FnPluginShutdown> =
            GetProcAddress(hmod, EXPORT_SHUTDOWN.as_ptr()).map(|p| core::mem::transmute(p));

        let early_status = if (info.flags & PLUGIN_FLAG_EARLY_INIT) != 0 {
            if early_init_fn.is_some() {
                PhaseStatus::Pending
            } else {
                PhaseStatus::MissingExport
            }
        } else {
            PhaseStatus::NotRequested
        };

        let runtime_status = if (info.flags & PLUGIN_FLAG_RUNTIME_INIT) != 0 {
            if runtime_init_fn.is_some() {
                PhaseStatus::Pending
            } else {
                PhaseStatus::MissingExport
            }
        } else {
            PhaseStatus::NotRequested
        };

        Ok(Some(LoadedPlugin {
            filename: cand.filename.clone(),
            path: cand.path.clone(),
            module: hmod as usize,
            name,
            version,
            load_order: info.load_order,
            flags: info.flags,
            early_init_fn,
            runtime_init_fn,
            shutdown_fn,
            early_status,
            runtime_status,
        }))
    }
}

struct PhaseInitSpec {
    required_flag: u32,
    guard_prefix: &'static str,
    phase_label: &'static str,
    flag_name: &'static str,
    export_name: &'static str,
    select_fn: fn(&LoadedPlugin) -> Option<FnPluginInit>,
    set_status: fn(&mut LoadedPlugin, PhaseStatus),
}

unsafe fn run_phase_init(host_api: *const HostApi, spec: &PhaseInitSpec) {
    unsafe {
        let plan: Vec<(usize, String, Option<FnPluginInit>)> = {
            let store = plugins_store().read().unwrap_or_else(|e| e.into_inner());
            store
                .iter()
                .enumerate()
                .filter(|(_, p)| (p.flags & spec.required_flag) != 0)
                .map(|(idx, p)| (idx, p.name.clone(), (spec.select_fn)(p)))
                .collect()
        };

        for (idx, name, maybe_fn) in plan {
            let status = match maybe_fn {
                Some(f) => {
                    let rc =
                        guard_ffi(&format!("{}:{name}", spec.guard_prefix), -1, || f(host_api));
                    if rc == 0 {
                        log::log_info("plugins", format!("{} OK: {name}", spec.phase_label));
                        PhaseStatus::Ok
                    } else {
                        log::log_error(
                            "plugins",
                            format!("{} failed ({rc}): {name}", spec.phase_label),
                        );
                        PhaseStatus::Failed(rc)
                    }
                }
                None => {
                    log::log_warn(
                        "plugins",
                        format!(
                            "plugin '{name}' sets {} without {}",
                            spec.flag_name, spec.export_name
                        ),
                    );
                    PhaseStatus::MissingExport
                }
            };
            let mut store = plugins_store().write().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = store.get_mut(idx) {
                (spec.set_status)(p, status);
            }
        }
    }
}

/// Phase 0 (Early): invoke `fots_plugin_early_init(&HOST_API)` on every plugin with
/// `PLUGIN_FLAG_EARLY_INIT`, in ascending `(load_order, filename)` order.
///
/// # Safety
/// `host_api` must point to a valid, initialized [`HostApi`] table that outlives all plugins.
pub unsafe fn run_early_init(host_api: *const HostApi) {
    unsafe {
        const SPEC: PhaseInitSpec = PhaseInitSpec {
            required_flag: PLUGIN_FLAG_EARLY_INIT,
            guard_prefix: "early_init",
            phase_label: "Phase 0 early_init",
            flag_name: "PLUGIN_FLAG_EARLY_INIT",
            export_name: "fots_plugin_early_init",
            select_fn: |p| p.early_init_fn,
            set_status: |p, st| p.early_status = st,
        };
        run_phase_init(host_api, &SPEC);
    }
}

/// Phase 1 (Runtime): invoke `fots_plugin_init(&HOST_API)` on every plugin with
/// `PLUGIN_FLAG_RUNTIME_INIT`, in ascending `(load_order, filename)` order.
///
/// # Safety
/// `host_api` must point to a valid, initialized [`HostApi`] table that outlives all plugins.
pub unsafe fn run_runtime_init(host_api: *const HostApi) {
    unsafe {
        const SPEC: PhaseInitSpec = PhaseInitSpec {
            required_flag: PLUGIN_FLAG_RUNTIME_INIT,
            guard_prefix: "runtime_init",
            phase_label: "Phase 1 runtime_init",
            flag_name: "PLUGIN_FLAG_RUNTIME_INIT",
            export_name: "fots_plugin_init",
            select_fn: |p| p.runtime_init_fn,
            set_status: |p, st| p.runtime_status = st,
        };
        run_phase_init(host_api, &SPEC);
    }
}

/// Invoke `fots_plugin_shutdown` in reverse load order (idempotent).
pub fn shutdown_all() {
    if SHUTDOWN_DONE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let plan: Vec<(String, FnPluginShutdown)> = {
        let store = plugins_store().read().unwrap_or_else(|e| e.into_inner());
        store
            .iter()
            .rev()
            .filter_map(|p| p.shutdown_fn.map(|f| (p.name.clone(), f)))
            .collect()
    };

    for (name, f) in plan {
        log::log_info("plugins", format!("shutting down plugin: {name}"));
        guard_ffi(&format!("shutdown:{name}"), (), || unsafe {
            f();
        });
    }
}

/// Non-blocking snapshot of loaded plugins for the DX11 render thread.
pub fn try_snapshot_for_ui() -> Option<Vec<PluginUiRow>> {
    let store = plugins_store().try_read().ok()?;
    Some(
        store
            .iter()
            .map(|p| PluginUiRow {
                filename: p.filename.clone(),
                name: p.name.clone(),
                version: p.version.clone(),
                load_order: p.load_order,
                early_status: p.early_status,
                runtime_status: p.runtime_status,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_dummy_plugin(filename: &str, load_order: i32) -> LoadedPlugin {
        LoadedPlugin {
            filename: filename.to_string(),
            path: PathBuf::from(filename),
            module: 0,
            name: filename.to_string(),
            version: "1.0.0".to_string(),
            load_order,
            flags: 0,
            early_init_fn: None,
            runtime_init_fn: None,
            shutdown_fn: None,
            early_status: PhaseStatus::NotRequested,
            runtime_status: PhaseStatus::NotRequested,
        }
    }

    #[test]
    fn sort_order_places_negative_before_zero_before_positive_and_breaks_ties_by_filename() {
        let mut list = vec![
            make_dummy_plugin("z_mod.dll", 50),
            make_dummy_plugin("b_mod.dll", 0),
            make_dummy_plugin("fots_portable.dll", -100),
            make_dummy_plugin("A_mod.dll", 0),
            make_dummy_plugin("a_late.dll", 50),
        ];

        sort_plugins(&mut list);

        let ordered: Vec<(&str, i32)> = list
            .iter()
            .map(|p| (p.filename.as_str(), p.load_order))
            .collect();
        assert_eq!(
            ordered,
            vec![
                ("fots_portable.dll", -100),
                ("A_mod.dll", 0),
                ("b_mod.dll", 0),
                ("a_late.dll", 50),
                ("z_mod.dll", 50),
            ]
        );
    }

    #[test]
    fn dedup_by_lowercase_filename_prefers_exe_mods_dir_and_creates_loader_mods_dir() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fots_loader_dedup_test_{}_{}",
            std::process::id(),
            stamp
        ));
        let loader_mods = root.join("loader").join("Mods");
        let exe_mods = root.join("exe").join("Mods");

        // Do not pre-create loader_mods to verify automatic creation.
        fs::create_dir_all(&exe_mods).unwrap();
        let initial = discover_dll_candidates(&loader_mods, &exe_mods);
        assert!(loader_mods.is_dir(), "loader Mods dir must be created");
        assert!(initial.is_empty());

        fs::write(loader_mods.join("Fots_Portable.dll"), b"loader-copy").unwrap();
        fs::write(loader_mods.join("only_loader.dll"), b"loader-only").unwrap();
        fs::write(loader_mods.join("readme.txt"), b"ignored").unwrap();

        fs::write(exe_mods.join("fots_portable.dll"), b"exe-copy").unwrap();
        fs::write(exe_mods.join("only_exe.DLL"), b"exe-only").unwrap();

        let discovered = discover_dll_candidates(&loader_mods, &exe_mods);
        assert_eq!(discovered.len(), 3);

        let by_lower: HashMap<String, PathBuf> = discovered
            .into_iter()
            .map(|d| (d.filename_lower, d.path))
            .collect();

        assert_eq!(
            by_lower.get("fots_portable.dll"),
            Some(&exe_mods.join("fots_portable.dll")),
            "<exeDir>\\Mods must win on lowercase filename collision"
        );
        assert_eq!(
            by_lower.get("only_loader.dll"),
            Some(&loader_mods.join("only_loader.dll"))
        );
        assert_eq!(
            by_lower.get("only_exe.dll"),
            Some(&exe_mods.join("only_exe.DLL"))
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shadow_copy_plugin_dll_copies_to_pid_dir_and_leaves_source_unlocked() {
        use std::os::windows::fs::OpenOptionsExt;

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "fots_loader_shadow_copy_test_{}_{}",
            std::process::id(),
            stamp
        ));
        let mods_dir = root.join("Mods");
        fs::create_dir_all(&mods_dir).unwrap();

        let src = mods_dir.join("multiplayer.dll");
        fs::write(&src, b"original-dll-bytes-v1").unwrap();

        let shadow_dir = plugin_shadow_dir_for_pid(&mods_dir, 4242);
        assert_eq!(
            shadow_dir,
            mods_dir
                .join("data")
                .join("sdk")
                .join("runtime")
                .join("plugins")
                .join("pid_4242")
        );

        let dst = shadow_copy_plugin_dll(&src, &shadow_dir, "multiplayer.dll")
            .expect("shadow copy should succeed");
        assert_eq!(dst, shadow_dir.join("multiplayer.dll"));
        assert_eq!(fs::read(&dst).unwrap(), b"original-dll-bytes-v1");

        // Exclusively lock the shadow copy (simulating LoadLibraryW) and verify the original
        // Mods/*.dll remains completely unlocked and overwritable.
        let lock_handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&dst)
            .expect("lock shadow copy");
        fs::write(&src, b"hot-swapped-dll-bytes-v2")
            .expect("source Mods/*.dll must remain writable while shadow copy is locked");
        assert_eq!(fs::read(&src).unwrap(), b"hot-swapped-dll-bytes-v2");
        assert!(
            fs::read(&dst).is_err(),
            "shadow copy should be exclusively locked during test"
        );
        drop(lock_handle);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cleanup_stale_shadow_dirs_removes_unlocked_old_pids_and_preserves_current_locked_and_other()
    {
        use std::os::windows::fs::OpenOptionsExt;

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let current_pid = std::process::id();
        let root = std::env::temp_dir().join(format!(
            "fots_loader_shadow_sweep_test_{current_pid}_{stamp}"
        ));
        let shadow_root = plugin_shadow_root(&root.join("Mods"));

        let stale_dir = shadow_root.join("pid_111111");
        let current_dir = shadow_root.join(format!("pid_{current_pid}"));
        let locked_dir = shadow_root.join("pid_222222");
        let unrelated_dir = shadow_root.join("keep_me");
        let non_numeric_dir = shadow_root.join("pid_notanumber");

        for dir in [
            &stale_dir,
            &current_dir,
            &locked_dir,
            &unrelated_dir,
            &non_numeric_dir,
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(stale_dir.join("stale.dll"), b"stale").unwrap();
        fs::write(current_dir.join("current.dll"), b"current").unwrap();
        let locked_dll = locked_dir.join("active_other.dll");
        fs::write(&locked_dll, b"locked").unwrap();
        fs::write(unrelated_dir.join("readme.txt"), b"keep").unwrap();
        fs::write(non_numeric_dir.join("note.txt"), b"keep").unwrap();

        let lock_handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_dll)
            .expect("exclusively lock sibling instance dll");

        let removed = cleanup_stale_shadow_dirs(&shadow_root, current_pid);
        assert_eq!(removed, 1, "only unlocked stale pid_* dir must be removed");
        assert!(
            !stale_dir.exists(),
            "unlocked stale pid dir must be deleted"
        );
        assert!(current_dir.exists(), "current pid dir must be preserved");
        assert!(
            locked_dir.exists(),
            "locked live sibling dir must be skipped"
        );
        assert!(unrelated_dir.exists(), "unrelated dir must be preserved");
        assert!(
            non_numeric_dir.exists(),
            "non-numeric pid_* dir must be preserved"
        );

        // Once the sibling process exits (lock released), the next sweep removes it cleanly.
        drop(lock_handle);
        let removed_after_exit = cleanup_stale_shadow_dirs(&shadow_root, current_pid);
        assert_eq!(removed_after_exit, 1);
        assert!(
            !locked_dir.exists(),
            "previously locked pid dir must be cleaned up once unlocked"
        );
        assert!(current_dir.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
