//! `GameAssembly.dll` SHA256 build-fingerprint verification.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Verified SHA256 of Flight of the Swallow `GameAssembly.dll` (Unity 2021.3.45f2, metadata v31).
pub const EXPECTED_GAME_ASSEMBLY_SHA256: &str =
    "4be738e286e89af8bcccaa5255c46871ec2a9a98edd7599fadc3fcc910700550";

/// Compute lowercase hex SHA256 digest of a file on disk.
pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use core::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

/// Verify that `module_path` matches `expected_hex` (case-insensitive).
pub fn verify_game_assembly_sha256(
    module_path: &Path,
    expected_hex: &str,
) -> Result<String, String> {
    let actual = compute_file_sha256(module_path)?;
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(actual)
    } else {
        Err(format!(
            "GameAssembly.dll SHA256 mismatch: expected {expected_hex}, got {actual}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sha256_verify_accepts_match_and_rejects_mismatch() {
        let tmp = std::env::temp_dir().join("il2cpp_sys_sha256_test.bin");
        {
            let mut f = File::create(&tmp).unwrap();
            f.write_all(b"abc").unwrap();
        }
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            verify_game_assembly_sha256(&tmp, expected).unwrap(),
            expected
        );
        assert!(verify_game_assembly_sha256(&tmp, "0000").is_err());
        let _ = std::fs::remove_file(&tmp);
    }
}
