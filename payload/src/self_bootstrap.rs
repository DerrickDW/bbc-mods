//! Self-bootstrap fallback for native `mods\` loaders (such as VODKA's and Tequila's built-in
//! `mods\` loaders, including Tequila's Experimental Native PC Renderer) when `bbc_mods.dll` is
//! loaded directly without `xinput1_4.dll`.
//!
//! - If `xinput1_4.dll` is already loaded and exports `bbc_loader_active`, `DllMain` does nothing
//!   and lets `xinput1_4.dll` drive `bbc_mod_init(base, tls_index)` as usual.
//! - If the host process itself is the Xbox title image (`native\tequila.exe` under Tequila's
//!   Native PC Renderer, which never calls `LoadLibraryExW` to map `game_scarlett_master.exe`),
//!   `DllMain` arms ONLY the one-shot 14-byte trampoline at `base + 0x056A_1EC8` (`mainCRTStartup`)
//!   with `tls_index = 0` so Tequila Native finishes installing all of its own hooks on pristine
//!   bytes before `bbc_mod_init` runs.
//! - Otherwise (e.g., user dropped `bbc_mods.dll` straight into `<vodka_root>\mods\` or classic
//!   `<tequila_root>\mods\`), `DllMain` patches the host runner's IAT `LoadLibraryExW` slot (zero
//!   `LoadLibraryW` in `DllMain`), captures `title_base` and `title_tls_index` before
//!   `tls::redirect`, arms the one-shot 14-byte trampoline at the game's `mainCRTStartup`, and
//!   runs `bbc_mod_init(base, tls_index)` right before the title executes its first instruction.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualProtect};

const TITLE_ENTRY_RVA: usize = 0x056A_1EC8;
const TITLE_ENTRY_BYTES: [u8; 14] = [
    0x48, 0x83, 0xEC, 0x28,
    0xE8, 0x0B, 0x00, 0x00, 0x00,
    0x48, 0x83, 0xC4, 0x28,
    0xE9,
];
/// Legacy compiled-in BBC Mods guard markers (all 4 must be active simultaneously to skip DLL init).
/// Prevents false-skipping on LarpCity v1.4+ ("Settings PC" on `0x0375_D280`) AND on LARP builds
/// that hook `0x023A_5590` for native PC Settings tabs.
const RVA_BBC_SETTINGS_TABS: usize = 0x023A_5590;
const SLOT_PAGE_HOST_ENTER: usize = 0x062F_6DA8;
const EXP_PAGE_HOST_ENTER: usize = 0x057E_5680;
const SLOT_LAUNCH_NODE_EXEC: usize = 0x0658_E8D0;
const EXP_LAUNCH_NODE_EXEC: usize = 0x0403_20F0;
const SLOT_SETTINGS_APP_EXIT: usize = 0x061B_3240;
const EXP_SETTINGS_APP_EXIT: usize = 0x0235_0EC0;
const MIN_TITLE_IMAGE_SIZE: u32 = 0x0A00_0000;

unsafe fn is_legacy_compiled_in_bbc_active(base: usize) -> bool {
    let tabs_b0 = unsafe { ((base + RVA_BBC_SETTINGS_TABS) as *const u8).read_volatile() };
    if tabs_b0 != 0xE9 {
        return false;
    }
    let page_enter = unsafe { ((base + SLOT_PAGE_HOST_ENTER) as *const usize).read_volatile() };
    let launch_exec = unsafe { ((base + SLOT_LAUNCH_NODE_EXEC) as *const usize).read_volatile() };
    let app_exit = unsafe { ((base + SLOT_SETTINGS_APP_EXIT) as *const usize).read_volatile() };
    page_enter != base + EXP_PAGE_HOST_ENTER
        && launch_exec != base + EXP_LAUNCH_NODE_EXEC
        && app_exit != base + EXP_SETTINGS_APP_EXIT
}

static SELF_MODULE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_LIBRARY_EX_W: AtomicUsize = AtomicUsize::new(0);
static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static TITLE_TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static ENTRY_INSTALLED: AtomicBool = AtomicBool::new(false);
static BOOTSTRAPPED: AtomicBool = AtomicBool::new(false);
static DIAG_FLAGS: AtomicU32 = AtomicU32::new(0);

const DIAG_DLLMAIN_ATTACH: u32 = 1 << 0;
const DIAG_XINPUT_ACTIVE: u32 = 1 << 1;
const DIAG_GUI_HOST: u32 = 1 << 2;
const DIAG_DIRECT_ARMED: u32 = 1 << 3;
const DIAG_IAT_PATCHED: u32 = 1 << 4;
const DIAG_TRAMPOLINE_HIT: u32 = 1 << 5;
const DIAG_LEGACY_SKIP: u32 = 1 << 6;
const DIAG_INIT_DONE: u32 = 1 << 7;

