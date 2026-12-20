//! Only the disposable, per-item wardrobe request may be retried.
//! A saved request or the live ped is never used as a retry target.
use super::*;
use std::cell::Cell;

static ALLOC: AtomicUsize = AtomicUsize::new(0);
static BASIC: AtomicUsize = AtomicUsize::new(0);
static EXTRA: AtomicUsize = AtomicUsize::new(0);
static REPORTS: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static SCRATCH: Cell<Option<(usize,u32)>> = const { Cell::new(None) };
}

fn tab_pins() -> Option<Vec<Pin>> {
    let st = STATE.try_lock().ok()?;
    (st.in_wardrobe
        && !st.on_mv_tab
        && st.wardrobe_exit_ms == 0
        && !st.pins.is_empty()
        && matches!(
            st.cur_native_tab,
            NativeTab::Tops
                | NativeTab::Bottoms
                | NativeTab::Footwear
                | NativeTab::Accessories
                | NativeTab::OnePieces
        ))
    .then(|| st.pins.clone())
}

fn fresh(ctx: usize) -> Option<(usize, u32)> {
    let call = check_context(ctx, 0)?;
    let frame = script_frame()?;
    if !matches!(site(frame), Some((SHOP, 0x75f26a | 0x75f4ed))) {
        return None;
    }
    let owner = frame.checked_sub(0x38)?;
    if site(owner) != Some((SHOP, 0x75fbbc)) {
        return None;
    }
    let id = read::<u32>(call.result)?;
    (id as u16 != 0xffff).then_some((owner, id))
}

unsafe extern "win64" fn allocated(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(ALLOC.load(Ordering::Acquire)) };
    orig(ctx);
    SCRATCH.set(fresh(ctx));
}

// 141143140 returns the vector header. 143eb2840 reads its count and
// 8-byte item/variant pairs. Fail closed on an incomplete snapshot.
fn pairs(base: usize, id: u32) -> Option<Vec<(u32, u32)>> {
    let lookup: extern "win64" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + 0x0114_3140) };
    let hdr = lookup(id);
    if hdr < 0x10000 {
        return None;
    }
    let n = read::<u32>(hdr.checked_add(4)?)? as usize;
    let ptr = read::<usize>(hdr.checked_add(8)?)?;
    if n == 0 || n > 256 || ptr < 0x10000 {
        return None;
    }
    (0..n)
        .map(|i| {
            let [item, var] = read::<[u32; 2]>(ptr.checked_add(i * 8)?)?;
            Some((item, var))
        })
        .collect()
}

fn exclusions(parts: &[(u32, u32)], pins: &[Pin], target: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for &(item, var) in parts {
        if item == 0 || item == target || !is_mv_item(item) {
            continue;
        }
        // The native removal is per item, so avoid ambiguous duplicate hashes.
        if parts.iter().filter(|p| p.0 == item).count() != 1 {
            continue;
        }
        if pins
            .iter()
            .any(|p| p.pieces.iter().any(|&(h, v, _)| h == item && v == var))
        {
            out.push(item);
        }
    }
    if out.len() == parts.len() {
        out.clear();
    }
    out
}

fn report(msg: impl FnOnce() -> String) {
    if REPORTS.fetch_add(1, Ordering::Relaxed) < 96 {
        wlog(msg());
    }
}

fn verified_scratch(fresh: Option<(usize, u32)>, owner: usize, id: u32) -> bool {
    fresh == Some((owner, id))
        && id as u16 != 0xffff
        && owner
            .checked_add(0x18)
            .and_then(read::<usize>)
            .and_then(read::<u32>)
            == Some(id)
}

