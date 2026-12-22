//! Core runtime Hair & Face Swap engine for GTA VI (`1.0.2.1` on VODKA / LARP).
//!
//! - Uses the merged Save Garage + BBC Mods catalog (`1,342` NPC models + named story/barber
//!   hairstyles, hair colors, and Jason beards).
//! - Streams donor NPC packs non-blockingly via `RVA_REQUEST_LOOK_ASYNC` (`0x007A_0F90`) on
//!   `RVA_EVERY_FRAME_STREAM` (`0x00C4_CE10`).
//! - Extracts Face & Hair pieces via the game's native look composer under `RVA_CLOTH_LOCK`
//!   (`0x0789_5AB8`) with strict same-rig filtering (`fr1` female / `mr1` male).
//! - Applies only Face / Hair / Beard slots atomically via `put_pieces_atomic` to BOTH the live
//!   player ped and any nearby Safehouse Wardrobe 3D preview clone ped.
//! - Zero save-file edits; persists exclusively to `hair-face-swap.ini`.

#![allow(dead_code)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::clothing::{
    self, BASE_VARIANT, DesiredPiece, ITEM_FR1_EYECAPS_STOCK, ITEM_JASON_BROWS_STOCK,
    ITEM_JASON_LASHES_STOCK, ITEM_LUCIA_BROWS_STOCK, ITEM_LUCIA_LASHES_STOCK,
    ITEM_MR1_EYECAPS_STOCK, SLOT_BEARD, SLOT_BEARDCOLOR, SLOT_BROWS, SLOT_EYECAP, SLOT_EYECAPS,
    SLOT_EYES, SLOT_HAIR, SLOT_HAIRACCESSORIES, SLOT_HAIRCOLOR, SLOT_HEADS, SLOT_LASHES,
    SLOT_SKINTONE, SLOT_TEETH, WornPiece,
};
use crate::generated::hair_catalog::{
    JASON_BARBER_BEARDS, JASON_BARBER_HAIRSTYLES, JASON_BEARD_COLORS, JASON_HAIR_COLORS,
    JASON_STORY_BEARDS, JASON_STORY_HAIRSTYLES, LUCIA_BARBER_HAIRSTYLES, LUCIA_HAIR_COLORS,
    LUCIA_STORY_HAIRSTYLES, NamedItem,
};
use crate::generated::npc_catalog::NPC_CATALOG;
use crate::persist::{
    self, BeardSource, FaceGroup, HairSource, PersistState, ProtagSwapConfig,
};
use crate::rva::{self, JASON_MODEL_KEY, LUCIA_MODEL_KEY, PedGender, Protag, base, log, now_ms};
#[cfg(windows)]
use crate::rva::{
    ENTRY_DEFAULT_LOOK, ENTRY_REQUEST_LOOK_ASYNC, RVA_CLOTH_LOCK, RVA_DEFAULT_LOOK, RVA_LOCK,
    RVA_REQ_ADD_LOOK, RVA_REQ_ALLOC, RVA_REQ_CLEAR, RVA_REQ_GET, RVA_REQ_RELEASE,
    RVA_REQUEST_LOOK_ASYNC, RVA_UNLOCK, is_valid_ptr, rd,
};

const STREAM_RETRY_COOLDOWN_MS: u64 = 1500;
const STREAM_MAX_ATTEMPTS: u8 = 6;
const APPLY_COOLDOWN_MS: u64 = 250;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcOption {
    /// `0` = Stock / Default.
    pub key64: u64,
    pub model_num: u32,
    pub filed_hash: u32,
    pub label: String,
    pub is_cast: bool,
}

#[derive(Clone, Debug, Default)]
struct ExtractedNpcParts {
    face_core: Vec<DesiredPiece>,
    face_brows_lashes: Vec<DesiredPiece>,
    skin_tone: Option<DesiredPiece>,
    hair_core: Vec<DesiredPiece>,
    hair_color: Option<DesiredPiece>,
    complete: bool,
    checked_look1: bool,
}

impl ExtractedNpcParts {
    fn has_face(&self) -> bool {
        let has_head = self.face_core.iter().any(|p| p.slot == SLOT_HEADS);
        let has_eyes = self.face_core.iter().any(|p| p.slot == SLOT_EYES);
        has_head && (has_eyes || self.complete)
    }

    fn has_hair(&self) -> bool {
        self.hair_core.iter().any(|p| p.slot == SLOT_HAIR)
    }
}

enum ExtractOutcome {
    Ready(ExtractedNpcParts),
    StillStreaming,
    IncompatibleRig,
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

/// Captured genuine stock face/hair/beard pieces before any swap is applied, allowing instant
/// in-session restoration back to stock without reloading a save.
#[derive(Clone, Debug, Default)]
struct StockSnapshot {
    captured: bool,
    face_pieces: Vec<DesiredPiece>,
    hair_pieces: Vec<DesiredPiece>,
    beard_pieces: Vec<DesiredPiece>,
}

struct EngineState {
    config: PersistState,
    catalog_live: bool,
    female_npcs: Vec<NpcOption>,
    male_npcs: Vec<NpcOption>,
    parts_cache: HashMap<u64, ExtractedNpcParts>,
    incompatible_keys: HashSet<u64>,
    stock: [StockSnapshot; 2],
    dirty: [bool; 2],
    last_apply_ms: [u64; 2],
    last_player_ped: usize,
    last_protag: Option<Protag>,
    /// Tracks whether we want a stock restore for a channel that just returned to Stock.
    pending_stock_face: [bool; 2],
    pending_stock_hair: [bool; 2],
    pending_stock_beard: [bool; 2],
}

impl EngineState {
    fn new() -> Self {
        let (female_npcs, male_npcs) = build_static_fallback_rosters();
        Self {
            config: PersistState::default(),
            catalog_live: false,
            female_npcs,
            male_npcs,
            parts_cache: HashMap::new(),
            incompatible_keys: HashSet::new(),
            stock: [StockSnapshot::default(), StockSnapshot::default()],
            dirty: [false, false],
            last_apply_ms: [0, 0],
            last_player_ped: 0,
            last_protag: None,
            pending_stock_face: [false, false],
            pending_stock_hair: [false, false],
            pending_stock_beard: [false, false],
        }
    }

