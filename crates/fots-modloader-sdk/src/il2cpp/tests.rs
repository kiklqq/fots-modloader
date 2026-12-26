use super::*;
use fots_modloader_il2cpp::Il2CppArrayHeader;

#[repr(C)]
struct FakeArray<T, const N: usize> {
    header: Il2CppArrayHeader,
    data: [T; N],
}

#[repr(C)]
struct FakeList {
    header: Il2CppObject,
    items: *mut Il2CppObject,
    size: i32,
}

#[repr(C)]
struct FakeDict {
    header: Il2CppObject,
    buckets: *mut Il2CppObject,
    entries: *mut Il2CppObject,
    count: i32,
    free_list: i32,
    free_count: i32,
}

#[test]
fn array_list_dict_fallback_layouts_read_cleanly() {
    let mut arr = FakeArray {
        header: Il2CppArrayHeader {
            object: Il2CppObject {
                klass: core::ptr::null_mut(),
                monitor: core::ptr::null_mut(),
            },
            bounds: core::ptr::null_mut(),
            max_length: 4,
        },
        data: [10i32, 20, 30, 40],
    };
    let arr_ptr = (&mut arr as *mut FakeArray<i32, 4>) as *mut Il2CppObject;
    let wrapped = unsafe { Il2CppArray::<i32>::from_raw(arr_ptr).unwrap() };
    assert_eq!(unsafe { wrapped.len() }, 4);
    assert_eq!(unsafe { wrapped.as_slice() }, &[10, 20, 30, 40]);

    let mut list = FakeList {
        header: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        items: arr_ptr,
        size: 3,
    };
    let list_ptr = (&mut list as *mut FakeList) as *mut Il2CppObject;
    let wrapped_list = unsafe { Il2CppList::<i32>::from_raw(list_ptr).unwrap() };
    assert_eq!(unsafe { wrapped_list.len() }, 3);
    assert_eq!(unsafe { wrapped_list.as_slice() }, &[10, 20, 30]);

    let mut entries_arr = FakeArray {
        header: Il2CppArrayHeader {
            object: Il2CppObject {
                klass: core::ptr::null_mut(),
                monitor: core::ptr::null_mut(),
            },
            bounds: core::ptr::null_mut(),
            max_length: 3,
        },
        data: [
            DictEntry {
                hash_code: 1,
                next: -1,
                key: 100i32,
                value: 1000i32,
            },
            DictEntry {
                hash_code: -1,
                next: 0,
                key: 200i32,
                value: 2000i32,
            },
            DictEntry {
                hash_code: 2,
                next: -1,
                key: 300i32,
                value: 3000i32,
            },
        ],
    };
    let mut dict = FakeDict {
        header: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        buckets: core::ptr::null_mut(),
        entries: (&mut entries_arr as *mut FakeArray<DictEntry<i32, i32>, 3>) as *mut Il2CppObject,
        count: 3,
        free_list: 1,
        free_count: 1,
    };
    let dict_ptr = (&mut dict as *mut FakeDict) as *mut Il2CppObject;
    let wrapped_dict = unsafe { Il2CppDict::<i32, i32>::from_raw(dict_ptr).unwrap() };
    assert_eq!(unsafe { wrapped_dict.raw_count() }, 3);
    assert_eq!(unsafe { wrapped_dict.len() }, 2);
    let pairs: Vec<(i32, i32)> = unsafe { wrapped_dict.iter().map(|(&k, &v)| (k, v)).collect() };
    assert_eq!(pairs, vec![(100, 1000), (300, 3000)]);
}

#[repr(C)]
struct FakeIl2CppString<const N: usize> {
    object: Il2CppObject,
    length: i32,
    chars: [u16; N],
}

#[repr(C)]
struct FakeBoxed<T> {
    object: Il2CppObject,
    value: T,
}

#[repr(C)]
struct FakeHolder {
    object: Il2CppObject,
    str_ptr: *mut RawIl2CppString,
    ref_ptr: *mut Il2CppObject,
}

#[test]
fn invoke_args_pack_refs_directly_and_values_by_address() {
    let mut dummy_obj = Il2CppObject {
        klass: core::ptr::null_mut(),
        monitor: core::ptr::null_mut(),
    };
    let obj_ptr = &raw mut dummy_obj;
    let mut flag = true;
    let mut count = 42i32;
    let mut pos = fots_modloader_il2cpp::Vector3 {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };

    let empty = crate::il2cpp_args![];
    assert!(empty.is_empty());

    let packed = crate::il2cpp_args![
        obj_ptr,
        InvokeArg::null(),
        &mut flag,
        &mut count,
        InvokeArg::val(&mut pos),
    ];
    assert_eq!(packed[0], obj_ptr.cast::<c_void>());
    assert!(packed[1].is_null());
    assert_eq!(packed[2], (&raw mut flag).cast::<c_void>());
    assert_eq!(packed[3], (&raw mut count).cast::<c_void>());
    assert_eq!(packed[4], (&raw mut pos).cast::<c_void>());
}

