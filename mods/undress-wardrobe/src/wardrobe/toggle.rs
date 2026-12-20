//! Native Mandy and Vicki rows are used for both wearing and taking off.
//! Look only at the committed snapshot. Hover changes the preview and can
//! temporarily put a highlighted item on the gameplay character too.
use super::*;
use std::ffi::CString;
use std::sync::OnceLock;

fn member(entry: &Entry, item: u32, slot: u32) -> bool {
    entry.pieces.contains(&(item, slot))
}

pub(super) fn worn_entry(current: &[WornPiece], entry: &Entry) -> bool {
    !entry.pieces.is_empty()
        && entry
            .pieces
            .iter()
            .all(|&(item, slot)| current.iter().any(|p| (p.item, p.slot) == (item, slot)))
}

pub(super) fn without(current: &[WornPiece], entry: &Entry) -> Vec<WornPiece> {
    current
        .iter()
        .copied()
        .filter(|p| !member(entry, p.item, p.slot))
        .collect()
}

pub(super) fn release(pins: &mut Vec<Pin>, entry: &Entry) {
    pins.retain_mut(|pin| {
        let before = pin.pieces.len();
        pin.pieces
            .retain(|&(item, _, slot)| !member(entry, item, slot));
        if before == 0 {
            // Full sets can carry empty accessory pins that suppress a base
            // accessory. Removing just a top must preserve those markers.
            return entry.strip_slots != FULL_OUTFIT_STRIP
                && !pin
                    .strip_slots
                    .iter()
                    .any(|s| entry.strip_slots.contains(s));
        }
        if entry.topless && pin.topless {
            pin.topless = false;
        }
        !pin.pieces.is_empty()
    });
}

// A controller press can arrive through two event channels. Swallow the
// second event, and keep a double click on Remove from putting it back on.
pub(super) fn duplicate(last: Option<(usize, u64, bool)>, idx: usize, now: u64) -> bool {
    last.is_some_and(|(prior, at, removed)| {
        idx == prior && now.saturating_sub(at) < if removed { 400 } else { 100 }
    })
}

pub(super) fn labels(current: &[WornPiece]) {
    static REMOVE: OnceLock<Vec<CString>> = OnceLock::new();
    let names = REMOVE.get_or_init(|| {
        MV_CATALOG
            .iter()
            .map(|entry| {
                CString::new(format!("Remove {}", entry.label.to_string_lossy()))
                    .expect("catalog labels are C strings")
            })
            .collect()
    });
    for (i, entry) in MV_CATALOG.iter().enumerate() {
        let name = if worn_entry(current, entry) {
            names[i].as_c_str()
        } else {
            entry.label
        };
        bbc_mods::pause_entries::set_label(TXT_ITEM_BASE + i as u32, Some(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(entry: &Entry) -> Pin {
        Pin {
            pieces: entry
                .pieces
                .iter()
                .map(|&(item, slot)| (item, BASE_VARIANT, slot))
                .collect(),
            strip_slots: entry.strip_slots,
            baseline_native: vec![],
            topless: entry.topless,
        }
    }

    #[test]
    fn every_custom_row_can_be_equipped_removed_and_equipped_again() {
        let unrelated = WornPiece {
            item: 0x1234,
            variant: 42,
            slot: 0x5678,
        };
        for entry in MV_CATALOG {
            assert!(
                entry
                    .pieces
                    .iter()
                    .all(|&(_, sl)| FULL_OUTFIT_STRIP.contains(&sl)),
                "{:?}",
                entry.label
            );
            let start = [unrelated];
            let equipped = predicted_worn(&start, entry);
            assert!(!worn_entry(&start, entry));
            assert!(worn_entry(&equipped, entry));
            let removed = without(&equipped, entry);
            assert!(!worn_entry(&removed, entry));
            assert_eq!(removed.len(), 1);
            assert_eq!((removed[0].item, removed[0].variant), (0x1234, 42));
            assert!(worn_entry(&predicted_worn(&removed, entry), entry));
            let mut pins = vec![pin(entry)];
            release(&mut pins, entry);
            assert!(pins.is_empty());
        }
    }

    #[test]
    fn removing_top_from_a_mix_keeps_pants_shoes_and_necklace() {
        let (set, top, bottom) = (&MV_CATALOG[0], &MV_CATALOG[1], &MV_CATALOG[2]);
        let mut mix = without(&predicted_worn(&[], set), bottom);
        mix.push(WornPiece {
            item: 111,
            variant: 9,
            slot: SLOT_BASEBOTTOMS,
        });
        assert!(worn_entry(&mix, top));
        assert!(!worn_entry(&mix, set));
        let remaining = without(&mix, top);
        assert_eq!(remaining.len(), 3);
        assert!(remaining.iter().any(|p| p.item == 111 && p.variant == 9));
        assert!(remaining.iter().any(|p| p.slot == SLOT_SHOES));
        assert!(remaining.iter().any(|p| p.slot == SLOT_NECKLACES));
        assert!(!worn_entry(&remaining, top));
    }

    #[test]
    fn partial_unpin_does_not_change_a_saved_outfit() {
        let (set, top, bottom) = (&MV_CATALOG[0], &MV_CATALOG[1], &MV_CATALOG[2]);
        let saved = vec![pin(set)];
        let mut active = saved.clone();
        release(&mut active, top);
        assert_eq!(active[0].pieces.len(), 3);
        assert_eq!(saved[0].pieces.len(), 4);
        let mut split = vec![pin(top), pin(bottom)];
        release(&mut split, top);
        assert_eq!(split.len(), 1);
        assert_eq!(split[0].pieces, pin(bottom).pieces);
    }

    #[test]
    fn removing_a_single_garment_preserves_unrelated_empty_accessory_pin() {
        let empty = Pin {
            pieces: Vec::new(),
            strip_slots: &[SLOT_WATCHES],
            baseline_native: vec![7],
            topless: false,
        };
        let mut active = vec![pin(&MV_CATALOG[1]), empty];
        release(&mut active, &MV_CATALOG[1]);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].baseline_native, vec![7]);
        release(&mut active, &MV_CATALOG[0]);
        assert!(active.is_empty());
    }

    #[test]
    fn two_distinct_selects_and_duplicate_events_are_different() {
        assert!(!duplicate(None, 0, 189433));
        assert!(duplicate(Some((0, 189433, false)), 0, 189436));
        assert!(!duplicate(Some((0, 189433, false)), 0, 190149));
        assert!(duplicate(Some((0, 190149, true)), 0, 190335));
        assert!(!duplicate(Some((0, 190149, true)), 1, 190150));
        assert!(!duplicate(Some((0, 190149, true)), 0, 191266));
    }
}