    fn roster(&self, protag: Protag) -> &[NpcOption] {
        if protag.is_male() {
            &self.male_npcs
        } else {
            &self.female_npcs
        }
    }
}

static STATE: LazyLock<Mutex<EngineState>> = LazyLock::new(|| Mutex::new(EngineState::new()));
static STREAM_QUEUE: LazyLock<Mutex<VecDeque<StreamReq>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static STREAM_PENDING: AtomicBool = AtomicBool::new(false);
static STREAM_ATTEMPTS: LazyLock<Mutex<HashMap<(u32, u64, u32), (u64, u8)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LAST_SAVE_RELOAD_CHECK_MS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static IN_STREAM_PUMP: Cell<bool> = const { Cell::new(false) };
}

/// Builds static pre-game rosters from `NPC_CATALOG` using `gender_hint` so Pause Menu choices
/// and unit tests work before `CModelInfo` is populated in memory.
pub fn build_static_fallback_rosters() -> (Vec<NpcOption>, Vec<NpcOption>) {
    let mut fem = Vec::with_capacity(560);
    let mut mal = Vec::with_capacity(820);
    for entry in NPC_CATALOG {
        let opt = NpcOption {
            key64: entry.key64,
            model_num: 0,
            filed_hash: 0,
            label: entry.label.to_owned(),
            is_cast: entry.is_cast,
        };
        match entry.gender_hint {
            1 => fem.push(opt),
            2 => mal.push(opt),
            _ => {
                // Unknown hint before live `CPedModelInfo`: infer from common GTA VI naming prefix
                if entry.model_name.contains("_f_")
                    || matches!(
                        entry.model_name,
                        "cs_mandy"
                            | "cs_vicki"
                            | "cs_tal_sr"
                            | "cs_valentina"
                            | "cs_nastydimez_baelux"
                            | "cs_nastydimez_roxyrashad"
                            | "cs_andrea"
                            | "cs_annabelle"
                            | "cs_hotel_widow"
                            | "cs_pricilla_pace"
                            | "cs_kat"
                            | "cs_mia_caminos"
                            | "cs_nicole"
                            | "cs_lori_heder"
                            | "cs_lorena_caminos"
                            | "cs_petra_navarro"
                            | "cs_evelyn_andrews"
                            | "cs_bianca_celestino"
                    )
                {
                    fem.push(opt);
                } else {
                    mal.push(opt);
                }
            }
        }
    }
    (fem, mal)
}

pub fn init_from_disk() {
    let loaded = persist::load_disk();
    if let Ok(mut st) = STATE.lock() {
        st.config = loaded;
        if st.config.enabled && st.config.persist_across_reloads {
            st.dirty[Protag::Lucia.index()] = !st.config.lucia.is_stock();
            st.dirty[Protag::Jason.index()] = !st.config.jason.is_stock();
        }
    }
    log("loaded hair-face-swap.ini");
}

pub fn is_enabled() -> bool {
    STATE.lock().map(|st| st.config.enabled).unwrap_or(true)
}

pub fn set_enabled(on: bool) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        if st.config.enabled == on {
            return;
        }
        st.config.enabled = on;
        if on {
            st.dirty = [true, true];
        } else {
            st.pending_stock_face = [true, true];
            st.pending_stock_hair = [true, true];
            st.pending_stock_beard = [true, true];
            st.dirty = [true, true];
        }
        st.config.clone()
    };
    persist::save_disk(&snapshot);
    log(&format!("enabled = {on}"));
}

pub fn is_persist_enabled() -> bool {
    STATE
        .lock()
        .map(|st| st.config.persist_across_reloads)
        .unwrap_or(true)
}

pub fn set_persist_enabled(on: bool) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        st.config.persist_across_reloads = on;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn config_for(protag: Protag) -> ProtagSwapConfig {
    STATE
        .lock()
        .map(|st| st.config.for_protag(protag).clone())
        .unwrap_or_default()
}

