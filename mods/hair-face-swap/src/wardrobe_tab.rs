//! Native Safehouse Wardrobe `"Hair & Face"` Tab (`SHOP_MENU`, `0x4CE0_2008`).
//!
//! Injects a clean, flat `"Hair & Face"` tab (`0xBEBE_A000..=0xBEBE_A3FF`, strictly disjoint from
//! `undress-wardrobe`'s `0xBEBE_3000..`, `VISF`'s `0xBEBE_6000..`, `custom-radio`'s `0xBEBE_7000..`,
//! `lucia_emotes`' `0xBEBE_8000..`, and `vi-body`'s `0xBEBE_9000..`) into BOTH Lucia's
//! (`0xD1F7_F979`) and Jason's (`0x5843_69CB`) Safehouse Wardrobe (and Car Trunk Wardrobe).
//!
//! Controls inside the `"Hair & Face"` tab (with full native 3D camera rotation & zoom):
//! - Up / Down: focus any row
//! - Left / Right (`ADJUST_STEPPER` / `Cycle`): step backward / forward with instant live 3D preview
//! - Select (`A` / `Enter`): step forward (or reset on `Reset to Stock`)

#![allow(dead_code)]

use std::cell::Cell;
#[cfg(windows)]
use std::ffi::{c_char, c_void};
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::clothing;
#[cfg(windows)]
use crate::detour;
use crate::persist::{BeardSource, FaceGroup, HairSource};
use crate::rva::{self, Protag, base, is_valid_ptr, joaat_lower, joaat_raw, rd};
#[cfg(windows)]
use crate::rva::{
    ENTRY_TEXT_LOOKUP, ENTRY_UNLOCK, RVA_LOCK, RVA_NATIVES_LOCK, RVA_TEXT_LOOKUP, RVA_UNLOCK, log,
    now_ms,
};
use crate::swap_engine;

// Verified 1.0.2.1 Safehouse Wardrobe / SHOP_MENU RVAs & prologues
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_CAT_FIND_ROOT: usize = 0x05EB_BD30;
const RVA_CAT_SUBCATS: usize = 0x03E9_B500;
const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
const RVA_UI_MGR_PTR: usize = 0x09E2_4DA8;
const RVA_UI_LIST_CHANGED: usize = 0x044D_1230;
const RVA_UI_LIST_ADD: usize = 0x044D_13A0;
const RVA_UI_LIST_REFRESH: usize = 0x044D_14C0;
const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;

const SUBCATS_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const PUSH_EVENT_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const UI_LIST_CHANGED_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55];
const UI_LIST_OP_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const UI_REFRESH_ENTRY: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];

const SHOP_ROOT: u32 = 0x37A2_5411;
const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;
const NODE_WARDROBE: u32 = 0x8B4A_FEEF;
const NODE_OUTFITS: u32 = 0x0EBA_FD9B;
const NODE_ONE_PIECES: u32 = 0xA907_7E07;
const NODE_TOPS: u32 = 0xF037_FB2C;
const NODE_ACCESSORIES: u32 = 0x022D_877B;

const CHAN_SHOP_MENU: u32 = 0x4CE0_2008;
const EV_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
const EV_TAB_NEXT: u32 = 0x29EB_385C;
const EV_TAB_PREV: u32 = 0xD4E9_057D;
const TAB_GROUP_ID: u32 = 0x26D9_6F23;

const HK_SELECT_LO: u32 = 0xAE6E_6837;
const HK_SELECT_KEPT: u32 = 0x8D53_25BC;
const HK_BACK_LO: u32 = 0x32CE_DAF3;
const HK_BACK_KEPT: u32 = 0xD27D_430A;
const HK_EXIT_LO: u32 = 0x728E_4B44;
const HK_EXIT_KEPT: u32 = 0x7D8F_BFBA;
const HK_ADJUST_STEPPER_LO: u32 = joaat_lower(b"ADJUST_STEPPER");
const HK_ADJUST_STEPPER_RAW: u32 = joaat_raw(b"ADJUST_STEPPER");
const HK_CYCLE_LO: u32 = joaat_lower(b"Cycle");
const HK_CYCLE_RAW: u32 = joaat_raw(b"Cycle");

// Disjoint custom label/node namespace: `0xBEBE_A000..=0xBEBE_A3FF`
const LOCAL_TEXT_BASE: u32 = 0xBEBE_A000;
const LOCAL_TEXT_MASK: u32 = 0xFFFF_FC00;
const LOCAL_TEXT_SLOT_MASK: u32 = 0x03FF;
const LOCAL_TEXT_SLOTS: usize = 1024;
const LOCAL_TEXT_STRIDE: usize = 128;

pub const TXT_TAB_HAIR_FACE: u32 = 0xBEBE_A000;
const TXT_ROW_BASE_A: u32 = 0xBEBE_A100;
const TXT_ROW_BASE_B: u32 = 0xBEBE_A200;
const MAX_ROWS: usize = 16;
const STUDIO_VISIBILITY_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabRow {
    FaceGroup,
    Face,
    HairSource,
    Hairstyle,
    HairColor,
    BeardSource,
    Beard,
    BeardColor,
    AutoSkinTone,
    ResetToStock,
}

pub const LUCIA_ROWS: &[TabRow] = &[
    TabRow::FaceGroup,
    TabRow::Face,
    TabRow::HairSource,
    TabRow::Hairstyle,
    TabRow::HairColor,
    TabRow::AutoSkinTone,
    TabRow::ResetToStock,
];

pub const JASON_ROWS: &[TabRow] = &[
    TabRow::FaceGroup,
    TabRow::Face,
    TabRow::HairSource,
    TabRow::Hairstyle,
    TabRow::HairColor,
    TabRow::BeardSource,
    TabRow::Beard,
    TabRow::BeardColor,
    TabRow::AutoSkinTone,
    TabRow::ResetToStock,
];

#[inline]
pub fn rows_for(protag: Protag) -> &'static [TabRow] {
    match protag {
        Protag::Lucia => LUCIA_ROWS,
        Protag::Jason => JASON_ROWS,
    }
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

#[derive(Clone, Copy, Default)]
struct CatalogSlotState {
    injected: bool,
    wardrobe_node: usize,
    tab_node: usize,
    child_nodes_ptr: usize,
    child_nodes_len: usize,
    tab_idx: u32,
}

struct TreeState {
    lucia: CatalogSlotState,
    jason: CatalogSlotState,
    active_tab_idx: u32,
    total_tabs: u32,
}

impl Default for TreeState {
    fn default() -> Self {
        Self {
            lucia: CatalogSlotState::default(),
            jason: CatalogSlotState::default(),
            active_tab_idx: u32::MAX,
            total_tabs: 0,
        }
    }
}

