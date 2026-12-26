//! GTA VI Hair & Face Swap (`hair_face_swap.dll`, standalone universal BBC Mods C-ABI SDK plugin).
//!
//! Lightweight runtime hair & face swapping for VODKA / LARP (build `1.0.2.1`) combining:
//! - `NotHGM/save-garage`'s complete NPC catalog (`1,284` unique NPC models merged with `bbc-mods`
//!   curated cast → `1,342` models) + named story/barber hairstyles, hair colors, and Jason beards.
//! - `fxceless/bbc-mods`'s non-blocking async look streaming (`RVA_REQUEST_LOOK_ASYNC`) and atomic
//!   clothing composer (`put_pieces_atomic`) — zero save-file modification.
//! - Dual native UI:
//!   1. **Pause Menu → Mod Settings → Hair & Face Swap** (live swaps from anywhere on the map).
//!   2. **Safehouse Wardrobe → Hair & Face** tab (live 3D rotating camera preview).
//!
//! Licensed under GNU GPL v3 or later (compatible with both upstream GPLv3 repositories).

mod clothing;
mod detour;
mod generated;
mod pause_menu;
mod persist;
mod rva;
mod sdk;
mod swap_engine;
mod wardrobe_tab;

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

#[cfg(windows)]
use rva::base;
use rva::{
    BASE, ENTRY_EVERY_FRAME_STREAM, ENTRY_UNLOCK, RIP_REL_EVERY_FRAME_STREAM,
    RVA_EVERY_FRAME_STREAM, RVA_NATIVES_LOCK, RVA_UNLOCK, TLS_INDEX, init_log, log, now_ms,
    player_ped,
};

static ORIG_UNLOCK: AtomicUsize = AtomicUsize::new(0);
static ORIG_EVERY_FRAME_STREAM: AtomicUsize = AtomicUsize::new(0);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static IN_TICK: Cell<bool> = const { Cell::new(false) };
}

fn tick_script_thread_locked() {
    let now = now_ms();
    if now.saturating_sub(LAST_TICK_MS.load(Ordering::Relaxed)) < 150 {
        return;
    }
    LAST_TICK_MS.store(now, Ordering::Relaxed);

    wardrobe_tab::flush_live_redraw_locked();
    if let Some(ped) = player_ped() {
        pause_menu::sync_edit_protag_to_player();
        swap_engine::tick_script_thread_locked(ped);
    }
}

#[cfg(windows)]
unsafe extern "win64" fn hook_unlock(lock_ptr: usize) {
    let b = base();
    if b != 0 && lock_ptr == b + RVA_NATIVES_LOCK && !IN_TICK.with(|c| c.get()) {
        IN_TICK.with(|c| c.set(true));
        tick_script_thread_locked();
        IN_TICK.with(|c| c.set(false));
    }

    let orig = ORIG_UNLOCK.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(lock_ptr) };
    }
}

#[cfg(windows)]
unsafe extern "win64" fn hook_every_frame_stream(a1: usize) {
    let orig = ORIG_EVERY_FRAME_STREAM.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(a1) };
    }
    swap_engine::on_every_frame_stream();
}

