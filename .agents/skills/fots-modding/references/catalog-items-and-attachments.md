# Flight of the Swallow (v0.23) — Complete Item, Attachment, Preset & Animation Catalog

> Verified against Flight of the Swallow **v0.23** (`level2` / `Actors` scene & `Proto.Repository` prefab registry).
> Contains all **334** cataloged spawnable items (schema v3), verified `AttachmentTemplate` names, human character presets, vitals traits/emotions, and player animator layers/states.

## 1. Summary of Spawnable Items (334 Total)

| Category | Count | Notes |
| --- | ---: | --- |
| **Restraints** | 48 | Gags, cuffs, blindfolds, collars, armbinders, ropes, straightjackets, spreader bars |
| **Keys** | 9 | Lock-matched restraint/container keys (`lock_code` pairs with `related_ids`) |
| **Weapons** | 8 | Blunt, sharp, stun, and ranged items |
| **Clothing** | 183 | Worn outfits, shoes, lingerie, accessories, glasses, hairpieces |
| **Containers** | 62 | Bags, boxes, chests, suitcases, closets, lockers, cages |
| **Misc** | 24 | Consumables, tools, props, toys, hidden/internal items (`displayed_on_screen: false`) |
| **Total** | **334** | `SceneInstance` (live template in `level2`) or `PrefabAsset` (`Resources.FindObjectsOfTypeAll`) |

**Field legend:**
- `ID` — Normalized lowercase template key (`Item.id` or stripped Unity object name without `(Clone)`).
- `Source` — `SceneInstance` (cloned from an existing scene/repository instance) or `PrefabAsset` (found via `Resources.FindObjectsOfTypeAll(Proto.Item)`).
- `Lock / Related` — Matching `lock_code` and linked key/restraint IDs.
- `Visible` — `Item.displayedOnScreen` (`yes` = player-visible item; `no` = internal/hidden helper item such as scalp/hair/airtight markers).

## 2.1. Restraints (48)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `armbinder` | Armbinder | SceneInstance | lock:`armbinder` · `key_armbinder` | yes |
| `ballgag` | Ballgag | Repository | — | yes |
| `blindfold` | Blindfold | Repository | — | yes |
| `blindfold_invisible` | Blindfold (invisible) | Repository | — | no |
| `body_harness` | Body harness | SceneInstance | lock:`bodyharness` · `key_bodyharness` | yes |
| `chaincollar` | Chain collar | Repository | lock:`handcuffs` · `key_handcuffs` | yes |
| `chaincollar_detention` | Chain collar (detention) | SceneInstance | lock:`handcuffs_detention` · `key_handcuffs_detention` | yes |
| `chaincollar_natalie` | Chain collar | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `chainhogtie` | Chain hogtie | Repository | — | yes |
| `earplugs` | Ear plugs | Repository | — | yes |
| `elbowcuffs` | Police elbow cuffs | Repository | lock:`15` | yes |
| `elbowcuffs_detention` | Police elbow cuffs (detention) | SceneInstance | lock:`handcuffs_detention` · `key_handcuffs_detention` | yes |
| `elbowcuffs_gail` | Police elbow cuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `elbowcuffs_kate` | Police elbow cuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `elbowcuffs_laura` | Police elbow cuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `elbowcuffs_natalie` | Police elbow cuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `elegancearms` | Restrained Elegance arms | Repository | lock:`elegance` | yes |
| `elegancecollar` | Restrained Elegance collar | Repository | lock:`elegance` | yes |
| `eleganceelbows` | Restrained Elegance elbows | Repository | lock:`15` | yes |
| `elegancelegs` | Restrained Elegance legs | Repository | lock:`elegance` | yes |
| `handcuffs` | Police handcuffs | Repository | lock:`15` · `key_handcuffs` | yes |
| `handcuffs_detention` | Police handcuffs (detention) | SceneInstance | lock:`handcuffs_detention` · `key_handcuffs_detention` | yes |
| `handcuffs_gail` | Police handcuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `handcuffs_kate` | Police handcuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `handcuffs_laura` | Police handcuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `handcuffs_monica` | Police handcuffs (M) | SceneInstance | lock:`handcuffs_monica` · `key_handcuffs_monica` | yes |
| `handcuffs_natalie` | Police handcuffs | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `handcuffs_sandy` | Police handcuffs (S) | SceneInstance | lock:`handcuffs_sandy` · `key_handcuffs_sandy` | yes |
| `hawkhood` | Hawk hood (black leather) | Repository | — | yes |
| `hawkhood_latex` | Hawk hood (black latex) | Repository | — | yes |
| `legirons` | Police legirons | Repository | lock:`15` | yes |
| `legirons_detention` | Police legirons (detention) | SceneInstance | lock:`handcuffs_detention` · `key_handcuffs_detention` | yes |
| `legirons_gail` | Police legirons | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `legirons_kate` | Police legirons | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `legirons_laura` | Police legirons | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `legirons_natalie` | Police legirons | SceneInstance | lock:`handcuffs` · `key_handcuffs` | yes |
| `posturecollar` | Posture collar | Repository | lock:`posture` | yes |
| `rope` | Rope | Repository | — | yes |
| `suffhood` | Suffocation hood | PrefabAsset | — | yes |
| `suffhood_gail` | Suffocation hood | SceneInstance | — | yes |
| `suffhood_kate` | Suffocation hood | SceneInstance | — | yes |
| `suffhood_sandy` | Suffocation hood | SceneInstance | — | yes |
| `suffocationhood` | Suffocation hood | Repository | — | yes |
| `tapearms` | Tape arms (back) | Repository | — | yes |
| `tapegag` | Tape gag | Repository | — | yes |
| `tapehands` | Tape hands | PrefabAsset | — | yes |
| `tapehogtie` | Tape hogtie | Repository | — | yes |
| `tapelegs` | Tape legs (tight) | Repository | — | yes |

