# fots-modloader

Mod loader, in-game **`F9`** overlay menu, and Rust modding SDK for **Flight of the Swallow**.

> **Status:** Experimental prototype / proof of concept — not a finished product. Expect rough edges, bugs, and breaking changes.
>
> **Compatibility:** Tested on **Flight of the Swallow v0.23** (Windows). No guarantee of compatibility with other game versions.

## Install

1. Download `FotS_Modded.exe` and `modloader.dll` from the **[Latest Release](https://github.com/kiklqq/fots-modloader/releases/latest)** and place them in your **Flight of the Swallow** folder (next to `Flight of the Swallow.exe`).
2. Drop any mod `.dll` files into the `Mods/` folder (create the folder if it doesn't exist).
3. Launch the game via **`FotS_Modded.exe`** and press **`F9`** in-game to open the mod menu.

Looking for mods? Browse the full list in **[`fots-mods`](https://github.com/kiklqq/fots-mods)**.

## What It Provides

- **Clean launcher (`FotS_Modded.exe`)** — loads mods automatically without modifying any original game files.
- **In-game overlay (`F9`)** — unified menu where installed mods register their tabs, plus a shared quick-chat HUD (`T`) and unified log viewer.
- **Mod compatibility** — coordinates hooks, game updates, and logging across multiple mods so they can run side by side without clashing.

## Screenshots

![ModLoader F9 overlay overview](docs/images/overlay-overview.jpg)

## For Mod Developers

- **Start here:** [`examples/minimal-mod/`](examples/minimal-mod/) is a minimal `#![deny(unsafe_code)]` `Mods/*.dll` template built with `fots-modloader-sdk` (safe `Plugin` trait, `Ui<'_>`, and `MainThread` game helpers — no raw ABI or IL2CPP boilerplate required).
- **Modding reference:** [`.agents/skills/fots-modding/`](.agents/skills/fots-modding/) contains game internals, item lists, and SDK usage patterns for v0.23.
- **What mods can do:** hook game functions, read/modify live game objects (characters, outfits, items, doors, animations, lighting), spawn existing prefabs, draw `F9` overlay UI tabs and world-space HUDs, and redirect files/registry before Unity starts.
- **Current limitations:** no custom Unity AssetBundle/mesh/audio injection yet, and no C#/BepInEx managed plugin host (native Rust / C ABI plugins only).

## Building from Source

Requires Rust (stable, `x86_64-pc-windows-msvc`):

```powershell
cargo build --release --workspace
# Outputs: target/release/modloader.dll and target/release/FotS_Modded.exe
```

---

*Unofficial project — not affiliated with, endorsed by, or associated with the original creator of Flight of the Swallow.*
