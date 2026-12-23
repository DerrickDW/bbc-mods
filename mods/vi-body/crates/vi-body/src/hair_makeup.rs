//! Native Hairstyle, Hair Color, Fully Customizable Makeup, Gender-Isolated Lips,
//! Eyebrows, Eyelashes, Fingernails, Toenails, and Facial Hair browser for the
//! Safehouse Wardrobe `"Body Studio"` tab (`vi_body.dll`).
//!
//! - Dynamically walks the Xbox title's live `CatalogTree` (`[base + 0x0ABB_8E50]`) across ALL Salon,
//!   Barber, Creative Styles (`0xCDD0_2A5D`), and Manicure (`0x02BC_56B7`) roots.
//! - Dynamically walks the Xbox title's live `ItemDef` Swiss hash table (`[base + 0x0AB5_66C0]`, stride
//!   `0x58`, verified from `0x143E24460..0x143E24538`) to expose every loaded independent makeup,
//!   lip, brow, lash, fingernail, and toenail layer with strict female (`0x6D15_5A1B`) vs male
//!   (`0x1C2B_2213`) gender isolation.
//! - Resolves real valid variants directly from `ItemDef + 0x0C/+0x10` (walking `+0x04` parent),
//!   fixing both 1-piece `OutfitDef`s and non-`BASE_VARIANT` pieces so every option applies cleanly
//!   on BOTH the real player ped AND the Safehouse Wardrobe preview clone ped.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::mem::size_of;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use body_core::{BodyDetails, BodySkinShade, CharacterSlot};

use crate::body_details;
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::state;
use crate::wardrobe_naked::{self, Step, WornPiece};
use crate::wardrobe_studio;

// Verified 1.0.2.1 RVAs.
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_ITEM_STORE_PTR: usize = 0x0AB5_66C0;
const RVA_DISABLED_ITEMS_COUNT: usize = 0x0AB5_68FC;
const RVA_DISABLED_ITEMS_PTR: usize = 0x0AB5_6900;
const RVA_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_VARIANT_VALID: usize = 0x03E4_7940;
const RVA_OUTFIT_DEF: usize = 0x03E4_79A0;
const RVA_SHOP_ITEM_META: usize = 0x01B6_04C0;
// Verified from `req_add` (`0x141D8E21B..0x141D8E25D`): returns restriction tag ptr whose `+0x08`
// token must appear in `[base + 0x078A_94E0]` (count at `[base + 0x078A_94DC]`) for `req_add` to succeed.
const RVA_GET_NUDE_TOKEN: usize = 0x03E4_9960;
const RVA_ALLOWED_TOKENS_COUNT: usize = 0x078A_94DC;
const RVA_ALLOWED_TOKENS_PTR: usize = 0x078A_94E0;

const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;
const BASE_VARIANT: u32 = 0x44E2_1C90;

// Verified the Xbox title salon/barber/makeup/manicure `CatalogNode` hashes (`catalog_shop_sp.zmt.xml`).
const NODE_HAIRSTYLE: u32 = 0x30EB_82C6;
const NODE_HAIR_COLOR: u32 = 0x692E_CC91;
const NODE_CREATIVE_STYLES: u32 = 0xCDD0_2A5D;
const NODE_MAKEUP: u32 = 0x114C_7BD5;
const NODE_MANICURE: u32 = 0x02BC_56B7;
const NODE_FACIAL_HAIR: u32 = 0x509D_E9C8;
const NODE_FACIAL_HAIR_COLOR: u32 = 0x3F76_EDD7;
const NODE_SHAVES: u32 = 0x6683_B22B;

// Verified the Xbox title Tattoo Parlor `CatalogRoot` / `CatalogNode` hashes (`shops_v1.json`).
const NODE_TATTOO_1: u32 = 0x7073_4FA0;
const NODE_TATTOO_2: u32 = 0x2587_FED1;
const TATTOO_NODES: &[u32] = &[NODE_TATTOO_1, NODE_TATTOO_2];
const TATTOO_SHOP_ROOTS: &[u32] = &[
    0x3C36_0116, // Tattoo Parlor shop type #1
    0x5552_F91C, // Tattoo Parlor shop type #2
    0x8E25_C4FF, 0x3ADC_9E6A, 0x97B9_F4A0, 0xBE8B_C243, 0xD17A_6818, 0x0843_5CAA,
    0x2033_2F9A, 0x6E29_2177, 0x7BE2_2078, 0xBF30_4384, 0xE5CC_3AC5,
    0x7532_BDDA, 0x2431_B20B, 0x028B_F220, 0x1BA2_0ABA, 0x3F69_907C, 0x7E65_D03C,
    0x8E36_096E, 0xA095_AE2D, 0xBBC4_648A, 0xC57E_9CA8, 0xF2C5_528B,
];

// Verified the Xbox title Clothing Shop & Wardrobe `CatalogRoot` hashes (`shops_v1.json`) for real
// player-wearable Earrings (`SLOT_PIERCING_COMBO = 0x1B2A_E76C`) and Wardrobe-listed Piercings.
const CLOTHING_SHOP_ROOTS: &[u32] = &[
    CAT_WARDROBE_LUCIA,
    CAT_WARDROBE_JASON,
    0x9D28_EA9C, // Clothing Shop (Lucia)
    0x39C5_D33F, // Clothing Shop (Jason)
    0x817A_7937, // Clothing Shop #5
    0x3A7D_C748, // Clothing Shop #6
    0x78A1_6518, // Clothing Shop #7
];

// Verified extra styled non-multi Female Earrings (`0x1B2A_E76C`, audited from `shops_v1.json` —
// real drawables + tint palettes: studs, extra drops, extra hoops, extra colourways; zero NPC
// `piercingsmulti` combos and zero abstract parent templates).
const EXTRA_FEMALE_EARRINGS: &[u32] = &[
    0xF2B7_3A8D, // piercingsdangle_fr1_001
    0x8BCC_6FC8, // piercingsdrop_fr1_000
    0xC15C_17A3, // piercingsdrop_fr1_001
    0xCB14_B8D5, // piercingshoop_fr1_001
    0x93E4_4DEA, // piercingshoop_fr1_007
    0x2F4F_04C1, // piercingshoop_fr1_009
    0xFF72_B62F, // piercingshoop_fr1_009 (gold)
    0x4639_19C2, // piercingsstud_fr1_002
    0xEA7C_2020, // piercingsstud_fr1_002
    0x5D17_1207, // piercingsstud_fr1_011 (gold)
];

// Verified extra styled leaf piercings with real material presets not listed in Parlor #1
// (`shops_v1.json` audit): Female Nose Hoop 003 + Nose Stud 001, Male Earrings Hoops 002 + 003,
// Male Lip Hoop 000.
const EXTRA_FEMALE_NOSE: &[u32] = &[0x1AF0_7B93, 0xCC65_BA0E];
const EXTRA_MALE_EARRINGS: &[u32] = &[0x37BD_560C, 0x64DA_1894];
const EXTRA_MALE_LIP: &[u32] = &[0xBF4F_47CE];

const TAG_DECORATIONS: u32 = 0xD9F1_087B;
const TAG_VAL_TATTOO: u32 = 0x43D7_60CB; // joaat("tattoo")

const GROOMING_NODES: &[u32] = &[
    NODE_HAIRSTYLE,
    NODE_HAIR_COLOR,
    NODE_CREATIVE_STYLES,
    NODE_MAKEUP,
    NODE_MANICURE,
    NODE_FACIAL_HAIR,
    NODE_FACIAL_HAIR_COLOR,
    NODE_SHAVES,
];

// Verified the Xbox title `ItemDef` rig/gender, exclusion & overlay tag keys (`0x143E47B90`, `0x142777BB0`, `0x14278EF48`).
const TAG_KEY_RIG: u32 = 0x3A57_A0FC;
const TAG_RIG_FEMALE: u32 = 0x6D15_5A1B;
const TAG_RIG_MALE: u32 = 0x1C2B_2213;
const TAG_KEY_EXCLUSION: u32 = 0x002F_77D9;
const EXCLUDED_FLAG_VALUES: &[u32] = &[
    0x1868_C65D,
    0x43D7_60CB,
    0x7407_7CA0,
    0xB168_17F9,
    0xC3A3_9A9F,
];

// Verified grooming, makeup, lip, brow, lash & nail slot hashes (`db_all.pkl` + `names.json`).
const SLOT_HAIR: u32 = 0x864B_03AE;
const SLOT_HAIRCOLOR: u32 = 0x83BC_550A;
const SLOT_BEARD: u32 = 0x44D2_709F;
const SLOT_BEARDCOLOR: u32 = 0x435C_1AA9;
const SLOT_MAKEUP_FACEFULL: u32 = 0xD45C_C3CE;
const SLOT_MAKEUP_LIP_FINISH: u32 = 0xA9B1_6C2E;
const SLOT_MAKEUP_LIP_LINER: u32 = 0xA755_7DF9;
const SLOT_MAKEUP_LIPSTICK: u32 = 0x9F7C_E58F;
const SLOT_MAKEUP_EYESHADOW: u32 = 0x8CBF_FD53;
const SLOT_MAKEUP_EYELINER: u32 = 0x424F_80A0;
const SLOT_MAKEUP_BLUSH: u32 = 0x8397_3CBA;
const SLOT_MAKEUP_BROWS: u32 = 0x0242_A48F;
const SLOT_BROWS: u32 = 0x7C50_AD43;
const SLOT_BROWS_COLOR: u32 = 0xBC5D_1108;
const SLOT_MAKEUP_LASHES: u32 = 0x637B_C818;
const SLOT_LASHES: u32 = 0x83A6_64E7;
const SLOT_LASHES_COLOR: u32 = 0xBB5A_1E47;
const SLOT_MAKEUP_LASHES_COLOR: u32 = 0xB451_C220;
const SLOT_FINGERNAILS: u32 = 0xB7F3_ECA1;
const SLOT_TOENAILS: u32 = 0xC946_9A2B;
const SLOT_MAKEUP_LEGACY_1: u32 = 0x53A1_EC2C;
const SLOT_MAKEUP_LEGACY_2: u32 = 0xDE33_F3D3;
const SLOT_MAKEUP_LEGACY_3: u32 = 0xAD3E_B62B;

// Verified independent native Piercing, Teeth/Grills & Jason Body Hair `ItemDef` slot hashes
// (`shops_v1.json` + `packs.rpf`).
const SLOT_PIERCING_COMBO: u32 = 0x1B2A_E76C;       // joaat("piercings"): Earrings & multi combos
const SLOT_PIERCING_EARLOBES: u32 = 0xCC22_98F7;    // Earlobe hoops/studs/multi
const SLOT_PIERCING_UPPER_EAR_L: u32 = 0x3F69_BB8E; // Upper ear (left) helix/multi
const SLOT_PIERCING_UPPER_EAR_R: u32 = 0x93D0_787E; // Upper ear (right) helix/bars/hoops
const SLOT_PIERCING_NOSE: u32 = 0xDF1E_409B;        // Nose hoops/studs/multi
const SLOT_PIERCING_LIP: u32 = 0x0F32_7CC6;         // Lip hoops/multi
const SLOT_PIERCING_BROW_L: u32 = 0xC003_799B;      // Left eyebrow bars/hoops
const SLOT_PIERCING_BROW_R: u32 = 0x5C24_26FA;      // Right eyebrow bars/hoops
const SLOT_TEETH_GRILLS: u32 = 0xB1B1_9590;         // Teeth / Grills (female & male)
const SLOT_CHEST_HAIR: u32 = body_details::SLOT_CHEST_HAIR;             // joaat("chesthair") — Jason 3D chest & arm hair
const SLOT_CHEST_HAIR_COLOR: u32 = body_details::SLOT_CHEST_HAIR_COLOR; // Jason chest & arm hair color
const SLOT_LEG_HAIR: u32 = body_details::SLOT_LEG_HAIR;                 // joaat("leghair") — Jason 3D leg hair
const SLOT_LEG_HAIR_COLOR: u32 = body_details::SLOT_LEG_HAIR_COLOR;     // Jason leg hair color
const SLOT_FULL_BODY_HAIR: u32 = body_details::SLOT_FULL_BODY_HAIR;     // joaat("bodyhair") — Jason full body hair (male-only here)
const SLOT_SKINTONE: u32 = body_details::SLOT_SKINTONE; // native unisex CSkinTone wardrobe slot (123 retail shades)
const TAG_KEY_SKIN_TONE: u32 = 0x0D6D_E047;         // ItemDef tag key -> CSkinTone hash (`27a7a4ef`)
const TAG_KEY_ETHNICITY: u32 = 0x6BA0_D406;         // ItemDef tag key -> ethnicity (`joaat("ethnicity")`)

const MAKEUP_PRESET_SLOTS: &[u32] = &[
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_MAKEUP_LASHES,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
];

/// Exact 22 male NPC lip shades (`0x9F7C_E58F`) audited from all 36,073 assemblies in `packs.rpf`.
/// Strictly isolated to Jason (Male) so Jason gets ONLY male lips and zero female lipsticks.
const MALE_LIP_ITEMS: &[u32] = &[
    0x1651_5351,
    0x1743_8C7F,
    0x248D_E582,
    0x2504_CB69,
    0x304D_BED3,
    0x4A2F_CF42,
    0x5451_D059,
    0x6316_A464,
    0x6A61_E222,
    0x714E_40D3,
    0x8729_373F,
    0x87E4_882E,
    0xABBC_FE26,
    0xBB77_9357,
    0xBB8C_2008,
    0xBE38_DAA7,
    0xCB89_F549,
    0xCD4E_C2E1,
    0xCD4F_C38F,
    0xE3AC_EF9D,
    0xED6A_773C,
    0xF4C4_C7BA,
];

/// The 11 strictly male-only lip shades excluded from Female (Lucia / Mandy / Vicky) Lips.
const MALE_ONLY_LIP_ITEMS: &[u32] = &[
    0x1743_8C7F,
    0x2504_CB69,
    0x304D_BED3,
    0x4A2F_CF42,
    0x6316_A464,
    0x6A61_E222,
    0x714E_40D3,
    0x87E4_882E,
    0xBE38_DAA7,
    0xCB89_F549,
    0xF4C4_C7BA,
];

#[repr(C)]
struct CatalogRoot {
    hash: u32,
    _pad0: u32,
    kids: *mut *mut u8,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut [u8; 0x18],
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogRoot>() == 0x28);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroomCategory {
    Hairstyle,
    HairColor,
    SkinTone,
    MakeupPreset,
    Eyeshadow,
    Eyeliner,
    FaceMakeup,
    Blush,
    Lips,
    LipGloss,
    LipLiner,
    Eyebrows,
    EyebrowColor,
    Eyelashes,
    EyelashColor,
    Fingernails,
    Toenails,
    FacialHair,
    FacialHairColor,
    Earrings,
    PiercingsUpperEarL,
    PiercingsUpperEarR,
    PiercingsNose,
    PiercingsLip,
    PiercingsBrowL,
    PiercingsBrowR,
    TeethGrills,
    ChestHair,
    LegHair,
    FullBodyHair,
    TattooHead,
    TattooLeftArm,
    TattooRightArm,
    TattooHands,
    TattooChest,
    TattooBack,
    TattooLeftLeg,
    TattooRightLeg,
}

const TATTOO_CATEGORIES: &[GroomCategory] = &[
    GroomCategory::TattooHead,
    GroomCategory::TattooLeftArm,
    GroomCategory::TattooRightArm,
    GroomCategory::TattooHands,
    GroomCategory::TattooChest,
    GroomCategory::TattooBack,
    GroomCategory::TattooLeftLeg,
    GroomCategory::TattooRightLeg,
];

#[inline]
pub const fn is_tattoo_category(cat: GroomCategory) -> bool {
    matches!(
        cat,
        GroomCategory::TattooHead
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooHands
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg
    )
}

#[inline]
const fn tattoo_fallback_prefix(cat: GroomCategory) -> &'static str {
    match cat {
        GroomCategory::TattooHead => "Head Tattoo",
        GroomCategory::TattooLeftArm => "Left Arm Tattoo",
        GroomCategory::TattooRightArm => "Right Arm Tattoo",
        GroomCategory::TattooHands => "Hand Tattoo",
        GroomCategory::TattooChest => "Chest Tattoo",
        GroomCategory::TattooBack => "Back Tattoo",
        GroomCategory::TattooLeftLeg => "Left Leg Tattoo",
        GroomCategory::TattooRightLeg => "Right Leg Tattoo",
        _ => "Tattoo",
    }
}

const ALL_CATEGORIES: &[GroomCategory] = &[
    GroomCategory::Hairstyle,
    GroomCategory::HairColor,
    GroomCategory::SkinTone,
    GroomCategory::MakeupPreset,
    GroomCategory::Eyeshadow,
    GroomCategory::Eyeliner,
    GroomCategory::FaceMakeup,
    GroomCategory::Blush,
    GroomCategory::Lips,
    GroomCategory::LipGloss,
    GroomCategory::LipLiner,
    GroomCategory::Eyebrows,
    GroomCategory::EyebrowColor,
    GroomCategory::Eyelashes,
    GroomCategory::EyelashColor,
    GroomCategory::Fingernails,
    GroomCategory::Toenails,
    GroomCategory::FacialHair,
    GroomCategory::FacialHairColor,
    GroomCategory::Earrings,
    GroomCategory::PiercingsUpperEarL,
    GroomCategory::PiercingsUpperEarR,
    GroomCategory::PiercingsNose,
    GroomCategory::PiercingsLip,
    GroomCategory::PiercingsBrowL,
    GroomCategory::PiercingsBrowR,
    GroomCategory::TeethGrills,
    GroomCategory::ChestHair,
    GroomCategory::LegHair,
    GroomCategory::FullBodyHair,
    GroomCategory::TattooHead,
    GroomCategory::TattooLeftArm,
    GroomCategory::TattooRightArm,
    GroomCategory::TattooHands,
    GroomCategory::TattooChest,
    GroomCategory::TattooBack,
    GroomCategory::TattooLeftLeg,
    GroomCategory::TattooRightLeg,
];

#[derive(Clone, Debug)]
struct StyleOption {
    label: String,
    /// `0` means "None / Remove" (valid for optional makeup, lips, brows, lashes, nails, facial hair).
    item: u32,
    variant: u32,
    /// Resolved leaf `(item, variant, slot)` pieces applied atomically.
    leaf_pieces: Vec<(u32, u32, u32)>,
}

#[derive(Default)]
struct GenderCatalog {
    lists: HashMap<GroomCategory, Vec<StyleOption>>,
}

impl GenderCatalog {
    fn list(&self, cat: GroomCategory) -> &[StyleOption] {
        self.lists.get(&cat).map(|v| v.as_slice()).unwrap_or(&[])
    }
    fn list_mut(&mut self, cat: GroomCategory) -> &mut Vec<StyleOption> {
        self.lists.entry(cat).or_default()
    }
}

#[derive(Clone, Debug)]
enum PendingGroomApply {
    SetOption {
        cat: GroomCategory,
        run_after_ms: u64,
    },
    RestoreCategory {
        cat: GroomCategory,
        run_after_ms: u64,
    },
    ApplySnapshot {
        pieces: Vec<(u32, u32, u32)>,
        face_only: bool,
        run_after_ms: u64,
    },
    ClearAllBodyHair {
        run_after_ms: u64,
    },
}

struct HairMakeupState {
    cached_sig: u64,
    had_text_ctx: bool,
    female: GenderCatalog,
    male: GenderCatalog,
    active_is_male: bool,
    indices: HashMap<GroomCategory, usize>,
    prepends: HashMap<GroomCategory, StyleOption>,
    /// Snapshot of grooming pieces worn when entering Body Studio (for single-row Reset).
    initial_worn: Vec<WornPiece>,
    /// Last submitted `(item_hashes, applied_at_ms)` per category so rapid scrolling removes
    /// in-flight async pieces cleanly and flags any piece that failed to commit.
    last_applied: HashMap<GroomCategory, (Vec<u32>, u64)>,
    /// Dynamically discovered `ItemDef` slot hashes and leaf item hashes per anatomical tattoo zone.
    /// Tracking per-zone leaf item hashes guarantees mix-and-match isolation even across shared
    /// boundary slots (e.g. `0xB249C93B` Left/Right Arm or `0x12926679` Head/Chest).
    tattoo_zone_slots: HashMap<GroomCategory, Vec<u32>>,
    tattoo_zone_items: HashMap<GroomCategory, HashSet<u32>>,
    pending: VecDeque<PendingGroomApply>,
    retries: u8,
}

impl PendingGroomApply {
    fn category(&self) -> Option<GroomCategory> {
        match self {
            Self::SetOption { cat, .. } | Self::RestoreCategory { cat, .. } => Some(*cat),
            _ => None,
        }
    }

    fn replaces(&self, old: &Self) -> bool {
        match self {
            Self::SetOption { cat, .. } | Self::RestoreCategory { cat, .. } =>
                old.category() == Some(*cat),
            Self::ClearAllBodyHair { .. } => matches!(old, Self::ClearAllBodyHair { .. })
                || matches!(old.category(), Some(GroomCategory::ChestHair | GroomCategory::LegHair | GroomCategory::FullBodyHair)),
            Self::ApplySnapshot { face_only, .. } => {
                if !face_only { return true; }
                match old {
                    Self::ClearAllBodyHair { .. } => false,
                    Self::ApplySnapshot { face_only, .. } => *face_only,
                    _ => old.category().is_some_and(crate::wardrobe_studio::is_face_groom_category),
                }
            }
        }
    }
}

impl HairMakeupState {
    fn enqueue(&mut self, edit: PendingGroomApply) {
        // A retry belongs to the current job, not to the last slider moved.
        if self.pending.front().is_none_or(|front| edit.replaces(front)) {
            self.retries = 0;
        }
        self.pending.retain(|prev| !edit.replaces(prev));
        self.pending.push_back(edit);
    }

    // A snapshot or group reset can resync many sliders. Preserve choices
    // made after that job, including temporary options prepended to a list.
    fn sync_applied(&mut self, sync: impl FnOnce(&mut Self)) {
        let newer: Vec<_> = self.pending.iter().skip(1).filter_map(|p| {
            let cat = p.category()?;
            Some((cat, idx_val(self, cat), self.prepends.get(&cat).cloned()))
        }).collect();
        sync(self);
        for (cat, index, prepend) in newer {
            set_idx(self, cat, index);
            if let Some(opt) = prepend { self.prepends.insert(cat, opt); }
            else { self.prepends.remove(&cat); }
        }
    }
}

static STATE: Mutex<Option<HairMakeupState>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct SalonHair {
    slot: CharacterSlot,
    ped: usize,
    item: u32,
}

type SalonLook = HashMap<u32, (u32, u32)>;

struct SalonVisit {
    entry: SalonHair,
    before: SalonLook,
    closed_ms: Option<u64>,
    candidate: Option<SalonLook>,
}

static SALON_ENTRY: Mutex<Option<SalonVisit>> = Mutex::new(None);

// A purchase can arrive after SHOP_MENU closes, including in the gap
// before the next character scan. Keep the request hook read-only until then.
pub(crate) fn salon_handoff_pending() -> bool {
    SALON_ENTRY.try_lock().map_or(true, |visit| visit.is_some())
}

fn salon_look(worn: &[WornPiece]) -> Option<SalonLook> {
    if !worn.iter().any(|p| p.slot == body_details::SLOT_HEADS && p.item != 0) {
        return None;
    }
    let look: SalonLook = worn.iter()
        .filter(|p| p.item != 0 && p.slot != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&p.slot))
        .map(|p| (p.slot, (p.item, p.variant)))
        .collect();
    (!look.is_empty()).then_some(look)
}

impl SalonVisit {
    // The player and the preview clone may disagree as the chair closes.
    // Require two consecutive complete player reads after the native handoff.
    fn settled(&mut self, now: u64, look: Option<SalonLook>) -> bool {
        let elapsed = now.saturating_sub(*self.closed_ms.get_or_insert(now));
        // The old outfit can remain visible throughout the exit animation.
        // Give it the full timeout before treating it as a cancelled visit.
        let changed = look.as_ref().is_some_and(|current| *current != self.before);
        let ready = elapsed >= 450 && changed && self.candidate == look;
        self.candidate = look;
        ready
    }
}

/// Pause background composition until the salon has committed to the same player.
pub fn tick_salon(open: bool, other_shop: bool, player: Option<(usize, CharacterSlot)>, now: u64) -> bool {
    let mut visit = SALON_ENTRY.lock().unwrap_or_else(|e| e.into_inner());
    if !open && visit.is_none() {
        return false;
    }
    let Some((ped, slot)) = player else {
        *visit = None;
        return open;
    };
    if visit.as_ref().is_some_and(|v| v.entry.ped != ped || v.entry.slot != slot) || other_shop {
        *visit = None;
    }
    if open {
        if visit.as_ref().is_none_or(|v| v.closed_ms.is_some()) {
            *visit = salon_look(&wardrobe_naked::complete_worn_pieces(ped)).map(|before| {
                let item = before.get(&SLOT_HAIR).map_or(0, |p| p.0);
                SalonVisit { entry: SalonHair { slot, ped, item }, before, closed_ms: None, candidate: None }
            });
        }
        return true;
    }
    let Some(v) = visit.as_mut() else { return false };
    if v.closed_ms.is_some_and(|t| now.saturating_sub(t) > 2500) {
        *visit = None;
        return false;
    }
    if !v.settled(now, salon_look(&wardrobe_naked::complete_worn_pieces(ped))) {
        return true;
    }
    let Some(v) = visit.take() else { return false };
    drop(visit);
    if let Some(look) = v.candidate.filter(|look| *look != v.before) {
        adopt_salon_grooming_on_exit(v.entry, look);
        tracing::info!("vi_body [salon]: adopted settled {slot:?} grooming");
    }
    false
}

fn salon_replaced_hair(entry: Option<SalonHair>, slot: CharacterSlot, ped: usize, item: u32) -> bool {
    item != 0 && entry.is_some_and(|old| old.ped == ped && old.slot == slot && old.item != 0 && old.item != item)
}

/// Per-character live `SLOT_SKINTONE` (`0x2B7F_9BC8`) override chosen in Body Studio:
/// - `u64::MAX`: no live override (defer to assigned `FacePreset.grooming` / `BodySkinShade`).
/// - `0`: user explicitly picked `Default` / stock skin tone.
/// - nonzero: `((item as u64) << 32) | (variant as u64)`.
static LIVE_SKIN_TONE_OVERRIDE: [AtomicU64; 4] = [
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
];
/// Genuine vanilla stock `SLOT_SKINTONE` observed on each character BEFORE `vi_body` applies any
/// custom `SLOT_SKINTONE` (`u64::MAX` = not observed yet, `0` = vanilla wears no `SLOT_SKINTONE`).
static STOCK_SKIN_TONE: [AtomicU64; 4] = [
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
    AtomicU64::new(u64::MAX),
];
/// Cached last `SLOT_SKINTONE` item hash synced into `body_details::USER_SKIN_TONE` per slot
/// (`u32::MAX` = uninitialized) so the 150ms loop never calls `RVA_ITEM_DEF` redundantly.
static LAST_SYNCED_SKINTONE_ITEM: [AtomicU32; 4] = [
    AtomicU32::new(u32::MAX),
    AtomicU32::new(u32::MAX),
    AtomicU32::new(u32::MAX),
    AtomicU32::new(u32::MAX),
];
static LAST_SKINTONE_STEP_MS: AtomicU64 = AtomicU64::new(0);
static LAST_GROOM_APPLY_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn slot_idx(slot: CharacterSlot) -> usize {
    match slot {
        CharacterSlot::Mandy => 0,
        CharacterSlot::Vicky => 1,
        CharacterSlot::Lucia => 2,
        CharacterSlot::Jason => 3,
    }
}

#[inline]
fn pack_piece(item: u32, var: u32) -> u64 {
    if item == 0 {
        0
    } else {
        let v = if var != 0 { var } else { BASE_VARIANT };
        ((item as u64) << 32) | (v as u64)
    }
}

#[inline]
fn unpack_piece(packed: u64) -> Option<(u32, u32)> {
    if packed == u64::MAX || packed == 0 {
        None
    } else {
        let item = (packed >> 32) as u32;
        let var = (packed & 0xFFFF_FFFF) as u32;
        (item != 0).then_some((item, if var != 0 { var } else { BASE_VARIANT }))
    }
}

fn record_live_skin_tone(slot: CharacterSlot, item: u32, var: u32) {
    LIVE_SKIN_TONE_OVERRIDE[slot_idx(slot)].store(pack_piece(item, var), Ordering::Release);
}

pub fn clear_live_skin_tone_override(slot: CharacterSlot) {
    LIVE_SKIN_TONE_OVERRIDE[slot_idx(slot)].store(u64::MAX, Ordering::Release);
}

#[inline]
pub fn needs_stock_skin_tone(slot: CharacterSlot) -> bool {
    STOCK_SKIN_TONE[slot_idx(slot)].load(Ordering::Acquire) == u64::MAX
}

/// Captures the character's genuine vanilla `SLOT_SKINTONE` once (when `worn` is non-empty and
/// before `vi_body` equips any custom `SLOT_SKINTONE`). Skips capturing if the only worn
/// `SLOT_SKINTONE` already matches `ignore_custom_item`.
pub fn record_stock_skin_tone_if_unset(
    slot: CharacterSlot,
    worn: &[WornPiece],
    ignore_custom_item: Option<u32>,
) {
    if worn.is_empty() || !needs_stock_skin_tone(slot) {
        return;
    }
    let found = worn.iter().find(|p| p.slot == SLOT_SKINTONE && p.item != 0);
    let packed = match found {
        Some(p) if ignore_custom_item == Some(p.item) => return,
        Some(p) => pack_piece(p.item, p.variant),
        None => 0,
    };
    let _ = STOCK_SKIN_TONE[slot_idx(slot)].compare_exchange(
        u64::MAX,
        packed,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}

#[inline]
fn stock_skin_tone_piece(slot: CharacterSlot) -> Option<(u32, u32)> {
    unpack_piece(STOCK_SKIN_TONE[slot_idx(slot)].load(Ordering::Acquire))
}

/// Returns true while a manual Body Studio `SkinTone` edit or `FacePreset` snapshot is pending
/// (or just fired within the last 400 ms) so background persistence never races live scrolling.
pub fn has_pending_skintone_apply(now_ms: u64) -> bool {
    if now_ms.saturating_sub(LAST_SKINTONE_STEP_MS.load(Ordering::Acquire)) < 400 {
        return true;
    }
    STATE
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().map(|st| st.pending.iter().any(|p| matches!(
            p,
            PendingGroomApply::SetOption { cat: GroomCategory::SkinTone, .. }
                | PendingGroomApply::RestoreCategory { cat: GroomCategory::SkinTone, .. }
                | PendingGroomApply::ApplySnapshot { .. }
        ))))
        .unwrap_or(false)
}

/// Returns true while a manual Body Studio male body-hair edit or clear-all-body-hair job is pending
/// so background persistence never races live scrolling.
pub fn has_pending_bodyhair_apply() -> bool {
    STATE
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().map(|st| st.pending.iter().any(|p| matches!(
            p,
            PendingGroomApply::ClearAllBodyHair { .. }
                | PendingGroomApply::SetOption {
                    cat: GroomCategory::ChestHair
                        | GroomCategory::LegHair
                        | GroomCategory::FullBodyHair,
                    ..
                }
                | PendingGroomApply::RestoreCategory {
                    cat: GroomCategory::ChestHair
                        | GroomCategory::LegHair
                        | GroomCategory::FullBodyHair,
                    ..
                }
                | PendingGroomApply::ApplySnapshot { .. }
        ))))
        .unwrap_or(false)
}

/// Returns true while ANY manual Body Studio grooming edit / reset / snapshot apply is pending
/// (or a grooming / SkinTone apply just fired within the async compose settle window) so
/// background Wardrobe persistence never races live scrolling or fires duplicate requests.
pub fn has_pending_groom_apply(now_ms: u64) -> bool {
    if now_ms.saturating_sub(LAST_SKINTONE_STEP_MS.load(Ordering::Acquire)) < 400 {
        return true;
    }
    let last_apply = LAST_GROOM_APPLY_MS.load(Ordering::Acquire);
    if last_apply != 0 && now_ms.saturating_sub(last_apply) < 500 {
        return true;
    }
    STATE
        .try_lock()
        .ok()
        .and_then(|g| g.as_ref().map(|st| !st.pending.is_empty()))
        .unwrap_or(false)
}

/// Pure `IsBodySlot == 1` grooming slots protected during an active Safehouse Wardrobe session so
/// hovering/equipping clothing or saving outfits NEVER reverts Hair, Hair Color, Beard, Makeup,
/// Brows, Lashes, Nails, or Teeth/Grills.
const WARDROBE_PROTECTED_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWS_COLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHES_COLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
    SLOT_TEETH_GRILLS,
];

/// All 8 independent native piercing & earring slots (`IsBodySlot == 0` in retail metadata, so
/// native outfit switches at Safehouse, Car, and Store Wardrobes strip them unless persisted).
const PIERCING_SLOTS: &[u32] = &[
    SLOT_PIERCING_COMBO,
    SLOT_PIERCING_EARLOBES,
    SLOT_PIERCING_UPPER_EAR_L,
    SLOT_PIERCING_UPPER_EAR_R,
    SLOT_PIERCING_NOSE,
    SLOT_PIERCING_LIP,
    SLOT_PIERCING_BROW_L,
    SLOT_PIERCING_BROW_R,
];

// Verified the Xbox title Salon / Barbershop / Manicure `CatalogRoot` hashes (`salon-plus`).
const SALON_SHOP_ROOTS: &[u32] = &[
    0x1546_FB62, // Salon (Female)
    0x50D3_744E, // Barbershop (Male)
    0x817A_7937, // Manicure (Female)
    0xE993_EC0D, // Barber #2 (Male)
    0xF524_4559, // Salon #2 (Female)
];

#[inline]
pub fn is_tattoo_parlor_catalog(catalog: u32) -> bool {
    catalog != 0 && TATTOO_SHOP_ROOTS.contains(&catalog)
}

#[inline]
pub fn is_salon_catalog(catalog: u32) -> bool {
    catalog != 0 && SALON_SHOP_ROOTS.contains(&catalog)
}

