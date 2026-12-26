# Reverse-Engineering Tooling, Workflow & Crash Triage

> Standardized RE workflow for **Flight of the Swallow v0.23** (`Unity 2021.3.45f2`, IL2CPP metadata v31, x64 `GameAssembly.dll`).

## 1. Target Binary Fingerprint (v0.23)

| Artifact | Value / Notes |
| --- | --- |
| Unity version | `2021.3.45f2` (DX11, HDRP) |
| IL2CPP metadata | **v31** (magic `0xFAB11BAF`: 118 images, 17,819 types, 118,962 methods, 91,500 fields, 22,998 string literals) |
| `GameAssembly.dll` | PE32+ x64, `image_base = 0x180000000`, SHA-256 `4be738e286e89af8bcccaa5255c46871ec2a9a98edd7599fadc3fcc910700550` |
| `Flight of the Swallow.exe` | PE32+ x64, SHA-256 prefix `623171...70a9` |
| `UnityPlayer.dll` | PE32+ x64, SHA-256 prefix `88c2ef...3218` |

> **Version guard:** `modloader.dll` verifies `GameAssembly.dll`'s SHA-256 hash before invoking runtime mod hooks. If the game updates past v0.23, re-run Il2CppDumper + `fots-modloader-codegen` and re-verify every hardcoded RVA and field offset.

## 2. Dumping IL2CPP Metadata

1. **Il2CppDumper (v6.7.46+)**
   - Inputs: `GameAssembly.dll` + `Flight of the Swallow_Data/il2cpp_data/Metadata/global-metadata.dat`.
   - Metadata v31 triggers Il2CppDumper's v31 -> v29 compatibility auto-switch cleanly and outputs:
     - `dump.cs` — Full C# class/struct/enum definitions with exact **field byte offsets** (`// 0x...`) and **method RVAs** (`// RVA: 0x...`).
     - `script.json` — Machine-readable `ScriptMethod[]` (`Address`, `Name`, `Signature`), `ScriptMetadata[]`, and `ScriptString[]`.
     - `il2cpp.h` — C struct headers for Ghidra / IDA / Binary Ninja import.
   - **Tip:** `dump.cs` is tens of megabytes. Search it with streaming tools (`rg`, `bun`, `python`), never by loading the whole file into a shell string.
2. **Il2CppInspectorRedux (2026.2+)**
   - Useful secondary cross-check for generic instantiations, vtable slot layouts, and complex struct alignment.
3. **Codegen (`fots-modloader-codegen`)**
   - Reads `dump.cs` + `script.json` to regenerate `crates/fots-modloader-sdk/src/generated/{types,offsets,rvas}.rs`.
   - Automatically computes **`icf_shared: bool`** by counting how many `ScriptMethod` entries share the same `Address` in `script.json`!

## 3. Static Disassembly & Decompilation (REA / `zword` / Ghidra / IDA)

- Load `GameAssembly.dll` at its default image base `0x180000000` (so `VA = 0x180000000 + RVA`) and apply `script.json` / `il2cpp.h` symbols.
- With **REA / `zword`** (or Ghidra/IDA/Binary Ninja), always decompile a method **before** hooking or calling it directly to confirm:
  1. **ICF uniqueness (`icf == 1`)** — see Section 4.
  2. **Hidden `MethodInfo*` parameter** — see Section 5.
  3. **Side effects & thread-safety** — e.g. whether the function allocates GC objects, starts a coroutine (1-frame async!), mutates static singletons, or fires C# delegates/events.
  4. **Virtual vs non-virtual dispatch** — e.g. `Door::StartOpen` is overridden by `DoorPivoting::StartOpen` and `DoorAnimated::StartOpen`; calling the base RVA directly bypasses subclass behavior!

## 4. Mandatory ICF Check Before Hooking

MSVC Link-Time Identical COMDAT Folding (`/OPT:ICF`) merges identical machine-code bodies from unrelated C# methods onto the **exact same RVA**!

- Example: `0x42D2C0` (`Proto.GameManager::SaveScene`) is shared by **6,012** distinct empty/stub methods (`icf=6012`)! Hooking it intercepts thousands of unrelated Unity/HDRP callbacks and corrupts arguments or crashes.
- Example: `0x2AD9AD0` (`Animator::SetBool` / `SetBoolString`, `icf=2`) or `0x2AE06E0` (`AudioSource::SetPitch` / `set_pitch`, `icf=2`).

**Verification rule (never skip):**
```bash
# Check how many ScriptMethod entries map to target RVA (e.g. 0x734D00)
bun -e '
const j = JSON.parse(require("fs").readFileSync("script.json", "utf8"));
const hits = j.ScriptMethod.filter(m => m.Address === 0x734D00);
console.log("count =", hits.length, hits.map(h => h.Name));
'
```
- `count === 1` (`icf_shared == false`): **Safe to hook** via `HookApi::create_rva` / `HookGuard::create_rva`.
- `count > 1` (`icf_shared == true`): **NEVER hook!** Safe only for **direct invocation** (`CachedRvaMethod` / `CachedMethod`). `modloader.dll` actively rejects `create_rva` when `icf_shared != 0`.

## 5. Windows x64 IL2CPP ABI (`__fastcall` + `MethodInfo*`)

