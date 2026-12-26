//! Ergonomic wrappers for IL2CPP runtime strings, collections, GC handles, threads, and types.

mod collections;
pub mod invoke;
#[cfg(test)]
mod tests;

pub use collections::{DictEntry, Il2CppArray, Il2CppDict, Il2CppList, read_object_collection};
pub use invoke::{
    CachedMethod, CachedRvaMethod, IntoInvokeArg, InvokeArg, format_il2cpp_exception,
    invoke_dynamic_instance, invoke_dynamic_static, invoke_raw, unbox_value,
};

use crate::generated::TypeMeta;
use core::ffi::{CStr, c_void};
use core::marker::PhantomData;
use core::slice;
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppClass, Il2CppObject, Il2CppReflectionType, Il2CppString as RawIl2CppString,
    Il2CppThread,
};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{OnceLock, RwLock};

type ClassCacheKey = (&'static str, &'static str, &'static str);

static CLASS_CACHE: OnceLock<RwLock<HashMap<ClassCacheKey, usize>>> = OnceLock::new();

fn api() -> Result<&'static Il2CppApi, String> {
    Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())
}

/// Implemented by Rust wrapper types corresponding to a managed IL2CPP class.
pub trait Il2CppClassRef {
    const META: TypeMeta;
}

/// Resolve and cache the runtime `*mut Il2CppClass` for `meta`.
///
/// # Safety
/// Must be called after `il2cpp_init` has completed on an IL2CPP-attached thread.
pub unsafe fn resolve_class(meta: TypeMeta) -> Result<*mut Il2CppClass, String> {
    unsafe {
        let key = (meta.assembly, meta.namespace, meta.name);
        let cache = CLASS_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
        if let Some(&cached) = cache.read().unwrap_or_else(|e| e.into_inner()).get(&key)
            && cached != 0
        {
            return Ok(cached as *mut Il2CppClass);
        }

        let api = api()?;
        let domain = (api.il2cpp_domain_get)();
        if domain.is_null() {
            return Err("il2cpp_domain_get returned null".to_string());
        }

        let mut count: usize = 0;
        let assemblies = (api.il2cpp_domain_get_assemblies)(domain, &mut count);
        if assemblies.is_null() || count == 0 {
            return Err("il2cpp_domain_get_assemblies returned empty".to_string());
        }

        let ns_c = CString::new(meta.namespace)
            .map_err(|_| format!("interior NUL in namespace {:?}", meta.namespace))?;
        let name_c = CString::new(meta.name)
            .map_err(|_| format!("interior NUL in type name {:?}", meta.name))?;

        let target_stem = meta.assembly.strip_suffix(".dll").unwrap_or(meta.assembly);
        let slice_asms = slice::from_raw_parts(assemblies, count);

        for &asm in slice_asms {
            if asm.is_null() {
                continue;
            }
            let img = (api.il2cpp_assembly_get_image)(asm);
            if img.is_null() {
                continue;
            }
            let raw_img_name = (api.il2cpp_image_get_name)(img);
            if raw_img_name.is_null() {
                continue;
            }
            let img_name = CStr::from_ptr(raw_img_name).to_string_lossy();
            let img_stem = img_name.strip_suffix(".dll").unwrap_or(&img_name);
            if !img_name.eq_ignore_ascii_case(meta.assembly)
                && !img_stem.eq_ignore_ascii_case(target_stem)
            {
                continue;
            }

            let klass = (api.il2cpp_class_from_name)(img, ns_c.as_ptr(), name_c.as_ptr());
            if !klass.is_null() {
                cache
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, klass as usize);
                return Ok(klass);
            }
        }

        Err(format!(
            "failed to resolve IL2CPP class {}.{} in {}",
            meta.namespace, meta.name, meta.assembly
        ))
    }
}

/// Helper for obtaining managed `System.Type` (`*mut Il2CppReflectionType`) objects.
pub struct Il2CppType;

impl Il2CppType {
    /// Obtain the managed `System.Type` object for `T` (`il2cpp_type_get_object(il2cpp_class_get_type(klass))`).
    ///
    /// # Safety
    /// Must be called after `il2cpp_init` on an IL2CPP-attached thread.
    pub unsafe fn of<T: Il2CppClassRef>() -> Result<*mut Il2CppReflectionType, String> {
        unsafe { Self::of_meta(T::META) }
    }

    /// Obtain the managed `System.Type` object for `meta`.
    ///
    /// # Safety
    /// Must be called after `il2cpp_init` on an IL2CPP-attached thread.
    pub unsafe fn of_meta(meta: TypeMeta) -> Result<*mut Il2CppReflectionType, String> {
        unsafe {
            let api = api()?;
            let klass = resolve_class(meta)?;
            let ty = (api.il2cpp_class_get_type)(klass);
            if ty.is_null() {
                return Err(format!(
                    "il2cpp_class_get_type returned null for {}.{}",
                    meta.namespace, meta.name
                ));
            }
            let obj = (api.il2cpp_type_get_object)(ty);
            if obj.is_null() {
                return Err(format!(
                    "il2cpp_type_get_object returned null for {}.{}",
                    meta.namespace, meta.name
                ));
            }
            Ok(obj)
        }
    }
}