#[inline]
pub fn is_clothing_store_catalog(catalog: u32) -> bool {
    catalog != 0
        && catalog != CAT_WARDROBE_LUCIA
        && catalog != CAT_WARDROBE_JASON
        && CLOTHING_SHOP_ROOTS.contains(&catalog)
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct PersistentBodyMods {
    /// Explicit Body Studio / FacePreset grooming edits (`WARDROBE_PROTECTED_SLOTS`: Hair,
    /// HairColor, Beard, BeardColor, Makeup, Lips, Brows, Lashes, Nails, Teeth/Grills).
    /// `(0, 0)` means explicitly cleared in Body Studio.
    grooming: HashMap<u32, (u32, u32)>,
    /// Per-slot desired piercing/earring across all 8 `PIERCING_SLOTS` (`slot -> (item, variant)`).
    /// `(0, 0)` means explicitly cleared in Body Studio or Accessories.
    piercings: HashMap<u32, (u32, u32)>,
    /// Active tattoos (`item -> (variant, slot)`) across all 8 tattoo zones.
    tattoos: HashMap<u32, (u32, u32)>,
    /// Tattoos explicitly removed in Body Studio so they stay removed.
    removed_tattoos: HashSet<u32>,
}

impl PersistentBodyMods {
    fn is_empty(&self) -> bool {
        self.grooming.is_empty()
            && self.piercings.is_empty()
            && self.tattoos.is_empty()
            && self.removed_tattoos.is_empty()
    }
}

/// Disk-backed explicit Body Studio / FacePreset grooming, piercings, and tattoos per character
/// (`mods/body_studio/grooming_state.json`) so changes survive full game restarts and save reloads.
static DISK_BODY_MODS: std::sync::LazyLock<Mutex<[PersistentBodyMods; 4]>> =
    std::sync::LazyLock::new(|| Mutex::new(std::array::from_fn(|_| PersistentBodyMods::default())));

/// Active runtime per-character grooming, piercings/earrings & tattoos (`FacePreset.grooming` +
/// `DISK_BODY_MODS` + in-session observed vanilla piercings/tattoos) that survive outfit switches
/// across Safehouse Wardrobe, Car Trunk Wardrobe, Store Wardrobe, and save reloads.
static PERSISTENT_BODY_MODS: std::sync::LazyLock<Mutex<[PersistentBodyMods; 4]>> =
    std::sync::LazyLock::new(|| Mutex::new(std::array::from_fn(|_| PersistentBodyMods::default())));

#[inline]
fn slot_disk_key(slot: CharacterSlot) -> &'static str {
    match slot {
        CharacterSlot::Mandy => "mandy",
        CharacterSlot::Vicky => "vicky",
        CharacterSlot::Lucia => "lucia",
        CharacterSlot::Jason => "jason",
    }
}

fn slot_from_disk_key(key: &str) -> Option<CharacterSlot> {
    match key.trim().to_ascii_lowercase().as_str() {
        "mandy" => Some(CharacterSlot::Mandy),
        "vicky" => Some(CharacterSlot::Vicky),
        "lucia" => Some(CharacterSlot::Lucia),
        "jason" => Some(CharacterSlot::Jason),
        _ => None,
    }
}

fn grooming_state_path() -> std::path::PathBuf {
    state::store_root().join("grooming_state.json")
}

fn parse_pair_hex(s: &str) -> Option<(u32, u32)> {
    let mut parts = s.split(':');
    let a = parts.next().and_then(parse_hex_u32)?;
    let b = parts
        .next()
        .and_then(parse_hex_u32)
        .unwrap_or(if a == 0 { 0 } else { BASE_VARIANT });
    Some((a, b))
}

/// Inserts a tattoo `(item, variant, slot)` while evicting any other tracked tattoo occupying the
/// exact same native slot (`sl != 0`), preventing two tattoos sharing one slot (e.g.
/// `TattooLeftLeg` + `TattooRightLeg` both on `0xd53acc89`) from fighting each other every 500ms.
fn insert_tattoo_exclusive(map: &mut HashMap<u32, (u32, u32)>, item: u32, var: u32, slot: u32) {
    if item == 0 {
        return;
    }
    if slot != 0 {
        map.retain(|&k, &mut (_, s)| k == item || s != slot);
    }
    map.insert(item, (var, slot));
}

fn merge_persisted_body_mods(
    face_grooming: &BTreeMap<String, String>,
    disk: &PersistentBodyMods,
) -> PersistentBodyMods {
    let mut out = PersistentBodyMods::default();
    // 1. Base layer: assigned FacePreset.grooming (hair, beard, makeup, nails, piercings/earrings,
    //    teeth/grills, head tattoos). `SLOT_SKINTONE` is persisted separately by `desired_skin_tone_piece`.
    for (k, v) in face_grooming {
        let Some(sl) = parse_hex_u32(k) else { continue };
        if sl == 0 || sl == SLOT_SKINTONE {
            continue;
        }
        let Some((it, vr)) = parse_pair_hex(v) else {
            continue;
        };
        if it == 0 {
            continue;
        }
        let var = if vr != 0 { vr } else { BASE_VARIANT };
        if WARDROBE_PROTECTED_SLOTS.contains(&sl) {
            out.grooming.insert(sl, (it, var));
        } else if PIERCING_SLOTS.contains(&sl) {
            out.piercings.insert(sl, (it, var));
        } else {
            // Head tattoos saved inside FacePreset.grooming (`slot_hex -> item_hex:variant_hex`).
            insert_tattoo_exclusive(&mut out.tattoos, it, var, sl);
        }
    }
    // 2. Overlay explicit Body Studio edits & removals from `grooming_state.json` (includes all
    //    8 tattoo zones including body tattoos, all 8 piercing slots, and all grooming edits).
    for (&sl, &val) in &disk.grooming {
        if sl != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&sl) {
            out.grooming.insert(sl, val);
        }
    }
    for (&sl, &val) in &disk.piercings {
        if PIERCING_SLOTS.contains(&sl) {
            out.piercings.insert(sl, val);
        }
    }
    for &rem in &disk.removed_tattoos {
        if rem != 0 {
            out.tattoos.remove(&rem);
            out.removed_tattoos.insert(rem);
        }
    }
    for (&it, &(vr, sl)) in &disk.tattoos {
        if it != 0 {
            out.removed_tattoos.remove(&it);
            insert_tattoo_exclusive(&mut out.tattoos, it, vr, sl);
        }
    }
    out
}

fn serialize_disk_mods(arr: &[PersistentBodyMods; 4]) -> String {
    let mut chars = serde_json::Map::new();
    for slot in CharacterSlot::ALL {
        let m = &arr[slot_idx(slot)];
        if m.is_empty() {
            continue;
        }
        let mut grooming = serde_json::Map::new();
        let mut g_keys: Vec<u32> = m.grooming.keys().copied().collect();
        g_keys.sort_unstable();
        for sl in g_keys {
            let (it, vr) = m.grooming[&sl];
            grooming.insert(
                format!("{sl:#010x}"),
                serde_json::Value::String(format!("{it:#010x}:{vr:#010x}")),
            );
        }
        let mut piercings = serde_json::Map::new();
        let mut p_keys: Vec<u32> = m.piercings.keys().copied().collect();
        p_keys.sort_unstable();
        for sl in p_keys {
            let (it, vr) = m.piercings[&sl];
            piercings.insert(
                format!("{sl:#010x}"),
                serde_json::Value::String(format!("{it:#010x}:{vr:#010x}")),
            );
        }
        let mut tattoos = serde_json::Map::new();
        let mut t_keys: Vec<u32> = m.tattoos.keys().copied().collect();
        t_keys.sort_unstable();
        for it in t_keys {
            let (vr, sl) = m.tattoos[&it];
            tattoos.insert(
                format!("{it:#010x}"),
                serde_json::Value::String(format!("{vr:#010x}:{sl:#010x}")),
            );
        }
        let mut rem_keys: Vec<u32> = m.removed_tattoos.iter().copied().collect();
        rem_keys.sort_unstable();
        let removed_tattoos: Vec<serde_json::Value> = rem_keys
            .into_iter()
            .map(|it| serde_json::Value::String(format!("{it:#010x}")))
            .collect();

        let mut obj = serde_json::Map::new();
        if !grooming.is_empty() {
            obj.insert("grooming".to_owned(), serde_json::Value::Object(grooming));
        }
        if !piercings.is_empty() {
            obj.insert("piercings".to_owned(), serde_json::Value::Object(piercings));
        }
        if !tattoos.is_empty() {
            obj.insert("tattoos".to_owned(), serde_json::Value::Object(tattoos));
        }
        if !removed_tattoos.is_empty() {
            obj.insert(
                "removed_tattoos".to_owned(),
                serde_json::Value::Array(removed_tattoos),
            );
        }
        chars.insert(
            slot_disk_key(slot).to_owned(),
            serde_json::Value::Object(obj),
        );
    }
    let mut root = serde_json::Map::new();
    root.insert("schema_version".to_owned(), serde_json::Value::from(2u32));
    root.insert("characters".to_owned(), serde_json::Value::Object(chars));
    serde_json::to_string_pretty(&serde_json::Value::Object(root)).unwrap_or_default()
}

fn deserialize_disk_mods(text: &str) -> [PersistentBodyMods; 4] {
    let mut out: [PersistentBodyMods; 4] = std::array::from_fn(|_| PersistentBodyMods::default());
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return out;
    };
    let schema_ver = val
        .get("schema_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(1);
    let Some(chars) = val.get("characters").and_then(|v| v.as_object()) else {
        return out;
    };
    for (char_key, entry_val) in chars {
        let Some(slot) = slot_from_disk_key(char_key) else {
            continue;
        };
        let Some(obj) = entry_val.as_object() else {
            continue;
        };
        let dst = &mut out[slot_idx(slot)];
        if let Some(map) = obj.get("grooming").and_then(|v| v.as_object()) {
            for (k, v) in map {
                if let (Some(sl), Some((it, vr))) = (
                    parse_hex_u32(k),
                    v.as_str().and_then(parse_pair_hex),
                ) {
                    if sl != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                        dst.grooming.insert(sl, (it, vr));
                    }
                }
            }
        }
        if let Some(map) = obj.get("piercings").and_then(|v| v.as_object()) {
            for (k, v) in map {
                if let (Some(sl), Some((it, vr))) = (
                    parse_hex_u32(k),
                    v.as_str().and_then(parse_pair_hex),
                ) {
                    if PIERCING_SLOTS.contains(&sl) {
                        dst.piercings.insert(sl, (it, vr));
                    }
                }
            }
        }
        if let Some(map) = obj.get("tattoos").and_then(|v| v.as_object()) {
            for (k, v) in map {
                if let (Some(it), Some((vr, sl))) = (
                    parse_hex_u32(k),
                    v.as_str().and_then(parse_pair_hex),
                ) {
                    if it != 0 {
                        dst.tattoos
                            .insert(it, (if vr != 0 { vr } else { BASE_VARIANT }, sl));
                    }
                }
            }
        }
        if let Some(arr) = obj.get("removed_tattoos").and_then(|v| v.as_array()) {
            // Auto-heal bloated `v1.4.5` (`schema_version == 1`) files where editing a Body Studio
            // tattoo zone accidentally dumped the entire zone's catalog into `removed_tattoos`.
            let bloated_v1 = schema_ver < 2 && arr.len() > 8;
            if !bloated_v1 {
                for v in arr {
                    if let Some(it) = v.as_str().and_then(parse_hex_u32) {
                        if it != 0 {
                            dst.tattoos.remove(&it);
                            dst.removed_tattoos.insert(it);
                        }
                    }
                }
            }
        }
    }
    out
}

fn save_disk_body_mods() {
    let snapshot = DISK_BODY_MODS.lock().ok().map(|arr| arr.clone());
    let Some(arr) = snapshot else {
        return;
    };
    let json = serialize_disk_mods(&arr);
    if json.is_empty() {
        return;
    }
    let path = grooming_state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &json).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
        return;
    }
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::write(&path, &json);
}

/// Loads `mods/body_studio/grooming_state.json` and merges each character's assigned
/// `FacePreset.grooming` at plugin startup so Hair, Beard, Makeup, Nails, Piercings/Earrings,
/// and Tattoos persist seamlessly across game restarts and save reloads.
pub fn init_persistent_body_mods() {
    let path = grooming_state_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        let loaded = deserialize_disk_mods(&text);
        if let Ok(mut disk) = DISK_BODY_MODS.lock() {
            *disk = loaded;
        }
    }
    reload_all_persistent_body_mods();
    if let Ok(arr) = PERSISTENT_BODY_MODS.lock() {
        let summary: Vec<String> = CharacterSlot::ALL
            .iter()
            .filter_map(|&s| {
                let m = &arr[slot_idx(s)];
                (!m.is_empty()).then(|| {
                    format!(
                        "{}(g={},p={},t={})",
                        s.display_name(),
                        m.grooming.len(),
                        m.piercings.len(),
                        m.tattoos.len()
                    )
                })
            })
            .collect();
        if !summary.is_empty() {
            tracing::info!(
                "vi_body [persist]: loaded cross-reload appearance state: {}",
                summary.join(", ")
            );
        }
    }
}

/// Rebuilds `PERSISTENT_BODY_MODS[slot]` strictly from disk (`FacePreset.grooming` +
/// `grooming_state.json`), dropping any transient in-session vanilla pieces from a prior save.
pub fn reload_persistent_body_mods(slot: CharacterSlot) {
    let face_grooming = state::assigned_face_grooming(slot);
    let disk_snap = DISK_BODY_MODS
        .lock()
        .ok()
        .map(|d| d[slot_idx(slot)].clone())
        .unwrap_or_default();
    let merged = merge_persisted_body_mods(&face_grooming, &disk_snap);
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        arr[slot_idx(slot)] = merged;
    }
}

pub fn reload_all_persistent_body_mods() {
    for slot in CharacterSlot::ALL {
        reload_persistent_body_mods(slot);
    }
}

/// Syncs a newly saved `FacePreset.grooming` snapshot into `DISK_BODY_MODS` + `grooming_state.json`
/// (preserving any body tattoos already tracked for `slot`).
pub fn sync_face_preset_saved(slot: CharacterSlot, grooming: &BTreeMap<String, String>) {
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        let d = &mut disk[slot_idx(slot)];
        for (k, v) in grooming {
            let Some(sl) = parse_hex_u32(k) else { continue };
            if sl == 0 || sl == SLOT_SKINTONE {
                continue;
            }
            let Some((it, vr)) = parse_pair_hex(v) else {
                continue;
            };
            if it == 0 {
                continue;
            }
            let var = if vr != 0 { vr } else { BASE_VARIANT };
            if WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                d.grooming.insert(sl, (it, var));
            } else if PIERCING_SLOTS.contains(&sl) {
                d.piercings.insert(sl, (it, var));
            } else {
                d.removed_tattoos.remove(&it);
                insert_tattoo_exclusive(&mut d.tattoos, it, var, sl);
            }
        }
    }
    reload_persistent_body_mods(slot);
    save_disk_body_mods();
}

/// Returns `true` if `(item, variant, slot)` is a tattoo piece — checking both dynamically
/// cataloged Body Studio tattoo zones AND the live `ItemDef` `TAG_VAL_TATTOO` (`0x43D7_60CB`)
/// tag directly so tattoos already worn from a loaded savegame are detected even before Body
/// Studio has been opened in the current session.
fn is_tattoo_worn_piece_with(
    item: u32,
    variant: u32,
    slot: u32,
    known_items: &HashSet<u32>,
    known_slots: &[u32],
    has_tattoo_tag: impl Fn(u32, u32) -> bool,
) -> bool {
    if item == 0 {
        return false;
    }
    known_items.contains(&item)
        || (slot != 0 && known_slots.contains(&slot))
        || has_tattoo_tag(item, variant)
}

fn known_tattoo_items_and_slots() -> (HashSet<u32>, Vec<u32>) {
    let Ok(g) = STATE.try_lock() else {
        return (HashSet::new(), Vec::new());
    };
    let Some(st) = g.as_ref() else {
        return (HashSet::new(), Vec::new());
    };
    let mut items = HashSet::new();
    for set in st.tattoo_zone_items.values() {
        items.extend(set.iter().copied());
    }
    let mut slots = Vec::new();
    for sls in st.tattoo_zone_slots.values() {
        for &sl in sls {
            if !slots.contains(&sl) {
                slots.push(sl);
            }
        }
    }
    (items, slots)
}

fn item_has_tattoo_tag(item: u32, variant: u32) -> bool {
    item_tag_values(item, variant, TAG_KEY_EXCLUSION).contains(&TAG_VAL_TATTOO)
}

fn resolve_persist_variant(item: u32, variant: u32) -> u32 {
    if variant != 0 {
        variant
    } else {
        resolve_valid_variant(item, 0).unwrap_or(BASE_VARIANT)
    }
}

/// Re-captures `slot`'s persistent piercings & tattoos strictly from what `local_player_ped()` is
/// currently wearing (used right after exiting a native Tattoo Parlor so native tattoo purchases
/// or removals become the new truth, and persists updated tattoos to `grooming_state.json`).
pub fn resync_persistent_body_mods_from_ped(slot: CharacterSlot) {
    let worn = rva::local_player_ped()
        .map(wardrobe_naked::worn_pieces)
        .unwrap_or_default();
    if worn.is_empty() {
        return;
    }
    let (known_items, known_slots) = known_tattoo_items_and_slots();
    let mut cur_piercings = HashMap::new();
    let mut cur_tattoos = HashMap::new();
    for p in &worn {
        if p.item == 0 {
            continue;
        }
        if PIERCING_SLOTS.contains(&p.slot) {
            cur_piercings
                .insert(p.slot, (p.item, resolve_persist_variant(p.item, p.variant)));
        } else if is_tattoo_worn_piece_with(
            p.item,
            p.variant,
            p.slot,
            &known_items,
            &known_slots,
            item_has_tattoo_tag,
        ) {
            cur_tattoos
                .insert(p.item, (resolve_persist_variant(p.item, p.variant), p.slot));
        }
    }
    let mut disk_changed = false;
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        let d = &mut disk[slot_idx(slot)];
        if !d.tattoos.is_empty() || !d.removed_tattoos.is_empty() || !cur_tattoos.is_empty() {
            d.tattoos = cur_tattoos.clone();
            d.removed_tattoos.retain(|it| !cur_tattoos.contains_key(it));
            disk_changed = true;
        }
        if !d.piercings.is_empty() {
            for (&sl, &val) in &cur_piercings {
                d.piercings.insert(sl, val);
            }
            disk_changed = true;
        }
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let pm = &mut arr[slot_idx(slot)];
        pm.piercings = cur_piercings;
        pm.tattoos = cur_tattoos;
        pm.removed_tattoos.clear();
    }
    if disk_changed {
        save_disk_body_mods();
    }
}

/// Adopts newly purchased/equipped native Salon / Barber / Manicure grooming (hair, hair color,
/// beard, makeup, brows, lashes, nails) on Salon exit so native haircuts are never reverted to an
/// older Body Studio or FacePreset look.
fn adopt_salon_grooming_on_exit(entry: SalonHair, mut cur_groom: SalonLook) {
    let SalonHair { slot, ped, .. } = entry;
    for (item, variant) in cur_groom.values_mut() {
        *variant = resolve_persist_variant(*item, *variant);
    }
    let item = cur_groom.get(&SLOT_HAIR).map_or(0, |v| v.0);
    if salon_replaced_hair(Some(entry), slot, ped, item) {
        crate::char_mix::clear_character_hair_selection(slot);
    }
    let mut changed = false;
    let mut cleared_slots = Vec::new();
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        let d = &mut disk[slot_idx(slot)];
        for (&sl, &val) in &cur_groom {
            if d.grooming.get(&sl) != Some(&val) {
                d.grooming.insert(sl, val);
                changed = true;
            }
        }
        // Clear any previously tracked makeup/beard/nail slot the player removed at the Salon.
        for (&sl, val) in d.grooming.iter_mut() {
            if val.0 != 0
                && !cur_groom.contains_key(&sl)
                && (MAKEUP_PRESET_SLOTS.contains(&sl)
                    || matches!(sl, SLOT_BEARD | SLOT_BEARDCOLOR | SLOT_FINGERNAILS | SLOT_TOENAILS))
            {
                *val = (0, 0);
                cleared_slots.push(sl);
                changed = true;
            }
        }
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let pm = &mut arr[slot_idx(slot)];
        for (&sl, &val) in &cur_groom {
            pm.grooming.insert(sl, val);
        }
        for &sl in &cleared_slots {
            pm.grooming.insert(sl, (0, 0));
        }
        for (&sl, val) in pm.grooming.iter_mut() {
            if val.0 != 0
                && !cur_groom.contains_key(&sl)
                && (MAKEUP_PRESET_SLOTS.contains(&sl)
                    || matches!(sl, SLOT_BEARD | SLOT_BEARDCOLOR | SLOT_FINGERNAILS | SLOT_TOENAILS))
            {
                *val = (0, 0);
            }
        }
    }
    if changed {
        save_disk_body_mods();
    }
}

/// Adopts intentional native freeroam changes to hair, makeup, beard, nails, piercings, or tattoos
/// that occur while the player's clothing outfit did NOT change (`!clothing_changed`) — such as
/// changing hair/makeup at a Salon, Barbershop, or Safehouse Bathroom Mirror, washing off makeup
/// in the Shower, or buying/removing tattoos at a Tattoo Parlor.
///
/// Updates BOTH `PERSISTENT_BODY_MODS` and `DISK_BODY_MODS` (`grooming_state.json`) so native
/// in-game customization and showering are never reverted, while still persisting across future
/// Wardrobe outfit switches and save reloads!
pub fn adopt_native_freeroam_changes(
    slot: CharacterSlot,
    cur_worn: &[WornPiece],
    in_clothing_store: bool,
) -> bool {
    if cur_worn.is_empty() {
        return false;
    }
    let (known_items, known_slots) = known_tattoo_items_and_slots();
    let mut cur_groom: HashMap<u32, (u32, u32)> = HashMap::new();
    let mut cur_piercings: HashMap<u32, (u32, u32)> = HashMap::new();
    let mut cur_tattoos: HashMap<u32, (u32, u32)> = HashMap::new();

    for p in cur_worn {
        if p.item == 0 {
            continue;
        }
        if p.slot != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&p.slot) {
            cur_groom.insert(p.slot, (p.item, resolve_persist_variant(p.item, p.variant)));
        } else if PIERCING_SLOTS.contains(&p.slot) {
            cur_piercings.insert(p.slot, (p.item, resolve_persist_variant(p.item, p.variant)));
        } else if is_tattoo_worn_piece_with(
            p.item,
            p.variant,
            p.slot,
            &known_items,
            &known_slots,
            item_has_tattoo_tag,
        ) {
            cur_tattoos.insert(p.item, (resolve_persist_variant(p.item, p.variant), p.slot));
        }
    }

    let mut hair_changed_natively = false;
    let mut disk_changed = false;
    let mut updated_groom: Vec<(u32, (u32, u32))> = Vec::new();
    let mut added_tats: Vec<(u32, (u32, u32))> = Vec::new();
    let mut updated_piercings: Vec<(u32, (u32, u32))> = Vec::new();

    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let pm = &mut arr[slot_idx(slot)];

        // 1. Grooming slots (Hair, HairColor, Beard, Makeup, Brows, Lashes, Nails, TeethGrills):
        //    - Any slot currently tracked in `pm.grooming` that changed OR was washed off / removed
        //      on the ped adopts the live ped state immediately!
        //    - Any makeup / hair / beard / nail piece newly added natively on the ped is adopted.
        let tracked_g_slots: Vec<u32> = pm.grooming.keys().copied().collect();
        for sl in tracked_g_slots {
            let prev = pm.grooming.get(&sl).copied().unwrap_or((0, 0));
            let now_val = cur_groom.get(&sl).copied().unwrap_or((0, 0));
            if prev.0 != now_val.0 || (now_val.0 != 0 && prev.1 != now_val.1) {
                if sl == SLOT_HAIR && now_val.0 != 0 {
                    hair_changed_natively = true;
                }
                pm.grooming.insert(sl, now_val);
                updated_groom.push((sl, now_val));
            }
        }
        for (&sl, &val) in &cur_groom {
            if !pm.grooming.contains_key(&sl)
                && (MAKEUP_PRESET_SLOTS.contains(&sl)
                    || matches!(sl, SLOT_HAIR | SLOT_HAIRCOLOR | SLOT_BEARD | SLOT_BEARDCOLOR | SLOT_FINGERNAILS | SLOT_TOENAILS))
            {
                pm.grooming.insert(sl, val);
                updated_groom.push((sl, val));
            }
        }

        // 2. Tattoos: adopt newly added tattoos (e.g. bought at a Tattoo Parlor), while NEVER
        //    auto-deleting persisted tattoos in freeroam (showers/cutscenes/streaming can briefly
        //    omit tattoos; explicit removal is handled by Body Studio and Tattoo Parlor exit).
        for (&it, &(vr, sl)) in &cur_tattoos {
            if pm.tattoos.get(&it) != Some(&(vr, sl)) {
                pm.removed_tattoos.remove(&it);
                insert_tattoo_exclusive(&mut pm.tattoos, it, vr, sl);
                added_tats.push((it, (vr, sl)));
            }
        }

        // 3. Piercings (only when NOT browsing inside a Clothing Store where previewing shirts/hats
        //    can transiently swap an earring): adopt newly equipped/swapped piercings.
        if !in_clothing_store {
            for (&sl, &val) in &cur_piercings {
                if pm.piercings.get(&sl) != Some(&val) {
                    pm.piercings.insert(sl, val);
                    updated_piercings.push((sl, val));
                }
            }
        }
    }

    if !updated_groom.is_empty()
        || !added_tats.is_empty()
        || !updated_piercings.is_empty()
    {
        if let Ok(mut disk) = DISK_BODY_MODS.lock() {
            let d = &mut disk[slot_idx(slot)];
            for (sl, val) in updated_groom {
                // Only write to disk if slot was already tracked or is an explicit edit/removal
                // (prevents polluting fresh players' disk state with stock default hair on boot).
                if d.grooming.contains_key(&sl) || MAKEUP_PRESET_SLOTS.contains(&sl) || val.0 == 0 {
                    d.grooming.insert(sl, val);
                    disk_changed = true;
                }
            }
            for (it, (vr, sl)) in added_tats {
                if d.removed_tattoos.remove(&it) || !d.tattoos.is_empty() {
                    insert_tattoo_exclusive(&mut d.tattoos, it, vr, sl);
                    disk_changed = true;
                }
            }
            for (sl, val) in updated_piercings {
                if d.piercings.contains_key(&sl) {
                    d.piercings.insert(sl, val);
                    disk_changed = true;
                }
            }
        }
        if disk_changed {
            save_disk_body_mods();
        }
    }
    if hair_changed_natively {
        crate::char_mix::clear_character_hair_selection(slot);
    }
    disk_changed
}

/// Adopts a newly purchased/equipped native Clothing Store earring (`SLOT_PIERCING_COMBO`) when
/// exiting a Clothing Store if `player_ped` is wearing a non-empty earring that differs from the
/// previously tracked one (never clears tracked earrings when the slot is empty).
pub fn adopt_store_earring_on_exit(slot: CharacterSlot) {
    let worn = rva::local_player_ped()
        .map(wardrobe_naked::worn_pieces)
        .unwrap_or_default();
    if worn.is_empty() {
        return;
    }
    if let Some(p) = worn
        .iter()
        .find(|p| p.slot == SLOT_PIERCING_COMBO && p.item != 0)
    {
        let val = (p.item, resolve_persist_variant(p.item, p.variant));
        let mut changed = false;
        if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
            let entry = &mut arr[slot_idx(slot)];
            let cur = entry.piercings.get(&SLOT_PIERCING_COMBO).copied();
            if cur.is_some_and(|(it, _)| it != p.item) {
                entry.piercings.insert(SLOT_PIERCING_COMBO, val);
                entry.piercings.remove(&SLOT_PIERCING_EARLOBES);
                changed = true;
            }
        }
        if changed {
            if let Ok(mut disk) = DISK_BODY_MODS.lock() {
                let d = &mut disk[slot_idx(slot)];
                d.piercings.insert(SLOT_PIERCING_COMBO, val);
                d.piercings.remove(&SLOT_PIERCING_EARLOBES);
            }
            save_disk_body_mods();
        }
    }
}

/// Seeds `PERSISTENT_BODY_MODS[slot]` from a settled `player_ped`'s currently worn piercings and
/// tattoos without overwriting any explicit Body Studio edits or removals.
pub fn observe_player_body_mods(slot: CharacterSlot, cur_worn: &[WornPiece]) {
    if cur_worn.is_empty() {
        return;
    }
    let (known_items, known_slots) = known_tattoo_items_and_slots();
    let mut found_piercings: Vec<(u32, u32, u32)> = Vec::new();
    let mut found_tattoos: Vec<(u32, u32, u32)> = Vec::new();
    for p in cur_worn {
        if p.item == 0 {
            continue;
        }
        if PIERCING_SLOTS.contains(&p.slot) {
            found_piercings.push((p.slot, p.item, resolve_persist_variant(p.item, p.variant)));
        } else if is_tattoo_worn_piece_with(
            p.item,
            p.variant,
            p.slot,
            &known_items,
            &known_slots,
            item_has_tattoo_tag,
        ) {
            found_tattoos.push((p.item, resolve_persist_variant(p.item, p.variant), p.slot));
        }
    }
    if found_piercings.is_empty() && found_tattoos.is_empty() {
        return;
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let entry = &mut arr[slot_idx(slot)];
        for (sl, it, var) in found_piercings {
            // Never overwrite an already-tracked slot (including explicit `(0, 0)` removal).
            entry.piercings.entry(sl).or_insert((it, var));
        }
        for (it, var, sl) in found_tattoos {
            if !entry.removed_tattoos.contains(&it) {
                entry.tattoos.entry(it).or_insert((var, sl));
            }
        }
    }
}

pub fn has_persistent_body_mods(slot: CharacterSlot) -> bool {
    PERSISTENT_BODY_MODS
        .try_lock()
        .ok()
        .is_some_and(|arr| !arr[slot_idx(slot)].is_empty())
}

/// Computes a deterministic signature of all worn clothing pieces (excluding piercings, tattoos,
/// and `IsBodySlot == 1` grooming/body slots) so outfit switches can be distinguished cleanly from
/// single-item earring previews inside a Clothing Store.
pub fn clothing_outfit_sig(cur_worn: &[WornPiece]) -> u64 {
    let mut sig: u64 = 0xCBF2_9CE4_8422_2325;
    for p in cur_worn {
        if p.item == 0
            || PIERCING_SLOTS.contains(&p.slot)
            || WARDROBE_PROTECTED_SLOTS.contains(&p.slot)
            || p.slot == SLOT_SKINTONE
            || wardrobe_naked::is_body_slot(p.slot)
        {
            continue;
        }
        sig ^= ((p.item as u64) << 32) | (p.slot as u64);
        sig = sig.wrapping_mul(0x0000_0100_0000_01B3);
    }
    sig
}

fn build_persistent_body_mods_restore_steps_inner(
    mods: &PersistentBodyMods,
    cur_worn: &[WornPiece],
    in_clothing_store: bool,
    clothing_changed: bool,
    restore_grooming: bool,
    is_body_slot_fn: impl Fn(u32) -> bool,
    item_exists_fn: impl Fn(u32) -> bool,
) -> Vec<Step> {
    if cur_worn.is_empty() || mods.is_empty() {
        return Vec::new();
    }
    // 1. Restore persisted Body Studio / FacePreset grooming (Hair, HairColor, Beard, BeardColor,
    //    Makeup, Lips, Brows, Lashes, Nails, Teeth/Grills) ONLY on initial post-reload sync
    //    (`restore_grooming == true`). In freeroam after initial sync, the game preserves `IsBodySlot == 1`
    //    hair/makeup across outfit switches natively, while Salon, Barbershop, Bathroom Mirror,
    //    and Shower intentionally modify/wash off hair & makeup — never revert those!
    let mut steps = if restore_grooming {
        build_wardrobe_groom_restore_steps_inner(
            &mods.grooming,
            cur_worn,
            |sl| WARDROBE_PROTECTED_SLOTS.contains(&sl) && is_body_slot_fn(sl),
            &item_exists_fn,
        )
    } else {
        Vec::new()
    };
    // 2. Inside a Clothing Store when the outfit itself did NOT change and the ped is currently
    //    wearing a DIFFERENT non-empty Clothing Store earring (`SLOT_PIERCING_COMBO`), assume the
    //    player is manually trying on / buying earrings in the store and don't fight them.
    let skip_store_combo_earring = in_clothing_store
        && !clothing_changed
        && mods.piercings.get(&SLOT_PIERCING_COMBO).is_some_and(|&(want, _)| {
            cur_worn
                .iter()
                .any(|p| p.slot == SLOT_PIERCING_COMBO && p.item != 0 && p.item != want)
        });
    let p_steps = build_wardrobe_groom_restore_steps_inner(
        &mods.piercings,
        cur_worn,
        |sl| PIERCING_SLOTS.contains(&sl) && !(skip_store_combo_earring && sl == SLOT_PIERCING_COMBO),
        &item_exists_fn,
    );
    for s in p_steps {
        if !steps.iter().any(|e| e.item == s.item && e.add == s.add) {
            steps.push(s);
        }
    }
    // 3. Restore all persisted tattoos (head + body) and enforce explicit Body Studio removals.
    append_explicit_item_sync_steps(
        &mut steps,
        &mods.removed_tattoos,
        &mods.tattoos,
        cur_worn,
        &item_exists_fn,
    );
    steps
}

/// Computes atomic restore steps for Body Studio–applied (and FacePreset / pre-existing) grooming,
/// piercings/earrings, and tattoos across game reloads, Store Wardrobes, Clothing Stores, and
/// freeroam outfit switches.
pub fn build_persistent_body_mods_restore_steps(
    slot: CharacterSlot,
    cur_worn: &[WornPiece],
    in_clothing_store: bool,
    clothing_changed: bool,
    restore_grooming: bool,
) -> Vec<Step> {
    let snapshot = PERSISTENT_BODY_MODS
        .try_lock()
        .ok()
        .map(|arr| arr[slot_idx(slot)].clone());
    let Some(mods) = snapshot else {
        return Vec::new();
    };
    build_persistent_body_mods_restore_steps_inner(
        &mods,
        cur_worn,
        in_clothing_store,
        clothing_changed,
        restore_grooming,
        wardrobe_naked::is_body_slot,
        wardrobe_naked::item_def_exists,
    )
}

const EARRING_SLOTS: [u32; 2] = [SLOT_PIERCING_COMBO, SLOT_PIERCING_EARLOBES];
type Earrings = [(u32, u32); 2];

#[derive(Clone, Copy)]
struct AccessoryCommit {
    player: usize,
    before: Earrings,
    expires_ms: u64,
}

fn earrings(worn: &[WornPiece]) -> Option<Earrings> {
    // Never interpret an incomplete wardrobe rebuild as an explicit removal.
    if !worn.iter().any(|p| p.slot == body_details::SLOT_HEADS && p.item != 0) {
        return None;
    }
    Some(EARRING_SLOTS.map(|sl| {
        worn.iter().find(|p| p.slot == sl && p.item != 0)
            .map_or((0, 0), |p| (p.item, p.variant))
    }))
}

struct WardrobeGroomGuard {
    slot: CharacterSlot,
    accessory_commit: Option<AccessoryCommit>,
    /// Map of `slot_hash -> (item, variant)`. `item == 0` means explicitly cleared in Body Studio.
    pieces: HashMap<u32, (u32, u32)>,
    /// Protected piercings & earrings across all 8 `PIERCING_SLOTS` (captured on Wardrobe open
    /// and updated live on Body Studio edits so outfit switches never wipe them).
    piercings: HashMap<u32, (u32, u32)>,
    /// Explicit Body Studio slot edits made during this Wardrobe session (including piercings,
    /// male body hair, and non-`IsBodySlot` slots) that must be applied to `player_ped` once
    /// Safehouse Wardrobe closes.
    dirty_edits: HashMap<u32, (u32, u32)>,
    /// Explicit item removals made in Body Studio during this Wardrobe session (e.g. removed tattoos).
    removed_items: HashSet<u32>,
    /// Protected / explicitly added multi-slot items (e.g. tattoos, captured on Wardrobe open
    /// and updated live on Body Studio edits).
    added_items: HashMap<u32, (u32, u32)>,
}

struct PostWardrobePlayerSync {
    slot: CharacterSlot,
    pieces: HashMap<u32, (u32, u32)>,
    piercings: HashMap<u32, (u32, u32)>,
    dirty_edits: HashMap<u32, (u32, u32)>,
    removed_items: HashSet<u32>,
    added_items: HashMap<u32, (u32, u32)>,
    run_after_ms: u64,
    expires_ms: u64,
    retries_left: u8,
}

