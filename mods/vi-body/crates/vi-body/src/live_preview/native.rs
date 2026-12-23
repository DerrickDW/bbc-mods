//! The two multi-source constructors never call the single-list submitter.
//! Both hold the recursive clothing lock through the pre-hash call. Work on
//! their temporary output only, without writing to a source look or save.
use super::*;
use wardrobe_studio::read_safe as read;

const FINALIZE: usize = 0x0277_43b0;
const SHOP: u32 = 0x08d1_7348;
const SERVICE: u32 = 0x17ca_1d94;
const SCRIPT_APPLY_RET: usize = 0x03eb_92a7;
const LUCIA: u32 = 0xd058_819f;
const JASON: u32 = 0x072b_3ff4;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static MENU_LOGS: AtomicU32 = AtomicU32::new(0);
static LOAD_LOGS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Builder {
    Basic,
    Extended,
}

fn builder(ret: usize) -> Option<Builder> {
    match ret {
        0x0277_3cbc | 0x0277_3cdb | 0x0277_3cfb => Some(Builder::Basic),
        0x027a_4f0f | 0x027a_4f2e | 0x027a_4f4e => Some(Builder::Extended),
        _ => None,
    }
}

// The IP must identify the native instruction constructing a temporary output.
// In particular, neither eligibility tests nor saved-outfit copies qualify.
fn menu_origin(kind: Builder, module: u32, ip: u32) -> Option<Origin> {
    match (kind, module, ip) {
        (Builder::Basic, SHOP, 0x4c9570) | (Builder::Extended, SHOP, 0x6896d5) => {
            Some(Origin::Shop)
        }
        // Temporary player outfit IDs at service +0x64 and +0x60 are
        // applied by 1e32a7 and 1e3911 respectively, then released.
        (Builder::Extended, SERVICE, 0x1e3215 | 0x1e387f) => Some(Origin::Handoff),
        (Builder::Basic, SERVICE, 0x2b9ed8)
        | (
            Builder::Extended,
            SERVICE,
            0x2ac327 | 0x2ace7a | 0x2ad841 | 0x2bb454 | 0x2c77bc | 0x2ea79b,
        ) => Some(Origin::Service),
        _ => None,
    }
}

fn script_site() -> Option<(u32, u32)> {
    let idx = rva::TLS_INDEX.load(Ordering::Acquire);
    if idx == u32::MAX {
        return None;
    }
    let array: usize;
    unsafe {
        std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
    }
    let block = read::<usize>(array.checked_add(idx as usize * 8)?)?;
    let vm = read::<usize>(block.checked_add(0x1478)?)?;
    let frame = read::<usize>(vm.checked_add(0x48)?)?;
    let [ip, program] = read::<[usize; 2]>(frame)?;
    let module = read(program.checked_add(0x10)?)?;
    let code = read::<usize>(program.checked_add(0xe8)?)?;
    Some((module, u32::try_from(ip.checked_sub(code)?).ok()?))
}

fn character(model: u64, tag: u32, owner: Option<u32>) -> Option<CharacterSlot> {
    let (slot, expected) = match model {
        rva::JASON_MODEL_KEY => (CharacterSlot::Jason, JASON),
        rva::LUCIA_MODEL_KEY => (CharacterSlot::Lucia, LUCIA),
        _ => return None,
    };
    ((tag == 0 || tag == expected) && owner.is_none_or(|h| h == expected)).then_some(slot)
}

fn model_key(ped: usize) -> Option<u64> {
    let model = read::<usize>(ped.checked_add(rva::ENT_MODEL_INFO_OFF)?)?;
    read(model.checked_add(rva::MI_KEY64_OFF)?)
}

fn pc(base: usize, at: usize) -> Option<usize> {
    read::<usize>(at)?.checked_sub(base)
}

fn stored_outfit(base: usize, id: u32) -> bool {
    // Same membership check used by 142773eb0 for each source request.
    // A named outfit must never serve as our output.
    let lookup: extern "win64" fn(u32, *mut u32, *mut u32) -> u8 =
        unsafe { std::mem::transmute(base + 0x0277_6b30) };
    let (mut owner, mut slot) = (0, 0);
    lookup(id, &mut owner, &mut slot) != 0
}

// Both #109 sessions applied the wardrobe service request to the player
// here. Shop previews use a different site and a different ped.
fn accessory_commit(player: bool, caller: Option<usize>, site: Option<(u32, u32)>) -> bool {
    player && caller == Some(SCRIPT_APPLY_RET) && site == Some((SERVICE, 0x2bb5d1))
}

