//! Safe, lifetime-bound Flight of the Swallow (`Proto.*`) domain handles:
//! [`GameManager`], [`PlayerManager`], [`Character`], [`Item`], and [`Repository`].

use crate::error::SdkError;
use crate::game::MainThread;
use crate::game::unity::{GameObject, Rigidbody, Sprite, Transform, UnityType, WeakObject};
use crate::generated::{TypeMeta, offsets, rvas, types};
use crate::il2cpp::invoke::CachedRvaMethod;
use crate::il2cpp::{
    Il2CppDict, Il2CppString, read_field, read_il2cpp_string, read_object_collection,
    read_string_field, unbox_value,
};
use crate::unity::{
    get_component_game_object, get_component_transform, get_transform_forward,
    get_transform_position, is_item_character, is_unity_object_alive, read_persistent_guid,
    read_unity_object_name,
};
use core::ffi::c_void;
use core::mem::size_of;
use fots_modloader_il2cpp::{
    Il2CppApi, Il2CppArrayHeader, Il2CppObject, Il2CppString as RawIl2CppString, MethodInfo,
    Quaternion, Vector3,
};

const OFF_SERIALIZABLE_DICT_INNER: usize = 0x28;
const OFF_SERIALIZABLE_DICT_KEYS: usize = 0x38;
const OFF_SERIALIZABLE_DICT_VALUES: usize = 0x40;

static METHOD_GM_INSTANTIATE_ITEM: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::GAME_MANAGER,
    b"InstantiateItem\0",
    1,
    rvas::proto::game_manager::INSTANTIATE_ITEM_A2.rva,
    "Proto.GameManager::InstantiateItem(string)",
);
static METHOD_GM_INSTANTIATE_ITEM_GO: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::GAME_MANAGER,
    b"InstantiateItem\0",
    1,
    rvas::proto::game_manager::INSTANTIATE_ITEM_A2_2.rva,
    "Proto.GameManager::InstantiateItem(GameObject)",
);
static METHOD_ITEM_COPY: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"Copy\0",
    1,
    rvas::proto::item::COPY.rva,
    "Proto.Item::Copy(bool)",
);
static METHOD_ITEM_DROP_AT: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"DropAt\0",
    3,
    rvas::proto::item::DROP_AT.rva,
    "Proto.Item::DropAt(Vector3,Quaternion,float)",
);
static METHOD_ITEM_GET_CONTENTS: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"GetContents\0",
    1,
    rvas::proto::item::GET_CONTENTS.rva,
    "Proto.Item::GetContents(bool)",
);
static METHOD_ITEM_IS_CONTAINER: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"IsContainer\0",
    0,
    rvas::proto::item::IS_CONTAINER.rva,
    "Proto.Item::IsContainer()",
);
static METHOD_ITEM_FITS_INSIDE: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"FitsInside\0",
    1,
    rvas::proto::item::FITS_INSIDE.rva,
    "Proto.Item::FitsInside(Item)",
);
static METHOD_ITEM_SET_OWNER: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::ITEM,
    b"SetOwner\0",
    4,
    rvas::proto::item::SET_OWNER.rva,
    "Proto.Item::SetOwner(Item,string[],int,Criterion)",
);
static METHOD_CHAR_GET_ITEMS_ON_OP: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::CHARACTER,
    b"GetItemsOnOperator\0",
    1,
    rvas::proto::character::GET_ITEMS_ON_OPERATOR.rva,
    "Proto.Character::GetItemsOnOperator(Operator)",
);
static METHOD_PERSISTENT_GET_PREFAB_NAME: CachedRvaMethod = CachedRvaMethod::new(
    types::proto::PERSISTENT,
    b"get_PrefabName\0",
    0,
    rvas::proto::persistent::GET_PREFAB_NAME.rva,
    "Proto.Persistent::get_PrefabName",
);

macro_rules! define_proto_handle {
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
            /// Construct from a verified live `Proto.*` pointer on the Unity main thread.
            ///
            /// # Safety
            /// `ptr` must be a live instance of this `Proto.*` class on the main thread.
            #[inline]
            pub unsafe fn from_raw(ptr: *mut Il2CppObject, game: &'mt MainThread) -> Self {
                Self { ptr, game }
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

            /// Underlying raw IL2CPP pointer for advanced unsafe interop.
            #[inline]
            pub fn as_raw(&self) -> *mut Il2CppObject {
                self.ptr
            }
        }
    };
}