fn validate(ctx: usize, argc: i32, orig: Native) -> Option<()> {
    let c = check_context(ctx, argc)?;
    let frame = script_frame()?;
    let (SHOP, ip @ (0x75fb44 | 0x75fb82)) = site(frame)? else {
        return None;
    };
    let owner = frame.checked_sub(0x38)?;
    if site(owner) != Some((SHOP, 0x75fec0)) {
        return None;
    }
    let fresh = SCRATCH.take();
    let [request, item] = read::<[u64; 2]>(c.args)?;
    let id = request as u32;
    let target = item as u32;
    let outer = site(owner.checked_sub(0x38)?)?;
    if !matches!(outer, (SHOP, 0x80cbdf | 0x80ce91)) {
        return None;
    }
    let ok = read::<u32>(c.result)?;
    if ok != 0 || target == 0 {
        return None;
    }
    let pins = tab_pins()?;
    if !playing_lucia() {
        return None;
    }
    // All three must agree: the script's ALLOC, its local 0 which will
    // be released at 75fec8 on failure, and the native's first argument.
    if !verified_scratch(fresh, owner, id) {
        report(|| format!("Wear rejected item={target:x} req={id:x}, not a verified temporary"));
        return None;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    let lock: extern "win64" fn(usize) = unsafe { std::mem::transmute(base + RVA_LOCK) };
    let unlock: extern "win64" fn(usize) = unsafe { std::mem::transmute(base + RVA_UNLOCK) };
    // The script calls use the same recursive native lock. No STATE guard
    // is held during a native call. Release before logging.
    lock(base + RVA_NATIVES_LOCK);
    let result = (|| {
        let parts = pairs(base, id)?;
        let remove = exclusions(&parts, &pins, target);
        if remove.is_empty() {
            return Some((parts.len(), remove, 0));
        }
        // 143e99f20 removes the specified hash from this scratch request.
        let take: extern "win64" fn(u32, u32) -> u8 =
            unsafe { std::mem::transmute(base + 0x03e9_9f20) };
        for &h in &remove {
            if take(id, h) == 0 {
                return None;
            }
        }
        let expected: Vec<_> = parts
            .iter()
            .copied()
            .filter(|p| !remove.contains(&p.0))
            .collect();
        if pairs(base, id)? != expected {
            return None;
        }
        // Same args, including the original target and variant, and same
        // native. The game alone writes the result and frees failed requests.
        orig(ctx);
        Some((parts.len(), remove, read::<u32>(c.result)?))
    })();
    unlock(base + RVA_NATIVES_LOCK);
    report(|| {
        format!(
            "Wear validation ip={ip:x} item={target:x} req={id:x} initial=0 (count, pins, retry)={result:x?}"
        )
    });
    Some(())
}

unsafe extern "win64" fn basic(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(BASIC.load(Ordering::Acquire)) };
    orig(ctx);
    let _ = validate(ctx, 5, orig);
}

unsafe extern "win64" fn extra(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(EXTRA.load(Ordering::Acquire)) };
    orig(ctx);
    let _ = validate(ctx, 7, orig);
}

pub(super) fn install(base: usize) {
    for (rva, entry, hook, orig) in [
        (
            0x03e8_f4a0,
            &[0x56u8, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30][..],
            allocated as *const (),
            &ALLOC,
        ),
        (
            0x03e8_4630,
            &[0x56, 0x57, 0x48, 0x83, 0xec, 0x38][..],
            basic as *const (),
            &BASIC,
        ),
        (
            0x03e8_45b0,
            &[0x56, 0x57, 0x48, 0x83, 0xec, 0x48][..],
            extra as *const (),
            &EXTRA,
        ),
    ] {
        if let Err(e) = bbc_mods::host::detour(base + rva, entry, hook as usize, orig) {
            wlog(format!("Wear validation hook unavailable {rva:x}: {e}"));
            return;
        }
    }
    wlog("Wear temporary request validation installed".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_requires_the_same_frame_and_temporary_request() {
        let locals = [0x10025usize];
        let frame = [0usize, 0, 0, locals.as_ptr() as usize, 0, 0, 0];
        let owner = frame.as_ptr() as usize;
        assert!(verified_scratch(Some((owner, 0x10025)), owner, 0x10025));
        assert!(!verified_scratch(None, owner, 0x10025));
        assert!(!verified_scratch(
            Some((owner + 0x38, 0x10025)),
            owner,
            0x10025
        ));
        assert!(!verified_scratch(Some((owner, 0x10025)), owner, 0x20025));
        assert!(!verified_scratch(Some((owner, 0x20025)), owner, 0x20025));
        std::hint::black_box((&frame, &locals));
    }

    #[test]
    fn only_exact_overlay_pairs_on_a_nonempty_native_base_are_eligible() {
        let pins = parse_pins_ini("[lucia]\npin = bra|0|662d9bf7:44e21c90:a997270c\n", "lucia");
        let top = (0x662d_9bf7, BASE_VARIANT);
        let native = (0xdaf6_ac13, BASE_VARIANT);
        let other = (0x191c_995c, BASE_VARIANT);
        assert_eq!(exclusions(&[native, top, other], &pins, 77), vec![top.0]);
        assert!(exclusions(&[native, top], &pins, top.0).is_empty());
        assert!(exclusions(&[native, (top.0, 1)], &pins, 77).is_empty());
        assert!(exclusions(&[native, top, top], &pins, 77).is_empty());
        assert!(exclusions(&[top], &pins, 77).is_empty());
        assert!(exclusions(&[native, other], &pins, 77).is_empty());
    }
}