pub fn set_auto_skin_tone(protag: Protag, on: bool) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        st.config.for_protag_mut(protag).auto_skin_tone = on;
        st.dirty[protag.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn reset_protag_to_stock(protag: Protag) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        st.config.for_protag_mut(protag).reset_to_stock();
        st.pending_stock_face[protag.index()] = true;
        st.pending_stock_hair[protag.index()] = true;
        st.pending_stock_beard[protag.index()] = true;
        st.dirty[protag.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
    log(&format!("reset {} to Stock", protag.label()));
}

// =================================================================================================
// Filtered Option Lists (shared by Pause Menu & Safehouse Wardrobe Tab)
// =================================================================================================

pub fn face_options_in_group(roster: &[NpcOption], group: FaceGroup) -> Vec<NpcOption> {
    let mut out = vec![NpcOption {
        key64: 0,
        model_num: 0,
        filed_hash: 0,
        label: "Stock (Default)".to_owned(),
        is_cast: true,
    }];
    match group {
        FaceGroup::Stock => {}
        FaceGroup::Cast => {
            out.extend(roster.iter().filter(|o| o.is_cast).cloned());
        }
        FaceGroup::LocalsAG | FaceGroup::LocalsHP | FaceGroup::LocalsQZ => {
            out.extend(
                roster
                    .iter()
                    .filter(|o| !o.is_cast && group.matches_local_label(&o.label))
                    .cloned(),
            );
        }
    }
    out
}

pub fn hair_npc_options_in_source(roster: &[NpcOption], source: HairSource) -> Vec<NpcOption> {
    let mut out = vec![NpcOption {
        key64: 0,
        model_num: 0,
        filed_hash: 0,
        label: "Stock / Default".to_owned(),
        is_cast: true,
    }];
    match source {
        HairSource::CastNpc => {
            out.extend(roster.iter().filter(|o| o.is_cast).cloned());
        }
        HairSource::LocalsAM | HairSource::LocalsNZ => {
            out.extend(
                roster
                    .iter()
                    .filter(|o| !o.is_cast && source.matches_local_label(&o.label))
                    .cloned(),
            );
        }
        _ => {}
    }
    out
}

pub fn named_hair_list(protag: Protag, source: HairSource) -> &'static [NamedItem] {
    match (protag, source) {
        (Protag::Lucia, HairSource::Story) => LUCIA_STORY_HAIRSTYLES,
        (Protag::Jason, HairSource::Story) => JASON_STORY_HAIRSTYLES,
        (Protag::Lucia, HairSource::Barber) => LUCIA_BARBER_HAIRSTYLES,
        (Protag::Jason, HairSource::Barber) => JASON_BARBER_HAIRSTYLES,
        _ => &[],
    }
}

pub fn hair_color_list(protag: Protag) -> &'static [NamedItem] {
    match protag {
        Protag::Lucia => LUCIA_HAIR_COLORS,
        Protag::Jason => JASON_HAIR_COLORS,
    }
}

pub fn beard_list(source: BeardSource) -> &'static [NamedItem] {
    match source {
        BeardSource::Story => JASON_STORY_BEARDS,
        BeardSource::Barber => JASON_BARBER_BEARDS,
        BeardSource::Stock => &[],
    }
}

pub fn beard_color_list() -> &'static [NamedItem] {
    JASON_BEARD_COLORS
}

pub fn face_labels(protag: Protag) -> Vec<String> {
    let Ok(mut st) = STATE.lock() else {
        return vec!["Stock (Default)".to_owned()];
    };
    ensure_live_catalog_inner(&mut st);
    let group = st.config.for_protag(protag).face_group;
    let opts = face_options_in_group(st.roster(protag), group);
    opts.into_iter()
        .map(|o| {
            if o.key64 != 0 && st.incompatible_keys.contains(&o.key64) {
                format!("{} (Incompatible)", o.label)
            } else {
                o.label
            }
        })
        .collect()
}

pub fn current_face_index(protag: Protag) -> usize {
    let Ok(mut st) = STATE.lock() else { return 0 };
    ensure_live_catalog_inner(&mut st);
    let cfg = st.config.for_protag(protag).clone();
    if cfg.face_key == 0 {
        return 0;
    }
    let opts = face_options_in_group(st.roster(protag), cfg.face_group);
    opts.iter()
        .position(|o| o.key64 == cfg.face_key)
        .unwrap_or(0)
}