static WARDROBE_GROOM_GUARD: Mutex<Option<WardrobeGroomGuard>> = Mutex::new(None);
static POST_WARDROBE_PLAYER_SYNC: Mutex<Option<PostWardrobePlayerSync>> = Mutex::new(None);

// The service applies directly to the player. Compare that player's actual
// earrings on either side of the native apply, never the shop's preview clone.
pub(crate) fn begin_accessory_commit(slot: CharacterSlot, player: usize) {
    let Some(before) = earrings(&wardrobe_naked::complete_worn_pieces(player)) else {
        return;
    };
    if let Ok(mut g) = WARDROBE_GROOM_GUARD.try_lock() {
        if let Some(guard) = g.as_mut().filter(|g| g.slot == slot) {
            // CPedVariation may still be rebuilding when the script returns.
            guard.accessory_commit = Some(AccessoryCommit {
                player,
                before,
                expires_ms: crate::now_ms().saturating_add(500),
            });
        }
    }
}

fn adopt_earring_changes(
    guard: &mut WardrobeGroomGuard,
    runtime: &mut PersistentBodyMods,
    disk: &mut PersistentBodyMods,
    face: &BTreeMap<String, String>,
    before: Earrings,
    after: Earrings,
) -> bool {
    let mut save = false;
    for (i, sl) in EARRING_SLOTS.into_iter().enumerate() {
        if before[i] == after[i] {
            continue;
        }
        let value = after[i];
        guard.dirty_edits.remove(&sl);
        guard.piercings.insert(sl, value);
        runtime.piercings.insert(sl, value);
        // Only override a stored selection. Vanilla earrings belong to the
        // current game save and must not become a new cross-save preference.
        if disk.piercings.contains_key(&sl) || face.keys().any(|key| parse_hex_u32(key) == Some(sl)) {
            save |= disk.piercings.insert(sl, value) != Some(value);
        }
    }
    save
}

// Called after the native script update returns and before the guard can
// transfer its pre-wardrobe snapshot into the exit restore queue.
pub(crate) fn finish_accessory_commit(now_ms: u64) {
    let pending = WARDROBE_GROOM_GUARD.try_lock().ok().and_then(|mut g| {
        let guard = g.as_mut()?;
        Some((guard.slot, guard.accessory_commit.take()?))
    });
    let Some((slot, commit)) = pending else { return };
    let AccessoryCommit { player, before, expires_ms } = commit;
    if rva::local_player_ped() != Some(player) || rva::identify_ped(player) != Some(slot) {
        return;
    }
    let worn = wardrobe_naked::complete_worn_pieces(player);
    let Some(mut after) = earrings(&worn).filter(|after| *after != before) else {
        if now_ms < expires_ms && wardrobe_studio::on_accessories_tab() {
            if let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() {
                if let Some(guard) = g.as_mut().filter(|g| g.slot == slot) {
                    guard.accessory_commit.get_or_insert(commit);
                }
            }
        }
        return;
    };
    // Resolve variants before taking any persistence locks.
    for (i, (item, variant)) in after.iter_mut().enumerate() {
        if *item != 0 && before[i] != (*item, *variant) {
            *variant = resolve_persist_variant(*item, *variant);
        }
    }
    let face = state::assigned_face_grooming(slot);
    let idx = slot_idx(slot);
    let save = {
        let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() else { return };
        let Some(guard) = g.as_mut().filter(|g| g.slot == slot) else { return };
        let Ok(mut runtime) = PERSISTENT_BODY_MODS.lock() else { return };
        let Ok(mut disk) = DISK_BODY_MODS.lock() else { return };
        adopt_earring_changes(guard, &mut runtime[idx], &mut disk[idx], &face, before, after)
    };
    if save {
        save_disk_body_mods();
    }
    tracing::info!("vi_body [wardrobe_guard]: adopted {slot:?} Accessories earrings {before:x?} -> {after:x?}");
}

/// Captures the active protagonist's `IsBodySlot == 1` grooming pieces, all 8 piercing/earring
/// slots, and all worn tattoos when Safehouse / Car / Store Wardrobe opens so hovering/equipping
/// clothing or switching/saving outfits never reverts them on the onscreen preview ped while
/// `player_ped` stays untouched for native `Save Outfit`.
pub fn on_wardrobe_opened(slot: CharacterSlot) {
    let worn = rva::local_player_ped()
        .map(wardrobe_naked::worn_pieces)
        .unwrap_or_default();
    if worn.is_empty() {
        return;
    }
    let (known_tat_items, known_tat_slots) = known_tattoo_items_and_slots();
    let mut pieces = HashMap::new();
    let mut piercings = HashMap::new();
    let mut dirty_edits = HashMap::new();
    let mut removed_items = HashSet::new();
    let mut added_items = HashMap::new();

    for p in &worn {
        if p.item == 0 {
            continue;
        }
        if p.slot != SLOT_SKINTONE
            && WARDROBE_PROTECTED_SLOTS.contains(&p.slot)
            && wardrobe_naked::is_body_slot(p.slot)
        {
            let var = resolve_persist_variant(p.item, p.variant);
            pieces.insert(p.slot, (p.item, var));
        } else if PIERCING_SLOTS.contains(&p.slot) {
            let var = resolve_persist_variant(p.item, p.variant);
            piercings.insert(p.slot, (p.item, var));
        } else if is_tattoo_worn_piece_with(
            p.item,
            p.variant,
            p.slot,
            &known_tat_items,
            &known_tat_slots,
            item_has_tattoo_tag,
        ) {
            let var = resolve_persist_variant(p.item, p.variant);
            added_items.insert(p.item, (var, p.slot));
        }
    }

    // Merge with persistent per-character grooming, piercings & tattoos (respecting explicit Body
    // Studio / FacePreset edits & removals, and ensuring pre-existing piercings/tattoos survive
    // into Store/freeroam too).
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let pm = &mut arr[slot_idx(slot)];
        for (&sl, &val) in &piercings {
            pm.piercings.entry(sl).or_insert(val);
        }
        for (&it, &val) in &added_items {
            if !pm.removed_tattoos.contains(&it) {
                pm.tattoos.entry(it).or_insert(val);
            }
        }
        for (&sl, &val) in &pm.grooming {
            if sl != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                pieces.insert(sl, val);
            }
        }
        for (&sl, &val) in &pm.piercings {
            piercings.insert(sl, val);
        }
        for &rem in &pm.removed_tattoos {
            added_items.remove(&rem);
            removed_items.insert(rem);
        }
        for (&it, &val) in &pm.tattoos {
            added_items.insert(it, val);
        }
    }

    // If the player immediately re-opened Wardrobe before a prior post-Wardrobe player sync
    // finished committing, preserve those unapplied Body Studio edits cleanly.
    if let Ok(mut pg) = POST_WARDROBE_PLAYER_SYNC.lock() {
        if let Some(prev) = pg.take().filter(|p| p.slot == slot) {
            for (sl, val) in prev.pieces {
                pieces.insert(sl, val);
            }
            for (sl, val) in prev.piercings {
                piercings.insert(sl, val);
            }
            dirty_edits = prev.dirty_edits;
            for rem in prev.removed_items {
                added_items.remove(&rem);
                removed_items.insert(rem);
            }
            for (it, val) in prev.added_items {
                removed_items.remove(&it);
                added_items.insert(it, val);
            }
        }
    }
    let count = pieces.len();
    let p_count = piercings.len();
    let t_count = added_items.len();
    if let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() {
        *g = Some(WardrobeGroomGuard {
            slot,
            accessory_commit: None,
            pieces,
            piercings,
            dirty_edits,
            removed_items,
            added_items,
        });
    }
    tracing::info!(
        "vi_body [wardrobe_guard]: captured {count} grooming, {p_count} piercing, {t_count} tattoo piece(s) for {}",
        slot.display_name()
    );
}

/// Transfers the active Safehouse Wardrobe grooming guard into a bounded post-Wardrobe sync
/// queue when Wardrobe closes so `player_ped` receives all committed Body Studio & protected
/// grooming, piercing, and tattoo pieces in ONE clean atomic request after native Wardrobe
/// shutdown completes.
pub fn on_wardrobe_closed(now_ms: u64) {
    let guard = WARDROBE_GROOM_GUARD.lock().ok().and_then(|mut g| g.take());
    if let Some(guard) = guard {
        if !guard.pieces.is_empty()
            || !guard.piercings.is_empty()
            || !guard.dirty_edits.is_empty()
            || !guard.removed_items.is_empty()
            || !guard.added_items.is_empty()
        {
            if let Ok(mut pg) = POST_WARDROBE_PLAYER_SYNC.lock() {
                *pg = Some(PostWardrobePlayerSync {
                    slot: guard.slot,
                    pieces: guard.pieces,
                    piercings: guard.piercings,
                    dirty_edits: guard.dirty_edits,
                    removed_items: guard.removed_items,
                    added_items: guard.added_items,
                    run_after_ms: now_ms.saturating_add(500),
                    expires_ms: now_ms.saturating_add(25_000),
                    retries_left: 4,
                });
            }
        }
    }
}

pub fn has_pending_post_wardrobe_sync(slot: CharacterSlot, now_ms: u64) -> bool {
    POST_WARDROBE_PLAYER_SYNC
        .try_lock()
        .ok()
        .and_then(|g| {
            g.as_ref().map(|p| {
                p.slot == slot && p.retries_left > 0 && now_ms >= p.run_after_ms && now_ms < p.expires_ms
            })
        })
        .unwrap_or(false)
}

/// Returns `true` while a post-Wardrobe player sync is queued for `slot` (including during the
/// initial 300 ms shutdown settle window before `run_after_ms`) so background persistence waits
/// for the single atomic post-Wardrobe flush instead of racing it.
pub fn is_post_wardrobe_sync_queued(slot: CharacterSlot, now_ms: u64) -> bool {
    POST_WARDROBE_PLAYER_SYNC
        .try_lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .map(|p| p.slot == slot && p.retries_left > 0 && now_ms < p.expires_ms)
        })
        .unwrap_or(false)
}

pub fn mark_post_wardrobe_sync_attempted(slot: CharacterSlot, now_ms: u64) {
    if let Ok(mut g) = POST_WARDROBE_PLAYER_SYNC.lock() {
        if let Some(p) = g.as_mut().filter(|p| p.slot == slot) {
            p.retries_left = p.retries_left.saturating_sub(1);
            p.run_after_ms = now_ms.saturating_add(450);
            if p.retries_left == 0 {
                *g = None;
            }
        }
    }
}

fn clear_wardrobe_guard_items(slot: CharacterSlot, items: &HashSet<u32>) {
    if items.is_empty() {
        return;
    }
    let mut disk_dirty = false;
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        let d = &mut disk[slot_idx(slot)];
        for &it in items {
            if it != 0 {
                d.tattoos.remove(&it);
                d.removed_tattoos.insert(it);
                disk_dirty = true;
            }
        }
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let pm = &mut arr[slot_idx(slot)];
        for &it in items {
            if it != 0 {
                pm.tattoos.remove(&it);
                pm.removed_tattoos.insert(it);
            }
        }
    }
    if disk_dirty {
        save_disk_body_mods();
    }
    if let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() {
        if let Some(guard) = g.as_mut().filter(|guard| guard.slot == slot) {
            for val in guard.pieces.values_mut() {
                if val.0 != 0 && items.contains(&val.0) {
                    *val = (0, 0);
                }
            }
            for &it in items {
                if it != 0 {
                    guard.added_items.remove(&it);
                    guard.removed_items.insert(it);
                }
            }
        }
    }
}

fn update_wardrobe_guard_after_edit(
    slot: CharacterSlot,
    cleared_slots: &[u32],
    applied_pieces: &[(u32, u32, u32)],
    is_tattoo: bool,
) {
    let apply_to_mods = |pm: &mut PersistentBodyMods| -> bool {
        let mut changed = false;
        if is_tattoo {
            for &(it, vr, sl) in applied_pieces {
                if it != 0 {
                    let var = if vr != 0 { vr } else { BASE_VARIANT };
                    pm.removed_tattoos.remove(&it);
                    insert_tattoo_exclusive(&mut pm.tattoos, it, var, sl);
                    changed = true;
                }
            }
        } else {
            for &sl in cleared_slots {
                if sl == SLOT_SKINTONE {
                    continue;
                }
                if PIERCING_SLOTS.contains(&sl) {
                    pm.piercings.insert(sl, (0, 0));
                    changed = true;
                } else if WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                    pm.grooming.insert(sl, (0, 0));
                    changed = true;
                }
            }
            for &(it, vr, sl) in applied_pieces {
                if sl == SLOT_SKINTONE {
                    continue;
                }
                let val = if it == 0 {
                    (0, 0)
                } else {
                    (it, if vr != 0 { vr } else { BASE_VARIANT })
                };
                if PIERCING_SLOTS.contains(&sl) {
                    pm.piercings.insert(sl, val);
                    changed = true;
                } else if WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                    pm.grooming.insert(sl, val);
                    changed = true;
                }
            }
        }
        changed
    };

    // Persist explicit Body Studio grooming, piercing, and tattoo edits both to disk
    // (`mods/body_studio/grooming_state.json`) and live session memory so they survive
    // Wardrobe outfit switches AND full game restarts / save reloads!
    let mut disk_dirty = false;
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        disk_dirty = apply_to_mods(&mut disk[slot_idx(slot)]);
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        let _ = apply_to_mods(&mut arr[slot_idx(slot)]);
    }
    if disk_dirty {
        save_disk_body_mods();
    }

    let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() else {
        return;
    };
    if g.is_none() && wardrobe_studio::in_wardrobe() {
        *g = Some(WardrobeGroomGuard {
            slot,
            accessory_commit: None,
            pieces: HashMap::new(),
            piercings: HashMap::new(),
            dirty_edits: HashMap::new(),
            removed_items: HashSet::new(),
            added_items: HashMap::new(),
        });
    }
    let Some(guard) = g.as_mut() else {
        return;
    };
    if guard.slot != slot {
        return;
    }
    if is_tattoo {
        for &(it, vr, sl) in applied_pieces {
            if it != 0 {
                let var = if vr != 0 { vr } else { BASE_VARIANT };
                guard.removed_items.remove(&it);
                insert_tattoo_exclusive(&mut guard.added_items, it, var, sl);
            }
        }
        return;
    }
    for &sl in cleared_slots {
        if sl == SLOT_SKINTONE {
            continue;
        }
        guard.dirty_edits.insert(sl, (0, 0));
        if PIERCING_SLOTS.contains(&sl) {
            guard.piercings.insert(sl, (0, 0));
        } else if WARDROBE_PROTECTED_SLOTS.contains(&sl) || wardrobe_naked::is_body_slot(sl) {
            guard.pieces.insert(sl, (0, 0));
        }
    }
    for &(it, vr, sl) in applied_pieces {
        if sl == SLOT_SKINTONE {
            continue;
        }
        let val = if it == 0 {
            (0, 0)
        } else {
            (it, if vr != 0 { vr } else { BASE_VARIANT })
        };
        guard.dirty_edits.insert(sl, val);
        if PIERCING_SLOTS.contains(&sl) {
            guard.piercings.insert(sl, val);
        } else if WARDROBE_PROTECTED_SLOTS.contains(&sl) || wardrobe_naked::is_body_slot(sl) {
            guard.pieces.insert(sl, val);
        }
    }
}

fn build_wardrobe_groom_restore_steps_inner(
    protected: &HashMap<u32, (u32, u32)>,
    cur_worn: &[WornPiece],
    is_body_slot_fn: impl Fn(u32) -> bool,
    item_exists_fn: impl Fn(u32) -> bool,
) -> Vec<Step> {
    if cur_worn.is_empty() || protected.is_empty() {
        return Vec::new();
    }
    let mut steps: Vec<Step> = Vec::new();
    let mut need_companion_slots: Vec<u32> = Vec::new();

    for (&sl, &(want_item, want_var)) in protected {
        if sl == SLOT_SKINTONE || !is_body_slot_fn(sl) {
            continue;
        }
        if want_item == 0 {
            for p in cur_worn.iter().filter(|p| p.slot == sl && p.item != 0) {
                if !steps.iter().any(|s| s.item == p.item && !s.add) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            continue;
        }
        let v = if want_var != 0 { want_var } else { BASE_VARIANT };
        let already = cur_worn.iter().any(|p| {
            p.slot == sl
                && p.item == want_item
                && (p.variant == v || p.variant == 0 || v == BASE_VARIANT)
        });
        if already || !item_exists_fn(want_item) {
            continue;
        }
        for p in cur_worn.iter().filter(|p| p.slot == sl && p.item != want_item) {
            if !steps.iter().any(|s| s.item == p.item && !s.add) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
        }
        if !steps.iter().any(|s| s.item == want_item && s.add) {
            steps.push(Step {
                item: want_item,
                variant: v,
                add: true,
            });
        }
        let companion = match sl {
            SLOT_HAIRCOLOR => Some(SLOT_HAIR),
            SLOT_BROWS_COLOR => Some(SLOT_BROWS),
            SLOT_LASHES_COLOR => Some(SLOT_LASHES),
            SLOT_BEARDCOLOR => Some(SLOT_BEARD),
            _ => None,
        };
        if let Some(c_sl) = companion {
            if !need_companion_slots.contains(&c_sl) {
                need_companion_slots.push(c_sl);
            }
        }
    }

    for c_sl in need_companion_slots {
        let already_adding = protected
            .get(&c_sl)
            .is_some_and(|&(it, _)| it != 0 && steps.iter().any(|s| s.item == it && s.add));
        if !already_adding {
            if let Some(p) = cur_worn.iter().find(|p| p.slot == c_sl && p.item != 0) {
                let pv = if p.variant != 0 { p.variant } else { BASE_VARIANT };
                if !steps.iter().any(|s| s.item == p.item && s.add) {
                    steps.push(Step {
                        item: p.item,
                        variant: pv,
                        add: true,
                    });
                }
            }
        }
    }

    steps
}

// Closing the menu moves the guard to POST_WARDROBE_PLAYER_SYNC. Read the
// current snapshot here without consuming the scheduled verification, even
// before run_after_ms. The native game is already composing its own outfit.
pub(crate) fn handoff_hair_steps(
    slot: CharacterSlot,
    current: &[WornPiece],
    now: u64,
) -> Option<Vec<Step>> {
    let choice = {
        let guard = WARDROBE_GROOM_GUARD.try_lock().ok()?;
        if let Some(g) = guard.as_ref() {
            handoff_hair_choice(slot, g.slot, &g.pieces, &g.dirty_edits)?
        } else {
            drop(guard);
            if !crate::WARDROBE_EXIT_LOCKED.load(Ordering::Acquire)
                || wardrobe_studio::in_wardrobe()
            {
                return None;
            }
            let pending = POST_WARDROBE_PLAYER_SYNC.try_lock().ok()?;
            let p = pending.as_ref().filter(|p| p.retries_left > 0 && now < p.expires_ms)?;
            handoff_hair_choice(slot, p.slot, &p.pieces, &p.dirty_edits)?
        }
    };
    Some(load_hair_plan(Some(choice.0), choice.1, current, |sl, it, v| {
        item_def_slot(it) == Some(sl) && variant_valid(it, v)
    }))
}

type HairChoice = ((u32, u32), Option<(u32, u32)>);

fn handoff_hair_choice(
    slot: CharacterSlot,
    owner: CharacterSlot,
    pieces: &HashMap<u32, (u32, u32)>,
    edits: &HashMap<u32, (u32, u32)>,
) -> Option<HairChoice> {
    if slot != owner || !matches!(slot, CharacterSlot::Lucia | CharacterSlot::Jason) {
        return None;
    }
    // Jason's unchanged look already transfers correctly. Only carry his
    // explicit hairstyle or color edit across this additional native path.
    if slot == CharacterSlot::Jason
        && !edits.contains_key(&SLOT_HAIR) && !edits.contains_key(&SLOT_HAIRCOLOR)
    {
        return None;
    }
    let get = |sl| edits.get(&sl).or_else(|| pieces.get(&sl)).copied().filter(|p| p.0 != 0);
    Some((get(SLOT_HAIR)?, get(SLOT_HAIRCOLOR)))
}

#[cfg(test)]
mod handoff_tests {
    use super::*;
    use CharacterSlot::{Jason, Lucia};

    #[test]
    fn hair_passes_to_the_same_character_and_explicit_clear_wins() {
        let pieces = HashMap::from([(SLOT_HAIR, (11, 3)), (SLOT_HAIRCOLOR, (12, 8))]);
        let mut edits = HashMap::new();
        assert_eq!(handoff_hair_choice(Lucia, Lucia, &pieces, &edits), Some(((11, 3), Some((12, 8)))));
        assert_eq!(handoff_hair_choice(Jason, Lucia, &pieces, &edits), None);
        edits.insert(SLOT_HAIR, (0, 0));
        assert_eq!(handoff_hair_choice(Lucia, Lucia, &pieces, &edits), None);
    }

    #[test]
    fn jason_requires_an_actual_hair_edit_and_uses_the_last_one() {
        let pieces = HashMap::from([(SLOT_HAIR, (10, 1))]);
        let mut edits = HashMap::from([(SLOT_TEETH_GRILLS, (23, 1))]);
        assert_eq!(handoff_hair_choice(Jason, Jason, &pieces, &edits), None);
        edits.insert(SLOT_HAIR, (0x317d_a28b, BASE_VARIANT));
        edits.insert(SLOT_HAIR, (0xc81a_2fcb, BASE_VARIANT));
        assert_eq!(handoff_hair_choice(Jason, Jason, &pieces, &edits),
            Some(((0xc81a_2fcb, BASE_VARIANT), None)));
        assert_eq!(handoff_hair_choice(Lucia, Jason, &pieces, &edits), None);
    }
}

// The save-load builder runs before the wardrobe guard exists. Use only
// affirmative, validated choices. A missing or zero style cannot delete hair,
// and a color alone must not be paired with an unrelated base-game style.
pub(crate) fn saved_hair_steps(slot: CharacterSlot, current: &[WornPiece]) -> Vec<Step> {
    let (hair, color) = {
        let Ok(all) = PERSISTENT_BODY_MODS.try_lock() else { return Vec::new() };
        let groom = &all[slot_idx(slot)].grooming;
        (groom.get(&SLOT_HAIR).copied(), groom.get(&SLOT_HAIRCOLOR).copied())
    };
    load_hair_plan(hair, color, current, |sl, it, v| {
        item_def_slot(it) == Some(sl) && variant_valid(it, v)
    })
}

fn load_hair_plan(
    hair: Option<(u32, u32)>,
    color: Option<(u32, u32)>,
    current: &[WornPiece],
    valid: impl Fn(u32, u32, u32) -> bool,
) -> Vec<Step> {
    let mut targets = HashMap::new();
    for (sl, choice) in [(SLOT_HAIR, hair), (SLOT_HAIRCOLOR, color)] {
        let Some((it, vr)) = choice.filter(|p| p.0 != 0) else { continue };
        let vr = if vr == 0 { BASE_VARIANT } else { vr };
        if valid(sl, it, vr) {
            targets.insert(sl, (it, vr));
        }
    }
    if !targets.contains_key(&SLOT_HAIR) {
        return Vec::new();
    }
    build_wardrobe_groom_restore_steps_inner(&targets, current, |_| true, |_| true)
}

#[cfg(test)]
mod load_tests {
    use super::*;

    #[test]
    fn missing_or_invalid_hair_leaves_the_load_alone() {
        let old = [WornPiece { item: 7, variant: 1, slot: SLOT_HAIR }];
        for hair in [None, Some((0, 1)), Some((10, 33))] {
            assert!(load_hair_plan(hair, Some((20, 1)), &old, |_, _, v| v == 1).is_empty());
        }
    }

    #[test]
    fn add_missing_style_and_color_without_changing_any_other_piece() {
        let old = [WornPiece { item: 7, variant: 1, slot: SLOT_BROWS }];
        for style in [0xc370_5dc9, 0x4fb4_048f] {
            let steps = load_hair_plan(Some((style, 0)), Some((20, 1)), &old, |_, _, _| true);
            assert_eq!(steps.len(), 2);
            assert!(steps.iter().all(|s| s.add));
            assert!(steps.iter().any(|s| s.item == style && s.variant == BASE_VARIANT));
            assert!(steps.iter().any(|s| s.item == 20 && s.variant == 1));
        }
    }

    #[test]
    fn no_reapply_on_matching_hair_or_invalid_color() {
        let old = [WornPiece { item: 7, variant: 1, slot: SLOT_HAIR }];
        assert!(load_hair_plan(Some((7, 1)), Some((20, 3)), &old, |sl, _, _| sl == SLOT_HAIR).is_empty());
    }
}

/// Computes atomic grooming, piercing/earring, and tattoo restore steps if the game's Wardrobe
/// reverted any protected piece on `cur_worn` (used for the onscreen Wardrobe preview ped while
/// Safehouse / Car Wardrobe is open).
pub fn build_wardrobe_groom_restore_steps(slot: CharacterSlot, cur_worn: &[WornPiece]) -> Vec<Step> {
    let snapshot = WARDROBE_GROOM_GUARD.try_lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|guard| guard.slot == slot)
            .map(|guard| {
                (
                    guard.pieces.clone(),
                    guard.piercings.clone(),
                    guard.removed_items.clone(),
                    guard.added_items.clone(),
                )
            })
    });
    let Some((protected, piercings, removed_items, added_items)) = snapshot else {
        return Vec::new();
    };
    let mut steps = build_wardrobe_groom_restore_steps_inner(
        &protected,
        cur_worn,
        wardrobe_naked::is_body_slot,
        wardrobe_naked::item_def_exists,
    );
    if !piercings.is_empty() {
        // Let the native Accessories rows show the actual try-on/removal.
        // Other piercings stay protected, including on clothing changes.
        let accessories = wardrobe_studio::on_accessories_tab();
        let p_steps = build_wardrobe_groom_restore_steps_inner(
            &piercings,
            cur_worn,
            |sl| PIERCING_SLOTS.contains(&sl) && !(accessories && EARRING_SLOTS.contains(&sl)),
            wardrobe_naked::item_def_exists,
        );
        for s in p_steps {
            if !steps.iter().any(|e| e.item == s.item && e.add == s.add) {
                steps.push(s);
            }
        }
    }
    append_explicit_item_sync_steps(
        &mut steps,
        &removed_items,
        &added_items,
        cur_worn,
        wardrobe_naked::item_def_exists,
    );
    steps
}

fn append_explicit_item_sync_steps(
    steps: &mut Vec<Step>,
    removed_items: &HashSet<u32>,
    added_items: &HashMap<u32, (u32, u32)>,
    cur_worn: &[WornPiece],
    item_exists_fn: impl Fn(u32) -> bool,
) {
    for &rem in removed_items {
        if rem == 0 {
            continue;
        }
        if let Some(p) = cur_worn.iter().find(|p| p.item == rem) {
            if !steps.iter().any(|s| s.item == p.item && !s.add) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
        }
    }
    for (&it, &(vr, sl)) in added_items {
        if it == 0 || !item_exists_fn(it) {
            continue;
        }
        let v = if vr != 0 { vr } else { BASE_VARIANT };
        let already = cur_worn.iter().any(|p| {
            p.item == it && (p.variant == v || p.variant == 0 || v == BASE_VARIANT)
        });
        if !already && !steps.iter().any(|s| s.item == it && s.add) {
            // Remove any conflicting tattoo occupying the exact same tattoo slot before adding,
            // so the game's `CPedDecoration` baker never flickers between two items in one slot.
            if sl != 0 {
                for p in cur_worn.iter().filter(|p| p.slot == sl && p.item != 0 && p.item != it) {
                    if !added_items.contains_key(&p.item)
                        && !steps.iter().any(|s| s.item == p.item && !s.add)
                    {
                        steps.push(Step {
                            item: p.item,
                            variant: p.variant,
                            add: false,
                        });
                    }
                }
            }
            steps.push(Step {
                item: it,
                variant: v,
                add: true,
            });
        }
    }
}

fn build_post_wardrobe_player_sync_steps_inner(
    pieces: &HashMap<u32, (u32, u32)>,
    piercings: &HashMap<u32, (u32, u32)>,
    dirty_edits: &HashMap<u32, (u32, u32)>,
    removed_items: &HashSet<u32>,
    added_items: &HashMap<u32, (u32, u32)>,
    cur_worn: &[WornPiece],
    is_body_slot_fn: impl Fn(u32) -> bool,
    item_exists_fn: impl Fn(u32) -> bool,
) -> Vec<Step> {
    // 1. Restore all protected IsBodySlot == 1 grooming pieces.
    let mut steps =
        build_wardrobe_groom_restore_steps_inner(pieces, cur_worn, &is_body_slot_fn, &item_exists_fn);
    // 2. Restore all protected & Body Studio–applied piercings/earrings (all 8 PIERCING_SLOTS,
    //    including `SLOT_PIERCING_COMBO`).
    if !piercings.is_empty() {
        let extra_piercings = build_wardrobe_groom_restore_steps_inner(
            piercings,
            cur_worn,
            |sl| PIERCING_SLOTS.contains(&sl),
            &item_exists_fn,
        );
        for s in extra_piercings {
            if !steps.iter().any(|e| e.item == s.item && e.add == s.add) {
                steps.push(s);
            }
        }
    }
    // 3. Also apply any explicit Body Studio edits on non-IsBodySlot slots (e.g. Earrings/Piercings
    //    or Male Body Hair) made during this Wardrobe session.
    if !dirty_edits.is_empty() {
        let extra_dirty =
            build_wardrobe_groom_restore_steps_inner(dirty_edits, cur_worn, |_| true, &item_exists_fn);
        for s in extra_dirty {
            if !steps.iter().any(|e| e.item == s.item && e.add == s.add) {
                steps.push(s);
            }
        }
    }
    // 4. Apply protected & explicit item-level tattoo additions/removals.
    append_explicit_item_sync_steps(&mut steps, removed_items, added_items, cur_worn, &item_exists_fn);
    steps
}

/// Computes the one-shot post-Wardrobe sync steps for `player_ped` after Safehouse Wardrobe
/// closes. Automatically clears the queue once `player_ped` matches (or after expiry/retries).
pub fn build_post_wardrobe_player_sync_steps(
    slot: CharacterSlot,
    cur_worn: &[WornPiece],
    now_ms: u64,
) -> Vec<Step> {
    if cur_worn.is_empty() {
        return Vec::new();
    }
    let snapshot = POST_WARDROBE_PLAYER_SYNC.try_lock().ok().and_then(|mut g| {
        let p = g.as_ref()?;
        if p.slot != slot {
            return None;
        }
        if now_ms >= p.expires_ms || p.retries_left == 0 {
            *g = None;
            return None;
        }
        if now_ms < p.run_after_ms {
            return None;
        }
        Some((
            p.pieces.clone(),
            p.piercings.clone(),
            p.dirty_edits.clone(),
            p.removed_items.clone(),
            p.added_items.clone(),
        ))
    });
    let Some((pieces, piercings, dirty_edits, removed_items, added_items)) = snapshot else {
        return Vec::new();
    };
    let steps = build_post_wardrobe_player_sync_steps_inner(
        &pieces,
        &piercings,
        &dirty_edits,
        &removed_items,
        &added_items,
        cur_worn,
        wardrobe_naked::is_body_slot,
        wardrobe_naked::item_def_exists,
    );
    if steps.is_empty() {
        if let Ok(mut g) = POST_WARDROBE_PLAYER_SYNC.lock() {
            if g.as_ref().is_some_and(|p| p.slot == slot) {
                *g = None;
            }
        }
    }
    steps
}

/// Returns the currently selected item hash for `cat` (`0` = `"None"` / removed).
pub fn selected_item(cat: GroomCategory) -> u32 {
    with_state(|st| {
        ensure_catalog_loaded(st);
        let idx = idx_val(st, cat);
        get_option(st, cat, idx).map(|o| o.item).unwrap_or(0)
    })
}

/// Resolves the desired persistent `SLOT_SKINTONE` (`0x2B7F_9BC8`) `(item, variant)` for `slot`:
/// 1. When a non-stock `Character Face` is active and the user hasn't manually overridden `Skin Tone`
///    or `Body Skin Shade` afterwards, returns that character's auto-matched `SLOT_SKINTONE` (never
///    letting a stale `HeadEthnicity` or old Face Preset skin tone clobber the swapped face).
/// 2. Live Body Studio choice (persists immediately when switching Wardrobe tabs to change clothes).
/// 3. Assigned `FacePreset.grooming["0x2b7f9bc8"]` (persists across save reloads & game restarts).
/// 4. `BodySkinShade` / `HeadEthnicity` default native `CSkinTone` item (when ethnicity/shade is set).
pub fn desired_skin_tone_piece(slot: CharacterSlot, details: &BodyDetails) -> Option<(u32, u32)> {
    if crate::char_mix::is_face_mixed(slot) && !crate::char_mix::has_manual_skin_override(slot) {
        return crate::char_mix::active_face_skin_tone_piece(slot);
    }
    let live = LIVE_SKIN_TONE_OVERRIDE[slot_idx(slot)].load(Ordering::Acquire);
    if live == 0 {
        return None; // User explicitly selected Default/stock skin tone.
    }
    if live != u64::MAX {
        return unpack_piece(live);
    }
    if let Some(saved) = crate::char_mix::manual_skin_override_item(slot) {
        return Some(saved);
    }
    if let Some(saved) = state::assigned_face_skin_tone(slot) {
        return Some(saved);
    }
    let fallback_item = match details.body_skin_shade {
        BodySkinShade::MatchEthnicity => details.head_ethnicity.default_skin_tone_item(),
        explicit => explicit.default_skin_tone_item(),
    };
    (fallback_item != 0).then_some((fallback_item, BASE_VARIANT))
}

/// Keeps `body_details::USER_SKIN_TONE` synced with `want` so skin overlays & body calibration
/// always match the character's persisted/live `SLOT_SKINTONE` even after reload or outfit swap.
pub fn sync_user_skin_tone_for_slot(slot: CharacterSlot, want: Option<(u32, u32)>) {
    let want_item = want.map(|(item, _)| item).unwrap_or(0);
    let si = slot_idx(slot);
    if LAST_SYNCED_SKINTONE_ITEM[si].load(Ordering::Acquire) == want_item {
        return;
    }
    let tone_h = (want_item != 0)
        .then(|| item_def_skin_tone_hash(want_item))
        .flatten()
        .unwrap_or(0);
    // Only cache once lookup succeeds (or when clearing to 0) so early calls before ItemStore
    // finishes loading still retry once loaded.
    if want_item == 0 || tone_h != 0 {
        LAST_SYNCED_SKINTONE_ITEM[si].store(want_item, Ordering::Release);
    }
    body_details::set_user_skin_tone(slot, tone_h);
}

fn with_state<R>(f: impl FnOnce(&mut HairMakeupState) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| HairMakeupState {
        cached_sig: 0,
        had_text_ctx: false,
        female: GenderCatalog::default(),
        male: GenderCatalog::default(),
        active_is_male: false,
        indices: HashMap::new(),
        prepends: HashMap::new(),
        initial_worn: Vec::new(),
        last_applied: HashMap::new(),
        tattoo_zone_slots: HashMap::new(),
        tattoo_zone_items: HashMap::new(),
        pending: VecDeque::new(),
        retries: 0,
    });
    f(st)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SalonGender {
    Female,
    Male,
    Unisex,
}

fn item_def_ptr(item: u32) -> Option<usize> {
    let b = base();
    if b == 0 || item == 0 {
        return None;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_ITEM_DEF) };
    let def = f(0, item);
    if is_valid_ptr(def) { Some(def) } else { None }
}

