---
name: fots-modding
description: Reverse-engineering and modding reference for Flight of the Swallow (v0.23, Unity 2021.3.45f2 IL2CPP x64). Use when writing or debugging native Rust mods with fots-modloader-abi/fots-modloader-sdk, looking up verified v0.23 GameAssembly.dll RVAs and field offsets, diagnosing IL2CPP/ragdoll/ActionWheel/MagicaCloth/HDRP issues, or looking up spawnable item/restraint/attachment IDs.
---

# Flight of the Swallow Modding & Reverse-Engineering Reference

> **Compatibility:** All RVAs, field offsets, item catalogs, and engine internals in this skill are verified against **Flight of the Swallow v0.23**. There is **no guarantee of compatibility** with other game versions — always re-dump and re-verify after any game update.

## Target Passport (v0.23)

| Property | Value |
| --- | --- |
| **Engine** | Unity `2021.3.45f2` (DirectX 11, HDRP) |
| **IL2CPP Metadata** | v31 (`0xFAB11BAF` — 118 images, 17,819 types, 118,962 methods, 91,500 fields) |
| **`GameAssembly.dll`** | PE32+ x64, `image_base = 0x180000000`, SHA-256 `4be738e2...0550` |
| **Modloader & SDK** | [`fots-modloader`](https://github.com/kiklqq/fots-modloader) (`FotS_Modded.exe` + `modloader.dll`, `fots-modloader-abi` v1, `fots-modloader-sdk`, `fots-modloader-il2cpp`, `fots-modloader-codegen`) |
| **Primary Gameplay Scene** | `level2` (`Actors`, ~3 GB `sharedassets2.assets`) |

## Ironclad Runtime Invariants

Violating any of these causes immediate crashes, silent no-ops, or corrupted game state:

1. **Never call IL2CPP before `il2cpp_init` or off the Unity main thread.** Calling IL2CPP during `fots_plugin_early_init`, from a DX11 `draw_tab` callback, or on an unattached worker thread crashes at `GameAssembly.dll+0x38C3FA` (`GetThreadStaticData` with null TLS). Queue UI actions onto `MainThreadQueue` and execute them in `PluginCallbacks::on_update`.
2. **Never hook an ICF-shared RVA (`icf > 1` / `icf_shared == true`).** MSVC `/OPT:ICF` folds unrelated methods (e.g. `0x42D2C0` has `icf=6012`!). Always verify `icf == 1` in `script.json` before hooking; `icf > 1` RVAs are **invoke-only**.
3. **Always include the trailing `method: *const MethodInfo` parameter** in every IL2CPP x64 `__fastcall` detour and forward it verbatim to the trampoline. Wrap every `extern "C"` callback in `guard_ffi`.
4. **Always use `invoke_dynamic_instance` for virtual C# methods.** Non-virtual `CachedMethod::invoke_instance` bypasses subclass overrides (e.g. `Proto.Door::StartOpen` skips `DoorPivoting` `0x7BBAE0` and `DoorAnimated` `0x7B8DC0`).
5. **Route all plugin logs through `HostLog`.** DLLs do not share `tracing` globals across PE boundaries; attach `HostLog` to `host.log` so everything lands in `Mods/logs/sdk/latest.log`.
6. **`Operable.operations (+0x368)` is an `Il2CppArray` (`T[]`), NOT `List<T>`.** And every custom `OperationTemplate` must keep `combo (+0x48)` / `children (+0x50)` / requirements non-null and set `bestOperatorOnly (+0x3C) = 1`, `allowEquivalents (+0x3D) = 0` to prevent duplicate ActionWheel entries.
7. **`SetControlModeCoro` (`0x784DD0`) is 1-frame async.** Defer `RagdollController::AddForce`, `KillVelocity`, and `ActivatePuppet` by at least 1 frame after `SwitchToRagdollMode` / `SwitchToAnimatedMode`.
8. **`MagicaCloth.ClothSetup::ChangeData` (`0x1AA1DA0`) crashes on `teamId < 0`** during character/scene teardown — `modloader.dll` installs a runtime guard; never bypass it.
9. **Check `is_unity_object_alive(ptr)` (`m_CachedPtr +0x10 != 0`)** before dereferencing any cached Unity object across frames or scene transitions.

## Quick Routing — Symptom / Task -> Reference

| What You Are Trying To Do / Debug | Open This Reference |
| --- | --- |
| Understand FotS game modes (Sandbox, Keyhunt `.tic`), scenes, saves, or third-party Unity middleware (`Grove`, `PuppetMaster`, `MagicaCloth`, `Obi`, `SECTR`) | [references/game-context.md](references/game-context.md) |
| Run Il2CppDumper / REA / `zword`, check ICF counts, debug x64 IL2CPP ABI, or triage a crash offset (`fault_addr - GameAssembly_base`) | [references/re-tooling-and-workflow.md](references/re-tooling-and-workflow.md) |
| Look up any of the **334 spawnable items** (Restraints, Keys, Weapons, Clothing, Containers, Misc), `AttachmentTemplate` names, character presets, 14 vitals traits, or player animation states | [references/catalog-items-and-attachments.md](references/catalog-items-and-attachments.md) |
| Understand suspended launch (`FotS_Modded.exe`), `LdrRegisterDllNotification`, DX11 `egui` overlay, cursor/input locking, GPU `Sprite` icon blitting, `timeScale` lock, or `PlayerPrefs`/file portability | [references/architecture-and-il2cpp.md](references/architecture-and-il2cpp.md) |
| Look up **exact verified v0.23 RVAs** (with `icf=1` vs invoke-only labels) and **field offsets** across all subsystems | [references/rvas-and-offsets-0.23.md](references/rvas-and-offsets-0.23.md) |
| Clone a `Proto.Character`, swap skins/hair, sync 17-bone ragdolls or `Shift` arms, fix twitchy `EyeAndHeadAnimator` head look, inject ActionWheel ops, implement Carry/Putdown, or drive vitals/gag speech | [references/character-ragdoll-operable.md](references/character-ragdoll-operable.md) |
| Spawn/equip/drop items safely (`(Clone)` stripping, `Item::SetOwner`, `destroyWhenUnworn`), sync virtual `DoorPivoting`/`DoorAnimated` & elevators, inspect `.sav` files, or hook Keyhunt `.tic` scripts | [references/items-doors-keyhunt.md](references/items-doors-keyhunt.md) |
| Fix FotS FPS bottlenecks (671 HDRP lights `ShadowUpdateMode::OnEnable` 2× FPS, `SECTR` shadow cull, `DetectOperables` churn, full native DLSS, Boehm incremental GC `>= 1.0 ms` slice) | [references/performance-and-hdrp.md](references/performance-and-hdrp.md) |
| Write a new standalone Rust mod (`Cargo.toml`, `fots_plugin_info`/`init`/`shutdown`, `HostApi`, `HookApi`, `UiApi`, `HostLog`, `invoke_dynamic_instance`, `fots-modloader-codegen`) | [references/sdk-mod-authoring.md](references/sdk-mod-authoring.md) |

## Reference Files Index

1. [references/game-context.md](references/game-context.md) — Game modes, directory/save/registry layout, scene lifecycle, and `Proto.*` + middleware subsystem map.
2. [references/re-tooling-and-workflow.md](references/re-tooling-and-workflow.md) — Il2CppDumper/REA/`zword` workflow, ICF verification, Windows x64 IL2CPP ABI, and crash offset triage table.
3. [references/catalog-items-and-attachments.md](references/catalog-items-and-attachments.md) — Full 334-item catalog (grouped by category), `AttachmentTemplate` carry slots, human character presets, 14 traits + 3 emotions, and `_PlayerController custom (generic)` animation layers.
4. [references/architecture-and-il2cpp.md](references/architecture-and-il2cpp.md) — Suspended boot lifecycle, `MagicaCloth` guard, DX11 `egui` + `WndProc`/cursor/input locking, GPU `Sprite` SRV previews, `timeScale`, and `fots-portable` redirection internals.
5. [references/rvas-and-offsets-0.23.md](references/rvas-and-offsets-0.23.md) — Complete verified v0.23 RVA tables (labeled `icf=1` vs invoke-only) and field offsets for every major class.
6. [references/character-ragdoll-operable.md](references/character-ragdoll-operable.md) — Character cloning, skin/hair swapping, 17-bone ragdoll sync, `Shift` limb control, twitch-free `EyeAndHeadAnimator`, `Operable`/ActionWheel, Carry/Putdown, vitals, and gag speech clarity.
7. [references/items-doors-keyhunt.md](references/items-doors-keyhunt.md) — Item spawn/equip/destroy pitfalls, virtual `DoorPivoting`/`DoorAnimated` dispatch, elevators, `.sav` format, and Keyhunt `.tic` scripts (`convo_starter`).
8. [references/performance-and-hdrp.md](references/performance-and-hdrp.md) — Empirical HDRP profiling (`F-01`..`F-07`), Smart Shadows recipe, native DLSS activation offsets, `DetectOperables` fix, and Boehm GC tuning.
9. [references/sdk-mod-authoring.md](references/sdk-mod-authoring.md) — End-to-end Rust mod authoring guide on `fots-modloader-abi` v1 + `fots-modloader-sdk`.
