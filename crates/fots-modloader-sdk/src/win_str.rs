//! Shared Win32 / FFI string encoding helpers (`wide_nul`, `to_cstring`).

use std::ffi::CString;

/// Encode a UTF-8 `&str` into a NUL-terminated UTF-16 buffer for Win32 `*W` APIs.
#[inline]
pub fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// Convert a `&str` into a NUL-terminated [`CString`], replacing any interior NUL bytes with
/// spaces so FFI calls never fail or panic on untrusted input.
#[inline]
pub fn to_cstring(s: &str) -> CString {
    match CString::new(s) {
        Ok(c) => c,
        Err(_) => {
            let sanitized: Vec<u8> = s
                .as_bytes()
                .iter()
                .map(|&b| if b == 0 { b' ' } else { b })
                .collect();
            // Safety: all interior NUL bytes have been replaced above.
            unsafe { CString::from_vec_unchecked(sanitized) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_nul_encodes_ascii_and_cyrillic_with_trailing_zero() {
        assert_eq!(wide_nul(""), vec![0u16]);
        assert_eq!(wide_nul("AB"), vec![b'A' as u16, b'B' as u16, 0]);
        let ru = wide_nul("Привет");
        assert_eq!(*ru.last().unwrap(), 0);
        assert_eq!(String::from_utf16_lossy(&ru[..ru.len() - 1]), "Привет");
    }

    #[test]
    fn to_cstring_preserves_utf8_and_sanitizes_interior_nuls() {
        assert_eq!(to_cstring("hello").to_str().unwrap(), "hello");
        assert_eq!(to_cstring("Привет").to_str().unwrap(), "Привет");
        assert_eq!(to_cstring("a\0b\0c").to_str().unwrap(), "a b c");
    }
}
