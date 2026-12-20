//! Runtime UI language for BBC Mods: 简体中文 (default) or English.
//!
//! Source text is Chinese; when English is selected, `tr`/`t` look the text up in the
//! auto-generated ZH -> EN table and return the original English string.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::lang_table::{ZH_EN, ZH_EN_TEMPLATES};

const ZH: u8 = 1;
const EN: u8 = 0;

static LANG: AtomicU8 = AtomicU8::new(ZH);

/// Extra pairs for strings added by the language switch itself (not in the auto table).
static EXTRA: &[(&str, &str)] = &[
    ("语言", "Language"),
    ("界面语言", "Interface Language"),
    (
        "切换全部 BBC Mods 模组的界面语言（简体中文 / English）。",
        "Switch the interface language of all BBC Mods mods (简体中文 / English).",
    ),
];

pub fn is_zh() -> bool {
    LANG.load(Ordering::Relaxed) == ZH
}

pub fn set_zh(zh: bool) {
    LANG.store(if zh { ZH } else { EN }, Ordering::Relaxed);
    save();
}

fn lang_file() -> Option<PathBuf> {
    let ini = crate::switches::resolved_ini_path()?;
    Some(ini.with_file_name("bbc-language.txt"))
}

pub fn load() {
    if let Some(p) = lang_file()
        && let Ok(s) = std::fs::read_to_string(&p)
        && s.trim().eq_ignore_ascii_case("en")
    {
        LANG.store(EN, Ordering::Relaxed);
    }
}

fn save() {
    if let Some(p) = lang_file() {
        let _ = std::fs::write(&p, if is_zh() { "zh\n" } else { "en\n" });
    }
}

fn exact_map() -> &'static HashMap<&'static str, &'static str> {
    static M: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m: HashMap<&'static str, &'static str> = ZH_EN.iter().copied().collect();
        for (z, e) in EXTRA {
            m.insert(*z, *e);
        }
        for (z, e) in EXTRA_EXACT {
            m.insert(*z, *e);
        }
        m
    })
}

static EXTRA_EXACT: &[(&str, &str)] = &[
    ("中性基线", "Neutral baseline"),
    ("内置起始预设不能重命名", "built-in starter presets cannot be renamed"),
    ("预设名称不能为空", "preset name cannot be empty"),
    ("面部预设名称不能为空", "face preset name cannot be empty"),
    ("模组设置", "Mod Settings"),
    ("上耳（右）", "Upper Ear (Right)"),
    ("上耳（左）", "Upper Ear (Left)"),
    ("保存新身材预设（输入名称）", "Save New Body Preset (Type Name)"),
    ("保存新面部预设（输入名称）", "Save New Face Preset (Type Name)"),
    ("删除自定义预设（请选择自定义预设）", "Delete Custom Preset (Select Custom)"),
    ("删除面部预设（请选择已保存的）", "Delete Face Preset (Select Saved)"),
    ("唇妆", "Lips"),
    ("唇彩", "Lip Gloss"),
    ("唇部穿孔", "Lip Piercing"),
    ("头部 / 颈部纹身", "Head / Neck Tattoo"),
    ("妆容预设", "Makeup Preset"),
    ("开（极端）", "ON (Extreme)"),
    ("当前", "Current"),
    ("手指甲", "Fingernails"),
    ("手部 / 手指纹身", "Hand / Finger Tattoo"),
    ("新身材预设", "New Body Preset"),
    ("新面部预设", "New Face Preset"),
    ("清除所有妆容（按移除）", "Clear All Makeup (Remove)"),
    ("牙齿 / 牙套", "Teeth / Grills"),
    ("眉部穿孔（右）", "Eyebrow Piercing (R)"),
    ("眉部穿孔（左）", "Eyebrow Piercing (L)"),
    ("睫毛颜色", "Eyelash Color"),
    ("移除所有体毛（光滑）", "Remove All Body Hair (Smooth)"),
    ("肤色", "Skin Tone"),
    ("胡须颜色", "Facial Hair Color"),
    ("胸部 / 腹部纹身", "Chest / Stomach Tattoo"),
    ("脚趾甲", "Toenails"),
    ("自定义", "Custom"),
    ("重命名身材预设（请选择自定义预设）", "Rename Body Preset (Select Custom)"),
    ("重命名面部预设（请先保存一个）", "Rename Face Preset (Save One First)"),
    ("鼻部穿孔", "Nose Piercing"),
];

