use super::*;
use crate::generated::offsets;

#[repr(C)]
struct FakeUnityObject {
    header: Il2CppObject,
    cached_ptr: usize,
}

#[repr(C)]
struct FakePersistent {
    header: Il2CppObject,
    cached_ptr: usize,
    _pad: [u8; offsets::proto::persistent::instance::CACHED_GUID - 0x18],
    cached_guid: [u8; 16],
}

#[test]
fn is_unity_object_alive_checks_null_and_cached_ptr() {
    let mut obj = FakeUnityObject {
        header: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        cached_ptr: 0,
    };
    unsafe {
        assert!(!is_unity_object_alive(core::ptr::null()));
        assert!(!is_unity_object_alive(
            (&raw const obj).cast::<Il2CppObject>()
        ));
        obj.cached_ptr = 0xDEAD_BEEF;
        assert!(is_unity_object_alive(
            (&raw const obj).cast::<Il2CppObject>()
        ));
    }
}

#[test]
fn read_persistent_guid_uses_cached_guid_fast_path_and_rejects_zeros() {
    let mut p = FakePersistent {
        header: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        cached_ptr: 0x1234,
        _pad: [0; offsets::proto::persistent::instance::CACHED_GUID - 0x18],
        cached_guid: [0u8; 16],
    };
    unsafe {
        assert_eq!(read_persistent_guid(core::ptr::null_mut()), None);
        // Zero GUID with no Il2CppApi returns None cleanly without panicking.
        assert_eq!(
            read_persistent_guid((&raw mut p).cast::<Il2CppObject>()),
            None
        );
        let expected = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        p.cached_guid = expected;
        assert_eq!(
            read_persistent_guid((&raw mut p).cast::<Il2CppObject>()),
            Some(expected)
        );
    }
}

#[test]
fn unity_helpers_handle_null_and_uninitialized_api_safely() {
    unsafe {
        assert!(read_unity_object_name(core::ptr::null_mut()).is_none());
        assert!(read_il2cpp_object_class_name(core::ptr::null()).is_none());
        assert!(get_component_game_object(core::ptr::null_mut()).is_none());
        assert!(get_component_transform(core::ptr::null_mut()).is_none());
        assert!(get_transform_position(core::ptr::null_mut()).is_none());
        assert!(get_transform_rotation(core::ptr::null_mut()).is_none());
        assert!(get_transform_forward(core::ptr::null_mut()).is_none());
        assert!(get_transform_parent(core::ptr::null_mut()).is_none());
        assert_eq!(get_game_object_scene_handle(core::ptr::null_mut()), 0);
        assert!(set_game_object_active(core::ptr::null_mut(), true).is_err());
        assert!(set_behaviour_enabled(core::ptr::null_mut(), false).is_err());
        assert!(set_transform_position(core::ptr::null_mut(), Vector3::default()).is_err());
        assert!(set_transform_rotation(core::ptr::null_mut(), Quaternion::default()).is_err());
        assert!(get_components_in_children(
            core::ptr::null_mut(),
            types::unity_engine::TRANSFORM,
            true
        )
        .is_empty());
        assert!(resources_find_objects_of_type_all_raw(core::ptr::null_mut()).is_err());
        assert!(get_game_manager_instance().is_none());
        assert!(is_item_character(core::ptr::null_mut()));
    }
}
