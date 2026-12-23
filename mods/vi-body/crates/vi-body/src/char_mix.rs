//! Native Character Mix & Match Engine (`vi_body.dll`).
//!
//! Enables live, independent mixing of **Character Face / Head**, **Character Hair**, and
//! **Character Body** from any human character in the game onto **Lucia / Mandy / Vicky**
//! (strictly Female `fr1` rig characters) and **Jason** (strictly Male `mr1` rig characters):
//! - Verifies every candidate in `char_catalog::CHAR_CATALOG` against live `CPedModelInfo`
//!   (`+0x264` human species, `+0x294 & 0x04` gender rig bit, `+0x21C` wardrobe hash) at runtime.
//! - Streams source character packs non-blockingly via `RVA_REQUEST_LOOK_ASYNC` (`0x007A_0F90`)
//!   on the main-thread streaming-safe window (`RVA_EVERY_FRAME_STREAM`, `0x00C4_CE10`).
//! - Extracts exact per-slot `(item, variant, slot)` pieces via the game's own look composer
//!   (`alloc -> clear -> add_look -> get -> release`), gating every apply on real loaded pieces.
//! - Persists active mixes in `mods/body_studio/char_mix_state.json` + `FacePreset`, auto-streaming
//!   and restoring them across Safehouse / Car / Store Wardrobe outfit switches and save reloads.

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex};

use body_core::{BodySkinShade, CharacterSlot};

use crate::body_details::{
    SLOT_BODYLOWERS, SLOT_BODYNIPPLES, SLOT_BODYUPPERS, SLOT_BROWS, SLOT_EYES,
    SLOT_FEMALE_GENITALS, SLOT_HEADS, SLOT_MALE_GENITALS, SLOT_SKINTONE,
};
use crate::char_catalog::CHAR_CATALOG;
use crate::hair_makeup;
use crate::rva::{self, base, is_valid_ptr, rd, PedGender};
use crate::state;
use crate::wardrobe_naked::{self, Step, WornPiece, BASE_VARIANT};

// Verified 1.0.2.1 RVAs & prologues (matching `swap/wears.rs` & `wardrobe_naked.rs`).
const RVA_DEFAULT_LOOK: usize = rva::RVA_DEFAULT_LOOK; // 0x05B5_6080
const RVA_REQUEST_LOOK_ASYNC: usize = 0x007A_0F90;
const ENTRY_REQUEST_LOOK_ASYNC: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];
const RVA_CLOTH_LOCK: usize = 0x0789_5AB8;
const RVA_REQ_ALLOC: usize = 0x01AD_8D40;
pub(crate) const RVA_REQ_RELEASE: usize = 0x01AD_8A70;
pub(crate) const RVA_REQ_CLEAR: usize = 0x0277_50B0;
const RVA_REQ_ADD_LOOK: usize = 0x0277_5560;
pub(crate) const RVA_REQ_GET: usize = 0x0277_2490;
const RECORD_WARDROBE_OFF: usize = 0x21C;

// Verified slot hashes (`joaat` / `hair_makeup.rs` / `body_details.rs`).
const SLOT_TEETH: u32 = 0x96ED_AE5C;
const SLOT_TEETH_GRILLS: u32 = 0xB1B1_9590;
const SLOT_EYECAP: u32 = 0x6122_69E5;
const SLOT_EYECAPS: u32 = 0xF87B_A513;
const SLOT_HAIR: u32 = 0x864B_03AE;
const SLOT_HAIRCOLOR: u32 = 0x83BC_550A;
const SLOT_HAIRACCESSORIES: u32 = 0x8325_8230;
const SLOT_LASHES: u32 = 0x83A6_64E7;
const SLOT_AREOLAS: u32 = 0x0458_B227;

// Stock generic eyecaps + protagonist brows/lashes (verified from `lucia.txt` & `jason.txt`),
// used to prevent a previous NPC's custom sculpted eyecaps or lashes from sticking onto the next
// character when switching faces.
const ITEM_FR1_EYECAPS_STOCK: u32 = 0xADB2_06B7;
const ITEM_MR1_EYECAPS_STOCK: u32 = 0xBF43_D9DD;
const ITEM_LUCIA_BROWS_STOCK: u32 = 0x2E50_B2E8;
const ITEM_LUCIA_LASHES_STOCK: u32 = 0x5305_781B;
const ITEM_JASON_BROWS_STOCK: u32 = 0x025F_155A;
const ITEM_JASON_LASHES_STOCK: u32 = 0x5D08_BCE5;

/// Minimum cooldown between re-issuing `REQUEST_LOOK_ASYNC` for the same `(target, src, look)`.
const STREAM_RETRY_COOLDOWN_MS: u64 = 1500;
const STREAM_MAX_ATTEMPTS: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixChannel {
    Face,
    Hair,
    Body,
}

