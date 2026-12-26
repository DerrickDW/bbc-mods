//! Undress mod, step 1: a LOG-ONLY build (BBC_UNDRESS_LOG=1). Changes nothing in the game.
//!
//! Writes `<folder>\logs\undress-log.txt`:
//! - every call (first 300 per function, then every 50th) of the functions that touch the script UI datastore, the
//!   named-root constructor and the clothing take-off / put-on functions, with their arguments and caller;
//! - every game-script command (a caller of the natives lock) the first time it runs, with the time;
//! - the player's worn clothing list (piece, slot, item, variant, outfit) every time it changes.
//!
//! Every hook only records and then runs the original function unchanged (a stub saves all argument registers,
//! calls `probe_entry`, restores them and jumps to the original). Reads of game memory go through
//! ReadProcessMemory, so a stale pointer gives a failed read, never a crash.

use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// (name, RVA, entry bytes, RIP-relative displacement offsets inside the entry bytes).
const PROBES: &[(&str, usize, &[u8], &[usize])] = &[
    ("ds_14193cf40", 0x0193CF40, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_141a5e1e0", 0x01A5E1E0, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_141bc3460", 0x01BC3460, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("ds_141c092d0", 0x01C092D0, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("ds_14238f510", 0x0238F510, &[0x56, 0x48, 0x83, 0xEC, 0x30], &[]),
    ("ds_14238f560", 0x0238F560, &[0x56, 0x57, 0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00], &[]),
    ("ds_14238f5a0", 0x0238F5A0, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_14238f610", 0x0238F610, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_14238f690", 0x0238F690, &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x83, 0x3D, 0xE4, 0x52, 0xA9, 0x07, 0x00], &[7]),
    ("ds_1427d5240", 0x027D5240, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_1427d5740", 0x027D5740, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_1444ce6f0", 0x044CE6F0, &[0x41, 0x56, 0x56, 0x57, 0x55], &[]),
    ("ds_1444f90d0", 0x044F90D0, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_1444f93b0", 0x044F93B0, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], &[]),
    ("ds_145808f10", 0x05808F10, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("ds_145842fa0", 0x05842FA0, &[0x56, 0x48, 0x83, 0xEC, 0x40], &[]),
    ("ds_145b69d80", 0x05B69D80, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("root_ctor", 0x059F7270, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38], &[]),
    ("take_off_slot_safe", 0x02F7BDC0, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], &[]),
    ("take_off_slot", 0x027AB680, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], &[]),
    ("put_piece", 0x03850C10, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("strip_slots", 0x027AB720, &[0x41, 0x56, 0x56, 0x57, 0x55], &[]),
    ("remove_hash", 0x019E50C0, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28], &[]),
    ("rebuild", 0x02798B60, &[0x55, 0x41, 0x57, 0x41, 0x56], &[]),
    // Run 1 (12-07 10:09) saw none of the above change clothes: the request path and the lower-level adds/removes too.
    ("req_alloc", 0x01AD8D40, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], &[]),
    ("req_attach", 0x01AD8E10, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("req_submit", 0x027993D0, &[0x41, 0x56, 0x56, 0x57, 0x53], &[]),
    ("req_add", 0x01D8E120, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("req_remove", 0x02777040, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], &[]),
    ("v_add_slot", 0x03998620, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], &[]),
    ("v_strip", 0x03998880, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], &[]),
    ("add_hash", 0x027AB6C0, &[0x41, 0x56, 0x56, 0x57, 0x55], &[]),
    ("remove_hash2", 0x027AB790, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], &[]),
    ("pending_remove", 0x02F7BE60, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("preset_apply", 0x01AD8510, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("rebuild_tail", 0x027783C0, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("is_slot_worn", 0x00329F40, &[0x56, 0x48, 0x83, 0xEC, 0x20], &[]),
    // helper-G: the hat's take-off/put-on path (script commands' request path).
    ("add_resolve", 0x02772770, &[0x55, 0x41, 0x57, 0x41, 0x56], &[]),
    ("list_commit", 0x02773C10, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("req_apply", 0x02795BD0, &[0x41, 0x56, 0x56, 0x57, 0x53], &[]),
    // helper-F: the wheel's UI messages and the clothing script commands' implementations.
    ("ui_event", 0x056B6B10, &[0x41, 0x56, 0x56, 0x57, 0x53], &[]),
    ("ui_reply", 0x0230C540, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40], &[]),
    ("ui_x", 0x059151A0, &[0x56, 0x48, 0x83, 0xEC, 0x20], &[]),
    ("worn_query", 0x03EB12B0, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30], &[]),
    ("put_on_native", 0x03EB3960, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40], &[]),
    ("take_off_commit", 0x03EB4230, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    // helper-H: how the script describes its data to the UI (types, members, bound roots).
    ("bind_root", 0x059D4340, &[0x41, 0x57, 0x41, 0x56, 0x56], &[]),
    ("type_add_member", 0x0133BC10, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54], &[]),
    ("type_begin", 0x020F41D0, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28], &[]),
    ("type_end", 0x044D15C0, &[0x56, 0x48, 0x83, 0xEC, 0x20], &[]),
    // helper-I: the merge of requests and the script's apply step.
    ("req_merge", 0x027A4E60, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], &[]),
    ("apply_native", 0x03EB9110, &[0x41, 0x56, 0x56, 0x57, 0x53], &[]),
];
const MAX_PROBES: usize = 64;
const STUB_STRIDE: usize = 128;

