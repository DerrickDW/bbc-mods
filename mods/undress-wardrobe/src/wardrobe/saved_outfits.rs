//! Saved Outfits in 1.0.2.1. The shop previews the primary slot, but the
//! wardrobe service commits the secondary slot. A preview must never write the INI.
use super::*;

const LUCIA: u32 = 0xd058_819f;
const SHOP: u32 = 0x08d1_7348;
const WARDROBE: u32 = 0x17ca_1d94;
// Identical switches in 08d17348:76bc64 and 17ca1d94:2179bc.
const USER_SLOTS: [u32; 10] = [
    0x8802_74e1,
    0x9c0b_9d3b,
    0x9dc7_a0b3,
    0xb8a0_5664,
    0xca63_79ea,
    0xe251_a9c6,
    0xfd37_5f91,
    0xfefd_631d,
    0x563e_915a,
    0x6d89_bedc,
];

static COPY: AtomicUsize = AtomicUsize::new(0);
static REPLACE: AtomicUsize = AtomicUsize::new(0);
static SET_ACTIVE: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicBool = AtomicBool::new(false);

/// scrVM stores the address of the current native opcode at frame[0]
/// (0x143de7421, 0x143de74b9). Parent frames hold the address *after* CALL.
/// See 0x143de239a..0x143de23c9 and the car-wardrobe module lookup.
fn script_frame() -> Option<usize> {
    let tls = crate::undress::thread_block();
    let vm = read::<usize>(tls.checked_add(0x1478)?)?;
    read::<usize>(vm.checked_add(0x48)?).filter(|&f| f >= 0x10000)
}

fn site(frame: usize) -> Option<(u32, u32)> {
    let [ip, program] = read::<[usize; 2]>(frame)?;
    let module = read::<u32>(program.checked_add(0x10)?)?;
    let code = read::<usize>(program.checked_add(0xe8)?)?;
    Some((module, u32::try_from(ip.checked_sub(code)?).ok()?))
}

fn current_site() -> Option<(u32, u32)> {
    site(script_frame()?)
}

fn playing_lucia() -> bool {
    player_ped().is_some_and(on_lucias_model)
}

fn wardrobe_open(st: &WardrobeState) -> bool {
    st.in_wardrobe
        && st.wardrobe_exit_ms == 0
        && !st.on_mv_tab
        && st.cur_native_tab == NativeTab::Outfits
}

fn editable_preset(slot: u32) -> bool {
    USER_SLOTS.contains(&slot) || slot == REGULAR
}

const REGULAR: u32 = 0x9d26_590d;
const CURRENT: u32 = 0x3db5_f65a;

// Match the original wardrobe mix path. Primary is the preview, secondary
// is the committed outfit. Updating both also posts a second script event
// (142771a6b..142771bfa) and loses the game's committed reference.
fn changed_mix(primary: u32, pins: &[Pin], bindings: &[(u32, Vec<Pin>)]) -> bool {
    editable_preset(primary) && !pins.is_empty() && different(pins, bindings, primary)
}

pub(super) fn sync_changed_mix() {
    let addr = SET_ACTIVE.load(Ordering::Acquire);
    if addr == 0 || !READY.load(Ordering::Acquire) || !playing_lucia() {
        return;
    }
    let Some(primary) = active_slot(LUCIA, 0) else {
        return;
    };
    {
        let Ok(st) = STATE.try_lock() else {
            EDIT_REQUESTED.store(true, Ordering::Release);
            return;
        };
        if !changed_mix(primary, &st.pins, &st.slot_pins) {
            return;
        }
    }
    // Called only under the native lock in work(). No inventory copy or
    // release, no secondary setter, and no lock held across the notification.
    let set: extern "win64" fn(u32, u32, u8, u8) = unsafe { std::mem::transmute(addr) };
    set(LUCIA, CURRENT, 0, 6);
    wlog(format!(
        "changed mix from {primary:x} primary={:x?} secondary={:x?}",
        active_slot(LUCIA, 0),
        active_slot(LUCIA, 1)
    ));
}

#[derive(Debug, PartialEq, Eq)]
enum Write {
    Save,
    Clear,
}

