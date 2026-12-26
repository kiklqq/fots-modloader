# Verified v0.23 RVAs & Field Offsets (`GameAssembly.dll`)

> **Target binary:** `GameAssembly.dll` (Flight of the Swallow **v0.23**, Unity `2021.3.45f2`, IL2CPP metadata v31, x64 `image_base = 0x180000000`, SHA-256 `4be738e2...0550`).
>
> **ICF safety column:**
> - `icf=1` — Unique RVA; **safe to hook** and safe to call.
> - `icf>1` — **INVOKE-ONLY! NEVER HOOK!** Multiple C# methods folded to the same address via `/OPT:ICF`.

---

## 1. Core Lifecycle, UI, Cursor & Time RVAs

| Class::Method | RVA | ICF | Notes |
| --- | --- | --- | --- |
| `Proto.GameManager::Update` | `0x848930` | `icf=1` | Owned by `modloader.dll`; use `PluginCallbacks::on_update` |
| `Proto.GameManager::get_instance` | `0x849990` | `icf=1` | Global singleton accessor |
| `Proto.GameManager::get_down` | `0x849970` | `icf=1` | Gravity/down vector |
| `Proto.GameManager::IsDebugMode` | `0x83E7A0` | `icf=1` | Debug mode query |
| `Proto.GameManager::get_ui` | `0x849B30` | `icf=1` | Active `Proto.UIManager` |
| `Proto.GameManager::GetDialogueNode` | `0x837FE0` | `icf=1` | Resolves dialogue `Node` by ID |
| `Proto.GameManager::SetFastForward` | `0x85A520` | `icf=1` | Hook to block local fast-forward in MP |
| `Proto.GameManager::SaveScene` | `0x42D2C0` | `icf=6012` | **INVOKE-ONLY / EMPTY STUB — NEVER HOOK** |
| `Proto.UIManager::ShowCursor` | `0x86BC40` | `icf=1` | Captures `UIManager`; gates cursor |
| `Proto.UIManager::RefreshEnableActions` | `0x86A240` | `icf=1` | Gates `PlayerActions` input re-enable |
| `Proto.UIManager::DisplaySubtitle` | `0x8636A0` | `icf=1` | World/HUD subtitle display |
| `Proto.CameraController::EnableActions` | `0x76CF10` | `icf=1` | Camera look input lock |
| `UnityEngine.Time::set_timeScale` | `0x2B312A0` | `icf=1` | Clamp to `1.0` in MP |
| `UnityEngine.Application::Internal_ApplicationQuit` | `0x2AE2320` | `icf=1` | Owned by `modloader.dll` |
| `SceneManager::Internal_SceneLoaded` | `0x2B2BE80` | `icf=1` | Owned by `modloader.dll` |
| `SceneManager::Internal_SceneUnloaded` | `0x2B2BF20` | `icf=1` | Owned by `modloader.dll` |
| `SceneManager::Internal_ActiveSceneChanged` | `0x2B2BDE0` | `icf=1` | Owned by `modloader.dll` |
| `UnityEngine.Cursor::get_lockState` / `set_lockState` | `0x2B0C200` / `0x2B0C260` | `icf=1` | Cursor lock state |
| `UnityEngine.Cursor::get_visible` / `set_visible` | `0x2B0C230` / `0x2B0C2A0` | `icf=1` | Cursor visibility |
| `UnityEngine.InputSystem.InputActionAsset::Disable` | `0x2551D10` | `icf=1` | Disables active InputSystem action maps |
| `MagicaCloth.ClothSetup::ChangeData` | `0x1AA1DA0` | `icf=1` | Guarded by `modloader.dll` (`teamId < 0` crash fix) |

## 2. Character, Vitals, Expressions & Speech RVAs

