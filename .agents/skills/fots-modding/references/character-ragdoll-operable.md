# Character Cloning, Ragdoll Physics, Eye/Head Look, ActionWheel & Carry

> Battle-tested recipes for manipulating `Proto.Character` clones, `PuppetMaster` ragdolls, `EyeAndHeadAnimator`, `Operable` ActionWheel entries, and carrying in **Flight of the Swallow v0.23**.

---

## 1. Cloning a `Proto.Character` Safely (`LocalCharCloneGuard`)

Cloning `localChar` (usually `Sandy`) via `UnityEngine.Object::Instantiate` triggers several immediate `Awake()` side effects that will destroy or corrupt the clone unless guarded **before activation**:

1. **Duplicate UID Self-Destruct (`Actor.manualId +0xC8`)**
   - `Actor::Awake` checks if another live actor owns the same manual UID (`"sandy"`). If `manualId != 0`, it immediately destroys the newly instantiated clone!
   - **Fix:** Write `Actor.manualId (+0xC8) = 0` inside the clone guard so `Awake` assigns a fresh unique ID.
2. **Disable AI (`Grove.Brain` & `BehaviorDesigner`)**
   - Call `Grove.Brain::Shutdown` (`0xBFBE20`) / `SetUpdateMode` (`0xBFBC30`) and `Behavior::DisableBehavior` (`0xC348B0`, invoke-only) on the clone, and clear `Brain.slots (+0x68)` so the remote avatar never wanders or triggers NPC dialogue.
3. **Pristine Skin Snapshot & `BlendShapesController::Rebuild`**
   - When changing a clone's preset (`Virginia`, `Kate`, etc.), clone the source `CharacterTemplate` first (`Object::Instantiate`), capture a pristine skin material snapshot before mutating, keep `CharacterModel.allowChangingSkinMaterials (+0x35)` properly configured, and call `Proto.BlendShapesController::Rebuild` (`0x717D30`) so `wrappers (+0x38)` rebind to `smrBody (+0x50)`.
   - Never mutate shared `PhysicMaterial` assets or unset `CharacterModel.templateSet (+0x200)`.
4. **Hair / Eyebrow / Eyelash Swap (`Proto.ItemKit::Unpack` `0x8142C0`)**
   - Hidden hair/face items have `Item.displayedOnScreen == 0`.
   - If a preset's `initialItemKits` contains mixed kits (hair + clothes), clone the `ItemKit`, set `makeNonPersistent = true`, and mask `ItemKitEntry.inUse = 0` on non-hair entries before calling `ItemKit::Unpack`.
   - After unpacking hair/face items, disable `Operable.available (+0x308) = 0` and disable every child `UnityEngine.Collider` (`0x2B94590`) on hidden worn items so hair never intercepts `DetectOperables` raycasts.

---

## 2. Ragdoll Physics, 17-Bone Sync & 1-Frame Async `SetControlModeCoro`

### 1-Frame Async `SetControlModeCoro` (`0x784DD0`)
- Calling `Character::SwitchToRagdollMode` (`0x75E8B0`) or `SwitchToAnimatedMode` (`0x75E760`) does **NOT** switch physics synchronously — it starts `SetControlModeCoro` (`0x784DD0`), which yields a frame before activating `PuppetMaster` muscles!
- **Invariant:** Any impulse (`RagdollController::AddForce` `0x89A900`), velocity reset (`RagdollController::KillVelocity` `0x8A96F0`), or `Character::ActivatePuppet` (`0x71F680`) issued on the same frame as `SwitchToRagdollMode` will be ignored or overwritten. Always defer them by at least 1 frame until the mode transition settles.

### 17-Bone Post-`PuppetMaster::OnLateUpdate` Ragdoll Sync
- Unity's `Animator` and `PuppetMaster` overwrite bone transforms during `Update` and `LateUpdate`.
- Hook `RootMotion.Dynamics.PuppetMaster::OnLateUpdate` (`0x613E50`, `icf=1`) and apply the remote peer's 17 ragdoll bone transforms **after** the original `OnLateUpdate` runs (or drive target bones + `FixMusclePositions` `0x60ED40` / `PuppetMaster::Teleport` `0x61BCB0` on large warps).
- Disable conflicting IK solvers on remote clones while ragdolled (`fullBodyBipedIK +0x860`, `grounder +0x868`, `lookAtIK +0x858`, `aimIkPrimary +0x968`, `aimIkSecondary +0x970`).