impl MixChannel {
    pub const ALL: [MixChannel; 3] = [MixChannel::Face, MixChannel::Hair, MixChannel::Body];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Face => "Character Face",
            Self::Hair => "Character Hair",
            Self::Body => "Character Body",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CharOption {
    /// `0` = Stock / Custom (restore protagonist's own default).
    pub key64: u64,
    pub model_num: u32,
    pub filed_hash: u32,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
struct ExtractedCharParts {
    /// Face / Head pieces (`SLOT_HEADS`, `SLOT_EYES`, `SLOT_TEETH`, `SLOT_EYECAP*`).
    face_core: Vec<(u32, u32, u32)>,
    face_brows_lashes: Vec<(u32, u32, u32)>,
    /// Hair pieces (`SLOT_HAIR`, `SLOT_HAIRACCESSORIES`).
    hair_core: Vec<(u32, u32, u32)>,
    hair_color: Option<(u32, u32, u32)>,
    /// Body pieces (`SLOT_BODYUPPERS`, `SLOT_BODYLOWERS`, optional nipples/areolas/genitals).
    body_core: Vec<(u32, u32, u32)>,
    body_nude: Vec<(u32, u32, u32)>,
    skin_tone: Option<(u32, u32, u32)>,
    /// `true` once `look_0` had zero unloaded `ItemDef`s when extracted.
    complete: bool,
    /// `true` if `look_1` fallback was already checked for `Hair`.
    checked_look1: bool,
}

impl ExtractedCharParts {
    fn has_channel(&self, ch: MixChannel) -> bool {
        match ch {
            MixChannel::Face => {
                let has_head = self.face_core.iter().any(|&(_, _, sl)| sl == SLOT_HEADS);
                let has_eyes = self.face_core.iter().any(|&(_, _, sl)| sl == SLOT_EYES);
                // Require both Head + Eyes while still streaming; once `look_0` is 100% loaded
                // (`complete == true`), also accept characters like Kent Paul whose `look_0`
                // provides a complete Head piece without a separate Eyes piece.
                has_head && (has_eyes || self.complete)
            }
            MixChannel::Hair => self.hair_core.iter().any(|&(_, _, sl)| sl == SLOT_HAIR),
            MixChannel::Body => self
                .body_core
                .iter()
                .any(|&(_, _, sl)| sl == SLOT_BODYUPPERS || sl == SLOT_BODYLOWERS),
        }
    }
}

enum ExtractOutcome {
    Ready(ExtractedCharParts),
    StillStreaming,
    IncompatibleRig,
}

#[derive(Clone, Copy, Debug)]
struct FaceSkinMeta {
    sk_opt: Option<(u32, u32)>,
    src_tone_hash: u32,
    exact_albs: (u64, u64, u64),
    auto_shade: BodySkinShade,
    src: &'static str,
}

#[derive(Clone, Debug)]
struct ResolvedChannelPlan {
    pieces: Vec<(u32, u32, u32)>,
    clear_slots: Vec<u32>,
    /// Auto-matched skin tone, native `CSkinTone` hash, exact source character body albedo hashes
    /// `(upper, lower, male_gen)`, fallback `BodySkinShade`, and source tag resolved for `Face`.
    face_skin_meta: Option<FaceSkinMeta>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersistedCharMix {
    pub face_key: u64,
    pub hair_key: u64,
    pub body_key: u64,
    /// `true` when the player explicitly customized `Skin Tone` or `Body Skin Shade` *after*
    /// picking `face_key`, so their custom swapped-face skin tint persists across save reloads
    /// and game restarts until they reset it or pick a new `Character Face`.
    pub manual_skin_override: bool,
    /// Last explicit `SLOT_SKINTONE` (`0x2B7F_9BC8`) item hash chosen under `manual_skin_override`
    /// (`0` when unset), so a custom skin tone on a swapped face persists even without a FacePreset.
    pub manual_skin_item: u32,
}

impl PersistedCharMix {
    pub fn is_empty(&self) -> bool {
        self.face_key == 0 && self.hair_key == 0 && self.body_key == 0
    }

    pub fn key_for(&self, ch: MixChannel) -> u64 {
        match ch {
            MixChannel::Face => self.face_key,
            MixChannel::Hair => self.hair_key,
            MixChannel::Body => self.body_key,
        }
    }

    pub fn set_key(&mut self, ch: MixChannel, key: u64) {
        match ch {
            MixChannel::Face => {
                if self.face_key != key {
                    self.manual_skin_override = false;
                    self.manual_skin_item = 0;
                }
                self.face_key = key;
            }
            MixChannel::Hair => self.hair_key = key,
            MixChannel::Body => self.body_key = key,
        }
    }
}

#[derive(Clone, Debug)]
struct PendingMixApply {
    slot: CharacterSlot,
    channel: MixChannel,
    target_key: u64,
    run_after_ms: u64,
    retries: u8,
}

#[derive(Clone, Copy)]
struct StreamReq {
    target_model_num: u32,
    src_model_num: u32,
    src_key: u64,
    look_idx: u32,
    look_bytes: [u8; 16],
}

#[repr(C, align(16))]
struct AlignedZero16([u8; 16]);

struct MixState {
    catalog_loaded: bool,
    female: Vec<CharOption>,
    male: Vec<CharOption>,
    /// Session cache of extracted `(model_key64 -> ExtractedCharParts)`.
    /// Always cleared on save reload (`on_save_reloaded`) and evicted on any missing `ItemDef`.
    parts_cache: HashMap<u64, ExtractedCharParts>,
    /// Keys confirmed at runtime to use an incompatible skeleton rig (`mb1`/`fb1`/`mo1`/`fo1`/kid).
    incompatible_keys: HashSet<u64>,
    /// Active Body Studio selection indices per channel (`0` = Stock / Custom).
    active_slot: CharacterSlot,
    indices: [usize; 3],
    /// Last scroll direction (`+1` or `-1`) used to bias the rolling look-ahead prefetcher.
    last_scroll_dir: i32,
    /// In-flight background prefetch jobs: `(key64, model_num, filed_hash, queued_ms)`.
    prefetch_inflight: VecDeque<(u64, u32, u32, u64)>,
    last_prefetch_ms: u64,
    /// Snapshot of persisted mix when entering Body Studio (used if user discards changes).
    initial_mix: PersistedCharMix,
    /// Pending debounced live Wardrobe preview apply jobs (one per channel max).
    pending: VecDeque<PendingMixApply>,
    /// Last applied timestamp for settling guards.
    last_apply_ms: u64,
}

impl MixState {
    fn new() -> Self {
        Self {
            catalog_loaded: false,
            female: Vec::new(),
            male: Vec::new(),
            parts_cache: HashMap::new(),
            incompatible_keys: HashSet::new(),
            active_slot: CharacterSlot::Lucia,
            indices: [0, 0, 0],
            last_scroll_dir: 1,
            prefetch_inflight: VecDeque::new(),
            last_prefetch_ms: 0,
            initial_mix: PersistedCharMix::default(),
            pending: VecDeque::new(),
            last_apply_ms: 0,
        }
    }

    fn roster(&self, is_male: bool) -> &[CharOption] {
        if is_male { &self.male } else { &self.female }
    }
}

thread_local! {
    static IN_STREAM_PUMP: Cell<bool> = const { Cell::new(false) };
}

#[inline]
pub fn has_stream_work() -> bool {
    STREAM_PENDING.load(Ordering::Acquire)
}

static STATE: LazyLock<Mutex<MixState>> = LazyLock::new(|| Mutex::new(MixState::new()));
static PERSISTED: LazyLock<Mutex<[PersistedCharMix; 4]>> =
    LazyLock::new(|| Mutex::new(std::array::from_fn(|_| PersistedCharMix::default())));
static STREAM_QUEUE: LazyLock<Mutex<VecDeque<StreamReq>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static STREAM_PENDING: AtomicBool = AtomicBool::new(false);
/// Per `(target_model_num, src_key, look_idx)` streaming attempt tracker: `(last_req_ms, attempts)`.
static STREAM_ATTEMPTS: LazyLock<Mutex<HashMap<(u32, u64, u32), (u64, u8)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Lock-free flags indicating whether each slot currently has a non-stock mixed `Character Body`.
/// Read by `rva::identify_ped` so Lucia wearing Mandy/Vicki's body via Body Studio stays
/// identified as `CharacterSlot::Lucia` instead of flipping slots mid-session!
static ACTIVE_BODY_MIX_KEYS: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
/// Lock-free keys of the active non-stock `Character Face` per slot (`0` = Stock).
/// Read by `body_details` and `hair_makeup` so `Head Ethnicity` is automatically bypassed on any
/// swapped face and the character's native skin tone + body skin shade match the face seamlessly.
static ACTIVE_FACE_MIX_KEYS: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
/// Active auto-matched `SLOT_SKINTONE` (`(item, variant)`) extracted from the active `Character Face`.
static ACTIVE_FACE_SKINTONE: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static ACTIVE_FACE_SKINTONE_VAR: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
/// Active swapped `Character Face`'s native `CSkinTone` hash (`0x0D6D_E047`), preserved even when
/// `MANUAL_SKIN_OVERRIDE` is active so GPU Mode 4 chromophore shifting computes exact
/// `delta = target_chromo - src_chromo` relative to the swapped character's real base skin tone.
static ACTIVE_FACE_TONE_HASH: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
/// Active auto-matched `BodySkinShade` (`BodySkinShade::to_u8()`) derived from the swapped
/// `Character Face`'s live `CSkinTone` chromophore (or ethnicity tag fallback), used for skin
/// overlay calibration (vulva/areola) and fallback body albedo if the character's exact albedo
/// hash is absent.
static ACTIVE_FACE_BODY_SHADE: [AtomicU8; 4] = [
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
];
/// Exact `u64` body albedo texture hashes (`ItemDef` variant `+0x10`, verified against
/// `LookupPieceDesc` `0x143E4AB30`) extracted directly from the active swapped `Character Face`'s
/// own `SLOT_BODYUPPERS`, `SLOT_BODYLOWERS`, and `SLOT_MALE_GENITALS` pieces (`0` = none).
static ACTIVE_FACE_UPPER_ALB: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static ACTIVE_FACE_LOWER_ALB: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static ACTIVE_FACE_MALE_GEN_ALB: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
/// `true` once the user explicitly steps `Skin Tone` or `Body Skin Shade` *after* picking the
/// current `Character Face`, letting their manual override win until they pick a new face.
static MANUAL_SKIN_OVERRIDE: [AtomicBool; 4] = [
    AtomicBool::new(false),
    AtomicBool::new(false),
    AtomicBool::new(false),
    AtomicBool::new(false),
];
static MANUAL_SKIN_ITEM: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
/// Per-slot bitmask of channels (`bit 0 = Face`, `bit 1 = Hair`, `bit 2 = Body`) explicitly reset
/// back to Stock inside Wardrobe so `player_ped` is also restored to Stock once Wardrobe closes.
static PENDING_STOCK_RESTORE: [AtomicU8; 4] = [
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
    AtomicU8::new(0),
];
static LAST_MIX_APPLY_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn ch_bit(ch: MixChannel) -> u8 {
    1u8 << ch_idx(ch)
}

#[inline]
pub fn has_pending_stock_restore(slot: CharacterSlot) -> bool {
    PENDING_STOCK_RESTORE[slot_idx(slot)].load(Ordering::Acquire) != 0
}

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
fn ch_idx(ch: MixChannel) -> usize {
    match ch {
        MixChannel::Face => 0,
        MixChannel::Hair => 1,
        MixChannel::Body => 2,
    }
}

#[inline]
fn slot_disk_key(slot: CharacterSlot) -> &'static str {
    match slot {
        CharacterSlot::Mandy => "mandy",
        CharacterSlot::Vicky => "vicky",
        CharacterSlot::Lucia => "lucia",
        CharacterSlot::Jason => "jason",
    }
}

fn slot_from_disk_key(k: &str) -> Option<CharacterSlot> {
    match k.trim().to_ascii_lowercase().as_str() {
        "mandy" => Some(CharacterSlot::Mandy),
        "vicky" | "vicki" => Some(CharacterSlot::Vicky),
        "lucia" => Some(CharacterSlot::Lucia),
        "jason" => Some(CharacterSlot::Jason),
        _ => None,
    }
}

fn parse_hex_u64(s: &str) -> Option<u64> {
    let t = s.trim();
    let hex = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u64::from_str_radix(hex, 16).ok()
}

pub fn format_key64(key: u64) -> Option<String> {
    (key != 0).then(|| format!("{key:#018x}"))
}

/// Lock-free check used by `rva::identify_ped` so mixing another character's body (e.g. Mandy or
/// Vicki) onto Lucia never causes Lucia's ped to flip into `CharacterSlot::Mandy`/`Vicky`.
#[inline]
pub fn is_lucia_body_mixed() -> bool {
    ACTIVE_BODY_MIX_KEYS[slot_idx(CharacterSlot::Lucia)].load(Ordering::Acquire) != 0
}

/// Lock-free check: `true` whenever `slot` has a non-stock `Character Face` active.
#[inline]
pub fn is_face_mixed(slot: CharacterSlot) -> bool {
    ACTIVE_FACE_MIX_KEYS[slot_idx(slot)].load(Ordering::Acquire) != 0
}

#[inline]
pub fn has_manual_skin_override(slot: CharacterSlot) -> bool {
    MANUAL_SKIN_OVERRIDE[slot_idx(slot)].load(Ordering::Acquire)
}

#[inline]
pub fn manual_skin_override_item(slot: CharacterSlot) -> Option<(u32, u32)> {
    let si = slot_idx(slot);
    if !MANUAL_SKIN_OVERRIDE[si].load(Ordering::Acquire) {
        return None;
    }
    let it = MANUAL_SKIN_ITEM[si].load(Ordering::Acquire);
    (it != 0).then_some((it, BASE_VARIANT))
}

#[inline]
pub fn mark_manual_skin_override_item(slot: CharacterSlot, item: u32) {
    let si = slot_idx(slot);
    MANUAL_SKIN_OVERRIDE[si].store(true, Ordering::Release);
    if item != 0 {
        MANUAL_SKIN_ITEM[si].store(item, Ordering::Release);
    }
    let changed = PERSISTED
        .lock()
        .ok()
        .map(|mut g| {
            if g[si].face_key != 0 {
                let want_item = if item != 0 { item } else { g[si].manual_skin_item };
                if !g[si].manual_skin_override || g[si].manual_skin_item != want_item {
                    g[si].manual_skin_override = true;
                    g[si].manual_skin_item = want_item;
                    return true;
                }
            }
            false
        })
        .unwrap_or(false);
    if changed {
        save_mix_state_to_disk();
    }
}

#[inline]
pub fn clear_manual_skin_override(slot: CharacterSlot) {
    let si = slot_idx(slot);
    MANUAL_SKIN_OVERRIDE[si].store(false, Ordering::Release);
    MANUAL_SKIN_ITEM[si].store(0, Ordering::Release);
    let changed = PERSISTED
        .lock()
        .ok()
        .map(|mut g| {
            if g[si].manual_skin_override || g[si].manual_skin_item != 0 {
                g[si].manual_skin_override = false;
                g[si].manual_skin_item = 0;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if changed {
        save_mix_state_to_disk();
    }
}

/// Returns the auto-matched `SLOT_SKINTONE` `(item, variant)` extracted for the active swapped
/// `Character Face`, or `None` if Stock or not yet resolved.
#[inline]
pub fn active_face_skin_tone_piece(slot: CharacterSlot) -> Option<(u32, u32)> {
    let si = slot_idx(slot);
    if ACTIVE_FACE_MIX_KEYS[si].load(Ordering::Acquire) == 0 {
        return None;
    }
    let item = ACTIVE_FACE_SKINTONE[si].load(Ordering::Acquire);
    if item == 0 {
        return None;
    }
    let var = ACTIVE_FACE_SKINTONE_VAR[si].load(Ordering::Acquire);
    Some((item, if var != 0 { var } else { BASE_VARIANT }))
}

/// Returns the auto-matched `BodySkinShade` for the active swapped `Character Face`, or
/// `BodySkinShade::MatchEthnicity` (no body albedo override) when Stock, manually overridden,
/// or wearing the exact same character's own `Character Body` (`face_key == body_key`).
#[inline]
pub fn auto_body_skin_shade(slot: CharacterSlot) -> BodySkinShade {
    let si = slot_idx(slot);
    let fk = ACTIVE_FACE_MIX_KEYS[si].load(Ordering::Acquire);
    if fk == 0 || MANUAL_SKIN_OVERRIDE[si].load(Ordering::Acquire) {
        return BodySkinShade::MatchEthnicity;
    }
    let bk = ACTIVE_BODY_MIX_KEYS[si].load(Ordering::Acquire);
    if bk == fk {
        // Same character's own `SLOT_BODYUPPERS`/`SLOT_BODYLOWERS` is already worn and natively
        // matches their head albedo.
        return BodySkinShade::MatchEthnicity;
    }
    BodySkinShade::from_u8(ACTIVE_FACE_BODY_SHADE[si].load(Ordering::Acquire))
}

/// Maps a live `CSkinTone` chromophore `[melanin, melanin_blend, hemoglobin]` to the
/// pixel-verified neck-matched retail `BodySkinShade` tier (calibrated directly against
/// `HeadEthnicity::default_skin_tone_item()` / `default_body_skin_shade()`).
#[inline]
pub(crate) fn body_skin_shade_from_chromo(chromo: [f32; 3]) -> BodySkinShade {
    let mel = chromo[0];
    if mel < 0.045 {
        BodySkinShade::PorcelainFair
    } else if mel < 0.125 {
        BodySkinShade::Light
    } else if mel < 0.185 {
        BodySkinShade::WarmGolden
    } else if mel < 0.340 {
        BodySkinShade::OliveMedium
    } else if mel < 0.435 {
        BodySkinShade::RichBrown
    } else {
        BodySkinShade::DeepEbony
    }
}

/// Returns the swapped `Character Face`'s native `CSkinTone` hash (`0x0D6D_E047`), or `None`
/// when Stock or not yet resolved. Preserved even under `MANUAL_SKIN_OVERRIDE`.
#[inline]
pub fn active_face_native_skin_tone_hash(slot: CharacterSlot) -> Option<u32> {
    let si = slot_idx(slot);
    if ACTIVE_FACE_MIX_KEYS[si].load(Ordering::Acquire) == 0 {
        return None;
    }
    let h = ACTIVE_FACE_TONE_HASH[si].load(Ordering::Acquire);
    (h != 0).then_some(h)
}

/// Returns `true` when the active swapped `Character Face`'s body currently shares the exact same
/// base skin albedo as the swapped head (either because the exact extracted `(up_alb, lo_alb)`
/// body albedos are applied onto the protagonist's stock body, OR because the player is wearing
/// that exact same character's own `Character Body`), so GPU Mode 4 skin-tone shifting should
/// shift **Zone 0 (Head), Zone 1 (Upper), AND Zone 2 (Lower)** identically with `0.000` neck seam.
#[inline]
pub fn active_face_has_matched_body_base(slot: CharacterSlot) -> bool {
    let si = slot_idx(slot);
    let fk = ACTIVE_FACE_MIX_KEYS[si].load(Ordering::Acquire);
    if fk == 0 {
        return false;
    }
    let bk = ACTIVE_BODY_MIX_KEYS[si].load(Ordering::Acquire);
    if bk == fk {
        return true;
    }
    bk == 0
        && ACTIVE_FACE_UPPER_ALB[si].load(Ordering::Acquire) != 0
        && ACTIVE_FACE_LOWER_ALB[si].load(Ordering::Acquire) != 0
}

/// Returns the exact `(upper_albedo, lower_albedo, male_genitals_albedo)` `u64` texture hashes
/// extracted from the active swapped `Character Face`'s own `ItemDef`s, or `(0, 0, 0)` when Stock
/// or wearing the exact same character's own `Character Body`.
///
/// When `MANUAL_SKIN_OVERRIDE` is active AND both `upper_albedo` and `lower_albedo` were
/// extracted cleanly (`bk == 0`), we **preserve** them so Head, Upper, and Lower all start from
/// the exact same source character skin base and shift together via GPU Mode 4 `skinalbedolut`
/// with a mathematically `0.000` neck seam across all 133 retail skin tones.
#[inline]
pub fn auto_face_body_albedos(slot: CharacterSlot) -> (u64, u64, u64) {
    let si = slot_idx(slot);
    let fk = ACTIVE_FACE_MIX_KEYS[si].load(Ordering::Acquire);
    if fk == 0 {
        return (0, 0, 0);
    }
    let bk = ACTIVE_BODY_MIX_KEYS[si].load(Ordering::Acquire);
    if bk == fk {
        return (0, 0, 0);
    }
    let up = ACTIVE_FACE_UPPER_ALB[si].load(Ordering::Acquire);
    let lo = ACTIVE_FACE_LOWER_ALB[si].load(Ordering::Acquire);
    let mg = ACTIVE_FACE_MALE_GEN_ALB[si].load(Ordering::Acquire);
    if MANUAL_SKIN_OVERRIDE[si].load(Ordering::Acquire) {
        if bk == 0 && up != 0 && lo != 0 && ACTIVE_FACE_TONE_HASH[si].load(Ordering::Acquire) != 0 {
            return (up, lo, mg);
        }
        return (0, 0, 0);
    }
    (up, lo, mg)
}

fn clear_face_skin_match_atomics(slot: CharacterSlot) {
    let si = slot_idx(slot);
    ACTIVE_FACE_SKINTONE[si].store(0, Ordering::Release);
    ACTIVE_FACE_SKINTONE_VAR[si].store(0, Ordering::Release);
    ACTIVE_FACE_TONE_HASH[si].store(0, Ordering::Release);
    ACTIVE_FACE_BODY_SHADE[si].store(BodySkinShade::MatchEthnicity.to_u8(), Ordering::Release);
    ACTIVE_FACE_UPPER_ALB[si].store(0, Ordering::Release);
    ACTIVE_FACE_LOWER_ALB[si].store(0, Ordering::Release);
    ACTIVE_FACE_MALE_GEN_ALB[si].store(0, Ordering::Release);
    MANUAL_SKIN_OVERRIDE[si].store(false, Ordering::Release);
    MANUAL_SKIN_ITEM[si].store(0, Ordering::Release);
}

fn apply_face_skin_meta(slot: CharacterSlot, meta: Option<FaceSkinMeta>) {
    let Some(meta) = meta else {
        return;
    };
    let si = slot_idx(slot);
    let (up_alb, lo_alb, mg_alb) = meta.exact_albs;
    if is_face_mixed(slot) {
        if let Some((sk_it, sk_vr)) = meta.sk_opt {
            ACTIVE_FACE_SKINTONE[si].store(sk_it, Ordering::Release);
            ACTIVE_FACE_SKINTONE_VAR[si].store(sk_vr, Ordering::Release);
        } else {
            ACTIVE_FACE_SKINTONE[si].store(0, Ordering::Release);
            ACTIVE_FACE_SKINTONE_VAR[si].store(0, Ordering::Release);
        }
        ACTIVE_FACE_TONE_HASH[si].store(meta.src_tone_hash, Ordering::Release);
        ACTIVE_FACE_BODY_SHADE[si].store(meta.auto_shade.to_u8(), Ordering::Release);
        ACTIVE_FACE_UPPER_ALB[si].store(up_alb, Ordering::Release);
        ACTIVE_FACE_LOWER_ALB[si].store(lo_alb, Ordering::Release);
        ACTIVE_FACE_MALE_GEN_ALB[si].store(mg_alb, Ordering::Release);
        if !MANUAL_SKIN_OVERRIDE[si].load(Ordering::Acquire) {
            hair_makeup::sync_user_skin_tone_for_slot(slot, meta.sk_opt);
        }
    } else {
        ACTIVE_FACE_SKINTONE[si].store(0, Ordering::Release);
        ACTIVE_FACE_SKINTONE_VAR[si].store(0, Ordering::Release);
        ACTIVE_FACE_TONE_HASH[si].store(0, Ordering::Release);
        ACTIVE_FACE_BODY_SHADE[si].store(BodySkinShade::MatchEthnicity.to_u8(), Ordering::Release);
        ACTIVE_FACE_UPPER_ALB[si].store(0, Ordering::Release);
        ACTIVE_FACE_LOWER_ALB[si].store(0, Ordering::Release);
        ACTIVE_FACE_MALE_GEN_ALB[si].store(0, Ordering::Release);
        hair_makeup::sync_user_skin_tone_for_slot(slot, meta.sk_opt);
    }
}

/// Extracts the swapped character's exact own `(upper_albedo, lower_albedo, male_genitals_albedo)`
/// `u64` texture hashes directly from `parts.body_core` / `parts.body_nude` `ItemDef`s.
fn extract_exact_body_albedos(parts: &ExtractedCharParts) -> (u64, u64, u64) {
    let up = parts
        .body_core
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYUPPERS)
        .map(|&(it, vr, _)| hair_makeup::item_def_variant_albedo_pub(it, vr))
        .unwrap_or(0);
    let lo = parts
        .body_core
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYLOWERS)
        .map(|&(it, vr, _)| hair_makeup::item_def_variant_albedo_pub(it, vr))
        .unwrap_or(0);
    let mg = parts
        .body_nude
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_MALE_GENITALS)
        .map(|&(it, vr, _)| hair_makeup::item_def_variant_albedo_pub(it, vr))
        .unwrap_or(0);
    (up, lo, mg)
}

/// Resolves the best native `(SLOT_SKINTONE piece, native CSkinTone hash, BodySkinShade, source)`
/// for a swapped character:
/// 1. Character's exact `SLOT_SKINTONE` (`0x2B7F_9BC8`) piece from `look_0` -> live `CSkinTone`
///    chromophore -> neck-matched `BodySkinShade`.
/// 2. Fallback: `TAG_KEY_SKIN_TONE` (`0x0D6D_E047`) on `SLOT_HEADS` / `SLOT_BODYUPPERS` `ItemDef`.
/// 3. Fallback: `TAG_KEY_ETHNICITY` (`0x6BA0_D406`) on `SLOT_HEADS` / `SLOT_BODYUPPERS` `ItemDef`.
fn resolve_face_skin_match(
    parts: &ExtractedCharParts,
) -> (Option<(u32, u32)>, u32, BodySkinShade, &'static str) {
    if let Some((sk_it, sk_vr, _)) = parts.skin_tone {
        let tone_h = hair_makeup::item_def_skin_tone_hash_pub(sk_it).unwrap_or(0);
        let shade = (tone_h != 0)
            .then(|| crate::body_details::read_live_skin_chromo(tone_h))
            .flatten()
            .map(body_skin_shade_from_chromo)
            .unwrap_or(BodySkinShade::MatchEthnicity);
        return (Some((sk_it, sk_vr)), tone_h, shade, "look_0");
    }

    let head_item = parts
        .face_core
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_HEADS)
        .map(|&(it, _, _)| it);
    let body_item = parts
        .body_core
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYUPPERS)
        .map(|&(it, _, _)| it);

