//! Display translations only. English keys, saved identifiers and user data stay unchanged.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::lang_table::{ZH_EN, ZH_EN_TEMPLATES};

/// Automatic leaves Custom Radio on the game's language and all other UI in English.
const AUTO: u8 = 0;
const ZH: u8 = 1;
const EN: u8 = 2;
static LANG: AtomicU8 = AtomicU8::new(AUTO);

pub fn mode() -> u8 {
    LANG.load(Ordering::Relaxed)
}

pub fn is_zh() -> bool {
    mode() == ZH
}

fn lang_file() -> Option<PathBuf> {
    Some(crate::switches::resolved_ini_path()?.with_file_name("bbc-language.txt"))
}

fn parse_mode(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "en" => EN,
        "zh" => ZH,
        _ => AUTO,
    }
}

pub fn load() {
    let choice = lang_file().and_then(|p| std::fs::read_to_string(p).ok());
    LANG.store(parse_mode(choice.as_deref().unwrap_or_default()), Ordering::Relaxed);
}

fn save(index: usize) {
    let (mode, contents) = match index {
        1 => (ZH, "zh\n"),
        2 => (EN, "en\n"),
        _ => (AUTO, "auto\n"),
    };
    LANG.store(mode, Ordering::Relaxed);
    if let Some(path) = lang_file()
        && let Err(e) = std::fs::write(&path, contents)
    {
        tracing::warn!("Could not save interface language: {e}");
    }
}

fn exact_map() -> &'static HashMap<&'static str, &'static str> {
    static M: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    M.get_or_init(|| ZH_EN.iter().chain(EXTRA_EXACT).map(|&(zh, en)| (en, zh)).collect())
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
    (
        "删除自定义预设（请选择自定义预设）",
        "Delete Custom Preset (Select Custom)",
    ),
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
    (
        "重命名身材预设（请选择自定义预设）",
        "Rename Body Preset (Select Custom)",
    ),
    ("重命名面部预设（请先保存一个）", "Rename Face Preset (Save One First)"),
    ("鼻部穿孔", "Nose Piercing"),
    ("语言", "Language"),
    ("界面语言", "Interface Language"),
    ("自动（英文，电台跟随游戏）", "Default (English, radio follows game)"),
    (
        "选择界面语言。自动模式保留游戏的电台语言。",
        "Choose the interface language. Default keeps the radio in the game language.",
    ),
    ("在 Jack of Hearts 打卡上班", "Clock In at Jack of Hearts"),
    ("在 Delights Cabaret 打卡上班", "Clock In at Delights Cabaret"),
    ("在 NINE1NINE 打卡上班", "Clock In at NINE1NINE"),
    ("回到舞池", "Return to Floor"),
    ("开始笼舞表演", "Start Cage Show"),
    ("下一个笼舞动作", "Next Cage Dance"),
    ("上台跳舞", "Dance on Stage"),
    (
        "脱衣舞俱乐部 VIP 特殊服务（Jason）",
        "Strip Club VIP Happy Ending (Jason)",
    ),
    ("按住接受特殊服务（免费）", "Hold for Happy Ending (Free)"),
    ("关", "Off"),
    ("开", "On"),
    ("表情动作", "EMOTES"),
    ("电锯", "Chainsaw"),
    ("手柄按键绑定", "CONTROLLER KEYBINDS"),
    ("键盘与鼠标按键绑定", "KEYBOARD & MOUSE KEYBINDS"),
    ("显示按键绑定", "SHOW KEYBINDS"),
    ("按键绑定", "KEYBINDS"),
    ("Jason 身材预设", "Jason Body Presets"),
    (
        "关闭后保留 Jason 在游戏中的体型和肌肉水平。仍会保留已选择的预设并应用面部调整。",
        "Turn off to keep Jason's in-game physique and muscle level. His saved preset stays selected and face edits still apply.",
    ),
    ("自由移动场景", "Free Scene Movement"),
    (
        "允许场景穿过墙壁、家具和地面。选择重置位置即可返回。默认关闭。",
        "Allow whole-scene movement through walls, furniture and floors. Use Reset Position to return. Off by default.",
    ),
    ("Jason 与 Lucia 的互动提示", "Jason & Lucia Prompts"),
    (
        "显示 Jason 与 Lucia 之间的共度时光、家具、墙壁和车辆提示。关闭后仍可使用送回家、快捷键和其他联系人。",
        "Show Spend Time, furniture, wall and car prompts between Jason and Lucia. Turning this off keeps Send Home, manual shortcuts and other contacts available.",
    ),
    ("陌生人（Jason 的手机）", "Strangers (Jason's Phone)"),
    (
        "Jason 搭讪后保存联系人。仅截取游戏窗口中的一张头像，保存在本机。关闭可隐藏应用并停止保存。",
        "Save contacts after Jason flirts. Takes one portrait from the game window only. Stored on this PC. Turn off to hide the app and stop saving.",
    ),
    ("脱衣舞俱乐部工作（Lucia）", "Strip Club Job (Lucia)"),
    (
        "在 Jack of Hearts、Delights Cabaret 或 NINE1NINE 打卡上班。返回舞池后仍在上班，打卡下班即可结束。",
        "Clock in at Jack of Hearts, Delights Cabaret or NINE1NINE. Return to Floor keeps your shift active. Clock Out ends it.",
    ),
    (
        "按住 Xbox 手柄上的 X 或键盘上的 B 接受私人舞蹈中的邀请。在 Jack of Hearts，将剩余现金花到 250 美元或以下。在 Delights 和 NINE1NINE 给四次小费即可免费。仅在本机读取游戏界面的小块区域。",
        "Hold X on Xbox or B on the keyboard to accept a private dance offer. At Jack of Hearts, spend down to $250. At Delights and NINE1NINE, four tips make the offer free. Reads small areas of the game HUD locally.",
    ),
    ("场景未能启动，未扣款。", "Could not start scene. No payment taken."),
    (
        "没有安全的返回位置。请从主舞池重新开始。",
        "No safe return. Start a new dance from the main floor.",
    ),
    ("未能找到两名笼舞表演者。", "Could not find both cage performers."),
    ("Delights 笼舞", "DELIGHTS CAGE"),
    ("免费 VIP 特殊服务", "FREE VIP HAPPY ENDING"),
    (
        "按住 X（Xbox）或 B（键盘）接受。",
        "Hold X (Xbox) or B (keyboard) to accept.",
    ),
    ("下一个表情动作", "Next Emote Move"),
    ("神情：妩媚微笑", "Mood: Flirty Smile"),
];