| Class::Method | RVA | ICF | Notes |
| --- | --- | --- | --- |
| `Proto.Character::ActivatePuppet` | `0x71F680` | `icf=1` | Enables `PuppetMaster` muscles |
| `Proto.Character::CacheAnimatedHip` | `0x723990` | `icf=1` | Caches hip transform |
| `Proto.Character::CacheCommands` | `0x723AD0` | `icf=1` | Rebuilds `Operable.cachedCommands (+0x3A0)` |
| `Proto.Character::DetectOperables` | `0x727EB0` | `icf=1` | Per-frame look-at operable raycast |
| `Proto.Character::GarbleSpokenText` | `0x72D6A0` | `icf=1` | Vanilla gag phonetic garbler |
| `Proto.Character::GetBodyExpressionDescriptor` | `0x72EA40` | `icf=1` | Maps vitals/emotions -> expression |
| `Proto.Character::GetHead` | `0x732F20` | `icf=1` | Returns head bone/transform |
| `Proto.Character::GetItemsOnOperator` | `0x733120` | `icf=1` | Enumerates worn/held items |
| `Proto.Character::GetOutermostBreathingTag` | `0x734230` | `icf=1` | Gag/mask breathing audio filter tag |
| `Proto.Character::GetRaceFaction` / `GetRaceTag` | `0x734700` / `0x734920` | `icf=1` | Race metadata |
| `Proto.Character::GetSpeechClarity` | `0x734D00` | `icf=1` | Speech clarity float `[0..1]` |
| `Proto.Character::GetSubtitleReadability` | `0x735210` | `icf=1` | Subtitle clarity float |
| `Proto.Character::IsBlindfolded` | `0x738100` | `icf=1` | Blindfold status check |
| `Proto.Character::IsBoundArms` / `IsBoundLegs` | `0x7381F0` / `0x738310` | `icf=1` | Arm/leg restraint checks |
| `Proto.Character::IsConscious` | `0x7384B0` | `icf=1` | Consciousness check |
| `Proto.Character::IsControlModeAllowed` | `0x7384F0` | `icf=1` | Mode transition gate |
| `Proto.Character::IsForcedRagdollByTethers` | `0x7387F0` | `icf=1` | Tether ragdoll check |
| `Proto.Character::IsGagged` | `0x738B20` | `icf=1` | `Operator::GetCurrentAbilityScore(Speak=7) < 0.9f` |
| `Proto.Character::IsInPain` | `0x739120` | `icf=1` | Pain state check |
| `Proto.Character::PlaySingleAnimation` (5-arg) | `0x745E50` | `icf=1` | Triggers one-shot animation state |
| `Proto.Character::RecalculateAudioMixerGroups` | `0x748330` | `icf=1` | Updates gag/muffle audio mixer |
| `Proto.Character::RecalculateOutermostBreathingAttachment` | `0x74A280` | `icf=1` | Updates breathing muffle source |
| `Proto.Character::RefreshPostures` | `0x74ED00` | `icf=1` | Recomputes posture constraints |
| `Proto.Character::SetCurrentContainer` / `SetCurrentRestraint` | `0x7586D0` / `0x7589A0` | `icf=1` | Container/restraint setters |
| `Proto.Character::SetDefaultAOC` | `0x759040` | `icf=1` | Resets `AnimatorOverrideController` |
| `Proto.Character::SetEyeAndHeadAnimatorWeight` | `0x759350` | `icf=1` | Sets EHA weight |
| `Proto.Character::SwitchToAnimatedMode` / `SwitchToRagdollMode` | `0x75E760` / `0x75E8B0` | `icf=1` | Mode transitions (1-frame async via `SetControlModeCoro` `0x784DD0`) |
| `Proto.Character::UpdateNipples` / `UpdateSkinShine` / `UpdateSplats` | `0x766520` / `0x7666A0` / `0x766DE0` | `icf=1` | Vitals-driven shader updates |
| `Proto.CharacterModel::SerializeSplats` / `DeserializeSplats` / `RemoveAllSplats` | `0x77AA10` / `0x776950` / `0x77A5B0` | `icf=1` | Splat sync helpers |
| `Proto.BlendShapesController::Rebuild` | `0x717D30` | `icf=1` | Rebuilds blendshape wrappers after skin swap |
| `Proto.Operator::GetCurrentAbilityScore` | `0x88BFE0` | `icf=1` | Ability score query (`Speak = 7`) |
| `Proto.Actor::GetVoice` / `get_AudioSourceConversation` | `0x6CACB0` / `0x6D40D0` | `icf=1` | Voice ID & 3D speech `AudioSource` |
| `Proto.Dialogue.Node::CreateVoiceFile` | `0x985DE0` | `icf=1` | Loads voice audio clip from dialogue node |
| `Proto.Repository::GetVoiceFolders` / `GetVoicePitch` | `0x8BC7D0` / `0x8BC9A0` | `icf=1` | Voice bank folders & pitch |
| `Proto.Util::GetDetectableSoundMatching` | `0x93D5F0` | `icf=1` | Sound template matcher |

## 3. Ragdoll, PuppetMaster, Eye/Head, AI & Carry RVAs