fn slot_write(id: u32, slot: u32, copy: bool, caller: Option<(u32, u32)>) -> Option<Write> {
    if id != LUCIA || !USER_SLOTS.contains(&slot) {
        return None;
    }
    match (copy, caller) {
        // Capture from the live inventory. Other copies include auto-repairs.
        (true, Some((WARDROBE, 0x217b2c))) => Some(Write::Save),
        // Both paths allocate a new empty request after releasing the old one.
        (false, Some((SHOP, 0x76bfa2 | 0x76be1e))) => Some(Write::Clear),
        _ => None,
    }
}

type Transfer = extern "win64" fn(u32, u32, u32) -> u8;

unsafe extern "win64" fn hook_copy(id: u32, req: u32, slot: u32) -> u8 {
    let orig: Transfer = unsafe { std::mem::transmute(COPY.load(Ordering::Acquire)) };
    let ok = orig(id, req, slot);
    after_transfer(id, req, slot, true, ok);
    ok
}

unsafe extern "win64" fn hook_replace(id: u32, req: u32, slot: u32) -> u8 {
    let orig: Transfer = unsafe { std::mem::transmute(REPLACE.load(Ordering::Acquire)) };
    let ok = orig(id, req, slot);
    after_transfer(id, req, slot, false, ok);
    ok
}

fn after_transfer(id: u32, req: u32, slot: u32, copy: bool, ok: u8) {
    if id != LUCIA || !USER_SLOTS.contains(&slot) || !READY.load(Ordering::Acquire) {
        return;
    }
    let caller = current_site();
    wlog(format!(
        "slot transfer copy={copy} req={req:#x} slot={slot:#010x} result={ok} site={caller:x?}"
    ));
    let Some(action) = slot_write(id, slot, copy, caller) else {
        return;
    };
    if !playing_lucia() {
        return;
    }
    // 027c4d73 may initialize an empty slot by transferring the request
    // instead of copying it. That branch returns zero even on success.
    if ok == 0 && (!copy || !owns_request(id, slot, req)) {
        wlog(format!(
            "slot {slot:#010x} write unconfirmed, preserving pins"
        ));
        return;
    }
    let who = active_female_key();
    let pins = if action == Write::Save {
        EDIT_REQUESTED.store(false, Ordering::Release);
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.outfit_select_ms = None;
        st.pins.clone()
    } else {
        Vec::new()
    };
    if !save_pins_to_disk(&slot_section_key(who, slot), &pins) {
        return;
    }
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.slot_pins.retain(|(k, _)| *k != slot);
        if !pins.is_empty() {
            st.slot_pins.push((slot, pins.clone()));
        }
    }
    wlog(format!(
        "slot {action:?} {slot:#010x} [{who}] pins={}",
        pins.len()
    ));
}

/// 0x14288525c/276 initialize primary/secondary during load. In the shop,
/// 17ca1d94:10e5c2 resets the primary slot without a selection. A successful
/// save at 217b2c is followed by secondary (217b4e), then primary (217b5d).
unsafe extern "win64" fn hook_set_active(id: u32, slot: u32, secondary: u8, flag: u8) {
    let orig: extern "win64" fn(u32, u32, u8, u8) =
        unsafe { std::mem::transmute(SET_ACTIVE.load(Ordering::Acquire)) };
    orig(id, slot, secondary, flag);
    if id != LUCIA || !READY.load(Ordering::Acquire) {
        return;
    }
    let caller = if flag == 6 { current_site() } else { None };
    wlog(format!(
        "slot active {slot:#010x} secondary={secondary} flag={flag} site={caller:x?}"
    ));
    if !(committed_slot(id, slot, secondary, flag)
        || (slot == REGULAR && secondary == 1 && flag == 6))
        || !playing_lucia()
    {
        return;
    }
    // The setter returns void and can exit before writing.
    if active_slot(id, secondary) != Some(slot) {
        wlog(format!("slot {slot:#010x} unconfirmed, preserving pins"));
        return;
    }
    let now = ms() as u64;
    let action = {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let action = outfit_action(
            slot,
            caller,
            st.in_wardrobe,
            wardrobe_open(&st),
            st.outfit_select_ms,
            now,
        );
        if action != OutfitAction::Keep || caller == Some((WARDROBE, 0x217b4e)) {
            st.outfit_select_ms = None;
        }
        action
    };
    let who = active_female_key();
    let pins = match action {
        OutfitAction::Keep => {
            wlog(format!(
                "preserved active mix on slot notification {slot:x}"
            ));
            return;
        }
        OutfitAction::Release => Vec::new(),
        OutfitAction::Restore => load_pins_from_disk(&slot_section_key(who, slot)),
    };
    let has_pins = !pins.is_empty();
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        EDIT_REQUESTED.store(false, Ordering::Release);
        CLOTHING_REVISION.fetch_add(1, Ordering::Release);
        st.selection = None;
        st.active_mv = None;
        st.reapply_mv_at = None;
        st.reapply_mv_budget = 0;
        st.preview_dirty = false;
        st.preview_applied = false;
        st.committed_worn.clear();
        st.pins = pins.clone();
        st.native_baseline.clear();
        st.pending = None;
        st.queue.clear();
        st.last_slot_equip_ms = if has_pins { now } else { 0 };
        st.reapply_pins_at = has_pins.then_some(now);
        st.restore_needed = has_pins && !st.in_wardrobe;
        st.restore_since_ms = now;
        st.restore_attempts = 0;
        st.restore_pack_asked = false;
        RESTORE_PENDING.store(st.restore_needed, Ordering::Release);
    }
    if has_pins {
        request_packs_for_pins(&pins);
        HAS_WORK.store(true, Ordering::Release);
    }
    let persisted = save_pins_to_disk(who, &pins);
    wlog(format!(
        "slot {action:?} {slot:#010x} [{who}] persisted={persisted} pins={}",
        pins.len()
    ));
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OutfitAction {
    Keep,
    Restore,
    Release,
}

