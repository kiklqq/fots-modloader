//! Single-instance `minhook` 0.9 RAII hook wrapper with ICF-stub protection.

use crate::generated::MethodRva;
use core::ffi::c_void;
use fots_modloader_il2cpp::Il2CppApi;
use minhook::MinHook;

/// RAII guard for a MinHook detour. Disables and removes the hook on `Drop`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
}