#[unsafe(no_mangle)]
pub extern "C" fn bbc_self_bootstrap_diag() -> u32 {
    DIAG_FLAGS.load(Ordering::Acquire)
}

fn bootstrap_log(msg: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    let Some(root) = launcher_root() else { return };
    let logs = root.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(logs.join("bbc-bootstrap.log")) {
        let _ = writeln!(f, "[bbc-bootstrap] {msg}");
    }
}

unsafe fn cstr_eq(mut ptr: *const u8, expected: &[u8]) -> bool {
    for &b in expected {
        if unsafe { *ptr } != b {
            return false;
        }
        ptr = unsafe { ptr.add(1) };
    }
    unsafe { *ptr == 0 }
}

fn is_xinput_loader_active() -> bool {
    const XINPUT_W: &[u16] = &[
        b'x' as u16, b'i' as u16, b'n' as u16, b'p' as u16, b'u' as u16, b't' as u16,
        b'1' as u16, b'_' as u16, b'4' as u16, b'.' as u16, b'd' as u16, b'l' as u16,
        b'l' as u16, 0,
    ];
    let h = unsafe { GetModuleHandleW(XINPUT_W.as_ptr()) };
    if h.is_null() {
        return false;
    }
    unsafe { GetProcAddress(h, b"bbc_loader_active\0".as_ptr()) }.is_some()
}

fn host_exe_path() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

fn is_gui_launcher_host() -> bool {
    let Some(path) = host_exe_path() else {
        return false;
    };
    path.file_name().is_some_and(|name| {
        let low = name.to_string_lossy().to_ascii_lowercase();
        matches!(
            low.as_str(),
            "vodka-launcher.exe"
                | "bbc-mod-manager.exe"
                | "tequila-launcher.exe"
                | "tequila-native.exe"
                | "tequila-mods.exe"
        )
    })
}

unsafe fn patch_host_iat_load_library_ex_w() -> bool {
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 || unsafe { (base as *const u16).read_unaligned() } != 0x5A4D {
        return false;
    }
    let pe_off = unsafe { ((base + 0x3C) as *const u32).read_unaligned() } as usize;
    if unsafe { ((base + pe_off) as *const u32).read_unaligned() } != 0x0000_4550 {
        return false;
    }
    if unsafe { ((base + pe_off + 24) as *const u16).read_unaligned() } != 0x020B {
        return false;
    }
    let imp_rva = unsafe { ((base + pe_off + 24 + 120) as *const u32).read_unaligned() } as usize;
    if imp_rva == 0 {
        return false;
    }

    let mut desc = base + imp_rva;
    let mut patched = false;
    loop {
        let orig_ft = unsafe { (desc as *const u32).read_unaligned() } as usize;
        let name_rva = unsafe { ((desc + 12) as *const u32).read_unaligned() } as usize;
        let ft = unsafe { ((desc + 16) as *const u32).read_unaligned() } as usize;
        if name_rva == 0 && ft == 0 {
            break;
        }
        if ft != 0 && orig_ft != 0 {
            let mut oft_p = base + orig_ft;
            let mut iat_p = base + ft;
            loop {
                let thunk = unsafe { (oft_p as *const u64).read_unaligned() };
                if thunk == 0 {
                    break;
                }
                if (thunk & (1u64 << 63)) == 0 {
                    let name_ptr = (base + thunk as usize + 2) as *const u8;
                    if unsafe { cstr_eq(name_ptr, b"LoadLibraryExW") } {
                        let slot = iat_p as *mut usize;
                        let orig = unsafe { slot.read() };
                        if orig != 0 && orig != (hook_load_library_ex_w as *const () as usize) {
                            let mut old = 0u32;
                            if unsafe { VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) } != 0 {
                                ORIG_LOAD_LIBRARY_EX_W.store(orig, Ordering::Release);
                                unsafe { slot.write(hook_load_library_ex_w as *const () as usize) };
                                let mut ign = 0u32;
                                unsafe { VirtualProtect(slot.cast(), 8, old, &mut ign) };
                                patched = true;
                            }
                        }
                    }
                }
                oft_p += 8;
                iat_p += 8;
            }
        }
        desc += 20;
    }
    patched
}

