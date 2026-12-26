//! Shared Unity & `Proto.*` main-thread runtime wrappers.
//!
//! Every helper here enforces [`is_unity_object_alive`] before dereferencing native pointers or
//! invoking IL2CPP methods, and uses [`CachedMethod`] / `il2cpp_runtime_invoke` for operations
//! that may throw managed exceptions.

use crate::generated::{TypeMeta, offsets, rvas, types};
use crate::il2cpp::invoke::{CachedMethod, CachedRvaMethod};
use crate::il2cpp::{Il2CppArray, Il2CppType, read_field};
use crate::unity::GameManager;
use core::ffi::CStr;
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppObject, Il2CppReflectionType, Il2CppString as RawIl2CppString, MethodInfo,
    Quaternion, Vector3,
};

pub use crate::il2cpp::{create_il2cpp_string, read_il2cpp_string};

/// Byte offset of `UnityEngine.Object.m_CachedPtr` (`+0x10` on x64 IL2CPP).
pub const UNITY_OBJECT_CACHED_PTR_OFFSET: usize =
    offsets::unity_engine::object::instance::M_CACHED_PTR;

/// `UnityEngine.Resources` metadata for `FindObjectsOfTypeAll(Type)`.
pub const TYPE_UNITY_RESOURCES: TypeMeta = TypeMeta {
    assembly: "UnityEngine.CoreModule.dll",
    namespace: "UnityEngine",
    name: "Resources",
    typedef_index: 0,
};

/// `UnityEngine.GameObject::get_scene()` (`0x2B21D40`, non-ICF).
const RVA_GAME_OBJECT_GET_SCENE: usize = 0x2B21D40;
/// `Proto.Persistent::get_Guid()` (`0x8942A0`, non-ICF).
const RVA_PERSISTENT_GET_GUID: usize = 0x8942A0;

static METHOD_OBJECT_GET_NAME: CachedMethod = CachedMethod::new(
    types::unity_engine::OBJECT,
    b"get_name\0",
    0,
    "UnityEngine.Object::get_name",
);
static METHOD_COMPONENT_GET_GAME_OBJECT: CachedMethod = CachedMethod::new(
    types::unity_engine::COMPONENT,
    b"get_gameObject\0",
    0,
    "UnityEngine.Component::get_gameObject",
);
static METHOD_COMPONENT_GET_TRANSFORM: CachedMethod = CachedMethod::new(
    types::unity_engine::COMPONENT,
    b"get_transform\0",
    0,
    "UnityEngine.Component::get_transform",
);
static METHOD_GAME_OBJECT_SET_ACTIVE: CachedMethod = CachedMethod::new(
    types::unity_engine::GAME_OBJECT,
    b"SetActive\0",
    1,
    "UnityEngine.GameObject::SetActive",
);
static METHOD_BEHAVIOUR_SET_ENABLED: CachedMethod = CachedMethod::new(
    types::unity_engine::BEHAVIOUR,
    b"set_enabled\0",
    1,
    "UnityEngine.Behaviour::set_enabled",
);
static METHOD_TRANSFORM_GET_PARENT: CachedMethod = CachedMethod::new(
    types::unity_engine::TRANSFORM,
    b"get_parent\0",
    0,
    "UnityEngine.Transform::get_parent",
);
static METHOD_TRANSFORM_SET_POSITION: CachedMethod = CachedMethod::new(
    types::unity_engine::TRANSFORM,
    b"set_position\0",
    1,
    "UnityEngine.Transform::set_position",
);
static METHOD_TRANSFORM_SET_ROTATION: CachedMethod = CachedMethod::new(
    types::unity_engine::TRANSFORM,
    b"set_rotation\0",
    1,
    "UnityEngine.Transform::set_rotation",
);
static METHOD_RESOURCES_FIND_OBJECTS_OF_TYPE_ALL: CachedMethod = CachedMethod::new(
    TYPE_UNITY_RESOURCES,
    b"FindObjectsOfTypeAll\0",
    1,
    "UnityEngine.Resources::FindObjectsOfTypeAll",
);
static METHOD_PERSISTENT_GET_GUID: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::PERSISTENT,
    b"get_Guid\0",
    0,
    RVA_PERSISTENT_GET_GUID,
    "Proto.Persistent::get_Guid",
);
static METHOD_ITEM_IS_CHARACTER: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"IsCharacter\0",
    0,
    rvas::proto::item::IS_CHARACTER.rva,
    "Proto.Item::IsCharacter",
);

/// Canonical Unity liveness check: returns `true` iff `obj` is non-null and its native C++
/// `UnityEngine.Object.m_CachedPtr` (`+0x10`) is non-zero.
///
/// # Safety
/// `obj` must be null or point to a managed `UnityEngine.Object` subclass.
#[inline]
pub unsafe fn is_unity_object_alive(obj: *const Il2CppObject) -> bool {
    unsafe {
        if obj.is_null() {
            return false;
        }
        let cached: usize = read_field(obj, UNITY_OBJECT_CACHED_PTR_OFFSET);
        cached != 0
    }
}

