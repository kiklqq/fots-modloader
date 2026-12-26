# Items, Attachments, Doors, Elevators, Saves & Keyhunt `.tic` Scripts

> Gameplay world-object internals and gotchas for **Flight of the Swallow v0.23**.

---

## 1. Item Instantiation, Naming Normalization & Ownership

### `(Clone)` Suffixes & `SpawnerCloneGuard`
- Instantiating any `Proto.Item` via `UnityEngine.Object::Instantiate` (`0x2B24F20`) appends `"(Clone)"` to its Unity `Object.name` (e.g. `armbinder(Clone)`).
- Always normalize item template IDs by stripping trailing `(Clone)` suffixes and lowercasing/trimming before comparing against catalog IDs or network entity tables.
- When spawning items programmatically (e.g. from `fots-spawner` or remote sync), wrap `Instantiate` in a `SpawnerCloneGuard` / suppression flag so item-creation hooks do not echo-broadcast freshly synced items or treat prefab clones as uninitialized world duplicates.

### Dropping, Equipping & `Item::SetOwner` (`0x7F16F0`)
- **`Proto.Item::DropAt` (`0x7E16C0`, `icf=1`)**: Places an item into world space, detaches it from containers/hands, and re-enables world physics/colliders.
- **`Proto.Item::SetOwner` (`0x7F16F0`, `icf=1`)**: Transfers an item's owner (used for equipping clothing/restraints, picking up items, and `"Put on"` held-item peer interactions).
- **Detached attachment cleanup:** When unequipping or transferring a restraint/wearable, stale entries can linger in `Item.containedAttachments (+0x448)` or `Item.bodyOverrideAttachments (+0x450)`. Call `Item::RemoveSingleAttachment` (`0x7EFFC0`), `Item::ResetPhysicConstraints` (`0x7F0C00`), `Item::ResetBodyOverrideLayersWeights` (`0x7F0820`), and `Item::RecalculateIKTargets` (`0x7EBEE0`) / `RecalculatePhysicConstraints` (`0x7EC4B0`) as needed so limbs do not stay pinned.

### `destroyWhenUnworn (+0x3E0)` & `markedForDestroy`
- Certain internal or temporary wearables set **`Item.destroyWhenUnworn (+0x3E0) = 1`** (causing FotS to flag `markedForDestroy` and `Destroy()` the item the moment it leaves a character's worn slots).
- **Modding pitfall:** If you strip or swap clothing/restraints onto a remote clone or transfer an item between players, check `destroyWhenUnworn (+0x3E0)` first — otherwise unequipping destroys the object mid-transfer and leaves a dangling `Il2CppObject*` (`m_CachedPtr == 0`).

---

## 2. Virtual Door Dispatch (`DoorPivoting` / `DoorAnimated`) & Elevators

### Critical Pitfall: Virtual vs. Non-Virtual `Door::StartOpen` / `StartClose`
Ship doors inherit from `Proto.Door`, with two primary concrete subclasses:
- **`Proto.DoorPivoting`** — hinged doors (`DoorPivoting::StartOpen` `0x7BBAE0`, `icf=1`).
- **`Proto.DoorAnimated`** — sliding/bulkhead doors (`DoorAnimated::StartOpen` `0x7B8DC0`, `icf=1`).

> **NEVER invoke `Proto.Door::StartOpen` or `StartClose` via non-virtual `CachedMethod::invoke_instance`!**
> `CachedMethod::invoke_instance` binds directly to the base `Proto.Door` method body and completely bypasses `DoorPivoting` / `DoorAnimated` overrides — causing doors (such as Ship Door `1503`) to appear silently broken or refuse to open remotely.
>
> **Always use `fots_modloader_sdk::invoke_dynamic_instance`** so IL2CPP resolves the concrete runtime vtable override (`DoorPivoting` vs `DoorAnimated`) automatically!

### Door Handles & Locks
- Ship doors expose `DoorHandle` interactables and lock codes matching the 9 cataloged key items (see [catalog-items-and-attachments.md](catalog-items-and-attachments.md)).
- Always guard door/elevator sync hooks with an inbound `SuppressGuard` so applying a remote door state does not re-trigger outbound open/close packets.

### Elevators (`Proto.Elevator`)
- Multi-deck ship elevators maintain target deck / moving state and door interlocks.
- Sync floor-call commands and cabin movement state rather than fighting the elevator's local physics transform every frame; if syncing players riding an elevator, keep player positions anchored cleanly to avoid clipping through the moving floor.

---

## 3. Save Files (`.sav`) & Unlocking Doors

- Saves live in `<MyDocuments>/My Games/Flight of the Swallow/Saves/*.sav` (or `Mods/data/portable/Saves/` under `fots-portable`).
- FotS `.sav` files are **plain-text** structured state dumps containing actor positions, inventory contents, worn restraints, and door lock states.
- Inspecting a `.sav` file is one of the fastest ways to verify persistent `GuidComponent` IDs (`guid +0x18`, `serializedGuid +0x28`), lock codes, and item instance IDs without attaching a debugger.

---

## 4. Keyhunt Mode & `.tic` Dialogue/Scenario Scripts

- **Conversation Starter (`Proto.ItemCustomConversation`)**:
  - In-world item ID: `convo_starter` (GUID **`882a5234-3ab6-4ef8-b65a-e9d03178ab0f`**).
  - Watches `<MyDocuments>/My Games/Flight of the Swallow/Conversations/` via `ItemCustomConversation::WatchFiles` (`0x80EFA0`) and `DialogueDatabase::WatchFiles` (`0x9829F0`) to hot-reload custom `.tic` scenarios.
- **`.tic` Script Engine (`Proto.Dialogue.*`)**:
  - `.tic` files define dialogue trees, conditional branches, inventory/key checks, item spawns, door locks/unlocks, and objective flags for modes like **Keyhunt** and custom RP scenarios.
  - Nodes can reference voice lines resolved at runtime via `Proto.GameManager::GetDialogueNode` (`0x837FE0`) -> `Proto.Dialogue.Node::CreateVoiceFile` (`0x985DE0`) -> `VoiceFile.clip (+0x10)`.
  - **Performance note:** The vanilla `WatchFiles` methods (`0x9829F0`, `0xBF8B50`, `0x80EFA0`) poll the filesystem repeatedly during gameplay; `fots-profiler` can suppress or throttle them when hot-reloading `.tic` scripts is not needed.