unsafe fn inspect_title_image(base: usize) -> Option<u32> {
    if base < 0x10000 || unsafe { (base as *const u16).read_unaligned() } != 0x5A4D {
        return None;
    }
    let pe_off = unsafe { ((base + 0x3C) as *const u32).read_unaligned() } as usize;
    if pe_off > 0x1000 || unsafe { ((base + pe_off) as *const u32).read_unaligned() } != 0x0000_4550 {
        return None;
    }
    if unsafe { ((base + pe_off + 24) as *const u16).read_unaligned() } != 0x020B {
        return None;
    }
    let size_of_image = unsafe { ((base + pe_off + 24 + 56) as *const u32).read_unaligned() };
    if size_of_image < MIN_TITLE_IMAGE_SIZE || (TITLE_ENTRY_RVA + 14) > size_of_image as usize {
        return None;
    }
    let entry_slice = unsafe { std::slice::from_raw_parts((base + TITLE_ENTRY_RVA) as *const u8, 14) };
    if entry_slice != TITLE_ENTRY_BYTES {
        return None;
    }
    let tls_dir_rva = unsafe { ((base + pe_off + 24 + 112 + 9 * 8) as *const u32).read_unaligned() } as usize;
    let mut tls_index = u32::MAX;
    if tls_dir_rva != 0 && tls_dir_rva + 24 <= size_of_image as usize {
        let index_ptr = unsafe { ((base + tls_dir_rva + 16) as *const usize).read_unaligned() };
        if index_ptr >= base && index_ptr + 4 <= base + size_of_image as usize {
            tls_index = unsafe { (index_ptr as *const u32).read_unaligned() };
        }
    }
    Some(tls_index)
}

unsafe fn arm_one_shot_entry_hook(base: usize) -> bool {
    let target = (base + TITLE_ENTRY_RVA) as *mut u8;
    let mut old = 0u32;
    if unsafe { VirtualProtect(target.cast(), 14, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return false;
    }
    let mut stub = [0u8; 14];
    stub[0..6].copy_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    let dest = title_entry_trampoline as *const () as u64;
    stub[6..14].copy_from_slice(&dest.to_le_bytes());
    unsafe {
        std::ptr::copy_nonoverlapping(stub.as_ptr(), target, 14);
        let mut ign = 0u32;
        VirtualProtect(target.cast(), 14, old, &mut ign);
        FlushInstructionCache((-1isize) as *mut c_void, target.cast(), 14);
    }
    true
}

unsafe extern "system" fn hook_load_library_ex_w(
    lib_name: *const u16,
    file: *mut c_void,
    flags: u32,
) -> HMODULE {
    type Orig = unsafe extern "system" fn(*const u16, *mut c_void, u32) -> HMODULE;
    let orig_ptr = ORIG_LOAD_LIBRARY_EX_W.load(Ordering::Acquire);
    let orig: Orig = unsafe { std::mem::transmute(orig_ptr) };
    let h = unsafe { orig(lib_name, file, flags) };
    if !h.is_null() && !ENTRY_INSTALLED.load(Ordering::Acquire) {
        let base = h as usize;
        if let Some(tls_idx) = unsafe { inspect_title_image(base) } {
            TITLE_BASE.store(base, Ordering::Release);
            TITLE_TLS_INDEX.store(tls_idx, Ordering::Release);
            if unsafe { arm_one_shot_entry_hook(base) } {
                ENTRY_INSTALLED.store(true, Ordering::Release);
                bootstrap_log(&format!(
                    "LoadLibraryExW caught title image at {base:#x} (tls={tls_idx}); armed entry trampoline"
                ));
            }
        }
    }
    h
}

unsafe fn try_arm_direct_host_title() -> bool {
    if ENTRY_INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let host_base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let size_of_image = if host_base >= 0x10000
        && unsafe { (host_base as *const u16).read_unaligned() } == 0x5A4D
    {
        let pe_off = unsafe { ((host_base + 0x3C) as *const u32).read_unaligned() } as usize;
        if pe_off <= 0x1000
            && unsafe { ((host_base + pe_off) as *const u32).read_unaligned() } == 0x0000_4550
            && unsafe { ((host_base + pe_off + 24) as *const u16).read_unaligned() } == 0x020B
        {
            unsafe { ((host_base + pe_off + 24 + 56) as *const u32).read_unaligned() }
        } else {
            0
        }
    } else {
        0
    };
    let Some(raw_tls) = (unsafe { inspect_title_image(host_base) }) else {
        if size_of_image >= MIN_TITLE_IMAGE_SIZE && (TITLE_ENTRY_RVA + 14) <= size_of_image as usize {
            let cur = unsafe { std::slice::from_raw_parts((host_base + TITLE_ENTRY_RVA) as *const u8, 14) };
            bootstrap_log(&format!(
                "direct host {host_base:#x} (size={size_of_image:#x}) entry mismatch: {cur:02x?}"
            ));
        } else {
            bootstrap_log(&format!(
                "host {host_base:#x} (size={size_of_image:#x}) is not direct title image"
            ));
        }
        return false;
    };
    // When the Xbox title IS the process's main executable (`native\tequila.exe`), Windows
    // always assigns static TLS slot 0 to the main image.
    let tls_idx = if raw_tls == u32::MAX { 0 } else { raw_tls };
    TITLE_BASE.store(host_base, Ordering::Release);
    TITLE_TLS_INDEX.store(tls_idx, Ordering::Release);
    if unsafe { arm_one_shot_entry_hook(host_base) } {
        ENTRY_INSTALLED.store(true, Ordering::Release);
        DIAG_FLAGS.fetch_or(DIAG_DIRECT_ARMED, Ordering::AcqRel);
        bootstrap_log(&format!(
            "direct host title armed at {host_base:#x} (size={size_of_image:#x}, raw_tls={raw_tls}, tls={tls_idx})"
        ));
        true
    } else {
        bootstrap_log(&format!(
            "direct host title {host_base:#x} matched but VirtualProtect failed: {}",
            std::io::Error::last_os_error()
        ));
        false
    }
}

fn launcher_root_from_exe(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("native"))
    {
        dir.parent().map(PathBuf::from).or_else(|| Some(dir.to_path_buf()))
    } else {
        Some(dir.to_path_buf())
    }
}