/// Read the runtime IL2CPP class name of `obj` (e.g. `"Character"`, `"ItemRestraint"`).
///
/// # Safety
/// `obj` must be null or point to a valid managed object on an IL2CPP-attached thread.
pub unsafe fn read_il2cpp_object_class_name(obj: *const Il2CppObject) -> Option<String> {
    unsafe {
        if obj.is_null() {
            return None;
        }
        let api = Il2CppApi::get()?;
        let klass = (api.il2cpp_object_get_class)(obj);
        if klass.is_null() {
            return None;
        }
        let raw = (api.il2cpp_class_get_name)(klass);
        if raw.is_null() {
            return None;
        }
        Some(CStr::from_ptr(raw).to_string_lossy().into_owned())
    }
}

/// Read `UnityEngine.Object.get_name()` (`0x2B25BE0`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn read_unity_object_name(obj: *mut Il2CppObject) -> Option<String> {
    unsafe {
        if !is_unity_object_alive(obj) {
            return None;
        }
        let raw = METHOD_OBJECT_GET_NAME.call0(obj).ok()?;
        read_il2cpp_string(raw as *mut RawIl2CppString)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

/// Call `UnityEngine.Component::get_gameObject()` (`0x2B1EA60`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_component_game_object(component: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(component) {
            return None;
        }
        let go = METHOD_COMPONENT_GET_GAME_OBJECT.call0(component).ok()?;
        is_unity_object_alive(go).then_some(go)
    }
}

/// Call `UnityEngine.Component::get_transform()` (`0x2B1EB10`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_component_transform(component: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(component) {
            return None;
        }
        let tf = METHOD_COMPONENT_GET_TRANSFORM.call0(component).ok()?;
        is_unity_object_alive(tf).then_some(tf)
    }
}

/// Call `UnityEngine.Transform::get_parent()` (`0x2B32EA0`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_transform_parent(transform: *mut Il2CppObject) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(transform) {
            return None;
        }
        let parent = METHOD_TRANSFORM_GET_PARENT.call0(transform).ok()?;
        is_unity_object_alive(parent).then_some(parent)
    }
}

/// Call `UnityEngine.Transform::get_position()` (`0x2B35100`) using MSVC by-value `Vector3` ABI.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_transform_position(transform: *mut Il2CppObject) -> Option<Vector3> {
    unsafe {
        if !is_unity_object_alive(transform) {
            return None;
        }
        let api = Il2CppApi::get()?;
        type FnGetPosition = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> Vector3;
        let func: FnGetPosition =
            core::mem::transmute(api.rva_ptr(rvas::unity_engine::transform::GET_POSITION.rva));
        Some(func(transform, core::ptr::null()))
    }
}

/// Call `UnityEngine.Transform::set_position(Vector3)` (`0x2B35910`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn set_transform_position(
    transform: *mut Il2CppObject,
    mut pos: Vector3,
) -> Result<(), String> {
    unsafe {
        let _ = METHOD_TRANSFORM_SET_POSITION.call1(transform, &mut pos)?;
        Ok(())
    }
}

/// Call `UnityEngine.Transform::get_rotation()` (`0x2B35270`) using MSVC by-value `Quaternion` ABI.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_transform_rotation(transform: *mut Il2CppObject) -> Option<Quaternion> {
    unsafe {
        if !is_unity_object_alive(transform) {
            return None;
        }
        let api = Il2CppApi::get()?;
        type FnGetRotation =
            unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> Quaternion;
        let func: FnGetRotation =
            core::mem::transmute(api.rva_ptr(rvas::unity_engine::transform::GET_ROTATION.rva));
        Some(func(transform, core::ptr::null()))
    }
}

/// Call `UnityEngine.Transform::set_rotation(Quaternion)` (`0x2B35A60`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn set_transform_rotation(
    transform: *mut Il2CppObject,
    mut rot: Quaternion,
) -> Result<(), String> {
    unsafe {
        let _ = METHOD_TRANSFORM_SET_ROTATION.call1(transform, &mut rot)?;
        Ok(())
    }
}

/// Call `UnityEngine.Transform::get_forward()` (`0x2B34BA0`) using MSVC by-value `Vector3` ABI.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_transform_forward(transform: *mut Il2CppObject) -> Option<Vector3> {
    unsafe {
        if !is_unity_object_alive(transform) {
            return None;
        }
        let api = Il2CppApi::get()?;
        type FnGetForward = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> Vector3;
        let func: FnGetForward =
            core::mem::transmute(api.rva_ptr(rvas::unity_engine::transform::GET_FORWARD.rva));
        Some(func(transform, core::ptr::null()))
    }
}

