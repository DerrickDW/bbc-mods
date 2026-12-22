//! Native GTA VI (`1.0.2.1`) ped worn-piece reader, `ItemDef` validator, and atomic composer.
//!
//! Pure piece-diff planning (`plan_swap_steps`) is platform-independent and covered by unit tests.

#![allow(dead_code)]

use crate::rva::{
    ENT_HANDLE_OFF, RVA_COMP_MUL, RVA_COMP_POOL, RVA_COMP_TABLE, base, is_valid_ptr, rd,
};
#[cfg(windows)]
use crate::rva::{
    RVA_CB_NOOP, RVA_CB1_COPY, RVA_CB1_INVOKE, RVA_CB2_COPY, RVA_CB2_INVOKE, RVA_GET_PED_COMP,
    RVA_GET_PED_FLAGS, RVA_GET_REQ_INFO, RVA_ITEM_DEF, RVA_PED_POOL, RVA_REQ_ADD, RVA_REQ_ALLOC,
    RVA_REQ_ATTACH, RVA_REQ_INIT, RVA_REQ_REMOVE, RVA_REQ_SUBMIT, RVA_VARIANT_VALID,
};

pub const BASE_VARIANT: u32 = 0x44E2_1C90; // joaat("base")

// Verified 1.0.2.1 slot hashes
pub const SLOT_HEADS: u32 = 0x378A_D10C;
pub const SLOT_EYES: u32 = 0xEA24_B45E;
pub const SLOT_TEETH: u32 = 0x96ED_AE5C;
pub const SLOT_TEETH_GRILLS: u32 = 0xB1B1_9590;
pub const SLOT_EYECAP: u32 = 0x6122_69E5;
pub const SLOT_EYECAPS: u32 = 0xF87B_A513;
pub const SLOT_BROWS: u32 = 0x7C50_AD43;
pub const SLOT_LASHES: u32 = 0x83A6_64E7;
pub const SLOT_SKINTONE: u32 = 0x2B7F_9BC8;

pub const SLOT_HAIR: u32 = 0x864B_03AE;
pub const SLOT_HAIRCOLOR: u32 = 0x83BC_550A;
pub const SLOT_HAIRACCESSORIES: u32 = 0x8325_8230;
pub const SLOT_BEARD: u32 = 0x44D2_709F;
pub const SLOT_BEARDCOLOR: u32 = 0x435C_1AA9;

// Rig tags (`ItemDef + 0x30/+0x38`, verified from `hair_makeup.rs`)
pub const TAG_KEY_RIG: u32 = 0x3A57_A0FC;
pub const TAG_RIG_FEMALE: u32 = 0x6D15_5A1B;
pub const TAG_RIG_MALE: u32 = 0x1C2B_2213;

// Stock fallback pieces preventing sticky NPC eyecaps/brows/lashes when switching faces
pub const ITEM_FR1_EYECAPS_STOCK: u32 = 0xADB2_06B7;
pub const ITEM_MR1_EYECAPS_STOCK: u32 = 0xBF43_D9DD;
pub const ITEM_LUCIA_BROWS_STOCK: u32 = 0x2E50_B2E8;
pub const ITEM_LUCIA_LASHES_STOCK: u32 = 0x5305_781B;
pub const ITEM_JASON_BROWS_STOCK: u32 = 0x025F_155A;
pub const ITEM_JASON_LASHES_STOCK: u32 = 0x5D08_BCE5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornPiece {
    pub item: u32,
    pub variant: u32,
    pub slot: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesiredPiece {
    pub item: u32,
    pub variant: u32,
    pub slot: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub item: u32,
    pub variant: u32,
    pub add: bool,
}

/// Computes the minimal atomic `Step` list needed to apply `desired` pieces and clear `clear_slots`
/// relative to what the ped is currently wearing (`current`), without ever touching unrelated slots
/// (clothes, body shape, accessories, etc.).
pub fn plan_swap_steps(
    current: &[WornPiece],
    desired: &[DesiredPiece],
    clear_slots: &[u32],
) -> Vec<Step> {
    let mut steps = Vec::new();

    // 1. Remove any currently-worn piece whose slot is explicitly cleared or being replaced by a
    //    different `(item, variant)`.
    for w in current {
        if w.item == 0 {
            continue;
        }
        if let Some(target) = desired.iter().find(|d| d.slot == w.slot) {
            let target_var = if target.variant == 0 {
                BASE_VARIANT
            } else {
                target.variant
            };
            let cur_var = if w.variant == 0 {
                BASE_VARIANT
            } else {
                w.variant
            };
            if w.item != target.item || cur_var != target_var {
                if !steps.iter().any(|s: &Step| !s.add && s.item == w.item) {
                    steps.push(Step {
                        item: w.item,
                        variant: cur_var,
                        add: false,
                    });
                }
            }
        } else if clear_slots.contains(&w.slot) {
            if !steps.iter().any(|s: &Step| !s.add && s.item == w.item) {
                steps.push(Step {
                    item: w.item,
                    variant: if w.variant == 0 {
                        BASE_VARIANT
                    } else {
                        w.variant
                    },
                    add: false,
                });
            }
        }
    }

    // 2. Add every desired piece not already worn with the exact same `(item, variant)`.
    for d in desired {
        if d.item == 0 {
            continue;
        }
        let want_var = if d.variant == 0 {
            BASE_VARIANT
        } else {
            d.variant
        };
        let already = current.iter().any(|w| {
            w.slot == d.slot
                && w.item == d.item
                && (if w.variant == 0 {
                    BASE_VARIANT
                } else {
                    w.variant
                }) == want_var
        });
        if !already {
            steps.push(Step {
                item: d.item,
                variant: want_var,
                add: true,
            });
        }
    }

    steps
}

#[cfg(windows)]
pub fn item_def_ptr(item: u32) -> Option<usize> {
    if item == 0 {
        return None;
    }
    let b = base();
    if b == 0 {
        return None;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_ITEM_DEF) };
    let def = f(0, item);
    is_valid_ptr(def).then_some(def)
}

