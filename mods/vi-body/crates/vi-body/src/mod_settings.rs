//! native in-game Pause Menu -> **Mod Settings** integration (`bbc-mods` `native_screen.rs`).
//!
//! Registers 100% native Rockstar slider bars (`WIDGET_SLIDER_INT`) and toggles (`WIDGET_TOGGLE_BOOL`)
//! across 4 organized tabs — working natively on Keyboard, Mouse, Xbox, AND PlayStation DualSense:
//! 1. **Body Studio**: Master switches, Per-Character Auto-Load Preset selectors (`Mandy`, `Vicky`,
//!    `Lucia`, `Jason`), Active Sculpt Character, Skin Normal-Map Tier, Save & Reset actions.
//! 2. **Body: Chest & Butt**: Native Rockstar sliders for Breasts, Breast Height/Spacing/Cleavage,
//!    Butt, Hip Width/Height, and Breast/Butt Hyper Bones.
//! 3. **Body: Abs & Curves**: Native Rockstar sliders for Belly/Waist/Hips/Thighs Weight and
//!    Abs/Glutes/Quads/Chest/Biceps/Shoulders Muscle + Waist/Thigh Hyper Bones.
//! 4. **Body: Jason Anatomy**: Native Rockstar sliders for Jason's Dick Length, Dick Girth,
//!    Glans Size, and Scrotum / Balls Size (composing multiplicatively on top of VISF).

use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};

use body_core::{
    ArmpitHairStyle, BodyGender, BodyPreset, CharacterSlot, FacepaintColor, FacepaintFinish,
    FacepaintStyle, HairColorChoice, NormalTier, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
};

use crate::rva;
use crate::sdk::{self, CValuesPush};
use crate::state;

/// 0 = Active Player (Auto), 1 = Mandy, 2 = Vicky, 3 = Lucia, 4 = Jason.
static ACTIVE_SCULPT_SLOT: AtomicU8 = AtomicU8::new(0);

fn sculpt_slot() -> CharacterSlot {
    match ACTIVE_SCULPT_SLOT.load(Ordering::Acquire) {
        0 => rva::local_player_ped()
            .and_then(rva::identify_ped)
            .unwrap_or(CharacterSlot::Lucia),
        1 => CharacterSlot::Mandy,
        2 => CharacterSlot::Vicky,
        3 => CharacterSlot::Lucia,
        _ => CharacterSlot::Jason,
    }
}

fn current_draft_for_sculpt() -> BodyPreset {
    let slot = sculpt_slot();
    if let Some((s, p)) = state::get_ingame_draft() {
        if s == slot {
            return p;
        }
    }
    state::effective_preset(slot).unwrap_or_else(|| {
        BodyPreset::stock(
            format!("{} 自定义", slot.display_name()),
            if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
        )
    })
}

fn update_sculpt_draft(mut f: impl FnMut(&mut BodyPreset)) {
    let slot = sculpt_slot();
    let mut draft = current_draft_for_sculpt();
    f(&mut draft);
    draft.gender = if slot.is_male() { BodyGender::Male } else { BodyGender::Female };
    // Keep built-in starter presets untouched by saving Pause Menu slider edits under `<Character> Custom`.
    let custom_name = format!("{} 自定义", slot.display_name());
    if draft.name != custom_name {
        draft.name = custom_name;
    }
    state::set_ingame_draft(Some((slot, draft.clone())));
    let _ = state::save_and_assign_preset(slot, &draft);
}

fn push_str(ctx: *mut c_void, push: CValuesPush, s: &str) {
    push(ctx, s.as_ptr(), s.len());
}

// --- Master switches ---
extern "C" fn get_enabled() -> bool { state::is_enabled() }
extern "C" fn set_enabled(v: bool) { state::set_enabled(v); }
extern "C" fn get_npcs() -> bool { state::apply_to_npcs() }
extern "C" fn set_npcs(v: bool) { state::set_apply_to_npcs(v); }
extern "C" fn get_uncapped() -> bool { current_draft_for_sculpt().uncapped }
extern "C" fn set_uncapped(v: bool) { update_sculpt_draft(|p| p.uncapped = v); }

// --- Per-character Auto-Load preset pickers (strictly gender-isolated) ---
extern "C" fn values_female_presets(ctx: *mut c_void, push: CValuesPush) {
    for (_, name) in state::preset_list_for_slot(CharacterSlot::Lucia) {
        push_str(ctx, push, &name);
    }
}
extern "C" fn values_male_presets(ctx: *mut c_void, push: CValuesPush) {
    for (_, name) in state::preset_list_for_slot(CharacterSlot::Jason) {
        push_str(ctx, push, &name);
    }
}
fn get_char_preset_idx(slot: CharacterSlot) -> usize {
    let cur = state::assigned_slug(slot);
    state::preset_list_for_slot(slot)
        .iter()
        .position(|(s, _)| s == &cur)
        .unwrap_or(0)
}
fn set_char_preset_idx(slot: CharacterSlot, idx: usize) {
    let list = state::preset_list_for_slot(slot);
    if let Some((slug, _)) = list.get(idx) {
        state::clear_ingame_draft_for(slot);
        state::assign_preset_slug(slot, slug.clone());
    }
}

