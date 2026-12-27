//! Recommended imports for safe, `#![deny(unsafe_code)]` Flight of the Swallow mods.

pub use crate::error::{HookError, SdkError};
pub use crate::game::perf::{BoehmGc, GcMode, GcTelemetry, ProfilerCategory, ProfilerRecorder};
pub use crate::game::proto::{Character, GameManager, Item, PlayerManager, Repository};
pub use crate::game::unity::{
    Behaviour, Camera, Component, GameObject, Rigidbody, Sprite, Transform, UnityObject, UnityType,
    WeakObject,
};
pub use crate::game::{MainThread, Quaternion, Vector3};
pub use crate::hooks::{HookGroup, HookHandle, HookManager};
pub use crate::plugin::{EarlyContext, Plugin, PluginContext, PluginMeta};
pub use crate::ui::{Color32, NativeTexture, Ui};
pub use crate::{error, export_plugin, info, warn};
