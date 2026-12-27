//! Safe RAII hook management over `fots_modloader_abi::HookApi` (with local `minhook` fallback)
//! and ICF-shared stub protection.

use crate::error::HookError;
use crate::generated::MethodRva;
use core::ffi::c_void;
use fots_modloader_abi::HookApi;
use fots_modloader_il2cpp::Il2CppApi;
use minhook::MinHook;

/// RAII guard for a local MinHook detour. Disables and removes the hook on `Drop`.
pub struct HookGuard {
    target: *mut c_void,
    original: *mut c_void,
    enabled: bool,
}

unsafe impl Send for HookGuard {}
unsafe impl Sync for HookGuard {}

impl HookGuard {
    /// Create a disabled hook on an arbitrary native function address.
    ///
    /// # Safety
    /// `target` and `detour` must be valid function pointers with compatible ABIs.
    pub unsafe fn create_raw(target: *mut c_void, detour: *mut c_void) -> Result<Self, String> {
        unsafe {
            if target.is_null() {
                return Err("hook target pointer is null".to_string());
            }
            if detour.is_null() {
                return Err("hook detour pointer is null".to_string());
            }
            let original = MinHook::create_hook(target, detour).map_err(|status| {
                format!("MH_CreateHook(0x{:X}) failed: {status}", target as usize)
            })?;
            Ok(Self {
                target,
                original,
                enabled: false,
            })
        }
    }

    /// Create a disabled hook for a generated `MethodRva`, refusing ICF-shared stubs.
    ///
    /// # Safety
    /// `detour` must match the target IL2CPP method's exact x64 MSVC ABI signature.
    pub unsafe fn create_rva(
        api: &Il2CppApi,
        method: MethodRva,
        detour: *mut c_void,
    ) -> Result<Self, String> {
        unsafe { Self::create_rva_at_base(api.module_base, method, detour) }
    }

    /// Create a disabled hook for a generated `MethodRva` relative to `module_base`,
    /// refusing ICF-shared stubs (`method.icf_shared == true`).
    ///
    /// # Safety
    /// `module_base + method.rva` must be a valid executable function matching `detour`'s ABI.
    pub unsafe fn create_rva_at_base(
        module_base: usize,
        method: MethodRva,
        detour: *mut c_void,
    ) -> Result<Self, String> {
        unsafe {
            if method.icf_shared {
                return Err(format!(
                    "refusing to hook ICF-shared stub at RVA 0x{:X} (icf_shared == true)",
                    method.rva
                ));
            }
            if method.rva == 0 {
                return Err("refusing to hook zero RVA".to_string());
            }
            let target = (module_base + method.rva) as *mut c_void;
            Self::create_raw(target, detour)
        }
    }

    /// Enable the hook.
    pub fn enable(&mut self) -> Result<(), String> {
        if self.enabled {
            return Ok(());
        }
        unsafe {
            MinHook::enable_hook(self.target).map_err(|status| {
                format!(
                    "MH_EnableHook(0x{:X}) failed: {status}",
                    self.target as usize
                )
            })?;
        }
        self.enabled = true;
        Ok(())
    }

    /// Disable the hook without removing it.
    pub fn disable(&mut self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        unsafe {
            MinHook::disable_hook(self.target).map_err(|status| {
                format!(
                    "MH_DisableHook(0x{:X}) failed: {status}",
                    self.target as usize
                )
            })?;
        }
        self.enabled = false;
        Ok(())
    }

    /// Raw trampoline address for calling the original function.
    #[inline]
    pub fn original_ptr(&self) -> *mut c_void {
        self.original
    }

    /// Target address that was hooked.
    #[inline]
    pub fn target_ptr(&self) -> *mut c_void {
        self.target
    }

    /// Cast the trampoline pointer to a typed function pointer `F`.
    ///
    /// # Safety
    /// `F` must be a function pointer type matching the hooked target's ABI.
    #[inline]
    pub unsafe fn original_fn<F: Copy>(&self) -> F {
        unsafe {
            debug_assert_eq!(
                core::mem::size_of::<F>(),
                core::mem::size_of::<*mut c_void>()
            );
            core::mem::transmute_copy(&self.original)
        }
    }

    /// Keep the hook installed for the remainder of the process lifetime without dropping it.
    pub fn leak(self) -> *mut c_void {
        let orig = self.original;
        core::mem::forget(self);
        orig
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        if !self.target.is_null() {
            unsafe {
                if self.enabled {
                    let _ = MinHook::disable_hook(self.target);
                    self.enabled = false;
                }
                let _ = MinHook::remove_hook(self.target);
            }
        }
    }
}

#[derive(Copy, Clone)]
enum HookBackend {
    Host(HookApi),
    Local { module_base: usize },
}

