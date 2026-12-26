//! Dynamic resolver for `GameAssembly.dll` IL2CPP C exports.

use crate::types::*;
use core::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

pub type FnIl2CppInit = unsafe extern "C" fn(domain_name: *const c_char) -> c_int;
pub type FnIl2CppShutdown = unsafe extern "C" fn();
pub type FnIl2CppDomainGet = unsafe extern "C" fn() -> *mut Il2CppDomain;
pub type FnIl2CppDomainGetAssemblies = unsafe extern "C" fn(
    domain: *const Il2CppDomain,
    size: *mut usize,
) -> *const *const Il2CppAssembly;
pub type FnIl2CppAssemblyGetImage =
    unsafe extern "C" fn(assembly: *const Il2CppAssembly) -> *const Il2CppImage;
pub type FnIl2CppImageGetName = unsafe extern "C" fn(image: *const Il2CppImage) -> *const c_char;
pub type FnIl2CppClassFromName = unsafe extern "C" fn(
    image: *const Il2CppImage,
    namespaze: *const c_char,
    name: *const c_char,
) -> *mut Il2CppClass;
pub type FnIl2CppClassGetName = unsafe extern "C" fn(klass: *const Il2CppClass) -> *const c_char;
pub type FnIl2CppClassGetNamespace =
    unsafe extern "C" fn(klass: *const Il2CppClass) -> *const c_char;
pub type FnIl2CppClassGetType =
    unsafe extern "C" fn(klass: *const Il2CppClass) -> *const Il2CppType;
pub type FnIl2CppTypeGetObject =
    unsafe extern "C" fn(ty: *const Il2CppType) -> *mut Il2CppReflectionType;
pub type FnIl2CppClassGetMethodFromName = unsafe extern "C" fn(
    klass: *mut Il2CppClass,
    name: *const c_char,
    args_count: c_int,
) -> *const MethodInfo;
pub type FnIl2CppClassGetMethods =
    unsafe extern "C" fn(klass: *mut Il2CppClass, iter: *mut *mut c_void) -> *const MethodInfo;
pub type FnIl2CppResolveIcall = unsafe extern "C" fn(name: *const c_char) -> *const c_void;
pub type FnIl2CppClassGetFieldFromName =
    unsafe extern "C" fn(klass: *mut Il2CppClass, name: *const c_char) -> *mut FieldInfo;
pub type FnIl2CppFieldGetOffset = unsafe extern "C" fn(field: *const FieldInfo) -> usize;
pub type FnIl2CppFieldStaticGetValue =
    unsafe extern "C" fn(field: *const FieldInfo, value: *mut c_void);
pub type FnIl2CppFieldStaticSetValue =
    unsafe extern "C" fn(field: *const FieldInfo, value: *mut c_void);
pub type FnIl2CppObjectNew = unsafe extern "C" fn(klass: *const Il2CppClass) -> *mut Il2CppObject;
pub type FnIl2CppObjectGetClass =
    unsafe extern "C" fn(obj: *const Il2CppObject) -> *mut Il2CppClass;
pub type FnIl2CppRuntimeInvoke = unsafe extern "C" fn(
    method: *const MethodInfo,
    obj: *mut c_void,
    params: *mut *mut c_void,
    exc: *mut *mut Il2CppException,
) -> *mut Il2CppObject;
pub type FnIl2CppStringNew = unsafe extern "C" fn(str_utf8: *const c_char) -> *mut Il2CppString;
pub type FnIl2CppStringNewUtf16 =
    unsafe extern "C" fn(text: *const u16, len: i32) -> *mut Il2CppString;
pub type FnIl2CppStringChars = unsafe extern "C" fn(str_obj: *const Il2CppString) -> *const u16;
pub type FnIl2CppStringLength = unsafe extern "C" fn(str_obj: *const Il2CppString) -> i32;
pub type FnIl2CppThreadAttach =
    unsafe extern "C" fn(domain: *mut Il2CppDomain) -> *mut Il2CppThread;
pub type FnIl2CppThreadDetach = unsafe extern "C" fn(thread: *mut Il2CppThread);
pub type FnIl2CppGcHandleNew = unsafe extern "C" fn(obj: *mut Il2CppObject, pinned: bool) -> u32;
pub type FnIl2CppGcHandleGetTarget = unsafe extern "C" fn(gchandle: u32) -> *mut Il2CppObject;
pub type FnIl2CppGcHandleFree = unsafe extern "C" fn(gchandle: u32);
pub type FnIl2CppGcWbarrierSetField = unsafe extern "C" fn(
    obj: *mut Il2CppObject,
    target_address: *mut *mut c_void,
    value: *mut c_void,
);
pub type FnIl2CppArrayNew =
    unsafe extern "C" fn(element_type_info: *mut Il2CppClass, length: usize) -> *mut Il2CppObject;