#[test]
fn unbox_value_and_field_readers_work_on_synthetic_il2cpp_layouts() {
    let mut boxed = FakeBoxed {
        object: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        value: fots_modloader_il2cpp::Vector3 {
            x: 1.5,
            y: -2.5,
            z: 9.0,
        },
    };
    unsafe {
        assert_eq!(unbox_value::<i32>(core::ptr::null_mut()), None);
        let v: fots_modloader_il2cpp::Vector3 =
            unbox_value((&raw mut boxed).cast::<Il2CppObject>()).expect("unbox Vector3");
        assert_eq!(v.x, 1.5);
        assert_eq!(v.y, -2.5);
        assert_eq!(v.z, 9.0);
    }

    let utf16: [u16; 8] = [
        b' ' as u16,
        b'H' as u16,
        b'i' as u16,
        0x041F,
        0x0440,
        b'!' as u16,
        b' ' as u16,
        0,
    ];
    let mut fake_str = FakeIl2CppString {
        object: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        length: 7,
        chars: utf16,
    };
    let mut target = Il2CppObject {
        klass: core::ptr::null_mut(),
        monitor: core::ptr::null_mut(),
    };
    let holder = FakeHolder {
        object: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        str_ptr: (&raw mut fake_str).cast::<RawIl2CppString>(),
        ref_ptr: &raw mut target,
    };

    unsafe {
        assert_eq!(
            read_il2cpp_string((&raw mut fake_str).cast::<RawIl2CppString>()).as_deref(),
            Some(" HiПр! ")
        );
        assert_eq!(read_il2cpp_string(core::ptr::null_mut()), None);
        assert_eq!(
            read_string_field((&raw const holder).cast::<Il2CppObject>(), 0x10).as_deref(),
            Some("HiПр!")
        );
        assert_eq!(read_string_field(core::ptr::null(), 0x10), None);
        assert_eq!(
            read_ptr((&raw const holder).cast::<Il2CppObject>(), 0x18),
            &raw mut target
        );
        assert!(read_ptr(core::ptr::null(), 0x18).is_null());
    }
}

#[test]
fn read_object_collection_and_cached_method_guards_handle_offline_calls() {
    let mut o1 = Il2CppObject {
        klass: core::ptr::null_mut(),
        monitor: core::ptr::null_mut(),
    };
    let mut o2 = Il2CppObject {
        klass: core::ptr::null_mut(),
        monitor: core::ptr::null_mut(),
    };
    let p1 = &raw mut o1;
    let p2 = &raw mut o2;
    let mut backing = FakeArray {
        header: Il2CppArrayHeader {
            object: Il2CppObject {
                klass: core::ptr::null_mut(),
                monitor: core::ptr::null_mut(),
            },
            bounds: core::ptr::null_mut(),
            max_length: 2,
        },
        data: [p1, p2],
    };
    let mut list = FakeList {
        header: Il2CppObject {
            klass: core::ptr::null_mut(),
            monitor: core::ptr::null_mut(),
        },
        items: (&raw mut backing).cast::<Il2CppObject>(),
        size: 2,
    };

    unsafe {
        assert!(read_object_collection(core::ptr::null_mut()).is_empty());
        assert_eq!(
            read_object_collection((&raw mut list).cast::<Il2CppObject>()),
            vec![p1, p2]
        );
    }

    static TEST_M: CachedMethod = CachedMethod::new(
        crate::generated::types::unity_engine::OBJECT,
        b"get_name\0",
        0,
        "Test::get_name",
    );
    static TEST_RVA_M: CachedRvaMethod = CachedRvaMethod::new(
        crate::generated::types::proto::ITEM,
        b"IsCharacter\0",
        0,
        crate::generated::rvas::proto::item::IS_CHARACTER.rva,
        "Test::IsCharacter",
    );
    assert_eq!(
        TEST_RVA_M.expected_rva,
        crate::generated::rvas::proto::item::IS_CHARACTER.rva
    );

    unsafe {
        assert!(TEST_M.call0(core::ptr::null_mut()).is_err());
        assert!(TEST_RVA_M.call0_unbox::<u8>(core::ptr::null_mut()).is_err());
        assert!(TEST_M.call_static0().is_err());
        assert!(
            invoke_dynamic_instance(core::ptr::null_mut(), b"Foo\0", 0, &mut [], "Test::Foo")
                .is_err()
        );
        assert!(
            invoke_dynamic_static(
                crate::generated::types::unity_engine::OBJECT,
                b"Foo\0",
                0,
                &mut [],
                "Test::StaticFoo"
            )
            .is_err()
        );
    }
}