/// Factory for creating RAII [`HookHandle`]s via `modloader.dll`'s single-instance `HookApi`
/// (or a local `MinHook` fallback for tests / standalone mode).
#[derive(Copy, Clone)]
pub struct HookManager {
    backend: HookBackend,
}

impl HookManager {
    /// Construct a [`HookManager`] backed by `modloader.dll`'s shared [`HookApi`].
    #[inline]
    pub const fn from_host(api: HookApi) -> Self {
        Self {
            backend: HookBackend::Host(api),
        }
    }

    /// Construct a local [`HookManager`] backed directly by `minhook` (primarily for tests).
    #[inline]
    pub const fn local(module_base: usize) -> Self {
        Self {
            backend: HookBackend::Local { module_base },
        }
    }

    /// Create a disabled hook on a `GameAssembly.dll` [`MethodRva`], returning `(handle, orig_ptr)`.
    ///
    /// Automatically rejects `method.icf_shared == true` and `method.rva == 0`. Store `orig_ptr`
    /// into your trampoline atomic before calling [`HookHandle::enable`] or [`HookGroup::enable_all`].
    ///
    /// # Safety
    /// `detour` must match the target IL2CPP method's exact x64 MSVC ABI signature.
    pub unsafe fn hook_rva(
        &self,
        method: MethodRva,
        detour: *mut c_void,
    ) -> Result<(HookHandle, *mut c_void), HookError> {
        if method.icf_shared {
            return Err(HookError::IcfShared(method.rva));
        }
        if method.rva == 0 {
            return Err(HookError::ZeroRva);
        }
        if detour.is_null() {
            return Err(HookError::NullPointer);
        }

        match self.backend {
            HookBackend::Host(api) => {
                let mut orig: *mut c_void = core::ptr::null_mut();
                let handle = unsafe { (api.create_rva)(method.rva, 0, detour, &mut orig) };
                if handle == 0 || orig.is_null() {
                    return Err(HookError::CreateFailed(format!(
                        "HostApi::hooks.create_rva(0x{:X}) failed",
                        method.rva
                    )));
                }
                Ok((
                    HookHandle {
                        inner: HookHandleInner::Host {
                            api,
                            handle,
                            original: orig,
                            enabled: false,
                        },
                    },
                    orig,
                ))
            }
            HookBackend::Local { module_base } => {
                let guard = unsafe { HookGuard::create_rva_at_base(module_base, method, detour) }
                    .map_err(HookError::CreateFailed)?;
                let orig = guard.original_ptr();
                Ok((
                    HookHandle {
                        inner: HookHandleInner::Local(guard),
                    },
                    orig,
                ))
            }
        }
    }

    /// Create a disabled hook on an arbitrary native function address, returning `(handle, orig_ptr)`.
    ///
    /// # Safety
    /// `target` and `detour` must be valid function pointers with compatible ABIs.
    pub unsafe fn hook_raw(
        &self,
        target: *mut c_void,
        detour: *mut c_void,
    ) -> Result<(HookHandle, *mut c_void), HookError> {
        if target.is_null() || detour.is_null() {
            return Err(HookError::NullPointer);
        }

        match self.backend {
            HookBackend::Host(api) => {
                let mut orig: *mut c_void = core::ptr::null_mut();
                let handle = unsafe { (api.create_raw)(target, detour, &mut orig) };
                if handle == 0 || orig.is_null() {
                    return Err(HookError::CreateFailed(format!(
                        "HostApi::hooks.create_raw(0x{:X}) failed",
                        target as usize
                    )));
                }
                Ok((
                    HookHandle {
                        inner: HookHandleInner::Host {
                            api,
                            handle,
                            original: orig,
                            enabled: false,
                        },
                    },
                    orig,
                ))
            }
            HookBackend::Local { .. } => {
                let guard = unsafe { HookGuard::create_raw(target, detour) }
                    .map_err(HookError::CreateFailed)?;
                let orig = guard.original_ptr();
                Ok((
                    HookHandle {
                        inner: HookHandleInner::Local(guard),
                    },
                    orig,
                ))
            }
        }
    }
}

enum HookHandleInner {
    Host {
        api: HookApi,
        handle: u64,
        original: *mut c_void,
        enabled: bool,
    },
    Local(HookGuard),
}

/// RAII handle for an installed hook (`Send + Sync`). Automatically disables and removes the hook
/// on `Drop`.
pub struct HookHandle {
    inner: HookHandleInner,
}

unsafe impl Send for HookHandle {}
unsafe impl Sync for HookHandle {}