/// Call `UnityEngine.GameObject::SetActive(bool)` (`0x2B21770`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn set_game_object_active(
    game_object: *mut Il2CppObject,
    active: bool,
) -> Result<(), String> {
    unsafe {
        let mut flag = u8::from(active);
        let _ = METHOD_GAME_OBJECT_SET_ACTIVE.call1(game_object, &mut flag)?;
        Ok(())
    }
}

/// Call `UnityEngine.Behaviour::set_enabled(bool)` (`0x2B1E330`) via `il2cpp_runtime_invoke`.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn set_behaviour_enabled(
    behaviour: *mut Il2CppObject,
    enabled: bool,
) -> Result<(), String> {
    unsafe {
        let mut flag = u8::from(enabled);
        let _ = METHOD_BEHAVIOUR_SET_ENABLED.call1(behaviour, &mut flag)?;
        Ok(())
    }
}

/// Call `UnityEngine.GameObject::get_scene()` (`0x2B21D40`) and return `Scene.m_Handle` (`0` for
/// pure prefab assets not placed in any loaded scene).
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_game_object_scene_handle(go: *mut Il2CppObject) -> i32 {
    unsafe {
        if !is_unity_object_alive(go) {
            return 0;
        }
        let Some(api) = Il2CppApi::get() else {
            return 0;
        };
        type FnGetScene = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> i32;
        let func: FnGetScene = core::mem::transmute(api.rva_ptr(RVA_GAME_OBJECT_GET_SCENE));
        func(go, core::ptr::null())
    }
}

/// Call `UnityEngine.GameObject::GetComponent(Type)` (`0x2B21420`) by [`TypeMeta`].
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_component_by_meta(
    go: *mut Il2CppObject,
    meta: TypeMeta,
) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(go) {
            return None;
        }
        let api = Il2CppApi::get()?;
        let ty_obj = Il2CppType::of_meta(meta).ok()?;
        type FnGetComponent = unsafe extern "C" fn(
            *mut Il2CppObject,
            *mut Il2CppReflectionType,
            *const MethodInfo,
        ) -> *mut Il2CppObject;
        let func: FnGetComponent = core::mem::transmute(
            api.rva_ptr(rvas::unity_engine::game_object::GET_COMPONENT_A2.rva),
        );
        let comp = func(go, ty_obj, core::ptr::null());
        is_unity_object_alive(comp).then_some(comp)
    }
}

/// Call `UnityEngine.GameObject::GetComponentInChildren(Type, bool)` (`0x2B21360`) by [`TypeMeta`].
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_component_in_children_by_meta(
    go: *mut Il2CppObject,
    meta: TypeMeta,
    include_inactive: bool,
) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(go) {
            return None;
        }
        let api = Il2CppApi::get()?;
        let ty_obj = Il2CppType::of_meta(meta).ok()?;
        type FnGetComponentInChildren = unsafe extern "C" fn(
            *mut Il2CppObject,
            *mut Il2CppReflectionType,
            bool,
            *const MethodInfo,
        ) -> *mut Il2CppObject;
        let func: FnGetComponentInChildren = core::mem::transmute(
            api.rva_ptr(rvas::unity_engine::game_object::GET_COMPONENT_IN_CHILDREN.rva),
        );
        let comp = func(go, ty_obj, include_inactive, core::ptr::null());
        is_unity_object_alive(comp).then_some(comp)
    }
}

/// Call `UnityEngine.GameObject::GetComponentsInternal(type, false, true, includeInactive, false, null)`
/// (`0x2B21470`) and return all live matching child components.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_components_in_children(
    go: *mut Il2CppObject,
    meta: TypeMeta,
    include_inactive: bool,
) -> Vec<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(go) {
            return Vec::new();
        }
        let Some(api) = Il2CppApi::get() else {
            return Vec::new();
        };
        let Ok(ty_obj) = Il2CppType::of_meta(meta) else {
            return Vec::new();
        };
        type FnGetComponentsInternal = unsafe extern "C" fn(
            *mut Il2CppObject,
            *mut Il2CppReflectionType,
            bool,
            bool,
            bool,
            bool,
            *mut Il2CppObject,
            *const MethodInfo,
        ) -> *mut Il2CppObject;
        let func: FnGetComponentsInternal = core::mem::transmute(
            api.rva_ptr(rvas::unity_engine::game_object::GET_COMPONENTS_INTERNAL.rva),
        );
        let arr_ptr = func(
            go,
            ty_obj,
            false,
            true,
            include_inactive,
            false,
            core::ptr::null_mut(),
            core::ptr::null(),
        );
        let Some(arr) = Il2CppArray::<*mut Il2CppObject>::from_raw(arr_ptr) else {
            return Vec::new();
        };
        arr.as_slice()
            .iter()
            .copied()
            .filter(|&c| is_unity_object_alive(c))
            .collect()
    }
}