static EXTRA_TEMPLATES: &[(&str, &str)] = &[
    ("为 {} 在游戏内创建的自定义身材预设。", "Custom body preset created in-game for {}."),
    ("在游戏内通过 VI OBody 为 {target_label} 保存的自定义身材预设。", "Custom body preset saved in-game via VI OBody for {target_label}."),
    ("未找到预设 {old_slug:?}", "preset {old_slug:?} not found"),
    ("{}：{}（{}/{}）", "{}: {} ({}/{})"),
    ("Jason 睾丸：{} {:.0}%", "Jason Balls: {} {:.0}%"),
    ("Jason 粗度：{} {:.0}%", "Jason Girth: {} {:.0}%"),
    ("Jason 长度：{} {:.0}%", "Jason Length: {} {:.0}%"),
    ("Jason 龟头：{} {:.0}%", "Jason Glans: {} {:.0}%"),
    ("{zh_prefix}：加载中...", "{prefix}: Loading..."),
    ("上唇：{} {:+.0}%", "Upper Lip: {} {:+.0}%"),
    ("下唇：{} {:+.0}%", "Lower Lip: {} {:+.0}%"),
    ("保存身材预设：{}", "Save Body Preset: {target}"),
    ("保存面部预设：{}", "Save Face Preset: {target}"),
    ("删除自定义预设：{}", "Delete Custom Preset: {}"),
    ("删除面部预设：{}", "Delete Face Preset: {fname}"),
    ("唇宽：{} {:+.0}%", "Lip Width: {} {:+.0}%"),
    ("唇部饱满度：{} {:+.0}%", "Lip Fullness: {} {:+.0}%"),
    ("嘴角：{} {:+.0}%", "Lip Corners: {} {:+.0}%"),
    ("大腿骨骼：{} {:.0}%", "Thigh Bone: {} {:.0}%"),
    ("将 {} 重置为原版", "Reset {} to Stock"),
    ("小腿骨骼：{} {:.0}%", "Calf Bone: {} {:.0}%"),
    ("已保存面部预设：{}！", "SAVED FACE: {}!"),
    ("已保存：{}！", "SAVED: {}!"),
    ("已创建面部预设：{}！", "CREATED FACE: {}!"),
    ("已创建：{}！", "CREATED: {}!"),
    ("晒痕：{} {:.0}%", "Tanlines: {} {:.0}%"),
    ("橘皮组织：{} {:.0}%", "Cellulite: {} {:.0}%"),
    ("生长纹：{} {:.0}%", "Stretchmarks: {} {:.0}%"),
    ("确认删除 {}？（按 A）", "Confirm Delete {}? (Press A)"),
    ("确认删除面部预设 {}？（按 A）", "Confirm Delete Face {fname}? (Press A)"),
    ("胸部骨骼：{} {:.0}%", "Breast Bone: {} {:.0}%"),
    ("腰部骨骼：{} {:.0}%", "Waist Bone: {} {:.0}%"),
    ("臀部骨骼：{} {:.0}%", "Butt Bone: {} {:.0}%"),
    ("解除滑块上限：{}", "Uncapped Limits: {}"),
    ("身体汗液：{} {:.0}%", "Body Sweat: {} {:.0}%"),
    ("身体油光：{} {:.0}%", "Body Oil: {} {:.0}%"),
    ("身材预设：{} [已保存]", "Body Preset: {} [SAVED]"),
    ("重命名身材预设：{}", "Rename Body Preset: {}"),
    ("重命名面部预设：{}", "Rename Face Preset: {fname}"),
    ("面绘不透明度：{} {:.0}%", "Facepaint Opacity: {} {:.0}%"),
    ("面部预设：{fname} [已保存]", "Face Preset: {fname} [SAVED]"),
];

struct Template {
    zh: Vec<&'static str>,
    en: Vec<&'static str>,
}

fn split_template(t: &'static str) -> Vec<&'static str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{'
            && let Some(rel) = t[i..].find('}')
        {
            parts.push(&t[start..i]);
            i += rel + 1;
            start = i;
            continue;
        }
        i += 1;
    }
    parts.push(&t[start..]);
    parts
}

