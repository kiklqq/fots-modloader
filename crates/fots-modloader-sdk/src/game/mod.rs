//! Safe main-thread game API isolating Unity and `Proto.*` IL2CPP internals behind
//! [`MainThread`] and opaque lifetime-bound handles.
//!
//! Mods using this module never touch raw pointers or `fots_modloader_il2cpp` and can compile with
//! `#![deny(unsafe_code)]`.

pub mod perf;
pub mod proto;
pub mod unity;

pub use fots_modloader_il2cpp::{Quaternion, Vector3};

use crate::generated::rvas;
use crate::il2cpp::{Il2CppArray, Il2CppType};
use crate::unity::{is_unity_object_alive, resources_find_objects_of_type_all};
use core::ffi::c_void;
use core::marker::PhantomData;
use fots_modloader_il2cpp::{Il2CppApi, Il2CppObject, Il2CppReflectionType, MethodInfo};
use std::sync::OnceLock;

/// Zero-sized, unconstructible proof token (`!Send + !Sync`) guaranteeing execution on the
/// Unity main thread after `il2cpp_init`.
///
/// Only handed out by the SDK inside main-thread `Plugin` callbacks and
/// `PluginContext::enqueue_main_thread` closures.
pub struct MainThread {
    _not_send_sync: PhantomData<*mut ()>,
}

type FnSetBgLoadingPriority = unsafe extern "C" fn(priority: i32);
static BG_LOADING_PRIORITY_ICALL: OnceLock<Option<FnSetBgLoadingPriority>> = OnceLock::new();

impl MainThread {
    /// Internal constructor used exclusively by SDK main-thread entrypoints and unit tests.
    #[inline]
    pub(crate) const fn new_unchecked() -> Self {
        Self {
            _not_send_sync: PhantomData,
        }
    }