/// Call `UnityEngine.Resources::FindObjectsOfTypeAll(Type)` via `il2cpp_runtime_invoke` and return
/// the raw managed `Object[]` array pointer.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn resources_find_objects_of_type_all_raw(
    ty_obj: *mut Il2CppReflectionType,
) -> Result<*mut Il2CppObject, String> {
    unsafe {
        if ty_obj.is_null() {
            return Err("resources_find_objects_of_type_all_raw called with null Type".to_string());
        }
        METHOD_RESOURCES_FIND_OBJECTS_OF_TYPE_ALL.call_static1(ty_obj)
    }
}

/// Call `UnityEngine.Resources::FindObjectsOfTypeAll(Type)` for `meta` and collect all live objects.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn resources_find_objects_of_type_all(
    meta: TypeMeta,
) -> Result<Vec<*mut Il2CppObject>, String> {
    unsafe {
        let ty_obj = Il2CppType::of_meta(meta)?;
        let arr_ptr = resources_find_objects_of_type_all_raw(ty_obj)?;
        let Some(arr) = Il2CppArray::<*mut Il2CppObject>::from_raw(arr_ptr) else {
            return Ok(Vec::new());
        };
        Ok(arr
            .as_slice()
            .iter()
            .copied()
            .filter(|&obj| is_unity_object_alive(obj))
            .collect())
    }
}

/// Convenience wrapper for `GameManager::instance()` returning `Option<GameManager>` (verified live).
///
/// # Safety
/// Unity main thread only.
pub unsafe fn get_game_manager_instance() -> Option<GameManager> {
    unsafe {
        let gm = GameManager::instance().ok()??;
        is_unity_object_alive(gm.as_ptr()).then_some(gm)
    }
}

/// Resolve the local player's live `Proto.Character` (`GameManager -> localPlayer -> character`).
///
/// # Safety
/// Unity main thread only.
pub unsafe fn read_local_character() -> Option<*mut Il2CppObject> {
    unsafe { get_game_manager_instance()?.local_character() }
}

/// Read `(is_playing, loading_scenes)` from `Proto.GameManager` (`+0x311`, `+0x488`).
///
/// # Safety
/// Unity main thread only.
pub unsafe fn read_world_ready_flags() -> Option<(bool, bool)> {
    unsafe {
        let gm = get_game_manager_instance()?;
        Some((gm.is_playing(), gm.is_loading_scenes()))
    }
}

/// Resolve the live `Proto.Repository` from `GameManager.repository` (`+0x318`).
///
/// # Safety
/// Unity main thread only.
pub unsafe fn read_repository() -> Option<*mut Il2CppObject> {
    unsafe { get_game_manager_instance()?.repository() }
}

/// Read a 16-byte `System.Guid` from a `Proto.Persistent`, using the fast-path `cachedGuid (+0x60)`
/// and falling back to `Proto.Persistent::get_Guid()` (`0x8942A0`) via `il2cpp_runtime_invoke`.
///
/// Returns `None` if `persistent` is null/dead or the GUID is all zeros.
///
/// # Safety
/// Unity main thread only (for the `get_Guid()` fallback).
pub unsafe fn read_persistent_guid(persistent: *mut Il2CppObject) -> Option<[u8; 16]> {
    unsafe {
        if persistent.is_null() {
            return None;
        }
        let cached: [u8; 16] = read_field(
            persistent,
            offsets::proto::persistent::instance::CACHED_GUID,
        );
        if cached != [0u8; 16] {
            return Some(cached);
        }
        if !is_unity_object_alive(persistent) || Il2CppApi::get().is_none() {
            return None;
        }
        let guid: [u8; 16] = METHOD_PERSISTENT_GET_GUID.call0_unbox(persistent).ok()?;
        (guid != [0u8; 16]).then_some(guid)
    }
}

/// Return `true` if `item` is a `Proto.Character` (via `Proto.Item::IsCharacter`, `0x7E8800`),
/// defaulting to `true` on null/dead objects so callers never treat dead handles as loose items.
///
/// # Safety
/// Unity main thread only.
pub unsafe fn is_item_character(item: *mut Il2CppObject) -> bool {
    unsafe {
        if !is_unity_object_alive(item) {
            return true;
        }
        if let Ok(flag) = METHOD_ITEM_IS_CHARACTER.call0_unbox::<u8>(item)
            && flag != 0
        {
            return true;
        }
        read_il2cpp_object_class_name(item)
            .map(|n| n == "Character" || n.starts_with("Character"))
            .unwrap_or(false)
    }
}
