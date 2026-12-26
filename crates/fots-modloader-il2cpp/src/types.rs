//! Core `#[repr(C)]` IL2CPP and Unity value types for Windows x64 (Unity 2021.3.45f2, metadata v31).

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};

#[repr(C)]
pub struct Il2CppDomain {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppAssembly {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppImage {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppClass {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppType {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct MethodInfo {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct FieldInfo {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppThread {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppReflectionType {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct Il2CppException {
    _opaque: [u8; 0],
}

/// Base header for all managed reference objects on x64 IL2CPP.
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct Il2CppObject {
    pub klass: *mut Il2CppClass,
    pub monitor: *mut c_void,
}

/// Managed `System.String` layout on x64 IL2CPP (`chars` starts at `+0x14`, UTF-16LE).
#[repr(C)]
pub struct Il2CppString {
    pub object: Il2CppObject,
    pub length: i32,
    pub first_char: u16,
}

/// Header for managed 1-D arrays on x64 IL2CPP (elements start at `+0x20`).
#[repr(C)]
#[derive(Debug, Copy, Clone)]
pub struct Il2CppArrayHeader {
    pub object: Il2CppObject,
    pub bounds: *mut c_void,
    pub max_length: usize,
}

/// Unity `Vector3` value struct.
///
/// On `x86_64-pc-windows-msvc`, returning this 12-byte `#[repr(C)]` struct by value in
/// `extern "C"` lowers directly to IL2CPP's hidden `sret` (`RCX`) + `__this` (`RDX`) ABI.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct Vector3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Unity `Quaternion` value struct.
///
/// Do not wrap in SIMD `__m128`; plain 16-byte `#[repr(C)]` matches MSVC `sret` ABI.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct Quaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// Unity `SceneManagement.Scene` handle (4-byte integer passed in `ECX`).
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub struct Scene {
    pub handle: i32,
}

/// Compile-time ABI layout assertions.
const _: () = {
    assert!(size_of::<Il2CppObject>() == 16);
    assert!(align_of::<Il2CppObject>() == 8);

    assert!(offset_of!(Il2CppString, length) == 0x10);
    assert!(offset_of!(Il2CppString, first_char) == 0x14);

    assert!(size_of::<Il2CppArrayHeader>() == 0x20);
    assert!(offset_of!(Il2CppArrayHeader, max_length) == 0x18);

    assert!(size_of::<Vector3>() == 12);
    assert!(align_of::<Vector3>() == 4);

    assert!(size_of::<Quaternion>() == 16);
    assert!(align_of::<Quaternion>() == 4);

    assert!(size_of::<Scene>() == 4);
    assert!(align_of::<Scene>() == 4);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_assertions_hold() {
        assert_eq!(size_of::<Il2CppObject>(), 16);
        assert_eq!(offset_of!(Il2CppString, length), 0x10);
        assert_eq!(offset_of!(Il2CppString, first_char), 0x14);
        assert_eq!(size_of::<Il2CppArrayHeader>(), 0x20);
        assert_eq!(size_of::<Vector3>(), 12);
        assert_eq!(align_of::<Vector3>(), 4);
        assert_eq!(size_of::<Quaternion>(), 16);
        assert_eq!(align_of::<Quaternion>(), 4);
        assert_eq!(size_of::<Scene>(), 4);
    }
}
