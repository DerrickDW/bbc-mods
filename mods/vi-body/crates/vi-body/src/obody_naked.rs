//! Native VI OBody `Make NPC Naked` toggle (`vi_body.dll`).
//!
//! Uses the 1.0.2.1 atomic clothing composer (`wardrobe_naked::apply_obody_locked`),
//! main-thread nude pack preloading (`EveryFrameStream` `0x140C4CE10`), 613-entry female head
//! skin-tone table (`female_skin_table.rs`), and per-ped `APPLY_OUTFIT` (`0x142778520`) re-dress
//! guard so Lucia, Mandy, Vicki, strippers, Pester dates, and ambient female NPCs strip cleanly
//! with exact skin-tone-matched nude anatomy and restore their exact original outfit on toggle OFF.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use body_core::CharacterSlot;

use crate::detour;
use crate::female_skin_table;
use crate::rva::{
    self, ENTRY_APPLY_OUTFIT, ENTRY_REQ_APPLY, RVA_APPLY_OUTFIT, RVA_REQ_APPLY, is_valid_ptr,
};
use crate::wardrobe_naked::{self, BASE_VARIANT, FULL_NAKED_STRIP, Step, WornPiece, swatch};

const POLL_MS: u64 = 250;
const POLLS: u8 = 20;
const STREAM_POLLS: u8 = 6; // Match the 1.5 s character pack streaming cooldown.

const GENITAL_VARIANT_V2: u32 = 0x9D90_363B;
const GENITAL_VARIANT_V4: u32 = 0xC152_FDC0;

const SLOT_BODYNIPPLES: u32 = 0x560B_FB65;
const SLOT_AREOLAS: u32 = 0x0458_B227;
const SLOT_FEMALE_GENITALS: u32 = 0xC8BC_4E01;
const SLOT_BODYHAIR_GENITALS: u32 = 0xA228_CC57;

const ITEM_LUCIA_NIPPLES: u32 = 0xC4A5_0FF5;
const ITEM_MANDY_NIPPLES: u32 = 0x768F_20FB;
const ITEM_VICKI_NIPPLES: u32 = 0xC4F3_ABEA;
const ITEM_VICKI_AREOLAS: u32 = 0xB6EB_5CA8;
const ITEM_VICKI_STAGE_SKIN: u32 = 0xCE4D_EE0E;

const ITEM_FR1_GENITALS: u32 = 0x5BA5_864B;
const ITEM_GENITALS_LIGHT_CAU: u32 = 0x1EE1_EFB2;
const ITEM_GENITALS_VICKI_TAN: u32 = 0x0D0F_4C0D;
const ITEM_GENITALS_DEEP_BROWN: u32 = 0xCDA1_A082;
const ITEM_GENITALS_OLIVE_LATINA: u32 = 0x2B55_A578;
const ITEM_GENITALS_FAIR_ASIAN: u32 = 0xF4E0_C036;
const ITEM_FR1_PUBIC_HAIR: u32 = 0x1058_A252;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FemaleNudeProfile {
    pub nipples: u32,
    pub areolas: u32,
    pub stage_skin: u32,
    pub genitals: u32,
    pub genitals_variant: u32,
    pub pubic_hair: u32,
    pub is_mandy: bool,
}

impl FemaleNudeProfile {
    pub const fn lucia() -> Self {
        Self {
            nipples: ITEM_LUCIA_NIPPLES,
            areolas: 0,
            stage_skin: 0,
            genitals: ITEM_FR1_GENITALS,
            genitals_variant: BASE_VARIANT,
            pubic_hair: ITEM_FR1_PUBIC_HAIR,
            is_mandy: false,
        }
    }

    pub const fn mandy() -> Self {
        Self {
            nipples: ITEM_MANDY_NIPPLES,
            areolas: 0,
            stage_skin: 0,
            genitals: ITEM_GENITALS_LIGHT_CAU,
            genitals_variant: BASE_VARIANT,
            pubic_hair: 0,
            is_mandy: true,
        }
    }

    pub const fn vicky() -> Self {
        Self {
            nipples: ITEM_VICKI_NIPPLES,
            areolas: ITEM_VICKI_AREOLAS,
            stage_skin: ITEM_VICKI_STAGE_SKIN,
            genitals: ITEM_GENITALS_VICKI_TAN,
            genitals_variant: BASE_VARIANT,
            pubic_hair: 0,
            is_mandy: false,
        }
    }

