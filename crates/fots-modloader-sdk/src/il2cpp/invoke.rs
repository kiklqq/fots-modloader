//! Shared IL2CPP `il2cpp_runtime_invoke` caching, RVA overload disambiguation, exception
//! formatting, unboxing, and ergonomic argument packing.
//!
//! Invoking managed Unity/Proto methods through `il2cpp_runtime_invoke` traps C# exceptions into
//! `*mut Il2CppException` instead of allowing C++ SEH to unwind across Rust FFI boundaries.

use crate::generated::TypeMeta;
use crate::il2cpp::{Il2CppString, read_field, resolve_class};
use crate::unity::is_unity_object_alive;
use core::ffi::{CStr, c_char, c_void};
use core::marker::PhantomData;
use core::mem::size_of;
use core::ops::Deref;
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppException, Il2CppObject, Il2CppReflectionType,
    Il2CppString as RawIl2CppString, MethodInfo, Quaternion, Vector3,
};
use std::sync::atomic::{AtomicPtr, Ordering};

/// Explicit argument wrapper distinguishing IL2CPP reference pointers (`InvokeArg::obj`)
/// from stack-addressed value types (`InvokeArg::val`) for `il2cpp_runtime_invoke`.
#[derive(Copy, Clone)]
pub struct InvokeArg<'a> {
    ptr: *mut c_void,
    _borrow: PhantomData<&'a mut ()>,
}

impl<'a> InvokeArg<'a> {
    /// Pass a managed reference pointer (`*mut Il2CppObject`, `*mut Il2CppString`, array, or null).
    /// IL2CPP expects `params[i]` to hold the object pointer directly.
    #[inline]
    pub fn obj<T>(ptr: *mut T) -> Self {
        Self {
            ptr: ptr.cast::<c_void>(),
            _borrow: PhantomData,
        }
    }

    /// Pass a null managed reference (`params[i] = null`).
    #[inline]
    pub fn null() -> Self {
        Self {
            ptr: core::ptr::null_mut(),
            _borrow: PhantomData,
        }
    }

    /// Pass a managed value type (`bool`, `i32`, `f32`, `Vector3`, `Quaternion`, `Guid`, etc.).
    /// IL2CPP expects `params[i]` to point to the value on the stack.
    #[inline]
    pub fn val<T>(value: &'a mut T) -> Self {
        Self {
            ptr: (value as *mut T).cast::<c_void>(),
            _borrow: PhantomData,
        }
    }

    #[inline]
    pub fn as_param_ptr(self) -> *mut c_void {
        self.ptr
    }
}

/// Conversion into a single `void*` element of `il2cpp_runtime_invoke`'s `void** params` array.
///
/// Reference pointers (`*mut Il2CppObject`, `*mut Il2CppString`, `*mut Il2CppReflectionType`,
/// `Il2CppString`) pass the pointer directly; `&mut T` value types pass the address of `T`.
pub trait IntoInvokeArg {
    fn into_invoke_param(self) -> *mut c_void;
}

impl IntoInvokeArg for InvokeArg<'_> {
    #[inline]
    fn into_invoke_param(self) -> *mut c_void {
        self.ptr
    }
}

impl IntoInvokeArg for *mut Il2CppObject {
    #[inline]
    fn into_invoke_param(self) -> *mut c_void {
        self.cast::<c_void>()
    }
}

impl IntoInvokeArg for *mut RawIl2CppString {
    #[inline]
    fn into_invoke_param(self) -> *mut c_void {
        self.cast::<c_void>()
    }
}

impl IntoInvokeArg for *mut Il2CppReflectionType {
    #[inline]
    fn into_invoke_param(self) -> *mut c_void {
        self.cast::<c_void>()
    }
}

impl IntoInvokeArg for Il2CppString {
    #[inline]
    fn into_invoke_param(self) -> *mut c_void {
        self.as_ptr().cast::<c_void>()
    }
}

macro_rules! impl_val_invoke_arg {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IntoInvokeArg for &mut $ty {
                #[inline]
                fn into_invoke_param(self) -> *mut c_void {
                    (self as *mut $ty).cast::<c_void>()
                }
            }
        )*
    };
}

impl_val_invoke_arg!(
    bool, u8, i8, u16, i16, u32, i32, u64, i64, f32, f64, Vector3, Quaternion, [u8; 16],
);

