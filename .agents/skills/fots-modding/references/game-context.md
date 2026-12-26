# Flight of the Swallow (v0.23) — Game Context & Subsystem Map

> Reference for **Flight of the Swallow v0.23** (Unity `2021.3.45f2`, IL2CPP x64, HDRP on DirectX 11).

## 1. Game Overview & Modes

**Flight of the Swallow** is a 3D first/third-person sandbox and story-driven adventure set aboard a multi-deck ship (`level2` / `Actors`) with physically simulated characters, detailed clothing/restraint layering, dynamic ragdoll/IK, AI NPCs, and a scriptable dialogue/scenario engine.

| Mode | Entry Point | Core Loop & Scripting |
| --- | --- | --- |
| **Free Mode / Sandbox** | Main menu -> Free Mode | Open exploration aboard the ship with `Sandy` (default player), free item interaction, restraints, clothing, NPCs, and debug/spawner tools. |
| **Keyhunt & Custom Scenarios** | Main menu / in-world **Conversation Starter** (`Proto.ItemCustomConversation`, GUID `882a5234-3ab6-4ef8-b65a-e9d03178ab0f`, item `convo_starter`) | Driven by `.tic` dialogue/scenario scripts loaded from disk; runs stateful objectives (locked rooms, hidden keys, NPC encounters, timers, win/fail conditions). |

## 2. On-Disk Directory, Save & Config Layout

By default, Unity and the game split runtime files across three locations (which `fots-portable` redirects into `Mods/data/portable/` when installed):

| Data Type | Default Location | Notes |
| --- | --- | --- |
| **Game binaries & assets** | `<GameRoot>/Flight of the Swallow.exe`, `GameAssembly.dll`, `UnityPlayer.dll`, `Flight of the Swallow_Data/` | `sharedassets2.assets` (~3 GB) holds the main `Actors` (`level2`) character/prop assets. |
| **Mods & SDK logs** | `<GameRoot>/Mods/*.dll`, `Mods/logs/sdk/latest.log`, `Mods/data/<mod>/` | Loaded by `modloader.dll` via `FotS_Modded.exe`. |
| **Saves & `.tic` conversations** | `<MyDocuments>/My Games/Flight of the Swallow/` (`Saves/*.sav`, `Conversations/`, `Characters/`, `Settings/`) | `.sav` files are plain-text key/value & JSON-like state snapshots (doors, locks, items, actor states). |
| **Unity `PlayerPrefs`** | Windows Registry `HKCU\Software\<Company>\Flight of the Swallow` | Stores graphics/audio/UI prefs and the adult-confirmation flag (`iherebyconfirmimanadult=true`). |
| **Startup adult-confirm & settings reset** | Checked early during `UnityPlayer.dll` / boot sequence | `UnityPlayer.dll` reads `PlayerPrefs` (`0x6a0210` / `0x6a51c0`) before `GameManager` initializes; redirecting registry + `My Documents` requires an early-init (`PLUGIN_FLAG_EARLY_INIT`) hook before `UnityMain` runs. |

## 3. Scenes & Core Scene Lifecycle

| Scene | Role | Key Runtime Objects |
| --- | --- | --- |
| Main Menu (`level0` / `MainMenu`) | Title screen, mode selection, settings | `GameManager` exists, but gameplay `localPlayer` / `Actors` are not active yet (always gate multiplayer hosting or character probes on an active gameplay scene!). |
| Ship Gameplay (`level2` / `Actors`) | Primary playable world (~3 GB asset load) | `Proto.GameManager`, `Proto.PlayerManager`, `Proto.Repository`, `Proto.UIManager`, all `Proto.Character` actors, ~671 `Util.HDLight` ship lights, `SECTR` visibility sectors, doors, elevators, containers, and items. |

## 4. Major Code Subsystems

