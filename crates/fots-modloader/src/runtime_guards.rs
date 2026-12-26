//! Process-wide Unity/IL2CPP runtime stability guards installed by `fots-loader`.
//!
//! Currently guards:
//! - `MagicaCloth.ClothSetup::ChangeData(PhysicsTeam, ClothParams, ClothData)` (`RVA 0x1AA1DA0`,
//!   non-ICF):
//!   In the shipped IL2CPP Release build of Flight of the Swallow, `ClothSetup::ChangeData`
//!   checks `Application.isPlaying`, `MagicaPhysicsManager.IsInstance()`, and `team == null`,
//!   but omits `team.IsValid()` (`team.teamId >= 0` at `PhysicsTeam + 0x50`). When invoked on an
//!   uninitialized or disposed `PhysicsTeam` (`teamId == -1`, e.g., from
//!   `Proto.CharacterModel::CommitBreastsPhysics()`), `PhysicsManagerTeamData::SetDrag(-1, ...)`
//!   performs an unchecked `FixedNativeList<CurveParam>::set_Item(-1, ...)` write at
//!   `m_Buffer - 0x10`, overwriting the 8-byte Unity TLSF block header `*(m_Buffer - 8)` with
//!   `CurveParam.cval = 0.05f (0x3D4CCCCD)` and `useCurve = 0`. During `Application::Quit`,
//!   `MagicaPhysicsManager::OnDestroy` -> `PhysicsManagerTeamData::Dispose` -> `tlsf_free`
//!   then crashes with write AV `0xC0000005` at `UnityPlayer.dll+0xFCE79B`
//!   (`fault_addr = m_Buffer + 0x3D4CCCCC`).

use crate::host_api;
use core::ffi::c_void;
use fots_modloader_il2cpp::{Il2CppObject, MethodInfo};
use fots_modloader_sdk::log;
use fots_modloader_sdk::safety::guard_ffi;
use fots_modloader_sdk::unity::is_unity_object_alive;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// `MagicaCloth.ClothSetup::ChangeData(PhysicsTeam, ClothParams, ClothData)` (unique, non-ICF).
pub(crate) const RVA_CLOTH_SETUP_CHANGE_DATA: usize = 0x1AA1DA0;
/// `MagicaCloth.PhysicsTeam.teamId` (`protected int teamId`, verified at `0x181AF9567` / `0x181AA20A9`).
pub(crate) const OFF_PHYSICS_TEAM_TEAM_ID: usize = 0x50;

type FnClothSetupChangeData = unsafe extern "C-unwind" fn(
    this: *mut c_void,
    team: *mut c_void,
    param: *mut c_void,
    cloth_data: *mut c_void,
    method: *const MethodInfo,
);

static CLOTH_CHANGE_DATA_HOOK: AtomicU64 = AtomicU64::new(0);
static ORIG_CLOTH_CHANGE_DATA: AtomicUsize = AtomicUsize::new(0);
static BLOCKED_INVALID_TEAM_CALLS: AtomicU64 = AtomicU64::new(0);

/// Pure predicate matching `MagicaCloth.PhysicsTeam::IsValid()` (`teamId >= 0`) plus Unity
/// native-object liveness (`m_CachedPtr != null`).
#[inline]
pub(crate) fn should_allow_cloth_setup_change_data(
    team_cached_ptr_non_null: bool,
    team_id: i32,
) -> bool {
    team_cached_ptr_non_null && team_id >= 0
}

/// Inspect a raw `MagicaCloth.PhysicsTeam` pointer to verify it is alive and has `teamId >= 0`.
///
/// # Safety
/// When non-null, `team` must point to a valid `MagicaCloth.PhysicsTeam` (subclass of
/// `UnityEngine.MonoBehaviour`) with at least `OFF_PHYSICS_TEAM_TEAM_ID + 4` readable bytes.
#[inline]
pub(crate) unsafe fn is_valid_physics_team(team: *const c_void) -> bool {
    unsafe {
        if !is_unity_object_alive(team as *const Il2CppObject) {
            return false;
        }
        let team_id = *(team.cast::<u8>().add(OFF_PHYSICS_TEAM_TEAM_ID) as *const i32);
        should_allow_cloth_setup_change_data(true, team_id)
    }
}

