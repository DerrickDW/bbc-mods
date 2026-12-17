//! `vi_body.dll` — Native CBBE / BodySlide Runtime Plugin for an Xbox title (LARP + VISF + BBC Mods).
//!
//! Loaded automatically by `xinput1_4.dll` from `<larp_root>\mods\vi_body.dll` right before the game's
//! entry point executes. Safely chains onto VISF & BBC Mods hooks with zero conflicts.
//!
//! Native in-game UI (Keyboard, Mouse, Xbox & DualSense — zero toast hacks):
//! 1. **Safehouse Wardrobe → `Body Studio` tab** (`wardrobe_studio.rs`): live body sliders & preset
//!    browser directly alongside the game's real rendered 3D player model and native Wardrobe camera.
//! 2. **Pause Menu → `Mod Settings` → `Body Studio`** (`mod_settings.rs`): 4 tabs of native Rockstar
//!    sliders & toggles for all 4 characters (`Mandy`, `Vicky`, `Lucia`, `Jason`) from anywhere.

mod body_details;
mod bones;
mod detour;
mod face_lips;
mod female_skin_table;
mod hair_makeup;
mod mod_settings;
mod morphs;
mod obody_naked;
mod obody_target;
mod obody_ui;
mod rva;
mod sdk;
mod state;
mod wardrobe_cam;
mod wardrobe_naked;
mod wardrobe_studio;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::Instant;

use body_core::{BodyDetails, BodyPreset, CharacterSlot, LipSculpt};

#[derive(Clone, Copy, PartialEq, Eq)]
struct AppliedPedState {
    applied_gen: u64,
    morphed: bool,
    tier: u32,
    details_bits: u64,
    facepaint_bits: u32,
    appearance_bits: u32,
    first_seen_ms: u64,
    last_skintone_sync_ms: u64,
    last_bodyhair_sync_ms: u64,
    hair_pending_stream: bool,
    hair_last_check_ms: u64,
    hair_outfit_sig: u64,
    hair_retry_count: u8,
}

static INIT_ONCE: Once = Once::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();
static ORIG_SCR_UPDATE_ALL: AtomicUsize = AtomicUsize::new(0);

static LAST_HOT_RELOAD_MS: AtomicU64 = AtomicU64::new(0);
static LAST_PED_SCAN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_APPLIED_GEN: AtomicU64 = AtomicU64::new(0);
static LAST_PLAYER_PED: AtomicUsize = AtomicUsize::new(0);
static APPLIED_PEDS: OnceLock<Mutex<HashMap<(usize, u32), AppliedPedState>>> = OnceLock::new();