/// Wrapper around a managed `System.String` pointer.
#[derive(Debug, Copy, Clone)]
pub struct Il2CppString {
    ptr: *mut RawIl2CppString,
}

impl Il2CppString {
    /// Wrap a non-null raw `*mut fots_modloader_il2cpp::Il2CppString`.
    ///
    /// # Safety
    /// `ptr` must be null or point to a live managed `System.String`.
    pub unsafe fn from_raw(ptr: *mut RawIl2CppString) -> Option<Self> {
        (!ptr.is_null()).then_some(Self { ptr })
    }

    #[inline]
    pub fn as_ptr(&self) -> *mut RawIl2CppString {
        self.ptr
    }

    /// Allocate a new managed `System.String` from a Rust `&str` using `il2cpp_string_new_utf16`.
    ///
    /// # Safety
    /// Must be called after `il2cpp_init` on an IL2CPP-attached thread.
    pub unsafe fn new(text: &str) -> Result<Self, String> {
        unsafe {
            let api = api()?;
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let len =
                i32::try_from(utf16.len()).map_err(|_| "string exceeds i32 length".to_string())?;
            let ptr = (api.il2cpp_string_new_utf16)(utf16.as_ptr(), len);
            if ptr.is_null() {
                return Err("il2cpp_string_new_utf16 returned null".to_string());
            }
            Ok(Self { ptr })
        }
    }

    /// Decode this managed `System.String` into a Rust `String`.
    ///
    /// # Safety
    /// The underlying managed string must still be alive.
    pub unsafe fn to_rust_string(&self) -> String {
        unsafe {
            if self.ptr.is_null() {
                return String::new();
            }
            if let Ok(api) = api() {
                let len = (api.il2cpp_string_length)(self.ptr);
                if len <= 0 {
                    return String::new();
                }
                let chars = (api.il2cpp_string_chars)(self.ptr);
                if chars.is_null() {
                    return String::new();
                }
                return String::from_utf16_lossy(slice::from_raw_parts(chars, len as usize));
            }
            // Fallback direct layout read when called in offline unit tests without Il2CppApi.
            let len = (*self.ptr).length;
            if len <= 0 {
                return String::new();
            }
            let chars = &(*self.ptr).first_char as *const u16;
            String::from_utf16_lossy(slice::from_raw_parts(chars, len as usize))
        }
    }
}

/// RAII GC handle keeping a managed object alive across GC cycles (`il2cpp_gchandle_new`/`free`).
pub struct GcHandle<T = Il2CppObject> {
    handle: u32,
    _marker: PhantomData<T>,
}

unsafe impl<T> Send for GcHandle<T> {}
unsafe impl<T> Sync for GcHandle<T> {}

impl<T> GcHandle<T> {
    /// Allocate a GC handle for `obj`. Set `pinned = false` unless pinning memory address is required.
    ///
    /// # Safety
    /// `obj` must be a valid managed object pointer on an IL2CPP-attached thread.
    pub unsafe fn new(obj: *mut Il2CppObject, pinned: bool) -> Result<Self, String> {
        unsafe {
            if obj.is_null() {
                return Err("cannot create GcHandle for null object".to_string());
            }
            let api = api()?;
            let handle = (api.il2cpp_gchandle_new)(obj, pinned);
            if handle == 0 {
                return Err("il2cpp_gchandle_new returned 0".to_string());
            }
            Ok(Self {
                handle,
                _marker: PhantomData,
            })
        }
    }

    /// Retrieve the current managed object target pointer.
    ///
    /// # Safety
    /// Must be called while the IL2CPP runtime is alive.
    pub unsafe fn target(&self) -> *mut T {
        unsafe {
            match Il2CppApi::get() {
                Some(api) if self.handle != 0 => {
                    (api.il2cpp_gchandle_get_target)(self.handle) as *mut T
                }
                _ => core::ptr::null_mut(),
            }
        }
    }

    #[inline]
    pub fn raw_handle(&self) -> u32 {
        self.handle
    }
}

impl<T> Drop for GcHandle<T> {
    fn drop(&mut self) {
        if self.handle != 0 {
            if let Some(api) = Il2CppApi::get() {
                unsafe {
                    (api.il2cpp_gchandle_free)(self.handle);
                }
            }
            self.handle = 0;
        }
    }
}

