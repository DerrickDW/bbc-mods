//! Verified `game_scarlett_master.exe` (build `1.0.2.1`) RVAs, prologues, safe memory readers,
//! model-table lookups, protagonist detection, and bounded file logging.

#![allow(dead_code)]

use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

static START_TIME: OnceLock<Instant> = OnceLock::new();
static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static LOG_LINES: AtomicU32 = AtomicU32::new(0);
const MAX_LOG_LINES: u32 = 8000;

#[inline]
pub fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

#[inline]
pub fn now_ms() -> u64 {
    START_TIME.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn launcher_root_from_exe(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("native"))
    {
        dir.parent()
            .map(PathBuf::from)
            .or_else(|| Some(dir.to_path_buf()))
    } else {
        Some(dir.to_path_buf())
    }
}

pub fn launcher_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| launcher_root_from_exe(&exe))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn init_log() {
    let _ = START_TIME.get_or_init(Instant::now);
    let log_dir = launcher_root().join("logs");
    let _ = create_dir_all(&log_dir);
    if let Ok(f) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(log_dir.join("hair-face-swap.log"))
    {
        if let Ok(mut guard) = LOG_FILE.lock() {
            *guard = Some(f);
        }
    }
}

pub fn log(msg: &str) {
    if LOG_LINES.fetch_add(1, Ordering::Relaxed) >= MAX_LOG_LINES {
        return;
    }
    let line = format!("[{:>8} ms] {msg}\n", now_ms());
    if let Ok(mut guard) = LOG_FILE.lock() {
        if let Some(ref mut f) = *guard {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
    crate::sdk::host_log(&format!("hair_face_swap: {msg}"));
}

#[inline]
pub fn is_valid_ptr(p: usize) -> bool {
    (0x1_0000..=0x7FFF_FFFF_FFFF).contains(&p)
}

#[cfg(windows)]
#[inline]
pub fn rd<T: Copy>(addr: usize) -> Option<T> {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn ReadProcessMemory(
            h_process: *mut c_void,
            lp_base_address: *const c_void,
            lp_buffer: *mut c_void,
            n_size: usize,
            lp_number_of_bytes_read: *mut usize,
        ) -> i32;
    }

    if !is_valid_ptr(addr) {
        return None;
    }
    let mut val = std::mem::MaybeUninit::<T>::uninit();
    let mut read_bytes = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            val.as_mut_ptr() as *mut c_void,
            std::mem::size_of::<T>(),
            &mut read_bytes,
        )
    };
    if ok != 0 && read_bytes == std::mem::size_of::<T>() {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}

#[cfg(not(windows))]
#[inline]
pub fn rd<T: Copy>(_addr: usize) -> Option<T> {
    None
}

pub const fn joaat_lower(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        let mut b = s[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub const fn joaat_raw(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

// =================================================================================================
// Verified 1.0.2.1 RVAs & Prologues
// =================================================================================================

pub const RVA_EVERY_FRAME_STREAM: usize = 0x00C4_CE10;
pub const ENTRY_EVERY_FRAME_STREAM: &[u8] = &[
    0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x15, 0xDF, 0xD5, 0x08,
];
pub const RIP_REL_EVERY_FRAME_STREAM: &[usize] = &[7];

pub const RVA_DEFAULT_LOOK: usize = 0x05B5_6080;
pub const ENTRY_DEFAULT_LOOK: &[u8] = &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];

pub const RVA_REQUEST_LOOK_ASYNC: usize = 0x007A_0F90;
pub const ENTRY_REQUEST_LOOK_ASYNC: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];

pub const RVA_LOCK: usize = 0x0000_4B40;
pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const ENTRY_UNLOCK: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

pub const RVA_CLOTH_LOCK: usize = 0x0789_5AB8;
pub const RVA_REQ_ALLOC: usize = 0x01AD_8D40;
pub const RVA_REQ_RELEASE: usize = 0x01AD_8A70;
pub const RVA_REQ_CLEAR: usize = 0x0277_50B0;
pub const RVA_REQ_ADD_LOOK: usize = 0x0277_5560;
pub const RVA_REQ_GET: usize = 0x0277_2490;

pub const RVA_REQ_INIT: usize = 0x01AA_B2B0;
pub const RVA_REQ_ATTACH: usize = 0x01AD_8A60;
pub const RVA_REQ_REMOVE: usize = 0x0277_7040;
pub const RVA_REQ_ADD: usize = 0x01D8_E120;
pub const RVA_REQ_SUBMIT: usize = 0x0279_93D0;
pub const RVA_CB1_INVOKE: usize = 0x0279_9230;
pub const RVA_CB1_COPY: usize = 0x0236_C450;
pub const RVA_CB2_INVOKE: usize = 0x0279_9220;
pub const RVA_CB2_COPY: usize = 0x013B_41F0;
pub const RVA_CB_NOOP: usize = 0x0000_4380;

pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_PED_POOL: usize = 0x0ABB_6918;
pub const RVA_COMP_MUL: usize = 0x0ABB_EECC;
pub const RVA_COMP_TABLE: usize = 0x0ABB_EED8;
pub const RVA_COMP_POOL: usize = 0x0ABB_EEE8;

pub const RVA_ITEM_DEF: usize = 0x0006_5FB0;
pub const RVA_VARIANT_VALID: usize = 0x03E4_7940;
pub const RVA_GET_PED_COMP: usize = 0x00FE_83B0;
pub const RVA_GET_PED_FLAGS: usize = 0x04EF_6280;
pub const RVA_GET_REQ_INFO: usize = 0x04E5_9150;

pub const RVA_TEXT_LOOKUP: usize = 0x0375_D280;
pub const ENTRY_TEXT_LOOKUP: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
];