// Worn list (council/undress/helper-A.md, VERIFIED handle lookup 0x1450a16e0).
const PLAYER_PED_RVA: usize = 0x0AB5_6E38;
const COMP_MUL_RVA: usize = 0x0ABB_EECC;
const COMP_TABLE_RVA: usize = 0x0ABB_EED8;
const COMP_POOL_RVA: usize = 0x0ABB_EEE8;

static BASE: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static UNDRESS_ORIGS: [AtomicUsize; MAX_PROBES + 1] = [const { AtomicUsize::new(0) }; MAX_PROBES + 1];
static CALLS: [AtomicU32; MAX_PROBES] = [const { AtomicU32::new(0) }; MAX_PROBES];
static WINDOW: [AtomicU32; MAX_PROBES] = [const { AtomicU32::new(u32::MAX) }; MAX_PROBES];
static IN_WINDOW: [AtomicU32; MAX_PROBES] = [const { AtomicU32::new(0) }; MAX_PROBES];
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WRITTEN: AtomicU64 = AtomicU64::new(0);
const MAX_LINES: u64 = 400_000;
static CLOCK: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetCurrentThreadId() -> u32;
    fn ReadProcessMemory(process: isize, address: *const u8, buffer: *mut u8, size: usize, read: *mut usize) -> i32;
}

unsafe extern "C" {
    fn undress_stubs();
}

macro_rules! stubs {
    ($($n:literal),*) => {
        std::arch::global_asm!(
            ".globl undress_stubs",
            ".p2align 7",
            "undress_stubs:",
            $(
                concat!(".p2align 7"),
                "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
                "sub rsp, 0x60",
                "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
                "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
                concat!("mov ecx, ", $n),
                "lea rdx, [rsp + 0x20]",
                "call {probe}",
                "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
                "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
                "add rsp, 0x60",
                "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
                concat!("jmp qword ptr [rip + UNDRESS_ORIGS + ", $n, "*8]"),
            )*
            probe = sym probe_entry,
        );
    };
}
stubs!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33,
    34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51
);

pub(crate) fn ms() -> u128 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis()
}

pub(crate) fn log(line: String) {
    if WRITTEN.fetch_add(1, Ordering::Relaxed) >= MAX_LINES {
        return;
    }
    LINES.lock().unwrap_or_else(|e| e.into_inner()).push(line);
}

pub(crate) fn read<T: Copy + Default>(at: usize) -> Option<T> {
    if at < 0x10000 || at > 0x7FFF_FFFF_FFFF {
        return None;
    }
    let mut v = T::default();
    let mut got = 0usize;
    // SAFETY: ReadProcessMemory checks the source range itself and fails instead of faulting.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), at as *const u8, &mut v as *mut T as *mut u8, size_of::<T>(), &mut got)
    };
    (ok != 0 && got == size_of::<T>()).then_some(v)
}

fn rel(a: usize) -> String {
    let base = BASE.load(Ordering::Relaxed);
    if a >= base && a < base + 0x0C00_0000 { format!("title+{:#x}", a - base) } else { format!("{a:#x}") }
}

