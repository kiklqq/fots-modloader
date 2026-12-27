//! FFI panic boundary guard and Win32 Vectored Exception Handler crash logger.

use crate::log;
use core::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ARRAY_BOUNDS_EXCEEDED, EXCEPTION_ILLEGAL_INSTRUCTION,
    EXCEPTION_IN_PAGE_ERROR, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_PRIV_INSTRUCTION,
    EXCEPTION_STACK_OVERFLOW, HMODULE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_POINTERS, RemoveVectoredExceptionHandler,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

static VEH_HANDLE: AtomicUsize = AtomicUsize::new(0);

/// Execute `f` across an FFI / hook boundary without allowing Rust panics to unwind into C/IL2CPP.
///
/// If `f` panics, logs the panic payload and returns `default`.
pub fn guard_ffi<R, F: FnOnce() -> R>(label: &str, default: R, f: F) -> R {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "<non-string panic payload>".to_string()
            };
            let line = format!("panic caught in {label}: {msg}");
            if !crate::host_log::try_log_global(
                crate::host_log::HOST_LOG_ERROR,
                Some("guard_ffi"),
                &line,
            ) {
                log::log_error("guard_ffi", line);
            }
            default
        }
    }
}

fn is_fatal_exception(code: i32) -> bool {
    matches!(
        code,
        EXCEPTION_ACCESS_VIOLATION
            | EXCEPTION_ILLEGAL_INSTRUCTION
            | EXCEPTION_STACK_OVERFLOW
            | EXCEPTION_INT_DIVIDE_BY_ZERO
            | EXCEPTION_PRIV_INSTRUCTION
            | EXCEPTION_IN_PAGE_ERROR
            | EXCEPTION_ARRAY_BOUNDS_EXCEEDED
    )
}

unsafe fn describe_address(addr: usize) -> String {
    unsafe {
        let mut hmod: HMODULE = core::ptr::null_mut();
        let ok = GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr as *const u16,
            &mut hmod,
        );
        if ok == 0 || hmod.is_null() {
            return format!("0x{addr:016X} (<unknown module>)");
        }
        let mut buf = [0u16; 520];
        let len = GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) as usize;
        let full = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
        let short = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        let rva = addr.saturating_sub(hmod as usize);
        format!("0x{addr:016X} ({short}+0x{rva:X})")
    }
}

unsafe extern "system" fn veh_handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    unsafe {
        if info.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let rec = (*info).ExceptionRecord;
        let ctx = (*info).ContextRecord;
        if rec.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let code = (*rec).ExceptionCode;
        if !is_fatal_exception(code) {
            return EXCEPTION_CONTINUE_SEARCH;
        }

        let addr = (*rec).ExceptionAddress as usize;
        let addr_desc = describe_address(addr);
        let extra = if code == EXCEPTION_ACCESS_VIOLATION && (*rec).NumberParameters >= 2 {
            let op = match (*rec).ExceptionInformation[0] {
                0 => "read",
                1 => "write",
                8 => "dep",
                _ => "other",
            };
            let target = (*rec).ExceptionInformation[1];
            format!(" av_op={op} fault_addr=0x{target:016X}")
        } else {
            String::new()
        };

        #[cfg(target_arch = "x86_64")]
        let regs = if !ctx.is_null() {
            format!(
                " RIP=0x{:016X} RSP=0x{:016X} RBP=0x{:016X} RCX=0x{:016X} RDX=0x{:016X}",
                (*ctx).Rip,
                (*ctx).Rsp,
                (*ctx).Rbp,
                (*ctx).Rcx,
                (*ctx).Rdx
            )
        } else {
            String::new()
        };

        #[cfg(not(target_arch = "x86_64"))]
        let regs = {
            let _ = ctx;
            String::new()
        };

        let crash_msg = format!(
            "fatal exception code=0x{:08X} at {addr_desc}{extra}{regs}",
            code as u32
        );
        if crate::logging::is_initialized() {
            crate::logging::emergency_log_line(&crash_msg);
        } else {
            log::log_error("veh", crash_msg);
            log::flush();
        }
        EXCEPTION_CONTINUE_SEARCH
    }
}

/// Install the process-wide Vectored Exception Handler once.
pub fn install_veh() -> bool {
    if VEH_HANDLE.load(Ordering::Acquire) != 0 {
        return true;
    }
    let handle = unsafe { AddVectoredExceptionHandler(1, Some(veh_handler)) };
    if handle.is_null() {
        return false;
    }
    if VEH_HANDLE
        .compare_exchange(0, handle as usize, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        unsafe {
            RemoveVectoredExceptionHandler(handle);
        }
    }
    true
}

/// Remove the previously installed Vectored Exception Handler, if present.
pub fn remove_veh() {
    let handle = VEH_HANDLE.swap(0, Ordering::AcqRel) as *mut c_void;
    if !handle.is_null() {
        unsafe {
            RemoveVectoredExceptionHandler(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_ffi_catches_panic_and_returns_default() {
        let ok = guard_ffi("ok_case", -1, || 42);
        assert_eq!(ok, 42);

        let recovered = guard_ffi("panic_case", -1, || -> i32 {
            panic!("synthetic panic inside FFI boundary");
        });
        assert_eq!(recovered, -1);
    }
}