    pub const fn ambient_tier(tier: u8) -> Self {
        match tier {
            0 => Self {
                nipples: 0x768F_20FB,
                areolas: 0x5B0D_65BE,
                stage_skin: 0,
                genitals: ITEM_GENITALS_LIGHT_CAU,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            1 => Self {
                nipples: 0x42D6_759A,
                areolas: 0xB3AC_D627,
                stage_skin: 0,
                genitals: ITEM_GENITALS_DEEP_BROWN,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            3 => Self {
                nipples: 0x1E03_60B1,
                areolas: 0x7998_A2D4,
                stage_skin: 0,
                genitals: ITEM_GENITALS_FAIR_ASIAN,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            _ => Self {
                nipples: 0xC132_81A0,
                areolas: 0x7998_A2D4,
                stage_skin: 0,
                genitals: ITEM_GENITALS_OLIVE_LATINA,
                genitals_variant: GENITAL_VARIANT_V4,
                pubic_hair: 0,
                is_mandy: false,
            },
        }
    }
}

pub fn resolve_female_nude_profile(
    story_slot: Option<CharacterSlot>,
    worn: &[WornPiece],
) -> FemaleNudeProfile {
    match story_slot {
        Some(CharacterSlot::Mandy) => return FemaleNudeProfile::mandy(),
        Some(CharacterSlot::Vicky) => return FemaleNudeProfile::vicky(),
        Some(CharacterSlot::Lucia) => return FemaleNudeProfile::lucia(),
        Some(CharacterSlot::Jason) => return FemaleNudeProfile::lucia(),
        None => {}
    }
    for p in worn {
        if let Some(tier) = female_skin_table::lookup_head_skin_tier(p.item) {
            return FemaleNudeProfile::ambient_tier(tier);
        }
    }
    FemaleNudeProfile::lucia()
}

#[derive(Clone)]
struct NakedNpcEntry {
    ped: usize,
    story_slot: Option<CharacterSlot>,
    profile: FemaleNudeProfile,
    request: Option<u32>,
    pre_strip_worn: Vec<WornPiece>,
    added_nude_items: Vec<u32>,
    retries_left: u8,
    next_retry_ms: u64,
}

struct PendingRestore {
    ped: usize,
    handle: u32,
    request: Option<u32>,
    matched_once: bool,
    pre_strip_worn: Vec<WornPiece>,
    added_nude_items: Vec<u32>,
    retries_left: u8,
    next_retry_ms: u64,
}

static ORIG_REQ_APPLY: AtomicUsize = AtomicUsize::new(0);
static ORIG_APPLY_OUTFIT: AtomicUsize = AtomicUsize::new(0);
static HAS_LOCKED_PEDS: AtomicBool = AtomicBool::new(false);
static PRELOAD_PENDING: AtomicBool = AtomicBool::new(false);
static PRELOAD_JOB: Mutex<Option<(usize, u32, Option<CharacterSlot>)>> = Mutex::new(None);
static LAST_PRELOAD_KEY: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_PRELOAD_MS: AtomicU64 = AtomicU64::new(0);
static LAST_NATIVE_REQ_APPLY_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(crate) fn last_native_req_apply_ms() -> u64 {
    LAST_NATIVE_REQ_APPLY_MS.load(Ordering::Acquire)
}

static NAKED_PEDS: OnceLock<Mutex<HashMap<(usize, u32), NakedNpcEntry>>> = OnceLock::new();
static PENDING_RESTORES: OnceLock<Mutex<Vec<PendingRestore>>> = OnceLock::new();
static OUR_CLOTH_REQS: Mutex<Vec<(usize, u32, u64)>> = Mutex::new(Vec::new());

thread_local! {
    static ALLOW_OUTFIT_APPLY: Cell<bool> = const { Cell::new(false) };
    static IN_STREAM_PRELOAD: Cell<bool> = const { Cell::new(false) };
}

fn naked_map() -> &'static Mutex<HashMap<(usize, u32), NakedNpcEntry>> {
    NAKED_PEDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_restores() -> &'static Mutex<Vec<PendingRestore>> {
    PENDING_RESTORES.get_or_init(|| Mutex::new(Vec::new()))
}

fn sync_has_locked_flag() {
    let any = naked_map()
        .lock()
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    HAS_LOCKED_PEDS.store(any, Ordering::Release);
}

fn is_naked_ped_ptr(ped: usize) -> bool {
    if ped == 0 || !HAS_LOCKED_PEDS.load(Ordering::Acquire) {
        return false;
    }
    let Ok(m) = naked_map().try_lock() else {
        return false;
    };
    m.values().any(|e| e.ped == ped && e.request.is_some())
}

pub(crate) fn register_our_cloth_req(ped: usize, req_id: u32, now_ms: u64) {
    if let Ok(mut list) = OUR_CLOTH_REQS.lock() {
        list.retain(|&(_, _, t)| now_ms.saturating_sub(t) < 15_000);
        if list.len() >= 32 {
            list.remove(0);
        }
        if !list.iter().any(|&(p, id, _)| p == ped && id == req_id) {
            list.push((ped, req_id, now_ms));
        }
    }
}

pub(crate) fn take_our_cloth_req(ped: usize, req_id: u32) -> bool {
    let Ok(mut list) = OUR_CLOTH_REQS.lock() else {
        return false;
    };
    if let Some(pos) = list.iter().position(|&(p, id, _)| p == ped && id == req_id) {
        list.remove(pos);
        true
    } else {
        false
    }
}

fn awaiting_apply(ped: usize, id: u32) -> bool {
    // REQ_APPLY consumes our registration, even when the engine keeps the
    // resulting look allocated. Failed requests may instead just be released.
    let registered = OUR_CLOTH_REQS.lock().is_ok_and(|requests| {
        requests.iter().any(|&(p, r, _)| p == ped && r == id)
    });
    registered && crate::live_preview::request_in_flight(id)
}

fn with_allowed_outfit_apply<R>(f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            ALLOW_OUTFIT_APPLY.with(|c| c.set(self.0));
        }
    }
    let prev = ALLOW_OUTFIT_APPLY.with(|c| c.replace(true));
    let _g = Guard(prev);
    f()
}