fn item_def_slot(item: u32) -> Option<u32> {
    let def = item_def_ptr(item)?;
    unsafe { rd::<u32>(def + 0x18) }
}

pub(crate) fn item_def_slot_pub(item: u32) -> Option<u32> {
    item_def_slot(item)
}

pub(crate) fn resolve_valid_variant_pub(item: u32, preferred: u32) -> Option<u32> {
    resolve_valid_variant(item, preferred)
}

pub(crate) fn has_explicit_groom_slot(slot: CharacterSlot, sl: u32) -> bool {
    DISK_BODY_MODS
        .lock()
        .ok()
        .is_some_and(|d| d[slot_idx(slot)].grooming.contains_key(&sl))
}

pub(crate) fn has_explicit_skin_tone(slot: CharacterSlot) -> bool {
    let live = LIVE_SKIN_TONE_OVERRIDE[slot_idx(slot)].load(Ordering::Acquire);
    if live != u64::MAX && live != 0 {
        return true;
    }
    state::assigned_face_skin_tone(slot).is_some()
}

pub(crate) fn record_external_hair_piece(slot: CharacterSlot, item: u32, variant: u32) {
    let var = if variant != 0 { variant } else { BASE_VARIANT };
    if let Ok(mut disk) = DISK_BODY_MODS.lock() {
        if item != 0 {
            disk[slot_idx(slot)].grooming.insert(SLOT_HAIR, (item, var));
        } else {
            disk[slot_idx(slot)].grooming.remove(&SLOT_HAIR);
        }
    }
    if let Ok(mut arr) = PERSISTENT_BODY_MODS.lock() {
        if item != 0 {
            arr[slot_idx(slot)].grooming.insert(SLOT_HAIR, (item, var));
        } else {
            arr[slot_idx(slot)].grooming.remove(&SLOT_HAIR);
        }
    }
    if let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() {
        if let Some(guard) = g.as_mut().filter(|guard| guard.slot == slot) {
            if item != 0 {
                guard.pieces.insert(SLOT_HAIR, (item, var));
                guard.dirty_edits.insert(SLOT_HAIR, (item, var));
            } else {
                guard.pieces.remove(&SLOT_HAIR);
                guard.dirty_edits.remove(&SLOT_HAIR);
            }
        }
    }
    save_disk_body_mods();
}

/// Synchronizes `WARDROBE_GROOM_GUARD` for any protected grooming slots (`SLOT_BROWS`,
/// `SLOT_LASHES`, `SLOT_HAIR`, `SLOT_HAIRCOLOR`) intentionally updated by `char_mix`, so the
/// Wardrobe grooming guard never fights or reverts a freshly swapped character face/hair 190ms
/// later.
pub(crate) fn sync_wardrobe_guard_slots(slot: CharacterSlot, pieces: &[(u32, u32, u32)]) {
    if pieces.is_empty() {
        return;
    }
    if let Ok(mut g) = WARDROBE_GROOM_GUARD.lock() {
        if let Some(guard) = g.as_mut().filter(|guard| guard.slot == slot) {
            for &(it, vr, sl) in pieces {
                if sl != SLOT_SKINTONE && WARDROBE_PROTECTED_SLOTS.contains(&sl) {
                    let var = if vr != 0 { vr } else { BASE_VARIANT };
                    if it != 0 {
                        guard.pieces.insert(sl, (it, var));
                    } else {
                        guard.pieces.remove(&sl);
                    }
                }
            }
        }
    }
}

/// Strictly reads the first `TAG_KEY_RIG` (`0x3A57_A0FC`) tag entry on `item` (walking `+0x04`
/// parent up to depth 5 ONLY while `TAG_KEY_RIG` is absent on the child).
/// Returns `(found_rig_tag, has_fr1_female, has_mr1_male)`.
/// Non-standard body rigs (`mb1` `0xEC84_26CF`, `fb1` `0x5810_34CE`, `mo1` `0x69BF_94F9`,
/// `fo1` `0x5C0B_DD1F`, `mk1` `0xDF3D_37B1`, `mi1` `0x63C8_CA33`) return `(true, false, false)`.
pub(crate) fn item_def_rig_strict_pub(mut item: u32) -> (bool, bool, bool) {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_RIG {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        let mut has_f = false;
                        let mut has_m = false;
                        for j in 0..val_count {
                            if let Some(v) = unsafe { rd::<u32>(vals_ptr + j * 4) } {
                                if v == TAG_RIG_FEMALE {
                                    has_f = true;
                                } else if v == TAG_RIG_MALE {
                                    has_m = true;
                                }
                            }
                        }
                        return (true, has_f, has_m);
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    (false, false, false)
}

fn variant_valid(item: u32, variant: u32) -> bool {
    let b = base();
    if b == 0 || item == 0 || variant == 0 {
        return false;
    }
    let f: extern "win64" fn(u8, u32, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_VARIANT_VALID) };
    f(0, item, variant) != 0
}

/// Reads all valid variant hashes directly from `ItemDef + 0x0C/+0x10` (stride `0xB8`), walking
/// `ItemDef + 0x04` (`parent_item`) up to depth 5 exactly like `RVA_VARIANT_VALID` (`0x143E47940`).
fn item_def_variants(mut item: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let count = unsafe { rd::<i32>(def + 0x0C) }.unwrap_or(0);
        let ptr = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
        if count > 0 && is_valid_ptr(ptr) {
            for i in 0..(count as usize).min(64) {
                if let Some(vh) = unsafe { rd::<u32>(ptr + i * 0xB8) } {
                    if vh != 0 && !out.contains(&vh) {
                        out.push(vh);
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    out
}

/// Resolves a guaranteed-valid variant hash for `item`, NEVER falling back to garbage shop tags.
fn resolve_valid_variant(item: u32, preferred: u32) -> Option<u32> {
    if preferred != 0 && variant_valid(item, preferred) {
        return Some(preferred);
    }
    if variant_valid(item, BASE_VARIANT) {
        return Some(BASE_VARIANT);
    }
    item_def_variants(item).into_iter().next()
}

/// Reads the rig/gender flags `(has_female, has_male)` from `ItemDef + 0x30/+0x38` (sorted
/// `0x18`-byte tag entries, walking `+0x04` parent up to depth 5, verified at `0x143E46150`).
fn item_def_rig_flags(mut item: u32) -> (bool, bool) {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_RIG {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        let mut has_f = false;
                        let mut has_m = false;
                        for j in 0..val_count {
                            if let Some(v) = unsafe { rd::<u32>(vals_ptr + j * 4) } {
                                if v == TAG_RIG_FEMALE {
                                    has_f = true;
                                } else if v == TAG_RIG_MALE {
                                    has_m = true;
                                }
                            }
                        }
                        if has_f || has_m {
                            return (has_f, has_m);
                        }
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    (false, false)
}

/// Reads the exact `albedo_hash` (`u64`) for `(item, variant)` directly from `ItemDef + 0x0C/+0x10`
/// (stride `0xB8`, `+0x10` = `albedo_hash` written to `[piece_desc + 0x18]`), walking `+0x04` parent
/// up to depth 5 — verified directly against `LookupPieceDesc` (`0x143E4AB30..0x143E4AC60`).
pub(crate) fn item_def_variant_albedo_pub(mut item: u32, variant: u32) -> u64 {
    let want_var = if variant != 0 { variant } else { BASE_VARIANT };
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let vc = unsafe { rd::<i32>(def + 0x0C) }.unwrap_or(0);
        let vp = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
        if vc > 0 && is_valid_ptr(vp) {
            let n = (vc as usize).min(64);
            let mut fallback = 0u64;
            for i in 0..n {
                let vent = vp + i * 0xB8;
                let vh = unsafe { rd::<u32>(vent) }.unwrap_or(0);
                let alb = unsafe { rd::<u64>(vent + 0x10) }.unwrap_or(0);
                if alb != 0 {
                    if vh == want_var {
                        return alb;
                    }
                    if fallback == 0 {
                        fallback = alb;
                    }
                }
            }
            if fallback != 0 {
                return fallback;
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    0
}

/// Reads the first non-zero `drawable_guid` from `ItemDef + 0x0C/+0x10` (stride `0xB8`,
/// `+0x08` = `u64 drawable_guid`, verified at `0x143E4AC3E`), walking `+0x04` parent up to depth 5.
fn item_def_drawable_guid(mut item: u32) -> u64 {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let vc = unsafe { rd::<u16>(def + 0x0C) }.unwrap_or(0) as usize;
        let vp = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
        if vc > 0 && vc <= 64 && is_valid_ptr(vp) {
            for i in 0..vc {
                if let Some(dg) = unsafe { rd::<u64>(vp + i * 0xB8 + 0x08) } {
                    if dg != 0 {
                        return dg;
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    0
}

pub(crate) fn item_def_skin_tone_hash_pub(item: u32) -> Option<u32> {
    item_def_skin_tone_hash(item)
}

/// Reads the first `TAG_KEY_ETHNICITY` (`0x6BA0_D406`) tag on `item` (walking `+0x04` parent up to
/// depth 5) and maps known ethnicity hashes to `HeadEthnicity` as a fallback when a swapped
/// character's `look_0` carries neither a `SLOT_SKINTONE` piece nor `TAG_KEY_SKIN_TONE`.
pub(crate) fn item_def_ethnicity_pub(mut item: u32) -> Option<body_core::HeadEthnicity> {
    use body_core::HeadEthnicity;
    use crate::bones::joaat32;
    const ETH_AFR: u32 = joaat32("African");
    const ETH_BLK: u32 = joaat32("Black");
    const ETH_AFR_SHORT: u32 = joaat32("AFR");
    const ETH_CAU: u32 = joaat32("Caucasian");
    const ETH_WHT: u32 = joaat32("White");
    const ETH_CAU_SHORT: u32 = joaat32("CAU");
    const ETH_LAT: u32 = joaat32("Latino");
    const ETH_HIS: u32 = joaat32("Hispanic");
    const ETH_LAT_SHORT: u32 = joaat32("LAT");
    const ETH_ASI: u32 = joaat32("Asian");
    const ETH_EASI: u32 = joaat32("EastAsian");
    const ETH_ASI_SHORT: u32 = joaat32("ASI");
    const ETH_MEA: u32 = joaat32("MiddleEastern");
    const ETH_MEA_SHORT: u32 = joaat32("MEA");
    const ETH_SAS: u32 = joaat32("SouthAsian");
    const ETH_IND: u32 = joaat32("Indian");
    const ETH_SAS_SHORT: u32 = joaat32("SAS");

    for _ in 0..6 {
        let def = item_def_ptr(item)?;
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_ETHNICITY {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        for j in 0..val_count {
                            if let Some(v) = unsafe { rd::<u32>(vals_ptr + j * 4) } {
                                let mapped = match v {
                                    ETH_AFR | ETH_BLK | ETH_AFR_SHORT => Some(HeadEthnicity::African),
                                    ETH_CAU | ETH_WHT | ETH_CAU_SHORT => Some(HeadEthnicity::Caucasian),
                                    ETH_LAT | ETH_HIS | ETH_LAT_SHORT => Some(HeadEthnicity::HispanicLatino),
                                    ETH_ASI | ETH_EASI | ETH_ASI_SHORT => Some(HeadEthnicity::EastAsian),
                                    ETH_MEA | ETH_MEA_SHORT => Some(HeadEthnicity::MiddleEastern),
                                    ETH_SAS | ETH_IND | ETH_SAS_SHORT => Some(HeadEthnicity::SouthAsian),
                                    _ => None,
                                };
                                if mapped.is_some() {
                                    return mapped;
                                }
                            }
                        }
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    None
}

/// Finds a native `SLOT_SKINTONE` `(item, variant)` whose `TAG_KEY_SKIN_TONE` matches `tone_h`
/// (from the loaded unisex Skin Tone catalog). Used as a fallback if a swapped NPC's `look_0`
/// omits a `SLOT_SKINTONE` item while its head/body carries `TAG_KEY_SKIN_TONE`.
pub(crate) fn find_skin_tone_item_for_tone_hash(tone_h: u32) -> Option<(u32, u32)> {
    if tone_h == 0 {
        return None;
    }
    let candidates: Vec<(u32, u32)> = with_state(|st| {
        ensure_catalog_loaded(st);
        st.female
            .list(GroomCategory::SkinTone)
            .iter()
            .filter(|o| o.item != 0)
            .map(|o| (o.item, o.variant))
            .collect()
    });
    for (it, vr) in candidates {
        if item_def_skin_tone_hash(it) == Some(tone_h) {
            return Some((it, if vr != 0 { vr } else { BASE_VARIANT }));
        }
    }
    None
}

/// Reads the first `TAG_KEY_SKIN_TONE` (`0x0D6D_E047`) `CSkinTone` hash from `ItemDef + 0x30/+0x38`
/// (walking `+0x04` parent up to depth 5).
fn item_def_skin_tone_hash(mut item: u32) -> Option<u32> {
    for _ in 0..6 {
        let def = item_def_ptr(item)?;
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_SKIN_TONE {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        if let Some(v) = unsafe { rd::<u32>(vals_ptr) } {
                            if v != 0 {
                                return Some(v);
                            }
                        }
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    None
}

/// Human-readable label for a native `CSkinTone` `[melanin, melanin_blend, hemoglobin]` triple
/// sorted from lightest porcelain (`mel 0.000`) to deepest rich ebony (`mel 0.442`).
fn classify_skin_tone_label(chromo: [f32; 3], idx_num: usize) -> String {
    let [mel, blend, hemo] = chromo;
    let tier = if mel < 0.045 {
        "Porcelain Fair"
    } else if mel < 0.100 {
        "Fair"
    } else if mel < 0.160 {
        "Light"
    } else if mel < 0.220 {
        "Medium"
    } else if mel < 0.285 {
        "Tan"
    } else if mel < 0.345 {
        "Bronze"
    } else if mel < 0.405 {
        "Brown"
    } else {
        "Deep Ebony"
    };
    let undertone = if hemo >= 0.17 {
        "Rosy"
    } else if blend >= 0.65 {
        if mel >= 0.34 { "Rich" } else { "Cool" }
    } else if blend >= 0.30 && hemo < 0.11 {
        "Olive"
    } else if blend < 0.20 && mel >= 0.16 && mel < 0.34 {
        "Golden"
    } else {
        "Warm"
    };
    format!("{tier} {undertone} #{idx_num}")
}

/// Reads the Xbox title's global disabled-item table (`[base + 0x0AB5_68FC]` count, `[base + 0x0AB5_6900]`
/// `u32` array, verified from `0x142777BD2..0x142777C02` inside `IsItemCompatible`).
fn load_disabled_items() -> HashSet<u32> {
    let mut set = HashSet::new();
    let b = base();
    if b == 0 {
        return set;
    }
    let count = unsafe { rd::<u32>(b + RVA_DISABLED_ITEMS_COUNT) }.unwrap_or(0) as usize;
    let ptr = unsafe { rd::<usize>(b + RVA_DISABLED_ITEMS_PTR) }.unwrap_or(0);
    if count == 0 || count > 65536 || !is_valid_ptr(ptr) {
        return set;
    }
    for i in 0..count {
        if let Some(id) = unsafe { rd::<u32>(ptr + i * 4) } {
            if id != 0 {
                set.insert(id);
            }
        }
    }
    set
}

fn collect_tag_table_values(tags_ptr: usize, tag_count: usize, key: u32, out: &mut Vec<u32>) {
    if tag_count == 0 || tag_count > 256 || !is_valid_ptr(tags_ptr) {
        return;
    }
    for i in 0..tag_count {
        let entry = tags_ptr + i * 0x18;
        if unsafe { rd::<u32>(entry) }.unwrap_or(0) == key {
            let vc = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
            let vp = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
            if vc > 0 && vc <= 64 && is_valid_ptr(vp) {
                for j in 0..vc {
                    if let Some(v) = unsafe { rd::<u32>(vp + j * 4) } {
                        if !out.contains(&v) {
                            out.push(v);
                        }
                    }
                }
            }
        }
    }
}

/// Collects all tag values for `key` on `item` (walking `+0x04` parent chain AND matching `variant`
/// tags at `variant + 0xA8/+0xB0`, matching `0x142777C3F..0x142777D65` safely via `rd::<T>`).
fn item_tag_values(mut item: u32, variant: u32, key: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tc = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tp = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        collect_tag_table_values(tp, tc, key, &mut out);

        // Also check matching variant's tag table (`variant + 0xA8/+0xB0`, stride `0xB8`).
        if variant != 0 {
            let vcount = unsafe { rd::<i32>(def + 0x0C) }.unwrap_or(0);
            let vptr = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
            if vcount > 0 && is_valid_ptr(vptr) {
                for vi in 0..(vcount as usize).min(64) {
                    let vent = vptr + vi * 0xB8;
                    if unsafe { rd::<u32>(vent) }.unwrap_or(0) == variant {
                        let vtc = unsafe { rd::<u16>(vent + 0xB0) }.unwrap_or(0) as usize;
                        let vtp = unsafe { rd::<usize>(vent + 0xA8) }.unwrap_or(0);
                        collect_tag_table_values(vtp, vtc, key, &mut out);
                        break;
                    }
                }
            }
        }

        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    out
}

/// Safe Rust equivalent of the Xbox title's `0x142777BB0` (`IsItemCompatible`) + `req_add` restriction
/// check (`0x141D8E21B..0x141D8E25D`): rejects items in `[base + 0x0AB5_68FC]`/`0x0AB5_6900`,
/// tagged with `0x002F_77D9` exclusion flags, or carrying a restriction token from `0x03E4_9960`
/// that is absent from `[base + 0x078A_94E0]`.
fn is_req_add_allowed(item: u32, variant: u32) -> bool {
    let b = base();
    if b == 0 || item == 0 || variant == 0 {
        return false;
    }
    let get_tok: extern "win64" fn(u32, u32, u8) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_NUDE_TOKEN) };
    let tag_ptr = get_tok(item, variant, 0);
    if !is_valid_ptr(tag_ptr) {
        return true;
    }
    // Verified from `req_add` disassembly (`0x141D8E22E..0x141D8E25D`): token is a 64-bit `u64`
    // at `[tag_ptr + 8]` compared against an 8-byte-stride `u64` array at `[base + 0x078A_94E0]`.
    let need_tok = unsafe { rd::<u64>(tag_ptr + 8) }.unwrap_or(0);
    if need_tok == 0 {
        return false;
    }
    let count = unsafe { rd::<u32>(b + RVA_ALLOWED_TOKENS_COUNT) }.unwrap_or(0) as usize;
    let ptr = unsafe { rd::<usize>(b + RVA_ALLOWED_TOKENS_PTR) }.unwrap_or(0);
    if count == 0 || count > 4096 || !is_valid_ptr(ptr) {
        return false;
    }
    for i in 0..count {
        if unsafe { rd::<u64>(ptr + i * 8) } == Some(need_tok) {
            return true;
        }
    }
    false
}

fn item_is_excluded(item: u32, variant: u32, disabled: &HashSet<u32>) -> bool {
    if disabled.contains(&item) {
        return true;
    }
    let flags = item_tag_values(item, variant, TAG_KEY_EXCLUSION);
    if flags.iter().any(|v| EXCLUDED_FLAG_VALUES.contains(v)) {
        return true;
    }
    !is_req_add_allowed(item, variant)
}

/// Tattoo-aware exclusion check: rejects disabled items, restriction-locked items, and non-tattoo
/// exclusion flags, while ALLOWING `TAG_VAL_TATTOO` (`0x43D7_60CB = joaat("tattoo")`).
fn item_is_excluded_tattoo(item: u32, variant: u32, disabled: &HashSet<u32>) -> bool {
    if disabled.contains(&item) {
        return true;
    }
    let flags = item_tag_values(item, variant, TAG_KEY_EXCLUSION);
    if flags
        .iter()
        .any(|&v| v != TAG_VAL_TATTOO && EXCLUDED_FLAG_VALUES.contains(&v))
    {
        return true;
    }
    !is_req_add_allowed(item, variant)
}

/// Classifies a tattoo `ItemDef` (or multi-piece tattoo) into one of the Xbox title's 8 anatomical zones
/// (`TattooHead`, `TattooLeftArm`, `TattooRightArm`, `TattooHands`, `TattooChest`, `TattooBack`,
/// `TattooLeftLeg`, `TattooRightLeg`) by inspecting its `0xD9F1_087B` (`decorationpresets`) tag
/// directly against the Xbox title's live `CPedDecoration` store (`body_details::lookup_retail_deco_zone`).
fn classify_tattoo_zone(leaves: &[(u32, u32, u32)]) -> Option<GroomCategory> {
    use body_details::DecoTattooZone;
    let mut head_hit = false;
    for &(it, var, _) in leaves {
        for dh in item_tag_values(it, var, TAG_DECORATIONS) {
            match body_details::lookup_retail_deco_zone(dh) {
                Some(DecoTattooZone::LeftArm) => return Some(GroomCategory::TattooLeftArm),
                Some(DecoTattooZone::RightArm) => return Some(GroomCategory::TattooRightArm),
                Some(DecoTattooZone::Hands) => return Some(GroomCategory::TattooHands),
                Some(DecoTattooZone::Chest) => return Some(GroomCategory::TattooChest),
                Some(DecoTattooZone::Back) => return Some(GroomCategory::TattooBack),
                Some(DecoTattooZone::LeftLeg) => return Some(GroomCategory::TattooLeftLeg),
                Some(DecoTattooZone::RightLeg) => return Some(GroomCategory::TattooRightLeg),
                Some(DecoTattooZone::Head) => head_hit = true,
                None => {}
            }
        }
    }
    if head_hit {
        Some(GroomCategory::TattooHead)
    } else {
        None
    }
}

fn find_tattoo_nodes(node_ptr: usize, depth: usize, out: &mut Vec<(u32, usize)>) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let Some(h) = (unsafe { rd::<u32>(node_ptr) }) else { return };
    if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
        return;
    }
    if TATTOO_NODES.contains(&h) {
        out.push((h, node_ptr));
        return;
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                find_tattoo_nodes(child, depth + 1, out);
            }
        }
    }
}

fn outfit_children_rec(outfit_hash: u32, depth: usize, out: &mut Vec<(u32, u32, u32)>) {
    if depth > 4 || outfit_hash == 0 {
        return;
    }
    let b = base();
    if b == 0 {
        return;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_OUTFIT_DEF) };
    let def = f(0, outfit_hash);
    if !is_valid_ptr(def) {
        return;
    }
    let count = unsafe { rd::<u32>(def + 0x3C) }.unwrap_or(0).min(64) as usize;
    let ptr = unsafe { rd::<usize>(def + 0x40) }.unwrap_or(0);
    if count == 0 || !is_valid_ptr(ptr) {
        return;
    }
    for i in 0..count {
        if let Some([item, var]) = unsafe { rd::<[u32; 2]>(ptr + i * 8) } {
            if let Some(sl) = item_def_slot(item) {
                if let Some(v) = resolve_valid_variant(item, var) {
                    out.push((item, v, sl));
                }
            } else {
                outfit_children_rec(item, depth + 1, out);
            }
        }
    }
}

fn outfit_children(outfit_hash: u32) -> Option<Vec<(u32, u32, u32)>> {
    let mut out = Vec::new();
    outfit_children_rec(outfit_hash, 0, &mut out);
    if out.is_empty() { None } else { Some(out) }
}

/// Resolves an `ItemRef`'s `[u32; 6]` words into `(item_or_outfit, variant, leaf_pieces)`.
fn resolve_item_ref(w: &[u32; 6]) -> Option<(u32, u32, Vec<(u32, u32, u32)>)> {
    let pairs = [(w[0], w[1]), (w[1], w[2]), (w[1], w[0]), (w[2], w[3])];
    for (cand_item, cand_var) in pairs {
        if cand_item == 0 {
            continue;
        }
        if let Some(sl) = item_def_slot(cand_item) {
            if let Some(v) = resolve_valid_variant(cand_item, cand_var) {
                return Some((cand_item, v, vec![(cand_item, v, sl)]));
            }
        }
        if let Some(children) = outfit_children(cand_item) {
            let (_first_it, first_var, _) = children[0];
            let key_var = if children.len() == 1 { first_var } else { BASE_VARIANT };
            return Some((cand_item, key_var, children));
        }
    }
    None
}

fn sanitize_scaleform_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_angle = false;
    let mut in_tilde = false;
    for ch in raw.chars() {
        if ch == '<' {
            in_angle = true;
            continue;
        }
        if ch == '>' {
            in_angle = false;
            continue;
        }
        if ch == '~' {
            in_tilde = !in_tilde;
            continue;
        }
        if !in_angle && !in_tilde && !ch.is_control() {
            out.push(ch);
        }
    }
    let trimmed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > 32 {
        let mut s: String = trimmed.chars().take(31).collect();
        s.push('.');
        s
    } else {
        trimmed
    }
}

fn lookup_shop_meta_label(key: u32) -> Option<String> {
    let b = base();
    if b == 0 || key == 0 {
        return None;
    }
    let f: extern "win64" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_SHOP_ITEM_META) };
    let meta = f(key);
    if !is_valid_ptr(meta) {
        return None;
    }
    for off in (0usize..0x40).step_by(4) {
        if let Some(h) = unsafe { rd::<u32>(meta + off) } {
            if h < 0x1000 {
                continue;
            }
            if let Some(s) = wardrobe_studio::lookup_game_text(h) {
                let clean = sanitize_scaleform_label(&s);
                if !clean.is_empty() && clean.len() <= 32 {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn resolve_item_label(w: &[u32; 6], subcat_label: Option<&str>, fallback_prefix: &str, idx: usize) -> String {
    for &key in &[w[0], w[1]] {
        if let Some(s) = lookup_shop_meta_label(key) {
            return s;
        }
    }
    for &h in &[w[0], w[1], w[2], w[3]] {
        if let Some(s) = wardrobe_studio::lookup_game_text(h) {
            let clean = sanitize_scaleform_label(&s);
            if !clean.is_empty() {
                return clean;
            }
        }
    }
    if let Some(sub) = subcat_label {
        format!("{sub} #{idx}")
    } else {
        format!("{fallback_prefix} #{idx}")
    }
}

fn resolve_id_label(item: u32, fallback_prefix: &str, idx: usize) -> String {
    if let Some(s) = lookup_shop_meta_label(item) {
        return s;
    }
    if let Some(s) = wardrobe_studio::lookup_game_text(item) {
        let clean = sanitize_scaleform_label(&s);
        if !clean.is_empty() {
            return clean;
        }
    }
    if let Some(s) = piercing_style_label(item) {
        return s.to_string();
    }
    format!("{fallback_prefix} #{idx}")
}

fn find_grooming_nodes(node_ptr: usize, depth: usize, out: &mut Vec<(u32, usize)>) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let Some(h) = (unsafe { rd::<u32>(node_ptr) }) else { return };
    if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
        return;
    }
    if GROOMING_NODES.contains(&h) {
        out.push((h, node_ptr));
        return;
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                find_grooming_nodes(child, depth + 1, out);
            }
        }
    }
}

fn collect_refs(node_ptr: usize, depth: usize, sub_hash: u32, out: &mut Vec<(u32, [u32; 6])>) {
    if !is_valid_ptr(node_ptr) || depth > 6 {
        return;
    }
    if let Some(h) = unsafe { rd::<u32>(node_ptr) } {
        if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
            return;
        }
    }
    let items_ptr = unsafe { rd::<usize>(node_ptr + 0x28) }.unwrap_or(0);
    let num_items = unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        for i in 0..num_items.min(2048) {
            if let Some(raw) = unsafe { rd::<[u32; 6]>(items_ptr + i * 0x18) } {
                out.push((sub_hash, raw));
            }
        }
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                let ch = unsafe { rd::<u32>(child) }.unwrap_or(sub_hash);
                collect_refs(child, depth + 1, ch, out);
            }
        }
    }
}

/// Descriptive style name fallback for verified Earrings & Piercings when the Xbox title's text table
/// does not have a localized name for an item hash (audited directly from `shops_v1.json`).
fn piercing_style_label(item: u32) -> Option<&'static str> {
    Some(match item {
        // Female Clothing Shop Earrings (`0x1B2A_E76C`)
        0x4F4A_1246 => "Hoop A",
        0x6692_140D => "Hoop B",
        0x70C2_D513 => "Hoop C",
        0xCB14_B8D5 => "Hoop D",
        0x199D_5509 => "Large Hoop A",
        0x6851_E279 => "Large Hoop B",
        0x02D1_35CB => "Double Hoop A",
        0xCD71_CB0D => "Double Hoop B",
        0x93E4_4DEA => "Double Hoop C",
        0x2F4F_04C1 => "Thick Hoop A",
        0xFF72_B62F => "Thick Hoop B",
        0x1D51_92CC => "Drop A",
        0x8BCC_6FC8 => "Drop B",
        0xC15C_17A3 => "Drop C",
        0x1016_725B => "Long Drop A",
        0x2B39_3269 => "Long Drop B",
        0x206E_A7CB => "Dangle A",
        0x8553_65A0 => "Dangle B",
        0xF2B7_3A8D => "Dangle C",
        0x4639_19C2 => "Stud A",
        0xEA7C_2020 => "Stud B",
        0x5D17_1207 => "Gold Stud",
        // Female Parlor Earrings (`0xCC22_98F7`)
        0x5A71_FA8B => "Parlor Hoop",
        0x8FD3_FCC7 => "Multi Ear A",
        0xC972_3BD6 => "Multi Ear B",
        0x4936_04D5 => "Multi Ear C",
        0xD83C_8DE7 => "Multi Ear D",
        0x5FFF_B2A2 => "Multi Ear E",
        0x0DCF_C490 => "Multi Ear F",
        // Male Earrings (`0xCC22_98F7`)
        0xC6AA_C15F => "Hoop A",
        0x1106_EF81 => "Hoop B",
        0x37BD_560C => "Hoop C",
        0x64DA_1894 => "Hoop D",
        0x1C69_E1D1 => "Stud A",
        0x0DFB_4885 => "Stud B",
        // Nose Piercings (`0xDF1E_409B`)
        0xB31E_F9E1 => "Nose Hoop A",
        0x514D_4B1A => "Nose Hoop B",
        0x1AF0_7B93 => "Nose Hoop C",
        0xD3AE_FC5E => "Nose Hoop D",
        0x0E31_CC9F => "Nose Multi A",
        0xF7EB_8CB6 => "Nose Multi B",
        0xCC65_BA0E => "Nose Stud",
        0x01C2_6B79 => "Nose Hoop",
        0x76B9_075C => "Nose Multi",
        0x2BED_3F5A => "Nose Stud",
        // Lip Piercings (`0x0F32_7CC6`)
        0x1A6C_4856 => "Lip Hoop",
        0x81A6_3180 => "Lip Multi A",
        0xC92F_F404 => "Lip Multi B",
        0xBF4F_47CE => "Lip Hoop",
        // Eyebrow Piercings (`0xC003_799B` / `0x5C24_26FA`)
        0xF710_E223 | 0x906A_3109 | 0x1A21_2810 | 0x1CFB_2342 => "Brow Bar",
        0x1F6E_891F | 0xDBF3_62AB => "Brow Hoop",
        // Upper Ear / Helix (`0x3F69_BB8E` / `0x93D0_787E`)
        0x3F90_0803 => "Helix Multi A",
        0x51B4_0FB6 => "Helix Multi B",
        0xCB61_5D5F => "Helix Multi C",
        0x6954_65D5 => "Helix Stud A",
        0xEB67_89E5 => "Helix Stud B",
        0xF10F_3F43 => "Helix Hoop",
        0x8875_E24C => "Helix Multi A",
        0x2FED_94F6 => "Helix Multi B",
        0xD9A9_9157 | 0x86C2_D59B => "Helix Stud",
        0xC057_2A5D => "Helix Bar",
        _ => return None,
    })
}

/// Maps a native piercing / earring / teeth-grill `ItemDef` slot hash to its `(GroomCategory, fallback_prefix)`.
#[inline]
fn piercing_or_grill_category(slot: u32) -> Option<(GroomCategory, &'static str)> {
    match slot {
        SLOT_PIERCING_COMBO | SLOT_PIERCING_EARLOBES => Some((GroomCategory::Earrings, "Earring")),
        SLOT_PIERCING_UPPER_EAR_L => Some((GroomCategory::PiercingsUpperEarL, "Upper Ear L")),
        SLOT_PIERCING_UPPER_EAR_R => Some((GroomCategory::PiercingsUpperEarR, "Upper Ear R")),
        SLOT_PIERCING_NOSE => Some((GroomCategory::PiercingsNose, "Nose")),
        SLOT_PIERCING_LIP => Some((GroomCategory::PiercingsLip, "Lip")),
        SLOT_PIERCING_BROW_L => Some((GroomCategory::PiercingsBrowL, "Brow L")),
        SLOT_PIERCING_BROW_R => Some((GroomCategory::PiercingsBrowR, "Brow R")),
        SLOT_TEETH_GRILLS => Some((GroomCategory::TeethGrills, "Grills")),
        _ => None,
    }
}

fn classify_salon(gnodes: &[(u32, usize)]) -> SalonGender {
    let has_female_node = gnodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_MAKEUP | NODE_MANICURE));
    let has_facial = gnodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_FACIAL_HAIR | NODE_FACIAL_HAIR_COLOR | NODE_SHAVES));
    if has_female_node && !has_facial {
        return SalonGender::Female;
    }
    if has_facial && !has_female_node {
        return SalonGender::Male;
    }
    if has_female_node && has_facial {
        return SalonGender::Unisex;
    }
    let mut saw_f = false;
    let mut saw_m = false;
    for &(_, ptr) in gnodes {
        let mut refs = Vec::new();
        collect_refs(ptr, 0, 0, &mut refs);
        for (_, w) in refs {
            if let Some((_, _, leaves)) = resolve_item_ref(&w) {
                for &(it, _, sl) in &leaves {
                    if MAKEUP_PRESET_SLOTS.contains(&sl) || sl == SLOT_FINGERNAILS {
                        saw_f = true;
                    } else if sl == SLOT_BEARD {
                        saw_m = true;
                    } else {
                        let (hf, hm) = item_def_rig_flags(it);
                        if hf && !hm {
                            saw_f = true;
                        } else if hm && !hf {
                            saw_m = true;
                        }
                    }
                }
            }
        }
    }
    match (saw_f, saw_m) {
        (true, false) => SalonGender::Female,
        (false, true) => SalonGender::Male,
        _ => SalonGender::Unisex,
    }
}

fn none_option(label: &str) -> StyleOption {
    StyleOption {
        label: label.to_string(),
        item: 0,
        variant: 0,
        leaf_pieces: Vec::new(),
    }
}