define_proto_handle!(
    /// Safe handle to `Proto.GameManager`.
    GameManager,
    types::proto::GAME_MANAGER
);
define_proto_handle!(
    /// Safe handle to `Proto.PlayerManager`.
    PlayerManager,
    types::proto::PLAYER_MANAGER
);
define_proto_handle!(
    /// Safe handle to `Proto.Character`.
    Character,
    types::proto::CHARACTER
);
define_proto_handle!(
    /// Safe handle to `Proto.Item`.
    Item,
    types::proto::ITEM
);
define_proto_handle!(
    /// Safe handle to `Proto.Repository`.
    Repository,
    types::proto::REPOSITORY
);

impl<'mt> GameManager<'mt> {
    /// Read `GameManager.isPlaying`.
    #[inline]
    pub fn is_playing(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            read_field::<u8>(self.ptr, offsets::proto::game_manager::instance::IS_PLAYING) != 0
        }
    }

    /// Read `GameManager.isPaused`.
    #[inline]
    pub fn is_paused(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            read_field::<u8>(self.ptr, offsets::proto::game_manager::instance::IS_PAUSED) != 0
        }
    }

    /// Read `GameManager.loadingScenes`.
    #[inline]
    pub fn is_loading_scenes(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            read_field::<u8>(
                self.ptr,
                offsets::proto::game_manager::instance::LOADING_SCENES,
            ) != 0
        }
    }

    /// Read `GameManager.loadingGame`.
    #[inline]
    pub fn is_loading_game(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            read_field::<u8>(
                self.ptr,
                offsets::proto::game_manager::instance::LOADING_GAME,
            ) != 0
        }
    }

    /// Call `GameManager.IsDebugMode()`.
    pub fn is_debug_mode(&self) -> Result<bool, SdkError> {
        unsafe { crate::unity::GameManager(self.ptr).is_debug_mode() }.map_err(SdkError::Runtime)
    }

    /// Call `GameManager.Down` (gravity direction vector).
    pub fn down(&self) -> Result<Vector3, SdkError> {
        unsafe { crate::unity::GameManager(self.ptr).get_down() }.map_err(SdkError::Runtime)
    }

    /// Read `GameManager.localPlayer`.
    pub fn local_player(&self) -> Option<PlayerManager<'mt>> {
        let pm = unsafe { crate::unity::GameManager(self.ptr).local_player()? };
        Some(PlayerManager {
            ptr: pm.as_ptr(),
            game: self.game,
        })
    }

    /// Resolve `GameManager.localPlayer.character`.
    pub fn local_character(&self) -> Option<Character<'mt>> {
        let ch = unsafe { crate::unity::GameManager(self.ptr).local_character()? };
        Some(Character {
            ptr: ch,
            game: self.game,
        })
    }

    /// Resolve `GameManager.repository`.
    pub fn repository(&self) -> Option<Repository<'mt>> {
        let repo = unsafe { crate::unity::GameManager(self.ptr).repository()? };
        Some(Repository {
            ptr: repo,
            game: self.game,
        })
    }

    /// Invoke `GameManager.RefreshTargetFrameRate()` (`0x843080`).
    pub fn refresh_target_frame_rate(&self) -> Result<(), SdkError> {
        if !self.is_alive() {
            return Err(SdkError::DeadObject("GameManager"));
        }
        let api = Il2CppApi::get().ok_or(SdkError::NotInitialized("Il2CppApi"))?;
        type FnRefreshTfr = unsafe extern "C" fn(*mut Il2CppObject, *const MethodInfo);
        unsafe {
            let func: FnRefreshTfr = core::mem::transmute(
                api.rva_ptr(rvas::proto::game_manager::REFRESH_TARGET_FRAME_RATE.rva),
            );
            func(self.ptr, core::ptr::null());
        }
        Ok(())
    }

    /// Instantiate a `Repository.prefabs` item by prefab ID via `GameManager.InstantiateItem(string)`.
    pub fn instantiate_item(&self, prefab_id: &str) -> Result<Item<'mt>, SdkError> {
        if !self.is_alive() {
            return Err(SdkError::DeadObject("GameManager"));
        }
        let managed = unsafe { Il2CppString::new(prefab_id) }.map_err(SdkError::Runtime)?;
        let raw = unsafe {
            METHOD_GM_INSTANTIATE_ITEM
                .call1(self.ptr, managed.as_ptr().cast::<Il2CppObject>())
                .map_err(SdkError::Runtime)?
        };
        if unsafe { is_unity_object_alive(raw) } {
            Ok(Item {
                ptr: raw,
                game: self.game,
            })
        } else {
            Err(SdkError::Runtime(format!(
                "GameManager::InstantiateItem('{prefab_id}') returned null"
            )))
        }
    }

    /// Instantiate an item directly from a prefab `GameObject` via
    /// `GameManager.InstantiateItem(GameObject)`.
    pub fn instantiate_item_prefab(&self, prefab: GameObject<'mt>) -> Result<Item<'mt>, SdkError> {
        if !self.is_alive() {
            return Err(SdkError::DeadObject("GameManager"));
        }
        if !prefab.is_alive() {
            return Err(SdkError::DeadObject("GameObject"));
        }
        let raw = unsafe {
            METHOD_GM_INSTANTIATE_ITEM_GO
                .call1(self.ptr, prefab.ptr)
                .map_err(SdkError::Runtime)?
        };
        if unsafe { is_unity_object_alive(raw) } {
            Ok(Item {
                ptr: raw,
                game: self.game,
            })
        } else {
            Err(SdkError::Runtime(
                "GameManager::InstantiateItem(GameObject) returned null".to_string(),
            ))
        }
    }
}

