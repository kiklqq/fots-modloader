//! Safe, lifetime-bound Unity engine object handles (`UnityObject`, `GameObject`, `Transform`,
//! `Component`, `Behaviour`, `Rigidbody`, `Camera`, `Sprite`) and cross-frame [`WeakObject`].

use crate::error::SdkError;
use crate::game::MainThread;
use crate::generated::{TypeMeta, rvas, types};
use crate::il2cpp::invoke::CachedRvaMethod;
use crate::ui::NativeTexture;
use crate::unity::{
    get_component_by_meta, get_component_game_object, get_component_in_children_by_meta,
    get_component_transform, get_components_in_children, get_game_object_scene_handle,
    get_transform_forward, get_transform_parent, get_transform_position, get_transform_rotation,
    is_unity_object_alive, read_il2cpp_object_class_name, read_unity_object_name,
    set_behaviour_enabled, set_game_object_active, set_transform_position, set_transform_rotation,
};
use core::ffi::c_void;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;
use fots_modloader_il2cpp::{Il2CppApi, Il2CppObject, MethodInfo, Quaternion, Vector3};
use std::sync::OnceLock;

const TYPE_UNITY_SPRITE: TypeMeta = TypeMeta {
    assembly: "UnityEngine.CoreModule.dll",
    namespace: "UnityEngine",
    name: "Sprite",
    typedef_index: 0,
};

const RVA_SPRITE_GET_TEXTURE: usize = 0x2B2F210;
const RVA_SPRITE_GET_OUTER_UVS: usize = 0x2B2EB50;
const RVA_SPRITE_GET_TEXTURE_RECT_INTERNAL: usize = 0x2B2ED50;
const RVA_SPRITE_GET_TEXTURE_RECT: usize = 0x2B2F140;
const RVA_SPRITE_GET_RECT: usize = 0x2B2F0F0;
const RVA_TEXTURE_GET_WIDTH: usize = 0x2B08820;
const RVA_TEXTURE_GET_HEIGHT: usize = 0x2B087E0;
const MIN_SPRITE_TEXTURE_DIM: i32 = 16;
const MIN_SPRITE_CROP_PIXELS: f32 = 8.0;
const MIN_SPRITE_ASPECT: f32 = 0.25;
const MAX_SPRITE_ASPECT: f32 = 4.0;

#[repr(C)]
#[derive(Debug, Copy, Clone, Default)]
struct UnityRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, Default)]
struct UnityVec4 {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

type FnTextureGetNativePtr = unsafe extern "C" fn(*mut Il2CppObject) -> *mut c_void;
static TEXTURE_NATIVE_PTR_ICALL: OnceLock<Option<FnTextureGetNativePtr>> = OnceLock::new();

static METHOD_RB_SET_IS_KINEMATIC: CachedRvaMethod = CachedRvaMethod::new(
    types::unity_engine::RIGIDBODY,
    b"set_isKinematic\0",
    1,
    rvas::unity_engine::rigidbody::SET_IS_KINEMATIC.rva,
    "UnityEngine.Rigidbody::set_isKinematic",
);
static METHOD_RB_SET_USE_GRAVITY: CachedRvaMethod = CachedRvaMethod::new(
    types::unity_engine::RIGIDBODY,
    b"set_useGravity\0",
    1,
    rvas::unity_engine::rigidbody::SET_USE_GRAVITY.rva,
    "UnityEngine.Rigidbody::set_useGravity",
);
static METHOD_RB_SET_COLLISION_DETECTION_MODE: CachedRvaMethod = CachedRvaMethod::new(
    types::unity_engine::RIGIDBODY,
    b"set_collisionDetectionMode\0",
    1,
    rvas::unity_engine::rigidbody::SET_COLLISION_DETECTION_MODE.rva,
    "UnityEngine.Rigidbody::set_collisionDetectionMode",
);
static METHOD_RB_SET_VELOCITY: CachedRvaMethod = CachedRvaMethod::new(
    types::unity_engine::RIGIDBODY,
    b"set_velocity\0",
    1,
    rvas::unity_engine::rigidbody::SET_VELOCITY.rva,
    "UnityEngine.Rigidbody::set_velocity",
);
static METHOD_RB_SET_ANGULAR_VELOCITY: CachedRvaMethod = CachedRvaMethod::new(
    types::unity_engine::RIGIDBODY,
    b"set_angularVelocity\0",
    1,
    rvas::unity_engine::rigidbody::SET_ANGULAR_VELOCITY.rva,
    "UnityEngine.Rigidbody::set_angularVelocity",
);

/// Type marker enabling safe generic queries like `game.find_objects::<Character>(true)` and
/// `WeakObject<T>::resolve(game)`.
pub trait UnityType: Sized {
    const META: TypeMeta;
    type Handle<'mt>;