/// Enumerates all live `ItemDef` entries in the Xbox title's Swiss hash table (`[base + 0x0AB5_66C0]`,
/// verified at `0x143E24460..0x143E24538`) to populate independent, gender-isolated makeup,
/// lip, brow, lash, fingernail, and toenail options.
fn populate_from_item_store(
    fem: &mut GenderCatalog,
    mal: &mut GenderCatalog,
    seen: &mut HashSet<(bool, GroomCategory, u32, u32)>,
    tattoo_zone_slots: &mut HashMap<GroomCategory, Vec<u32>>,
    tattoo_zone_items: &mut HashMap<GroomCategory, HashSet<u32>>,
    had_parlor_tattoos: bool,
) {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(store) = (unsafe { rd::<usize>(b + RVA_ITEM_STORE_PTR) }).filter(|&p| is_valid_ptr(p))
    else {
        return;
    };
    if unsafe { rd::<u8>(store + 0x28) }.unwrap_or(0) != 1 {
        return;
    }
    let values_ptr = unsafe { rd::<usize>(store + 0x10) }.unwrap_or(0);
    let num_groups = unsafe { rd::<u32>(store + 0x18) }.unwrap_or(0) as usize;
    let groups_ptr = unsafe { rd::<usize>(store + 0x20) }.unwrap_or(0);
    if !is_valid_ptr(values_ptr) || !is_valid_ptr(groups_ptr) || num_groups == 0 || num_groups > 65536
    {
        return;
    }

    // Collect `(slot, id)` first so we can sort deterministically by `id` before labeling.
    let disabled_items = load_disabled_items();
    let mut filt_excl = 0usize;
    let mut filt_rig = 0usize;

    let mut bucket: HashMap<u32, Vec<u32>> = HashMap::new();
    let target_slots: &[u32] = &[
        SLOT_MAKEUP_EYESHADOW,
        SLOT_MAKEUP_EYELINER,
        SLOT_MAKEUP_FACEFULL,
        SLOT_MAKEUP_BLUSH,
        SLOT_MAKEUP_LIPSTICK,
        SLOT_MAKEUP_LIP_FINISH,
        SLOT_MAKEUP_LIP_LINER,
        SLOT_MAKEUP_BROWS,
        SLOT_BROWS,
        SLOT_BROWS_COLOR,
        SLOT_MAKEUP_LASHES,
        SLOT_LASHES,
        SLOT_LASHES_COLOR,
        SLOT_MAKEUP_LASHES_COLOR,
        SLOT_FINGERNAILS,
        SLOT_TOENAILS,
        SLOT_CHEST_HAIR,
        SLOT_LEG_HAIR,
        SLOT_FULL_BODY_HAIR,
        SLOT_SKINTONE,
        SLOT_HAIR,
    ];
    let mut tattoo_candidates: Vec<(u32, u32)> = Vec::new();

    let mut total_scanned = 0usize;
    for g in 0..num_groups {
        let grp = groups_ptr + g * 0xD0;
        let Some(ctrl) = (unsafe { rd::<[u8; 16]>(grp) }) else {
            break;
        };
        for (lane, &c) in ctrl.iter().enumerate() {
            if c >= 0x80 {
                continue; // empty (0x80) or deleted (0xFE) Swiss ctrl byte
            }
            let slot_ptr = grp + 0x10 + lane * 12;
            let Some([_key, val_idx]) = (unsafe { rd::<[u32; 2]>(slot_ptr) }) else {
                continue;
            };
            if val_idx > 250_000 {
                continue;
            }
            let def = values_ptr + (val_idx as usize) * 0x58;
            let Some(id) = (unsafe { rd::<u32>(def) }) else {
                continue;
            };
            let Some(sl) = (unsafe { rd::<u32>(def + 0x18) }) else {
                continue;
            };
            total_scanned += 1;
            if id != 0 && target_slots.contains(&sl) {
                bucket.entry(sl).or_default().push(id);
            } else if id != 0 && sl != 0 {
                // Capture any retail tattoo `ItemDef` carrying tag `TAG_VAL_TATTOO` (`0x43D7_60CB`)
                // so tattoos remain browsable even when a parlor root isn't resident in `CatalogTree`.
                let tc = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
                let tp = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
                if tc > 0 && tc <= 256 && is_valid_ptr(tp) {
                    let mut ex = Vec::new();
                    collect_tag_table_values(tp, tc, TAG_KEY_EXCLUSION, &mut ex);
                    if ex.contains(&TAG_VAL_TATTOO) {
                        tattoo_candidates.push((id, sl));
                    }
                }
            }
        }
    }

    for ids in bucket.values_mut() {
        ids.sort_unstable();
        ids.dedup();
    }

    let push_opt = |cat_map: &mut GenderCatalog,
                    seen: &mut HashSet<(bool, GroomCategory, u32, u32)>,
                    is_m: bool,
                    cat: GroomCategory,
                    item: u32,
                    var: u32,
                    sl: u32,
                    prefix: &str,
                    extra_label: Option<&str>| {
        if !seen.insert((is_m, cat, item, var)) {
            return;
        }
        let v = cat_map.list_mut(cat);
        let idx_num = v.len(); // index 0 is "None", so first real item is #1
        let mut label = resolve_id_label(item, prefix, idx_num);
        if let Some(ex) = extra_label {
            if !label.contains(ex) {
                label = format!("{label} {ex}");
            }
        }
        v.push(StyleOption {
            label,
            item,
            variant: var,
            leaf_pieces: vec![(item, var, sl)],
        });
    };

    // 1. Unisex 2D face-overlay makeup layers (Eyeshadow, Eyeliner, FaceMakeup, Blush, LipLiner).
    //    Available on BOTH Female (Lucia/Mandy/Vicky) and Male (Jason — e.g. alt/goth looks);
    //    skip any female-only 3D mesh items on Male so Jason's head mesh is never deformed.
    for &(sl, cat, prefix) in &[
        (SLOT_MAKEUP_EYESHADOW, GroomCategory::Eyeshadow, "Shadow"),
        (SLOT_MAKEUP_EYELINER, GroomCategory::Eyeliner, "Liner"),
        (SLOT_MAKEUP_FACEFULL, GroomCategory::FaceMakeup, "Face"),
        (SLOT_MAKEUP_BLUSH, GroomCategory::Blush, "Blush"),
        (SLOT_MAKEUP_LIP_LINER, GroomCategory::LipLiner, "Lip Liner"),
    ] {
        if let Some(ids) = bucket.get(&sl) {
            for &id in ids {
                let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                    continue;
                };
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let (hf, hm) = item_def_rig_flags(id);
                if !(hm && !hf) {
                    push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
                }
                let is_female_only_mesh = hf && !hm && item_def_drawable_guid(id) != 0;
                if is_female_only_mesh {
                    filt_rig += 1;
                } else {
                    push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
                }
            }
        }
    }

    // 2. Lip Gloss / Finish (`0xA9B1_6C2E`, unisex shader/overlay finish — expand all 5 variants!)
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LIP_FINISH) {
        let finish_names = ["Matte", "Satin", "Sheen", "Gloss", "High Gloss"];
        for (i_idx, &id) in ids.iter().enumerate() {
            let vars = item_def_variants(id);
            for (v_idx, var) in vars.into_iter().enumerate() {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let tag = finish_names.get(v_idx).copied().unwrap_or("Finish");
                let lbl = format!("Style {} - {tag}", i_idx + 1);
                if seen.insert((false, GroomCategory::LipGloss, id, var)) {
                    fem.list_mut(GroomCategory::LipGloss).push(StyleOption {
                        label: lbl.clone(),
                        item: id,
                        variant: var,
                        leaf_pieces: vec![(id, var, SLOT_MAKEUP_LIP_FINISH)],
                    });
                }
                if seen.insert((true, GroomCategory::LipGloss, id, var)) {
                    mal.list_mut(GroomCategory::LipGloss).push(StyleOption {
                        label: lbl,
                        item: id,
                        variant: var,
                        leaf_pieces: vec![(id, var, SLOT_MAKEUP_LIP_FINISH)],
                    });
                }
            }
        }
    }

    // 3. Lips (`0x9F7C_E58F`):
    //    - Female (Lucia / Mandy / Vicky): female lip shades (excluding male-only lip IDs).
    //    - Male (Jason): male NPC lip shades FIRST, followed by all 2D unisex/lipstick shades
    //      (so Jason can wear natural male lips OR dark/goth/colored lipsticks).
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LIPSTICK) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            if MALE_LIP_ITEMS.contains(&id) {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Lips,
                    id,
                    var,
                    SLOT_MAKEUP_LIPSTICK,
                    "Male Lips",
                    None,
                );
            }
            if !MALE_ONLY_LIP_ITEMS.contains(&id) {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Lips,
                    id,
                    var,
                    SLOT_MAKEUP_LIPSTICK,
                    "Lip Shade",
                    None,
                );
            }
        }
        for &id in ids {
            if MALE_LIP_ITEMS.contains(&id) {
                continue;
            }
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm && item_def_drawable_guid(id) != 0 {
                continue;
            }
            push_opt(
                mal,
                seen,
                true,
                GroomCategory::Lips,
                id,
                var,
                SLOT_MAKEUP_LIPSTICK,
                "Lip Shade",
                None,
            );
        }
    }

    // 4. Eyebrows — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_BROWS) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_MAKEUP_BROWS,
                    "Makeup Brow",
                    None,
                );
            }
        }
    }
    if let Some(ids) = bucket.get(&SLOT_BROWS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_BROWS,
                    "Brow",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_BROWS,
                    "Brow",
                    None,
                );
            }
        }
    }

    // 5. Eyebrow Color (`0xBC5D_1108`, both Female & Male)
    if let Some(ids) = bucket.get(&SLOT_BROWS_COLOR) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::EyebrowColor,
                    id,
                    var,
                    SLOT_BROWS_COLOR,
                    "Brow Tone",
                    None,
                );
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::EyebrowColor,
                    id,
                    var,
                    SLOT_BROWS_COLOR,
                    "Brow Tone",
                    None,
                );
            }
        }
    }

    // 6. Eyelashes — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LASHES) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_MAKEUP_LASHES,
                    "Makeup Lash",
                    None,
                );
            }
        }
    }
    if let Some(ids) = bucket.get(&SLOT_LASHES) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_LASHES,
                    "Lashes",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_LASHES,
                    "Lashes",
                    None,
                );
            }
        }
    }

    // 7. Eyelash Color (both Female & Male)
    for &sl in &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR] {
        if let Some(ids) = bucket.get(&sl) {
            for &id in ids {
                if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                    if item_is_excluded(id, var, &disabled_items) {
                        filt_excl += 1;
                        continue;
                    }
                    push_opt(
                        fem,
                        seen,
                        false,
                        GroomCategory::EyelashColor,
                        id,
                        var,
                        sl,
                        "Lash Tone",
                        None,
                    );
                    push_opt(
                        mal,
                        seen,
                        true,
                        GroomCategory::EyelashColor,
                        id,
                        var,
                        sl,
                        "Lash Tone",
                        None,
                    );
                }
            }
        }
    }

    // 8. Fingernails (`0xB7F3_ECA1`) — supplements the 91 named Salon Manicure looks with any
    //    additional loaded gender-isolated nail styles (female vs male)!
    if let Some(ids) = bucket.get(&SLOT_FINGERNAILS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                // Skip if this exact leaf piece is already represented in a Salon Manicure preset.
                let already = fem
                    .list(GroomCategory::Fingernails)
                    .iter()
                    .any(|o| o.leaf_pieces.iter().any(|&(it, _, _)| it == id));
                if !already {
                    push_opt(
                        fem,
                        seen,
                        false,
                        GroomCategory::Fingernails,
                        id,
                        var,
                        SLOT_FINGERNAILS,
                        "Nails",
                        None,
                    );
                }
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Fingernails,
                    id,
                    var,
                    SLOT_FINGERNAILS,
                    "Nails",
                    None,
                );
            }
        }
    }

    // 9. Toenails (`0xC946_9A2B`) — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_TOENAILS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Toenails,
                    id,
                    var,
                    SLOT_TOENAILS,
                    "Toenails",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Toenails,
                    id,
                    var,
                    SLOT_TOENAILS,
                    "Toenails",
                    None,
                );
            }
        }
    }

    // 10. Supplement Clothing Shop Earrings & Parlor Piercings ONLY with verified extra styled
    //     leaf items (zero abstract parent templates, zero NPC `piercingsmulti` combos, zero
    //     no-drawable entries). Official shop/parlor items are populated directly from the Xbox title's
    //     live `CatalogTree` roots in `ensure_catalog_loaded` above.
    for &(is_m, cat, want_slot, prefix, ids) in &[
        (false, GroomCategory::Earrings, SLOT_PIERCING_COMBO, "Earring", EXTRA_FEMALE_EARRINGS),
        (false, GroomCategory::PiercingsNose, SLOT_PIERCING_NOSE, "Nose", EXTRA_FEMALE_NOSE),
        (true, GroomCategory::Earrings, SLOT_PIERCING_EARLOBES, "Earring", EXTRA_MALE_EARRINGS),
        (true, GroomCategory::PiercingsLip, SLOT_PIERCING_LIP, "Lip", EXTRA_MALE_LIP),
    ] {
        for &id in ids {
            let Some(sl) = item_def_slot(id) else {
                continue;
            };
            if sl != want_slot {
                continue;
            }
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            if is_m {
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            } else {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
            }
        }
    }

    // 11. Jason Male-only 3D Strand Body Hair (Chest, Leg, Full Body — strictly `hm && !hf` so
    //     Lucia's pubic hair `0xA228_CC57` stays completely untouched! Skips abstract parent
    //     templates like `0xE1E7_FB6D` that fail `req_add`!).
    for &(sl, cat, prefix) in &[
        (SLOT_CHEST_HAIR, GroomCategory::ChestHair, "Chest Hair"),
        (SLOT_LEG_HAIR, GroomCategory::LegHair, "Leg Hair"),
        (SLOT_FULL_BODY_HAIR, GroomCategory::FullBodyHair, "Body Hair"),
    ] {
        if let Some(ids) = bucket.get(&sl) {
            let mut slot_parents: HashSet<u32> = HashSet::new();
            for &id in ids {
                if let Some(def) = item_def_ptr(id) {
                    let par = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
                    if par != 0 && par != id {
                        slot_parents.insert(par);
                    }
                }
            }
            for &id in ids {
                if slot_parents.contains(&id) {
                    continue;
                }
                let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                    continue;
                };
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let (hf, hm) = item_def_rig_flags(id);
                if hm && !hf {
                    push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
                }
            }
        }
    }

    // 11b. Unisex Native Skin Tone (`SLOT_SKINTONE = 0x2B7F_9BC8`, all 123 retail `CSkinTone`
    //      shades sorted smoothly from Porcelain Fair -> Light -> Olive -> Tan -> Bronze -> Brown
    //      -> Deep Ebony using the Xbox title's live `CSkinTone`/`CSkinBase` chromophore tables!).
    if let Some(ids) = bucket.get(&SLOT_SKINTONE) {
        let mut tones: Vec<([f32; 3], u32, u32)> = Vec::with_capacity(ids.len());
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let chromo = item_def_skin_tone_hash(id)
                .and_then(body_details::read_live_skin_chromo)
                .unwrap_or([0.134, 0.5, 0.102]);
            tones.push((chromo, id, var));
        }
        tones.sort_by(|a, b| {
            a.0[0]
                .total_cmp(&b.0[0])
                .then_with(|| a.0[1].total_cmp(&b.0[1]))
                .then_with(|| a.0[2].total_cmp(&b.0[2]))
                .then_with(|| a.1.cmp(&b.1))
        });
        for (chromo, id, var) in tones {
            let fem_idx = fem.list(GroomCategory::SkinTone).len();
            let fem_label = classify_skin_tone_label(chromo, fem_idx);
            if seen.insert((false, GroomCategory::SkinTone, id, var)) {
                fem.list_mut(GroomCategory::SkinTone).push(StyleOption {
                    label: fem_label,
                    item: id,
                    variant: var,
                    leaf_pieces: vec![(id, var, SLOT_SKINTONE)],
                });
            }
            let mal_idx = mal.list(GroomCategory::SkinTone).len();
            let mal_label = classify_skin_tone_label(chromo, mal_idx);
            if seen.insert((true, GroomCategory::SkinTone, id, var)) {
                mal.list_mut(GroomCategory::SkinTone).push(StyleOption {
                    label: mal_label,
                    item: id,
                    variant: var,
                    leaf_pieces: vec![(id, var, SLOT_SKINTONE)],
                });
            }
        }
    }

    // 11c. Gender-locked NPC & story-character hairstyles (`SLOT_HAIR = 0x864B_03AE`) appended
    //      right after the named Salon/Barber hairstyles! Strictly isolated via `TAG_KEY_RIG`
    //      (`hf && !hm` Female ONLY, `hm && !hf` Male ONLY), skipping abstract parent templates,
    //      disabled/excluded items, and duplicate 3D hair meshes (`drawable_guid`).
    if let Some(ids) = bucket.get(&SLOT_HAIR) {
        let mut hair_parents: HashSet<u32> = HashSet::new();
        for &id in ids {
            if let Some(def) = item_def_ptr(id) {
                let par = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
                if par != 0 && par != id {
                    hair_parents.insert(par);
                }
            }
        }
        let mut seen_drw_f: HashSet<u64> = HashSet::new();
        let mut seen_item_f: HashSet<u32> = HashSet::new();
        for opt in fem.list(GroomCategory::Hairstyle) {
            if opt.item != 0 {
                seen_item_f.insert(opt.item);
                let dg = item_def_drawable_guid(opt.item);
                if dg != 0 {
                    seen_drw_f.insert(dg);
                }
            }
            for &(it, _, _) in &opt.leaf_pieces {
                if it != 0 {
                    seen_item_f.insert(it);
                    let dg = item_def_drawable_guid(it);
                    if dg != 0 {
                        seen_drw_f.insert(dg);
                    }
                }
            }
        }
        let mut seen_drw_m: HashSet<u64> = HashSet::new();
        let mut seen_item_m: HashSet<u32> = HashSet::new();
        for opt in mal.list(GroomCategory::Hairstyle) {
            if opt.item != 0 {
                seen_item_m.insert(opt.item);
                let dg = item_def_drawable_guid(opt.item);
                if dg != 0 {
                    seen_drw_m.insert(dg);
                }
            }
            for &(it, _, _) in &opt.leaf_pieces {
                if it != 0 {
                    seen_item_m.insert(it);
                    let dg = item_def_drawable_guid(it);
                    if dg != 0 {
                        seen_drw_m.insert(dg);
                    }
                }
            }
        }
        let mut npc_f_added = 0usize;
        let mut npc_m_added = 0usize;
        for &id in ids {
            if hair_parents.contains(&id) {
                continue;
            }
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let dg = item_def_drawable_guid(id);
            if dg == 0 {
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                if seen_item_f.contains(&id) || !seen_drw_f.insert(dg) {
                    continue;
                }
                seen_item_f.insert(id);
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Hairstyle,
                    id,
                    var,
                    SLOT_HAIR,
                    "NPC Hair",
                    None,
                );
                npc_f_added += 1;
            } else if hm && !hf {
                if seen_item_m.contains(&id) || !seen_drw_m.insert(dg) {
                    continue;
                }
                seen_item_m.insert(id);
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Hairstyle,
                    id,
                    var,
                    SLOT_HAIR,
                    "NPC Hair",
                    None,
                );
                npc_m_added += 1;
            }
        }
        tracing::info!(
            "vi_body [hair_makeup]: unlocked gender-locked NPC hairstyles (+{npc_f_added} female, +{npc_m_added} male unique drawables)"
        );
    }

    // 12. Fallback Tattoo scan from ItemStore ONLY if no Tattoo Parlor `CatalogTree` root was
    //     resident (when Parlor roots ARE loaded, we keep 100% player-wearable Parlor tattoos
    //     instead of dumping 700+ NPC-only / story tattoos!).
    if !had_parlor_tattoos {
        tattoo_candidates.sort_unstable();
        tattoo_candidates.dedup();
        for (id, sl) in tattoo_candidates {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded_tattoo(id, var, &disabled_items) {
                continue;
            }
            let leaves = [(id, var, sl)];
            let Some(cat) = classify_tattoo_zone(&leaves) else {
                continue;
            };
            let slot_vec = tattoo_zone_slots.entry(cat).or_default();
            if sl != 0 && !slot_vec.contains(&sl) {
                slot_vec.push(sl);
            }
            tattoo_zone_items.entry(cat).or_default().insert(id);
            let prefix = tattoo_fallback_prefix(cat);
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
            } else if hm && !hf {
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            } else {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            }
        }
    }

    tracing::info!(
        "vi_body [hair_makeup]: Swiss ItemStore scanned {total_scanned} defs ({num_groups} groups, disabled_tbl={}, filtered: excl={filt_excl} rig={filt_rig})",
        disabled_items.len(),
    );
}

fn ensure_catalog_loaded(st: &mut HairMakeupState) {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(tree) = (unsafe { rd::<usize>(b + RVA_CATALOG_TREE) }).filter(|&p| is_valid_ptr(p))
    else {
        return;
    };
    let Some(roots_ptr) = (unsafe { rd::<usize>(tree + 0x10) }).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let num_roots = unsafe { rd::<u16>(tree + 0x18) }.unwrap_or(0) as usize;
    if num_roots == 0 || num_roots > 4096 {
        return;
    }
    let sig = ((roots_ptr as u64) << 16) ^ (num_roots as u64);
    let has_txt = wardrobe_studio::has_text_ctx();
    if st.cached_sig == sig && (st.had_text_ctx || !has_txt) {
        return;
    }

    let mut fem = GenderCatalog::default();
    let mut mal = GenderCatalog::default();

    // Prepend "None" / "Default" on every optional/mix-and-match layer so players can clear any
    // single layer independently!
    for &(cat, lbl) in &[
        (GroomCategory::SkinTone, "Default"),
        (GroomCategory::MakeupPreset, "None (Clear All)"),
        (GroomCategory::Eyeshadow, "None"),
        (GroomCategory::Eyeliner, "None"),
        (GroomCategory::FaceMakeup, "None"),
        (GroomCategory::Blush, "None"),
        (GroomCategory::Lips, "None"),
        (GroomCategory::LipGloss, "None"),
        (GroomCategory::LipLiner, "None"),
        (GroomCategory::Eyebrows, "Default"),
        (GroomCategory::EyebrowColor, "Default"),
        (GroomCategory::Eyelashes, "Default"),
        (GroomCategory::EyelashColor, "Default"),
        (GroomCategory::Fingernails, "Natural"),
        (GroomCategory::Toenails, "Natural"),
        (GroomCategory::Earrings, "None"),
        (GroomCategory::PiercingsUpperEarL, "None"),
        (GroomCategory::PiercingsUpperEarR, "None"),
        (GroomCategory::PiercingsNose, "None"),
        (GroomCategory::PiercingsLip, "None"),
        (GroomCategory::PiercingsBrowL, "None"),
        (GroomCategory::PiercingsBrowR, "None"),
        (GroomCategory::TeethGrills, "None"),
        (GroomCategory::TattooHead, "None"),
        (GroomCategory::TattooLeftArm, "None"),
        (GroomCategory::TattooRightArm, "None"),
        (GroomCategory::TattooHands, "None"),
        (GroomCategory::TattooChest, "None"),
        (GroomCategory::TattooBack, "None"),
        (GroomCategory::TattooLeftLeg, "None"),
        (GroomCategory::TattooRightLeg, "None"),
    ] {
        fem.list_mut(cat).push(none_option(lbl));
    }
    for &(cat, lbl) in &[
        (GroomCategory::SkinTone, "Default"),
        (GroomCategory::FacialHair, "Clean Shaven"),
        (GroomCategory::MakeupPreset, "None (Clear All)"),
        (GroomCategory::Eyeshadow, "None"),
        (GroomCategory::Eyeliner, "None"),
        (GroomCategory::FaceMakeup, "None"),
        (GroomCategory::Blush, "None"),
        (GroomCategory::Lips, "None"),
        (GroomCategory::LipGloss, "None"),
        (GroomCategory::LipLiner, "None"),
        (GroomCategory::Eyebrows, "Default"),
        (GroomCategory::EyebrowColor, "Default"),
        (GroomCategory::Eyelashes, "Default"),
        (GroomCategory::EyelashColor, "Default"),
        (GroomCategory::Fingernails, "Natural"),
        (GroomCategory::Toenails, "Natural"),
        (GroomCategory::Earrings, "None"),
        (GroomCategory::PiercingsUpperEarR, "None"),
        (GroomCategory::PiercingsNose, "None"),
        (GroomCategory::PiercingsLip, "None"),
        (GroomCategory::PiercingsBrowL, "None"),
        (GroomCategory::PiercingsBrowR, "None"),
        (GroomCategory::TeethGrills, "None"),
        (GroomCategory::ChestHair, "None"),
        (GroomCategory::LegHair, "None"),
        (GroomCategory::FullBodyHair, "None"),
        (GroomCategory::TattooHead, "None"),
        (GroomCategory::TattooLeftArm, "None"),
        (GroomCategory::TattooRightArm, "None"),
        (GroomCategory::TattooHands, "None"),
        (GroomCategory::TattooChest, "None"),
        (GroomCategory::TattooBack, "None"),
        (GroomCategory::TattooLeftLeg, "None"),
        (GroomCategory::TattooRightLeg, "None"),
    ] {
        mal.list_mut(cat).push(none_option(lbl));
    }

    let mut seen: HashSet<(bool, GroomCategory, u32, u32)> = HashSet::new();
    let mut subcat_names: HashMap<u32, String> = HashMap::new();
    let disabled_items = load_disabled_items();
    let mut salon_roots = 0usize;
    let mut tattoo_roots = 0usize;
    let mut clothing_roots = 0usize;
    let mut facial_slots: Vec<u32> = Vec::new();
    let mut facial_dropped: Vec<String> = Vec::new();
    let mut tattoo_zone_slots: HashMap<GroomCategory, Vec<u32>> = HashMap::new();
    let mut tattoo_zone_items: HashMap<GroomCategory, HashSet<u32>> = HashMap::new();

    // Helper: collect direct `CatalogRoot.items` + recursive `kids` refs from a root.
    let collect_root_refs = |r_ptr: usize| -> Vec<(u32, [u32; 6])> {
        let mut refs = Vec::new();
        let root_items = unsafe { rd::<usize>(r_ptr + 0x18) }.unwrap_or(0);
        let num_root_items = unsafe { rd::<u16>(r_ptr + 0x20) }.unwrap_or(0) as usize;
        if is_valid_ptr(root_items) && num_root_items > 0 {
            for j in 0..num_root_items.min(2048) {
                if let Some(raw) = unsafe { rd::<[u32; 6]>(root_items + j * 0x18) } {
                    refs.push((0, raw));
                }
            }
        }
        let kids_ptr = unsafe { rd::<usize>(r_ptr + 0x08) }.unwrap_or(0);
        let num_kids = unsafe { rd::<u16>(r_ptr + 0x10) }.unwrap_or(0) as usize;
        if is_valid_ptr(kids_ptr) {
            for k in 0..num_kids.min(64) {
                if let Some(child) = unsafe { rd::<usize>(kids_ptr + k * 8) } {
                    let ch = unsafe { rd::<u32>(child) }.unwrap_or(0);
                    collect_refs(child, 0, ch, &mut refs);
                }
            }
        }
        refs
    };

    for i in 0..num_roots {
        let r_ptr = roots_ptr + i * size_of::<CatalogRoot>();
        let Some(root_hash) = (unsafe { rd::<u32>(r_ptr) }) else {
            continue;
        };
        let is_wardrobe_root = root_hash == CAT_WARDROBE_LUCIA || root_hash == CAT_WARDROBE_JASON;
        let is_clothing_root = CLOTHING_SHOP_ROOTS.contains(&root_hash);
        let is_tattoo_root = TATTOO_SHOP_ROOTS.contains(&root_hash);

        // 1. Clothing Shop & Wardrobe roots: extract official player-wearable Earrings
        //    (`0x1B2A_E76C` — hoops/drops/dangles ONLY, zero NPC `piercingsmulti`) plus any
        //    Wardrobe-listed Piercings/Grills with Rockstar's real localized names.
        if is_clothing_root {
            clothing_roots += 1;
            let refs = collect_root_refs(r_ptr);
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    continue;
                };
                let Some(&(_, _, first_sl)) = leaves.first() else {
                    continue;
                };
                let Some((cat, prefix)) = piercing_or_grill_category(first_sl) else {
                    continue;
                };
                if leaves.iter().any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items)) {
                    continue;
                }
                let (mut saw_f, mut saw_m) = (false, false);
                for &(it, _, _) in &leaves {
                    let (hf, hm) = item_def_rig_flags(it);
                    saw_f |= hf;
                    saw_m |= hm;
                }
                // Clothing Shop Earrings (`0x1B2A_E76C`) are female-only (male earrings live in
                // `0xCC22_98F7`, merged into the same unified `Earrings` row).
                let targets: &[bool] = if first_sl == SLOT_PIERCING_COMBO {
                    if saw_f || root_hash == CAT_WARDROBE_LUCIA { &[false] } else { &[] }
                } else {
                    match (saw_f, saw_m) {
                        (true, false) => &[false],
                        (false, true) => &[true],
                        (true, true) => &[false, true],
                        (false, false) => match root_hash {
                            CAT_WARDROBE_LUCIA | 0x9D28_EA9C => &[false],
                            CAT_WARDROBE_JASON | 0x39C5_D33F => &[true],
                            _ => &[],
                        },
                    }
                };
                let sub_label = if sub_h != 0 && cat != GroomCategory::Earrings {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                    let idx_num = target_vec.len();
                    let label = lookup_shop_meta_label(item)
                        .or_else(|| {
                            piercing_style_label(item)
                                .or_else(|| piercing_style_label(leaves[0].0))
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| resolve_item_label(&w, sub_opt, prefix, idx_num));
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: leaves.clone(),
                    });
                }
            }
        }

        if is_wardrobe_root {
            continue;
        }
        let kids_ptr = unsafe { rd::<usize>(r_ptr + 0x08) }.unwrap_or(0);
        let num_kids = unsafe { rd::<u16>(r_ptr + 0x10) }.unwrap_or(0) as usize;
        let mut gnodes = Vec::new();
        let mut tnodes = Vec::new();
        if is_valid_ptr(kids_ptr) && num_kids > 0 {
            for k in 0..num_kids.min(64) {
                if let Some(child) = unsafe { rd::<usize>(kids_ptr + k * 8) } {
                    find_grooming_nodes(child, 0, &mut gnodes);
                    if is_tattoo_root {
                        let ch = unsafe { rd::<u32>(child) }.unwrap_or(0);
                        tnodes.push((ch, child));
                    } else {
                        find_tattoo_nodes(child, 0, &mut tnodes);
                    }
                }
            }
        }
        // 2. Tattoo & Piercing Parlor roots: extract ALL 7 individual Parlor Piercing slots,
        //    Teeth/Grills (`0xB1B1_9590`), AND player-wearable Parlor Tattoos with real names!
        if !tnodes.is_empty() || is_tattoo_root {
            tattoo_roots += 1;
            let refs = if is_tattoo_root {
                collect_root_refs(r_ptr)
            } else {
                let mut acc = Vec::new();
                for &(_, node_ptr) in &tnodes {
                    collect_refs(node_ptr, 0, 0, &mut acc);
                }
                acc
            };
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    continue;
                };
                if leaves.is_empty() {
                    continue;
                }
                // First check if this Parlor entry is an independent Piercing, Earring, or Teeth/Grills item!
                // Parlor Earrings (`0xCC22_98F7`) merge directly into unified `Earrings`, while
                // `0x1B2A_E76C` is skipped here so NPC `piercingsmulti` combos can never leak in.
                if let Some((cat, prefix)) = piercing_or_grill_category(leaves[0].2) {
                    if leaves[0].2 != SLOT_PIERCING_COMBO
                        && !leaves
                            .iter()
                            .any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items))
                    {
                        let (mut saw_f, mut saw_m) = (false, false);
                        for &(it, _, _) in &leaves {
                            let (hf, hm) = item_def_rig_flags(it);
                            saw_f |= hf;
                            saw_m |= hm;
                        }
                        let targets: &[bool] = match (saw_f, saw_m) {
                            (true, false) => &[false],
                            (false, true) => &[true],
                            (true, true) => &[false, true],
                            (false, false) => match root_hash {
                                0x3C36_0116 => &[false],
                                0x5552_F91C => &[true],
                                _ => &[],
                            },
                        };
                        let sub_label = if sub_h != 0 && cat != GroomCategory::Earrings {
                            subcat_names
                                .entry(sub_h)
                                .or_insert_with(|| {
                                    wardrobe_studio::lookup_game_text(sub_h)
                                        .map(|s| sanitize_scaleform_label(&s))
                                        .unwrap_or_default()
                                })
                                .clone()
                        } else {
                            String::new()
                        };
                        let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                        for &is_m in targets {
                            if !seen.insert((is_m, cat, item, var)) {
                                continue;
                            }
                            let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                            let idx_num = target_vec.len();
                            let label = lookup_shop_meta_label(item)
                                .or_else(|| piercing_style_label(item).map(str::to_string))
                                .unwrap_or_else(|| resolve_item_label(&w, sub_opt, prefix, idx_num));
                            target_vec.push(StyleOption {
                                label,
                                item,
                                variant: var,
                                leaf_pieces: leaves.clone(),
                            });
                        }
                    }
                    continue;
                }

                // Otherwise classify as a Parlor Tattoo into one of the 8 anatomical zones.
                if leaves
                    .iter()
                    .any(|&(it, v, _)| item_is_excluded_tattoo(it, v, &disabled_items))
                {
                    continue;
                }
                let Some(cat) = classify_tattoo_zone(&leaves) else {
                    continue;
                };
                let slot_vec = tattoo_zone_slots.entry(cat).or_default();
                let item_set = tattoo_zone_items.entry(cat).or_default();
                item_set.insert(item);
                for &(it, _, sl) in &leaves {
                    if it != 0 {
                        item_set.insert(it);
                    }
                    if sl != 0 && !slot_vec.contains(&sl) {
                        slot_vec.push(sl);
                    }
                }
                let (mut saw_f, mut saw_m) = (false, false);
                for &(it, _, _) in &leaves {
                    let (hf, hm) = item_def_rig_flags(it);
                    saw_f |= hf;
                    saw_m |= hm;
                }
                let targets: &[bool] = match (saw_f, saw_m) {
                    (true, false) => &[false],
                    (false, true) => &[true],
                    _ => &[false, true],
                };
                let sub_label = if sub_h != 0 {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                let prefix = tattoo_fallback_prefix(cat);
                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                    let idx_num = target_vec.len();
                    let label = resolve_item_label(&w, sub_opt, prefix, idx_num);
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: leaves.clone(),
                    });
                }
            }
        }
        if gnodes.is_empty() {
            continue;
        }
        salon_roots += 1;
        let gender = classify_salon(&gnodes);

        for &(cat_node, node_ptr) in &gnodes {
            let cat = match cat_node {
                NODE_HAIRSTYLE | NODE_CREATIVE_STYLES => GroomCategory::Hairstyle,
                NODE_HAIR_COLOR => GroomCategory::HairColor,
                NODE_MAKEUP => GroomCategory::MakeupPreset,
                NODE_MANICURE => GroomCategory::Fingernails,
                NODE_FACIAL_HAIR | NODE_SHAVES => GroomCategory::FacialHair,
                NODE_FACIAL_HAIR_COLOR => GroomCategory::FacialHairColor,
                _ => continue,
            };
            let targets: &[bool] = match cat {
                GroomCategory::MakeupPreset => &[false, true],
                GroomCategory::Fingernails => &[false],
                GroomCategory::FacialHair | GroomCategory::FacialHairColor => &[true],
                GroomCategory::Hairstyle | GroomCategory::HairColor => match gender {
                    SalonGender::Female => &[false],
                    SalonGender::Male => &[true],
                    SalonGender::Unisex => &[false, true],
                },
                _ => continue,
            };

            let mut refs = Vec::new();
            collect_refs(node_ptr, 0, 0, &mut refs);
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    if cat_node == NODE_FACIAL_HAIR && facial_dropped.len() < 16 {
                        facial_dropped.push(format!("unresolved:{:#x}:{:#x}", w[0], w[1]));
                    }
                    continue;
                };
                if cat_node == NODE_FACIAL_HAIR {
                    for &(_, _, sl) in &leaves {
                        if !facial_slots.contains(&sl) {
                            facial_slots.push(sl);
                        }
                    }
                }
                let slot_ok = match cat {
                    GroomCategory::Hairstyle => leaves.iter().any(|&(_, _, sl)| sl == SLOT_HAIR),
                    GroomCategory::HairColor => {
                        leaves.iter().any(|&(_, _, sl)| sl == SLOT_HAIRCOLOR)
                    }
                    GroomCategory::MakeupPreset => !leaves.is_empty(),
                    GroomCategory::Fingernails => {
                        leaves.iter().any(|&(_, _, sl)| sl == SLOT_FINGERNAILS)
                    }
                    GroomCategory::FacialHair if cat_node == NODE_FACIAL_HAIR => {
                        !leaves.is_empty()
                            && !leaves
                                .iter()
                                .any(|&(_, _, sl)| sl == SLOT_HAIR || sl == SLOT_HAIRCOLOR)
                    }
                    GroomCategory::FacialHair => leaves.iter().any(|&(_, _, sl)| sl == SLOT_BEARD),
                    GroomCategory::FacialHairColor => !leaves.is_empty(),
                    _ => false,
                };
                if !slot_ok {
                    if cat_node == NODE_FACIAL_HAIR && facial_dropped.len() < 16 {
                        let sls: Vec<String> = leaves.iter().map(|&(_, _, sl)| format!("{sl:#x}")).collect();
                        facial_dropped.push(format!("slot:{item:#x}[{}]", sls.join(",")));
                    }
                    continue;
                }
                if leaves.iter().any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items)) {
                    if cat_node == NODE_FACIAL_HAIR && facial_dropped.len() < 16 {
                        facial_dropped.push(format!("excl:{item:#x}"));
                    }
                    continue;
                }

                let sub_label = if sub_h != 0 {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() {
                    None
                } else {
                    Some(sub_label.as_str())
                };

                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let opt_leaves = if is_m && cat == GroomCategory::MakeupPreset {
                        // Filter out any female-only 3D mesh leaves (e.g. female-rigged lashes/brows)
                        // while keeping all 2D face-overlay makeup & color leaves for Jason.
                        let filtered: Vec<(u32, u32, u32)> = leaves
                            .iter()
                            .copied()
                            .filter(|&(it, _, _)| {
                                let (hf, hm) = item_def_rig_flags(it);
                                !(hf && !hm && item_def_drawable_guid(it) != 0)
                            })
                            .collect();
                        if filtered.is_empty() {
                            continue;
                        }
                        filtered
                    } else {
                        leaves.clone()
                    };
                    let target_vec = if is_m {
                        mal.list_mut(cat)
                    } else {
                        fem.list_mut(cat)
                    };
                    let prefix = match cat {
                        GroomCategory::Hairstyle => "Style",
                        GroomCategory::HairColor => "Color",
                        GroomCategory::MakeupPreset => "Makeup",
                        GroomCategory::Fingernails => "Manicure",
                        GroomCategory::FacialHair => "Beard",
                        GroomCategory::FacialHairColor => "Tone",
                        _ => "Option",
                    };
                    let idx_num = target_vec.len() + 1;
                    let label = resolve_item_label(&w, sub_opt, prefix, idx_num);
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: opt_leaves,
                    });
                }
            }
        }
    }

    let had_parlor_tattoos = TATTOO_CATEGORIES
        .iter()
        .any(|&c| fem.list(c).len() > 1 || mal.list(c).len() > 1);
    // Now enrich with every live gender-isolated independent makeup, lip, brow, lash, nail,
    // toenail, verified extra earrings/piercings & Jason body-hair from the Xbox title's Swiss table!
    populate_from_item_store(
        &mut fem,
        &mut mal,
        &mut seen,
        &mut tattoo_zone_slots,
        &mut tattoo_zone_items,
        had_parlor_tattoos,
    );

    st.cached_sig = sig;
    st.had_text_ctx = has_txt;
    st.female = fem;
    st.male = mal;
    st.tattoo_zone_slots = tattoo_zone_slots;
    st.tattoo_zone_items = tattoo_zone_items;
    if !facial_slots.is_empty() || !facial_dropped.is_empty() {
        let sl_dbg: Vec<String> = facial_slots.iter().map(|s| format!("{s:#010x}")).collect();
        tracing::info!(
            "vi_body [hair_makeup]: NODE_FACIAL_HAIR slots=[{}] dropped=[{}]",
            sl_dbg.join(", "),
            facial_dropped.join(", ")
        );
    }
    tracing::info!(
        "vi_body [hair_makeup]: {salon_roots} salon + {tattoo_roots} parlor + {clothing_roots} clothing roots + ItemStore -> F(skin={}, hair={}, col={}, mkp={}, shadow={}, liner={}, face={}, blush={}, lips={}, gloss={}, lipliner={}, brows={}, bcol={}, lashes={}, lcol={}, nails={}, toes={}, ear={}, prc={}/{}/{}/{}/{}/{}, grills={}, tat=H{}/LA{}/RA{}/Hn{}/Ch{}/Bk{}/LL{}/RL{}) M(skin={}, hair={}, col={}, facial={}, fcol={}, mkp={}, shadow={}, liner={}, face={}, blush={}, lips={}, gloss={}, lipliner={}, brows={}, bcol={}, lashes={}, lcol={}, nails={}, toes={}, ear={}, prc={}/{}/{}/{}/{}, grills={}, bh={}/{}/{}, tat=H{}/LA{}/RA{}/Hn{}/Ch{}/Bk{}/LL{}/RL{})",
        st.female.list(GroomCategory::SkinTone).len(),
        st.female.list(GroomCategory::Hairstyle).len(),
        st.female.list(GroomCategory::HairColor).len(),
        st.female.list(GroomCategory::MakeupPreset).len(),
        st.female.list(GroomCategory::Eyeshadow).len(),
        st.female.list(GroomCategory::Eyeliner).len(),
        st.female.list(GroomCategory::FaceMakeup).len(),
        st.female.list(GroomCategory::Blush).len(),
        st.female.list(GroomCategory::Lips).len(),
        st.female.list(GroomCategory::LipGloss).len(),
        st.female.list(GroomCategory::LipLiner).len(),
        st.female.list(GroomCategory::Eyebrows).len(),
        st.female.list(GroomCategory::EyebrowColor).len(),
        st.female.list(GroomCategory::Eyelashes).len(),
        st.female.list(GroomCategory::EyelashColor).len(),
        st.female.list(GroomCategory::Fingernails).len(),
        st.female.list(GroomCategory::Toenails).len(),
        st.female.list(GroomCategory::Earrings).len(),
        st.female.list(GroomCategory::PiercingsNose).len(),
        st.female.list(GroomCategory::PiercingsLip).len(),
        st.female.list(GroomCategory::PiercingsBrowL).len(),
        st.female.list(GroomCategory::PiercingsBrowR).len(),
        st.female.list(GroomCategory::PiercingsUpperEarL).len(),
        st.female.list(GroomCategory::PiercingsUpperEarR).len(),
        st.female.list(GroomCategory::TeethGrills).len(),
        st.female.list(GroomCategory::TattooHead).len(),
        st.female.list(GroomCategory::TattooLeftArm).len(),
        st.female.list(GroomCategory::TattooRightArm).len(),
        st.female.list(GroomCategory::TattooHands).len(),
        st.female.list(GroomCategory::TattooChest).len(),
        st.female.list(GroomCategory::TattooBack).len(),
        st.female.list(GroomCategory::TattooLeftLeg).len(),
        st.female.list(GroomCategory::TattooRightLeg).len(),
        st.male.list(GroomCategory::SkinTone).len(),
        st.male.list(GroomCategory::Hairstyle).len(),
        st.male.list(GroomCategory::HairColor).len(),
        st.male.list(GroomCategory::FacialHair).len(),
        st.male.list(GroomCategory::FacialHairColor).len(),
        st.male.list(GroomCategory::MakeupPreset).len(),
        st.male.list(GroomCategory::Eyeshadow).len(),
        st.male.list(GroomCategory::Eyeliner).len(),
        st.male.list(GroomCategory::FaceMakeup).len(),
        st.male.list(GroomCategory::Blush).len(),
        st.male.list(GroomCategory::Lips).len(),
        st.male.list(GroomCategory::LipGloss).len(),
        st.male.list(GroomCategory::LipLiner).len(),
        st.male.list(GroomCategory::Eyebrows).len(),
        st.male.list(GroomCategory::EyebrowColor).len(),
        st.male.list(GroomCategory::Eyelashes).len(),
        st.male.list(GroomCategory::EyelashColor).len(),
        st.male.list(GroomCategory::Fingernails).len(),
        st.male.list(GroomCategory::Toenails).len(),
        st.male.list(GroomCategory::Earrings).len(),
        st.male.list(GroomCategory::PiercingsNose).len(),
        st.male.list(GroomCategory::PiercingsLip).len(),
        st.male.list(GroomCategory::PiercingsBrowL).len(),
        st.male.list(GroomCategory::PiercingsBrowR).len(),
        st.male.list(GroomCategory::PiercingsUpperEarR).len(),
        st.male.list(GroomCategory::TeethGrills).len(),
        st.male.list(GroomCategory::ChestHair).len(),
        st.male.list(GroomCategory::LegHair).len(),
        st.male.list(GroomCategory::FullBodyHair).len(),
        st.male.list(GroomCategory::TattooHead).len(),
        st.male.list(GroomCategory::TattooLeftArm).len(),
        st.male.list(GroomCategory::TattooRightArm).len(),
        st.male.list(GroomCategory::TattooHands).len(),
        st.male.list(GroomCategory::TattooChest).len(),
        st.male.list(GroomCategory::TattooBack).len(),
        st.male.list(GroomCategory::TattooLeftLeg).len(),
        st.male.list(GroomCategory::TattooRightLeg).len(),
    );
}

