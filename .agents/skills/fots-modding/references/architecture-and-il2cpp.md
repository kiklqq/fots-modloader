# Architecture, Boot Lifecycle, DX11 Overlay & Portability Internals

> Low-level engine lifecycle, modloader bootstrap, DX11 rendering, input gating, and Win32 I/O/Registry hooks for **Flight of the Swallow v0.23**.

## 1. Process Boot & IL2CPP Hook Timing

`FotS_Modded.exe` (`fots-modloader-injector`) launches `Flight of the Swallow.exe` in a **suspended** state (`CREATE_SUSPENDED`), injects `modloader.dll`, and resumes the main thread so early-init plugins can hook Win32 / `UnityPlayer.dll` APIs **before `UnityMain` executes**:

1. **Pre-Unity phase (`PLUGIN_FLAG_EARLY_INIT`)**
   - `modloader.dll` discovers `Mods/*.dll`, queries `fots_plugin_info()`, sorts ascending by `load_order`, and invokes `fots_plugin_early_init(host)` on plugins declaring `PLUGIN_FLAG_EARLY_INIT`.
   - At this point `GameAssembly.dll` is **NOT loaded yet** (`game_assembly_base() == 0`). Only OS/Win32/IAT hooks (e.g. `fots-portable` file & registry redirection) are valid.
2. **DLL Load Notification (`LdrRegisterDllNotification`)**
   - `modloader.dll` watches for `GameAssembly.dll` load, verifies its SHA-256 hash against the supported v0.23 fingerprint, and binds IL2CPP C exports (`il2cpp_init`, `il2cpp_domain_get`, `il2cpp_thread_attach`, etc.).
3. **`il2cpp_init` Gate & Runtime Init (`PLUGIN_FLAG_RUNTIME_INIT`)**
   - `modloader.dll` hooks `il2cpp_init` so runtime plugins (`fots_plugin_init(host)`) run **only after** IL2CPP metadata, VM threads, and GC are initialized.
   - Calling IL2CPP functions before `il2cpp_init` crashes at `GameAssembly.dll+0x38C3FA` (`GetThreadStaticData` with null TLS).
4. **Main-Thread Lifecycle Hooks**
   - `modloader.dll` owns the single hooks on:
     - `Proto.GameManager::Update` (`0x848930`, `icf=1`) -> drains `MainThreadQueue` and dispatches `PluginCallbacks::on_update(gm, dt)`.
     - `UnityEngine.SceneManagement.SceneManager::Internal_SceneLoaded` (`0x2B2BE80`, `icf=1`) -> `on_scene_loaded`.
     - `SceneManager::Internal_SceneUnloaded` (`0x2B2BF20`, `icf=1`) -> `on_scene_unloaded`.
     - `SceneManager::Internal_ActiveSceneChanged` (`0x2B2BDE0`, `icf=1`) -> `on_active_scene_changed`.
     - `UnityEngine.Application::Internal_ApplicationQuit` (`0x2AE2320`, `icf=1`) -> `on_application_quit`.
   - Plugins must register callbacks via `host.register_callbacks` instead of double-hooking `GameManager::Update`.

## 2. Runtime Safety Guards Installed by `modloader.dll`

- **`MagicaCloth.ClothSetup::ChangeData` (`0x1AA1DA0`, `icf=1`)**:
  - Vanilla FotS sporadically passes `teamId < 0` into `ClothSetup::ChangeData(PhysicsTeam, ClothParams, ClothData)` during dynamic character cloning or scene unload, triggering an out-of-bounds crash inside `MagicaCloth`.
  - `modloader.dll` guards `0x1AA1DA0` at runtime and safely returns early when `teamId < 0`.
- **Single Shared MinHook Registry (`HookApi`)**:
  - All plugins create/enable/disable RVA hooks via `HostApi::hooks` (`HookApi`), which enforces `icf_shared == 0`, prevents conflicting double-hooks on the same RVA, and cleanly unhooks on shutdown.

## 3. DX11 Overlay, Input Locking & GPU Texture Blitting

### DX11 `Present` / `WndProc` & `egui`
- `modloader.dll` hooks `IDXGISwapChain::Present` / `ResizeBuffers` and the Unity game window's `WndProc` to render a single shared `egui` (`egui-directx11`) overlay:
  - **`F9`** toggles the main tabbed mod window (each plugin registers a tab via `host.register_ui_tab`).
  - **`T`** (or custom overlay callbacks) supports lightweight HUDs such as quick-chat without opening the full `F9` window.
  - All `UiApi` calls run on the DX11 render thread; **NEVER call IL2CPP directly inside `draw_tab`** — instead read cached snapshots and enqueue mutations onto `MainThreadQueue` (`enqueue_main_thread`) to run on `GameManager::Update`!