extern "C" fn get_mandy() -> usize { get_char_preset_idx(CharacterSlot::Mandy) }
extern "C" fn set_mandy(i: usize) { set_char_preset_idx(CharacterSlot::Mandy, i); }
extern "C" fn get_vicky() -> usize { get_char_preset_idx(CharacterSlot::Vicky) }
extern "C" fn set_vicky(i: usize) { set_char_preset_idx(CharacterSlot::Vicky, i); }
extern "C" fn get_lucia() -> usize { get_char_preset_idx(CharacterSlot::Lucia) }
extern "C" fn set_lucia(i: usize) { set_char_preset_idx(CharacterSlot::Lucia, i); }
extern "C" fn get_jason() -> usize { get_char_preset_idx(CharacterSlot::Jason) }
extern "C" fn set_jason(i: usize) { set_char_preset_idx(CharacterSlot::Jason, i); }

// --- Sculpt target & actions ---
extern "C" fn values_sculpt_target(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "当前玩家（自动）");
    for s in CharacterSlot::ALL {
        push_str(ctx, push, s.display_name());
    }
}
extern "C" fn get_sculpt_target() -> usize { ACTIVE_SCULPT_SLOT.load(Ordering::Acquire) as usize }
extern "C" fn set_sculpt_target(i: usize) {
    ACTIVE_SCULPT_SLOT.store((i.min(4)) as u8, Ordering::Release);
}

extern "C" fn values_normal_tier(ctx: *mut c_void, push: CValuesPush) {
    for t in NormalTier::ALL {
        push_str(ctx, push, t.label());
    }
}
extern "C" fn get_normal_tier() -> usize {
    let t = current_draft_for_sculpt().normal_tier;
    NormalTier::ALL.iter().position(|&x| x == t).unwrap_or(0)
}
extern "C" fn set_normal_tier(i: usize) {
    if let Some(&t) = NormalTier::ALL.get(i) {
        update_sculpt_draft(|p| p.normal_tier = t);
    }
}

extern "C" fn values_save_action(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "就绪");
    push_str(ctx, push, "立即保存并自动加载");
    push_str(ctx, push, "另存为新预设");
    push_str(ctx, push, "重置滑块为原版");
}
extern "C" fn get_save_action() -> usize { 0 }
extern "C" fn set_save_action(i: usize) {
    let slot = sculpt_slot();
    if i == 1 {
        let mut draft = current_draft_for_sculpt();
        let cur_slug = body_core::slugify(&draft.name);
        if draft.name.trim().is_empty()
            || draft.name == "原版身材" || draft.name == "Vanilla Stock"
            || state::is_starter_slug(&cur_slug)
        {
            draft.name = format!("{} 自定义", slot.display_name());
        }
        let _ = state::save_and_assign_preset(slot, &draft);
    } else if i == 2 {
        let draft = current_draft_for_sculpt();
        if let Ok((_slug, new_name)) = state::save_new_preset_and_assign(slot, &draft) {
            let mut updated = draft;
            updated.name = new_name;
            state::set_ingame_draft(Some((slot, updated)));
        }
    } else if i == 3 {
        state::clear_ingame_draft_for(slot);
        state::assign_preset_slug(slot, String::new());
    }
}

// --- Native percentage slider helpers (`-100%..+200%` in 5% steps = 61 native ticks) ---
extern "C" fn values_morph_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in -20i32..=40i32 {
        let s = format!("{:+}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn morph_to_idx(v: f32) -> usize {
    let step = (v * 20.0).round().clamp(-20.0, 40.0) as i32;
    (step + 20) as usize
}
fn idx_to_morph(i: usize) -> f32 {
    let step = (i as i32).clamp(0, 60) - 20;
    (step as f32) * 0.05
}

// Bone multiplier slider (`50%..250%` in 5% steps = 41 native ticks)
extern "C" fn values_bone_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in 10i32..=50i32 {
        let s = format!("{}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn bone_to_idx(v: f32) -> usize {
    let step = (v * 20.0).round().clamp(10.0, 50.0) as i32;
    (step - 10) as usize
}
fn idx_to_bone(i: usize) -> f32 {
    let step = (i as i32).clamp(0, 40) + 10;
    (step as f32) * 0.05
}

// 0%..100% slider in 5% steps (21 ticks) for Cellulite / Stretchmarks / Tanlines
extern "C" fn values_unit_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in 0i32..=20i32 {
        let s = format!("{}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn unit_to_idx(v: f32) -> usize {
    (v.clamp(0.0, 1.0) * 20.0).round() as usize
}
fn idx_to_unit(i: usize) -> f32 {
    (i.min(20) as f32) * 0.05
}

extern "C" fn get_cellulite() -> usize { unit_to_idx(current_draft_for_sculpt().details.cellulite) }
extern "C" fn set_cellulite(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.cellulite = v);
}

extern "C" fn values_stretch_style(ctx: *mut c_void, push: CValuesPush) {
    for t in StretchmarksStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_stretch_style() -> usize {
    let cur = current_draft_for_sculpt().details.stretchmarks_style;
    StretchmarksStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_stretch_style(i: usize) {
    if let Some(&t) = StretchmarksStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.stretchmarks_style = t;
            if t == StretchmarksStyle::Off {
                p.details.stretchmarks = 0.0;
            } else if p.details.stretchmarks < 0.05 {
                p.details.stretchmarks = 1.0;
            }
        });
    }
}
extern "C" fn get_stretch_amt() -> usize { unit_to_idx(current_draft_for_sculpt().details.stretchmarks) }
extern "C" fn set_stretch_amt(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.stretchmarks = v;
        if v < 0.005 {
            p.details.stretchmarks = 0.0;
            p.details.stretchmarks_style = StretchmarksStyle::Off;
        } else if p.details.stretchmarks_style == StretchmarksStyle::Off {
            p.details.stretchmarks_style = StretchmarksStyle::HipsThighs;
        }
    });
}