### `Proto.*` — Core Gameplay Namespace
- **`Proto.GameManager`**: Global singleton (`get_instance` `0x849990`), owns `localPlayer (+0x370)`, `defaultUiManager (+0x400)`, `lights (+0x478)`, `GetDialogueNode` (`0x837FE0`), `SetFastForward` (`0x85A520`), and main `Update` (`0x848930`).
- **`Proto.PlayerManager`**: Local player controller (`cameraController +0x310`, `debugMode +0x4ED`, `optimizeNpcs +0x53C`, controlled `Character`, input actions).
- **`Proto.Repository`**: Central registry for `attachmentTemplates (+0x70)`, sound templates (`breathingSounds +0x218`, `hitSounds +0x230`, `hitCommentSounds +0x238`), voice folders/pitch (`GetVoiceFolders` `0x8BC7D0`, `GetVoicePitch` `0x8BC9A0`), items, and character templates.
- **`Proto.Actor` -> `Proto.Item` -> `Proto.Character`**: Inheritance hierarchy where **every `Character` is also an `Item` and an `Operable`**. Items can contain other items (`contents`), attach to characters via `Attachment`s (`Item::AddSingleAttachment` `0x7DC840`), and expose context-sensitive interactions via `Operable.operations (+0x368)` shown on the **ActionWheel**.
- **`Proto.CharacterModel`**: Holds the 14 `Proto.Trait` vitals (`health`, `stamina`, `pleasure`, `sweat`, etc.), 3 `Proto.Emotion` values, skin splats (`SerializeSplats` / `DeserializeSplats`), body customization (`body +0x28`), and `allowChangingSkinMaterials (+0x35)`.
- **`Proto.BlendShapesController`**: Manages facial & body morph targets (`Rebuild` `0x717D30`, body `SkinnedMeshRenderer +0x50`).
- **`Proto.RagdollController`**: Bridges Unity animation and `RootMotion.Dynamics.PuppetMaster`, handling transitions (`SwitchToAnimatedMode`, `SwitchToRagdollMode`, async `SetControlModeCoro` `0x784DD0`), standing `Shift` arm control (`isUsingArms +0x5A5`, `bodyOverrideIndexes +0x4A0`), and force impulses (`AddForce` `0x89A900`, `KillVelocity` `0x8A96F0`).
- **`Proto.UIManager`**: Cursor lock/visibility (`ShowCursor` `0x86BC40`), input action gating (`RefreshEnableActions` `0x86A240`), ActionWheel, inventory windows, and floating/screen subtitles (`DisplaySubtitle` `0x8636A0`).
- **`Proto.Door` / `DoorPivoting` / `DoorAnimated` / `DoorHandle` & `Proto.Elevator`**: Interactive ship doors (polymorphic `StartOpen`/`StartClose` virtual methods) and multi-deck elevators.
- **`Proto.Dialogue.*` (TIC Engine)**: Parses `.tic` scripts (`DialogueDatabase`, `Node::CreateVoiceFile` `0x985DE0`) and drives conversations, choices, audio voice clips, and `CharacterSpeech` / gag garbling (`GetSpeechClarity` `0x734D00`, `IsGagged` `0x738B20`, `GarbleSpokenText` `0x72D6A0`).

### Third-Party Unity Middleware Shipped in `GameAssembly.dll`
| Subsystem | Namespace | Role & Modding Relevance |
| --- | --- | --- |
| **Grove AI / Behavior Trees** | `Grove.*`, `BehaviorDesigner.Runtime.*` | NPC AI (`Grove.Brain`), decision slots (`+0x68`), behavior trees (`BTBase::Print` log spam). Must be shut down (`Brain::Shutdown` `0xBFBE20`, `DisableBehavior` `0xC348B0`) on puppet/remote clones. |
| **FinalIK & PuppetMaster** | `RootMotion.FinalIK.*`, `RootMotion.Dynamics.PuppetMaster` | Full-body ragdoll physics (`muscles +0x78`, `OnLateUpdate` `0x613E50`), `FullBodyBipedIK`, `AimIK`, `LookAtIK`, `Grounder`. |
| **MagicaCloth (V1 & V2)** | `MagicaCloth.*`, `MagicaCloth2.*` | Hair, clothing, and soft-body physics. **Critical bug:** `MagicaCloth.ClothSetup::ChangeData` (`0x1AA1DA0`) crashes during teardown if `teamId < 0` unless guarded. |
| **Obi Rope / Physics** | `Obi.*` | Tethers and rope constraints (`ObiUpdaterAfterMagica` runs every physics step). |
| **RealisticEyeMovements** | `RealisticEyeMovements.EyeAndHeadAnimator` | Procedural head tracking, eye saccades, blinking, and eyelid control (`LookAtSpecificThing` `0xA0D3F0`, `Update1`/`Update2`). |
| **SECTR VIS / Audio** | `SECTR_*` | Portal-based room culling (`SECTR_CullingCamera`, `CullShadows +0x121`). |
| **Unity HDRP** | `UnityEngine.Rendering.HighDefinition.*` | DX11 High Definition Render Pipeline (`HDAdditionalLightData`, `HDAdditionalCameraData`, DLSS hooks, `ReflectionProbeUpdater`). |