extern "win64" fn hook_req_apply(ped: usize, req_id: u32, cb_ok: usize, cb_fail: usize) -> u8 {
    let orig_addr = ORIG_REQ_APPLY.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: extern "win64" fn(usize, u32, usize, usize) -> u8 =
        unsafe { std::mem::transmute(orig_addr) };
    let ours = take_our_cloth_req(ped, req_id);
    let ret = if ours {
        with_allowed_outfit_apply(|| orig(ped, req_id, cb_ok, cb_fail))
    } else {
        orig(ped, req_id, cb_ok, cb_fail)
    };
    if !ours && ret != 0 {
        LAST_NATIVE_REQ_APPLY_MS.store(crate::now_ms(), Ordering::Release);
    }
    ret
}

extern "win64" fn hook_apply_outfit(
    ped: usize,
    appearance: usize,
    mode: u8,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
    a8: usize,
) -> u8 {
    if is_naked_ped_ptr(ped)
        && rva::local_player_ped() != Some(ped)
        && !ALLOW_OUTFIT_APPLY.with(|c| c.get())
    {
        return 0;
    }
    let orig_addr = ORIG_APPLY_OUTFIT.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: extern "win64" fn(usize, usize, u8, usize, usize, usize, usize, usize) -> u8 =
            unsafe { std::mem::transmute(orig_addr) };
        orig(ped, appearance, mode, a4, a5, a6, a7, a8)
    } else {
        0
    }
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_REQ_APPLY,
            ENTRY_REQ_APPLY,
            &[],
            hook_req_apply as *const () as usize,
            &ORIG_REQ_APPLY,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody/naked]: REQ_APPLY hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody/naked]: REQ_APPLY hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_APPLY_OUTFIT,
            ENTRY_APPLY_OUTFIT,
            &[],
            hook_apply_outfit as *const () as usize,
            &ORIG_APPLY_OUTFIT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody/naked]: APPLY_OUTFIT re-dress guard placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody/naked]: APPLY_OUTFIT guard failed: {e}"),
    }
}

fn schedule_preload(ped: usize, handle: u32, story_slot: Option<CharacterSlot>) {
    if !is_valid_ptr(ped) || matches!(story_slot, Some(CharacterSlot::Jason)) {
        return;
    }
    if let Ok(mut g) = PRELOAD_JOB.lock() {
        *g = Some((ped, handle, story_slot));
        PRELOAD_PENDING.store(true, Ordering::Release);
    }
}

/// Called from `wardrobe_naked::hook_every_frame_stream` on the main-thread streaming-safe window.
pub(crate) fn on_every_frame_stream() {
    if !PRELOAD_PENDING.load(Ordering::Acquire) {
        return;
    }
    let entered = IN_STREAM_PRELOAD.with(|f| {
        if f.get() {
            false
        } else {
            f.set(true);
            true
        }
    });
    if !entered {
        return;
    }
    if PRELOAD_PENDING.swap(false, Ordering::AcqRel) {
        let job = PRELOAD_JOB.lock().ok().and_then(|mut g| g.take());
        if let Some((ped, handle, story_slot)) = job {
            let preparing = naked_map().lock().is_ok_and(|m| {
                m.get(&(ped, handle)).is_some_and(|e| e.request.is_none())
            });
            if preparing && rva::is_ped_handle_live(ped, handle) {
                let model_num = rva::ped_model_number(ped).unwrap_or(u32::MAX);
                let slot_id: u64 = match story_slot {
                    Some(CharacterSlot::Lucia) => 1,
                    Some(CharacterSlot::Mandy) => 2,
                    Some(CharacterSlot::Vicky) => 3,
                    Some(CharacterSlot::Jason) => 4,
                    None => 5,
                };
                let key = ((model_num as u64) << 8) | slot_id;
                let now = crate::now_ms();
                let recently_done = model_num != u32::MAX
                    && LAST_PRELOAD_KEY.load(Ordering::Acquire) == key
                    && now.saturating_sub(LAST_PRELOAD_MS.load(Ordering::Acquire)) < 10_000;
                if !recently_done {
                    LAST_PRELOAD_KEY.store(key, Ordering::Release);
                    LAST_PRELOAD_MS.store(now, Ordering::Release);
                    if let Some(slot) = story_slot {
                        rva::preload_female_nude_packs(ped, slot);
                    } else {
                        rva::preload_ambient_female_nude_packs(ped);
                    }
                }
            }
        }
    }
    IN_STREAM_PRELOAD.with(|f| f.set(false));
}