## 2.2. Keys (9)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `key_armbinder` | Key (armbinder) | SceneInstance | `armbinder` | yes |
| `key_bodyharness` | Key (body harness) | SceneInstance | `body_harness` | yes |
| `key_cage_shl` | Cage key | SceneInstance | — | yes |
| `key_cell_door` | Cell door key | SceneInstance | — | yes |
| `key_handcuffs` | Handcuff key (generic) | SceneInstance | `chaincollar`, `chaincollar_natalie`, `elbowcuffs_gail`, `elbowcuffs_kate`, `elbowcuffs_laura`, `elbowcuffs_natalie`, `handcuffs`, `handcuffs_gail`, `handcuffs_kate`, `handcuffs_laura`, `handcuffs_natalie`, `legirons_gail`, `legirons_kate`, `legirons_laura`, `legirons_natalie` | yes |
| `key_handcuffs_detention` | Handcuff key (detention) | SceneInstance | `chaincollar_detention`, `elbowcuffs_detention`, `handcuffs_detention`, `legirons_detention` | yes |
| `key_handcuffs_monica` | Handcuff key (M) | SceneInstance | `handcuffs_monica` | yes |
| `key_handcuffs_sandy` | Handcuff key (S) | SceneInstance | `handcuffs_sandy` | yes |
| `key_locker_cmd` | Locker key | SceneInstance | `cmd_locker_06`, `cmd_locker_07`, `cmd_locker_08` | yes |

## 2.3. Weapons (8)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `Ammo cal .40` | Stack of rounds cal .40 S&W | SceneInstance | — | yes |
| `belt` | Belt | SceneInstance | — | yes |
| `crop_natalie` | Crop | SceneInstance | — | yes |
| `crop_virginia` | Crop | SceneInstance | — | yes |
| `handheld_vacuum_cleaner_1` | Handheld vacuum cleaner 1 | SceneInstance | — | yes |
| `handheld_vacuum_cleaner_2` | Handheld vacuum cleaner 2 | SceneInstance | — | yes |
| `Pistol_Eder22` | Eder 22 .40 | SceneInstance | — | yes |
| `Vacuum gun` | Vacuum gun | PrefabAsset | — | yes |