unsafe extern "C-unwind" fn detour_cloth_setup_change_data(
    this: *mut c_void,
    team: *mut c_void,
    param: *mut c_void,
    cloth_data: *mut c_void,
    method: *const MethodInfo,
) {
    unsafe {
        let allow = guard_ffi("cloth_setup_change_data_guard", false, || {
            if is_valid_physics_team(team) {
                return true;
            }
            let count = BLOCKED_INVALID_TEAM_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
            if count == 1 || count.is_multiple_of(64) {
                let team_id = if team.is_null() {
                    i32::MIN
                } else {
                    *(team.cast::<u8>().add(OFF_PHYSICS_TEAM_TEAM_ID) as *const i32)
                };
                log::log_info(
                    "runtime_guard",
                    format!(
                        "blocked MagicaCloth.ClothSetup::ChangeData on invalid PhysicsTeam (team=0x{:X}, teamId={team_id}, count={count}) to prevent TLSF heap corruption",
                        team as usize
                    ),
                );
            }
            false
        });

        if !allow {
            return;
        }

        let orig_addr = ORIG_CLOTH_CHANGE_DATA.load(Ordering::Acquire);
        if orig_addr != 0 {
            let orig: FnClothSetupChangeData = core::mem::transmute(orig_addr);
            orig(this, team, param, cloth_data, method);
        }
    }
}

/// Install process-wide runtime stability guards through `fots-loader`'s central `HookApi`.
///
/// Intentionally remains armed through `Application::Quit` -> `OnDestroy` so late teardown
/// calls cannot corrupt Unity's TLSF allocator right before `MagicaPhysicsManager::OnDestroy`.
pub fn install_hooks() {
    if CLOTH_CHANGE_DATA_HOOK.load(Ordering::Acquire) != 0 {
        return;
    }
    let host = unsafe { &*host_api::host_api_ptr() };
    let mut orig: *mut c_void = core::ptr::null_mut();
    let handle = unsafe {
        (host.hooks.create_rva)(
            RVA_CLOTH_SETUP_CHANGE_DATA,
            0, // non-ICF unique method
            detour_cloth_setup_change_data as *mut c_void,
            &mut orig,
        )
    };
    if handle == 0 {
        log::log_warn(
            "runtime_guard",
            format!(
                "failed to hook MagicaCloth.ClothSetup::ChangeData (RVA 0x{:X})",
                RVA_CLOTH_SETUP_CHANGE_DATA
            ),
        );
        return;
    }
    ORIG_CLOTH_CHANGE_DATA.store(orig as usize, Ordering::Release);
    if unsafe { (host.hooks.enable)(handle) } != 0 {
        CLOTH_CHANGE_DATA_HOOK.store(handle, Ordering::Release);
        log::log_info(
            "runtime_guard",
            format!(
                "armed MagicaCloth.ClothSetup::ChangeData teamId>=0 guard (RVA 0x{:X})",
                RVA_CLOTH_SETUP_CHANGE_DATA
            ),
        );
    } else {
        let _ = unsafe { (host.hooks.remove)(handle) };
        ORIG_CLOTH_CHANGE_DATA.store(0, Ordering::Release);
        log::log_warn(
            "runtime_guard",
            "failed to enable MagicaCloth.ClothSetup::ChangeData guard hook",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fots_modloader_sdk::unity::UNITY_OBJECT_CACHED_PTR_OFFSET;

    #[repr(C)]
    struct FakePhysicsTeam {
        _header: [u8; UNITY_OBJECT_CACHED_PTR_OFFSET],
        cached_ptr: *const c_void,
        _mid: [u8; OFF_PHYSICS_TEAM_TEAM_ID - UNITY_OBJECT_CACHED_PTR_OFFSET - size_of::<usize>()],
        team_id: i32,
    }

    #[test]
    fn predicate_blocks_negative_team_id_and_dead_unity_object() {
        assert!(!should_allow_cloth_setup_change_data(false, 0));
        assert!(!should_allow_cloth_setup_change_data(false, 5));
        assert!(!should_allow_cloth_setup_change_data(true, -1));
        assert!(!should_allow_cloth_setup_change_data(true, i32::MIN));
        assert!(should_allow_cloth_setup_change_data(true, 0));
        assert!(should_allow_cloth_setup_change_data(true, 12));
    }

    #[test]
    fn raw_physics_team_inspector_reads_cached_ptr_and_team_id_at_exact_offsets() {
        let mut fake = FakePhysicsTeam {
            _header: [0; UNITY_OBJECT_CACHED_PTR_OFFSET],
            cached_ptr: 0x1234usize as *const c_void,
            _mid: [0; OFF_PHYSICS_TEAM_TEAM_ID
                - UNITY_OBJECT_CACHED_PTR_OFFSET
                - size_of::<usize>()],
            team_id: -1,
        };
        unsafe {
            assert!(!is_valid_physics_team(core::ptr::null()));
            assert!(
                !is_valid_physics_team((&raw const fake).cast::<c_void>()),
                "uninitialized teamId=-1 must be rejected before FixedNativeList[-1] write"
            );

            fake.team_id = 0;
            assert!(is_valid_physics_team((&raw const fake).cast::<c_void>()));

            fake.team_id = 7;
            assert!(is_valid_physics_team((&raw const fake).cast::<c_void>()));

            fake.cached_ptr = core::ptr::null();
            assert!(
                !is_valid_physics_team((&raw const fake).cast::<c_void>()),
                "destroyed UnityEngine.Object (m_CachedPtr == null) must be rejected"
            );
        }
    }
}