pub fn toggle_label(ped: usize, handle: u32) -> &'static str {
    if let Some(label) = restore_label(ped, handle) {
        return label;
    }
    let m = naked_map().lock().unwrap_or_else(|e| e.into_inner());
    match m.get(&(ped, handle)) {
        Some(e) if e.request.is_none() => "Preparing...",
        Some(_) => "ON",
        None => "OFF",
    }
}

/// Builds the atomic strip + skin-tone-matched nude anatomy steps for a live female ped.
/// Returns `(steps, newly_added_items, waiting_for_stream)`.
fn build_strip_steps_for_profile(
    cur: &[WornPiece],
    story_slot: Option<CharacterSlot>,
    prof: FemaleNudeProfile,
    pre_strip_worn: &[WornPiece],
) -> (Vec<Step>, Vec<u32>, bool) {
    let mut steps = Vec::new();
    let mut added_items = Vec::new();
    let mut waiting_for_stream = false;

    for p in cur {
        if FULL_NAKED_STRIP.contains(&p.slot) {
            steps.push(Step {
                item: p.item,
                variant: p.variant,
                add: false,
            });
        }
    }

    let mut ensure = |slot_h: u32, primary: u32, primary_var: u32, fallback: Option<(u32, u32)>| {
        if primary == 0 {
            return;
        }
        if wardrobe_naked::item_def_exists(primary) {
            if cur
                .iter()
                .any(|p| p.slot == slot_h && p.item == primary && (p.variant == primary_var || p.variant == 0))
            {
                return;
            }
            for p in cur.iter().filter(|p| p.slot == slot_h) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
            steps.push(Step {
                item: primary,
                variant: primary_var,
                add: true,
            });
            if !pre_strip_worn.iter().any(|w| w.item == primary) {
                added_items.push(primary);
            }
        } else {
            waiting_for_stream = true;
            if cur.iter().any(|p| p.slot == slot_h) {
                return;
            }
            if let Some((fb_item, fb_var)) = fallback {
                if wardrobe_naked::item_def_exists(fb_item) {
                    steps.push(Step {
                        item: fb_item,
                        variant: fb_var,
                        add: true,
                    });
                    if !pre_strip_worn.iter().any(|w| w.item == fb_item) {
                        added_items.push(fb_item);
                    }
                }
            }
        }
    };

    ensure(
        SLOT_BODYNIPPLES,
        prof.nipples,
        BASE_VARIANT,
        (prof.nipples != ITEM_LUCIA_NIPPLES).then_some((ITEM_LUCIA_NIPPLES, BASE_VARIANT)),
    );
    if prof.areolas != 0 {
        ensure(SLOT_AREOLAS, prof.areolas, BASE_VARIANT, None);
    }
    ensure(
        SLOT_FEMALE_GENITALS,
        prof.genitals,
        prof.genitals_variant,
        (prof.genitals != ITEM_FR1_GENITALS).then_some((ITEM_FR1_GENITALS, BASE_VARIANT)),
    );

    let allow_default_pubic = match story_slot {
        Some(slot) => matches!(
            crate::body_details::desired_details(slot).pubic_hair_style,
            body_core::PubicHairStyle::Default | body_core::PubicHairStyle::Natural
        ),
        None => true,
    };
    if prof.pubic_hair != 0 && allow_default_pubic {
        ensure(SLOT_BODYHAIR_GENITALS, prof.pubic_hair, BASE_VARIANT, None);
    }
    drop(ensure);

    if prof.stage_skin != 0 && !cur.iter().any(|p| p.item == prof.stage_skin) {
        if wardrobe_naked::item_def_exists(prof.stage_skin) {
            steps.push(Step {
                item: prof.stage_skin,
                variant: BASE_VARIANT,
                add: true,
            });
            if !pre_strip_worn.iter().any(|w| w.item == prof.stage_skin) {
                added_items.push(prof.stage_skin);
            }
        } else {
            waiting_for_stream = true;
        }
    }

    (steps, added_items, waiting_for_stream)
}