// Observe the application boundary without editing the finalized request.
pub(crate) fn on_apply(ped: usize, id: u32, ret: usize) {
    static APPLIES: AtomicU32 = AtomicU32::new(0);
    static EXITS: AtomicU32 = AtomicU32::new(0);
    if !state::is_enabled() || !rva::is_valid_ptr(ped) {
        return;
    }
    let caller = ret.checked_sub(rva::base()).filter(|&n| n < 0x0600_0000);
    let loading = caller == Some(0x0277_2214);
    let menu = wardrobe_studio::in_wardrobe();
    let exiting = !menu && crate::WARDROBE_EXIT_LOCKED.load(Ordering::Acquire);
    let report = loading || if exiting {
        EXITS.fetch_add(1, Ordering::Relaxed) < 64
    } else {
        menu && APPLIES.fetch_add(1, Ordering::Relaxed) < 160
    };
    if !report && (!menu || caller != Some(SCRIPT_APPLY_RET)) {
        return;
    }
    let Some(player) = rva::local_player_ped() else {
        return;
    };
    let Some(model) = model_key(player) else {
        return;
    };
    let Some(slot) = character(model, 0, None) else {
        return;
    };
    if ped != player && (!report || loading || model_key(ped) != Some(model)) {
        return;
    }
    let site = if loading { None } else { script_site() };
    if accessory_commit(ped == player, caller, site) && wardrobe_studio::on_accessories_tab() {
        hair_makeup::begin_accessory_commit(slot, player);
    }
    if !report {
        return;
    }
    tracing::info!(
        "vi_body [appearance]: pre-apply {slot:?} exiting={exiting} req={id:#x} player={} caller={caller:x?} site={site:x?}",
        ped == player
    );
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    id: u32,
    tag: u32,
    owner: Option<u32>,
    origin: Origin,
}

fn decode(
    base: usize,
    sp: usize,
    kind: Builder,
    parent: usize,
    site: Option<(u32, u32)>,
) -> Option<Request> {
    let cb = read::<usize>(sp + 0x120)?;
    let [ctx, invoke] = read::<[usize; 2]>(cb)?;
    let id = read::<u32>(ctx)?;
    if id as u16 == u16::MAX {
        return None;
    }
    let tag = read::<u32>(sp + 0x3c)?;
    let (origin, owner) = match (kind, parent, invoke.checked_sub(base)?) {
        (Builder::Basic, 0x0277_243b, 0x0277_2140)
            if site.is_none()
                && pc(base, sp + 0x1e0)? == 0x0277_195d
                && matches!(pc(base, sp + 0x2a0)?, 0x027c_61ab | 0x01aa_a704) =>
        {
            (Origin::Load, Some(read::<u32>(ctx.checked_add(4)?)?))
        }
        (Builder::Basic, 0x03eb_4421, 0x03eb_5010)
        | (Builder::Extended, 0x03eb_535a, 0x03eb_5d90) => {
            let (module, ip) = site?;
            (menu_origin(kind, module, ip)?, None)
        }
        _ => return None,
    };
    Some(Request {
        id,
        tag,
        owner,
        origin,
    })
}

// During teardown only the player's native wardrobe service may carry
// the guard across the transition. Do not extend shop previews into play.
fn active_origin(origin: Origin, menu: bool, closing: bool) -> Option<Origin> {
    match (origin, menu, closing) {
        (Origin::Load, false, _) => Some(Origin::Load),
        (Origin::Shop | Origin::Service | Origin::Handoff, true, _) => Some(origin),
        (Origin::Service | Origin::Handoff, false, true) => Some(Origin::Handoff),
        _ => None,
    }
}

fn prepare(base: usize, req: usize, request: &Request) -> Option<bool> {
    let Request {
        id,
        tag,
        owner,
        origin,
    } = *request;
    let player = rva::local_player_ped()?;
    let slot = character(model_key(player)?, tag, owner)?;
    let origin = active_origin(
        origin,
        wardrobe_studio::in_wardrobe(),
        crate::WARDROBE_EXIT_LOCKED.load(Ordering::Acquire),
    )?;
    if stored_outfit(base, id) {
        return None;
    }
    merge(base, id, slot, origin, 0, origin == Origin::Shop, Some(req))
}

