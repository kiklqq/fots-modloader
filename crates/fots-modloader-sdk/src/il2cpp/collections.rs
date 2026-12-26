//! Wrappers for managed IL2CPP arrays, `List<T>`, and `Dictionary<K, V>`.

use super::read_field;
use core::marker::PhantomData;
use core::mem::size_of;
use core::slice;
use fots_modloader_il2cpp::{Il2CppApi, Il2CppArrayHeader, Il2CppClass, Il2CppObject};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Default x64 IL2CPP field offsets for `System.Collections.Generic.List<T>`.
const LIST_ITEMS_FALLBACK_OFFSET: usize = 0x10;
const LIST_SIZE_FALLBACK_OFFSET: usize = 0x18;

/// Default x64 IL2CPP field offsets for `System.Collections.Generic.Dictionary<K, V>`.
const DICT_ENTRIES_FALLBACK_OFFSET: usize = 0x18;
const DICT_COUNT_FALLBACK_OFFSET: usize = 0x20;
const DICT_FREE_COUNT_FALLBACK_OFFSET: usize = 0x28;

type ListOffsets = (usize, usize);
type DictOffsets = (usize, usize, Option<usize>);

static LIST_OFFSET_CACHE: OnceLock<RwLock<HashMap<usize, ListOffsets>>> = OnceLock::new();
static DICT_OFFSET_CACHE: OnceLock<RwLock<HashMap<usize, DictOffsets>>> = OnceLock::new();

unsafe fn resolve_field_offset(klass: *mut Il2CppClass, field_nul: &[u8]) -> Option<usize> {
    unsafe {
        let api = Il2CppApi::get()?;
        if klass.is_null() {
            return None;
        }
        let field = (api.il2cpp_class_get_field_from_name)(klass, field_nul.as_ptr() as *const i8);
        if field.is_null() {
            return None;
        }
        let off = (api.il2cpp_field_get_offset)(field);
        (off >= size_of::<Il2CppObject>()).then_some(off)
    }
}

unsafe fn array_prefix_slice<'a, T>(arr_ptr: *mut Il2CppObject, count: i32) -> &'a [T] {
    unsafe {
        if arr_ptr.is_null() || count <= 0 {
            return &[];
        }
        let max_len = (*(arr_ptr as *const Il2CppArrayHeader)).max_length;
        let clamped = (count as usize).min(max_len);
        if clamped == 0 {
            return &[];
        }
        let data = (arr_ptr as *const u8).add(size_of::<Il2CppArrayHeader>()) as *const T;
        slice::from_raw_parts(data, clamped)
    }
}

/// Wrapper around a managed 1-D IL2CPP array (`T[]`).
#[derive(Debug)]
pub struct Il2CppArray<T> {
    ptr: *mut Il2CppObject,
    _marker: PhantomData<T>,
}

impl<T> Copy for Il2CppArray<T> {}
impl<T> Clone for Il2CppArray<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Il2CppArray<T> {
    /// Wrap a non-null raw managed array pointer.
    ///
    /// # Safety
    /// `ptr` must be null or point to a valid managed 1-D array with element layout `T`.
    pub unsafe fn from_raw(ptr: *mut Il2CppObject) -> Option<Self> {
        (!ptr.is_null()).then_some(Self {
            ptr,
            _marker: PhantomData,
        })
    }

    #[inline]
    pub fn as_ptr(&self) -> *mut Il2CppObject {
        self.ptr
    }

    /// Number of elements in the array.
    ///
    /// # Safety
    /// The underlying managed array must be live.
    #[inline]
    pub unsafe fn len(&self) -> usize {
        unsafe {
            if self.ptr.is_null() {
                return 0;
            }
            (*(self.ptr as *const Il2CppArrayHeader)).max_length
        }
    }

    /// Returns `true` if the array has zero elements.
    ///
    /// # Safety
    /// The underlying managed array must be live.
    #[inline]
    pub unsafe fn is_empty(&self) -> bool {
        unsafe { self.len() == 0 }
    }

    /// Raw pointer to the first element of the managed array (`+0x20` on x64 IL2CPP).
    ///
    /// # Safety
    /// The array pointer must be valid.
    #[inline]
    pub unsafe fn data_ptr(&self) -> *const T {
        unsafe { (self.ptr as *const u8).add(size_of::<Il2CppArrayHeader>()) as *const T }
    }

    /// View the array elements as a Rust slice (`+0x20` on x64 IL2CPP).
    ///
    /// # Safety
    /// The array must remain live and unmutated for the returned borrow duration.
    #[inline]
    pub unsafe fn as_slice(&self) -> &[T] {
        unsafe {
            let n = self.len();
            if n == 0 {
                return &[];
            }
            slice::from_raw_parts(self.data_ptr(), n)
        }
    }