struct SessionState {
    in_wardrobe: bool,
    on_our_tab: bool,
    cur_tab: u32,
    focused_idx: usize,
    active_protag: Protag,
    last_tab_switch_ms: u64,
    last_step_ms: u64,
    wardrobe_opened_ms: u64,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            in_wardrobe: false,
            on_our_tab: false,
            cur_tab: 0,
            focused_idx: 0,
            active_protag: Protag::Lucia,
            last_tab_switch_ms: 0,
            last_step_ms: 0,
            wardrobe_opened_ms: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct LiveShopItem {
    root_hash: u32,
    addr: usize,
    expected_hdr: u64,
    word_mask: u64,
    list_obj: usize,
    list_index: u32,
}

const fn empty_live_item() -> LiveShopItem {
    LiveShopItem {
        root_hash: 0,
        addr: 0,
        expected_hdr: 0,
        word_mask: 0,
        list_obj: 0,
        list_index: u32::MAX,
    }
}

static ORIG_TEXT_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static ORIG_SUBCATS: AtomicUsize = AtomicUsize::new(0);
static ORIG_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_LIST_CHANGED: AtomicUsize = AtomicUsize::new(0);
static ORIG_LIST_ADD: AtomicUsize = AtomicUsize::new(0);
static ORIG_LIST_REFRESH: AtomicUsize = AtomicUsize::new(0);

static HAVE_REFRESH_FIELD: AtomicBool = AtomicBool::new(false);
static HAVE_REFRESH_OBJECT: AtomicBool = AtomicBool::new(false);
static HAVE_LIST_CHANGED: AtomicBool = AtomicBool::new(false);
static HAVE_NATIVES_UNLOCK: AtomicBool = AtomicBool::new(false);

static IN_WARDROBE: AtomicBool = AtomicBool::new(false);
static LAST_CATALOG: AtomicU32 = AtomicU32::new(0);
static SHOP_CTX: AtomicUsize = AtomicUsize::new(0);
static NEED_REDRAW: AtomicBool = AtomicBool::new(false);
static LAST_RESCAN_MS: AtomicU64 = AtomicU64::new(0);

static TREE: LazyLock<Mutex<TreeState>> = LazyLock::new(|| Mutex::new(TreeState::default()));
static SESSION: LazyLock<Mutex<SessionState>> =
    LazyLock::new(|| Mutex::new(SessionState::default()));
static LIVE_ITEMS: LazyLock<Mutex<[LiveShopItem; MAX_ROWS]>> =
    LazyLock::new(|| Mutex::new([empty_live_item(); MAX_ROWS]));
static LAST_ROW_TEXT: LazyLock<Mutex<Vec<String>>> =
    LazyLock::new(|| Mutex::new(vec![String::new(); MAX_ROWS]));

static ROW_HASH: [AtomicU32; MAX_ROWS] = [const { AtomicU32::new(0) }; MAX_ROWS];
static ROW_DIRTY: [AtomicBool; MAX_ROWS] = [const { AtomicBool::new(false) }; MAX_ROWS];

static LOCAL_TEXT_BUF: LazyLock<usize> = LazyLock::new(|| {
    let v: &'static mut [u8] =
        Box::leak(vec![0u8; LOCAL_TEXT_SLOTS * LOCAL_TEXT_STRIDE].into_boxed_slice());
    v.as_mut_ptr() as usize
});
static LOCAL_TEXT_READY: [AtomicBool; LOCAL_TEXT_SLOTS] =
    [const { AtomicBool::new(false) }; LOCAL_TEXT_SLOTS];

thread_local! {
    static IN_FLUSH_REDRAW: Cell<bool> = const { Cell::new(false) };
    static IN_OUR_REFRESH: Cell<bool> = const { Cell::new(false) };
}

fn set_local_label(hash: u32, text: &str) {
    if (hash & LOCAL_TEXT_MASK) != LOCAL_TEXT_BASE {
        return;
    }
    let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
    let dst_base = (*LOCAL_TEXT_BUF) + slot * LOCAL_TEXT_STRIDE;
    let bytes = text.as_bytes();
    let n = bytes.len().min(LOCAL_TEXT_STRIDE - 1);
    unsafe {
        let p = dst_base as *mut u8;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, n);
        p.add(n).write(0);
    }
    LOCAL_TEXT_READY[slot].store(true, Ordering::Release);
}

#[inline]
const fn is_wardrobe_catalog(catalog: u32) -> bool {
    matches!(catalog, CAT_WARDROBE_LUCIA | CAT_WARDROBE_JASON)
}

#[inline]
const fn row_index_for_hash(h: u32) -> Option<usize> {
    let n = MAX_ROWS as u32;
    if h >= TXT_ROW_BASE_A && h < TXT_ROW_BASE_A + n {
        Some((h - TXT_ROW_BASE_A) as usize)
    } else if h >= TXT_ROW_BASE_B && h < TXT_ROW_BASE_B + n {
        Some((h - TXT_ROW_BASE_B) as usize)
    } else {
        None
    }
}

pub fn format_row_label(protag: Protag, row: TabRow) -> String {
    let cfg = swap_engine::config_for(protag);
    match row {
        TabRow::FaceGroup => format!(
            "Face Group: {} ({}/{})",
            cfg.face_group.label(),
            cfg.face_group.index() + 1,
            FaceGroup::ALL.len()
        ),
        TabRow::Face => {
            let labels = swap_engine::face_labels(protag);
            let idx = swap_engine::current_face_index(protag).min(labels.len().saturating_sub(1));
            let name = labels.get(idx).map(|s| s.as_str()).unwrap_or("Stock");
            format!("Character Face: {name} ({}/{})", idx + 1, labels.len().max(1))
        }
        TabRow::HairSource => format!(
            "Hair Source: {} ({}/{})",
            cfg.hair_source.label(),
            cfg.hair_source.index() + 1,
            HairSource::ALL.len()
        ),
        TabRow::Hairstyle => {
            let labels = swap_engine::hair_labels(protag);
            let idx = swap_engine::current_hair_index(protag).min(labels.len().saturating_sub(1));
            let name = labels.get(idx).map(|s| s.as_str()).unwrap_or("Stock");
            format!("Hairstyle: {name} ({}/{})", idx + 1, labels.len().max(1))
        }
        TabRow::HairColor => {
            let labels = swap_engine::hair_color_labels(protag);
            let idx = swap_engine::current_hair_color_index(protag)
                .min(labels.len().saturating_sub(1));
            let name = labels
                .get(idx)
                .map(|s| s.as_str())
                .unwrap_or("Donor Default");
            format!("Hair Color: {name} ({}/{})", idx + 1, labels.len().max(1))
        }
        TabRow::BeardSource => format!(
            "Facial Hair Source: {} ({}/{})",
            cfg.beard_source.label(),
            cfg.beard_source.index() + 1,
            BeardSource::ALL.len()
        ),
        TabRow::Beard => {
            let labels = swap_engine::beard_labels();
            let idx = swap_engine::current_beard_index().min(labels.len().saturating_sub(1));
            let name = labels.get(idx).map(|s| s.as_str()).unwrap_or("Stock");
            format!("Facial Hair: {name} ({}/{})", idx + 1, labels.len().max(1))
        }
        TabRow::BeardColor => {
            let labels = swap_engine::beard_color_labels();
            let idx = swap_engine::current_beard_color_index().min(labels.len().saturating_sub(1));
            let name = labels.get(idx).map(|s| s.as_str()).unwrap_or("Default");
            format!(
                "Facial Hair Color: {name} ({}/{})",
                idx + 1,
                labels.len().max(1)
            )
        }
        TabRow::AutoSkinTone => format!(
            "Auto-Match Skin Tone: {}",
            if cfg.auto_skin_tone { "On" } else { "Off" }
        ),
        TabRow::ResetToStock => format!("Reset {} Face & Hair to Stock", protag.label()),
    }
}