## 2.4. Clothing (183)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `am_booties` | AM Booties | PrefabAsset | — | yes |
| `ava_boots` | Ava boots (black latex) | SceneInstance | — | yes |
| `ava_boots_leather_black` | Ava boots (black leather) | SceneInstance | — | yes |
| `ava_boots_leather_brown` | Ava boots (brown leather) | SceneInstance | — | yes |
| `ava_boots_leather_red` | Ava boots (red leather) | SceneInstance | — | yes |
| `boxers_dave_shl` | Boxers | SceneInstance | — | yes |
| `bra` | Lace bra | PrefabAsset | — | yes |
| `bra_sandy` | Lace bra | SceneInstance | — | yes |
| `breakaway_body_gail` | Breakaway Body | SceneInstance | — | yes |
| `breakaway_body_monica` | Breakaway Body | SceneInstance | — | yes |
| `breakaway_boots_gail` | Breakaway Boots | SceneInstance | — | yes |
| `breakaway_boots_monica` | Breakaway Boots | SceneInstance | — | yes |
| `breakaway_gloves_gail` | Breakaway Gloves | SceneInstance | — | yes |
| `breakaway_gloves_monica` | Breakaway Gloves | SceneInstance | — | yes |
| `breakaway_jacket_gail` | Breakaway Jacket | SceneInstance | — | yes |
| `breakaway_jacket_monica` | Breakaway Jacket | SceneInstance | — | yes |
| `bump_cap_sandy` | Bump cap | SceneInstance | — | yes |
| `BusinessManJacket` | Businessman jacket | PrefabAsset | — | yes |
| `BusinessManPants` | Businessman pants | PrefabAsset | — | yes |
| `BusinessManShoes` | Businessman shoes | PrefabAsset | — | yes |
| `BusinessManTie` | Businessman tie | PrefabAsset | — | yes |
| `businesswoman_glasses_sandy` | Woman sunglasses | SceneInstance | — | yes |
| `businesswoman_jacket` | Business woman jacket | SceneInstance | — | yes |
| `businesswoman_jacket_beige` | Business woman jacket | SceneInstance | — | yes |
| `businesswoman_jacket_isabelle` | Business woman jacket | SceneInstance | — | yes |
| `businesswoman_jacket_sandy` | Sandy's business jacket | SceneInstance | — | yes |
| `businesswoman_pumps` | Business pumps | SceneInstance | — | yes |
| `businesswoman_pumps_beige` | Business pumps | SceneInstance | — | yes |
| `businesswoman_pumps_isabelle` | Business pumps | SceneInstance | — | yes |
| `businesswoman_pumps_sandy` | Sandy's business pumps | SceneInstance | — | yes |
| `businesswoman_skirt` | Business skirt | SceneInstance | — | yes |
| `businesswoman_skirt_beige` | Business skirt | SceneInstance | — | yes |
| `businesswoman_skirt_isabelle` | Business skirt | SceneInstance | — | yes |
| `businesswoman_skirt_sandy` | Sandy's business skirt | SceneInstance | — | yes |
| `camila_sandals` | Camila T-strap sandals | SceneInstance | — | yes |
| `camisole` | Woman camisole | Repository | — | yes |
| `Clifford` | Clifford | PrefabAsset | — | no |
| `corset` | Corset | SceneInstance | — | yes |
| `diosuit_booties` | DioSuit Booties (magnetic) | PrefabAsset | — | yes |
| `diosuit_booties_jenny` | Jenny's DioSuit Booties (magnetic) | SceneInstance | — | yes |
| `diosuit_booties_kate` | Kate's DioSuit Booties (magnetic) | SceneInstance | — | yes |
| `diosuit_booties_sandy` | Sandy's DioSuit Booties (magnetic) | SceneInstance | — | yes |
| `diosuit_booties_virginia` | Virginia's DioSuit Booties (magnetic) | SceneInstance | — | yes |
| `diosuit_boots_dave` | Dave's DioSuit Boots (male) (magnetic) | SceneInstance | — | yes |
| `diosuit_jacket` | DioSuit Jacket | PrefabAsset | — | yes |
| `diosuit_jacket_dave` | Dave's DioSuit Jacket (male) | SceneInstance | — | yes |
| `diosuit_jacket_jenny` | Jenny's DioSuit Jacket | SceneInstance | — | yes |
| `diosuit_jacket_kate` | Kate's DioSuit Jacket | SceneInstance | — | yes |
| `diosuit_jacket_sandy` | Sandy's DioSuit Jacket | SceneInstance | — | yes |
| `diosuit_jacket_virginia` | Virginia's DioSuit Jacket | SceneInstance | — | yes |
| `diosuit_pants` | DioSuit Pants | PrefabAsset | — | yes |
| `diosuit_pants_dave` | Dave's DioSuit Pants (male) | SceneInstance | — | yes |
| `diosuit_pants_jenny` | Jenny's DioSuit Pants | SceneInstance | — | yes |
| `diosuit_pants_kate` | Kate's DioSuit Pants | SceneInstance | — | yes |
| `diosuit_pants_sandy` | Sandy's DioSuit Pants | SceneInstance | — | yes |
| `diosuit_pants_virginia` | Virginia's DioSuit Pants | SceneInstance | — | yes |
| `egg1` | Vibrating egg | SceneInstance | — | yes |
| `elly_sandals` | Elly flat sandals | SceneInstance | — | yes |
| `fallfashion_coat` | Fashion cardigan | SceneInstance | — | yes |
| `fallfashion_dress` | Fashion dress (white) | SceneInstance | — | yes |
| `fallfashion_dress_black` | Fashion dress (black) | SceneInstance | — | yes |
| `fallfashion_dress_red` | Fashion dress (red) | SceneInstance | — | yes |
| `FemaleSweat` | Female sweat | PrefabAsset | — | no |
| `FemaleTear` | Female tear | PrefabAsset | — | no |
| `glasses_virginia` | Woman glasses | SceneInstance | — | yes |
| `Greyson` | Greyson | PrefabAsset | — | no |
| `HairBraidLoose` | Braid (loose) | PrefabAsset | — | no |
| `HairBun1 (black, bangs)` | Bun | PrefabAsset | — | no |
| `HairBun1 (black)` | Bun | PrefabAsset | — | no |
| `HairBunLoose` | Bun (loose) | PrefabAsset | — | no |
| `HairLongFlowing (brown)` | Bun | PrefabAsset | — | no |
| `HairLongLoose (blonde)` | Long hair (loose) | PrefabAsset | — | no |
| `HairLongStraight (black)` | HairLongStraight | PrefabAsset | — | no |
| `HairLongStraight (blonde)` | HairLongStraight | PrefabAsset | — | no |
| `HairMidStraight (black)` | Bun | PrefabAsset | — | no |
| `HairPonytail2 (black)` | Ponytail | PrefabAsset | — | no |
| `HairPonytail2 (blonde)` | Ponytail | PrefabAsset | — | no |
| `HairPonytailLong (black)` | Ponytail | PrefabAsset | — | no |
| `HairShort02 (black)` | Short hair | PrefabAsset | — | no |
| `HairShort03 (brown)` | Bun | PrefabAsset | — | no |
| `hotwork_bra_virginia` | Strapless lace bra | SceneInstance | — | yes |
| `hotwork_glasses_virginia` | Woman glasses | SceneInstance | — | yes |
| `hotwork_pumps_virginia` | Leather pumps | SceneInstance | — | yes |
| `hotwork_shirt_virginia` | Leather shirt | SceneInstance | — | yes |
| `hotwork_skirt_virginia` | Leather skirt | SceneInstance | — | yes |
| `latex_suit` | Latex suit (black) | SceneInstance | — | yes |
| `latex_suit_clear` | Latex suit (clear) | SceneInstance | — | yes |
| `latex_suit_natalie` | Latex suit (red) | SceneInstance | — | yes |
| `lightweight_bra` | Lightweight bra (white) | SceneInstance | — | yes |
| `lightweight_bra_black` | Lightweight bra (black) | SceneInstance | — | yes |
| `lightweight_panties` | Lightweight panties (white) | SceneInstance | — | yes |
| `lightweight_panties_black` | Lightweight panties (black) | SceneInstance | — | yes |
| `looseshirt` | Long loose shirt | SceneInstance | — | yes |
| `maid_apron` | Maid Apron | SceneInstance | — | yes |
| `maid_dress` | Maid Dress | SceneInstance | — | yes |
| `maid_headband` | Maid headband | SceneInstance | — | yes |
| `maid_shoes` | Maid shoes | SceneInstance | — | yes |
| `maid_stockings` | Maid stockings | SceneInstance | — | yes |
| `MaleTear` | Male tear | PrefabAsset | — | no |
| `nurse_cap` | Nurse cap | SceneInstance | — | yes |
| `nurse_dress` | Nurse dress | SceneInstance | — | yes |
| `nurse_panties` | Nurse panties | SceneInstance | — | yes |
| `nurse_shoes` | Maid shoes | SceneInstance | — | yes |
| `orbital_backpack` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_dave_shl` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_pods_dave` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_pods_sandy` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_pods_virginia` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_sandy_shl` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_backpack_virginia_shl` | Orbital Backpack | SceneInstance | — | yes |
| `orbital_boots` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_dave_shl` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_pods_dave` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_pods_sandy` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_pods_virginia` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_sandy_shl` | Orbital Boots | SceneInstance | — | yes |
| `orbital_boots_virginia_shl` | Orbital Boots | SceneInstance | — | yes |
| `orbital_gloves` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_dave_shl` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_pods_dave` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_pods_sandy` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_pods_virginia` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_sandy_shl` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_gloves_virginia_shl` | Orbital Gloves | SceneInstance | — | yes |
| `orbital_helmet` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_dave_shl` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_pods_dave` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_pods_sandy` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_pods_virginia` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_sandy_shl` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_helmet_virginia_shl` | Orbital Helmet | SceneInstance | — | yes |
| `orbital_hood` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_dave_shl` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_pods_dave` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_pods_sandy` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_pods_virginia` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_sandy_shl` | Orbital Hood | SceneInstance | — | yes |
| `orbital_hood_virginia_shl` | Orbital Hood | SceneInstance | — | yes |
| `orbital_suit` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_dave_shl` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_pods_dave` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_pods_sandy` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_pods_virginia` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_sandy_shl` | Orbital Suit | SceneInstance | — | yes |
| `orbital_suit_virginia_shl` | Orbital Suit | SceneInstance | — | yes |
| `orbital_undersuit` | Orbital Undersuit | SceneInstance | — | yes |
| `orbital_undersuit_pods_dave` | Orbital Undersuit | SceneInstance | — | yes |
| `orbital_undersuit_pods_sandy` | Orbital Undersuit | SceneInstance | — | yes |
| `orbital_undersuit_pods_virginia` | Orbital Undersuit | SceneInstance | — | yes |
| `orbital_undersuit_sandy_shl` | Orbital Undersuit | SceneInstance | — | yes |
| `orbital_undersuit_virginia_shl` | Orbital Undersuit | SceneInstance | — | yes |
| `overalls_sandy` | Overalls | SceneInstance | — | yes |
| `panties` | Lace panties | PrefabAsset | — | yes |
| `panties_sandy` | Lace panties | SceneInstance | — | yes |
| `pantyhose` | Pantyhose (white) | SceneInstance | — | yes |
| `pantyhose_black` | Pantyhose (black) | SceneInstance | — | yes |
| `PubicHairLandingStrip` | Landing Strip Pubic Hair | PrefabAsset | — | no |
| `PubicHairLandingStrip (blonde)` | Landing Strip Pubic Hair | PrefabAsset | — | no |
| `sandals` | Sandals (white) | SceneInstance | — | yes |
| `sandals_black` | Sandals (black) | SceneInstance | — | yes |
| `sandals_red` | Sandals (red) | SceneInstance | — | yes |
| `ShortsTorn` | Woman shorts (torn) | SceneInstance | — | yes |
| `skirt` | Skirt | SceneInstance | — | yes |
| `skirt_mom` | Mom's skirt | SceneInstance | — | yes |
| `sneakers` | Sneakers | SceneInstance | — | yes |
| `summer_bra` | Summer bikini bra | SceneInstance | — | yes |
| `summer_thong` | Summer bikini thong | SceneInstance | — | yes |
| `sweet_bra` | Sweet bra | SceneInstance | — | yes |
| `sweet_bra_black` | Sweet bra (black) | SceneInstance | — | yes |
| `sweet_bra_virginia` | Virginia's Sweet bra | SceneInstance | — | yes |
| `sweet_panties` | Sweet panties | SceneInstance | — | yes |
| `sweet_panties_black` | Sweet panties (black) | SceneInstance | — | yes |
| `sweet_panties_virginia` | Virginia's Sweet panties | SceneInstance | — | yes |
| `sweet_stockings` | Sweet stockings (black) | SceneInstance | — | yes |
| `sweet_stockings_black` | Sweet stockings (white) | SceneInstance | — | yes |
| `thigh_high_boots` | Platform thigh-high boots | SceneInstance | — | yes |
| `thigh_high_boots_natalie` | Platform thigh-high boots | SceneInstance | — | yes |
| `urbanedge_dress` | UrbanEdge Dress | SceneInstance | — | yes |
| `urbanedge_jacket` | UrbanEdge Jacket | SceneInstance | — | yes |
| `urbanedge_jacket_natalie` | UrbanEdge Jacket | SceneInstance | — | yes |
| `workpants` | Work pants | SceneInstance | — | yes |
| `workshirt` | Woman work shirt | SceneInstance | — | yes |
| `zapper` | Zapper | SceneInstance | — | no |

## 2.5. Containers (62)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `closet_office2` | Closet (wood) | SceneInstance | lock:`1` | yes |
| `cmd_locker_01` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `cmd_locker_02` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `cmd_locker_03` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `cmd_locker_04` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `cmd_locker_05` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `cmd_locker_06` | Locker (tall) | SceneInstance | lock:`cmd_locker` · `key_locker_cmd` | yes |
| `cmd_locker_07` | Locker (tall) | SceneInstance | lock:`cmd_locker` · `key_locker_cmd` | yes |
| `cmd_locker_08` | Locker (tall) | SceneInstance | lock:`cmd_locker` · `key_locker_cmd` | yes |
| `cmd_locker_interrogation_01` | Locker (tall) | SceneInstance | lock:`cmd_locker_interrogation` | yes |
| `cmd_spacesuit_closet_dave` | Spacesuit closet (Dave) | SceneInstance | lock:`20` | yes |
| `cmd_spacesuit_closet_frank` | Spacesuit closet (Frank) | SceneInstance | lock:`20` | yes |
| `cmd_spacesuit_closet_robert` | Spacesuit closet (Robert) | SceneInstance | lock:`20` | yes |
| `cmd_spacesuit_closet_sandy` | Spacesuit closet (Sandy) | SceneInstance | lock:`20` | yes |
| `cmd_spacesuit_closet_spare` | Spacesuit closet (spare) | SceneInstance | lock:`20` | yes |
| `cmd_spacesuit_closet_virginia` | Spacesuit closet (Virginia) | SceneInstance | lock:`20` | yes |
| `com_locker_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `dal_locker_01` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `dal_locker_02` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `dal_locker_03` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `dal_locker_04` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `dave_console` | Dave console | SceneInstance | — | yes |
| `gen_locker_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `gen_locker_2` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `gen_locker_bathroom` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `hab_locker_kitchen` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `hab_locker_sandy_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `hab_locker_sandy_2` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `hab_locker_virginia_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `hab_locker_virginia_2` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `laf` | My Mess | SceneInstance | lock:`1` | yes |
| `lafr` | My Kinky Mess | SceneInstance | lock:`1` | yes |
| `leash_handle` | Leash handle | SceneInstance | — | no |
| `lif_locker_01` | Closet (wood) | SceneInstance | lock:`1` | yes |
| `lif_locker_02` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01 (01)` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01 (02)` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01 (02)_01` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01 (02)_02` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_01 (02)_03` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_02` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `locker_03` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `med_locker_clean_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `med_locker_clean_2` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `rebel_belt_sandy` | Belt with bags | SceneInstance | — | yes |
| `rec_lounge_closet` | Closet (wood) | SceneInstance | lock:`1` | yes |
| `rec_sup_locker_1` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `rec_sup_locker_2` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `reserve` | Reserve | SceneInstance | — | yes |
| `shl_locker_05` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `shl_locker_06` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `shl_locker_07` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `shl_locker_08` | Locker (tall) | SceneInstance | lock:`1` | yes |
| `shl_spacesuit_closet_dave` | Spacesuit closet (Dave) | SceneInstance | lock:`20` | yes |
| `shl_spacesuit_closet_frank` | Spacesuit closet (Frank) | SceneInstance | lock:`20` | yes |
| `shl_spacesuit_closet_robert` | Spacesuit closet (Robert) | SceneInstance | lock:`20` | yes |
| `shl_spacesuit_closet_sandy` | Spacesuit closet (Sandy) | SceneInstance | lock:`20` | yes |
| `shl_spacesuit_closet_spare` | Spacesuit closet (spare) | SceneInstance | lock:`20` | yes |
| `shl_spacesuit_closet_virginia` | Spacesuit closet (Virginia) | SceneInstance | lock:`20` | yes |
| `toolbox` | Toolbox | SceneInstance | — | yes |
| `toolbox_yvan` | Yvan's toolbox | SceneInstance | — | yes |

