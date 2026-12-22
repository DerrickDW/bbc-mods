//! 100% native in-game Safehouse Wardrobe `"Body Studio"` Tab (`SHOP_MENU`, `0x4CE0_2008`).
//!
//! Injects a native `"Body Studio"` tab (`0xBEBE_6000`, disjoint from `wardrobe.rs`'s `0xBEBE_3000`/`4000`)
//! into the game's actual Safehouse Wardrobe (`NODE_WARDROBE = 0x8B4A_FEEF`, `CAT_WARDROBE = 0xD1F7_F979`)
//! for **Mandy, Vicky, Lucia, AND Jason**.
//!
//! While standing in front of the game's real Wardrobe camera (with native 360° character rotation,
//! native inspect zoom, real lighting, real skin, and real clothes/nude state):
//! - Up/Down (D-Pad / Arrows / Mouse): focus any body slider or preset row.
//! - Left/Right (`ADJUST_STEPPER` / `Cycle` / D-Pad Left-Right / Arrow Left-Right): scrub the
//!   focused body slider smoothly LIVE on the real 3D character model!
//! - Select (`A` / `Enter`): step forward / load preset / Save & Auto-Load Preset / Reset.
//! - Option (`X`) / ExtraOption: quick Save Preset or Reset focused slider to Stock.
//! - Backing out without saving cleanly restores the character's previous committed body.

use std::ffi::{CStr, c_char, c_void};
use std::mem::size_of;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use body_core::{
    ArmpitHairStyle, BodyGender, BodyPreset, BodySkinShade, CharacterSlot, EyeColor,
    FacePreset, FacepaintColor, FacepaintFinish, FacepaintStyle, HairColorChoice, HeadEthnicity,
    LipShapePreset, NormalTier, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_ESCAPE, VK_LEFT, VK_OEM_MINUS, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::body_details;
use crate::bones;
use crate::char_mix::{self, MixChannel};
use crate::detour;
use crate::face_lips;
use crate::hair_makeup::{self, GroomCategory};
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::state;
use crate::wardrobe_cam::{self, ZoomZone};
use crate::wardrobe_naked;

// Verified the Xbox title (1.0.2.1) Wardrobe / SHOP_MENU RVAs & prologues (proven live in `wardrobe.rs` & `undress.rs`).
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_CAT_FIND_ROOT: usize = 0x05EB_BD30;
const RVA_CAT_SUBCATS: usize = 0x03E9_B500;
const RVA_CAT_ITEMS: usize = 0x03E9_B7A0;
const RVA_CAT_ITEMS_BY_HASH: usize = 0x03E9_BF10;
const RVA_CAT_ITEM_INFO: usize = 0x020A_0750;
const RVA_SHOP_ITEM_STORE_PTR: usize = 0x0ABB_75A0;
const RVA_SHOP_ITEM_LOOKUP: usize = 0x00B1_ED80;
const RVA_CAT_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_CAT_OUTFIT_DEF: usize = 0x03E4_79A0;
const RVA_OUTFIT_TBL_PTR: usize = 0x078A_BA10;
const RVA_OUTFIT_TBL_COUNT: usize = 0x078A_BA18;
const RVA_OUTFIT_REQ_LOOKUP: usize = 0x0114_3140;
const OUTFIT_TBL_STRIDE: usize = 0x948;
// Outfit table entries are keyed by protagonist, not the preview model.
const OUTFIT_OWNER_LUCIA: u32 = 0xD058_819F;
const OUTFIT_OWNER_JASON: u32 = 0x072B_3FF4;
const SLOT_UNSAVED_CURRENT: u32 = 0x3DB5_F65A;
const ITEM_TYPE_STANDARD_CLOTHING: u32 = 0x04D4_C7F4;
const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
const RVA_UI_MGR_PTR: usize = 0x09E2_4DA8;
const RVA_UI_EVENT: usize = 0x056B_6B10;
const RVA_UI_REPLY: usize = 0x0230_C540;
const RVA_UI_LIST_CHANGED: usize = 0x044D_1230;
const RVA_UI_LIST_ADD: usize = 0x044D_13A0;
const RVA_UI_LIST_REFRESH: usize = 0x044D_14C0;
const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;
const RVA_NATIVES_LOCK_FN: usize = 0x0000_4B40;
const RVA_NATIVES_UNLOCK_FN: usize = 0x04D9_DAB0;
const RVA_NATIVES_LOCK_OBJ: usize = 0x0AAD_44E0;

const SUBCATS_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const CAT_ITEMS_ENTRY: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];
const CAT_ITEMS_BY_HASH_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53];
const PUSH_EVENT_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const UI_EVENT_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const UI_REPLY_ENTRY: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
const UI_LIST_CHANGED_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55];
const UI_LIST_OP_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const UI_REFRESH_ENTRY: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];
const NATIVES_UNLOCK_ENTRY: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];

/// Case-kept joaat("shop_controller_menu"): the live UI data root for Wardrobes and clothing shops.
pub(crate) const SHOP_ROOT: u32 = 0x37A2_5411;

// Catalog & SHOP_MENU hashes (verified live from `CatalogTree` `[base + 0x0ABB_8E50]`).
// the Xbox title maintains separate Safehouse Wardrobe `CatalogRoot`s for Lucia and Jason:
//   - `0xD1F7_F979`: Lucia / Mandy / Vicki full Safehouse Wardrobe (`NODE_WARDROBE`, 6 base tabs)
//   - `0x5843_69CB`: Jason full Safehouse Wardrobe (`NODE_WARDROBE`, 6 base tabs, 5 visible)
const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;
const NODE_WARDROBE: u32 = 0x8B4A_FEEF;
const NODE_OUTFITS: u32 = 0x0EBA_FD9B;
const NODE_ONE_PIECES: u32 = 0xA907_7E07;
const NODE_TOPS: u32 = 0xF037_FB2C;
const NODE_ACCESSORIES: u32 = 0x022D_877B;

#[inline]
const fn is_wardrobe_catalog(catalog: u32) -> bool {
    matches!(catalog, CAT_WARDROBE_LUCIA | CAT_WARDROBE_JASON)
}

#[inline]
const fn is_non_wardrobe_catalog_active(last_catalog: u32) -> bool {
    last_catalog != 0 && !is_wardrobe_catalog(last_catalog)
}

const CHAN_SHOP_MENU: u32 = 0x4CE0_2008;
const EV_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
const EV_TAB_NEXT: u32 = 0x29EB_385C;
const EV_TAB_PREV: u32 = 0xD4E9_057D;
const TAB_GROUP_ID: u32 = 0x26D9_6F23;

// Hotkey parameter hashes (`MV_ShopMenu` `97aa8dd6b1276ed5.zmt` & `bf357f28c0c511f5.zmt`):
const HK_SELECT_LO: u32 = 0xAE6E_6837;
const HK_SELECT_KEPT: u32 = 0x8D53_25BC;
const HK_BACK_LO: u32 = 0x32CE_DAF3;
const HK_BACK_KEPT: u32 = 0xD27D_430A;
const HK_EXIT_LO: u32 = 0x728E_4B44;
const HK_EXIT_KEPT: u32 = 0x7D8F_BFBA;

const fn joaat_lower(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        let mut b = s[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const fn joaat_raw(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const HK_ADJUST_STEPPER_LO: u32 = joaat_lower(b"ADJUST_STEPPER");
const HK_ADJUST_STEPPER_RAW: u32 = joaat_raw(b"ADJUST_STEPPER");
const HK_CYCLE_LO: u32 = joaat_lower(b"Cycle");
const HK_CYCLE_RAW: u32 = joaat_raw(b"Cycle");
const HK_OPTION_LO: u32 = joaat_lower(b"OptionButtonPressed");
const HK_OPTION_RAW: u32 = joaat_raw(b"OptionButtonPressed");
const HK_EXTRA_OPT_LO: u32 = joaat_lower(b"ExtraOptionButtonPressed");
const HK_EXTRA_OPT_RAW: u32 = joaat_raw(b"ExtraOptionButtonPressed");

// Disjoint custom label/node hash range inside `0xBEBE_9000..=0xBEBE_97FF`
// (strictly disjoint from VISF Pester's `0xBEBE_6000..=0xBEBE_64FF`, custom-radio's `0xBEBE_7000..`,
// and lucia_emotes' `0xBEBE_8000..`):
// - `0xBEBE_9000`: Body Studio tab node
// - `0xBEBE_9010..=0xBEBE_9018`: Body Studio 9 native drill-in categories
// - `0xBEBE_90A0..0xBEBE_90A1`: OUTFITS -> Naked
// - `0xBEBE_9100..=0xBEBE_93FF`: VI OBody native `generic_dynamic_list` floating window
// - `0xBEBE_9400..=0xBEBE_94FF`: Body Studio row ping-pong bank A (up to 256 rows)
// - `0xBEBE_9500..=0xBEBE_95FF`: Body Studio row ping-pong bank B (up to 256 rows)
const TXT_TAB_BODY: u32 = 0xBEBE_9000;
const TXT_CAT_BASE: u32 = 0xBEBE_9010;
const NUM_STUDIO_CATEGORIES: usize = 9;
const TXT_ROW_BASE_A: u32 = 0xBEBE_9400;
const TXT_ROW_BASE_B: u32 = 0xBEBE_9500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StudioCategory {
    Presets,
    CharacterSwap,
    FaceSkinEyes,
    HairBrowsLashes,
    MakeupLipsNails,
    PiercingsGrills,
    Tattoos,
    BodyShapeMorphs,
    SkinDetailsBodyHair,
}

impl StudioCategory {
    const ALL: [StudioCategory; NUM_STUDIO_CATEGORIES] = [
        StudioCategory::Presets,
        StudioCategory::CharacterSwap,
        StudioCategory::FaceSkinEyes,
        StudioCategory::HairBrowsLashes,
        StudioCategory::MakeupLipsNails,
        StudioCategory::PiercingsGrills,
        StudioCategory::Tattoos,
        StudioCategory::BodyShapeMorphs,
        StudioCategory::SkinDetailsBodyHair,
    ];

    #[inline]
    const fn index(self) -> usize {
        match self {
            StudioCategory::Presets => 0,
            StudioCategory::CharacterSwap => 1,
            StudioCategory::FaceSkinEyes => 2,
            StudioCategory::HairBrowsLashes => 3,
            StudioCategory::MakeupLipsNails => 4,
            StudioCategory::PiercingsGrills => 5,
            StudioCategory::Tattoos => 6,
            StudioCategory::BodyShapeMorphs => 7,
            StudioCategory::SkinDetailsBodyHair => 8,
        }
    }

    #[inline]
    const fn hash(self) -> u32 {
        TXT_CAT_BASE + self.index() as u32
    }

    #[inline]
    const fn label(self) -> &'static str {
        match self {
            StudioCategory::Presets => "Presets",
            StudioCategory::CharacterSwap => "Character Swap",
            StudioCategory::FaceSkinEyes => "Face, Skin & Eyes",
            StudioCategory::HairBrowsLashes => "Hair, Brows & Lashes",
            StudioCategory::MakeupLipsNails => "Makeup, Lips & Nails",
            StudioCategory::PiercingsGrills => "Piercings & Grills",
            StudioCategory::Tattoos => "Tattoos",
            StudioCategory::BodyShapeMorphs => "Body Shape & Morphs",
            StudioCategory::SkinDetailsBodyHair => "Skin Details & Body Hair",
        }
    }

    #[inline]
    const fn from_index(idx: usize) -> Option<Self> {
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    #[inline]
    const fn from_hash(h: u32) -> Option<Self> {
        if h >= TXT_CAT_BASE && h < TXT_CAT_BASE + NUM_STUDIO_CATEGORIES as u32 {
            Self::from_index((h - TXT_CAT_BASE) as usize)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyShopView {
    None,
    CategoryMenu,
    SliderRows(StudioCategory),
}

#[repr(C)]
struct CatalogNode {
    hash: u32,
    meta: [u8; 13],
    _pad0: [u8; 7],
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut u8,
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogNode>() == 0x38);

#[derive(Clone, Copy, Debug)]
enum WardrobeRowKind {
    PresetCycle,
    SaveNewPreset,
    SaveCurrentPreset,
    RenamePreset,
    FacePresetCycle,
    SaveNewFacePreset,
    SaveCurrentFacePreset,
    RenameFacePreset,
    DeleteFacePreset,
    CharFace,
    CharHair,
    CharBody,
    ClearAllMakeup,
    Groom(GroomCategory),
    HeadEthnicity,
    BodySkinShade,
    EyeColor,
    FacepaintStyle,
    FacepaintColor,
    FacepaintFinish,
    FacepaintOpacity,
    EyebrowColor,
    LipPreset,
    LipFullness,
    LipUpper,
    LipLower,
    LipWidth,
    LipCorners,
    Morph(&'static str, &'static str),
    BreastBone,
    ButtBone,
    WaistBone,
    ThighBone,
    CalfBone,
    PenisLength,
    PenisGirth,
    PenisHead,
    ScrotumSize,
    NormalTier,
    Cellulite,
    StretchmarksStyle,
    Stretchmarks,
    TanlinesStyle,
    Tanlines,
    BodySweat,
    BodyOil,
    PubicHairStyle,
    PubicHairColor,
    ArmpitHairStyle,
    ArmpitHairColor,
    ArmHair,
    RemoveAllBodyHair,
    Uncapped,
    DeleteCustomPreset,
    ResetAll,
}

/// Female Wardrobe Body Studio rows (Lucia, Mandy, Vicky — zero male anatomy sliders).
const FEMALE_ROWS: &[WardrobeRowKind] = &[
    WardrobeRowKind::PresetCycle,
    WardrobeRowKind::SaveNewPreset,
    WardrobeRowKind::SaveCurrentPreset,
    WardrobeRowKind::RenamePreset,
    WardrobeRowKind::DeleteCustomPreset,
    WardrobeRowKind::FacePresetCycle,
    WardrobeRowKind::SaveNewFacePreset,
    WardrobeRowKind::SaveCurrentFacePreset,
    WardrobeRowKind::RenameFacePreset,
    WardrobeRowKind::DeleteFacePreset,
    WardrobeRowKind::CharFace,
    WardrobeRowKind::CharHair,
    WardrobeRowKind::CharBody,
    WardrobeRowKind::HeadEthnicity,
    WardrobeRowKind::BodySkinShade,
    WardrobeRowKind::Groom(GroomCategory::SkinTone),
    WardrobeRowKind::EyeColor,
    WardrobeRowKind::Groom(GroomCategory::Hairstyle),
    WardrobeRowKind::Groom(GroomCategory::HairColor),
    WardrobeRowKind::Groom(GroomCategory::MakeupPreset),
    WardrobeRowKind::ClearAllMakeup,
    WardrobeRowKind::Groom(GroomCategory::Eyeshadow),
    WardrobeRowKind::Groom(GroomCategory::Eyeliner),
    WardrobeRowKind::Groom(GroomCategory::FaceMakeup),
    WardrobeRowKind::Groom(GroomCategory::Blush),
    WardrobeRowKind::FacepaintStyle,
    WardrobeRowKind::FacepaintColor,
    WardrobeRowKind::FacepaintFinish,
    WardrobeRowKind::FacepaintOpacity,
    WardrobeRowKind::Groom(GroomCategory::Lips),
    WardrobeRowKind::Groom(GroomCategory::LipGloss),
    WardrobeRowKind::Groom(GroomCategory::LipLiner),
    WardrobeRowKind::LipPreset,
    WardrobeRowKind::LipFullness,
    WardrobeRowKind::LipUpper,
    WardrobeRowKind::LipLower,
    WardrobeRowKind::LipWidth,
    WardrobeRowKind::LipCorners,
    WardrobeRowKind::Groom(GroomCategory::Eyebrows),
    WardrobeRowKind::EyebrowColor,
    WardrobeRowKind::Groom(GroomCategory::Eyelashes),
    WardrobeRowKind::Groom(GroomCategory::EyelashColor),
    WardrobeRowKind::Groom(GroomCategory::Fingernails),
    WardrobeRowKind::Groom(GroomCategory::Toenails),
    WardrobeRowKind::Groom(GroomCategory::PiercingsNose),
    WardrobeRowKind::Groom(GroomCategory::PiercingsLip),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR),
    WardrobeRowKind::Groom(GroomCategory::Earrings),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarR),
    WardrobeRowKind::Groom(GroomCategory::TeethGrills),
    WardrobeRowKind::Groom(GroomCategory::TattooHead),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftArm),
    WardrobeRowKind::Groom(GroomCategory::TattooRightArm),
    WardrobeRowKind::Groom(GroomCategory::TattooHands),
    WardrobeRowKind::Groom(GroomCategory::TattooChest),
    WardrobeRowKind::Groom(GroomCategory::TattooBack),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg),
    WardrobeRowKind::Groom(GroomCategory::TattooRightLeg),
    WardrobeRowKind::Morph("gcbreasts", "Breasts"),
    WardrobeRowKind::Morph("gcbreastheight", "Breast Height"),
    WardrobeRowKind::Morph("gcbreastspacing", "Breast Space"),
    WardrobeRowKind::Morph("gccleavage", "Cleavage"),
    WardrobeRowKind::Morph("gcplasticbreasts", "Breast Round"),
    WardrobeRowKind::Morph("gcbutt", "Butt Size"),
    WardrobeRowKind::Morph("gchipwidth", "Hip Width"),
    WardrobeRowKind::Morph("gchipheight", "Hip Height"),
    WardrobeRowKind::Morph("gcweightbelly", "Waist / Belly"),
    WardrobeRowKind::Morph("gcweightmuffin", "Love Handles"),
    WardrobeRowKind::Morph("gcweighthip", "Hip Fullness"),
    WardrobeRowKind::Morph("gcweightthigh", "Thigh Fullness"),
    WardrobeRowKind::Morph("gcweightcalf", "Calf Fullness"),
    WardrobeRowKind::Morph("gcweightbutt", "Butt Softness"),
    WardrobeRowKind::Morph("gcweightchest", "Chest Fullness"),
    WardrobeRowKind::Morph("gcmusclebelly", "Abs Muscle"),
    WardrobeRowKind::Morph("gcmusclemuffin", "Obliques Muscle"),
    WardrobeRowKind::Morph("gcmusclebutt", "Glutes Muscle"),
    WardrobeRowKind::Morph("gcmusclethigh", "Thigh / Quad Muscle"),
    WardrobeRowKind::Morph("gcmusclecalf", "Calf Muscle"),
    WardrobeRowKind::Morph("gcmusclechest", "Chest Muscle"),
    WardrobeRowKind::Morph("gcmuscleshoulder", "Shoulders Muscle"),
    WardrobeRowKind::Morph("gcweightshoulder", "Shoulder Width"),
    WardrobeRowKind::Morph("gcmuscleback", "Back / Lats Muscle"),
    WardrobeRowKind::Morph("gcweightback", "Back Fullness"),
    WardrobeRowKind::Morph("gcmuscleneck", "Neck / Traps"),
    WardrobeRowKind::Morph("gcmuscleupperarm", "Upper Arm Muscle"),
    WardrobeRowKind::Morph("gcweightupperarm", "Upper Arm Fullness"),
    WardrobeRowKind::Morph("gcmuscleforearm", "Forearms Muscle"),
    WardrobeRowKind::Morph("gcweightforearm", "Forearm Fullness"),
    WardrobeRowKind::BreastBone,
    WardrobeRowKind::ButtBone,
    WardrobeRowKind::WaistBone,
    WardrobeRowKind::ThighBone,
    WardrobeRowKind::CalfBone,
    WardrobeRowKind::NormalTier,
    WardrobeRowKind::Cellulite,
    WardrobeRowKind::StretchmarksStyle,
    WardrobeRowKind::Stretchmarks,
    WardrobeRowKind::TanlinesStyle,
    WardrobeRowKind::Tanlines,
    WardrobeRowKind::BodySweat,
    WardrobeRowKind::BodyOil,
    WardrobeRowKind::PubicHairStyle,
    WardrobeRowKind::PubicHairColor,
    WardrobeRowKind::ArmpitHairStyle,
    WardrobeRowKind::ArmpitHairColor,
    WardrobeRowKind::RemoveAllBodyHair,
    WardrobeRowKind::Uncapped,
    WardrobeRowKind::ResetAll,
];

/// Male Wardrobe Body Studio rows (Jason — male musculature + anatomy + full unisex makeup).
const MALE_ROWS: &[WardrobeRowKind] = &[
    WardrobeRowKind::PresetCycle,
    WardrobeRowKind::SaveNewPreset,
    WardrobeRowKind::SaveCurrentPreset,
    WardrobeRowKind::RenamePreset,
    WardrobeRowKind::DeleteCustomPreset,
    WardrobeRowKind::FacePresetCycle,
    WardrobeRowKind::SaveNewFacePreset,
    WardrobeRowKind::SaveCurrentFacePreset,
    WardrobeRowKind::RenameFacePreset,
    WardrobeRowKind::DeleteFacePreset,
    WardrobeRowKind::CharFace,
    WardrobeRowKind::CharHair,
    WardrobeRowKind::CharBody,
    WardrobeRowKind::HeadEthnicity,
    WardrobeRowKind::BodySkinShade,
    WardrobeRowKind::Groom(GroomCategory::SkinTone),
    WardrobeRowKind::EyeColor,
    WardrobeRowKind::Groom(GroomCategory::Hairstyle),
    WardrobeRowKind::Groom(GroomCategory::HairColor),
    WardrobeRowKind::Groom(GroomCategory::FacialHair),
    WardrobeRowKind::Groom(GroomCategory::FacialHairColor),
    WardrobeRowKind::Groom(GroomCategory::MakeupPreset),
    WardrobeRowKind::ClearAllMakeup,
    WardrobeRowKind::Groom(GroomCategory::Eyeshadow),
    WardrobeRowKind::Groom(GroomCategory::Eyeliner),
    WardrobeRowKind::Groom(GroomCategory::FaceMakeup),
    WardrobeRowKind::Groom(GroomCategory::Blush),
    WardrobeRowKind::FacepaintStyle,
    WardrobeRowKind::FacepaintColor,
    WardrobeRowKind::FacepaintFinish,
    WardrobeRowKind::FacepaintOpacity,
    WardrobeRowKind::Groom(GroomCategory::Lips),
    WardrobeRowKind::Groom(GroomCategory::LipGloss),
    WardrobeRowKind::Groom(GroomCategory::LipLiner),
    WardrobeRowKind::LipPreset,
    WardrobeRowKind::LipFullness,
    WardrobeRowKind::LipUpper,
    WardrobeRowKind::LipLower,
    WardrobeRowKind::LipWidth,
    WardrobeRowKind::LipCorners,
    WardrobeRowKind::Groom(GroomCategory::Eyebrows),
    WardrobeRowKind::EyebrowColor,
    WardrobeRowKind::Groom(GroomCategory::Eyelashes),
    WardrobeRowKind::Groom(GroomCategory::EyelashColor),
    WardrobeRowKind::Groom(GroomCategory::Fingernails),
    WardrobeRowKind::Groom(GroomCategory::Toenails),
    WardrobeRowKind::Groom(GroomCategory::PiercingsNose),
    WardrobeRowKind::Groom(GroomCategory::PiercingsLip),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR),
    WardrobeRowKind::Groom(GroomCategory::Earrings),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarR),
    WardrobeRowKind::Groom(GroomCategory::TeethGrills),
    WardrobeRowKind::Groom(GroomCategory::TattooHead),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftArm),
    WardrobeRowKind::Groom(GroomCategory::TattooRightArm),
    WardrobeRowKind::Groom(GroomCategory::TattooHands),
    WardrobeRowKind::Groom(GroomCategory::TattooChest),
    WardrobeRowKind::Groom(GroomCategory::TattooBack),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg),
    WardrobeRowKind::Groom(GroomCategory::TattooRightLeg),
    WardrobeRowKind::Morph("gcmusclechest", "Pecs / Chest Muscle"),
    WardrobeRowKind::Morph("gcweightchest", "Chest Fullness"),
    WardrobeRowKind::Morph("gcmuscleshoulder", "Shoulders Muscle"),
    WardrobeRowKind::Morph("gcweightshoulder", "Shoulder Width"),
    WardrobeRowKind::Morph("gcmuscleback", "Back / Lats Muscle"),
    WardrobeRowKind::Morph("gcweightback", "Back Fullness"),
    WardrobeRowKind::Morph("gcmuscleneck", "Neck / Traps"),
    WardrobeRowKind::Morph("gcmuscleupperarm", "Upper Arm Muscle"),
    WardrobeRowKind::Morph("gcmusclebiceps", "Biceps Peak"),
    WardrobeRowKind::Morph("gcmuscletriceps", "Triceps"),
    WardrobeRowKind::Morph("gcmuscleforearm", "Forearms"),
    WardrobeRowKind::Morph("gcmusclebelly", "Abs / Core"),
    WardrobeRowKind::Morph("gcmusclemuffin", "Obliques"),
    WardrobeRowKind::Morph("gcweightbelly", "Belly / Waist"),
    WardrobeRowKind::Morph("gcweightmuffin", "Love Handles"),
    WardrobeRowKind::Morph("gcmusclebutt", "Glutes Muscle"),
    WardrobeRowKind::Morph("gcbutt", "Butt Shape"),
    WardrobeRowKind::Morph("gchipwidth", "Hip Width"),
    WardrobeRowKind::Morph("gcmusclethigh", "Thigh / Quad Muscle"),
    WardrobeRowKind::Morph("gcweightthigh", "Thigh Fullness"),
    WardrobeRowKind::Morph("gcweightcalf", "Calf Fullness"),
    WardrobeRowKind::Morph("gcmusclecalf", "Calf Muscle"),
    WardrobeRowKind::WaistBone,
    WardrobeRowKind::ThighBone,
    WardrobeRowKind::CalfBone,
    WardrobeRowKind::PenisLength,
    WardrobeRowKind::PenisGirth,
    WardrobeRowKind::PenisHead,
    WardrobeRowKind::ScrotumSize,
    WardrobeRowKind::NormalTier,
    WardrobeRowKind::Cellulite,
    WardrobeRowKind::StretchmarksStyle,
    WardrobeRowKind::Stretchmarks,
    WardrobeRowKind::TanlinesStyle,
    WardrobeRowKind::Tanlines,
    WardrobeRowKind::BodySweat,
    WardrobeRowKind::BodyOil,
    WardrobeRowKind::PubicHairStyle,
    WardrobeRowKind::PubicHairColor,
    WardrobeRowKind::ArmpitHairStyle,
    WardrobeRowKind::ArmpitHairColor,
    WardrobeRowKind::Groom(GroomCategory::ChestHair),
    WardrobeRowKind::ArmHair,
    WardrobeRowKind::Groom(GroomCategory::LegHair),
    WardrobeRowKind::Groom(GroomCategory::FullBodyHair),
    WardrobeRowKind::RemoveAllBodyHair,
    WardrobeRowKind::Uncapped,
    WardrobeRowKind::ResetAll,
];

#[inline]
const fn rows_for_slot(slot: CharacterSlot) -> &'static [WardrobeRowKind] {
    if slot.is_male() { MALE_ROWS } else { FEMALE_ROWS }
}

/// Maps every `WardrobeRowKind` exhaustively to one of the 9 native Body Studio categories.
#[inline]
const fn row_category(row: WardrobeRowKind) -> StudioCategory {
    match row {
        WardrobeRowKind::PresetCycle
        | WardrobeRowKind::SaveNewPreset
        | WardrobeRowKind::SaveCurrentPreset
        | WardrobeRowKind::RenamePreset
        | WardrobeRowKind::DeleteCustomPreset
        | WardrobeRowKind::FacePresetCycle
        | WardrobeRowKind::SaveNewFacePreset
        | WardrobeRowKind::SaveCurrentFacePreset
        | WardrobeRowKind::RenameFacePreset
        | WardrobeRowKind::DeleteFacePreset
        | WardrobeRowKind::Uncapped
        | WardrobeRowKind::ResetAll => StudioCategory::Presets,

        WardrobeRowKind::CharFace
        | WardrobeRowKind::CharHair
        | WardrobeRowKind::CharBody => StudioCategory::CharacterSwap,

        WardrobeRowKind::HeadEthnicity
        | WardrobeRowKind::BodySkinShade
        | WardrobeRowKind::Groom(GroomCategory::SkinTone)
        | WardrobeRowKind::EyeColor
        | WardrobeRowKind::NormalTier => StudioCategory::FaceSkinEyes,

        WardrobeRowKind::Groom(
            GroomCategory::Hairstyle
            | GroomCategory::HairColor
            | GroomCategory::FacialHair
            | GroomCategory::FacialHairColor
            | GroomCategory::Eyebrows
            | GroomCategory::Eyelashes
            | GroomCategory::EyelashColor,
        )
        | WardrobeRowKind::EyebrowColor => StudioCategory::HairBrowsLashes,

        WardrobeRowKind::Groom(
            GroomCategory::MakeupPreset
            | GroomCategory::Eyeshadow
            | GroomCategory::Eyeliner
            | GroomCategory::FaceMakeup
            | GroomCategory::Blush
            | GroomCategory::Lips
            | GroomCategory::LipGloss
            | GroomCategory::LipLiner
            | GroomCategory::Fingernails
            | GroomCategory::Toenails,
        )
        | WardrobeRowKind::ClearAllMakeup
        | WardrobeRowKind::FacepaintStyle
        | WardrobeRowKind::FacepaintColor
        | WardrobeRowKind::FacepaintFinish
        | WardrobeRowKind::FacepaintOpacity
        | WardrobeRowKind::LipPreset
        | WardrobeRowKind::LipFullness
        | WardrobeRowKind::LipUpper
        | WardrobeRowKind::LipLower
        | WardrobeRowKind::LipWidth
        | WardrobeRowKind::LipCorners => StudioCategory::MakeupLipsNails,

        WardrobeRowKind::Groom(
            GroomCategory::PiercingsNose
            | GroomCategory::PiercingsLip
            | GroomCategory::PiercingsBrowL
            | GroomCategory::PiercingsBrowR
            | GroomCategory::Earrings
            | GroomCategory::PiercingsUpperEarL
            | GroomCategory::PiercingsUpperEarR
            | GroomCategory::TeethGrills,
        ) => StudioCategory::PiercingsGrills,

        WardrobeRowKind::Groom(
            GroomCategory::TattooHead
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooHands
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg,
        ) => StudioCategory::Tattoos,

        WardrobeRowKind::Morph(_, _)
        | WardrobeRowKind::BreastBone
        | WardrobeRowKind::ButtBone
        | WardrobeRowKind::WaistBone
        | WardrobeRowKind::ThighBone
        | WardrobeRowKind::CalfBone
        | WardrobeRowKind::PenisLength
        | WardrobeRowKind::PenisGirth
        | WardrobeRowKind::PenisHead
        | WardrobeRowKind::ScrotumSize => StudioCategory::BodyShapeMorphs,

        WardrobeRowKind::Cellulite
        | WardrobeRowKind::StretchmarksStyle
        | WardrobeRowKind::Stretchmarks
        | WardrobeRowKind::TanlinesStyle
        | WardrobeRowKind::Tanlines
        | WardrobeRowKind::BodySweat
        | WardrobeRowKind::BodyOil
        | WardrobeRowKind::PubicHairStyle
        | WardrobeRowKind::PubicHairColor
        | WardrobeRowKind::ArmpitHairStyle
        | WardrobeRowKind::ArmpitHairColor
        | WardrobeRowKind::Groom(
            GroomCategory::ChestHair | GroomCategory::LegHair | GroomCategory::FullBodyHair,
        )
        | WardrobeRowKind::ArmHair
        | WardrobeRowKind::RemoveAllBodyHair => StudioCategory::SkinDetailsBodyHair,

        // Catch-all for any unmapped `GroomCategory` variant (e.g. legacy `EyebrowColor`).
        WardrobeRowKind::Groom(GroomCategory::EyebrowColor) => StudioCategory::HairBrowsLashes,
    }
}

/// Returns the ordered list of global `rows_for_slot(slot)` indices belonging to `cat`.
fn category_global_indices(slot: CharacterSlot, cat: StudioCategory) -> Vec<usize> {
    rows_for_slot(slot)
        .iter()
        .enumerate()
        .filter_map(|(i, &r)| (row_category(r) == cat).then_some(i))
        .collect()
}

/// Resolves a local `focused_idx` inside `active_category` to its global `rows_for_slot(slot)` index.
/// Returns `None` when on the 9-category top menu (`active_category == None`).
fn resolve_focused_global_idx(
    slot: CharacterSlot,
    active_category: Option<StudioCategory>,
    focused_idx: usize,
) -> Option<usize> {
    let cat = active_category?;
    category_global_indices(slot, cat).get(focused_idx).copied()
}

#[derive(Clone, Copy)]
struct RootInjection {
    injected: bool,
    wardrobe_node: usize,
    tab_node: usize,
    naked_node: usize,
    naked_candidates_ptr: usize,
    naked_candidates_len: usize,
    naked_live_ptr: usize,
    naked_live_cap: usize,
    child_nodes_ptr: usize,
    child_nodes_len: usize,
    pool_worn_hits: usize,
    pool_retry_worn_len: usize,
    raw_body_tab_idx: u32,
    raw_total_tabs: u32,
}

impl RootInjection {
    const fn empty() -> Self {
        Self {
            injected: false,
            wardrobe_node: 0,
            tab_node: 0,
            naked_node: 0,
            naked_candidates_ptr: 0,
            naked_candidates_len: 0,
            naked_live_ptr: 0,
            naked_live_cap: 0,
            child_nodes_ptr: 0,
            child_nodes_len: 0,
            pool_worn_hits: 0,
            pool_retry_worn_len: usize::MAX,
            raw_body_tab_idx: u32::MAX,
            raw_total_tabs: 0,
        }
    }
}

struct TreeState {
    lucia: RootInjection,
    jason: RootInjection,
    body_tab_idx: u32,
    total_tabs: u32,
}

struct SessionState {
    in_wardrobe: bool,
    tab_bar_visible: bool,
    on_body_tab: bool,
    active_category: Option<StudioCategory>,
    pending_category_enter: Option<(StudioCategory, u64)>,
    cur_tab: u32,
    focused_idx: usize,
    active_slot: CharacterSlot,
    preset_cycle_idx: usize,
    selected_slug: Option<String>,
    modified_sliders: bool,
    face_preset_cycle_idx: usize,
    selected_face_slug: Option<String>,
    selected_face_name: Option<String>,
    modified_face_sliders: bool,
    dirty_session: bool,
    prev_lr: u8,
    hold_started_ms: u64,
    last_step_ms: u64,
    last_select_ms: u64,
    last_tab_switch_ms: u64,
    wardrobe_opened_ms: u64,
    body_tab_entered_ms: u64,
    cat_entered_ms: u64,
    last_cat_exit_ms: u64,
    last_stale_check_ms: u64,
    non_body_checks: u8,
    wardrobe_gone_checks: u8,
    saved_notice_until: u64,
    saved_notice_is_new: bool,
    saved_notice_is_face: bool,
    saved_notice_text: Option<String>,
    notice_was_active: bool,
    pending_delete_slug: Option<String>,
    pending_delete_face_slug: Option<String>,
}

static ORIG_SUBCATS: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAT_ITEMS: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAT_ITEMS_BY_HASH: AtomicUsize = AtomicUsize::new(0);
static ORIG_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static NAKED_ITEMS_SYNC_LOCK: Mutex<()> = Mutex::new(());
static LAST_NAKED_SYNC_SIG: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_NAKED_REQ_SYNC_MS: AtomicU64 = AtomicU64::new(0);
static TREE: Mutex<TreeState> = Mutex::new(TreeState {
    lucia: RootInjection::empty(),
    jason: RootInjection::empty(),
    body_tab_idx: u32::MAX,
    total_tabs: 0,
});
static LAST_CATLIST_SIG: AtomicU64 = AtomicU64::new(u64::MAX);

// Live `shop_item` object tracking + ping-pong hash state for instant 60 FPS row label updates!
const MAX_ROWS: usize = 128;
const LABEL_TEXT_WORD_MASK: u64 = 1u64 << 10; // +0x28: Scaleform `shop_item.LabelText` hash field
const _: () = assert!(FEMALE_ROWS.len() <= MAX_ROWS);
const _: () = assert!(MALE_ROWS.len() <= MAX_ROWS);
const _: () = assert!(TXT_ROW_BASE_A + (MAX_ROWS as u32) <= TXT_ROW_BASE_B);
const _: () = assert!(TXT_ROW_BASE_B + (MAX_ROWS as u32) <= 0xBEBE_97FF);

static LAST_BODY_LIST_SEEN_MS: AtomicU64 = AtomicU64::new(0);
static NAMING_ACTIVE: AtomicBool = AtomicBool::new(false);
static NAMING: Mutex<Option<NamingState>> = Mutex::new(None);

const NAMING_CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 -_";
const NAMING_MAX_LEN: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
enum NamingKind {
    SaveNew,
    Rename { old_slug: String },
    SaveNewFace,
    RenameFace { old_slug: String },
}

#[derive(Clone, Debug)]
struct NamingState {
    kind: NamingKind,
    buf: String,
    pad_char_idx: usize,
    pad_picking: bool,
    started_ms: u64,
    last_pad_repeat_ms: u64,
    last_blink_bucket: u64,
    prev_keys: [bool; 64],
    prev_pad_buttons: u16,
}

#[derive(Clone, Copy)]
struct LiveShopItem {
    root_hash: u32,
    is_object: bool,
    addr: usize,
    expected_hdr: u64,
    word_mask: u64,
    list_obj: usize,
    list_index: u32,
}

// Dedicated 2048-slot local text buffer for `0xBEBE_9000..=0xBEBE_97FF` served directly via
// our own chained `RVA_TEXT_LOOKUP` (`0x0375_D280`) hook:
// - `0xBEBE_9000..=0xBEBE_90FF`: Body Studio tab & Naked option
// - `0xBEBE_9100..=0xBEBE_93FF`: VI OBody native `generic_dynamic_list` floating preset window
// - `0xBEBE_9400..=0xBEBE_95FF`: Safehouse Wardrobe Body Studio rows (ping-pong banks A & B)
// Completely avoids overflowing `bbc_mods.dll`'s 64-slot shared `DynRing`.
const LOCAL_TEXT_SLOTS: usize = 2048;
const LOCAL_TEXT_LEN: usize = 128;
const LOCAL_TEXT_MASK: u32 = 0xFFFF_F800;
const LOCAL_TEXT_SLOT_MASK: u32 = 0x07FF;
static ORIG_TEXT_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static LOCAL_TEXT_TABLE: OnceLock<usize> = OnceLock::new();
static LOCAL_TEXT_WRITE_LOCK: Mutex<()> = Mutex::new(());
static LOCAL_TEXT_READY: [AtomicBool; LOCAL_TEXT_SLOTS] = [const { AtomicBool::new(false) }; LOCAL_TEXT_SLOTS];