// 26198d can replay the current slot merely on opening the safehouse menu.
// In the captured run all five explicit regular outfit picks reached 2bb878
// after 2bb7e2, with 97..107 ms from the select event. The timeout only
// discards stale selections. It never authorizes an equip on its own.
fn outfit_action(
    slot: u32,
    caller: Option<(u32, u32)>,
    in_wardrobe: bool,
    open: bool,
    selection: Option<u64>,
    now: u64,
) -> OutfitAction {
    if caller == Some((WARDROBE, 0x217b4e)) {
        return OutfitAction::Keep;
    }
    let selected = open && selection.is_some_and(|t| now.checked_sub(t).is_some_and(|d| d <= 1500));
    if slot == REGULAR {
        if selected && matches!(caller, Some((WARDROBE, 0x2bb878 | 0x26198d))) {
            return OutfitAction::Release;
        }
        return OutfitAction::Keep;
    }
    // Preserve the existing out-of-menu (car wardrobe) saved-slot flow.
    if USER_SLOTS.contains(&slot) && (!in_wardrobe || selected) {
        return OutfitAction::Restore;
    }
    OutfitAction::Keep
}

fn committed_slot(id: u32, slot: u32, secondary: u8, flag: u8) -> bool {
    id == LUCIA && secondary == 1 && flag == 6 && USER_SLOTS.contains(&slot)
}

fn outfit_entry(id: u32) -> Option<usize> {
    let b = BASE.load(Ordering::Relaxed);
    let count = read::<u16>(b + 0x078a_ba18)?;
    let base = read::<usize>(b + 0x078a_ba10)?;
    if count > 32 || base < 0x10000 {
        return None;
    }
    for i in 0..usize::from(count) {
        let entry = base.checked_add(i * 0x948)?;
        if read::<u32>(entry)? == id {
            return Some(entry);
        }
    }
    None
}

fn active_slot(id: u32, secondary: u8) -> Option<u32> {
    read::<u32>(outfit_entry(id)?.checked_add(0x20 + 4 * usize::from(secondary))?)
}

// Same slot layout as 0x14114321b..0x141143279, read under the native lock.
fn request_for(id: u32, slot: u32) -> Option<u32> {
    let entry = outfit_entry(id)?;
    let count = read::<u16>(entry + 0x18)?;
    let slots = read::<usize>(entry + 0x10)?;
    if slots < 0x10000 || count > 144 {
        return None;
    }
    (0..usize::from(count)).find_map(|i| {
        let [key, req] = read::<[u32; 2]>(slots.checked_add(i * 16)?)?;
        (key == slot && req as u16 != 0xffff).then_some(req)
    })
}

fn owns_request(id: u32, slot: u32, req: u32) -> bool {
    request_for(id, slot) == Some(req)
}