## 2.6. Misc (24)

| ID | Display Name | Source | Lock / Related | Visible |
| --- | --- | --- | --- | --- |
| `airtight` | Airtight | SceneInstance | — | no |
| `businesswoman_necklace_sandy` | Business woman necklace | SceneInstance | — | yes |
| `convo_starter` | Convo Starter | SceneInstance | — | yes |
| `ctf_flag` | CTF Flag | SceneInstance | — | no |
| `dildo2` | Dildo | SceneInstance | — | yes |
| `drive_spinning_orbit` | Drive | SceneInstance | — | yes |
| `dru_larus_1` | Data Recording Unit | SceneInstance | — | yes |
| `electro_nipple_clamps` | Electro nipple clamps | SceneInstance | — | yes |
| `FemaleEyebrows` | Female eyelashes | PrefabAsset | — | no |
| `FemaleEyelashes` | Female eyelashes | PrefabAsset | — | no |
| `hotwork_necklace_virginia` | Jeweled necklace | SceneInstance | — | yes |
| `HotWorkNecklace` | Jeweled necklace | SceneInstance | — | yes |
| `MaleEyelashes` | Male eyelashes | PrefabAsset | — | no |
| `NippleClamps` | Nipple clamps | SceneInstance | — | yes |
| `PlayerAgent` | Object short name | SceneInstance | — | yes |
| `plug2` | Plug | SceneInstance | — | yes |
| `Scalp Female Black` | Scalp | PrefabAsset | — | no |
| `Scalp Female Blonde` | Scalp | PrefabAsset | — | no |
| `Scalp Female Brown` | Scalp | PrefabAsset | — | no |
| `Sci-Fi Handlight` | Handlight | SceneInstance | — | yes |
| `spaghetti` | Plate of spaghetti | SceneInstance | — | yes |
| `tape_player_robert_on_sirens` | Tape player | SceneInstance | — | yes |
| `target` | Target | Repository | — | no |
| `WPN_Eder22_magazine` | Eder 22 magazine (.40 S&W) | SceneInstance | — | yes |