### Standing `Shift` Arm / Limb Control
- Vanilla standing manual arm control (`Shift` + mouse) sets:
  - `RagdollController.isUsingArms (+0x5A5)` (`bool`)
  - Body override animator layer weight at `RagdollController.bodyOverrideIndexes (+0x4A0)[3]`
  - Aim fields on `Character`: `armsAlternate (+0x690)`, `armsHorizontal (+0x694)`, `armsVertical (+0x698)`, `guardHeight (+0xD7C)`.
- Sync both the arm-override weight (`override_arms_weight`) and the arm orientation floats so standing gestures/reaching animate smoothly on remote avatars.

---

## 3. Twitch-Free Head & Eye Look (`RealisticEyeMovements.EyeAndHeadAnimator`)

Driving a remote clone's head/eyes naively with `LookAtSpecificThing` causes violent head snapping whenever the target moves near the edge of the character's FOV.

### Root Cause & Verified Fix
1. **Null out two C# delegates on `EyeAndHeadAnimator` (`Character +0x880`):**
   - `OnCannotGetTargetIntoView` (`+0x20`) = `null`
   - `OnTargetDestroyed` (`+0x28`) = `null`
   *(Otherwise `Proto.Character` callbacks abort the look target and snap the head back to neutral!)*
2. **Disable jitter & configure smooth damping:**
   - `EyeAndHeadAnimator.useHeadJitter (+0x140) = 0`
   - `EyeAndHeadAnimator.updateType (+0x150) = 0` (`Update1` / standard update)
   - `HeadComponent` (`EHA +0x120`) -> `animationType (+0x148) = 1` (`SmoothDamping`)
   - Disable idle look overrides on `Character`: `canLookIdly (+0x656) = 0`, `canLookAround (+0xC10) = 0`, null `lookAtOverride (+0xB20)` / `conversationLookTarget (+0xB30)`.
3. **Root-Anchored `eye_origin` + FOV Clamp:**
   - Never anchor the synthetic look point relative to the moving head bone (that creates a positive feedback oscillation loop!).
   - Compute a **root-anchored** `eye_origin` (character root position + upright eye height), clamp the sender's `Camera.main.forward` yaw/pitch inside `maxHeadYaw (+0x78)` / `maxHeadPitchUp (+0x70)` / `maxHeadPitchDown (+0x74)`, and pass `eye_origin + clamped_dir * dist` to `EyeAndHeadAnimator::LookAtSpecificThing(Vector3)` (`0xA0D3F0`).

---

## 4. Custom `Operable` / ActionWheel Entries (Zero Duplicates, Zero NREs)

Every `Proto.Character` is an `Operable`. To inject custom ActionWheel options (e.g. `"Put on"`, `"Help Up"`, `"Open"`, `"Push"`, `"Carry (Shoulder)"`, `"Carry (Front)"`):

1. **`Operable.operations (+0x368)` is an `Il2CppArray` (`OperationTemplate[]`), NOT `List<T>`!**
   - Always allocate a new `OperationTemplate[]` array, copy existing entries + custom templates, write `+0x368` (and `+0x370` `operationsOrig` if needed), then call `Proto.Character::CacheCommands` (`0x723AD0`) to rebuild `cachedCommands (+0x3A0)`.
2. **Clone a live `OperationTemplate` prototype via `Object::Instantiate` (`0x2B24F20`)**
   - **NEVER** null out `combo (+0x48)`, `children (+0x50)`, `param (+0x68)`, `tagsRequirements (+0xA8)`, `abilityRequirements (+0xB0)`, or inline `ConditionSet` (`conditionsOp +0xB8` / `conditionsGroups +0xC0`) — `OperationTemplate::UnpackCombo` and the ActionWheel evaluator assume non-null collections!
3. **Prevent Duplicate Wheel Entries:**
   - Set **`bestOperatorOnly (+0x3C) = 1`** and **`allowEquivalents (+0x3D) = 0`** on every custom `OperationTemplate`! Without this, FotS lists the same operation once per eligible operator limb/hand.
   - Set `displayedOnScreen (+0x3E) = 1`, `priority (+0x30)` (higher = default `A` primary slot, e.g. `priority = 20` for held-item `"Put on"`), and `range (+0x38)`.