/// Pack heterogeneous IL2CPP arguments into a stack `[ *mut c_void; N ]` array suitable for
/// `invoke_instance` / `invoke_static` / `invoke_raw`.
///
/// Example:
/// ```ignore
/// let mut active = true;
/// let mut args = fots_modloader_sdk::il2cpp_args![&mut active];
/// METHOD_SET_ACTIVE.invoke_instance(go, &mut args)?;
/// ```
#[macro_export]
macro_rules! il2cpp_args {
    () => {
        [core::ptr::null_mut::<core::ffi::c_void>(); 0]
    };
    ($($arg:expr),+ $(,)?) => {
        [$($crate::il2cpp::invoke::IntoInvokeArg::into_invoke_param($arg)),+]
    };
}

/// Format a managed `*mut Il2CppException` into `"ExceptionType: message"` without unwinding.
///
/// # Safety
/// `exc` must be null or point to a live managed `System.Exception` object.
pub unsafe fn format_il2cpp_exception(api: &Il2CppApi, exc: *mut Il2CppException) -> String {
    unsafe {
        if exc.is_null() {
            return "UnknownException".to_string();
        }
        let exc_cls = (api.il2cpp_object_get_class)(exc as *const Il2CppObject);
        let cls_name = if !exc_cls.is_null() {
            let raw = (api.il2cpp_class_get_name)(exc_cls);
            if !raw.is_null() {
                CStr::from_ptr(raw).to_string_lossy().into_owned()
            } else {
                "Exception".to_string()
            }
        } else {
            "Exception".to_string()
        };

        let mut msg_text = String::new();
        if !exc_cls.is_null() {
            let field = (api.il2cpp_class_get_field_from_name)(exc_cls, c"_message".as_ptr());
            if !field.is_null() {
                let off = (api.il2cpp_field_get_offset)(field);
                if off >= size_of::<Il2CppObject>() {
                    let s_ptr: *mut RawIl2CppString = read_field(exc as *const Il2CppObject, off);
                    if let Some(s) = Il2CppString::from_raw(s_ptr) {
                        msg_text = s.to_rust_string();
                    }
                }
            }
        }

        if msg_text.is_empty() {
            cls_name
        } else {
            format!("{cls_name}: {msg_text}")
        }
    }
}

/// Unbox a value-type `T` from a boxed `*mut Il2CppObject` returned by `il2cpp_runtime_invoke`.
///
/// # Safety
/// When non-null, `boxed` must be a valid boxed IL2CPP value object of layout `T` (payload starts
/// at `+size_of::<Il2CppObject>()` = `+0x10` on x64).
#[inline]
pub unsafe fn unbox_value<T: Copy>(boxed: *mut Il2CppObject) -> Option<T> {
    unsafe {
        if boxed.is_null() {
            return None;
        }
        let ptr = (boxed as *const u8).add(size_of::<Il2CppObject>()) as *const T;
        Some(ptr.read_unaligned())
    }
}

/// Invoke a resolved `*const MethodInfo` via `il2cpp_runtime_invoke`, trapping managed exceptions.
///
/// # Safety
/// Must be called on an IL2CPP-attached thread (Unity main thread for Unity APIs) with `method`,
/// `obj`, and `params` matching the managed signature.
pub unsafe fn invoke_raw(
    api: &Il2CppApi,
    method: *const MethodInfo,
    obj: *mut c_void,
    params: &mut [*mut c_void],
    label: &str,
) -> Result<*mut Il2CppObject, String> {
    unsafe {
        if method.is_null() {
            return Err(format!("{label}: null MethodInfo"));
        }
        let params_ptr = if params.is_empty() {
            core::ptr::null_mut()
        } else {
            params.as_mut_ptr()
        };
        let mut exc: *mut Il2CppException = core::ptr::null_mut();
        let ret = (api.il2cpp_runtime_invoke)(method, obj, params_ptr, &mut exc);
        if !exc.is_null() {
            let detail = format_il2cpp_exception(api, exc);
            return Err(format!("{label}: managed exception caught: {detail}"));
        }
        Ok(ret)
    }
}

/// Dynamically look up and invoke an instance method on `instance`'s runtime IL2CPP class.
///
/// Validates [`is_unity_object_alive`] before touching `instance`.
///
/// # Safety
/// Must be called on the Unity main thread with `params` matching the target method's signature.
pub unsafe fn invoke_dynamic_instance(
    instance: *mut Il2CppObject,
    method_name_nul: &[u8],
    args_count: i32,
    params: &mut [*mut c_void],
    label: &str,
) -> Result<*mut Il2CppObject, String> {
    unsafe {
        if !is_unity_object_alive(instance) {
            return Err(format!("{label}: skipped on null/destroyed Unity object"));
        }
        let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
        let klass = (api.il2cpp_object_get_class)(instance as *const Il2CppObject);
        if klass.is_null() {
            return Err(format!("{label}: il2cpp_object_get_class returned null"));
        }
        let method = (api.il2cpp_class_get_method_from_name)(
            klass,
            method_name_nul.as_ptr() as *const c_char,
            args_count,
        );
        if method.is_null() {
            return Err(format!(
                "{label}: method lookup returned null (args={args_count})"
            ));
        }
        invoke_raw(api, method, instance as *mut c_void, params, label)
    }
}