## 3. Verified `AttachmentTemplate` Names & Carry Slots

Stored in `Proto.Repository.attachmentTemplates` (`+0x70`) and attached at runtime via `Proto.Item::AddSingleAttachment` (`0x7DC840`) / `RemoveSingleAttachment` (`0x7EFFC0`):

| Template Name | Usage | Notes |
| --- | --- | --- |
| `CarryingShoulder` | Over-the-shoulder carry (`carriersData` key `"shoulder"`) | Applies carrier arm body-override pose and movement speed cap; pair with `Proto.ActionManager::CarryPutdown` (`0x8293E0`) |
| `CarryingDouble` | Front two-arm cradle carry (`carriersData` key `"front"`) | Applies front-carry pose and movement speed cap; carried target is attached to `Util.CarryData.handle (+0x10)` |

Character `carriersData` (`Proto.Character +0xB38`, `FakeDictionary<string, Util.CarryData>`):
- Key `"shoulder"` -> shoulder carry anchor (`handle +0x10`, `offsetOnPutdown +0x20`).
- Key `"front"` -> front carry anchor (`handle +0x10`, `offsetOnPutdown +0x20`).
- Active carrier attachment pointer on the carrying character: `Proto.Character.carrierAttachment` (`+0xBB0`).

## 4. Human Character Presets (`Proto.CharacterTemplate`)

