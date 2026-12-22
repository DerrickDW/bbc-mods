use crate::rva;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

// Control IDs from the game's private dance prompts at Delights and NINE1NINE.
const CONTINUE: u16 = 0x255;
const EXIT: u16 = 0x82;
const TIP: u16 = 0xad;

#[derive(Default, Copy, Clone)]
pub(crate) struct Rows(u8);

impl Rows {
    const HAS_CONTINUE: u8 = 1;
    const HAS_EXIT: u8 = 2;
    const HAS_TIP: u8 = 4;

    fn add(&mut self, control: u16) {
        self.0 |= match control {
            CONTINUE => Self::HAS_CONTINUE,
            EXIT => Self::HAS_EXIT,
            TIP => Self::HAS_TIP,
            _ => 0,
        };
    }

    #[cfg(test)]
    pub(crate) fn from_controls(controls: &[u16]) -> Self {
        let mut rows = Self::default();
        for &control in controls {
            rows.add(control);
        }
        rows
    }

    pub(crate) fn include(&mut self, data: &[u8], count: u32) {
        for word in data.chunks_exact(4).take(count as usize) {
            self.add(u16::from_le_bytes([word[0], word[1]]));
        }
    }

    pub(crate) fn choice(self) -> Option<bool> {
        if self.0 & Self::HAS_EXIT == 0 {
            return None;
        }
        // Tipping and Continue can appear in the same batch during the transition.
        if self.0 & Self::HAS_CONTINUE != 0 {
            Some(true)
        } else if self.0 & Self::HAS_TIP != 0 {
            Some(false)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(super) struct Batch {
    rows: AtomicU8,
    continue_at: AtomicU64,
}

impl Batch {
    fn record(&self, rows: Rows, now: u64) {
        if rows.0 & Rows::HAS_CONTINUE != 0 {
            self.continue_at.store(now, Ordering::Relaxed);
        }
        self.rows.fetch_or(rows.0, Ordering::Release);
    }

    pub(super) fn take(&self, now: u64) -> (Rows, u64) {
        let rows = Rows(self.rows.swap(0, Ordering::AcqRel));
        // Exit can remain on screen after Continue disappears. Polling this
        // batch later must not move the confirmation past the hold deadline.
        let observed_at = if rows.choice() == Some(true) {
            self.continue_at.load(Ordering::Relaxed)
        } else {
            now
        };
        (rows, observed_at)
    }
}

static ACTIVE: Mutex<Weak<Batch>> = Mutex::new(Weak::new());

pub(super) fn watch() -> Arc<Batch> {
    let batch = Arc::new(Batch::default());
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(&batch);
    batch
}

const FILL_HUD: usize = 0x47E480;
const FILL_CALL: usize = 0x6FC130;
const CALL_BYTES: [u8; 5] = [0xe8, 0x4b, 0x23, 0xd8, 0xff];
const ENTRY: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];

pub(crate) fn install(base: usize) {
    if !rva::check_bytes(base + FILL_HUD, ENTRY) {
        tracing::warn!("VIP: unexpected HUD function, using prompt pool and HUD sampling");
        return;
    }
    if let Err(e) = bbc_mods::host::call_site(
        base + FILL_CALL,
        &CALL_BYTES,
        fill_hud as *const () as usize,
    ) {
        tracing::warn!("VIP: HUD row capture unavailable: {e}");
    }
}

unsafe extern "win64" fn fill_hud(prompt: usize, out: usize, mask: u32) {
    let original: unsafe extern "win64" fn(usize, usize, u32) =
        unsafe { std::mem::transmute(rva::base() + FILL_HUD) };
    unsafe { original(prompt, out, mask) };

    // Never block the UI thread or retain a pointer into the game's output.
    let Some(batch) = ACTIVE.try_lock().ok().and_then(|slot| slot.upgrade()) else {
        return;
    };
    let Some(data) = out.checked_add(0x6c).and_then(crate::prompt::read::<28>) else {
        return;
    };
    let mut rows = Rows::default();
    rows.include(
        &data[..24],
        u32::from_le_bytes(data[24..].try_into().unwrap()),
    );
    if rows.0 != 0 {
        batch.record(rows, crate::now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_poll_does_not_refresh_an_expired_continue_row() {
        let batch = Batch::default();
        batch.record(Rows::from_controls(&[CONTINUE, EXIT]), 1620);
        batch.record(Rows::from_controls(&[EXIT]), 1680);
        let (rows, observed_at) = batch.take(1700);
        assert_eq!(rows.choice(), Some(true));
        assert_eq!(observed_at, 1620);
        assert_eq!(batch.take(1800).0.choice(), None);
    }

    #[test]
    fn only_complete_pairs_identify_the_phase() {
        for controls in [&[EXIT][..], &[CONTINUE], &[TIP], &[0xfb, EXIT]] {
            assert_eq!(Rows::from_controls(controls).choice(), None);
        }
        assert_eq!(Rows::from_controls(&[EXIT, TIP]).choice(), Some(false));
        assert_eq!(
            Rows::from_controls(&[TIP, EXIT, CONTINUE]).choice(),
            Some(true)
        );
        let mut rows = Rows::default();
        rows.include(&[0x82, 0, 0, 0, 0x55, 2, 0, 0], 1);
        assert_eq!(rows.choice(), None);
        rows.include(&[0x55, 2, 0, 0], 1);
        assert_eq!(rows.choice(), Some(true));
    }

    #[test]
    #[ignore = "requires installed game executable, read-only"]
    fn hud_call_targets_verified_function() {
        let path = std::path::PathBuf::from(std::env::var_os("VISF_TEST_GAME").unwrap());
        let file = std::fs::read(path.join("game_scarlett_master.exe")).unwrap();
        let word = |at| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let pe = word(0x3c);
        let text = pe + 24 + (word(pe + 20) & 0xffff);
        let offset = |rva: usize| rva - word(text + 12) + word(text + 20);
        let call = offset(FILL_CALL);
        let entry = offset(FILL_HUD);
        assert_eq!(&file[call..call + 5], &CALL_BYTES);
        assert_eq!(&file[entry..entry + ENTRY.len()], ENTRY);
        let delta = i32::from_le_bytes(CALL_BYTES[1..].try_into().unwrap());
        assert_eq!(
            (FILL_CALL + 5).wrapping_add_signed(delta as isize),
            FILL_HUD
        );
    }
}