Every IL2CPP-compiled C# method on Windows x64 uses Microsoft x64 `__fastcall` (`extern "C"` in Rust) with one extra trailing hidden argument:

| Method Kind | C / Rust Signature |
| --- | --- |
| Instance method `R Foo(A a, B b)` | `unsafe extern "C" fn(this: *mut Il2CppObject, a: A, b: B, method: *const MethodInfo) -> R` |
| Static method `R Bar(A a)` | `unsafe extern "C" fn(a: A, method: *const MethodInfo) -> R` |
| Value-type (`struct`) instance method | `this` is a pointer to the **unboxed** struct data (or boxed `+0x10` when invoked through interface/virtual thunk). |
| Structs `> 8` bytes (e.g. `Vector3` = 12 B, `Quaternion` = 16 B) | Passed/returned by hidden pointer on Windows x64 (`RCX`/`RDX` rules) — check the decompiled prologue (`_Injected` Unity internal calls explicitly take `*const Vector3` / `*mut Vector3`!). |

> **Never omit `method: *const MethodInfo`** in a detour signature — even if unused, forwarding it verbatim to the trampoline preserves generic/shared method resolution and stack alignment.

## 6. Runtime Logging, Profiling & Crash Triage

### Structured Logging (`HostLog`)
- Always route plugin logs through `HostLog` attached to `host.log` — never initialize a second file logger inside a plugin DLL (DLLs do not share `tracing` globals across PE boundaries).
- Log file: `Mods/logs/sdk/latest.log` (supports JSONL or text format, per-mod log levels, and dedup).
- In-game live profiling: install `fots-profiler` (`F9` -> Profiler tab) for frame times, Unity `ProfilerRecorder` stats, HDRP light/shadow counts, and Boehm GC metrics.

### Crash Offset Triage (`fault_addr - module_base`)
When the VEH handler or Windows crash log prints a faulting address, compute `RVA = fault_addr - GameAssembly_base` (or `UnityPlayer_base`) and look it up in `script.json` / disassembly:

| Symptom / Fault RVA | Root Cause | Fix |
| --- | --- | --- |
| `GameAssembly.dll+0x38C3FA` (access violation reading `[rax+...]` where `rax == 0`) | `il2cpp::vm::Thread::GetThreadStaticData` called on an unattached OS thread or **before `il2cpp_init`** (`TlsGetValue == NULL`). | Never call any IL2CPP API before `fots_plugin_init` / Unity main thread, or attach worker threads with `ThreadAttachGuard` only after `il2cpp_init`. |
| Crash inside `MagicaCloth.ClothSetup::ChangeData` (`0x1AA1DA0`) on scene unload / avatar destroy | `teamId < 0` during cloth teardown causes negative array indexing. | `modloader.dll` installs a runtime guard on `0x1AA1DA0` that short-circuits when `teamId < 0`; ensure custom cloth teardowns don't bypass it. |
| `AccessViolation` / silent no-op when calling `Door::StartOpen` via `CachedMethod` | Non-virtual `CachedMethod::invoke_instance` calls `Proto.Door::StartOpen` instead of `DoorPivoting` / `DoorAnimated` override. | Use `invoke_dynamic_instance` for all virtual C# methods! |
| `NullReferenceException` inside `OperationTemplate::UnpackCombo` | Custom `OperationTemplate` left `combo (+0x48)` or `children (+0x50)` null. | Clone a live prototype `OperationTemplate` via `Object::Instantiate` and populate empty arrays/lists instead of nulls. |
| Silent crash / memory corruption when indexing `Operable.operations (+0x368)` as `Il2CppList` | `Operable.operations` is an **`Il2CppArray`** (`T[]`), NOT `List<T>`! | Read/write it with `Il2CppArray` helpers (`length` at `+0x18`, elements at `+0x20`). |
| Instant `Actor` self-destruction after cloning a `Character` | `Actor.manualId (+0xC8)` stayed non-zero, causing `Actor::Awake` to detect duplicate UID `"sandy"` and `Destroy()` the clone. | Set `Actor.manualId (+0xC8) = 0` inside a pre-activation clone guard before `Awake` runs. |
| Ragdoll force / velocity ignored right after `SwitchToRagdollMode` | `SetControlModeCoro` (`0x784DD0`) finishes **1 frame asynchronously**. | Defer `AddForce`, `KillVelocity`, or `ActivatePuppet` by 1+ frame until ragdoll mode transition completes. |
| Remote head/eyes twitching or snapping back to forward | `RealisticEyeMovements.EyeAndHeadAnimator` fires `OnCannotGetTargetIntoView (+0x20)` / `OnTargetDestroyed (+0x28)` delegates or runs `useHeadJitter (+0x140)`. | Null both C# delegates, set `useHeadJitter = 0`, `updateType (+0x150) = 0`, `HeadComponent.animationType (+0x148) = 1` (`SmoothDamping`). |
| Game freezes / cursor stuck when overlay opens | Game `UIManager::RefreshEnableActions` (`0x86A240`) re-locks cursor or re-enables `PlayerActions`. | Use `modloader.dll`'s built-in `F9` / `UiApi` overlay and input lock hooks rather than calling `UnityEngine.Cursor` directly. |