    for item in [head_item, body_item].into_iter().flatten() {
        if let Some(tone_h) = hair_makeup::item_def_skin_tone_hash_pub(item) {
            let shade = crate::body_details::read_live_skin_chromo(tone_h)
                .map(body_skin_shade_from_chromo)
                .unwrap_or(BodySkinShade::MatchEthnicity);
            let sk_opt = hair_makeup::find_skin_tone_item_for_tone_hash(tone_h);
            return (sk_opt, tone_h, shade, "item_tag_tone");
        }
    }

    for item in [head_item, body_item].into_iter().flatten() {
        if let Some(eth) = hair_makeup::item_def_ethnicity_pub(item) {
            let sk_it = eth.default_skin_tone_item();
            let sk_opt = (sk_it != 0 && wardrobe_naked::item_def_exists(sk_it))
                .then_some((sk_it, BASE_VARIANT));
            let tone_h = (sk_it != 0)
                .then(|| hair_makeup::item_def_skin_tone_hash_pub(sk_it))
                .flatten()
                .unwrap_or(0);
            let shade = eth
                .default_body_skin_shade()
                .unwrap_or(BodySkinShade::MatchEthnicity);
            return (sk_opt, tone_h, shade, "item_tag_eth");
        }
    }

    (None, 0, BodySkinShade::MatchEthnicity, "none")
}

#[inline]
pub fn has_pending_mix_apply(now_ms: u64) -> bool {
    let last = LAST_MIX_APPLY_MS.load(Ordering::Acquire);
    if last != 0 && now_ms.saturating_sub(last) < 600 {
        return true;
    }
    STATE
        .try_lock()
        .ok()
        .map(|st| !st.pending.is_empty())
        .unwrap_or(false)
}

fn mix_state_path() -> std::path::PathBuf {
    state::store_root().join("char_mix_state.json")
}

fn sync_active_body_mix_atomics(arr: &[PersistedCharMix; 4]) {
    for slot in CharacterSlot::ALL {
        let si = slot_idx(slot);
        ACTIVE_FACE_MIX_KEYS[si].store(arr[si].face_key, Ordering::Release);
        ACTIVE_BODY_MIX_KEYS[si].store(arr[si].body_key, Ordering::Release);
        let active_override = arr[si].face_key != 0 && arr[si].manual_skin_override;
        MANUAL_SKIN_OVERRIDE[si].store(active_override, Ordering::Release);
        MANUAL_SKIN_ITEM[si].store(
            if active_override { arr[si].manual_skin_item } else { 0 },
            Ordering::Release,
        );
    }
}