| Class::Method | RVA | ICF | Notes |
| --- | --- | --- | --- |
| `Proto.RagdollController::AddForce` | `0x89A900` | `icf=1` | Impulse push (defer 1 frame after `SwitchToRagdollMode`) |
| `Proto.RagdollController::KillVelocity` | `0x8A96F0` | `icf=1` | Zeroes ragdoll rigidbody velocity |
| `Proto.RagdollController::SetUpright` | `0x8AEF30` | `icf=1` | Upright recovery |
| `Proto.RagdollController::UpdateMuscleValues` | `0x8B0BA0` | `icf=1` | Syncs muscle pin/mapping weights |
| `Proto.Character.<SetControlModeCoro>d__*` | `0x784DD0` | `icf=1` | Async 1-frame ragdoll/animated coroutine |
| `PuppetMaster::OnLateUpdate` | `0x613E50` | `icf=1` | Post-solve 17-bone ragdoll sync hook point |
| `PuppetMaster::FixMusclePositions` / `Initiate` / `Teleport` | `0x60ED40` / `0x610F00` / `0x61BCB0` | `icf=1` | Puppet initialization & teleport |
| `EyeAndHeadAnimator::GetHeadDirection` / `GetOwnEyeCenter` | `0xA09530` / `0xA0A100` | `icf=1` | Read head aim & eye world origin |
| `EyeAndHeadAnimator::LookAtSpecificThing` (`Vector3`) | `0xA0D3F0` | `icf=1` | Smooth remote look target setter |
| `EyeAndHeadAnimator::Update1` / `Update2` | `0xA0F6B0` / `0xA0F980` | `icf=1` | EHA per-frame update passes |
| `Grove.Brain::SetUpdateMode` / `Shutdown` | `0xBFBC30` / `0xBFBE20` | `icf=1` | Disable AI on remote clones |
| `BehaviorDesigner.Runtime.Behavior::DisableBehavior` | `0xC348B0` | `icf=2` | **INVOKE-ONLY** (folded with `OnDisable`) |
| `Proto.ActionManager::CarryPutdown` | `0x8293E0` | `icf=1` | Vanilla carry drop keybind action |

## 4. Items, Attachments, Kits, Doors & Unity Core RVAs