    /// Construct a lifetime-bound handle from a verified live Unity pointer.
    ///
    /// # Safety
    /// `ptr` must be a live instance of `Self::META` on the Unity main thread.
    unsafe fn from_raw_handle<'mt>(
        ptr: *mut Il2CppObject,
        game: &'mt MainThread,
    ) -> Self::Handle<'mt>;
}

/// Cross-frame `Send + Sync` weak reference to a Unity object of type `T`.
///
/// Can be stored in plugin state structs and resolved safely on the Unity main thread via
/// [`WeakObject::resolve`], which validates `m_CachedPtr != 0` before returning a handle.
pub struct WeakObject<T: UnityType> {
    ptr: usize,
    _marker: PhantomData<fn() -> T>,
}

impl<T: UnityType> Copy for WeakObject<T> {}

impl<T: UnityType> Clone for WeakObject<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: UnityType> PartialEq for WeakObject<T> {
    fn eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

impl<T: UnityType> Eq for WeakObject<T> {}

impl<T: UnityType> Hash for WeakObject<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.ptr.hash(state);
    }
}

impl<T: UnityType> core::fmt::Debug for WeakObject<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("WeakObject")
            .field("type", &T::META.name)
            .field("ptr", &format_args!("0x{:X}", self.ptr))
            .finish()
    }
}

impl<T: UnityType> WeakObject<T> {
    #[inline]
    pub(crate) fn from_raw(ptr: *mut Il2CppObject) -> Self {
        Self {
            ptr: ptr as usize,
            _marker: PhantomData,
        }
    }

    /// Resolve this weak handle on the Unity main thread, returning `None` if null or destroyed.
    #[inline]
    pub fn resolve<'mt>(&self, game: &'mt MainThread) -> Option<T::Handle<'mt>> {
        let raw = self.ptr as *mut Il2CppObject;
        if unsafe { is_unity_object_alive(raw) } {
            Some(unsafe { T::from_raw_handle(raw, game) })
        } else {
            None
        }
    }

    /// Returns `true` if the weak reference is null.
    #[inline]
    pub const fn is_null(&self) -> bool {
        self.ptr == 0
    }
}

macro_rules! define_unity_handle {
    ($(#[$doc:meta])* $name:ident, $meta:expr) => {
        $(#[$doc])*
        #[derive(Copy, Clone)]
        pub struct $name<'mt> {
            pub(crate) ptr: *mut Il2CppObject,
            pub(crate) game: &'mt MainThread,
        }

        impl<'mt> PartialEq for $name<'mt> {
            fn eq(&self, other: &Self) -> bool {
                self.ptr == other.ptr
            }
        }

        impl<'mt> Eq for $name<'mt> {}

        impl<'mt> core::fmt::Debug for $name<'mt> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_tuple(stringify!($name))
                    .field(&format_args!("0x{:X}", self.ptr as usize))
                    .finish()
            }
        }

        impl<'a> UnityType for $name<'a> {
            const META: TypeMeta = $meta;
            type Handle<'mt> = $name<'mt>;

            #[inline]
            unsafe fn from_raw_handle<'mt>(
                ptr: *mut Il2CppObject,
                game: &'mt MainThread,
            ) -> Self::Handle<'mt> {
                Self::Handle { ptr, game }
            }
        }

        impl<'mt> $name<'mt> {
            /// Construct from a verified live Unity pointer on the main thread.
            ///
            /// # Safety
            /// `ptr` must be a live instance of this Unity class on the main thread.
            #[inline]
            pub unsafe fn from_raw(ptr: *mut Il2CppObject, game: &'mt MainThread) -> Self {
                Self { ptr, game }
            }

            /// Read `UnityEngine.Object.name`.
            #[inline]
            pub fn name(&self) -> Option<String> {
                unsafe { read_unity_object_name(self.ptr) }
            }

            /// Read the runtime IL2CPP class name of this object.
            #[inline]
            pub fn class_name(&self) -> Option<String> {
                unsafe { read_il2cpp_object_class_name(self.ptr) }
            }

            /// Re-check native Unity liveness (`m_CachedPtr != 0`).
            #[inline]
            pub fn is_alive(&self) -> bool {
                unsafe { is_unity_object_alive(self.ptr) }
            }

            /// Create a `Send + Sync` weak reference that can be resolved on a later frame.
            #[inline]
            pub fn weak(&self) -> WeakObject<$name<'static>> {
                WeakObject::from_raw(self.ptr)
            }

            /// Access the borrowed [`MainThread`] proof token for issuing further game queries.
            #[inline]
            pub fn main_thread(&self) -> &'mt MainThread {
                self.game
            }

            /// Escape hatch returning the underlying IL2CPP pointer for advanced unsafe interop.
            #[inline]
            pub fn as_raw(&self) -> *mut Il2CppObject {
                self.ptr
            }
        }
    };
}

