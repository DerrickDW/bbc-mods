//! Read-only bridge. Project eligible pins onto the native preview request.
//! The ordinary post-apply check still owns all confirmations and persistence.
use super::*;

fn eligible(tab: NativeTab) -> bool {
    matches!(
        tab,
        NativeTab::Tops | NativeTab::Bottoms | NativeTab::Footwear | NativeTab::Accessories
    )
}

/// # Safety
/// The caller provides separate, valid arrays of count and capacity triples.
/// Input triples are item, variant, slot. Output triples are item, variant, add.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_wardrobe_preview_v1(
    input: *const [u32; 3],
    count: usize,
    output: *mut [u32; 3],
    capacity: usize,
) -> usize {
    if count == 0
        || count >= 256
        || input.is_null()
        || output.is_null()
        || capacity == 0
        || BASE.load(Ordering::Acquire) == 0
        || !player_ped().is_some_and(on_lucias_model)
    {
        return 0;
    }
    let (pins, tab) = {
        let Ok(st) = STATE.try_lock() else { return 0 };
        if !st.in_wardrobe
            || st.on_mv_tab
            || st.wardrobe_exit_ms != 0
            || !eligible(st.cur_native_tab)
            || st.pending.is_some()
            || st.pins.is_empty()
            || st.outfit_select_ms.is_some()
        {
            return 0;
        }
        (st.pins.clone(), st.cur_native_tab)
    };
    let cur: Vec<_> = unsafe { std::slice::from_raw_parts(input, count) }
        .iter()
        .map(|&[item, variant, slot]| WornPiece {
            item,
            variant,
            slot,
        })
        .collect();
    let steps = plan_pin_steps(&cur, &pins, tab, item_def_exists);
    if steps.len() > capacity {
        return 0;
    }
    for (i, s) in steps.iter().enumerate() {
        unsafe { output.add(i).write([s.item, s.variant, s.add as u32]) };
    }
    steps.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_top_and_yields_the_selected_bottoms() {
        let pins = parse_pins_ini(
            "[lucia]\npin = bra|0|662d9bf7:44e21c90:a997270c\npin = undies|0|191c995c:44e21c90:768bc00a\n",
            "lucia",
        );
        assert_eq!(pins.len(), 2);
        let current = [
            WornPiece {
                slot: 0x70d4be6a,
                item: 0x7ed8f429,
                variant: 0x9ed83011,
            },
            WornPiece {
                slot: 0x917311a8,
                item: 0xda92f3d7,
                variant: 0x0ca9532a,
            },
        ];
        let steps = plan_pin_steps(&current, &pins, NativeTab::Bottoms, |_| true);
        assert!(steps.iter().any(|s| s.add && s.item == 0x662d9bf7));
        assert!(
            !steps
                .iter()
                .any(|s| s.item == 0x191c995c || s.item == 0xda92f3d7)
        );
        assert!(plan_pin_steps(&current, &pins, NativeTab::Bottoms, |_| false).is_empty());
        let steps = plan_pin_steps(&current, &pins, NativeTab::Tops, |_| true);
        assert!(!steps.iter().any(|s| s.item == 0x662d9bf7));
        assert!(steps.iter().any(|s| s.add && s.item == 0x191c995c));
    }

    #[test]
    fn never_pin_over_an_outfit_or_an_unidentified_row() {
        for tab in [NativeTab::Unknown, NativeTab::OnePieces, NativeTab::Outfits] {
            assert!(!eligible(tab));
        }
    }
}