| Class::Method | RVA | ICF | Notes |
| --- | --- | --- | --- |
| `Proto.Attachment::.ctor` | `0x6EAEB0` | `icf=1` | Constructs runtime `Attachment` |
| `Proto.Item::AddSingleAttachment` | `0x7DC840` | `icf=1` | Attaches template (e.g. `CarryingShoulder`) |
| `Proto.Item::RemoveSingleAttachment` / `RemoveAttachmentAt` | `0x7EFFC0` / `0x7EF4C0` | `icf=1` | Removes attachment cleanly |
| `Proto.Item::DropAt` | `0x7E16C0` | `icf=1` | Drops item into world |
| `Proto.Item::SetOwner` | `0x7F16F0` | `icf=1` | Transfers item ownership / equip |
| `Proto.Item::Handles` | `0x7E8030` | `icf=1` | Item grab handles |
| `Proto.Item::RecalculateIKTargets` / `RecalculatePhysicConstraints` | `0x7EBEE0` / `0x7EC4B0` | `icf=1` | Rebuilds restraint IK/joints |
| `Proto.Item::ResetPhysicConstraints` | `0x7F0C00` | `icf=1` | Clears restraint physics joints |
| `Proto.Item::UpdateBodyOverrideLayerWeight` / `ResetBodyOverrideLayersWeights` / `UpdateBodyOverrideReferences` | `0x7F5380` / `0x7F0820` / `0x7F5590` | `icf=1` | Arm/body override animator weights |
| `Proto.ItemKit::Unpack` | `0x8142C0` | `icf=1` | Unpacks item/hair kit onto character |
| `Proto.DoorPivoting::StartOpen` / `Proto.DoorAnimated::StartOpen` | `0x7BBAE0` / `0x7B8DC0` | `icf=1` | **Virtual** — call via `invoke_dynamic_instance` on `Proto.Door`! |
| `UnityEngine.Object::Instantiate` (1-arg) / `FindObjectsOfType` (2-arg) | `0x2B24F20` / `0x2B24CE0` | `icf=1` | Core Unity object cloning & discovery |
| `UnityEngine.Resources::FindObjectsOfTypeAll` | `0x2B2B1A0` | `icf=1` | Finds unloaded prefab assets too |
| `UnityEngine.GameObject::GetComponent` (2-arg) / `GetComponentsInternal` | `0x2B21420` / `0x2B21470` | `icf=1` | Component lookup |
| `UnityEngine.MonoBehaviour::StartCoroutine` | `0x2B239F0` | `icf=2` | **INVOKE-ONLY** (folded with `StartCoroutine_Auto`) |
| `UnityEngine.Animator::GetBoneTransform` / `GetLayerIndex` / `GetLayerWeight` / `SetLayerWeight` / `Play` | `0x2AD8BF0` / `0x2AD9270` / `0x2AD9300` / `0x2ADA0E0` / `0x2AD9930` | `icf=1` | Animator queries & playback |
| `UnityEngine.Animator::SetBool` / `SetInteger` | `0x2AD9AD0` / `0x2ADA030` / `0x2ADA080` | `icf=2` | **INVOKE-ONLY** |
| `UnityEngine.AudioSource::Play` / `set_clip` / `set_spatialBlend` / `set_volume` | `0x2AE06A0` / `0x2AE0CD0` / `0x2AE10C0` / `0x2AE1230` | `icf=1` | 3D spatialized audio playback |
| `UnityEngine.AudioSource::set_pitch` | `0x2AE06E0` | `icf=2` | **INVOKE-ONLY** (folded with `SetPitch`) |
| `UnityEngine.Camera::get_main` | `0x2AE6510` | `icf=1` | Main camera |
| `UnityEngine.Sprite::get_texture` / `get_rect` / `get_textureRect` / `GetOuterUVs` | `0x2B2F210` / `0x2B2F0F0` / `0x2B2F140` / `0x2B2EB50` | `icf=1` | Icon texture & UV extraction |
| `UnityEngine.Texture::get_width` / `get_height` | `0x2B08820` / `0x2B087E0` | `icf=2` | **INVOKE-ONLY** |
| `UnityEngine.Transform::SetParent` / `get_localRotation` / `get_lossyScale` / `set_localPosition` / `set_localRotation` / `set_localScale` | `0x2B34280` / `0x2B34E70` / `0x2B35060` / `0x2B35670` / `0x2B35710` / `0x2B357B0` | `icf=1` | Transform hierarchy |
| `UnityEngine.Collider::set_enabled` / `set_isTrigger` | `0x2B94590` / `0x2B945E0` | `icf=1` | Collider toggling |
| `UnityEngine.BoxCollider::set_center` / `set_size` | `0x2B92CF0` / `0x2B92D90` | `icf=1` | Custom operable clickboxes |
| `UnityEngine.Rigidbody::AddForce` / `get_position` / `get_velocity` | `0x2B9D7F0` / `0x2B9E480` / `0x2B9E600` | `icf=1` | Physics helpers |

## 5. Profiler, Logging, HDRP & SECTR RVAs

| Class::Method | RVA | ICF | Notes |
| --- | --- | --- | --- |
| `UnityEngine.DebugLogHandler::Internal_Log` / `Internal_LogException` | `0x2AE9200` / `0x2AE91B0` | `icf=1` | Unity log spam suppression |
| `Grove.BTBase::Print` | `0xBF1D30` | `icf=1` | AI behavior-tree print spam |
| `DialogueDatabase::WatchFiles` / `BrainMap::WatchFiles` / `ItemCustomConversation::WatchFiles` | `0x9829F0` / `0xBF8B50` / `0x80EFA0` | `icf=1` | Background file-watcher polls |
| `SECTR_CullingCamera::_ShadowCull` | `0xB4C070` | `icf=1` | Off-sector shadow caster culling |
| `ReflectionProbeUpdater::Refresh` | `0x8BAC60` | `icf=1` | Reflection probe refresh stall |
| `HDAdditionalLightData::set_shadowUpdateMode` | `0x2824EC0` | `icf=1` | `0=EveryFrame`, `1=OnEnable`, `2=OnDemand` |
| `HDAdditionalLightData::SetShadowResolutionOverride` / `SetShadowResolution` | `0x2824DE0` / `0x2824E50` | `icf=1` | Shadow map resolution override |
| `HDAdditionalLightData::set_fadeDistance` / `set_shadowFadeDistance` / `set_volumetricDimmer` | `0x282A4C0` / `0x2824B50` / `0x282C2B0` | `icf=1` | HDRP light budgets |
| `System.GC::CollectionCount` | `0x1DE9B70` | `icf=1` | GC telemetry |
| `ProfilerRecorder::{Create,Control,GetLastValue,GetValid}_Injected` / `Dispose` | `0x2AFF980` / `0x2AFF900` / `0x2AFFB10` / `0x2AFFDA0` / `0x2AFFA40` | `icf=1` | Native Unity profiler stats |