impl HookHandle {
    /// Enable the hook.
    pub fn enable(&mut self) -> Result<(), HookError> {
        match &mut self.inner {
            HookHandleInner::Host {
                api,
                handle,
                enabled,
                ..
            } => {
                if *enabled {
                    return Ok(());
                }
                let ok = unsafe { (api.enable)(*handle) };
                if ok == 0 {
                    return Err(HookError::EnableFailed(format!(
                        "HostApi::hooks.enable({handle}) failed"
                    )));
                }
                *enabled = true;
                Ok(())
            }
            HookHandleInner::Local(guard) => guard.enable().map_err(HookError::EnableFailed),
        }
    }

    /// Disable the hook without removing it.
    pub fn disable(&mut self) -> Result<(), HookError> {
        match &mut self.inner {
            HookHandleInner::Host {
                api,
                handle,
                enabled,
                ..
            } => {
                if !*enabled {
                    return Ok(());
                }
                let ok = unsafe { (api.disable)(*handle) };
                if ok == 0 {
                    return Err(HookError::DisableFailed(format!(
                        "HostApi::hooks.disable({handle}) failed"
                    )));
                }
                *enabled = false;
                Ok(())
            }
            HookHandleInner::Local(guard) => guard.disable().map_err(HookError::DisableFailed),
        }
    }

    /// Whether the hook is currently enabled.
    #[inline]
    pub fn is_enabled(&self) -> bool {
        match &self.inner {
            HookHandleInner::Host { enabled, .. } => *enabled,
            HookHandleInner::Local(guard) => guard.enabled,
        }
    }

    /// Raw trampoline pointer to invoke the original unhooked function.
    #[inline]
    pub fn original_ptr(&self) -> *mut c_void {
        match &self.inner {
            HookHandleInner::Host { original, .. } => *original,
            HookHandleInner::Local(guard) => guard.original_ptr(),
        }
    }

    /// Cast the trampoline pointer to a typed function pointer `F`.
    ///
    /// # Safety
    /// `F` must be a function pointer type matching the hooked target's ABI.
    #[inline]
    pub unsafe fn original_fn<F: Copy>(&self) -> F {
        let orig = self.original_ptr();
        unsafe {
            debug_assert_eq!(
                core::mem::size_of::<F>(),
                core::mem::size_of::<*mut c_void>()
            );
            core::mem::transmute_copy(&orig)
        }
    }
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        if let HookHandleInner::Host {
            api,
            handle,
            enabled,
            ..
        } = &mut self.inner
            && *handle != 0
        {
            unsafe {
                if *enabled {
                    let _ = (api.disable)(*handle);
                    *enabled = false;
                }
                let _ = (api.remove)(*handle);
            }
            *handle = 0;
        }
    }
}

/// Collection of RAII [`HookHandle`]s supporting bulk enable, disable, and teardown.
#[derive(Default)]
pub struct HookGroup {
    handles: Vec<HookHandle>,
}

impl HookGroup {
    #[inline]
    pub const fn new() -> Self {
        Self {
            handles: Vec::new(),
        }
    }