/// Builds the atomic restore steps to remove any nude overlays we added and put back `pre_strip_worn`.
pub(crate) fn build_restore_steps(
    cur: &[WornPiece],
    pre_strip_worn: &[WornPiece],
    added_nude_items: &[u32],
) -> Vec<Step> {
    let mut steps = Vec::new();
    for p in cur {
        if added_nude_items.contains(&p.item) && !pre_strip_worn.iter().any(|w| w.item == p.item) {
            steps.push(Step {
                item: p.item,
                variant: p.variant,
                add: false,
            });
        }
    }
    for orig in pre_strip_worn {
        if !cur.iter().any(|c| c.item == orig.item && c.slot == orig.slot
            && swatch(c.variant) == swatch(orig.variant)) {
            steps.push(Step {
                item: orig.item,
                variant: swatch(orig.variant),
                add: true,
            });
        }
    }
    steps
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleResult {
    Applied,
    Preparing,
    Restoring,
    Cancelled,
}

pub fn restore_label(ped: usize, handle: u32) -> Option<&'static str> {
    let q = pending_restores().lock().unwrap_or_else(|e| e.into_inner());
    q.iter().find(|r| (r.ped, r.handle) == (ped, handle)).map(|r| {
        if r.retries_left == 0 { "Retry restore" } else { "Restoring..." }
    })
}

// An actor's original wardrobe may no longer be resident even though the
// rendered pieces are still readable. Never strip a look we cannot put back.
fn can_snapshot(worn: &[WornPiece]) -> bool {
    worn.iter().any(|p| p.slot == crate::body_details::SLOT_HEADS && p.item != 0)
        && worn.iter().any(|p| FULL_NAKED_STRIP.contains(&p.slot) && p.item != 0)
}

fn identity_intact(original: &[WornPiece], current: &[WornPiece]) -> bool {
    use crate::body_details::{SLOT_BODYLOWERS, SLOT_BODYUPPERS, SLOT_EYES, SLOT_HEADS};
    const SLOT_HAIR: u32 = 0x864B_03AE;
    original.iter().filter(|p| {
        matches!(p.slot, SLOT_HEADS | SLOT_EYES | SLOT_HAIR | SLOT_BODYUPPERS | SLOT_BODYLOWERS)
    }).all(|p| current.iter().any(|c| c.slot == p.slot && c.item == p.item))
}

// Keep the same total retry budget when waiting on an unavailable pack.
// The normal reschedule consumes one poll, so charge only the extra time here.
fn wait_for_stream(now_ms: u64, polls: &mut u8, next: &mut u64) {
    let delay = STREAM_POLLS.min(*polls);
    *polls -= delay.saturating_sub(1);
    *next = now_ms.saturating_add(u64::from(delay) * POLL_MS);
}

impl NakedNpcEntry {
    // Wait for streaming before the first edit. A separate fallback request
    // can still be applying when an upgrade or a quick OFF arrives.
    fn prepare(&mut self, handle: u32, now_ms: u64) {
        let original = &self.pre_strip_worn;
        let (steps, added, waiting) =
            build_strip_steps_for_profile(original, self.story_slot, self.profile, original);
        if waiting {
            schedule_preload(self.ped, handle, self.story_slot);
            if self.retries_left == POLLS {
                crate::char_mix::queue_own_wardrobe(self.ped, now_ms);
            }
        }
        if original.iter().any(|w| !wardrobe_naked::item_def_exists(w.item)) {
            crate::char_mix::queue_own_wardrobe(self.ped, now_ms);
            return;
        }
        // Only use the existing fallback if the primary pack timed out.
        if waiting && self.retries_left > 1 {
            return;
        }
        match wardrobe_naked::apply_obody_locked(self.ped, original, &steps) {
            Ok(id) => {
                self.added_nude_items = added;
                self.request = Some(id);
                self.retries_left = POLLS;
                tracing::info!("vi_body [obody]: submitted strip ped={:#x} request={id:#x} steps={}", self.ped, steps.len());
            }
            Err(wardrobe_naked::INCOMPLETE_OUTFIT) => {
                tracing::warn!("vi_body [obody]: incomplete strip request on ped={:#x}, waiting for wardrobe assets", self.ped);
                crate::char_mix::queue_own_wardrobe(self.ped, now_ms);
                wait_for_stream(now_ms, &mut self.retries_left, &mut self.next_retry_ms);
            }
            Err(_) => {}
        }
    }

    fn into_restore(self, handle: u32, now_ms: u64) -> PendingRestore {
        PendingRestore {
            ped: self.ped,
            handle,
            request: self.request,
            matched_once: false,
            pre_strip_worn: self.pre_strip_worn,
            added_nude_items: self.added_nude_items,
            retries_left: POLLS,
            next_retry_ms: now_ms.saturating_add(POLL_MS),
        }
    }
}

impl PendingRestore {
    fn reschedule(&mut self, now_ms: u64) {
        self.retries_left = self.retries_left.saturating_sub(1);
        self.next_retry_ms = self.next_retry_ms.max(now_ms.saturating_add(POLL_MS));
    }

    // Never confirm against the pre-apply snapshot. Even after the request
    // retires, require two separate matching polls before dropping our backup.
    fn poll(&mut self, in_flight: bool, cur: &[WornPiece], submit: impl FnOnce(&[Step]) -> Option<u32>) -> bool {
        if in_flight || cur.is_empty() {
            self.matched_once = false;
            return false;
        }
        self.request = None;
        let steps = build_restore_steps(cur, &self.pre_strip_worn, &self.added_nude_items);
        if steps.is_empty() {
            return std::mem::replace(&mut self.matched_once, true);
        }
        self.matched_once = false;
        if self.retries_left > 2 {
            self.request = submit(&steps);
        }
        false
    }