### Cursor & Input Action Locking
When an overlay or chat input needs the mouse/keyboard, simply calling `Cursor.lockState` is insufficient because FotS's `UIManager` and `CameraController` overwrite it every frame:
- `Proto.UIManager::ShowCursor` (`0x86BC40`, `icf=1`) — hooked to capture the live `UIManager` instance and gate cursor visibility.
- `Proto.UIManager::RefreshEnableActions` (`0x86A240`, `icf=1`) — hooked to prevent FotS from re-enabling WASD/camera/ActionWheel while the overlay or chat bar holds focus.
- `Proto.CameraController::EnableActions` (`0x76CF10`, `icf=1`) — blocks camera look rotation while UI has focus.
- `UnityEngine.InputSystem.InputActionAsset::Disable` (`0x2551D10`, `icf=1`) — explicitly disables active input action maps when locking input.
- `UnityEngine.Cursor::{get_lockState, get_visible, set_lockState, set_visible}` (`0x2B0C200`, `0x2B0C230`, `0x2B0C260`, `0x2B0C2A0`, all `icf=1`).

### Live `Texture2D` / `Sprite` -> DX11 `ID3D11ShaderResourceView` Preview
Used by `fots-spawner` to render crisp in-game item icons inside `egui`:
1. On the Unity main thread, obtain the item's `Sprite`, then call:
   - `Sprite::get_texture` (`0x2B2F210`, `icf=1`) -> `Texture2D*`.
   - `Sprite::get_textureRect` (`0x2B2F140`) / `Sprite::GetOuterUVs` (`0x2B2EB50`) and `Texture::get_width` (`0x2B08820`) / `get_height` (`0x2B087E0`).
   - `Texture::GetNativeTexturePtr()` -> raw `ID3D11Texture2D*` (or `ID3D11ShaderResourceView*` on DX11 — verify via `QueryInterface` before wrapping).
2. Convert Unity bottom-left UV coordinates `(u0, v0, u1, v1)` to DX11/`egui` top-left coordinates: `v_top = 1.0 - v1`, `v_bottom = 1.0 - v0`.
3. Register the SRV with `egui-directx11` on the DX11 thread and keep the Unity `Texture2D` rooted/alive (or check `m_CachedPtr != 0`) to avoid dangling GPU views on scene unload.

## 4. `Time.timeScale` & Fast-Forward Control

- `UnityEngine.Time::set_timeScale` (`0x2B312A0`, `icf=1`) — sets global simulation time scale.
- `Proto.GameManager::SetFastForward` (`0x85A520`, `icf=1`) — FotS's built-in fast-forward toggle (used during long waits/restraint struggles).
- **Multiplayer invariant:** Hook both `0x2B312A0` and `0x85A520` when in a networked session to clamp `timeScale = 1.0` and block local fast-forward desyncs.

## 5. Portability: `PlayerPrefs` Registry & File I/O Redirection (`fots-portable`)

Running multiple game instances on one PC (e.g. local multiplayer testing) or keeping a clean portable install requires isolating both `My Documents` saves/configs and `HKCU` `PlayerPrefs`:

| Target | Mechanism | Details |
| --- | --- | --- |
| **File I/O (`Saves/`, `Settings/`, `Conversations/`)** | Early-init Win32 hooks + `GameAssembly.dll` / `UnityPlayer.dll` `kKernel32Functions` table (`0x3aa2520`) | Redirects `SHGetKnownFolderPath` / `SHGetFolderPathW` and kernel32 file APIs targeting `<MyDocuments>\My Games\Flight of the Swallow` into `Mods/data/portable/`. |
| **Unity `PlayerPrefs` (Registry)** | `UnityPlayer.dll` internal prefs read/write hooks (`0x6a0210` / `0x6a51c0`) or `Advapi32` `RegOpenKeyExW` / `RegCreateKeyExW` redirection | Isolates `HKCU\Software\...\Flight of the Swallow` into a per-instance JSON/file store under `Mods/data/portable/` so window size, audio, and `iherebyconfirmimanadult=true` never collide across instances. |
| **Startup ordering** | `PLUGIN_FLAG_EARLY_INIT` (`load_order` low, e.g. `10`) | Must install before `UnityMain` reads `PlayerPrefs` for the adult-confirmation dialog and graphics settings initialization; otherwise Unity resets settings or prompts on every launch. |