fn local_text_base() -> *mut [u8; LOCAL_TEXT_LEN] {
    *LOCAL_TEXT_TABLE.get_or_init(|| {
        let leaked: &'static mut [[u8; LOCAL_TEXT_LEN]] =
            Box::leak(vec![[0u8; LOCAL_TEXT_LEN]; LOCAL_TEXT_SLOTS].into_boxed_slice());
        leaked.as_mut_ptr() as usize
    }) as *mut [u8; LOCAL_TEXT_LEN]
}

pub(crate) fn set_local_label(hash: u32, text: &str) {
    if (hash & LOCAL_TEXT_MASK) != TXT_TAB_BODY {
        return;
    }
    let text = crate::sdk::language::tr(text);
    let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
    let _g = LOCAL_TEXT_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cleaned: String = text.chars().filter(|&c| c != '\0').collect();
    let mut end = cleaned.len().min(LOCAL_TEXT_LEN - 1);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &cleaned.as_bytes()[..end];
    unsafe {
        let buf = &mut *local_text_base().add(slot);
        buf[..bytes.len()].copy_from_slice(bytes);
        buf[bytes.len()] = 0;
    }
    LOCAL_TEXT_READY[slot].store(true, Ordering::Release);
}

static LOGGED_TEXT_ROW0: AtomicBool = AtomicBool::new(false);
static LOGGED_TEXT_PINGPONG: AtomicBool = AtomicBool::new(false);

const RVA_TEXT_DEFAULT_HANDLE: usize = 0x0AB4_44D8;

pub(crate) fn has_text_ctx() -> bool {
    let b = base();
    b != 0
        && unsafe { rd::<u32>(b + RVA_TEXT_DEFAULT_HANDLE) }.unwrap_or(0) != 0
        && is_valid_ptr(ORIG_TEXT_LOOKUP.load(Ordering::Acquire))
}

pub(crate) fn lookup_game_text(hash: u32) -> Option<String> {
    if hash == 0 {
        return None;
    }
    let b = base();
    if b == 0 || unsafe { rd::<u32>(b + RVA_TEXT_DEFAULT_HANDLE) }.unwrap_or(0) == 0 {
        return None;
    }
    let orig = ORIG_TEXT_LOOKUP.load(Ordering::Acquire);
    if !is_valid_ptr(orig) {
        return None;
    }
    // Pass a fresh stack-local invalid `TextTableHandle` so `0x1437580D0` safely loads the live
    // global default table handle from `[base + 0x0AB4_44D8]` (never caching a caller stack ptr!).
    let mut handle: [u32; 2] = [0, u32::MAX];
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char =
        unsafe { std::mem::transmute(orig) };
    let ptr = unsafe { f(handle.as_mut_ptr() as *mut c_void, hash, 0) };
    if !is_valid_ptr(ptr as usize) {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().trim().to_string();
    if s.is_empty() || s == "NULL" { None } else { Some(s) }
}

unsafe extern "system" fn hook_text_lookup(ctx: *mut c_void, hash: u32, flag: u32) -> *const c_char {
    if (hash & LOCAL_TEXT_MASK) == TXT_TAB_BODY {
        if (hash == TXT_ROW_BASE_A || hash == TXT_ROW_BASE_B)
            && !LOGGED_TEXT_ROW0.swap(true, Ordering::AcqRel)
        {
            tracing::info!(
                "vi_body [text_lookup]: resolved row[0] hash={hash:#010x} (in_wardrobe={}, ctx={:#x})",
                IN_WARDROBE.load(Ordering::Relaxed),
                current_script_ctx(),
            );
        }
        if hash >= TXT_ROW_BASE_B
            && hash < TXT_ROW_BASE_B + MAX_ROWS as u32
            && !LOGGED_TEXT_PINGPONG.swap(true, Ordering::AcqRel)
        {
            tracing::info!(
                "vi_body [text_lookup]: LIVE REFETCH hit ping-pong row[{}] hash={hash:#010x}",
                hash - TXT_ROW_BASE_B,
            );
        }
        let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
        if LOCAL_TEXT_READY[slot].load(Ordering::Acquire) {
            return unsafe { local_text_base().add(slot) as *const c_char };
        }
    }
    let orig = ORIG_TEXT_LOOKUP.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char =
            unsafe { std::mem::transmute(orig) };
        return unsafe { f(ctx, hash, flag) };
    }
    std::ptr::null()
}

static HAVE_REFRESH_FIELD: AtomicBool = AtomicBool::new(false);
static HAVE_REFRESH_OBJECT: AtomicBool = AtomicBool::new(false);
static HAVE_LIST_CHANGED: AtomicBool = AtomicBool::new(false);
static HAVE_NATIVES_UNLOCK: AtomicBool = AtomicBool::new(false);

pub(crate) fn have_refresh_field() -> bool {
    HAVE_REFRESH_FIELD.load(Ordering::Relaxed)
}
pub(crate) fn have_refresh_object() -> bool {
    HAVE_REFRESH_OBJECT.load(Ordering::Relaxed)
}
pub(crate) fn have_list_changed() -> bool {
    HAVE_LIST_CHANGED.load(Ordering::Relaxed)
}
pub(crate) fn have_natives_unlock() -> bool {
    HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed)
}
pub(crate) fn set_in_our_refresh(v: bool) {
    IN_OUR_REFRESH.with(|f| f.set(v));
}
static IN_WARDROBE: AtomicBool = AtomicBool::new(false);
static ON_BODY_TAB: AtomicBool = AtomicBool::new(false);
static SALON_OPEN: AtomicBool = AtomicBool::new(false);
static SALON_QUERY_MS: AtomicU64 = AtomicU64::new(0);

// #114: the salon probes NODE_WARDROBE while changing categories and buying
// makeup. The active SHOP_MENU owns the visit, even if its item source changes.
fn salon_visit(active: bool, was_open: bool, catalog: u32, query_age_ms: u64) -> bool {
    active && (was_open || (hair_makeup::is_salon_catalog(catalog) && query_age_ms <= 2000))
}

pub(crate) fn salon_open() -> bool {
    SALON_OPEN.load(Ordering::Acquire)
}

fn track_salon_menu(now: u64) {
    let cat = LAST_CATALOG.load(Ordering::Acquire);
    let was_open = salon_open();
    let query = SALON_QUERY_MS.load(Ordering::Acquire);
    let age = now.saturating_sub(query);
    if !was_open && (query == 0 || age > 2000 || !hair_makeup::is_salon_catalog(cat)) {
        return;
    }
    let open = salon_visit(rva::is_uiapp_active(rva::SHOP_MENU_APP_HASH), was_open, cat, age);
    if was_open != open {
        if !open {
            SALON_QUERY_MS.store(0, Ordering::Release);
        }
        SALON_OPEN.store(open, Ordering::Release);
        tracing::info!("vi_body [salon]: catalog={cat:#010x} open={open}");
    }
}

pub(crate) fn in_wardrobe() -> bool {
    IN_WARDROBE.load(Ordering::Acquire)
}

pub(crate) fn on_body_tab() -> bool {
    IN_WARDROBE.load(Ordering::Acquire) && ON_BODY_TAB.load(Ordering::Acquire)
}

// Accessories is the last native tab before Body Studio. Use the live visible
// index so hiding One Pieces or appending Mandy & Vicki doesn't shift the match.
fn accessories_tab(tab: u32, body: u32) -> bool {
    body != u32::MAX && tab.checked_add(1) == Some(body)
}

pub(crate) fn on_accessories_tab() -> bool {
    if !in_wardrobe() || on_body_tab() {
        return false;
    }
    let Ok(body) = TREE.try_lock().map(|t| t.body_tab_idx) else {
        return false;
    };
    SESSION.try_lock().is_ok_and(|s| s.in_wardrobe && !s.on_body_tab && accessories_tab(s.cur_tab, body))
}

/// Returns the active non-wardrobe shop catalog hash while `SHOP_ROOT` is live (`0` if no shop
/// is open or if the active shop is Safehouse/Car Wardrobe).
pub(crate) fn active_shop_catalog() -> u32 {
    if in_wardrobe() {
        return 0;
    }
    let cat = LAST_CATALOG.load(Ordering::Acquire);
    if hair_makeup::is_salon_catalog(cat) {
        return if salon_open() { cat } else { 0 };
    }
    if cat == 0 || is_wardrobe_catalog(cat) {
        return 0;
    }
    if resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r)) {
        cat
    } else {
        0
    }
}

static LAST_CATALOG: AtomicU32 = AtomicU32::new(0);
static SHOP_CTX: AtomicUsize = AtomicUsize::new(0);
static RESCAN_AFTER_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_RESCAN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static NEED_SHOP_REDRAW: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_ROW: AtomicBool = AtomicBool::new(false);
static LOGGED_RESCAN_SUMMARY: AtomicBool = AtomicBool::new(false);
static LOGGED_LIVE_REDRAW: AtomicBool = AtomicBool::new(false);
static LOGGED_RESCAN_DUMP: AtomicBool = AtomicBool::new(false);
static LOGGED_REDRAW_CTX: AtomicBool = AtomicBool::new(false);
static LIVE_LIST_OBJ: AtomicUsize = AtomicUsize::new(0);
static LIVE_LIST_FIELD: AtomicUsize = AtomicUsize::new(0);
static LIVE_LIST_ROOT_OFF: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_EVENT_BUDGET: AtomicU32 = AtomicU32::new(6);
static PROBE_REPLY_BUDGET: AtomicU32 = AtomicU32::new(6);
static PROBE_LIST_BUDGET: AtomicU32 = AtomicU32::new(10);
static LOG_INTERACT_BUDGET: AtomicU32 = AtomicU32::new(32);
static PENDING_TOAST: Mutex<Option<(String, String)>> = Mutex::new(None);

fn queue_toast(title: impl Into<String>, body: impl Into<String>) {
    if let Ok(mut g) = PENDING_TOAST.lock() {
        *g = Some((title.into(), body.into()));
    }
}

static ROW_HASH: [AtomicU32; MAX_ROWS] = [const { AtomicU32::new(0) }; MAX_ROWS];
static ROW_DIRTY: [AtomicBool; MAX_ROWS] = [const { AtomicBool::new(false) }; MAX_ROWS];
static LIVE_ITEMS: Mutex<[LiveShopItem; MAX_ROWS]> = Mutex::new(
    [LiveShopItem {
        root_hash: 0,
        is_object: false,
        addr: 0,
        expected_hdr: 0,
        word_mask: 0,
        list_obj: 0,
        list_index: u32::MAX,
    }; MAX_ROWS],
);
static LAST_ROW_TEXT: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    static IN_OUR_REFRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static IN_FLUSH_REDRAW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[unsafe(no_mangle)]
static VI_BODY_ORIG_UI_EVENT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_UI_REPLY: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_CHANGED: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_ADD: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_REFRESH: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" {
    fn vi_body_ui_event_stub();
    fn vi_body_ui_reply_stub();
    fn vi_body_list_changed_stub();
    fn vi_body_list_add_stub();
    fn vi_body_list_refresh_stub();
}

std::arch::global_asm!(
    ".p2align 4",
    ".globl vi_body_ui_event_stub",
    "vi_body_ui_event_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov rcx, rdx",
    "mov rdx, r8",
    "call {event_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_UI_EVENT]",

    ".p2align 4",
    ".globl vi_body_ui_reply_stub",
    "vi_body_ui_reply_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov rcx, rdx",
    "mov rdx, r8",
    "call {reply_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_UI_REPLY]",

    ".p2align 4",
    ".globl vi_body_list_changed_stub",
    "vi_body_list_changed_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov r9d, 5",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_CHANGED]",

    ".p2align 4",
    ".globl vi_body_list_add_stub",
    "vi_body_list_add_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor r8d, r8d",
    "mov r9d, 1",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_ADD]",

    ".p2align 4",
    ".globl vi_body_list_refresh_stub",
    "vi_body_list_refresh_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor r8d, r8d",
    "mov r9d, 2",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_REFRESH]",

    event_cb = sym on_ui_event_cb,
    reply_cb = sym on_ui_reply_cb,
    list_cb = sym on_ui_list_cb,
);

pub(crate) fn read_safe<T: Copy>(at: usize) -> Option<T> {
    if !is_valid_ptr(at) {
        return None;
    }
    let mut v = core::mem::MaybeUninit::<T>::zeroed();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const core::ffi::c_void,
            v.as_mut_ptr() as *mut core::ffi::c_void,
            size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

pub(crate) fn current_script_ctx() -> usize {
    let idx = rva::TLS_INDEX.load(Ordering::Acquire);
    if idx == u32::MAX {
        return 0;
    }
    let tls_arr: usize;
    unsafe {
        std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) tls_arr, options(nostack, readonly, preserves_flags));
    }
    if tls_arr == 0 {
        return 0;
    }
    let tb = read_safe::<usize>(tls_arr + (idx as usize) * 8).unwrap_or(0);
    if tb == 0 {
        0
    } else {
        read_safe::<usize>(tb + 0x1470).unwrap_or(0)
    }
}

#[inline]
fn row_index_for_hash(h: u32) -> Option<usize> {
    let n = MAX_ROWS as u32;
    if h >= TXT_ROW_BASE_A && h < TXT_ROW_BASE_A + n {
        Some((h - TXT_ROW_BASE_A) as usize)
    } else if h >= TXT_ROW_BASE_B && h < TXT_ROW_BASE_B + n {
        Some((h - TXT_ROW_BASE_B) as usize)
    } else {
        None
    }
}

#[inline]
fn current_row_hash(i: usize) -> u32 {
    let h = ROW_HASH[i].load(Ordering::Acquire);
    if h != 0 { h } else { TXT_ROW_BASE_A + i as u32 }
}

#[inline]
fn empty_live_item() -> LiveShopItem {
    LiveShopItem {
        root_hash: 0,
        is_object: false,
        addr: 0,
        expected_hdr: 0,
        word_mask: 0,
        list_obj: 0,
        list_index: u32::MAX,
    }
}

fn clear_live_items() {
    LIVE_LIST_OBJ.store(0, Ordering::Release);
    LIVE_LIST_FIELD.store(0, Ordering::Release);
    LIVE_LIST_ROOT_OFF.store(usize::MAX, Ordering::Release);
    if let Ok(mut items) = LIVE_ITEMS.try_lock() {
        for it in items.iter_mut() {
            *it = empty_live_item();
        }
    }
}

#[inline]
fn has_valid_live_list_for_ctx(ctx_hint: usize) -> bool {
    let list_obj = LIVE_LIST_OBJ.load(Ordering::Acquire);
    let root_off = LIVE_LIST_ROOT_OFF.load(Ordering::Acquire);
    if list_obj == 0 || root_off == usize::MAX {
        return false;
    }
    if let Some((_, live_root, _)) = resolve_live_shop_root(ctx_hint) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
            return read_safe::<usize>(live_root + root_off) == Some(list_obj);
        }
    }
    let list_field = LIVE_LIST_FIELD.load(Ordering::Acquire);
    list_field != 0 && read_safe::<usize>(list_field) == Some(list_obj)
}

#[inline]
fn has_valid_live_list() -> bool {
    has_valid_live_list_for_ctx(0)
}

#[inline]
fn item_quality(it: LiveShopItem) -> u8 {
    if it.addr == 0 || it.word_mask == 0 {
        return 0;
    }
    let has_list = is_valid_ptr(it.list_obj) && it.list_index != u32::MAX;
    let has_label_off = (it.word_mask & LABEL_TEXT_WORD_MASK) != 0;
    match (has_list, has_label_off) {
        (true, true) => 4,
        (true, false) => 2,
        (false, true) => 3,
        (false, false) => 1,
    }
}

/// Pure read-only inspection of a candidate `shop_item` struct for any of our unique Body Studio
/// row hashes (`0xBEBE_6010..0xBEBE_6070`). Never mutates global `LIVE_ITEMS`.
fn inspect_shop_item_obj(
    root_hash: u32,
    addr: usize,
    list_obj: usize,
    list_index: u32,
) -> Option<(usize, LiveShopItem)> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut words = [0u32; 64];
    let n_words = if let Some(w64) = read_safe::<[u32; 64]>(addr) {
        words = w64;
        64
    } else if let Some(w16) = read_safe::<[u32; 16]>(addr) {
        words[..16].copy_from_slice(&w16);
        16
    } else {
        return None;
    };

    let mut matched_row: Option<usize> = None;
    let mut word_mask: u64 = 0;
    for wi in 0..n_words {
        if let Some(ri) = row_index_for_hash(words[wi]) {
            match matched_row {
                None => {
                    matched_row = Some(ri);
                    word_mask |= 1u64 << wi;
                }
                Some(prev) if prev == ri => {
                    word_mask |= 1u64 << wi;
                }
                _ => {}
            }
        }
    }
    let ri = matched_row?;
    let hdr = read_safe::<u64>(addr)?;
    Some((
        ri,
        LiveShopItem {
            root_hash,
            is_object: true,
            addr,
            expected_hdr: hdr,
            word_mask,
            list_obj,
            list_index,
        },
    ))
}

/// Pure read-only walk of a single GC script `List<T>` or native script array to collect its
/// matching Body Studio rows without mutating global `LIVE_ITEMS`.
fn collect_script_list_rows(
    root_hash: u32,
    list_ptr: usize,
    depth: u8,
    budget: &mut usize,
    out: &mut [LiveShopItem; MAX_ROWS],
) -> usize {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    *budget -= 1;
    let mut hits = 0usize;
    let record = |out: &mut [LiveShopItem; MAX_ROWS], ri: usize, cand: LiveShopItem| {
        if item_quality(cand) >= item_quality(out[ri]) {
            out[ri] = cand;
        }
    };

    // Layout A (MEASURED LIVE on `SHOP_ROOT`'s `ItemSource` & `CategoryList`):
    // `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`.
    if let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
            && cnt >= 1
            && cnt <= 256
            && cap >= cnt
            && cap <= 512
        {
            let n = (cnt as usize).min(MAX_ROWS);
            let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
                && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
            let candidates: &[usize] = if has_arr_hdr {
                &[elems_ptr + 0x28, elems_ptr]
            } else {
                &[elems_ptr, elems_ptr + 0x28]
            };
            for &data_base in candidates {
                let mut base_hits = 0usize;
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                            if let Some((ri, item)) = inspect_shop_item_obj(root_hash, elem, list_ptr, k as u32) {
                                record(out, ri, item);
                                base_hits += 1;
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for &q in &qs[1..] {
                                        if *budget == 0 {
                                            break;
                                        }
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if let Some((ri, item)) =
                                                inspect_shop_item_obj(root_hash, q, list_ptr, k as u32)
                                            {
                                                record(out, ri, item);
                                                base_hits += 1;
                                            } else {
                                                base_hits += collect_script_list_rows(
                                                    root_hash,
                                                    q,
                                                    depth + 1,
                                                    budget,
                                                    out,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
            }
        }
    }

    // Layout B: Native script array `{ desc, count: u32, cap: u32, ..., elems at +0x28 }`.
    if let (Some(cnt), Some(cap)) = (read_safe::<u32>(list_ptr + 0x08), read_safe::<u32>(list_ptr + 0x0C)) {
        if cnt >= 1 && cnt <= 256 && cap >= cnt && cap <= 512 {
            let n = (cnt as usize).min(MAX_ROWS);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if let Some((ri, item)) = inspect_shop_item_obj(root_hash, elem, list_ptr, k as u32) {
                            record(out, ri, item);
                            hits += 1;
                        } else if let Some(inner) = read_safe::<usize>(elem + 0x08) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&inner) {
                                if let Some((ri, item)) =
                                    inspect_shop_item_obj(root_hash, inner, list_ptr, k as u32)
                                {
                                    record(out, ri, item);
                                    hits += 1;
                                }
                            }
                        }
                    }
                }
            }
            if hits > 0 {
                return hits;
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested array/element pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for &q in &qs[1..] {
                if *budget == 0 {
                    break;
                }
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if let Some((ri, item)) = inspect_shop_item_obj(root_hash, q, list_ptr, u32::MAX) {
                        record(out, ri, item);
                        hits += 1;
                    } else {
                        hits += collect_script_list_rows(root_hash, q, depth + 1, budget, out);
                    }
                }
            }
        }
    }
    hits
}

/// Scans a candidate script UI object or field address for any of our unique Body Studio row
/// hashes (`0xBEBE_6010..0xBEBE_6070`) and records its live address + owning `ItemSource` list/index.
fn scan_and_capture(
    is_object: bool,
    root_hash: u32,
    addr: usize,
    allow_write: bool,
    list_obj: usize,
    list_index: u32,
) -> bool {
    if !is_valid_ptr(addr) {
        return false;
    }
    // Once we have locked onto the live primary `ItemSource` list from `SHOP_ROOT`, never let
    // unrelated `UI_EVENT`/`UI_REPLY`/secondary-list callbacks overwrite `LIVE_ITEMS`!
    if has_valid_live_list() {
        let primary = LIVE_LIST_OBJ.load(Ordering::Acquire);
        if list_obj != primary {
            return false;
        }
    }
    // 1. Direct field match (`RVA_UI_EVENT` pointing right at a `u32` label hash field).
    if !is_object {
        if let Some(w0) = read_safe::<u32>(addr) {
            if let Some(ri) = row_index_for_hash(w0) {
                let ctx = current_script_ctx();
                if ctx != 0 {
                    SHOP_CTX.store(ctx, Ordering::Release);
                }
                let neighbor = read_safe::<u32>(addr + 4).unwrap_or(0) as u64;
                let cand = LiveShopItem {
                    root_hash,
                    is_object: false,
                    addr,
                    expected_hdr: neighbor,
                    word_mask: 1,
                    list_obj,
                    list_index,
                };
                if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                    let prev = items[ri];
                    let prev_live = prev.addr != 0
                        && (!prev.is_object || read_safe::<u64>(prev.addr) == Some(prev.expected_hdr));
                    if !prev_live || item_quality(cand) >= item_quality(prev) {
                        items[ri] = cand;
                    }
                }
                if allow_write {
                    let want_h = current_row_hash(ri);
                    if w0 != want_h {
                        unsafe { (addr as *mut u32).write_unaligned(want_h) };
                    }
                }
                if !LOGGED_FIRST_ROW.swap(true, Ordering::AcqRel) {
                    tracing::info!(
                        "vi_body: captured live Wardrobe field row[{ri}] root={root_hash:#010x} at {addr:#x} (ctx={ctx:#x})"
                    );
                }
                return true;
            }
        }
    }

    // 2. Object / struct scan via pure `inspect_shop_item_obj`.
    let Some((ri, cand)) = inspect_shop_item_obj(root_hash, addr, list_obj, list_index) else {
        return false;
    };
    let ctx = current_script_ctx();
    if ctx != 0 {
        SHOP_CTX.store(ctx, Ordering::Release);
    }
    if let Ok(mut items) = LIVE_ITEMS.try_lock() {
        let prev = items[ri];
        let prev_live = prev.addr != 0
            && (!prev.is_object || read_safe::<u64>(prev.addr) == Some(prev.expected_hdr));
        if !prev_live || item_quality(cand) >= item_quality(prev) {
            items[ri] = cand;
        }
    }
    if allow_write {
        let want_h = current_row_hash(ri);
        for wi in 0..64 {
            if (cand.word_mask & (1u64 << wi)) != 0 {
                let fa = addr + wi * 4;
                if read_safe::<u32>(fa).is_some_and(|cur| cur != want_h && row_index_for_hash(cur) == Some(ri)) {
                    unsafe { (fa as *mut u32).write_unaligned(want_h) };
                }
            }
        }
    }
    if !LOGGED_FIRST_ROW.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body: captured live Wardrobe obj row[{ri}] root={root_hash:#010x} at {addr:#x} (mask={:#x}, list={list_obj:#x}[{list_index}], ctx={ctx:#x})",
            cand.word_mask
        );
    }
    true
}

/// Walks a GC script `List<T>` object (`{+0x00 type, +0x08 elems_ptr, +0x10 count: u32, +0x14 cap: u32}`,
/// measured live on `SHOP_ROOT`'s `CategoryList`) or native script array (`{+0x08 count, +0x0C cap, +0x28 elems[]}`)
/// safely via `ReadProcessMemory` to locate live `shop_item` row objects and their exact `ItemSource` indices.
fn scan_script_list(root_hash: u32, list_ptr: usize, depth: u8, budget: &mut usize, allow_write: bool) -> usize {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    *budget -= 1;
    let mut hits = 0usize;

    // Layout A (MEASURED LIVE on `SHOP_ROOT`'s `cat_list`):
    // `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`.
    if let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
            && cnt >= 1
            && cnt <= 256
            && cap >= cnt
            && cap <= 512
        {
            let n = (cnt as usize).min(MAX_ROWS);
            let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
                && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
            let candidates: &[usize] = if has_arr_hdr {
                &[elems_ptr + 0x28, elems_ptr]
            } else {
                &[elems_ptr, elems_ptr + 0x28]
            };
            for &data_base in candidates {
                let mut base_hits = 0usize;
                // Pass 1: fast direct check of all `0..n` list elements (captures all 33/33 `shop_item`
                // rows immediately without burning scan budget on non-row pointers).
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem)
                            && scan_and_capture(true, root_hash, elem, allow_write, list_ptr, k as u32)
                        {
                            base_hits += 1;
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
                // Pass 2: recurse into nested wrapper/category objects only if direct pass found 0 rows.
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for &q in &qs[1..] {
                                        if *budget == 0 {
                                            break;
                                        }
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if scan_and_capture(true, root_hash, q, allow_write, list_ptr, k as u32) {
                                                base_hits += 1;
                                            } else {
                                                base_hits += scan_script_list(root_hash, q, depth + 1, budget, allow_write);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
            }
        }
    }

    // Layout B: Native script array `{ desc, count: u32, cap: u32, ..., elems at +0x28 }`.
    if let (Some(cnt), Some(cap)) = (read_safe::<u32>(list_ptr + 0x08), read_safe::<u32>(list_ptr + 0x0C)) {
        if cnt >= 1 && cnt <= 256 && cap >= cnt && cap <= 512 {
            let n = (cnt as usize).min(MAX_ROWS);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if scan_and_capture(true, root_hash, elem, allow_write, list_ptr, k as u32) {
                            hits += 1;
                        } else if let Some(inner) = read_safe::<usize>(elem + 0x08) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&inner)
                                && scan_and_capture(true, root_hash, inner, allow_write, list_ptr, k as u32)
                            {
                                hits += 1;
                            }
                        }
                    }
                }
            }
            if hits > 0 {
                return hits;
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested array/element pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for &q in &qs[1..] {
                if *budget == 0 {
                    break;
                }
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if scan_and_capture(true, root_hash, q, allow_write, list_ptr, u32::MAX) {
                        hits += 1;
                    } else {
                        hits += scan_script_list(root_hash, q, depth + 1, budget, allow_write);
                    }
                }
            }
        }
    }
    hits
}

/// Pure read-only inspection of a candidate `shop_item` struct for one of our 9 Body Studio
/// category hashes (`TXT_CAT_BASE..TXT_CAT_BASE + 9`).
fn inspect_category_item_obj(addr: usize) -> Option<StudioCategory> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut words = [0u32; 64];
    let n_words = if let Some(w64) = read_safe::<[u32; 64]>(addr) {
        words = w64;
        64
    } else if let Some(w16) = read_safe::<[u32; 16]>(addr) {
        words[..16].copy_from_slice(&w16);
        16
    } else {
        return None;
    };
    for &w in &words[..n_words] {
        if let Some(cat) = StudioCategory::from_hash(w) {
            return Some(cat);
        }
    }
    None
}

/// Pure read-only walk of a single GC script `List<T>`, native script array, or nested
/// `SHOP_ROOT` container wrapper (matching `collect_script_list_rows`'s Pass 1 / Pass 2 /
/// Layout B / Fallback traversal) to count how many distinct Body Studio category hashes
/// (`0xBEBE_9010..=0xBEBE_9018`) it contains.
fn collect_script_list_category_mask(list_ptr: usize, depth: u8, budget: &mut usize) -> u16 {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    *budget -= 1;
    let mut mask = 0u16;

    // Layout A: `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`.
    if let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
            && cnt >= 1
            && cnt <= 256
            && cap >= cnt
            && cap <= 512
        {
            let n = (cnt as usize).min(64);
            let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
                && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
            let candidates: &[usize] = if has_arr_hdr {
                &[elems_ptr + 0x28, elems_ptr]
            } else {
                &[elems_ptr, elems_ptr + 0x28]
            };
            for &data_base in candidates {
                let mut base_mask = 0u16;
                // Pass 1: direct list elements.
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                            if let Some(cat) = inspect_category_item_obj(elem) {
                                base_mask |= 1u16 << cat.index();
                            }
                        }
                    }
                }
                if base_mask != 0 {
                    return base_mask;
                }
                // Pass 2: recurse into nested wrapper/category objects (`SHOP_ROOT + 0x110`).
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for &q in &qs[1..] {
                                        if *budget == 0 {
                                            break;
                                        }
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if let Some(cat) = inspect_category_item_obj(q) {
                                                base_mask |= 1u16 << cat.index();
                                            } else {
                                                base_mask |= collect_script_list_category_mask(
                                                    q,
                                                    depth + 1,
                                                    budget,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if base_mask != 0 {
                    return base_mask;
                }
            }
        }
    }

    // Layout B: Native script array `{ desc, count: u32, cap: u32, ..., elems at +0x28 }`.
    if let (Some(cnt), Some(cap)) = (
        read_safe::<u32>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x0C),
    ) {
        if cnt >= 1 && cnt <= 256 && cap >= cnt && cap <= 512 {
            let n = (cnt as usize).min(64);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if let Some(cat) = inspect_category_item_obj(elem) {
                            mask |= 1u16 << cat.index();
                        } else if let Some(inner) = read_safe::<usize>(elem + 0x08) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&inner) {
                                if let Some(cat) = inspect_category_item_obj(inner) {
                                    mask |= 1u16 << cat.index();
                                }
                            }
                        }
                    }
                }
            }
            if mask != 0 {
                return mask;
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested `ItemSource` wrapper pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for &q in &qs[1..] {
                if *budget == 0 {
                    break;
                }
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if let Some(cat) = inspect_category_item_obj(q) {
                        mask |= 1u16 << cat.index();
                    } else {
                        mask |= collect_script_list_category_mask(q, depth + 1, budget);
                    }
                }
            }
        }
    }
    mask
}

/// Both wardrobe roots expose the current ItemSource wrapper at SHOP_ROOT + 0x110.
/// A cached list can be reused in place by a store. Only fresh, indexed rows from
/// the current source can authorize an edit, never cached labels or a focus pointer.
fn slider_category_at_root(root: usize, catalog: u32, slot: CharacterSlot) -> Option<StudioCategory> {
    let expected = if slot.is_male() { CAT_WARDROBE_JASON } else { CAT_WARDROBE_LUCIA };
    if catalog != expected || !is_valid_ptr(root) {
        return None;
    }
    let source = read_safe::<usize>(root + 0x110)?;
    let mut items = [empty_live_item(); MAX_ROWS];
    let mut budget = 4096;
    if collect_script_list_rows(SHOP_ROOT, source, 0, &mut budget, &mut items) < 2 {
        return None;
    }
    let mut first = None;
    let mut confirmed = None;
    for (i, item) in items.iter().enumerate() {
        if item.addr == 0 || item.list_index == u32::MAX {
            continue;
        }
        let cat = row_category(*rows_for_slot(slot).get(i)?);
        let (first_cat, list, index) = *first.get_or_insert((cat, item.list_obj, item.list_index));
        if cat != first_cat || list != item.list_obj {
            return None;
        }
        if item.list_index != index {
            confirmed = Some(cat);
        }
    }
    confirmed
}

fn live_slider_category(ctx: usize, slot: CharacterSlot) -> Option<StudioCategory> {
    let (_, root, _) = resolve_live_shop_root(ctx)?;
    slider_category_at_root(root, LAST_CATALOG.load(Ordering::Acquire), slot)
}

/// Captures `SHOP_ROOT` list updates from `0x044D_1230` (op=5), `0x044D_13A0` (op=1), and `0x044D_14C0` (op=2).
extern "C" fn on_ui_list_cb(root_hash: u32, list_obj: usize, index: u32, op: u32) {
    if IN_OUR_REFRESH.with(|f| f.get()) || !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }
    if root_hash == 0 || !is_valid_ptr(list_obj) {
        return;
    }
    if root_hash == SHOP_ROOT {
        let ctx = current_script_ctx();
        if ctx != 0 {
            SHOP_CTX.store(ctx, Ordering::Release);
        }
    }
    let mut budget = 160usize;
    let found = scan_script_list(root_hash, list_obj, 0, &mut budget, true);
    if found >= 2 {
        if root_hash == SHOP_ROOT {
            LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
        }
        tracing::info!(
            "vi_body: captured {found} live Wardrobe row(s) via UI list op={op} root={root_hash:#010x} list={list_obj:#x}"
        );
        return;
    }
    if root_hash == SHOP_ROOT {
        let mut cat_budget = 48usize;
        let cat_mask = collect_script_list_category_mask(list_obj, 0, &mut cat_budget);
        if cat_mask.count_ones() >= 2 {
            LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
            return;
        }
    }
    if root_hash == SHOP_ROOT
        && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_LIST_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let q = read_safe::<[u64; 6]>(list_obj).unwrap_or([0; 6]);
        tracing::info!(
            "vi_body [probe ui_list op={op} idx={index}]: list={list_obj:#x} q=[{:x} {:x} {:x} {:x} {:x} {:x}]",
            q[0], q[1], q[2], q[3], q[4], q[5]
        );
    }
}

/// Looks up `SHOP_ROOT` (`0x37A2_5411`) directly in the game's global UI binding manager
/// (`[base + 0x09E2_4DA8]`, verified from `0x140787A40` / `0x140787B50` / `0x1456B6C80`),
/// reads the GC-tracked handle at `binding + 0x4C0` (`ScriptRootNode + 0x4C8`, verified from
/// `0x141CB7F30` & `0x1459D443C`), and resolves its **current live GC address** via
/// `0x141541024..0x14154104C` using `ReadProcessMemory` exclusively.
/// Immune to GC heap compaction / object movement!
pub(crate) fn resolve_live_shop_root(ctx_hint: usize) -> Option<(usize, usize, u32)> {
    let b = base();
    if b == 0 {
        return None;
    }
    let ui_mgr = read_safe::<usize>(b + RVA_UI_MGR_PTR)?;
    if !is_valid_ptr(ui_mgr) {
        return None;
    }
    let num_groups = read_safe::<u32>(ui_mgr + 0x18)? as usize;
    let table = read_safe::<usize>(ui_mgr + 0x20)?;
    if num_groups == 0 || num_groups > 1024 || !is_valid_ptr(table) {
        return None;
    }
    let mut binding = 0usize;
    for g in 0..num_groups {
        let group = table + g * 0x190;
        let Some(ctrl) = read_safe::<[u8; 16]>(group) else {
            break;
        };
        for s in 0..16 {
            if (ctrl[s] & 0x80) == 0 {
                let entry = group + 0x10 + s * 0x18;
                if read_safe::<u32>(entry) == Some(SHOP_ROOT) {
                    binding = read_safe::<usize>(entry + 0x08).unwrap_or(0);
                    break;
                }
            }
        }
        if binding != 0 {
            break;
        }
    }
    if !is_valid_ptr(binding) {
        return None;
    }
    let gc_handle = read_safe::<u32>(binding + 0x4C0)?;
    if (gc_handle & 0x8000_0000) == 0 {
        return None;
    }
    let ctx = if ctx_hint != 0 {
        ctx_hint
    } else {
        let sc = SHOP_CTX.load(Ordering::Acquire);
        if sc != 0 { sc } else { current_script_ctx() }
    };
    if !is_valid_ptr(ctx) {
        return Some((binding, 0, gc_handle));
    }
    let kind = (gc_handle & 0x0F) as usize;
    let idx = ((gc_handle >> 4) & 0xFFFF) as usize;
    let tbl_off = 0x1590 + kind * 0x40;
    let table_ptr = read_safe::<usize>(ctx + tbl_off)?;
    let stride = read_safe::<u32>(ctx + tbl_off + 0x0C)? as usize;
    if !is_valid_ptr(table_ptr) || stride == 0 || stride > 64 {
        return Some((binding, 0, gc_handle));
    }
    let raw = read_safe::<u64>(table_ptr + idx * stride)?;
    let live_root = (raw & 0x00FF_FFFF_FFFF_FFFF) as usize;
    Some((binding, live_root, gc_handle))
}