fn wrap_step(cur: usize, len: usize, delta: i32) -> usize {
    if len <= 1 {
        return 0;
    }
    if delta < 0 {
        (cur + len - 1) % len
    } else {
        (cur + 1) % len
    }
}

pub fn step_row_action(protag: Protag, row: TabRow, delta: i32) {
    let cfg = swap_engine::config_for(protag);
    match row {
        TabRow::FaceGroup => {
            let next = wrap_step(cfg.face_group.index(), FaceGroup::ALL.len(), delta);
            swap_engine::set_face_group(protag, FaceGroup::from_index(next));
        }
        TabRow::Face => {
            let len = swap_engine::face_labels(protag).len();
            let cur = swap_engine::current_face_index(protag);
            let next = wrap_step(cur, len, delta);
            swap_engine::select_face_index(protag, next);
        }
        TabRow::HairSource => {
            let next = wrap_step(cfg.hair_source.index(), HairSource::ALL.len(), delta);
            swap_engine::set_hair_source(protag, HairSource::from_index(next));
        }
        TabRow::Hairstyle => {
            let len = swap_engine::hair_labels(protag).len();
            let cur = swap_engine::current_hair_index(protag);
            let next = wrap_step(cur, len, delta);
            swap_engine::select_hair_index(protag, next);
        }
        TabRow::HairColor => {
            let len = swap_engine::hair_color_labels(protag).len();
            let cur = swap_engine::current_hair_color_index(protag);
            let next = wrap_step(cur, len, delta);
            swap_engine::select_hair_color_index(protag, next);
        }
        TabRow::BeardSource => {
            let next = wrap_step(cfg.beard_source.index(), BeardSource::ALL.len(), delta);
            swap_engine::set_beard_source(BeardSource::from_index(next));
        }
        TabRow::Beard => {
            let len = swap_engine::beard_labels().len();
            let cur = swap_engine::current_beard_index();
            let next = wrap_step(cur, len, delta);
            swap_engine::select_beard_index(next);
        }
        TabRow::BeardColor => {
            let len = swap_engine::beard_color_labels().len();
            let cur = swap_engine::current_beard_color_index();
            let next = wrap_step(cur, len, delta);
            swap_engine::select_beard_color_index(next);
        }
        TabRow::AutoSkinTone => {
            swap_engine::set_auto_skin_tone(protag, !cfg.auto_skin_tone);
        }
        TabRow::ResetToStock => {
            swap_engine::reset_protag_to_stock(protag);
        }
    }
    swap_engine::request_apply(protag);
    refresh_all_labels();
}

pub fn refresh_all_labels() {
    set_local_label(TXT_TAB_HAIR_FACE, "Hair & Face");
    let (on_our_tab, protag) = SESSION
        .lock()
        .map(|s| (s.on_our_tab, s.active_protag))
        .unwrap_or((false, Protag::Lucia));

    let rows = rows_for(protag);
    let mut last_texts = LAST_ROW_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if last_texts.len() != MAX_ROWS {
        last_texts.resize(MAX_ROWS, String::new());
    }

    let mut any_changed = false;
    for (i, &row) in rows.iter().enumerate() {
        let lbl = format_row_label(protag, row);
        let ha = TXT_ROW_BASE_A + i as u32;
        let hb = TXT_ROW_BASE_B + i as u32;
        if !on_our_tab || last_texts[i].is_empty() {
            set_local_label(ha, &lbl);
            set_local_label(hb, &lbl);
            ROW_HASH[i].store(ha, Ordering::Release);
            ROW_DIRTY[i].store(false, Ordering::Release);
            last_texts[i] = lbl;
        } else if last_texts[i] != lbl {
            ROW_DIRTY[i].store(true, Ordering::Release);
            last_texts[i] = lbl;
            any_changed = true;
        }
    }
    for i in rows.len()..MAX_ROWS {
        ROW_DIRTY[i].store(false, Ordering::Release);
        if !on_our_tab {
            last_texts[i].clear();
        }
    }
    if any_changed {
        NEED_REDRAW.store(true, Ordering::Release);
    }
}

// =================================================================================================
// Windows `1.0.2.1` Safehouse Wardrobe Injection & Live Scaleform Redraw
// =================================================================================================

#[cfg(windows)]
fn current_script_ctx() -> usize {
    let idx = rva::TLS_INDEX.load(Ordering::Acquire);
    if idx == u32::MAX {
        return 0;
    }
    let tls_arr: usize;
    unsafe {
        std::arch::asm!(
            "mov {}, qword ptr gs:[0x58]",
            out(reg) tls_arr,
            options(nostack, readonly, preserves_flags)
        );
    }
    if tls_arr == 0 {
        return 0;
    }
    let tb = rd::<usize>(tls_arr + (idx as usize) * 8).unwrap_or(0);
    if tb == 0 {
        0
    } else {
        rd::<usize>(tb + 0x1470).unwrap_or(0)
    }
}

#[cfg(not(windows))]
fn current_script_ctx() -> usize {
    0
}

fn active_player_protag() -> Protag {
    rva::player_ped()
        .and_then(rva::identify_protag)
        .unwrap_or(Protag::Lucia)
}

fn read_path(path_arr: usize) -> (usize, [u32; 4]) {
    let mut elems = [0u32; 4];
    if !is_valid_ptr(path_arr) {
        return (0, elems);
    }
    let count = rd::<u32>(path_arr).unwrap_or(0).min(4) as usize;
    let ptr = rd::<usize>(path_arr + 8).unwrap_or(0);
    if count == 0 || !is_valid_ptr(ptr) {
        return (0, elems);
    }
    for i in 0..count {
        elems[i] = rd::<u32>(ptr + i * 4).unwrap_or(0);
    }
    (count, elems)
}

fn find_leaf_meta(node_ptr: usize, depth: usize) -> Option<[u8; 13]> {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return None;
    }
    let num_items = rd::<u16>(node_ptr + 0x30).unwrap_or(0);
    if num_items > 0 {
        return rd::<[u8; 13]>(node_ptr + 4);
    }
    let kids = rd::<usize>(node_ptr + 0x18).unwrap_or(0);
    let nkids = rd::<u16>(node_ptr + 0x20).unwrap_or(0) as usize;
    if is_valid_ptr(kids) && nkids > 0 {
        for i in 0..nkids.min(32) {
            if let Some(child) = rd::<usize>(kids + i * 8) {
                if let Some(m) = find_leaf_meta(child, depth + 1) {
                    return Some(m);
                }
            }
        }
    }
    None
}