Verified human presets present in v0.23 (`level2` / `Proto.Repository`) usable for cloning, appearance swaps, and co-op distinct avatar assignment:

| Preset Name | Notes |
| --- | --- |
| `Sandy` | Default player character (`Actor.uid = "sandy"`) |
| `Virginia` | Distinct face/skin + `Hair_Virginia` hidden hair kit |
| `Kate` | Distinct face/skin + `Ponytail_Kate` hidden hair kit |
| `Jenny` | Distinct human preset |
| `Natalie` | Distinct human preset |
| `Mina` | Distinct human preset |
| `Laura` | Distinct human preset |
| `Gail` | Distinct human preset |
| `Isabelle` | Distinct human preset |

> **Cloning note:** Always clone a `CharacterTemplate` via `UnityEngine.Object::Instantiate` before mutating or unpacking `initialItemKits`, and strip `(Clone)` suffixes when comparing template names. When swapping hair/eyebrow/eyelash hidden items (`displayedOnScreen == 0`), disable `Operable.available (+0x308)` and all child `Collider`s so hair attachments never pollute `DetectOperables` or the ActionWheel.

## 5. `CharacterModel` Vitals Traits (14) & Emotions (3)

All traits live on `Proto.CharacterModel` (`Trait.value +0x20`, `Trait.previousValue +0x24`, `Trait.frozen +0x50`); emotions expose `Emotion.value +0x18`.