/// A value as it may be meant: raw, and if it points somewhere readable, its first 16 bytes.
fn arg(v: u64) -> String {
    match read::<[u32; 4]>(v as usize) {
        Some(w) => format!("{v:#x}->[{:08x} {:08x} {:08x} {:08x}]", w[0], w[1], w[2], w[3]),
        None => format!("{v:#x}"),
    }
}

extern "C" fn probe_entry(id: u32, frame: *const u8) {
    let id = id as usize;
    // Run 3 (helper-H): arm the script-command capture only on refreshes of the wheel's data root, and dump the
    // root/tile memory the script hands the UI, so the WeaponWheelRoot member layout and ItemSlots show up.
    let (rdx, r8) = unsafe { (*(frame.add(0x68) as *const u64), *(frame.add(0x60) as *const u64)) };
    let name = PROBES[id].0;
    let is_ui_refresh = matches!(name, "ui_event" | "ui_reply");
    let root_hash_now = if is_ui_refresh { read::<u32>(rdx as usize).unwrap_or(0) } else { 0 };
    let wheel_key = is_ui_refresh && root_hash_now == WHEEL_ROOT;
    if wheel_key {
        // The undress mod's Clothing tile in the loadout wheel (records only; its tick acts).
        crate::undress::on_wheel_refresh(name == "ui_reply", r8 as usize);
    } else if is_ui_refresh && root_hash_now == crate::wardrobe::SHOP_ROOT {
        crate::wardrobe::on_shop_refresh(name == "ui_reply", r8 as usize);
    }
    if !LOG_ON.load(Ordering::Relaxed) {
        return;
    }
    if wheel_key {
        // Tiles: the whole-object refresh (ui_reply) is called with a tile object whose first qword is its type
        // (run 2: 0x1D1AA66940 / 0x1D1AB082D8). Root fields: ui_event's r8 points into the root.
        if PROBES[id].0 == "ui_reply" {
            if read::<u64>(r8 as usize).is_some_and(|t| t >> 32 == 0x1D) {
                let mut tiles = TILES.lock().unwrap_or_else(|e| e.into_inner());
                if !tiles.contains(&(r8 as usize)) && tiles.len() < 256 {
                    tiles.push(r8 as usize);
                }
            }
        } else {
            find_tile_lists(r8 as usize);
        }
        CAPTURE_UNTIL.store(ms() as u64 + 10_000, Ordering::Relaxed);
        if DUMPS.fetch_add(1, Ordering::Relaxed) < 600 {
            let (from, len) = if PROBES[id].0 == "ui_reply" { (r8 as usize, 0x200) } else { ((r8 as usize).wrapping_sub(0x40), 0x180) };
            dump(PROBES[id].0, from, len);
        }
    }
    if PROBES[id].0 == "list_commit" && DUMPS.fetch_add(1, Ordering::Relaxed) < 600 {
        // rdx = {u32 cap, u32 count, u32* ids}: the requests merged into the commit (helper-I).
        if let Some(ids) = read::<usize>(rdx as usize + 8) {
            dump("list_commit ids", ids, 0x20);
        }
    }
    if PROBES[id].0 == "bind_root" && DUMPS.fetch_add(1, Ordering::Relaxed) < 600 {
        let (rcx, r9) = unsafe { (*(frame.add(0x70) as *const u64), *(frame.add(0x58) as *const u64)) };
        for (n, v) in [("rcx", rcx), ("rdx", rdx), ("r8", r8), ("r9", r9)] {
            dump(&format!("bind_root {n}"), v as usize, 0x100);
        }
    }
    let n = CALLS[id].fetch_add(1, Ordering::Relaxed);
    // Up to 200 calls of each function in every 10-second window, so a burst while loading (every NPC getting
    // dressed) does not use up the budget before the player's own change later in the run.
    let window = (ms() / 10_000) as u32;
    if WINDOW[id].swap(window, Ordering::Relaxed) != window {
        IN_WINDOW[id].store(0, Ordering::Relaxed);
    }
    let registration = matches!(PROBES[id].0, "bind_root" | "type_add_member" | "type_begin" | "type_end");
    if !registration && IN_WINDOW[id].fetch_add(1, Ordering::Relaxed) >= 200 {
        return;
    }
    // SAFETY: `frame` is the stub's own save area (see the stub layout above), read-only.
    let (x, g, ret, s5, s6) = unsafe {
        let x: [f32; 4] = [0, 1, 2, 3].map(|i| *(frame.add(i * 16) as *const f32));
        let g: [u64; 4] = [0x70, 0x68, 0x60, 0x58].map(|o| *(frame.add(o) as *const u64)); // rcx rdx r8 r9
        let ret = *(frame.add(0x78) as *const usize);
        (x, g, ret, *(frame.add(0xA0) as *const u64), *(frame.add(0xA8) as *const u64))
    };
    let tid = unsafe { GetCurrentThreadId() };
    log(format!(
        "{} t{} CALL {} #{} from {} rcx={} rdx={} r8={} r9={} s5={:#x} s6={:#x} xmm0-3=[{} {} {} {}]",
        ms(),
        tid,
        PROBES[id].0,
        n,
        rel(ret),
        arg(g[0]),
        arg(g[1]),
        arg(g[2]),
        arg(g[3]),
        s5,
        s6,
        x[0],
        x[1],
        x[2],
        x[3]
    ));
}