fn collect_visibility_refs(
    node_ptr: usize,
    depth: usize,
    worn_items: &[u32],
    prioritized: &mut Vec<[u8; 0x18]>,
    fallback: &mut Vec<[u8; 0x18]>,
    fb_cap: usize,
) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let node_hash = rd::<u32>(node_ptr).unwrap_or(0);
    // Skip synthetic tabs from other BBC mods or ourselves
    if (node_hash & 0xFFFF_0000) == 0xBEBE_0000 {
        return;
    }
    let items_ptr = rd::<usize>(node_ptr + 0x28).unwrap_or(0);
    let num_items = rd::<u16>(node_ptr + 0x30).unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        if !worn_items.is_empty() && prioritized.len() < STUDIO_VISIBILITY_LIMIT {
            for i in 0..num_items.min(2048) {
                if let Some(raw) = rd::<[u8; 0x18]>(items_ptr + i * 0x18) {
                    let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                    if (worn_items.contains(&h0) || worn_items.contains(&h1))
                        && !prioritized.contains(&raw)
                    {
                        prioritized.push(raw);
                        if prioritized.len() >= STUDIO_VISIBILITY_LIMIT {
                            break;
                        }
                    }
                }
            }
        }
        if fallback.len() < fb_cap {
            let take = num_items.min(6);
            for i in 0..take {
                if fallback.len() >= fb_cap {
                    break;
                }
                if let Some(raw) = rd::<[u8; 0x18]>(items_ptr + i * 0x18) {
                    if !fallback.contains(&raw) {
                        fallback.push(raw);
                    }
                }
            }
        }
    }
    let kids_ptr = rd::<usize>(node_ptr + 0x18).unwrap_or(0);
    let num_kids = rd::<u16>(node_ptr + 0x20).unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = rd::<usize>(kids_ptr + i * 8) {
                collect_visibility_refs(
                    child,
                    depth + 1,
                    worn_items,
                    prioritized,
                    fallback,
                    fb_cap,
                );
            }
        }
    }
}

fn build_visibility_pool(wardrobe_ptr: usize, w_kids: usize, w_num: usize) -> Vec<[u8; 0x18]> {
    let worn_items: Vec<u32> = rva::player_ped()
        .map(|p| clothing::worn(p).into_iter().map(|w| w.item).collect())
        .unwrap_or_default();
    let mut prioritized = Vec::new();
    let mut fallback = Vec::new();
    for i in 0..w_num.min(64) {
        if let Some(child) = rd::<usize>(w_kids + i * 8) {
            let h = rd::<u32>(child).unwrap_or(0);
            if matches!(h, NODE_OUTFITS | NODE_ONE_PIECES | NODE_ACCESSORIES)
                || (h & 0xFFFF_0000) == 0xBEBE_0000
            {
                continue;
            }
            collect_visibility_refs(child, 1, &worn_items, &mut prioritized, &mut fallback, 128);
        }
    }
    if prioritized.is_empty() && fallback.is_empty() {
        collect_visibility_refs(
            wardrobe_ptr,
            0,
            &worn_items,
            &mut prioritized,
            &mut fallback,
            128,
        );
    }
    let mut pool = prioritized;
    for r in fallback {
        if pool.len() >= STUDIO_VISIBILITY_LIMIT {
            break;
        }
        if !pool.contains(&r) {
            pool.push(r);
        }
    }
    pool.truncate(STUDIO_VISIBILITY_LIMIT);
    pool
}

