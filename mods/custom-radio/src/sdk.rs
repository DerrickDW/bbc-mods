//! C-ABI bridge to `bbc_mods.dll` plus safe memory/clock helpers for `custom_radio.dll`.

use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn ReadProcessMemory(
        process: isize,
        address: *const u8,
        buffer: *mut u8,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> usize;
}

pub type CValuesPush = extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
pub type CValuesFn = extern "C" fn(ctx: *mut c_void, push: CValuesPush);

type SdkDetour = unsafe extern "C" fn(
    target: usize,
    entry_ptr: *const u8,
    entry_len: usize,
    rip_rel_ptr: *const usize,
    rip_rel_len: usize,
    hook: usize,
    original_out: *mut usize,
) -> i32;
type SdkSetDynamicLabel = unsafe extern "C" fn(hash: u32, utf8_ptr: *const u8, utf8_len: usize);
type SdkRegisterSwitch = unsafe extern "C" fn(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
);
type SdkRegisterChoice = unsafe extern "C" fn(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
);
type SdkLog = unsafe extern "C" fn(utf8_ptr: *const u8, utf8_len: usize);
type FnIsZh = extern "C" fn() -> u8;
type FnTr = unsafe extern "C" fn(utf8_ptr: *const u8, utf8_len: usize) -> *const c_char;

struct HostSdk {
    detour: Option<SdkDetour>,
    set_dynamic_label: Option<SdkSetDynamicLabel>,
    register_switch: Option<SdkRegisterSwitch>,
    register_choice: Option<SdkRegisterChoice>,
    log: Option<SdkLog>,
    is_zh: Option<FnIsZh>,
    tr: Option<FnTr>,
}

static SDK: OnceLock<HostSdk> = OnceLock::new();
static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static CLOCK: OnceLock<Instant> = OnceLock::new();

pub fn init(tls_index: u32) -> bool {
    TLS_INDEX.store(tls_index, Ordering::Release);
    let _ = CLOCK.get_or_init(Instant::now);
    let sdk = SDK.get_or_init(|| unsafe {
        let h = GetModuleHandleA(c"bbc_mods.dll".as_ptr());
        if h == 0 {
            return HostSdk {
                detour: None,
                set_dynamic_label: None,
                register_switch: None,
                register_choice: None,
                log: None,
                is_zh: None,
                tr: None,
            };
        }
        let get = |name: &std::ffi::CStr| -> usize { GetProcAddress(h, name.as_ptr()) };
        let detour = match get(c"bbc_sdk_detour") {
            0 => None,
            p => Some(std::mem::transmute::<usize, SdkDetour>(p)),
        };
        let set_dynamic_label = match get(c"bbc_sdk_set_dynamic_label") {
            0 => None,
            p => Some(std::mem::transmute::<usize, SdkSetDynamicLabel>(p)),
        };
        let register_switch = match get(c"bbc_sdk_register_switch") {
            0 => None,
            p => Some(std::mem::transmute::<usize, SdkRegisterSwitch>(p)),
        };
        let register_choice = match get(c"bbc_sdk_register_choice") {
            0 => None,
            p => Some(std::mem::transmute::<usize, SdkRegisterChoice>(p)),
        };
        let log = match get(c"bbc_sdk_log") {
            0 => None,
            p => Some(std::mem::transmute::<usize, SdkLog>(p)),
        };
        let is_zh = match get(c"bbc_sdk_is_zh") {
            0 => None,
            p => Some(std::mem::transmute::<usize, FnIsZh>(p)),
        };
        let tr = match get(c"bbc_sdk_tr") {
            0 => None,
            p => Some(std::mem::transmute::<usize, FnTr>(p)),
        };
        HostSdk { detour, set_dynamic_label, register_switch, register_choice, log, is_zh, tr }
    });
    sdk.detour.is_some()
}

pub fn title_tls_index() -> Option<u32> {
    let idx = TLS_INDEX.load(Ordering::Acquire);
    (idx != u32::MAX).then_some(idx)
}

pub fn ms() -> u128 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis()
}

/// Safe memory read via `ReadProcessMemory` so a stale/unmapped pointer returns `None` instead of faulting.
pub fn read<T: Copy + Default>(at: usize) -> Option<T> {
    if at < 0x10000 || at > 0x7FFF_FFFF_FFFF {
        return None;
    }
    let mut v = T::default();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const u8,
            (&mut v as *mut T).cast::<u8>(),
            std::mem::size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == std::mem::size_of::<T>()).then_some(v)
}

pub unsafe fn detour(
    target: usize,
    entry: &[u8],
    rip_rel: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    let Some(f) = SDK.get().and_then(|s| s.detour) else {
        return Err("bbc_mods.dll SDK detour unavailable".into());
    };
    let mut orig_out = 0usize;
    let rc = unsafe {
        f(
            target,
            entry.as_ptr(),
            entry.len(),
            rip_rel.as_ptr(),
            rip_rel.len(),
            hook,
            &mut orig_out,
        )
    };
    if rc == 0 && orig_out != 0 {
        original.store(orig_out, Ordering::Release);
        Ok(())
    } else {
        Err(format!("bbc_sdk_detour failed (rc={rc})"))
    }
}

pub fn set_dynamic_label(hash: u32, text: Option<&str>) {
    let Some(f) = SDK.get().and_then(|s| s.set_dynamic_label) else {
        return;
    };
    match text {
        Some(s) => unsafe { f(hash, s.as_ptr(), s.len()) },
        None => unsafe { f(hash, std::ptr::null(), 0) },
    }
}

pub fn register_switch(
    group: &str,
    key: &str,
    label: &str,
    help: &str,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_switch) else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), get, set) };
}

pub fn register_choice(
    group: &str,
    key: &str,
    label: &str,
    help: &str,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_choice) else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), values, get, set) };
}

pub fn log_host(msg: &str) {
    if let Some(f) = SDK.get().and_then(|s| s.log) {
        unsafe { f(msg.as_ptr(), msg.len()) };
    }
}

/// BBC Mods 界面语言（宿主 `bbc_sdk_is_zh`）：`Some(true)` = 简体中文，`Some(false)` = English。
/// 宿主未导出该函数（或 SDK 未初始化）时为 `None`，由调用方保留自己的语言选择逻辑。
#[allow(dead_code)]
pub fn host_is_zh() -> Option<bool> {
    SDK.get().and_then(|s| s.is_zh).map(|f| f() != 0)
}

/// 宿主当前界面语言是否为简体中文（宿主未导出该函数时默认中文）。
pub fn is_zh() -> bool {
    SDK.get().and_then(|s| s.is_zh).map(|f| f() != 0).unwrap_or(true)
}

/// 将中文源文本翻译为当前 BBC Mods 界面语言（中文模式原样返回）。
pub fn tr(s: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let Some(f) = SDK.get().and_then(|s| s.tr) else {
        return Cow::Borrowed(s);
    };
    let p = unsafe { f(s.as_ptr(), s.len()) };
    if p.is_null() {
        return Cow::Borrowed(s);
    }
    match unsafe { std::ffi::CStr::from_ptr(p) }.to_str() {
        Ok(t) => Cow::Borrowed(t),
        Err(_) => Cow::Borrowed(s),
    }
}
