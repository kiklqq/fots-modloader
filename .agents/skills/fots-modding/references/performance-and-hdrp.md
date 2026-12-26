# Performance, HDRP Rendering, Smart Shadows, DLSS & Boehm GC

> Consolidated empirical profiling findings (`run-1` through `run-v3`, Findings F-01 through F-15) for **Flight of the Swallow v0.23** (`Unity 2021.3.45f2`, DX11 HDRP).

---

## 1. Frame Budget Anatomy & Root Bottlenecks

In vanilla `level2` (`Actors`), FotS is heavily CPU- and draw-call-bound (~35–50 FPS on high-end hardware) due to four stacked bottlenecks:

| ID | Subsystem | Root Cause | Measured Impact |
| --- | --- | --- | --- |
| **F-01** | **HDRP Ship Lights (`GameManager.lights +0x478`)** | **671** ship lights (`Util.HDLight[]`) have `m_ShadowUpdateMode (+0x160) = EveryFrame (0)`, re-rendering thousands of static shadow draw calls every frame. | Switching static lights to **`ShadowUpdateMode::OnEnable (1)`** eliminates **~7,442 draw calls/frame** -> **1.85×–2.0× FPS gain** (single biggest win!). |
| **F-02** | **4 Chained Physics/Cloth Solvers** | Every physics tick sequentially runs `PuppetMaster` -> `MagicaCloth` V1 -> `MagicaCloth2` -> **unculled `ObiUpdaterAfterMagica`** even for distant/idle actors. | Heavy main-thread & worker-thread contention when multiple characters are active. |
| **F-03** | **`SECTR_CullingCamera::_ShadowCull` (`0xB4C070`)** | When `SECTR_CullingCamera.CullShadows (+0x121)` is off or misconfigured, `_ShadowCull` spends **~1.0–1.5 ms/frame** un-culling 300–600 off-sector shadow casters. | Enabling `CullShadows (+0x121)` / proper sector culling reclaims >1 ms CPU/frame. |
| **F-04** | **`ReflectionProbeUpdater::Refresh` (`0x8BAC60`)** | Periodic full cubemap probe refreshes spike frame time noticeably during ship traversal. | Throttle or defer refreshes during movement. |
| **F-05** | **`Proto.Character::DetectOperables` (`0x727EB0`)** | Vanilla `DetectOperables` sets `Character.operableHasChanged (+0xB08) = true` unnecessarily every frame even when `operableOfInterest (+0xAF8)` and `closestColliderToFocus (+0xB00)` did not change, causing UI/ActionWheel rebuild churn. | Hook `0x727EB0` to preserve `operableHasChanged = false` when target operable & collider are unchanged. |
| **F-06** | **Log & File-Watcher Spam** | `UnityEngine.DebugLogHandler::Internal_Log` (`0x2AE9200`), `Grove.BTBase::Print` (`0xBF1D30`), and `WatchFiles` (`0x9829F0`, `0xBF8B50`, `0x80EFA0`) allocate managed strings & hit disk continuously. | Filtering redundant logs and throttling `WatchFiles` eliminates steady GC allocation pressure. |
| **F-07** | **`sharedassets2.assets` (~3 GB)** | `level2` (`Actors`) packs massive uncompressed/monolithic character and prop assets into `sharedassets2.assets`. | Explains the multi-second initial scene load stall; never assume the game hung during `level2` transition. |

---

## 2. Smart Shadows Recipe (1.85×–2.0× FPS Silver Bullet)

Walk `Proto.GameManager.lights` (`GameManager +0x478`, `Il2CppArray` of `Util.HDLight`):
- Each entry has `sd (+0x10)` (`UnityEngine.Light`) and `hd (+0x18)` (`HDAdditionalLightData`).
- Call `HDAdditionalLightData::set_shadowUpdateMode` (`0x2824EC0`, `icf=1`) with `1` (`ShadowUpdateMode.OnEnable`) on static ship lights (leaving dynamic/player-attached lights at `0` `EveryFrame`), and optionally tune:
  - `HDAdditionalLightData::SetShadowResolutionOverride` (`0x2824DE0`) + `SetShadowResolution` (`0x2824E50`)
  - `HDAdditionalLightData::set_fadeDistance` (`0x282A4C0`) & `set_shadowFadeDistance` (`0x2824B50`)
  - `HDAdditionalLightData::set_volumetricDimmer` (`0x282C2B0`)
- Always check `m_AlwaysDrawDynamicShadows (+0x164)` if a light forces per-frame shadow draws.

---

## 3. Enabling Full Native HDRP DLSS at Runtime

FotS v0.23 ships with Unity HDRP DLSS compiled in, but disabled in both the pipeline asset and camera data. Activating DLSS requires flipping **both** objects:

1. **Global Pipeline Asset (`HDRenderPipeline.m_Asset +0x890` -> `HDRenderPipelineAsset`):**
   - `m_RenderPipelineSettings.dynamicResolutionSettings.enabled` at **`+0x144`** (`+0x20 + 0x124`) = `1`
   - `m_RenderPipelineSettings.dynamicResolutionSettings.enableDLSS` at **`+0x146`** (`+0x144 + 0x02`) = `1`
2. **Active Camera (`HDAdditionalCameraData`):**
   - `allowDynamicResolution (+0x9E)` = `1`
   - `allowDeepLearningSuperSampling (+0xA9)` = `1`
   - `deepLearningSuperSamplingUseCustomQualitySettings (+0xAA)` = `1`
   - `deepLearningSuperSamplingQuality (+0xAC)` (`uint32_t`: `0`=MaxPerf, `1`=Balanced, `2`=MaxQuality, `3`=UltraPerf)
   - `deepLearningSuperSamplingUseCustomAttributes (+0xB0)` = `1`
   - `deepLearningSuperSamplingUseOptimalSettings (+0xB1)` = `1`
   - Verify activation by reading `cameraCanRenderDLSS (+0xB8)` (must become `1` on NVIDIA RTX GPUs with `nvngx_dlss.dll` present).
   - Optional: set `antialiasing (+0x48) = 0` (`None`) since DLSS replaces TAA.

---

## 4. Boehm Incremental GC Tuning (`il2cpp_gc_*` PE Exports)

Unity 2021.3 IL2CPP uses the Boehm-Demers-Weiser GC exposed via native `GameAssembly.dll` C exports:
- `il2cpp_gc_collect`, `il2cpp_gc_collect_a_little`, `il2cpp_gc_disable`, `il2cpp_gc_enable`, `il2cpp_gc_is_incremental`, `il2cpp_gc_get_used_size`, `il2cpp_gc_get_heap_size`, `il2cpp_gc_set_max_time_slice_nanos`.
- **Empirical finding:** Setting the incremental slice too tiny causes `GC_max_retries = 1` fallback into full stop-the-world collections! Keep the incremental time slice **`>= 1.0 ms` (`1_000_000 ns`)** so incremental marking completes smoothly without hitching.
- Monitor collection counts via `System.GC::CollectionCount` (`0x1DE9B70`, `icf=1`) and Unity `ProfilerRecorder` (`0x2AFF980`..`0x2AFFDA0`).
- **Rule for mods:** Minimize per-frame managed allocations (`create_il2cpp_string`, boxed `Il2CppObject`s, `Object::FindObjectsOfType` scans). Cache `Il2CppClass*`, `MethodInfo*`, and `GcHandle` references once and poll scene scans at low cadence (e.g. 0.5–2 Hz) instead of every frame.