pub const RVA_UIAPP_MGR_PTR: usize = 0x0999_ABD8;
pub const RVA_UIAPP_IS_ACTIVE: usize = 0x0006_E5D0;
pub const SHOP_MENU_APP_HASH: u32 = 0x4CE0_2008;

// Model map constants (`CModelInfo`)
const RVA_MAP_COUNT: usize = 0x076D_5CD4;
const RVA_MAP_BUCKETS: usize = 0x076D_5CD8;
const RVA_IN_USE: usize = 0x076D_5CC0;
const RVA_RECORDS: usize = 0x076D_5C98;
const RVA_STRIDE: usize = 0x076D_5CA0;
const BUCKET_STRIDE: usize = 0x58;
const NO_MODEL: u32 = 0x003F_FFFF;

pub const ENT_MODEL_INFO_OFF: usize = 0x20;
pub const ENT_KIND_OFF: usize = 0x30;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_HANDLE_OFF: usize = 0x9C;
pub const MI_KEY64_OFF: usize = 0x60;
pub const MI_SPECIES_OFF: usize = 0x264;
pub const MI_GENDER_FLAGS_OFF: usize = 0x294;
pub const RECORD_WARDROBE_OFF: usize = 0x21C;

pub const LUCIA_MODEL_KEY: u64 = 0x6B13_B6B4_3F95_9856;
pub const JASON_MODEL_KEY: u64 = 0xFBF1_DAE4_1545_B75D;
pub const MANDY_MODEL_KEY: u64 = 0x9546_0BFD_B390_7738;
pub const VICKI_MODEL_KEY: u64 = 0x6307_3D1E_E4A0_783A;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protag {
    Lucia = 0,
    Jason = 1,
}

impl Protag {
    pub const ALL: [Protag; 2] = [Protag::Lucia, Protag::Jason];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn is_male(self) -> bool {
        matches!(self, Protag::Jason)
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Protag::Lucia => "Lucia",
            Protag::Jason => "Jason",
        }
    }

    #[inline]
    pub const fn key_name(self) -> &'static str {
        match self {
            Protag::Lucia => "lucia",
            Protag::Jason => "jason",
        }
    }

    #[inline]
    pub const fn model_key(self) -> u64 {
        match self {
            Protag::Lucia => LUCIA_MODEL_KEY,
            Protag::Jason => JASON_MODEL_KEY,
        }
    }

    #[inline]
    pub fn from_index(idx: usize) -> Self {
        if idx == 1 { Protag::Jason } else { Protag::Lucia }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PedGender {
    Female,
    Male,
    NonHumanoid,
}

impl PedGender {
    #[inline]
    pub const fn is_male(self) -> bool {
        matches!(self, PedGender::Male)
    }
}

pub fn player_ped() -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let p = rd::<usize>(b + RVA_PLAYER_PED)?;
    is_valid_ptr(p).then_some(p)
}

pub fn ped_model_key(ped: usize) -> Option<u64> {
    let mi = rd::<usize>(ped + ENT_MODEL_INFO_OFF)?;
    rd::<u64>(mi + MI_KEY64_OFF)
}

pub fn identify_protag(ped: usize) -> Option<Protag> {
    let key = ped_model_key(ped)?;
    match key {
        JASON_MODEL_KEY => Some(Protag::Jason),
        LUCIA_MODEL_KEY | MANDY_MODEL_KEY | VICKI_MODEL_KEY => Some(Protag::Lucia),
        _ => None,
    }
}