    fn try_restore(&mut self, now_ms: u64) -> bool {
        let ped = self.ped;
        let in_flight = self.request.is_some_and(|id| awaiting_apply(ped, id));
        let cur = if in_flight { Vec::new() } else { wardrobe_naked::complete_worn_pieces(ped) };
        let mut incomplete = false;
        let done = self.poll(in_flight, &cur, |steps| {
            match wardrobe_naked::apply_obody_locked(ped, &cur, steps) {
                Ok(id) => Some(id),
                Err(wardrobe_naked::INCOMPLETE_OUTFIT) => {
                    incomplete = true;
                    None
                }
                Err(_) => None,
            }
        });
        if incomplete {
            tracing::warn!("vi_body [obody]: incomplete restore request on ped={ped:#x}, waiting for wardrobe assets");
            crate::char_mix::queue_own_wardrobe(ped, now_ms);
            wait_for_stream(now_ms, &mut self.retries_left, &mut self.next_retry_ms);
        }
        done
    }
}

pub fn toggle_naked_for_ped(
    ped: usize,
    handle: u32,
    story_slot: Option<CharacterSlot>,
    now_ms: u64,
) -> Result<ToggleResult, &'static str> {
    if !rva::is_ped_handle_live(ped, handle) {
        return Err("target ped is no longer live");
    }
    let key = (ped, handle);
    {
        let mut q = pending_restores().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = q.iter_mut().find(|r| (r.ped, r.handle) == key) {
            if r.retries_left == 0 {
                r.retries_left = POLLS;
                r.matched_once = false;
                r.next_retry_ms = now_ms;
            }
            return Ok(ToggleResult::Restoring);
        }
    }
    let existing = naked_map().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
    if let Some(entry) = existing {
        sync_has_locked_flag();
        if entry.request.is_none() {
            // Cancel an unsubmitted strip without touching the actor.
            return Ok(ToggleResult::Cancelled);
        }
        pending_restores().lock().unwrap_or_else(|e| e.into_inner())
            .push(entry.into_restore(handle, now_ms));
        return Ok(ToggleResult::Restoring);
    }

    let pre_strip_worn = wardrobe_naked::complete_worn_pieces(ped);
    if !can_snapshot(&pre_strip_worn) {
        return Err("no complete outfit available to restore");
    }
    let profile = resolve_female_nude_profile(story_slot, &pre_strip_worn);
    let mut entry = NakedNpcEntry {
        ped, story_slot, profile, pre_strip_worn, added_nude_items: Vec::new(),
        request: None, retries_left: POLLS, next_retry_ms: now_ms.saturating_add(POLL_MS),
    };
    entry.prepare(handle, now_ms);
    let status = if entry.request.is_some() { ToggleResult::Applied } else { ToggleResult::Preparing };
    naked_map().lock().unwrap_or_else(|e| e.into_inner()).insert(key, entry);
    sync_has_locked_flag();
    Ok(status)
}