fn base_options<'a>(st: &'a HairMakeupState, cat: GroomCategory) -> &'a [StyleOption] {
    if st.active_is_male {
        st.male.list(cat)
    } else {
        st.female.list(cat)
    }
}

fn prepend_opt(st: &HairMakeupState, cat: GroomCategory) -> Option<&StyleOption> {
    st.prepends.get(&cat)
}

fn total_options(st: &HairMakeupState, cat: GroomCategory) -> usize {
    base_options(st, cat).len() + usize::from(prepend_opt(st, cat).is_some())
}

fn get_option(st: &HairMakeupState, cat: GroomCategory, idx: usize) -> Option<&StyleOption> {
    if let Some(pre) = prepend_opt(st, cat) {
        if idx == 0 {
            return Some(pre);
        }
        base_options(st, cat).get(idx - 1)
    } else {
        base_options(st, cat).get(idx)
    }
}

fn idx_val(st: &HairMakeupState, cat: GroomCategory) -> usize {
    st.indices.get(&cat).copied().unwrap_or(0)
}

fn set_idx(st: &mut HairMakeupState, cat: GroomCategory, val: usize) {
    st.indices.insert(cat, val);
}

fn sync_single_slot(st: &mut HairMakeupState, cat: GroomCategory, worn: &[WornPiece], slots: &[u32], prepend_if_missing: bool) {
    if let Some(p) = worn.iter().find(|p| slots.contains(&p.slot)) {
        let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
        let opts = base_options(st, cat);
        // Prefer exact `(item, variant)` match (important for LipGloss with 5 variants per item!),
        // falling back to item match.
        let pos = opts
            .iter()
            .position(|o| {
                (o.item == p.item && o.variant == p_var)
                    || o.leaf_pieces.iter().any(|&(it, v, _)| it == p.item && v == p_var)
            })
            .or_else(|| {
                opts.iter().position(|o| {
                    o.item == p.item || o.leaf_pieces.iter().any(|&(it, _, _)| it == p.item)
                })
            });
        if let Some(idx) = pos {
            set_idx(st, cat, idx);
        } else if prepend_if_missing {
            let lbl = wardrobe_studio::lookup_game_text(p.item)
                .map(|s| sanitize_scaleform_label(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Current".to_string());
            st.prepends.insert(
                cat,
                StyleOption {
                    label: lbl,
                    item: p.item,
                    variant: p_var,
                    leaf_pieces: vec![(p.item, p_var, p.slot)],
                },
            );
            set_idx(st, cat, 0);
        } else {
            set_idx(st, cat, 0);
        }
    } else {
        set_idx(st, cat, 0);
    }
}

fn sync_tattoo_zone(st: &mut HairMakeupState, cat: GroomCategory, worn: &[WornPiece]) {
    let opts = base_options(st, cat);
    let mut matched = None;
    for p in worn {
        if p.item == 0 {
            continue;
        }
        let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
        if let Some(pos) = opts.iter().position(|o| {
            o.item != 0
                && ((o.item == p.item && o.variant == p_var)
                    || o.leaf_pieces.iter().any(|&(it, v, _)| it == p.item && v == p_var))
        }) {
            matched = Some(pos);
            break;
        }
        if let Some(pos) = opts.iter().position(|o| {
            o.item != 0
                && (o.item == p.item || o.leaf_pieces.iter().any(|&(it, _, _)| it == p.item))
        }) {
            matched = Some(pos);
            break;
        }
    }
    set_idx(st, cat, matched.unwrap_or(0));
}

fn sync_all_from_worn(st: &mut HairMakeupState, worn: &[WornPiece], allow_prepends: bool) {
    if allow_prepends {
        st.prepends.clear();
    }
    sync_single_slot(st, GroomCategory::Hairstyle, worn, &[SLOT_HAIR], allow_prepends);
    sync_single_slot(st, GroomCategory::HairColor, worn, &[SLOT_HAIRCOLOR], allow_prepends);
    sync_single_slot(st, GroomCategory::Eyeshadow, worn, &[SLOT_MAKEUP_EYESHADOW], false);
    sync_single_slot(st, GroomCategory::Eyeliner, worn, &[SLOT_MAKEUP_EYELINER], false);
    sync_single_slot(st, GroomCategory::FaceMakeup, worn, &[SLOT_MAKEUP_FACEFULL], false);
    sync_single_slot(st, GroomCategory::Blush, worn, &[SLOT_MAKEUP_BLUSH], false);
    sync_single_slot(st, GroomCategory::Lips, worn, &[SLOT_MAKEUP_LIPSTICK], false);
    sync_single_slot(st, GroomCategory::LipGloss, worn, &[SLOT_MAKEUP_LIP_FINISH], false);
    sync_single_slot(st, GroomCategory::LipLiner, worn, &[SLOT_MAKEUP_LIP_LINER], false);
    sync_single_slot(st, GroomCategory::Eyebrows, worn, &[SLOT_MAKEUP_BROWS, SLOT_BROWS], false);
    sync_single_slot(st, GroomCategory::EyebrowColor, worn, &[SLOT_BROWS_COLOR], false);
    sync_single_slot(st, GroomCategory::Eyelashes, worn, &[SLOT_MAKEUP_LASHES, SLOT_LASHES], false);
    sync_single_slot(
        st,
        GroomCategory::EyelashColor,
        worn,
        &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR],
        false,
    );
    sync_single_slot(st, GroomCategory::Fingernails, worn, &[SLOT_FINGERNAILS], false);
    sync_single_slot(st, GroomCategory::Toenails, worn, &[SLOT_TOENAILS], false);
    sync_single_slot(st, GroomCategory::FacialHair, worn, &[SLOT_BEARD], allow_prepends);
    sync_single_slot(
        st,
        GroomCategory::FacialHairColor,
        worn,
        &[SLOT_BEARDCOLOR, SLOT_HAIRCOLOR],
        false,
    );
    sync_single_slot(
        st,
        GroomCategory::Earrings,
        worn,
        &[SLOT_PIERCING_COMBO, SLOT_PIERCING_EARLOBES],
        false,
    );
    sync_single_slot(st, GroomCategory::PiercingsUpperEarL, worn, &[SLOT_PIERCING_UPPER_EAR_L], false);
    sync_single_slot(st, GroomCategory::PiercingsUpperEarR, worn, &[SLOT_PIERCING_UPPER_EAR_R], false);
    sync_single_slot(st, GroomCategory::PiercingsNose, worn, &[SLOT_PIERCING_NOSE], false);
    sync_single_slot(st, GroomCategory::PiercingsLip, worn, &[SLOT_PIERCING_LIP], false);
    sync_single_slot(st, GroomCategory::PiercingsBrowL, worn, &[SLOT_PIERCING_BROW_L], false);
    sync_single_slot(st, GroomCategory::PiercingsBrowR, worn, &[SLOT_PIERCING_BROW_R], false);
    sync_single_slot(st, GroomCategory::TeethGrills, worn, &[SLOT_TEETH_GRILLS], false);
    sync_single_slot(st, GroomCategory::SkinTone, worn, &[SLOT_SKINTONE], false);
    if st.active_is_male {
        if body_details::desired_details(CharacterSlot::Jason).chest_hair_removed {
            // Chest hair is hidden via `GetHairCutMask` even if `ITEM_MR1_CHEST_HAIR_STOCK` is
            // worn underneath to supply independent Arm Hair — always display `"None"` here.
            st.prepends.remove(&GroomCategory::ChestHair);
            set_idx(st, GroomCategory::ChestHair, 0);
        } else {
            sync_single_slot(st, GroomCategory::ChestHair, worn, &[SLOT_CHEST_HAIR], allow_prepends);
        }
        sync_single_slot(st, GroomCategory::LegHair, worn, &[SLOT_LEG_HAIR], allow_prepends);
        sync_single_slot(st, GroomCategory::FullBodyHair, worn, &[SLOT_FULL_BODY_HAIR], allow_prepends);
    }
    for &tcat in TATTOO_CATEGORIES {
        sync_tattoo_zone(st, tcat, worn);
    }

    // Match full Makeup Preset (Female)
    let worn_makeup: Vec<(u32, u32, u32)> = worn
        .iter()
        .filter(|p| MAKEUP_PRESET_SLOTS.contains(&p.slot))
        .map(|p| (p.item, if p.variant != 0 { p.variant } else { BASE_VARIANT }, p.slot))
        .collect();
    if worn_makeup.is_empty() {
        set_idx(st, GroomCategory::MakeupPreset, 0);
    } else if let Some(pos) = base_options(st, GroomCategory::MakeupPreset).iter().position(|o| {
        o.item != 0
            && !o.leaf_pieces.is_empty()
            && worn_makeup
                .iter()
                .all(|&(it, _, _)| o.leaf_pieces.iter().any(|&(oi, _, _)| oi == it))
    }) {
        set_idx(st, GroomCategory::MakeupPreset, pos);
    } else if allow_prepends {
        st.prepends.insert(
            GroomCategory::MakeupPreset,
            StyleOption {
                label: "Custom".to_string(),
                item: worn_makeup[0].0,
                variant: worn_makeup[0].1,
                leaf_pieces: worn_makeup,
            },
        );
        set_idx(st, GroomCategory::MakeupPreset, 0);
    } else {
        set_idx(st, GroomCategory::MakeupPreset, 0);
    }
}

/// Called when the player enters the native Wardrobe `"Body Studio"` tab.
pub fn on_enter_body_tab(slot: CharacterSlot) {
    let read_ped = if wardrobe_studio::in_wardrobe() {
        wardrobe_naked::wardrobe_preview_ped().or_else(rva::local_player_ped)
    } else {
        rva::local_player_ped()
    };
    let mut worn = read_ped
        .map(wardrobe_naked::worn_pieces)
        .unwrap_or_default();

    // If the Wardrobe grooming guard is active for this session, overlay protected pieces,
    // piercings/earrings, and tattoos so tabbing back into Body Studio right after a native
    // clothing wipe still displays the player's real customizations instead of reverted stock.
    if let Ok(g) = WARDROBE_GROOM_GUARD.lock() {
        if let Some(guard) = g.as_ref().filter(|guard| guard.slot == slot) {
            for (&sl, &(item, variant)) in guard.pieces.iter().chain(guard.piercings.iter()) {
                worn.retain(|p| p.slot != sl);
                if item != 0 {
                    worn.push(WornPiece { item, variant, slot: sl });
                }
            }
            for &rem in &guard.removed_items {
                worn.retain(|p| p.item != rem);
            }
            for (&item, &(variant, sl)) in &guard.added_items {
                if item != 0 && !worn.iter().any(|p| p.item == item) {
                    worn.push(WornPiece { item, variant, slot: sl });
                }
            }
        }
    }

    with_state(|st| {
        ensure_catalog_loaded(st);
        st.active_is_male = slot.is_male();
        st.initial_worn = worn.clone();
        st.last_applied.clear();
        st.pending.clear();
        st.retries = 0;
        for &cat in ALL_CATEGORIES {
            st.indices.insert(cat, 0);
        }
        sync_all_from_worn(st, &worn, true);
    });
}

pub fn format_label(cat: GroomCategory) -> String {
    let prefix = match cat {
        GroomCategory::Hairstyle => "Hairstyle",
        GroomCategory::HairColor => "Hair Color",
        GroomCategory::SkinTone => "Skin Tone",
        GroomCategory::MakeupPreset => "Makeup Preset",
        GroomCategory::Eyeshadow => "Eyeshadow",
        GroomCategory::Eyeliner => "Eyeliner",
        GroomCategory::FaceMakeup => "Face Makeup",
        GroomCategory::Blush => "Blush",
        GroomCategory::Lips => "Lips",
        GroomCategory::LipGloss => "Lip Gloss",
        GroomCategory::LipLiner => "Lip Liner",
        GroomCategory::Eyebrows => "Eyebrows",
        GroomCategory::EyebrowColor => "Eyebrow Color",
        GroomCategory::Eyelashes => "Eyelashes",
        GroomCategory::EyelashColor => "Eyelash Color",
        GroomCategory::Fingernails => "Fingernails",
        GroomCategory::Toenails => "Toenails",
        GroomCategory::FacialHair => "Facial Hair",
        GroomCategory::FacialHairColor => "Facial Hair Color",
        GroomCategory::Earrings => "Earrings",
        GroomCategory::PiercingsUpperEarL => "Upper Ear (Left)",
        GroomCategory::PiercingsUpperEarR => "Upper Ear (Right)",
        GroomCategory::PiercingsNose => "Nose Piercing",
        GroomCategory::PiercingsLip => "Lip Piercing",
        GroomCategory::PiercingsBrowL => "Eyebrow Piercing (L)",
        GroomCategory::PiercingsBrowR => "Eyebrow Piercing (R)",
        GroomCategory::TeethGrills => "Teeth / Grills",
        GroomCategory::ChestHair => "Chest Hair",
        GroomCategory::LegHair => "Leg Hair",
        GroomCategory::FullBodyHair => "Full Body Hair",
        GroomCategory::TattooHead => "Head / Neck Tattoo",
        GroomCategory::TattooLeftArm => "Left Arm Tattoo",
        GroomCategory::TattooRightArm => "Right Arm Tattoo",
        GroomCategory::TattooHands => "Hand / Finger Tattoo",
        GroomCategory::TattooChest => "Chest / Stomach Tattoo",
        GroomCategory::TattooBack => "Back Tattoo",
        GroomCategory::TattooLeftLeg => "Left Leg Tattoo",
        GroomCategory::TattooRightLeg => "Right Leg Tattoo",
    };
    with_state(|st| {
        let count = total_options(st, cat);
        if count == 0 {
            return format!("{prefix}: Loading...");
        }
        let idx = idx_val(st, cat).min(count - 1);
        let name = get_option(st, cat, idx)
            .map(|o| o.label.as_str())
            .unwrap_or("Default");
        format!("{prefix}: {name} ({}/{count})", idx + 1)
    })
}

pub fn step(cat: GroomCategory, dir: f32, now_ms: u64) {
    let picked_skin = with_state(|st| {
        ensure_catalog_loaded(st);
        let count = total_options(st, cat);
        if count <= 1 {
            return None;
        }
        let delta = if dir >= 0.0 { 1isize } else { -1isize };
        let cur = idx_val(st, cat) as isize;
        let next = (cur + delta).rem_euclid(count as isize) as usize;
        set_idx(st, cat, next);
        st.enqueue(PendingGroomApply::SetOption {
            cat,
            run_after_ms: now_ms.saturating_add(75),
        });
        if cat == GroomCategory::SkinTone {
            let opt = get_option(st, cat, next);
            Some((
                opt.map(|o| o.item).unwrap_or(0),
                opt.map(|o| o.variant).unwrap_or(BASE_VARIANT),
            ))
        } else {
            None
        }
    });
    if let Some((item, var)) = picked_skin {
        LAST_SKINTONE_STEP_MS.store(now_ms, Ordering::Release);
        if let Some(slot) = rva::local_player_ped().and_then(rva::identify_ped) {
            if crate::char_mix::is_face_mixed(slot) {
                if item == 0 {
                    crate::char_mix::clear_manual_skin_override(slot);
                    clear_live_skin_tone_override(slot);
                    sync_user_skin_tone_for_slot(
                        slot,
                        crate::char_mix::active_face_skin_tone_piece(slot),
                    );
                } else {
                    crate::char_mix::mark_manual_skin_override_item(slot, item);
                    record_live_skin_tone(slot, item, var);
                    sync_user_skin_tone_for_slot(slot, Some((item, var)));
                }
            } else {
                record_live_skin_tone(slot, item, var);
                sync_user_skin_tone_for_slot(slot, (item != 0).then_some((item, var)));
            }
        }
    }
    if cat == GroomCategory::Hairstyle {
        if let Some(slot) = rva::local_player_ped().and_then(rva::identify_ped) {
            crate::char_mix::clear_character_hair_selection(slot);
        }
    }
}

/// Clears every native makeup layer on the active character (both Lucia & Jason), resetting
/// `MakeupPreset` and all individual makeup sliders to `"None"` while keeping natural 3D brows,
/// natural 3D lashes, and natural lash color untouched.
pub fn clear_all_makeup(now_ms: u64) {
    with_state(|st| {
        ensure_catalog_loaded(st);
        for cat in [
            GroomCategory::MakeupPreset,
            GroomCategory::Eyeshadow,
            GroomCategory::Eyeliner,
            GroomCategory::FaceMakeup,
            GroomCategory::Blush,
            GroomCategory::Lips,
            GroomCategory::LipGloss,
            GroomCategory::LipLiner,
        ] {
            st.prepends.remove(&cat);
            set_idx(st, cat, 0);
        }
        st.enqueue(PendingGroomApply::SetOption {
            cat: GroomCategory::MakeupPreset,
            run_after_ms: now_ms,
        });
    });
}

/// Removes Jason's beard / facial hair completely by selecting `"Clean Shaven"` (`item == 0`) and
/// clearing `SLOT_BEARD`, `SLOT_BEARDCOLOR`, and any secondary `NODE_FACIAL_HAIR` leaf slots.
pub fn clear_facial_hair(now_ms: u64) {
    with_state(|st| {
        ensure_catalog_loaded(st);
        st.prepends.remove(&GroomCategory::FacialHair);
        set_idx(st, GroomCategory::FacialHair, 0);
        st.enqueue(PendingGroomApply::SetOption {
            cat: GroomCategory::FacialHair,
            run_after_ms: now_ms,
        });
    });
}

/// Removes all male 3D strand body-hair slots (`SLOT_CHEST_HAIR` [which includes Jason's stock arm
/// hair `0xb2024167`], `SLOT_CHEST_HAIR_COLOR`, `SLOT_LEG_HAIR`, `SLOT_LEG_HAIR_COLOR`, and
/// `SLOT_FULL_BODY_HAIR`), resetting all three Body Studio rows to `"None"`.
pub fn clear_all_body_hair(now_ms: u64) {
    with_state(|st| {
        ensure_catalog_loaded(st);
        for cat in [
            GroomCategory::ChestHair,
            GroomCategory::LegHair,
            GroomCategory::FullBodyHair,
        ] {
            st.prepends.remove(&cat);
            set_idx(st, cat, 0);
        }
        // Delay slightly so `lib.rs`'s immediate atomic `sync_body_details_on_ped` batch (which
        // removes pubic, armpit, chest/arm, leg, and full-body hair together in one request) runs
        // first without back-to-back composer overlap; acts as a safety pass if anything remains.
        st.enqueue(PendingGroomApply::ClearAllBodyHair {
            run_after_ms: now_ms.saturating_add(250),
        });
    });
}

pub fn reset_category(cat: GroomCategory, now_ms: u64) {
    match cat {
        GroomCategory::SkinTone => {
            if let Some(slot) = rva::local_player_ped().and_then(rva::identify_ped) {
                if crate::char_mix::is_face_mixed(slot) {
                    crate::char_mix::clear_manual_skin_override(slot);
                    let target = crate::char_mix::active_face_skin_tone_piece(slot)
                        .map(|(it, _)| it)
                        .unwrap_or(0);
                    select_skin_tone_item(target, now_ms);
                    clear_live_skin_tone_override(slot);
                    return;
                }
            }
            select_skin_tone_item(0, now_ms);
            return;
        }
        GroomCategory::MakeupPreset => {
            clear_all_makeup(now_ms);
            return;
        }
        GroomCategory::FacialHair => {
            clear_facial_hair(now_ms);
            return;
        }
        GroomCategory::Eyeshadow
        | GroomCategory::Eyeliner
        | GroomCategory::FaceMakeup
        | GroomCategory::Blush
        | GroomCategory::Lips
        | GroomCategory::LipGloss
        | GroomCategory::LipLiner
        | GroomCategory::EyelashColor
        | GroomCategory::ChestHair
        | GroomCategory::LegHair
        | GroomCategory::FullBodyHair => {
            with_state(|st| {
                ensure_catalog_loaded(st);
                st.prepends.remove(&cat);
                set_idx(st, cat, 0);
                st.enqueue(PendingGroomApply::SetOption {
                    cat,
                    run_after_ms: now_ms,
                });
            });
            return;
        }
        _ => {}
    }
    with_state(|st| {
        st.enqueue(PendingGroomApply::RestoreCategory {
            cat,
            run_after_ms: now_ms,
        });
    });
}

/// Selects a specific native `SLOT_SKINTONE` (`0x2B7F_9BC8`) item hash (or `0` for `"Default"`)
/// so changing `Ethnicity / Race` automatically applies a natural matching whole-body skin tone
/// while keeping the `Skin Tone` row in sync and freely adjustable afterward.
pub fn select_skin_tone_item(item_hash: u32, now_ms: u64) {
    let picked = with_state(|st| {
        ensure_catalog_loaded(st);
        let opts = base_options(st, GroomCategory::SkinTone);
        if opts.is_empty() {
            return None;
        }
        let target_idx = if item_hash == 0 {
            0
        } else if let Some(pos) = opts.iter().position(|o| o.item == item_hash) {
            pos
        } else {
            return None;
        };
        let picked_pair = opts
            .get(target_idx)
            .map(|o| (o.item, o.variant))
            .unwrap_or((0, BASE_VARIANT));
        set_idx(st, GroomCategory::SkinTone, target_idx);
        st.enqueue(PendingGroomApply::SetOption {
            cat: GroomCategory::SkinTone,
            run_after_ms: now_ms.saturating_add(50),
        });
        Some(picked_pair)
    });
    if let Some((item, var)) = picked {
        LAST_SKINTONE_STEP_MS.store(now_ms, Ordering::Release);
        if let Some(slot) = rva::local_player_ped().and_then(rva::identify_ped) {
            record_live_skin_tone(slot, item, var);
            sync_user_skin_tone_for_slot(slot, (item != 0).then_some((item, var)));
        }
    }
}

/// Each independent category clears ONLY its own single slot(s), so Eyeshadow, Eyeliner,
/// FaceMakeup, Blush, Lips, LipGloss, LipLiner, Eyebrows, Eyelashes, Fingernails, and Toenails
/// can be mixed and matched freely without ever clobbering one another!
fn target_slots_for_category(cat: GroomCategory) -> &'static [u32] {
    match cat {
        GroomCategory::Hairstyle => &[SLOT_HAIR],
        GroomCategory::HairColor => &[SLOT_HAIRCOLOR],
        GroomCategory::SkinTone => &[SLOT_SKINTONE],
        GroomCategory::MakeupPreset => MAKEUP_PRESET_SLOTS,
        GroomCategory::Eyeshadow => &[SLOT_MAKEUP_EYESHADOW],
        GroomCategory::Eyeliner => &[SLOT_MAKEUP_EYELINER],
        GroomCategory::FaceMakeup => &[SLOT_MAKEUP_FACEFULL],
        GroomCategory::Blush => &[SLOT_MAKEUP_BLUSH],
        GroomCategory::Lips => &[SLOT_MAKEUP_LIPSTICK],
        GroomCategory::LipGloss => &[SLOT_MAKEUP_LIP_FINISH],
        GroomCategory::LipLiner => &[SLOT_MAKEUP_LIP_LINER],
        GroomCategory::Eyebrows => &[SLOT_MAKEUP_BROWS, SLOT_BROWS],
        GroomCategory::EyebrowColor => &[SLOT_BROWS_COLOR],
        GroomCategory::Eyelashes => &[SLOT_MAKEUP_LASHES, SLOT_LASHES],
        GroomCategory::EyelashColor => &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR],
        GroomCategory::Fingernails => &[SLOT_FINGERNAILS],
        GroomCategory::Toenails => &[SLOT_TOENAILS],
        GroomCategory::FacialHair => &[SLOT_BEARD],
        GroomCategory::FacialHairColor => &[],
        GroomCategory::Earrings => &[SLOT_PIERCING_COMBO, SLOT_PIERCING_EARLOBES],
        GroomCategory::PiercingsUpperEarL => &[SLOT_PIERCING_UPPER_EAR_L],
        GroomCategory::PiercingsUpperEarR => &[SLOT_PIERCING_UPPER_EAR_R],
        GroomCategory::PiercingsNose => &[SLOT_PIERCING_NOSE],
        GroomCategory::PiercingsLip => &[SLOT_PIERCING_LIP],
        GroomCategory::PiercingsBrowL => &[SLOT_PIERCING_BROW_L],
        GroomCategory::PiercingsBrowR => &[SLOT_PIERCING_BROW_R],
        GroomCategory::TeethGrills => &[SLOT_TEETH_GRILLS],
        GroomCategory::ChestHair => &[SLOT_CHEST_HAIR, SLOT_CHEST_HAIR_COLOR],
        GroomCategory::LegHair => &[SLOT_LEG_HAIR, SLOT_LEG_HAIR_COLOR],
        GroomCategory::FullBodyHair => &[SLOT_FULL_BODY_HAIR],
        GroomCategory::TattooHead
        | GroomCategory::TattooLeftArm
        | GroomCategory::TattooRightArm
        | GroomCategory::TattooHands
        | GroomCategory::TattooChest
        | GroomCategory::TattooBack
        | GroomCategory::TattooLeftLeg
        | GroomCategory::TattooRightLeg => &[],
    }
}

const ALL_GROOMING_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWS_COLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHES_COLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
    SLOT_PIERCING_COMBO,
    SLOT_PIERCING_EARLOBES,
    SLOT_PIERCING_UPPER_EAR_L,
    SLOT_PIERCING_UPPER_EAR_R,
    SLOT_PIERCING_NOSE,
    SLOT_PIERCING_LIP,
    SLOT_PIERCING_BROW_L,
    SLOT_PIERCING_BROW_R,
    SLOT_TEETH_GRILLS,
    SLOT_SKINTONE,
    SLOT_CHEST_HAIR,
    SLOT_CHEST_HAIR_COLOR,
    SLOT_LEG_HAIR,
    SLOT_LEG_HAIR_COLOR,
];