impl<'mt> PlayerManager<'mt> {
    /// Read `PlayerManager.debugMode`.
    #[inline]
    pub fn debug_mode(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe { crate::unity::PlayerManager(self.ptr).debug_mode() }
    }

    /// Resolve `PlayerManager.character`.
    #[inline]
    pub fn character(&self) -> Option<Character<'mt>> {
        if !self.is_alive() {
            return None;
        }
        let ch: *mut Il2CppObject = unsafe {
            read_field(
                self.ptr,
                offsets::proto::player_manager::instance::CHARACTER_BACKING,
            )
        };
        unsafe { is_unity_object_alive(ch) }.then_some(Character {
            ptr: ch,
            game: self.game,
        })
    }
}

impl<'mt> Character<'mt> {
    /// Read `UnityEngine.Object.name` on this character.
    #[inline]
    pub fn name(&self) -> Option<String> {
        unsafe { read_unity_object_name(self.ptr) }
    }

    /// View this `Character` as its base `Proto.Item` handle (`Character : Item`).
    #[inline]
    pub fn as_item(&self) -> Item<'mt> {
        Item {
            ptr: self.ptr,
            game: self.game,
        }
    }

    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(unsafe { GameObject::from_raw(go, self.game) })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(unsafe { Transform::from_raw(tf, self.game) })
    }

    /// World-space position of this character's root `Transform`.
    #[inline]
    pub fn position(&self) -> Option<Vector3> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        unsafe { get_transform_position(tf) }
    }

    /// World-space forward vector of this character's root `Transform`.
    #[inline]
    pub fn forward(&self) -> Option<Vector3> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        unsafe { get_transform_forward(tf) }
    }

    /// All live items contained on this character (`Proto.Item::GetContents(recursive)`).
    #[inline]
    pub fn contents(&self, recursive: bool) -> Vec<Item<'mt>> {
        self.as_item().contents(recursive)
    }

    fn items_on_operator_field(&self, op_offset: usize) -> Vec<Item<'mt>> {
        if !self.is_alive() {
            return Vec::new();
        }
        unsafe {
            let op: *mut Il2CppObject = read_field(self.ptr, op_offset);
            if !is_unity_object_alive(op) {
                return Vec::new();
            }
            let mut args = crate::il2cpp_args![op];
            let Ok(list_obj) = METHOD_CHAR_GET_ITEMS_ON_OP.invoke_instance(self.ptr, &mut args)
            else {
                return Vec::new();
            };
            read_object_collection(list_obj)
                .into_iter()
                .filter(|&item| is_unity_object_alive(item))
                .map(|item| Item {
                    ptr: item,
                    game: self.game,
                })
                .collect()
        }
    }

    /// Live items currently held in this character's right hand.
    #[inline]
    pub fn items_on_right_hand(&self) -> Vec<Item<'mt>> {
        self.items_on_operator_field(offsets::proto::character::instance::OP_RIGHT_HAND)
    }

    /// Live items currently held in this character's left hand.
    #[inline]
    pub fn items_on_left_hand(&self) -> Vec<Item<'mt>> {
        self.items_on_operator_field(offsets::proto::character::instance::OP_LEFT_HAND)
    }
}