/// Poll only on the script thread. Never keep the map locked across a native
/// request because the outfit guard may run synchronously inside the call.
pub fn tick(now_ms: u64) -> bool {
    let mut changed = false;
    let mut strip_work = Vec::new();
    {
        let mut m = naked_map().lock().unwrap_or_else(|e| e.into_inner());
        let before = m.len();
        m.retain(|&(ped, handle), _| rva::is_ped_handle_live(ped, handle));
        changed |= m.len() != before;
        for (&key, entry) in m.iter() {
            if entry.retries_left > 0 && now_ms >= entry.next_retry_ms {
                strip_work.push((key, entry.clone()));
            }
        }
    }

    for (key @ (ped, handle), mut entry) in strip_work {
        let mut cancel = false;
        let mut restore = false;
        if let Some(id) = entry.request {
            if !awaiting_apply(ped, id) {
                let cur = wardrobe_naked::complete_worn_pieces(ped);
                if !cur.is_empty() {
                    // Even a complete request can lose streamed pieces on apply.
                    restore = !identity_intact(&entry.pre_strip_worn, &cur)
                        || cur.iter().any(|w| FULL_NAKED_STRIP.contains(&w.slot));
                    entry.retries_left = 0;
                }
            }
            if entry.retries_left > 0 {
                entry.retries_left -= 1;
                restore = entry.retries_left == 0;
            }
        } else if wardrobe_naked::complete_worn_pieces(ped) != entry.pre_strip_worn {
            // An unrelated outfit change won while streaming. Never overwrite it.
            cancel = true;
        } else {
            entry.prepare(handle, now_ms);
            if entry.request.is_none() {
                entry.retries_left -= 1;
                cancel = entry.retries_left == 0;
            } else {
                changed = true;
            }
        }
        if cancel || restore {
            naked_map().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
            changed = true;
            if restore {
                tracing::warn!("vi_body [obody]: incomplete strip on ped={ped:#x}, restoring original outfit");
                pending_restores().lock().unwrap_or_else(|e| e.into_inner())
                    .push(entry.into_restore(handle, now_ms));
            } else {
                tracing::warn!("vi_body [obody]: outfit changed or unavailable, cancelled strip on ped={ped:#x}");
            }
        } else {
            entry.next_retry_ms = entry.next_retry_ms.max(now_ms.saturating_add(POLL_MS));
            naked_map().lock().unwrap_or_else(|e| e.into_inner()).insert(key, entry);
        }
    }
    if changed {
        sync_has_locked_flag();
    }

    // 2. Process any deferred outfit restore retries.
    let due_restores = {
        let mut q = pending_restores().lock().unwrap_or_else(|e| e.into_inner());
        q.retain(|r| rva::is_ped_handle_live(r.ped, r.handle));
        let mut ready = Vec::new();
        let mut i = 0;
        while i < q.len() {
            if q[i].retries_left > 0 && now_ms >= q[i].next_retry_ms {
                ready.push(q.swap_remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };

    for mut r in due_restores {
        if r.try_restore(now_ms) {
            tracing::info!("vi_body [obody]: original outfit confirmed on ped={:#x}", r.ped);
            changed = true;
            continue;
        }
        r.reschedule(now_ms);
        if r.retries_left == 0 {
            tracing::warn!("vi_body [obody]: restore not confirmed, retaining original outfit for retry");
            changed = true;
        }
        pending_restores().lock().unwrap_or_else(|e| e.into_inner()).push(r);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: WornPiece = WornPiece {
        item: 0xDA41_B1AE, variant: BASE_VARIANT, slot: crate::body_details::SLOT_HEADS,
    };
    const TOP: WornPiece = WornPiece {
        item: 0x1111, variant: 0x0CA9_532A, slot: 0xB717_4333,
    };

    fn restoring() -> PendingRestore {
        NakedNpcEntry {
            ped: 1, story_slot: None, profile: FemaleNudeProfile::ambient_tier(0),
            request: Some(0x10042), pre_strip_worn: vec![HEAD, TOP],
            added_nude_items: vec![], retries_left: 0, next_retry_ms: 0,
        }.into_restore(12, 100)
    }

    #[test]
    fn rejected_pack_backs_off_without_extending_the_retry_window() {
        let mut r = restoring();
        let start = r.next_retry_ms;
        let mut attempts = 0;
        while r.retries_left > 0 {
            let now = r.next_retry_ms;
            if r.retries_left > 2 {
                wait_for_stream(now, &mut r.retries_left, &mut r.next_retry_ms);
                attempts += 1;
            }
            r.reschedule(now);
        }
        assert_eq!(attempts, 3);
        assert_eq!(r.next_retry_ms - start, u64::from(POLLS) * POLL_MS);
        assert_eq!(r.pre_strip_worn, [HEAD, TOP]);
    }

    #[test]
    fn quick_off_keeps_backup_across_late_apply_and_repeated_cycles() {
        for _ in 0..6 {
            let mut r = restoring();
            assert_eq!(r.next_retry_ms, 100 + POLL_MS);
            let dressed = [HEAD, TOP];
            assert!(!r.poll(true, &dressed, |_| panic!("strip still in flight")));
            assert_eq!(r.request, Some(0x10042));
            assert!(!r.poll(false, &dressed, |_| panic!("first stale match")));
            assert!(!r.poll(false, &[HEAD], |steps| {
                assert_eq!(steps.len(), 1);
                assert!(steps[0].add);
                assert_eq!((steps[0].item, steps[0].variant), (TOP.item, TOP.variant));
                Some(0x20042)
            }));
            assert!(!r.poll(true, &[HEAD], |_| panic!("duplicate restore")));
            assert_eq!(r.request, Some(0x20042));
            assert!(!r.poll(false, &dressed, |_| panic!()));
            assert!(r.poll(false, &dressed, |_| panic!()));
        }
    }

    #[test]
    fn missing_head_and_zero_step_looks_cannot_replace_the_backup() {
        assert!(can_snapshot(&[HEAD, TOP]));
        assert!(!can_snapshot(&[TOP]));
        assert!(!can_snapshot(&[HEAD]));
        let eyes = WornPiece { item: 3, slot: crate::body_details::SLOT_EYES, ..HEAD };
        assert!(!identity_intact(&[HEAD, eyes, TOP], &[eyes]));
        assert!(identity_intact(&[HEAD, eyes, TOP], &[HEAD, eyes]));
        let mut r = restoring();
        assert!(!r.poll(false, &[eyes], |steps| {
            assert_eq!(steps.len(), 2);
            assert_eq!(steps[0].item, HEAD.item);
            None // Native add rejected.
        }));
        assert_eq!(r.pre_strip_worn, [HEAD, TOP]);
        assert!(!r.poll(false, &[HEAD, TOP], |_| panic!()));
        assert!(!r.poll(false, &[], |_| panic!()));
        assert!(!r.poll(false, &[HEAD, TOP], |_| panic!()));
        assert!(r.poll(false, &[HEAD, TOP], |_| panic!()));
    }

    #[test]
    fn zero_is_base_only_and_the_slot_must_match() {
        let zero = WornPiece { variant: 0, ..TOP };
        let base = WornPiece { variant: BASE_VARIANT, ..TOP };
        let wrong_slot = WornPiece { slot: HEAD.slot, ..TOP };
        assert!(build_restore_steps(&[zero], &[base], &[]).is_empty());
        assert_eq!(build_restore_steps(&[zero], &[TOP], &[])[0].variant, TOP.variant);
        assert_eq!(build_restore_steps(&[TOP], &[zero], &[])[0].variant, BASE_VARIANT);
        assert_eq!(build_restore_steps(&[wrong_slot], &[TOP], &[]).len(), 1);
    }

    #[test]
    fn exhausted_restore_stays_recoverable() {
        let mut r = PendingRestore {
            ped: 1, handle: 12, pre_strip_worn: vec![WornPiece { item: 42, slot: 5, variant: 9 }],
            request: None, matched_once: false,
            added_nude_items: vec![3], retries_left: 1, next_retry_ms: 0,
        };
        r.reschedule(50);
        assert_eq!(r.retries_left, 0);
        pending_restores().lock().unwrap().push(r);
        assert_eq!(restore_label(1,12), Some("Retry restore"));
        assert_eq!(restore_label(1,13), None);
        assert_eq!(pending_restores().lock().unwrap().pop().unwrap().pre_strip_worn[0].item,42);
    }

    #[test]
    fn restoration_waits_for_the_original_swatch() {
        let want = WornPiece { item: 5, slot: 2, variant: 4 };
        let cur = WornPiece { variant: 9, ..want };
        let steps = build_restore_steps(&[cur], &[want], &[]);
        assert_eq!(steps.len(), 1);
        assert!(steps[0].add);
        assert_eq!(steps[0].variant, 4);
        assert!(build_restore_steps(&[want], &[want], &[]).is_empty());
    }

    #[test]
    fn resolves_story_and_ambient_skin_tone_profiles() {
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Lucia), &[]),
            FemaleNudeProfile::lucia()
        );
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Mandy), &[]),
            FemaleNudeProfile::mandy()
        );
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Vicky), &[]),
            FemaleNudeProfile::vicky()
        );
        // Verified entries from FEMALE_HEAD_SKIN_TABLE:
        // 0x0014EF91 -> tier 0 (Cau v2), 0x0135CC72 -> tier 1 (Black v2),
        // 0x00E93E8F -> tier 2 (Latina v4), 0x00B2DB16 -> tier 3 (Asian v2).
        let mk = |item: u32| [WornPiece { item, variant: BASE_VARIANT, slot: 0 }];
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x0014_EF91)).genitals,
            ITEM_GENITALS_LIGHT_CAU
        );
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x0135_CC72)).genitals,
            ITEM_GENITALS_DEEP_BROWN
        );
        let lat = resolve_female_nude_profile(None, &mk(0x00E9_3E8F));
        assert_eq!(lat.genitals, ITEM_GENITALS_OLIVE_LATINA);
        assert_eq!(lat.genitals_variant, GENITAL_VARIANT_V4);
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x00B2_DB16)).genitals,
            ITEM_GENITALS_FAIR_ASIAN
        );
    }

    #[test]
    fn restore_steps_remove_only_added_nude_items_and_readd_missing_clothes() {
        let orig_top = WornPiece { item: 0x1111, variant: 0x2222, slot: 0xB717_4333 };
        let orig_body = WornPiece { item: 0x3333, variant: BASE_VARIANT, slot: 0x9999 };
        let orig_nip = WornPiece { item: ITEM_LUCIA_NIPPLES, variant: BASE_VARIANT, slot: SLOT_BODYNIPPLES };
        let added_gen = WornPiece { item: ITEM_GENITALS_DEEP_BROWN, variant: GENITAL_VARIANT_V2, slot: SLOT_FEMALE_GENITALS };

        let pre = vec![orig_top, orig_body, orig_nip];
        let cur = vec![orig_body, orig_nip, added_gen];
        let added = vec![ITEM_GENITALS_DEEP_BROWN, ITEM_LUCIA_NIPPLES];

        let steps = build_restore_steps(&cur, &pre, &added);
        assert_eq!(steps.len(), 2);
        // Removes added genitals (not in pre), keeps orig_nip (was in pre), re-adds orig_top.
        assert!(steps.iter().any(|s| s.item == ITEM_GENITALS_DEEP_BROWN && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x1111 && s.variant == 0x2222 && s.add));
        assert!(!steps.iter().any(|s| s.item == ITEM_LUCIA_NIPPLES && !s.add));
    }
}