const FACE_GROOMING_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_SKINTONE,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWS_COLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHES_COLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
    SLOT_PIERCING_COMBO,
    SLOT_PIERCING_EARLOBES,
    SLOT_PIERCING_UPPER_EAR_L,
    SLOT_PIERCING_UPPER_EAR_R,
    SLOT_PIERCING_NOSE,
    SLOT_PIERCING_LIP,
    SLOT_PIERCING_BROW_L,
    SLOT_PIERCING_BROW_R,
    SLOT_TEETH_GRILLS,
];

fn is_saved_grooming_slot(slot: u32, is_male: bool, tattoo_slots: &[u32]) -> bool {
    ALL_GROOMING_SLOTS.contains(&slot)
        || (is_male && slot == SLOT_FULL_BODY_HAIR)
        || tattoo_slots.contains(&slot)
}

fn is_saved_face_grooming_piece(slot: u32, item: u32, head_tattoo_items: &HashSet<u32>) -> bool {
    FACE_GROOMING_SLOTS.contains(&slot) || (item != 0 && head_tattoo_items.contains(&item))
}

fn head_tattoo_items() -> HashSet<u32> {
    with_state(|st| {
        st.tattoo_zone_items
            .get(&GroomCategory::TattooHead)
            .cloned()
            .unwrap_or_default()
    })
}

fn all_dynamic_tattoo_slots() -> Vec<u32> {
    with_state(|st| {
        let mut v = Vec::new();
        for slots in st.tattoo_zone_slots.values() {
            for &sl in slots {
                if !v.contains(&sl) {
                    v.push(sl);
                }
            }
        }
        v
    })
}

fn parse_hex_u32(s: &str) -> Option<u32> {
    let t = s.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(hex, 16).ok()
}

/// Captures the active protagonist's currently worn grooming pieces (hair, hair color, makeup,
/// lips, brows, lashes, nails, piercings, grills, tattoos, facial & male body hair) for storage
/// inside a custom `BodyPreset`.
#[allow(dead_code)]
pub fn capture_current_grooming() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let ped = if wardrobe_studio::in_wardrobe() {
        wardrobe_naked::wardrobe_preview_ped().or_else(rva::local_player_ped)
    } else {
        rva::local_player_ped()
    };
    let Some(ped) = ped else {
        return out;
    };
    let is_male = rva::identify_ped(ped).map(|s| s.is_male()).unwrap_or(false);
    let tat_slots = all_dynamic_tattoo_slots();
    let worn = wardrobe_naked::worn_pieces(ped);
    for p in worn {
        if is_saved_grooming_slot(p.slot, is_male, &tat_slots) && p.item != 0 {
            let var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
            out.insert(format!("{:#010x}", p.slot), format!("{:#010x}:{var:#010x}", p.item));
        }
    }
    out
}

/// Captures the active protagonist's currently worn head/face grooming pieces (hair, hair color,
/// facial hair, makeup, lips, brows, lashes, nails, earrings, face/ear piercings, teeth grills,
/// and head tattoos — intentionally excluding body tattoos & chest/leg hair) for storage inside
/// an independent `FacePreset`.
pub fn capture_current_face_grooming() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let ped = if wardrobe_studio::in_wardrobe() {
        wardrobe_naked::wardrobe_preview_ped().or_else(rva::local_player_ped)
    } else {
        rva::local_player_ped()
    };
    let Some(ped) = ped else {
        return out;
    };
    let head_tats = head_tattoo_items();
    let worn = wardrobe_naked::worn_pieces(ped);
    for p in worn {
        if is_saved_face_grooming_piece(p.slot, p.item, &head_tats) && p.item != 0 {
            let var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
            out.insert(format!("{:#010x}", p.slot), format!("{:#010x}:{var:#010x}", p.item));
        }
    }
    // If the user just stepped `Skin Tone` in Body Studio and exited/saved before the async
    // compose finished committing into `CPedVariation`, honor the live choice explicitly.
    // Otherwise, if `SLOT_SKINTONE` was transiently wiped by a native Wardrobe clothing preview
    // while `LIVE_SKIN_TONE_OVERRIDE` is unset (`u64::MAX`), preserve the already-saved Face
    // Preset skin tone so saving another face edit never silently drops it!
    if let Some(slot) = rva::identify_ped(ped) {
        let live = LIVE_SKIN_TONE_OVERRIDE[slot_idx(slot)].load(Ordering::Acquire);
        let sk_key = format!("{SLOT_SKINTONE:#010x}");
        if live == 0 {
            out.remove(&sk_key);
        } else if let Some((it, var)) = unpack_piece(live) {
            out.insert(sk_key, format!("{it:#010x}:{var:#010x}"));
        } else if !out.contains_key(&sk_key) {
            if let Some((it, var)) = state::assigned_face_skin_tone(slot) {
                out.insert(sk_key, format!("{it:#010x}:{var:#010x}"));
            }
        }
        // Also honor active Wardrobe grooming guard entries for face-grooming slots (including
        // earrings/piercings and head tattoos) so saving a Face Preset right after a native
        // clothing change never captures wiped grooming, piercings, or head tattoos.
        if let Ok(g) = WARDROBE_GROOM_GUARD.lock() {
            if let Some(guard) = g.as_ref().filter(|guard| guard.slot == slot) {
                for (&sl, &(it, vr)) in guard.pieces.iter().chain(guard.piercings.iter()) {
                    if FACE_GROOMING_SLOTS.contains(&sl) && sl != SLOT_SKINTONE {
                        let k = format!("{sl:#010x}");
                        if it == 0 {
                            out.remove(&k);
                        } else {
                            let var = if vr != 0 { vr } else { BASE_VARIANT };
                            out.insert(k, format!("{it:#010x}:{var:#010x}"));
                        }
                    }
                }
                for &rem in &guard.removed_items {
                    if head_tats.contains(&rem) {
                        out.retain(|_, v| {
                            v.split(':')
                                .next()
                                .and_then(parse_hex_u32)
                                != Some(rem)
                        });
                    }
                }
                for (&it, &(vr, sl)) in &guard.added_items {
                    if it != 0 && head_tats.contains(&it) && sl != 0 {
                        let var = if vr != 0 { vr } else { BASE_VARIANT };
                        out.insert(format!("{sl:#010x}"), format!("{it:#010x}:{var:#010x}"));
                    }
                }
            }
        }
    }
    // If the user just cleared all makeup or chose Clean Shaven and exited/saved before the async
    // compose finished committing into `CPedVariation`, strip those slots from the saved snapshot.
    let (pending_clear_makeup, pending_clear_beard, dyn_facial_slots) = with_state(|st| {
        let mut cm = false;
        let mut cb = false;
        for edit in &st.pending {
            let PendingGroomApply::SetOption { cat, .. } = *edit else { continue };
            if let Some(opt) = get_option(st, cat, idx_val(st, cat)) {
                if opt.item == 0 {
                    if cat == GroomCategory::MakeupPreset {
                        cm = true;
                    } else if cat == GroomCategory::FacialHair {
                        cb = true;
                    }
                }
            }
        }
        let mut fslots = Vec::new();
        if cb {
            fslots.push(SLOT_BEARD);
            fslots.push(SLOT_BEARDCOLOR);
            for o in st.male.list(GroomCategory::FacialHair) {
                for &(_, _, sl) in &o.leaf_pieces {
                    if !fslots.contains(&sl) {
                        fslots.push(sl);
                    }
                }
            }
        }
        (cm, cb, fslots)
    });
    if pending_clear_makeup {
        for &sl in MAKEUP_PRESET_SLOTS {
            out.remove(&format!("{sl:#010x}"));
        }
    }
    if pending_clear_beard {
        for sl in dyn_facial_slots {
            out.remove(&format!("{sl:#010x}"));
        }
    }
    out
}

/// Queues an atomic apply of a saved `FacePreset.grooming` snapshot onto both the player ped and
/// the Safehouse Wardrobe preview clone ped without stripping upper/lower body tattoos or body hair.
pub fn apply_saved_face_grooming(saved: &BTreeMap<String, String>, now_ms: u64) {
    if saved.is_empty() {
        return;
    }
    let head_tats = head_tattoo_items();
    let mut pieces = Vec::new();
    for (k, v) in saved {
        let Some(slot) = parse_hex_u32(k) else { continue };
        let mut parts = v.split(':');
        let Some(item) = parts.next().and_then(parse_hex_u32) else {
            continue;
        };
        if !is_saved_face_grooming_piece(slot, item, &head_tats) {
            continue;
        }
        let var = parts
            .next()
            .and_then(parse_hex_u32)
            .filter(|&x| x != 0)
            .unwrap_or(BASE_VARIANT);
        if item != 0 {
            pieces.push((item, var, slot));
        }
    }
    if pieces.is_empty() {
        return;
    }
    with_state(|st| {
        st.enqueue(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only: true,
            run_after_ms: now_ms,
        });
    });
}

/// Queues an atomic apply of a saved `BodyPreset.grooming` snapshot onto both the player ped and
/// the Safehouse Wardrobe preview clone ped.
#[allow(dead_code)]
pub fn apply_saved_grooming(saved: &BTreeMap<String, String>, now_ms: u64) {
    if saved.is_empty() {
        return;
    }
    let is_male = rva::local_player_ped()
        .and_then(rva::identify_ped)
        .map(|s| s.is_male())
        .unwrap_or(false);
    let tat_slots = all_dynamic_tattoo_slots();
    let mut pieces = Vec::new();
    for (k, v) in saved {
        let Some(slot) = parse_hex_u32(k) else { continue };
        if !is_saved_grooming_slot(slot, is_male, &tat_slots) {
            continue;
        }
        let mut parts = v.split(':');
        let Some(item) = parts.next().and_then(parse_hex_u32) else {
            continue;
        };
        let var = parts
            .next()
            .and_then(parse_hex_u32)
            .filter(|&x| x != 0)
            .unwrap_or(BASE_VARIANT);
        if item != 0 {
            pieces.push((item, var, slot));
        }
    }
    if pieces.is_empty() {
        return;
    }
    with_state(|st| {
        st.enqueue(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only: false,
            run_after_ms: now_ms,
        });
    });
}