/// Resolves the **current live GC address** of `SHOP_ROOT` (`shop_controller_menu`) directly from
/// the game's global UI binding table (`RVA_UI_MGR_PTR`), scores each candidate list independently,
/// and commits **only** the winning primary `ItemSource` list (`mask & 0x400` at `+0x28`) into
/// `LIVE_ITEMS`. 100% read-only (`ReadProcessMemory`, never mutates `LIVE_ITEMS` mid-walk).
fn rescan_shop_root_for_rows(ctx_hint: usize, trigger_redraw: bool) -> usize {
    let resolved = resolve_live_shop_root(ctx_hint);
    let (binding, live_root, gc_handle) = resolved.unwrap_or((0, 0, 0));
    let (active_slot, active_cat) = SESSION
        .try_lock()
        .map(|s| (s.active_slot, s.active_category))
        .unwrap_or((CharacterSlot::Lucia, None));
    let active_len = active_cat
        .map(|c| category_global_indices(active_slot, c).len())
        .unwrap_or_else(|| rows_for_slot(active_slot).len());
    let mut found = 0usize;
    let mut budget = 4096usize;
    let mut best_score = 0usize;
    let mut best_unique = 0usize;
    let mut best_label_hits = 0usize;
    let mut best_list_obj = 0usize;
    let mut best_list_field = 0usize;
    let mut best_list_off = usize::MAX;
    let mut best_rows = [empty_live_item(); MAX_ROWS];

    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
        // Walk every pointer-sized field of `live_root` (`+0x00 .. +0xC00`).
        for off in (0..0xC00).step_by(8) {
            if budget == 0 {
                break;
            }
            let field_addr = live_root + off;
            if let Some(p) = read_safe::<usize>(field_addr) {
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                    let mut cand = [empty_live_item(); MAX_ROWS];
                    // Only inspect actual script lists (`ItemSource`), NEVER single cached
                    // `LastFocusedItem` / preview pointers on `SHOP_ROOT` (which stay stale after
                    // switching back to OUTFITS or other clothing tabs!).
                    let sub_hits = collect_script_list_rows(SHOP_ROOT, p, 0, &mut budget, &mut cand);
                    if sub_hits >= 2 {
                        found += sub_hits;
                        let mut unique = 0usize;
                        let mut list_hits = 0usize;
                        let mut label_list_hits = 0usize;
                        for it in &cand {
                            if it.addr != 0 {
                                unique += 1;
                                if is_valid_ptr(it.list_obj) && it.list_index != u32::MAX {
                                    list_hits += 1;
                                    if (it.word_mask & LABEL_TEXT_WORD_MASK) != 0 {
                                        label_list_hits += 1;
                                    }
                                }
                            }
                        }
                        if list_hits >= 2 && unique >= 2 {
                            let score = label_list_hits * 10_000 + list_hits * 100 + unique;
                            if score > best_score {
                                best_score = score;
                                best_unique = unique;
                                best_label_hits = label_list_hits;
                                best_list_obj = p;
                                best_list_field = field_addr;
                                best_list_off = off;
                                best_rows = cand;
                            }
                            if active_cat.is_some() && label_list_hits >= active_len {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if best_list_obj != 0 && best_unique >= 2 {
        LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
        if let Ok(mut items) = LIVE_ITEMS.try_lock() {
            *items = best_rows;
        }
        LIVE_LIST_OBJ.store(best_list_obj, Ordering::Release);
        LIVE_LIST_FIELD.store(best_list_field, Ordering::Release);
        LIVE_LIST_ROOT_OFF.store(best_list_off, Ordering::Release);
    }

    if best_list_obj != 0 && best_unique >= 2 {
        if !LOGGED_RESCAN_SUMMARY.swap(true, Ordering::AcqRel) {
            tracing::info!(
                "vi_body: live SHOP_ROOT={live_root:#x} (binding={binding:#x}, handle={gc_handle:#x}) -> captured {best_unique}/{active_len} live row(s) (label_0x28={best_label_hits}, hits={found}, ItemSource={best_list_obj:#x} at field={best_list_field:#x})"
            );
        }
        if trigger_redraw {
            NEED_SHOP_REDRAW.store(true, Ordering::Release);
        }
    } else if !LOGGED_RESCAN_DUMP.swap(true, Ordering::AcqRel) {
        let mut diag = format!(
            "binding={binding:#x} handle={gc_handle:#x} live_root={live_root:#x} shop_ctx={:#x}",
            SHOP_CTX.load(Ordering::Relaxed)
        );
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
            let mut lists = Vec::new();
            for off in (0..0xC00).step_by(8) {
                if let Some(p) = read_safe::<usize>(live_root + off) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                        if let (Some(ep), Some(c), Some(cap)) = (
                            read_safe::<usize>(p + 0x08),
                            read_safe::<u32>(p + 0x10),
                            read_safe::<u32>(p + 0x14),
                        ) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&ep)
                                && c >= 1
                                && c <= 256
                                && cap >= c
                                && cap <= 512
                            {
                                let first_el = read_safe::<usize>(ep + 0x28)
                                    .filter(|x| (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(x))
                                    .or_else(|| read_safe::<usize>(ep))
                                    .unwrap_or(0);
                                let fw = read_safe::<[u32; 8]>(first_el).unwrap_or([0; 8]);
                                lists.push(format!(
                                    "+{off:#x}:{p:#x}(c={c},ep={ep:#x},e0={first_el:#x}:[{:08x},{:08x},{:08x},{:08x},{:08x},{:08x}])",
                                    fw[0], fw[1], fw[2], fw[3], fw[4], fw[5]
                                ));
                            }
                        }
                    }
                }
            }
            diag.push_str(&format!(" live_lists={lists:?}"));
        }
        tracing::info!("vi_body [live rescan diag]: {diag}");
    }
    if best_list_obj != 0 && best_unique >= 2 {
        best_unique
    } else {
        0
    }
}

/// Checks whether the Xbox title's live `SHOP_ROOT` currently displays our 9-category
/// Body Studio top menu (`>= 2` distinct `0xBEBE_9010..=0xBEBE_9018` items in a live list).
fn live_shop_root_shows_category_menu(ctx_hint: usize) -> bool {
    let Some((_, live_root, _)) = resolve_live_shop_root(ctx_hint) else {
        return false;
    };
    if !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
        return false;
    }
    let mut budget = 2048usize;
    for off in (0..0xC00).step_by(8) {
        if budget == 0 {
            break;
        }
        if let Some(p) = read_safe::<usize>(live_root + off) {
            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                let mask = collect_script_list_category_mask(p, 0, &mut budget);
                if mask.count_ones() >= 2 {
                    LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
                    return true;
                }
            }
        }
    }
    false
}

/// Authoritative ground-truth inspection of `SHOP_ROOT`: distinguishes whether the screen is
/// currently showing Body Studio's 9-category menu, a specific category's slider rows (`>= 2`
/// live `0xBEBE_9400..0xBEBE_95FF` rows, supporting 3-row `Character Swap`), or another menu.
fn detect_live_body_shop_view(ctx_hint: usize) -> BodyShopView {
    let active_slot = SESSION
        .try_lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    if !is_wardrobe_catalog(LAST_CATALOG.load(Ordering::Acquire)) {
        return BodyShopView::None;
    }
    if let Some(cat) = live_slider_category(ctx_hint, active_slot) {
        return BodyShopView::SliderRows(cat);
    }
    if live_shop_root_shows_category_menu(ctx_hint) {
        return BodyShopView::CategoryMenu;
    }
    BodyShopView::None
}

/// Computes the exact visible tab bar index of `"Body Studio"` from the live `CategoryList`
/// visible tab count and the number of visible tabs following `TXT_TAB_BODY` in `wn.kids`.
/// - Jason (`0x5843_69CB`): 0 trailing tabs -> `vis_count - 1` (e.g. `6 - 1 = 5`).
/// - Lucia (`0xD1F7_F979`) with Mandy & Vicki ON: 1 trailing tab -> `vis_count - 2` (e.g. `8 - 2 = 6`).
/// - Lucia (`0xD1F7_F979`) with Mandy & Vicki OFF: 0 trailing tabs -> `vis_count - 1` (e.g. `7 - 1 = 6`).
#[inline]
fn compute_visible_body_tab_idx(vis_count: u32, trailing_after_body: u32) -> u32 {
    if vis_count > trailing_after_body {
        vis_count - 1 - trailing_after_body
    } else {
        u32::MAX
    }
}

/// Checks whether a live `CategoryList` (`fwuiDynamicList`, measured live as
/// `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`) contains a
/// specific tab hash (e.g. `TXT_TAB_BODY = 0xBEBE_6000`), distinguishing the Safehouse Wardrobe
/// top-level tab bar from clothing sub-filter bars, Barber Shops, Hair Salons, and Clothing Stores.
///
/// Tightly bounds each per-element scan (`<= 96` bytes) so small adjacent GC elements never bleed
/// into neighboring heap objects.
fn cat_list_contains_hash(cat_list: usize, target_hash: u32) -> bool {
    let Some(cl) = read_safe::<[u64; 4]>(cat_list) else {
        return false;
    };
    let elems_ptr = cl[1] as usize;
    let cnt = (cl[2] & 0xFFFF_FFFF) as usize;
    let cap = ((cl[2] >> 32) & 0xFFFF_FFFF) as usize;
    if !(2..=16).contains(&cnt)
        || cap < cnt
        || cap > 512
        || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
    {
        return false;
    }
    let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| (x as usize) >= cnt && x <= 512)
        && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| (c as usize) >= cnt && c <= 512);
    let bases: [usize; 2] = if has_arr_hdr {
        [elems_ptr + 0x28, elems_ptr]
    } else {
        [elems_ptr, elems_ptr + 0x28]
    };
    for data_base in bases {
        for k in 0..cnt {
            if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                    if let Some(dws) = read_safe::<[u32; 24]>(elem) {
                        if dws.contains(&target_hash) {
                            return true;
                        }
                    } else if let Some(dws) = read_safe::<[u32; 16]>(elem) {
                        if dws.contains(&target_hash) {
                            return true;
                        }
                    }
                    if let Some(qs) = read_safe::<[usize; 6]>(elem) {
                        for &q in &qs[1..] {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                if let Some(dws) = read_safe::<[u32; 24]>(q) {
                                    if dws.contains(&target_hash) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

/// Captures live Wardrobe row fields & `CategoryList`/`ItemSource` pointers from `RVA_UI_EVENT`
/// (`0x056B_6B10`, field refresh).
extern "C" fn on_ui_event_cb(rdx: usize, r8: usize) {
    if IN_OUR_REFRESH.with(|f| f.get()) {
        return;
    }
    let Some(root_hash) = read_safe::<u32>(rdx) else {
        return;
    };
    if root_hash == 0 {
        return;
    }
    if root_hash == 0xAAE9_639C {
        crate::accessory_guard::note_weapon_wheel_ui();
    } else if root_hash == SHOP_ROOT {
        crate::accessory_guard::note_shop_ui();
    }
    let mut in_w = IN_WARDROBE.load(Ordering::Relaxed);
    if in_w && scan_and_capture(false, root_hash, r8, true, 0, u32::MAX) {
        return;
    }
    if root_hash != SHOP_ROOT {
        return;
    }
    // Detect `StartCategoryIndex / CategoryListVisible / CategoryList` block (`wardrobe.rs:1817-1823`).
    // Sync the exact visible tab bar count & deterministic `Body Studio` visible tab index!
    if let Some(w) = read_safe::<[u32; 4]>(r8) {
        let tab_idx = w[0];
        let vis = (w[1] & 0xFF) as u8;
        let en = ((w[1] >> 8) & 0xFF) as u8;
        let cat_list = (w[2] as usize) | ((w[3] as usize) << 32);
        if tab_idx < 32 && vis <= 1 && en <= 1 && (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&cat_list) {
            if let Some(cl) = read_safe::<[u64; 4]>(cat_list) {
                let vis_count = (cl[2] & 0xFFFF_FFFF) as usize;
                if vis_count == 0 {
                    // Backing out of a nested clothing subcategory (e.g. Tops / Accessories) emits
                    // a transient `vis=0, vis_count=0` CategoryList while `SHOP_ROOT` is still
                    // alive! Mark tab bar hidden, and ONLY clear `in_wardrobe` when `SHOP_ROOT`
                    // itself is actually gone (menu truly closed).
                    wardrobe_naked::set_tab_bar_visible(false);
                    if let Ok(mut s) = SESSION.try_lock() {
                        s.tab_bar_visible = false;
                    }
                    let shop_still_live =
                        resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
                    if !shop_still_live && in_w && !SESSION.try_lock().is_ok_and(|s| s.on_body_tab) {
                        IN_WARDROBE.store(false, Ordering::Release);
                        if let Ok(mut s) = SESSION.try_lock() {
                            s.in_wardrobe = false;
                        }
                    }
                    return;
                }
                if (1..=16).contains(&vis_count) {
                    let last_cat = LAST_CATALOG.load(Ordering::Acquire);
                    let non_wardrobe_cat = is_non_wardrobe_catalog_active(last_cat);
                    let session_in_w = SESSION.try_lock().is_ok_and(|s| s.in_wardrobe);
                    let mut active_in_w = !non_wardrobe_cat && (in_w || session_in_w);
                    // Self-heal if `in_wardrobe` ever drifted false while the live Safehouse
                    // Wardrobe tab bar (literally containing our `TXT_TAB_BODY` tab) is onscreen.
                    if !active_in_w && !non_wardrobe_cat && vis == 1 && (2..=16).contains(&vis_count) {
                        let cur_slot = active_player_slot();
                        let tree_injected = TREE
                            .try_lock()
                            .is_ok_and(|t| if cur_slot.is_male() { t.jason.injected } else { t.lucia.injected });
                        if tree_injected && cat_list_contains_hash(cat_list, TXT_TAB_BODY) {
                            active_in_w = true;
                            LAST_CATALOG.store(
                                if cur_slot.is_male() { CAT_WARDROBE_JASON } else { CAT_WARDROBE_LUCIA },
                                Ordering::Release,
                            );
                            tracing::info!(
                                "vi_body [self-heal]: restored in_wardrobe from live CategoryList (tab={tab_idx} vis_count={vis_count})"
                            );
                        }
                    }
                    if non_wardrobe_cat && !active_in_w {
                        return;
                    }
                    if active_in_w {
                        let cur_slot = active_player_slot();
                        if !in_w {
                            let now = crate::now_ms();
                            IN_WARDROBE.store(true, Ordering::Release);
                            in_w = true;
                            if let Ok(mut s) = SESSION.try_lock() {
                                s.in_wardrobe = true;
                                s.tab_bar_visible = vis != 0;
                                s.wardrobe_gone_checks = 0;
                                if s.wardrobe_opened_ms == 0 {
                                    s.wardrobe_opened_ms = now;
                                }
                                if !s.on_body_tab {
                                    s.active_slot = cur_slot;
                                    if tab_idx < vis_count as u32 {
                                        s.cur_tab = tab_idx;
                                    }
                                }
                            }
                            refresh_all_labels(now);
                        } else if let Ok(mut s) = SESSION.try_lock() {
                            s.tab_bar_visible = vis != 0;
                            s.wardrobe_gone_checks = 0;
                            if !s.on_body_tab {
                                if s.active_slot != cur_slot {
                                    s.active_slot = cur_slot;
                                }
                                if vis == 1 && tab_idx < vis_count as u32 {
                                    s.cur_tab = tab_idx;
                                }
                            }
                        }
                        // Only treat `cat_list` as containing `Body Studio` when `TXT_TAB_BODY` is
                        // actually present in this live CategoryList! Clothing sub-menus (e.g.
                        // Tops/Bottoms 3-tab filter bars) do NOT contain `TXT_TAB_BODY`, so
                        // `resolved_body_idx` MUST stay `u32::MAX` there to avoid hijacking clicks.
                        // When `TXT_TAB_BODY` IS present, compute the deterministic visible tab
                        // index from `wn.num_kids` and `raw_body_tab_idx` (e.g. Jason 5, Lucia 6).
                        let has_body_tab = vis_count >= 2 && cat_list_contains_hash(cat_list, TXT_TAB_BODY);
                        let (resolved_body_idx, trailing) = if has_body_tab {
                            if let Ok(t) = TREE.try_lock() {
                                let r = if cur_slot.is_male() { &t.jason } else { &t.lucia };
                                if r.injected && r.raw_body_tab_idx != u32::MAX {
                                    let live_num_kids = if is_valid_ptr(r.wardrobe_node) {
                                        read_safe::<u16>(r.wardrobe_node + 0x20)
                                            .map(u32::from)
                                            .unwrap_or(r.raw_total_tabs)
                                    } else {
                                        r.raw_total_tabs
                                    };
                                    let tr = live_num_kids.saturating_sub(r.raw_body_tab_idx + 1);
                                    (compute_visible_body_tab_idx(vis_count as u32, tr), tr)
                                } else {
                                    (u32::MAX, 0)
                                }
                            } else {
                                (u32::MAX, 0)
                            }
                        } else {
                            (u32::MAX, 0)
                        };
                        let sig = ((vis_count as u64) << 32)
                            | ((trailing as u64) << 16)
                            | (resolved_body_idx as u64 & 0xFFFF);
                        if LAST_CATLIST_SIG.swap(sig, Ordering::AcqRel) != sig {
                            tracing::info!(
                                "vi_body: live CategoryList slot={} vis_count={vis_count} body_tab_idx={resolved_body_idx} trailing={trailing}",
                                cur_slot.display_name(),
                            );
                        }
                        if let Ok(mut t) = TREE.try_lock() {
                            t.total_tabs = vis_count as u32;
                            t.body_tab_idx = resolved_body_idx;
                        }
                    }
                }
            }
            if !in_w {
                return;
            }
            let ctx = current_script_ctx();
            if ctx != 0 {
                SHOP_CTX.store(ctx, Ordering::Release);
            }
            wardrobe_naked::set_tab_bar_visible(vis != 0);
            if tab_idx == 0 && vis == 1 {
                wardrobe_naked::on_outfits_visible(crate::now_ms());
            }
            let mut budget = 160usize;
            let mut found = scan_script_list(root_hash, cat_list, 0, &mut budget, true);
            if found == 0 {
                if let Some(win) = read_safe::<[usize; 16]>(r8.saturating_sub(0x20)) {
                    for &p in &win {
                        if budget == 0 {
                            break;
                        }
                        if p != cat_list && (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                            found += scan_script_list(root_hash, p, 0, &mut budget, true);
                        }
                    }
                }
            }
            if found > 0 {
                LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
            }
            if found == 0
                && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
                && PROBE_EVENT_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
            {
                let cl = read_safe::<[u64; 6]>(cat_list).unwrap_or([0; 6]);
                tracing::info!(
                    "vi_body [probe ui_event SHOP_ROOT cat_list]: r8={r8:#x} tab={tab_idx} vis={vis} en={en} cat_list={cat_list:#x} cl=[{:x} {:x} {:x} {:x} {:x} {:x}] ctx={ctx:#x}",
                    cl[0], cl[1], cl[2], cl[3], cl[4], cl[5]
                );
            }
            return;
        }
    }
    if !in_w {
        return;
    }
    let ctx = current_script_ctx();
    if ctx != 0 {
        SHOP_CTX.store(ctx, Ordering::Release);
    }
    // Check if `r8` itself holds a pointer to a GC script list or row object.
    if let Some(ptr) = read_safe::<usize>(r8) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&ptr) {
            let mut budget = 64usize;
            if scan_and_capture(true, root_hash, ptr, true, 0, u32::MAX)
                || scan_script_list(root_hash, ptr, 0, &mut budget, true) > 0
            {
                LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
                return;
            }
        }
    }
    if !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_EVENT_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let w = read_safe::<[u32; 8]>(r8).unwrap_or([0; 8]);
        tracing::info!(
            "vi_body [probe ui_event SHOP_ROOT]: r8={r8:#x} ctx={ctx:#x} w0..8=[{:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x}]",
            w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]
        );
    }
}

/// Captures live `shop_item` GC objects from `RVA_UI_REPLY` (`0x0230_C540`, whole-object refresh).
extern "C" fn on_ui_reply_cb(rdx: usize, r8: usize) {
    if IN_OUR_REFRESH.with(|f| f.get()) || !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }
    let Some(root_hash) = read_safe::<u32>(rdx) else {
        return;
    };
    if root_hash == 0 {
        return;
    }
    if scan_and_capture(true, root_hash, r8, true, 0, u32::MAX) {
        return;
    }
    if root_hash == SHOP_ROOT
        && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_REPLY_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let ctx = current_script_ctx();
        let w = read_safe::<[u32; 12]>(r8).unwrap_or([0; 12]);
        tracing::info!(
            "vi_body [probe ui_reply SHOP_ROOT]: r8={r8:#x} ctx={ctx:#x} w0..12=[{:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x}]",
            w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7], w[8], w[9], w[10], w[11]
        );
    }
}

/// Runs directly inside `wardrobe_studio::tick()` (`scrThread::UpdateAll`, proven live script
/// thread with GC context `ctx != 0`) under the recursive natives lock (`0x140004B40`/`0x144D9DAB0`)
/// to patch each dirty `shop_item`'s ping-pong `LabelText` hash (`+0x28`) and push live updates to
/// Scaleform via `RVA_UI_REFRESH_FIELD` (`0x1444D1200`), `RVA_UI_REFRESH_OBJECT` (`0x1444D11D0`),
/// and `RVA_UI_LIST_CHANGED` (`0x1444D1230`, `CollectionChanged op=5 ItemChanged`).
fn flush_live_shop_redraw() {
    if IN_FLUSH_REDRAW.with(|f| f.get()) || !NEED_SHOP_REDRAW.load(Ordering::Acquire) {
        return;
    }
    let cur_ctx = current_script_ctx();
    if cur_ctx == 0 {
        return;
    }
    let b = base();
    if b == 0 || !HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed) {
        return;
    }
    let can_field = HAVE_REFRESH_FIELD.load(Ordering::Relaxed);
    let can_obj = HAVE_REFRESH_OBJECT.load(Ordering::Relaxed);
    let can_list = HAVE_LIST_CHANGED.load(Ordering::Relaxed);
    if !can_field && !can_obj && !can_list {
        NEED_SHOP_REDRAW.store(false, Ordering::Release);
        return;
    }

    let Ok(items_copy) = LIVE_ITEMS.try_lock().map(|g| *g) else {
        return;
    };
    let latest_texts = LAST_ROW_TEXT
        .try_lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    if !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }

    let mut refreshed = 0usize;
    let mut list_notified = 0usize;
    let mut any_dirty = false;
    let mut any_unwritten = false;
    let captured_count;
    IN_FLUSH_REDRAW.with(|f| f.set(true));
    IN_OUR_REFRESH.with(|f| f.set(true));
    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_NATIVES_LOCK_FN);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_NATIVES_UNLOCK_FN);
        lock(b + RVA_NATIVES_LOCK_OBJ);

        // Re-resolve live GC `shop_item` addresses right under the natives lock if the owning
        // `ItemSource` list moved/changed OR any dirty row wasn't captured with a valid `list_obj` yet!
        let list_stale = !has_valid_live_list_for_ctx(cur_ctx);
        let need_fresh_scan = list_stale
            || (0..MAX_ROWS).any(|i| {
                if !ROW_DIRTY[i].load(Ordering::Acquire) {
                    return false;
                }
                any_dirty = true;
                let item = items_copy[i];
                item.addr == 0
                    || !is_valid_ptr(item.list_obj)
                    || item.list_index == u32::MAX
                    || (item.is_object
                        && (read_safe::<u64>(item.addr) != Some(item.expected_hdr)
                            || !(0..64).any(|wi| {
                                (item.word_mask & (1u64 << wi)) != 0
                                    && read_safe::<u32>(item.addr + wi * 4)
                                        .and_then(row_index_for_hash)
                                        == Some(i)
                            })))
                    || (!item.is_object
                        && read_safe::<u32>(item.addr).and_then(row_index_for_hash) != Some(i))
            });
        let active_items = if need_fresh_scan {
            let now = crate::now_ms();
            let prev_ms = LAST_RESCAN_MS.load(Ordering::Relaxed);
            if now.saturating_sub(prev_ms) >= 60 {
                LAST_RESCAN_MS.store(now, Ordering::Relaxed);
                let _ = rescan_shop_root_for_rows(cur_ctx, false);
            }
            LIVE_ITEMS.try_lock().map(|g| *g).unwrap_or(items_copy)
        } else {
            items_copy
        };
        captured_count = active_items.iter().filter(|it| it.addr != 0).count();

        for i in 0..MAX_ROWS {
            if !ROW_DIRTY[i].load(Ordering::Acquire) {
                continue;
            }
            any_dirty = true;
            let item = active_items[i];
            if item.addr == 0 || item.word_mask == 0 || item.root_hash == 0 {
                any_unwritten = true;
                continue;
            }
            let ha = TXT_ROW_BASE_A + i as u32;
            let hb = TXT_ROW_BASE_B + i as u32;
            let mut wrote_any = false;
            if item.is_object {
                if read_safe::<u64>(item.addr) != Some(item.expected_hdr) {
                    any_unwritten = true;
                    continue;
                }
                let mut cur_field_h = None;
                for wi in 0..64 {
                    if (item.word_mask & (1u64 << wi)) == 0 {
                        continue;
                    }
                    if let Some(h) = read_safe::<u32>(item.addr + wi * 4) {
                        if row_index_for_hash(h) == Some(i) {
                            cur_field_h = Some(h);
                            break;
                        }
                    }
                }
                let Some(cur_h) = cur_field_h else {
                    any_unwritten = true;
                    continue;
                };
                let new_h = if cur_h == ha { hb } else { ha };
                if let Some(lbl) = latest_texts.get(i) {
                    if !lbl.is_empty() {
                        set_local_label(new_h, lbl);
                        if new_h != ha {
                            set_local_label(ha, lbl);
                        }
                    }
                }
                ROW_HASH[i].store(new_h, Ordering::Release);

                for wi in 0..64 {
                    if (item.word_mask & (1u64 << wi)) == 0 {
                        continue;
                    }
                    let field_addr = item.addr + wi * 4;
                    if read_safe::<u32>(field_addr).and_then(row_index_for_hash) == Some(i) {
                        (field_addr as *mut u32).write_unaligned(new_h);
                        if can_field {
                            let f: extern "win64" fn(u32, usize) =
                                std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                            f(item.root_hash, field_addr);
                        }
                        wrote_any = true;
                    }
                }
                if wrote_any && can_obj {
                    let f: extern "win64" fn(u32, usize) =
                        std::mem::transmute(b + RVA_UI_REFRESH_OBJECT);
                    f(item.root_hash, item.addr);
                }
            } else {
                let cur_h = read_safe::<u32>(item.addr);
                let ok_hash = cur_h.and_then(row_index_for_hash) == Some(i);
                let ok_nbr = read_safe::<u32>(item.addr + 4) == Some(item.expected_hdr as u32);
                if ok_hash && ok_nbr {
                    let new_h = if cur_h == Some(ha) { hb } else { ha };
                    if let Some(lbl) = latest_texts.get(i) {
                        if !lbl.is_empty() {
                            set_local_label(new_h, lbl);
                            if new_h != ha {
                                set_local_label(ha, lbl);
                            }
                        }
                    }
                    ROW_HASH[i].store(new_h, Ordering::Release);
                    (item.addr as *mut u32).write_unaligned(new_h);
                    if can_field {
                        let f: extern "win64" fn(u32, usize) =
                            std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                        f(item.root_hash, item.addr);
                    }
                    wrote_any = true;
                }
            }
            if wrote_any {
                ROW_DIRTY[i].store(false, Ordering::Release);
                refreshed += 1;
                if can_list && is_valid_ptr(item.list_obj) && item.list_index != u32::MAX {
                    let f: extern "win64" fn(u32, usize, u32) =
                        std::mem::transmute(b + RVA_UI_LIST_CHANGED);
                    f(item.root_hash, item.list_obj, item.list_index);
                    list_notified += 1;
                }
            } else {
                any_unwritten = true;
            }
        }
        // IMPORTANT: Do NOT call `RVA_UI_REFRESH_FIELD(SHOP_ROOT, list_field)` or
        // `RVA_UI_REFRESH_OBJECT(SHOP_ROOT, list_obj)` on the whole `ItemSource` list!
        // Whole-list invalidation forces Scaleform to rebind the entire list and snaps
        // highlight/selection back to Row 0 (`Preset`) on every slider adjustment.
        // Per-row `RVA_UI_REFRESH_FIELD` + `RVA_UI_REFRESH_OBJECT` + `RVA_UI_LIST_CHANGED(index)`
        // updates ONLY the dirty row in-place while preserving selection & scroll position.
        unlock(b + RVA_NATIVES_LOCK_OBJ);
    }
    IN_OUR_REFRESH.with(|f| f.set(false));
    IN_FLUSH_REDRAW.with(|f| f.set(false));

    if any_unwritten && IN_WARDROBE.load(Ordering::Relaxed) {
        NEED_SHOP_REDRAW.store(true, Ordering::Release);
    }

    if any_dirty && !LOGGED_REDRAW_CTX.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body [redraw ctx]: cur_ctx={cur_ctx:#x} shop_ctx={:#x} captured={captured_count}/{MAX_ROWS} refreshed={refreshed} list_changed={list_notified}",
            SHOP_CTX.load(Ordering::Relaxed),
        );
    }
    if refreshed > 0 && !LOGGED_LIVE_REDRAW.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body: live-refreshed {refreshed} Wardrobe Body Studio row label(s) in-place (list_changed={list_notified})"
        );
    }
}
static SESSION: Mutex<SessionState> = Mutex::new(SessionState {
    in_wardrobe: false,
    tab_bar_visible: true,
    on_body_tab: false,
    active_category: None,
    pending_category_enter: None,
    cur_tab: 0,
    focused_idx: 0,
    active_slot: CharacterSlot::Lucia,
    preset_cycle_idx: 0,
    selected_slug: None,
    modified_sliders: false,
    face_preset_cycle_idx: 0,
    selected_face_slug: None,
    selected_face_name: None,
    modified_face_sliders: false,
    dirty_session: false,
    prev_lr: 0,
    hold_started_ms: 0,
    last_step_ms: 0,
    last_select_ms: 0,
    last_tab_switch_ms: 0,
    wardrobe_opened_ms: 0,
    body_tab_entered_ms: 0,
    cat_entered_ms: 0,
    last_cat_exit_ms: 0,
    last_stale_check_ms: 0,
    non_body_checks: 0,
    wardrobe_gone_checks: 0,
    saved_notice_until: 0,
    saved_notice_is_new: false,
    saved_notice_is_face: false,
    saved_notice_text: None,
    notice_was_active: false,
    pending_delete_slug: None,
    pending_delete_face_slug: None,
});

// XInput polling solely for Left/Right smooth D-Pad slider scrubbing while on our active Wardrobe tab.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet: u32,
    gamepad: XInputGamepad,
}

type FnXInputGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
static XINPUT_GET_STATE: AtomicUsize = AtomicUsize::new(0);

fn is_game_window_focused() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return true;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid == 0 || pid == GetCurrentProcessId()
    }
}

fn get_xinput_fn() -> Option<FnXInputGetState> {
    let mut f_ptr = XINPUT_GET_STATE.load(Ordering::Acquire);
    if f_ptr == 0 {
        unsafe {
            for dll in [
                b"xinput1_4.dll\0".as_slice(),
                b"xinput1_3.dll\0".as_slice(),
                b"xinput9_1_0.dll\0".as_slice(),
            ] {
                let h = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(dll.as_ptr());
                if !h.is_null() {
                    if let Some(p) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                        h,
                        b"XInputGetState\0".as_ptr(),
                    ) {
                        f_ptr = p as usize;
                        XINPUT_GET_STATE.store(f_ptr, Ordering::Release);
                        break;
                    }
                }
            }
        }
    }
    if f_ptr != 0 {
        Some(unsafe { std::mem::transmute::<usize, FnXInputGetState>(f_ptr) })
    } else {
        None
    }
}

fn poll_xinput_gamepad() -> Option<XInputGamepad> {
    let f = get_xinput_fn()?;
    for user_idx in 0..4u32 {
        let mut st = XInputState::default();
        if unsafe { f(user_idx, &mut st) } == 0 {
            return Some(st.gamepad);
        }
    }
    None
}

/// Ordered virtual-key table polled during inline native Preset Naming mode (41 entries <= 64).
const NAMING_VKS: &[i32] = &[
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D,
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    VK_SPACE as i32,
    VK_OEM_MINUS as i32,
    VK_BACK as i32,
    VK_RETURN as i32,
    VK_ESCAPE as i32,
];

fn snapshot_naming_keys() -> [bool; 64] {
    let mut keys = [false; 64];
    if !is_game_window_focused() {
        return keys;
    }
    for (i, &vk) in NAMING_VKS.iter().enumerate() {
        keys[i] = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    }
    keys
}

fn start_naming_mode(kind: NamingKind, initial: String, now_ms: u64) {
    let prev_keys = snapshot_naming_keys();
    let prev_pad_buttons = poll_xinput_gamepad().map(|g| g.buttons).unwrap_or(0);
    if let Ok(mut g) = NAMING.lock() {
        *g = Some(NamingState {
            kind,
            buf: initial.chars().take(NAMING_MAX_LEN).collect(),
            pad_char_idx: 0,
            pad_picking: false,
            started_ms: now_ms,
            last_pad_repeat_ms: now_ms,
            last_blink_bucket: now_ms / 450,
            prev_keys,
            prev_pad_buttons,
        });
    }
    NAMING_ACTIVE.store(true, Ordering::Release);
    refresh_all_labels(now_ms);
}

fn cancel_naming_mode(now_ms: u64) {
    let was_active = NAMING_ACTIVE.swap(false, Ordering::AcqRel);
    if let Ok(mut g) = NAMING.lock() {
        *g = None;
    }
    if was_active {
        if let Ok(mut s) = SESSION.lock() {
            s.last_select_ms = now_ms;
        }
        refresh_all_labels(now_ms);
    }
}

fn poll_slider_lr() -> (bool, bool, bool) {
    const VK_A: i32 = 0x41;
    const VK_D: i32 = 0x44;
    let focused_win = is_game_window_focused();
    let kb_l = focused_win
        && unsafe {
            ((GetAsyncKeyState(VK_LEFT as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_A) as u16 & 0x8000) != 0)
        };
    let kb_r = focused_win
        && unsafe {
            ((GetAsyncKeyState(VK_RIGHT as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_D) as u16 & 0x8000) != 0)
        };
    let kb_fine = focused_win
        && unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let mut pad_l = false;
    let mut pad_r = false;
    let mut pad_fine = false;
    if let Some(gp) = poll_xinput_gamepad() {
        let lx = i32::from(gp.thumb_lx);
        let ly = i32::from(gp.thumb_ly);
        // Require clearly horizontal stick deflection so scrolling Up/Down never misfires Left/Right.
        let horiz_stick = lx.abs() > 16_000 && lx.abs() * 2 > ly.abs() * 3;
        pad_l = (gp.buttons & 0x0004) != 0 || (horiz_stick && lx < 0);
        pad_r = (gp.buttons & 0x0008) != 0 || (horiz_stick && lx > 0);
        pad_fine = gp.left_trigger > 80;
    }
    let l = kb_l || pad_l;
    let r = kb_r || pad_r;
    if l && r {
        (false, false, kb_fine || pad_fine)
    } else {
        (l, r, kb_fine || pad_fine)
    }
}

fn morph_bounds(id: &str, uncapped: bool) -> (f32, f32) {
    if let Some(ch) = body_core::find_morph_channel(id) {
        if uncapped {
            (ch.ext_min, ch.ext_max)
        } else {
            (ch.std_min, ch.std_max)
        }
    } else if uncapped {
        (-1.2, 2.2)
    } else {
        (-1.0, 1.0)
    }
}

fn slider_bar(val: f32, lo: f32, hi: f32) -> &'static str {
    const BARS: [&str; 9] = [
        "[--------]",
        "[=-------]",
        "[==------]",
        "[===-----]",
        "[====----]",
        "[=====---]",
        "[======--]",
        "[=======-]",
        "[========]",
    ];
    let span = (hi - lo).max(0.001);
    let t = ((val - lo) / span).clamp(0.0, 1.0);
    let filled = (t * 8.0).round() as usize;
    BARS[filled.min(8)]
}

fn active_player_slot() -> CharacterSlot {
    rva::local_player_ped()
        .and_then(rva::identify_ped)
        .unwrap_or(CharacterSlot::Lucia)
}

struct LabelView {
    slot: CharacterSlot,
    selected_slug: Option<String>,
    modified_sliders: bool,
    selected_face_slug: Option<String>,
    selected_face_name: Option<String>,
    modified_face_sliders: bool,
    saved_flash: bool,
    saved_is_new: bool,
    saved_is_face: bool,
    saved_text: Option<String>,
    pending_delete_slug: Option<String>,
    pending_delete_face_slug: Option<String>,
    naming_kind: Option<NamingKind>,
    naming_display: Option<String>,
}

fn save_target_name(slot: CharacterSlot, selected_slug: Option<&str>, draft_name: &str) -> String {
    if let Some(slug) = selected_slug {
        if !slug.is_empty() && !state::is_starter_slug(slug) && !draft_name.trim().is_empty() {
            return draft_name.to_owned();
        }
    }
    format!("{} Custom", slot.display_name())
}

fn face_save_target_name(
    slot: CharacterSlot,
    selected_face_slug: Option<&str>,
    selected_face_name: Option<&str>,
) -> String {
    if let Some(slug) = selected_face_slug {
        if !slug.is_empty() {
            if let Some(nm) = selected_face_name.filter(|s| !s.trim().is_empty()) {
                return nm.to_owned();
            }
            if let Some(fp) = state::load_face_preset_by_slug(slug) {
                if !fp.name.trim().is_empty() {
                    return fp.name;
                }
            }
        }
    }
    format!("{} Face", slot.display_name())
}