#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base_addr: usize, tls_index: u32) {
    BASE.store(base_addr, Ordering::Release);
    TLS_INDEX.store(tls_index, Ordering::Release);
    init_log();
    log(&format!(
        "initializing hair_face_swap v{} (base={base_addr:#x}, tls_index={tls_index})",
        env!("CARGO_PKG_VERSION")
    ));

    swap_engine::init_from_disk();

    if sdk::init() {
        pause_menu::register_mod_settings();
        log("registered Pause Menu > Mod Settings > Hair & Face Swap");
    } else {
        log("bbc_mods.dll SDK unavailable; running without Pause Menu settings");
    }

    #[cfg(windows)]
    {
        if base_addr != 0 {
            match unsafe {
                detour::detour_or_chain(
                    base_addr + RVA_EVERY_FRAME_STREAM,
                    ENTRY_EVERY_FRAME_STREAM,
                    RIP_REL_EVERY_FRAME_STREAM,
                    hook_every_frame_stream as *const () as usize,
                    &ORIG_EVERY_FRAME_STREAM,
                )
            } {
                Ok(mode) => log(&format!("RVA_EVERY_FRAME_STREAM hook placed ({mode})")),
                Err(e) => log(&format!("RVA_EVERY_FRAME_STREAM hook skipped: {e}")),
            }

            match unsafe {
                detour::detour_or_chain(
                    base_addr + RVA_UNLOCK,
                    ENTRY_UNLOCK,
                    &[],
                    hook_unlock as *const () as usize,
                    &ORIG_UNLOCK,
                )
            } {
                Ok(mode) => log(&format!("RVA_UNLOCK hook placed ({mode})")),
                Err(e) => log(&format!("RVA_UNLOCK hook skipped: {e}")),
            }

            wardrobe_tab::install(base_addr);
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (
            ENTRY_EVERY_FRAME_STREAM,
            ENTRY_UNLOCK,
            RIP_REL_EVERY_FRAME_STREAM,
            RVA_EVERY_FRAME_STREAM,
            RVA_NATIVES_LOCK,
            RVA_UNLOCK,
            &ORIG_UNLOCK,
            &ORIG_EVERY_FRAME_STREAM,
            tick_script_thread_locked as fn(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clothing::{
        BASE_VARIANT, DesiredPiece, SLOT_EYES, SLOT_HAIR, SLOT_HAIRCOLOR, SLOT_HEADS, WornPiece,
        plan_swap_steps,
    };
    use crate::generated::hair_catalog::{
        JASON_BARBER_BEARDS, JASON_BARBER_HAIRSTYLES, JASON_STORY_BEARDS, JASON_STORY_HAIRSTYLES,
        LUCIA_BARBER_HAIRSTYLES, LUCIA_HAIR_COLORS, LUCIA_STORY_HAIRSTYLES,
    };
    use crate::generated::npc_catalog::NPC_CATALOG;
    use crate::persist::{BeardSource, FaceGroup, HairSource, PersistState, ProtagSwapConfig};
    use crate::rva::Protag;
    use std::collections::HashSet;

    #[test]
    fn catalog_integrity_and_known_keys() {
        assert!(NPC_CATALOG.len() >= 1300, "expected >= 1300 merged NPCs");
        let mut keys = HashSet::new();
        for e in NPC_CATALOG {
            assert!(keys.insert(e.key64), "duplicate key64 for {}", e.model_name);
            assert!(!e.label.is_empty());
        }
        // Canonical story characters must be present
        assert!(keys.contains(&0x9546_0BFD_B390_7738)); // cs_mandy
        assert!(keys.contains(&0x6307_3D1E_E4A0_783A)); // cs_vicki
        assert!(keys.contains(&0x78B2_6FDE_4636_0CD8)); // cs_cal

        // Curated Save Garage hair & beard tables
        assert!(LUCIA_STORY_HAIRSTYLES.len() >= 30);
        assert!(LUCIA_BARBER_HAIRSTYLES.len() >= 90);
        assert!(LUCIA_HAIR_COLORS.len() >= 50);
        assert!(JASON_STORY_HAIRSTYLES.len() >= 5);
        assert!(JASON_BARBER_HAIRSTYLES.len() >= 120);
        assert!(JASON_STORY_BEARDS.len() >= 8);
        assert!(JASON_BARBER_BEARDS.len() >= 40);
    }

    #[test]
    fn face_and_hair_buckets_cover_full_rosters() {
        let (fem, mal) = swap_engine::build_static_fallback_rosters();
        assert!(fem.len() > 400);
        assert!(mal.len() > 700);

        for roster in [&fem, &mal] {
            let cast = swap_engine::face_options_in_group(roster, FaceGroup::Cast).len() - 1;
            let ag = swap_engine::face_options_in_group(roster, FaceGroup::LocalsAG).len() - 1;
            let hp = swap_engine::face_options_in_group(roster, FaceGroup::LocalsHP).len() - 1;
            let qz = swap_engine::face_options_in_group(roster, FaceGroup::LocalsQZ).len() - 1;
            assert_eq!(cast + ag + hp + qz, roster.len());

            let h_cast =
                swap_engine::hair_npc_options_in_source(roster, HairSource::CastNpc).len() - 1;
            let h_am =
                swap_engine::hair_npc_options_in_source(roster, HairSource::LocalsAM).len() - 1;
            let h_nz =
                swap_engine::hair_npc_options_in_source(roster, HairSource::LocalsNZ).len() - 1;
            assert_eq!(h_cast + h_am + h_nz, roster.len());
        }
    }

    #[test]
    fn plan_swap_steps_only_touches_targeted_slots() {
        const SLOT_TOPS: u32 = 0xB717_4333;
        let current = vec![
            WornPiece {
                item: 0x1111_0001,
                variant: BASE_VARIANT,
                slot: SLOT_HEADS,
            },
            WornPiece {
                item: 0x1111_0002,
                variant: BASE_VARIANT,
                slot: SLOT_EYES,
            },
            WornPiece {
                item: 0x2222_0001,
                variant: BASE_VARIANT,
                slot: SLOT_HAIR,
            },
            WornPiece {
                item: 0x9999_0001,
                variant: BASE_VARIANT,
                slot: SLOT_TOPS,
            },
        ];
        // Swap ONLY head & hair; leave eyes unchanged and tops completely untouched!
        let desired = vec![
            DesiredPiece {
                item: 0xAAAA_0001,
                variant: BASE_VARIANT,
                slot: SLOT_HEADS,
            },
            DesiredPiece {
                item: 0x1111_0002,
                variant: BASE_VARIANT,
                slot: SLOT_EYES,
            },
            DesiredPiece {
                item: 0xA187_DEC1, // Chapter 2 waves
                variant: BASE_VARIANT,
                slot: SLOT_HAIR,
            },
            DesiredPiece {
                item: 0xB969_1420, // Story dark hair color
                variant: BASE_VARIANT,
                slot: SLOT_HAIRCOLOR,
            },
        ];
        let steps = plan_swap_steps(&current, &desired, &[]);

        // Removes old head + old hair, never removes eyes or tops
        assert!(steps.iter().any(|s| !s.add && s.item == 0x1111_0001));
        assert!(steps.iter().any(|s| !s.add && s.item == 0x2222_0001));
        assert!(!steps.iter().any(|s| s.item == 0x1111_0002));
        assert!(!steps.iter().any(|s| s.item == 0x9999_0001));
        // Adds new head, new hair, new hair color
        assert!(steps.iter().any(|s| s.add && s.item == 0xAAAA_0001));
        assert!(steps.iter().any(|s| s.add && s.item == 0xA187_DEC1));
        assert!(steps.iter().any(|s| s.add && s.item == 0xB969_1420));
    }

    #[test]
    fn persist_ini_roundtrip_and_reset() {
        let mut st = PersistState::default();
        st.lucia = ProtagSwapConfig {
            face_group: FaceGroup::Cast,
            face_key: 0x9546_0BFD_B390_7738,
            hair_source: HairSource::Story,
            hair_npc_key: 0,
            hair_item: 0xA187_DEC1,
            hair_color_item: 0xB969_1420,
            beard_source: BeardSource::Stock,
            beard_item: 0,
            beard_color_item: 0,
            auto_skin_tone: true,
        };
        st.jason.beard_source = BeardSource::Story;
        st.jason.beard_item = 0x8580_B9D6;

        let dir = std::env::temp_dir().join("hair_face_swap_test");
        let path = dir.join("hair-face-swap.ini");
        persist::save_to_path(&path, &st).expect("save should succeed");
        let loaded = persist::load_from_path(&path);
        assert_eq!(loaded, st);

        let mut cfg = loaded.lucia.clone();
        cfg.reset_to_stock();
        assert!(cfg.is_stock());
        assert!(cfg.auto_skin_tone);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wardrobe_tab_row_formatting_works_for_both_protags() {
        for protag in Protag::ALL {
            for &row in wardrobe_tab::rows_for(protag) {
                let lbl = wardrobe_tab::format_row_label(protag, row);
                assert!(!lbl.is_empty());
            }
        }
    }

    #[test]
    fn launcher_root_handles_larp_vodka_and_tequila_native() {
        use std::path::{Path, PathBuf};
        assert_eq!(
            rva::launcher_root_from_exe(Path::new("/games/larp/bin/larp.exe")),
            Some(PathBuf::from("/games/larp"))
        );
        assert_eq!(
            rva::launcher_root_from_exe(Path::new("/games/tequila/native/tequila.exe")),
            Some(PathBuf::from("/games/tequila"))
        );
        assert_eq!(
            rva::launcher_root_from_exe(Path::new("/games/tequila/tequila.exe")),
            Some(PathBuf::from("/games/tequila"))
        );
        assert_eq!(
            rva::launcher_root_from_exe(Path::new("/games/vodka/vodka.exe")),
            Some(PathBuf::from("/games/vodka"))
        );
    }
}