---

## 6. Verified Field Offsets (v0.23)

### `UnityEngine.Object` & Collections
- `Object.m_CachedPtr`: `+0x10` (`IntPtr`, non-zero while native Unity object is alive)
- `List<T>._items`: `+0x10`, `List<T>._size`: `+0x18`
- `Il2CppArray.max_length`: `+0x18`, elements start at `+0x20`
- `FakeDictionary.initialList`: `+0x10`, `dict`: `+0x18`; pair `key`: `+0x10`, `value`: `+0x18`

### `Proto.GameManager`, `Proto.PlayerManager` & `Proto.Repository`
- `GameManager`: `localPlayer +0x370`, `defaultUiManager +0x400`, `lights +0x478` (`Util.HDLight[]`)
- `PlayerManager`: `cameraController +0x310`, `debugMode +0x4ED`, `optimizeNpcs +0x53C`
- `Repository`: `attachmentTemplates +0x70`, `breathingSounds +0x218`, `hitSounds +0x230`, `hitCommentSounds +0x238`
- `SoundTemplate`: `pitchRange +0x28`, `volumeRange +0x30`, `clips +0x60`
- `VoiceFile`: `clip +0x10`

### `Proto.Actor`, `Proto.Item` & `Proto.Operable`
- `Actor`: `manualId +0xC8`, `subtitle +0x1A0`, `audioSourceConversation +0x1A8`
- `Operable`: `available +0x308`, `defaultRange +0x358`, `sqrRange +0x35C`, `detectDistFromCenter +0x364`, `operations +0x368` (**`Il2CppArray`!**), `operationsOrig +0x370`, `cachedCommands +0x3A0`
- `Item`: `destroyWhenUnworn +0x3E0`, `attachmentTemplates +0x3F8`, `containedAttachments +0x448`, `bodyOverrideAttachments +0x450`
- `Attachment`: `active +0x10`, `item +0x18`
- `GuidComponent`: `guid +0x18`, `serializedGuid +0x28`
- `MovingFloat` (inline struct): `target +0x08`, `current +0x0C`

### `Proto.OperationTemplate` & Requirements
- `OperationTemplate`: `label +0x18`, `comment +0x20`, `priority +0x30`, `preferredIndex +0x34`, `range +0x38`, `bestOperatorOnly +0x3C`, `allowEquivalents +0x3D`, `displayedOnScreen +0x3E`, `showOperatorName +0x3F`, `isDebug +0x40`, `combo +0x48`, `children +0x50`, `complex +0x58`, `command +0x60`, `param +0x68`, `dataInitiating +0x78`, `dataExecuting +0x80`, `dataTerminating +0x88`, `mobile +0xA4`, `contained +0xA5`, `worn +0xA6`, `held +0xA7`, `tagsRequirements +0xA8`, `abilityRequirements +0xB0`, `conditionsOp +0xB8`, `conditionsGroups +0xC0`
- `OperationPhaseData`: `duration +0x10`, `free +0x14`
- `TagRequirements`: `allRequired +0x10`, `oneRequired +0x18`, `allForbidden +0x20`, `oneForbidden +0x28`

### `Proto.Character`
- Stance & arms: `canLookIdly +0x656`, `stance +0x660`, `currentRestraint +0x670`, `armsAlternate +0x690`, `armsHorizontal +0x694`, `armsVertical +0x698`, `guardHeight +0xD7C`, `isTeleporting +0xD80`
- Components: `capsule +0x830`, `blendShapesController +0x840`, `lookAtIK +0x858`, `fullBodyBipedIK +0x860`, `grounder +0x868`, `lookTargetController +0x878`, `eyeAndHeadAnimator +0x880`, `audioSourceBody +0x930`, `audioSourceBreathing +0x938`, `aimIkPrimary +0x968`, `aimIkSecondary +0x970`, `clickables +0x9F8`, `opLeftHand +0xA60`, `opRightHand +0xA68`
- Head limits & look targets: `maxHeadPitchUp +0xA90`, `maxHeadPitchDown +0xA94`, `maxHeadYaw +0xA98`, `operableOfInterest +0xAF8`, `closestColliderToFocus +0xB00`, `operableHasChanged +0xB08`, `lookAtOverride +0xB20`, `currentLookTarget +0xB28`, `conversationLookTarget +0xB30`, `canLookAround +0xC10`
- Carry & sitting: `carriersData +0xB38`, `carrierAttachment +0xBB0`, `sittingOn +0xCF0` (`Util.CarryData`: `handle +0x10`, `offsetOnPutdown +0x20`)
- Expression layers: `layerBodyFull +0xDC0`, `layerFacialFull +0xDC4`, `layerFacialPartial +0xDC8`, `layerViseme +0xDCC`, `layerHead +0xDD0`
- Lifecycle flags: `initialized +0xE84`, `hasModel +0xEB8`, `hasRagdoll +0xEB9`, `hasPuppet +0xEBA`
- `ReferenceCharacter`: `character +0x18`