#[cfg(windows)]
fn inject_tab_into_catalog(catalog: u32) {
    let b = base();
    if b == 0 {
        return;
    }
    let is_male_root = catalog == CAT_WARDROBE_JASON;
    let existing = TREE
        .lock()
        .map(|t| if is_male_root { t.jason } else { t.lucia })
        .unwrap_or_default();

    // If already injected, re-verify tab index (in case another mod appended a tab)
    if existing.injected && is_valid_ptr(existing.wardrobe_node) {
        let w_kids = rd::<usize>(existing.wardrobe_node + 0x18).unwrap_or(0);
        let w_num = rd::<u16>(existing.wardrobe_node + 0x20).unwrap_or(0) as usize;
        if is_valid_ptr(w_kids) && w_num > 0 && w_num <= 64 {
            let mut found_idx = u32::MAX;
            for i in 0..w_num {
                if let Some(c) = rd::<usize>(w_kids + i * 8) {
                    if rd::<u32>(c) == Some(TXT_TAB_HAIR_FACE) {
                        found_idx = i as u32;
                        break;
                    }
                }
            }
            if found_idx != u32::MAX {
                if let Ok(mut t) = TREE.lock() {
                    if is_male_root {
                        t.jason.tab_idx = found_idx;
                    } else {
                        t.lucia.tab_idx = found_idx;
                    }
                    t.active_tab_idx = found_idx;
                    t.total_tabs = w_num as u32;
                }
                return;
            }
            // Another mod rebuilt wn.kids — append our tab_node back
            if is_valid_ptr(existing.tab_node) {
                let mut rebuilt: Vec<*mut CatalogNode> = Vec::with_capacity(w_num + 1);
                for i in 0..w_num {
                    if let Some(p) = rd::<usize>(w_kids + i * 8) {
                        rebuilt.push(p as *mut CatalogNode);
                    }
                }
                let new_idx = rebuilt.len() as u32;
                rebuilt.push(existing.tab_node as *mut CatalogNode);
                let new_len = rebuilt.len() as u16;
                let leaked: &'static mut [*mut CatalogNode] =
                    Box::leak(rebuilt.into_boxed_slice());
                unsafe {
                    let wn = &mut *(existing.wardrobe_node as *mut CatalogNode);
                    wn.kids = leaked.as_mut_ptr();
                    wn.num_kids = new_len;
                    wn.cap_kids = new_len;
                }
                if let Ok(mut t) = TREE.lock() {
                    if is_male_root {
                        t.jason.tab_idx = new_idx;
                    } else {
                        t.lucia.tab_idx = new_idx;
                    }
                    t.active_tab_idx = new_idx;
                    t.total_tabs = new_len as u32;
                }
                return;
            }
        }
    }

    let find_root: extern "win64" fn(usize, u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_CAT_FIND_ROOT) };
    let root_ptr = find_root(b + RVA_CATALOG_TREE, catalog);
    if !is_valid_ptr(root_ptr) {
        return;
    }
    let root_kids = rd::<usize>(root_ptr + 0x18).unwrap_or(0);
    let root_num = rd::<u16>(root_ptr + 0x20).unwrap_or(0) as usize;
    if !is_valid_ptr(root_kids) || root_num == 0 {
        return;
    }
    let mut wardrobe_ptr = 0usize;
    for i in 0..root_num.min(64) {
        if let Some(child) = rd::<usize>(root_kids + i * 8) {
            if rd::<u32>(child) == Some(NODE_WARDROBE) {
                wardrobe_ptr = child;
                break;
            }
        }
    }
    if !is_valid_ptr(wardrobe_ptr) {
        return;
    }
    let w_kids = rd::<usize>(wardrobe_ptr + 0x18).unwrap_or(0);
    let w_num = rd::<u16>(wardrobe_ptr + 0x20).unwrap_or(0) as usize;
    if !is_valid_ptr(w_kids) || w_num == 0 || w_num > 64 {
        return;
    }

    let mut tab_meta = [0u8; 13];
    let mut leaf_meta = [0u8; 13];
    let mut donor_tab = 0usize;
    for i in 0..w_num {
        if let Some(c) = rd::<usize>(w_kids + i * 8) {
            let h = rd::<u32>(c).unwrap_or(0);
            if h == NODE_TOPS {
                donor_tab = c;
                break;
            }
            if donor_tab == 0
                && h != NODE_ONE_PIECES
                && (h & 0xFFFF_0000) != 0xBEBE_0000
                && rd::<u16>(c + 0x20).unwrap_or(0) > 0
            {
                donor_tab = c;
            }
        }
    }
    if is_valid_ptr(donor_tab) {
        tab_meta = rd::<[u8; 13]>(donor_tab + 4).unwrap_or([0; 13]);
        leaf_meta = find_leaf_meta(donor_tab, 0).unwrap_or(tab_meta);
    }

    let pool = build_visibility_pool(wardrobe_ptr, w_kids, w_num);
    if pool.is_empty() {
        return;
    }
    let pool_len = pool.len() as u16;
    let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
    let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;

    let protag = if is_male_root {
        Protag::Jason
    } else {
        Protag::Lucia
    };
    let row_count = rows_for(protag).len();

    let mut child_nodes: Vec<CatalogNode> = Vec::with_capacity(row_count);
    for i in 0..row_count {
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
    let mut child_ptrs: Vec<*mut CatalogNode> = Vec::with_capacity(row_count);
    for c in children_leaked.iter_mut() {
        child_ptrs.push(c as *mut CatalogNode);
    }
    let child_ptrs_leaked: &'static mut [*mut CatalogNode] =
        Box::leak(child_ptrs.into_boxed_slice());

    let tab_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
        hash: TXT_TAB_HAIR_FACE,
        meta: tab_meta,
        _pad0: [0; 7],
        kids: child_ptrs_leaked.as_mut_ptr(),
        num_kids: row_count as u16,
        cap_kids: row_count as u16,
        _pad1: 0,
        items: std::ptr::null_mut(),
        num_items: 0,
        cap_items: 0,
        _pad2: 0,
    }));

    let mut new_kids: Vec<*mut CatalogNode> = Vec::with_capacity(w_num + 1);
    for i in 0..w_num {
        if let Some(p) = rd::<usize>(w_kids + i * 8) {
            new_kids.push(p as *mut CatalogNode);
        }
    }
    let tab_idx = new_kids.len() as u32;
    new_kids.push(tab_node as *mut CatalogNode);
    let new_len = new_kids.len() as u16;
    let new_kids_leaked: &'static mut [*mut CatalogNode] = Box::leak(new_kids.into_boxed_slice());

    unsafe {
        let wn = &mut *(wardrobe_ptr as *mut CatalogNode);
        wn.kids = new_kids_leaked.as_mut_ptr();
        wn.cap_kids = new_len;
        wn.num_kids = new_len;
    }

    let slot_state = CatalogSlotState {
        injected: true,
        wardrobe_node: wardrobe_ptr,
        tab_node: (tab_node as *mut CatalogNode) as usize,
        child_nodes_ptr: children_leaked.as_mut_ptr() as usize,
        child_nodes_len: row_count,
        tab_idx,
    };
    if let Ok(mut t) = TREE.lock() {
        if is_male_root {
            t.jason = slot_state;
        } else {
            t.lucia = slot_state;
        }
        t.active_tab_idx = tab_idx;
        t.total_tabs = new_len as u32;
    }
    log(&format!(
        "injected Safehouse Wardrobe 'Hair & Face' tab for {} (catalog={catalog:#010x}, tab_idx={tab_idx}, rows={row_count})",
        protag.label()
    ));
}

#[cfg(not(windows))]
fn inject_tab_into_catalog(_catalog: u32) {}

fn resolve_live_shop_root(ctx_hint: usize) -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let ui_mgr = rd::<usize>(b + RVA_UI_MGR_PTR)?;
    if !is_valid_ptr(ui_mgr) {
        return None;
    }
    let num_groups = rd::<u32>(ui_mgr + 0x18)? as usize;
    let table = rd::<usize>(ui_mgr + 0x20)?;
    if num_groups == 0 || num_groups > 1024 || !is_valid_ptr(table) {
        return None;
    }
    let mut binding = 0usize;
    for g in 0..num_groups {
        let group = table + g * 0x190;
        let Some(ctrl) = rd::<[u8; 16]>(group) else {
            break;
        };
        for s in 0..16 {
            if (ctrl[s] & 0x80) == 0 {
                let entry = group + 0x10 + s * 0x18;
                if rd::<u32>(entry) == Some(SHOP_ROOT) {
                    binding = rd::<usize>(entry + 0x08).unwrap_or(0);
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
    let gc_handle = rd::<u32>(binding + 0x4C0)?;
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
        return None;
    }
    let kind = (gc_handle & 0x0F) as usize;
    let idx = ((gc_handle >> 4) & 0xFFFF) as usize;
    let tbl_off = 0x1590 + kind * 0x40;
    let table_ptr = rd::<usize>(ctx + tbl_off)?;
    let stride = rd::<u32>(ctx + tbl_off + 0x0C)? as usize;
    if !is_valid_ptr(table_ptr) || stride == 0 || stride > 64 {
        return None;
    }
    let raw = rd::<u64>(table_ptr + idx * stride)?;
    let live_root = (raw & 0x00FF_FFFF_FFFF_FFFF) as usize;
    is_valid_ptr(live_root).then_some(live_root)
}

fn inspect_shop_item_obj(
    root_hash: u32,
    obj: usize,
    list_obj: usize,
    list_index: u32,
) -> Option<(usize, LiveShopItem)> {
    let hdr = rd::<u64>(obj)?;
    let mut row_idx = None;
    let mut mask = 0u64;
    for wi in 0..48usize {
        if let Some(h) = rd::<u32>(obj + wi * 4) {
            if let Some(ri) = row_index_for_hash(h) {
                match row_idx {
                    None => {
                        row_idx = Some(ri);
                        mask |= 1u64 << wi;
                    }
                    Some(prev) if prev == ri => {
                        mask |= 1u64 << wi;
                    }
                    _ => {}
                }
            }
        }
    }
    let ri = row_idx?;
    Some((
        ri,
        LiveShopItem {
            root_hash,
            addr: obj,
            expected_hdr: hdr,
            word_mask: mask,
            list_obj,
            list_index,
        },
    ))
}

fn scan_script_list(list_ptr: usize, out: &mut [LiveShopItem; MAX_ROWS]) -> usize {
    if !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        rd::<usize>(list_ptr + 0x08),
        rd::<u32>(list_ptr + 0x10),
        rd::<u32>(list_ptr + 0x14),
    ) else {
        return 0;
    };
    if !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
        || cnt == 0
        || cnt > 128
        || cap < cnt
        || cap > 512
    {
        return 0;
    }
    let n = (cnt as usize).min(MAX_ROWS);
    let has_hdr = rd::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
        && rd::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
    let bases: &[usize] = if has_hdr {
        &[elems_ptr + 0x28, elems_ptr]
    } else {
        &[elems_ptr, elems_ptr + 0x28]
    };
    for &data_base in bases {
        let mut hits = 0usize;
        for k in 0..n {
            if let Some(elem) = rd::<usize>(data_base + k * 8) {
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                    if let Some((ri, item)) =
                        inspect_shop_item_obj(SHOP_ROOT, elem, list_ptr, k as u32)
                    {
                        out[ri] = item;
                        hits += 1;
                    }
                }
            }
        }
        if hits > 0 {
            return hits;
        }
    }
    0
}