fn templates() -> &'static Vec<Template> {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        ZH_EN_TEMPLATES
            .iter()
            .chain(EXTRA_TEMPLATES.iter())
            .map(|(z, e)| Template { zh: split_template(z), en: split_template(e) })
            .collect()
    })
}

fn template_en(input: &str) -> Option<String> {
    // Best match: among all matching templates take the one with the longest literal text
    // (short templates like `{} 预设` would otherwise shadow longer specific ones).
    let mut best: Option<(usize, String)> = None;
    for t in templates() {
        let z = &t.zh;
        let e = &t.en;
        if z.len() != e.len() || z.len() < 2 {
            continue;
        }
        let mut caps: Vec<&str> = Vec::with_capacity(z.len() - 1);
        let mut rest = input;
        if !rest.starts_with(z[0]) {
            continue;
        }
        rest = &rest[z[0].len()..];
        let mut ok = true;
        for idx in 1..z.len() {
            let part = z[idx];
            if idx == z.len() - 1 {
                if !rest.ends_with(part) {
                    ok = false;
                    break;
                }
                caps.push(&rest[..rest.len() - part.len()]);
            } else if part.is_empty() {
                caps.push("");
            } else if let Some(pos) = rest.find(part) {
                caps.push(&rest[..pos]);
                rest = &rest[pos + part.len()..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let literal_len: usize = z.iter().map(|p| p.len()).sum();
        if best.as_ref().is_some_and(|(len, _)| *len >= literal_len) {
            continue;
        }
        let mut out = String::new();
        out.push_str(e[0]);
        for (i, cap) in caps.iter().enumerate() {
            out.push_str(cap);
            if i + 1 < e.len() {
                out.push_str(e[i + 1]);
            }
        }
        best = Some((literal_len, out));
    }
    best.map(|(_, s)| s)
}

/// Translates a Chinese source string for display. Returns borrowed input in Chinese mode.
pub fn tr(s: &str) -> Cow<'_, str> {
    if is_zh() {
        return Cow::Borrowed(s);
    }
    if let Some(en) = exact_map().get(s) {
        return Cow::Borrowed(*en);
    }
    if let Some(en) = template_en(s) {
        return Cow::Owned(en);
    }
    Cow::Borrowed(s)
}

/// Static-string variant of [`tr`] (exact table only).
pub fn t(s: &'static str) -> &'static str {
    if is_zh() {
        return s;
    }
    exact_map().get(s).copied().unwrap_or(s)
}

fn cstr_cache() -> &'static Mutex<HashMap<String, usize>> {
    static C: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn leak_cstr(s: &str) -> *const c_char {
    let mut c = cstr_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&p) = c.get(s) {
        return p as *const c_char;
    }
    let cs = match CString::new(s) {
        Ok(v) => v,
        Err(_) => return s.as_ptr() as *const c_char,
    };
    let p = Box::leak(cs.into_boxed_c_str()).as_ptr() as *const c_char;
    c.insert(s.to_owned(), p as usize);
    p
}

/// Translates `s` for display and returns a host-owned NUL-terminated UTF-8 C string
/// (cached for the life of the process). Used by the C-ABI plugin SDK (`bbc_sdk_tr`).
pub fn tr_to_cstr(s: &str) -> *const c_char {
    let translated = tr(s);
    leak_cstr(translated.as_ref())
}

/// Translates a NUL-terminated UTF-8 string pointer for display (stable static result cached).
pub fn translate_ptr(ptr: *const c_char) -> *const c_char {
    if ptr.is_null() || is_zh() {
        return ptr;
    }
    let Ok(s) = (unsafe { CStr::from_ptr(ptr) }).to_str() else {
        return ptr;
    };
    match tr(s) {
        Cow::Borrowed(en) => {
            if en.as_ptr() == s.as_ptr() && en.len() == s.len() {
                ptr
            } else {
                leak_cstr(en)
            }
        }
        Cow::Owned(en) => leak_cstr(&en),
    }
}

/// Registers the language selector in Mod Settings.
pub fn register_choice() {
    use crate::switches::{Choice, register_choice};
    register_choice(Choice {
        group: "语言",
        key: "bbc.language",
        label: "界面语言",
        help: "切换全部 BBC Mods 模组的界面语言（简体中文 / English）。",
        values: || vec!["简体中文".to_owned(), "English".to_owned()],
        get: || usize::from(!is_zh()),
        set: |i| set_zh(i == 0),
    });
}