    /// Return the live `Proto.GameManager` singleton, if initialized.
    pub fn game_manager(&self) -> Option<proto::GameManager<'_>> {
        let gm = unsafe { crate::unity::get_game_manager_instance()? };
        Some(unsafe { proto::GameManager::from_raw(gm.as_ptr(), self) })
    }

    /// Find all live scene objects of Unity type `T` (`UnityEngine.Object.FindObjectsOfType`).
    pub fn find_objects<T: unity::UnityType>(&self, include_inactive: bool) -> Vec<T::Handle<'_>> {
        let Some(api) = Il2CppApi::get() else {
            return Vec::new();
        };
        let Ok(ty_obj) = (unsafe { Il2CppType::of_meta(T::META) }) else {
            return Vec::new();
        };
        type FnFindObjectsOfType = unsafe extern "C" fn(
            *mut Il2CppReflectionType,
            bool,
            *const MethodInfo,
        ) -> *mut Il2CppObject;
        let arr_ptr = unsafe {
            let func: FnFindObjectsOfType = core::mem::transmute(
                api.rva_ptr(rvas::unity_engine::object::FIND_OBJECTS_OF_TYPE_A2.rva),
            );
            func(ty_obj, include_inactive, core::ptr::null())
        };
        let Some(arr) = (unsafe { Il2CppArray::<*mut Il2CppObject>::from_raw(arr_ptr) }) else {
            return Vec::new();
        };
        unsafe { arr.as_slice() }
            .iter()
            .copied()
            .filter(|&ptr| unsafe { is_unity_object_alive(ptr) })
            .map(|ptr| unsafe { T::from_raw_handle(ptr, self) })
            .collect()
    }

    /// Find all loaded Unity assets and scene objects of type `T`
    /// (`UnityEngine.Resources.FindObjectsOfTypeAll`).
    pub fn find_all_resources<T: unity::UnityType>(&self) -> Vec<T::Handle<'_>> {
        let Ok(raws) = (unsafe { resources_find_objects_of_type_all(T::META) }) else {
            return Vec::new();
        };
        raws.into_iter()
            .map(|ptr| unsafe { T::from_raw_handle(ptr, self) })
            .collect()
    }

    /// Read `UnityEngine.Time.timeScale` (`1.0` fallback if IL2CPP is unavailable).
    pub fn time_scale(&self) -> f32 {
        let Some(api) = Il2CppApi::get() else {
            return 1.0;
        };
        type FnGetTimeScale = unsafe extern "C" fn(*const MethodInfo) -> f32;
        unsafe {
            let func: FnGetTimeScale =
                core::mem::transmute(api.rva_ptr(rvas::unity_engine::time::GET_TIME_SCALE.rva));
            func(core::ptr::null())
        }
    }

    /// Set `UnityEngine.Time.timeScale` (clamped to `>= 0.0`, ignored for non-finite inputs).
    pub fn set_time_scale(&self, scale: f32) {
        if !scale.is_finite() {
            return;
        }
        let Some(api) = Il2CppApi::get() else {
            return;
        };
        type FnSetTimeScale = unsafe extern "C" fn(f32, *const MethodInfo);
        unsafe {
            let func: FnSetTimeScale =
                core::mem::transmute(api.rva_ptr(rvas::unity_engine::time::SET_TIME_SCALE.rva));
            func(scale.max(0.0), core::ptr::null());
        }
    }

    /// Toggle `UnityEngine.Application.backgroundLoadingPriority` between
    /// `ThreadPriority::High` (`4`) and `ThreadPriority::Normal` (`2`).
    ///
    /// Returns `true` if the Unity icall was resolved and invoked.
    pub fn set_high_background_loading_priority(&self, high: bool) -> bool {
        let Some(api) = Il2CppApi::get() else {
            return false;
        };
        let icall = *BG_LOADING_PRIORITY_ICALL.get_or_init(|| unsafe {
            let ptr = (api.il2cpp_resolve_icall)(
                c"UnityEngine.Application::set_backgroundLoadingPriority".as_ptr(),
            );
            (!ptr.is_null())
                .then(|| core::mem::transmute::<*const c_void, FnSetBgLoadingPriority>(ptr))
        });
        let Some(set_fn) = icall else {
            return false;
        };
        let priority = if high { 4 } else { 2 };
        unsafe { set_fn(priority) };
        true
    }

    /// Resolve `UnityEngine.Camera.main`, if a live main camera exists.
    pub fn main_camera(&self) -> Option<unity::Camera<'_>> {
        let api = Il2CppApi::get()?;
        type FnCameraGetMain = unsafe extern "C" fn(*const MethodInfo) -> *mut Il2CppObject;
        let cam = unsafe {
            let func: FnCameraGetMain =
                core::mem::transmute(api.rva_ptr(rvas::unity_engine::camera::GET_MAIN.rva));
            func(core::ptr::null())
        };
        if unsafe { is_unity_object_alive(cam) } {
            Some(unsafe { unity::Camera::from_raw(cam, self) })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::proto::{Character, GameManager};
    use crate::game::unity::WeakObject;

    #[test]
    fn main_thread_queries_and_weak_object_handle_offline_and_dead_ptrs_safely() {
        let game = MainThread::new_unchecked();
        assert!(game.game_manager().is_none());
        assert!(game.main_camera().is_none());
        assert!(game.find_objects::<Character<'_>>(true).is_empty());
        assert!(game.find_all_resources::<proto::Item<'_>>().is_empty());
        assert_eq!(game.time_scale(), 1.0);
        game.set_time_scale(1.0);
        game.set_time_scale(f32::NAN);
        assert!(!game.set_high_background_loading_priority(true));

        let null_weak: WeakObject<GameManager<'static>> =
            WeakObject::from_raw(core::ptr::null_mut());
        assert!(null_weak.is_null());
        assert!(null_weak.resolve(&game).is_none());

        // Synthetic dead Unity object (`m_CachedPtr == 0`).
        let mut fake = [0usize; 4];
        let dead_weak: WeakObject<GameManager<'static>> =
            WeakObject::from_raw(fake.as_mut_ptr().cast());
        assert!(!dead_weak.is_null());
        assert!(dead_weak.resolve(&game).is_none());
    }
}
