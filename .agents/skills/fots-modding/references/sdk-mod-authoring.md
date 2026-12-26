# Authoring Mods with `fots-modloader-abi` & `fots-modloader-sdk`

> Practical guide to building a standalone `Mods/<your_mod>.dll` plugin for **Flight of the Swallow v0.23** on top of [`fots-modloader`](https://github.com/kiklqq/fots-modloader).

---

## 1. Standalone `Cargo.toml` Setup

Every mod compiles as a Windows x64 `cdylib` and pulls the three SDK crates directly from `fots-modloader`:

```toml
[package]
name = "fots-my-mod"
version = "0.1.0"
edition = "2021"

[lib]
name = "my_mod"
crate-type = ["cdylib"]

[dependencies]
fots-modloader-abi = { git = "https://github.com/kiklqq/fots-modloader" }
fots-modloader-il2cpp = { git = "https://github.com/kiklqq/fots-modloader" }
fots-modloader-sdk = { git = "https://github.com/kiklqq/fots-modloader" }
```

Build with `cargo build --release` and copy `target/release/my_mod.dll` into `<GameRoot>/Mods/`. Launch via `FotS_Modded.exe`.

---

## 2. Plugin Entry Points (`fots-modloader-abi` v1)

Export up to four `#[no_mangle] extern "C"` symbols (see `examples/minimal-mod/src/lib.rs` in `fots-modloader` for a complete compiling template):

| Export | Required | When Called & Rules |
| --- | --- | --- |
| `fots_plugin_info() -> *const PluginInfo` | **Yes** | Immediately on DLL load. Declares `abi_version: FOTS_ABI_VERSION` (`1`), `flags` (`PLUGIN_FLAG_EARLY_INIT` / `PLUGIN_FLAG_RUNTIME_INIT`), `load_order` (lower loads first; default `100`), `name`, `version`. |
| `fots_plugin_early_init(host: *const HostApi) -> i32` | Only if `PLUGIN_FLAG_EARLY_INIT` | **Before `UnityMain`** and before `GameAssembly.dll` loads. Only OS/Win32/IAT hooks allowed; **never touch IL2CPP here**. Return `1` on success. |
| `fots_plugin_init(host: *const HostApi) -> i32` | Only if `PLUGIN_FLAG_RUNTIME_INIT` | After `GameAssembly.dll` SHA-256 verification and `il2cpp_init`. Attach `HostLog`, call `Il2CppApi::init_global((host.game_assembly_base)())`, install RVA hooks, register lifecycle callbacks & `F9` UI tabs. Return `1` on success. |
| `fots_plugin_shutdown()` | Optional | On game exit. Unregister/cleanup resources and call `HOST_LOG.detach()`. |

```rust
static HOST_LOG: HostLog = HostLog::new("my-mod");

static PLUGIN_INFO: PluginInfo = PluginInfo {
    abi_version: FOTS_ABI_VERSION,
    flags: PLUGIN_FLAG_RUNTIME_INIT,
    load_order: 100,
    name: c"My Mod".as_ptr(),
    version: c"0.1.0".as_ptr(),
};

#[no_mangle]
pub extern "C" fn fots_plugin_info() -> *const PluginInfo {
    &PLUGIN_INFO
}
```

> **Cross-DLL Logging Invariant:** Never spin up your own file logger inside a plugin DLL. Always use `static HOST_LOG: HostLog = HostLog::new("my-mod");` and call `HOST_LOG.attach(host.log)` in `fots_plugin_init`. All logs unify into `Mods/logs/sdk/latest.log`.

---

## 3. Lifecycle Callbacks & Main-Thread Queue

Register main-thread hooks via `(host.register_callbacks)(&callbacks)` instead of double-hooking `GameManager::Update` (`0x848930`):

- `PluginCallbacks::on_update(gm_ptr, dt_secs, user_data)` — runs on the Unity main thread inside `Proto.GameManager::Update`.
- `on_scene_loaded`, `on_scene_unloaded`, `on_active_scene_changed` — scene lifecycle hooks.
- `on_application_quit` — clean teardown before process exit.
- Wrap **every** `extern "C"` callback body in `fots_modloader_sdk::safety::guard_ffi("my_mod::fn", default_ret, || { ... })` so Rust panics never unwind across FFI into Unity/C++.
- From DX11 UI callbacks or background threads, push closures via `enqueue_main_thread` and drain them on `on_update`.

---

## 4. Calling IL2CPP Methods Safely

| Pattern | When to Use | Example |
| --- | --- | --- |
| **Typed Unity wrappers (`fots_modloader_sdk::unity::*`)** | High-level access to `GameManager`, `PlayerManager`, `ProtoCharacter`, `GameObject`, `Transform`, `Component`, `Behaviour`, `Object`, `Resources`, `is_unity_object_alive` | `GameManager::instance()?`, `Object::find_objects_of_type::<ProtoCharacter>(true)?` |
| **`CachedRvaMethod` / `CachedMethod`** | Non-virtual static or instance methods (`icf=1` or `icf>1` — invoke-only is always safe!) | `METHOD_IS_GAGGED.call0(character_ptr)` |
| **`invoke_dynamic_instance`** | **MANDATORY for virtual/overridden C# methods** (e.g. `Proto.Door::StartOpen` -> `DoorPivoting` / `DoorAnimated`) | `invoke_dynamic_instance(door_ptr, b"StartOpen\0", &mut args)` |
| **Field reads/writes** | Verified `generated::offsets::*` constants | `read_ptr`, `read_string_field`, `write_ref_field`, `Il2CppArray`, `Il2CppList`, `Il2CppDict` |
| **Strings & GC handles** | Passing/reading C# `System.String` or pinning managed objects across frames | `create_il2cpp_string`, `read_il2cpp_string`, `GcHandle` |

> Always check `is_unity_object_alive(ptr)` (checks `m_CachedPtr (+0x10) != 0`) before touching any cached `UnityEngine.Object*` across frames or scene loads.

---

## 5. Installing Custom RVA Hooks (`HookApi`)

Use `host.hooks` (`HookApi::create_rva` / `enable` / `disable`) or `HookGuard::create_rva` with generated `rvas::*` metadata:

```rust
let hook_api = &*host.hooks;
let rva = fots_modloader_sdk::generated::rvas::proto::character::IS_GAGGED;
assert!(!rva.icf_shared, "NEVER hook an ICF-shared RVA!");
let mut orig: *mut c_void = core::ptr::null_mut();
let handle = (hook_api.create_rva)(rva.rva, u8::from(rva.icf_shared), my_detour as *mut c_void, &mut orig);
if handle > 0 {
    (hook_api.enable)(handle);
}
```

- Always declare the trailing `method: *const MethodInfo` argument in every IL2CPP detour and forward it to the original trampoline!
- Always use a thread-local reentrancy / `SuppressGuard` whenever your own code calls a method that you also hook (prevents infinite recursion and network echo loops).

---

## 6. Rendering Overlay UI (`UiApi`)

Register a tab inside the `F9` DX11 `egui` window:
```rust
(host.register_ui_tab)(c"My Mod".as_ptr(), draw_tab, core::ptr::null_mut());
```
- `draw_tab(ui: *mut c_void, api: *const UiApi, user_data: *mut c_void)` runs on the **DX11 render thread**.
- Use `(api.heading)`, `(api.label)`, `(api.button)`, sliders/checkboxes/text inputs via `to_cstring(...)`.
- For lightweight always-on HUDs (like quick-chat or floating badges), use `host`'s overlay / quick-chat HUD callbacks instead of forcing the `F9` panel open.
- **NEVER call IL2CPP APIs inside `draw_tab`!** Read atomics / mutex-guarded snapshots populated by `on_update`, and push user button clicks into a command queue consumed by `on_update`.

---

## 7. Regenerating Bindings with `fots-modloader-codegen`

When a new version of Flight of the Swallow ships:
1. Run Il2CppDumper on the updated `GameAssembly.dll` and `global-metadata.dat` to produce `dump.cs` and `script.json`.
2. Run `fots-modloader-codegen` against the new `dump.cs` + `script.json` to regenerate `crates/fots-modloader-sdk/src/generated/{types,offsets,rvas}.rs` (automatically refreshing `icf_shared` flags).
3. Update the `GameAssembly.dll` SHA-256 allowlist in `fots-modloader` and re-run `cargo test --workspace` + verify any manual RVAs/offsets in your mod.
