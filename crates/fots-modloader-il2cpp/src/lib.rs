//! Dynamic C ABI bindings to Unity IL2CPP (`GameAssembly.dll`) exports and core layouts.

pub mod api;
pub mod types;
pub mod verify;

pub use api::Il2CppApi;
pub use types::*;
pub use verify::{EXPECTED_GAME_ASSEMBLY_SHA256, compute_file_sha256, verify_game_assembly_sha256};