    /// Mutable view of the array elements.
    ///
    /// # Safety
    /// The array must remain live and uniquely borrowed; for reference element types use write barriers.
    #[inline]
    pub unsafe fn as_mut_slice(&mut self) -> &mut [T] {
        unsafe {
            let n = self.len();
            if n == 0 {
                return &mut [];
            }
            let data = (self.ptr as *mut u8).add(size_of::<Il2CppArrayHeader>()) as *mut T;
            slice::from_raw_parts_mut(data, n)
        }
    }
}

/// Wrapper around a managed `System.Collections.Generic.List<T>`.
#[derive(Debug)]
pub struct Il2CppList<T> {
    ptr: *mut Il2CppObject,
    _marker: PhantomData<T>,
}

impl<T> Copy for Il2CppList<T> {}
impl<T> Clone for Il2CppList<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Il2CppList<T> {
    /// Wrap a non-null managed `List<T>` pointer.
    ///
    /// # Safety
    /// `ptr` must be null or point to a valid `System.Collections.Generic.List<T>`.
    pub unsafe fn from_raw(ptr: *mut Il2CppObject) -> Option<Self> {
        (!ptr.is_null()).then_some(Self {
            ptr,
            _marker: PhantomData,
        })
    }

    #[inline]
    pub fn as_ptr(&self) -> *mut Il2CppObject {
        self.ptr
    }

    unsafe fn offsets(&self) -> (usize, usize) {
        unsafe {
            let klass = (*self.ptr).klass;
            if klass.is_null() || Il2CppApi::get().is_none() {
                return (LIST_ITEMS_FALLBACK_OFFSET, LIST_SIZE_FALLBACK_OFFSET);
            }
            let cache = LIST_OFFSET_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
            if let Some(&pair) = cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(&(klass as usize))
            {
                return pair;
            }
            let items_off =
                resolve_field_offset(klass, b"_items\0").unwrap_or(LIST_ITEMS_FALLBACK_OFFSET);
            let size_off =
                resolve_field_offset(klass, b"_size\0").unwrap_or(LIST_SIZE_FALLBACK_OFFSET);
            let pair = (items_off, size_off);
            cache
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(klass as usize, pair);
            pair
        }
    }

    /// Current element count (`_size`).
    ///
    /// # Safety
    /// The underlying list must be live.
    pub unsafe fn len(&self) -> usize {
        unsafe {
            if self.ptr.is_null() {
                return 0;
            }
            let (_, size_off) = self.offsets();
            let raw_size: i32 = read_field(self.ptr, size_off);
            raw_size.max(0) as usize
        }
    }

    /// Returns `true` if `_size == 0`.
    ///
    /// # Safety
    /// The underlying list must be live.
    pub unsafe fn is_empty(&self) -> bool {
        unsafe { self.len() == 0 }
    }

    /// View the populated prefix `[0.._size]` of the backing `_items` array.
    ///
    /// # Safety
    /// The list and its backing array must remain live and unmutated for the borrow duration.
    pub unsafe fn as_slice(&self) -> &[T] {
        unsafe {
            if self.ptr.is_null() {
                return &[];
            }
            let (items_off, size_off) = self.offsets();
            let raw_size: i32 = read_field(self.ptr, size_off);
            let arr_ptr: *mut Il2CppObject = read_field(self.ptr, items_off);
            array_prefix_slice(arr_ptr, raw_size)
        }
    }
}

/// Entry layout for `System.Collections.Generic.Dictionary<K, V>.Entry`.
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct DictEntry<K, V> {
    pub hash_code: i32,
    pub next: i32,
    pub key: K,
    pub value: V,
}

/// Read-only wrapper around a managed `System.Collections.Generic.Dictionary<K, V>`.
#[derive(Debug)]
pub struct Il2CppDict<K, V> {
    ptr: *mut Il2CppObject,
    _marker: PhantomData<(K, V)>,
}

impl<K, V> Copy for Il2CppDict<K, V> {}
impl<K, V> Clone for Il2CppDict<K, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K, V> Il2CppDict<K, V> {
    /// Wrap a non-null managed `Dictionary<K, V>` pointer.
    ///
    /// # Safety
    /// `ptr` must be null or point to a valid `System.Collections.Generic.Dictionary<K, V>`.
    pub unsafe fn from_raw(ptr: *mut Il2CppObject) -> Option<Self> {
        (!ptr.is_null()).then_some(Self {
            ptr,
            _marker: PhantomData,
        })
    }

    #[inline]
    pub fn as_ptr(&self) -> *mut Il2CppObject {
        self.ptr
    }