fn launcher_root() -> Option<PathBuf> {
    let exe = host_exe_path().or_else(|| std::env::current_exe().ok())?;
    launcher_root_from_exe(&exe)
}

fn enabled_at_start(name: &str, hook: bool) -> bool {
    hook || !(name.eq_ignore_ascii_case("BBCVIHook.dll") || name.eq_ignore_ascii_case("zz_BBCVIFrame.dll"))
}

fn init_sibling_plugins(base: usize, tls_idx: u32) {
    let h = SELF_MODULE.load(Ordering::Acquire) as HMODULE;
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(h, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let self_name = if n > 0 && n < buf.len() {
        PathBuf::from(String::from_utf16_lossy(&buf[..n]))
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    } else {
        "bbc_mods.dll".to_owned()
    };

    let mut plugin_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(env_dir) = std::env::var("LARP_MODS_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            plugin_dirs.push(PathBuf::from(trimmed));
        }
    }
    if let Some(root) = launcher_root() {
        let root_mods = root.join("mods");
        if !plugin_dirs.contains(&root_mods) {
            plugin_dirs.push(root_mods);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let exe_mods = dir.join("mods");
        if !plugin_dirs.contains(&exe_mods) {
            plugin_dirs.push(exe_mods);
        }
    }

    let mut seen_names: Vec<String> = vec![self_name];
    let mut candidates: Vec<PathBuf> = Vec::new();
    for mods_dir in plugin_dirs {
        let Ok(rd) = std::fs::read_dir(&mods_dir) else { continue };
        let mut extra: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
            .collect();
        extra.sort();
        for p in extra {
            let key = p
                .file_name()
                .map(|f| f.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !key.is_empty() && !seen_names.contains(&key) {
                seen_names.push(key);
                candidates.push(p);
            }
        }
    }

    let hook_enabled = crate::bbc_sdk_hook_enabled_v1();
    type InitFn = unsafe extern "C" fn(usize, u32);
    for dll_path in candidates {
        let name = dll_path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        if !enabled_at_start(name, hook_enabled) {
            bootstrap_log(&format!("skipping {name} (BBCVIHook disabled)"));
            continue;
        }
        let wide: Vec<u16> = dll_path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mod_h = unsafe { LoadLibraryW(wide.as_ptr()) };
        if mod_h.is_null() {
            bootstrap_log(&format!(
                "failed LoadLibraryW({}): {}",
                dll_path.display(),
                std::io::Error::last_os_error()
            ));
            continue;
        }
        if let Some(sym) = unsafe { GetProcAddress(mod_h, b"bbc_mod_init\0".as_ptr()) } {
            bootstrap_log(&format!("calling bbc_mod_init on {} (base={base:#x}, tls={tls_idx})", dll_path.display()));
            let init: InitFn = unsafe { std::mem::transmute(sym) };
            unsafe { init(base, tls_idx) };
        }
    }
}

unsafe extern "system" fn title_entry_trampoline(param: *mut c_void) -> u32 {
    DIAG_FLAGS.fetch_or(DIAG_TRAMPOLINE_HIT, Ordering::AcqRel);
    let base = TITLE_BASE.load(Ordering::Acquire);
    let tls_idx = TITLE_TLS_INDEX.load(Ordering::Acquire);
    let entry_addr = base + TITLE_ENTRY_RVA;

    let target = entry_addr as *mut u8;
    let mut old = 0u32;
    if unsafe { VirtualProtect(target.cast(), 14, PAGE_EXECUTE_READWRITE, &mut old) } != 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(TITLE_ENTRY_BYTES.as_ptr(), target, 14);
            let mut ign = 0u32;
            VirtualProtect(target.cast(), 14, old, &mut ign);
            FlushInstructionCache((-1isize) as *mut c_void, target.cast(), 14);
        }
    }

    if !BOOTSTRAPPED.swap(true, Ordering::AcqRel) {
        if unsafe { is_legacy_compiled_in_bbc_active(base) } {
            DIAG_FLAGS.fetch_or(DIAG_LEGACY_SKIP, Ordering::AcqRel);
            bootstrap_log("trampoline: skipped due to legacy compiled-in BBC mods");
        } else {
            bootstrap_log(&format!("trampoline: invoking bbc_mod_init(base={base:#x}, tls={tls_idx})"));
            crate::bbc_mod_init(base, tls_idx);
            init_sibling_plugins(base, tls_idx);
            DIAG_FLAGS.fetch_or(DIAG_INIT_DONE, Ordering::AcqRel);
        }
    }

    type Entry = unsafe extern "system" fn(*mut c_void) -> u32;
    let real_entry: Entry = unsafe { std::mem::transmute(entry_addr) };
    unsafe { real_entry(param) }
}