#[cfg(not(windows))]
pub fn item_def_ptr(_item: u32) -> Option<usize> {
    None
}

pub fn item_def_exists(item: u32) -> bool {
    item_def_ptr(item).is_some()
}

pub fn item_def_slot(item: u32) -> Option<u32> {
    let def = item_def_ptr(item)?;
    rd::<u32>(def + 0x18)
}

#[cfg(windows)]
fn variant_valid(item: u32, variant: u32) -> bool {
    let b = base();
    if b == 0 || item == 0 || variant == 0 {
        return false;
    }
    let f: extern "win64" fn(u8, u32, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_VARIANT_VALID) };
    f(0, item, variant) != 0
}

#[cfg(not(windows))]
fn variant_valid(_item: u32, _variant: u32) -> bool {
    false
}

fn item_def_variants(mut item: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let count = rd::<i32>(def + 0x0C).unwrap_or(0);
        let ptr = rd::<usize>(def + 0x10).unwrap_or(0);
        if count > 0 && is_valid_ptr(ptr) {
            for i in 0..(count as usize).min(64) {
                if let Some(vh) = rd::<u32>(ptr + i * 0xB8) {
                    if vh != 0 && !out.contains(&vh) {
                        out.push(vh);
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        let parent = rd::<u32>(def + 0x04).unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    out
}

/// Resolves a guaranteed-valid variant hash for `item`.
pub fn resolve_valid_variant(item: u32, preferred: u32) -> Option<u32> {
    if preferred != 0 && variant_valid(item, preferred) {
        return Some(preferred);
    }
    if variant_valid(item, BASE_VARIANT) {
        return Some(BASE_VARIANT);
    }
    item_def_variants(item).into_iter().next()
}

/// Inspects `TAG_KEY_RIG` (`0x3A57_A0FC`) on `item` (walking parent up to depth 5).
/// Returns `(found_rig_tag, has_female_fr1, has_male_mr1)`.
pub fn item_def_rig_strict(mut item: u32) -> (bool, bool, bool) {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tag_count = rd::<u16>(def + 0x38).unwrap_or(0) as usize;
        let tags_ptr = rd::<usize>(def + 0x30).unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = rd::<u32>(entry).unwrap_or(0);
                if key == TAG_KEY_RIG {
                    let val_count = rd::<u32>(entry + 0x0C).unwrap_or(0) as usize;
                    let vals_ptr = rd::<usize>(entry + 0x10).unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        let mut has_f = false;
                        let mut has_m = false;
                        for j in 0..val_count {
                            if let Some(v) = rd::<u32>(vals_ptr + j * 4) {
                                if v == TAG_RIG_FEMALE {
                                    has_f = true;
                                } else if v == TAG_RIG_MALE {
                                    has_m = true;
                                }
                            }
                        }
                        return (true, has_f, has_m);
                    }
                }
            }
        }
        let parent = rd::<u32>(def + 0x04).unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    (false, false, false)
}

/// Reads every currently worn piece from a ped's `CPedVariation` component (`+0x160` count, `+0x168` pages).
pub fn worn(ped: usize) -> Vec<WornPiece> {
    let b = base();
    let mut out = Vec::new();
    if b == 0 || !is_valid_ptr(ped) {
        return out;
    }
    let Some(handle) = rd::<u32>(ped + ENT_HANDLE_OFF) else {
        return out;
    };
    if (handle & 0x3E_0000) != 0x6_0000 {
        return out;
    }
    let (Some(mul), Some(table), Some(pool)) = (
        rd::<u32>(b + RVA_COMP_MUL),
        rd::<usize>(b + RVA_COMP_TABLE),
        rd::<usize>(b + RVA_COMP_POOL),
    ) else {
        return out;
    };
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let Some(e) = rd::<u16>(table + idx * 2).filter(|&e| e != 0xFFFF) else {
        return out;
    };
    let (Some(stride), Some(first)) = (rd::<u64>(pool + 0x78), rd::<u64>(pool + 0x70)) else {
        return out;
    };
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    if !is_valid_ptr(v) {
        return out;
    }
    let count = rd::<u32>(v + 0x160).unwrap_or(0).min(400) as usize;
    for i in 0..count {
        let Some(page) = rd::<usize>(v + 0x168 + (i / 3) * 8) else {
            break;
        };
        let Some(item) = rd::<usize>(page + (i % 3) * 0x28 + 8) else {
            continue;
        };
        if let Some(w) = rd::<[u32; 4]>(item) {
            out.push(WornPiece {
                item: w[0],
                variant: w[1],
                slot: w[3],
            });
        }
    }
    out
}

/// Applies removals and additions in ONE atomic game clothing request (verified 1.0.2.1 sequence).
/// Must be called on a script thread while holding `RVA_NATIVES_LOCK`.
#[cfg(windows)]
pub fn put_pieces_atomic(ped: usize, steps: &[Step]) -> Result<(), u8> {
    if steps.is_empty() {
        return Ok(());
    }
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    let Some(ped_handle) = rd::<u32>(ped + ENT_HANDLE_OFF) else {
        return Err(1);
    };
    unsafe {
        let get_comp: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_COMP);
        let comp = get_comp(ped_handle);
        if comp < 0x1_0000 {
            return Err(2);
        }
        let get_flags: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_FLAGS);
        let fl = get_flags(ped_handle);
        if fl >= 0x1_0000 {
            let b94 = rd::<u8>(fl + 0x94).unwrap_or(0);
            let b120 = rd::<u8>(fl + 0x120).unwrap_or(0);
            if (b94 & 0x80) != 0 || (b120 & 0x80) != 0 {
                return Err(3);
            }
        }
        let get_info: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_REQ_INFO);
        let info = get_info(ped_handle);
        if info < 0x1_0000 {
            return Err(5);
        }
        let req_flags = rd::<u8>(info + 0x2A).unwrap_or(0);

        let pool = rd::<usize>(b + RVA_PED_POOL).unwrap_or(0);
        if pool < 0x1_0000 {
            return Err(6);
        }
        let (Some(pool_base), Some(pool_stride), Some(pool_flags)) = (
            rd::<usize>(pool),
            rd::<u32>(pool + 0x08),
            rd::<usize>(pool + 0x28),
        ) else {
            return Err(6);
        };
        if pool_stride == 0 || ped < pool_base || pool_flags < 0x1_0000 {
            return Err(6);
        }
        let idx = (ped - pool_base) / (pool_stride as usize);
        let Some(slot_word) = rd::<u32>(pool_flags + idx * 4) else {
            return Err(6);
        };
        let guid = (slot_word & 0x07FE_0000) | ((idx as u32) & 0x1_FFFF);

        let req_alloc: extern "win64" fn(*mut u32, *mut [u8; 24], u8) =
            std::mem::transmute(b + RVA_REQ_ALLOC);
        let req_init: extern "win64" fn(u32) = std::mem::transmute(b + RVA_REQ_INIT);
        let req_attach: extern "win64" fn(usize, u32) = std::mem::transmute(b + RVA_REQ_ATTACH);
        let req_remove: extern "win64" fn(u32, u32) = std::mem::transmute(b + RVA_REQ_REMOVE);
        let req_add: extern "win64" fn(*const [u32; 2], u32, u32, u32) =
            std::mem::transmute(b + RVA_REQ_ADD);
        let req_submit: extern "win64" fn(u32, u8, *const [usize; 4], *const [usize; 4]) =
            std::mem::transmute(b + RVA_REQ_SUBMIT);

        let mut req_id = 0xFFFF_FFFFu32;
        let mut tmp = [0u8; 24];
        req_alloc(&mut req_id, &mut tmp, req_flags);
        if (req_id as u16) == 0xFFFF {
            return Err(7);
        }
        req_init(req_id);
        req_attach(ped, req_id);
        for s in steps.iter().filter(|s| !s.add) {
            req_remove(s.item, req_id);
        }
        for s in steps.iter().filter(|s| s.add) {
            let var = if s.variant == 0 {
                BASE_VARIANT
            } else {
                s.variant
            };
            let pair = [s.item, var];
            req_add(&pair, req_id, 0, 0);
        }

        let ctx1: [u32; 2] = [guid, req_id];
        let ctx2: u32 = req_id;
        let cb1: [usize; 4] = [
            ctx1.as_ptr() as usize,
            b + RVA_CB1_INVOKE,
            b + RVA_CB1_COPY,
            b + RVA_CB_NOOP,
        ];
        let cb2: [usize; 4] = [
            (&ctx2 as *const u32) as usize,
            b + RVA_CB2_INVOKE,
            b + RVA_CB2_COPY,
            b + RVA_CB_NOOP,
        ];
        req_submit(req_id, 1, &cb1, &cb2);
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn put_pieces_atomic(_ped: usize, _steps: &[Step]) -> Result<(), u8> {
    Ok(())
}
