//! Ergonomic Unity and Flight of the Swallow (`Proto.*`) wrappers over generated RVAs and offsets.
//!
//! # Main-Thread & Liveness Discipline
//! Every Unity/IL2CPP helper in this module MUST be called on the Unity main thread after
//! `il2cpp_init` and validates [`is_unity_object_alive`] (`!ptr.is_null() && m_CachedPtr != 0`)
//! before dereferencing or invoking managed methods.

mod ops;
#[cfg(test)]
mod tests;

pub use ops::{
    TYPE_UNITY_RESOURCES, UNITY_OBJECT_CACHED_PTR_OFFSET, create_il2cpp_string,
    get_component_by_meta, get_component_game_object, get_component_in_children_by_meta,
    get_component_transform, get_components_in_children, get_game_manager_instance,
    get_game_object_scene_handle, get_transform_forward, get_transform_parent,
    get_transform_position, get_transform_rotation, is_item_character, is_unity_object_alive,
    read_il2cpp_object_class_name, read_il2cpp_string, read_local_character, read_persistent_guid,
    read_repository, read_unity_object_name, read_world_ready_flags,
    resources_find_objects_of_type_all, resources_find_objects_of_type_all_raw,
    set_behaviour_enabled, set_game_object_active, set_transform_position, set_transform_rotation,
};

use crate::generated::{TypeMeta, offsets, rvas, types};
use crate::il2cpp::{Il2CppArray, Il2CppClassRef, Il2CppType, read_field};
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppObject, Il2CppReflectionType, MethodInfo, Quaternion, Vector3,
};

fn api() -> Result<&'static Il2CppApi, String> {
    Il2CppApi::get().ok_or_else(|| "Il2CppApi not initialized".to_string())
}

/// Wrapper for `UnityEngine.Object`.
#[derive(Debug, Copy, Clone)]
pub struct Object(pub *mut Il2CppObject);

impl Il2CppClassRef for Object {
    const META: TypeMeta = types::unity_engine::OBJECT;
}

impl Object {
    /// Call `UnityEngine.Object.FindObjectsOfType(Type, bool)` (`0x2B24CE0`).
    ///
    /// # Safety
    /// Must be called on the Unity main thread after `il2cpp_init`.
    pub unsafe fn find_objects_of_type<T: Il2CppClassRef>(
        include_inactive: bool,
    ) -> Result<Il2CppArray<*mut Il2CppObject>, String> {
        unsafe {
            let api = api()?;
            let ty_obj = Il2CppType::of::<T>()?;
            type FnFindObjectsOfType = unsafe extern "C" fn(
                *mut Il2CppReflectionType,
                bool,
                *const MethodInfo,
            ) -> *mut Il2CppObject;
            let func: FnFindObjectsOfType = core::mem::transmute(
                api.rva_ptr(rvas::unity_engine::object::FIND_OBJECTS_OF_TYPE_A2.rva),
            );
            let arr_ptr = func(ty_obj, include_inactive, core::ptr::null());
            Il2CppArray::from_raw(arr_ptr)
                .ok_or_else(|| "Object::FindObjectsOfType returned null".to_string())
        }
    }

    /// Read `UnityEngine.Object.get_name()` (`0x2B25BE0`) via `il2cpp_runtime_invoke`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn name(obj: *mut Il2CppObject) -> Option<String> {
        unsafe { read_unity_object_name(obj) }
    }
}

/// Wrapper for `UnityEngine.GameObject`.
#[derive(Debug, Copy, Clone)]
pub struct GameObject(pub *mut Il2CppObject);

impl Il2CppClassRef for GameObject {
    const META: TypeMeta = types::unity_engine::GAME_OBJECT;
}

impl GameObject {
    /// Call `UnityEngine.GameObject.GetComponent(Type)` (`0x2B21420`).
    ///
    /// # Safety
    /// `go` must be a valid `UnityEngine.GameObject` pointer and called on the Unity main thread.
    pub unsafe fn get_component<T: Il2CppClassRef>(
        go: *mut Il2CppObject,
    ) -> Result<Option<*mut Il2CppObject>, String> {
        unsafe {
            if !is_unity_object_alive(go) {
                return Err(
                    "GameObject::get_component called with null/dead GameObject".to_string()
                );
            }
            let api = api()?;
            let ty_obj = Il2CppType::of::<T>()?;
            type FnGetComponent = unsafe extern "C" fn(
                *mut Il2CppObject,
                *mut Il2CppReflectionType,
                *const MethodInfo,
            ) -> *mut Il2CppObject;
            let func: FnGetComponent = core::mem::transmute(
                api.rva_ptr(rvas::unity_engine::game_object::GET_COMPONENT_A2.rva),
            );
            let comp = func(go, ty_obj, core::ptr::null());
            Ok(is_unity_object_alive(comp).then_some(comp))
        }
    }