static EXTRA_TEMPLATES: &[(&str, &str)] = &[
    ("按住接受特殊服务（+${}）", "Hold for Happy Ending (+${})"),
    (
        "为 {} 在游戏内创建的自定义身材预设。",
        "Custom body preset created in-game for {}.",
    ),
    (
        "在游戏内通过 VI OBody 为 {target_label} 保存的自定义身材预设。",
        "Custom body preset saved in-game via VI OBody for {target_label}.",
    ),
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
    (
        "确认删除面部预设 {}？（按 A）",
        "Confirm Delete Face {fname}? (Press A)",
    ),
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
    source: Vec<&'static str>,
    target: Vec<&'static str>,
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
            .map(|(z, e)| Template {
                source: split_template(e),
                target: split_template(z),
            })
            .collect()
    })
}

fn template_zh(input: &str) -> Option<String> {
    // Best match: among all matching templates take the one with the longest literal text
    let mut best: Option<(usize, String)> = None;
    for t in templates() {
        let source = &t.source;
        let target = &t.target;
        if source.len() != target.len() || source.len() < 2 {
            continue;
        }
        let mut rest = input;
        if !rest.starts_with(source[0]) || !rest.ends_with(source[source.len() - 1]) {
            continue;
        }
        let mut captures: Vec<&str> = Vec::with_capacity(source.len() - 1);
        rest = &rest[source[0].len()..];
        let mut ok = true;
        for idx in 1..source.len() {
            let part = source[idx];
            if idx == source.len() - 1 {
                if !rest.ends_with(part) {
                    ok = false;
                    break;
                }
                captures.push(&rest[..rest.len() - part.len()]);
            } else if part.is_empty() {
                captures.push("");
            } else if let Some(pos) = rest.find(part) {
                captures.push(&rest[..pos]);
                rest = &rest[pos + part.len()..];
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let literal_len: usize = source.iter().map(|p| p.len()).sum();
        if best.as_ref().is_some_and(|(len, _)| *len >= literal_len) {
            continue;
        }
        let mut out = String::new();
        out.push_str(target[0]);
        for (i, cap) in captures.iter().enumerate() {
            out.push_str(cap);
            if i + 1 < target.len() {
                out.push_str(target[i + 1]);
            }
        }
        best = Some((literal_len, out));
    }
    best.map(|(_, s)| s)
}

fn translate(s: &str) -> Cow<'_, str> {
    if let Some(&zh) = exact_map().get(s) {
        Cow::Borrowed(zh)
    } else if let Some(zh) = template_zh(s) {
        Cow::Owned(zh)
    } else {
        Cow::Borrowed(s)
    }
}

pub fn tr(s: &str) -> Cow<'_, str> {
    if is_zh() { translate(s) } else { Cow::Borrowed(s) }
}

/// Only dictionary entries can occupy permanent storage. Dynamic labels and
/// formatted messages are copied by their caller, never interned here.
fn static_map() -> &'static HashMap<&'static str, CString> {
    static MAP: OnceLock<HashMap<&'static str, CString>> = OnceLock::new();
    MAP.get_or_init(|| {
        exact_map()
            .iter()
            .filter_map(|(&en, &zh)| CString::new(zh).ok().map(|cs| (en, cs)))
            .collect()
    })
}

pub fn static_label(s: &'static CStr) -> &'static CStr {
    if is_zh()
        && let Ok(key) = s.to_str()
        && let Some(value) = static_map().get(key)
    {
        return value.as_c_str();
    }
    s
}

pub fn register_choice() {
    crate::switches::register_choice(crate::switches::Choice {
        group: "Language",
        key: "bbc.language",
        label: "Interface Language",
        help: "Choose the interface language. Default keeps the radio in the game language.",
        values: || {
            vec![
                "Default (English, radio follows game)".into(),
                "简体中文".into(),
                "English".into(),
            ]
        },
        get: || mode() as usize,
        set: save,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_overrides_are_explicit() {
        assert_eq!(parse_mode(""), AUTO);
        assert_eq!(parse_mode("unknown"), AUTO);
        assert_eq!(parse_mode("en\r\n"), EN);
        assert_eq!(parse_mode("ZH\n"), ZH);
    }

    #[test]
    fn dynamic_text_does_not_grow_static_storage() {
        let count = static_map().len();
        assert_eq!(translate("Interface Language"), "界面语言");
        assert_eq!(translate("Hold for Happy Ending (+$150)"), "按住接受特殊服务（+$150）");
        for i in 0..2048 {
            let title = format!("Test artist 🎶 {i}");
            assert_eq!(translate(&title), title);
        }
        assert_eq!(static_map().len(), count);
        assert!(count <= ZH_EN.len() + EXTRA_EXACT.len());
    }
}