// The shim supplies the unmodified entry RSP as an extra argument. Both
// builders save 8 registers and reserve 0xa8. From this RSP, their return
// PC is at +0xf0 and their sixth argument at +0x120. No stack writes.
unsafe extern "C" {
    fn vi_preview_combined_shim();
}
std::arch::global_asm!(
    ".p2align 4",
    ".globl vi_preview_combined_shim",
    "vi_preview_combined_shim:",
    "mov rdx, rsp",
    "jmp {inspect}",
    inspect = sym inspect,
);

extern "win64" fn inspect(req: usize, sp: usize) -> u32 {
    let original: extern "win64" fn(usize) -> u32 =
        unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let base = rva::base();
    let Some(kind) = pc(base, sp).and_then(builder) else {
        return original(req);
    };
    let Some(parent) = pc(base, sp + 0xf0) else {
        return original(req);
    };
    let loading = parent == 0x0277_243b;
    if !state::is_enabled()
        || !rva::is_valid_ptr(req)
        || (loading && wardrobe_studio::in_wardrobe())
        || (!loading
            && !wardrobe_studio::in_wardrobe()
            && !crate::WARDROBE_EXIT_LOCKED.load(Ordering::Acquire))
        || !matches!(parent, 0x0277_243b | 0x03eb_4421 | 0x03eb_535a)
    {
        return original(req);
    }
    let budget = if loading { &LOAD_LOGS } else { &MENU_LOGS };
    let report = budget.fetch_add(1, Ordering::Relaxed) < if loading { 16 } else { 128 };
    let site = if !loading { script_site() } else { None };
    let flags = if report {
        read::<[u8; 3]>(req + 0x7a)
    } else {
        None
    };
    let request = decode(base, sp, kind, parent, site);
    let changed = request.as_ref().and_then(|q| prepare(base, req, q));
    let result = original(req);
    if report {
        tracing::info!(
            "vi_body [appearance]: {kind:?} load={loading} site={site:x?} request={request:x?} flags={flags:?} merged={changed:?} accepted={}",
            result as u8 != 0
        );
    }
    result
}