pub type FnIl2CppArrayLength = unsafe extern "C" fn(array: *const Il2CppObject) -> u32;

/// Resolved `GameAssembly.dll` base address and IL2CPP C API table.
#[derive(Copy, Clone)]
pub struct Il2CppApi {
    pub module_base: usize,
    pub il2cpp_init: FnIl2CppInit,
    pub il2cpp_shutdown: FnIl2CppShutdown,
    pub il2cpp_domain_get: FnIl2CppDomainGet,
    pub il2cpp_domain_get_assemblies: FnIl2CppDomainGetAssemblies,
    pub il2cpp_assembly_get_image: FnIl2CppAssemblyGetImage,
    pub il2cpp_image_get_name: FnIl2CppImageGetName,
    pub il2cpp_class_from_name: FnIl2CppClassFromName,
    pub il2cpp_class_get_name: FnIl2CppClassGetName,
    pub il2cpp_class_get_namespace: FnIl2CppClassGetNamespace,
    pub il2cpp_class_get_type: FnIl2CppClassGetType,
    pub il2cpp_type_get_object: FnIl2CppTypeGetObject,
    pub il2cpp_class_get_method_from_name: FnIl2CppClassGetMethodFromName,
    pub il2cpp_class_get_methods: FnIl2CppClassGetMethods,
    pub il2cpp_resolve_icall: FnIl2CppResolveIcall,
    pub il2cpp_class_get_field_from_name: FnIl2CppClassGetFieldFromName,
    pub il2cpp_field_get_offset: FnIl2CppFieldGetOffset,
    pub il2cpp_field_static_get_value: FnIl2CppFieldStaticGetValue,
    pub il2cpp_field_static_set_value: FnIl2CppFieldStaticSetValue,
    pub il2cpp_object_new: FnIl2CppObjectNew,
    pub il2cpp_object_get_class: FnIl2CppObjectGetClass,
    pub il2cpp_runtime_invoke: FnIl2CppRuntimeInvoke,
    pub il2cpp_string_new: FnIl2CppStringNew,
    pub il2cpp_string_new_utf16: FnIl2CppStringNewUtf16,
    pub il2cpp_string_chars: FnIl2CppStringChars,
    pub il2cpp_string_length: FnIl2CppStringLength,
    pub il2cpp_thread_attach: FnIl2CppThreadAttach,
    pub il2cpp_thread_detach: FnIl2CppThreadDetach,
    pub il2cpp_gchandle_new: FnIl2CppGcHandleNew,
    pub il2cpp_gchandle_get_target: FnIl2CppGcHandleGetTarget,
    pub il2cpp_gchandle_free: FnIl2CppGcHandleFree,
    pub il2cpp_gc_wbarrier_set_field: FnIl2CppGcWbarrierSetField,
    pub il2cpp_array_new: FnIl2CppArrayNew,
    pub il2cpp_array_length: FnIl2CppArrayLength,
}

unsafe impl Send for Il2CppApi {}
unsafe impl Sync for Il2CppApi {}

static GLOBAL_API: OnceLock<Il2CppApi> = OnceLock::new();

unsafe fn resolve_export<T>(module: HMODULE, name_nul: &'static [u8]) -> Result<T, String> {
    unsafe {
        let proc = GetProcAddress(module, name_nul.as_ptr());
        match proc {
            Some(f) => Ok(core::mem::transmute_copy(&f)),
            None => {
                let name = core::str::from_utf8(&name_nul[..name_nul.len().saturating_sub(1)])
                    .unwrap_or("<invalid>");
                Err(format!("missing GameAssembly.dll export: {name}"))
            }
        }
    }
}

