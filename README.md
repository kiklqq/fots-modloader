# fots-modloader

Native Rust IL2CPP modloader, SDK, and DX11 `egui` overlay host for **Flight of the Swallow** (Unity IL2CPP x64).

> **Compatibility:** Tested on **Flight of the Swallow v0.23**; no guarantee of compatibility with other game versions.
>
> *Unofficial project — not affiliated with, endorsed by, or associated with the original creator of Flight of the Swallow.*

## How It Works

- **Suspended launch (`FotS_Modded.exe`)** — spawns `Flight of the Swallow.exe` suspended, injects `modloader.dll`, and runs early pre-Unity hooks before resuming `UnityMain`.
- **Single-instance host (`modloader.dll`)** — owns the shared MinHook registry, `LdrRegisterDllNotification`, `GameAssembly.dll` SHA-256 check, main-thread task queue, structured logger, and DX11 `Present`/`WndProc` `egui` overlay (`F9` toggle, `T` quick-chat HUD).
- **Stable C ABI (`fots-modloader-abi` v1)** — loads `Mods/*.dll` plugins in `load_order` priority and exposes hooking, lifecycle events, logging, and immediate-mode UI tabs across DLL boundaries.
- **Pure-Rust IL2CPP SDK (`fots-modloader-sdk` + `fots-modloader-codegen`)** — provides typed `GameAssembly.dll` RVA/offset bindings, dynamic/virtual IL2CPP invocation, and `icf_shared` hook guards.

## Modding Scope

- **Covered:** native Win32/IL2CPP hooking & runtime patching, reading/mutating existing Unity & `Proto.*` state (characters, skins, animations, ragdolls, `Operable`/ActionWheel ops, items, doors, HDRP lighting), cloning/spawning existing in-game prefabs & templates, DX11 `egui` overlay tabs + 3D world-space HUD, GPU blitting of existing `Texture2D`/`Sprite` icons, and pre-Unity file/Registry redirection.
- **Not implemented:** injecting new custom Unity assets (custom AssetBundles, 3D meshes, textures, audio clips, or scenes) and C#/BepInEx-style managed plugins (native Rust / C ABI only).

## Installation

1. Download `FotS_Modded.exe` and `modloader.dll` from the **[Latest Release](https://github.com/kiklqq/fots-modloader/releases/latest)** and copy them into your `Flight of the Swallow` game folder (next to `Flight of the Swallow.exe`).
2. Drop mod DLLs into the `Mods/` folder.
3. Launch the game via **`FotS_Modded.exe`**. Press **`F9`** in-game to open the overlay.

## Mods

See [`fots-mods`](https://github.com/kiklqq/fots-mods) for the list of available mods.

## Building & Mod Authoring

- **Start from the example mod:** [`examples/minimal-mod/`](examples/minimal-mod/) shows a minimal `Mods/*.dll` plugin using `fots-modloader-abi` v1, `HostLog`, lifecycle callbacks, and an `F9` overlay tab.
- **Game & modding reference:** [`.agents/skills/fots-modding/`](.agents/skills/fots-modding/) documents v0.23 RVAs, field offsets, engine invariants, item catalogs, and SDK patterns.
- **Build from source:** `cargo build --release --workspace` (produces `target/release/modloader.dll` and `target/release/FotS_Modded.exe`).

## Tooling Used

Built with Rust, [MinHook](https://github.com/TsudaKageyu/minhook), [`egui`](https://github.com/emilk/egui) + `egui-directx11`, [Il2CppDumper](https://github.com/Perfare/Il2CppDumper), REA / `zword`, and Bun / TypeScript.

## License

[MIT](LICENSE)