    /// Call `UnityEngine.GameObject::GetComponent(Type)` using a dynamic [`TypeMeta`].
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn get_component_meta(
        go: *mut Il2CppObject,
        meta: TypeMeta,
    ) -> Option<*mut Il2CppObject> {
        unsafe { get_component_by_meta(go, meta) }
    }

    /// Call `UnityEngine.GameObject::GetComponentInChildren(Type, bool)` using a [`TypeMeta`].
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn get_component_in_children_meta(
        go: *mut Il2CppObject,
        meta: TypeMeta,
        include_inactive: bool,
    ) -> Option<*mut Il2CppObject> {
        unsafe { get_component_in_children_by_meta(go, meta, include_inactive) }
    }

    /// Call `UnityEngine.GameObject::GetComponentsInternal(...)` recursively for children.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn get_components_in_children(
        go: *mut Il2CppObject,
        meta: TypeMeta,
        include_inactive: bool,
    ) -> Vec<*mut Il2CppObject> {
        unsafe { get_components_in_children(go, meta, include_inactive) }
    }

    /// Call `UnityEngine.GameObject::SetActive(bool)` (`0x2B21770`) via `il2cpp_runtime_invoke`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn set_active(go: *mut Il2CppObject, active: bool) -> Result<(), String> {
        unsafe { set_game_object_active(go, active) }
    }

    /// Call `UnityEngine.GameObject::get_scene()` (`0x2B21D40`) and return `Scene.m_Handle`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn scene_handle(go: *mut Il2CppObject) -> i32 {
        unsafe { get_game_object_scene_handle(go) }
    }
}

/// Wrapper for `UnityEngine.Component`.
#[derive(Debug, Copy, Clone)]
pub struct Component(pub *mut Il2CppObject);

impl Il2CppClassRef for Component {
    const META: TypeMeta = types::unity_engine::COMPONENT;
}

impl Component {
    /// Call `UnityEngine.Component::get_gameObject()` (`0x2B1EA60`).
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn game_object(component: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
        unsafe { get_component_game_object(component) }
    }

    /// Call `UnityEngine.Component::get_transform()` (`0x2B1EB10`).
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn transform(component: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
        unsafe { get_component_transform(component) }
    }
}

/// Wrapper for `UnityEngine.Transform`.
#[derive(Debug, Copy, Clone)]
pub struct Transform(pub *mut Il2CppObject);

impl Il2CppClassRef for Transform {
    const META: TypeMeta = types::unity_engine::TRANSFORM;
}

impl Transform {
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn position(tf: *mut Il2CppObject) -> Option<Vector3> {
        unsafe { get_transform_position(tf) }
    }

    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn set_position(tf: *mut Il2CppObject, pos: Vector3) -> Result<(), String> {
        unsafe { set_transform_position(tf, pos) }
    }

    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn rotation(tf: *mut Il2CppObject) -> Option<Quaternion> {
        unsafe { get_transform_rotation(tf) }
    }

    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn set_rotation(tf: *mut Il2CppObject, rot: Quaternion) -> Result<(), String> {
        unsafe { set_transform_rotation(tf, rot) }
    }

    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn forward(tf: *mut Il2CppObject) -> Option<Vector3> {
        unsafe { get_transform_forward(tf) }
    }

    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn parent(tf: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
        unsafe { get_transform_parent(tf) }
    }
}

/// Wrapper for `UnityEngine.Behaviour`.
#[derive(Debug, Copy, Clone)]
pub struct Behaviour(pub *mut Il2CppObject);

impl Il2CppClassRef for Behaviour {
    const META: TypeMeta = types::unity_engine::BEHAVIOUR;
}

impl Behaviour {
    /// Call `UnityEngine.Behaviour::set_enabled(bool)` (`0x2B1E330`) via `il2cpp_runtime_invoke`.
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn set_enabled(behaviour: *mut Il2CppObject, enabled: bool) -> Result<(), String> {
        unsafe { set_behaviour_enabled(behaviour, enabled) }
    }
}

/// Wrapper for `UnityEngine.Resources`.
pub struct Resources;

impl Resources {
    /// Invoke `UnityEngine.Resources::FindObjectsOfTypeAll(Type)` for a [`TypeMeta`].
    ///
    /// # Safety
    /// Unity main thread only.
    #[inline]
    pub unsafe fn find_objects_of_type_all(
        meta: TypeMeta,
    ) -> Result<Vec<*mut Il2CppObject>, String> {
        unsafe { resources_find_objects_of_type_all(meta) }
    }
}

/// Wrapper for `Proto.Character`.
#[derive(Debug, Copy, Clone)]
pub struct ProtoCharacter(pub *mut Il2CppObject);

impl Il2CppClassRef for ProtoCharacter {
    const META: TypeMeta = types::proto::CHARACTER;
}