| Field | Offset on `CharacterModel` | Type | Visible / Audible Effects |
| --- | --- | --- | --- |
| `health` | `+0x50` | `Proto.Trait` | Injury/pain vocalizations, unconscious threshold |
| `willpower` | `+0x68` | `Proto.Trait` | Resistance / surrender state |
| `comfort` | `+0x70` | `Proto.Trait` | Facial expression descriptors, idle posture |
| `stamina` | `+0x88` | `Proto.Trait` | Breathing cadence & intensity, fatigue posture |
| `focus` | `+0xA0` | `Proto.Trait` | Consciousness / alertness |
| `desire` | `+0xD0` | `Proto.Trait` | Arousal expression & nipple/skin response |
| `pleasure` | `+0xD8` | `Proto.Trait` | Arousal vocalizations, facial expressions, breathing |
| `orgasm` | `+0xE0` | `Proto.Trait` | Peak expression, vocalizations, breathing surge |
| `afterglow` | `+0xE8` | `Proto.Trait` | Post-peak relaxed expression & breathing |
| `temperature` | `+0xF0` | `Proto.Trait` | Drives `UpdateNipples` (`0x766520`) & skin state |
| `balance` | `+0xF8` | `Proto.Trait` | Stagger / knockdown stability |
| `wetness` | `+0x100` | `Proto.Trait` | Drives `UpdateSkinShine` (`0x7666A0`) |
| `oil` | `+0x108` | `Proto.Trait` | Drives `UpdateSkinShine` (`0x7666A0`) |
| `sweat` | `+0x110` | `Proto.Trait` | Drives `UpdateSkinShine` (`0x7666A0`) |
| `contentment` | `+0x118` | `Proto.Emotion` | Emotion blend for `GetBodyExpressionDescriptor` (`0x72EA40`) |
| `excitation` | `+0x120` | `Proto.Emotion` | Emotion blend & breathing intensity |
| `motivation` | `+0x128` | `Proto.Emotion` | Emotion blend & posture energy |