pub(super) fn install(base: usize) {
    // Fail closed if the stack layouts or pre-hash instruction have changed.
    const BUILD: [u8; 19] = [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec,
        0xa8, 0, 0, 0,
    ];
    const LOAD: [u8; 17] = [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xb0, 0, 0, 0,
    ];
    const START: [u8; 11] = [
        0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0xc6, 0x41, 0x7c, 1,
    ];
    if read(base + 0x0277_3c10) != Some(BUILD)
        || read(base + 0x027a_4e60) != Some(BUILD)
        || read(base + 0x0277_2240) != Some(LOAD)
        || read(base + FINALIZE) != Some(START)
    {
        tracing::warn!("vi_body [appearance]: native layout mismatch, skipping combined builders");
        return;
    }
    let result = unsafe {
        detour::detour_or_chain(
            base + FINALIZE,
            &START[..7],
            &[],
            vi_preview_combined_shim as *const () as usize,
            &ORIGINAL,
        )
    };
    match result {
        Ok(kind) => tracing::info!("vi_body [appearance]: pre-hash hook installed ({kind})"),
        Err(e) => tracing::warn!("vi_body [appearance]: pre-hash unavailable: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_native_player_commit_can_change_earrings() {
        let site = Some((SERVICE, 0x2bb5d1));
        let caller = Some(0x03eb_92a7);
        assert!(accessory_commit(true, caller, site));
        assert!(!accessory_commit(false, caller, site));
        assert!(!accessory_commit(true, caller, Some((SHOP, 0x1e3376))));
        assert!(!accessory_commit(true, caller, Some((SERVICE, 0x2bb454))));
        assert!(!accessory_commit(true, Some(0x0277_2214), site));
    }

    #[test]
    fn decode_native_callback_and_save_frame_with_full_generation() {
        let base = 0x140000000usize;
        let mut stack = [0usize; 0x2a8 / 8];
        let ctx = [0x10057u32, LUCIA, 0];
        let mut cb = [ctx.as_ptr() as usize, base + 0x0277_2140];
        stack[0x120 / 8] = cb.as_ptr() as usize;
        stack[0x38 / 8] = (LUCIA as usize) << 32;
        stack[0x1e0 / 8] = base + 0x0277_195d;
        stack[0x2a0 / 8] = base + 0x027c_61ab;
        let check = |stack: &[usize]| {
            decode(
                base,
                stack.as_ptr() as usize,
                Builder::Basic,
                0x0277_243b,
                None,
            )
        };
        assert_eq!(
            check(&stack),
            Some(Request {
                id: ctx[0],
                tag: LUCIA,
                owner: Some(LUCIA),
                origin: Origin::Load
            })
        );
        stack[0x2a0 / 8] += 1;
        assert_eq!(check(&stack), None);
        stack[0x2a0 / 8] = base + 0x01aa_a704;
        assert!(check(&stack).is_some());
        cb[1] = base + 0x03eb_5d90;
        std::hint::black_box(&cb);
        assert_eq!(check(&stack), None);
        let ip = Some((SERVICE, 0x2bb454));
        let inspect = |s: &[usize]| {
            decode(
                base,
                s.as_ptr() as usize,
                Builder::Extended,
                0x03eb_535a,
                ip,
            )
        };
        assert_eq!(
            inspect(&stack),
            Some(Request {
                id: ctx[0],
                tag: LUCIA,
                owner: None,
                origin: Origin::Service
            })
        );
        stack[0x120 / 8] = 0;
        assert_eq!(inspect(&stack), None);
    }

    #[test]
    fn only_unfinalized_builder_destinations_or_attached_simple_requests() {
        assert!(valid_destination(12, Some(12), [1, 0, 0]));
        assert!(valid_destination(12, Some(12), [1, 1, 0]));
        assert!(!valid_destination(12, Some(14), [1, 1, 0]));
        assert!(!valid_destination(12, Some(12), [1, 0, 1]));
        assert!(!valid_destination(12, Some(12), [0, 1, 0]));
        assert!(!valid_destination(12, None, [1, 0, 0]));
        assert!(valid_destination(12, None, [1, 1, 0]));
    }

    #[test]
    fn matching_active_character_required_for_load() {
        for (key, tag, slot, other) in [
            (rva::JASON_MODEL_KEY, JASON, CharacterSlot::Jason, LUCIA),
            (rva::LUCIA_MODEL_KEY, LUCIA, CharacterSlot::Lucia, JASON),
        ] {
            assert_eq!(character(key, 0, Some(tag)), Some(slot));
            assert_eq!(character(key, tag, Some(tag)), Some(slot));
            assert_eq!(character(key, tag, Some(other)), None);
            assert_eq!(character(key, other, Some(tag)), None);
            assert_eq!(character(key, other, None), None);
            assert_eq!(character(key, 0, Some(0)), None);
        }
        assert_eq!(character(rva::MANDY_MODEL_KEY, 0, None), None);
    }

    #[test]
    fn carry_only_native_player_requests_during_exit() {
        for ip in [0x1e3215, 0x1e387f] {
            assert_eq!(
                menu_origin(Builder::Extended, SERVICE, ip),
                Some(Origin::Handoff)
            );
            assert_eq!(menu_origin(Builder::Basic, SERVICE, ip), None);
            assert_eq!(menu_origin(Builder::Extended, SHOP, ip), None);
        }
        for source in [Origin::Service, Origin::Handoff] {
            assert_eq!(active_origin(source, true, true), Some(source));
            assert_eq!(active_origin(source, false, true), Some(Origin::Handoff));
            assert_eq!(active_origin(source, false, false), None);
        }
        assert_eq!(active_origin(Origin::Shop, false, true), None);
        assert_eq!(active_origin(Origin::Load, false, true), Some(Origin::Load));
        assert_eq!(active_origin(Origin::Edit, false, true), None);
        assert_eq!(active_origin(Origin::Load, true, true), None);
    }

    #[test]
    fn distinct_from_single_submitter_and_outfit_checks() {
        assert_eq!(builder(0x0279_940f), None);
        assert_eq!(builder(0x0277_3cbc), Some(Builder::Basic));
        assert_eq!(builder(0x027a_4f4e), Some(Builder::Extended));
        assert_eq!(
            menu_origin(Builder::Basic, SHOP, 0x4c9570),
            Some(Origin::Shop)
        );
        assert_eq!(
            menu_origin(Builder::Extended, SHOP, 0x6896d5),
            Some(Origin::Shop)
        );
        for ip in [0x2bb454, 0x2c77bc] {
            assert_eq!(
                menu_origin(Builder::Extended, SERVICE, ip),
                Some(Origin::Service)
            );
            assert_eq!(menu_origin(Builder::Basic, SERVICE, ip), None);
            assert_eq!(menu_origin(Builder::Extended, SHOP, ip), None);
        }
        assert_eq!(menu_origin(Builder::Extended, SERVICE, 0x2c56f5), None);
        assert_eq!(menu_origin(Builder::Basic, SHOP, 0x4c9571), None);
    }
}