/// While the wheel is in use (armed by the worn-slot query 0x143EB12B0 and the UI event 0x1456B6B10, helper-F), every
/// script command is logged with its first six arguments, so the one writing the ITEMS rows shows up.
static CAPTURE_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Case-kept joaat("WeaponWheelRoot"): the wheel's UI data root (run 2, helper-H).
const WHEEL_ROOT: u32 = 0xaae9_639c;
static DUMPS: AtomicU32 = AtomicU32::new(0);

/// Wheel tile objects seen so far (addresses of the ITEMS tiles the script refreshes).
static TILES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static LAST_FIND: AtomicU64 = AtomicU64::new(0);
static FINDS: AtomicU32 = AtomicU32::new(0);

/// Where the list of ITEMS tiles lives: search the wheel root around a refreshed field, and every object one pointer
/// away from it, for pointers to the known tiles; log each hit with the words around it (count / capacity).
fn find_tile_lists(field: usize) {
    let now = ms() as u64;
    if now.saturating_sub(LAST_FIND.load(Ordering::Relaxed)) < 1500 || FINDS.fetch_add(1, Ordering::Relaxed) >= 40 {
        return;
    }
    LAST_FIND.store(now, Ordering::Relaxed);
    let tiles = TILES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if tiles.is_empty() {
        log(format!("{} TILEFIND around {field:#x}: no tiles known yet", ms()));
        return;
    }
    let is_tile = |v: u64| tiles.contains(&(v as usize));
    let scan = |from: usize, len: usize| -> Option<Vec<u64>> {
        let mut buf = vec![0u8; len];
        let mut got = 0usize;
        // SAFETY: ReadProcessMemory checks the range.
        let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), from as *const u8, buf.as_mut_ptr(), len, &mut got) } != 0;
        ok.then(|| buf.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8]))).collect())
    };
    let start = field.saturating_sub(0x400) & !7;
    let Some(words) = scan(start, 0x800) else {
        log(format!("{} TILEFIND around {field:#x}: unreadable", ms()));
        return;
    };
    let mut hits = 0;
    let around = |w: &[u64], i: usize| -> String {
        w[i.saturating_sub(3)..(i + 4).min(w.len())].iter().map(|v| format!("{v:x}")).collect::<Vec<_>>().join(" ")
    };
    for (i, &v) in words.iter().enumerate() {
        let at = start + i * 8;
        if is_tile(v) {
            hits += 1;
            log(format!("{} TILEFIND direct ref at {at:#x} (field{:+#x}) -> tile {v:#x} | {}", ms(), at as i64 - field as i64, around(&words, i)));
        } else if (0x1_0000_0000..0x7FFF_FFFF_0000).contains(&v)
            && let Some(inner) = scan(v as usize, 0x400)
        {
            let refs: Vec<usize> = inner.iter().enumerate().filter(|(_, x)| is_tile(**x)).map(|(j, _)| j).collect();
            if !refs.is_empty() {
                hits += 1;
                log(format!(
                    "{} TILEFIND list at {v:#x} (pointer stored at {at:#x}, field{:+#x}; words before ptr: {}): {} tile refs at word offsets {:?}; head: {}",
                    ms(),
                    at as i64 - field as i64,
                    around(&words, i),
                    refs.len(),
                    refs,
                    inner[..8.min(inner.len())].iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" ")
                ));
                dump("tile list", v as usize, 0x100);
            }
        }
    }
    log(format!("{} TILEFIND around {field:#x}: {hits} hit(s), {} tiles known", ms(), tiles.len()));
}