/// Dynamically look up and invoke a static method on the class described by `meta`.
///
/// # Safety
/// Must be called on the Unity main thread with `params` matching the target method's signature.
pub unsafe fn invoke_dynamic_static(
    meta: TypeMeta,
    method_name_nul: &[u8],
    args_count: i32,
    params: &mut [*mut c_void],
    label: &str,
) -> Result<*mut Il2CppObject, String> {
    unsafe {
        let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
        let klass =
            resolve_class(meta).map_err(|e| format!("{label}: class lookup failed: {e}"))?;
        let method = (api.il2cpp_class_get_method_from_name)(
            klass,
            method_name_nul.as_ptr() as *const c_char,
            args_count,
        );
        if method.is_null() {
            return Err(format!(
                "{label}: static method lookup returned null (args={args_count})"
            ));
        }
        invoke_raw(api, method, core::ptr::null_mut(), params, label)
    }
}

/// Lazily resolved and cached IL2CPP `MethodInfo` invoked strictly via `il2cpp_runtime_invoke`.
///
/// Supports both plain `(class, name, arity)` resolution (`CachedMethod::new`) and exact-RVA
/// overload disambiguation (`CachedMethod::with_expected_rva`, using `il2cpp_class_get_methods`
/// to match `MethodInfo.methodPointer == module_base + expected_rva`).
pub struct CachedMethod {
    pub class_meta: TypeMeta,
    pub method_name: &'static [u8],
    pub args_count: i32,
    pub expected_rva: usize,
    pub label: &'static str,
    cached: AtomicPtr<MethodInfo>,
}

