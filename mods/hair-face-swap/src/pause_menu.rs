//! Pause Menu > Mod Settings > "Hair & Face Swap" integration via `bbc_mods.dll` C-ABI SDK.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::persist::{BeardSource, FaceGroup, HairSource};
use crate::rva::{self, Protag};
use crate::sdk::{self, CValuesPush};
use crate::swap_engine;

const GROUP: &str = "Hair & Face Swap";

/// Currently selected protagonist in the Pause Menu (`0` = Lucia, `1` = Jason).
static EDIT_PROTAG: AtomicU8 = AtomicU8::new(0);

fn current_edit_protag() -> Protag {
    Protag::from_index(EDIT_PROTAG.load(Ordering::Acquire) as usize)
}

pub fn sync_edit_protag_to_player() {
    if let Some(ped) = rva::player_ped() {
        if let Some(p) = rva::identify_protag(ped) {
            EDIT_PROTAG.store(p.index() as u8, Ordering::Release);
        }
    }
}

#[inline]
fn push_str(ctx: *mut c_void, push: CValuesPush, s: &str) {
    push(ctx, s.as_ptr(), s.len());
}

extern "C" fn get_enabled() -> bool {
    swap_engine::is_enabled()
}
extern "C" fn set_enabled(on: bool) {
    swap_engine::set_enabled(on);
}

extern "C" fn get_persist() -> bool {
    swap_engine::is_persist_enabled()
}
extern "C" fn set_persist(on: bool) {
    swap_engine::set_persist_enabled(on);
}

extern "C" fn values_protag(ctx: *mut c_void, push: CValuesPush) {
    for p in Protag::ALL {
        push_str(ctx, push, p.label());
    }
}
extern "C" fn get_protag() -> usize {
    EDIT_PROTAG.load(Ordering::Acquire) as usize
}
extern "C" fn set_protag(i: usize) {
    EDIT_PROTAG.store(Protag::from_index(i).index() as u8, Ordering::Release);
}

extern "C" fn values_face_group(ctx: *mut c_void, push: CValuesPush) {
    for g in FaceGroup::ALL {
        push_str(ctx, push, g.label());
    }
}
extern "C" fn get_face_group() -> usize {
    swap_engine::config_for(current_edit_protag())
        .face_group
        .index()
}
extern "C" fn set_face_group(i: usize) {
    swap_engine::set_face_group(current_edit_protag(), FaceGroup::from_index(i));
}

extern "C" fn values_face(ctx: *mut c_void, push: CValuesPush) {
    for lbl in swap_engine::face_labels(current_edit_protag()) {
        push_str(ctx, push, &lbl);
    }
}
extern "C" fn get_face() -> usize {
    swap_engine::current_face_index(current_edit_protag())
}
extern "C" fn set_face(i: usize) {
    swap_engine::select_face_index(current_edit_protag(), i);
}

extern "C" fn values_hair_source(ctx: *mut c_void, push: CValuesPush) {
    for s in HairSource::ALL {
        push_str(ctx, push, s.label());
    }
}
extern "C" fn get_hair_source() -> usize {
    swap_engine::config_for(current_edit_protag())
        .hair_source
        .index()
}
extern "C" fn set_hair_source(i: usize) {
    swap_engine::set_hair_source(current_edit_protag(), HairSource::from_index(i));
}

extern "C" fn values_hair(ctx: *mut c_void, push: CValuesPush) {
    for lbl in swap_engine::hair_labels(current_edit_protag()) {
        push_str(ctx, push, &lbl);
    }
}
extern "C" fn get_hair() -> usize {
    swap_engine::current_hair_index(current_edit_protag())
}
extern "C" fn set_hair(i: usize) {
    swap_engine::select_hair_index(current_edit_protag(), i);
}

extern "C" fn values_hair_color(ctx: *mut c_void, push: CValuesPush) {
    for lbl in swap_engine::hair_color_labels(current_edit_protag()) {
        push_str(ctx, push, &lbl);
    }
}
extern "C" fn get_hair_color() -> usize {
    swap_engine::current_hair_color_index(current_edit_protag())
}
extern "C" fn set_hair_color(i: usize) {
    swap_engine::select_hair_color_index(current_edit_protag(), i);
}