/// `len` bytes at `from` as hex lines of 32 bytes, if readable.
fn dump(what: &str, from: usize, len: usize) {
    let mut buf = vec![0u8; len];
    let mut got = 0usize;
    // SAFETY: ReadProcessMemory checks the range and fails instead of faulting.
    let ok = from > 0x10000
        && unsafe { ReadProcessMemory(GetCurrentProcess(), from as *const u8, buf.as_mut_ptr(), len, &mut got) } != 0;
    if !ok {
        log(format!("{} DUMP {what} {from:#x} unreadable", ms()));
        return;
    }
    log(format!("{} DUMP {what} {from:#x} {len:#x} bytes", ms()));
    for (i, chunk) in buf.chunks(32).enumerate() {
        let words: Vec<String> = chunk.chunks(4).map(|w| format!("{:08x}", u32::from_le_bytes([w[0], w[1], w[2], w[3]]))).collect();
        log(format!("  +{:03x} {}", i * 32, words.join(" ")));
    }
}
extern "C" fn script_frame() {
    crate::undress::tick();
    crate::wardrobe::tick();
}

/// The player's worn list as text lines, or None when it cannot be read now.
fn worn(base: usize) -> Option<(u32, Vec<String>)> {
    let ped: usize = read(base + PLAYER_PED_RVA)?;
    let handle: u32 = read(ped + 0x9C)?;
    if handle & 0x3E_0000 != 0x6_0000 {
        return None;
    }
    let mul: u32 = read(base + COMP_MUL_RVA)?;
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let table: usize = read(base + COMP_TABLE_RVA)?;
    let e: u16 = read(table + idx * 2)?;
    if e == 0xFFFF {
        return None;
    }
    let pool: usize = read(base + COMP_POOL_RVA)?;
    let stride: u64 = read(pool + 0x78)?;
    let first: u64 = read(pool + 0x70)?;
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    let model: u32 = read::<usize>(ped + 0x20).and_then(|mi| read(mi + 0x21C)).unwrap_or(0);
    let count: u32 = read(v + 0x160)?;
    if count > 400 {
        return None;
    }
    // The page pointers are an array INSIDE V at +0x168 (game's own getters 0x143997F20 / 0x1419F1710:
    // `mov rcx, [rcx + page*8 + 0x168]`), not a pointer to one. Run 1's reader went one pointer too deep.
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let page: usize = read(v + 0x168 + (i / 3) * 8)?;
        let entry = page + (i % 3) * 0x28;
        let p: usize = read(entry)?;
        let item: usize = read(entry + 8)?;
        let piece: [u32; 2] = read(p + 0x50).unwrap_or([0, 0]);
        let it: [u32; 5] = read(item).unwrap_or([0; 5]);
        out.push(format!(
            "  [{i:2}] piece {:08x} slot {:08x} | item {:08x} variant {:08x} x {:08x} slot2 {:08x} outfit {:08x}",
            piece[0], piece[1], it[0], it[1], it[2], it[3], it[4]
        ));
    }
    Some((model, out))
}