const DLL_PROCESS_ATTACH: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(hinst: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        DIAG_FLAGS.fetch_or(DIAG_DLLMAIN_ATTACH, Ordering::AcqRel);
        SELF_MODULE.store(hinst as usize, Ordering::Release);
        unsafe { DisableThreadLibraryCalls(hinst) };
        let xinput = is_xinput_loader_active();
        let gui = is_gui_launcher_host();
        if xinput {
            DIAG_FLAGS.fetch_or(DIAG_XINPUT_ACTIVE, Ordering::AcqRel);
        }
        if gui {
            DIAG_FLAGS.fetch_or(DIAG_GUI_HOST, Ordering::AcqRel);
        }
        let exe_s = host_exe_path().map(|p| p.display().to_string()).unwrap_or_else(|| "<unknown>".into());
        bootstrap_log(&format!(
            "DllMain attach v{}: exe={exe_s} xinput_active={xinput} gui_host={gui}",
            env!("CARGO_PKG_VERSION")
        ));
        if !gui {
            // Try direct-host title arming FIRST (safe even if xinput1_4.dll is loaded, because
            // inspect_title_image checks exact unpatched TITLE_ENTRY_BYTES so it never double-hooks).
            if !unsafe { try_arm_direct_host_title() } && !xinput {
                if unsafe { patch_host_iat_load_library_ex_w() } {
                    DIAG_FLAGS.fetch_or(DIAG_IAT_PATCHED, Ordering::AcqRel);
                    bootstrap_log("patched host IAT LoadLibraryExW");
                }
            }
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use super::{enabled_at_start, launcher_root_from_exe};
    use std::path::{Path, PathBuf};

    #[test]
    fn launcher_root_strips_bin_and_native() {
        assert_eq!(
            launcher_root_from_exe(Path::new(r"C:\Games\LARP\bin\larp.exe")),
            Some(PathBuf::from(r"C:\Games\LARP"))
        );
        assert_eq!(
            launcher_root_from_exe(Path::new(r"C:\Games\Tequila\native\tequila.exe")),
            Some(PathBuf::from(r"C:\Games\Tequila"))
        );
        assert_eq!(
            launcher_root_from_exe(Path::new(r"C:\Games\Tequila\tequila.exe")),
            Some(PathBuf::from(r"C:\Games\Tequila"))
        );
        assert_eq!(
            launcher_root_from_exe(Path::new(r"C:\Games\VODKA\vodka.exe")),
            Some(PathBuf::from(r"C:\Games\VODKA"))
        );
    }

    #[test]
    fn hook_pair_gating_matches_loader() {
        assert!(!enabled_at_start("BBCVIHook.dll", false));
        assert!(!enabled_at_start("zz_BBCVIFrame.dll", false));
        assert!(enabled_at_start("BBCVIHook.dll", true));
        assert!(enabled_at_start("hair_face_swap.dll", false));
    }
}