// 48391b87:02b8ee is the *comparison*, not the equip path. For player slots
// it loads a request and compares item/variant pairs with CInventory (00580f).
// A difference in the sidecar is sufficient for inequality. Equality still
// needs the game's full comparison. Leave all other request consumers alone.
const COMPARISON: u32 = 0x4839_1b87;
static REQUEST: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static ITEM_SLOT: AtomicUsize = AtomicUsize::new(0);
static LOG_CHECKS: AtomicU32 = AtomicU32::new(0);
static BASE_LOGS: AtomicU32 = AtomicU32::new(0);

pub(super) fn read_bindings(who: &str) -> Vec<(u32, Vec<Pin>)> {
    let Some(path) = wardrobe_pins_path() else {
        return Vec::new();
    };
    let _held = PINS_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    USER_SLOTS
        .iter()
        .filter_map(|&slot| {
            let pins = parse_pins_ini(&text, &slot_section_key(who, slot));
            (!pins.is_empty()).then_some((slot, pins))
        })
        .collect()
}

fn different(pins: &[Pin], bindings: &[(u32, Vec<Pin>)], slot: u32) -> bool {
    let saved = bindings
        .iter()
        .find(|(k, _)| *k == slot)
        .map_or(&[][..], |(_, pins)| pins.as_slice());
    !pins_equivalent(pins, saved)
}

type Native = extern "win64" fn(usize);

/// On entry to CALLNATIVE, args, results and the two counts are at
/// +0, +8, +16 and +20 (0x143de7425..0x143de7468). Never change the
/// request itself, OUTFIT_TBL, or the registration/signature query.
#[repr(C)]
#[derive(Default, Copy, Clone)]
struct Call {
    args: usize,
    result: usize,
    argc: i32,
    results: u32,
}

fn check_context(ctx: usize, argc: i32) -> Option<Call> {
    if !READY.load(Ordering::Acquire) {
        return None;
    }
    let c = read::<Call>(ctx)?;
    (c.argc == argc && c.results == 1 && c.args >= 0x10000 && c.result >= 0x10000).then_some(c)
}

fn from_outfit_row(frame: usize) -> bool {
    // Only the Saved Outfits comparison callback (92dd63 / 7bcb24).
    // Never supply a missing request to item rows, focus or selection.
    matches!(
        frame.checked_sub(0x38).and_then(site),
        Some((SHOP, 0x7979b2))
    )
}

fn trace_check(msg: impl FnOnce() -> String) {
    if LOG_CHECKS.fetch_add(1, Ordering::Relaxed) < 48 {
        wlog(msg());
    }
}

unsafe extern "win64" fn hook_request(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(REQUEST.load(Ordering::Acquire)) };
    orig(ctx);
    let Some(c) = check_context(ctx, 2) else {
        return;
    };
    let Some([id, slot]) = read::<[u64; 2]>(c.args) else {
        return;
    };
    let slot = slot as u32;
    if id as u32 != LUCIA {
        return;
    }
    let Some(frame) = script_frame() else { return };
    let ip = site(frame);
    if matches!(ip, Some((SHOP, 0x75f24a | 0x75f58b))) {
        let Ok(st) = STATE.try_lock() else { return };
        let tab = st.cur_native_tab;
        let trace = st.in_wardrobe
            && !st.on_mv_tab
            && !matches!(tab, NativeTab::Outfits | NativeTab::Unknown);
        drop(st);
        if trace && BASE_LOGS.fetch_add(1, Ordering::Relaxed) < 48 {
            wlog(format!(
                "Wear base {tab:?} slot={slot:x} request={:x?} caller={ip:x?}",
                read::<u32>(c.result)
            ));
        }
        return;
    }
    if !USER_SLOTS.contains(&slot)
        || ip != Some((COMPARISON, 0x02b9c1))
        || !from_outfit_row(frame)
        || !playing_lucia()
    {
        return;
    }
    let Ok(st) = STATE.try_lock() else { return };
    if !wardrobe_open(&st) {
        return;
    }
    let mismatch = different(&st.pins, &st.slot_pins, slot);
    drop(st);
    trace_check(|| format!("outfit compare slot={slot:#010x} pins_differ={mismatch}"));
    if mismatch {
        // This comparison alone returns false at 02b9e0 on no matching
        // request. Lookup for validation (76bc24), Save and Equip is intact.
        unsafe { (c.result as *mut u32).write_unaligned(u32::MAX) };
    }
}