## 6. `_PlayerController custom (generic)` Animation Layers & Key States

The player `AnimatorController` (`_PlayerController custom (generic)`) defines 1,287 total state entries across specialized layers. Key layers and verified state names used by `Proto.Character::PlaySingleAnimation` (`0x745E50`) and operation playback:

| Layer Name | Typical Weight / Role | Verified State Names |
| --- | --- | --- |
| `Base Layer` | Locomotion, crouch, prone, idle | Driven by speed, stance (`+0x660`), posture |
| `OperationUpperBody` | Upper-body item & world interactions | `OpenDoor`, `CloseDoor`, `Pickup`, `Drop`, `Equip`, `Unequip` |
| `OperationFullBody` | Full-body interactions & carry pickup/putdown | `PickupShoulder`, `PickupDouble`, `PutdownShoulder`, `PutdownDouble`, `TakeFront`, `Use` |
| `SingleUpperBody` | One-shot upper-body gestures | Triggered via `PlaySingleAnimation` |
| `SingleFullBody` | One-shot full-body recovery / transitions | `ProneBackToStanding`, `ProneFrontToStanding` |
| `HitFullBody` | Directional hit-react impulses | `HitFrontChest`, `HitFrontAbdomen`, `HitFrontHead` |
| Body Override (`bodyOverrideIndexes +0x4A0[3]`) | Standing `Shift` limb control & carrying arms | Controlled by `RagdollController.isUsingArms (+0x5A5)` and `Item::UpdateBodyOverrideLayerWeight` (`0x7F5380`) |
| Expression Layers (`+0xDC0..+0xDD0`) | Cached layer indices on `Character` | `layerBodyFull (+0xDC0)`, `layerFacialFull (+0xDC4)`, `layerFacialPartial (+0xDC8)`, `layerViseme (+0xDCC)`, `layerHead (+0xDD0)` |
