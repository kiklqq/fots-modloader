# fots-modloader

Native Rust IL2CPP modloader, SDK, and DX11 `egui` overlay host for **Flight of the Swallow** (Unity IL2CPP x64).

> **Status:** Experimental prototype / proof of concept — not a production-grade project. Expect rough edges, bugs, and breaking changes.
>
> **Compatibility:** Tested on **Flight of the Swallow v0.23**; no guarantee of compatibility with other game versions.
>
> *Unofficial project — not affiliated with, endorsed by, or associated with the original creator of Flight of the Swallow.*

## Installation

1. Download `FotS_Modded.exe` and `modloader.dll` from the **[Latest Release](https://github.com/kiklqq/fots-modloader/releases/latest)** and copy them into your `Flight of the Swallow` game folder (next to `Flight of the Swallow.exe`).
2. Drop mod DLLs into the `Mods/` folder.
3. Launch the game via **`FotS_Modded.exe`**. Press **`F9`** in-game to open the overlay.

## How It Works

- **Custom launcher (`FotS_Modded.exe`)** — starts the game paused, loads `modloader.dll` before Unity initializes (so early hooks such as portable save/registry redirection work from the very first frame), then resumes the game.
- **Mod host & overlay (`modloader.dll`)** — manages shared function hooks (MinHook), verifies `GameAssembly.dll`, schedules Unity main-thread callbacks, writes unified logs, and renders the in-game DX11 `egui` overlay (`F9` menu, `T` chat HUD).
- **Plugin ABI (`fots-modloader-abi` v1)** — loads `Mods/*.dll` in `load_order` priority and exposes hooking, lifecycle events, logging, and overlay UI tabs across DLL boundaries.
- **Pure-Rust IL2CPP SDK (`fots-modloader-sdk` + `fots-modloader-codegen`)** — provides typed `GameAssembly.dll` bindings, virtual/dynamic IL2CPP method invocation, and safety guards against unsafe hook targets.

## Modding Scope

- **Covered:** native Win32/IL2CPP hooking & runtime patching, reading/mutating existing Unity & `Proto.*` state (characters, skins, animations, ragdolls, `Operable`/ActionWheel ops, items, doors, HDRP lighting), cloning/spawning existing in-game prefabs & templates, DX11 `egui` overlay tabs + 3D world-space HUD, GPU blitting of existing `Texture2D`/`Sprite` icons, and pre-Unity file/Registry redirection.
- **Not implemented:** injecting new custom Unity assets (custom AssetBundles, 3D meshes, textures, audio clips, or scenes) and C#/BepInEx-style managed plugins (native Rust / C ABI only).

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