    unsafe fn offsets(&self) -> (usize, usize, Option<usize>) {
        unsafe {
            let klass = (*self.ptr).klass;
            if klass.is_null() || Il2CppApi::get().is_none() {
                return (
                    DICT_ENTRIES_FALLBACK_OFFSET,
                    DICT_COUNT_FALLBACK_OFFSET,
                    Some(DICT_FREE_COUNT_FALLBACK_OFFSET),
                );
            }
            let cache = DICT_OFFSET_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
            if let Some(&triple) = cache
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(&(klass as usize))
            {
                return triple;
            }
            let entries_off = resolve_field_offset(klass, b"_entries\0")
                .or_else(|| resolve_field_offset(klass, b"entries\0"))
                .unwrap_or(DICT_ENTRIES_FALLBACK_OFFSET);
            let count_off = resolve_field_offset(klass, b"_count\0")
                .or_else(|| resolve_field_offset(klass, b"count\0"))
                .unwrap_or(DICT_COUNT_FALLBACK_OFFSET);
            let free_count_off = resolve_field_offset(klass, b"_freeCount\0")
                .or_else(|| resolve_field_offset(klass, b"freeCount\0"));
            let triple = (entries_off, count_off, free_count_off);
            cache
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(klass as usize, triple);
            triple
        }
    }

    /// Raw high-water entry count (`_count`).
    ///
    /// # Safety
    /// The dictionary must be live.
    pub unsafe fn raw_count(&self) -> usize {
        unsafe {
            if self.ptr.is_null() {
                return 0;
            }
            let (_, count_off, _) = self.offsets();
            let c: i32 = read_field(self.ptr, count_off);
            c.max(0) as usize
        }
    }

    /// Active item count (`_count - _freeCount`).
    ///
    /// # Safety
    /// The dictionary must be live.
    pub unsafe fn len(&self) -> usize {
        unsafe {
            if self.ptr.is_null() {
                return 0;
            }
            let (_, count_off, free_off) = self.offsets();
            let total: i32 = read_field(self.ptr, count_off);
            let free: i32 = free_off.map(|off| read_field(self.ptr, off)).unwrap_or(0);
            total.saturating_sub(free).max(0) as usize
        }
    }

    /// Returns `true` if the dictionary contains zero active items.
    ///
    /// # Safety
    /// The dictionary must be live.
    pub unsafe fn is_empty(&self) -> bool {
        unsafe { self.len() == 0 }
    }

    /// Raw slice of `_entries[0.._count]` (check `entry.hash_code >= 0` for active slots).
    ///
    /// # Safety
    /// `K` and `V` must match the compiled IL2CPP `Dictionary<K, V>.Entry` alignment/layout.
    pub unsafe fn entries_slice(&self) -> &[DictEntry<K, V>] {
        unsafe {
            if self.ptr.is_null() {
                return &[];
            }
            let (entries_off, count_off, _) = self.offsets();
            let raw_count: i32 = read_field(self.ptr, count_off);
            let arr_ptr: *mut Il2CppObject = read_field(self.ptr, entries_off);
            array_prefix_slice(arr_ptr, raw_count)
        }
    }

    /// Iterate over all active `(key, value)` pairs (`hash_code >= 0`).
    ///
    /// # Safety
    /// Same safety preconditions as [`Self::entries_slice`].
    pub unsafe fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        unsafe {
            self.entries_slice()
                .iter()
                .filter(|e| e.hash_code >= 0)
                .map(|e| (&e.key, &e.value))
        }
    }
}

/// Read object pointers from either a managed `T[]` array or `List<T>` by inspecting its runtime
/// IL2CPP class name (falls back to `List<T>` layout in offline unit tests when `Il2CppApi` is
/// uninitialized).
///
/// # Safety
/// `collection` must be null or point to a managed `T[]` or `List<T>` of reference elements.
pub unsafe fn read_object_collection(collection: *mut Il2CppObject) -> Vec<*mut Il2CppObject> {
    unsafe {
        if collection.is_null() {
            return Vec::new();
        }
        let is_array = if let Some(api) = Il2CppApi::get() {
            let klass = (api.il2cpp_object_get_class)(collection);
            if !klass.is_null() {
                let name_ptr = (api.il2cpp_class_get_name)(klass);
                if !name_ptr.is_null() {
                    core::ffi::CStr::from_ptr(name_ptr)
                        .to_string_lossy()
                        .ends_with("[]")
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        if is_array {
            Il2CppArray::<*mut Il2CppObject>::from_raw(collection)
                .map(|a| a.as_slice().to_vec())
                .unwrap_or_default()
        } else {
            Il2CppList::<*mut Il2CppObject>::from_raw(collection)
                .map(|l| l.as_slice().to_vec())
                .unwrap_or_default()
        }
    }
}