extern "C" fn values_tan_style(ctx: *mut c_void, push: CValuesPush) {
    let is_male = sculpt_slot().is_male();
    for t in TanlinesStyle::ALL {
        push_str(ctx, push, t.label_for_gender(is_male));
    }
}
extern "C" fn get_tan_style() -> usize {
    let cur = current_draft_for_sculpt().details.tanlines_style;
    TanlinesStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_tan_style(i: usize) {
    if let Some(&t) = TanlinesStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.tanlines_style = t;
            if t == TanlinesStyle::Off {
                p.details.tanlines = 0.0;
            } else if p.details.tanlines < 0.05 {
                p.details.tanlines = 1.0;
            }
        });
    }
}
extern "C" fn get_tan_amt() -> usize { unit_to_idx(current_draft_for_sculpt().details.tanlines) }
extern "C" fn set_tan_amt(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.tanlines = v;
        if v < 0.005 {
            p.details.tanlines = 0.0;
            p.details.tanlines_style = TanlinesStyle::Off;
        } else if p.details.tanlines_style == TanlinesStyle::Off {
            p.details.tanlines_style = TanlinesStyle::Bikini;
        }
    });
}

extern "C" fn get_body_sweat() -> usize { unit_to_idx(current_draft_for_sculpt().details.body_sweat) }
extern "C" fn set_body_sweat(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.body_sweat = v);
}

extern "C" fn get_body_oil() -> usize { unit_to_idx(current_draft_for_sculpt().details.body_oil) }
extern "C" fn set_body_oil(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.body_oil = v);
}

extern "C" fn values_facepaint_style(ctx: *mut c_void, push: CValuesPush) {
    for t in FacepaintStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_facepaint_style() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_style;
    FacepaintStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_style(i: usize) {
    if let Some(&t) = FacepaintStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_style = t;
            if t != FacepaintStyle::Off && p.details.facepaint_opacity < 0.05 {
                p.details.facepaint_opacity = 1.0;
            }
        });
    }
}
extern "C" fn values_facepaint_color(ctx: *mut c_void, push: CValuesPush) {
    for c in FacepaintColor::ALL { push_str(ctx, push, c.label()); }
}
extern "C" fn get_facepaint_color() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_color;
    FacepaintColor::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_color(i: usize) {
    if let Some(&c) = FacepaintColor::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_color = c;
            if c != FacepaintColor::Default {
                if p.details.facepaint_style == FacepaintStyle::Off {
                    p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
                }
                if p.details.facepaint_opacity < 0.05 {
                    p.details.facepaint_opacity = 1.0;
                }
            }
        });
    }
}
extern "C" fn values_facepaint_finish(ctx: *mut c_void, push: CValuesPush) {
    for f in FacepaintFinish::ALL { push_str(ctx, push, f.label()); }
}
extern "C" fn get_facepaint_finish() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_finish;
    FacepaintFinish::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_finish(i: usize) {
    if let Some(&f) = FacepaintFinish::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_finish = f;
            if p.details.facepaint_style == FacepaintStyle::Off {
                p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if p.details.facepaint_opacity < 0.05 {
                p.details.facepaint_opacity = 1.0;
            }
        });
    }
}
extern "C" fn get_facepaint_opacity() -> usize { unit_to_idx(current_draft_for_sculpt().details.facepaint_opacity) }
extern "C" fn set_facepaint_opacity(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.facepaint_opacity = v;
        if v > 0.0 && p.details.facepaint_style == FacepaintStyle::Off {
            p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
        }
    });
}