fn rescan_shop_root(ctx_hint: usize) {
    let Some(live_root) = resolve_live_shop_root(ctx_hint) else {
        return;
    };
    let mut best_hits = 0usize;
    let mut best_rows = [empty_live_item(); MAX_ROWS];
    for off in (0..0xC00).step_by(8) {
        if let Some(p) = rd::<usize>(live_root + off) {
            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                let mut cand = [empty_live_item(); MAX_ROWS];
                let hits = scan_script_list(p, &mut cand);
                if hits > best_hits {
                    best_hits = hits;
                    best_rows = cand;
                }
            }
        }
    }
    if best_hits >= 2 {
        if let Ok(mut items) = LIVE_ITEMS.try_lock() {
            *items = best_rows;
        }
    }
}

/// Flushes dirty ping-pong row labels into Scaleform safely on a script thread while holding
/// `RVA_NATIVES_LOCK` (called from `tick_wardrobe_redraw_locked`).
#[cfg(windows)]
pub fn flush_live_redraw_locked() {
    if IN_FLUSH_REDRAW.with(|f| f.get()) || !NEED_REDRAW.load(Ordering::Acquire) {
        return;
    }
    if !IN_WARDROBE.load(Ordering::Relaxed) {
        NEED_REDRAW.store(false, Ordering::Release);
        return;
    }
    let cur_ctx = current_script_ctx();
    let b = base();
    if cur_ctx == 0 || b == 0 || !HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed) {
        return;
    }
    let can_field = HAVE_REFRESH_FIELD.load(Ordering::Relaxed);
    let can_obj = HAVE_REFRESH_OBJECT.load(Ordering::Relaxed);
    let can_list = HAVE_LIST_CHANGED.load(Ordering::Relaxed);
    if !can_field && !can_obj && !can_list {
        NEED_REDRAW.store(false, Ordering::Release);
        return;
    }

    let latest_texts = LAST_ROW_TEXT
        .try_lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    NEED_REDRAW.store(false, Ordering::Release);

    IN_FLUSH_REDRAW.with(|f| f.set(true));
    IN_OUR_REFRESH.with(|f| f.set(true));

    let now = now_ms();
    if now.saturating_sub(LAST_RESCAN_MS.load(Ordering::Relaxed)) >= 60 {
        LAST_RESCAN_MS.store(now, Ordering::Release);
        rescan_shop_root(cur_ctx);
    }

    let items = LIVE_ITEMS
        .try_lock()
        .map(|g| *g)
        .unwrap_or([empty_live_item(); MAX_ROWS]);

    unsafe {
        let mut any_unwritten = false;
        let mut touched_list = 0usize;
        for i in 0..MAX_ROWS {
            if !ROW_DIRTY[i].load(Ordering::Acquire) {
                continue;
            }
            let item = items[i];
            if item.addr == 0
                || item.word_mask == 0
                || rd::<u64>(item.addr) != Some(item.expected_hdr)
            {
                any_unwritten = true;
                continue;
            }
            let ha = TXT_ROW_BASE_A + i as u32;
            let hb = TXT_ROW_BASE_B + i as u32;
            let mut cur_h = None;
            for wi in 0..48usize {
                if (item.word_mask & (1u64 << wi)) != 0 {
                    if let Some(h) = rd::<u32>(item.addr + wi * 4) {
                        if row_index_for_hash(h) == Some(i) {
                            cur_h = Some(h);
                            break;
                        }
                    }
                }
            }
            let Some(cur_h) = cur_h else {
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

            let mut wrote = false;
            for wi in 0..48usize {
                if (item.word_mask & (1u64 << wi)) == 0 {
                    continue;
                }
                let field_addr = item.addr + wi * 4;
                if rd::<u32>(field_addr).and_then(row_index_for_hash) == Some(i) {
                    (field_addr as *mut u32).write_unaligned(new_h);
                    if can_field {
                        let f: extern "win64" fn(u32, usize) =
                            std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                        f(item.root_hash, field_addr);
                    }
                    wrote = true;
                }
            }
            if wrote {
                if can_obj {
                    let f: extern "win64" fn(u32, usize) =
                        std::mem::transmute(b + RVA_UI_REFRESH_OBJECT);
                    f(item.root_hash, item.addr);
                }
                if is_valid_ptr(item.list_obj) {
                    touched_list = item.list_obj;
                }
                ROW_DIRTY[i].store(false, Ordering::Release);
            } else {
                any_unwritten = true;
            }
        }
        if touched_list != 0 && can_list {
            let f: extern "win64" fn(u32, usize, u32) =
                std::mem::transmute(b + RVA_UI_LIST_CHANGED);
            f(SHOP_ROOT, touched_list, 0);
        }
        if any_unwritten {
            NEED_REDRAW.store(true, Ordering::Release);
        }
    }

    IN_OUR_REFRESH.with(|f| f.set(false));
    IN_FLUSH_REDRAW.with(|f| f.set(false));
}

#[cfg(not(windows))]
pub fn flush_live_redraw_locked() {}

fn enter_our_tab() {
    let protag = active_player_protag();
    if let Ok(mut s) = SESSION.lock() {
        s.on_our_tab = true;
        s.focused_idx = 0;
        s.active_protag = protag;
    }
    refresh_all_labels();
}

fn leave_our_tab() {
    if let Ok(mut s) = SESSION.lock() {
        s.on_our_tab = false;
    }
}