/// Script-thread tick: executes queued atomic grooming changes safely under `RVA_NATIVES_LOCK`
/// on BOTH the real player ped AND the Safehouse Wardrobe preview clone ped.
pub fn tick(now_ms: u64) {
    let clear_bodyhair_due = with_state(|st| matches!(
        st.pending.front(),
        Some(PendingGroomApply::ClearAllBodyHair { run_after_ms }) if now_ms >= *run_after_ms
    ));
    if clear_bodyhair_due {
        let targets = wardrobe_naked::target_peds_for_wardrobe_edit();
        if targets.is_empty() {
            with_state(|st| {
                if wardrobe_studio::in_wardrobe() && st.retries < 15 {
                    st.retries += 1;
                    if let Some(PendingGroomApply::ClearAllBodyHair { run_after_ms }) = st.pending.front_mut() {
                        *run_after_ms = now_ms.saturating_add(100);
                    }
                } else {
                    st.pending.pop_front();
                    st.retries = 0;
                }
            });
            return;
        }
        const BODY_HAIR_SLOTS: &[u32] = &[
            SLOT_CHEST_HAIR,
            SLOT_CHEST_HAIR_COLOR,
            SLOT_LEG_HAIR,
            SLOT_LEG_HAIR_COLOR,
            SLOT_FULL_BODY_HAIR,
        ];
        let prev_ids: Vec<u32> = with_state(|st| {
            let mut v = Vec::new();
            for cat in [
                GroomCategory::ChestHair,
                GroomCategory::LegHair,
                GroomCategory::FullBodyHair,
            ] {
                if let Some((ids, _)) = st.last_applied.get(&cat) {
                    v.extend(ids.iter().copied());
                }
            }
            v
        });
        let mut applied_peds = 0usize;
        let mut total_steps = 0usize;
        let mut any_err: Option<u8> = None;
        for (ped, char_slot) in &targets {
            if !char_slot.is_male() {
                continue;
            }
            let cur = wardrobe_naked::worn_pieces(*ped);
            let mut steps = Vec::new();
            let mut removed = HashSet::new();
            for p in &cur {
                if BODY_HAIR_SLOTS.contains(&p.slot) && removed.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            for &pit in &prev_ids {
                if pit != 0 && removed.insert(pit) {
                    steps.push(Step {
                        item: pit,
                        variant: BASE_VARIANT,
                        add: false,
                    });
                }
            }
            if steps.is_empty() {
                applied_peds += 1;
                continue;
            }
            match wardrobe_naked::apply_pieces_locked(*ped, &steps) {
                Ok(()) => {
                    applied_peds += 1;
                    total_steps += steps.len();
                }
                Err(code) => any_err = Some(code),
            }
        }
        if let Some(code) = any_err {
            with_state(|st| {
                st.retries += 1;
                if st.retries >= 5 {
                    tracing::warn!("vi_body [hair_makeup]: failed ClearAllBodyHair (err={code})");
                    st.pending.pop_front();
                    st.retries = 0;
                } else if let Some(PendingGroomApply::ClearAllBodyHair { run_after_ms }) = st.pending.front_mut() {
                    *run_after_ms = now_ms.saturating_add(160);
                }
            });
        } else {
            if applied_peds > 0 {
                LAST_GROOM_APPLY_MS.store(now_ms, Ordering::Release);
            }
            if let Some(&(_, target_slot)) = targets.first() {
                update_wardrobe_guard_after_edit(target_slot, BODY_HAIR_SLOTS, &[], false);
            }
            tracing::info!(
                "vi_body [hair_makeup]: cleared all male body hair on {applied_peds}/{} ped(s) ({total_steps} steps)",
                targets.len()
            );
            with_state(|st| {
                st.sync_applied(|st| {
                    for cat in [
                        GroomCategory::ChestHair,
                        GroomCategory::LegHair,
                        GroomCategory::FullBodyHair,
                    ] {
                        st.prepends.remove(&cat);
                        set_idx(st, cat, 0);
                        st.last_applied.insert(cat, (Vec::new(), now_ms));
                    }
                });
                st.pending.pop_front();
                st.retries = 0;
            });
            wardrobe_studio::refresh_all_labels(now_ms);
        }
        return;
    }

    let snapshot_job = with_state(|st| match st.pending.front() {
        Some(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only,
            run_after_ms,
        }) if now_ms >= *run_after_ms => Some((pieces.clone(), *face_only)),
        _ => None,
    });
    if let Some((pieces, face_only)) = snapshot_job {
        let targets = wardrobe_naked::target_peds_for_wardrobe_edit();
        if targets.is_empty() {
            with_state(|st| {
                if wardrobe_studio::in_wardrobe() && st.retries < 15 {
                    st.retries += 1;
                    if let Some(PendingGroomApply::ApplySnapshot { run_after_ms, .. }) = st.pending.front_mut() {
                        *run_after_ms = now_ms.saturating_add(100);
                    }
                } else {
                    st.pending.pop_front();
                    st.retries = 0;
                }
            });
            return;
        }
        let mut applied_peds = 0usize;
        let mut any_err: Option<u8> = None;
        let head_tat_items = if face_only { head_tattoo_items() } else { HashSet::new() };
        let all_tat_slots = if face_only { Vec::new() } else { all_dynamic_tattoo_slots() };
        for (ped, slot) in &targets {
            let is_male = slot.is_male();
            let cur = wardrobe_naked::worn_pieces(*ped);
            let mut steps = Vec::new();
            let mut removed = HashSet::new();
            // Clear existing grooming pieces whose slot differs or whose item/variant differs.
            for p in &cur {
                let in_scope = if face_only {
                    is_saved_face_grooming_piece(p.slot, p.item, &head_tat_items)
                } else {
                    is_saved_grooming_slot(p.slot, is_male, &all_tat_slots)
                };
                if !in_scope {
                    continue;
                }
                let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
                let keep = pieces
                    .iter()
                    .any(|&(it, v, sl)| sl == p.slot && it == p.item && v == p_var);
                if !keep && removed.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            for &(it, var, sl) in &pieces {
                let v = resolve_valid_variant(it, var).unwrap_or(BASE_VARIANT);
                let already = cur.iter().any(|p| {
                    p.slot == sl
                        && p.item == it
                        && (if p.variant != 0 { p.variant } else { BASE_VARIANT }) == v
                });
                if !already || matches!(sl, SLOT_HAIR | SLOT_BROWS | SLOT_LASHES | SLOT_BEARD) {
                    steps.push(Step {
                        item: it,
                        variant: v,
                        add: true,
                    });
                }
            }
            // If the snapshot doesn't specify a custom Skin Tone, restore the character's genuine
            // vanilla `SLOT_SKINTONE` (if any, e.g. Mandy/Vicky's base tone) and clear the override.
            let snap_skin_item = pieces
                .iter()
                .find(|&&(_, _, sl)| sl == SLOT_SKINTONE)
                .map(|&(it, _, _)| it);
            if snap_skin_item.is_none() {
                if let Some((stock_it, stock_var)) = stock_skin_tone_piece(*slot) {
                    let v = resolve_valid_variant(stock_it, stock_var).unwrap_or(BASE_VARIANT);
                    steps.push(Step {
                        item: stock_it,
                        variant: v,
                        add: true,
                    });
                }
            }
            clear_live_skin_tone_override(*slot);
            sync_user_skin_tone_for_slot(*slot, snap_skin_item.map(|it| (it, BASE_VARIANT)));
            if steps.is_empty() {
                applied_peds += 1;
                continue;
            }
            match wardrobe_naked::apply_pieces_locked(*ped, &steps) {
                Ok(()) => applied_peds += 1,
                Err(code) => any_err = Some(code),
            }
        }
        if let Some(code) = any_err {
            with_state(|st| {
                st.retries += 1;
                if st.retries >= 5 {
                    tracing::warn!("vi_body [hair_makeup]: failed applying saved grooming snapshot (err={code})");
                    st.pending.pop_front();
                    st.retries = 0;
                } else if let Some(PendingGroomApply::ApplySnapshot { run_after_ms, .. }) = st.pending.front_mut() {
                    *run_after_ms = now_ms.saturating_add(160);
                }
            });
        } else {
            let mut merged_worn: Vec<WornPiece> = pieces
                .iter()
                .map(|&(item, variant, slot)| WornPiece { item, variant, slot })
                .collect();
            // Preserve live non-face pieces (Arm/Hand/Chest/Back/Leg tattoos & body hair) in UI sync
            // when loading a Face Preset so body tattoo sliders keep showing what's worn.
            if face_only {
                if let Some((ped, _)) = targets.first() {
                    for p in wardrobe_naked::worn_pieces(*ped) {
                        if !is_saved_face_grooming_piece(p.slot, p.item, &head_tat_items)
                            && !merged_worn.iter().any(|m| m.item == p.item && m.slot == p.slot)
                        {
                            merged_worn.push(p);
                        }
                    }
                }
            }
            if applied_peds > 0 {
                LAST_GROOM_APPLY_MS.store(now_ms, Ordering::Release);
            }
            if let Some(&(_, target_slot)) = targets.first() {
                let (known_tat_items, known_tat_slots) = known_tattoo_items_and_slots();
                let mut non_tat_pieces: Vec<(u32, u32, u32)> = Vec::new();
                let mut tat_pieces: Vec<(u32, u32, u32)> = Vec::new();
                for &(it, var, sl) in &pieces {
                    if is_tattoo_worn_piece_with(
                        it,
                        var,
                        sl,
                        &known_tat_items,
                        &known_tat_slots,
                        item_has_tattoo_tag,
                    ) {
                        tat_pieces.push((it, var, sl));
                    } else {
                        non_tat_pieces.push((it, var, sl));
                    }
                }
                let mut cleared_slots: Vec<u32> = WARDROBE_PROTECTED_SLOTS.to_vec();
                cleared_slots.extend_from_slice(PIERCING_SLOTS);
                update_wardrobe_guard_after_edit(target_slot, &cleared_slots, &non_tat_pieces, false);
                if face_only {
                    clear_wardrobe_guard_items(target_slot, &head_tat_items);
                } else {
                    clear_wardrobe_guard_items(target_slot, &known_tat_items);
                }
                if !tat_pieces.is_empty() {
                    update_wardrobe_guard_after_edit(target_slot, &[], &tat_pieces, true);
                }
            }
            with_state(|st| {
                st.sync_applied(|s| sync_all_from_worn(s, &merged_worn, false));
                st.pending.pop_front();
                st.retries = 0;
            });
            tracing::info!(
                "vi_body [hair_makeup]: applied saved grooming snapshot ({} piece(s)) on {applied_peds}/{} ped(s)",
                pieces.len(),
                targets.len()
            );
            wardrobe_studio::refresh_all_labels(now_ms);
        }
        return;
    }

    let job = with_state(|st| match st.pending.front().cloned() {
        Some(PendingGroomApply::SetOption { cat, run_after_ms }) if now_ms >= run_after_ms => {
            let opt = get_option(st, cat, idx_val(st, cat)).cloned();
            let orig_strand: Vec<WornPiece> = match cat {
                GroomCategory::Eyebrows => st
                    .initial_worn
                    .iter()
                    .copied()
                    .filter(|w| w.slot == SLOT_BROWS)
                    .collect(),
                GroomCategory::Eyelashes => st
                    .initial_worn
                    .iter()
                    .copied()
                    .filter(|w| w.slot == SLOT_LASHES)
                    .collect(),
                _ => Vec::new(),
            };
            Some((cat, opt, None, orig_strand))
        }
        Some(PendingGroomApply::RestoreCategory { cat, run_after_ms }) if now_ms >= run_after_ms => {
            let orig: Vec<WornPiece> = if is_tattoo_category(cat) {
                let zone_items = st.tattoo_zone_items.get(&cat);
                st.initial_worn
                    .iter()
                    .copied()
                    .filter(|w| zone_items.is_some_and(|set| set.contains(&w.item)))
                    .collect()
            } else {
                let slots = target_slots_for_category(cat);
                st.initial_worn
                    .iter()
                    .copied()
                    .filter(|w| slots.contains(&w.slot))
                    .collect()
            };
            Some((cat, None, Some(orig), Vec::new()))
        }
        _ => None,
    });
    let Some((cat, opt_opt, restore_opt, orig_strand)) = job else {
        return;
    };
    let targets = wardrobe_naked::target_peds_for_wardrobe_edit();
    if targets.is_empty() {
        with_state(|st| {
            if wardrobe_studio::in_wardrobe() && st.retries < 15 {
                st.retries += 1;
                if let Some(p) = st.pending.front_mut() {
                    match p {
                        PendingGroomApply::SetOption { run_after_ms, .. }
                        | PendingGroomApply::RestoreCategory { run_after_ms, .. }
                        | PendingGroomApply::ApplySnapshot { run_after_ms, .. }
                        | PendingGroomApply::ClearAllBodyHair { run_after_ms } => {
                            *run_after_ms = now_ms.saturating_add(100);
                        }
                    }
                }
            } else {
                st.pending.pop_front();
                st.retries = 0;
            }
        });
        return;
    }

    let clear_slots = target_slots_for_category(cat);
    let mut slots_to_clear: Vec<u32> = if matches!(cat, GroomCategory::Eyebrows | GroomCategory::Eyelashes) {
        // Never wipe 3D strand eyebrows (`SLOT_BROWS`) when selecting a flat brow-makeup tint
        // (`SLOT_MAKEUP_BROWS`), or vice versa — only replace the slot(s) owned by the chosen option!
        if let Some(opt) = &opt_opt {
            if opt.item != 0 && !opt.leaf_pieces.is_empty() {
                opt.leaf_pieces.iter().map(|&(_, _, sl)| sl).collect()
            } else {
                clear_slots.to_vec()
            }
        } else {
            clear_slots.to_vec()
        }
    } else {
        clear_slots.to_vec()
    };
    // For anatomical tattoo zones, clear ONLY worn items belonging to THAT specific zone's
    // catalog (never wiping other zones that share a boundary `ItemDef` slot hash!).
    let tattoo_items_to_clear: HashSet<u32> = if is_tattoo_category(cat) {
        with_state(|st| st.tattoo_zone_items.get(&cat).cloned().unwrap_or_default())
    } else {
        HashSet::new()
    };
    if cat == GroomCategory::MakeupPreset {
        with_state(|st| {
            for o in st
                .female
                .list(GroomCategory::MakeupPreset)
                .iter()
                .chain(st.male.list(GroomCategory::MakeupPreset).iter())
            {
                for &(_, _, sl) in &o.leaf_pieces {
                    if !slots_to_clear.contains(&sl) {
                        slots_to_clear.push(sl);
                    }
                }
            }
        });
    } else if cat == GroomCategory::FacialHair {
        with_state(|st| {
            for o in st.male.list(GroomCategory::FacialHair) {
                for &(_, _, sl) in &o.leaf_pieces {
                    if !slots_to_clear.contains(&sl) {
                        slots_to_clear.push(sl);
                    }
                }
            }
        });
        if opt_opt.as_ref().is_some_and(|o| o.item == 0)
            && !slots_to_clear.contains(&SLOT_BEARDCOLOR)
        {
            slots_to_clear.push(SLOT_BEARDCOLOR);
        }
    }
    if let Some(opt) = &opt_opt {
        for &(_, _, sl) in &opt.leaf_pieces {
            if !slots_to_clear.contains(&sl) {
                slots_to_clear.push(sl);
            }
        }
    }

    let prev_applied = with_state(|st| st.last_applied.get(&cat).cloned());
    let mut applied_peds = 0usize;
    let mut total_steps = 0usize;
    let mut any_err: Option<u8> = None;
    let mut prev_missing_logged = false;

    for (ped, char_slot) in &targets {
        if cat == GroomCategory::SkinTone {
            let (it, vr) = opt_opt
                .as_ref()
                .filter(|o| o.item != 0)
                .map(|o| (o.item, o.variant))
                .unwrap_or((0, 0));
            if it == 0 && crate::char_mix::is_face_mixed(*char_slot) {
                crate::char_mix::clear_manual_skin_override(*char_slot);
                clear_live_skin_tone_override(*char_slot);
                sync_user_skin_tone_for_slot(
                    *char_slot,
                    crate::char_mix::active_face_skin_tone_piece(*char_slot),
                );
            } else {
                record_live_skin_tone(*char_slot, it, vr);
                sync_user_skin_tone_for_slot(*char_slot, (it != 0).then_some((it, vr)));
            }
        }
        let cur = wardrobe_naked::worn_pieces(*ped);
        let mut steps: Vec<Step> = Vec::new();
        let mut removed_items: HashSet<u32> = HashSet::new();

        if let Some((prev_ids, prev_ms)) = &prev_applied {
            if !prev_missing_logged && now_ms.saturating_sub(*prev_ms) >= 300 {
                for &pit in prev_ids {
                    if pit != 0 && !cur.iter().any(|p| p.item == pit) {
                        tracing::warn!(
                            "vi_body [hair_makeup]: previous {cat:?} item {pit:#010x} was NOT present in CPedVariation after {}ms",
                            now_ms.saturating_sub(*prev_ms)
                        );
                        prev_missing_logged = true;
                    }
                }
            }
        }

        if let Some(opt) = &opt_opt {
            // When setting `Chest Hair = None` while `Arm Hair = On`, keep/equip Jason's stock
            // `0xB202_4167` (`chesthairfull_mr1_003`) as the arm-hair carrier so `hook_get_hair_cut_mask`
            // hides 100% of chest strands while leaving native 3D arm hair visible.
            let keep_arm_carrier = cat == GroomCategory::ChestHair
                && opt.item == 0
                && char_slot.is_male()
                && !body_details::desired_details(*char_slot).arm_hair_removed;
            let arm_carrier = body_details::ITEM_MR1_CHEST_HAIR_STOCK;
            for p in &cur {
                if keep_arm_carrier && p.slot == SLOT_CHEST_HAIR && p.item == arm_carrier {
                    continue;
                }
                if keep_arm_carrier && p.slot == SLOT_CHEST_HAIR_COLOR {
                    continue;
                }
                let matches_zone = if is_tattoo_category(cat) {
                    tattoo_items_to_clear.contains(&p.item) || slots_to_clear.contains(&p.slot)
                } else {
                    slots_to_clear.contains(&p.slot)
                };
                if matches_zone && removed_items.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            // Also remove any previous in-flight item for this category if rapid scrolling fired
            // before the prior async compose finished committing into `CPedVariation`.
            if let Some((prev_ids, _)) = &prev_applied {
                for &pit in prev_ids {
                    if keep_arm_carrier && pit == arm_carrier {
                        continue;
                    }
                    if pit != 0
                        && !opt.leaf_pieces.iter().any(|&(it, _, _)| it == pit)
                        && removed_items.insert(pit)
                    {
                        steps.push(Step {
                            item: pit,
                            variant: BASE_VARIANT,
                            add: false,
                        });
                    }
                }
            }
            if keep_arm_carrier
                && !cur.iter().any(|p| p.slot == SLOT_CHEST_HAIR && p.item == arm_carrier)
                && wardrobe_naked::item_def_exists(arm_carrier)
            {
                steps.push(Step {
                    item: arm_carrier,
                    variant: BASE_VARIANT,
                    add: true,
                });
            }
            if opt.item != 0 {
                // CRITICAL FIX: use `!opt.leaf_pieces.is_empty()` (NOT `len() > 1`) so 1-piece
                // `OutfitDef`s always submit their resolved leaf `(item, valid_variant)` instead
                // of the `OutfitDef` hash + shop tag!
                if !opt.leaf_pieces.is_empty() {
                    for &(it, var, _) in &opt.leaf_pieces {
                        let v = resolve_valid_variant(it, var).unwrap_or(BASE_VARIANT);
                        steps.push(Step {
                            item: it,
                            variant: v,
                            add: true,
                        });
                    }
                } else if let Some(v) = resolve_valid_variant(opt.item, opt.variant) {
                    steps.push(Step {
                        item: opt.item,
                        variant: v,
                        add: true,
                    });
                }
                // When changing strand-hair color categories, re-submit the currently worn parent
                // strand piece in the same atomic batch so strand-hair shaders re-evaluate the dye
                // LUT immediately!
                let companion_slot = match cat {
                    GroomCategory::HairColor => Some(SLOT_HAIR),
                    GroomCategory::EyebrowColor => Some(SLOT_BROWS),
                    GroomCategory::EyelashColor => Some(SLOT_LASHES),
                    GroomCategory::FacialHairColor => Some(SLOT_BEARD),
                    _ => None,
                };
                if let Some(c_slot) = companion_slot {
                    if let Some(piece) = cur.iter().find(|p| p.slot == c_slot) {
                        let pv = if piece.variant != 0 {
                            piece.variant
                        } else {
                            BASE_VARIANT
                        };
                        steps.push(Step {
                            item: piece.item,
                            variant: pv,
                            add: true,
                        });
                    }
                }
            } else if matches!(cat, GroomCategory::Eyebrows | GroomCategory::Eyelashes) {
                // Selecting "Default" on Eyebrows / Eyelashes restores the character's
                // original stock piece from `initial_worn` instead of leaving the slot bare!
                for p in &orig_strand {
                    let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                    steps.push(Step {
                        item: p.item,
                        variant: v,
                        add: true,
                    });
                }
            } else if cat == GroomCategory::SkinTone {
                // Selecting "Default" on Skin Tone restores the swapped character's native
                // `SLOT_SKINTONE` (if a Character Face is active) or the genuine vanilla
                // `SLOT_SKINTONE` observed before any custom skin tone was applied.
                let restore = if crate::char_mix::is_face_mixed(*char_slot) {
                    crate::char_mix::active_face_skin_tone_piece(*char_slot)
                        .or_else(|| stock_skin_tone_piece(*char_slot))
                } else {
                    stock_skin_tone_piece(*char_slot)
                };
                if let Some((stock_it, stock_var)) = restore {
                    let v = resolve_valid_variant(stock_it, stock_var).unwrap_or(BASE_VARIANT);
                    steps.push(Step {
                        item: stock_it,
                        variant: v,
                        add: true,
                    });
                }
            }
            // When changing `Skin Tone` while wearing a swapped `Character Face`, re-submit the
            // worn body skin pieces (`SLOT_BODYUPPERS` + `SLOT_BODYLOWERS`) in the exact same
            // atomic batch so `StreamSkinOverlayBatch` streams the Mode 7 carrier overlays and
            // `BuildSkinOverlaysAlt` + `CalcOverlayBufLayout` + `PackMode4Overlays` immediately
            // rebuilds the Head + Upper + Lower Mode 4 tint buffers!
            if cat == GroomCategory::SkinTone && crate::char_mix::is_face_mixed(*char_slot) {
                for piece in cur.iter().filter(|p| {
                    p.slot == body_details::SLOT_BODYUPPERS
                        || p.slot == body_details::SLOT_BODYLOWERS
                }) {
                    if !steps.iter().any(|s| s.item == piece.item && s.add) {
                        let pv = if piece.variant != 0 {
                            piece.variant
                        } else {
                            BASE_VARIANT
                        };
                        steps.push(Step {
                            item: piece.item,
                            variant: pv,
                            add: true,
                        });
                    }
                }
            }
        } else if let Some(orig_pieces) = &restore_opt {
            for p in &cur {
                let matches_zone = if is_tattoo_category(cat) {
                    tattoo_items_to_clear.contains(&p.item)
                } else {
                    clear_slots.contains(&p.slot)
                };
                if matches_zone && removed_items.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            for p in orig_pieces {
                let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                steps.push(Step {
                    item: p.item,
                    variant: v,
                    add: true,
                });
            }
        }

        if cat == GroomCategory::FacialHair
            && opt_opt.as_ref().is_some_and(|o| o.item == 0)
            && *ped == targets[0].0
        {
            let rem_dbg: Vec<String> = cur
                .iter()
                .filter(|p| removed_items.contains(&p.item))
                .map(|p| format!("{:#010x}@{:#010x}", p.item, p.slot))
                .collect();
            let kept_dbg: Vec<String> = cur
                .iter()
                .filter(|p| !removed_items.contains(&p.item))
                .map(|p| format!("{:#010x}@{:#010x}", p.item, p.slot))
                .collect();
            tracing::info!(
                "vi_body [hair_makeup]: Clean Shaven clear_slots={:?} removed=[{}] remaining_worn=[{}]",
                slots_to_clear.iter().map(|s| format!("{s:#010x}")).collect::<Vec<_>>(),
                rem_dbg.join(", "),
                kept_dbg.join(", ")
            );
        }
        if steps.is_empty() {
            continue;
        }
        match wardrobe_naked::apply_pieces_locked(*ped, &steps) {
            Ok(()) => {
                applied_peds += 1;
                total_steps += steps.len();
            }
            Err(code) => {
                any_err = Some(code);
            }
        }
    }

    if let Some(code) = any_err {
        with_state(|st| {
            st.retries += 1;
            if st.retries >= 5 {
                tracing::warn!(
                    "vi_body [hair_makeup]: failed applying {cat:?} on >=1 ped after 5 tries (applied={applied_peds}/{}, err={code})",
                    targets.len()
                );
                st.pending.pop_front();
                st.retries = 0;
            } else if let Some(p) = st.pending.front_mut() {
                match p {
                    PendingGroomApply::SetOption { run_after_ms, .. }
                    | PendingGroomApply::RestoreCategory { run_after_ms, .. }
                    | PendingGroomApply::ApplySnapshot { run_after_ms, .. }
                    | PendingGroomApply::ClearAllBodyHair { run_after_ms } => {
                        *run_after_ms = now_ms.saturating_add(160);
                    }
                }
            }
        });
    } else {
        if applied_peds > 0 {
            LAST_GROOM_APPLY_MS.store(now_ms, Ordering::Release);
            let lbl = opt_opt
                .as_ref()
                .map(|o| o.label.as_str())
                .unwrap_or("Restored");
            let leaves_dbg: String = opt_opt
                .as_ref()
                .map(|o| {
                    o.leaf_pieces
                        .iter()
                        .map(|&(it, v, sl)| format!("{it:#x}:{v:#x}@{sl:#x}"))
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            tracing::info!(
                "vi_body [hair_makeup]: applied {cat:?} '{lbl}' [{leaves_dbg}] on {applied_peds}/{} ped(s) ({total_steps} steps)",
                targets.len()
            );
        }
        // If a full MakeupPreset (including "None (Clear All)") was applied, resync individual
        // makeup sliders directly from the applied `leaf_pieces` (since `RVA_REQ_SUBMIT` commits
        // asynchronously ~1-2 frames later) and refresh Wardrobe labels!
        if cat == GroomCategory::MakeupPreset {
            let cleared_all = opt_opt.as_ref().is_some_and(|o| o.item == 0);
            let applied_worn: Vec<WornPiece> = opt_opt
                .as_ref()
                .map(|o| {
                    o.leaf_pieces
                        .iter()
                        .map(|&(item, variant, slot)| WornPiece { item, variant, slot })
                        .collect()
                })
                .unwrap_or_default();
            with_state(|st| st.sync_applied(|st| {
                if cleared_all {
                    st.prepends.remove(&GroomCategory::MakeupPreset);
                    set_idx(st, GroomCategory::MakeupPreset, 0);
                }
                sync_single_slot(st, GroomCategory::Eyeshadow, &applied_worn, &[SLOT_MAKEUP_EYESHADOW], false);
                sync_single_slot(st, GroomCategory::Eyeliner, &applied_worn, &[SLOT_MAKEUP_EYELINER], false);
                sync_single_slot(st, GroomCategory::FaceMakeup, &applied_worn, &[SLOT_MAKEUP_FACEFULL], false);
                sync_single_slot(st, GroomCategory::Blush, &applied_worn, &[SLOT_MAKEUP_BLUSH], false);
                sync_single_slot(st, GroomCategory::Lips, &applied_worn, &[SLOT_MAKEUP_LIPSTICK], false);
                sync_single_slot(st, GroomCategory::LipGloss, &applied_worn, &[SLOT_MAKEUP_LIP_FINISH], false);
                sync_single_slot(st, GroomCategory::LipLiner, &applied_worn, &[SLOT_MAKEUP_LIP_LINER], false);
            }));
            wardrobe_studio::refresh_all_labels(now_ms);
        }
        if cat != GroomCategory::SkinTone {
            if let Some(&(_, target_slot)) = targets.first() {
                let mut guard_applied: Vec<(u32, u32, u32)> = Vec::new();
                if let Some(opt) = &opt_opt {
                    if opt.item != 0 {
                        if !opt.leaf_pieces.is_empty() {
                            for &(it, var, sl) in &opt.leaf_pieces {
                                let v = resolve_valid_variant(it, var).unwrap_or(BASE_VARIANT);
                                guard_applied.push((it, v, sl));
                            }
                        } else if let Some(sl) = item_def_slot(opt.item) {
                            let v = resolve_valid_variant(opt.item, opt.variant).unwrap_or(BASE_VARIANT);
                            guard_applied.push((opt.item, v, sl));
                        }
                    } else if matches!(cat, GroomCategory::Eyebrows | GroomCategory::Eyelashes) {
                        for p in &orig_strand {
                            let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                            guard_applied.push((p.item, v, p.slot));
                        }
                    }
                } else if let Some(orig) = &restore_opt {
                    for p in orig {
                        let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                        guard_applied.push((p.item, v, p.slot));
                    }
                }
                let is_tat = is_tattoo_category(cat);
                let cleared: &[u32] = if is_tat {
                    // Only mark tattoos that were ACTUALLY tracked/worn in this zone as removed —
                    // NEVER dump the entire 50-item catalog zone into `removed_tattoos`!
                    let mut actual_removed: HashSet<u32> = HashSet::new();
                    if let Ok(arr) = PERSISTENT_BODY_MODS.lock() {
                        for &it in arr[slot_idx(target_slot)].tattoos.keys() {
                            if tattoo_items_to_clear.contains(&it) {
                                actual_removed.insert(it);
                            }
                        }
                    }
                    if let Ok(g) = WARDROBE_GROOM_GUARD.lock() {
                        if let Some(guard) = g.as_ref().filter(|guard| guard.slot == target_slot) {
                            for &it in guard.added_items.keys() {
                                if tattoo_items_to_clear.contains(&it) {
                                    actual_removed.insert(it);
                                }
                            }
                        }
                    }
                    if let Some((prev_ids, _)) = &prev_applied {
                        for &pit in prev_ids {
                            if pit != 0 && tattoo_items_to_clear.contains(&pit) {
                                actual_removed.insert(pit);
                            }
                        }
                    }
                    for &(applied_it, _, _) in &guard_applied {
                        actual_removed.remove(&applied_it);
                    }
                    clear_wardrobe_guard_items(target_slot, &actual_removed);
                    &[]
                } else {
                    &slots_to_clear
                };
                update_wardrobe_guard_after_edit(target_slot, cleared, &guard_applied, is_tat);
            }
        }
        with_state(|st| {
            let new_ids: Vec<u32> = if let Some(opt) = &opt_opt {
                if opt.item == 0 {
                    Vec::new()
                } else if !opt.leaf_pieces.is_empty() {
                    opt.leaf_pieces.iter().map(|&(it, _, _)| it).collect()
                } else {
                    vec![opt.item]
                }
            } else if let Some(orig) = &restore_opt {
                orig.iter().map(|p| p.item).collect()
            } else {
                Vec::new()
            };
            st.last_applied.insert(cat, (new_ids, now_ms));
            st.pending.pop_front();
            st.retries = 0;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_edits_survive_retries_and_group_sync() {
        with_state(|st| {
            st.pending.clear();
            st.enqueue(PendingGroomApply::ClearAllBodyHair { run_after_ms: 10 });
            st.retries = 2;
            for cat in [GroomCategory::Eyeshadow, GroomCategory::Eyeliner, GroomCategory::Eyeshadow] {
                st.enqueue(PendingGroomApply::SetOption { cat, run_after_ms: 90 });
            }
            let order: Vec<_> = st.pending.iter().filter_map(PendingGroomApply::category).collect();
            assert_eq!(order, [GroomCategory::Eyeliner, GroomCategory::Eyeshadow]);
            assert_eq!(st.retries, 2);
            let cat = GroomCategory::Eyeshadow;
            let old = idx_val(st, cat);
            set_idx(st, cat, 3);
            st.sync_applied(|s| set_idx(s, cat, 0));
            assert_eq!(idx_val(st, cat), 3);
            set_idx(st, cat, old);
            st.pending.clear();
            st.retries = 0;
        });
    }

    #[test]
    fn male_and_female_lips_are_strictly_isolated() {
        // Every male-only lip hash must be in MALE_LIP_ITEMS and excluded from Female.
        for &h in MALE_ONLY_LIP_ITEMS {
            assert!(
                MALE_LIP_ITEMS.contains(&h),
                "male-only lip {h:#x} must be included in MALE_LIP_ITEMS"
            );
        }
        assert_eq!(MALE_LIP_ITEMS.len(), 22);
        assert_eq!(MALE_ONLY_LIP_ITEMS.len(), 11);
    }

    #[test]
    fn independent_makeup_and_nail_slots_never_overlap() {
        let independent = [
            GroomCategory::Eyeshadow,
            GroomCategory::Eyeliner,
            GroomCategory::FaceMakeup,
            GroomCategory::Blush,
            GroomCategory::Lips,
            GroomCategory::LipGloss,
            GroomCategory::LipLiner,
            GroomCategory::Eyebrows,
            GroomCategory::EyebrowColor,
            GroomCategory::Eyelashes,
            GroomCategory::EyelashColor,
            GroomCategory::Fingernails,
            GroomCategory::Toenails,
            GroomCategory::Earrings,
            GroomCategory::PiercingsUpperEarL,
            GroomCategory::PiercingsUpperEarR,
            GroomCategory::PiercingsNose,
            GroomCategory::PiercingsLip,
            GroomCategory::PiercingsBrowL,
            GroomCategory::PiercingsBrowR,
            GroomCategory::TeethGrills,
            GroomCategory::ChestHair,
            GroomCategory::LegHair,
            GroomCategory::FullBodyHair,
        ];
        let mut seen = HashSet::new();
        for cat in independent {
            let slots = target_slots_for_category(cat);
            assert!(!slots.is_empty(), "{cat:?} must own at least one slot");
            for &sl in slots {
                assert!(
                    seen.insert(sl),
                    "slot {sl:#x} overlapped across independent categories ({cat:?})"
                );
            }
        }
    }

    #[test]
    fn salon_exit_waits_for_complete_stable_hair_and_makeup_on_player() {
        let head = WornPiece { slot: body_details::SLOT_HEADS, item: 1, variant: 0 };
        let dye = WornPiece { slot: SLOT_HAIRCOLOR, item: 0x6fce18c7, variant: BASE_VARIANT };
        let makeup = WornPiece { slot: MAKEUP_PRESET_SLOTS[0], item: 77, variant: BASE_VARIANT };
        let old = WornPiece { item: 0x8f63638e, ..dye };
        let mut v = SalonVisit {
            entry: SalonHair { slot: CharacterSlot::Lucia, ped: 1, item: 42 },
            before: salon_look(&[head, old]).unwrap(), closed_ms: None, candidate: None,
        };
        assert!(!v.settled(1000, salon_look(&[head, old])));
        assert!(!v.settled(1150, salon_look(&[head, old])));
        assert!(!v.settled(1450, salon_look(&[head, old])));
        assert!(!v.settled(1500, salon_look(&[dye])));
        assert!(!v.settled(1600, salon_look(&[head, dye])));
        assert!(!v.settled(1750, salon_look(&[head, dye, makeup])));
        assert!(v.settled(1900, salon_look(&[head, makeup, dye])));
        let saved = v.candidate.unwrap();
        assert_eq!(saved[&dye.slot].0, dye.item);
        assert_eq!(saved[&makeup.slot].0, makeup.item);
    }

    #[test]
    fn salon_exit_requires_a_verified_new_style_on_the_same_character() {
        let slot = CharacterSlot::Lucia;
        let entry = Some(SalonHair { slot, ped: 1, item: 42 });
        assert!(!salon_replaced_hair(None, slot, 1, 9));
        assert!(!salon_replaced_hair(entry, slot, 1, 0));
        assert!(!salon_replaced_hair(entry, slot, 1, 42));
        assert!(!salon_replaced_hair(entry, slot, 2, 9));
        assert!(!salon_replaced_hair(entry, CharacterSlot::Jason, 1, 9));
        assert!(salon_replaced_hair(entry, slot, 1, 9));
    }

    #[test]
    fn skin_tone_override_and_stock_tracking_precedence() {
        let slot = CharacterSlot::Jason;
        clear_live_skin_tone_override(slot);
        STOCK_SKIN_TONE[slot_idx(slot)].store(u64::MAX, Ordering::Release);

        // Vanilla ped with no SLOT_SKINTONE records stock = 0 (None).
        let vanilla_worn = [WornPiece {
            item: 0x1111_2222,
            variant: BASE_VARIANT,
            slot: SLOT_HAIR,
        }];
        record_stock_skin_tone_if_unset(slot, &vanilla_worn, Some(0x9BE7_1984));
        assert!(!needs_stock_skin_tone(slot));
        assert_eq!(stock_skin_tone_piece(slot), None);

        // Live override wins over details fallback; explicit 0 ("Default") suppresses fallback.
        let mut details = BodyDetails::default();
        details.body_skin_shade = BodySkinShade::RichBrown;
        record_live_skin_tone(slot, 0x9BE7_1984, BASE_VARIANT);
        assert_eq!(
            desired_skin_tone_piece(slot, &details),
            Some((0x9BE7_1984, BASE_VARIANT))
        );

        record_live_skin_tone(slot, 0, 0);
        assert_eq!(desired_skin_tone_piece(slot, &details), None);

        clear_live_skin_tone_override(slot);
        assert_eq!(
            desired_skin_tone_piece(slot, &details),
            Some((BodySkinShade::RichBrown.default_skin_tone_item(), BASE_VARIANT))
        );
    }

    #[test]
    fn makeup_preset_slots_clear_all_makeup_without_stripping_natural_brows_or_lashes() {
        for &req in &[
            SLOT_MAKEUP_FACEFULL,
            SLOT_MAKEUP_LIP_FINISH,
            SLOT_MAKEUP_LIP_LINER,
            SLOT_MAKEUP_LIPSTICK,
            SLOT_MAKEUP_EYESHADOW,
            SLOT_MAKEUP_EYELINER,
            SLOT_MAKEUP_BLUSH,
            SLOT_MAKEUP_BROWS,
            SLOT_MAKEUP_LASHES,
            SLOT_MAKEUP_LASHES_COLOR,
            SLOT_MAKEUP_LEGACY_1,
            SLOT_MAKEUP_LEGACY_2,
            SLOT_MAKEUP_LEGACY_3,
        ] {
            assert!(
                MAKEUP_PRESET_SLOTS.contains(&req),
                "MAKEUP_PRESET_SLOTS must include makeup slot {req:#x}"
            );
        }
        for &natural in &[SLOT_BROWS, SLOT_BROWS_COLOR, SLOT_LASHES, SLOT_LASHES_COLOR] {
            assert!(
                !MAKEUP_PRESET_SLOTS.contains(&natural),
                "MAKEUP_PRESET_SLOTS must NOT strip natural strand slot {natural:#x}"
            );
        }
    }

    #[test]
    fn wardrobe_groom_guard_restores_reverted_hair_and_respects_body_slots_only() {
        let mut protected = HashMap::new();
        // Protected custom hair + hair color + explicitly cleared beard + an accidental non-body slot
        protected.insert(SLOT_HAIR, (0x6D1E_E72F, BASE_VARIANT));
        protected.insert(SLOT_HAIRCOLOR, (0x0900_2D44, BASE_VARIANT));
        protected.insert(SLOT_BEARD, (0, 0)); // Clean Shaven chosen in Body Studio
        protected.insert(SLOT_PIERCING_COMBO, (0x4F4A_1246, BASE_VARIANT)); // must be ignored!

        // Simulate Wardrobe reverting hair to 0xC81A_2FCB and putting vanilla beard back on
        let cur_worn = vec![
            WornPiece { item: 0xC81A_2FCB, variant: BASE_VARIANT, slot: SLOT_HAIR },
            WornPiece { item: 0x0900_2D44, variant: BASE_VARIANT, slot: SLOT_HAIRCOLOR },
            WornPiece { item: 0x1F9F_4954, variant: BASE_VARIANT, slot: SLOT_BEARD },
            WornPiece { item: 0x1111_2222, variant: BASE_VARIANT, slot: SLOT_PIERCING_COMBO },
        ];

        let steps = build_wardrobe_groom_restore_steps_inner(
            &protected,
            &cur_worn,
            |sl| sl != SLOT_PIERCING_COMBO,
            |_| true,
        );

        // Restores Hair (remove reverted + add protected), strips reverted Beard, never touches earrings.
        assert!(steps.iter().any(|s| s.item == 0xC81A_2FCB && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x6D1E_E72F && s.add));
        assert!(steps.iter().any(|s| s.item == 0x1F9F_4954 && !s.add));
        assert!(!steps.iter().any(|s| s.item == 0x0900_2D44)); // already matched
        assert!(!steps.iter().any(|s| s.item == 0x4F4A_1246 || s.item == 0x1111_2222));
    }

    #[test]
    fn native_accessories_removal_survives_exit_and_preserves_other_piercings() {
        let hoop = WornPiece { item: 0x4F4A_1246, variant: BASE_VARIANT, slot: SLOT_PIERCING_COMBO };
        let head = WornPiece { item: 1, variant: BASE_VARIANT, slot: body_details::SLOT_HEADS };
        let nose = WornPiece { item: 2, variant: BASE_VARIANT, slot: SLOT_PIERCING_NOSE };
        let mut guard = WardrobeGroomGuard {
            slot: CharacterSlot::Lucia,
            accessory_commit: None,
            pieces: HashMap::new(),
            piercings: HashMap::from([
                (hoop.slot, (hoop.item, hoop.variant)),
                (nose.slot, (nose.item, nose.variant)),
            ]),
            dirty_edits: HashMap::from([(hoop.slot, (hoop.item, hoop.variant))]),
            removed_items: HashSet::new(),
            added_items: HashMap::new(),
        };
        let mut runtime = PersistentBodyMods {
            piercings: guard.piercings.clone(),
            ..Default::default()
        };
        let mut disk = PersistentBodyMods::default();
        let face = BTreeMap::new();
        assert!(earrings(&[]).is_none());
        assert!(earrings(&[nose]).is_none());
        let before = earrings(&[head, hoop, nose]).unwrap();
        let after = earrings(&[head, nose]).unwrap();
        // An unrelated Accessories change must not erase pending Body Studio edits.
        assert!(!adopt_earring_changes(&mut guard, &mut runtime, &mut disk, &face, before, before));
        assert!(guard.dirty_edits.contains_key(&hoop.slot));
        assert!(!adopt_earring_changes(&mut guard, &mut runtime, &mut disk, &face, before, after));
        assert!(disk.is_empty());
        let steps = build_post_wardrobe_player_sync_steps_inner(
            &guard.pieces, &guard.piercings, &guard.dirty_edits, &guard.removed_items,
            &guard.added_items, &[head], |_| false, |_| true,
        );
        assert_eq!(steps.len(), 1);
        assert!(steps[0].add && steps[0].item == nose.item);
        assert!(build_persistent_body_mods_restore_steps_inner(
            &runtime, &[head, nose], false, false, false, |_| false, |_| true,
        ).is_empty());

        // An explicit preset earring must stay off on reload, and a subsequent
        // native selection must be able to replace the clear.
        let face = BTreeMap::from([("0x1b2ae76c".to_string(), "0x4f4a1246".to_string())]);
        assert!(adopt_earring_changes(&mut guard, &mut runtime, &mut disk, &face, before, after));
        assert_eq!(merge_persisted_body_mods(&face, &disk).piercings[&hoop.slot], (0, 0));
        let replacement = WornPiece { item: 0xFF72_B62F, variant: 123, ..hoop };
        let equipped = earrings(&[head, replacement]).unwrap();
        assert!(adopt_earring_changes(&mut guard, &mut runtime, &mut disk, &face, after, equipped));
        assert_eq!(disk.piercings[&hoop.slot], (replacement.item, 123));
        assert_eq!(runtime.piercings[&hoop.slot], disk.piercings[&hoop.slot]);
        assert_eq!(guard.piercings, runtime.piercings);

        let stud = WornPiece { item: 3, variant: 456, slot: SLOT_PIERCING_EARLOBES };
        let swapped = earrings(&[head, stud, nose]).unwrap();
        assert!(adopt_earring_changes(&mut guard, &mut runtime, &mut disk, &face, equipped, swapped));
        assert_eq!(runtime.piercings[&hoop.slot], (0, 0));
        assert_eq!(runtime.piercings[&stud.slot], (stud.item, 456));
        assert_eq!(runtime.piercings[&nose.slot], (nose.item, nose.variant));
        assert!(!disk.piercings.contains_key(&stud.slot));
        assert_eq!(guard.piercings, runtime.piercings);
    }

    #[test]
    fn post_wardrobe_player_sync_applies_body_studio_edits_once_wardrobe_closes() {
        let mut pieces = HashMap::new();
        pieces.insert(SLOT_HAIR, (0x82D9_2BE1, BASE_VARIANT));
        pieces.insert(SLOT_BEARD, (0, 0));

        let mut piercings = HashMap::new();
        piercings.insert(SLOT_PIERCING_COMBO, (0x4F4A_1246, BASE_VARIANT));
        piercings.insert(SLOT_PIERCING_NOSE, (0xAAAA_0001, BASE_VARIANT));

        let mut dirty_edits = HashMap::new();
        dirty_edits.insert(SLOT_HAIR, (0x82D9_2BE1, BASE_VARIANT));
        dirty_edits.insert(SLOT_BEARD, (0, 0));
        dirty_edits.insert(SLOT_PIERCING_COMBO, (0x4F4A_1246, BASE_VARIANT));
        dirty_edits.insert(SLOT_PIERCING_NOSE, (0xAAAA_0001, BASE_VARIANT));

        let mut removed_items = HashSet::new();
        removed_items.insert(0xBBBB_0002);
        let mut added_items = HashMap::new();
        added_items.insert(0xCCCC_0003, (BASE_VARIANT, 0xDEAD_BEEF));

        // Player ped stayed untouched during Wardrobe (still wears stock hair + beard + old tattoo,
        // and lost earrings/nose piercing on outfit switch).
        let cur_worn = vec![
            WornPiece { item: 0xC81A_2FCB, variant: BASE_VARIANT, slot: SLOT_HAIR },
            WornPiece { item: 0x1F9F_4954, variant: BASE_VARIANT, slot: SLOT_BEARD },
            WornPiece { item: 0xBBBB_0002, variant: BASE_VARIANT, slot: 0xDEAD_BEEF },
        ];

        let steps = build_post_wardrobe_player_sync_steps_inner(
            &pieces,
            &piercings,
            &dirty_edits,
            &removed_items,
            &added_items,
            &cur_worn,
            |sl| !PIERCING_SLOTS.contains(&sl) && sl != 0xDEAD_BEEF,
            |_| true,
        );

        assert!(steps.iter().any(|s| s.item == 0xC81A_2FCB && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x82D9_2BE1 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x1F9F_4954 && !s.add));
        // Previously SLOT_PIERCING_COMBO (earrings) was silently dropped here!
        assert!(steps.iter().any(|s| s.item == 0x4F4A_1246 && s.add));
        assert!(steps.iter().any(|s| s.item == 0xAAAA_0001 && s.add));
        assert!(steps.iter().any(|s| s.item == 0xBBBB_0002 && !s.add));
        assert!(steps.iter().any(|s| s.item == 0xCCCC_0003 && s.add));
    }

    #[test]
    fn persistent_body_mods_restore_all_piercings_earrings_and_tattoos_after_outfit_switch() {
        let mut mods = PersistentBodyMods::default();
        mods.piercings.insert(SLOT_PIERCING_COMBO, (0x4F4A_1246, BASE_VARIANT));
        mods.piercings.insert(SLOT_PIERCING_EARLOBES, (0, 0)); // explicitly cleared when combo earring chosen
        mods.piercings.insert(SLOT_PIERCING_NOSE, (0xB31E_F9E1, BASE_VARIANT));
        mods.piercings.insert(SLOT_PIERCING_LIP, (0x1A6C_4856, BASE_VARIANT));
        mods.piercings.insert(SLOT_PIERCING_BROW_L, (0xF710_E223, BASE_VARIANT));
        mods.tattoos.insert(0x7A70_0001, (BASE_VARIANT, 0x1111_0001));
        mods.tattoos.insert(0x7A70_0002, (0x9999_0001, 0x1111_0002));
        mods.removed_tattoos.insert(0x7A70_0099);

        // Outfit switch at Store/Car/Safehouse Wardrobe wiped all tattoos & piercings and even
        // left a stock outfit earring (`0x9999_EEEE`) + unwanted removed tattoo (`0x7A70_0099`).
        let after_outfit_switch = vec![
            WornPiece { item: 0x0001_0001, variant: BASE_VARIANT, slot: 0xB717_4333 }, // shirt
            WornPiece { item: 0x9999_EEEE, variant: BASE_VARIANT, slot: SLOT_PIERCING_COMBO },
            WornPiece { item: 0x7A70_0099, variant: BASE_VARIANT, slot: 0x1111_0003 },
        ];

        // Outfit switch inside Clothing Store (`clothing_changed == true`, `restore_grooming == false`)
        // restores piercings & tattoos without fighting freeroam hair/makeup/shower state.
        let steps = build_persistent_body_mods_restore_steps_inner(
            &mods,
            &after_outfit_switch,
            true,
            true,
            false,
            |_| true,
            |_| true,
        );
        assert!(steps.iter().any(|s| s.item == 0x9999_EEEE && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x4F4A_1246 && s.add));
        assert!(steps.iter().any(|s| s.item == 0xB31E_F9E1 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x1A6C_4856 && s.add));
        assert!(steps.iter().any(|s| s.item == 0xF710_E223 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_0001 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_0002 && s.variant == 0x9999_0001 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_0099 && !s.add));

        // Manual earring preview inside Clothing Store (`clothing_changed == false`, different
        // non-empty earring worn): does NOT fight the user's earring preview, while still
        // restoring missing parlor piercings & tattoos.
        let store_earring_browse = build_persistent_body_mods_restore_steps_inner(
            &mods,
            &after_outfit_switch,
            true,
            false,
            false,
            |_| true,
            |_| true,
        );
        assert!(!store_earring_browse.iter().any(|s| s.item == 0x9999_EEEE));
        assert!(!store_earring_browse.iter().any(|s| s.item == 0x4F4A_1246));
        assert!(store_earring_browse.iter().any(|s| s.item == 0xB31E_F9E1 && s.add));
        assert!(store_earring_browse.iter().any(|s| s.item == 0x7A70_0001 && s.add));

        // If the Clothing Store wiped earrings completely (slot empty), still restores earrings
        // even when `clothing_changed == false`.
        let wiped_empty = vec![
            WornPiece { item: 0x0001_0001, variant: BASE_VARIANT, slot: 0xB717_4333 },
        ];
        let restore_wiped = build_persistent_body_mods_restore_steps_inner(
            &mods,
            &wiped_empty,
            true,
            false,
            false,
            |_| true,
            |_| true,
        );
        assert!(restore_wiped.iter().any(|s| s.item == 0x4F4A_1246 && s.add));
    }

    #[test]
    fn disk_grooming_state_round_trips_and_merges_with_face_preset_across_reloads() {
        let mut arr: [PersistentBodyMods; 4] = std::array::from_fn(|_| PersistentBodyMods::default());
        let j = &mut arr[slot_idx(CharacterSlot::Jason)];
        j.grooming.insert(SLOT_HAIR, (0x4FB4_048F, BASE_VARIANT));
        j.grooming.insert(SLOT_BEARD, (0, 0)); // explicitly clean-shaven in Body Studio
        j.piercings.insert(SLOT_PIERCING_NOSE, (0xB31E_F9E1, BASE_VARIANT));
        j.tattoos.insert(0x5E91_26DF, (BASE_VARIANT, 0x1292_6679)); // head tattoo
        j.tattoos.insert(0x7A70_9001, (BASE_VARIANT, 0x2222_3333)); // body tattoo
        j.removed_tattoos.insert(0x7A70_0099);

        let json = serialize_disk_mods(&arr);
        let parsed = deserialize_disk_mods(&json);
        assert_eq!(parsed[slot_idx(CharacterSlot::Jason)], arr[slot_idx(CharacterSlot::Jason)]);

        // FacePreset provides hair color, brows, old beard, old head tattoo, and skin tone.
        let mut face_groom = BTreeMap::new();
        face_groom.insert(format!("{SLOT_HAIR:#010x}"), format!("0xC81A2FCB:{BASE_VARIANT:#010x}"));
        face_groom.insert(format!("{SLOT_HAIRCOLOR:#010x}"), format!("0x09002D44:{BASE_VARIANT:#010x}"));
        face_groom.insert(format!("{SLOT_BEARD:#010x}"), format!("0x1F9F4954:{BASE_VARIANT:#010x}"));
        face_groom.insert(format!("{SLOT_SKINTONE:#010x}"), format!("0x136482E0:{BASE_VARIANT:#010x}"));
        face_groom.insert("0x11112222".to_owned(), format!("0x7A700099:{BASE_VARIANT:#010x}")); // removed in disk!

        let merged = merge_persisted_body_mods(&face_groom, &parsed[slot_idx(CharacterSlot::Jason)]);
        // Disk overrides FacePreset hair + explicit clean-shaven beard + explicit removed tattoo,
        // while keeping FacePreset hair color and excluding SLOT_SKINTONE (handled separately).
        assert_eq!(merged.grooming.get(&SLOT_HAIR), Some(&(0x4FB4_048F, BASE_VARIANT)));
        assert_eq!(merged.grooming.get(&SLOT_HAIRCOLOR), Some(&(0x0900_2D44, BASE_VARIANT)));
        assert_eq!(merged.grooming.get(&SLOT_BEARD), Some(&(0, 0)));
        assert!(!merged.grooming.contains_key(&SLOT_SKINTONE));
        assert_eq!(merged.piercings.get(&SLOT_PIERCING_NOSE), Some(&(0xB31E_F9E1, BASE_VARIANT)));
        assert_eq!(merged.tattoos.get(&0x5E91_26DF), Some(&(BASE_VARIANT, 0x1292_6679)));
        assert_eq!(merged.tattoos.get(&0x7A70_9001), Some(&(BASE_VARIANT, 0x2222_3333)));
        assert!(!merged.tattoos.contains_key(&0x7A70_0099));
        assert!(merged.removed_tattoos.contains(&0x7A70_0099));

        // On save reload (fresh ped wearing vanilla hair/beard and zero piercings/tattoos):
        let reloaded_ped = vec![
            WornPiece { item: 0x6324_C736, variant: BASE_VARIANT, slot: SLOT_HAIR },
            WornPiece { item: 0xCA00_E972, variant: BASE_VARIANT, slot: SLOT_HAIRCOLOR },
            WornPiece { item: 0x8580_B9D6, variant: BASE_VARIANT, slot: SLOT_BEARD },
            WornPiece { item: 0x7A70_0099, variant: BASE_VARIANT, slot: 0x1111_2222 },
        ];
        let steps = build_persistent_body_mods_restore_steps_inner(
            &merged,
            &reloaded_ped,
            false,
            false,
            true,
            |sl| !PIERCING_SLOTS.contains(&sl),
            |_| true,
        );
        assert!(steps.iter().any(|s| s.item == 0x6324_C736 && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x4FB4_048F && s.add));
        assert!(steps.iter().any(|s| s.item == 0x0900_2D44 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x8580_B9D6 && !s.add));
        assert!(steps.iter().any(|s| s.item == 0xB31E_F9E1 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x5E91_26DF && s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_9001 && s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_0099 && !s.add));
    }

    #[test]
    fn tattoo_worn_piece_detection_works_with_or_without_catalog_loaded() {
        let mut known_items = HashSet::new();
        known_items.insert(0x1111_0001);
        let known_slots = vec![0x2222_0002];

        assert!(is_tattoo_worn_piece_with(0x1111_0001, BASE_VARIANT, 0x9999, &known_items, &known_slots, |_, _| false));
        assert!(is_tattoo_worn_piece_with(0x3333_0003, BASE_VARIANT, 0x2222_0002, &known_items, &known_slots, |_, _| false));
        // Even before Body Studio catalog loads (empty known_items/known_slots), live TAG_VAL_TATTOO detects it.
        assert!(is_tattoo_worn_piece_with(0x4444_0004, BASE_VARIANT, 0x8888, &HashSet::new(), &[], |it, _| it == 0x4444_0004));
        assert!(!is_tattoo_worn_piece_with(0x5555_0005, BASE_VARIANT, 0x8888, &known_items, &known_slots, |_, _| false));
        assert!(!is_tattoo_worn_piece_with(0, BASE_VARIANT, 0x2222_0002, &known_items, &known_slots, |_, _| true));
    }

    #[test]
    fn freeroam_outfit_change_and_shower_never_revert_hair_or_makeup() {
        let mut mods = PersistentBodyMods::default();
        mods.grooming.insert(SLOT_HAIR, (0x4FB4_048F, BASE_VARIANT));
        mods.grooming.insert(SLOT_MAKEUP_LIPSTICK, (0xAA00_0001, BASE_VARIANT));
        mods.grooming.insert(SLOT_MAKEUP_EYESHADOW, (0xAA00_0002, BASE_VARIANT));
        mods.piercings.insert(SLOT_PIERCING_NOSE, (0xB31E_F9E1, BASE_VARIANT));
        mods.tattoos.insert(0x7A70_0001, (BASE_VARIANT, 0x1111_0001));

        // Lucia changed her hair in-game (`0x9999_1111`) and showered (all makeup washed off!),
        // and a clothing change also stripped her nose piercing + tattoo.
        let after_shower = vec![
            WornPiece { item: 0x9999_1111, variant: BASE_VARIANT, slot: SLOT_HAIR },
            WornPiece { item: 0x0001_0001, variant: BASE_VARIANT, slot: 0xB717_4333 },
        ];

        // Freeroam (`restore_grooming == false`): NEVER re-applies old hair or washed-off makeup,
        // while still restoring piercings and tattoos cleanly!
        let freeroam_steps = build_persistent_body_mods_restore_steps_inner(
            &mods,
            &after_shower,
            false,
            true,
            false,
            |sl| !PIERCING_SLOTS.contains(&sl),
            |_| true,
        );
        assert!(!freeroam_steps.iter().any(|s| s.item == 0x4FB4_048F || s.item == 0x9999_1111));
        assert!(!freeroam_steps.iter().any(|s| s.item == 0xAA00_0001 || s.item == 0xAA00_0002));
        assert!(freeroam_steps.iter().any(|s| s.item == 0xB31E_F9E1 && s.add));
        assert!(freeroam_steps.iter().any(|s| s.item == 0x7A70_0001 && s.add));
    }

    #[test]
    fn v1_bloated_removed_tattoos_auto_heal_and_same_slot_tattoo_conflicts_clear_cleanly() {
        let bloated_v1 = r#"{
            "schema_version": 1,
            "characters": {
                "lucia": {
                    "tattoos": { "0x7a700001": "0x44e21c90:0x11110001" },
                    "removed_tattoos": [
                        "0x00000001","0x00000002","0x00000003","0x00000004","0x00000005",
                        "0x00000006","0x00000007","0x00000008","0x00000009","0x0000000a"
                    ]
                }
            }
        }"#;
        let parsed = deserialize_disk_mods(bloated_v1);
        let lucia = &parsed[slot_idx(CharacterSlot::Lucia)];
        assert!(lucia.tattoos.contains_key(&0x7a70_0001));
        assert!(lucia.removed_tattoos.is_empty(), "bloated v1.4.5 removed_tattoos must auto-heal");

        // Restoring a tattoo into a slot occupied by a different tattoo removes the old one first.
        let mut added = HashMap::new();
        added.insert(0x7A70_0001, (BASE_VARIANT, 0x1111_0001));
        let cur = vec![
            WornPiece { item: 0x7A70_00FF, variant: BASE_VARIANT, slot: 0x1111_0001 },
        ];
        let mut steps = Vec::new();
        append_explicit_item_sync_steps(&mut steps, &HashSet::new(), &added, &cur, |_| true);
        assert!(steps.iter().any(|s| s.item == 0x7A70_00FF && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x7A70_0001 && s.add));

        // Same-slot exclusivity: equipping TattooRightLeg on shared slot 0xd53acc89 evicts
        // TattooLeftLeg so WARDROBE_GROOM_GUARD never fights itself in a 500ms loop.
        let mut tats = HashMap::new();
        insert_tattoo_exclusive(&mut tats, 0x04ED_641E, BASE_VARIANT, 0xD53A_CC89);
        insert_tattoo_exclusive(&mut tats, 0x5E20_7E49, BASE_VARIANT, 0xD53A_CC89);
        assert!(!tats.contains_key(&0x04ED_641E));
        assert_eq!(tats.get(&0x5E20_7E49), Some(&(BASE_VARIANT, 0xD53A_CC89)));
    }
}