extern "C" fn values_pubic_style(ctx: *mut c_void, push: CValuesPush) {
    for t in PubicHairStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_pubic_style() -> usize {
    let cur = current_draft_for_sculpt().details.pubic_hair_style;
    PubicHairStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_pubic_style(i: usize) {
    if let Some(&t) = PubicHairStyle::ALL.get(i) {
        update_sculpt_draft(|p| p.details.pubic_hair_style = t);
    }
}

extern "C" fn values_armpit_style(ctx: *mut c_void, push: CValuesPush) {
    for t in ArmpitHairStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_armpit_style() -> usize {
    let cur = current_draft_for_sculpt().details.armpit_hair_style;
    ArmpitHairStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_armpit_style(i: usize) {
    if let Some(&t) = ArmpitHairStyle::ALL.get(i) {
        update_sculpt_draft(|p| p.details.armpit_hair_style = t);
    }
}

extern "C" fn values_hair_color(ctx: *mut c_void, push: CValuesPush) {
    for c in HairColorChoice::ALL { push_str(ctx, push, c.label()); }
}
extern "C" fn get_pubic_color() -> usize {
    let cur = current_draft_for_sculpt().details.pubic_hair_color;
    HairColorChoice::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_pubic_color(i: usize) {
    if let Some(&c) = HairColorChoice::ALL.get(i) {
        update_sculpt_draft(|p| p.details.pubic_hair_color = c);
    }
}
extern "C" fn get_armpit_color() -> usize {
    let cur = current_draft_for_sculpt().details.armpit_hair_color;
    HairColorChoice::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_armpit_color(i: usize) {
    if let Some(&c) = HairColorChoice::ALL.get(i) {
        update_sculpt_draft(|p| p.details.armpit_hair_color = c);
    }
}

extern "C" fn values_body_hair_toggle(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "开");
    push_str(ctx, push, "关（剃毛）");
}
extern "C" fn get_chest_hair_toggle() -> usize {
    if current_draft_for_sculpt().details.chest_hair_removed { 1 } else { 0 }
}
extern "C" fn set_chest_hair_toggle(i: usize) {
    let removed = i != 0;
    update_sculpt_draft(|p| p.details.chest_hair_removed = removed);
}
extern "C" fn get_arm_hair_toggle() -> usize {
    if current_draft_for_sculpt().details.arm_hair_removed { 1 } else { 0 }
}
extern "C" fn set_arm_hair_toggle(i: usize) {
    let removed = i != 0;
    update_sculpt_draft(|p| p.details.arm_hair_removed = removed);
}

macro_rules! def_morph_slider {
    ($get:ident, $set:ident, $id:literal) => {
        extern "C" fn $get() -> usize {
            morph_to_idx(current_draft_for_sculpt().get_morph($id))
        }
        extern "C" fn $set(i: usize) {
            let v = idx_to_morph(i);
            update_sculpt_draft(|p| p.set_morph($id, v));
        }
    };
}

macro_rules! def_bone_slider {
    ($get:ident, $set:ident, $field:ident, $lo:expr, $hi:expr) => {
        extern "C" fn $get() -> usize {
            bone_to_idx(current_draft_for_sculpt().bones.$field)
        }
        extern "C" fn $set(i: usize) {
            let v = idx_to_bone(i).clamp($lo, $hi);
            update_sculpt_draft(|p| p.bones.$field = v);
        }
    };
}

// Chest & Butt morphs
def_morph_slider!(get_breasts, set_breasts, "gcbreasts");
def_morph_slider!(get_bheight, set_bheight, "gcbreastheight");
def_morph_slider!(get_bspace, set_bspace, "gcbreastspacing");
def_morph_slider!(get_cleavage, set_cleavage, "gccleavage");
def_morph_slider!(get_plastic, set_plastic, "gcplasticbreasts");
def_morph_slider!(get_butt, set_butt, "gcbutt");
def_morph_slider!(get_hipw, set_hipw, "gchipwidth");
def_morph_slider!(get_hiph, set_hiph, "gchipheight");
// Abs, Muscle & Curves morphs
def_morph_slider!(get_wbelly, set_wbelly, "gcweightbelly");
def_morph_slider!(get_wmuffin, set_wmuffin, "gcweightmuffin");
def_morph_slider!(get_whip, set_whip, "gcweighthip");
def_morph_slider!(get_wthigh, set_wthigh, "gcweightthigh");
def_morph_slider!(get_wcalf, set_wcalf, "gcweightcalf");
def_morph_slider!(get_wbutt, set_wbutt, "gcweightbutt");
def_morph_slider!(get_wchest, set_wchest, "gcweightchest");
def_morph_slider!(get_mabs, set_mabs, "gcmusclebelly");
def_morph_slider!(get_mglutes, set_mglutes, "gcmusclebutt");
def_morph_slider!(get_mquads, set_mquads, "gcmusclethigh");
def_morph_slider!(get_mcalves, set_mcalves, "gcmusclecalf");
def_morph_slider!(get_mchest, set_mchest, "gcmusclechest");
def_morph_slider!(get_mbiceps, set_mbiceps, "gcmusclebiceps");
def_morph_slider!(get_mshoulders, set_mshoulders, "gcmuscleshoulder");
// Bones & Male Anatomy
def_bone_slider!(get_penis_len, set_penis_len, penis_length, 0.45, 2.50);
def_bone_slider!(get_penis_girth, set_penis_girth, penis_girth, 0.50, 2.20);
def_bone_slider!(get_penis_head, set_penis_head, penis_head, 0.60, 2.00);
def_bone_slider!(get_scrotum, set_scrotum, scrotum_size, 0.50, 2.20);
def_bone_slider!(get_breast_bone, set_breast_bone, breast_bone_scale, 0.60, 1.90);
def_bone_slider!(get_butt_bone, set_butt_bone, butt_bone_scale, 0.60, 1.90);
def_bone_slider!(get_waist_bone, set_waist_bone, waist_bone_scale, 0.65, 1.60);
def_bone_slider!(get_thigh_bone, set_thigh_bone, thigh_bone_scale, 0.70, 1.75);
def_bone_slider!(get_calf_bone, set_calf_bone, calf_bone_scale, 0.70, 1.75);

// --- OBody NPC Switcher & World Auto-Distribution Mod Settings ---
const KB_KEY_OPTIONS: &[(&str, i32, i32)] = &[
    ("O（默认）", 0x4F, 0),
    ("K", 0x4B, 0),
    ("L", 0x4C, 0),
    ("B", 0x42, 0),
    ("N", 0x4E, 0),
    ("J", 0x4A, 0),
    ("U", 0x55, 0),
    ("F6", 0x75, 0),
    ("F8", 0x77, 0),
    ("Alt + O", 0x4F, 0x12),
    ("禁用", 0, 0),
];

const PAD_COMBO_OPTIONS: &[(&str, u16, u16)] = &[
    ("LB + 方向键下（默认）", 0x0100, 0x0002),
    ("RB + 方向键下", 0x0200, 0x0002),
    ("LB + 方向键上", 0x0100, 0x0001),
    ("LB + 右摇杆按下", 0x0100, 0x0080),
    ("RB + 右摇杆按下", 0x0200, 0x0080),
    ("禁用", 0, 0),
];

extern "C" fn get_obody_enabled() -> bool { state::obody_config().enabled }
extern "C" fn set_obody_enabled(v: bool) { state::update_obody_config(|c| c.enabled = v); }
extern "C" fn get_obody_hold() -> bool { state::obody_config().hold_npc_still }
extern "C" fn set_obody_hold(v: bool) { state::update_obody_config(|c| c.hold_npc_still = v); }
extern "C" fn get_obody_autodist() -> bool { state::obody_config().auto_distribute }
extern "C" fn set_obody_autodist(v: bool) { state::update_obody_config(|c| c.auto_distribute = v); }

extern "C" fn values_obody_kb(ctx: *mut c_void, push: CValuesPush) {
    for &(label, _, _) in KB_KEY_OPTIONS {
        push_str(ctx, push, label);
    }
}
extern "C" fn get_obody_kb() -> usize {
    let c = state::obody_config();
    KB_KEY_OPTIONS
        .iter()
        .position(|&(_, vk, m)| vk == c.kb_key_vk && m == c.kb_modifier_vk)
        .unwrap_or(0)
}
extern "C" fn set_obody_kb(i: usize) {
    if let Some(&(_, vk, m)) = KB_KEY_OPTIONS.get(i) {
        state::update_obody_config(|c| {
            c.kb_key_vk = vk;
            c.kb_modifier_vk = m;
        });
    }
}

extern "C" fn values_obody_pad(ctx: *mut c_void, push: CValuesPush) {
    for &(label, _, _) in PAD_COMBO_OPTIONS {
        push_str(ctx, push, label);
    }
}
extern "C" fn get_obody_pad() -> usize {
    let c = state::obody_config();
    PAD_COMBO_OPTIONS
        .iter()
        .position(|&(_, m, b)| m == c.pad_modifier && b == c.pad_button)
        .unwrap_or(0)
}
extern "C" fn set_obody_pad(i: usize) {
    if let Some(&(_, m, b)) = PAD_COMBO_OPTIONS.get(i) {
        state::update_obody_config(|c| {
            c.pad_modifier = m;
            c.pad_button = b;
        });
    }
}

extern "C" fn values_obody_range(ctx: *mut c_void, push: CValuesPush) {
    for m in (6..=20).step_by(2) {
        let s = format!("{m} 米");
        push_str(ctx, push, &s);
    }
}
extern "C" fn get_obody_range() -> usize {
    let d = state::obody_config().max_target_dist_m.round().clamp(6.0, 20.0) as i32;
    ((d - 6) / 2).clamp(0, 7) as usize
}
extern "C" fn set_obody_range(i: usize) {
    let m = (6 + (i.min(7) as i32) * 2) as f32;
    state::update_obody_config(|c| c.max_target_dist_m = m);
}

extern "C" fn values_obody_clear_models(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "就绪");
    push_str(ctx, push, "清除所有已保存 NPC 模型");
}
extern "C" fn get_obody_clear_models() -> usize { 0 }
extern "C" fn set_obody_clear_models(i: usize) {
    if i == 1 {
        state::update_obody_config(|c| c.npc_model_assignments.clear());
    }
}

pub fn register_all() {
    if !sdk::has_mod_settings_sdk() {
        tracing::info!("vi_body: Pause Menu Mod Settings SDK not exported by host DLL");
        return;
    }

    // Tab 1: Body Studio (Auto-Load Assignments & Master Controls)
    let g1 = "身材工作室";
    sdk::register_switch(g1, "vi_body.enabled", "启用身材工作室", "自动将自定义身材形变与预设加载到 Mandy、Vicky、Lucia 和 Jason。", get_enabled, set_enabled);
    sdk::register_switch(g1, "vi_body.npcs", "应用到世界与 VISF NPC", "同时将已分配的预设应用到世界、过场动画和 VISF NPC。", get_npcs, set_npcs);
    sdk::register_choice(g1, "vi_body.mandy", "Mandy 自动加载预设", "自动加载到 Mandy 的女性身材预设。", values_female_presets, get_mandy, set_mandy);
    sdk::register_choice(g1, "vi_body.vicky", "Vicky 自动加载预设", "自动加载到 Vicky 的女性身材预设。", values_female_presets, get_vicky, set_vicky);
    sdk::register_choice(g1, "vi_body.lucia", "Lucia 自动加载预设", "自动加载到 Lucia 的女性身材预设。", values_female_presets, get_lucia, set_lucia);
    sdk::register_choice(g1, "vi_body.jason", "Jason 自动加载预设", "自动加载到 Jason 的男性身材预设（包含男性解剖）。", values_male_presets, get_jason, set_jason);
    sdk::register_choice(g1, "vi_body.target", "捏体目标角色", "下方身材滑块标签页实时编辑的角色。", values_sculpt_target, get_sculpt_target, set_sculpt_target);
    sdk::register_choice(g1, "vi_body.normals", "皮肤法线 / 腹肌层级", "选择平滑、健美、六块腹肌或重型雕刻皮肤法线。", values_normal_tier, get_normal_tier, set_normal_tier);
    sdk::register_switch(g1, "vi_body.uncapped", "解除滑块上限", "允许超出 Rockstar 原版限制的极端滑块范围。", get_uncapped, set_uncapped);
    sdk::register_choice(g1, "vi_body.save", "保存 / 重置捏体草稿", "向右切换以保存并自动加载当前目标角色的捏体滑块。", values_save_action, get_save_action, set_save_action);

    // Tab 2: Chest & Butt
    let g2 = "身材：胸部与臀部";
    sdk::register_choice(g2, "vi_body.breasts", "胸部 / 罩杯大小", "游戏内原生胸部大小形变（gcbreasts）。", values_morph_pct, get_breasts, set_breasts);
    sdk::register_choice(g2, "vi_body.bheight", "胸部高度 / 挺度", "胸部垂直提升与饱满度（gcbreastheight）。", values_morph_pct, get_bheight, set_bheight);
    sdk::register_choice(g2, "vi_body.bspace", "胸部间距", "胸部水平间距（gcbreastspacing）。", values_morph_pct, get_bspace, set_bspace);
    sdk::register_choice(g2, "vi_body.cleavage", "乳沟聚拢", "胸部内侧乳沟深度（gccleavage）。", values_morph_pct, get_cleavage, set_cleavage);
    sdk::register_choice(g2, "vi_body.plastic", "胸部圆润度", "高位圆形胸部造型（gcplasticbreasts）。", values_morph_pct, get_plastic, set_plastic);
    sdk::register_choice(g2, "vi_body.butt", "臀部大小", "原生臀部翘度与饱满度（gcbutt）。", values_morph_pct, get_butt, set_butt);
    sdk::register_choice(g2, "vi_body.hipw", "臀部宽度", "臀部与沙漏型宽度（gchipwidth）。", values_morph_pct, get_hipw, set_hipw);
    sdk::register_choice(g2, "vi_body.hiph", "臀部高度", "臀部曲线垂直高度（gchipheight）。", values_morph_pct, get_hiph, set_hiph);
    sdk::register_choice(g2, "vi_body.bbone", "胸部超级骨骼", "BM_L/R_Breast 骨骼缩放乘法系数（100% = 原版）。", values_bone_pct, get_breast_bone, set_breast_bone);
    sdk::register_choice(g2, "vi_body.glbone", "臀部超级骨骼", "BM/MH_L/R_Butt 骨骼缩放乘法系数（100% = 原版）。", values_bone_pct, get_butt_bone, set_butt_bone);

    // Tab 3: Abs, Muscle & Curves
    let g3 = "身材：腹肌与曲线";
    sdk::register_choice(g3, "vi_body.mabs", "腹部 / 腹肌", "雕刻腹肌与核心线条（gcmusclebelly）。", values_morph_pct, get_mabs, set_mabs);
    sdk::register_choice(g3, "vi_body.mglutes", "臀部肌肉", "健美上翘的臀部肌肉（gcmusclebutt）。", values_morph_pct, get_mglutes, set_mglutes);
    sdk::register_choice(g3, "vi_body.mquads", "大腿 / 股四头肌", "健美的大腿与股四头肌线条（gcmusclethigh）。", values_morph_pct, get_mquads, set_mquads);
    sdk::register_choice(g3, "vi_body.mcalves", "小腿肌肉", "健美的小腿肌肉线条（gcmusclecalf）。", values_morph_pct, get_mcalves, set_mcalves);
    sdk::register_choice(g3, "vi_body.mchest", "胸部 / 胸肌", "上胸 / 胸肌体积（gcmusclechest）。", values_morph_pct, get_mchest, set_mchest);
    sdk::register_choice(g3, "vi_body.mbiceps", "肱二头肌", "上臂肱二头肌体积（gcmusclebiceps）。", values_morph_pct, get_mbiceps, set_mbiceps);
    sdk::register_choice(g3, "vi_body.mshoulders", "肩部肌肉", "三角肌与肩宽（gcmuscleshoulder）。", values_morph_pct, get_mshoulders, set_mshoulders);
    sdk::register_choice(g3, "vi_body.wbelly", "腰部 / 腹部脂肪", "腰腹与腹部饱满度（负值 = 腰更细）。", values_morph_pct, get_wbelly, set_wbelly);
    sdk::register_choice(g3, "vi_body.wmuffin", "腰侧赘肉", "侧腰饱满度（负值 = 沙漏更紧致）。", values_morph_pct, get_wmuffin, set_wmuffin);
    sdk::register_choice(g3, "vi_body.whip", "臀部饱满度", "柔和的臀部曲线饱满度（gcweighthip）。", values_morph_pct, get_whip, set_whip);
    sdk::register_choice(g3, "vi_body.wthigh", "大腿饱满度", "丰腴柔润的大腿（gcweightthigh）。", values_morph_pct, get_wthigh, set_wthigh);
    sdk::register_choice(g3, "vi_body.wcalf", "小腿饱满度", "小腿的饱满度与粗细（gcweightcalf）。", values_morph_pct, get_wcalf, set_wcalf);
    sdk::register_choice(g3, "vi_body.wbutt", "臀部柔软度", "丰满的臀部体积（gcweightbutt）。", values_morph_pct, get_wbutt, set_wbutt);
    sdk::register_choice(g3, "vi_body.wchest", "胸部饱满度", "柔和的胸部与罩杯厚度（gcweightchest）。", values_morph_pct, get_wchest, set_wchest);
    sdk::register_choice(g3, "vi_body.waistb", "腰部超级骨骼", "BM_Stomach 骨骼缩放乘法系数（100% = 原版）。", values_bone_pct, get_waist_bone, set_waist_bone);
    sdk::register_choice(g3, "vi_body.thighb", "大腿超级骨骼", "BM_L/R_Thigh 骨骼缩放乘法系数（100% = 原版）。", values_bone_pct, get_thigh_bone, set_thigh_bone);
    sdk::register_choice(g3, "vi_body.calfb", "小腿超级骨骼", "BM_L/R_Calf 径向骨骼缩放乘法系数（100% = 原版）。", values_bone_pct, get_calf_bone, set_calf_bone);

    // Tab 4: Jason Male Anatomy
    let g4 = "身材：Jason 解剖";
    sdk::register_choice(g4, "vi_body.plen", "Jason 阴茎长度", "MH_C_Penis 杆部长度乘法系数（叠加在 VISF 之上）。", values_bone_pct, get_penis_len, set_penis_len);
    sdk::register_choice(g4, "vi_body.pgirth", "Jason 阴茎粗度", "MH_C_Penis 粗细 / 厚度的乘法系数。", values_bone_pct, get_penis_girth, set_penis_girth);
    sdk::register_choice(g4, "vi_body.phead", "Jason 龟头大小", "MH_C_PenisHead 缩放乘法系数。", values_bone_pct, get_penis_head, set_penis_head);
    sdk::register_choice(g4, "vi_body.scrot", "Jason 阴囊 / 睾丸", "MH_C_Scrotum 与睾丸的缩放乘法系数。", values_bone_pct, get_scrotum, set_scrotum);

    // Tab 5: Skin Details & Body Hair (Cellulite, Stretchmarks, Tanlines, Pubic & Armpit Hair)
    let g5 = "身材：皮肤与体毛";
    sdk::register_choice(g5, "vi_body.cellulite", "橘皮组织", "原生下半身橘皮组织法线凹凸（0-100%）。", values_unit_pct, get_cellulite, set_cellulite);
    sdk::register_choice(g5, "vi_body.stretch_style", "生长纹区域", "原生纯法线生长纹，可选臀胯与大腿、臀部或全身。", values_stretch_style, get_stretch_style, set_stretch_style);
    sdk::register_choice(g5, "vi_body.stretch_amt", "生长纹强度", "生长纹法线强度（0-100%）。", values_unit_pct, get_stretch_amt, set_stretch_amt);
    sdk::register_choice(g5, "vi_body.tan_style", "晒痕样式", "原生发色团晒痕 / 晒伤轮廓（比基尼、吊带、背心与短裤、露脐、晒伤）。", values_tan_style, get_tan_style, set_tan_style);
    sdk::register_choice(g5, "vi_body.tan_amt", "晒痕强度", "晒痕 / 晒伤强度（0-100%）。", values_unit_pct, get_tan_amt, set_tan_amt);
    sdk::register_choice(g5, "vi_body.body_sweat", "身体汗液", "原版游戏的闪亮汗液与解剖 Mode 9 汗泽（0-100%，实时更新）。", values_unit_pct, get_body_sweat, set_body_sweat);
    sdk::register_choice(g5, "vi_body.body_oil", "身体油光", "原版游戏 Mode 7 光泽身体油膜，覆盖躯干、手臂、腿部并轻微过渡颈部/面部（0-100%，仅皮肤）。", values_unit_pct, get_body_oil, set_body_oil);
    sdk::register_choice(g5, "vi_body.facepaint_style", "面绘样式", "原版游戏头部装饰面绘（全部 15 种样式，都能干净渲染于所有原生妆容之下）。", values_facepaint_style, get_facepaint_style, set_facepaint_style);
    sdk::register_choice(g5, "vi_body.facepaint_color", "面绘颜色", "面绘的实时 RGB 色调覆盖（默认、白、瓷白、黑、红、粉、金、绿、青、蓝、紫、银）。", values_facepaint_color, get_facepaint_color, set_facepaint_color);
    sdk::register_choice(g5, "vi_body.facepaint_finish", "面绘质感", "面绘的平滑化妆品表面质感（亮面、湿亮、缎面、哑光 —— 无粉末颗粒）。", values_facepaint_finish, get_facepaint_finish, set_facepaint_finish);
    sdk::register_choice(g5, "vi_body.facepaint_opacity", "面绘不透明度", "原生面绘不透明度（0-100%）。", values_unit_pct, get_facepaint_opacity, set_facepaint_opacity);
    sdk::register_choice(g5, "vi_body.pubic_style", "阴毛样式", "原生 3D 毛发丝阴毛密度（默认、剃净、稀疏、自然、浓密）。", values_pubic_style, get_pubic_style, set_pubic_style);
    sdk::register_choice(g5, "vi_body.pubic_color", "阴毛颜色", "阴毛使用游戏内原生发色组覆盖。", values_hair_color, get_pubic_color, set_pubic_color);
    sdk::register_choice(g5, "vi_body.armpit_style", "腋毛样式", "原生 3D 毛发丝腋毛密度（默认、剃净、胡茬、稀疏、普通、浓密）。", values_armpit_style, get_armpit_style, set_armpit_style);
    sdk::register_choice(g5, "vi_body.armpit_color", "腋毛颜色", "腋毛使用游戏内原生发色组覆盖。", values_hair_color, get_armpit_color, set_armpit_color);
    sdk::register_choice(g5, "vi_body.chest_hair", "Jason 胸毛", "独立于手臂毛发显示或隐藏 Jason 的 3D 胸毛。", values_body_hair_toggle, get_chest_hair_toggle, set_chest_hair_toggle);
    sdk::register_choice(g5, "vi_body.arm_hair", "Jason 手臂毛发", "独立于胸毛显示或隐藏 Jason 的 3D 手臂毛发。", values_body_hair_toggle, get_arm_hair_toggle, set_arm_hair_toggle);

    // Tab 6: VI OBody (Real-Time NPC Switcher & Optional World Auto-Distribution)
    let g6 = "OBody：NPC 切换";
    sdk::register_switch(g6, "vi_body.obody.on", "启用 OBody NPC 切换", "凝视任意女性 NPC 并按下按键绑定即可打开原生 CBBE 预设列表窗口。", get_obody_enabled, set_obody_enabled);
    sdk::register_choice(g6, "vi_body.obody.kb", "键盘按键绑定", "凝视 NPC 时打开实时 OBody 预设列表的按键（默认：O）。", values_obody_kb, get_obody_kb, set_obody_kb);
    sdk::register_choice(g6, "vi_body.obody.pad", "手柄组合键", "打开实时 OBody 的手柄按键组合（默认：LB + 方向键下）。", values_obody_pad, get_obody_pad, set_obody_pad);
    sdk::register_switch(g6, "vi_body.obody.hold", "固定目标 NPC 不动", "浏览 CBBE 预设期间暂停目标 NPC 的走动，让她留在你面前。", get_obody_hold, set_obody_hold);
    sdk::register_choice(g6, "vi_body.obody.range", "最大凝视距离", "凝视 NPC 以锁定她的最大距离（米）。", values_obody_range, get_obody_range, set_obody_range);
    sdk::register_switch(g6, "vi_body.obody.autodist", "世界自动分配（女性 NPC）", "可选的 OBody NG 风格随机 CBBE 预设分配，作用于生成的女性街头与俱乐部 NPC。", get_obody_autodist, set_obody_autodist);
    sdk::register_choice(g6, "vi_body.obody.clear", "清除已保存的 NPC 模型", "向右切换以清除所有持久化的“为此 NPC 模型保存预设”覆盖。", values_obody_clear_models, get_obody_clear_models, set_obody_clear_models);

    tracing::info!("vi_body: registered 6 native Pause Menu > Mod Settings tabs (incl. Skin & Hair + OBody)");
}
