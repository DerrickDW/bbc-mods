//! Dynamic C-ABI bridge to `bbc_mods.dll` (Pause Menu > Mod Settings + host log).

#![allow(dead_code)]

use std::ffi::{CString, c_char};
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

type FnRegisterSwitch = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    extern "C" fn() -> bool,
    extern "C" fn(bool),
);
type FnLog = unsafe extern "C" fn(*const u8, usize);
type FnIsZh = extern "C" fn() -> u8;
type FnTr = unsafe extern "C" fn(*const u8, usize) -> *const c_char;

struct SdkFns {
    register_switch: Option<FnRegisterSwitch>,
    log: Option<FnLog>,
    is_zh: Option<FnIsZh>,
    tr: Option<FnTr>,
}

static SDK: OnceLock<SdkFns> = OnceLock::new();

pub fn init() -> bool {
    let fns = SDK.get_or_init(|| unsafe {
        let h = GetModuleHandleA(b"bbc_mods.dll\0".as_ptr());
        if h.is_null() {
            return SdkFns {
                register_switch: None,
                log: None,
                is_zh: None,
                tr: None,
            };
        }
        let get = |name: &[u8]| GetProcAddress(h, name.as_ptr());
        SdkFns {
            register_switch: get(b"bbc_sdk_register_switch\0").map(|f| std::mem::transmute(f)),
            log: get(b"bbc_sdk_log\0").map(|f| std::mem::transmute(f)),
            is_zh: get(b"bbc_sdk_is_zh\0").map(|f| std::mem::transmute(f)),
            tr: get(b"bbc_sdk_tr\0").map(|f| std::mem::transmute(f)),
        }
    });
    fns.register_switch.is_some()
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

pub fn bbc_log(msg: &str) {
    if let Some(f) = SDK.get().and_then(|s| s.log) {
        unsafe { f(msg.as_ptr(), msg.len()) };
    }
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