impl CachedMethod {
    /// Define a cached method resolved by `(class_meta, method_name, args_count)`.
    pub const fn new(
        class_meta: TypeMeta,
        method_name: &'static [u8],
        args_count: i32,
        label: &'static str,
    ) -> Self {
        Self {
            class_meta,
            method_name,
            args_count,
            expected_rva: 0,
            label,
            cached: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// Define a cached method disambiguated by exact `expected_rva` (safe for same-name,
    /// same-arity overloads like `Persistent::SetGuid(Guid)` vs `SetGuid(string)`).
    pub const fn with_expected_rva(
        class_meta: TypeMeta,
        method_name: &'static [u8],
        args_count: i32,
        expected_rva: usize,
        label: &'static str,
    ) -> Self {
        Self {
            class_meta,
            method_name,
            args_count,
            expected_rva,
            label,
            cached: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// Resolve and cache the `MethodInfo*` once.
    ///
    /// # Safety
    /// Must be called after `il2cpp_init` on an IL2CPP-attached thread.
    pub unsafe fn resolve(&self, api: &Il2CppApi) -> Result<*const MethodInfo, String> {
        unsafe {
            let ptr = self.cached.load(Ordering::Acquire);
            if !ptr.is_null() {
                return Ok(ptr as *const MethodInfo);
            }
            let klass = resolve_class(self.class_meta)
                .map_err(|e| format!("{}: class lookup failed: {e}", self.label))?;

            if self.expected_rva != 0 {
                let expected_ptr = api.rva_ptr(self.expected_rva) as usize;
                let mut iter: *mut c_void = core::ptr::null_mut();
                loop {
                    let m = (api.il2cpp_class_get_methods)(klass, &mut iter);
                    if m.is_null() {
                        break;
                    }
                    if *(m as *const usize) == expected_ptr {
                        self.cached.store(m as *mut MethodInfo, Ordering::Release);
                        return Ok(m);
                    }
                }
                let m = (api.il2cpp_class_get_method_from_name)(
                    klass,
                    self.method_name.as_ptr() as *const c_char,
                    self.args_count,
                );
                if m.is_null() {
                    return Err(format!(
                        "{}: il2cpp_class_get_method_from_name(args={}) returned null",
                        self.label, self.args_count
                    ));
                }
                let got_ptr = *(m as *const usize);
                if got_ptr != expected_ptr {
                    return Err(format!(
                        "{}: overload mismatch (got 0x{got_ptr:X}, expected 0x{expected_ptr:X})",
                        self.label
                    ));
                }
                self.cached.store(m as *mut MethodInfo, Ordering::Release);
                return Ok(m);
            }

            let method = (api.il2cpp_class_get_method_from_name)(
                klass,
                self.method_name.as_ptr() as *const c_char,
                self.args_count,
            );
            if method.is_null() {
                return Err(format!(
                    "{}: il2cpp_class_get_method_from_name(args={}) returned null",
                    self.label, self.args_count
                ));
            }
            self.cached
                .store(method as *mut MethodInfo, Ordering::Release);
            Ok(method)
        }
    }

    /// Invoke this instance method on a live `UnityEngine.Object` (validates `m_CachedPtr != 0`).
    ///
    /// # Safety
    /// Unity main thread only; `params` must match the managed signature.
    pub unsafe fn invoke_instance(
        &self,
        instance: *mut Il2CppObject,
        params: &mut [*mut c_void],
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            if !is_unity_object_alive(instance) {
                return Err(format!(
                    "{}: skipped on null/destroyed Unity object",
                    self.label
                ));
            }
            let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
            let method = self.resolve(api)?;
            invoke_raw(api, method, instance as *mut c_void, params, self.label)
        }
    }

    /// Invoke this instance method on a non-`UnityEngine.Object` managed object (only checks non-null,
    /// NOT `m_CachedPtr` at `+0x10`).
    ///
    /// # Safety
    /// `instance` must point to a live managed object matching `self.class_meta`.
    pub unsafe fn invoke_managed_instance(
        &self,
        instance: *mut Il2CppObject,
        params: &mut [*mut c_void],
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            if instance.is_null() {
                return Err(format!("{}: skipped on null managed object", self.label));
            }
            let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
            let method = self.resolve(api)?;
            invoke_raw(api, method, instance as *mut c_void, params, self.label)
        }
    }

    /// Invoke this static method (`obj = null`).
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs; `params` must match the managed signature.
    pub unsafe fn invoke_static(
        &self,
        params: &mut [*mut c_void],
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
            let method = self.resolve(api)?;
            invoke_raw(api, method, core::ptr::null_mut(), params, self.label)
        }
    }

    /// Invoke this static method only if its resolved `MethodInfo.methodPointer` matches `expected_rva`.
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs; `params` must match the managed signature.
    pub unsafe fn invoke_static_verified_rva(
        &self,
        expected_rva: usize,
        params: &mut [*mut c_void],
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let api = Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())?;
            let method = self.resolve(api)?;
            let method_ptr = *(method as *const usize);
            let expected_ptr = api.rva_ptr(expected_rva) as usize;
            if method_ptr != expected_ptr {
                return Err(format!(
                    "{}: resolved overload mismatch (got 0x{method_ptr:X}, expected 0x{expected_ptr:X})",
                    self.label
                ));
            }
            invoke_raw(api, method, core::ptr::null_mut(), params, self.label)
        }
    }

    /// Invoke this instance method on a live `UnityEngine.Object` and unbox the `T` return value.
    ///
    /// # Safety
    /// Return type of the managed method must be a value type with layout `T`.
    pub unsafe fn invoke_unbox<T: Copy>(
        &self,
        instance: *mut Il2CppObject,
        params: &mut [*mut c_void],
    ) -> Result<T, String> {
        unsafe {
            let boxed = self.invoke_instance(instance, params)?;
            unbox_value::<T>(boxed)
                .ok_or_else(|| format!("{}: returned null boxed value", self.label))
        }
    }

    /// Invoke this static method and unbox the `T` return value.
    ///
    /// # Safety
    /// Return type of the managed method must be a value type with layout `T`.
    pub unsafe fn invoke_static_unbox<T: Copy>(
        &self,
        params: &mut [*mut c_void],
    ) -> Result<T, String> {
        unsafe {
            let boxed = self.invoke_static(params)?;
            unbox_value::<T>(boxed)
                .ok_or_else(|| format!("{}: returned null boxed value", self.label))
        }
    }

    // --- Ergonomic typed call helpers (eliminate manual `[*mut c_void; N]` packing) ---

    /// Call a 0-argument instance method on a live `UnityEngine.Object`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn call0(&self, instance: *mut Il2CppObject) -> Result<*mut Il2CppObject, String> {
        unsafe { self.invoke_instance(instance, &mut []) }
    }

    /// Call a 1-argument instance method on a live `UnityEngine.Object`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn call1<A1: IntoInvokeArg>(
        &self,
        instance: *mut Il2CppObject,
        a1: A1,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [a1.into_invoke_param()];
            self.invoke_instance(instance, &mut params)
        }
    }

    /// Call a 2-argument instance method on a live `UnityEngine.Object`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn call2<A1: IntoInvokeArg, A2: IntoInvokeArg>(
        &self,
        instance: *mut Il2CppObject,
        a1: A1,
        a2: A2,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [a1.into_invoke_param(), a2.into_invoke_param()];
            self.invoke_instance(instance, &mut params)
        }
    }

    /// Call a 3-argument instance method on a live `UnityEngine.Object`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn call3<A1: IntoInvokeArg, A2: IntoInvokeArg, A3: IntoInvokeArg>(
        &self,
        instance: *mut Il2CppObject,
        a1: A1,
        a2: A2,
        a3: A3,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [
                a1.into_invoke_param(),
                a2.into_invoke_param(),
                a3.into_invoke_param(),
            ];
            self.invoke_instance(instance, &mut params)
        }
    }

    /// Call a 4-argument instance method on a live `UnityEngine.Object`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn call4<
        A1: IntoInvokeArg,
        A2: IntoInvokeArg,
        A3: IntoInvokeArg,
        A4: IntoInvokeArg,
    >(
        &self,
        instance: *mut Il2CppObject,
        a1: A1,
        a2: A2,
        a3: A3,
        a4: A4,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [
                a1.into_invoke_param(),
                a2.into_invoke_param(),
                a3.into_invoke_param(),
                a4.into_invoke_param(),
            ];
            self.invoke_instance(instance, &mut params)
        }
    }

    /// Call a 0-argument instance method and unbox its value-type return value `T`.
    ///
    /// # Safety
    /// Unity main thread only; return type must match layout `T`.
    #[inline]
    pub unsafe fn call0_unbox<T: Copy>(&self, instance: *mut Il2CppObject) -> Result<T, String> {
        unsafe { self.invoke_unbox(instance, &mut []) }
    }

    /// Call a 1-argument instance method and unbox its value-type return value `T`.
    ///
    /// # Safety
    /// Unity main thread only; return type must match layout `T`.
    #[inline]
    pub unsafe fn call1_unbox<T: Copy, A1: IntoInvokeArg>(
        &self,
        instance: *mut Il2CppObject,
        a1: A1,
    ) -> Result<T, String> {
        unsafe {
            let mut params = [a1.into_invoke_param()];
            self.invoke_unbox(instance, &mut params)
        }
    }

    /// Call a 0-argument static method.
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs.
    #[inline]
    pub unsafe fn call_static0(&self) -> Result<*mut Il2CppObject, String> {
        unsafe { self.invoke_static(&mut []) }
    }

    /// Call a 1-argument static method.
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs.
    #[inline]
    pub unsafe fn call_static1<A1: IntoInvokeArg>(
        &self,
        a1: A1,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [a1.into_invoke_param()];
            self.invoke_static(&mut params)
        }
    }

    /// Call a 2-argument static method.
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs.
    #[inline]
    pub unsafe fn call_static2<A1: IntoInvokeArg, A2: IntoInvokeArg>(
        &self,
        a1: A1,
        a2: A2,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [a1.into_invoke_param(), a2.into_invoke_param()];
            self.invoke_static(&mut params)
        }
    }

    /// Call a 3-argument static method.
    ///
    /// # Safety
    /// Unity main thread only for Unity APIs.
    #[inline]
    pub unsafe fn call_static3<A1: IntoInvokeArg, A2: IntoInvokeArg, A3: IntoInvokeArg>(
        &self,
        a1: A1,
        a2: A2,
        a3: A3,
    ) -> Result<*mut Il2CppObject, String> {
        unsafe {
            let mut params = [
                a1.into_invoke_param(),
                a2.into_invoke_param(),
                a3.into_invoke_param(),
            ];
            self.invoke_static(&mut params)
        }
    }
}

/// Thin newtype over [`CachedMethod`] whose constructor requires an exact verified `expected_rva`
/// (drop-in replacement for per-crate `CachedRvaMethod` definitions).
pub struct CachedRvaMethod(pub CachedMethod);

impl CachedRvaMethod {
    pub const fn new(
        class_meta: TypeMeta,
        method_name: &'static [u8],
        args_count: i32,
        expected_rva: usize,
        label: &'static str,
    ) -> Self {
        Self(CachedMethod::with_expected_rva(
            class_meta,
            method_name,
            args_count,
            expected_rva,
            label,
        ))
    }
}

impl Deref for CachedRvaMethod {
    type Target = CachedMethod;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