#[cfg(windows)]
unsafe extern "system" fn hook_text_lookup(
    ctx: *mut c_void,
    hash: u32,
    flag: u32,
) -> *const c_char {
    if (hash & LOCAL_TEXT_MASK) == LOCAL_TEXT_BASE {
        let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
        if LOCAL_TEXT_READY[slot].load(Ordering::Acquire) {
            let ptr = (*LOCAL_TEXT_BUF) + slot * LOCAL_TEXT_STRIDE;
            return ptr as *const c_char;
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

#[cfg(windows)]
unsafe extern "win64" fn hook_cat_subcats(catalog: u32, path_arr: usize, flags: u32) -> usize {
    let mut resync = false;
    if catalog != 0 {
        LAST_CATALOG.store(catalog, Ordering::Release);
    }
    if is_wardrobe_catalog(catalog) && swap_engine::is_enabled() {
        inject_tab_into_catalog(catalog);
        let (count, elems) = read_path(path_arr);
        let now = now_ms();
        if count == 1 && elems[0] == NODE_WARDROBE {
            resync = true;
            let already = IN_WARDROBE.load(Ordering::Acquire)
                && SESSION.lock().is_ok_and(|s| s.on_our_tab);
            if !already {
                let protag = active_player_protag();
                IN_WARDROBE.store(true, Ordering::Release);
                if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                    *items = [empty_live_item(); MAX_ROWS];
                }
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = true;
                    s.on_our_tab = false;
                    s.cur_tab = 0;
                    s.focused_idx = 0;
                    s.active_protag = protag;
                    s.wardrobe_opened_ms = now;
                }
                refresh_all_labels();
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] == TXT_TAB_HAIR_FACE {
            let tab_idx = TREE
                .lock()
                .map(|t| t.active_tab_idx)
                .unwrap_or(u32::MAX);
            if let Ok(mut s) = SESSION.lock() {
                s.in_wardrobe = true;
                if tab_idx != u32::MAX {
                    s.cur_tab = tab_idx;
                }
            }
            IN_WARDROBE.store(true, Ordering::Release);
            enter_our_tab();
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_HAIR_FACE {
            let tab_idx = TREE.lock().map(|t| t.active_tab_idx).unwrap_or(u32::MAX);
            let switched_away = SESSION.lock().is_ok_and(|s| {
                s.in_wardrobe
                    && now.saturating_sub(s.last_tab_switch_ms) <= 300
                    && (tab_idx == u32::MAX || s.cur_tab != tab_idx)
            });
            if switched_away {
                leave_our_tab();
            }
        }
    } else if catalog != 0 {
        IN_WARDROBE.store(false, Ordering::Release);
        leave_our_tab();
        if let Ok(mut s) = SESSION.lock() {
            s.in_wardrobe = false;
            s.cur_tab = 0;
        }
    }

    let orig: extern "win64" fn(u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_SUBCATS.load(Ordering::Acquire)) };
    let ret = orig(catalog, path_arr, flags);
    if resync {
        inject_tab_into_catalog(catalog);
    }
    ret
}

#[inline]
fn is_select(h: u32) -> bool {
    matches!(h, HK_SELECT_LO | HK_SELECT_KEPT)
}
#[inline]
fn is_exit_only(h: u32) -> bool {
    matches!(h, HK_EXIT_LO | HK_EXIT_KEPT)
}
#[inline]
fn is_back_or_exit(h: u32) -> bool {
    matches!(h, HK_BACK_LO | HK_BACK_KEPT | HK_EXIT_LO | HK_EXIT_KEPT)
}
#[inline]
fn is_adjust(h: u32) -> bool {
    matches!(
        h,
        HK_ADJUST_STEPPER_LO | HK_ADJUST_STEPPER_RAW | HK_CYCLE_LO | HK_CYCLE_RAW
    )
}

#[cfg(windows)]
unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev_ptr: *const [u32; 6]) {
    if channel == CHAN_SHOP_MENU && swap_engine::is_enabled() {
        let last_cat = LAST_CATALOG.load(Ordering::Acquire);
        if is_wardrobe_catalog(last_cat) {
            if let Some(ev) = rd::<[u32; 6]>(ev_ptr as usize) {
                let now = now_ms();
                let (our_tab_idx, total_tabs) = TREE
                    .lock()
                    .map(|t| (t.active_tab_idx, t.total_tabs))
                    .unwrap_or((u32::MAX, 0));

                // Exit Wardrobe
                if (ev[0] == EV_ITEM_SELECTED && is_exit_only(ev[2]))
                    || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                        && (is_exit_only(ev[1]) || is_exit_only(ev[2])))
                {
                    IN_WARDROBE.store(false, Ordering::Release);
                    leave_our_tab();
                    if let Ok(mut s) = SESSION.lock() {
                        s.in_wardrobe = false;
                    }
                } else if matches!(ev[0], EV_ITEM_SELECTED | EV_ITEM_FOCUSED)
                    && ev[2] == TAB_GROUP_ID
                {
                    if IN_WARDROBE.load(Ordering::Acquire) {
                        if let Ok(mut s) = SESSION.lock() {
                            s.cur_tab = ev[1];
                            s.last_tab_switch_ms = now;
                        }
                        if our_tab_idx != u32::MAX && ev[1] == our_tab_idx {
                            enter_our_tab();
                        } else {
                            leave_our_tab();
                        }
                    }
                } else if matches!(ev[0], EV_TAB_NEXT | EV_TAB_PREV) {
                    if IN_WARDROBE.load(Ordering::Acquire) && total_tabs > 1 {
                        let next_tab = SESSION
                            .lock()
                            .map(|mut s| {
                                s.last_tab_switch_ms = now;
                                let next = if ev[0] == EV_TAB_NEXT {
                                    (s.cur_tab + 1) % total_tabs
                                } else {
                                    (s.cur_tab + total_tabs - 1) % total_tabs
                                };
                                s.cur_tab = next;
                                next
                            })
                            .unwrap_or(u32::MAX);
                        if our_tab_idx != u32::MAX && next_tab == our_tab_idx {
                            enter_our_tab();
                        } else {
                            leave_our_tab();
                        }
                    }
                } else if SESSION.lock().is_ok_and(|s| s.in_wardrobe && s.on_our_tab) {
                    let protag = SESSION
                        .lock()
                        .map(|s| s.active_protag)
                        .unwrap_or_else(|_| active_player_protag());
                    let rows = rows_for(protag);

                    match ev[0] {
                        EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                            let idx = ev[1] as usize;
                            if idx < rows.len() {
                                if let Ok(mut s) = SESSION.lock() {
                                    s.focused_idx = idx;
                                }
                            }
                        }
                        EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                            leave_our_tab();
                        }
                        EV_ITEM_SELECTED => {
                            let idx = {
                                let cur = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                                let i = ev[1] as usize;
                                if i < rows.len() { i } else { cur }
                            };
                            if let Some(&row) = rows.get(idx) {
                                step_row_action(protag, row, 1);
                            }
                            return; // Swallow so we stay on our Hair & Face tab
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                            if is_select(ev[1]) || is_select(ev[2]) =>
                        {
                            let idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                            if let Some(&row) = rows.get(idx) {
                                step_row_action(protag, row, 1);
                            }
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                            if is_adjust(ev[1]) || is_adjust(ev[2]) =>
                        {
                            let (idx, allow) = SESSION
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
                                if let Some(&row) = rows.get(idx) {
                                    let delta = if (ev[3] as i32) < 0 { -1 } else { 1 };
                                    step_row_action(protag, row, delta);
                                }
                            }
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                            if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) =>
                        {
                            leave_our_tab();
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    let orig: extern "win64" fn(usize, u32, *const [u32; 6]) =
        unsafe { std::mem::transmute(ORIG_PUSH_EVENT.load(Ordering::Acquire)) };
    orig(mgr, channel, ev_ptr);
}

#[cfg(windows)]
unsafe extern "win64" fn hook_list_changed(root_hash: u32, list_obj: usize, index: u32) {
    if !IN_OUR_REFRESH.with(|f| f.get()) && IN_WARDROBE.load(Ordering::Relaxed) && root_hash == SHOP_ROOT {
        let ctx = current_script_ctx();
        if ctx != 0 {
            SHOP_CTX.store(ctx, Ordering::Release);
        }
        let mut cand = [empty_live_item(); MAX_ROWS];
        if scan_script_list(list_obj, &mut cand) >= 2 {
            if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                *items = cand;
            }
        }
    }
    let orig: extern "win64" fn(u32, usize, u32) =
        unsafe { std::mem::transmute(ORIG_LIST_CHANGED.load(Ordering::Acquire)) };
    orig(root_hash, list_obj, index);
}

#[cfg(windows)]
unsafe extern "win64" fn hook_list_add(root_hash: u32, list_obj: usize, index: u32) {
    if !IN_OUR_REFRESH.with(|f| f.get()) && IN_WARDROBE.load(Ordering::Relaxed) && root_hash == SHOP_ROOT {
        let ctx = current_script_ctx();
        if ctx != 0 {
            SHOP_CTX.store(ctx, Ordering::Release);
        }
        let mut cand = [empty_live_item(); MAX_ROWS];
        if scan_script_list(list_obj, &mut cand) >= 2 {
            if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                *items = cand;
            }
        }
    }
    let orig: extern "win64" fn(u32, usize, u32) =
        unsafe { std::mem::transmute(ORIG_LIST_ADD.load(Ordering::Acquire)) };
    orig(root_hash, list_obj, index);
}

#[cfg(windows)]
unsafe extern "win64" fn hook_list_refresh(root_hash: u32, list_obj: usize, index: u32) {
    if !IN_OUR_REFRESH.with(|f| f.get()) && IN_WARDROBE.load(Ordering::Relaxed) && root_hash == SHOP_ROOT {
        let ctx = current_script_ctx();
        if ctx != 0 {
            SHOP_CTX.store(ctx, Ordering::Release);
        }
        let mut cand = [empty_live_item(); MAX_ROWS];
        if scan_script_list(list_obj, &mut cand) >= 2 {
            if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                *items = cand;
            }
        }
    }
    let orig: extern "win64" fn(u32, usize, u32) =
        unsafe { std::mem::transmute(ORIG_LIST_REFRESH.load(Ordering::Acquire)) };
    orig(root_hash, list_obj, index);
}

#[cfg(windows)]
pub fn install(base_addr: usize) {
    set_local_label(TXT_TAB_HAIR_FACE, "Hair & Face");
    refresh_all_labels();

    let check_entry_or_hooked = |rva: usize, expected: &[u8]| -> bool {
        let bytes =
            unsafe { std::slice::from_raw_parts((base_addr + rva) as *const u8, expected.len()) };
        bytes == expected
            || bytes[0] == 0xE9
            || (bytes.len() >= 6 && bytes[0..6] == [0xFF, 0x25, 0, 0, 0, 0])
    };
    HAVE_REFRESH_FIELD.store(
        check_entry_or_hooked(RVA_UI_REFRESH_FIELD, UI_REFRESH_ENTRY),
        Ordering::Release,
    );
    HAVE_REFRESH_OBJECT.store(
        check_entry_or_hooked(RVA_UI_REFRESH_OBJECT, UI_REFRESH_ENTRY),
        Ordering::Release,
    );
    HAVE_LIST_CHANGED.store(
        check_entry_or_hooked(RVA_UI_LIST_CHANGED, UI_LIST_CHANGED_ENTRY),
        Ordering::Release,
    );
    HAVE_NATIVES_UNLOCK.store(
        check_entry_or_hooked(RVA_UNLOCK, ENTRY_UNLOCK),
        Ordering::Release,
    );

    let hooks: [(&str, usize, &[u8], usize, &AtomicUsize); 6] = [
        (
            "TEXT_LOOKUP",
            RVA_TEXT_LOOKUP,
            ENTRY_TEXT_LOOKUP,
            hook_text_lookup as *const () as usize,
            &ORIG_TEXT_LOOKUP,
        ),
        (
            "CAT_SUBCATS",
            RVA_CAT_SUBCATS,
            SUBCATS_ENTRY,
            hook_cat_subcats as *const () as usize,
            &ORIG_SUBCATS,
        ),
        (
            "UI_PUSH_EVENT",
            RVA_UI_PUSH_EVENT,
            PUSH_EVENT_ENTRY,
            hook_ui_push_event as *const () as usize,
            &ORIG_PUSH_EVENT,
        ),
        (
            "UI_LIST_CHANGED",
            RVA_UI_LIST_CHANGED,
            UI_LIST_CHANGED_ENTRY,
            hook_list_changed as *const () as usize,
            &ORIG_LIST_CHANGED,
        ),
        (
            "UI_LIST_ADD",
            RVA_UI_LIST_ADD,
            UI_LIST_OP_ENTRY,
            hook_list_add as *const () as usize,
            &ORIG_LIST_ADD,
        ),
        (
            "UI_LIST_REFRESH",
            RVA_UI_LIST_REFRESH,
            UI_LIST_OP_ENTRY,
            hook_list_refresh as *const () as usize,
            &ORIG_LIST_REFRESH,
        ),
    ];

    for (name, rva, entry, stub, orig) in hooks {
        match unsafe { detour::detour_or_chain(base_addr + rva, entry, &[], stub, orig) } {
            Ok(mode) => log(&format!("wardrobe {name} hook placed ({mode})")),
            Err(e) => log(&format!("wardrobe {name} hook skipped: {e}")),
        }
    }

    let _ = (RVA_LOCK, RVA_NATIVES_LOCK);
}

#[cfg(not(windows))]
pub fn install(_base_addr: usize) {
    set_local_label(TXT_TAB_HAIR_FACE, "Hair & Face");
    refresh_all_labels();
}
