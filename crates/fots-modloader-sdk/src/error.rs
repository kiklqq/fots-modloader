//! Error types returned by the safe `fots-sdk` plugin, hook, and game APIs.

use core::fmt;

/// General error type for safe `fots-sdk` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdkError {
    /// The IL2CPP runtime or `HostApi` is not initialized yet.
    NotInitialized(&'static str),
    /// A managed Unity object was null or destroyed (`m_CachedPtr == 0`).
    DeadObject(&'static str),
    /// A filesystem or directory operation failed.
    Io(String),
    /// An IL2CPP invocation, lookup, or hook operation failed.
    Runtime(String),
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInitialized(what) => write!(f, "{what} is not initialized"),
            Self::DeadObject(what) => write!(f, "{what} is null or destroyed"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Runtime(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SdkError {}

impl From<String> for SdkError {
    fn from(msg: String) -> Self {
        Self::Runtime(msg)
    }
}

impl From<&str> for SdkError {
    fn from(msg: &str) -> Self {
        Self::Runtime(msg.to_string())
    }
}

impl From<std::io::Error> for SdkError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Error returned when creating, enabling, or disabling a native or RVA hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookError {
    /// Refused to hook an ICF-shared stub (`icf_shared == true`).
    IcfShared(usize),
    /// Target or detour pointer was null.
    NullPointer,
    /// Refused to hook RVA `0`.
    ZeroRva,
    /// Hook creation failed in `HostApi::hooks` or MinHook.
    CreateFailed(String),
    /// Hook enable failed.
    EnableFailed(String),
    /// Hook disable failed.
    DisableFailed(String),
}

impl fmt::Display for HookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IcfShared(rva) => {
                write!(
                    f,
                    "refusing to hook ICF-shared stub at RVA 0x{rva:X} (icf_shared == true)"
                )
            }
            Self::NullPointer => write!(f, "hook target or detour pointer is null"),
            Self::ZeroRva => write!(f, "refusing to hook zero RVA"),
            Self::CreateFailed(msg) => write!(f, "hook creation failed: {msg}"),
            Self::EnableFailed(msg) => write!(f, "hook enable failed: {msg}"),
            Self::DisableFailed(msg) => write!(f, "hook disable failed: {msg}"),
        }
    }
}

impl std::error::Error for HookError {}

impl From<HookError> for SdkError {
    fn from(err: HookError) -> Self {
        Self::Runtime(err.to_string())
    }
}