unsafe fn build_single_string_array(text: &str) -> Option<*mut Il2CppObject> {
    unsafe {
        let api = Il2CppApi::get()?;
        let managed = Il2CppString::new(text).ok()?;
        let str_cls = (api.il2cpp_object_get_class)(managed.as_ptr() as *const Il2CppObject);
        if str_cls.is_null() {
            return None;
        }
        let arr = (api.il2cpp_array_new)(str_cls, 1);
        if arr.is_null() {
            return None;
        }
        let slot = (arr as *mut u8).add(size_of::<Il2CppArrayHeader>()) as *mut *mut c_void;
        (api.il2cpp_gc_wbarrier_set_field)(arr, slot, managed.as_ptr() as *mut c_void);
        Some(arr)
    }
}

unsafe fn resolve_operable_sprite_depth(
    operable: *mut Il2CppObject,
    depth: usize,
) -> Option<*mut Il2CppObject> {
    unsafe {
        if !is_unity_object_alive(operable) {
            return None;
        }
        let sp_override: *mut Il2CppObject = read_field(
            operable,
            offsets::proto::operable::instance::SPRITE_OVERRIDE,
        );
        if is_unity_object_alive(sp_override) {
            return Some(sp_override);
        }
        let sp: *mut Il2CppObject =
            read_field(operable, offsets::proto::operable::instance::SPRITE);
        if is_unity_object_alive(sp) {
            return Some(sp);
        }
        if depth == 0 {
            return None;
        }
        let slaves: *mut Il2CppObject = read_field(
            operable,
            offsets::proto::operable::instance::SLAVE_OPERABLES,
        );
        for slave in read_object_collection(slaves) {
            if slave != operable
                && let Some(found) = resolve_operable_sprite_depth(slave, depth - 1)
            {
                return Some(found);
            }
        }
        None
    }
}

impl<'mt> Item<'mt> {
    /// Read `UnityEngine.Object.name`.
    #[inline]
    pub fn name(&self) -> Option<String> {
        unsafe { read_unity_object_name(self.ptr) }
    }

    /// Resolve `Persistent.PrefabName` (falling back to `Persistent.prefabName` field and `Actor.name`).
    pub fn prefab_name(&self) -> Option<String> {
        if !self.is_alive() {
            return None;
        }
        unsafe {
            if let Ok(raw) = METHOD_PERSISTENT_GET_PREFAB_NAME.call0(self.ptr)
                && let Some(s) = read_il2cpp_string(raw as *mut RawIl2CppString)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            {
                return Some(s);
            }
            if let Some(s) =
                read_string_field(self.ptr, offsets::proto::persistent::instance::PREFAB_NAME)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            {
                return Some(s);
            }
            read_string_field(self.ptr, offsets::proto::actor::instance::NAME)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        }
    }

    /// Read this item's 16-byte persistent GUID, if non-zero.
    #[inline]
    pub fn guid(&self) -> Option<[u8; 16]> {
        unsafe { read_persistent_guid(self.ptr) }
    }

    /// Returns `true` if this `Item` is actually a `Proto.Character`.
    #[inline]
    pub fn is_character(&self) -> bool {
        unsafe { is_item_character(self.ptr) }
    }

    /// Call `Proto.Item::IsContainer()`.
    pub fn is_container(&self) -> bool {
        if !self.is_alive() {
            return false;
        }
        unsafe {
            METHOD_ITEM_IS_CONTAINER
                .call0(self.ptr)
                .ok()
                .and_then(|b| unbox_value::<u8>(b))
                .is_some_and(|v| v != 0)
        }
    }