fn serialize_mix_state(arr: &[PersistedCharMix; 4]) -> String {
    let mut chars = serde_json::Map::new();
    for slot in CharacterSlot::ALL {
        let m = &arr[slot_idx(slot)];
        // A zero is an explicit Stock/Salon selection. Only missing keys in
        // older files inherit from the assigned face preset.
        let mut obj = serde_json::Map::new();
        for (key, value) in [
            ("face_key", m.face_key),
            ("hair_key", m.hair_key),
            ("body_key", m.body_key),
        ] {
            obj.insert(key.to_owned(), serde_json::Value::String(format!("{value:#018x}")));
        }
        if m.face_key != 0 && m.manual_skin_override {
            obj.insert(
                "manual_skin_override".to_owned(),
                serde_json::Value::Bool(true),
            );
            if m.manual_skin_item != 0 {
                obj.insert(
                    "manual_skin_item".to_owned(),
                    serde_json::Value::String(format!("{:#010x}", m.manual_skin_item)),
                );
            }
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

fn deserialize_mix_state(text: &str, mut out: [PersistedCharMix; 4]) -> [PersistedCharMix; 4] {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return out;
    };
    let Some(chars) = val.get("characters").and_then(|v| v.as_object()) else {
        return out;
    };
    for (k, v) in chars {
        let Some(slot) = slot_from_disk_key(k) else {
            continue;
        };
        let Some(obj) = v.as_object() else { continue };
        let dst = &mut out[slot_idx(slot)];
        if let Some(fk) = obj.get("face_key").and_then(|x| x.as_str()).and_then(parse_hex_u64) {
            dst.face_key = fk;
        }
        if let Some(hk) = obj.get("hair_key").and_then(|x| x.as_str()).and_then(parse_hex_u64) {
            dst.hair_key = hk;
        }
        if let Some(bk) = obj.get("body_key").and_then(|x| x.as_str()).and_then(parse_hex_u64) {
            dst.body_key = bk;
        }
        if dst.face_key != 0
            && obj
                .get("manual_skin_override")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
        {
            dst.manual_skin_override = true;
            if let Some(it) = obj
                .get("manual_skin_item")
                .and_then(|x| x.as_str())
                .and_then(parse_hex_u64)
            {
                dst.manual_skin_item = it as u32;
            }
        }
    }
    out
}

fn save_mix_state_to_disk() {
    let snap = PERSISTED.lock().ok().map(|g| g.clone());
    let Some(arr) = snap else { return };
    sync_active_body_mix_atomics(&arr);
    let json = serialize_mix_state(&arr);
    if json.is_empty() {
        return;
    }
    let path = mix_state_path();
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

pub fn init_persistent_char_mix() {
    let path = mix_state_path();
    let mut defaults: [PersistedCharMix; 4] = Default::default();
    for slot in CharacterSlot::ALL {
        let (face, hair, body) = state::assigned_face_char_mix(slot);
        let m = &mut defaults[slot_idx(slot)];
        m.face_key = face.as_deref().and_then(parse_hex_u64).unwrap_or_default();
        m.hair_key = hair.as_deref().and_then(parse_hex_u64).unwrap_or_default();
        m.body_key = body.as_deref().and_then(parse_hex_u64).unwrap_or_default();
    }
    let loaded = deserialize_mix_state(&std::fs::read_to_string(&path).unwrap_or_default(), defaults);
    sync_active_body_mix_atomics(&loaded);
    if let Ok(mut g) = PERSISTED.lock() {
        *g = loaded.clone();
    }
    let active: Vec<String> = CharacterSlot::ALL
        .iter()
        .filter_map(|&s| {
            let m = &loaded[slot_idx(s)];
            (!m.is_empty()).then(|| {
                format!(
                    "{}(face={:#x},hair={:#x},body={:#x})",
                    s.display_name(),
                    m.face_key,
                    m.hair_key,
                    m.body_key
                )
            })
        })
        .collect();
    if !active.is_empty() {
        tracing::info!("vi_body [char_mix]: loaded persisted mixes: {}", active.join(", "));
    }
}

pub fn persisted_mix(slot: CharacterSlot) -> PersistedCharMix {
    PERSISTED
        .lock()
        .ok()
        .map(|g| g[slot_idx(slot)].clone())
        .unwrap_or_default()
}

pub fn persisted_mix_hex_strings(slot: CharacterSlot) -> (Option<String>, Option<String>, Option<String>) {
    let m = persisted_mix(slot);
    (
        format_key64(m.face_key),
        format_key64(m.hair_key),
        format_key64(m.body_key),
    )
}

pub fn set_persisted_mix_keys(
    slot: CharacterSlot,
    face: Option<&str>,
    hair: Option<&str>,
    body: Option<&str>,
) {
    let fk = face.and_then(parse_hex_u64).unwrap_or(0);
    let hk = hair.and_then(parse_hex_u64).unwrap_or(0);
    let bk = body.and_then(parse_hex_u64).unwrap_or(0);
    if let Ok(mut g) = PERSISTED.lock() {
        let m = &mut g[slot_idx(slot)];
        m.set_key(MixChannel::Face, fk);
        m.set_key(MixChannel::Hair, hk);
        m.set_key(MixChannel::Body, bk);
    }
    save_mix_state_to_disk();
    if let Ok(mut st) = STATE.lock() {
        ensure_catalog_loaded_inner(&mut st);
        if st.active_slot == slot {
            sync_indices_to_persisted(&mut st, slot);
        }
    }
}

/// Clears `Character Hair` back to Stock/Custom when the user picks a Salon/Barber/NPC style
/// directly in `Hairstyle` so the two hair controls stay cleanly synchronized.
pub fn clear_character_hair_selection(slot: CharacterSlot) {
    let changed = PERSISTED
        .lock()
        .ok()
        .map(|mut g| {
            let m = &mut g[slot_idx(slot)];
            if m.hair_key != 0 {
                m.hair_key = 0;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if changed {
        save_mix_state_to_disk();
    }
    if let Ok(mut st) = STATE.try_lock() {
        if st.active_slot == slot {
            st.indices[ch_idx(MixChannel::Hair)] = 0;
            st.pending.retain(|p| p.channel != MixChannel::Hair);
        }
    }
}

/// Clears all per-session streaming state and extracted `ItemDef` caches on save reload.
/// The game unloads dynamic `packs.rpf` packs across save reloads, so cached item hashes MUST be
/// invalidated and freshly re-streamed before any piece is applied to the reloaded player ped.
pub fn on_save_reloaded() {
    if let Ok(mut cache) = PREVIEW_PLANS.lock() {
        cache.clear();
    }
    if let Ok(mut s) = STREAM_ATTEMPTS.lock() {
        s.clear();
    }
    if let Ok(mut q) = STREAM_QUEUE.lock() {
        q.clear();
    }
    STREAM_PENDING.store(false, Ordering::Release);
    LAST_MIX_APPLY_MS.store(0, Ordering::Release);
    for slot in CharacterSlot::ALL {
        clear_face_skin_match_atomics(slot);
    }
    if let Ok(g) = PERSISTED.lock() {
        sync_active_body_mix_atomics(&g);
    }
    if let Ok(mut st) = STATE.lock() {
        st.parts_cache.clear();
        st.incompatible_keys.clear();
        st.prefetch_inflight.clear();
        st.pending.clear();
    }
    tracing::info!("vi_body [char_mix]: cleared streaming & parts cache on save reload");
}

fn default_look_of(model_num: u32, look_idx: u32) -> Option<([u8; 16], u32, u32)> {
    let b = base();
    if b == 0 {
        return None;
    }
    unsafe {
        if std::slice::from_raw_parts(
            (b + RVA_DEFAULT_LOOK) as *const u8,
            rva::ENTRY_DEFAULT_LOOK.len(),
        ) != rva::ENTRY_DEFAULT_LOOK
        {
            return None;
        }
        let default_look: extern "win64" fn(*mut u8, u32, u32) =
            std::mem::transmute(b + RVA_DEFAULT_LOOK);
        let mut out = [0u8; 16];
        default_look(out.as_mut_ptr(), model_num, look_idx);
        let id = u32::from_le_bytes([out[0], out[1], out[2], out[3]]);
        let under = u32::from_le_bytes([out[4], out[5], out[6], out[7]]);
        (id != 0).then_some((out, id, under))
    }
}

fn model_gender_and_wardrobe(record: usize) -> Option<(PedGender, u32)> {
    if !is_valid_ptr(record) {
        return None;
    }
    let species = unsafe { rd::<u32>(record + rva::MI_SPECIES_OFF) }.unwrap_or(1);
    if species != 0 && species != 0xF6A7_0676 {
        return Some((PedGender::NonHumanoid, 0));
    }
    let flags = unsafe { rd::<u8>(record + rva::MI_GENDER_FLAGS_OFF) }.unwrap_or(0);
    let gender = if (flags & 0x04) != 0 {
        PedGender::Male
    } else {
        PedGender::Female
    };
    let filed = unsafe { rd::<u32>(record + RECORD_WARDROBE_OFF) }.unwrap_or(0);
    Some((gender, filed))
}

fn ensure_catalog_loaded_inner(st: &mut MixState) {
    if st.catalog_loaded && (!st.female.is_empty() || !st.male.is_empty()) {
        return;
    }
    if base() == 0 {
        return;
    }
    // Wait until Lucia's model is present in the model map (proves `CModelInfo` table is ready).
    if rva::lookup_model(rva::LUCIA_MODEL_KEY).is_none()
        && rva::lookup_model(rva::JASON_MODEL_KEY).is_none()
    {
        return;
    }

    let mut fem = Vec::with_capacity(200);
    let mut mal = Vec::with_capacity(260);
    fem.push(CharOption {
        key64: 0,
        model_num: 0,
        filed_hash: 0,
        label: "Stock (Default)".to_owned(),
    });
    mal.push(CharOption {
        key64: 0,
        model_num: 0,
        filed_hash: 0,
        label: "Stock (Default)".to_owned(),
    });

    // Include Lucia in Female list (useful when playing as Mandy/Vicky via Character Swap)
    // and Jason in Male list.
    let mut seen_keys: HashSet<u64> = HashSet::new();
    if let Some((num, rec)) = rva::lookup_model(rva::LUCIA_MODEL_KEY) {
        if let Some((PedGender::Female, filed)) = model_gender_and_wardrobe(rec) {
            if filed != 0 && default_look_of(num, 0).is_some() {
                seen_keys.insert(rva::LUCIA_MODEL_KEY);
                fem.push(CharOption {
                    key64: rva::LUCIA_MODEL_KEY,
                    model_num: num,
                    filed_hash: filed,
                    label: "Lucia".to_owned(),
                });
            }
        }
    }
    if let Some((num, rec)) = rva::lookup_model(rva::JASON_MODEL_KEY) {
        if let Some((PedGender::Male, filed)) = model_gender_and_wardrobe(rec) {
            if filed != 0 && default_look_of(num, 0).is_some() {
                seen_keys.insert(rva::JASON_MODEL_KEY);
                mal.push(CharOption {
                    key64: rva::JASON_MODEL_KEY,
                    model_num: num,
                    filed_hash: filed,
                    label: "Jason".to_owned(),
                });
            }
        }
    }

    let mut skipped_missing = 0usize;
    let mut skipped_nonhuman = 0usize;
    let mut skipped_nolook = 0usize;
    for entry in CHAR_CATALOG {
        if !seen_keys.insert(entry.key64) {
            continue;
        }
        let Some((num, rec)) = rva::lookup_model(entry.key64) else {
            skipped_missing += 1;
            continue;
        };
        let Some((gender, filed)) = model_gender_and_wardrobe(rec) else {
            skipped_nonhuman += 1;
            continue;
        };
        if matches!(gender, PedGender::NonHumanoid) {
            skipped_nonhuman += 1;
            continue;
        }
        let Some((_, _, under)) = default_look_of(num, 0) else {
            skipped_nolook += 1;
            continue;
        };
        if filed == 0 || under != filed {
            skipped_nolook += 1;
            continue;
        }
        let opt = CharOption {
            key64: entry.key64,
            model_num: num,
            filed_hash: filed,
            label: entry.label.to_owned(),
        };
        if gender.is_male() {
            mal.push(opt);
        } else {
            fem.push(opt);
        }
    }

    tracing::info!(
        "vi_body [char_mix]: live model catalog ready: {} female, {} male (skipped: missing={skipped_missing}, nonhuman={skipped_nonhuman}, nolook={skipped_nolook})",
        fem.len().saturating_sub(1),
        mal.len().saturating_sub(1),
    );
    st.female = fem;
    st.male = mal;
    st.catalog_loaded = true;
}

/// Queues non-blocking streaming of a SINGLE look (`look_idx`, usually `0`) for `src_key` on the
/// main-thread streaming-safe window (`RVA_EVERY_FRAME_STREAM`).
/// Rate-limited by `STREAM_RETRY_COOLDOWN_MS` so rapid scrolling never floods `CStreaming` and
/// early post-reload requests automatically retry if the pack hadn't loaded yet.
fn queue_stream_look(
    target_model_num: u32,
    src_key: u64,
    src_model_num: u32,
    filed: u32,
    look_idx: u32,
    now_ms: u64,
) -> bool {
    if src_key == 0 || target_model_num == 0 || src_model_num == 0 {
        return false;
    }
    let Some((look_bytes, id, under)) = default_look_of(src_model_num, look_idx) else {
        return false;
    };
    if filed != 0 && under != filed {
        return false;
    }
    if look_idx > 0 {
        if let Some((_, id0, _)) = default_look_of(src_model_num, 0) {
            if id == id0 {
                return false;
            }
        }
    }
    let dedup_key = (target_model_num, src_key, look_idx);
    let allow = STREAM_ATTEMPTS
        .lock()
        .map(|mut map| {
            if let Some(&(last_ms, attempts)) = map.get(&dedup_key) {
                if attempts >= STREAM_MAX_ATTEMPTS
                    || now_ms.saturating_sub(last_ms) < STREAM_RETRY_COOLDOWN_MS
                {
                    return false;
                }
                map.insert(dedup_key, (now_ms, attempts + 1));
                true
            } else {
                map.insert(dedup_key, (now_ms, 1));
                true
            }
        })
        .unwrap_or(false);
    if !allow {
        return false;
    }
    if let Ok(mut q) = STREAM_QUEUE.lock() {
        q.push_back(StreamReq {
            target_model_num,
            src_model_num,
            src_key,
            look_idx,
            look_bytes,
        });
        STREAM_PENDING.store(true, Ordering::Release);
        true
    } else {
        false
    }
}

/// Re-request the ped's own wardrobe pack when worn items have lost their
/// definitions. Only stream assets here. OBody restores the saved pieces,
/// never the model's default outfit.
pub(crate) fn queue_own_wardrobe(ped: usize, now_ms: u64) {
    let Some(key) = rva::ped_model_key64(ped) else { return };
    let Some((model, record)) = rva::lookup_model(key) else { return };
    let Some((_, filed)) = model_gender_and_wardrobe(record) else { return };
    queue_stream_look(model, key, model, filed, 0, now_ms);
}

/// Evicts any cached stream-attempt throttle for `src_key` so an evicted pack can be freshly
/// re-requested immediately.
fn clear_stream_attempts_for_key(src_key: u64) {
    if let Ok(mut map) = STREAM_ATTEMPTS.lock() {
        map.retain(|&(_, k, _), _| k != src_key);
    }
}

/// Invoked from BOTH `wardrobe_naked::hook_every_frame_stream` (`0x140C4CE10`) AND
/// `obody_target::hook_propagate_frame` (`0x140F51CB0`, 60 FPS on verified main-game-thread TID).
/// Drains queued async character pack requests via `RVA_REQUEST_LOOK_ASYNC` within 1 frame (16ms).
pub fn on_every_frame_stream() {
    if !STREAM_PENDING.load(Ordering::Acquire) {
        return;
    }
    let entered = IN_STREAM_PUMP.with(|c| {
        if c.get() {
            false
        } else {
            c.set(true);
            true
        }
    });
    if !entered {
        return;
    }
    on_every_frame_stream_inner();
    IN_STREAM_PUMP.with(|c| c.set(false));
}

fn on_every_frame_stream_inner() {
    let b = base();
    if b == 0 {
        return;
    }
    unsafe {
        if std::slice::from_raw_parts(
            (b + RVA_REQUEST_LOOK_ASYNC) as *const u8,
            ENTRY_REQUEST_LOOK_ASYNC.len(),
        ) != ENTRY_REQUEST_LOOK_ASYNC
        {
            STREAM_PENDING.store(false, Ordering::Release);
            tracing::warn!("vi_body [char_mix]: REQUEST_LOOK_ASYNC prologue mismatch");
            return;
        }
    }
    let mut batch = Vec::new();
    if let Ok(mut q) = STREAM_QUEUE.lock() {
        while let Some(req) = q.pop_front() {
            batch.push(req);
            if batch.len() >= 8 {
                break;
            }
        }
        if q.is_empty() {
            STREAM_PENDING.store(false, Ordering::Release);
        }
    }
    if batch.is_empty() {
        return;
    }

    type RequestLookAsync = unsafe extern "win64" fn(
        *mut u8,
        *const u32,
        *const u8,
        *const u32,
        u8,
        u8,
        u8,
        *const [u8; 16],
    );
    let req_fn: RequestLookAsync = unsafe { std::mem::transmute(b + RVA_REQUEST_LOOK_ASYNC) };

    let issue_one = |model_num: u32, look_bytes: &[u8; 16]| {
        if model_num == 0 || u32::from_le_bytes([look_bytes[0], look_bytes[1], look_bytes[2], look_bytes[3]]) == 0 {
            return;
        }
        // Engine retains pointers to the `strModelRequest` record while streaming; deduplicated
        // per `(target_model_num, src_key, look_idx)` so memory footprint stays tiny (<16 KB).
        let out: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
        out[4..8].copy_from_slice(&model_num.to_le_bytes());
        out[8..20].copy_from_slice(&look_bytes[..12]);
        out[0x12] = 1;
        out[0x15] = 1;
        let zero: u32 = 0;
        let zeros16 = AlignedZero16([0u8; 16]);
        unsafe {
            req_fn(
                out.as_mut_ptr(),
                &model_num,
                out.as_ptr().add(8),
                &zero,
                1,
                1,
                1,
                &zeros16.0,
            );
        }
    };

    for r in batch {
        issue_one(r.target_model_num, &r.look_bytes);
        if r.src_model_num != r.target_model_num {
            issue_one(r.src_model_num, &r.look_bytes);
        }
        tracing::info!(
            "vi_body [char_mix]: requested async stream key={:#018x} look={} onto target_model={} & src_model={}",
            r.src_key,
            r.look_idx,
            r.target_model_num,
            r.src_model_num
        );
    }
}

/// Reads the `(item, variant)` pieces of a look using the game's own composer state under
/// `RVA_CLOTH_LOCK` (exact verified sequence from `swap/wears.rs:922-967`).
/// Returns `None` or empty `Vec` while the look's `.rpf` pack has not finished streaming.
fn read_look_pieces(look_bytes: &[u8; 16]) -> Option<Vec<(u32, u32)>> {
    let b = base();
    if b == 0 {
        return None;
    }
    let id = u32::from_le_bytes([look_bytes[0], look_bytes[1], look_bytes[2], look_bytes[3]]);
    if id == 0 {
        return None;
    }
    type Alloc = unsafe extern "win64" fn(*mut u32, *mut u8, u8);
    type OnState = unsafe extern "win64" fn(u32);
    type AddLook = unsafe extern "win64" fn(u32, *const u8, u8, u32) -> u8;
    type Get = unsafe extern "win64" fn(u32) -> usize;
    type Lock = unsafe extern "win64" fn(usize);

    unsafe {
        let alloc: Alloc = std::mem::transmute(b + RVA_REQ_ALLOC);
        let release: OnState = std::mem::transmute(b + RVA_REQ_RELEASE);
        let clear: OnState = std::mem::transmute(b + RVA_REQ_CLEAR);
        let add_look: AddLook = std::mem::transmute(b + RVA_REQ_ADD_LOOK);
        let get: Get = std::mem::transmute(b + RVA_REQ_GET);
        let lock: Lock = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: Lock = std::mem::transmute(b + rva::RVA_UNLOCK);

        let cloth_lock = b + RVA_CLOTH_LOCK;
        let (mut state_id, mut reused) = (0u32, 0u8);
        let mut out: Option<Vec<(u32, u32)>> = None;

        lock(cloth_lock);
        alloc(&mut state_id, &mut reused, 1);
        if state_id != 0 && state_id != u32::MAX {
            clear(state_id);
            let _ = add_look(state_id, look_bytes.as_ptr(), 0, 0);
            let entry = get(state_id);
            if is_valid_ptr(entry) {
                let count = rd::<u32>(entry + 0x4C).unwrap_or(0);
                let pairs_ptr = rd::<usize>(entry + 0x50).unwrap_or(0);
                if count > 0 && count <= 128 && is_valid_ptr(pairs_ptr) {
                    let mut v = Vec::with_capacity(count as usize);
                    for i in 0..(count as usize) {
                        if let (Some(it), Some(vr)) = (
                            rd::<u32>(pairs_ptr + i * 8),
                            rd::<u32>(pairs_ptr + i * 8 + 4),
                        ) {
                            if it != 0 {
                                v.push((it, vr));
                            }
                        }
                    }
                    if !v.is_empty() {
                        out = Some(v);
                    }
                }
            }
            clear(state_id);
            release(state_id);
        }
        unlock(cloth_lock);
        out
    }
}

/// Extracts and classifies a character's Face, Hair, and Body pieces from `look_0` (plus `look_1`
/// on demand when `want_hair_fallback` is true and `look_0` lacked `SLOT_HAIR`).
/// Enforces:
/// 1. Half-streamed guard: returns `StillStreaming` if `look_0` hasn't finished populating
///    `SLOT_HEADS` + `SLOT_EYES` (never caches a head missing its eyes!).
/// 2. Strict skeleton rig gate (`TAG_KEY_RIG = 0x3A57_A0FC`): rejects `mb1`/`fb1`/`mo1`/`fo1`/
///    kid/infant rigs (`IncompatibleRig`) so incompatible heads/bodies can never distort the player.
fn extract_parts_from_model(
    model_num: u32,
    filed: u32,
    expect_male: bool,
    want_hair_fallback: bool,
) -> ExtractOutcome {
    let Some((look0_bytes, id0, under0)) = default_look_of(model_num, 0) else {
        return ExtractOutcome::StillStreaming;
    };
    if filed != 0 && under0 != filed {
        return ExtractOutcome::StillStreaming;
    }
    let Some(raw0) = read_look_pieces(&look0_bytes) else {
        return ExtractOutcome::StillStreaming;
    };
    if raw0.is_empty() {
        return ExtractOutcome::StillStreaming;
    }

    let mut parts = ExtractedCharParts::default();
    let mut missing_defs = 0usize;

    fn ingest_look_pieces(
        parts: &mut ExtractedCharParts,
        raw: &[(u32, u32)],
        hair_only: bool,
    ) -> usize {
        let mut missing = 0usize;
        for &(item, raw_var) in raw {
            let Some(sl) = hair_makeup::item_def_slot_pub(item) else {
                missing += 1;
                continue;
            };
            let Some(var) = hair_makeup::resolve_valid_variant_pub(item, raw_var) else {
                missing += 1;
                continue;
            };
            let push_unique = |dst: &mut Vec<(u32, u32, u32)>, triple: (u32, u32, u32)| {
                if !dst.iter().any(|&(_, _, s)| s == triple.2) {
                    dst.push(triple);
                }
            };
            if hair_only {
                match sl {
                    SLOT_HAIR | SLOT_HAIRACCESSORIES => {
                        push_unique(&mut parts.hair_core, (item, var, sl));
                    }
                    SLOT_HAIRCOLOR => {
                        if parts.hair_color.is_none() {
                            parts.hair_color = Some((item, var, sl));
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match sl {
                SLOT_HEADS | SLOT_EYES | SLOT_TEETH | SLOT_EYECAP | SLOT_EYECAPS => {
                    push_unique(&mut parts.face_core, (item, var, sl));
                }
                SLOT_BROWS | SLOT_LASHES => {
                    push_unique(&mut parts.face_brows_lashes, (item, var, sl));
                }
                SLOT_HAIR | SLOT_HAIRACCESSORIES => {
                    push_unique(&mut parts.hair_core, (item, var, sl));
                }
                SLOT_HAIRCOLOR => {
                    if parts.hair_color.is_none() {
                        parts.hair_color = Some((item, var, sl));
                    }
                }
                SLOT_BODYUPPERS | SLOT_BODYLOWERS => {
                    push_unique(&mut parts.body_core, (item, var, sl));
                }
                SLOT_BODYNIPPLES
                | SLOT_AREOLAS
                | SLOT_FEMALE_GENITALS
                | SLOT_MALE_GENITALS => {
                    push_unique(&mut parts.body_nude, (item, var, sl));
                }
                SLOT_SKINTONE => {
                    if parts.skin_tone.is_none() {
                        parts.skin_tone = Some((item, var, sl));
                    }
                }
                _ => {}
            }
        }
        missing
    }

    missing_defs += ingest_look_pieces(&mut parts, &raw0, false);

    // If `look_0` is still streaming in and we don't even have a complete Head + Eyes pair yet,
    // wait cleanly instead of caching a half-streamed character!
    if missing_defs > 0 && !parts.has_channel(MixChannel::Face) {
        return ExtractOutcome::StillStreaming;
    }

    // Strict rig compatibility check (`TAG_KEY_RIG = 0x3A57_A0FC`) on `SLOT_HEADS`:
    // Female slots (`Lucia`/`Mandy`/`Vicky`) REQUIRE `fr1` (`TAG_RIG_FEMALE`);
    // Male slots (`Jason`) REQUIRE `mr1` (`TAG_RIG_MALE`).
    // Any `mb1`/`fb1`/`mo1`/`fo1`/`mk1`/`mi1` head is rejected cleanly before ever touching a ped!
    if let Some(&(head_item, _, _)) = parts.face_core.iter().find(|&&(_, _, sl)| sl == SLOT_HEADS) {
        let (found_rig, has_f, has_m) = hair_makeup::item_def_rig_strict_pub(head_item);
        let ok = if !found_rig {
            true
        } else if expect_male {
            has_m
        } else {
            has_f
        };
        if !ok {
            tracing::info!(
                "vi_body [char_mix]: rejecting incompatible head rig item={head_item:#010x} (expect_male={expect_male}, has_f={has_f}, has_m={has_m})"
            );
            return ExtractOutcome::IncompatibleRig;
        }
    }

    // Also rig-check `SLOT_BODYUPPERS` so non-`fr1`/non-`mr1` bodies are never mixed onto leads.
    if let Some(&(body_item, _, _)) = parts
        .body_core
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYUPPERS)
    {
        let (found_rig, has_f, has_m) = hair_makeup::item_def_rig_strict_pub(body_item);
        let ok = if !found_rig {
            true
        } else if expect_male {
            has_m
        } else {
            has_f
        };
        if !ok {
            parts.body_core.clear();
            parts.body_nude.clear();
        }
    }

    // On-demand `look_1` fallback ONLY when user is specifically browsing `Character Hair` and
    // `look_0` had no hair piece (e.g. helmeted/hatted look 0).
    if want_hair_fallback && !parts.has_channel(MixChannel::Hair) {
        if let Some((look1_bytes, id1, under1)) = default_look_of(model_num, 1) {
            if (filed == 0 || under1 == filed) && id1 != id0 {
                let Some(raw1) = read_look_pieces(&look1_bytes) else {
                    // `look_1` was just queued for streaming — wait cleanly before concluding no hair.
                    return ExtractOutcome::StillStreaming;
                };
                if !raw1.is_empty() {
                    let _ = ingest_look_pieces(&mut parts, &raw1, true);
                }
            }
        }
        parts.checked_look1 = true;
    }

    parts.complete = missing_defs == 0;
    ExtractOutcome::Ready(parts)
}

fn find_option_by_key(roster: &[CharOption], key: u64) -> Option<(usize, &CharOption)> {
    roster.iter().enumerate().find(|(_, o)| o.key64 == key)
}

fn sync_indices_to_persisted(st: &mut MixState, slot: CharacterSlot) {
    let m = persisted_mix(slot);
    let roster: &[CharOption] = if slot.is_male() { &st.male } else { &st.female };
    for ch in MixChannel::ALL {
        let key = m.key_for(ch);
        let idx = if key == 0 {
            0
        } else {
            find_option_by_key(roster, key).map(|(i, _)| i).unwrap_or(0)
        };
        st.indices[ch_idx(ch)] = idx;
    }
}

/// Called when entering Safehouse / Car Wardrobe Body Studio.
pub fn begin_session(slot: CharacterSlot, _target_ped: usize) {
    let cur_mix = persisted_mix(slot);
    if let Ok(mut st) = STATE.lock() {
        ensure_catalog_loaded_inner(&mut st);
        st.active_slot = slot;
        st.initial_mix = cur_mix;
        st.pending.clear();
        sync_indices_to_persisted(&mut st, slot);
    }
}

/// Restores the initial mix if the player exits Body Studio without committing changes.
#[allow(dead_code)]
pub fn discard_session(slot: CharacterSlot) {
    let init = STATE
        .lock()
        .ok()
        .map(|mut st| {
            st.pending.clear();
            st.initial_mix.clone()
        })
        .unwrap_or_default();
    if let Ok(mut g) = PERSISTED.lock() {
        g[slot_idx(slot)] = init;
    }
    save_mix_state_to_disk();
}

/// Queues live preview applies for all 3 channels when loading a Face Preset inside Body Studio.
pub fn queue_apply_preset_mix(
    slot: CharacterSlot,
    face: Option<&str>,
    hair: Option<&str>,
    body: Option<&str>,
    now_ms: u64,
) {
    let prev = persisted_mix(slot);
    set_persisted_mix_keys(slot, face, hair, body);
    let m = persisted_mix(slot);
    if prev == m {
        return;
    }
    if let Ok(mut st) = STATE.lock() {
        ensure_catalog_loaded_inner(&mut st);
        st.active_slot = slot;
        sync_indices_to_persisted(&mut st, slot);
        for ch in MixChannel::ALL {
            let key = m.key_for(ch);
            if prev.key_for(ch) == key {
                continue;
            }
            if ch == MixChannel::Face {
                clear_face_skin_match_atomics(slot);
                hair_makeup::clear_live_skin_tone_override(slot);
            }
            if key == 0 {
                PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_or(ch_bit(ch), Ordering::AcqRel);
            } else {
                PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_and(!ch_bit(ch), Ordering::AcqRel);
                if let Some((_, opt)) = find_option_by_key(st.roster(slot.is_male()), key) {
                    if let Some(target_num) = target_lead_model_num(slot) {
                        queue_stream_look(target_num, opt.key64, opt.model_num, opt.filed_hash, 0, now_ms);
                    }
                }
            }
            st.pending.retain(|p| p.channel != ch);
            st.pending.push_back(PendingMixApply {
                slot,
                channel: ch,
                target_key: key,
                run_after_ms: now_ms.saturating_add(80),
                retries: 0,
            });
        }
    }
    LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);
}

/// Returns `(current_label, idx_1_based, total_count)` for a Body Studio row.
pub fn current_option_display(slot: CharacterSlot, ch: MixChannel) -> (String, usize, usize) {
    let Ok(mut st) = STATE.lock() else {
        return ("Stock (Default)".to_owned(), 1, 1);
    };
    ensure_catalog_loaded_inner(&mut st);
    if st.active_slot != slot {
        st.active_slot = slot;
        sync_indices_to_persisted(&mut st, slot);
    }
    let roster = st.roster(slot.is_male());
    if roster.is_empty() {
        return ("Loading...".to_owned(), 1, 1);
    }
    let idx = st.indices[ch_idx(ch)].min(roster.len() - 1);
    let key = roster[idx].key64;
    let mut lbl = roster[idx].label.clone();
    if idx == 0 && ch == MixChannel::Hair {
        lbl = "Custom / Salon".to_owned();
    } else if idx == 0 {
        lbl = format!("Stock ({})", slot.display_name());
    }
    if key != 0 && st.incompatible_keys.contains(&key) {
        lbl.push_str(" (Incompatible)");
    } else if st
        .pending
        .iter()
        .any(|p| p.channel == ch && p.target_key == key && p.target_key != 0)
    {
        lbl.push_str(" ...");
    }
    (lbl, idx + 1, roster.len())
}

// Locate the first valid choice in the requested direction, then wrap
// within the eligible set, including when the current choice became invalid.
fn scroll_index(roster: &[CharOption], blocked: &HashSet<u64>, own: u64, cur: usize, delta: i32) -> Option<usize> {
    let len = roster.len();
    let mut choices = Vec::new();
    for step in 1..=len {
        let offset = if delta < 0 { len - step } else { step };
        let index = (cur.min(len - 1) + offset) % len;
        let key = roster[index].key64;
        if key == 0 || (key != own && !blocked.contains(&key)) {
            choices.push(index);
        }
    }
    if choices.is_empty() { return None; }
    Some(choices[(delta.unsigned_abs().max(1) as usize - 1) % choices.len()])
}

// Preview jobs run only on the Body Studio tab. The selected keys and
// pending stock restores belong to player persistence and must survive exit.
pub fn end_session(slot: CharacterSlot) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.pending.retain(|job| job.slot != slot);
}

/// Steps `ch` forward or backward (`delta = ±1` or `±10` fast-jump) in Body Studio and schedules
/// a snappy debounced live apply (`25ms` when cached/prefetched, `90ms` when cold).
pub fn step(slot: CharacterSlot, ch: MixChannel, delta: i32, now_ms: u64) -> String {
    let Ok(mut st) = STATE.lock() else {
        return "Stock".to_owned();
    };
    ensure_catalog_loaded_inner(&mut st);
    if st.active_slot != slot {
        st.active_slot = slot;
        sync_indices_to_persisted(&mut st, slot);
    }
    let len = st.roster(slot.is_male()).len();
    if len == 0 {
        return "Loading...".to_owned();
    }
    let own_key = stock_model_key_for_slot(slot);
    st.last_scroll_dir = if delta < 0 { -1 } else { 1 };
    let Some(next) = scroll_index(
        st.roster(slot.is_male()), &st.incompatible_keys, own_key, st.indices[ch_idx(ch)], delta,
    ) else { return "Loading...".to_owned() };
    st.indices[ch_idx(ch)] = next;
    let opt = st.roster(slot.is_male())[next].clone();

    let prev_key = persisted_mix(slot).key_for(ch);
    if let Ok(mut g) = PERSISTED.lock() {
        g[slot_idx(slot)].set_key(ch, opt.key64);
    }
    if ch == MixChannel::Face {
        clear_face_skin_match_atomics(slot);
        hair_makeup::clear_live_skin_tone_override(slot);
    }
    save_mix_state_to_disk();
    if opt.key64 == 0 && prev_key != 0 {
        PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_or(ch_bit(ch), Ordering::AcqRel);
        if ch == MixChannel::Hair {
            hair_makeup::record_external_hair_piece(slot, 0, 0);
        }
    } else if opt.key64 != 0 {
        PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_and(!ch_bit(ch), Ordering::AcqRel);
    }

    let cached = opt.key64 == 0 || st.parts_cache.contains_key(&opt.key64);
    st.pending.retain(|p| p.channel != ch);
    st.pending.push_back(PendingMixApply {
        slot,
        channel: ch,
        target_key: opt.key64,
        // Near-instant (1-2 frames) when prefetched/cached; snappy 90ms settle when scrubbing
        // past uncached characters so rapid scrolling never wastes streaming handles.
        run_after_ms: now_ms.saturating_add(if cached { 25 } else { 90 }),
        retries: 0,
    });
    LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);

    if next == 0 && ch == MixChannel::Hair {
        "Custom / Salon".to_owned()
    } else if next == 0 {
        format!("Stock ({})", slot.display_name())
    } else {
        opt.label
    }
}

/// Rolling look-ahead prefetcher called on the script thread while inside the `Body Studio` tab.
/// Gently streams & extracts the next `+1..=+8` characters in the user's scroll direction (plus
/// `-1..-2` behind) at max 3 in-flight so tapping Left/Right swaps faces in ~25–40ms (instant!).
/// Yields immediately whenever the user has an active pending swap so live selection always has
/// 100% streaming priority.
pub fn tick_prefetch(slot: CharacterSlot, focused_ch: Option<MixChannel>, now_ms: u64) {
    let ch = focused_ch.unwrap_or(MixChannel::Face);
    let (inflight_check, next_to_queue) = {
        let Ok(mut st) = STATE.try_lock() else {
            return;
        };
        ensure_catalog_loaded_inner(&mut st);
        if !st.pending.is_empty() {
            return;
        }
        if st.active_slot != slot {
            st.active_slot = slot;
            sync_indices_to_persisted(&mut st, slot);
        }
        // Snapshot up to 2 inflight jobs to harvest without holding `STATE` across composer lock.
        let mut harvest = Vec::new();
        for &(k, mnum, filed, qms) in st.prefetch_inflight.iter().take(2) {
            harvest.push((k, mnum, filed, qms));
        }

        // Queue at most 1 new uncached neighbor every 85ms (capped at 3 in-flight).
        let mut queue_cand = None;
        if st.prefetch_inflight.len() < 3 && now_ms.saturating_sub(st.last_prefetch_ms) >= 85 {
            let roster = st.roster(slot.is_male());
            let len = roster.len();
            if len > 1 {
                let cur = st.indices[ch_idx(ch)].min(len - 1) as i32;
                let dir = if st.last_scroll_dir < 0 { -1 } else { 1 };
                let own_key = stock_model_key_for_slot(slot);
                let offsets: [i32; 10] = [
                    dir,
                    dir * 2,
                    dir * 3,
                    dir * 4,
                    dir * 5,
                    dir * 6,
                    dir * 7,
                    dir * 8,
                    -dir,
                    -dir * 2,
                ];
                let mut chosen = None;
                for off in offsets {
                    let idx = (cur + off).rem_euclid(len as i32) as usize;
                    let opt = &roster[idx];
                    if opt.key64 == 0
                        || opt.key64 == own_key
                        || st.parts_cache.contains_key(&opt.key64)
                        || st.incompatible_keys.contains(&opt.key64)
                        || st.prefetch_inflight.iter().any(|&(k, _, _, _)| k == opt.key64)
                    {
                        continue;
                    }
                    chosen = Some((opt.key64, opt.model_num, opt.filed_hash));
                    break;
                }
                if let Some((k, mnum, fh)) = chosen {
                    st.last_prefetch_ms = now_ms;
                    st.prefetch_inflight.push_back((k, mnum, fh, now_ms));
                    queue_cand = Some((k, mnum, fh));
                }
            }
        }
        (harvest, queue_cand)
    };

    if let Some((key, src_num, filed)) = next_to_queue {
        if let Some(target_num) = target_lead_model_num(slot) {
            let _ = queue_stream_look(target_num, key, src_num, filed, 0, now_ms);
        }
    }

    if inflight_check.is_empty() {
        return;
    }
    let mut resolved = Vec::new();
    let mut dropped = Vec::new();
    let mut incompat = Vec::new();
    for (key, src_num, filed, qms) in inflight_check {
        match extract_parts_from_model(src_num, filed, slot.is_male(), false) {
            ExtractOutcome::Ready(parts) => {
                resolved.push((key, parts));
            }
            ExtractOutcome::IncompatibleRig => {
                incompat.push(key);
            }
            ExtractOutcome::StillStreaming => {
                if now_ms.saturating_sub(qms) >= 2500 {
                    dropped.push(key);
                }
            }
        }
    }
    if !resolved.is_empty() || !dropped.is_empty() || !incompat.is_empty() {
        if let Ok(mut st) = STATE.lock() {
            for (k, parts) in resolved {
                st.parts_cache.insert(k, parts);
                st.prefetch_inflight.retain(|&(ik, _, _, _)| ik != k);
            }
            for k in incompat {
                st.incompatible_keys.insert(k);
                st.parts_cache.remove(&k);
                st.prefetch_inflight.retain(|&(ik, _, _, _)| ik != k);
            }
            for k in dropped {
                st.prefetch_inflight.retain(|&(ik, _, _, _)| ik != k);
            }
        }
    }
}

/// Resets a single mix channel (`Face`, `Hair`, or `Body`) back to Stock (`index 0`).
pub fn reset_channel(slot: CharacterSlot, ch: MixChannel, now_ms: u64) {
    let prev_key = persisted_mix(slot).key_for(ch);
    if let Ok(mut g) = PERSISTED.lock() {
        g[slot_idx(slot)].set_key(ch, 0);
    }
    if ch == MixChannel::Face {
        clear_face_skin_match_atomics(slot);
        hair_makeup::clear_live_skin_tone_override(slot);
    }
    save_mix_state_to_disk();
    if prev_key != 0 {
        PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_or(ch_bit(ch), Ordering::AcqRel);
    }
    if ch == MixChannel::Hair {
        hair_makeup::record_external_hair_piece(slot, 0, 0);
    }
    if let Ok(mut st) = STATE.lock() {
        st.indices[ch_idx(ch)] = 0;
        st.pending.retain(|p| p.channel != ch);
        st.pending.push_back(PendingMixApply {
            slot,
            channel: ch,
            target_key: 0,
            run_after_ms: now_ms,
            retries: 0,
        });
    }
    if ch == MixChannel::Body {
        crate::body_details::set_custom_body_items(slot, 0, 0);
    }
    LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);
}

/// Resets ALL 3 mix channels (`Face`, `Hair`, `Body`) for `slot` back to Stock.
pub fn reset_all_channels(slot: CharacterSlot, now_ms: u64) {
    let prev = persisted_mix(slot);
    if let Ok(mut g) = PERSISTED.lock() {
        g[slot_idx(slot)] = PersistedCharMix::default();
    }
    clear_face_skin_match_atomics(slot);
    hair_makeup::clear_live_skin_tone_override(slot);
    save_mix_state_to_disk();
    crate::body_details::set_custom_body_items(slot, 0, 0);
    if prev.hair_key != 0 {
        hair_makeup::record_external_hair_piece(slot, 0, 0);
    }
    if let Ok(mut st) = STATE.lock() {
        st.indices = [0, 0, 0];
        st.pending.clear();
        for ch in MixChannel::ALL {
            if prev.key_for(ch) != 0 {
                PENDING_STOCK_RESTORE[slot_idx(slot)].fetch_or(ch_bit(ch), Ordering::AcqRel);
                st.pending.push_back(PendingMixApply {
                    slot,
                    channel: ch,
                    target_key: 0,
                    run_after_ms: now_ms,
                    retries: 0,
                });
            }
        }
    }
    LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);
}

fn target_lead_model_num(slot: CharacterSlot) -> Option<u32> {
    let key = if slot.is_male() {
        rva::JASON_MODEL_KEY
    } else {
        rva::LUCIA_MODEL_KEY
    };
    rva::lookup_model(key).map(|(n, _)| n)
}

fn stock_model_key_for_slot(slot: CharacterSlot) -> u64 {
    match slot {
        CharacterSlot::Lucia => rva::LUCIA_MODEL_KEY,
        CharacterSlot::Mandy => rva::MANDY_MODEL_KEY,
        CharacterSlot::Vicky => rva::VICKI_MODEL_KEY,
        CharacterSlot::Jason => rva::JASON_MODEL_KEY,
    }
}

fn stock_brows_lashes_for_slot(slot: CharacterSlot) -> (u32, u32) {
    if slot.is_male() {
        (ITEM_JASON_BROWS_STOCK, ITEM_JASON_LASHES_STOCK)
    } else {
        (ITEM_LUCIA_BROWS_STOCK, ITEM_LUCIA_LASHES_STOCK)
    }
}

/// Resolves the desired `(item, variant, slot)` pieces + `clear_slots` for `(slot, channel, target_key)`
/// from live engine memory (streaming `look_0` on demand if not yet resident).
///
/// **Hard Safety Guarantee (Zero Invisible Faces):**
/// Every single piece in the returned plan is verified LIVE against `wardrobe_naked::item_def_exists`
/// AND `hair_makeup::resolve_valid_variant_pub` immediately before returning. If ANY piece is
/// unloaded (e.g. after a save reload), the stale cache entry is evicted, streaming is re-queued,
/// and `Ok(None)` is returned WITHOUT touching the ped.
fn resolve_channel_pieces(
    slot: CharacterSlot,
    ch: MixChannel,
    target_key: u64,
    cur_worn: &[WornPiece],
    now_ms: u64,
) -> Result<Option<ResolvedChannelPlan>, &'static str> {
    let effective_key = if target_key == 0 {
        stock_model_key_for_slot(slot)
    } else {
        target_key
    };

    let (is_incompat, cached) = STATE
        .lock()
        .ok()
        .map(|st| {
            (
                st.incompatible_keys.contains(&effective_key),
                st.parts_cache.get(&effective_key).cloned(),
            )
        })
        .unwrap_or((false, None));
    if is_incompat {
        return Err("incompatible_rig");
    }

    let need_extract = match &cached {
        None => true,
        Some(p) => {
            if ch == MixChannel::Hair && !p.has_channel(MixChannel::Hair) && !p.checked_look1 {
                true
            } else {
                !p.complete && !p.has_channel(ch)
            }
        }
    };

    let parts = if !need_extract {
        cached.unwrap()
    } else {
        let Some((src_num, rec)) = rva::lookup_model(effective_key) else {
            return Err("model_not_in_map");
        };
        let filed = unsafe { rd::<u32>(rec + RECORD_WARDROBE_OFF) }.unwrap_or(0);
        let want_hair_fallback = ch == MixChannel::Hair
            && cached
                .as_ref()
                .is_some_and(|p| !p.has_channel(MixChannel::Hair) && !p.checked_look1);
        if let Some(target_num) = target_lead_model_num(slot) {
            queue_stream_look(target_num, effective_key, src_num, filed, 0, now_ms);
            if want_hair_fallback {
                queue_stream_look(target_num, effective_key, src_num, filed, 1, now_ms);
            }
        }
        match extract_parts_from_model(src_num, filed, slot.is_male(), want_hair_fallback) {
            ExtractOutcome::Ready(extracted) => {
                if let Ok(mut st) = STATE.lock() {
                    st.parts_cache.insert(effective_key, extracted.clone());
                }
                extracted
            }
            ExtractOutcome::StillStreaming => return Ok(None),
            ExtractOutcome::IncompatibleRig => {
                if let Ok(mut st) = STATE.lock() {
                    st.incompatible_keys.insert(effective_key);
                    st.parts_cache.remove(&effective_key);
                }
                return Err("incompatible_rig");
            }
        }
    };

    if !parts.has_channel(ch) {
        // For `Character Hair`, if `look_0` had no hair (e.g. hat/helmet) and we haven't checked
        // `look_1` yet, kick off `look_1` streaming and wait cleanly instead of giving up!
        if ch == MixChannel::Hair && !parts.checked_look1 {
            if let Some((src_num, rec)) = rva::lookup_model(effective_key) {
                let filed = unsafe { rd::<u32>(rec + RECORD_WARDROBE_OFF) }.unwrap_or(0);
                if let Some(target_num) = target_lead_model_num(slot) {
                    if queue_stream_look(target_num, effective_key, src_num, filed, 1, now_ms) {
                        return Ok(None);
                    }
                }
            }
        }
        if !parts.complete {
            return Ok(None);
        }
        return Err("channel_missing_in_character");
    }

    let mut out = Vec::new();
    let mut clear_slots = Vec::new();
    let mut face_skin_meta: Option<FaceSkinMeta> = None;
    match ch {
        MixChannel::Face => {
            let has_grills = cur_worn
                .iter()
                .any(|p| p.slot == SLOT_TEETH_GRILLS && p.item != 0);
            for &(it, vr, sl) in &parts.face_core {
                if sl == SLOT_TEETH && has_grills {
                    continue;
                }
                out.push((it, vr, sl));
            }
            // Always strip leftover custom per-NPC `SLOT_EYECAP` from the previous character if
            // this character doesn't provide its own.
            if !out.iter().any(|&(_, _, sl)| sl == SLOT_EYECAP) {
                clear_slots.push(SLOT_EYECAP);
            }
            // If this character doesn't provide `SLOT_EYECAPS`, restore generic stock eyecaps
            // (never leave a previous character's custom eyecaps glued over the new eyes!).
            if !out.iter().any(|&(_, _, sl)| sl == SLOT_EYECAPS) {
                let generic_eyecaps = if slot.is_male() {
                    ITEM_MR1_EYECAPS_STOCK
                } else {
                    ITEM_FR1_EYECAPS_STOCK
                };
                if wardrobe_naked::item_def_exists(generic_eyecaps) {
                    out.push((generic_eyecaps, BASE_VARIANT, SLOT_EYECAPS));
                } else {
                    clear_slots.push(SLOT_EYECAPS);
                }
            }
            // Include character's brows/lashes only if user has no explicit Body Studio override.
            // If the character omits custom brows/lashes, restore stock protagonist brows/lashes
            // so a previous NPC's sculpted lashes (e.g. Donnie/Halifax) never float off the eyelids.
            let has_custom_brows = hair_makeup::has_explicit_groom_slot(slot, SLOT_BROWS);
            let has_custom_lashes = hair_makeup::has_explicit_groom_slot(slot, SLOT_LASHES);
            let (stock_brows, stock_lashes) = stock_brows_lashes_for_slot(slot);
            for &(it, vr, sl) in &parts.face_brows_lashes {
                if sl == SLOT_BROWS && has_custom_brows {
                    continue;
                }
                if sl == SLOT_LASHES && has_custom_lashes {
                    continue;
                }
                out.push((it, vr, sl));
            }
            if !has_custom_brows
                && !out.iter().any(|&(_, _, sl)| sl == SLOT_BROWS)
                && wardrobe_naked::item_def_exists(stock_brows)
            {
                out.push((stock_brows, BASE_VARIANT, SLOT_BROWS));
            }
            if !has_custom_lashes
                && !out.iter().any(|&(_, _, sl)| sl == SLOT_LASHES)
                && wardrobe_naked::item_def_exists(stock_lashes)
            {
                out.push((stock_lashes, BASE_VARIANT, SLOT_LASHES));
            }
            // Automatic whole-body skin tone & body skin shade matching:
            // - For any non-stock `Character Face` (unless the user explicitly edited `Skin Tone`
            //   or `Body Skin Shade` *after* selecting this face), apply the source character's
            //   native `SLOT_SKINTONE` (`0x2B7F_9BC8`) + chromophore-matched `BodySkinShade` so
            //   face and body match seamlessly with zero neck seam.
            // - When restoring `Stock` (`target_key == 0`), clear the swapped face match and
            //   restore the protagonist's active `HeadEthnicity`/saved skin tone or stock tone
            //   (stripping `SLOT_SKINTONE` if stock has none, e.g. Lucia).
            if target_key != 0 {
                let (sk_opt, src_tone_hash, auto_shade, src) = resolve_face_skin_match(&parts);
                let exact_albs = extract_exact_body_albedos(&parts);
                if !has_manual_skin_override(slot) {
                    if let Some((sk_it, sk_vr)) = sk_opt {
                        out.push((sk_it, sk_vr, SLOT_SKINTONE));
                    } else {
                        // Character's own `look_0` wears NO `SLOT_SKINTONE` (e.g. baked skin tone):
                        // strip any leftover `SLOT_SKINTONE` from the previous character!
                        clear_slots.push(SLOT_SKINTONE);
                    }
                }
                face_skin_meta = Some(FaceSkinMeta {
                    sk_opt,
                    src_tone_hash,
                    exact_albs,
                    auto_shade,
                    src,
                });
            } else {
                let desired_stock = hair_makeup::desired_skin_tone_piece(
                    slot,
                    &crate::body_details::desired_details(slot),
                );
                if let Some((sk_it, sk_vr)) =
                    desired_stock.filter(|&(it, _)| wardrobe_naked::item_def_exists(it))
                {
                    out.push((sk_it, sk_vr, SLOT_SKINTONE));
                    face_skin_meta = Some(FaceSkinMeta {
                        sk_opt: Some((sk_it, sk_vr)),
                        src_tone_hash: 0,
                        exact_albs: (0, 0, 0),
                        auto_shade: BodySkinShade::MatchEthnicity,
                        src: "stock_desired",
                    });
                } else if let Some((sk_it, sk_vr, _)) = parts.skin_tone {
                    out.push((sk_it, sk_vr, SLOT_SKINTONE));
                    face_skin_meta = Some(FaceSkinMeta {
                        sk_opt: None,
                        src_tone_hash: 0,
                        exact_albs: (0, 0, 0),
                        auto_shade: BodySkinShade::MatchEthnicity,
                        src: "stock_look0",
                    });
                } else {
                    clear_slots.push(SLOT_SKINTONE);
                    face_skin_meta = Some(FaceSkinMeta {
                        sk_opt: None,
                        src_tone_hash: 0,
                        exact_albs: (0, 0, 0),
                        auto_shade: BodySkinShade::MatchEthnicity,
                        src: "stock_clear",
                    });
                }
            }
        }
        MixChannel::Hair => {
            out.extend_from_slice(&parts.hair_core);
            if !out.iter().any(|&(_, _, sl)| sl == SLOT_HAIRACCESSORIES) {
                clear_slots.push(SLOT_HAIRACCESSORIES);
            }
            if !hair_makeup::has_explicit_groom_slot(slot, SLOT_HAIRCOLOR) {
                if let Some(hc) = parts.hair_color {
                    out.push(hc);
                }
            }
        }
        MixChannel::Body => {
            out.extend_from_slice(&parts.body_core);
            for &(it, vr, sl) in &parts.body_nude {
                out.push((it, vr, sl));
            }
            if !is_face_mixed(slot) && !hair_makeup::has_explicit_skin_tone(slot) {
                if let Some(sk) = parts.skin_tone {
                    out.push(sk);
                }
            }
        }
    }

    // HARD PRE-FLIGHT SAFETY INVARIANT (Rule 20 — Zero Invisible Faces):
    // Verify EVERY piece in `out` exists in the live `ItemDef` table with a valid variant right
    // now. If the game unloaded the pack (e.g., save reload or streaming eviction), evict the stale
    // cache entry, re-queue `look_0`, and return `Ok(None)` without touching the ped!
    let mut all_resident = true;
    for &mut (it, ref mut vr, _sl) in &mut out {
        if !wardrobe_naked::item_def_exists(it) {
            all_resident = false;
            break;
        }
        match hair_makeup::resolve_valid_variant_pub(it, *vr) {
            Some(valid_vr) => *vr = valid_vr,
            None => {
                all_resident = false;
                break;
            }
        }
    }
    if !all_resident {
        if let Ok(mut st) = STATE.lock() {
            st.parts_cache.remove(&effective_key);
        }
        clear_stream_attempts_for_key(effective_key);
        if let Some((src_num, rec)) = rva::lookup_model(effective_key) {
            let filed = unsafe { rd::<u32>(rec + RECORD_WARDROBE_OFF) }.unwrap_or(0);
            if let Some(target_num) = target_lead_model_num(slot) {
                queue_stream_look(target_num, effective_key, src_num, filed, 0, now_ms);
            }
        }
        return Ok(None);
    }

    let plan = ResolvedChannelPlan { pieces: out, clear_slots, face_skin_meta };
    // Only cache plans which passed the normal rig, streaming and variant checks.
    if let Ok(mut cache) = PREVIEW_PLANS.lock() {
        let id = (slot_idx(slot), ch);
        if target_key == 0 {
            cache.remove(&id);
        } else {
            cache.insert(id, (target_key, plan.clone()));
        }
    }
    Ok(Some(plan))
}

// The submit hook must never start streaming or lock the mix engine recursively.
type PreviewPlans = HashMap<(usize, MixChannel), (u64, ResolvedChannelPlan)>;
static PREVIEW_PLANS: LazyLock<Mutex<PreviewPlans>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn preview_steps(slot: CharacterSlot, current: &[WornPiece]) -> Vec<Step> {
    let Ok(mixes) = PERSISTED.try_lock() else { return Vec::new() };
    let mix = mixes[slot_idx(slot)].clone();
    drop(mixes);
    let Ok(cache) = PREVIEW_PLANS.try_lock() else { return Vec::new() };
    cached_steps(&cache, slot, &mix, current)
}

fn cached_steps(cache: &PreviewPlans, slot: CharacterSlot, mix: &PersistedCharMix, current: &[WornPiece]) -> Vec<Step> {
    let mut pieces = Vec::new();
    let mut clear = Vec::new();
    for ch in MixChannel::ALL {
        let Some((key, plan)) = cache.get(&(slot_idx(slot), ch)) else { continue };
        if *key == 0 || *key != mix.key_for(ch) { continue; }
        // The groom guard owns user edits to lashes, brows and hair color.
        // A manual complexion or grills must take priority over a cached face.
        for &(it, vr, sl) in &plan.pieces {
            if matches!(sl, SLOT_BROWS | SLOT_LASHES | SLOT_HAIRCOLOR)
                || (sl == SLOT_SKINTONE && mix.manual_skin_override)
                || (sl == SLOT_TEETH && current.iter().any(|w| w.slot == SLOT_TEETH_GRILLS))
                || pieces.iter().any(|&(_, _, s)| s == sl) {
                continue;
            }
            pieces.push((it, vr, sl));
        }
        clear.extend(plan.clear_slots.iter().copied()
            .filter(|&sl| sl != SLOT_SKINTONE || !mix.manual_skin_override));
    }
    build_atomic_channel_steps(current, &pieces, &clear)
}

/// Builds an atomic `Step` batch removing any conflicting currently-worn pieces in `target_pieces`'
/// slots (plus explicit `clear_slots` such as leftover custom `SLOT_EYECAP`) and adding
/// `target_pieces` in one single clothing-composer request.
///
/// **Hard Safety Guard:** NEVER removes `SLOT_HEADS`, `SLOT_EYES`, `SLOT_BODYUPPERS`, or
/// `SLOT_BODYLOWERS` unless `target_pieces` contains a non-zero replacement for that exact slot.
fn build_atomic_channel_steps(
    cur_worn: &[WornPiece],
    target_pieces: &[(u32, u32, u32)],
    clear_slots: &[u32],
) -> Vec<Step> {
    if target_pieces.is_empty() && clear_slots.is_empty() {
        return Vec::new();
    }

    let target_slots: HashSet<u32> = target_pieces
        .iter()
        .filter(|&&(it, _, _)| it != 0)
        .map(|&(_, _, sl)| sl)
        .collect();
    let target_items: HashSet<u32> = target_pieces
        .iter()
        .filter(|&&(it, _, _)| it != 0)
        .map(|&(it, _, _)| it)
        .collect();

    // Critical structural slots may NEVER be cleared without a verified non-zero replacement.
    let protected_slots = [SLOT_HEADS, SLOT_EYES, SLOT_BODYUPPERS, SLOT_BODYLOWERS];
    let safe_clear: HashSet<u32> = clear_slots
        .iter()
        .copied()
        .filter(|sl| !protected_slots.contains(sl) || target_slots.contains(sl))
        .collect();

    let all_worn = target_pieces.iter().all(|&(it, vr, _)| {
        it == 0
            || cur_worn
                .iter()
                .any(|w| w.item == it && (w.variant == vr || w.variant == 0))
    });
    let any_to_clear = cur_worn.iter().any(|w| {
        w.item != 0
            && (target_slots.contains(&w.slot) || safe_clear.contains(&w.slot))
            && !target_items.contains(&w.item)
    });
    if all_worn && !any_to_clear {
        return Vec::new();
    }

    let mut steps = Vec::new();
    for w in cur_worn {
        if w.item != 0
            && (target_slots.contains(&w.slot) || safe_clear.contains(&w.slot))
            && !target_items.contains(&w.item)
        {
            steps.push(Step {
                item: w.item,
                variant: if w.variant != 0 { w.variant } else { BASE_VARIANT },
                add: false,
            });
        }
    }
    for &(it, vr, _) in target_pieces {
        if it == 0 {
            continue;
        }
        let already_same = cur_worn
            .iter()
            .any(|w| w.item == it && (w.variant == vr || w.variant == 0));
        if !already_same {
            steps.push(Step {
                item: it,
                variant: if vr != 0 { vr } else { BASE_VARIANT },
                add: true,
            });
        }
    }
    steps
}

fn register_body_items_for_slot(slot: CharacterSlot, pieces: &[(u32, u32, u32)], is_stock: bool) {
    if is_stock {
        crate::body_details::set_custom_body_items(slot, 0, 0);
        return;
    }
    let upper = pieces
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYUPPERS)
        .map(|&(it, _, _)| it)
        .unwrap_or(0);
    let lower = pieces
        .iter()
        .find(|&&(_, _, sl)| sl == SLOT_BODYLOWERS)
        .map(|&(it, _, _)| it)
        .unwrap_or(0);
    crate::body_details::set_custom_body_items(slot, upper, lower);
}

/// Processes any pending live Body Studio `Character Face` / `Character Hair` / `Character Body`
/// step on the script thread (applied to `wardrobe_preview_ped` while inside Safehouse Wardrobe).
/// Returns `true` when the row label should be refreshed (e.g. finished streaming).
pub fn tick_pending_live_apply(target_ped: usize, now_ms: u64) -> bool {
    if !is_valid_ptr(target_ped) {
        return false;
    }
    let job_opt = STATE.try_lock().ok().and_then(|mut st| {
        let front = st.pending.front()?;
        if now_ms < front.run_after_ms {
            return None;
        }
        st.pending.pop_front()
    });
    let Some(mut job) = job_opt else {
        return false;
    };

    let cur_worn = wardrobe_naked::worn_pieces(target_ped);
    if cur_worn.is_empty() {
        if let Ok(mut st) = STATE.lock() {
            st.pending.push_front(job);
        }
        return false;
    }

    match resolve_channel_pieces(job.slot, job.channel, job.target_key, &cur_worn, now_ms) {
        Ok(Some(plan)) => {
            if job.channel == MixChannel::Body {
                register_body_items_for_slot(job.slot, &plan.pieces, job.target_key == 0);
            }
            // Commit matched `ACTIVE_FACE_SKINTONE` + `ACTIVE_FACE_BODY_SHADE` BEFORE calling
            // `apply_pieces_locked` so `hook_hash_variation_items` & `hook_resolve_piece_assets`
            // compose both the untouched face AND matched body skin shade in one atomic pass!
            apply_face_skin_meta(job.slot, plan.face_skin_meta);
            let steps = build_atomic_channel_steps(&cur_worn, &plan.pieces, &plan.clear_slots);
            if steps.is_empty() {
                hair_makeup::sync_wardrobe_guard_slots(job.slot, &plan.pieces);
                return true;
            }
            match wardrobe_naked::apply_pieces_locked(target_ped, &steps) {
                Ok(()) => {
                    LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);
                    hair_makeup::sync_wardrobe_guard_slots(job.slot, &plan.pieces);
                    if let Some(meta) = plan.face_skin_meta {
                        let (up_alb, lo_alb, _mg_alb) = meta.exact_albs;
                        tracing::info!(
                            "vi_body [char_mix]: applied {} key={:#018x} onto slot={} ({} steps, skin_tone={:#010x}, tone_h={:#010x}, body_shade={}, up_alb={up_alb:#018x}, lo_alb={lo_alb:#018x}, src={})",
                            job.channel.label(),
                            job.target_key,
                            job.slot.display_name(),
                            steps.len(),
                            meta.sk_opt.map(|(it, _)| it).unwrap_or(0),
                            meta.src_tone_hash,
                            meta.auto_shade.label(),
                            meta.src,
                        );
                    } else {
                        tracing::info!(
                            "vi_body [char_mix]: applied {} key={:#018x} onto slot={} ({} steps)",
                            job.channel.label(),
                            job.target_key,
                            job.slot.display_name(),
                            steps.len()
                        );
                    }
                    if job.channel == MixChannel::Hair {
                        if job.target_key == 0 {
                            hair_makeup::record_external_hair_piece(job.slot, 0, 0);
                        } else if let Some(&(it, vr, _)) =
                            plan.pieces.iter().find(|&&(_, _, sl)| sl == SLOT_HAIR)
                        {
                            hair_makeup::record_external_hair_piece(job.slot, it, vr);
                        }
                    }
                    if let Ok(mut st) = STATE.lock() {
                        st.last_apply_ms = now_ms;
                    }
                    true
                }
                Err(code) => {
                    job.retries = job.retries.saturating_add(1);
                    if job.retries >= 20 {
                        tracing::warn!(
                            "vi_body [char_mix]: composer failed ({code}) for {} key={:#018x} after 20 retries",
                            job.channel.label(),
                            job.target_key
                        );
                        true
                    } else {
                        job.run_after_ms = now_ms.saturating_add(120);
                        if let Ok(mut st) = STATE.lock() {
                            st.pending.push_front(job);
                        }
                        false
                    }
                }
            }
        }
        Ok(None) => {
            // Pack is still streaming asynchronously via 60 FPS `PropagateFrame` pump — poll at
            // 25ms so the face snaps onto the preview ped the very next frame after streaming lands!
            job.retries = job.retries.saturating_add(1);
            if job.retries >= 180 {
                tracing::warn!(
                    "vi_body [char_mix]: streaming timed out for {} key={:#018x} (slot={})",
                    job.channel.label(),
                    job.target_key,
                    job.slot.display_name()
                );
                true
            } else {
                job.run_after_ms = now_ms.saturating_add(25);
                if let Ok(mut st) = STATE.lock() {
                    st.pending.push_front(job);
                }
                false
            }
        }
        Err(reason) => {
            tracing::warn!(
                "vi_body [char_mix]: skipped {} key={:#018x} ({reason})",
                job.channel.label(),
                job.target_key
            );
            // If an incompatible rig slipped into persisted state, revert persisted key to 0 so
            // it won't persist or re-try on reload.
            if reason == "incompatible_rig" && job.target_key != 0 {
                if let Ok(mut g) = PERSISTED.lock() {
                    if g[slot_idx(job.slot)].key_for(job.channel) == job.target_key {
                        g[slot_idx(job.slot)].set_key(job.channel, 0);
                    }
                }
                save_mix_state_to_disk();
            }
            true
        }
    }
}

/// Ensures any persisted `Character Face` / `Character Hair` / `Character Body` mix for `slot`
/// is streamed and worn on `ped` (called on the script thread after save reload, Wardrobe exit,
/// or Wardrobe outfit switch, strictly gated on `should_allow_body_slot_persist`).
/// Returns `Ok(applied_count)` when settled or applied, `Err(())` when still streaming or busy.
pub fn ensure_persisted_mix_on_ped(
    slot: CharacterSlot,
    ped: usize,
    cur_worn: &[WornPiece],
    now_ms: u64,
    is_player: bool,
) -> Result<usize, ()> {
    let mix = persisted_mix(slot);
    let restore_mask = if is_player {
        PENDING_STOCK_RESTORE[slot_idx(slot)].load(Ordering::Acquire)
    } else {
        0
    };
    if (mix.is_empty() && restore_mask == 0) || cur_worn.is_empty() {
        return Ok(0);
    }
    if has_pending_mix_apply(now_ms) {
        return Ok(0);
    }

    let mut combined_pieces: Vec<(u32, u32, u32)> = Vec::new();
    let mut combined_clear: Vec<u32> = Vec::new();
    let mut waiting_stream = false;
    let mut cleared_restore_bits = 0u8;

    for ch in MixChannel::ALL {
        let key = mix.key_for(ch);
        let want_stock_restore = key == 0 && (restore_mask & ch_bit(ch)) != 0;
        if key == 0 && !want_stock_restore {
            continue;
        }
        match resolve_channel_pieces(slot, ch, key, cur_worn, now_ms) {
            Ok(Some(plan)) => {
                if ch == MixChannel::Body {
                    register_body_items_for_slot(slot, &plan.pieces, key == 0);
                }
                if ch == MixChannel::Face {
                    apply_face_skin_meta(slot, plan.face_skin_meta);
                }
                for p in plan.pieces {
                    if !combined_pieces.iter().any(|&(_, _, sl)| sl == p.2) {
                        combined_pieces.push(p);
                    }
                }
                for sl in plan.clear_slots {
                    if !combined_clear.contains(&sl) {
                        combined_clear.push(sl);
                    }
                }
                if want_stock_restore {
                    cleared_restore_bits |= ch_bit(ch);
                }
            }
            Ok(None) => {
                waiting_stream = true;
            }
            Err(_) => {
                if want_stock_restore {
                    cleared_restore_bits |= ch_bit(ch);
                }
            }
        }
    }

    if waiting_stream {
        return Err(());
    }
    if combined_pieces.is_empty() && combined_clear.is_empty() {
        if cleared_restore_bits != 0 {
            PENDING_STOCK_RESTORE[slot_idx(slot)]
                .fetch_and(!cleared_restore_bits, Ordering::AcqRel);
        }
        return Ok(0);
    }

    let steps = build_atomic_channel_steps(cur_worn, &combined_pieces, &combined_clear);
    if steps.is_empty() {
        if !is_player {
            hair_makeup::sync_wardrobe_guard_slots(slot, &combined_pieces);
        }
        if cleared_restore_bits != 0 {
            PENDING_STOCK_RESTORE[slot_idx(slot)]
                .fetch_and(!cleared_restore_bits, Ordering::AcqRel);
        }
        return Ok(0);
    }

    match wardrobe_naked::apply_pieces_locked(ped, &steps) {
        Ok(()) => {
            LAST_MIX_APPLY_MS.store(now_ms, Ordering::Release);
            if !is_player {
                hair_makeup::sync_wardrobe_guard_slots(slot, &combined_pieces);
            }
            if cleared_restore_bits != 0 {
                PENDING_STOCK_RESTORE[slot_idx(slot)]
                    .fetch_and(!cleared_restore_bits, Ordering::AcqRel);
            }
            tracing::info!(
                "vi_body [char_mix/persist]: restored {} step(s) on {} (face={:#x} hair={:#x} body={:#x} stock_mask={restore_mask:#x})",
                steps.len(),
                slot.display_name(),
                mix.face_key,
                mix.hair_key,
                mix.body_key
            );
            Ok(steps.len())
        }
        Err(_) => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_stock_survives_restart_and_legacy_missing_keys_inherit() {
        let mut initial: [PersistedCharMix; 4] = Default::default();
        initial[2].hair_key = 9;
        let old = r#"{"characters":{"lucia":{"face_key":"0x3"}}}"#;
        let mut loaded = deserialize_mix_state(old, initial.clone());
        assert_eq!(loaded[2].hair_key, 9);
        loaded[2].hair_key = 0;
        let back = deserialize_mix_state(&serialize_mix_state(&loaded), initial);
        assert_eq!((back[2].face_key, back[2].hair_key), (3,0));
    }

    #[test]
    fn fast_jump_wraps_only_eligible_choices() {
        let roster: Vec<_> = (0..4).map(|key64| CharOption {
            key64, model_num: 0, filed_hash: 0, label: String::new()
        }).collect();
        for delta in [10, -10, 1, -1] {
            assert_eq!(scroll_index(&roster, &HashSet::from([2,3]), 1, 0, delta), Some(0));
        }
        assert_eq!(scroll_index(&roster, &HashSet::new(), 1, 0, -10), Some(3));
    }

    #[test]
    fn char_mix_state_roundtrip_json() {
        let mut arr: [PersistedCharMix; 4] = std::array::from_fn(|_| PersistedCharMix::default());
        arr[slot_idx(CharacterSlot::Lucia)] = PersistedCharMix {
            face_key: 0xb4f6_1252_4ed9_e2fb, // Sexyy Red
            hair_key: 0x83b2_f7d6_6155_d398, // Bae-Luxe
            body_key: 0x6307_3d1e_e4a0_783a, // Vicki
            manual_skin_override: true,
            manual_skin_item: 0x244D_C378,
        };
        arr[slot_idx(CharacterSlot::Jason)] = PersistedCharMix {
            face_key: 0x78b2_6fde_4636_0cd8, // Cal
            hair_key: 0,
            body_key: 0x0520_920f_df95_1443, // Raul
            manual_skin_override: false,
            manual_skin_item: 0,
        };
        let json = serialize_mix_state(&arr);
        let back = deserialize_mix_state(&json, Default::default());
        assert_eq!(back[slot_idx(CharacterSlot::Lucia)], arr[slot_idx(CharacterSlot::Lucia)]);
        assert_eq!(back[slot_idx(CharacterSlot::Jason)], arr[slot_idx(CharacterSlot::Jason)]);
        assert!(back[slot_idx(CharacterSlot::Mandy)].is_empty());
    }

    #[test]
    fn atomic_channel_steps_replaces_only_target_slots_and_leaves_clothes_intact() {
        let worn = vec![
            WornPiece { item: 0x1111, variant: BASE_VARIANT, slot: SLOT_HEADS },
            WornPiece { item: 0x2222, variant: BASE_VARIANT, slot: SLOT_EYES },
            WornPiece { item: 0x3333, variant: BASE_VARIANT, slot: SLOT_HAIR },
            WornPiece { item: 0x4444, variant: BASE_VARIANT, slot: 0xB717_4333 }, // T-shirt
        ];
        let target = vec![
            (0xAAAA, BASE_VARIANT, SLOT_HEADS),
            (0xBBBB, BASE_VARIANT, SLOT_EYES),
        ];
        let steps = build_atomic_channel_steps(&worn, &target, &[]);
        // Must remove old head & eyes, add new head & eyes, NEVER touch hair or t-shirt!
        assert!(steps.iter().any(|s| !s.add && s.item == 0x1111));
        assert!(steps.iter().any(|s| !s.add && s.item == 0x2222));
        assert!(steps.iter().any(|s| s.add && s.item == 0xAAAA));
        assert!(steps.iter().any(|s| s.add && s.item == 0xBBBB));
        assert!(!steps.iter().any(|s| s.item == 0x3333 || s.item == 0x4444));
    }

    #[test]
    fn atomic_channel_steps_is_noop_when_already_wearing_target() {
        let worn = vec![
            WornPiece { item: 0xAAAA, variant: BASE_VARIANT, slot: SLOT_HEADS },
            WornPiece { item: 0xBBBB, variant: BASE_VARIANT, slot: SLOT_EYES },
        ];
        let target = vec![
            (0xAAAA, BASE_VARIANT, SLOT_HEADS),
            (0xBBBB, BASE_VARIANT, SLOT_EYES),
        ];
        assert!(build_atomic_channel_steps(&worn, &target, &[]).is_empty());
    }

    #[test]
    fn atomic_channel_steps_clears_leftover_eyecap_and_never_strips_head_without_replacement() {
        let worn = vec![
            WornPiece { item: 0x1111, variant: BASE_VARIANT, slot: SLOT_HEADS },
            WornPiece { item: 0x2222, variant: BASE_VARIANT, slot: SLOT_EYES },
            WornPiece { item: 0x9999, variant: BASE_VARIANT, slot: SLOT_EYECAP },
        ];
        // Even if SLOT_HEADS / SLOT_EYES were accidentally passed in clear_slots without a
        // replacement, they MUST NOT be removed (zero invisible faces invariant!).
        // Meanwhile, leftover custom SLOT_EYECAP MUST be removed cleanly.
        let steps = build_atomic_channel_steps(&worn, &[], &[SLOT_HEADS, SLOT_EYES, SLOT_EYECAP]);
        assert!(!steps.iter().any(|s| s.item == 0x1111));
        assert!(!steps.iter().any(|s| s.item == 0x2222));
        assert!(steps.iter().any(|s| !s.add && s.item == 0x9999));
    }

    #[test]
    fn save_reload_clears_stale_parts_cache_and_stream_attempts() {
        {
            let mut st = STATE.lock().unwrap();
            st.parts_cache.insert(0x1234, ExtractedCharParts::default());
            st.incompatible_keys.insert(0x5678);
        }
        {
            let mut s = STREAM_ATTEMPTS.lock().unwrap();
            s.insert((4654, 0x1234, 0), (1000, 1));
        }
        on_save_reloaded();
        assert!(STATE.lock().unwrap().parts_cache.is_empty());
        assert!(STATE.lock().unwrap().incompatible_keys.is_empty());
        assert!(STREAM_ATTEMPTS.lock().unwrap().is_empty());
    }

    #[test]
    fn chromo_maps_to_neck_matched_body_skin_shade_tiers() {
        assert_eq!(body_skin_shade_from_chromo([0.020, 0.0, 0.12]), BodySkinShade::PorcelainFair);
        assert_eq!(body_skin_shade_from_chromo([0.080, 0.0, 0.13]), BodySkinShade::Light); // Caucasian
        assert_eq!(body_skin_shade_from_chromo([0.110, 0.0, 0.13]), BodySkinShade::Light); // Jason
        assert_eq!(body_skin_shade_from_chromo([0.115, 0.0, 0.13]), BodySkinShade::Light); // Mandy
        assert_eq!(body_skin_shade_from_chromo([0.169, 1.0, 0.002]), BodySkinShade::WarmGolden); // Vicky
        assert_eq!(body_skin_shade_from_chromo([0.202, 0.264, 0.10]), BodySkinShade::OliveMedium); // Latino
        assert_eq!(body_skin_shade_from_chromo([0.312, 0.486, 0.10]), BodySkinShade::OliveMedium); // South Asian
        assert_eq!(body_skin_shade_from_chromo([0.431, 1.0, 0.10]), BodySkinShade::RichBrown); // African
        assert_eq!(body_skin_shade_from_chromo([0.442, 1.0, 0.10]), BodySkinShade::DeepEbony);
    }

    #[test]
    fn auto_body_skin_shade_skips_when_same_character_body_or_manual_override() {
        let slot = CharacterSlot::Jason;
        let si = slot_idx(slot);
        let drequan = 0x1111_2222_3333_4444u64;
        let cal = 0x5555_6666_7777_8888u64;
        ACTIVE_FACE_MIX_KEYS[si].store(drequan, Ordering::Release);
        ACTIVE_BODY_MIX_KEYS[si].store(0, Ordering::Release);
        ACTIVE_FACE_BODY_SHADE[si].store(BodySkinShade::RichBrown.to_u8(), Ordering::Release);
        MANUAL_SKIN_OVERRIDE[si].store(false, Ordering::Release);
        assert_eq!(auto_body_skin_shade(slot), BodySkinShade::RichBrown);

        // Wearing a different character's body still auto-matches to the active face.
        ACTIVE_BODY_MIX_KEYS[si].store(cal, Ordering::Release);
        assert_eq!(auto_body_skin_shade(slot), BodySkinShade::RichBrown);

        // Wearing the SAME character's own body leaves their native body albedo untouched.
        ACTIVE_BODY_MIX_KEYS[si].store(drequan, Ordering::Release);
        assert_eq!(auto_body_skin_shade(slot), BodySkinShade::MatchEthnicity);

        // Manual override disables auto shade cleanly, while preserving exact body albedos when
        // wearing stock body and a native CSkinTone hash is present so Mode 4 skin-tone shifting
        // keeps a 0.000 neck seam.
        ACTIVE_BODY_MIX_KEYS[si].store(0, Ordering::Release);
        ACTIVE_FACE_TONE_HASH[si].store(0x51C1_962B, Ordering::Release);
        ACTIVE_FACE_UPPER_ALB[si].store(0xda27_41da_bfc8_c76d, Ordering::Release);
        ACTIVE_FACE_LOWER_ALB[si].store(0x56ad_5c05_ab16_b81b, Ordering::Release);
        ACTIVE_FACE_MALE_GEN_ALB[si].store(0, Ordering::Release);
        mark_manual_skin_override_item(slot, 0);
        assert_eq!(auto_body_skin_shade(slot), BodySkinShade::MatchEthnicity);
        assert!(active_face_has_matched_body_base(slot));
        assert_eq!(
            auto_face_body_albedos(slot),
            (0xda27_41da_bfc8_c76d, 0x56ad_5c05_ab16_b81b, 0)
        );
        // Without a native CSkinTone hash, manual override yields to manual BodySkinShade.
        ACTIVE_FACE_TONE_HASH[si].store(0, Ordering::Release);
        assert_eq!(auto_face_body_albedos(slot), (0, 0, 0));
        ACTIVE_FACE_TONE_HASH[si].store(0x51C1_962B, Ordering::Release);
        // Mixing a DIFFERENT character's body under manual override clears auto albedos and
        // disables matched body base so only Zone 0 (Head) receives the Mode 4 shift.
        ACTIVE_BODY_MIX_KEYS[si].store(cal, Ordering::Release);
        assert!(!active_face_has_matched_body_base(slot));
        assert_eq!(auto_face_body_albedos(slot), (0, 0, 0));

        // Clean up global atomics for test isolation.
        ACTIVE_FACE_MIX_KEYS[si].store(0, Ordering::Release);
        ACTIVE_BODY_MIX_KEYS[si].store(0, Ordering::Release);
        clear_face_skin_match_atomics(slot);
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn both_protagonists_get_only_their_own_ready_face_with_the_selected_pants() {
        let mut cache = PreviewPlans::new();
        let cases = [(CharacterSlot::Lucia, 10, 100), (CharacterSlot::Jason, 20, 200)];
        for (slot, key, head) in cases {
            cache.insert((slot_idx(slot), MixChannel::Face), (key, ResolvedChannelPlan {
                pieces: vec![(head, 1, SLOT_HEADS), (head + 1, 2, SLOT_EYES), (head + 2, 3, SLOT_SKINTONE)],
                clear_slots: vec![SLOT_EYECAP],
                face_skin_meta: None,
            }));
        }
        let mut current = [
            WornPiece { item: 1, variant: 1, slot: SLOT_HEADS },
            WornPiece { item: 2, variant: 2, slot: SLOT_EYES },
            WornPiece { item: 3, variant: 3, slot: SLOT_SKINTONE },
            WornPiece { item: 0xda92_f3d7, variant: 0x0ca9_532a, slot: 0x9173_11a8 },
        ];
        for (slot, key, head) in cases {
            let mut mix = PersistedCharMix { face_key: key, manual_skin_override: true, ..Default::default() };
            let steps = cached_steps(&cache, slot, &mix, &current);
            assert_eq!(steps.len(), 4);
            assert!(steps.iter().any(|s| s.add && s.item == head));
            assert!(steps.iter().any(|s| s.add && s.item == head + 1));
            assert!(!steps.iter().any(|s| matches!(s.item, 3 | 0xda92_f3d7)));
            current[0].item = head;
            current[1].item = head + 1;
            assert!(cached_steps(&cache, slot, &mix, &current).is_empty());
            mix.face_key = key + 1;
            current[0].item = 1;
            current[1].item = 2;
            assert!(cached_steps(&cache, slot, &mix, &current).is_empty());
            mix.face_key = 0;
            assert!(cached_steps(&cache, slot, &mix, &current).is_empty());
        }
    }
}