pub fn set_face_group(protag: Protag, group: FaceGroup) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        ensure_live_catalog_inner(&mut st);
        let cfg = st.config.for_protag_mut(protag);
        if cfg.face_group == group {
            return;
        }
        cfg.face_group = group;
        if group == FaceGroup::Stock {
            cfg.face_key = 0;
            st.pending_stock_face[protag.index()] = true;
            st.dirty[protag.index()] = true;
        }
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn select_face_index(protag: Protag, idx: usize) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        ensure_live_catalog_inner(&mut st);
        let group = st.config.for_protag(protag).face_group;
        let opts = face_options_in_group(st.roster(protag), group);
        let chosen = opts.get(idx).or_else(|| opts.first()).cloned();
        let Some(opt) = chosen else { return };
        st.config.for_protag_mut(protag).face_key = opt.key64;
        if opt.key64 == 0 {
            st.pending_stock_face[protag.index()] = true;
        } else {
            st.pending_stock_face[protag.index()] = false;
            queue_stream_for_option(protag, &opt, 0, now_ms());
        }
        st.dirty[protag.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn hair_labels(protag: Protag) -> Vec<String> {
    let Ok(mut st) = STATE.lock() else {
        return vec!["Stock / Default".to_owned()];
    };
    ensure_live_catalog_inner(&mut st);
    let source = st.config.for_protag(protag).hair_source;
    match source {
        HairSource::Stock => vec!["Stock / Default".to_owned()],
        HairSource::Story | HairSource::Barber => {
            let mut out = vec!["Stock / Default".to_owned()];
            out.extend(
                named_hair_list(protag, source)
                    .iter()
                    .map(|it| it.label.to_owned()),
            );
            out
        }
        HairSource::CastNpc | HairSource::LocalsAM | HairSource::LocalsNZ => {
            hair_npc_options_in_source(st.roster(protag), source)
                .into_iter()
                .map(|o| o.label)
                .collect()
        }
    }
}

pub fn current_hair_index(protag: Protag) -> usize {
    let Ok(mut st) = STATE.lock() else { return 0 };
    ensure_live_catalog_inner(&mut st);
    let cfg = st.config.for_protag(protag).clone();
    match cfg.hair_source {
        HairSource::Stock => 0,
        HairSource::Story | HairSource::Barber => {
            if cfg.hair_item == 0 {
                return 0;
            }
            named_hair_list(protag, cfg.hair_source)
                .iter()
                .position(|it| it.item == cfg.hair_item)
                .map(|i| i + 1)
                .unwrap_or(0)
        }
        HairSource::CastNpc | HairSource::LocalsAM | HairSource::LocalsNZ => {
            if cfg.hair_npc_key == 0 {
                return 0;
            }
            hair_npc_options_in_source(st.roster(protag), cfg.hair_source)
                .iter()
                .position(|o| o.key64 == cfg.hair_npc_key)
                .unwrap_or(0)
        }
    }
}

pub fn set_hair_source(protag: Protag, source: HairSource) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        ensure_live_catalog_inner(&mut st);
        let cfg = st.config.for_protag_mut(protag);
        if cfg.hair_source == source {
            return;
        }
        cfg.hair_source = source;
        if source == HairSource::Stock {
            cfg.hair_item = 0;
            cfg.hair_npc_key = 0;
            st.pending_stock_hair[protag.index()] = true;
            st.dirty[protag.index()] = true;
        }
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn select_hair_index(protag: Protag, idx: usize) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        ensure_live_catalog_inner(&mut st);
        let source = st.config.for_protag(protag).hair_source;
        match source {
            HairSource::Stock => {
                let cfg = st.config.for_protag_mut(protag);
                cfg.hair_item = 0;
                cfg.hair_npc_key = 0;
                st.pending_stock_hair[protag.index()] = true;
            }
            HairSource::Story | HairSource::Barber => {
                let list = named_hair_list(protag, source);
                let item = idx.checked_sub(1).and_then(|i| list.get(i)).map_or(0, |x| x.item);
                let cfg = st.config.for_protag_mut(protag);
                cfg.hair_item = item;
                cfg.hair_npc_key = 0;
                st.pending_stock_hair[protag.index()] = item == 0;
            }
            HairSource::CastNpc | HairSource::LocalsAM | HairSource::LocalsNZ => {
                let opts = hair_npc_options_in_source(st.roster(protag), source);
                let chosen = opts.get(idx).or_else(|| opts.first()).cloned();
                if let Some(opt) = chosen {
                    let cfg = st.config.for_protag_mut(protag);
                    cfg.hair_npc_key = opt.key64;
                    cfg.hair_item = 0;
                    if opt.key64 == 0 {
                        st.pending_stock_hair[protag.index()] = true;
                    } else {
                        st.pending_stock_hair[protag.index()] = false;
                        queue_stream_for_option(protag, &opt, 0, now_ms());
                    }
                }
            }
        }
        st.dirty[protag.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn hair_color_labels(protag: Protag) -> Vec<String> {
    let mut out = vec!["Donor / Game Default".to_owned()];
    out.extend(hair_color_list(protag).iter().map(|c| c.label.to_owned()));
    out
}

pub fn current_hair_color_index(protag: Protag) -> usize {
    let item = config_for(protag).hair_color_item;
    if item == 0 {
        return 0;
    }
    hair_color_list(protag)
        .iter()
        .position(|c| c.item == item)
        .map(|i| i + 1)
        .unwrap_or(0)
}

pub fn select_hair_color_index(protag: Protag, idx: usize) {
    let list = hair_color_list(protag);
    let item = idx.checked_sub(1).and_then(|i| list.get(i)).map_or(0, |c| c.item);
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        st.config.for_protag_mut(protag).hair_color_item = item;
        st.dirty[protag.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn beard_labels() -> Vec<String> {
    let source = config_for(Protag::Jason).beard_source;
    let mut out = vec!["Stock / Default".to_owned()];
    out.extend(beard_list(source).iter().map(|b| b.label.to_owned()));
    out
}

pub fn current_beard_index() -> usize {
    let cfg = config_for(Protag::Jason);
    if cfg.beard_item == 0 {
        return 0;
    }
    beard_list(cfg.beard_source)
        .iter()
        .position(|b| b.item == cfg.beard_item)
        .map(|i| i + 1)
        .unwrap_or(0)
}

pub fn set_beard_source(source: BeardSource) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        let cfg = st.config.for_protag_mut(Protag::Jason);
        if cfg.beard_source == source {
            return;
        }
        cfg.beard_source = source;
        if source == BeardSource::Stock {
            cfg.beard_item = 0;
            st.pending_stock_beard[Protag::Jason.index()] = true;
            st.dirty[Protag::Jason.index()] = true;
        }
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn select_beard_index(idx: usize) {
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        let source = st.config.jason.beard_source;
        let list = beard_list(source);
        let item = idx.checked_sub(1).and_then(|i| list.get(i)).map_or(0, |b| b.item);
        st.config.jason.beard_item = item;
        st.pending_stock_beard[Protag::Jason.index()] = item == 0;
        st.dirty[Protag::Jason.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

pub fn beard_color_labels() -> Vec<String> {
    let mut out = vec!["Default".to_owned()];
    out.extend(beard_color_list().iter().map(|c| c.label.to_owned()));
    out
}

pub fn current_beard_color_index() -> usize {
    let item = config_for(Protag::Jason).beard_color_item;
    if item == 0 {
        return 0;
    }
    beard_color_list()
        .iter()
        .position(|c| c.item == item)
        .map(|i| i + 1)
        .unwrap_or(0)
}

pub fn select_beard_color_index(idx: usize) {
    let list = beard_color_list();
    let item = idx.checked_sub(1).and_then(|i| list.get(i)).map_or(0, |c| c.item);
    let snapshot = {
        let Ok(mut st) = STATE.lock() else { return };
        st.config.jason.beard_color_item = item;
        st.dirty[Protag::Jason.index()] = true;
        st.config.clone()
    };
    persist::save_disk(&snapshot);
}

// =================================================================================================
// Live Runtime Catalog & Look Streaming (Windows `1.0.2.1`)
// =================================================================================================

#[cfg(windows)]
fn default_look_of(model_num: u32, look_idx: u32) -> Option<([u8; 16], u32, u32)> {
    let b = base();
    if b == 0 {
        return None;
    }
    unsafe {
        if std::slice::from_raw_parts(
            (b + RVA_DEFAULT_LOOK) as *const u8,
            ENTRY_DEFAULT_LOOK.len(),
        ) != ENTRY_DEFAULT_LOOK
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

#[cfg(not(windows))]
fn default_look_of(_model_num: u32, _look_idx: u32) -> Option<([u8; 16], u32, u32)> {
    None
}

fn ensure_live_catalog_inner(st: &mut EngineState) {
    if st.catalog_live || base() == 0 {
        return;
    }
    if rva::lookup_model(LUCIA_MODEL_KEY).is_none() && rva::lookup_model(JASON_MODEL_KEY).is_none() {
        return;
    }

    let mut fem = Vec::with_capacity(550);
    let mut mal = Vec::with_capacity(820);
    let mut seen: HashSet<u64> = HashSet::new();

    for entry in NPC_CATALOG {
        if !seen.insert(entry.key64) {
            continue;
        }
        let Some((num, rec)) = rva::lookup_model(entry.key64) else {
            continue;
        };
        let Some((gender, filed)) = rva::model_gender_and_wardrobe(rec) else {
            continue;
        };
        if matches!(gender, PedGender::NonHumanoid) || filed == 0 {
            continue;
        }
        let Some((_, _, under)) = default_look_of(num, 0) else {
            continue;
        };
        if under != filed {
            continue;
        }
        let opt = NpcOption {
            key64: entry.key64,
            model_num: num,
            filed_hash: filed,
            label: entry.label.to_owned(),
            is_cast: entry.is_cast,
        };
        if gender.is_male() {
            mal.push(opt);
        } else {
            fem.push(opt);
        }
    }

    if !fem.is_empty() || !mal.is_empty() {
        log(&format!(
            "live model catalog verified: {} female, {} male NPCs",
            fem.len(),
            mal.len()
        ));
        st.female_npcs = fem;
        st.male_npcs = mal;
        st.catalog_live = true;
    }
}

fn queue_stream_for_option(protag: Protag, opt: &NpcOption, look_idx: u32, now: u64) -> bool {
    if opt.key64 == 0 || opt.model_num == 0 {
        return false;
    }
    let Some((target_num, _)) = rva::lookup_model(protag.model_key()) else {
        return false;
    };
    let Some((look_bytes, id, under)) = default_look_of(opt.model_num, look_idx) else {
        return false;
    };
    if opt.filed_hash != 0 && under != opt.filed_hash {
        return false;
    }
    if look_idx > 0 {
        if let Some((_, id0, _)) = default_look_of(opt.model_num, 0) {
            if id == id0 {
                return false;
            }
        }
    }
    let dedup_key = (target_num, opt.key64, look_idx);
    let allow = STREAM_ATTEMPTS
        .lock()
        .map(|mut map| {
            if let Some(&(last_ms, attempts)) = map.get(&dedup_key) {
                if attempts >= STREAM_MAX_ATTEMPTS
                    || now.saturating_sub(last_ms) < STREAM_RETRY_COOLDOWN_MS
                {
                    return false;
                }
                map.insert(dedup_key, (now, attempts + 1));
                true
            } else {
                map.insert(dedup_key, (now, 1));
                true
            }
        })
        .unwrap_or(false);
    if !allow {
        return false;
    }
    if let Ok(mut q) = STREAM_QUEUE.lock() {
        q.push_back(StreamReq {
            target_model_num: target_num,
            src_model_num: opt.model_num,
            src_key: opt.key64,
            look_idx,
            look_bytes,
        });
        STREAM_PENDING.store(true, Ordering::Release);
        true
    } else {
        false
    }
}

/// Drains queued async character look stream requests on the main game thread (`0x00C4_CE10`).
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

#[cfg(windows)]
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
            log("REQUEST_LOOK_ASYNC prologue mismatch — skipping stream");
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
        let id = u32::from_le_bytes([look_bytes[0], look_bytes[1], look_bytes[2], look_bytes[3]]);
        if model_num == 0 || id == 0 {
            return;
        }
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
    }
}

#[cfg(not(windows))]
fn on_every_frame_stream_inner() {
    STREAM_PENDING.store(false, Ordering::Release);
}

#[cfg(windows)]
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
        let lock: Lock = std::mem::transmute(b + RVA_LOCK);
        let unlock: Lock = std::mem::transmute(b + RVA_UNLOCK);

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

#[cfg(not(windows))]
fn read_look_pieces(_look_bytes: &[u8; 16]) -> Option<Vec<(u32, u32)>> {
    None
}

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

    let mut parts = ExtractedNpcParts::default();
    let mut missing_defs = 0usize;

    fn ingest(parts: &mut ExtractedNpcParts, raw: &[(u32, u32)], hair_only: bool) -> usize {
        let mut missing = 0usize;
        for &(item, raw_var) in raw {
            let Some(slot) = clothing::item_def_slot(item) else {
                missing += 1;
                continue;
            };
            let Some(variant) = clothing::resolve_valid_variant(item, raw_var) else {
                missing += 1;
                continue;
            };
            let dp = DesiredPiece {
                item,
                variant,
                slot,
            };
            let push_unique = |dst: &mut Vec<DesiredPiece>, p: DesiredPiece| {
                if !dst.iter().any(|x| x.slot == p.slot) {
                    dst.push(p);
                }
            };
            if hair_only {
                match slot {
                    SLOT_HAIR | SLOT_HAIRACCESSORIES => push_unique(&mut parts.hair_core, dp),
                    SLOT_HAIRCOLOR => {
                        if parts.hair_color.is_none() {
                            parts.hair_color = Some(dp);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match slot {
                SLOT_HEADS | SLOT_EYES | SLOT_TEETH | SLOT_EYECAP | SLOT_EYECAPS => {
                    push_unique(&mut parts.face_core, dp);
                }
                SLOT_BROWS | SLOT_LASHES => {
                    push_unique(&mut parts.face_brows_lashes, dp);
                }
                SLOT_SKINTONE => {
                    if parts.skin_tone.is_none() {
                        parts.skin_tone = Some(dp);
                    }
                }
                SLOT_HAIR | SLOT_HAIRACCESSORIES => {
                    push_unique(&mut parts.hair_core, dp);
                }
                SLOT_HAIRCOLOR => {
                    if parts.hair_color.is_none() {
                        parts.hair_color = Some(dp);
                    }
                }
                _ => {}
            }
        }
        missing
    }

    missing_defs += ingest(&mut parts, &raw0, false);

    if missing_defs > 0 && !parts.has_face() {
        return ExtractOutcome::StillStreaming;
    }

    // Strict rig check (`fr1` for Lucia, `mr1` for Jason) on `SLOT_HEADS`.
    if let Some(head) = parts.face_core.iter().find(|p| p.slot == SLOT_HEADS) {
        let (found_rig, has_f, has_m) = clothing::item_def_rig_strict(head.item);
        let ok = if !found_rig {
            true
        } else if expect_male {
            has_m
        } else {
            has_f
        };
        if !ok {
            return ExtractOutcome::IncompatibleRig;
        }
    }

    if want_hair_fallback && !parts.has_hair() {
        if let Some((look1_bytes, id1, under1)) = default_look_of(model_num, 1) {
            if (filed == 0 || under1 == filed) && id1 != id0 {
                let Some(raw1) = read_look_pieces(&look1_bytes) else {
                    return ExtractOutcome::StillStreaming;
                };
                if !raw1.is_empty() {
                    let _ = ingest(&mut parts, &raw1, true);
                }
            }
        }
        parts.checked_look1 = true;
    }

    parts.complete = missing_defs == 0;
    ExtractOutcome::Ready(parts)
}

fn capture_stock_if_needed(st: &mut EngineState, protag: Protag, worn_list: &[WornPiece]) {
    let snap = &mut st.stock[protag.index()];
    if snap.captured || worn_list.is_empty() {
        return;
    }
    let has_head = worn_list.iter().any(|w| w.slot == SLOT_HEADS);
    if !has_head {
        return;
    }
    for w in worn_list {
        let dp = DesiredPiece {
            item: w.item,
            variant: if w.variant == 0 {
                BASE_VARIANT
            } else {
                w.variant
            },
            slot: w.slot,
        };
        match w.slot {
            SLOT_HEADS | SLOT_EYES | SLOT_TEETH | SLOT_EYECAP | SLOT_EYECAPS | SLOT_BROWS
            | SLOT_LASHES | SLOT_SKINTONE => snap.face_pieces.push(dp),
            SLOT_HAIR | SLOT_HAIRCOLOR | SLOT_HAIRACCESSORIES => snap.hair_pieces.push(dp),
            SLOT_BEARD | SLOT_BEARDCOLOR => snap.beard_pieces.push(dp),
            _ => {}
        }
    }
    snap.captured = true;
    log(&format!(
        "captured stock snapshot for {} (face={}, hair={}, beard={})",
        protag.label(),
        snap.face_pieces.len(),
        snap.hair_pieces.len(),
        snap.beard_pieces.len()
    ));
}

fn invalidate_caches_on_reload(st: &mut EngineState) {
    st.parts_cache.clear();
    st.incompatible_keys.clear();
    if let Ok(mut m) = STREAM_ATTEMPTS.lock() {
        m.clear();
    }
    if let Ok(mut q) = STREAM_QUEUE.lock() {
        q.clear();
    }
    STREAM_PENDING.store(false, Ordering::Release);
    log("cleared streaming and parts cache after reload/eviction");
}

fn ensure_npc_parts_ready(
    st: &mut EngineState,
    protag: Protag,
    key64: u64,
    want_hair: bool,
    now: u64,
) -> Option<ExtractedNpcParts> {
    if key64 == 0 || st.incompatible_keys.contains(&key64) {
        return None;
    }
    if let Some(cached) = st.parts_cache.get(&key64) {
        let valid = cached
            .face_core
            .iter()
            .chain(cached.hair_core.iter())
            .all(|p| clothing::item_def_exists(p.item));
        if valid && (!want_hair || cached.has_hair() || cached.checked_look1) {
            return Some(cached.clone());
        }
        st.parts_cache.remove(&key64);
    }

    let opt = st
        .roster(protag)
        .iter()
        .find(|o| o.key64 == key64)
        .cloned()?;
    if opt.model_num == 0 {
        return None;
    }

    match extract_parts_from_model(opt.model_num, opt.filed_hash, protag.is_male(), want_hair) {
        ExtractOutcome::Ready(parts) => {
            if want_hair && !parts.has_hair() && !parts.checked_look1 {
                queue_stream_for_option(protag, &opt, 1, now);
            }
            st.parts_cache.insert(key64, parts.clone());
            Some(parts)
        }
        ExtractOutcome::StillStreaming => {
            queue_stream_for_option(protag, &opt, 0, now);
            if want_hair {
                queue_stream_for_option(protag, &opt, 1, now);
            }
            None
        }
        ExtractOutcome::IncompatibleRig => {
            st.incompatible_keys.insert(key64);
            None
        }
    }
}

/// Main script-thread tick (called under `RVA_NATIVES_LOCK` every ~150 ms).
pub fn tick_script_thread_locked(player_ped: usize) {
    let Some(protag) = rva::identify_protag(player_ped) else {
        return;
    };
    let now = now_ms();
    let worn_list = clothing::worn(player_ped);
    if worn_list.is_empty() {
        return;
    }

    let plan = {
        let Ok(mut st) = STATE.lock() else { return };
        ensure_live_catalog_inner(&mut st);

        // Detect save reload / ped recreation
        if st.last_player_ped != 0 && st.last_player_ped != player_ped {
            if st.last_protag == Some(protag) {
                invalidate_caches_on_reload(&mut st);
                st.stock[protag.index()] = StockSnapshot::default();
            }
            if st.config.enabled && st.config.persist_across_reloads {
                st.dirty[protag.index()] = true;
            }
        }
        st.last_player_ped = player_ped;
        st.last_protag = Some(protag);

        capture_stock_if_needed(&mut st, protag, &worn_list);

        // Periodically detect evicted packs after save reload even if ped pointer reused
        if now.saturating_sub(LAST_SAVE_RELOAD_CHECK_MS.load(Ordering::Relaxed)) >= 2000 {
            LAST_SAVE_RELOAD_CHECK_MS.store(now, Ordering::Release);
            let cfg = st.config.for_protag(protag).clone();
            if st.config.enabled && st.config.persist_across_reloads && !cfg.is_stock() {
                st.dirty[protag.index()] = true;
            }
        }

        if !st.dirty[protag.index()]
            || now.saturating_sub(st.last_apply_ms[protag.index()]) < APPLY_COOLDOWN_MS
        {
            return;
        }

        let enabled = st.config.enabled;
        let cfg = st.config.for_protag(protag).clone();
        let mut desired: Vec<DesiredPiece> = Vec::new();
        let mut clear_slots: Vec<u32> = Vec::new();
        let mut waiting_on_stream = false;

        // 1. Face channel
        if enabled && cfg.face_key != 0 {
            if let Some(parts) = ensure_npc_parts_ready(&mut st, protag, cfg.face_key, false, now) {
                if parts.has_face() {
                    desired.extend(parts.face_core.iter().copied());
                    // Ensure stock eyecaps/brows/lashes if donor lacks them (prevents sticky artifacts)
                    let has_eyecap = parts
                        .face_core
                        .iter()
                        .any(|p| matches!(p.slot, SLOT_EYECAP | SLOT_EYECAPS));
                    if !has_eyecap {
                        let stock_ec = if protag.is_male() {
                            ITEM_MR1_EYECAPS_STOCK
                        } else {
                            ITEM_FR1_EYECAPS_STOCK
                        };
                        if let Some(v) = clothing::resolve_valid_variant(stock_ec, BASE_VARIANT) {
                            desired.push(DesiredPiece {
                                item: stock_ec,
                                variant: v,
                                slot: SLOT_EYECAPS,
                            });
                        }
                    }
                    let mut has_brows = false;
                    let mut has_lashes = false;
                    for p in &parts.face_brows_lashes {
                        if p.slot == SLOT_BROWS {
                            has_brows = true;
                        } else if p.slot == SLOT_LASHES {
                            has_lashes = true;
                        }
                        desired.push(*p);
                    }
                    if !has_brows {
                        let sb = if protag.is_male() {
                            ITEM_JASON_BROWS_STOCK
                        } else {
                            ITEM_LUCIA_BROWS_STOCK
                        };
                        if let Some(v) = clothing::resolve_valid_variant(sb, BASE_VARIANT) {
                            desired.push(DesiredPiece {
                                item: sb,
                                variant: v,
                                slot: SLOT_BROWS,
                            });
                        }
                    }
                    if !has_lashes {
                        let sl = if protag.is_male() {
                            ITEM_JASON_LASHES_STOCK
                        } else {
                            ITEM_LUCIA_LASHES_STOCK
                        };
                        if let Some(v) = clothing::resolve_valid_variant(sl, BASE_VARIANT) {
                            desired.push(DesiredPiece {
                                item: sl,
                                variant: v,
                                slot: SLOT_LASHES,
                            });
                        }
                    }
                    if cfg.auto_skin_tone {
                        if let Some(sk) = parts.skin_tone {
                            desired.push(sk);
                        }
                    }
                }
            } else if !st.incompatible_keys.contains(&cfg.face_key) {
                waiting_on_stream = true;
            }
        } else if st.pending_stock_face[protag.index()] {
            let snap = &st.stock[protag.index()];
            if snap.captured {
                desired.extend(snap.face_pieces.iter().copied());
            }
            st.pending_stock_face[protag.index()] = false;
        }

        // 2. Hair channel
        let mut donor_hair_color: Option<DesiredPiece> = None;
        if enabled && cfg.hair_source != HairSource::Stock {
            if cfg.hair_source.is_npc_source() && cfg.hair_npc_key != 0 {
                if let Some(parts) =
                    ensure_npc_parts_ready(&mut st, protag, cfg.hair_npc_key, true, now)
                {
                    if parts.has_hair() {
                        desired.extend(parts.hair_core.iter().copied());
                        donor_hair_color = parts.hair_color;
                        if !parts
                            .hair_core
                            .iter()
                            .any(|p| p.slot == SLOT_HAIRACCESSORIES)
                        {
                            clear_slots.push(SLOT_HAIRACCESSORIES);
                        }
                    }
                } else if !st.incompatible_keys.contains(&cfg.hair_npc_key) {
                    waiting_on_stream = true;
                }
            } else if cfg.hair_item != 0 {
                if let Some(var) = clothing::resolve_valid_variant(cfg.hair_item, BASE_VARIANT) {
                    desired.push(DesiredPiece {
                        item: cfg.hair_item,
                        variant: var,
                        slot: SLOT_HAIR,
                    });
                    clear_slots.push(SLOT_HAIRACCESSORIES);
                }
            }
        } else if st.pending_stock_hair[protag.index()] {
            let snap = &st.stock[protag.index()];
            if snap.captured {
                desired.extend(snap.hair_pieces.iter().copied());
                if !snap
                    .hair_pieces
                    .iter()
                    .any(|p| p.slot == SLOT_HAIRACCESSORIES)
                {
                    clear_slots.push(SLOT_HAIRACCESSORIES);
                }
            }
            st.pending_stock_hair[protag.index()] = false;
        }

        // 3. Hair color override (explicit choice takes priority over donor color)
        if enabled && cfg.hair_color_item != 0 {
            if let Some(var) = clothing::resolve_valid_variant(cfg.hair_color_item, BASE_VARIANT) {
                desired.push(DesiredPiece {
                    item: cfg.hair_color_item,
                    variant: var,
                    slot: SLOT_HAIRCOLOR,
                });
            }
        } else if let Some(hc) = donor_hair_color {
            desired.push(hc);
        }

        // 4. Jason Beard & Beard Color
        if protag == Protag::Jason {
            if enabled && cfg.beard_source != BeardSource::Stock && cfg.beard_item != 0 {
                if let Some(var) = clothing::resolve_valid_variant(cfg.beard_item, BASE_VARIANT) {
                    desired.push(DesiredPiece {
                        item: cfg.beard_item,
                        variant: var,
                        slot: SLOT_BEARD,
                    });
                }
            } else if st.pending_stock_beard[protag.index()] {
                let snap = &st.stock[protag.index()];
                if snap.captured {
                    desired.extend(snap.beard_pieces.iter().copied());
                }
                st.pending_stock_beard[protag.index()] = false;
            }

            if enabled && cfg.beard_color_item != 0 {
                if let Some(var) =
                    clothing::resolve_valid_variant(cfg.beard_color_item, BASE_VARIANT)
                {
                    desired.push(DesiredPiece {
                        item: cfg.beard_color_item,
                        variant: var,
                        slot: SLOT_BEARDCOLOR,
                    });
                }
            }
        }

        st.last_apply_ms[protag.index()] = now;
        if !waiting_on_stream {
            st.dirty[protag.index()] = false;
        }
        (desired, clear_slots)
    };

    let (desired, clear_slots) = plan;
    if desired.is_empty() && clear_slots.is_empty() {
        return;
    }

    // Apply atomically to the live player ped AND any nearby Safehouse Wardrobe 3D preview clone ped.
    for ped in rva::target_peds_for_protag(player_ped, protag) {
        let cur = if ped == player_ped {
            worn_list.clone()
        } else {
            clothing::worn(ped)
        };
        let steps = clothing::plan_swap_steps(&cur, &desired, &clear_slots);
        if !steps.is_empty() {
            if let Err(code) = clothing::put_pieces_atomic(ped, &steps) {
                log(&format!(
                    "put_pieces_atomic(ped={ped:#x}, steps={}) failed: err={code}",
                    steps.len()
                ));
                if let Ok(mut st) = STATE.lock() {
                    st.dirty[protag.index()] = true;
                }
            }
        }
    }
}

/// Marks a protagonist dirty so the next script tick immediately pushes changes to live + preview peds.
pub fn request_apply(protag: Protag) {
    if let Ok(mut st) = STATE.lock() {
        st.dirty[protag.index()] = true;
        st.last_apply_ms[protag.index()] = 0;
    }
}