pub(crate) fn now_ms() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn init_logging() {
    let log_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .map(|d| {
            if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                d.parent().map(PathBuf::from).unwrap_or(d)
            } else {
                d
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
        .join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("vi-body.log");
    if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&log_path) {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}

/// Script-thread tick (`rage::scrThread::UpdateAll`, `0x03DE_C110`):
/// - Polls disk hot-reload every 200 ms (instant live sync from offline 3D BodySlide Studio).
/// - Drives smooth Left/Right slider scrubbing inside our native Wardrobe `"Body Studio"` tab.
/// - Scans live Mandy/Vicky/Lucia/Jason peds every 150 ms (or immediately on slider/preset change)
///   and applies native morphs + refreshes the lock-free bone-sculpt table for worker threads.
unsafe extern "system" fn hook_scr_update_all(ins_count: u32) {
    let orig = ORIG_SCR_UPDATE_ALL.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(u32) = unsafe { std::mem::transmute(orig) };
        unsafe { f(ins_count) };
    }

    let now = now_ms();

    // 1. Poll external offline 3D Studio / Preset Installer / obody.json changes every 200 ms.
    let last_hr = LAST_HOT_RELOAD_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last_hr) >= 200 {
        LAST_HOT_RELOAD_MS.store(now, Ordering::Relaxed);
        if state::poll_hot_reload() {
            wardrobe_studio::refresh_all_labels(now);
            obody_ui::on_presets_hot_reloaded();
        }
    }

    // 2. Tick native Wardrobe Body Studio Left/Right scrubbing + native OBody NPC picker window.
    wardrobe_studio::tick(now);
    obody_ui::tick(now);

    let cur_gen = state::generation();
    let dirty = LAST_APPLIED_GEN.swap(cur_gen, Ordering::AcqRel) != cur_gen;
    let scan_due = now.saturating_sub(LAST_PED_SCAN_MS.load(Ordering::Relaxed)) >= 150;

    if dirty || scan_due {
        LAST_PED_SCAN_MS.store(now, Ordering::Relaxed);
        morphs::update_desired_tiers();
        body_details::update_desired_details();

        struct LivePedRow {
            ped: usize,
            handle: u32,
            model_key: u64,
            is_male: bool,
            story_slot: Option<CharacterSlot>,
        }
        let mut live_peds: Vec<LivePedRow> = Vec::with_capacity(64);
        rva::for_each_live_human_ped(|ped, handle, _pos, model_key, gender, story_slot| {
            let is_male = story_slot.map_or(gender.is_male(), CharacterSlot::is_male);
            live_peds.push(LivePedRow {
                ped,
                handle,
                model_key,
                is_male,
                story_slot,
            });
        });

        let refit_cfg = state::garment_refit();
        let player = rva::local_player_ped();
        let player_slot = player.and_then(rva::identify_ped);
        let in_wardrobe = wardrobe_studio::in_wardrobe();
        let cur_player_ptr = player.unwrap_or(0);
        if cur_player_ptr != 0 {
            let prev_player_ptr = LAST_PLAYER_PED.swap(cur_player_ptr, Ordering::AcqRel);
            if prev_player_ptr != 0 && cur_player_ptr != prev_player_ptr && !in_wardrobe {
                // Save-reload or protagonist swap spawned a fresh player ped: drop any ephemeral
                // in-session Skin Tone override so the newly loaded save's Face Preset applies cleanly.
                if let Some(pslot) = player_slot {
                    hair_makeup::clear_live_skin_tone_override(pslot);
                }
            }
        }
        let mut bone_entries: Vec<(usize, bool, BodyPreset)> = Vec::new();
        let mut face_entries: Vec<(usize, usize, LipSculpt)> = Vec::new();
        let mut live_keys: Vec<(usize, u32)> = Vec::with_capacity(live_peds.len());
        let applied_map = APPLIED_PEDS.get_or_init(|| Mutex::new(HashMap::new()));

        // Refresh lock-free tracked `CPedDrawHandler*` (`[ped + 0x28]`) and `var_comp_data*`
        // (`[draw_handler + 0x150]`) tables BEFORE any ped composer requests run so custom
        // `EyeColor` shader-group cloning (`hook_maybe_clone_sg`) and independent Chest/Arm Hair
        // GPU region masking (`hook_get_hair_cut_mask`) are ready immediately.
        let mut eye_handlers: Vec<(CharacterSlot, usize)> = Vec::new();
        let mut hair_comp_data: Vec<(CharacterSlot, usize)> = Vec::new();
        for row in &live_peds {
            if let Some(slot) = row.story_slot {
                let is_player = player == Some(row.ped);
                let eligible = is_player || player_slot == Some(slot) || state::apply_to_npcs();
                if eligible {
                    if let Some(dh) = unsafe { rva::rd::<usize>(row.ped + rva::ENT_DRAW_HANDLER_OFF) } {
                        if rva::is_valid_ptr(dh) {
                            if !eye_handlers.iter().any(|&(_, h)| h == dh) {
                                eye_handlers.push((slot, dh));
                            }
                            if let Some(vcd) = unsafe { rva::rd::<usize>(dh + rva::DRAW_HANDLER_VAR_COMP_OFF) } {
                                if rva::is_valid_ptr(vcd)
                                    && !hair_comp_data.iter().any(|&(_, p)| p == vcd)
                                {
                                    hair_comp_data.push((slot, vcd));
                                }
                            }
                        }
                    }
                }
            }
        }
        body_details::refresh_eye_tracked_handlers(&eye_handlers);
        body_details::refresh_hair_tracked_comp_data(&hair_comp_data);

        let mut ambient_logged = 0u32;
        for row in &live_peds {
            let key = (row.ped, row.handle);
            live_keys.push(key);

            let is_player = player == Some(row.ped);
            let desired = state::effective_preset_for_ped(
                row.ped,
                row.handle,
                row.model_key,
                row.is_male,
                is_player,
                row.story_slot,
            );

            let prev = applied_map.lock().ok().and_then(|m| m.get(&key).copied());
            let prev_st = prev.unwrap_or(AppliedPedState {
                applied_gen: u64::MAX,
                morphed: false,
                tier: u32::MAX,
                details_bits: u64::MAX,
                facepaint_bits: u32::MAX,
                appearance_bits: u32::MAX,
                first_seen_ms: now,
                last_skintone_sync_ms: 0,
                last_bodyhair_sync_ms: 0,
                hair_pending_stream: false,
                hair_last_check_ms: 0,
                hair_outfit_sig: 0,
                hair_retry_count: 0,
            });
            let mut next = prev_st;

            if let Some(preset) = desired {
                if dirty || prev_st.applied_gen != cur_gen || !prev_st.morphed {
                    let (e_ok, r_ok) =
                        morphs::apply_morphs_to_ped_by_gender(row.ped, row.is_male, &preset);
                    if dirty && (row.story_slot.is_some() || ambient_logged < 4) {
                        if row.story_slot.is_none() {
                            ambient_logged += 1;
                        }
                        tracing::info!(
                            "vi_body [apply]: slot={:?} model={:#018x} preset={:?} expr={e_ok} rig={r_ok}",
                            row.story_slot.map(|s| s.display_name()),
                            row.model_key,
                            preset.name
                        );
                    }
                    next.applied_gen = cur_gen;
                    next.morphed = true;
                }
                let need_bones = !preset.bones.is_neutral() || bones::needs_garment_refit(&preset, &refit_cfg);
                let need_lips = !preset.lips.is_neutral();
                if need_bones || need_lips {
                    if let Some(skel) = rva::entity_skeleton(row.ped) {
                        if need_bones {
                            bone_entries.push((skel, row.is_male, preset.clone()));
                        }
                        if need_lips {
                            face_entries.push((row.ped, skel, preset.lips));
                        }
                    }
                }
            } else if prev_st.morphed {
                // Cleanly restore each ped's exact native vanilla the Xbox title body shape!
                let _ = morphs::restore_vanilla_bodyshape(row.ped, row.is_male, row.story_slot);
                next.applied_gen = cur_gen;
                next.morphed = false;
            }

            // Story-slot skin normal tier, GPU skin overlays (Cellulite/Stretchmarks/Tanlines),
            // and 3D strand body hair (Pubic/Armpit) sync via native ped composer.
            if let Some(slot) = row.story_slot {
                let eligible = is_player || player_slot == Some(slot) || state::apply_to_npcs();
                let want_tier = if eligible {
                    morphs::desired_tier(slot)
                } else {
                    morphs::TIER_PASSTHROUGH
                };
                let want_details = if eligible {
                    body_details::desired_details(slot)
                } else {
                    BodyDetails::default()
                };
                let want_bits = want_details.pack_u64();
                let want_fp_bits = want_details.pack_facepaint_u32();
                let want_app_bits = want_details.pack_appearance_u32();

                let tier_changed = if next.tier == u32::MAX
                    && matches!(want_tier, morphs::TIER_PASSTHROUGH | morphs::TIER_SMOOTH)
                {
                    next.tier = want_tier;
                    false
                } else {
                    next.tier != want_tier
                };

                let (skin_changed, hair_changed, app_changed) = if next.details_bits == u64::MAX {
                    let s = want_details.skin_overlay_sig() != 0;
                    let h = want_details.body_hair_sig() != 0;
                    let a = want_details.appearance_sig() != 0;
                    if !s && !h && !a {
                        next.details_bits = want_bits;
                        next.facepaint_bits = want_fp_bits;
                        next.appearance_bits = want_app_bits;
                    }
                    (s, h, a)
                } else {
                    let prev_d = BodyDetails::unpack_all(
                        next.details_bits,
                        if next.facepaint_bits == u32::MAX {
                            0
                        } else {
                            next.facepaint_bits
                        },
                        if next.appearance_bits == u32::MAX {
                            0
                        } else {
                            next.appearance_bits
                        },
                    );
                    (
                        prev_d.skin_overlay_sig() != want_details.skin_overlay_sig(),
                        prev_d.body_hair_sig() != want_details.body_hair_sig(),
                        prev_d.appearance_sig() != want_details.appearance_sig(),
                    )
                };

                if hair_changed {
                    next.hair_retry_count = 0;
                    next.hair_pending_stream = false;
                }

                let want_skintone = if eligible {
                    let st = hair_makeup::desired_skin_tone_piece(slot, &want_details);
                    hair_makeup::sync_user_skin_tone_for_slot(slot, st);
                    st
                } else {
                    None
                };
                // Give newly spawned / save-reloaded peds time to finish streaming, save-outfit
                // restore, and salon_plus restore before submitting a background `SLOT_SKINTONE`
                // composer request (prevents overlapping async ped composes during save reload).
                let skintone_settle_ms = if in_wardrobe { 400 } else { 2500 };
                let skintone_cooldown_ms = if in_wardrobe { 600 } else { 2000 };
                let ped_settled = now.saturating_sub(next.first_seen_ms) >= skintone_settle_ms;
                let need_stock_capture = hair_makeup::needs_stock_skin_tone(slot);
                let check_skintone = ped_settled
                    && want_skintone.is_some_and(|(st_item, _)| {
                        st_item != 0
                            && !hair_makeup::has_pending_skintone_apply(now)
                            && now.saturating_sub(next.last_skintone_sync_ms) >= skintone_cooldown_ms
                    });
                let check_bodyhair = ped_settled
                    && slot.is_male()
                    && (want_details.chest_hair_removed
                        || want_details.arm_hair_removed
                        || want_details.leg_hair_removed
                        || want_details.full_body_hair_removed)
                    && !hair_makeup::has_pending_bodyhair_apply()
                    && now.saturating_sub(next.last_bodyhair_sync_ms) >= skintone_cooldown_ms;
                let (skintone_changed, bodyhair_persist) =
                    if need_stock_capture || check_skintone || check_bodyhair {
                        let cur_worn = wardrobe_naked::worn_pieces(row.ped);
                        if need_stock_capture {
                            hair_makeup::record_stock_skin_tone_if_unset(
                                slot,
                                &cur_worn,
                                want_skintone.map(|(it, _)| it),
                            );
                        }
                        let st_chg = if check_skintone {
                            let st_item = want_skintone.map(|(it, _)| it).unwrap_or(0);
                            !cur_worn.iter().any(|p| {
                                p.slot == body_details::SLOT_SKINTONE && p.item == st_item
                            }) && wardrobe_naked::item_def_exists(st_item)
                        } else {
                            false
                        };
                        let bh_chg = if check_bodyhair {
                            let need_strip_both_upper = want_details.chest_hair_removed
                                && want_details.arm_hair_removed
                                && cur_worn.iter().any(|p| {
                                    matches!(
                                        p.slot,
                                        body_details::SLOT_CHEST_HAIR
                                            | body_details::SLOT_CHEST_HAIR_COLOR
                                    )
                                });
                            let need_arm_carrier = want_details.chest_hair_removed
                                && !want_details.arm_hair_removed
                                && !cur_worn.iter().any(|p| {
                                    p.slot == body_details::SLOT_CHEST_HAIR
                                        && p.item == body_details::ITEM_MR1_CHEST_HAIR_STOCK
                                })
                                && wardrobe_naked::item_def_exists(
                                    body_details::ITEM_MR1_CHEST_HAIR_STOCK,
                                );
                            let need_strip_other = cur_worn.iter().any(|p| {
                                (want_details.leg_hair_removed
                                    && matches!(
                                        p.slot,
                                        body_details::SLOT_LEG_HAIR
                                            | body_details::SLOT_LEG_HAIR_COLOR
                                    ))
                                    || (want_details.full_body_hair_removed
                                        && p.slot == body_details::SLOT_FULL_BODY_HAIR)
                            });
                            need_strip_both_upper || need_arm_carrier || need_strip_other
                        } else {
                            false
                        };
                        (st_chg, bh_chg)
                    } else {
                        (false, false)
                    };

                // Periodic live persistence & stream-retry check: if Wardrobe exit, an outfit
                // change, or Naked toggle stripped our selected pubic/armpit hair (or an item def
                // wasn't loaded on the first attempt), re-sync automatically without touching
                // unrelated skin/head pieces.
                let mut hair_drift_reapply = false;
                let has_explicit_hair_style = !matches!(
                    want_details.pubic_hair_style,
                    body_core::PubicHairStyle::Default
                ) || !matches!(
                    want_details.armpit_hair_style,
                    body_core::ArmpitHairStyle::Default
                );
                if !hair_changed && (next.hair_pending_stream || has_explicit_hair_style) {
                    let check_interval = if next.hair_retry_count >= 3 { 1500 } else { 500 };
                    if now.saturating_sub(next.hair_last_check_ms) >= check_interval {
                        next.hair_last_check_ms = now;
                        if let Some((needs_reapply, outfit_sig)) =
                            wardrobe_naked::body_hair_drift_check(row.ped, slot, want_details)
                        {
                            if !needs_reapply {
                                next.hair_pending_stream = false;
                                next.hair_retry_count = 0;
                                next.hair_outfit_sig = outfit_sig;
                            } else {
                                if outfit_sig != next.hair_outfit_sig {
                                    next.hair_outfit_sig = outfit_sig;
                                    next.hair_retry_count = 0;
                                }
                                let max_retries = if next.hair_pending_stream { 20 } else { 6 };
                                if next.hair_retry_count < max_retries {
                                    hair_drift_reapply = true;
                                }
                            }
                        }
                    }
                }

                let allow_composer = in_wardrobe || ped_settled;
                if allow_composer
                    && (tier_changed
                        || skin_changed
                        || hair_changed
                        || bodyhair_persist
                        || app_changed
                        || skintone_changed
                        || hair_drift_reapply)
                {
                    let need_skin_refresh = tier_changed || skin_changed;
                    match wardrobe_naked::sync_body_details_on_ped(
                        row.ped,
                        slot,
                        want_details,
                        need_skin_refresh,
                        hair_changed || bodyhair_persist,
                        app_changed,
                        if skintone_changed { want_skintone } else { None },
                    ) {
                        Ok(wardrobe_naked::BodyDetailsSync::Applied) => {
                            tracing::info!(
                                "vi_body [composer]: slot={} ped={:#x} player={is_player} tier={}->{} skin_chg={skin_changed} hair_chg={} hair_reapply={hair_drift_reapply} app_chg={app_changed} skintone_chg={skintone_changed} Ok",
                                slot.display_name(),
                                row.ped,
                                next.tier,
                                want_tier,
                                hair_changed || bodyhair_persist
                            );
                            next.tier = want_tier;
                            next.details_bits = want_bits;
                            next.facepaint_bits = want_fp_bits;
                            next.appearance_bits = want_app_bits;
                            if skintone_changed {
                                next.last_skintone_sync_ms = now;
                            }
                            if bodyhair_persist {
                                next.last_bodyhair_sync_ms = now;
                            }
                            next.hair_pending_stream = false;
                            next.hair_last_check_ms = now;
                            if hair_drift_reapply {
                                next.hair_retry_count = next.hair_retry_count.saturating_add(1);
                            } else {
                                next.hair_retry_count = 0;
                            }
                        }
                        Ok(wardrobe_naked::BodyDetailsSync::UpToDate) => {
                            if !need_skin_refresh && !app_changed && !skintone_changed && !bodyhair_persist {
                                next.details_bits = want_bits;
                                next.facepaint_bits = want_fp_bits;
                                next.appearance_bits = want_app_bits;
                            }
                            next.hair_pending_stream = false;
                            next.hair_last_check_ms = now;
                            next.hair_retry_count = 0;
                        }
                        Ok(wardrobe_naked::BodyDetailsSync::PendingStream) => {
                            if need_skin_refresh || app_changed {
                                next.tier = want_tier;
                            }
                            next.details_bits = want_bits;
                            next.facepaint_bits = want_fp_bits;
                            next.appearance_bits = want_app_bits;
                            next.hair_pending_stream = true;
                            next.hair_last_check_ms = now;
                            next.hair_retry_count = next.hair_retry_count.saturating_add(1);
                        }
                        Err(_) => {}
                    }
                }
            }

            if prev.is_none() || next != prev_st {
                if let Ok(mut m) = applied_map.lock() {
                    m.insert(key, next);
                }
            }
        }
        if let Ok(mut m) = applied_map.lock() {
            m.retain(|k, _| live_keys.contains(k));
        }
        state::retain_live_npc_overrides(&live_keys);
        bones::refresh_tracked_skeletons(&bone_entries, &refit_cfg);
        face_lips::refresh_tracked_faces(&face_entries);
    }
}