    /// Call `Proto.Item::FitsInside(container)`.
    pub fn fits_inside(&self, container: Item<'mt>) -> bool {
        if !self.is_alive() || !container.is_alive() {
            return false;
        }
        let mut args = crate::il2cpp_args![container.ptr];
        unsafe {
            METHOD_ITEM_FITS_INSIDE
                .invoke_instance(self.ptr, &mut args)
                .ok()
                .and_then(|b| unbox_value::<u8>(b))
                .is_some_and(|v| v != 0)
        }
    }

    /// Call `Proto.Item::GetContents(recursive)`.
    pub fn contents(&self, recursive: bool) -> Vec<Item<'mt>> {
        if !self.is_alive() {
            return Vec::new();
        }
        let mut flag = u8::from(recursive);
        let mut args = crate::il2cpp_args![&mut flag];
        let Ok(col) = (unsafe { METHOD_ITEM_GET_CONTENTS.invoke_instance(self.ptr, &mut args) })
        else {
            return Vec::new();
        };
        unsafe { read_object_collection(col) }
            .into_iter()
            .filter(|&ptr| unsafe { is_unity_object_alive(ptr) })
            .map(|ptr| Item {
                ptr,
                game: self.game,
            })
            .collect()
    }

    /// Clone this item via `Proto.Item::Copy(keep_parent)`.
    pub fn copy(&self, keep_parent: bool) -> Result<Item<'mt>, SdkError> {
        if !self.is_alive() {
            return Err(SdkError::DeadObject("Item"));
        }
        let mut flag = u8::from(keep_parent);
        let cloned = unsafe {
            METHOD_ITEM_COPY
                .call1(self.ptr, &mut flag)
                .map_err(SdkError::Runtime)?
        };
        if unsafe { is_unity_object_alive(cloned) } && cloned != self.ptr {
            Ok(Item {
                ptr: cloned,
                game: self.game,
            })
        } else {
            Err(SdkError::Runtime(
                "Item::Copy returned null/self".to_string(),
            ))
        }
    }

    /// Drop this item into the world via `Proto.Item::DropAt(pos, rot, distance_up)`.
    pub fn drop_at(
        &self,
        mut pos: Vector3,
        mut rot: Quaternion,
        mut distance_up: f32,
    ) -> Result<(), SdkError> {
        if !self.is_alive() {
            return Err(SdkError::DeadObject("Item"));
        }
        let mut args = crate::il2cpp_args![&mut pos, &mut rot, &mut distance_up];
        unsafe { METHOD_ITEM_DROP_AT.invoke_instance(self.ptr, &mut args) }
            .map(|_| ())
            .map_err(SdkError::Runtime)
    }

    /// Place or equip this item onto `owner` with a single `SetOwner` slot parameter
    /// (e.g. `"store"`, `"rhand"`, `"lhand"`, `"body"`). Returns `true` if `containedIn == owner`.
    pub fn set_owner(&self, owner: Item<'mt>, param: &str) -> bool {
        if !self.is_alive() || !owner.is_alive() {
            return false;
        }
        unsafe {
            let Some(param_arr) = build_single_string_array(param) else {
                return false;
            };
            let mut level: i32 = 0;
            let mut sort_type: i32 = 0;
            let mut args = crate::il2cpp_args![owner.ptr, param_arr, &mut level, &mut sort_type];
            let Ok(returned) = METHOD_ITEM_SET_OWNER.invoke_instance(self.ptr, &mut args) else {
                return false;
            };
            let effective = if is_unity_object_alive(returned) {
                returned
            } else if is_unity_object_alive(self.ptr) {
                self.ptr
            } else {
                return false;
            };
            let contained: *mut Il2CppObject =
                read_field(effective, offsets::proto::item::instance::CONTAINED_IN);
            contained == owner.ptr
        }
    }

    /// Read this item's serialized `spriteOverride` -> `sprite` -> `slaveOperables` icon `Sprite`
    /// (never triggering the solid-white `Actor::GetCategorySprite` fallback).
    pub fn sprite(&self) -> Option<Sprite<'mt>> {
        let sp = unsafe { resolve_operable_sprite_depth(self.ptr, 2)? };
        Some(unsafe { Sprite::from_raw(sp, self.game) })
    }

    /// Owning `GameObject`.
    #[inline]
    pub fn game_object(&self) -> Option<GameObject<'mt>> {
        let go = unsafe { get_component_game_object(self.ptr)? };
        Some(unsafe { GameObject::from_raw(go, self.game) })
    }

    /// Attached `Transform`.
    #[inline]
    pub fn transform(&self) -> Option<Transform<'mt>> {
        let tf = unsafe { get_component_transform(self.ptr)? };
        Some(unsafe { Transform::from_raw(tf, self.game) })
    }

    /// Collect all unique live `UnityEngine.Rigidbody` components on this item.
    pub fn rigidbodies(&self) -> Vec<Rigidbody<'mt>> {
        if !self.is_alive() {
            return Vec::new();
        }
        let mut rbs: Vec<*mut Il2CppObject> = Vec::with_capacity(4);
        let mut push_unique = |cand: *mut Il2CppObject| {
            if unsafe { is_unity_object_alive(cand) } && !rbs.contains(&cand) {
                rbs.push(cand);
            }
        };
        unsafe {
            let primary: *mut Il2CppObject =
                read_field(self.ptr, offsets::proto::persistent::instance::RB);
            push_unique(primary);
            let list_obj: *mut Il2CppObject =
                read_field(self.ptr, offsets::proto::persistent::instance::RIGIDBODIES);
            for rb in read_object_collection(list_obj) {
                push_unique(rb);
            }
        }
        if let Some(go) = self.game_object() {
            if let Some(rb) = go.component::<Rigidbody<'static>>() {
                push_unique(rb.as_raw());
            }
            for rb in go.components_in_children::<Rigidbody<'static>>(true) {
                push_unique(rb.as_raw());
            }
        }
        rbs.into_iter()
            .map(|ptr| unsafe { Rigidbody::from_raw(ptr, self.game) })
            .collect()
    }
}