unsafe extern "win64" fn hook_active(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(ACTIVE.load(Ordering::Acquire)) };
    orig(ctx);
    let Some(c) = check_context(ctx, 2) else {
        return;
    };
    let Some([id, secondary]) = read::<[u64; 2]>(c.args) else {
        return;
    };
    if id as u32 != LUCIA || secondary as u32 != 0 {
        return;
    }
    let Some(frame) = script_frame() else { return };
    match site(frame) {
        Some((SHOP, 0x5e6926)) => {
            // Reaching this check proves the duplicate scan did not lock
            // Current Outfit. The native restricted-outfit check stays intact.
            let slot = read::<u32>(c.result);
            wlog(format!(
                "Current Outfit reached eligibility check primary={slot:x?} secondary={:x?}",
                active_slot(LUCIA, 1)
            ));
        }
        Some((COMPARISON, 0x02babf)) if from_outfit_row(frame) && playing_lucia() => {
            // Preset rows compare directly against primary. A preset has no
            // sidecar. It cannot be the same outfit as a pinned combination.
            let Ok(st) = STATE.try_lock() else { return };
            if wardrobe_open(&st) && st.pins.iter().any(|p| p.topless || !p.pieces.is_empty()) {
                unsafe { (c.result as *mut u32).write_unaligned(0) };
                trace_check(|| "outfit compare: pinned look differs from preset".into());
            }
        }
        _ => {}
    }
}

unsafe extern "win64" fn hook_item_slot(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(ITEM_SLOT.load(Ordering::Acquire)) };
    orig(ctx);
    let Some(c) = check_context(ctx, 1) else {
        return;
    };
    let Ok(st) = STATE.try_lock() else { return };
    if !st.in_wardrobe || st.on_mv_tab || st.wardrobe_exit_ms != 0 {
        return;
    }
    let tab = st.cur_native_tab;
    let has_overlay =
        wardrobe_open(&st) && st.pins.iter().any(|p| p.topless || !p.pieces.is_empty());
    drop(st);
    let Some(frame) = script_frame() else { return };
    let Some((SHOP, ip)) = site(frame) else {
        return;
    };
    if matches!(ip, 0x8b444a | 0x70f4c5) {
        let _ = wear_trace::item(tab, c, frame, ip);
        return;
    }
    if !has_overlay || ip != 0x680980 {
        return;
    }
    let (Some(item), Some(slot)) = (read::<u32>(c.args), read::<u32>(c.result)) else {
        return;
    };
    // The Current Outfit scan can visit borrowed single garments. Never
    // alter the 97e83d / 97ed8f item-list calls, even on the Outfits tab.
    // 680980 -> 6068d6 -> 1e1766 treats slot 0 as unoccupied.
    if frame.checked_sub(0x38).and_then(site) == Some((SHOP, 0x7ee48c))
        && save_scan(frame.checked_sub(0x70).and_then(site), has_overlay)
        && playing_lucia()
    {
        unsafe { (c.result as *mut u32).write_unaligned(0) };
        trace_check(|| format!("outfit compare hidden item={item:#010x} slot={slot:#010x}"));
    }
}

fn save_scan(caller: Option<(u32, u32)>, overlay: bool) -> bool {
    overlay && matches!(caller, Some((SHOP, 0x806c42 | 0x806cb0)))
}

#[path = "wear_retry.rs"]
mod wear_retry;

#[path = "wear_trace.rs"]
mod wear_trace;

pub(super) fn install(base: usize) {
    const PUSH4: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
    const PUSH3: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];
    for (rva, entry, hook, orig) in [
        (0x027c_4bb0, PUSH4, hook_copy as *const (), &COPY),
        (0x03e9_6300, PUSH3, hook_replace as *const (), &REPLACE),
        (
            0x0277_1980,
            PUSH4,
            hook_set_active as *const (),
            &SET_ACTIVE,
        ),
        (0x03e8_5a00, PUSH3, hook_request as *const (), &REQUEST),
        (0x03e8_48e0, PUSH3, hook_active as *const (), &ACTIVE),
        (0x03e8_62d0, PUSH3, hook_item_slot as *const (), &ITEM_SLOT),
    ] {
        if let Err(e) = bbc_mods::host::detour(base + rva, entry, hook as usize, orig) {
            tracing::warn!("wardrobe: Saved Outfits disabled, hook {rva:#x} failed: {e}");
            return;
        }
    }
    READY.store(true, Ordering::Release);
    tracing::info!("wardrobe: Lucia Saved Outfits v5 installed (6 hooks)");
    wear_trace::install(base);
    wear_retry::install(base);
}