extern "C" fn values_beard_source(ctx: *mut c_void, push: CValuesPush) {
    for s in BeardSource::ALL {
        push_str(ctx, push, s.label());
    }
}
extern "C" fn get_beard_source() -> usize {
    swap_engine::config_for(Protag::Jason).beard_source.index()
}
extern "C" fn set_beard_source(i: usize) {
    swap_engine::set_beard_source(BeardSource::from_index(i));
}

extern "C" fn values_beard(ctx: *mut c_void, push: CValuesPush) {
    for lbl in swap_engine::beard_labels() {
        push_str(ctx, push, &lbl);
    }
}
extern "C" fn get_beard() -> usize {
    swap_engine::current_beard_index()
}
extern "C" fn set_beard(i: usize) {
    swap_engine::select_beard_index(i);
}

extern "C" fn values_beard_color(ctx: *mut c_void, push: CValuesPush) {
    for lbl in swap_engine::beard_color_labels() {
        push_str(ctx, push, &lbl);
    }
}
extern "C" fn get_beard_color() -> usize {
    swap_engine::current_beard_color_index()
}
extern "C" fn set_beard_color(i: usize) {
    swap_engine::select_beard_color_index(i);
}

extern "C" fn get_auto_skin() -> bool {
    swap_engine::config_for(current_edit_protag()).auto_skin_tone
}
extern "C" fn set_auto_skin(on: bool) {
    swap_engine::set_auto_skin_tone(current_edit_protag(), on);
}

extern "C" fn values_reset(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "Keep Current");
    push_str(ctx, push, "Reset to Stock Now");
}
extern "C" fn get_reset() -> usize {
    0
}
extern "C" fn set_reset(i: usize) {
    if i == 1 {
        swap_engine::reset_protag_to_stock(current_edit_protag());
    }
}

pub fn register_mod_settings() {
    sdk::register_switch(
        GROUP,
        "hair_face_swap.enabled",
        "Enable Hair & Face Swap",
        "Apply custom NPC faces and Save Garage hairstyles live in memory without modifying save files.",
        get_enabled,
        set_enabled,
    );
    sdk::register_switch(
        GROUP,
        "hair_face_swap.persist",
        "Persist Across Reloads",
        "Automatically re-apply your saved hair-face-swap.ini selections after loading a save, sleeping, or showering.",
        get_persist,
        set_persist,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.protag",
        "Edit Character",
        "Choose whether the controls below edit Lucia or Jason.",
        values_protag,
        get_protag,
        set_protag,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.face_group",
        "Face Group",
        "Filter the 1,300+ NPC faces into Stock, Story Cast, or alphabetical Locals buckets.",
        values_face_group,
        get_face_group,
        set_face_group,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.face",
        "Character Face",
        "Swap head, eyes, brows, and lashes from any same-rig NPC in the selected Face Group.",
        values_face,
        get_face,
        set_face,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.hair_source",
        "Hair Source",
        "Choose Stock, Story Hairstyles, Barber Hairstyles, or Cast/Local NPC Hair.",
        values_hair_source,
        get_hair_source,
        set_hair_source,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.hair",
        "Hairstyle",
        "Select a hairstyle from the chosen Hair Source (live preview, zero save edits).",
        values_hair,
        get_hair,
        set_hair,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.hair_color",
        "Hair Color",
        "Override hair color with any named Save Garage barber or story shade, or keep Donor Default.",
        values_hair_color,
        get_hair_color,
        set_hair_color,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.jason_beard_source",
        "Jason Facial Hair Source",
        "Choose Stock, Story Beards, or Barber Beards for Jason.",
        values_beard_source,
        get_beard_source,
        set_beard_source,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.jason_beard",
        "Jason Facial Hair",
        "Select a beard or stubble style for Jason.",
        values_beard,
        get_beard,
        set_beard,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.jason_beard_color",
        "Jason Facial Hair Color",
        "Override Jason's beard color.",
        values_beard_color,
        get_beard_color,
        set_beard_color,
    );
    sdk::register_switch(
        GROUP,
        "hair_face_swap.auto_skin",
        "Auto-Match Face Skin Tone",
        "Automatically apply the swapped NPC's native skin tone so the neck blends cleanly.",
        get_auto_skin,
        set_auto_skin,
    );
    sdk::register_choice(
        GROUP,
        "hair_face_swap.reset",
        "Reset Character",
        "Select 'Reset to Stock Now' to immediately restore the edited character's original face and hair.",
        values_reset,
        get_reset,
        set_reset,
    );
}