### `Proto.CharacterModel`, `Trait`, `Emotion`, `BlendShapesController` & `ExpressionDescriptor`
- `CharacterModel`: `body +0x28`, `allowChangingSkinMaterials +0x35`, `health +0x50`, `willpower +0x68`, `comfort +0x70`, `stamina +0x88`, `focus +0xA0`, `desire +0xD0`, `pleasure +0xD8`, `orgasm +0xE0`, `afterglow +0xE8`, `temperature +0xF0`, `balance +0xF8`, `wetness +0x100`, `oil +0x108`, `sweat +0x110`, `contentment +0x118`, `excitation +0x120`, `motivation +0x128`, `splats +0x130`, `templateSet +0x200`
- `Trait`: `value +0x20`, `previousValue +0x24`, `frozen +0x50`
- `Emotion`: `value +0x18`
- `BlendShapesController`: `character +0x30`, `wrappers +0x38`, `smrBody +0x50`
- `ExpressionDescriptor`: `id +0x10`, `maxWeightUnderViseme +0x14`, `fadeIn +0x1C`, `execDuration +0x20`, `fadeOut +0x24`

### `Proto.RagdollController`, `PuppetMaster`, `EyeAndHeadAnimator` & `Grove.Brain`
- `RagdollController`: `hip +0x40`, `rbHip +0xC0`, `rbAbdomenUpper +0xD0`, `bodyOverrideIndexes +0x4A0`, `isUsingArms +0x5A5`
- `PuppetMaster`: `targetRoot +0x20`, `mode +0x40`, `muscles +0x78` (`Muscle.joint +0x18`, `target +0x20`), `behaviors +0xE0`, `initiated +0xE8`, `awakeFailed +0x106`
- `EyeAndHeadAnimator`: `mainWeight +0x18`, `OnCannotGetTargetIntoView +0x20`, `OnTargetDestroyed +0x28`, `headTrackTargetSpeed +0x3C`, `headWeight +0x44`, `maxHeadPitchUp +0x70`, `maxHeadPitchDown +0x74`, `maxHeadYaw +0x78`, `headComponent +0x120` (`HeadComponent.animationType +0x148`), `eyesWeight +0x128`, `useHeadJitter +0x140`, `updateType +0x150`, `eyelidsWeight +0x160`, `currentHeadTargetPOI +0x270`, `currentEyeTargetPOI +0x278`, `createdTargetXforms +0x2A8`, `isInitialized +0x390`, `lookTarget +0x3A8`
- `Grove.Brain`: `slots +0x68`

### HDRP & SECTR Rendering Offsets
- `Util.HDLight`: `sd +0x10` (`Light`), `hd +0x18` (`HDAdditionalLightData`)
- `HDAdditionalLightData`: `volumetricDimmer +0x34`, `fadeDistance +0x3C`, `m_ShadowFadeDistance +0x130`, `m_ShadowUpdateMode +0x160`, `m_AlwaysDrawDynamicShadows +0x164`
- `HDRenderPipeline`: `m_Asset +0x890`; `HDRenderPipelineAsset`: `m_RenderPipelineSettings +0x20`, `dynamicResolutionSettings.enabled +0x144`, `enableDLSS +0x146`
- `HDAdditionalCameraData`: `antialiasing +0x48`, `allowDynamicResolution +0x9E`, `customRenderingSettings +0x9F`, `allowDeepLearningSuperSampling +0xA9`, `dlssUseCustomQuality +0xAA`, `dlssQuality +0xAC`, `dlssUseCustomAttributes +0xB0`, `dlssUseOptimalSettings +0xB1`, `cameraCanRenderDLSS +0xB8`, `customFrameSettings +0xE8`, `overrideMask +0x128`
- `SECTR_CullingCamera`: `CullShadows +0x121`