/// Entry point invoked automatically by `xinput1_4.dll` right before the game's `mainCRTStartup`.
#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base: usize, tls_index: u32) {
    INIT_ONCE.call_once(|| {
        init_logging();
        rva::BASE.store(base, Ordering::Release);
        rva::TLS_INDEX.store(tls_index, Ordering::Release);
        let root = state::init();
        let has_sdk = sdk::init();

        sdk::host_log(&format!(
            "VI Body Studio v{} initializing (base={base:#x}, tls={tls_index}, sdk={has_sdk}, store={})",
            env!("CARGO_PKG_VERSION"),
            root.display()
        ));

        morphs::install(base);
        body_details::install(base);
        bones::install(base);
        face_lips::install(base);
        wardrobe_cam::install(base);
        wardrobe_studio::install(base);
        wardrobe_naked::install_stream_hook(base);
        obody_target::install(base);
        obody_naked::install(base);
        obody_ui::install(base);
        mod_settings::register_all();

        match unsafe {
            detour::detour_or_chain(
                base + rva::RVA_SCR_UPDATE_ALL,
                rva::ENTRY_SCR_UPDATE_ALL,
                &[],
                hook_scr_update_all as *const () as usize,
                &ORIG_SCR_UPDATE_ALL,
            )
        } {
            Ok(mode) => tracing::info!("vi_body: scrThread::UpdateAll tick hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body: scrThread::UpdateAll hook failed: {e}"),
        }

        tracing::info!("vi_body: initialized cleanly (Wardrobe 'Body Studio' tab + Pause Menu > Mod Settings)");
    });
}