fn format_row_label(row: WardrobeRowKind, view: &LabelView, draft: &BodyPreset) -> String {
    let slot = view.slot;
    // Never wrap text in `< ... >`: the game's Scaleform text parser treats `<...>` as HTML/XML tags!
    match row {
        WardrobeRowKind::PresetCycle => {
            if slot == CharacterSlot::Jason && !state::jason_body_enabled() {
                format!("Body Preset: {} [OFF in Mod Settings]", draft.name)
            } else if view.saved_flash && !view.saved_is_face {
                format!("Body Preset: {} [SAVED]", draft.name)
            } else if view.modified_sliders {
                format!("Body Preset: {}* (L/R)", draft.name)
            } else {
                format!("Body Preset: {} (L/R)", draft.name)
            }
        }
        WardrobeRowKind::SaveNewPreset => {
            if matches!(view.naming_kind, Some(NamingKind::SaveNew)) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if view.saved_flash && !view.saved_is_face && view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or("New Body Preset");
                format!("CREATED: {}!", nm)
            } else {
                "Save New Body Preset (Type Name)".to_owned()
            }
        }
        WardrobeRowKind::SaveCurrentPreset => {
            if view.saved_flash && !view.saved_is_face && !view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or(slot.display_name());
                format!("SAVED: {}!", nm)
            } else {
                let target = save_target_name(slot, view.selected_slug.as_deref(), &draft.name);
                format!("Save Body Preset: {target}")
            }
        }
        WardrobeRowKind::RenamePreset => {
            if matches!(view.naming_kind, Some(NamingKind::Rename { .. })) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if let Some(slug) = view.selected_slug.as_deref() {
                if !slug.is_empty() && !state::is_starter_slug(slug) {
                    return format!("Rename Body Preset: {}", draft.name);
                }
            }
            "Rename Body Preset (Select Custom)".to_owned()
        }
        WardrobeRowKind::FacePresetCycle => {
            let fname = view
                .selected_face_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("None (Keep Current)");
            if view.saved_flash && view.saved_is_face {
                format!("Face Preset: {fname} [SAVED]")
            } else if view.modified_face_sliders {
                format!("Face Preset: {fname}* (L/R)")
            } else {
                format!("Face Preset: {fname} (L/R)")
            }
        }
        WardrobeRowKind::SaveNewFacePreset => {
            if matches!(view.naming_kind, Some(NamingKind::SaveNewFace)) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if view.saved_flash && view.saved_is_face && view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or("New Face Preset");
                format!("CREATED FACE: {}!", nm)
            } else {
                "Save New Face Preset (Type Name)".to_owned()
            }
        }
        WardrobeRowKind::SaveCurrentFacePreset => {
            if view.saved_flash && view.saved_is_face && !view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or(slot.display_name());
                format!("SAVED FACE: {}!", nm)
            } else {
                let target = face_save_target_name(
                    slot,
                    view.selected_face_slug.as_deref(),
                    view.selected_face_name.as_deref(),
                );
                format!("Save Face Preset: {target}")
            }
        }
        WardrobeRowKind::RenameFacePreset => {
            if matches!(view.naming_kind, Some(NamingKind::RenameFace { .. })) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if let Some(slug) = view.selected_face_slug.as_deref() {
                if !slug.is_empty() {
                    let fname = view
                        .selected_face_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(slug);
                    return format!("Rename Face Preset: {fname}");
                }
            }
            "Rename Face Preset (Save One First)".to_owned()
        }
        WardrobeRowKind::DeleteFacePreset => {
            if let Some(slug) = view.selected_face_slug.as_deref() {
                if !slug.is_empty() {
                    let fname = view
                        .selected_face_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(slug);
                    if view.pending_delete_face_slug.as_deref() == Some(slug) {
                        return format!("Confirm Delete Face {fname}? (Press A)");
                    }
                    return format!("Delete Face Preset: {fname}");
                }
            }
            "Delete Face Preset (Select Saved)".to_owned()
        }
        WardrobeRowKind::ClearAllMakeup => "Clear All Makeup (Remove)".to_owned(),
        WardrobeRowKind::CharFace => {
            let (lbl, pos, total) = char_mix::current_option_display(slot, MixChannel::Face);
            format!("Character Face: {lbl} ({pos}/{total})")
        }
        WardrobeRowKind::CharHair => {
            let (lbl, pos, total) = char_mix::current_option_display(slot, MixChannel::Hair);
            format!("Character Hair: {lbl} ({pos}/{total})")
        }
        WardrobeRowKind::CharBody => {
            let (lbl, pos, total) = char_mix::current_option_display(slot, MixChannel::Body);
            format!("Character Body: {lbl} ({pos}/{total})")
        }
        WardrobeRowKind::Groom(cat) => hair_makeup::format_label(cat),
        WardrobeRowKind::HeadEthnicity => {
            format!("Ethnicity / Race: {} (L/R)", draft.details.head_ethnicity.label())
        }
        WardrobeRowKind::BodySkinShade => {
            format!("Body Skin Shade: {} (L/R)", draft.details.body_skin_shade.label())
        }
        WardrobeRowKind::EyeColor => {
            format!("Eye Color: {} (L/R)", draft.details.eye_color.label())
        }
        WardrobeRowKind::EyebrowColor => {
            format!("Eyebrow Color: {} (L/R)", draft.details.eyebrow_color.label())
        }
        WardrobeRowKind::LipPreset => {
            format!("Lip Shape: {} (L/R)", draft.lips.preset.label())
        }
        WardrobeRowKind::LipFullness => {
            let v = draft.lips.fullness;
            format!("Lip Fullness: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipUpper => {
            let v = draft.lips.upper_lip;
            format!("Upper Lip: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipLower => {
            let v = draft.lips.lower_lip;
            format!("Lower Lip: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipWidth => {
            let v = draft.lips.width;
            format!("Lip Width: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipCorners => {
            let v = draft.lips.corners;
            format!("Lip Corners: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::Morph(id, name) => {
            let (mlo, mhi) = morph_bounds(id, draft.uncapped);
            let v = draft.get_morph(id);
            format!("{name}: {} {:+.0}%", slider_bar(v, mlo, mhi), v * 100.0)
        }
        WardrobeRowKind::PenisLength => {
            let v = draft.bones.penis_length;
            format!("Jason Length: {} {:.0}%", slider_bar(v, 0.45, 2.50), v * 100.0)
        }
        WardrobeRowKind::PenisGirth => {
            let v = draft.bones.penis_girth;
            format!("Jason Girth: {} {:.0}%", slider_bar(v, 0.50, 2.20), v * 100.0)
        }
        WardrobeRowKind::PenisHead => {
            let v = draft.bones.penis_head;
            format!("Jason Glans: {} {:.0}%", slider_bar(v, 0.60, 2.00), v * 100.0)
        }
        WardrobeRowKind::ScrotumSize => {
            let v = draft.bones.scrotum_size;
            format!("Jason Balls: {} {:.0}%", slider_bar(v, 0.50, 2.20), v * 100.0)
        }
        WardrobeRowKind::BreastBone => {
            let v = draft.bones.breast_bone_scale;
            format!("Breast Bone: {} {:.0}%", slider_bar(v, 0.60, 1.90), v * 100.0)
        }
        WardrobeRowKind::ButtBone => {
            let v = draft.bones.butt_bone_scale;
            format!("Butt Bone: {} {:.0}%", slider_bar(v, 0.60, 1.90), v * 100.0)
        }
        WardrobeRowKind::WaistBone => {
            let v = draft.bones.waist_bone_scale;
            format!("Waist Bone: {} {:.0}%", slider_bar(v, 0.65, 1.60), v * 100.0)
        }
        WardrobeRowKind::ThighBone => {
            let v = draft.bones.thigh_bone_scale;
            format!("Thigh Bone: {} {:.0}%", slider_bar(v, 0.70, 1.75), v * 100.0)
        }
        WardrobeRowKind::CalfBone => {
            let v = draft.bones.calf_bone_scale;
            format!("Calf Bone: {} {:.0}%", slider_bar(v, 0.70, 1.75), v * 100.0)
        }
        WardrobeRowKind::NormalTier => format!("Skin Normals: {} (L/R)", draft.normal_tier.label()),
        WardrobeRowKind::Cellulite => {
            let v = draft.details.cellulite;
            format!("Cellulite: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::StretchmarksStyle => {
            format!("Stretchmark Area: {} (L/R)", draft.details.stretchmarks_style.label())
        }
        WardrobeRowKind::Stretchmarks => {
            let v = draft.details.stretchmarks;
            format!("Stretchmarks: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::TanlinesStyle => {
            format!(
                "Tanlines Style: {} (L/R)",
                draft.details.tanlines_style.label_for_gender(slot.is_male())
            )
        }
        WardrobeRowKind::Tanlines => {
            let v = draft.details.tanlines;
            format!("Tanlines: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::BodySweat => {
            let v = draft.details.body_sweat;
            format!("Body Sweat: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::BodyOil => {
            let v = draft.details.body_oil;
            format!("Body Oil: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::FacepaintStyle => {
            format!("Facepaint: {} (L/R)", draft.details.facepaint_style.label())
        }
        WardrobeRowKind::FacepaintColor => {
            format!("Facepaint Color: {} (L/R)", draft.details.facepaint_color.label())
        }
        WardrobeRowKind::FacepaintFinish => {
            format!("Facepaint Finish: {} (L/R)", draft.details.facepaint_finish.label())
        }
        WardrobeRowKind::FacepaintOpacity => {
            let v = draft.details.facepaint_opacity;
            format!("Facepaint Opacity: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::PubicHairStyle => {
            format!("Pubic Hair: {} (L/R)", draft.details.pubic_hair_style.label())
        }
        WardrobeRowKind::PubicHairColor => {
            format!("Pubic Hair Color: {} (L/R)", draft.details.pubic_hair_color.label())
        }
        WardrobeRowKind::ArmpitHairStyle => {
            format!("Armpit Hair: {} (L/R)", draft.details.armpit_hair_style.label())
        }
        WardrobeRowKind::ArmpitHairColor => {
            format!("Armpit Hair Color: {} (L/R)", draft.details.armpit_hair_color.label())
        }
        WardrobeRowKind::ArmHair => {
            format!(
                "Arm Hair: {} (L/R)",
                if draft.details.arm_hair_removed { "Off (Shaved)" } else { "On" }
            )
        }
        WardrobeRowKind::RemoveAllBodyHair => "Remove All Body Hair (Smooth)".to_owned(),
        WardrobeRowKind::Uncapped => {
            format!("Uncapped Limits: {}", if draft.uncapped { "ON (Extreme)" } else { "OFF" })
        }
        WardrobeRowKind::DeleteCustomPreset => {
            if let Some(slug) = view.selected_slug.as_deref() {
                if !slug.is_empty() && !state::is_starter_slug(slug) {
                    if view.pending_delete_slug.as_deref() == Some(slug) {
                        return format!("Confirm Delete {}? (Press A)", draft.name);
                    }
                    return format!("Delete Custom Preset: {}", draft.name);
                }
            }
            "Delete Custom Preset (Select Custom)".to_owned()
        }
        WardrobeRowKind::ResetAll => format!("Reset {} to Stock", slot.display_name()),
    }
}

pub fn refresh_all_labels(now_ms: u64) {
    set_local_label(TXT_TAB_BODY, "Body Studio");
    let (naming_kind, naming_display) = NAMING
        .try_lock()
        .ok()
        .and_then(|g| {
            g.as_ref().map(|ns| {
                let cursor = if (now_ms / 450) % 2 == 0 { "_" } else { " " };
                let disp = if ns.pad_picking {
                    let ch = NAMING_CHARSET
                        .get(ns.pad_char_idx % NAMING_CHARSET.len())
                        .copied()
                        .unwrap_or(b'A') as char;
                    let shown = if ch == ' ' { "SPC".to_owned() } else { ch.to_string() };
                    format!("Name: {}[{shown}] (U/D=Char R=Add X=Del A=Save)", ns.buf)
                } else if ns.buf.is_empty() {
                    format!("Name: {cursor} (Type or Enter/A=Auto | Esc/B=Cancel)")
                } else {
                    format!("Name: {}{cursor} (Enter/A=Save | Esc/B=Cancel)", ns.buf)
                };
                (Some(ns.kind.clone()), Some(disp))
            })
        })
        .unwrap_or((None, None));
    let (on_body_tab, active_category, view) = SESSION
        .lock()
        .map(|s| {
            let saved_flash = now_ms < s.saved_notice_until;
            (
                s.on_body_tab,
                s.active_category,
                LabelView {
                    slot: s.active_slot,
                    selected_slug: s.selected_slug.clone(),
                    modified_sliders: s.modified_sliders,
                    selected_face_slug: s.selected_face_slug.clone(),
                    selected_face_name: s.selected_face_name.clone(),
                    modified_face_sliders: s.modified_face_sliders,
                    saved_flash,
                    saved_is_new: s.saved_notice_is_new,
                    saved_is_face: s.saved_notice_is_face,
                    saved_text: s.saved_notice_text.clone(),
                    pending_delete_slug: s.pending_delete_slug.clone(),
                    pending_delete_face_slug: s.pending_delete_face_slug.clone(),
                    naming_kind: naming_kind.clone(),
                    naming_display: naming_display.clone(),
                },
            )
        })
        .unwrap_or((
            false,
            None,
            LabelView {
                slot: CharacterSlot::Lucia,
                selected_slug: None,
                modified_sliders: false,
                selected_face_slug: None,
                selected_face_name: None,
                modified_face_sliders: false,
                saved_flash: false,
                saved_is_new: false,
                saved_is_face: false,
                saved_text: None,
                pending_delete_slug: None,
                pending_delete_face_slug: None,
                naming_kind: None,
                naming_display: None,
            },
        ));
    let slot = view.slot;
    let draft = state::get_ingame_draft()
        .filter(|(s, _)| *s == slot)
        .map(|(_, p)| p)
        .or_else(|| state::effective_preset(slot))
        .unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", slot.display_name()),
                if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });

    let rows = rows_for_slot(slot);
    let mut last_texts = LAST_ROW_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if last_texts.len() != MAX_ROWS {
        last_texts.resize(MAX_ROWS, String::new());
    }

    let mut any_changed = false;
    for (i, &row) in rows.iter().enumerate() {
        let lbl = format_row_label(row, &view, &draft);
        let ha = TXT_ROW_BASE_A + i as u32;
        let hb = TXT_ROW_BASE_B + i as u32;
        let live_on_screen = on_body_tab && active_category == Some(row_category(row));

        if !live_on_screen || last_texts[i].is_empty() {
            // While this row's category is NOT currently active on screen, update BOTH ping-pong
            // slots silently and keep `ROW_HASH` pinned to `ha` (matching `CatalogNode.hash`) with
            // zero pending redraw so drilling into the category displays fresh labels on frame 0!
            set_local_label(ha, &lbl);
            set_local_label(hb, &lbl);
            ROW_HASH[i].store(ha, Ordering::Release);
            ROW_DIRTY[i].store(false, Ordering::Release);
            last_texts[i] = lbl;
        } else if last_texts[i] != lbl {
            // Store the fresh label text and mark the row dirty WITHOUT flipping `ROW_HASH[i]` yet:
            // `flush_live_shop_redraw()` reads the exact live hash inside `shop_item` and flips to
            // the opposite ping-pong slot at patch time, guaranteeing Scaleform always sees a new hash
            // even if multiple edits happen within the same frame!
            ROW_DIRTY[i].store(true, Ordering::Release);
            last_texts[i] = lbl;
            any_changed = true;
        }
    }
    for i in rows.len()..MAX_ROWS {
        ROW_DIRTY[i].store(false, Ordering::Release);
        if !on_body_tab {
            last_texts[i].clear();
        }
    }
    drop(last_texts);

    if on_body_tab && active_category.is_some() && any_changed {
        NEED_SHOP_REDRAW.store(true, Ordering::Release);
    } else if !on_body_tab || active_category.is_none() {
        NEED_SHOP_REDRAW.store(false, Ordering::Release);
    }
}

fn sync_preset_cycle_idx(slot: CharacterSlot, slug: &str) {
    let list = state::preset_list_for_slot(slot);
    if let Some(pos) = list.iter().position(|(s, _)| s == slug) {
        if let Ok(mut s) = SESSION.lock() {
            s.preset_cycle_idx = pos;
        }
    }
}

fn sync_face_preset_cycle_idx(slot: CharacterSlot, slug: &str) {
    let list = state::face_preset_list_for_slot(slot);
    if let Some(pos) = list.iter().position(|(s, _)| s == slug) {
        if let Ok(mut s) = SESSION.lock() {
            s.face_preset_cycle_idx = pos;
        }
    }
}

/// Creates a brand-new custom BODY preset with a user-typed name (or auto-numbered if empty)
/// containing ONLY body sliders/morphs/bones/body details so body presets never clobber face looks.
fn save_named_new_preset(requested_name: &str, now_ms: u64) {
    let (slot, draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", sl.display_name()),
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });
    let mut body_only = draft.clone();
    body_only.clear_face_to_stock();
    match state::save_named_new_preset_and_assign(slot, requested_name, &body_only) {
        Ok((slug, new_name)) => {
            tracing::info!(
                "vi_body [new_body_preset]: slot={} slug={slug:?} name={new_name:?}",
                slot.display_name(),
            );
            let mut updated = draft;
            updated.name = new_name.clone();
            state::set_ingame_draft(Some((slot, updated)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = true;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(new_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &slug);
            queue_toast(
                "VI Body Studio",
                format!("Created & equipped body preset \"{new_name}\" for {}", slot.display_name()),
            );
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to create new body preset for {}: {e}", slot.display_name());
        }
    }
}

fn apply_rename_custom_preset(old_slug: &str, requested_name: &str, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let updated_draft = state::get_ingame_draft()
        .filter(|(sl, _)| *sl == slot)
        .map(|(_, d)| d);
    let body_only = updated_draft.as_ref().map(|d| {
        let mut c = d.clone();
        c.clear_face_to_stock();
        c
    });
    match state::rename_custom_preset(old_slug, requested_name, slot, body_only.as_ref()) {
        Ok((new_slug, final_name)) => {
            tracing::info!(
                "vi_body [renamed]: slot={} {old_slug:?} -> {new_slug:?} ({final_name:?})",
                slot.display_name()
            );
            if let Some(mut d) = updated_draft {
                d.name = final_name.clone();
                state::set_ingame_draft(Some((slot, d)));
            }
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(new_slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(final_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &new_slug);
            queue_toast("VI Body Studio", format!("Renamed body preset to \"{final_name}\""));
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to rename body preset {old_slug:?}: {e}");
            queue_toast("VI Body Studio", format!("Rename failed: {e}"));
        }
    }
}

/// Creates a brand-new independent FACE preset (`mods/body_studio/face_presets/<slug>.json`)
/// capturing current facepaint, eyebrow color, 3D lip sculpt, and worn face/head grooming
/// (hair, makeup, piercings, earrings, grills, nails, head tattoos).
fn save_named_new_face_preset(requested_name: &str, now_ms: u64) {
    let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                "Vanilla Stock",
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });
    let grooming = hair_makeup::capture_current_face_grooming();
    if !grooming.is_empty() {
        draft.grooming = grooming.clone();
    }
    let mut face = FacePreset::from_draft(requested_name, slot, &draft, grooming);
    let (cf, ch, cb) = char_mix::persisted_mix_hex_strings(slot);
    face.char_face_key = cf;
    face.char_hair_key = ch;
    face.char_body_key = cb;
    match state::save_named_new_face_preset_and_assign(slot, requested_name, &face) {
        Ok((slug, new_name)) => {
            hair_makeup::sync_face_preset_saved(slot, &face.grooming);
            tracing::info!(
                "vi_body [new_face_preset]: slot={} slug={slug:?} name={new_name:?} grooming_slots={}",
                slot.display_name(),
                face.grooming.len(),
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(slug.clone());
                s.selected_face_name = Some(new_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = true;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(new_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &slug);
            queue_toast(
                "VI Body Studio",
                format!("Created & equipped face preset \"{new_name}\" for {}", slot.display_name()),
            );
        }
        Err(e) => {
            tracing::warn!(
                "vi_body: failed to create new face preset for {}: {e}",
                slot.display_name()
            );
        }
    }
}

fn apply_rename_face_preset(old_slug: &str, requested_name: &str, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let updated_face = state::get_ingame_draft()
        .filter(|(sl, _)| *sl == slot)
        .map(|(_, d)| {
            let g = hair_makeup::capture_current_face_grooming();
            let grooming = if g.is_empty() { d.grooming.clone() } else { g };
            let mut face = FacePreset::from_draft(requested_name, slot, &d, grooming);
            let (cf, ch, cb) = char_mix::persisted_mix_hex_strings(slot);
            face.char_face_key = cf;
            face.char_hair_key = ch;
            face.char_body_key = cb;
            face
        });
    match state::rename_face_preset(old_slug, requested_name, slot, updated_face.as_ref()) {
        Ok((new_slug, final_name)) => {
            tracing::info!(
                "vi_body [renamed_face]: slot={} {old_slug:?} -> {new_slug:?} ({final_name:?})",
                slot.display_name()
            );
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(new_slug.clone());
                s.selected_face_name = Some(final_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(final_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &new_slug);
            queue_toast("VI Body Studio", format!("Renamed face preset to \"{final_name}\""));
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to rename face preset {old_slug:?}: {e}");
            queue_toast("VI Body Studio", format!("Face rename failed: {e}"));
        }
    }
}

/// Persists the current facepaint, eyebrow color, 3D lip sculpt, and worn head/face grooming into
/// the active Face Preset (or `<Character> Face` if none is selected yet) without touching Body Preset.
fn commit_current_face_draft(now_ms: u64, show_toast: bool) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else {
        return;
    };
    let (selected_face_slug, selected_face_name) = SESSION
        .lock()
        .map(|s| (s.selected_face_slug.clone(), s.selected_face_name.clone()))
        .unwrap_or((None, None));
    let target_name = face_save_target_name(
        slot,
        selected_face_slug.as_deref(),
        selected_face_name.as_deref(),
    );
    let captured = hair_makeup::capture_current_face_grooming();
    let grooming = if captured.is_empty() {
        draft.grooming.clone()
    } else {
        draft.grooming = captured.clone();
        captured
    };
    let mut face = FacePreset::from_draft(target_name.clone(), slot, &draft, grooming);
    let (cf, ch, cb) = char_mix::persisted_mix_hex_strings(slot);
    face.char_face_key = cf;
    face.char_hair_key = ch;
    face.char_body_key = cb;
    match state::save_and_assign_face_preset(slot, &face) {
        Ok(slug) => {
            hair_makeup::sync_face_preset_saved(slot, &face.grooming);
            tracing::info!(
                "vi_body [saved_face]: slot={} face_slug={slug:?} name={target_name:?} grooming_slots={}",
                slot.display_name(),
                face.grooming.len(),
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(slug.clone());
                s.selected_face_name = Some(target_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(target_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &slug);
            if show_toast {
                queue_toast(
                    "VI Body Studio",
                    format!("Saved face preset \"{target_name}\" for {}", slot.display_name()),
                );
            }
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to save face preset for {}: {e}", slot.display_name());
        }
    }
}

fn delete_selected_face_preset(now_ms: u64) {
    let (slot, selected_slug, selected_name, pending_slug) = SESSION
        .lock()
        .map(|s| {
            (
                s.active_slot,
                s.selected_face_slug.clone(),
                s.selected_face_name.clone(),
                s.pending_delete_face_slug.clone(),
            )
        })
        .unwrap_or((CharacterSlot::Lucia, None, None, None));
    let Some(slug) = selected_slug else { return };
    if slug.is_empty() {
        return;
    }
    if pending_slug.as_deref() != Some(slug.as_str()) {
        if let Ok(mut s) = SESSION.lock() {
            s.pending_delete_face_slug = Some(slug);
        }
        refresh_all_labels(now_ms);
        return;
    }
    let old_name = selected_name
        .or_else(|| state::load_face_preset_by_slug(&slug).map(|p| p.name))
        .unwrap_or_else(|| slug.clone());
    match state::delete_face_preset(&slug) {
        Ok(true) => {
            tracing::info!("vi_body [deleted_face]: slug={slug:?} name={old_name:?}");
            if let Ok(mut s) = SESSION.lock() {
                s.face_preset_cycle_idx = 0;
                s.selected_face_slug = Some(String::new());
                s.selected_face_name = None;
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = 0;
                s.notice_was_active = false;
            }
            hair_makeup::clear_live_skin_tone_override(slot);
            queue_toast("VI Body Studio", format!("Deleted face preset \"{old_name}\""));
            refresh_all_labels(now_ms);
        }
        Ok(false) => {}
        Err(e) => {
            tracing::warn!("vi_body: failed to delete face preset {slug:?}: {e}");
        }
    }
}

/// Polls direct keyboard typing AND controller character-picker input while inline Preset Naming
/// mode is active, updating the live row label immediately on every keypress.
fn tick_naming_mode(now_ms: u64) -> bool {
    if !NAMING_ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    enum Action {
        None,
        Refresh,
        Cancel,
        Confirm(NamingKind, String),
    }

    let focused_win = is_game_window_focused();
    let cur_keys = snapshot_naming_keys();
    let shift = focused_win
        && unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let cur_pad_btns = poll_xinput_gamepad().map(|g| g.buttons).unwrap_or(0);

    let action = {
        let mut guard = NAMING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ns) = guard.as_mut() else {
            NAMING_ACTIVE.store(false, Ordering::Release);
            return false;
        };
        let mut act = Action::None;
        let ready_confirm = now_ms.saturating_sub(ns.started_ms) >= 180;

        // 1. Direct keyboard input (letters, digits, space, dash/underscore, Backspace, Enter, Esc)
        for (i, &vk) in NAMING_VKS.iter().enumerate() {
            let pressed = cur_keys[i] && !ns.prev_keys[i];
            ns.prev_keys[i] = cur_keys[i];
            if !pressed {
                continue;
            }
            if vk == VK_ESCAPE as i32 {
                if ready_confirm {
                    act = Action::Cancel;
                    break;
                }
            } else if vk == VK_RETURN as i32 {
                if ready_confirm {
                    let mut final_text = ns.buf.clone();
                    if ns.pad_picking && final_text.chars().count() < NAMING_MAX_LEN {
                        if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                            final_text.push(b as char);
                        }
                    }
                    act = Action::Confirm(ns.kind.clone(), final_text);
                    break;
                }
            } else if vk == VK_BACK as i32 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else {
                // Any printable key commits any active controller char preview and appends directly.
                if ns.pad_picking {
                    ns.pad_picking = false;
                }
                if ns.buf.chars().count() < NAMING_MAX_LEN {
                    let ch = if (0x41..=0x5A).contains(&vk) {
                        let c = (vk as u8) as char;
                        let auto_cap = ns.buf.is_empty() || ns.buf.ends_with(' ');
                        if shift || auto_cap { c } else { c.to_ascii_lowercase() }
                    } else if (0x30..=0x39).contains(&vk) {
                        (vk as u8) as char
                    } else if vk == VK_SPACE as i32 {
                        ' '
                    } else if vk == VK_OEM_MINUS as i32 {
                        if shift { '_' } else { '-' }
                    } else {
                        '\0'
                    };
                    if ch != '\0' {
                        ns.buf.push(ch);
                        act = Action::Refresh;
                    }
                }
            }
        }

        // 2. Controller input (D-Pad Up/Down=Cycle char, Right=Add char, Left/X=Backspace, A=Save, B=Cancel)
        if matches!(act, Action::None | Action::Refresh) {
            let edge_pad = cur_pad_btns & !ns.prev_pad_buttons;
            ns.prev_pad_buttons = cur_pad_btns;

            const PAD_UP: u16 = 0x0001;
            const PAD_DOWN: u16 = 0x0002;
            const PAD_LEFT: u16 = 0x0004;
            const PAD_RIGHT: u16 = 0x0008;
            const PAD_A: u16 = 0x1000;
            const PAD_B: u16 = 0x2000;
            const PAD_X: u16 = 0x4000;

            let held_ud = (cur_pad_btns & (PAD_UP | PAD_DOWN)) != 0
                && now_ms.saturating_sub(ns.last_pad_repeat_ms) >= 160;

            if ready_confirm && (edge_pad & PAD_B) != 0 {
                act = Action::Cancel;
            } else if ready_confirm && (edge_pad & PAD_A) != 0 {
                let mut final_text = ns.buf.clone();
                if ns.pad_picking && final_text.chars().count() < NAMING_MAX_LEN {
                    if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                        final_text.push(b as char);
                    }
                }
                act = Action::Confirm(ns.kind.clone(), final_text);
            } else if (edge_pad & (PAD_LEFT | PAD_X)) != 0 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_RIGHT) != 0 {
                if ns.pad_picking {
                    if ns.buf.chars().count() < NAMING_MAX_LEN {
                        if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                            ns.buf.push(b as char);
                        }
                    }
                    // Start next character picking lowercase after first char, uppercase after space
                    ns.pad_char_idx = if ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_UP) != 0 || (held_ud && (cur_pad_btns & PAD_UP) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx = (ns.pad_char_idx + 1) % NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_DOWN) != 0 || (held_ud && (cur_pad_btns & PAD_DOWN) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx = (ns.pad_char_idx + NAMING_CHARSET.len() - 1) % NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            }
        }

        // 3. Blink cursor smoothly every 450ms
        let bucket = now_ms / 450;
        if matches!(act, Action::None) && !ns.pad_picking && bucket != ns.last_blink_bucket {
            ns.last_blink_bucket = bucket;
            act = Action::Refresh;
        }
        act
    };

    match action {
        Action::None => {}
        Action::Refresh => {
            refresh_all_labels(now_ms);
            flush_live_shop_redraw();
        }
        Action::Cancel => {
            cancel_naming_mode(now_ms);
            flush_live_shop_redraw();
        }
        Action::Confirm(kind, typed) => {
            let slot = SESSION.lock().ok().map(|s| s.active_slot);
            if slot.and_then(|s| live_slider_category(current_script_ctx(), s)) != Some(StudioCategory::Presets) {
                cancel_naming_mode(now_ms);
                return true;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.last_select_ms = now_ms;
            }
            NAMING_ACTIVE.store(false, Ordering::Release);
            if let Ok(mut g) = NAMING.lock() {
                *g = None;
            }
            match kind {
                NamingKind::SaveNew => save_named_new_preset(&typed, now_ms),
                NamingKind::Rename { old_slug } => {
                    apply_rename_custom_preset(&old_slug, &typed, now_ms)
                }
                NamingKind::SaveNewFace => save_named_new_face_preset(&typed, now_ms),
                NamingKind::RenameFace { old_slug } => {
                    apply_rename_face_preset(&old_slug, &typed, now_ms)
                }
            }
            refresh_all_labels(now_ms);
            flush_live_shop_redraw();
        }
    }
    true
}

/// Persists the current in-game Wardrobe BODY draft cleanly to disk & assigns it as the character's
/// auto-load Body Preset without overwriting built-in starter presets or baking face fields into body files.
fn commit_current_draft(now_ms: u64, show_toast: bool) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else {
        return;
    };
    let (selected_slug, modified_sliders) = SESSION
        .lock()
        .map(|s| (s.selected_slug.clone(), s.modified_sliders))
        .unwrap_or((None, true));

    if !modified_sliders {
        if let Some(slug) = selected_slug {
            state::assign_preset_slug(slot, slug.clone());
            let name = draft.name.clone();
            if let Ok(mut s) = SESSION.lock() {
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(name.clone());
                s.notice_was_active = true;
            }
            if show_toast {
                queue_toast("VI Body Studio", format!("Saved body \"{name}\" for {}", slot.display_name()));
            }
            return;
        }
    }

    if draft.is_body_vanilla_passthrough() {
        state::assign_preset_slug(slot, String::new());
        if let Ok(mut s) = SESSION.lock() {
            s.selected_slug = Some(String::new());
            s.preset_cycle_idx = 0;
            s.modified_sliders = false;
            s.dirty_session = s.modified_face_sliders;
            s.pending_delete_slug = None;
            s.saved_notice_until = now_ms.saturating_add(2500);
            s.saved_notice_is_new = false;
            s.saved_notice_is_face = false;
            s.saved_notice_text = Some("Vanilla Stock".to_owned());
            s.notice_was_active = true;
        }
        if show_toast {
            queue_toast("VI Body Studio", format!("Saved Vanilla Stock body for {}", slot.display_name()));
        }
        return;
    }

    // Preserve active user-created custom preset name, or save under `<Character> Custom`
    // so built-in starter presets always stay untouched! Strip face fields before writing the
    // body preset file so body presets never clobber independent Face Presets.
    let target_name = save_target_name(slot, selected_slug.as_deref(), &draft.name);
    draft.name = target_name.clone();
    let mut body_only = draft.clone();
    body_only.clear_face_to_stock();
    match state::save_and_assign_preset(slot, &body_only) {
        Ok(slug) => {
            tracing::info!(
                "vi_body [saved]: slot={} custom_slug={slug:?} name={target_name:?}",
                slot.display_name()
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(target_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &slug);
            if show_toast {
                queue_toast(
                    "VI Body Studio",
                    format!("Saved body preset \"{target_name}\" for {}", slot.display_name()),
                );
            }
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to save custom preset for {}: {e}", slot.display_name());
        }
    }
}

fn delete_selected_custom_preset(now_ms: u64) {
    let (slot, selected_slug, pending_slug) = SESSION
        .lock()
        .map(|s| (s.active_slot, s.selected_slug.clone(), s.pending_delete_slug.clone()))
        .unwrap_or((CharacterSlot::Lucia, None, None));
    let Some(slug) = selected_slug else { return };
    if slug.is_empty() || state::is_starter_slug(&slug) {
        return;
    }
    if pending_slug.as_deref() != Some(slug.as_str()) {
        if let Ok(mut s) = SESSION.lock() {
            s.pending_delete_slug = Some(slug);
        }
        refresh_all_labels(now_ms);
        return;
    }
    let old_name = state::load_preset_by_slug(&slug)
        .map(|p| p.name)
        .unwrap_or_else(|| slug.clone());
    match state::delete_custom_preset(&slug) {
        Ok(true) => {
            tracing::info!("vi_body [deleted]: slug={slug:?} name={old_name:?}");
            let mut next_draft = state::get_ingame_draft()
                .filter(|(sl, _)| *sl == slot)
                .map(|(_, d)| d)
                .unwrap_or_else(|| {
                    BodyPreset::stock(
                        "Vanilla Stock",
                        if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
                    )
                });
            next_draft.clear_body_to_stock();
            state::set_ingame_draft(Some((slot, next_draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.preset_cycle_idx = 0;
                s.selected_slug = Some(String::new());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = 0;
                s.notice_was_active = false;
            }
            queue_toast("VI Body Studio", format!("Deleted body preset \"{old_name}\""));
            refresh_all_labels(now_ms);
        }
        Ok(false) => {}
        Err(e) => {
            tracing::warn!("vi_body: failed to delete preset {slug:?}: {e}");
        }
    }
}

fn reset_to_stock(now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let draft = BodyPreset::stock(
        "Vanilla Stock",
        if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
    );
    if let Ok(mut s) = SESSION.lock() {
        s.preset_cycle_idx = 0;
        s.selected_slug = Some(String::new());
        s.modified_sliders = false;
        s.face_preset_cycle_idx = 0;
        s.selected_face_slug = Some(String::new());
        s.selected_face_name = None;
        s.modified_face_sliders = false;
        s.dirty_session = false;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        s.saved_notice_until = now_ms.saturating_add(2500);
        s.saved_notice_is_new = false;
        s.saved_notice_is_face = false;
        s.saved_notice_text = Some("Vanilla Stock".to_owned());
        s.notice_was_active = true;
    }
    state::set_ingame_draft(Some((slot, draft)));
    state::assign_preset_slug(slot, String::new());
    state::assign_face_preset_slug(slot, String::new());
    hair_makeup::select_skin_tone_item(0, now_ms);
    char_mix::reset_all_channels(slot, now_ms);
    queue_toast("VI Body Studio", format!("Reset {} to Vanilla Stock", slot.display_name()));
    tracing::info!("vi_body [reset]: slot={} reset to Vanilla Stock", slot.display_name());
    refresh_all_labels(now_ms);
}

fn select_row(idx: usize, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let Some(&row) = rows_for_slot(slot).get(idx) else { return };
    // Debounce because the Xbox title fires both `EV_ITEM_SELECTED` and `EV_SCREEN_HOTKEY(Select)` on one press,
    // AND ignore any trailing Select event from the press that just drilled into a category!
    {
        let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if now_ms.saturating_sub(s.last_select_ms) < 180
            || now_ms.saturating_sub(s.cat_entered_ms) < 250
        {
            return;
        }
        s.last_select_ms = now_ms;
    }
    if LOG_INTERACT_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!("vi_body [select]: idx={idx} row={row:?}");
    }
    match row {
        WardrobeRowKind::SaveNewPreset => {
            start_naming_mode(NamingKind::SaveNew, String::new(), now_ms);
        }
        WardrobeRowKind::SaveCurrentPreset => {
            commit_current_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::RenamePreset => {
            let selected_slug = SESSION.lock().ok().and_then(|s| s.selected_slug.clone());
            if let Some(slug) = selected_slug {
                if !slug.is_empty() && !state::is_starter_slug(&slug) {
                    let cur_name = state::get_ingame_draft()
                        .map(|(_, d)| d.name)
                        .unwrap_or_default();
                    start_naming_mode(NamingKind::Rename { old_slug: slug }, cur_name, now_ms);
                } else {
                    queue_toast(
                        "VI Body Studio",
                        "Select or create a custom body preset first before renaming.",
                    );
                }
            }
        }
        WardrobeRowKind::SaveNewFacePreset => {
            start_naming_mode(NamingKind::SaveNewFace, String::new(), now_ms);
        }
        WardrobeRowKind::SaveCurrentFacePreset => {
            commit_current_face_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::RenameFacePreset => {
            let (selected_face_slug, selected_face_name) = SESSION
                .lock()
                .ok()
                .map(|s| (s.selected_face_slug.clone(), s.selected_face_name.clone()))
                .unwrap_or((None, None));
            if let Some(slug) = selected_face_slug.filter(|s| !s.is_empty()) {
                let cur_name = selected_face_name
                    .or_else(|| state::load_face_preset_by_slug(&slug).map(|f| f.name))
                    .unwrap_or_default();
                start_naming_mode(NamingKind::RenameFace { old_slug: slug }, cur_name, now_ms);
            } else {
                queue_toast(
                    "VI Body Studio",
                    "Save or select a Face Preset first before renaming.",
                );
            }
        }
        WardrobeRowKind::DeleteFacePreset => {
            delete_selected_face_preset(now_ms);
        }
        WardrobeRowKind::ClearAllMakeup => {
            hair_makeup::clear_all_makeup(now_ms);
            let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
                let sl = active_player_slot();
                let d = state::effective_preset(sl).unwrap_or_else(|| {
                    BodyPreset::stock(
                        format!("{} Custom", sl.display_name()),
                        if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
                    )
                });
                (sl, d)
            });
            draft.details.facepaint_style = FacepaintStyle::Off;
            draft.details.facepaint_color = FacepaintColor::Default;
            draft.details.facepaint_finish = FacepaintFinish::Glossy;
            draft.details.facepaint_opacity = 0.0;
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
            queue_toast(
                "VI Body Studio",
                format!("Cleared all makeup for {}", slot.display_name()),
            );
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::RemoveAllBodyHair => {
            let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
                let sl = active_player_slot();
                let d = state::effective_preset(sl).unwrap_or_else(|| {
                    BodyPreset::stock(
                        format!("{} Custom", sl.display_name()),
                        if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
                    )
                });
                (sl, d)
            });
            draft.details.pubic_hair_style = PubicHairStyle::Shaved;
            draft.details.armpit_hair_style = ArmpitHairStyle::Shaved;
            if slot.is_male() {
                draft.details.chest_hair_removed = true;
                draft.details.arm_hair_removed = true;
                draft.details.leg_hair_removed = true;
                draft.details.full_body_hair_removed = true;
                hair_makeup::clear_all_body_hair(now_ms);
            }
            state::set_ingame_draft(Some((slot, draft)));
            body_details::update_desired_details();
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
            queue_toast(
                "VI Body Studio",
                format!("Removed all body hair for {}", slot.display_name()),
            );
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::DeleteCustomPreset => {
            delete_selected_custom_preset(now_ms);
        }
        WardrobeRowKind::Uncapped
        | WardrobeRowKind::ArmHair
        | WardrobeRowKind::CharFace
        | WardrobeRowKind::CharHair
        | WardrobeRowKind::CharBody
        | WardrobeRowKind::Groom(_)
        | WardrobeRowKind::HeadEthnicity
        | WardrobeRowKind::BodySkinShade
        | WardrobeRowKind::EyeColor
        | WardrobeRowKind::FacepaintStyle
        | WardrobeRowKind::FacepaintColor
        | WardrobeRowKind::FacepaintFinish
        | WardrobeRowKind::EyebrowColor
        | WardrobeRowKind::LipPreset => {
            step_row(idx, 1.0, false, now_ms);
        }
        WardrobeRowKind::FacePresetCycle
        | WardrobeRowKind::FacepaintOpacity
        | WardrobeRowKind::LipFullness
        | WardrobeRowKind::LipUpper
        | WardrobeRowKind::LipLower
        | WardrobeRowKind::LipWidth
        | WardrobeRowKind::LipCorners => {
            commit_current_face_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::ResetAll => {
            reset_to_stock(now_ms);
        }
        // Pressing A / Enter on `Body Preset` or any body slider row saves & applies your current body
        // without changing the highlighted row.
        _ => {
            commit_current_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
    }
}

fn step_row(idx: usize, dir: f32, fine: bool, now_ms: u64) {
    let slot_hint = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let Some(&row) = rows_for_slot(slot_hint).get(idx) else { return };
    // Action-only buttons require explicit Select (`A` / `Enter`) so bumping Left/Right never
    // accidentally creates duplicate preset files, deletes a preset, or resets your sculpt.
    if matches!(
        row,
        WardrobeRowKind::SaveNewPreset
            | WardrobeRowKind::SaveCurrentPreset
            | WardrobeRowKind::RenamePreset
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::ClearAllMakeup
            | WardrobeRowKind::RemoveAllBodyHair
            | WardrobeRowKind::DeleteCustomPreset
            | WardrobeRowKind::ResetAll
    ) {
        return;
    }
    let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", sl.display_name()),
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });

    if LOG_INTERACT_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!("vi_body [step]: idx={idx} row={row:?} dir={dir:+.0} fine={fine}");
    }

    let mut auto_assign_slug: Option<String> = None;
    let mut auto_assign_face_slug: Option<String> = None;
    let mut apply_face_groom: Option<std::collections::BTreeMap<String, String>> = None;
    match row {
        WardrobeRowKind::PresetCycle => {
            let list = state::preset_list_for_slot(slot);
            if !list.is_empty() {
                let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                let step = if dir >= 0.0 { 1isize } else { -1isize };
                s.preset_cycle_idx =
                    (s.preset_cycle_idx as isize + step).rem_euclid(list.len() as isize) as usize;
                let (slug, _) = list[s.preset_cycle_idx].clone();
                // Switching Body Preset ONLY updates body morphs/bones/body details —
                // Facepaint, Eyebrow Color, 3D Lip Sculpt, and Hair/Makeup/Piercings/Tattoos stay 100% intact!
                if slug.is_empty() {
                    draft.clear_body_to_stock();
                } else if let Some(p) = state::load_preset_by_slug(&slug) {
                    draft.apply_body_only_from(&p);
                }
                // If migrating off a legacy combined preset that had face data and no separate
                // Face Preset is assigned yet, mark face dirty so leaving Body Studio preserves it!
                if s.selected_face_slug.as_deref().unwrap_or("").is_empty()
                    && draft.has_any_face_data()
                {
                    s.modified_face_sliders = true;
                }
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                auto_assign_slug = Some(slug);
            }
        }
        WardrobeRowKind::FacePresetCycle => {
            let list = state::face_preset_list_for_slot(slot);
            if !list.is_empty() {
                let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                let step = if dir >= 0.0 { 1isize } else { -1isize };
                s.face_preset_cycle_idx =
                    (s.face_preset_cycle_idx as isize + step).rem_euclid(list.len() as isize) as usize;
                let (slug, disp_name) = list[s.face_preset_cycle_idx].clone();
                if slug.is_empty() {
                    s.selected_face_slug = Some(String::new());
                    s.selected_face_name = None;
                } else if let Some(fp) = state::load_face_preset_by_slug(&slug) {
                    // Switching Face Preset ONLY updates face fields & face/head grooming —
                    // Body morphs, bones, and body details stay 100% intact!
                    draft.apply_face_from(&fp);
                    s.selected_face_slug = Some(slug.clone());
                    s.selected_face_name = Some(fp.name.clone());
                    if !fp.grooming.is_empty() {
                        apply_face_groom = Some(fp.grooming.clone());
                    }
                    char_mix::queue_apply_preset_mix(
                        slot,
                        fp.char_face_key.as_deref(),
                        fp.char_hair_key.as_deref(),
                        fp.char_body_key.as_deref(),
                        now_ms,
                    );
                } else {
                    s.selected_face_slug = Some(slug.clone());
                    s.selected_face_name = Some(disp_name);
                }
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                auto_assign_face_slug = Some(slug);
            }
            hair_makeup::clear_live_skin_tone_override(slot);
        }
        WardrobeRowKind::CharFace | WardrobeRowKind::CharHair | WardrobeRowKind::CharBody => {
            let ch = match row {
                WardrobeRowKind::CharFace => MixChannel::Face,
                WardrobeRowKind::CharHair => MixChannel::Hair,
                _ => MixChannel::Body,
            };
            // Holding Shift / LT jumps ±10 characters at once for rapid roster browsing.
            let mag = if fine { 10 } else { 1 };
            let delta = if dir >= 0.0 { mag } else { -mag };
            let _ = char_mix::step(slot, ch, delta, now_ms);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::Groom(cat) => {
            hair_makeup::step(cat, dir, now_ms);
            if is_face_groom_category(cat) {
                if let Ok(mut s) = SESSION.lock() {
                    s.modified_face_sliders = true;
                    s.dirty_session = true;
                    s.pending_delete_face_slug = None;
                }
            } else if slot.is_male()
                && matches!(
                    cat,
                    GroomCategory::ChestHair
                        | GroomCategory::LegHair
                        | GroomCategory::FullBodyHair
                )
            {
                let removed = hair_makeup::selected_item(cat) == 0;
                match cat {
                    GroomCategory::ChestHair => draft.details.chest_hair_removed = removed,
                    GroomCategory::LegHair => draft.details.leg_hair_removed = removed,
                    GroomCategory::FullBodyHair => draft.details.full_body_hair_removed = removed,
                    _ => {}
                }
                state::set_ingame_draft(Some((slot, draft)));
                body_details::update_desired_details();
                if let Ok(mut s) = SESSION.lock() {
                    s.modified_sliders = true;
                    s.dirty_session = true;
                    s.pending_delete_slug = None;
                }
            }
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::EyebrowColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.eyebrow_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.eyebrow_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipPreset => {
            let all = LipShapePreset::ALL;
            let pos = all.iter().position(|&t| t == draft.lips.preset).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.lips.apply_preset(all[next], slot.is_male());
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipFullness => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.fullness = ((draft.lips.fullness + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipUpper => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.upper_lip = ((draft.lips.upper_lip + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipLower => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.lower_lip = ((draft.lips.lower_lip + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipWidth => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.width = ((draft.lips.width + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipCorners => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.corners = ((draft.lips.corners + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::Morph(id, _) => {
            let delta = if fine { 0.02 } else { 0.10 } * dir;
            let (lo, hi) = morph_bounds(id, draft.uncapped);
            let next = (draft.get_morph(id) + delta).clamp(lo, hi);
            draft.set_morph(id, next);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisLength => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_length = (draft.bones.penis_length + d).clamp(0.45, 2.50);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisGirth => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_girth = (draft.bones.penis_girth + d).clamp(0.50, 2.20);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisHead => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_head = (draft.bones.penis_head + d).clamp(0.60, 2.00);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ScrotumSize => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.scrotum_size = (draft.bones.scrotum_size + d).clamp(0.50, 2.20);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BreastBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.breast_bone_scale = (draft.bones.breast_bone_scale + d).clamp(0.60, 1.90);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ButtBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.butt_bone_scale = (draft.bones.butt_bone_scale + d).clamp(0.60, 1.90);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::WaistBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.waist_bone_scale = (draft.bones.waist_bone_scale + d).clamp(0.65, 1.60);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ThighBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.thigh_bone_scale = (draft.bones.thigh_bone_scale + d).clamp(0.70, 1.75);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::CalfBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.calf_bone_scale = (draft.bones.calf_bone_scale + d).clamp(0.70, 1.75);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::NormalTier => {
            let all = NormalTier::ALL;
            let pos = all.iter().position(|&t| t == draft.normal_tier).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.normal_tier = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Cellulite => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.cellulite = ((draft.details.cellulite + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::StretchmarksStyle => {
            let all = StretchmarksStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.stretchmarks_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.stretchmarks_style = all[next];
            if draft.details.stretchmarks_style == StretchmarksStyle::Off {
                draft.details.stretchmarks = 0.0;
            } else if draft.details.stretchmarks < 0.05 {
                draft.details.stretchmarks = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Stretchmarks => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.stretchmarks = ((draft.details.stretchmarks + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.stretchmarks < 0.005 {
                draft.details.stretchmarks = 0.0;
                draft.details.stretchmarks_style = StretchmarksStyle::Off;
            } else if draft.details.stretchmarks_style == StretchmarksStyle::Off {
                draft.details.stretchmarks_style = StretchmarksStyle::HipsThighs;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::TanlinesStyle => {
            let all = TanlinesStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.tanlines_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.tanlines_style = all[next];
            if draft.details.tanlines_style == TanlinesStyle::Off {
                draft.details.tanlines = 0.0;
            } else if draft.details.tanlines < 0.05 {
                draft.details.tanlines = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Tanlines => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.tanlines = ((draft.details.tanlines + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.tanlines < 0.005 {
                draft.details.tanlines = 0.0;
                draft.details.tanlines_style = TanlinesStyle::Off;
            } else if draft.details.tanlines_style == TanlinesStyle::Off {
                draft.details.tanlines_style = TanlinesStyle::Bikini;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BodySweat => {
            let d = if fine { 0.02 } else { 0.05 } * dir;
            draft.details.body_sweat = ((draft.details.body_sweat + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BodyOil => {
            let d = if fine { 0.02 } else { 0.05 } * dir;
            draft.details.body_oil = ((draft.details.body_oil + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::HeadEthnicity => {
            let all = HeadEthnicity::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.head_ethnicity)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.head_ethnicity = all[next];
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            if !char_mix::is_face_mixed(slot) {
                hair_makeup::select_skin_tone_item(draft.details.head_ethnicity.default_skin_tone_item(), now_ms);
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::BodySkinShade => {
            let all = BodySkinShade::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.body_skin_shade)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.body_skin_shade = all[next];
            if char_mix::is_face_mixed(slot) {
                if matches!(draft.details.body_skin_shade, BodySkinShade::MatchEthnicity) {
                    char_mix::clear_manual_skin_override(slot);
                    let face_tone = char_mix::active_face_skin_tone_piece(slot)
                        .map(|(it, _)| it)
                        .unwrap_or(0);
                    hair_makeup::select_skin_tone_item(face_tone, now_ms);
                    hair_makeup::clear_live_skin_tone_override(slot);
                } else {
                    let tone_item = draft.details.body_skin_shade.default_skin_tone_item();
                    char_mix::mark_manual_skin_override_item(slot, tone_item);
                    hair_makeup::select_skin_tone_item(tone_item, now_ms);
                }
            } else {
                let tone_item = match draft.details.body_skin_shade {
                    BodySkinShade::MatchEthnicity => draft.details.head_ethnicity.default_skin_tone_item(),
                    explicit => explicit.default_skin_tone_item(),
                };
                hair_makeup::select_skin_tone_item(tone_item, now_ms);
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::EyeColor => {
            let all = EyeColor::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.eye_color)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.eye_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintStyle => {
            let all = FacepaintStyle::ALL;
            let pos = all
                .iter()
                .position(|&t| t == draft.details.facepaint_style)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_style = all[next];
            if draft.details.facepaint_style != FacepaintStyle::Off
                && draft.details.facepaint_opacity < 0.05
            {
                draft.details.facepaint_opacity = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintColor => {
            let all = FacepaintColor::ALL;
            let pos = all
                .iter()
                .position(|&c| c == draft.details.facepaint_color)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_color = all[next];
            if draft.details.facepaint_color != FacepaintColor::Default {
                if draft.details.facepaint_style == FacepaintStyle::Off {
                    draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
                }
                if draft.details.facepaint_opacity < 0.05 {
                    draft.details.facepaint_opacity = 1.0;
                }
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintFinish => {
            let all = FacepaintFinish::ALL;
            let pos = all
                .iter()
                .position(|&f| f == draft.details.facepaint_finish)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_finish = all[next];
            if draft.details.facepaint_style == FacepaintStyle::Off {
                draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if draft.details.facepaint_opacity < 0.05 {
                draft.details.facepaint_opacity = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintOpacity => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.facepaint_opacity =
                ((draft.details.facepaint_opacity + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.facepaint_opacity > 0.0
                && draft.details.facepaint_style == FacepaintStyle::Off
            {
                draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::PubicHairStyle => {
            let all = PubicHairStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.pubic_hair_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.pubic_hair_style = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PubicHairColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.pubic_hair_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.pubic_hair_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ArmpitHairStyle => {
            let all = ArmpitHairStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.armpit_hair_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.armpit_hair_style = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ArmpitHairColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.armpit_hair_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.armpit_hair_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ArmHair => {
            draft.details.arm_hair_removed = !draft.details.arm_hair_removed;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Uncapped => {
            draft.uncapped = !draft.uncapped;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::SaveNewPreset
        | WardrobeRowKind::SaveCurrentPreset
        | WardrobeRowKind::RenamePreset
        | WardrobeRowKind::SaveNewFacePreset
        | WardrobeRowKind::SaveCurrentFacePreset
        | WardrobeRowKind::RenameFacePreset
        | WardrobeRowKind::DeleteFacePreset
        | WardrobeRowKind::ClearAllMakeup
        | WardrobeRowKind::RemoveAllBodyHair
        | WardrobeRowKind::DeleteCustomPreset
        | WardrobeRowKind::ResetAll => return,
    }

    state::set_ingame_draft(Some((slot, draft)));
    if let Some(slug) = auto_assign_slug {
        // Persist body preset selection immediately without overwriting the active Face Preset!
        state::assign_preset_slug(slot, slug);
    }
    if let Some(fslug) = auto_assign_face_slug {
        // Persist face preset selection immediately without overwriting the active Body Preset!
        state::assign_face_preset_slug(slot, fslug);
    }
    if let Some(g) = apply_face_groom {
        hair_makeup::apply_saved_face_grooming(&g, now_ms);
    }
    refresh_all_labels(now_ms);
}

pub(crate) fn is_face_groom_category(cat: GroomCategory) -> bool {
    !matches!(
        cat,
        GroomCategory::ChestHair
            | GroomCategory::LegHair
            | GroomCategory::FullBodyHair
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooHands
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg
    )
}

fn is_face_row(row: WardrobeRowKind) -> bool {
    matches!(
        row,
        WardrobeRowKind::FacePresetCycle
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::CharFace
            | WardrobeRowKind::CharHair
            | WardrobeRowKind::CharBody
            | WardrobeRowKind::ClearAllMakeup
            | WardrobeRowKind::HeadEthnicity
            | WardrobeRowKind::BodySkinShade
            | WardrobeRowKind::EyeColor
            | WardrobeRowKind::FacepaintStyle
            | WardrobeRowKind::FacepaintColor
            | WardrobeRowKind::FacepaintFinish
            | WardrobeRowKind::FacepaintOpacity
            | WardrobeRowKind::EyebrowColor
            | WardrobeRowKind::LipPreset
            | WardrobeRowKind::LipFullness
            | WardrobeRowKind::LipUpper
            | WardrobeRowKind::LipLower
            | WardrobeRowKind::LipWidth
            | WardrobeRowKind::LipCorners
    )
}

fn reset_single_row(idx: usize, now_ms: u64) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else { return };
    let Some(&row) = rows_for_slot(slot).get(idx) else { return };
    match row {
        WardrobeRowKind::CharFace | WardrobeRowKind::CharHair | WardrobeRowKind::CharBody => {
            let ch = match row {
                WardrobeRowKind::CharFace => MixChannel::Face,
                WardrobeRowKind::CharHair => MixChannel::Hair,
                _ => MixChannel::Body,
            };
            char_mix::reset_channel(slot, ch, now_ms);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::Groom(cat) => {
            hair_makeup::reset_category(cat, now_ms);
            if is_face_groom_category(cat) {
                if let Ok(mut s) = SESSION.lock() {
                    s.modified_face_sliders = true;
                    s.dirty_session = true;
                    s.pending_delete_face_slug = None;
                }
            } else if slot.is_male()
                && matches!(
                    cat,
                    GroomCategory::ChestHair
                        | GroomCategory::LegHair
                        | GroomCategory::FullBodyHair
                )
            {
                match cat {
                    GroomCategory::ChestHair => draft.details.chest_hair_removed = true,
                    GroomCategory::LegHair => draft.details.leg_hair_removed = true,
                    GroomCategory::FullBodyHair => draft.details.full_body_hair_removed = true,
                    _ => {}
                }
                state::set_ingame_draft(Some((slot, draft)));
                body_details::update_desired_details();
                if let Ok(mut s) = SESSION.lock() {
                    s.modified_sliders = true;
                    s.dirty_session = true;
                    s.pending_delete_slug = None;
                }
            }
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::EyebrowColor => draft.details.eyebrow_color = HairColorChoice::MatchHead,
        WardrobeRowKind::HeadEthnicity => {
            draft.details.head_ethnicity = HeadEthnicity::Default;
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            if !char_mix::is_face_mixed(slot) {
                hair_makeup::select_skin_tone_item(0, now_ms);
            }
        }
        WardrobeRowKind::BodySkinShade => {
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            if char_mix::is_face_mixed(slot) {
                char_mix::clear_manual_skin_override(slot);
                let face_tone = char_mix::active_face_skin_tone_piece(slot)
                    .map(|(it, _)| it)
                    .unwrap_or(0);
                hair_makeup::select_skin_tone_item(face_tone, now_ms);
                hair_makeup::clear_live_skin_tone_override(slot);
            } else {
                hair_makeup::select_skin_tone_item(draft.details.head_ethnicity.default_skin_tone_item(), now_ms);
            }
        }
        WardrobeRowKind::EyeColor => draft.details.eye_color = EyeColor::Default,
        WardrobeRowKind::LipPreset => draft.lips = body_core::LipSculpt::default(),
        WardrobeRowKind::LipFullness => draft.lips.fullness = 0.0,
        WardrobeRowKind::LipUpper => draft.lips.upper_lip = 0.0,
        WardrobeRowKind::LipLower => draft.lips.lower_lip = 0.0,
        WardrobeRowKind::LipWidth => draft.lips.width = 0.0,
        WardrobeRowKind::LipCorners => draft.lips.corners = 0.0,
        WardrobeRowKind::Morph(id, _) => draft.set_morph(id, 0.0),
        WardrobeRowKind::PenisLength => draft.bones.penis_length = 1.0,
        WardrobeRowKind::PenisGirth => draft.bones.penis_girth = 1.0,
        WardrobeRowKind::PenisHead => draft.bones.penis_head = 1.0,
        WardrobeRowKind::ScrotumSize => draft.bones.scrotum_size = 1.0,
        WardrobeRowKind::BreastBone => draft.bones.breast_bone_scale = 1.0,
        WardrobeRowKind::ButtBone => draft.bones.butt_bone_scale = 1.0,
        WardrobeRowKind::WaistBone => draft.bones.waist_bone_scale = 1.0,
        WardrobeRowKind::ThighBone => draft.bones.thigh_bone_scale = 1.0,
        WardrobeRowKind::CalfBone => draft.bones.calf_bone_scale = 1.0,
        WardrobeRowKind::NormalTier => draft.normal_tier = NormalTier::Auto,
        WardrobeRowKind::Cellulite => draft.details.cellulite = 0.0,
        WardrobeRowKind::StretchmarksStyle | WardrobeRowKind::Stretchmarks => {
            draft.details.stretchmarks_style = StretchmarksStyle::Off;
            draft.details.stretchmarks = 0.0;
        }
        WardrobeRowKind::TanlinesStyle | WardrobeRowKind::Tanlines => {
            draft.details.tanlines_style = TanlinesStyle::Off;
            draft.details.tanlines = 0.0;
        }
        WardrobeRowKind::BodySweat => draft.details.body_sweat = 0.0,
        WardrobeRowKind::BodyOil => draft.details.body_oil = 0.0,
        WardrobeRowKind::FacepaintStyle => {
            draft.details.facepaint_style = FacepaintStyle::Off;
            draft.details.facepaint_color = FacepaintColor::Default;
            draft.details.facepaint_finish = FacepaintFinish::Glossy;
            draft.details.facepaint_opacity = 0.0;
        }
        WardrobeRowKind::FacepaintColor => draft.details.facepaint_color = FacepaintColor::Default,
        WardrobeRowKind::FacepaintFinish => draft.details.facepaint_finish = FacepaintFinish::Glossy,
        WardrobeRowKind::FacepaintOpacity => draft.details.facepaint_opacity = 0.0,
        WardrobeRowKind::PubicHairStyle => draft.details.pubic_hair_style = PubicHairStyle::Default,
        WardrobeRowKind::PubicHairColor => draft.details.pubic_hair_color = HairColorChoice::MatchHead,
        WardrobeRowKind::ArmpitHairStyle => draft.details.armpit_hair_style = ArmpitHairStyle::Default,
        WardrobeRowKind::ArmpitHairColor => draft.details.armpit_hair_color = HairColorChoice::MatchHead,
        WardrobeRowKind::ArmHair => draft.details.arm_hair_removed = false,
        WardrobeRowKind::Uncapped => draft.uncapped = false,
        _ => return,
    }
    let face_row = is_face_row(row);
    if let Ok(mut s) = SESSION.lock() {
        if face_row {
            s.modified_face_sliders = true;
            s.pending_delete_face_slug = None;
        } else {
            s.modified_sliders = true;
            s.pending_delete_slug = None;
        }
        s.dirty_session = true;
    }
    state::set_ingame_draft(Some((slot, draft)));
    refresh_all_labels(now_ms);
}

fn enter_body_tab(now_ms: u64) {
    let slot = active_player_slot();
    let cur_slug = state::assigned_slug(slot);
    let list = state::preset_list_for_slot(slot);
    let cycle_idx = list.iter().position(|(slug, _)| slug == &cur_slug).unwrap_or(0);
    let valid_slug = list
        .get(cycle_idx)
        .map(|(slug, _)| slug.clone())
        .unwrap_or_default();

    let cur_face_slug = state::assigned_face_slug(slot);
    let face_list = state::face_preset_list_for_slot(slot);
    let face_cycle_idx = face_list
        .iter()
        .position(|(slug, _)| slug == &cur_face_slug)
        .unwrap_or(0);
    let (valid_face_slug, valid_face_name) = face_list
        .get(face_cycle_idx)
        .map(|(slug, name)| {
            if slug.is_empty() {
                (String::new(), None)
            } else {
                (slug.clone(), Some(name.clone()))
            }
        })
        .unwrap_or_else(|| (String::new(), None));

    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if !s.on_body_tab {
        s.active_slot = slot;
        s.active_category = None;
        s.pending_category_enter = None;
        s.focused_idx = 0;
        s.preset_cycle_idx = cycle_idx;
        s.selected_slug = Some(valid_slug);
        s.modified_sliders = false;
        s.face_preset_cycle_idx = face_cycle_idx;
        s.selected_face_slug = Some(valid_face_slug);
        s.selected_face_name = valid_face_name;
        s.modified_face_sliders = false;
        s.dirty_session = false;
        s.saved_notice_until = 0;
        s.saved_notice_is_face = false;
        s.notice_was_active = false;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        let draft = state::effective_preset(slot).unwrap_or_else(|| {
            BodyPreset::stock(
                "Vanilla Stock",
                if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        drop(s);
        IN_WARDROBE.store(true, Ordering::Release);
        // Clear stale GC `shop_item` pointers & list pointers so re-entering `Body Studio`
        // (e.g. after equipping `OUTFITS -> Naked`) always captures the freshly constructed `ItemSource`.
        clear_live_items();
        state::set_ingame_draft(Some((slot, draft)));
        hair_makeup::on_enter_body_tab(slot);
        let mix_ped = wardrobe_naked::target_peds_for_wardrobe_edit()
            .into_iter()
            .next()
            .map(|(p, _)| p)
            .or_else(rva::local_player_ped)
            .unwrap_or(0);
        char_mix::begin_session(slot, mix_ped);
        // Update both ping-pong slots silently BEFORE `on_body_tab = true` so Scaleform reads
        // fresh labels directly from `CatalogNode.hash` (`ha`) on frame 0 with zero spurious redraw!
        refresh_all_labels(now_ms);
        if let Ok(mut s) = SESSION.lock() {
            s.in_wardrobe = true;
            s.tab_bar_visible = true;
            s.wardrobe_gone_checks = 0;
            s.on_body_tab = true;
            s.active_category = None;
            s.pending_category_enter = None;
            s.cat_entered_ms = 0;
            ON_BODY_TAB.store(true, Ordering::Release);
            s.body_tab_entered_ms = now_ms;
            s.last_stale_check_ms = now_ms;
            s.non_body_checks = 0;
        }
        wardrobe_naked::on_body_tab_entered(now_ms);
        tracing::info!("vi_body: entered native Wardrobe 'Body Studio' tab for {}", slot.display_name());
    }
}

/// Transitions from the 9-category Body Studio top menu into a specific category's slider list
/// while preserving the active Body Studio session & unsaved draft.
fn enter_active_category(cat: StudioCategory, now_ms: u64) {
    let already = SESSION
        .lock()
        .is_ok_and(|s| s.on_body_tab && s.active_category == Some(cat));
    if already {
        return;
    }
    if !SESSION.lock().is_ok_and(|s| s.on_body_tab) {
        enter_body_tab(now_ms);
    }
    clear_live_items();
    for d in &ROW_DIRTY {
        d.store(false, Ordering::Release);
    }
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    if let Ok(mut s) = SESSION.lock() {
        s.active_category = None;
        s.pending_category_enter = None;
    }
    // Silently refresh all ping-pong label pairs while `active_category == None` so every row in
    // `cat` has fresh text at its base `CatalogNode.hash` (`ha`) on frame 0!
    refresh_all_labels(now_ms);
    if let Ok(mut s) = SESSION.lock() {
        s.active_category = Some(cat);
        s.pending_category_enter = None;
        s.focused_idx = 0;
        s.tab_bar_visible = false;
        s.prev_lr = 0;
        s.hold_started_ms = 0;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        s.body_tab_entered_ms = now_ms;
        s.cat_entered_ms = now_ms;
        s.last_select_ms = now_ms;
        s.last_stale_check_ms = now_ms;
        s.non_body_checks = 0;
    }
    RESCAN_AFTER_MS.store(now_ms.saturating_add(220), Ordering::Release);
    tracing::info!("vi_body: entered Body Studio category {:?}", cat.label());
}

/// Pops from an open Body Studio category back up to the 9-category Body Studio top menu without
/// leaving Body Studio or discarding the live draft.
fn exit_active_category(now_ms: u64) {
    cancel_naming_mode(now_ms);
    let prev_cat = {
        let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let prev = s.active_category.take();
        if prev.is_none() {
            return;
        }
        s.pending_category_enter = None;
        s.focused_idx = prev.map(|c| c.index()).unwrap_or(0);
        s.tab_bar_visible = true;
        s.prev_lr = 0;
        s.hold_started_ms = 0;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        s.body_tab_entered_ms = now_ms;
        s.cat_entered_ms = 0;
        s.last_cat_exit_ms = now_ms;
        s.last_stale_check_ms = now_ms;
        s.non_body_checks = 0;
        prev
    };
    clear_live_items();
    for d in &ROW_DIRTY {
        d.store(false, Ordering::Release);
    }
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    RESCAN_AFTER_MS.store(0, Ordering::Release);
    refresh_all_labels(now_ms);
    face_lips::set_grills_preview(false, &[], now_ms);
    bones::set_armpit_preview(false, &[], now_ms);
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    wardrobe_cam::update(ZoomZone::Full, slot, now_ms);
    if let Some(c) = prev_cat {
        tracing::info!("vi_body: returned from Body Studio category {:?} to category menu", c.label());
    }
}

fn leave_body_tab(reason: &str) {
    cancel_naming_mode(crate::now_ms());
    let (slot, commit_body, commit_face) = {
        let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if !s.on_body_tab {
            return;
        }
        s.on_body_tab = false;
        s.active_category = None;
        s.pending_category_enter = None;
        s.cat_entered_ms = 0;
        ON_BODY_TAB.store(false, Ordering::Release);
        s.non_body_checks = 0;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        (s.active_slot, s.modified_sliders, s.modified_face_sliders)
    };
    char_mix::end_session(slot);
    let now = crate::now_ms();
    if commit_body {
        commit_current_draft(now, false);
    }
    if commit_face {
        commit_current_face_draft(now, false);
    }
    let should_commit = commit_body || commit_face;
    if reason.contains("exit") || reason.contains("closed") || reason.contains("non-wardrobe") {
        face_lips::clear_grills_preview_immediate();
        bones::clear_armpit_preview_immediate();
        wardrobe_cam::reset_immediate();
    } else {
        face_lips::set_grills_preview(false, &[], now);
        bones::set_armpit_preview(false, &[], now);
        let slot = SESSION
            .lock()
            .map(|s| s.active_slot)
            .unwrap_or_else(|_| active_player_slot());
        wardrobe_cam::update(ZoomZone::Full, slot, crate::now_ms());
    }
    state::set_ingame_draft(None);
    clear_live_items();
    LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
    for d in &ROW_DIRTY {
        d.store(false, Ordering::Release);
    }
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    tracing::info!("vi_body: left native Wardrobe 'Body Studio' tab ({reason}, committed={should_commit})");
}

/// Script-thread 60 Hz tick: drives native `OUTFITS -> Naked` discovery & atomic stripping,
/// plus smooth hold-repeat Left/Right scrubbing (D-Pad, Left Stick, Arrow keys, or A/D) while
/// the player is inside our native Wardrobe `"Body Studio"` tab.
pub fn tick(now_ms: u64) {
    track_salon_menu(now_ms);
    // Drain any queued save/delete/reset feed toast safely on the game script thread.
    if let Some((title, body)) = PENDING_TOAST.try_lock().ok().and_then(|mut g| g.take()) {
        unsafe {
            let _ = rva::post_feed_toast(&title, &body, 3.0);
        }
    }

    let (
        mut in_wardrobe,
        cur_tab,
        mut on_tab,
        mut active_cat,
        pending_cat,
        focused,
        prev_lr,
        hold_started,
        last_step,
        notice_expired,
        wardrobe_opened_ms,
        body_entered_ms,
        last_stale_ms,
    ) = match SESSION.lock() {
        Ok(mut s) => {
            let expired = s.notice_was_active && now_ms >= s.saved_notice_until;
            if expired {
                s.notice_was_active = false;
            }
            (
                s.in_wardrobe,
                s.cur_tab,
                s.on_body_tab,
                s.active_category,
                s.pending_category_enter,
                s.focused_idx,
                s.prev_lr,
                s.hold_started_ms,
                s.last_step_ms,
                expired,
                s.wardrobe_opened_ms,
                s.body_tab_entered_ms,
                s.last_stale_check_ms,
            )
        }
        Err(_) => return,
    };
    let last_cat = LAST_CATALOG.load(Ordering::Acquire);
    if is_non_wardrobe_catalog_active(last_cat) {
        if on_tab {
            leave_body_tab("non-wardrobe catalog active");
            on_tab = false;
            active_cat = None;
        }
        if in_wardrobe || IN_WARDROBE.load(Ordering::Acquire) {
            IN_WARDROBE.store(false, Ordering::Release);
            if let Ok(mut s) = SESSION.lock() {
                s.in_wardrobe = false;
                s.tab_bar_visible = false;
                s.wardrobe_gone_checks = 0;
            }
            wardrobe_naked::on_non_wardrobe_catalog();
            in_wardrobe = false;
        }
    }
    wardrobe_naked::tick(now_ms, in_wardrobe, cur_tab, on_tab);
    hair_makeup::tick(now_ms);
    if on_tab {
        if let Some((preview_ped, _)) = wardrobe_naked::target_peds_for_wardrobe_edit().into_iter().next() {
            if char_mix::tick_pending_live_apply(preview_ped, now_ms) {
                refresh_all_labels(now_ms);
            }
        }
        let prefetch_slot = SESSION
            .lock()
            .map(|s| s.active_slot)
            .unwrap_or_else(|_| active_player_slot());
        let focused_mix_ch = resolve_focused_global_idx(prefetch_slot, active_cat, focused)
            .and_then(|gidx| rows_for_slot(prefetch_slot).get(gidx))
            .and_then(|r| match r {
                WardrobeRowKind::CharFace => Some(MixChannel::Face),
                WardrobeRowKind::CharHair => Some(MixChannel::Hair),
                WardrobeRowKind::CharBody => Some(MixChannel::Body),
                _ => None,
            });
        char_mix::tick_prefetch(prefetch_slot, focused_mix_ch, now_ms);
    }
    // Self-heal if `SHOP_ROOT` just populated Body Studio rows or categories while `in_wardrobe` had drifted false.
    if !in_wardrobe && !is_non_wardrobe_catalog_active(last_cat) {
        let seen_ms = LAST_BODY_LIST_SEEN_MS.load(Ordering::Acquire);
        if seen_ms != 0 && now_ms.saturating_sub(seen_ms) <= 500 {
            let view = detect_live_body_shop_view(current_script_ctx());
            if view != BodyShopView::None {
                IN_WARDROBE.store(true, Ordering::Release);
                let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = true;
                    s.tab_bar_visible = matches!(view, BodyShopView::CategoryMenu);
                    s.wardrobe_gone_checks = 0;
                    if bidx != u32::MAX {
                        s.cur_tab = bidx;
                    }
                }
                enter_body_tab(now_ms);
                if let BodyShopView::SliderRows(cat) = view {
                    enter_active_category(cat, now_ms);
                    active_cat = Some(cat);
                }
                in_wardrobe = true;
                on_tab = true;
            }
        }
    }
    if !in_wardrobe {
        cancel_naming_mode(now_ms);
        face_lips::clear_grills_preview_immediate();
        bones::clear_armpit_preview_immediate();
        wardrobe_cam::reset_immediate();
        return;
    }
    // If Wardrobe was closed via `B` (Back at top level) instead of `Exit`, detect that
    // `SHOP_ROOT` has been destroyed for ~1s and cleanly reset `in_wardrobe`.
    if !on_tab && now_ms.saturating_sub(wardrobe_opened_ms) >= 1500 {
        let shop_live = resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
        if shop_live {
            if let Ok(mut s) = SESSION.lock() {
                s.wardrobe_gone_checks = 0;
            }
        } else {
            let gone = SESSION
                .lock()
                .map(|mut s| {
                    s.wardrobe_gone_checks = s.wardrobe_gone_checks.saturating_add(1);
                    if s.wardrobe_gone_checks >= 60 {
                        s.in_wardrobe = false;
                        s.tab_bar_visible = false;
                        s.wardrobe_gone_checks = 0;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if gone {
                IN_WARDROBE.store(false, Ordering::Release);
                wardrobe_naked::on_wardrobe_exit(now_ms);
                face_lips::clear_grills_preview_immediate();
                bones::clear_armpit_preview_immediate();
                wardrobe_cam::reset_immediate();
                return;
            }
        }
    }
    // Auto-sync into Body Studio if the Xbox title's live `SHOP_ROOT` just populated our Body Studio
    // categories or slider rows (e.g. after returning from a clothing subcategory or switching tabs).
    // Respect a 450ms cooldown after any tab switch so we never hijack an outgoing tab mid-transition.
    if !on_tab {
        let seen_ms = LAST_BODY_LIST_SEEN_MS.load(Ordering::Acquire);
        let past_switch = SESSION
            .lock()
            .is_ok_and(|s| now_ms.saturating_sub(s.last_tab_switch_ms) >= 450);
        if seen_ms != 0 && past_switch && now_ms.saturating_sub(seen_ms) <= 500 {
            let view = detect_live_body_shop_view(current_script_ctx());
            if view != BodyShopView::None {
                LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
                let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
                if bidx != u32::MAX {
                    if let Ok(mut s) = SESSION.lock() {
                        s.cur_tab = bidx;
                    }
                }
                enter_body_tab(now_ms);
                if let BodyShopView::SliderRows(cat) = view {
                    enter_active_category(cat, now_ms);
                    active_cat = Some(cat);
                }
                on_tab = true;
            }
        }
    }
    let active_slot_for_cam = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    if !on_tab {
        face_lips::set_grills_preview(false, &[], now_ms);
        bones::set_armpit_preview(false, &[], now_ms);
        wardrobe_cam::update(ZoomZone::Full, active_slot_for_cam, now_ms);
        return;
    }

    // Fast-path sync right after clicking a category on the 9-category menu: if the Xbox title
    // served the category's children from cache without firing `hook_cat_subcats`, detect the
    // newly populated slider list immediately!
    if active_cat.is_none() {
        if let Some((_pcat, pts)) = pending_cat {
            if now_ms.saturating_sub(pts) <= 1500 && now_ms.saturating_sub(last_stale_ms) >= 60 {
                let cur_ctx = current_script_ctx();
                if cur_ctx != 0 {
                    if let Ok(mut s) = SESSION.lock() {
                        s.last_stale_check_ms = now_ms;
                    }
                    if let BodyShopView::SliderRows(live_cat) = detect_live_body_shop_view(cur_ctx) {
                        enter_active_category(live_cat, now_ms);
                        active_cat = Some(live_cat);
                    }
                }
            } else if now_ms.saturating_sub(pts) > 1500 {
                if let Ok(mut s) = SESSION.lock() {
                    s.pending_category_enter = None;
                }
            }
        }
    }

    let focused_global = resolve_focused_global_idx(active_slot_for_cam, active_cat, focused);
    let focused_row = focused_global.and_then(|gidx| rows_for_slot(active_slot_for_cam).get(gidx).copied());
    // Smoothly open the character's mouth via native `FaceEngine` DOFs whenever browsing
    // `Teeth / Grills` so upper & lower grills are clearly visible in the Face closeup!
    if matches!(focused_row, Some(WardrobeRowKind::Groom(GroomCategory::TeethGrills))) {
        let skels: Vec<usize> = wardrobe_naked::target_peds_for_player()
            .into_iter()
            .filter_map(|(ped, _)| rva::entity_skeleton(ped))
            .collect();
        face_lips::set_grills_preview(true, &skels, now_ms);
    } else {
        face_lips::set_grills_preview(false, &[], now_ms);
    }
    // Smoothly raise both arms up & outward whenever browsing `Armpit Hair` / `Armpit Hair Color`
    // so both Jason and Lucia/Mandy/Vicky clearly expose their armpits in the Armpits closeup!
    if matches!(
        focused_row,
        Some(WardrobeRowKind::ArmpitHairStyle | WardrobeRowKind::ArmpitHairColor)
    ) {
        let skels: Vec<usize> = wardrobe_naked::target_peds_for_player()
            .into_iter()
            .filter_map(|(ped, _)| rva::entity_skeleton(ped))
            .collect();
        bones::set_armpit_preview(true, &skels, now_ms);
    } else {
        bones::set_armpit_preview(false, &[], now_ms);
    }
    // Drive Rockstar's real native `camScriptDirector` zoom camera matching the focused row:
    // - On the 9-category top menu (`focused_row == None`) -> Full body Wardrobe camera.
    // - Armpit Hair / Color        -> Armpits upper-torso closeup (`22°` FOV + arms raised)
    // - Fingernails / Hand Tattoos -> Hands closeup (`20°` FOV)
    // - Toenails                   -> Feet closeup (`24°` FOV)
    // - Hair / Makeup / Lips / 3D Lip Shape / Brows / Brow Color / Lashes / Facial Hair / Piercings / Grills / Head Tattoos -> Face portrait closeup (`20°` FOV)
    // - Body Tattoos / Body Hair / Body sliders / Presets -> smooth native interp back to the Xbox title's live Wardrobe camera.
    let desired_zoom = match focused_row {
        Some(WardrobeRowKind::ArmpitHairStyle | WardrobeRowKind::ArmpitHairColor) => {
            ZoomZone::Armpits
        }
        Some(WardrobeRowKind::Groom(GroomCategory::Fingernails | GroomCategory::TattooHands)) => {
            ZoomZone::Hands
        }
        Some(WardrobeRowKind::Groom(GroomCategory::Toenails)) => ZoomZone::Feet,
        Some(WardrobeRowKind::Groom(
            GroomCategory::SkinTone
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg
            | GroomCategory::ChestHair
            | GroomCategory::LegHair
            | GroomCategory::FullBodyHair,
        )) => ZoomZone::Full,
        Some(
            WardrobeRowKind::FacePresetCycle
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::CharFace
            | WardrobeRowKind::CharHair
            | WardrobeRowKind::ClearAllMakeup
            | WardrobeRowKind::Groom(_)
            | WardrobeRowKind::HeadEthnicity
            | WardrobeRowKind::EyeColor
            | WardrobeRowKind::FacepaintStyle
            | WardrobeRowKind::FacepaintColor
            | WardrobeRowKind::FacepaintFinish
            | WardrobeRowKind::FacepaintOpacity
            | WardrobeRowKind::EyebrowColor
            | WardrobeRowKind::LipPreset
            | WardrobeRowKind::LipFullness
            | WardrobeRowKind::LipUpper
            | WardrobeRowKind::LipLower
            | WardrobeRowKind::LipWidth
            | WardrobeRowKind::LipCorners,
        ) => ZoomZone::Face,
        _ => ZoomZone::Full,
    };
    wardrobe_cam::update(desired_zoom, active_slot_for_cam, now_ms);

    // Inline native Preset Naming mode owns all keyboard & controller input until Save or Cancel.
    if tick_naming_mode(now_ms) {
        return;
    }

    // Ground-truth stale-tab & category sync safety: verify `SHOP_ROOT`'s `ItemSource` is still
    // displaying either our 9-category menu or a category's slider list so clothing tabs stay responsive.
    if now_ms.saturating_sub(body_entered_ms) >= 600
        && now_ms.saturating_sub(last_stale_ms) >= 250
    {
        let cur_ctx = current_script_ctx();
        let fast_valid = active_cat.is_some() && has_valid_live_list_for_ctx(cur_ctx);
        if cur_ctx != 0 && !fast_valid {
            if let Ok(mut s) = SESSION.lock() {
                s.last_stale_check_ms = now_ms;
            }
            match detect_live_body_shop_view(cur_ctx) {
                BodyShopView::CategoryMenu => {
                    if active_cat.is_some() {
                        exit_active_category(now_ms);
                        active_cat = None;
                    } else if let Ok(mut s) = SESSION.lock() {
                        s.non_body_checks = 0;
                    }
                }
                BodyShopView::SliderRows(live_cat) => {
                    if active_cat != Some(live_cat) {
                        enter_active_category(live_cat, now_ms);
                        active_cat = Some(live_cat);
                    }
                    if let Ok(mut s) = SESSION.lock() {
                        s.non_body_checks = 0;
                    }
                }
                BodyShopView::None => {
                    let should_leave = SESSION
                        .lock()
                        .map(|mut s| {
                            s.non_body_checks = s.non_body_checks.saturating_add(1);
                            s.non_body_checks >= 2
                        })
                        .unwrap_or(false);
                    if should_leave {
                        leave_body_tab("SHOP_ROOT ItemSource switched away");
                        return;
                    }
                }
            }
        }
    }

    if notice_expired {
        refresh_all_labels(now_ms);
    }

    // Only poll Left/Right slider scrubbing and flush live row redraws while INSIDE a category!
    if active_cat.is_none() {
        return;
    }

    let rescan_at = RESCAN_AFTER_MS.load(Ordering::Acquire);
    if rescan_at != 0 && now_ms >= rescan_at {
        RESCAN_AFTER_MS.store(0, Ordering::Release);
        let _ = rescan_shop_root_for_rows(current_script_ctx(), false);
    }
    let active_slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let Some(global_idx) = resolve_focused_global_idx(active_slot, active_cat, focused) else {
        flush_live_shop_redraw();
        return;
    };
    let (l, r, fine) = poll_slider_lr();
    let cur_lr = u8::from(l) | (u8::from(r) << 1);
    let edge = cur_lr & !prev_lr;
    let is_char_mix = matches!(
        rows_for_slot(active_slot).get(global_idx),
        Some(WardrobeRowKind::CharFace | WardrobeRowKind::CharHair | WardrobeRowKind::CharBody)
    );
    let is_discrete = !is_char_mix
        && matches!(
            rows_for_slot(active_slot).get(global_idx),
            Some(
                WardrobeRowKind::PresetCycle
                    | WardrobeRowKind::FacePresetCycle
                    | WardrobeRowKind::Groom(_)
                    | WardrobeRowKind::HeadEthnicity
                    | WardrobeRowKind::BodySkinShade
                    | WardrobeRowKind::EyeColor
                    | WardrobeRowKind::FacepaintStyle
                    | WardrobeRowKind::FacepaintColor
                    | WardrobeRowKind::FacepaintFinish
                    | WardrobeRowKind::EyebrowColor
                    | WardrobeRowKind::LipPreset
                    | WardrobeRowKind::NormalTier
                    | WardrobeRowKind::Uncapped
            )
        );
    let repeat_ms = if is_char_mix {
        110
    } else if is_discrete {
        240
    } else {
        85
    };
    let held_past_delay = cur_lr != 0 && now_ms.saturating_sub(hold_started) >= 260;
    let repeat = held_past_delay && now_ms.saturating_sub(last_step) >= repeat_ms;
    if let Ok(mut s) = SESSION.lock() {
        s.prev_lr = cur_lr;
        if edge != 0 {
            s.hold_started_ms = now_ms;
            s.last_step_ms = now_ms;
        } else if cur_lr == 0 {
            s.hold_started_ms = 0;
        } else if repeat {
            s.last_step_ms = now_ms;
        }
    }
    if edge != 0 || repeat {
        // Raw keyboard/controller polling bypasses SHOP_MENU. The category and
        // focus sampled at the start of the tick may already have changed.
        if !state::is_enabled()
            || live_slider_category(current_script_ctx(), active_slot) != active_cat
            || !SESSION.lock().is_ok_and(|s| {
                s.in_wardrobe && s.on_body_tab && s.active_category == active_cat
                    && s.active_slot == active_slot && s.focused_idx == focused
            })
        {
            return;
        }
        let dir = if r { 1.0 } else { -1.0 };
        step_row(global_idx, dir, fine, now_ms);
    }
    flush_live_shop_redraw();
}

/// Scans the entire `CAT_WARDROBE` subtree to:
/// 1. Find every `ItemRef` matching the active protagonist's currently worn clothing (`worn_items`),
///    plus the authentic 13-byte `meta` of the leaf node containing that worn item (guaranteed
///    gender-valid for the active protagonist!).
/// 2. Sample fallback `ItemRef`s across start, middle, and end of every subcategory up to `fb_cap`.
fn collect_worn_and_fallback_refs(
    node_ptr: usize,
    depth: usize,
    worn_items: &[u32],
    prioritized: &mut Vec<[u8; 0x18]>,
    matched_leaf_meta: &mut Option<[u8; 13]>,
    fb_cap: usize,
    fallback: &mut Vec<[u8; 0x18]>,
) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let node_hash = unsafe { rd::<u32>(node_ptr) }.unwrap_or(0);
    // Never recurse into our own synthetic nodes (`0xBEBE_90xx`) or Mandy & Vicki's (`0xBEBE_3000`).
    if (node_hash & 0xFFFF_F000) == 0xBEBE_9000 || node_hash == 0xBEBE_3000 {
        return;
    }
    let items_ptr = unsafe { rd::<usize>(node_ptr + 0x28) }.unwrap_or(0);
    let num_items = unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        // 1. Scan ALL items in this leaf for currently-worn matches (guaranteed owned by active ped!).
        if !worn_items.is_empty() && prioritized.len() < 32 {
            for i in 0..num_items.min(2048) {
                if let Some(raw) = unsafe { rd::<[u8; 0x18]>(items_ptr + i * 0x18) } {
                    let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                    if worn_items.contains(&h0) || worn_items.contains(&h1) {
                        if matched_leaf_meta.is_none() {
                            *matched_leaf_meta = unsafe { rd::<[u8; 13]>(node_ptr + 4) };
                        }
                        if !prioritized.contains(&raw) {
                            prioritized.push(raw);
                            if prioritized.len() >= 32 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        // 2. Sample start, middle, and end into fallback pool.
        if fallback.len() < fb_cap {
            let mut push_idx = |i: usize| {
                if fallback.len() >= fb_cap {
                    return;
                }
                if let Some(raw) = unsafe { rd::<[u8; 0x18]>(items_ptr + i * 0x18) } {
                    if !fallback.contains(&raw) {
                        fallback.push(raw);
                    }
                }
            };
            if num_items <= 12 {
                for i in 0..num_items {
                    push_idx(i);
                }
            } else {
                for i in 0..4 {
                    push_idx(i);
                }
                let mid = num_items / 2;
                for i in mid.saturating_sub(2)..(mid + 2).min(num_items) {
                    push_idx(i);
                }
                for i in num_items.saturating_sub(4)..num_items {
                    push_idx(i);
                }
            }
        }
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                collect_worn_and_fallback_refs(
                    child,
                    depth + 1,
                    worn_items,
                    prioritized,
                    matched_leaf_meta,
                    fb_cap,
                    fallback,
                );
            }
        }
    }
}

// The script copies a catalog span into a separate array for each slider row.
// This limit applies only to the placeholder items that make Studio rows visible.
// Keep collecting across all tabs before sampling so we don't bias the first tab.
const STUDIO_VISIBILITY_LIMIT: usize = 32;

fn compact_visibility_pool(pool: &mut Vec<[u8; 0x18]>, worn_hits: usize) {
    if pool.len() <= STUDIO_VISIBILITY_LIMIT {
        return;
    }
    // collect_worn_and_fallback_refs puts up to 32 distinct worn matches first.
    let keep = worn_hits.min(STUDIO_VISIBILITY_LIMIT);
    let slots = STUDIO_VISIBILITY_LIMIT - keep;
    let candidates = pool.len() - keep;
    for i in 0..slots {
        // Read in increasing order, always from the destination index or later.
        let j = i * (candidates - 1) / slots.saturating_sub(1).max(1);
        pool[keep + i] = pool[keep + j];
    }
    pool.truncate(STUDIO_VISIBILITY_LIMIT);
}

/// Builds a protagonist-guaranteed item pool (`worn_items` first, followed by multi-tab fallback)
/// plus a gender-valid 13-byte `leaf_meta` from the active player's matched worn subcategory.
fn build_pool_and_leaf_meta(
    wardrobe_ptr: usize,
    w_kids: usize,
    w_num: usize,
    fallback_meta: [u8; 13],
) -> (Vec<[u8; 0x18]>, [u8; 13], usize, usize) {
    const MAX_POOL: usize = 512;
    const PER_TAB_BUDGET: usize = 80;
    let worn_items = rva::local_player_ped()
        .map(wardrobe_naked::worn_item_hashes)
        .unwrap_or_default();
    let mut prioritized: Vec<[u8; 0x18]> = Vec::new();
    let mut fallback: Vec<[u8; 0x18]> = Vec::new();
    let mut matched_meta: Option<[u8; 13]> = None;
    let mut outfits_ptr = 0usize;
    let mut accessories_ptr = 0usize;

    for i in 0..w_num.min(64) {
        if let Some(child) = unsafe { rd::<usize>(w_kids + i * 8) } {
            let h = unsafe { rd::<u32>(child) }.unwrap_or(0);
            if h == TXT_TAB_BODY || h == 0xBEBE_3000 || h == NODE_ONE_PIECES {
                continue;
            }
            if h == NODE_OUTFITS {
                outfits_ptr = child;
            } else if h == NODE_ACCESSORIES {
                accessories_ptr = child;
            } else {
                let tab_cap = (fallback.len() + PER_TAB_BUDGET).min(MAX_POOL);
                collect_worn_and_fallback_refs(
                    child,
                    1,
                    &worn_items,
                    &mut prioritized,
                    &mut matched_meta,
                    tab_cap,
                    &mut fallback,
                );
            }
        }
    }
    // Only fall back to Accessories / Outfits if standard clothing tabs produced zero entries,
    // keeping Body Studio's visibility pool free of unsavable outfits and accessory entries.
    if prioritized.is_empty() && fallback.is_empty() && is_valid_ptr(accessories_ptr) {
        let tab_cap = (fallback.len() + PER_TAB_BUDGET).min(MAX_POOL);
        collect_worn_and_fallback_refs(
            accessories_ptr,
            1,
            &worn_items,
            &mut prioritized,
            &mut matched_meta,
            tab_cap,
            &mut fallback,
        );
    }
    if prioritized.is_empty() && fallback.is_empty() && is_valid_ptr(outfits_ptr) {
        let tab_cap = (fallback.len() + PER_TAB_BUDGET).min(MAX_POOL);
        collect_worn_and_fallback_refs(
            outfits_ptr,
            1,
            &worn_items,
            &mut prioritized,
            &mut matched_meta,
            tab_cap,
            &mut fallback,
        );
    }
    if prioritized.is_empty() && fallback.is_empty() {
        collect_worn_and_fallback_refs(
            wardrobe_ptr,
            0,
            &worn_items,
            &mut prioritized,
            &mut matched_meta,
            MAX_POOL,
            &mut fallback,
        );
    }
    let worn_hits = prioritized.len();
    let mut pool = prioritized;
    for r in fallback {
        if pool.len() >= MAX_POOL {
            break;
        }
        if !pool.contains(&r) {
            pool.push(r);
        }
    }
    compact_visibility_pool(&mut pool, worn_hits);
    (pool, matched_meta.unwrap_or(fallback_meta), worn_items.len(), worn_hits)
}

/// Calls `0x1420A0750(item_hash, &out_info, 0)` (verified from `08d17348` `FN_6804d8` at `0x68069b`)
/// and returns `true` iff `item_hash` has `item_type == 0x04D4_C7F4` (standard single clothing piece).
///
/// Disassembly proof (`08d17348` `FN_6804d8` @ `0x68093e..0x6809ff`):
/// - `FN_806c52` / `FN_806c1c` (`can_save` for `SAVED OUTFITS`) walks every leaf item under
///   `NODE_OUTFITS` (`0x0EBA_FD9B`) and calls `FN_6804d8`.
/// - When `item_type == 0x04D4_C7F4`, `FN_6804d8` calls `FN_6068d6` (true worn-in-slot check ->
///   `0` when not worn).
/// - When `item_type != 0x04D4_C7F4` (accessories, hats, glasses, outfits), `FN_6804d8` falls
///   through to `FN_605a5b(inv, item, 1, 1)` which returns `1` for ANY owned non-outfit item even
///   when NOT worn, locking `Current Outfit` with a padlock and `"Current outfit can't be saved"`.
fn is_standard_clothing_item(b: usize, item_hash: u32) -> bool {
    if b == 0 || item_hash == 0 {
        return false;
    }
    let mut info = [0u32; 10];
    let ok = unsafe {
        let f: extern "win64" fn(u32, *mut [u32; 10], u32) -> u8 =
            std::mem::transmute(b + RVA_CAT_ITEM_INFO);
        f(item_hash, &mut info, 0)
    };
    ok != 0 && info[1] == ITEM_TYPE_STANDARD_CLOTHING
}

/// Walks `ItemDef(item) + 0x04` (`parent_item`) up to depth 6, collecting all ancestor hashes
/// and the piece's slot hash (`+0x18`) via read-only `RVA_CAT_ITEM_DEF` (`0x140065FB0`).
fn collect_item_def_lineage(
    b: usize,
    mut item: u32,
    hashes: &mut Vec<u32>,
    slots: &mut Vec<u32>,
) {
    if b == 0 || item == 0 {
        return;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_CAT_ITEM_DEF) };
    for _ in 0..6 {
        if item != 0 && !hashes.contains(&item) {
            hashes.push(item);
        }
        let def = f(0, item);
        if !is_valid_ptr(def) {
            break;
        }
        if let Some(sl) = unsafe { rd::<u32>(def + 0x18) } {
            if sl != 0 && !slots.contains(&sl) {
                slots.push(sl);
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
}

/// Collects all currently worn piece hashes, variant hashes, `ItemDef + 0x04` parent hashes, and
/// occupied clothing slot hashes across:
/// 1. Live `CPedVariation` (`player_ped` and `wardrobe_preview_ped`), AND
/// 2. Underlying `OUTFIT_TBL` (`[base + 0x078A_BA10]`, stride `0x948`, verified at `0x141AAA7A0`
///    and `0x141AAA820`) active/current outfit requests (`+0x20`, `+0x24`, and `0x3DB5_F65A`),
///    so vanilla `CInventory` items temporarily hidden on `CPedVariation` by `bbc_mods.dll`
///    (e.g. `Mandy's Bikini`) are still excluded from `OUTFITS -> Naked`!
fn collect_active_worn_state(b: usize, male_root: bool) -> (Vec<u32>, Vec<u32>) {
    let mut worn_hashes = Vec::with_capacity(128);
    let mut worn_slots = Vec::with_capacity(48);
    let owner = if male_root { OUTFIT_OWNER_JASON } else { OUTFIT_OWNER_LUCIA };
    for (ped, slot) in wardrobe_naked::target_peds_for_player() {
        if slot.is_male() != male_root { continue; }
        for wp in wardrobe_naked::worn_pieces(ped) {
            if wp.item != 0 {
                collect_item_def_lineage(b, wp.item, &mut worn_hashes, &mut worn_slots);
            }
            if wp.variant != 0 && !worn_hashes.contains(&wp.variant) {
                worn_hashes.push(wp.variant);
            }
            if wp.slot != 0 && !worn_slots.contains(&wp.slot) {
                worn_slots.push(wp.slot);
            }
        }
    }
    // Also read active underlying `OUTFIT_TBL` clothing requests (thread-safe read-only lookup
    // `0x141143140`) so `CInventory`-equipped items not currently visible on `CPedVariation`
    // (such as vanilla clothes/accessories underneath Mandy's Bikini) are never left in `Naked`.
    if b != 0 {
        let tbl_count = unsafe { rd::<u16>(b + RVA_OUTFIT_TBL_COUNT) }.unwrap_or(0) as usize;
        let tbl_ptr = unsafe { rd::<usize>(b + RVA_OUTFIT_TBL_PTR) }.unwrap_or(0);
        if tbl_count > 0 && tbl_count <= 32 && is_valid_ptr(tbl_ptr) {
            let req_lookup: extern "win64" fn(u32) -> usize =
                unsafe { std::mem::transmute(b + RVA_OUTFIT_REQ_LOOKUP) };
            for i in 0..tbl_count {
                let entry = tbl_ptr + i * OUTFIT_TBL_STRIDE;
                if unsafe { rd::<u32>(entry) } != Some(owner) {
                    continue;
                }
                let active0 = unsafe { rd::<u32>(entry + 0x20) }.unwrap_or(0);
                let active1 = unsafe { rd::<u32>(entry + 0x24) }.unwrap_or(0);
                let slots_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                let slots_cnt = unsafe { rd::<u16>(entry + 0x18) }.unwrap_or(0) as usize;
                if !is_valid_ptr(slots_ptr) || slots_cnt == 0 {
                    continue;
                }
                for j in 0..slots_cnt.min(64) {
                    let sptr = slots_ptr + j * 0x10;
                    let sh = unsafe { rd::<u32>(sptr) }.unwrap_or(0);
                    if sh == 0 || (sh != active0 && sh != active1 && sh != SLOT_UNSAVED_CURRENT) {
                        continue;
                    }
                    let req_id = unsafe { rd::<u32>(sptr + 0x04) }.unwrap_or(0xFFFF_FFFF);
                    if (req_id as u16) == 0xFFFF {
                        continue;
                    }
                    let req = req_lookup(req_id);
                    if !is_valid_ptr(req) {
                        continue;
                    }
                    let pcnt = unsafe { rd::<u32>(req + 0x04) }.unwrap_or(0).min(128) as usize;
                    let parr = unsafe { rd::<usize>(req + 0x08) }.unwrap_or(0);
                    if pcnt == 0 || !is_valid_ptr(parr) {
                        continue;
                    }
                    for k in 0..pcnt {
                        let item_h = unsafe { rd::<u32>(parr + k * 8) }.unwrap_or(0);
                        let var_h = unsafe { rd::<u32>(parr + k * 8 + 4) }.unwrap_or(0);
                        if item_h != 0 {
                            collect_item_def_lineage(b, item_h, &mut worn_hashes, &mut worn_slots);
                        }
                        if var_h != 0 && !worn_hashes.contains(&var_h) {
                            worn_hashes.push(var_h);
                        }
                    }
                }
            }
        }
    }
    (worn_hashes, worn_slots)
}

/// Pure hash-matching helper (unit-tested) checking all 6 `u32` words of `raw` plus any expanded
/// `ShopItemDef`/`OutfitDef`/`ItemDef` parent hashes against `worn_hashes`.
#[inline]
fn raw_item_matches_worn_hashes(raw: &[u8; 0x18], expanded_pieces: &[u32], worn: &[u32]) -> bool {
    for chunk in raw.chunks_exact(4) {
        let h = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if h != 0 && worn.contains(&h) {
            return true;
        }
    }
    expanded_pieces.iter().any(|&p| p != 0 && worn.contains(&p))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CandidateWornMatch {
    /// Completely unworn and does not occupy any currently worn clothing slot.
    Clean,
    /// Not worn itself, but shares a clothing slot with a currently worn piece.
    SlotConflict,
    /// Matches a currently worn piece, variant, parent `ItemDef`, `OutfitDef`, or `ShopItemDef` component.
    WornHash,
}

/// Pure candidate filter (unit-tested):
/// - Strictly drops every `WornHash` candidate (matching direct words, `ShopItemDef` components,
///   `OutfitDef` children, or `ItemDef + 0x04` parents).
/// - Keeps all remaining unworn `0x04D4_C7F4` candidates with `Clean` (unoccupied-slot) items
///   ordered ahead of unworn `SlotConflict` items so `OUTFITS -> Naked` stays visible even in
///   early chapters when the player only owns items in currently occupied slots.
fn filter_naked_candidates_two_pass<T: Copy>(
    cands: &[T],
    classify: impl Fn(&T) -> CandidateWornMatch,
) -> (Vec<T>, usize, usize) {
    let mut clean = Vec::with_capacity(cands.len());
    let mut slot_only = Vec::new();
    let mut hash_excluded = 0usize;
    let mut slot_conflicts = 0usize;
    for c in cands {
        match classify(c) {
            CandidateWornMatch::Clean => clean.push(*c),
            CandidateWornMatch::SlotConflict => {
                slot_conflicts += 1;
                slot_only.push(*c);
            }
            CandidateWornMatch::WornHash => {
                hash_excluded += 1;
            }
        }
    }
    clean.extend(slot_only);
    (clean, hash_excluded, slot_conflicts)
}

/// Expands a catalog `ItemRef` (`[u8; 0x18]`) into all underlying `ItemDef`/parent/component hashes
/// and clothing slots by querying:
/// 1. `0x140B1ED80([0x14ABB75A0], h0)` (`ShopItemDef*` -> `[def + 0x28]` component array, count `[def + 0x30]`,
///    plus `info` hashes at `[entry + 0x08/0x10/0x14/0x18]`, verified from `0x143E9C020` & `0x1420A0750`),
/// 2. `RVA_CAT_OUTFIT_DEF` (`0x143E479A0`) child piece expansion, and
/// 3. `ItemDef` (`0x140065FB0`) `+0x04` parent chain & `+0x18` slot hash.
fn classify_naked_candidate(
    b: usize,
    raw: &[u8; 0x18],
    worn_hashes: &[u32],
    worn_slots: &[u32],
) -> CandidateWornMatch {
    if raw_item_matches_worn_hashes(raw, &[], worn_hashes) {
        return CandidateWornMatch::WornHash;
    }
    if b == 0 {
        return CandidateWornMatch::Clean;
    }
    let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    if h0 == 0 {
        return CandidateWornMatch::Clean;
    }

    let mut expanded_hashes: Vec<u32> = Vec::with_capacity(16);
    let mut expanded_slots: Vec<u32> = Vec::with_capacity(8);

    let outfit_fn: extern "win64" fn(u32, u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_CAT_OUTFIT_DEF) };
    let inspect_item_or_outfit = |h: u32, hashes: &mut Vec<u32>, slots: &mut Vec<u32>| {
        if h == 0 {
            return;
        }
        collect_item_def_lineage(b, h, hashes, slots);
        let def = outfit_fn(0, h);
        if is_valid_ptr(def) {
            let count = unsafe { rd::<u32>(def + 0x3c) }.unwrap_or(0).min(64) as usize;
            let arr = unsafe { rd::<usize>(def + 0x40) }.unwrap_or(0);
            if count > 0 && is_valid_ptr(arr) {
                for i in 0..count {
                    if let Some(piece_h) = unsafe { rd::<u32>(arr + i * 8) } {
                        if piece_h != 0 {
                            collect_item_def_lineage(b, piece_h, hashes, slots);
                        }
                    }
                }
            }
        }
    };

    // 1. Resolve `ShopItem` store (`[0x14ABB75A0]` + `0x140B1ED80`):
    //    - Real component array (`0x1420A04F0`): `[shop_def + 0x18]`, count `[shop_def + 0x20]`,
    //      stride `0x0C` bytes (`item_hash` at `+0x00`).
    //    - Tag array (`0x143E9C020`): `[shop_def + 0x28]`, count `[shop_def + 0x30]`, stride `4`.
    if let Some(store) = (unsafe { rd::<usize>(b + RVA_SHOP_ITEM_STORE_PTR) }).filter(|&p| is_valid_ptr(p)) {
        let lookup: extern "win64" fn(usize, u32) -> usize =
            unsafe { std::mem::transmute(b + RVA_SHOP_ITEM_LOOKUP) };
        let entry = lookup(store, h0);
        if is_valid_ptr(entry) {
            for off in [0x08usize, 0x10, 0x14, 0x18, 0x20, 0x24, 0x28, 0x2C] {
                if let Some(v) = unsafe { rd::<u32>(entry + off) } {
                    if v != 0 && !expanded_hashes.contains(&v) {
                        expanded_hashes.push(v);
                    }
                }
            }
            if let Some(shop_def) = (unsafe { rd::<usize>(entry) }).filter(|&p| is_valid_ptr(p)) {
                let real_comp_count = unsafe { rd::<u16>(shop_def + 0x20) }.unwrap_or(0).min(64) as usize;
                let real_comp_arr = unsafe { rd::<usize>(shop_def + 0x18) }.unwrap_or(0);
                if real_comp_count > 0 && is_valid_ptr(real_comp_arr) {
                    for i in 0..real_comp_count {
                        if let Some(comp_h) = unsafe { rd::<u32>(real_comp_arr + i * 0x0C) } {
                            inspect_item_or_outfit(comp_h, &mut expanded_hashes, &mut expanded_slots);
                        }
                    }
                }
                let tag_count = unsafe { rd::<u16>(shop_def + 0x30) }.unwrap_or(0).min(64) as usize;
                let tag_arr = unsafe { rd::<usize>(shop_def + 0x28) }.unwrap_or(0);
                if tag_count > 0 && is_valid_ptr(tag_arr) {
                    for i in 0..tag_count {
                        if let Some(tag_h) = unsafe { rd::<u32>(tag_arr + i * 4) } {
                            inspect_item_or_outfit(tag_h, &mut expanded_hashes, &mut expanded_slots);
                        }
                    }
                }
            }
        }
    }

    // 2. Also inspect direct `h0`, `h1`, and `h2` as `ItemDef` / `OutfitDef`.
    inspect_item_or_outfit(h0, &mut expanded_hashes, &mut expanded_slots);
    let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if h1 != 0 && h1 != h0 {
        inspect_item_or_outfit(h1, &mut expanded_hashes, &mut expanded_slots);
    }
    let h2 = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
    if h2 != 0 && h2 != h0 && h2 != h1 {
        inspect_item_or_outfit(h2, &mut expanded_hashes, &mut expanded_slots);
    }

    if raw_item_matches_worn_hashes(raw, &expanded_hashes, worn_hashes) {
        return CandidateWornMatch::WornHash;
    }
    if expanded_slots.iter().any(|sl| *sl != 0 && worn_slots.contains(sl)) {
        return CandidateWornMatch::SlotConflict;
    }
    CandidateWornMatch::Clean
}

/// Recursively collects standard single clothing items (`item_type == 0x04D4_C7F4`) from non-outfit
/// Wardrobe tabs for `OUTFITS -> Naked` visibility (`FN_6b1b9b`) without ever including accessories,
/// headwear, eyewear, or outfit presets.
fn collect_naked_candidates(
    b: usize,
    node_ptr: usize,
    depth: usize,
    tab_cap: usize,
    out: &mut Vec<[u8; 0x18]>,
) {
    if !is_valid_ptr(node_ptr) || depth > 5 || out.len() >= tab_cap {
        return;
    }
    let node_hash = unsafe { rd::<u32>(node_ptr) }.unwrap_or(0);
    if (node_hash & 0xFFFF_F000) == 0xBEBE_9000 || node_hash == 0xBEBE_3000 {
        return;
    }
    let items_ptr = unsafe { rd::<usize>(node_ptr + 0x28) }.unwrap_or(0);
    let num_items = unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        const LEAF_CAP: usize = 32;
        let start_len = out.len();
        let mut try_push = |idx: usize| -> bool {
            if out.len() >= tab_cap || out.len() - start_len >= LEAF_CAP {
                return false;
            }
            if let Some(raw) = unsafe { rd::<[u8; 0x18]>(items_ptr + idx * 0x18) } {
                let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                if is_standard_clothing_item(b, h0) && !out.contains(&raw) {
                    out.push(raw);
                }
            }
            out.len() < tab_cap && out.len() - start_len < LEAF_CAP
        };
        let total = num_items.min(2048);
        if total <= LEAF_CAP {
            for i in 0..total {
                if !try_push(i) {
                    break;
                }
            }
        } else {
            for i in 0..8 {
                if !try_push(i) {
                    break;
                }
            }
            let step = (total / 16).max(1);
            let mut i = 8;
            let mut mid_budget = LEAF_CAP.saturating_sub(16);
            while i < total && mid_budget > 0 {
                if !try_push(i) {
                    break;
                }
                mid_budget -= 1;
                i += step;
            }
            for i in total.saturating_sub(8)..total {
                if !try_push(i) {
                    break;
                }
            }
        }
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if out.len() >= tab_cap {
                break;
            }
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                collect_naked_candidates(b, child, depth + 1, tab_cap, out);
            }
        }
    }
}

/// Builds a dedicated master candidate list of standard single items (`0x04D4_C7F4`) across
/// non-outfit Wardrobe tabs for `naked_node`. Live runtime telemetry on 1.0.2.1 confirmed that
/// `0x04D4_C7F4` (`FN_6804d8` true-worn-check branch) lives in `NODE_ACCESSORIES`, so
/// `NODE_ACCESSORIES` MUST be scanned here while `classify_naked_candidate` expands every
/// `ShopItemDef` / `OutfitDef` / `ItemDef + 0x04` parent to exclude all currently worn items.
fn build_naked_candidates(b: usize, w_kids: usize, w_num: usize) -> Vec<[u8; 0x18]> {
    const MAX_NAKED_CANDS: usize = 512;
    const PER_TAB_BUDGET: usize = 160;
    let mut out: Vec<[u8; 0x18]> = Vec::with_capacity(MAX_NAKED_CANDS);
    for i in 0..w_num.min(64) {
        if out.len() >= MAX_NAKED_CANDS {
            break;
        }
        if let Some(child) = unsafe { rd::<usize>(w_kids + i * 8) } {
            let h = unsafe { rd::<u32>(child) }.unwrap_or(0);
            if matches!(
                h,
                TXT_TAB_BODY | 0xBEBE_3000 | NODE_OUTFITS | NODE_ONE_PIECES
            ) {
                continue;
            }
            let tab_cap = (out.len() + PER_TAB_BUDGET).min(MAX_NAKED_CANDS);
            collect_naked_candidates(b, child, 1, tab_cap, &mut out);
        }
    }
    out
}

/// Refreshes `naked_node.items` in-place from its immutable `0x04D4_C7F4` candidate pool,
/// excluding every item whose hash, `ShopItemDef` component, `OutfitDef` child, `ItemDef` parent,
/// or occupied clothing slot matches any piece currently worn on `player_ped` or `wardrobe_preview_ped`.
///
/// Lock order: if called while holding `TREE`, acquires `NAKED_ITEMS_SYNC_LOCK` strictly after `TREE`.
fn sync_naked_node_items_for_root(
    b: usize,
    slot_state: &RootInjection,
    worn_hashes: &[u32],
    worn_slots: &[u32],
) -> (usize, usize, usize) {
    if !is_valid_ptr(slot_state.naked_node)
        || !is_valid_ptr(slot_state.naked_candidates_ptr)
        || !is_valid_ptr(slot_state.naked_live_ptr)
        || slot_state.naked_candidates_len == 0
        || slot_state.naked_live_cap == 0
    {
        return (0, 0, 0);
    }
    let _g = NAKED_ITEMS_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cands = unsafe {
        std::slice::from_raw_parts(
            slot_state.naked_candidates_ptr as *const [u8; 0x18],
            slot_state.naked_candidates_len,
        )
    };
    let (filtered, hash_excl, slot_excl) = filter_naked_candidates_two_pass(cands, |raw| {
        classify_naked_candidate(b, raw, worn_hashes, worn_slots)
    });
    let dst = unsafe {
        std::slice::from_raw_parts_mut(
            slot_state.naked_live_ptr as *mut [u8; 0x18],
            slot_state.naked_live_cap,
        )
    };
    let out_len = filtered.len().min(dst.len());
    dst[..out_len].copy_from_slice(&filtered[..out_len]);
    unsafe {
        let nn = &mut *(slot_state.naked_node as *mut CatalogNode);
        nn.items = slot_state.naked_live_ptr as *mut u8;
        nn.num_items = out_len as u16;
        nn.cap_items = slot_state.naked_live_cap as u16;
    }
    (out_len, hash_excl, slot_excl)
}

/// Live-filters `naked_node.items` for `catalog` right before `GET_CATALOG_ITEMS` (`0x143E9B7A0`),
/// `GET_CATALOG_ITEMS_BY_HASH` (`0x143E9BF10`), `GET_CATALOG_SUBCATEGORIES` (`0x143E9B500`), or
/// after an in-Wardrobe native `REQ_APPLY` clothing change.
fn sync_naked_node_items_for_catalog(catalog: u32, via: &'static str) {
    let b = base();
    if b == 0 {
        return;
    }
    let slot_state = {
        let Ok(t) = TREE.lock() else { return };
        if catalog == CAT_WARDROBE_JASON {
            t.jason
        } else if catalog == CAT_WARDROBE_LUCIA {
            t.lucia
        } else {
            return;
        }
    };
    if !slot_state.injected || !is_valid_ptr(slot_state.naked_node) {
        return;
    }
    let (worn_hashes, worn_slots) = collect_active_worn_state(b, catalog == CAT_WARDROBE_JASON);
    static LOGGED_NAKED_DIAG: AtomicU32 = AtomicU32::new(0);
    let diag_bit = if catalog == CAT_WARDROBE_JASON { 2 } else { 1 };
    if (LOGGED_NAKED_DIAG.fetch_or(diag_bit, Ordering::AcqRel) & diag_bit) == 0
        && is_valid_ptr(slot_state.naked_candidates_ptr)
        && slot_state.naked_candidates_len > 0
    {
        let cands = unsafe {
            std::slice::from_raw_parts(
                slot_state.naked_candidates_ptr as *const [u8; 0x18],
                slot_state.naked_candidates_len.min(4),
            )
        };
        let store = unsafe { rd::<usize>(b + RVA_SHOP_ITEM_STORE_PTR) }.unwrap_or(0);
        let lookup: extern "win64" fn(usize, u32) -> usize =
            unsafe { std::mem::transmute(b + RVA_SHOP_ITEM_LOOKUP) };
        let samples: Vec<String> = cands
            .iter()
            .map(|raw| {
                let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                let entry = if is_valid_ptr(store) { lookup(store, h0) } else { 0 };
                let shop_def = if is_valid_ptr(entry) {
                    unsafe { rd::<usize>(entry) }.unwrap_or(0)
                } else {
                    0
                };
                let cc = if is_valid_ptr(shop_def) {
                    unsafe { rd::<u16>(shop_def + 0x20) }.unwrap_or(0)
                } else {
                    0
                };
                format!("{h0:#010x}/{h1:#010x}(cc={cc})")
            })
            .collect();
        tracing::info!(
            "vi_body [naked-diag]: catalog={catalog:#010x} cands={} samples=[{}]",
            slot_state.naked_candidates_len,
            samples.join(", ")
        );
    }
    let (live_len, hash_excl, slot_excl) =
        sync_naked_node_items_for_root(b, &slot_state, &worn_hashes, &worn_slots);
    let sig = ((catalog as u64) << 32)
        ^ ((live_len as u64) << 16)
        ^ ((hash_excl as u64) << 8)
        ^ (slot_excl as u64);
    if LAST_NAKED_SYNC_SIG.swap(sig, Ordering::AcqRel) != sig {
        tracing::info!(
            "vi_body [naked-items]: filtered TXT_OUTFIT_NAKED via {via} (catalog={catalog:#010x}, live={live_len}/{}, hash_excl={hash_excl}, slot_excl={slot_excl}, worn_hashes={}, worn_slots={})",
            slot_state.naked_candidates_len,
            worn_hashes.len(),
            worn_slots.len(),
        );
    }
}

/// Called from `lib.rs` on Wardrobe open so `naked_node.items` is always freshly filtered
/// against the active protagonist's worn items (fixes switching Lucia/Vicky <-> Jason without
/// `GET_CATALOG_ITEMS_BY_HASH` re-firing).
pub(crate) fn sync_naked_node_items_on_wardrobe_open(slot: CharacterSlot) {
    if !state::is_enabled() {
        return;
    }
    LAST_NAKED_SYNC_SIG.store(0, Ordering::Release);
    let catalog = if slot.is_male() {
        CAT_WARDROBE_JASON
    } else {
        CAT_WARDROBE_LUCIA
    };
    sync_naked_node_items_for_catalog(catalog, "WARDROBE_OPEN");
}

/// Called from `lib.rs` while `in_wardrobe()` is active whenever a native `REQ_APPLY` completes
/// (clothing hover/equip/outfit swap) so `naked_node.items` stays filtered even if `08d17348`
/// reads `CatalogNode.items` directly without re-querying `GET_CATALOG_ITEMS_BY_HASH`.
pub(crate) fn sync_naked_node_items_after_wardrobe_req(slot: CharacterSlot, last_req_ms: u64) {
    if !state::is_enabled() || last_req_ms == 0 {
        return;
    }
    if LAST_NAKED_REQ_SYNC_MS.swap(last_req_ms, Ordering::AcqRel) == last_req_ms {
        return;
    }
    let catalog = if slot.is_male() {
        CAT_WARDROBE_JASON
    } else {
        CAT_WARDROBE_LUCIA
    };
    sync_naked_node_items_for_catalog(catalog, "REQ_APPLY");
}

fn find_leaf_meta(node_ptr: usize, depth: usize) -> Option<[u8; 13]> {
    if !is_valid_ptr(node_ptr) || depth > 4 {
        return None;
    }
    if unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) > 0 {
        return unsafe { rd::<[u8; 13]>(node_ptr + 4) };
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }?;
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    for i in 0..num_kids.min(32) {
        if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
            if let Some(m) = find_leaf_meta(child, depth + 1) {
                return Some(m);
            }
        }
    }
    None
}

/// Searches native Wardrobe tabs (e.g. `NODE_ACCESSORIES -> Jewelry -> Necklaces`) for an
/// authentic Level-2 intermediate category node (`num_kids > 0 && num_items == 0`) so our 9 Body
/// Studio category nodes inherit exact Rockstar intermediate-node metadata.
fn find_intermediate_meta(w_kids: usize, w_num: usize) -> Option<[u8; 13]> {
    for i in 0..w_num.min(64) {
        let Some(tab) = (unsafe { rd::<usize>(w_kids + i * 8) }) else {
            continue;
        };
        let th = unsafe { rd::<u32>(tab) }.unwrap_or(0);
        if (th & 0xFFFF_F000) == 0xBEBE_9000 || th == 0xBEBE_3000 {
            continue;
        }
        let tkids = unsafe { rd::<usize>(tab + 0x18) }.unwrap_or(0);
        let tnum = unsafe { rd::<u16>(tab + 0x20) }.unwrap_or(0) as usize;
        if !is_valid_ptr(tkids) || tnum == 0 {
            continue;
        }
        for k in 0..tnum.min(32) {
            if let Some(sub) = unsafe { rd::<usize>(tkids + k * 8) } {
                let sk = unsafe { rd::<u16>(sub + 0x20) }.unwrap_or(0);
                let si = unsafe { rd::<u16>(sub + 0x30) }.unwrap_or(0);
                if sk > 0 && si == 0 {
                    if let Some(m) = unsafe { rd::<[u8; 13]>(sub + 4) } {
                        return Some(m);
                    }
                }
            }
        }
    }
    None
}

/// Injects or refreshes our native `"Body Studio"` tab (`0xBEBE_6000`) and `OUTFITS -> Naked`
/// (`0xBEBE_60A0`) inside a single Safehouse Wardrobe `CatalogRoot` (`0xD1F7_F979` for Lucia/Mandy/Vicki,
/// `0x5843_69CB` for Jason).
fn inject_or_sync_root(
    b: usize,
    arr: usize,
    count: u16,
    catalog: u32,
    is_male_root: bool,
    cur_slot: CharacterSlot,
    slot_state: &mut RootInjection,
) {
    let row_count = if is_male_root { MALE_ROWS.len() } else { FEMALE_ROWS.len() } as u16;
    let label = if is_male_root { "Jason" } else { "Lucia" };

    if slot_state.injected && is_valid_ptr(slot_state.wardrobe_node) {
        unsafe {
            let wn = &mut *(slot_state.wardrobe_node as *mut CatalogNode);
            // If this root matches the currently active protagonist and previously had 0 worn hits
            // (e.g. Jason's catalog was preloaded while playing Lucia), refresh its item pool now!
            if cur_slot.is_male() == is_male_root
                && slot_state.pool_worn_hits == 0
                && is_valid_ptr(wn.kids as usize)
            {
                let cur_worn_len = rva::local_player_ped()
                    .map(|p| wardrobe_naked::worn_item_hashes(p).len())
                    .unwrap_or(0);
                if cur_worn_len > 0 && cur_worn_len != slot_state.pool_retry_worn_len {
                    let fallback_meta = if is_valid_ptr(slot_state.child_nodes_ptr) {
                        (*(slot_state.child_nodes_ptr as *const CatalogNode)).meta
                    } else {
                        [0u8; 13]
                    };
                    let (pool, _matched_meta, worn_total, worn_hits) = build_pool_and_leaf_meta(
                        slot_state.wardrobe_node,
                        wn.kids as usize,
                        wn.num_kids as usize,
                        fallback_meta,
                    );
                    slot_state.pool_retry_worn_len = worn_total;
                    if !pool.is_empty() && worn_hits > 0 {
                        let pool_len = pool.len() as u16;
                        let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
                        let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;
                        if is_valid_ptr(slot_state.child_nodes_ptr) {
                            let slice = std::slice::from_raw_parts_mut(
                                slot_state.child_nodes_ptr as *mut CatalogNode,
                                slot_state.child_nodes_len,
                            );
                            for cn in slice {
                                cn.items = pool_ptr;
                                cn.num_items = pool_len;
                                cn.cap_items = pool_len;
                            }
                        }
                        slot_state.pool_worn_hits = worn_hits;
                        tracing::info!(
                            "vi_body: refreshed {label} Wardrobe ({catalog:#010x}) pool (rows={row_count}, pool={pool_len}, worn={worn_hits}/{worn_total}, leaf_meta={fallback_meta:02x?})"
                        );
                    }
                }
            }
            if cur_slot.is_male() == is_male_root && is_valid_ptr(slot_state.naked_node) {
                let (worn_hashes, worn_slots) = collect_active_worn_state(b, is_male_root);
                sync_naked_node_items_for_root(b, slot_state, &worn_hashes, &worn_slots);
            }
            let mut n = wn.num_kids as usize;
            let mut found_idx: Option<usize> = None;
            for i in 0..n.min(64) {
                let cp = *wn.kids.add(i);
                if is_valid_ptr(cp as usize) && (*cp).hash == TXT_TAB_BODY {
                    found_idx = Some(i);
                    break;
                }
            }
            if found_idx.is_none() && is_valid_ptr(slot_state.tab_node) {
                let total_cap = (wn.cap_kids as usize).max(n);
                let mut rebuilt: Vec<*mut CatalogNode> = Vec::with_capacity(total_cap + 1);
                for i in 0..n.min(64) {
                    let cp = *wn.kids.add(i);
                    if is_valid_ptr(cp as usize) && (*cp).hash != TXT_TAB_BODY {
                        rebuilt.push(cp);
                    }
                }
                let body_pos = rebuilt.len();
                rebuilt.push(slot_state.tab_node as *mut CatalogNode);
                for i in n..total_cap.min(64) {
                    let cp = *wn.kids.add(i);
                    if is_valid_ptr(cp as usize) && (*cp).hash != TXT_TAB_BODY {
                        rebuilt.push(cp);
                    }
                }
                let new_cap = rebuilt.len() as u16;
                let leaked: &'static mut [*mut CatalogNode] = Box::leak(rebuilt.into_boxed_slice());
                wn.kids = leaked.as_mut_ptr();
                wn.cap_kids = new_cap;
                wn.num_kids = (body_pos + 1) as u16;
                n = wn.num_kids as usize;
                found_idx = Some(body_pos);
                tracing::info!(
                    "vi_body: restored 'Body Studio' tab visibility at index {body_pos} in {label} Wardrobe ({catalog:#010x})"
                );
            }
            slot_state.raw_total_tabs = n as u32;
            if let Some(i) = found_idx {
                slot_state.raw_body_tab_idx = i as u32;
            }
        }
        return;
    }

    let root = unsafe {
        let f: extern "win64" fn(usize, u32, u32) -> usize = std::mem::transmute(b + RVA_CAT_FIND_ROOT);
        f(arr, u32::from(count), catalog)
    };
    if !is_valid_ptr(root) {
        return;
    }
    let (Some(root_kids), Some(root_num)) = (
        unsafe { rd::<usize>(root + 0x08) },
        unsafe { rd::<u16>(root + 0x10) },
    ) else {
        return;
    };
    let mut wardrobe_ptr = 0usize;
    for i in 0..(root_num as usize).min(64) {
        if let Some(child) = unsafe { rd::<usize>(root_kids + i * 8) } {
            if unsafe { rd::<u32>(child) } == Some(NODE_WARDROBE) {
                wardrobe_ptr = child;
                break;
            }
        }
    }
    if !is_valid_ptr(wardrobe_ptr) {
        return;
    }
    let (Some(w_kids), Some(w_num)) = (
        unsafe { rd::<usize>(wardrobe_ptr + 0x18) },
        unsafe { rd::<u16>(wardrobe_ptr + 0x20) },
    ) else {
        return;
    };
    if !is_valid_ptr(w_kids) || w_num == 0 || w_num > 64 {
        return;
    }

    // Borrow authentic metadata bytes from `Tops` (or first non-One-Pieces tab with children).
    let mut tab_meta = [0u8; 13];
    let mut leaf_meta = [0u8; 13];
    let mut donor_tab = 0usize;
    for i in 0..w_num as usize {
        if let Some(c) = unsafe { rd::<usize>(w_kids + i * 8) } {
            let h = unsafe { rd::<u32>(c) }.unwrap_or(0);
            if h == NODE_TOPS {
                donor_tab = c;
                break;
            }
            if donor_tab == 0 && h != NODE_ONE_PIECES && unsafe { rd::<u16>(c + 0x20) }.unwrap_or(0) > 0 {
                donor_tab = c;
            }
        }
    }
    if is_valid_ptr(donor_tab) {
        tab_meta = unsafe { rd::<[u8; 13]>(donor_tab + 4) }.unwrap_or([0; 13]);
        leaf_meta = find_leaf_meta(donor_tab, 0).unwrap_or(tab_meta);
    }
    let cat_meta = find_intermediate_meta(w_kids, w_num as usize).unwrap_or(tab_meta);

    let mut outfits_ptr = 0usize;
    for i in 0..w_num as usize {
        if let Some(child) = unsafe { rd::<usize>(w_kids + i * 8) } {
            if unsafe { rd::<u32>(child) } == Some(NODE_OUTFITS) {
                outfits_ptr = child;
                break;
            }
        }
    }
    // Always keep `leaf_meta` from `NODE_TOPS` (`[9a, 4f, ba, 89, ...]`), proven valid for both
    // `Body Studio` and `OUTFITS -> Naked` on Jason and Lucia!
    let (pool, _matched_leaf_meta, worn_total, worn_hits) =
        build_pool_and_leaf_meta(wardrobe_ptr, w_kids, w_num as usize, leaf_meta);
    if pool.is_empty() {
        return;
    }
    let pool_len = pool.len() as u16;
    let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
    let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;

    let mut child_nodes: Vec<CatalogNode> = Vec::with_capacity(row_count as usize);
    for i in 0..(row_count as usize) {
        child_nodes.push(CatalogNode {
            hash: TXT_ROW_BASE_A + i as u32,
            meta: leaf_meta,
            _pad0: [0; 7],
            kids: std::ptr::null_mut(),
            num_kids: 0,
            cap_kids: 0,
            _pad1: 0,
            items: pool_ptr,
            num_items: pool_len,
            cap_items: pool_len,
            _pad2: 0,
        });
    }
    let children_leaked: &'static mut [CatalogNode] = Box::leak(child_nodes.into_boxed_slice());
    let child_nodes_ptr = children_leaked.as_mut_ptr() as usize;
    let child_nodes_len = children_leaked.len();

    // Build 3-level native CatalogNode hierarchy (`NODE_WARDROBE -> Body Studio -> 9 Categories -> Sliders`)
    // keeping `children_leaked` contiguous so `slot_state.child_nodes_ptr` pool refresh updates every leaf!
    let root_slot = if is_male_root {
        CharacterSlot::Jason
    } else {
        CharacterSlot::Lucia
    };
    let mut cat_nodes: Vec<CatalogNode> = Vec::with_capacity(NUM_STUDIO_CATEGORIES);
    for cat in StudioCategory::ALL {
        let gidxs = category_global_indices(root_slot, cat);
        let mut leaf_ptrs: Vec<*mut CatalogNode> = Vec::with_capacity(gidxs.len());
        for gidx in gidxs {
            leaf_ptrs.push(&mut children_leaked[gidx] as *mut CatalogNode);
        }
        let leaf_cnt = leaf_ptrs.len() as u16;
        let leaf_ptrs_leaked: &'static mut [*mut CatalogNode] =
            Box::leak(leaf_ptrs.into_boxed_slice());
        cat_nodes.push(CatalogNode {
            hash: cat.hash(),
            meta: cat_meta,
            _pad0: [0; 7],
            kids: leaf_ptrs_leaked.as_mut_ptr(),
            num_kids: leaf_cnt,
            cap_kids: leaf_cnt,
            _pad1: 0,
            items: std::ptr::null_mut(),
            num_items: 0,
            cap_items: 0,
            _pad2: 0,
        });
    }
    let cat_nodes_leaked: &'static mut [CatalogNode] = Box::leak(cat_nodes.into_boxed_slice());
    let mut cat_ptrs: Vec<*mut CatalogNode> = Vec::with_capacity(cat_nodes_leaked.len());
    for cnode in cat_nodes_leaked.iter_mut() {
        cat_ptrs.push(cnode as *mut CatalogNode);
    }
    let cat_cnt = cat_ptrs.len() as u16;
    let cat_ptrs_leaked: &'static mut [*mut CatalogNode] = Box::leak(cat_ptrs.into_boxed_slice());

    let tab_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
        hash: TXT_TAB_BODY,
        meta: tab_meta,
        _pad0: [0; 7],
        kids: cat_ptrs_leaked.as_mut_ptr(),
        num_kids: cat_cnt,
        cap_kids: cat_cnt,
        _pad1: 0,
        items: std::ptr::null_mut(),
        num_items: 0,
        cap_items: 0,
        _pad2: 0,
    }));
    let tab_node_ptr = (tab_node as *mut CatalogNode) as usize;

    let mut new_kids: Vec<*mut CatalogNode> = Vec::with_capacity(w_num as usize + 1);
    for i in 0..w_num as usize {
        let Some(p) = (unsafe { rd::<usize>(w_kids + i * 8) }) else { return };
        new_kids.push(p as *mut CatalogNode);
    }
    let tab_idx = new_kids.len() as u32;
    new_kids.push(tab_node as *mut CatalogNode);
    let new_kids_leaked: &'static mut [*mut CatalogNode] = Box::leak(new_kids.into_boxed_slice());

    unsafe {
        let wn = &mut *(wardrobe_ptr as *mut CatalogNode);
        wn.kids = new_kids_leaked.as_mut_ptr();
        wn.cap_kids = (w_num + 1) as u16;
        wn.num_kids = w_num + 1;
    }

    // Also inject native `"Naked"` option into `NODE_OUTFITS` (`0x0EBA_FD9B`) as a child leaf node
    // backed by its OWN dedicated non-worn `0x04D4_C7F4` clothing buffer (NEVER `Body Studio`'s
    // `pool_ptr`!), so `08d17348` `FN_806c52` / `FN_806c1c` can NEVER lock `Current Outfit`!
    let mut naked_node_ptr = 0usize;
    let mut naked_cands_ptr = 0usize;
    let mut naked_cands_len = 0usize;
    let mut naked_live_ptr = 0usize;
    let mut naked_live_cap = 0usize;
    if is_valid_ptr(outfits_ptr) {
        let o_kids = unsafe { rd::<usize>(outfits_ptr + 0x18) }.unwrap_or(0);
        let o_num = unsafe { rd::<u16>(outfits_ptr + 0x20) }.unwrap_or(0);
        let mut already = false;
        if is_valid_ptr(o_kids) && o_num > 0 {
            for k in 0..(o_num as usize).min(64) {
                if let Some(kc) = unsafe { rd::<usize>(o_kids + k * 8) } {
                    if unsafe { rd::<u32>(kc) } == Some(wardrobe_naked::TXT_OUTFIT_NAKED) {
                        naked_node_ptr = kc;
                        already = true;
                        break;
                    }
                }
            }
        }
        if !already && o_num < 64 {
            let naked_cands = build_naked_candidates(b, w_kids, w_num as usize);
            naked_cands_len = naked_cands.len();
            naked_live_cap = naked_cands_len;
            let (init_items_ptr, init_items_len) = if naked_cands_len > 0 {
                let cands_leaked: &'static mut [[u8; 0x18]] =
                    Box::leak(naked_cands.into_boxed_slice());
                let live_leaked: &'static mut [[u8; 0x18]] =
                    Box::leak(vec![[0u8; 0x18]; naked_live_cap].into_boxed_slice());
                naked_cands_ptr = cands_leaked.as_mut_ptr() as usize;
                naked_live_ptr = live_leaked.as_mut_ptr() as usize;
                (live_leaked.as_mut_ptr() as *mut u8, 0u16)
            } else {
                (std::ptr::null_mut(), 0u16)
            };
            let naked_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
                hash: wardrobe_naked::TXT_OUTFIT_NAKED,
                meta: leaf_meta,
                _pad0: [0; 7],
                kids: std::ptr::null_mut(),
                num_kids: 0,
                cap_kids: 0,
                _pad1: 0,
                items: init_items_ptr,
                num_items: init_items_len,
                cap_items: naked_live_cap as u16,
                _pad2: 0,
            }));
            naked_node_ptr = (naked_node as *mut CatalogNode) as usize;
            let mut next_okids: Vec<*mut CatalogNode> = Vec::with_capacity(o_num as usize + 1);
            if is_valid_ptr(o_kids) {
                for k in 0..o_num as usize {
                    if let Some(p) = unsafe { rd::<usize>(o_kids + k * 8) } {
                        next_okids.push(p as *mut CatalogNode);
                    }
                }
            }
            next_okids.push(naked_node as *mut CatalogNode);
            let new_count = next_okids.len() as u16;
            let okids_leaked: &'static mut [*mut CatalogNode] = Box::leak(next_okids.into_boxed_slice());
            unsafe {
                let on = &mut *(outfits_ptr as *mut CatalogNode);
                on.kids = okids_leaked.as_mut_ptr();
                on.cap_kids = new_count;
                on.num_kids = new_count;
            }
            let tmp_root = RootInjection {
                injected: true,
                wardrobe_node: wardrobe_ptr,
                tab_node: tab_node_ptr,
                naked_node: naked_node_ptr,
                naked_candidates_ptr: naked_cands_ptr,
                naked_candidates_len: naked_cands_len,
                naked_live_ptr,
                naked_live_cap,
                child_nodes_ptr,
                child_nodes_len,
                pool_worn_hits: worn_hits,
                pool_retry_worn_len: worn_total,
                raw_body_tab_idx: tab_idx,
                raw_total_tabs: (w_num + 1) as u32,
            };
            let (worn_hashes, worn_slots) = collect_active_worn_state(b, is_male_root);
            let (initial_live, init_hash_excl, init_slot_excl) =
                sync_naked_node_items_for_root(b, &tmp_root, &worn_hashes, &worn_slots);
            tracing::info!(
                "vi_body: injected native 'Naked' option into {label} Wardrobe ({catalog:#010x}) -> OUTFITS (kids {o_num} -> {new_count}, naked_cands={naked_cands_len}, initial_unworn={initial_live}, hash_excl={init_hash_excl}, slot_excl={init_slot_excl})"
            );
        }
    }

    slot_state.injected = true;
    slot_state.wardrobe_node = wardrobe_ptr;
    slot_state.tab_node = tab_node_ptr;
    slot_state.naked_node = naked_node_ptr;
    slot_state.naked_candidates_ptr = naked_cands_ptr;
    slot_state.naked_candidates_len = naked_cands_len;
    slot_state.naked_live_ptr = naked_live_ptr;
    slot_state.naked_live_cap = naked_live_cap;
    slot_state.child_nodes_ptr = child_nodes_ptr;
    slot_state.child_nodes_len = child_nodes_len;
    slot_state.pool_worn_hits = worn_hits;
    slot_state.pool_retry_worn_len = worn_total;
    slot_state.raw_body_tab_idx = tab_idx;
    slot_state.raw_total_tabs = (w_num + 1) as u32;
    tracing::info!(
        "vi_body: injected native 'Body Studio' tab into {label} Wardrobe ({catalog:#010x}: {cat_cnt} categories, {row_count} rows, pool={pool_len}, worn={worn_hits}/{worn_total}, tab_meta={tab_meta:02x?}, cat_meta={cat_meta:02x?}, leaf_meta={leaf_meta:02x?}) at raw tab index {tab_idx}"
    );
}

/// Lazily injects our native `"Body Studio"` tab (`0xBEBE_6000`) and `OUTFITS -> Naked` into BOTH
/// the Xbox title Safehouse Wardrobe `CatalogRoot`s: `0xD1F7_F979` (Lucia/Mandy/Vicki) and `0x5843_69CB` (Jason).
fn ensure_wardrobe_tab_injected() {
    let mut tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
    let b = base();
    if b == 0 {
        return;
    }
    let Some(cat_tree) = (unsafe { rd::<usize>(b + RVA_CATALOG_TREE) }).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let (Some(arr), Some(count)) = (
        unsafe { rd::<usize>(cat_tree + 0x10) },
        unsafe { rd::<u16>(cat_tree + 0x18) },
    ) else {
        return;
    };
    if !is_valid_ptr(arr) || count == 0 {
        return;
    }
    let cur_slot = active_player_slot();
    let mut lucia = tree.lucia;
    let mut jason = tree.jason;
    inject_or_sync_root(b, arr, count, CAT_WARDROBE_LUCIA, false, cur_slot, &mut lucia);
    inject_or_sync_root(b, arr, count, CAT_WARDROBE_JASON, true, cur_slot, &mut jason);
    tree.lucia = lucia;
    tree.jason = jason;
    if tree.total_tabs == 0 {
        let active_root = if cur_slot.is_male() { jason } else { lucia };
        if active_root.injected {
            tree.total_tabs = active_root.raw_total_tabs;
            tree.body_tab_idx = active_root.raw_body_tab_idx;
        }
    }
    drop(tree);
    if let Ok(mut s) = SESSION.lock() {
        if !s.on_body_tab {
            s.active_slot = cur_slot;
        }
    }
    refresh_all_labels(0);
}

fn read_path(path_arr: usize) -> (u32, [u32; 3]) {
    if !is_valid_ptr(path_arr) {
        return (0, [0; 3]);
    }
    let count = unsafe { rd::<u32>(path_arr + 0x08) }.unwrap_or(0);
    let stride = unsafe { rd::<u32>(path_arr + 0x10) }.unwrap_or(4) as usize;
    let mut elems = [0u32; 3];
    for (i, slot) in elems.iter_mut().enumerate() {
        if (i as u32) < count {
            *slot = unsafe { rd::<u32>(path_arr + 0x28 + i * stride) }.unwrap_or(0);
        }
    }
    (count, elems)
}

unsafe extern "win64" fn hook_cat_subcats(catalog: u32, path_arr: usize, flags: u32) -> usize {
    let orig: extern "win64" fn(u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_SUBCATS.load(Ordering::Acquire)) };
    if salon_open() {
        // Forward the query to the game without opening Body Studio or
        // replacing the salon catalog used by the exit/persistence code.
        return orig(catalog, path_arr, flags);
    }
    let mut resync_tabs = false;
    if hair_makeup::is_salon_catalog(catalog) {
        SALON_QUERY_MS.store(crate::now_ms(), Ordering::Release);
    }
    if catalog != 0 {
        LAST_CATALOG.store(catalog, Ordering::Release);
    }
    if is_wardrobe_catalog(catalog) && state::is_enabled() {
        ensure_wardrobe_tab_injected();
        let (count, elems) = read_path(path_arr);
        let now = crate::now_ms();
        if count == 1 && elems[0] == NODE_WARDROBE {
            resync_tabs = true;
            // Changing hairstyle/hair color/makeup inside Body Studio causes the Xbox title to refresh
            // `NODE_WARDROBE` in the background; do NOT kick the user off the Body Studio tab!
            let already_on_body_tab = IN_WARDROBE.load(Ordering::Acquire)
                && SESSION.lock().is_ok_and(|s| s.on_body_tab);
            if already_on_body_tab {
                RESCAN_AFTER_MS.store(now.saturating_add(220), Ordering::Release);
            } else {
                let shop_live = resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
                let cur_slot = active_player_slot();
                if shop_live {
                    IN_WARDROBE.store(true, Ordering::Release);
                    clear_live_items();
                    if let Ok(mut s) = SESSION.lock() {
                        s.in_wardrobe = true;
                        s.tab_bar_visible = true;
                        s.wardrobe_gone_checks = 0;
                        s.cur_tab = 0;
                        s.active_slot = cur_slot;
                        s.wardrobe_opened_ms = now;
                    }
                    leave_body_tab("wardrobe opened");
                    hair_makeup::on_enter_body_tab(cur_slot);
                    let mix_ped = wardrobe_naked::target_peds_for_wardrobe_edit()
                        .into_iter()
                        .next()
                        .map(|(p, _)| p)
                        .or_else(rva::local_player_ped)
                        .unwrap_or(0);
                    char_mix::begin_session(cur_slot, mix_ped);
                }
                refresh_all_labels(now);
                wardrobe_naked::on_wardrobe_preloaded();
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] == TXT_TAB_BODY {
            let already_on_body = SESSION.lock().is_ok_and(|s| s.on_body_tab);
            if !already_on_body {
                let shop_live = resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
                let from_switch = shop_live
                    && SESSION.lock().is_ok_and(|s| {
                        now.saturating_sub(s.last_tab_switch_ms) <= 1500
                            || (s.in_wardrobe
                                && s.wardrobe_opened_ms != 0
                                && now.saturating_sub(s.wardrobe_opened_ms) >= 800)
                    });
                if from_switch {
                    IN_WARDROBE.store(true, Ordering::Release);
                    let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
                    if let Ok(mut s) = SESSION.lock() {
                        s.in_wardrobe = true;
                        s.tab_bar_visible = true;
                        s.wardrobe_gone_checks = 0;
                        if bidx != u32::MAX {
                            s.cur_tab = bidx;
                        }
                    }
                    enter_body_tab(now);
                }
            }
        } else if count == 3 && elems[0] == NODE_WARDROBE && elems[1] == TXT_TAB_BODY {
            // ONLY enter a category from `GET_CATALOG_SUBCATEGORIES` when the player actually
            // clicked/selected that category (ignoring background subtree probes during tab build!).
            if let Some(cat) = StudioCategory::from_hash(elems[2]) {
                let matches_pending = SESSION.lock().is_ok_and(|s| {
                    s.on_body_tab
                        && s.pending_category_enter
                            .is_some_and(|(pc, ts)| pc == cat && now.saturating_sub(ts) <= 1500)
                });
                if matches_pending {
                    enter_active_category(cat, now);
                }
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_BODY {
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            // Never kick the user out of `Body Studio` due to the Xbox title pre-fetching an adjacent tab
            // (e.g. `OUTFITS`/`ACCESSORIES`) 9ms after switching onto `Body Studio`!
            let from_switch = SESSION.lock().is_ok_and(|s| {
                s.in_wardrobe
                    && now.saturating_sub(s.last_tab_switch_ms) <= 250
                    && (bidx == u32::MAX || s.cur_tab != bidx)
            });
            if from_switch {
                leave_body_tab("other wardrobe tab queried");
            }
        } else if count >= 3 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_BODY {
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            // Changing hairstyle/makeup inside Body Studio triggers background Wardrobe queries
            // on other categories; only leave Body Studio if the user actually switched tabs!
            let on_other_tab = SESSION
                .lock()
                .is_ok_and(|s| bidx == u32::MAX || s.cur_tab != bidx);
            if on_other_tab {
                leave_body_tab("other wardrobe subcategory queried");
            }
        }
    } else if catalog != 0 {
        // Non-wardrobe shop queried (Barber Shop `0x50D3_744E` / `0xE993_EC0D`, Hair Salon,
        // Clothing Store, Tattoo Parlor): immediately clear all Safehouse Wardrobe / Body Studio
        // state so shared `SHOP_MENU` (`0x4CE0_2008`) events are NEVER intercepted or swallowed!
        let was_in = IN_WARDROBE.swap(false, Ordering::AcqRel);
        let was_on_body = SESSION.lock().is_ok_and(|s| s.on_body_tab);
        if let Ok(mut s) = SESSION.lock() {
            s.in_wardrobe = false;
            s.tab_bar_visible = false;
            s.wardrobe_gone_checks = 0;
            s.cur_tab = 0;
        }
        if was_on_body {
            leave_body_tab("non-wardrobe catalog");
        }
        if let Ok(mut t) = TREE.lock() {
            t.body_tab_idx = u32::MAX;
            t.total_tabs = 0;
        }
        LAST_CATLIST_SIG.store(u64::MAX, Ordering::Release);
        clear_live_items();
        LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
        wardrobe_naked::on_non_wardrobe_catalog();
        if was_in || was_on_body {
            tracing::info!(
                "vi_body: non-wardrobe catalog {catalog:#010x} queried -> cleared Wardrobe Body Studio state (was_in={was_in}, was_on_body={was_on_body})"
            );
        }
    }
    let ret = orig(catalog, path_arr, flags);
    if resync_tabs {
        // Re-sync `body_tab_idx` and `total_tabs` AFTER `bbc_mods.dll`'s `wardrobe.rs`
        // runs inside `orig(...)` and appends `"Mandy and Vicki"` on `0xD1F7_F979`.
        ensure_wardrobe_tab_injected();
    }
    ret
}

/// Clears `naked_node.num_items = 0` when VI CBBE is toggled off so `OUTFITS -> Naked` hides
/// cleanly and never carries stale items into `FN_806c52` / `FN_806c1c`.
fn clear_naked_node_items_for_catalog(catalog: u32) {
    let slot_state = {
        let Ok(t) = TREE.lock() else { return };
        if catalog == CAT_WARDROBE_JASON {
            t.jason
        } else if catalog == CAT_WARDROBE_LUCIA {
            t.lucia
        } else {
            return;
        }
    };
    if !slot_state.injected || !is_valid_ptr(slot_state.naked_node) {
        return;
    }
    let _g = NAKED_ITEMS_SYNC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let nn = &mut *(slot_state.naked_node as *mut CatalogNode);
        nn.num_items = 0;
    }
}

/// Hook for `GET_CATALOG_ITEMS` (`0x143E9B7A0`, wrapper `0x143E8DCC0`).
/// Passes every vanilla node and `Body Studio` node through untouched; when querying our synthetic
/// `OUTFITS -> Naked` (`0xBEBE_90A0`), refreshes `naked_node.items` live to exclude all currently
/// worn pieces so `FN_806c52` / `FN_806c1c` (`can_save`) NEVER false-triggers.
unsafe extern "win64" fn hook_cat_items(
    out_span: usize,
    catalog: u32,
    path_arr: usize,
    flags: u32,
) -> usize {
    if is_wardrobe_catalog(catalog) {
        let (count, elems) = read_path(path_arr);
        let touches_naked = (count == 3
            && elems[0] == NODE_WARDROBE
            && elems[1] == NODE_OUTFITS
            && elems[2] == wardrobe_naked::TXT_OUTFIT_NAKED)
            || (count == 2 && elems[0] == NODE_WARDROBE && elems[1] == NODE_OUTFITS);
        if touches_naked {
            if state::is_enabled() {
                sync_naked_node_items_for_catalog(catalog, "GET_CATALOG_ITEMS");
            } else {
                clear_naked_node_items_for_catalog(catalog);
            }
        }
    }
    let orig: extern "win64" fn(usize, u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_CAT_ITEMS.load(Ordering::Acquire)) };
    orig(out_span, catalog, path_arr, flags)
}

/// Hook for `GET_CATALOG_ITEMS_BY_HASH` (`0x143E9BF10`).
/// Keeps `OUTFITS -> Naked` (`0xBEBE_90A0`) live-filtered for hash-direct catalog lookups too.
unsafe extern "win64" fn hook_cat_items_by_hash(
    out_span: usize,
    catalog: u32,
    node_hash: u32,
    flags: u32,
) -> usize {
    if is_wardrobe_catalog(catalog)
        && (node_hash == wardrobe_naked::TXT_OUTFIT_NAKED || node_hash == NODE_OUTFITS)
    {
        if state::is_enabled() {
            sync_naked_node_items_for_catalog(catalog, "GET_CATALOG_ITEMS_BY_HASH");
        } else {
            clear_naked_node_items_for_catalog(catalog);
        }
    }
    let orig: extern "win64" fn(usize, u32, u32, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_CAT_ITEMS_BY_HASH.load(Ordering::Acquire)) };
    orig(out_span, catalog, node_hash, flags)
}

fn is_select(h: u32) -> bool {
    matches!(h, HK_SELECT_LO | HK_SELECT_KEPT)
}

fn is_exit_only(h: u32) -> bool {
    matches!(h, HK_EXIT_LO | HK_EXIT_KEPT)
}

fn is_back_or_exit(h: u32) -> bool {
    matches!(h, HK_BACK_LO | HK_BACK_KEPT | HK_EXIT_LO | HK_EXIT_KEPT)
}

fn is_adjust(h: u32) -> bool {
    matches!(h, HK_ADJUST_STEPPER_LO | HK_ADJUST_STEPPER_RAW | HK_CYCLE_LO | HK_CYCLE_RAW)
}

fn is_option(h: u32) -> bool {
    matches!(h, HK_OPTION_LO | HK_OPTION_RAW)
}

fn is_extra_option(h: u32) -> bool {
    matches!(h, HK_EXTRA_OPT_LO | HK_EXTRA_OPT_RAW)
}

unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev_ptr: *const [u32; 6]) {
    if channel == rva::GENERIC_DYNAMIC_LIST_APP_HASH || channel == 0x6ADD_75A1 {
        if let Some(ev) = unsafe { rd::<[u32; 6]>(ev_ptr as usize) } {
            if crate::obody_ui::on_gdl_push_event(ev) {
                return;
            }
        }
    }
    if channel == CHAN_SHOP_MENU && state::is_enabled() {
        if NAMING_ACTIVE.load(Ordering::Acquire)
            && is_wardrobe_catalog(LAST_CATALOG.load(Ordering::Acquire))
        {
            return; // Swallow ALL Wardrobe events while typing a custom preset name!
        }
        if let Some(ev) = unsafe { rd::<[u32; 6]>(ev_ptr as usize) } {
            let now = crate::now_ms();
            if (ev[0] == EV_ITEM_SELECTED && is_exit_only(ev[2]))
                || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                    && (is_exit_only(ev[1]) || is_exit_only(ev[2])))
            {
                IN_WARDROBE.store(false, Ordering::Release);
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = false;
                }
                wardrobe_naked::on_wardrobe_exit(now);
            }
            let last_cat = LAST_CATALOG.load(Ordering::Acquire);
            let non_wardrobe_cat = is_non_wardrobe_catalog_active(last_cat);
            let (body_tab_idx, total_tabs) = TREE
                .lock()
                .map(|t| (t.body_tab_idx, t.total_tabs))
                .unwrap_or((u32::MAX, 0));

            // Tab selection via tab bar click or focus
            if matches!(ev[0], EV_ITEM_SELECTED | EV_ITEM_FOCUSED) && ev[2] == TAB_GROUP_ID {
                let in_w = !non_wardrobe_cat
                    && IN_WARDROBE.load(Ordering::Acquire)
                    && SESSION.lock().is_ok_and(|s| s.in_wardrobe);
                if in_w {
                    if let Ok(mut s) = SESSION.lock() {
                        s.tab_bar_visible = true;
                        s.wardrobe_gone_checks = 0;
                        s.cur_tab = ev[1];
                        s.last_tab_switch_ms = now;
                    }
                    wardrobe_naked::on_tab_changed(ev[1], now);
                    if body_tab_idx != u32::MAX && ev[1] == body_tab_idx {
                        enter_body_tab(now);
                    } else {
                        leave_body_tab("switched tab");
                    }
                }
            } else if matches!(ev[0], EV_TAB_NEXT | EV_TAB_PREV) {
                let (next_tab, tab_bar_vis) = {
                    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                    // Only advance the top-level Wardrobe tab when the tab bar is actually
                    // visible, we are NOT inside a Body Studio category, and we are in the Safehouse Wardrobe!
                    if !non_wardrobe_cat
                        && IN_WARDROBE.load(Ordering::Acquire)
                        && s.in_wardrobe
                        && s.tab_bar_visible
                        && s.active_category.is_none()
                        && total_tabs > 1
                    {
                        s.last_tab_switch_ms = now;
                        let next = if ev[0] == EV_TAB_NEXT {
                            (s.cur_tab + 1) % total_tabs
                        } else {
                            (s.cur_tab + total_tabs - 1) % total_tabs
                        };
                        s.cur_tab = next;
                        (next, true)
                    } else {
                        (u32::MAX, s.tab_bar_visible && s.active_category.is_none())
                    }
                };
                if tab_bar_vis && !non_wardrobe_cat {
                    if next_tab != u32::MAX {
                        wardrobe_naked::on_tab_changed(next_tab, now);
                    }
                    if body_tab_idx != u32::MAX && next_tab == body_tab_idx {
                        enter_body_tab(now);
                    } else {
                        leave_body_tab("RB/LB tab switch");
                    }
                }
            } else {
                let mut on_body = SESSION.lock().is_ok_and(|s| s.on_body_tab);
                if on_body && (non_wardrobe_cat || !IN_WARDROBE.load(Ordering::Acquire)) {
                    leave_body_tab("non-wardrobe catalog on event");
                    on_body = false;
                }
                if !on_body
                    && !non_wardrobe_cat
                    && SESSION.lock().is_ok_and(|s| {
                        now.saturating_sub(s.last_tab_switch_ms) >= 450
                            && now.saturating_sub(s.wardrobe_opened_ms) >= 450
                    })
                    && matches!(
                        ev[0],
                        EV_ITEM_FOCUSED | EV_ITEM_SELECTED | EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                    )
                    && !(ev[0] == EV_ITEM_SELECTED && is_back_or_exit(ev[2]))
                    && !(matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                        && (is_back_or_exit(ev[1]) || is_back_or_exit(ev[2])))
                {
                    let view = detect_live_body_shop_view(current_script_ctx());
                    if view != BodyShopView::None {
                        tracing::info!(
                            "vi_body [auto-resync]: live SHOP_ROOT ItemSource is Body Studio ({view:?}) on ev={:#x} -> locking Body Studio tab",
                            ev[0]
                        );
                        IN_WARDROBE.store(true, Ordering::Release);
                        if let Ok(mut s) = SESSION.lock() {
                            s.in_wardrobe = true;
                            s.tab_bar_visible = matches!(view, BodyShopView::CategoryMenu);
                            s.wardrobe_gone_checks = 0;
                            if body_tab_idx != u32::MAX {
                                s.cur_tab = body_tab_idx;
                            }
                        }
                        enter_body_tab(now);
                        if let BodyShopView::SliderRows(cat) = view {
                            enter_active_category(cat, now);
                        }
                        on_body = true;
                    }
                }
                if on_body {
                    let mut active_cat = SESSION.lock().ok().and_then(|s| s.active_category);
                    // Authoritative safety check before swallowing ANY Select / Adjust / Option
                    // action: verify `SHOP_ROOT` against ground truth so we stay synced between
                    // CategoryMenu, SliderRows(cat), and non-Body tabs (Barber Shop / clothing tabs)!
                    let is_swallow_action = (ev[0] == EV_ITEM_SELECTED && !is_back_or_exit(ev[2]))
                        || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                            && (is_select(ev[1])
                                || is_select(ev[2])
                                || is_adjust(ev[1])
                                || is_adjust(ev[2])
                                || is_option(ev[1])
                                || is_option(ev[2])
                                || is_extra_option(ev[1])
                                || is_extra_option(ev[2])));
                    if is_swallow_action {
                        let ctx = current_script_ctx();
                        let shop_live = resolve_live_shop_root(ctx)
                            .is_some_and(|(_, r, _)| (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&r));
                        if !shop_live {
                            // No live view to confirm this action. Pass it to the game.
                            on_body = false;
                        } else {
                            match detect_live_body_shop_view(ctx) {
                                BodyShopView::None => {
                                    tracing::info!(
                                        "vi_body: passing through SHOP_MENU ev={:#x} (ItemSource is not Body Studio)",
                                        ev[0]
                                    );
                                    leave_body_tab("non-body ItemSource on action");
                                    on_body = false;
                                }
                                BodyShopView::CategoryMenu => {
                                    if active_cat.is_some() {
                                        exit_active_category(now);
                                        active_cat = None;
                                    }
                                }
                                BodyShopView::SliderRows(live_cat) => {
                                    if active_cat != Some(live_cat) {
                                        enter_active_category(live_cat, now);
                                        // Do not apply a key from the previous screen to row zero.
                                        on_body = false;
                                    }
                                }
                            }
                        }
                    }

                    if on_body {
                        if let Some(cat) = active_cat {
                            // Inside a Body Studio category: map local row index -> global row index!
                            let active_slot = SESSION
                                .lock()
                                .map(|s| s.active_slot)
                                .unwrap_or_else(|_| active_player_slot());
                            let cat_rows = category_global_indices(active_slot, cat);
                            let all_rows = rows_for_slot(active_slot);

                            match ev[0] {
                                EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                                    let local_idx = ev[1] as usize;
                                    if let Some(&global_idx) = cat_rows.get(local_idx) {
                                        let mut cleared_delete = false;
                                        let mut changed = false;
                                        if let Ok(mut s) = SESSION.lock() {
                                            if s.focused_idx != local_idx {
                                                s.focused_idx = local_idx;
                                                changed = true;
                                            }
                                            if !matches!(all_rows[global_idx], WardrobeRowKind::DeleteCustomPreset)
                                                && s.pending_delete_slug.is_some()
                                            {
                                                s.pending_delete_slug = None;
                                                cleared_delete = true;
                                            }
                                            if !matches!(all_rows[global_idx], WardrobeRowKind::DeleteFacePreset)
                                                && s.pending_delete_face_slug.is_some()
                                            {
                                                s.pending_delete_face_slug = None;
                                                cleared_delete = true;
                                            }
                                        }
                                        if changed
                                            && LOG_INTERACT_BUDGET
                                                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                                                .is_ok()
                                        {
                                            tracing::info!(
                                                "vi_body [focus]: cat={} local={local_idx} global={global_idx} row={:?}",
                                                cat.label(),
                                                all_rows[global_idx]
                                            );
                                        }
                                        if cleared_delete {
                                            refresh_all_labels(now);
                                        }
                                    }
                                }
                                EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                                    if is_exit_only(ev[2]) {
                                        leave_body_tab("exit");
                                        wardrobe_naked::on_outfits_back_or_exit(true, now);
                                    } else {
                                        exit_active_category(now);
                                    }
                                }
                                EV_ITEM_SELECTED => {
                                    let local_idx = {
                                        let cur_focus = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                        let i = ev[1] as usize;
                                        if i < cat_rows.len() { i } else { cur_focus }
                                    };
                                    if let Some(&global_idx) = cat_rows.get(local_idx) {
                                        select_row(global_idx, now);
                                    }
                                    return; // Swallow so we stay inside this Body Studio category!
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                    let local_idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                    if let Some(&global_idx) = cat_rows.get(local_idx) {
                                        select_row(global_idx, now);
                                    }
                                    return;
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_adjust(ev[1]) || is_adjust(ev[2]) => {
                                    let (local_idx, allow) = SESSION
                                        .lock()
                                        .map(|mut s| {
                                            if now.saturating_sub(s.last_step_ms) < 50 {
                                                (s.focused_idx, false)
                                            } else {
                                                s.last_step_ms = now;
                                                (s.focused_idx, true)
                                            }
                                        })
                                        .unwrap_or((0, true));
                                    if allow {
                                        if let Some(&global_idx) = cat_rows.get(local_idx) {
                                            let dir = if (ev[3] as i32) < 0 { -1.0 } else { 1.0 };
                                            step_row(global_idx, dir, false, now);
                                        }
                                    }
                                    return;
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_option(ev[1]) || is_option(ev[2]) => {
                                    // Quick Save (`X` / Option button): saves whichever side (Face / Body)
                                    // is focused or modified, without clobbering the other!
                                    let (focused_is_face, mod_body, mod_face) = SESSION
                                        .lock()
                                        .map(|s| {
                                            let r = cat_rows
                                                .get(s.focused_idx)
                                                .and_then(|&g| all_rows.get(g))
                                                .copied();
                                            let is_f = r.is_some_and(|row| {
                                                is_face_row(row)
                                                    || matches!(
                                                        row,
                                                        WardrobeRowKind::Groom(
                                                            c
                                                        ) if !matches!(
                                                            c,
                                                            GroomCategory::TattooLeftArm
                                                                | GroomCategory::TattooRightArm
                                                                | GroomCategory::TattooHands
                                                                | GroomCategory::TattooChest
                                                                | GroomCategory::TattooBack
                                                                | GroomCategory::TattooLeftLeg
                                                                | GroomCategory::TattooRightLeg
                                                                | GroomCategory::ChestHair
                                                                | GroomCategory::LegHair
                                                                | GroomCategory::FullBodyHair
                                                        )
                                                    )
                                            });
                                            (is_f, s.modified_sliders, s.modified_face_sliders)
                                        })
                                        .unwrap_or((false, false, false));
                                    if focused_is_face || (mod_face && !mod_body) {
                                        commit_current_face_draft(now, true);
                                        if mod_body {
                                            commit_current_draft(now, false);
                                        }
                                    } else {
                                        commit_current_draft(now, true);
                                        if mod_face {
                                            commit_current_face_draft(now, false);
                                        }
                                    }
                                    refresh_all_labels(now);
                                    return;
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_extra_option(ev[1]) || is_extra_option(ev[2]) => {
                                    let local_idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                    if let Some(&global_idx) = cat_rows.get(local_idx) {
                                        reset_single_row(global_idx, now);
                                    }
                                    return;
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) => {
                                    if is_exit_only(ev[1]) || is_exit_only(ev[2]) {
                                        leave_body_tab("exit hotkey");
                                        wardrobe_naked::on_outfits_back_or_exit(true, now);
                                    } else {
                                        exit_active_category(now);
                                    }
                                }
                                _ => {}
                            }
                        } else {
                            // Top-level 9-category Body Studio menu: let the game natively drill in on Select!
                            match ev[0] {
                                EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                                    let idx = ev[1] as usize;
                                    if idx < NUM_STUDIO_CATEGORIES {
                                        if let Ok(mut s) = SESSION.lock() {
                                            s.focused_idx = idx;
                                        }
                                    }
                                }
                                EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                                    let is_exit = is_exit_only(ev[2]);
                                    let just_popped_cat = !is_exit
                                        && SESSION.lock().is_ok_and(|s| {
                                            now.saturating_sub(s.last_cat_exit_ms) < 250
                                        });
                                    if !just_popped_cat {
                                        leave_body_tab("exit/back");
                                        wardrobe_naked::on_outfits_back_or_exit(is_exit, now);
                                    }
                                }
                                EV_ITEM_SELECTED if ev[2] != TAB_GROUP_ID => {
                                    let idx = {
                                        let cur_focus = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                        let i = ev[1] as usize;
                                        if i < NUM_STUDIO_CATEGORIES { i } else { cur_focus }
                                    };
                                    if let Some(target_cat) = StudioCategory::from_index(idx) {
                                        if let Ok(mut s) = SESSION.lock() {
                                            s.focused_idx = idx;
                                            s.pending_category_enter = Some((target_cat, now));
                                        }
                                    }
                                    // Pass through so the game natively opens the selected category!
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                    let idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                    if let Some(target_cat) = StudioCategory::from_index(idx) {
                                        if let Ok(mut s) = SESSION.lock() {
                                            s.pending_category_enter = Some((target_cat, now));
                                        }
                                    }
                                    // Pass through so the game natively opens the selected category!
                                }
                                EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) => {
                                    let is_exit = is_exit_only(ev[1]) || is_exit_only(ev[2]);
                                    let just_popped_cat = !is_exit
                                        && SESSION.lock().is_ok_and(|s| {
                                            now.saturating_sub(s.last_cat_exit_ms) < 250
                                        });
                                    if !just_popped_cat {
                                        leave_body_tab("back/exit hotkey");
                                        wardrobe_naked::on_outfits_back_or_exit(is_exit, now);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                } else if !non_wardrobe_cat
                    && IN_WARDROBE.load(Ordering::Acquire)
                    && SESSION.lock().is_ok_and(|s| s.in_wardrobe)
                {
                    let cur_tab = SESSION.lock().map(|s| s.cur_tab).unwrap_or(u32::MAX);
                    if cur_tab == 0 {
                        match ev[0] {
                            EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                                wardrobe_naked::on_outfits_focus(ev[1] as usize, now);
                            }
                            EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_outfits_back_or_exit(is_exit_only(ev[2]), now);
                            }
                            EV_ITEM_SELECTED if ev[2] != TAB_GROUP_ID => {
                                if wardrobe_naked::on_outfits_select(Some(ev[1] as usize), now) {
                                    return; // Swallow Select on our native Naked row!
                                }
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                if wardrobe_naked::on_outfits_select(None, now) {
                                    return; // Swallow Select on our native Naked row!
                                }
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_outfits_back_or_exit(
                                    is_exit_only(ev[1]) || is_exit_only(ev[2]),
                                    now,
                                );
                            }
                            _ => {}
                        }
                    } else {
                        match ev[0] {
                            EV_ITEM_SELECTED if ev[2] != TAB_GROUP_ID && !is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_other_clothing_selected();
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                wardrobe_naked::on_other_clothing_selected();
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    let orig: extern "win64" fn(usize, u32, *const [u32; 6]) =
        unsafe { std::mem::transmute(ORIG_PUSH_EVENT.load(Ordering::Acquire)) };
    orig(mgr, channel, ev_ptr);
}

pub fn install(base_addr: usize) {
    set_local_label(TXT_TAB_BODY, "Body Studio");
    for cat in StudioCategory::ALL {
        set_local_label(cat.hash(), cat.label());
    }
    wardrobe_naked::init_labels();
    refresh_all_labels(0);

    match unsafe {
        detour::detour_or_chain(
            base_addr + rva::RVA_TEXT_LOOKUP,
            rva::ENTRY_TEXT_LOOKUP,
            &[],
            hook_text_lookup as *const () as usize,
            &ORIG_TEXT_LOOKUP,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: dedicated CTheText lookup hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: CTheText lookup hook failed: {e}"),
    }

    let check_entry_or_hooked = |rva: usize, expected: &[u8]| -> bool {
        let bytes = unsafe { std::slice::from_raw_parts((base_addr + rva) as *const u8, expected.len()) };
        bytes == expected
            || bytes[0] == 0xE9
            || (bytes.len() >= 6 && bytes[0..6] == [0xFF, 0x25, 0, 0, 0, 0])
    };
    HAVE_REFRESH_FIELD.store(check_entry_or_hooked(RVA_UI_REFRESH_FIELD, UI_REFRESH_ENTRY), Ordering::Release);
    HAVE_REFRESH_OBJECT.store(check_entry_or_hooked(RVA_UI_REFRESH_OBJECT, UI_REFRESH_ENTRY), Ordering::Release);
    HAVE_LIST_CHANGED.store(check_entry_or_hooked(RVA_UI_LIST_CHANGED, UI_LIST_CHANGED_ENTRY), Ordering::Release);
    HAVE_NATIVES_UNLOCK.store(check_entry_or_hooked(RVA_NATIVES_UNLOCK_FN, NATIVES_UNLOCK_ENTRY), Ordering::Release);
    tracing::info!(
        "vi_body: Wardrobe live-redraw primitives (field={}, obj={}, list={}, unlock={})",
        HAVE_REFRESH_FIELD.load(Ordering::Relaxed),
        HAVE_REFRESH_OBJECT.load(Ordering::Relaxed),
        HAVE_LIST_CHANGED.load(Ordering::Relaxed),
        HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed),
    );

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_EVENT,
            UI_EVENT_ENTRY,
            &[],
            vi_body_ui_event_stub as *const () as usize,
            &VI_BODY_ORIG_UI_EVENT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_EVENT hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_EVENT hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_REPLY,
            UI_REPLY_ENTRY,
            &[],
            vi_body_ui_reply_stub as *const () as usize,
            &VI_BODY_ORIG_UI_REPLY,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_REPLY hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_REPLY hook failed: {e}"),
    }

    for (name, rva, entry, stub, orig) in [
        ("UI_LIST_CHANGED", RVA_UI_LIST_CHANGED, UI_LIST_CHANGED_ENTRY, vi_body_list_changed_stub as *const () as usize, &VI_BODY_ORIG_LIST_CHANGED),
        ("UI_LIST_ADD", RVA_UI_LIST_ADD, UI_LIST_OP_ENTRY, vi_body_list_add_stub as *const () as usize, &VI_BODY_ORIG_LIST_ADD),
        ("UI_LIST_REFRESH", RVA_UI_LIST_REFRESH, UI_LIST_OP_ENTRY, vi_body_list_refresh_stub as *const () as usize, &VI_BODY_ORIG_LIST_REFRESH),
    ] {
        match unsafe { detour::detour_or_chain(base_addr + rva, entry, &[], stub, orig) } {
            Ok(mode) => tracing::info!("vi_body: Wardrobe {name} hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body: Wardrobe {name} hook failed: {e}"),
        }
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CAT_SUBCATS,
            SUBCATS_ENTRY,
            &[],
            hook_cat_subcats as *const () as usize,
            &ORIG_SUBCATS,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe GET_CATALOG_SUBCATEGORIES hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe SUBCATS hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CAT_ITEMS,
            CAT_ITEMS_ENTRY,
            &[],
            hook_cat_items as *const () as usize,
            &ORIG_CAT_ITEMS,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe GET_CATALOG_ITEMS hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe GET_CATALOG_ITEMS hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CAT_ITEMS_BY_HASH,
            CAT_ITEMS_BY_HASH_ENTRY,
            &[],
            hook_cat_items_by_hash as *const () as usize,
            &ORIG_CAT_ITEMS_BY_HASH,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe GET_CATALOG_ITEMS_BY_HASH hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe GET_CATALOG_ITEMS_BY_HASH hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_PUSH_EVENT,
            PUSH_EVENT_ENTRY,
            &[],
            hook_ui_push_event as *const () as usize,
            &ORIG_PUSH_EVENT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_PUSH_EVENT hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_PUSH_EVENT hook failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_refs(count: usize) -> Vec<[u8; 0x18]> {
        (0..count).map(|n| {
            let mut r = [0u8; 0x18];
            r[..4].copy_from_slice(&(n as u32).to_le_bytes());
            r
        }).collect()
    }

    #[test]
    fn catalog_test_preserves_worn_and_samples_across_tabs() {
        for (len, worn) in [(240, 0), (244, 4), (244, 5), (242, 3)] {
            let original = sample_refs(len);
            let mut pool = original.clone();
            compact_visibility_pool(&mut pool, worn);
            assert_eq!(pool.len(), 32);
            assert_eq!(&pool[..worn], &original[..worn]);
            for tab in original[worn..].chunks(80).take(3) {
                assert!(tab.iter().any(|item| pool.contains(item)));
            }
            assert_eq!(pool.last(), original.last());
            assert_eq!(0x28 + pool.len() * 0x18, 808);
        }
    }

    #[test]
    fn catalog_test_preserves_short_lists_and_handles_full_worn_prefix() {
        for len in [0, 1, 16, 31, 32, 33, 240, 512] {
            let original = sample_refs(len);
            for worn in 0..=len.min(32) {
                let mut pool = original.clone();
                compact_visibility_pool(&mut pool, worn);
                assert_eq!(pool.len(), len.min(32));
                if len <= 32 {
                    assert_eq!(pool, original);
                }
                assert_eq!(pool[..worn], original[..worn]);
                assert!(pool.iter().all(|r| original.contains(r)));
                assert!(pool.windows(2).all(|w| w[0] != w[1]));
                let first = pool.clone();
                compact_visibility_pool(&mut pool, worn);
                assert_eq!(first, pool);
            }
        }
    }

    #[test]
    fn studio_pool_limits_the_actual_list_used_by_wardrobe_rows() {
        // Three tabs each have eight leaves of ten items, like the 240-item
        // fallback observed on reload. Keep all backing storage alive for rd().
        let mut refs = sample_refs(240);
        let mut leaves: Vec<CatalogNode> = refs.chunks_mut(10).map(|items| CatalogNode {
            hash: 1, meta: [0; 13], _pad0: [0; 7],
            kids: std::ptr::null_mut(), num_kids: 0, cap_kids: 0, _pad1: 0,
            items: items.as_mut_ptr().cast(), num_items: 10, cap_items: 10, _pad2: 0,
        }).collect();
        let mut ptrs: Vec<*mut CatalogNode> = leaves.iter_mut().map(std::ptr::from_mut).collect();
        let mut tabs: Vec<CatalogNode> = ptrs.chunks_mut(8).map(|kids| CatalogNode {
            hash: NODE_TOPS, meta: [0; 13], _pad0: [0; 7],
            kids: kids.as_mut_ptr(), num_kids: 8, cap_kids: 8, _pad1: 0,
            items: std::ptr::null_mut(), num_items: 0, cap_items: 0, _pad2: 0,
        }).collect();
        let roots: Vec<*mut CatalogNode> = tabs.iter_mut().map(std::ptr::from_mut).collect();
        let (pool, _, _, hits) = build_pool_and_leaf_meta(
            0, roots.as_ptr() as usize, roots.len(), [0; 13],
        );
        assert_eq!(hits, 0);
        assert_eq!(pool.len(), 32);
        assert!(refs.chunks(80).all(|tab| tab.iter().any(|r| pool.contains(r))));
        assert_eq!(refs, sample_refs(240));
    }

    #[test]
    fn male_and_female_wardrobe_rows_are_strictly_gender_separated() {
        assert_eq!(rows_for_slot(CharacterSlot::Jason).len(), MALE_ROWS.len());
        assert_eq!(rows_for_slot(CharacterSlot::Lucia).len(), FEMALE_ROWS.len());
        assert!(FEMALE_ROWS.len() <= MAX_ROWS && MALE_ROWS.len() <= MAX_ROWS);

        // Female rows must NEVER include Jason's male anatomy or facial-hair sliders, and every morph must be female-valid.
        for &row in FEMALE_ROWS {
            assert!(
                !matches!(
                    row,
                    WardrobeRowKind::PenisLength
                        | WardrobeRowKind::PenisGirth
                        | WardrobeRowKind::PenisHead
                        | WardrobeRowKind::ScrotumSize
                        | WardrobeRowKind::Groom(GroomCategory::FacialHair)
                        | WardrobeRowKind::Groom(GroomCategory::FacialHairColor)
                        | WardrobeRowKind::Groom(GroomCategory::ChestHair)
                        | WardrobeRowKind::ArmHair
                        | WardrobeRowKind::Groom(GroomCategory::LegHair)
                        | WardrobeRowKind::Groom(GroomCategory::FullBodyHair)
                ),
                "female rows should not include male anatomy/facial-hair row {row:?}"
            );
            if let WardrobeRowKind::Morph(id, _) = row {
                let ch = body_core::find_morph_channel(id).expect("valid morph channel");
                assert!(ch.female, "female morph {id} must support female rig");
                assert_ne!(
                    id, "gcmusclebiceps",
                    "gcmusclebiceps moves 0 bones in LOD0_Body_Shapes_Female; use gcmuscleupperarm instead"
                );
            }
        }
        for req in [
            "gcmuscleupperarm",
            "gcmuscleback",
            "gcmuscleforearm",
            "gcmuscleneck",
            "gcmuscleshoulder",
            "gcweightshoulder",
            "gcmusclemuffin",
        ] {
            assert!(
                FEMALE_ROWS.iter().any(|r| matches!(r, WardrobeRowKind::Morph(id, _) if *id == req)),
                "female wardrobe must expose active buff channel {req}"
            );
        }

        // Male rows must NEVER include female-only BreastBone or PiercingsUpperEarL, MUST include Jason anatomy, and every morph must be male-valid.
        let mut male_anatomy_count = 0usize;
        for &row in MALE_ROWS {
            assert!(
                !matches!(
                    row,
                    WardrobeRowKind::BreastBone
                        | WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarL)
                ),
                "male rows should not include female-only row {row:?}"
            );
            if matches!(
                row,
                WardrobeRowKind::PenisLength
                    | WardrobeRowKind::PenisGirth
                    | WardrobeRowKind::PenisHead
                    | WardrobeRowKind::ScrotumSize
            ) {
                male_anatomy_count += 1;
            }
            if let WardrobeRowKind::Morph(id, _) = row {
                let ch = body_core::find_morph_channel(id).expect("valid morph channel");
                assert!(ch.male, "male morph {id} must support male rig");
            }
        }
        assert_eq!(male_anatomy_count, 4, "Jason rows must include all 4 male anatomy sliders");

        // Both genders must include RenamePreset, Face Preset rows, Facepaint, native EyebrowColor, and all 6 3D Lip Shape rows.
        for (name, rows) in [("female", FEMALE_ROWS), ("male", MALE_ROWS)] {
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::RenamePreset)), "{name} missing RenamePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacePresetCycle)), "{name} missing FacePresetCycle");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::SaveNewFacePreset)), "{name} missing SaveNewFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::SaveCurrentFacePreset)), "{name} missing SaveCurrentFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::RenameFacePreset)), "{name} missing RenameFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::DeleteFacePreset)), "{name} missing DeleteFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::CharFace)), "{name} missing CharFace");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::CharHair)), "{name} missing CharHair");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::CharBody)), "{name} missing CharBody");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::HeadEthnicity)), "{name} missing HeadEthnicity");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::BodySkinShade)), "{name} missing BodySkinShade");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::SkinTone))), "{name} missing SkinTone");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::MakeupPreset))), "{name} missing MakeupPreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::ClearAllMakeup)), "{name} missing ClearAllMakeup");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Eyeshadow))), "{name} missing Eyeshadow");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Eyeliner))), "{name} missing Eyeliner");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::FaceMakeup))), "{name} missing FaceMakeup");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Blush))), "{name} missing Blush");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Lips))), "{name} missing Lips");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::LipGloss))), "{name} missing LipGloss");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::LipLiner))), "{name} missing LipLiner");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::EyelashColor))), "{name} missing EyelashColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::EyeColor)), "{name} missing EyeColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintStyle)), "{name} missing FacepaintStyle");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintColor)), "{name} missing FacepaintColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintFinish)), "{name} missing FacepaintFinish");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintOpacity)), "{name} missing FacepaintOpacity");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::EyebrowColor)), "{name} missing EyebrowColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipPreset)), "{name} missing LipPreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipFullness)), "{name} missing LipFullness");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipUpper)), "{name} missing LipUpper");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipLower)), "{name} missing LipLower");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipWidth)), "{name} missing LipWidth");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipCorners)), "{name} missing LipCorners");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Earrings))), "{name} missing Earrings");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsNose))), "{name} missing PiercingsNose");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsLip))), "{name} missing PiercingsLip");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL))), "{name} missing PiercingsBrowL");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR))), "{name} missing PiercingsBrowR");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TeethGrills))), "{name} missing TeethGrills");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooHead))), "{name} missing TattooHead");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooLeftArm))), "{name} missing TattooLeftArm");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooRightArm))), "{name} missing TattooRightArm");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooHands))), "{name} missing TattooHands");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooChest))), "{name} missing TattooChest");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooBack))), "{name} missing TattooBack");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg))), "{name} missing TattooLeftLeg");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooRightLeg))), "{name} missing TattooRightLeg");
            assert!(
                !rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::EyebrowColor))),
                "{name} should use native ResolveStrandHair EyebrowColor instead of Groom(EyebrowColor)"
            );
        }
    }

    #[test]
    fn accessories_uses_the_visible_native_tab_before_body_studio() {
        assert!(accessories_tab(5, compute_visible_body_tab_idx(8, 1)));
        assert!(accessories_tab(5, compute_visible_body_tab_idx(7, 0)));
        assert!(accessories_tab(4, compute_visible_body_tab_idx(6, 0)));
        assert!(!accessories_tab(0, 6));
        assert!(!accessories_tab(6, 6));
        assert!(!accessories_tab(5, u32::MAX));
    }

    #[test]
    fn visible_body_tab_index_matches_jason_and_lucia_layouts() {
        // Jason (6 visible tabs, 0 trailing tabs after Body Studio): index 5
        assert_eq!(compute_visible_body_tab_idx(6, 0), 5);
        // Lucia with Mandy & Vicki visible (8 visible tabs, 1 trailing tab): index 6
        assert_eq!(compute_visible_body_tab_idx(8, 1), 6);
        // Lucia with Mandy & Vicki hidden (7 visible tabs, 0 trailing tabs): index 6
        assert_eq!(compute_visible_body_tab_idx(7, 0), 6);
        // Lucia if One Pieces hidden + Mandy & Vicki visible (7 visible tabs, 1 trailing): index 5
        assert_eq!(compute_visible_body_tab_idx(7, 1), 5);
    }

    #[test]
    fn store_reusing_the_wardrobe_list_cannot_authorize_preset_input() {
        // Exercise the real read-only list walk with bank A and bank B hashes.
        let mut rows = Box::new([[0u32; 64]; 2]);
        rows[0][10] = TXT_ROW_BASE_A;
        rows[1][10] = TXT_ROW_BASE_B + 1;
        let mut list = Box::new([0usize; 8]);
        list[1] = 2 | (2usize << 32);
        list[5] = rows[0].as_ptr() as usize;
        list[6] = rows[1].as_ptr() as usize;
        let mut root = Box::new([0usize; 0x120 / 8]);
        root[0x110 / 8] = list.as_ptr() as usize;
        let ptr = root.as_ptr() as usize;
        assert_eq!(slider_category_at_root(ptr, CAT_WARDROBE_LUCIA, CharacterSlot::Jason), None);
        for (catalog, slot) in [
            (CAT_WARDROBE_JASON, CharacterSlot::Jason),
            (CAT_WARDROBE_LUCIA, CharacterSlot::Lucia),
        ] {
            assert_eq!(slider_category_at_root(ptr, catalog, slot), Some(StudioCategory::Presets));
            assert_eq!(slider_category_at_root(0, catalog, slot), None);
            for shop in [0, 0x39C5_D33F, 0x9D28_EA9C, 0x817A_7937, 0x3A7D_C748, 0x78A1_6518] {
                assert_eq!(slider_category_at_root(ptr, shop, slot), None);
            }
        }
        // Same list address, stale catalog, new contents. One remaining row is insufficient.
        rows[1][10] = 0;
        assert_eq!(slider_category_at_root(ptr, CAT_WARDROBE_JASON, CharacterSlot::Jason), None);
        rows[1][10] = TXT_ROW_BASE_A + 10; // Character Swap, not Presets
        assert_eq!(slider_category_at_root(ptr, CAT_WARDROBE_JASON, CharacterSlot::Jason), None);
        rows[1][10] = TXT_ROW_BASE_A + 1;
        root[0x108 / 8] = list.as_ptr() as usize;
        root[0x110 / 8] = 0;
        assert_eq!(slider_category_at_root(ptr, CAT_WARDROBE_JASON, CharacterSlot::Jason), None);
    }

    #[test]
    fn salon_owns_the_menu_through_category_changes_until_exit() {
        for catalog in [0x1546_FB62, 0x50D3_744E, 0x817A_7937, 0xE993_EC0D, 0xF524_4559] {
            assert!(!salon_visit(false, false, catalog, 0));
            assert!(salon_visit(true, false, catalog, 613));
            assert!(salon_visit(true, true, CAT_WARDROBE_LUCIA, 12_000));
            assert!(salon_visit(true, true, 0, 28_000));
            assert!(!salon_visit(false, true, catalog, 30_000));
            assert!(!salon_visit(true, false, catalog, 30_000));
        }
        assert!(!salon_visit(true, false, CAT_WARDROBE_JASON, 20));
        assert!(!salon_visit(true, false, CAT_WARDROBE_LUCIA, 20));
    }

    #[test]
    fn non_wardrobe_catalogs_are_strictly_excluded() {
        // Uninitialized (0) and both Safehouse Wardrobe roots are allowed.
        assert!(!is_non_wardrobe_catalog_active(0));
        assert!(!is_non_wardrobe_catalog_active(CAT_WARDROBE_LUCIA));
        assert!(!is_non_wardrobe_catalog_active(CAT_WARDROBE_JASON));
        // Barber Shop (full male `0x50D3_744E` & mirror `0xE993_EC0D`), Female Salons,
        // Nail Salon, Clothing Stores, and Tattoo Parlors must ALL be classified non-wardrobe.
        for cat in [
            0x50D3_744Eu32, // Barber Shop (Jason)
            0xE993_EC0D,    // Mirror / Small Barber (Jason)
            0x1546_FB62,    // Hair Salon (Lucia)
            0xF524_4559,    // Mirror / Small Salon (Lucia)
            0x817A_7937,    // Nail Salon / Clothing Shop
            0x39C5_D33F,    // Clothing Shop (Jason)
            0x9D28_EA9C,    // Clothing Shop (Lucia)
            0x5552_F91C,    // Tattoo Parlor (Jason)
        ] {
            assert!(
                is_non_wardrobe_catalog_active(cat),
                "catalog {cat:#010x} must be treated as non-wardrobe"
            );
        }
    }

    #[test]
    fn naked_item_worn_filter_excludes_direct_variant_and_expanded_pieces() {
        let mut raw = [0u8; 0x18];
        raw[0..4].copy_from_slice(&0x1111_2222u32.to_le_bytes());
        raw[4..8].copy_from_slice(&0x3333_4444u32.to_le_bytes());
        raw[8..12].copy_from_slice(&0x9999_AAAAu32.to_le_bytes());

        // Direct h0 match
        assert!(raw_item_matches_worn_hashes(&raw, &[], &[0x1111_2222]));
        // Direct h1 match
        assert!(raw_item_matches_worn_hashes(&raw, &[], &[0x3333_4444]));
        // Direct h2 match (all 6 words checked!)
        assert!(raw_item_matches_worn_hashes(&raw, &[], &[0x9999_AAAA]));
        // Expanded multi-piece match (e.g. ShopItemDef / OutfitDef component piece or parent ItemDef)
        assert!(raw_item_matches_worn_hashes(&raw, &[0x5555_6666, 0x7777_8888], &[0x7777_8888]));
        // Unworn item passes cleanly
        assert!(!raw_item_matches_worn_hashes(&raw, &[0x5555_6666], &[0xAAAA_BBBB, 0]));
        // Zero hash in worn list must never spuriously match zero-padded words
        let mut raw_zero_h1 = [0u8; 0x18];
        raw_zero_h1[0..4].copy_from_slice(&0x1111_2222u32.to_le_bytes());
        assert!(!raw_item_matches_worn_hashes(&raw_zero_h1, &[0], &[0]));

        // Candidate filter drops every WornHash item and orders Clean ahead of unworn SlotConflict.
        let cands = [1u32, 2, 3, 4];
        let (kept, h_ex, s_cnt) = filter_naked_candidates_two_pass(&cands, |&id| match id {
            1 => CandidateWornMatch::WornHash,
            2 => CandidateWornMatch::SlotConflict,
            3 => CandidateWornMatch::Clean,
            _ => CandidateWornMatch::SlotConflict,
        });
        assert_eq!(kept, vec![3, 2, 4]);
        assert_eq!(h_ex, 1);
        assert_eq!(s_cnt, 2);

        // When every non-worn item has a slot conflict: keeps unworn SlotConflict, still drops WornHash.
        let (kept2, h_ex2, s_cnt2) = filter_naked_candidates_two_pass(&cands, |&id| match id {
            1 | 3 => CandidateWornMatch::WornHash,
            _ => CandidateWornMatch::SlotConflict,
        });
        assert_eq!(kept2, vec![2, 4]);
        assert_eq!(h_ex2, 2);
        assert_eq!(s_cnt2, 2);
    }

    #[test]
    fn studio_categories_partition_all_female_and_male_rows_cleanly() {
        // Every category hash must sit cleanly inside our local text table range and stay
        // disjoint from tab, naked, OBody, and slider row ping-pong hashes.
        for (i, cat) in StudioCategory::ALL.iter().enumerate() {
            assert_eq!(cat.index(), i);
            let h = cat.hash();
            assert_eq!(h & LOCAL_TEXT_MASK, TXT_TAB_BODY);
            assert_ne!(h, TXT_TAB_BODY);
            assert_ne!(h, wardrobe_naked::TXT_OUTFIT_NAKED);
            assert!(row_index_for_hash(h).is_none());
            assert_eq!(StudioCategory::from_hash(h), Some(*cat));
            assert_eq!(StudioCategory::from_index(i), Some(*cat));
            assert!(!cat.label().is_empty());
        }
        assert_eq!(StudioCategory::from_hash(TXT_CAT_BASE - 1), None);
        assert_eq!(StudioCategory::from_hash(TXT_CAT_BASE + NUM_STUDIO_CATEGORIES as u32), None);

        for slot in [CharacterSlot::Lucia, CharacterSlot::Jason] {
            let all_rows = rows_for_slot(slot);
            let mut seen = vec![false; all_rows.len()];
            let mut total_mapped = 0usize;
            for cat in StudioCategory::ALL {
                let gidxs = category_global_indices(slot, cat);
                // Every category must have >= 3 rows so our >= 2 live-list detector always matches!
                assert!(
                    gidxs.len() >= 3,
                    "{} category {:?} has only {} rows (expected >= 3)",
                    slot.display_name(),
                    cat.label(),
                    gidxs.len()
                );
                for (local_idx, &gidx) in gidxs.iter().enumerate() {
                    assert!(!seen[gidx], "duplicate global row {gidx} in category {:?}", cat);
                    seen[gidx] = true;
                    assert_eq!(
                        resolve_focused_global_idx(slot, Some(cat), local_idx),
                        Some(gidx)
                    );
                }
                assert_eq!(resolve_focused_global_idx(slot, Some(cat), gidxs.len()), None);
                total_mapped += gidxs.len();
            }
            assert_eq!(total_mapped, all_rows.len());
            assert!(seen.iter().all(|&v| v), "every row must belong to a category");
            assert_eq!(resolve_focused_global_idx(slot, None, 0), None);
        }
    }
}