/// Write a managed reference field using IL2CPP's GC write barrier (`il2cpp_gc_wbarrier_set_field`).
///
/// # Safety
/// `obj` must be a live managed object, `field_offset` must point to a reference-typed field inside `obj`,
/// and `value` must be null or a valid managed object compatible with the field type.
pub unsafe fn write_ref_field(
    obj: *mut Il2CppObject,
    field_offset: usize,
    value: *mut Il2CppObject,
) -> Result<(), String> {
    unsafe {
        if obj.is_null() {
            return Err("write_ref_field target object is null".to_string());
        }
        let api = api()?;
        let target_addr = (obj as *mut u8).add(field_offset) as *mut *mut c_void;
        (api.il2cpp_gc_wbarrier_set_field)(obj, target_addr, value as *mut c_void);
        Ok(())
    }
}

/// Read a `Copy` field (primitive, value struct, or pointer) at byte `offset` from a managed object.
///
/// # Safety
/// `obj` must be valid and `offset` must refer to an initialized field of type `T`.
#[inline]
pub unsafe fn read_field<T: Copy>(obj: *const Il2CppObject, offset: usize) -> T {
    unsafe {
        let ptr = (obj as *const u8).add(offset) as *const T;
        ptr.read_unaligned()
    }
}

/// Read a managed reference pointer at byte `offset` from `obj`, returning null when `obj` is null.
///
/// # Safety
/// When non-null, `obj` must point to a valid managed object with a reference field at `offset`.
#[inline]
pub unsafe fn read_ptr(obj: *const Il2CppObject, offset: usize) -> *mut Il2CppObject {
    unsafe {
        if obj.is_null() {
            return core::ptr::null_mut();
        }
        read_field::<*mut Il2CppObject>(obj, offset)
    }
}

/// Decode a nullable raw `*mut fots_modloader_il2cpp::Il2CppString` into a Rust `String`.
///
/// # Safety
/// When non-null, `raw` must point to a live managed `System.String`.
#[inline]
pub unsafe fn read_il2cpp_string(raw: *mut RawIl2CppString) -> Option<String> {
    unsafe { Il2CppString::from_raw(raw).map(|s| s.to_rust_string()) }
}

/// Allocate a managed `System.String` from a Rust `&str` via `il2cpp_string_new_utf16`.
///
/// # Safety
/// Must be called after `il2cpp_init` on an IL2CPP-attached thread.
#[inline]
pub unsafe fn create_il2cpp_string(text: &str) -> Result<*mut RawIl2CppString, String> {
    unsafe { Il2CppString::new(text).map(|s| s.as_ptr()) }
}

/// Read a managed `System.String` reference field at byte `offset` on `obj`, returning `Some`
/// only when the decoded string is non-empty after trimming whitespace.
///
/// # Safety
/// When non-null, `obj` must point to a valid managed object with a `System.String` field at `offset`.
#[inline]
pub unsafe fn read_string_field(obj: *const Il2CppObject, offset: usize) -> Option<String> {
    unsafe {
        if obj.is_null() {
            return None;
        }
        let raw: *mut RawIl2CppString = read_field(obj, offset);
        read_il2cpp_string(raw)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

/// Write a non-reference `Copy` value field at byte `offset` into a managed object.
///
/// For reference fields, always use [`write_ref_field`] instead.
///
/// # Safety
/// `obj` must be valid and `offset` must refer to a non-reference field of type `T`.
#[inline]
pub unsafe fn write_value_field<T: Copy>(obj: *mut Il2CppObject, offset: usize, value: T) {
    unsafe {
        let ptr = (obj as *mut u8).add(offset) as *mut T;
        ptr.write_unaligned(value);
    }
}

/// RAII guard attaching a non-Unity Rust worker thread to the IL2CPP domain (`il2cpp_thread_attach`/`detach`).
pub struct ThreadAttachGuard {
    thread: *mut Il2CppThread,
}

impl ThreadAttachGuard {
    /// Attach the current OS thread to the active IL2CPP domain.
    ///
    /// # Safety
    /// Must only be called after `il2cpp_init` and before `il2cpp_shutdown`.
    pub unsafe fn attach() -> Result<Self, String> {
        unsafe {
            let api = api()?;
            let domain = (api.il2cpp_domain_get)();
            if domain.is_null() {
                return Err("il2cpp_domain_get returned null".to_string());
            }
            let thread = (api.il2cpp_thread_attach)(domain);
            if thread.is_null() {
                return Err("il2cpp_thread_attach returned null".to_string());
            }
            Ok(Self { thread })
        }
    }

    #[inline]
    pub fn raw(&self) -> *mut Il2CppThread {
        self.thread
    }
}

impl Drop for ThreadAttachGuard {
    fn drop(&mut self) {
        if !self.thread.is_null() {
            if let Some(api) = Il2CppApi::get() {
                unsafe {
                    (api.il2cpp_thread_detach)(self.thread);
                }
            }
            self.thread = core::ptr::null_mut();
        }
    }
}