impl<'mt> Repository<'mt> {
    /// Enumerate all `(prefab_id, prefab_game_object)` entries in `Repository.prefabs`.
    pub fn prefabs(&self) -> Vec<(String, GameObject<'mt>)> {
        if !self.is_alive() {
            return Vec::new();
        }
        unsafe {
            let dict_base: *mut Il2CppObject =
                read_field(self.ptr, offsets::proto::repository::instance::PREFABS);
            if dict_base.is_null() {
                return Vec::new();
            }
            let inner: *mut Il2CppObject = read_field(dict_base, OFF_SERIALIZABLE_DICT_INNER);
            if let Some(dict) =
                Il2CppDict::<*mut RawIl2CppString, *mut Il2CppObject>::from_raw(inner)
            {
                let mut out = Vec::with_capacity(dict.len());
                for (&k_ptr, &v_ptr) in dict.iter() {
                    if let Some(id) = Il2CppString::from_raw(k_ptr)
                        .map(|s| s.to_rust_string())
                        .filter(|s| !s.is_empty())
                        && is_unity_object_alive(v_ptr)
                    {
                        out.push((id, GameObject::from_raw(v_ptr, self.game)));
                    }
                }
                if !out.is_empty() {
                    return out;
                }
            }
            let keys = read_object_collection(read_field(dict_base, OFF_SERIALIZABLE_DICT_KEYS));
            let vals = read_object_collection(read_field(dict_base, OFF_SERIALIZABLE_DICT_VALUES));
            let n = keys.len().min(vals.len());
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                if let Some(id) = Il2CppString::from_raw(keys[i] as *mut RawIl2CppString)
                    .map(|s| s.to_rust_string())
                    .filter(|s| !s.is_empty())
                    && is_unity_object_alive(vals[i])
                {
                    out.push((id, GameObject::from_raw(vals[i], self.game)));
                }
            }
            out
        }
    }

    /// Find a single prefab `GameObject` in `Repository.prefabs` by exact `prefab_id`.
    pub fn find_prefab(&self, prefab_id: &str) -> Option<GameObject<'mt>> {
        self.prefabs()
            .into_iter()
            .find(|(id, _)| id == prefab_id)
            .map(|(_, go)| go)
    }
}