#[cfg(test)]
mod tests {
    use super::*;

    const JASON: u32 = 0x072b_3ff4;
    const OPEN_SLOT: u32 = 0x9d26_590d;
    const BIKINI: &str = "[lucia]\n\
        pin = bra|0|662d9bf7:44e21c90:a997270c\n\
        pin = undies|0|191c995c:44e21c90:768bc00a\n\
        pin = footwear|0|9690a6d0:44e21c90:d7c6badd\n\
        pin = acc:284f1925|0|bcb9eef9:44e21c90:284f1925\n";

    #[test]
    fn mixed_primary_changes_only_when_pins_differ_from_saved_contents() {
        let pins = parse_pins_ini(BIKINI, "lucia");
        for slot in USER_SLOTS {
            let binding = vec![(slot, pins.clone())];
            assert!(!changed_mix(slot, &pins, &binding));
            assert!(changed_mix(slot, &pins[1..], &binding));
            assert!(!changed_mix(slot, &[], &binding));
            assert!(!committed_slot(LUCIA, slot, 1, 1));
            assert!(committed_slot(LUCIA, slot, 1, 6));
        }
        assert!(changed_mix(OPEN_SLOT, &pins, &[]));
        assert!(!changed_mix(CURRENT, &pins, &[]));
        assert!(!changed_mix(0, &pins, &[]));
        assert!(!changed_mix(0xdead_beef, &pins, &[]));
    }

    #[test]
    fn edit_targets_only_known_presets() {
        assert!(USER_SLOTS.into_iter().all(editable_preset));
        assert!(editable_preset(0x9d26_590d));
        assert!(!editable_preset(0x3db5_f65a));
        assert!(!editable_preset(0));
        assert!(!editable_preset(0xdead_beef));
    }

    #[test]
    fn observed_open_and_five_regular_commits_are_distinct() {
        let passive = Some((WARDROBE, 0x26198d));
        let regular = Some((WARDROBE, 0x2bb878));
        assert_eq!(
            outfit_action(USER_SLOTS[2], passive, true, true, None, 68876),
            OutfitAction::Keep
        );
        assert_eq!(
            outfit_action(USER_SLOTS[2], passive, true, true, Some(68810), 68876),
            OutfitAction::Restore
        );
        assert_eq!(
            outfit_action(
                USER_SLOTS[2],
                Some((WARDROBE, 0x217b4e)),
                true,
                true,
                Some(68810),
                68876
            ),
            OutfitAction::Keep
        );
        for (click, commit) in [
            (156883, 156990),
            (161368, 161467),
            (164532, 164632),
            (176251, 176353),
            (177097, 177195),
        ] {
            assert_eq!(
                outfit_action(REGULAR, regular, true, true, Some(click), commit),
                OutfitAction::Release
            );
            assert_eq!(
                outfit_action(REGULAR, regular, true, true, None, commit),
                OutfitAction::Keep
            );
            assert_eq!(
                outfit_action(REGULAR, regular, true, false, Some(click), commit),
                OutfitAction::Keep
            );
            assert_eq!(
                outfit_action(REGULAR, regular, true, true, Some(click), commit + 2000),
                OutfitAction::Keep
            );
            assert_eq!(
                outfit_action(
                    REGULAR,
                    Some((WARDROBE, 0x2bb7e2)),
                    true,
                    true,
                    Some(click),
                    commit
                ),
                OutfitAction::Keep
            );
        }
        let pins = parse_pins_ini(BIKINI, "lucia");
        let key = slot_section_key("lucia", USER_SLOTS[2]);
        let ini = rewrite_pins_ini(BIKINI, &key, &pins);
        let switched = rewrite_pins_ini(&ini, "lucia", &[]);
        assert!(parse_pins_ini(&switched, "lucia").is_empty());
        assert!(pins_equivalent(&pins, &parse_pins_ini(&switched, &key)));
    }