    #[inline]
    pub fn push(&mut self, handle: HookHandle) {
        self.handles.push(handle);
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.handles.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    /// Enable every hook in the group in insertion order.
    pub fn enable_all(&mut self) -> Result<(), HookError> {
        for handle in &mut self.handles {
            handle.enable()?;
        }
        Ok(())
    }

    /// Disable every hook in the group in reverse order.
    pub fn disable_all(&mut self) -> Result<(), HookError> {
        for handle in self.handles.iter_mut().rev() {
            handle.disable()?;
        }
        Ok(())
    }

    /// Disable and remove every hook in reverse order.
    pub fn clear(&mut self) {
        while let Some(handle) = self.handles.pop() {
            drop(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    static ORIG_TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);

    #[inline(never)]
    extern "C" fn target_add(a: i32, b: i32) -> i32 {
        // Ensure function body is large enough for x64 5-byte relative JMP trampoline.
        let x = core::hint::black_box(a);
        let y = core::hint::black_box(b);
        x.wrapping_add(y)
    }

    extern "C" fn detour_add(a: i32, b: i32) -> i32 {
        let orig: extern "C" fn(i32, i32) -> i32 =
            unsafe { core::mem::transmute(ORIG_TRAMPOLINE.load(Ordering::Acquire)) };
        orig(a, b) + 100
    }

    #[test]
    fn refuses_icf_shared_method_rva() {
        let icf_stub = MethodRva {
            rva: 0x42D2C0,
            arity: 1,
            icf_shared: true,
        };
        let err = unsafe {
            HookGuard::create_rva_at_base(0x1_8000_0000, icf_stub, detour_add as *mut c_void)
                .err()
                .expect("ICF stub hook must be rejected")
        };
        assert!(err.contains("icf_shared"), "unexpected error: {err}");
    }

    #[test]
    fn raii_hook_detours_and_restores_on_drop() {
        assert_eq!(target_add(2, 3), 5);
        {
            let mut guard = unsafe {
                HookGuard::create_raw(target_add as *mut c_void, detour_add as *mut c_void)
                    .expect("create_raw failed")
            };
            ORIG_TRAMPOLINE.store(guard.original_ptr() as usize, Ordering::Release);
            guard.enable().expect("enable failed");
            assert_eq!(target_add(2, 3), 105);
        }
        // Hook removed on drop.
        assert_eq!(target_add(2, 3), 5);
    }

    static NEXT_MOCK_HANDLE: AtomicU64 = AtomicU64::new(1);
    static MOCK_HOOK_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "C" fn mock_create_raw(
        target: *mut c_void,
        _detour: *mut c_void,
        out_orig: *mut *mut c_void,
    ) -> u64 {
        let h = NEXT_MOCK_HANDLE.fetch_add(1, Ordering::Relaxed);
        unsafe { *out_orig = (0xBEEF_0000 + h as usize) as *mut c_void };
        MOCK_HOOK_LOG
            .lock()
            .unwrap()
            .push(format!("create_raw:{h}:0x{:X}", target as usize));
        h
    }

    unsafe extern "C" fn mock_create_rva(
        rva: usize,
        icf_shared: u8,
        _detour: *mut c_void,
        out_orig: *mut *mut c_void,
    ) -> u64 {
        if icf_shared != 0 {
            return 0;
        }
        let h = NEXT_MOCK_HANDLE.fetch_add(1, Ordering::Relaxed);
        unsafe { *out_orig = (0xCAFE_0000 + h as usize) as *mut c_void };
        MOCK_HOOK_LOG
            .lock()
            .unwrap()
            .push(format!("create_rva:{h}:0x{rva:X}"));
        h
    }

    unsafe extern "C" fn mock_enable(handle: u64) -> i32 {
        MOCK_HOOK_LOG
            .lock()
            .unwrap()
            .push(format!("enable:{handle}"));
        1
    }

    unsafe extern "C" fn mock_disable(handle: u64) -> i32 {
        MOCK_HOOK_LOG
            .lock()
            .unwrap()
            .push(format!("disable:{handle}"));
        1
    }

    unsafe extern "C" fn mock_remove(handle: u64) -> i32 {
        MOCK_HOOK_LOG
            .lock()
            .unwrap()
            .push(format!("remove:{handle}"));
        1
    }

    #[test]
    fn host_hook_manager_and_group_enforce_icf_and_raii_drop() {
        MOCK_HOOK_LOG.lock().unwrap().clear();
        let mgr = HookManager::from_host(HookApi {
            create_raw: mock_create_raw,
            create_rva: mock_create_rva,
            enable: mock_enable,
            disable: mock_disable,
            remove: mock_remove,
        });

        let icf = MethodRva {
            rva: 0x42D2C0,
            arity: 1,
            icf_shared: true,
        };
        assert_eq!(
            unsafe { mgr.hook_rva(icf, detour_add as *mut c_void) }.err(),
            Some(HookError::IcfShared(0x42D2C0))
        );
        assert_eq!(
            unsafe {
                mgr.hook_rva(
                    MethodRva {
                        rva: 0,
                        arity: 0,
                        icf_shared: false,
                    },
                    detour_add as *mut c_void,
                )
            }
            .err(),
            Some(HookError::ZeroRva)
        );
        assert_eq!(
            unsafe { mgr.hook_raw(core::ptr::null_mut(), detour_add as *mut c_void) }.err(),
            Some(HookError::NullPointer)
        );

        let rva = MethodRva {
            rva: 0x848930,
            arity: 1,
            icf_shared: false,
        };
        let mut group = HookGroup::new();
        let (h1, o1) = unsafe { mgr.hook_rva(rva, detour_add as *mut c_void) }.unwrap();
        let (h2, o2) =
            unsafe { mgr.hook_raw(target_add as *mut c_void, detour_add as *mut c_void) }.unwrap();
        assert!(!o1.is_null() && !o2.is_null());
        assert!(!h1.is_enabled());
        group.push(h1);
        group.push(h2);
        assert_eq!(group.len(), 2);

        group.enable_all().unwrap();
        group.clear();
        assert!(group.is_empty());

        let log = MOCK_HOOK_LOG.lock().unwrap().clone();
        assert!(log.iter().any(|s| s.starts_with("create_rva:")));
        assert!(log.iter().any(|s| s.starts_with("create_raw:")));
        assert_eq!(log.iter().filter(|s| s.starts_with("enable:")).count(), 2);
        assert_eq!(log.iter().filter(|s| s.starts_with("disable:")).count(), 2);
        assert_eq!(log.iter().filter(|s| s.starts_with("remove:")).count(), 2);
    }
}