/// Wrapper for `Proto.PlayerManager`.
#[derive(Debug, Copy, Clone)]
pub struct PlayerManager(pub *mut Il2CppObject);

impl Il2CppClassRef for PlayerManager {
    const META: TypeMeta = types::proto::PLAYER_MANAGER;
}

impl PlayerManager {
    #[inline]
    pub fn as_ptr(&self) -> *mut Il2CppObject {
        self.0
    }

    /// Read `Proto.PlayerManager.debugMode` (`+0x4ED`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.PlayerManager`.
    #[inline]
    pub unsafe fn debug_mode(&self) -> bool {
        unsafe {
            let raw: u8 = read_field(self.0, offsets::proto::player_manager::instance::DEBUG_MODE);
            raw != 0
        }
    }
}

/// Wrapper for `Proto.GameManager`.
#[derive(Debug, Copy, Clone)]
pub struct GameManager(pub *mut Il2CppObject);

impl Il2CppClassRef for GameManager {
    const META: TypeMeta = types::proto::GAME_MANAGER;
}

impl GameManager {
    #[inline]
    pub fn as_ptr(&self) -> *mut Il2CppObject {
        self.0
    }

    /// Call `Proto.GameManager.get_Instance()` (`0x849990`).
    ///
    /// # Safety
    /// Must be called after `il2cpp_init` on the Unity main thread.
    pub unsafe fn instance() -> Result<Option<Self>, String> {
        unsafe {
            let api = api()?;
            type FnGetInstance = unsafe extern "C" fn(*const MethodInfo) -> *mut Il2CppObject;
            let func: FnGetInstance =
                core::mem::transmute(api.rva_ptr(rvas::proto::game_manager::GET_INSTANCE.rva));
            let ptr = func(core::ptr::null());
            Ok(if ptr.is_null() { None } else { Some(Self(ptr)) })
        }
    }

    /// Call `Proto.GameManager.IsDebugMode()` (`0x83E7A0`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn is_debug_mode(&self) -> Result<bool, String> {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return Err("GameManager::is_debug_mode called on null/dead pointer".to_string());
            }
            let api = api()?;
            type FnIsDebugMode = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> bool;
            let func: FnIsDebugMode =
                core::mem::transmute(api.rva_ptr(rvas::proto::game_manager::IS_DEBUG_MODE.rva));
            Ok(func(self.0, core::ptr::null()))
        }
    }

    /// Call `Proto.GameManager.get_Down()` (`0x849970`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn get_down(&self) -> Result<Vector3, String> {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return Err("GameManager::get_down called on null/dead pointer".to_string());
            }
            let api = api()?;
            type FnGetDown = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> Vector3;
            let func: FnGetDown =
                core::mem::transmute(api.rva_ptr(rvas::proto::game_manager::GET_DOWN.rva));
            Ok(func(self.0, core::ptr::null()))
        }
    }

    /// Read `Proto.GameManager.localPlayer` (`+0x370`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn local_player(&self) -> Option<PlayerManager> {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return None;
            }
            let ptr: *mut Il2CppObject =
                read_field(self.0, offsets::proto::game_manager::instance::LOCAL_PLAYER);
            is_unity_object_alive(ptr).then_some(PlayerManager(ptr))
        }
    }

    /// Read `Proto.GameManager.localPlayer -> character` (`+0x318`), returning a live `Proto.Character`.
    ///
    /// # Safety
    /// Unity main thread only.
    pub unsafe fn local_character(&self) -> Option<*mut Il2CppObject> {
        unsafe {
            let pm = self.local_player()?;
            let ch: *mut Il2CppObject = read_field(
                pm.as_ptr(),
                offsets::proto::player_manager::instance::CHARACTER_BACKING,
            );
            is_unity_object_alive(ch).then_some(ch)
        }
    }

    /// Read `Proto.GameManager.isPlaying` (`+0x311`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn is_playing(&self) -> bool {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return false;
            }
            read_field::<u8>(self.0, offsets::proto::game_manager::instance::IS_PLAYING) != 0
        }
    }

    /// Read `Proto.GameManager.loadingScenes` (`+0x488`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn is_loading_scenes(&self) -> bool {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return false;
            }
            read_field::<u8>(
                self.0,
                offsets::proto::game_manager::instance::LOADING_SCENES,
            ) != 0
        }
    }

    /// Read `Proto.GameManager.repository` (`+0x318`).
    ///
    /// # Safety
    /// `self.0` must point to a live `Proto.GameManager`.
    pub unsafe fn repository(&self) -> Option<*mut Il2CppObject> {
        unsafe {
            if !is_unity_object_alive(self.0) {
                return None;
            }
            let repo: *mut Il2CppObject =
                read_field(self.0, offsets::proto::game_manager::instance::REPOSITORY);
            is_unity_object_alive(repo).then_some(repo)
        }
    }
}