    #[test]
    fn wardrobe_open_and_preview_preserve_all_four_pins() {
        let pins = parse_pins_ini(BIKINI, "lucia");
        assert_eq!(pins.len(), 4);
        // 32813 ms load, 82190 ms auto-reset, then a hover over a user slot.
        for (slot, secondary, flag) in [
            (OPEN_SLOT, 0, 1),
            (OPEN_SLOT, 0, 6),
            (USER_SLOTS[0], 0, 6),
            (0x3db5_f65a, 1, 6),
            (OPEN_SLOT, 1, 6),
        ] {
            assert!(!committed_slot(LUCIA, slot, secondary, flag));
        }
        assert!(committed_slot(LUCIA, USER_SLOTS[0], 1, 6));
        assert!(!committed_slot(LUCIA, USER_SLOTS[0], 1, 1));
        assert!(!committed_slot(JASON, USER_SLOTS[0], 1, 6));
    }

    #[test]
    fn only_explicit_service_save_binds_and_empty_replacement_clears() {
        for slot in USER_SLOTS {
            assert_eq!(
                slot_write(LUCIA, slot, true, Some((WARDROBE, 0x217b2c))),
                Some(Write::Save)
            );
            for site in [0x76be1e, 0x76bfa2] {
                assert_eq!(
                    slot_write(LUCIA, slot, false, Some((SHOP, site))),
                    Some(Write::Clear)
                );
            }
            assert_eq!(
                slot_write(LUCIA, slot, true, Some((WARDROBE, 0x10d58f))),
                None
            );
            assert_eq!(slot_write(LUCIA, slot, true, None), None);
            assert_eq!(
                slot_write(JASON, slot, true, Some((WARDROBE, 0x217b2c))),
                None
            );
        }
        assert_eq!(
            slot_write(LUCIA, OPEN_SLOT, true, Some((WARDROBE, 0x217b2c))),
            None
        );
    }

    #[test]
    fn same_base_clothes_compare_by_slot_including_vanilla_overwrite() {
        let pins = parse_pins_ini(BIKINI, "lucia");
        let (a, b) = (USER_SLOTS[1], USER_SLOTS[3]);
        let key = slot_section_key("lucia", a);
        let saved = rewrite_pins_ini(BIKINI, &key, &pins);
        let slots = vec![(a, parse_pins_ini(&saved, &key))];
        assert!(!different(&pins, &slots, a));
        assert!(different(&pins, &slots, b));
        assert!(different(&pins[..1], &slots, a));
        assert!(different(&[], &slots, a));
        assert!(!different(&[], &slots, b));
        let replaced = rewrite_pins_ini(&saved, &key, &[]);
        assert!(parse_pins_ini(&replaced, &key).is_empty());
        assert!(pins_equivalent(&parse_pins_ini(&replaced, "lucia"), &pins));
    }

    #[test]
    fn only_recursive_outfit_scans_can_hide_borrowed_items() {
        for ip in [0x806c42, 0x806cb0] {
            assert!(save_scan(Some((SHOP, ip)), true));
            assert!(!save_scan(Some((SHOP, ip)), false));
            assert!(!save_scan(Some((WARDROBE, ip)), true));
        }
        for ip in [0x97e844, 0x97ed96, 0x97e901, 0x97ec64, 0x8b444a, 0x70f4c5] {
            assert!(!save_scan(Some((SHOP, ip)), true));
        }
        assert!(!save_scan(None, true));
    }

    #[test]
    fn vm_frame_distinguishes_comparison_from_real_request_lookup() {
        let mut shop = [0usize; 32];
        let mut shared = [0usize; 32];
        shop[2] = SHOP as usize;
        shared[2] = COMPARISON as usize;
        shop[0xe8 / 8] = 0x200000;
        shared[0xe8 / 8] = 0x900000;
        let mut frames = [[0usize; 7]; 2];
        frames[0][0] = shop[0xe8 / 8] + 0x7979b2;
        frames[0][1] = shop.as_ptr() as usize;
        frames[1][0] = shared[0xe8 / 8] + 0x02b9c1;
        frames[1][1] = shared.as_ptr() as usize;
        let frame = frames[1].as_ptr() as usize;
        assert_eq!(site(frame), Some((COMPARISON, 0x02b9c1)));
        assert!(from_outfit_row(frame));
        for ip in [0x7ce016, 0x97208c, 0x6e5455, 0x983c7c] {
            frames[0][0] = shop[0xe8 / 8] + ip;
            std::hint::black_box(&frames);
            assert!(!from_outfit_row(frame));
        }
        frames[0][0] = shop[0xe8 / 8] + 0x76bc24;
        std::hint::black_box(&frames);
        assert!(!from_outfit_row(frame));
        assert_eq!(site(0), None);
        assert_eq!(std::mem::size_of::<Call>(), 24);
    }
}
