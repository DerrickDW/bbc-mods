//! Isolated test build. Observe the native prompt AFTER the script chooses
//! enabled/disabled. No modifications to arguments, return values or objects.
use super::*;

const WEAR: u32 = 0xf4ca_9d83;
const FIELD: u32 = 0x6cfcb6;
const FRAME: usize = 0x38;
static NOTIFY: AtomicUsize = AtomicUsize::new(0);
static SAMPLES: AtomicU32 = AtomicU32::new(0);
static LAST: Mutex<Option<(NativeTab, Sample, Menu)>> = Mutex::new(None);
static EXTRA: AtomicU32 = AtomicU32::new(0);

// scrVM 143de2390 / 143de7411. The two stack arrays hold 8-byte slots.
// Managed field offsets in the script start after the object header.
fn object(reference: usize) -> Option<usize> {
    read::<usize>(reference)?
        .checked_add(8)
        .filter(|&v| v >= 0x10008)
}

fn receiver(frame: usize) -> Option<usize> {
    object(read::<usize>(frame.checked_add(0x10)?)?)
}

fn parent(frame: usize) -> Option<(usize, u32)> {
    let outer = frame.checked_sub(FRAME)?;
    let (module, ip) = site(outer)?;
    (module == SHOP).then_some((outer, ip))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    item: u32,
    forced: u8,
    item_check: u8,
    alternate: u8,
    invalid_request: Option<u8>,
}