define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Object`.
    UnityObject,
    types::unity_engine::OBJECT
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.GameObject`.
    GameObject,
    types::unity_engine::GAME_OBJECT
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Transform`.
    Transform,
    types::unity_engine::TRANSFORM
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Component`.
    Component,
    types::unity_engine::COMPONENT
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Behaviour`.
    Behaviour,
    types::unity_engine::BEHAVIOUR
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Rigidbody`.
    Rigidbody,
    types::unity_engine::RIGIDBODY
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Camera`.
    Camera,
    types::unity_engine::CAMERA
);
define_unity_handle!(
    /// Safe handle to a live `UnityEngine.Sprite`.
    Sprite,
    TYPE_UNITY_SPRITE
);

impl<'mt> GameObject<'mt> {
    /// Call `GameObject.SetActive(active)`.
    pub fn set_active(&self, active: bool) -> Result<(), SdkError> {
        unsafe { set_game_object_active(self.ptr, active) }.map_err(SdkError::Runtime)
    }

    /// Return `GameObject.scene.handle` (`0` for prefab assets not placed in any scene).
    #[inline]
    pub fn scene_handle(&self) -> i32 {
        unsafe { get_game_object_scene_handle(self.ptr) }
    }

    /// Return this `GameObject`'s `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        self.component::<Transform<'static>>()
    }

    /// Query a component of type `T` attached directly to this `GameObject`.
    #[inline]
    pub fn component<T: UnityType>(&self) -> Option<T::Handle<'mt>> {
        let comp = unsafe { get_component_by_meta(self.ptr, T::META)? };
        Some(unsafe { T::from_raw_handle(comp, self.game) })
    }

    /// Query the first component of type `T` on this `GameObject` or its children.
    #[inline]
    pub fn component_in_children<T: UnityType>(
        &self,
        include_inactive: bool,
    ) -> Option<T::Handle<'mt>> {
        let comp =
            unsafe { get_component_in_children_by_meta(self.ptr, T::META, include_inactive)? };
        Some(unsafe { T::from_raw_handle(comp, self.game) })
    }

    /// Query all live components of type `T` on this `GameObject` and its children.
    #[inline]
    pub fn components_in_children<T: UnityType>(
        &self,
        include_inactive: bool,
    ) -> Vec<T::Handle<'mt>> {
        unsafe { get_components_in_children(self.ptr, T::META, include_inactive) }
            .into_iter()
            .map(|c| unsafe { T::from_raw_handle(c, self.game) })
            .collect()
    }
}

impl<'mt> Transform<'mt> {
    /// World-space position (`Transform.position`).
    #[inline]
    pub fn position(&self) -> Option<Vector3> {
        unsafe { get_transform_position(self.ptr) }
    }

    /// Set world-space position (`Transform.position = pos`).
    #[inline]
    pub fn set_position(&self, pos: Vector3) -> Result<(), SdkError> {
        unsafe { set_transform_position(self.ptr, pos) }.map_err(SdkError::Runtime)
    }

    /// World-space rotation (`Transform.rotation`).
    #[inline]
    pub fn rotation(&self) -> Option<Quaternion> {
        unsafe { get_transform_rotation(self.ptr) }
    }

    /// Set world-space rotation (`Transform.rotation = rot`).
    #[inline]
    pub fn set_rotation(&self, rot: Quaternion) -> Result<(), SdkError> {
        unsafe { set_transform_rotation(self.ptr, rot) }.map_err(SdkError::Runtime)
    }