impl Il2CppApi {
    /// Resolve all required IL2CPP exports from the loaded `GameAssembly.dll` module.
    ///
    /// # Safety
    /// `module` must be a valid loaded `GameAssembly.dll` handle.
    pub unsafe fn load(module: HMODULE) -> Result<Self, String> {
        unsafe {
            if module.is_null() {
                return Err("GameAssembly.dll module handle is null".to_string());
            }
            Ok(Self {
                module_base: module as usize,
                il2cpp_init: resolve_export(module, b"il2cpp_init\0")?,
                il2cpp_shutdown: resolve_export(module, b"il2cpp_shutdown\0")?,
                il2cpp_domain_get: resolve_export(module, b"il2cpp_domain_get\0")?,
                il2cpp_domain_get_assemblies: resolve_export(
                    module,
                    b"il2cpp_domain_get_assemblies\0",
                )?,
                il2cpp_assembly_get_image: resolve_export(module, b"il2cpp_assembly_get_image\0")?,
                il2cpp_image_get_name: resolve_export(module, b"il2cpp_image_get_name\0")?,
                il2cpp_class_from_name: resolve_export(module, b"il2cpp_class_from_name\0")?,
                il2cpp_class_get_name: resolve_export(module, b"il2cpp_class_get_name\0")?,
                il2cpp_class_get_namespace: resolve_export(
                    module,
                    b"il2cpp_class_get_namespace\0",
                )?,
                il2cpp_class_get_type: resolve_export(module, b"il2cpp_class_get_type\0")?,
                il2cpp_type_get_object: resolve_export(module, b"il2cpp_type_get_object\0")?,
                il2cpp_class_get_method_from_name: resolve_export(
                    module,
                    b"il2cpp_class_get_method_from_name\0",
                )?,
                il2cpp_class_get_methods: resolve_export(module, b"il2cpp_class_get_methods\0")?,
                il2cpp_resolve_icall: resolve_export(module, b"il2cpp_resolve_icall\0")?,
                il2cpp_class_get_field_from_name: resolve_export(
                    module,
                    b"il2cpp_class_get_field_from_name\0",
                )?,
                il2cpp_field_get_offset: resolve_export(module, b"il2cpp_field_get_offset\0")?,
                il2cpp_field_static_get_value: resolve_export(
                    module,
                    b"il2cpp_field_static_get_value\0",
                )?,
                il2cpp_field_static_set_value: resolve_export(
                    module,
                    b"il2cpp_field_static_set_value\0",
                )?,
                il2cpp_object_new: resolve_export(module, b"il2cpp_object_new\0")?,
                il2cpp_object_get_class: resolve_export(module, b"il2cpp_object_get_class\0")?,
                il2cpp_runtime_invoke: resolve_export(module, b"il2cpp_runtime_invoke\0")?,
                il2cpp_string_new: resolve_export(module, b"il2cpp_string_new\0")?,
                il2cpp_string_new_utf16: resolve_export(module, b"il2cpp_string_new_utf16\0")?,
                il2cpp_string_chars: resolve_export(module, b"il2cpp_string_chars\0")?,
                il2cpp_string_length: resolve_export(module, b"il2cpp_string_length\0")?,
                il2cpp_thread_attach: resolve_export(module, b"il2cpp_thread_attach\0")?,
                il2cpp_thread_detach: resolve_export(module, b"il2cpp_thread_detach\0")?,
                il2cpp_gchandle_new: resolve_export(module, b"il2cpp_gchandle_new\0")?,
                il2cpp_gchandle_get_target: resolve_export(
                    module,
                    b"il2cpp_gchandle_get_target\0",
                )?,
                il2cpp_gchandle_free: resolve_export(module, b"il2cpp_gchandle_free\0")?,
                il2cpp_gc_wbarrier_set_field: resolve_export(
                    module,
                    b"il2cpp_gc_wbarrier_set_field\0",
                )?,
                il2cpp_array_new: resolve_export(module, b"il2cpp_array_new\0")?,
                il2cpp_array_length: resolve_export(module, b"il2cpp_array_length\0")?,
            })
        }
    }

    /// Initialize global `Il2CppApi` singleton once.
    ///
    /// # Safety
    /// `module` must be a valid `GameAssembly.dll` handle.
    pub unsafe fn init_global(module: HMODULE) -> Result<&'static Self, String> {
        unsafe {
            if let Some(existing) = GLOBAL_API.get() {
                return Ok(existing);
            }
            let loaded = Self::load(module)?;
            let _ = GLOBAL_API.set(loaded);
            Ok(GLOBAL_API.get().expect("GLOBAL_API initialized"))
        }
    }

    /// Return the initialized global API table, if available.
    pub fn get() -> Option<&'static Self> {
        GLOBAL_API.get()
    }

    /// Compute runtime address for a `GameAssembly.dll` RVA.
    #[inline]
    pub fn rva_ptr(&self, rva: usize) -> *mut c_void {
        (self.module_base + rva) as *mut c_void
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn load_rejects_null_module_handle() {
        let res = unsafe { Il2CppApi::load(core::ptr::null_mut()) };
        assert!(res.is_err());
    }

    #[test]
    fn api_table_includes_class_get_methods_and_resolve_icall_fields() {
        assert!(size_of::<Il2CppApi>() >= 34 * size_of::<usize>());
        assert_ne!(
            offset_of!(Il2CppApi, il2cpp_class_get_methods),
            offset_of!(Il2CppApi, il2cpp_resolve_icall)
        );
        assert_ne!(
            offset_of!(Il2CppApi, il2cpp_class_get_methods),
            offset_of!(Il2CppApi, il2cpp_class_get_method_from_name)
        );
    }
}