fn row(frame: usize, ip: u32) -> Option<Row> {
    // Only the builders which pass self.field_0 to 07fd7b and which
    // have already returned from that call at the indicated instruction.
    if !matches!(
        ip,
        0x8b4db7 | 0x972717 | 0x9789b5 | 0x70f4c5 | 0x8b444a | 0x68128e | 0x8660e8
    ) {
        return None;
    }
    let ctx = object(receiver(frame)?)?;
    let invalid_request = if ip == 0x68128e {
        // 680ee1 (wardrobe slot 5) -> 680fca..d1 -> local 12.
        let locals = read::<usize>(frame.checked_add(0x18)?)?;
        read::<u8>(locals.checked_add(12 * 8)?)
    } else if matches!(ip, 0x8b4db7 | 0x8660e8) {
        let locals = read::<usize>(frame.checked_add(0x18)?)?;
        read::<u8>(object(locals)?.checked_add(if ip == 0x8b4db7 { 0x14 } else { 0x10 })?)
    } else {
        None
    };
    Some(Row {
        item: read(ctx.checked_add(0x58)?)?,
        forced: read(ctx.checked_add(0x18)?)?,
        item_check: read(ctx.checked_add(0x90)?)?,
        alternate: read(ctx.checked_add(0x91)?)?,
        invalid_request,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    enabled: u8,
    state: u32,
    mask: Option<u32>,
    caller: u32,
    row: Option<Row>,
}

fn sample(frame: usize) -> Option<Sample> {
    if site(frame) != Some((SHOP, FIELD)) {
        return None;
    }
    // 6cfc49..6cfc99 loads the prompt (local 0), whose +10 byte
    // was just passed to 29b5ab. Check its label independently.
    let locals = read::<usize>(frame.checked_add(0x18)?)?;
    let prompt = object(locals)?;
    if read::<u32>(prompt)? != WEAR {
        return None;
    }
    let enabled = read::<u8>(prompt.checked_add(0x10)?)?;
    let args = read::<usize>(frame.checked_add(0x10)?)?;
    let state = read::<u32>(args.checked_add(8)?)?;
    let (mut caller, mut ip) = parent(frame)?;
    let mut mask = None;
    if ip == 0x8977a7 {
        mask = receiver(caller).and_then(read::<u32>);
        (caller, ip) = parent(caller)?;
        if ip == 0x897d17 {
            (caller, ip) = parent(caller)?;
        }
    }
    Some(Sample {
        enabled,
        state,
        mask,
        caller: ip,
        row: row(caller, ip),
    })
}

fn native_tab() -> Option<NativeTab> {
    let st = STATE.try_lock().ok()?;
    (st.in_wardrobe && !st.on_mv_tab && st.wardrobe_exit_ms == 0).then_some(st.cur_native_tab)
}

// 29b5ab writes the requested bit to +08. The actual UI byte at +a9
// also depends on +00, +34 and +10. It can change again at 29d840
// or 980194, without a second item lookup. Read from the notified field
// itself so this does not depend on guessing a script object's class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Menu {
    busy: u8,
    mode: u32,
    requested: u32,
    veto: u32,
    visible: u8,
    enabled: u8,
}

fn menu(label: usize) -> Option<Menu> {
    let base = label.checked_sub(0xac)?;
    let words = read::<[u32; 14]>(base)?;
    let [visible, enabled] = read::<[u8; 2]>(base.checked_add(0xa8)?)?;
    Some(Menu {
        busy: words[0] as u8,
        mode: words[0x34 / 4],
        requested: words[2] & 8,
        veto: words[4] & 8,
        visible,
        enabled,
    })
}

// Actual label notification in the captured run. The swatch has its
// own +20 label and +24 enabled field, separate from the global prompt.
static LAST_SWATCH: Mutex<Option<(NativeTab, Sample, u8)>> = Mutex::new(None);
static SWATCHES: AtomicU32 = AtomicU32::new(0);
fn swatch(frame: usize, label: usize, tab: NativeTab) -> Option<()> {
    if SWATCHES.load(Ordering::Relaxed) >= 320 {
        return None;
    }
    let [enabled, visible] = read::<[u8; 2]>(label.checked_add(4)?)?;
    let (renderer, return_ip) = parent(frame)?;
    if return_ip != 0x62e1dc {
        return None;
    }
    let locals = read::<usize>(renderer.checked_add(0x18)?)?;
    let state = read::<u32>(locals.checked_add(8)?)?;
    let mask = receiver(renderer).and_then(read::<u32>);
    let (mut builder, mut ip) = parent(renderer)?;
    if ip == 0x62e92c {
        (builder, ip) = parent(builder)?;
    }
    let data = Sample {
        enabled,
        state,
        mask,
        caller: ip,
        row: row(builder, ip),
    };
    {
        let mut last = LAST_SWATCH.try_lock().ok()?;
        if *last == Some((tab, data, visible)) {
            return None;
        }
        *last = Some((tab, data, visible));
    }
    SWATCHES.fetch_add(1, Ordering::Relaxed);
    wlog(format!("Wear swatch {tab:?} visible={visible} {data:x?}"));
    Some(())
}

fn observe(ctx: usize) -> Option<()> {
    if SAMPLES.load(Ordering::Relaxed) >= 240 {
        return None;
    }
    let tab = native_tab()?;
    let c = read::<Call>(ctx)?;
    if c.argc != 1 || c.results != 0 {
        return None;
    }
    let field = read::<usize>(c.args)?;
    // Labels are word aligned, while the +a9 byte is three bytes earlier.
    let label = match field & 3 {
        0 => field,
        1 => field.checked_add(3)?,
        _ => return None,
    };
    if read::<u32>(label)? != WEAR {
        return None;
    }
    let frame = script_frame()?;
    let (SHOP, ip) = site(frame)? else {
        return None;
    };
    if ip == 0x2a37ba && label == field {
        if swatch(frame, label, tab).is_none() && EXTRA.fetch_add(1, Ordering::Relaxed) < 24 {
            wlog(format!(
                "Wear swatch {tab:?} caller={:x?} enabled={:?}",
                parent(frame).map(|p| p.1),
                read::<u8>(field.checked_add(4)?)
            ));
        }
        return Some(());
    }
    if ip != FIELD || label != field {
        if EXTRA.load(Ordering::Relaxed) >= 64 {
            return None;
        }
        if matches!(ip, 0x29b655 | 0x29d840 | 0x980194) && label != field {
            let ui = menu(label)?;
            let caller = parent(frame).map(|(_, addr)| addr);
            EXTRA.fetch_add(1, Ordering::Relaxed);
            wlog(format!(
                "Wear {tab:?} update={ip:x} caller={caller:x?} {ui:x?}"
            ));
        } else if label == field && EXTRA.fetch_add(1, Ordering::Relaxed) < 12 {
            wlog(format!("Wear {tab:?} alternate notification ip={ip:x}"));
        }
        return None;
    }
    let ui = menu(label)?;
    let Some(data) = sample(frame) else {
        if EXTRA.fetch_add(1, Ordering::Relaxed) < 64 {
            wlog(format!("Wear {tab:?} prompt unavailable {ui:x?}"));
        }
        return None;
    };
    {
        let mut last = LAST.try_lock().ok()?;
        if *last == Some((tab, data, ui)) {
            return None;
        }
        *last = Some((tab, data, ui));
    }
    SAMPLES.fetch_add(1, Ordering::Relaxed);
    wlog(format!("Wear {tab:?} {data:x?} {ui:x?}"));
    Some(())
}

unsafe extern "win64" fn hook_field(ctx: usize) {
    let orig: Native = unsafe { std::mem::transmute(NOTIFY.load(Ordering::Acquire)) };
    orig(ctx);
    let _ = observe(ctx);
}

pub(super) fn install(base: usize) {
    // 1444cc9a0..a5 push rsi / push rdi / sub rsp,28h.
    const ENTRY: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
    match bbc_mods::host::detour(
        base + 0x044c_c9a0,
        ENTRY,
        hook_field as *const () as usize,
        &NOTIFY,
    ) {
        Ok(()) => wlog("Wear observation installed".into()),
        Err(e) => wlog(format!("Wear observation unavailable: {e}")),
    }
}

static ROW_SAMPLES: AtomicU32 = AtomicU32::new(0);
static LAST_ROW: Mutex<Option<(NativeTab, u32, u32, u32, Row)>> = Mutex::new(None);

// The item-slot query is earlier than prompt generation. It also covers
// the 70f4c5 builder, which does not use the same final notification.
pub(super) fn item(tab: NativeTab, c: Call, frame: usize, ip: u32) -> Option<()> {
    if ROW_SAMPLES.load(Ordering::Relaxed) >= 160 {
        return None;
    }
    let item = read::<u32>(c.args)?;
    let slot = read::<u32>(c.result)?;
    let data = row(frame, ip)?;
    let key = (tab, ip, item, slot, data);
    {
        let mut last = LAST_ROW.try_lock().ok()?;
        if *last == Some(key) {
            return None;
        }
        *last = Some(key);
    }
    ROW_SAMPLES.fetch_add(1, Ordering::Relaxed);
    wlog(format!(
        "clothing {tab:?} ip={ip:x} item={item:x} slot={slot:x} {data:x?}"
    ));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(check: u8, invalid: u8, enabled: u8, mask: u32, caller: usize) -> Option<Sample> {
        let mut shop = [0usize; 32];
        shop[2] = SHOP as usize;
        shop[0xe8 / 8] = 0x200000;
        let mut frames = [[0usize; 7]; 4];
        for (f, ip) in frames
            .iter_mut()
            .zip([caller, 0x897d17, 0x8977a7, FIELD as usize])
        {
            f[0] = shop[0xe8 / 8] + ip;
            f[1] = shop.as_ptr() as usize;
        }
        let mut context = [0usize; 24];
        context[1 + 0x58 / 8] = 0x12345678;
        context[1 + 0x90 / 8] = check as usize;
        let builder = [0usize, context.as_ptr() as usize];
        let builder_args = [builder.as_ptr() as usize];
        let result = [0usize, 0, 0, (invalid as usize) << 32];
        let builder_locals = [result.as_ptr() as usize];
        frames[0][2] = builder_args.as_ptr() as usize;
        frames[0][3] = builder_locals.as_ptr() as usize;
        let state = [0usize, mask as usize];
        let state_args = [state.as_ptr() as usize];
        frames[2][2] = state_args.as_ptr() as usize;
        let prompt = [0usize, WEAR as usize, 0, enabled as usize];
        let prompt_locals = [prompt.as_ptr() as usize];
        let prompt_args = [
            0usize,
            if mask == 0 {
                1 << 23
            } else {
                (mask & mask.wrapping_neg()) as usize
            },
        ];
        frames[3][2] = prompt_args.as_ptr() as usize;
        frames[3][3] = prompt_locals.as_ptr() as usize;
        let data = sample(frames[3].as_ptr() as usize);
        std::hint::black_box((
            &shop,
            &frames,
            &context,
            &builder,
            &builder_args,
            &result,
            &builder_locals,
            &state,
            &state_args,
            &prompt,
            &prompt_locals,
            &prompt_args,
        ));
        data
    }

    #[test]
    fn traces_item_gate_and_request_error_separately() {
        for (check, invalid, enabled, mask) in [(1, 0, 0, 0x80001), (0, 1, 0, 1), (0, 0, 1, 0)] {
            let s = fixture(check, invalid, enabled, mask, 0x8b4db7).unwrap();
            let r = s.row.unwrap();
            assert_eq!(
                (s.enabled, s.mask, r.item),
                (enabled, Some(mask), 0x12345678)
            );
            assert_eq!((r.item_check, r.invalid_request), (check, Some(invalid)));
        }
    }

    #[test]
    fn request_can_be_enabled_but_final_menu_disabled() {
        let mut fields = [0u32; 44];
        fields[2] = 8;
        fields[4] = 8;
        fields[0x34 / 4] = 3;
        fields[0xa8 / 4] = 1;
        fields[0xac / 4] = WEAR;
        let data = menu(fields.as_ptr() as usize + 0xac).unwrap();
        std::hint::black_box(&fields);
        assert_eq!(
            data,
            Menu {
                busy: 0,
                mode: 3,
                requested: 8,
                veto: 8,
                visible: 1,
                enabled: 0
            }
        );
        assert!(menu(0).is_none());
    }

    #[test]
    fn unknown_builders_never_use_clothing_layout() {
        assert!(fixture(1, 0, 0, 1, 0x1234).unwrap().row.is_none());
        assert!(sample(0).is_none());
    }
}