    /// World-space forward unit vector (`Transform.forward`).
    #[inline]
    pub fn forward(&self) -> Option<Vector3> {
        unsafe { get_transform_forward(self.ptr) }
    }

    /// Parent `Transform`, if any.
    #[inline]
    pub fn parent(&self) -> Option<Transform<'mt>> {
        let parent = unsafe { get_transform_parent(self.ptr)? };
        Some(Transform {
            ptr: parent,
            game: self.game,
        })
    }

    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(GameObject {
            ptr: go,
            game: self.game,
        })
    }
}

impl<'mt> Component<'mt> {
    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(GameObject {
            ptr: go,
            game: self.game,
        })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(Transform {
            ptr: tf,
            game: self.game,
        })
    }
}

impl<'mt> Behaviour<'mt> {
    /// Call `Behaviour.enabled = enabled`.
    #[inline]
    pub fn set_enabled(&self, enabled: bool) -> Result<(), SdkError> {
        unsafe { set_behaviour_enabled(self.ptr, enabled) }.map_err(SdkError::Runtime)
    }

    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(GameObject {
            ptr: go,
            game: self.game,
        })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(Transform {
            ptr: tf,
            game: self.game,
        })
    }
}

impl<'mt> Rigidbody<'mt> {
    /// Set `Rigidbody.isKinematic`.
    pub fn set_is_kinematic(&self, mut kinematic: bool) -> Result<(), SdkError> {
        let mut args = crate::il2cpp_args![&mut kinematic];
        unsafe { METHOD_RB_SET_IS_KINEMATIC.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Set `Rigidbody.useGravity`.
    pub fn set_use_gravity(&self, mut gravity: bool) -> Result<(), SdkError> {
        let mut args = crate::il2cpp_args![&mut gravity];
        unsafe { METHOD_RB_SET_USE_GRAVITY.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Set `Rigidbody.collisionDetectionMode` (`0` = Discrete, `1` = Continuous).
    pub fn set_collision_detection_mode(&self, mut mode: i32) -> Result<(), SdkError> {
        let mut args = crate::il2cpp_args![&mut mode];
        unsafe { METHOD_RB_SET_COLLISION_DETECTION_MODE.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Set `Rigidbody.velocity`.
    pub fn set_velocity(&self, mut velocity: Vector3) -> Result<(), SdkError> {
        let mut args = crate::il2cpp_args![&mut velocity];
        unsafe { METHOD_RB_SET_VELOCITY.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Set `Rigidbody.angularVelocity`.
    pub fn set_angular_velocity(&self, mut angular_velocity: Vector3) -> Result<(), SdkError> {
        let mut args = crate::il2cpp_args![&mut angular_velocity];
        unsafe { METHOD_RB_SET_ANGULAR_VELOCITY.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(GameObject {
            ptr: go,
            game: self.game,
        })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(Transform {
            ptr: tf,
            game: self.game,
        })
    }
}

impl<'mt> Camera<'mt> {
    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(GameObject {
            ptr: go,
            game: self.game,
        })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(Transform {
            ptr: tf,
            game: self.game,
        })
    }
}

fn unity_outer_uv_to_dx11_uv(outer: UnityVec4) -> Option<[f32; 4]> {
    if !outer.x.is_finite() || !outer.y.is_finite() || !outer.z.is_finite() || !outer.w.is_finite()
    {
        return None;
    }
    let u_min = outer.x.clamp(0.0, 1.0);
    let v_min = outer.y.clamp(0.0, 1.0);
    let u_max = outer.z.clamp(0.0, 1.0);
    let v_max = outer.w.clamp(0.0, 1.0);
    if u_max <= u_min + 1e-5 || v_max <= v_min + 1e-5 {
        return None;
    }
    Some([u_min, v_max, u_max, v_min])
}

fn unity_rect_to_dx11_uv(rect: UnityRect, tex_width: i32, tex_height: i32) -> [f32; 4] {
    if tex_width <= 0
        || tex_height <= 0
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return [0.0, 1.0, 1.0, 0.0];
    }
    let tw = tex_width as f32;
    let th = tex_height as f32;
    let u_min = (rect.x / tw).clamp(0.0, 1.0);
    let v_min = (rect.y / th).clamp(0.0, 1.0);
    let u_max = ((rect.x + rect.width) / tw).clamp(0.0, 1.0);
    let v_max = ((rect.y + rect.height) / th).clamp(0.0, 1.0);
    if u_max <= u_min + 1e-5 || v_max <= v_min + 1e-5 {
        [0.0, 1.0, 1.0, 0.0]
    } else {
        [u_min, v_max, u_max, v_min]
    }
}

impl<'mt> Sprite<'mt> {
    /// Resolve this `Sprite` into a DX11 [`NativeTexture`] handle + cropped aspect ratio
    /// (`crop_width / crop_height`), filtering out degenerate or `< 16px` fallback textures.
    pub fn to_native_texture(&self) -> Option<(NativeTexture, f32)> {
        let api = Il2CppApi::get()?;
        let get_native_ptr = (*TEXTURE_NATIVE_PTR_ICALL.get_or_init(|| unsafe {
            let fn_ptr =
                (api.il2cpp_resolve_icall)(c"UnityEngine.Texture::GetNativeTexturePtr".as_ptr());
            (!fn_ptr.is_null())
                .then(|| core::mem::transmute::<*const c_void, FnTextureGetNativePtr>(fn_ptr))
        }))?;

        type FnSpriteGetTexture =
            unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> *mut Il2CppObject;
        type FnSpriteGetOuterUvs =
            unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> UnityVec4;
        type FnSpriteGetRect =
            unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> UnityRect;
        type FnTexDim = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo) -> i32;

        unsafe {
            let fn_get_tex: FnSpriteGetTexture =
                core::mem::transmute(api.rva_ptr(RVA_SPRITE_GET_TEXTURE));
            let tex = fn_get_tex(self.ptr, core::ptr::null());
            if !is_unity_object_alive(tex) {
                return None;
            }
            let fn_w: FnTexDim = core::mem::transmute(api.rva_ptr(RVA_TEXTURE_GET_WIDTH));
            let fn_h: FnTexDim = core::mem::transmute(api.rva_ptr(RVA_TEXTURE_GET_HEIGHT));
            let tex_w = fn_w(tex, core::ptr::null());
            let tex_h = fn_h(tex, core::ptr::null());
            if tex_w < MIN_SPRITE_TEXTURE_DIM || tex_h < MIN_SPRITE_TEXTURE_DIM {
                return None;
            }

            let fn_outer: FnSpriteGetOuterUvs =
                core::mem::transmute(api.rva_ptr(RVA_SPRITE_GET_OUTER_UVS));
            let outer_uvs = fn_outer(self.ptr, core::ptr::null());
            let uv = if let Some(uv) = unity_outer_uv_to_dx11_uv(outer_uvs) {
                uv
            } else {
                let fn_int: FnSpriteGetRect =
                    core::mem::transmute(api.rva_ptr(RVA_SPRITE_GET_TEXTURE_RECT_INTERNAL));
                let mut rect = fn_int(self.ptr, core::ptr::null());
                if !rect.width.is_finite()
                    || !rect.height.is_finite()
                    || rect.width <= 0.0
                    || rect.height <= 0.0
                {
                    let fn_tr: FnSpriteGetRect =
                        core::mem::transmute(api.rva_ptr(RVA_SPRITE_GET_TEXTURE_RECT));
                    rect = fn_tr(self.ptr, core::ptr::null());
                }
                if !rect.width.is_finite()
                    || !rect.height.is_finite()
                    || rect.width <= 0.0
                    || rect.height <= 0.0
                {
                    let fn_r: FnSpriteGetRect =
                        core::mem::transmute(api.rva_ptr(RVA_SPRITE_GET_RECT));
                    rect = fn_r(self.ptr, core::ptr::null());
                }
                unity_rect_to_dx11_uv(rect, tex_w, tex_h)
            };

            let crop_w = (uv[2] - uv[0]).abs() * (tex_w as f32);
            let crop_h = (uv[1] - uv[3]).abs() * (tex_h as f32);
            if crop_w < MIN_SPRITE_CROP_PIXELS || crop_h < MIN_SPRITE_CROP_PIXELS {
                return None;
            }
            let aspect = (crop_w / crop_h).clamp(MIN_SPRITE_ASPECT, MAX_SPRITE_ASPECT);
            let native_ptr = get_native_ptr(tex);
            let handle = NativeTexture::from_raw_parts(native_ptr as usize, uv)?;
            Some((handle, aspect))
        }
    }
}