/// Every step of the worn-list lookup as text (run 1 read the list only once, at loading: this shows where it stops).
fn worn_trace(base: usize) -> String {
    let mut s = String::new();
    let ped: Option<usize> = read(base + PLAYER_PED_RVA);
    s += &format!("ped={ped:x?}");
    let Some(ped) = ped else { return s };
    let handle: Option<u32> = read(ped + 0x9C);
    let model: Option<u32> = read::<usize>(ped + 0x20).and_then(|mi| read(mi + 0x21C));
    s += &format!(" handle={handle:x?} model={model:x?}");
    let Some(handle) = handle else { return s };
    let mul: u32 = read(base + COMP_MUL_RVA).unwrap_or(0);
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let table: usize = read(base + COMP_TABLE_RVA).unwrap_or(0);
    let e: Option<u16> = read(table + idx * 2);
    s += &format!(" kind_ok={} mul={mul} idx={idx} e={e:x?}", handle & 0x3E_0000 == 0x6_0000);
    let Some(e) = e else { return s };
    let pool: usize = read(base + COMP_POOL_RVA).unwrap_or(0);
    let stride: u64 = read(pool + 0x78).unwrap_or(0);
    let first: u64 = read(pool + 0x70).unwrap_or(0);
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    let count: Option<u32> = read(v + 0x160);
    let page0: Option<usize> = read(v + 0x168);
    s += &format!(" pool={pool:x} stride={stride:x} v={v:x} count={count:?} page0={page0:x?}");
    s
}

fn writer() {
    let path = std::env::current_exe().ok().and_then(|e| {
        let dir = e.parent()?;
        let root = if dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("native"))
        {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        Some(root.join("logs").join("undress-log.txt"))
    });
    let Some(path) = path else { return };
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
    let Ok(mut file) = std::fs::File::create(&path) else { return };
    let _ = writeln!(file, "undress log (read-only); base {:#x}", BASE.load(Ordering::Relaxed));
    let base = BASE.load(Ordering::Relaxed);
    let mut last_worn: Vec<String> = Vec::new();
    let mut last_trace = String::new();
    let mut tick = 0u32;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        tick += 1;
        if tick % 20 == 0 && LOG_ON.load(Ordering::Relaxed) {
            let t = worn_trace(base);
            if t != last_trace {
                log(format!("{} WORNTRACE {t}", ms()));
                last_trace = t;
            }
        }
        if tick % 4 == 0
            && LOG_ON.load(Ordering::Relaxed)
            && let Some((model, list)) = worn(base)
            && list != last_worn
        {
            log(format!("{} WORN player model {model:08x}, {} entries:", ms(), list.len()));
            for l in &list {
                log(l.clone());
            }
            last_worn = list;
        }
        let lines = std::mem::take(&mut *LINES.lock().unwrap_or_else(|e| e.into_inner()));
        if !lines.is_empty() {
            for l in lines {
                let _ = writeln!(file, "{l}");
            }
            let _ = file.flush();
        }
    }
}

/// True when the full research log runs (BBC_UNDRESS_LOG=1); without it only the natives-lock hook for the undress
/// mod's tick is placed, and only the mod's own lines are written.
static LOG_ON: AtomicBool = AtomicBool::new(false);

pub fn install(base: usize, log_on: bool) {
    LOG_ON.store(log_on, Ordering::Release);
    BASE.store(base, Ordering::Release);
    let _ = ms();
    let stubs = undress_stubs as *const () as usize;
    let mut placed = 0;
    // Always place the two wheel UI probes (`ui_event`, `ui_reply`) so Undress and Radio work without BBC_UNDRESS_LOG.
    for (i, (name, rva, entry, rip)) in
        PROBES.iter().enumerate().filter(|(_, (n, ..))| log_on || matches!(*n, "ui_event" | "ui_reply"))
    {
        // SAFETY: the entry bytes are checked by `detour` before anything is changed; runs before the title starts.
        match bbc_mods::host::detour_rip(base + rva, entry, rip, stubs + i * STUB_STRIDE, &UNDRESS_ORIGS[i]) {
            Ok(()) => placed += 1,
            Err(e) => log(format!("hook {name} NOT placed: {e}")),
        }
    }
    // SAFETY: as above.
    let subscribed = bbc_mods::frame::subscribe(script_frame);
    tracing::info!("wardrobe: script frame subscription={subscribed}");
    log(format!("undress log: {placed}/{} hooks placed", PROBES.len()));
    tracing::info!("undress log: {placed}/{} hooks placed", PROBES.len());
    let _ = std::thread::Builder::new().name("undress-log".into()).spawn(writer);
}

// Every probe needs its own stub: the stub list in `stubs!` must name 0..PROBES.len()-1.
const _: () = assert!(PROBES.len() == 52 && PROBES.len() <= MAX_PROBES);