4. **Stable Clickbox (`Character.clickables +0x9F8`)**
   - Ensure `clickables[0]` has a root-parented collider (EMA-smoothed toward torso/hip when ragdolled, configured via `BoxCollider::set_center` `0x2B92CF0` / `set_size` `0x2B92D90`) so players can reliably target a downed/ragdolled peer.
5. **Conditional Gating (e.g. Bound-Hands Inventory Access):**
   - Check `Proto.Character::IsBoundArms` (`0x7381F0`) before allowing `"Open"` inventory on another character.

---

## 5. Co-Op Carry & Putdown (`CarryingShoulder` / `CarryingDouble`)

Vanilla carrying uses two coordinated pieces:
- **Carrier side:** Look up `"CarryingShoulder"` or `"CarryingDouble"` in `Proto.Repository.attachmentTemplates (+0x70)`, construct an `Attachment` (`Proto.Attachment::.ctor` `0x6EAEB0`), and attach it via `Proto.Item::AddSingleAttachment` (`0x7DC840`). This automatically applies the vanilla carrying arm animation override and walk speed cap. Clean up via `Proto.Item::RemoveSingleAttachment` (`0x7EFFC0`).
- **Carried target anchor:** Read `Proto.Character.carriersData (+0xB38)` (`FakeDictionary<string, Util.CarryData>`), lookup key `"shoulder"` or `"front"`, and read `Util.CarryData.handle (+0x10)` (world attachment transform) and `offsetOnPutdown (+0x20)`.
- **Putdown keybind:** Hook `Proto.ActionManager::CarryPutdown` (`0x8293E0`, `icf=1`) so the player's normal vanilla drop key releases a carried peer, and auto-drop if the carrier ragdolls or disconnects.

---

## 6. Vitals, Facial Expressions & Gag Speech Clarity

- **Applying Vitals without AI/HUD side effects:** Write `Trait.value (+0x20)` (and `previousValue (+0x24)` if suppressing delta triggers) on the clone's `CharacterModel`, plus `Emotion.value (+0x18)`, then explicitly invoke:
  - `Character::UpdateSkinShine` (`0x7666A0`) for `sweat (+0x110)`, `wetness (+0x100)`, `oil (+0x108)`
  - `Character::UpdateNipples` (`0x766520`) for `temperature (+0xF0)` / `desire (+0xD0)`
  - `Character::UpdateSplats` (`0x766DE0`) after `CharacterModel::DeserializeSplats` (`0x776950`)
  - `Character::RecalculateAudioMixerGroups` (`0x748330`) and `RecalculateOutermostBreathingAttachment` (`0x74A280`) when gags/masks change.
- **Gag Speech Clarity Formula (verified):**
  - `Proto.Character::IsGagged` (`0x738B20`, `icf=1`) returns `Proto.Operator::GetCurrentAbilityScore(Speak=7) < 0.9f` (`0x88BFE0`, `icf=1`).
  - `Proto.Character::GetSpeechClarity` (`0x734D00`, `icf=1`) returns continuous clarity `[0..1]`, and `Proto.Character::GarbleSpokenText` (`0x72D6A0`, `icf=1`) applies vanilla phonetic gag muffling.
- **3D Spatialized Speech & Subtitles on Clones:**
  - Play voice clips on `Actor::get_AudioSourceConversation` (`0x6D40D0`, field `+0x1A8`) with `AudioSource::set_spatialBlend(1.0)` (`0x2AE10C0`) and `AudioSource::Play` (`0x2AE06A0`), resolved via `Actor::GetVoice` (`0x6CACB0`), `Repository::GetVoiceFolders` (`0x8BC7D0`), `Repository::GetVoicePitch` (`0x8BC9A0`), `GameManager::GetDialogueNode` (`0x837FE0`), and `Node::CreateVoiceFile` (`0x985DE0`).
  - Display floating subtitles via `UIManager::DisplaySubtitle` (`0x8636A0`) without touching the local player's camera or `DialogueViewer`.