/// Resolves `(model_number, CBaseModelInfo*)` for a 64-bit `mm3_64` model key.
pub fn lookup_model(key: u64) -> Option<(u32, usize)> {
    let b = base();
    if b == 0 || key == 0 {
        return None;
    }
    let buckets = u64::from(rd::<u32>(b + RVA_MAP_COUNT)?);
    if buckets == 0 {
        return None;
    }
    let bucket = b + RVA_MAP_BUCKETS + (key % buckets) as usize * BUCKET_STRIDE;
    let entries = (rd::<u32>(bucket + 4)? as usize).min(1 << 20);
    let keys = rd::<usize>(bucket + 8)?;
    let numbers = rd::<usize>(bucket + 0x18)?;
    let idx = (0..entries).find(|&i| rd::<u64>(keys + i * 8) == Some(key))?;
    let number = rd::<u32>(numbers + idx * 4)? & NO_MODEL;
    if number == NO_MODEL {
        return None;
    }
    let in_use = rd::<usize>(b + RVA_IN_USE)?;
    if (rd::<u8>(in_use + (number >> 3) as usize)? >> (number & 7)) & 1 == 0 {
        return None;
    }
    let records = rd::<usize>(b + RVA_RECORDS)?;
    let stride = rd::<u32>(b + RVA_STRIDE)? as usize;
    let record = rd::<usize>(records + number as usize * stride)?;
    is_valid_ptr(record).then_some((number, record))
}

pub fn model_gender_and_wardrobe(record: usize) -> Option<(PedGender, u32)> {
    if !is_valid_ptr(record) {
        return None;
    }
    let species = rd::<u32>(record + MI_SPECIES_OFF).unwrap_or(1);
    if species != 0 && species != 0xF6A7_0676 {
        return Some((PedGender::NonHumanoid, 0));
    }
    let flags = rd::<u8>(record + MI_GENDER_FLAGS_OFF).unwrap_or(0);
    let gender = if (flags & 0x04) != 0 {
        PedGender::Male
    } else {
        PedGender::Female
    };
    let filed = rd::<u32>(record + RECORD_WARDROBE_OFF).unwrap_or(0);
    Some((gender, filed))
}

fn unpack_world_pos(ped: usize) -> Option<[f32; 3]> {
    let raw = rd::<[u32; 4]>(ped + ENT_POS_OFF)?;
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Some([lx + sx * 32.0, ly + sy * 32.0, z])
}

/// Returns `[player_ped]` plus any nearby same-protagonist Wardrobe preview clone ped (<= 25m)
/// so live face/hair edits inside Safehouse Wardrobe update both the player and the 3D preview ped.
pub fn target_peds_for_protag(player_ped: usize, protag: Protag) -> Vec<usize> {
    let mut out = vec![player_ped];
    let b = base();
    if b == 0 {
        return out;
    }
    let Some(pool) = rd::<usize>(b + RVA_PED_POOL) else {
        return out;
    };
    let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
        rd::<usize>(pool),
        rd::<u32>(pool + 8),
        rd::<u32>(pool + 0x0C),
        rd::<usize>(pool + 0x28),
        rd::<u32>(pool + 0x30),
    ) else {
        return out;
    };
    if !is_valid_ptr(items) || !is_valid_ptr(gen_ptr) || stride == 0 {
        return out;
    }
    let p0 = unpack_world_pos(player_ped);
    let n = (count as usize).min(2048);
    for idx in 0..n {
        let Some(g) = rd::<u32>(gen_ptr + idx * 4) else {
            continue;
        };
        if (mask & !g) != 0 {
            continue;
        }
        let ped = items + idx * (stride as usize);
        if ped == player_ped || rd::<u8>(ped + ENT_KIND_OFF) != Some(3) {
            continue;
        }
        let Some(k) = ped_model_key(ped) else {
            continue;
        };
        let same_rig = match protag {
            Protag::Jason => k == JASON_MODEL_KEY,
            Protag::Lucia => matches!(k, LUCIA_MODEL_KEY | MANDY_MODEL_KEY | VICKI_MODEL_KEY),
        };
        if !same_rig {
            continue;
        }
        let near = match (p0, unpack_world_pos(ped)) {
            (Some(a), Some(b_pos)) => {
                let dx = a[0] - b_pos[0];
                let dy = a[1] - b_pos[1];
                let dz = a[2] - b_pos[2];
                (dx * dx + dy * dy + dz * dz) <= 25.0 * 25.0
            }
            _ => true,
        };
        if near {
            out.push(ped);
        }
    }
    out
}

#[cfg(windows)]
pub fn is_shop_menu_active() -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(mgr) = rd::<usize>(b + RVA_UIAPP_MGR_PTR) else {
        return false;
    };
    if !is_valid_ptr(mgr) {
        return false;
    }
    let entries = rd::<usize>(mgr + 0x20).unwrap_or(0);
    let count = rd::<u16>(mgr + 0x28).unwrap_or(0);
    if !is_valid_ptr(entries) || count == 0 {
        return false;
    }
    let f: unsafe extern "win64" fn(usize, u16, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_UIAPP_IS_ACTIVE) };
    unsafe { f(entries, count, SHOP_MENU_APP_HASH) != 0 }
}

#[cfg(not(windows))]
pub fn is_shop_menu_active() -> bool {
    false
}
