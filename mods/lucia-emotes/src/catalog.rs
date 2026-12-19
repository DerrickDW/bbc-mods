//! Emote Wheel Catalog (3 Native Tabs x 8 Radial Slots) + Custom Solo `.panim` Loader.
//!
//! Every native `(dict, clip)` entry below was verified directly against `anim.rpf` (`anim_names_clean.txt`
//! & live-tested `visf/mods/intimacy/src/escort.rs`).
//!
//! Custom `.panim` poses live in `mods\lucia_emotes\poses\*.panim` (with optional `poses.json` for
//! custom ordering & labels). Both 1-actor solo `.panim` files AND 2-actor VISF `.panim` files
//! (automatically extracting the female `fr1` `rig_kind == 1` actor) are supported!

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;

use crate::icons::IconKind;
use crate::math::{Quat, Vec3, joaat32};
use crate::sdk;

// ============================================================================
// Binary `.panim` Parser (Version 1, byte-exact match to VISF `pack.rs`)
// ============================================================================

const PANIM_MAGIC: &[u8; 4] = b"PANM";
const PANIM_VERSION: u16 = 1;

#[derive(Clone, Debug)]
pub struct BoneTrack {
    pub bone_hash: u32,
    pub rot: Option<Vec<Quat>>,
    pub trans: Option<Vec<Vec3>>,
}

#[derive(Clone, Debug)]
pub struct ActorClip {
    pub root_offset: Vec3,
    pub root_yaw: f32,
    pub rig_kind: u16,
    pub tracks: Vec<BoneTrack>,
}

#[derive(Clone, Debug)]
pub struct SoloPanimPose {
    pub label: String,
    pub file_name: String,
    pub fps: f32,
    pub frame_count: u32,
    pub looping: bool,
    pub actor: ActorClip,
}

impl BoneTrack {
    #[inline]
    pub fn sample(&self, f0: usize, f1: usize, alpha: f32) -> (Option<Quat>, Option<Vec3>) {
        let q = self.rot.as_ref().map(|v| {
            let a = v[f0.min(v.len() - 1)];
            let b = v[f1.min(v.len() - 1)];
            a.slerp(b, alpha)
        });
        let t = self.trans.as_ref().map(|v| {
            let a = v[f0.min(v.len() - 1)];
            let b = v[f1.min(v.len() - 1)];
            a.lerp(b, alpha)
        });
        (q, t)
    }
}

fn rd_u16(b: &[u8], o: &mut usize) -> Result<u16, String> {
    if *o + 2 > b.len() {
        return Err("EOF reading u16".into());
    }
    let v = u16::from_le_bytes([b[*o], b[*o + 1]]);
    *o += 2;
    Ok(v)
}

fn rd_u32(b: &[u8], o: &mut usize) -> Result<u32, String> {
    if *o + 4 > b.len() {
        return Err("EOF reading u32".into());
    }
    let v = u32::from_le_bytes([b[*o], b[*o + 1], b[*o + 2], b[*o + 3]]);
    *o += 4;
    Ok(v)
}

fn rd_f32(b: &[u8], o: &mut usize) -> Result<f32, String> {
    Ok(f32::from_bits(rd_u32(b, o)?))
}

fn parse_solo_panim(data: &[u8], label: String, file_name: String) -> Result<SoloPanimPose, String> {
    if data.len() < 32 || &data[0..4] != PANIM_MAGIC {
        return Err("invalid PANM magic".into());
    }
    let mut o = 4usize;
    let version = rd_u16(data, &mut o)?;
    if version != PANIM_VERSION {
        return Err(format!("unsupported panim version {version}"));
    }
    let flags = rd_u16(data, &mut o)?;
    let fps = rd_f32(data, &mut o)?;
    let frame_count = rd_u32(data, &mut o)?;
    let actor_count = rd_u16(data, &mut o)? as usize;
    let _res = rd_u16(data, &mut o)?;
    let _total_tracks = rd_u32(data, &mut o)?;
    let _duration = rd_f32(data, &mut o)?;
    let _res2 = rd_u32(data, &mut o)?;

    if frame_count == 0 || frame_count > 100_000 || actor_count == 0 || actor_count > 4 {
        return Err(format!("invalid panim counts: frames={frame_count}, actors={actor_count}"));
    }

    let mut actors = Vec::with_capacity(actor_count);
    for _ in 0..actor_count {
        let ox = rd_f32(data, &mut o)?;
        let oy = rd_f32(data, &mut o)?;
        let oz = rd_f32(data, &mut o)?;
        let yaw = rd_f32(data, &mut o)?;
        let track_count = rd_u16(data, &mut o)? as usize;
        let rig_kind = rd_u16(data, &mut o)?;
        let _r0 = rd_u32(data, &mut o)?;
        let _r1 = rd_u32(data, &mut o)?;
        let _r2 = rd_u32(data, &mut o)?;

        let mut tracks = Vec::with_capacity(track_count);
        for _ in 0..track_count {
            let bone_hash = rd_u32(data, &mut o)?;
            if o + 4 > data.len() {
                return Err("EOF in track header".into());
            }
            let channels = data[o];
            o += 4;
            let rot = if channels & 1 != 0 {
                let mut v = Vec::with_capacity(frame_count as usize);
                for _ in 0..frame_count {
                    let x = rd_f32(data, &mut o)?;
                    let y = rd_f32(data, &mut o)?;
                    let z = rd_f32(data, &mut o)?;
                    let w = rd_f32(data, &mut o)?;
                    v.push(Quat::new(x, y, z, w).normalize());
                }
                Some(v)
            } else {
                None
            };
            let trans = if channels & 2 != 0 {
                let mut v = Vec::with_capacity(frame_count as usize);
                for _ in 0..frame_count {
                    let x = rd_f32(data, &mut o)?;
                    let y = rd_f32(data, &mut o)?;
                    let z = rd_f32(data, &mut o)?;
                    v.push(Vec3::new(x, y, z));
                }
                Some(v)
            } else {
                None
            };
            tracks.push(BoneTrack { bone_hash, rot, trans });
        }
        actors.push(ActorClip {
            root_offset: Vec3::new(ox, oy, oz),
            root_yaw: yaw,
            rig_kind,
            tracks,
        });
    }

    // Prefer female (`rig_kind == 1`) actor if present (supports both 1-actor solo & 2-actor VISF clips!).
    let chosen = actors
        .iter()
        .position(|a| a.rig_kind == 1)
        .unwrap_or_else(|| if actors.len() >= 2 { 1 } else { 0 });
    let actor = actors.swap_remove(chosen);

    Ok(SoloPanimPose {
        label,
        file_name,
        fps: if fps > 0.0 { fps } else { 30.0 },
        frame_count,
        looping: (flags & 1) != 0,
        actor,
    })
}

#[derive(Deserialize)]
struct PoseManifestEntry {
    file: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct PoseManifest {
    poses: Vec<PoseManifestEntry>,
}

fn prettify_stem(stem: &str) -> String {
    let clean = stem.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '-');
    let src = if clean.is_empty() { stem } else { clean };
    src.split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chs = w.chars();
            match chs.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

static CUSTOM_POSES: OnceLock<Mutex<Vec<SoloPanimPose>>> = OnceLock::new();

pub fn reload_custom_poses() -> usize {
    let dir = sdk::data_dir().join("poses");
    let _ = fs::create_dir_all(&dir);

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1) Load ordered entries from `poses.json` first if present.
    let manifest_path = dir.join("poses.json");
    if let Ok(text) = fs::read_to_string(&manifest_path) {
        if let Ok(m) = serde_json::from_str::<PoseManifest>(&text) {
            for entry in m.poses {
                let p = dir.join(&entry.file);
                if let Ok(bytes) = fs::read(&p) {
                    let stem = Path::new(&entry.file)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&entry.file);
                    let lbl = entry.label.unwrap_or_else(|| prettify_stem(stem));
                    match parse_solo_panim(&bytes, lbl, entry.file.clone()) {
                        Ok(pose) => {
                            seen.insert(entry.file.to_ascii_lowercase());
                            out.push(pose);
                        }
                        Err(e) => sdk::log(&format!("lucia_emotes: skip {}: {e}", entry.file)),
                    }
                }
            }
        }
    }

    // 2) Auto-discover any extra user-dropped `*.panim` files in `mods\lucia_emotes\poses\`.
    if let Ok(rd) = fs::read_dir(&dir) {
        let mut extras: Vec<_> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let ext = p.extension()?.to_str()?;
                if ext.eq_ignore_ascii_case("panim") {
                    Some(p)
                } else {
                    None
                }
            })
            .collect();
        extras.sort();
        for p in extras {
            let Some(fname) = p.file_name().and_then(|s| s.to_str()).map(str::to_owned) else {
                continue;
            };
            if seen.contains(&fname.to_ascii_lowercase()) {
                continue;
            }
            if let Ok(bytes) = fs::read(&p) {
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname);
                let lbl = prettify_stem(stem);
                match parse_solo_panim(&bytes, lbl, fname.clone()) {
                    Ok(pose) => {
                        seen.insert(fname.to_ascii_lowercase());
                        out.push(pose);
                    }
                    Err(e) => sdk::log(&format!("lucia_emotes: skip drop-in {fname}: {e}")),
                }
            }
        }
    }

    let count = out.len();
    let lock = CUSTOM_POSES.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = lock.lock() {
        *guard = out;
    }
    sdk::log(&format!("lucia_emotes: loaded {count} custom solo .panim pose(s) from {}", dir.display()));
    count
}

pub fn custom_pose_count() -> usize {
    CUSTOM_POSES
        .get()
        .and_then(|m| m.lock().ok())
        .map(|v| v.len())
        .unwrap_or(0)
}

pub fn custom_pose_label(idx: usize) -> Option<String> {
    CUSTOM_POSES
        .get()?
        .lock()
        .ok()?
        .get(idx)
        .map(|p| p.label.clone())
}

pub fn custom_pose_clone(idx: usize) -> Option<SoloPanimPose> {
    CUSTOM_POSES.get()?.lock().ok()?.get(idx).cloned()
}

// ============================================================================
// Native Rockstar `anim.rpf` Emote Catalog (In-Wheel `EMOTES` Tab: 8 Slots)
// ============================================================================

#[derive(Clone, Copy)]
pub struct NativeClip {
    pub label: &'static str,
    pub dict: &'static str,
    pub clip: &'static str,
    pub looping: bool,
}

impl NativeClip {
    #[inline]
    pub fn dict_hash(&self) -> u32 {
        joaat32(self.dict)
    }

    #[inline]
    pub fn clip_hash(&self) -> u32 {
        joaat32(self.clip)
    }
}

#[derive(Clone, Copy)]
pub enum SlotKind {
    Native(&'static [NativeClip]),
    CustomPanim,
    CycleMood,
    StopEmote,
}

#[derive(Clone, Copy)]
pub struct WheelSlotDef {
    pub category: &'static str,
    pub icon: IconKind,
    pub kind: SlotKind,
}

// --- Slot 0: TWERK (18 verified native twerk clips, starting with proven live clips!) ---
const SLOT_TWERK: &[NativeClip] = &[
    NativeClip {
        label: "面向前蹲电臀舞",
        dict: "ambient@scenarios@prop@stripperpole@front@dance@twerk@dancer@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "舞台倚靠电臀舞",
        dict: "ambient@scenarios@lean@stage@dance@twerk@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "站立电臀舞",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk",
        clip: "1f_standing_loop_ped_00",
        looping: true,
    },
    NativeClip {
        label: "手撑地电臀舞",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk",
        clip: "1f_hands_on_ground_loop_ped_00",
        looping: true,
    },
    NativeClip {
        label: "下压电臀舞",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk",
        clip: "1f_standing_to_hands_on_ground_ped_00",
        looping: true,
    },
    NativeClip {
        label: "起身电臀舞",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk",
        clip: "1f_hands_on_ground_to_standing_ped_00",
        looping: true,
    },
    NativeClip {
        label: "街头电臀舞 (风格 A)",
        dict: "ambient@scenarios@stand@dance@twerk@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "街头电臀舞 (风格 B)",
        dict: "ambient@scenarios@stand@dance@twerk@female_b@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "俱乐部电臀舞律动",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_group",
        clip: "loop_1m_2f_ped_01",
        looping: true,
    },
    NativeClip {
        label: "电臀弹跳 1",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_group",
        clip: "action_1m_2f_01_ped_01",
        looping: true,
    },
    NativeClip {
        label: "电臀弹跳 2",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_group",
        clip: "action_1m_2f_02_ped_01",
        looping: true,
    },
    NativeClip {
        label: "电臀弹跳 3",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_group",
        clip: "action_1m_2f_03_ped_01",
        looping: true,
    },
    NativeClip {
        label: "电臀弹跳 4",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_group",
        clip: "action_1m_2f_04_ped_01",
        looping: true,
    },
    NativeClip {
        label: "双人炫技电臀舞",
        dict: "scripted@non_interactive_events@ped_twerk@showoff_twerk_duo",
        clip: "action_1m1f_ped_01",
        looping: true,
    },
    NativeClip {
        label: "仰卧地板电臀舞",
        dict: "ambient@scenarios@prop@stripperpole@onback@dance@twerk@dancer@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "栏杆倚靠电臀舞",
        dict: "ambient@scenarios@lean@railing@dance@twerk@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "卡座倚靠电臀舞",
        dict: "ambient@scenarios@lean@booth@dance@twerk@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感倚靠摇摆",
        dict: "ambient@scenarios@lean@railing@front@dance@sexy@female_a@average@base",
        clip: "base",
        looping: true,
    },
];

// --- Slot 1: SEDUCTIVE DANCE (13 verified hip-hop, latin & cage clips) ---
const SLOT_DANCE: &[NativeClip] = &[
    NativeClip {
        label: "性感嘻哈 (最强)",
        dict: "ambient@scenarios@stand@dance@hiphop@sexy@max@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感嘻哈 (强)",
        dict: "ambient@scenarios@stand@dance@hiphop@sexy@high@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感嘻哈 (中)",
        dict: "ambient@scenarios@stand@dance@hiphop@sexy@med@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感嘻哈 (弱)",
        dict: "ambient@scenarios@stand@dance@hiphop@sexy@low@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感拉丁 (强)",
        dict: "ambient@scenarios@stand@dance@latin@sexy@high@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感拉丁 (举手)",
        dict: "ambient@scenarios@stand@dance@latin@sexy@handsinair@high@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "性感拉丁 (慢速)",
        dict: "ambient@scenarios@stand@dance@latin@sexy@low@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "笼中舞姿势 A",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_a_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "笼中舞摇摆 A",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_a_idle_v1_ped_00",
        looping: true,
    },
    NativeClip {
        label: "笼中舞姿势 B",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_b_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "笼中舞摇摆 B",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_b_idle_v1_ped_00",
        looping: true,
    },
    NativeClip {
        label: "笼中舞姿势 C",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_c_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "笼中舞姿势 D",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_d_base_ped_00",
        looping: true,
    },
];

// --- Slot 2: STRIP & TEASE (17 verified private-dance, strip-tease & VIP clips) ---
const SLOT_TEASE: &[NativeClip] = &[
    NativeClip {
        label: "正面贴身循环",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "loop_front_1m_1f_ped_00",
        looping: true,
    },
    NativeClip {
        label: "背面贴身循环",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "loop_rear_1m_1f_ped_00",
        looping: true,
    },
    NativeClip {
        label: "上位贴身循环",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "loop_top_1m_1f_ped_00",
        looping: true,
    },
    NativeClip {
        label: "正面挑逗花式",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "flourish_front_1_1m_1f_ped_00",
        looping: true,
    },
    NativeClip {
        label: "背面挑逗花式",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "flourish_rear_1_1m_1f_ped_00",
        looping: true,
    },
    NativeClip {
        label: "派对女孩律动 1",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "party_girl_loop_01_ped_00",
        looping: true,
    },
    NativeClip {
        label: "派对女孩律动 2",
        dict: "scripted@non_interactive_events@club@delights@private_dance@dancer_private_dance",
        clip: "party_girl_loop_02_ped_00",
        looping: true,
    },
    NativeClip {
        label: "脱衣挑逗 A",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_a_top_down_ped_00",
        looping: true,
    },
    NativeClip {
        label: "脱衣挑逗 B",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_b_top_down_ped_00",
        looping: true,
    },
    NativeClip {
        label: "脱衣挑逗 C",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_c_top_down_ped_00",
        looping: true,
    },
    NativeClip {
        label: "脱衣挑逗 D",
        dict: "scripted@businesses@strip_club@delights@cage_dancers@dancer_a",
        clip: "pose_d_top_down_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 上身脱衣挑逗",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "top_off_pose_x_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 姿势 X 基础",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "pose_x_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 花式 1",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "pose_x_flourish_01_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 花式 2",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "pose_x_flourish_02_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 炫技 1",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "pose_x_no_contact_01_ped_00",
        looping: true,
    },
    NativeClip {
        label: "VIP 炫技 2",
        dict: "scripted@businesses@strip_club@joh@club_joh_vip_pole_dancer@pose_x",
        clip: "pose_x_no_contact_02_ped_00",
        looping: true,
    },
];

// --- Slot 3: FLOOR & LOUNGE (8 verified floor-dancer, sunbathe & yoga poses) ---
const SLOT_FLOOR: &[NativeClip] = &[
    NativeClip {
        label: "地板姿势 G",
        dict: "scripted@non_interactive_events@club@floor_dancer@pose_h_and_g",
        clip: "pose_g_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "地板姿势 G 挑逗",
        dict: "scripted@non_interactive_events@club@floor_dancer@pose_h_and_g",
        clip: "pose_g_react_ped_00",
        looping: true,
    },
    NativeClip {
        label: "地板姿势 H",
        dict: "scripted@non_interactive_events@club@floor_dancer@pose_h_and_g",
        clip: "pose_h_base_ped_00",
        looping: true,
    },
    NativeClip {
        label: "地板姿势 H 挑逗",
        dict: "scripted@non_interactive_events@club@floor_dancer@pose_h_and_g",
        clip: "pose_h_react_ped_00",
        looping: true,
    },
    NativeClip {
        label: "高难度地板挑逗",
        dict: "scripted@non_interactive_events@club@floor_dancer@pose_h_and_g",
        clip: "pose_f_high_react_ped_00",
        looping: true,
    },
    NativeClip {
        label: "日光浴 (趴卧)",
        dict: "ambient@scenarios@lying@ground@sunbathe@facedown@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "日光浴 (仰卧)",
        dict: "ambient@scenarios@lying@ground@sunbathe@faceup@female_a@average@base",
        clip: "base",
        looping: true,
    },
    NativeClip {
        label: "地面瑜伽姿势",
        dict: "ambient@scenarios@sit@ground@yoga@female_a@average@base",
        clip: "base",
        looping: true,
    },
];

// --- Slot 4: FLIRT & MODEL (15 verified selfie, dancer-stance & club poses) ---
const SLOT_FLIRT: &[NativeClip] = &[
    NativeClip {
        label: "调情凝视",
        dict: "ambient@iteminteraction@cellphone@rh@portrait@camera@selfie@poses@storyped@female",
        clip: "lucia_buddy_gaze_lucia",
        looping: true,
    },
    NativeClip {
        label: "魅惑凝视",
        dict: "ambient@iteminteraction@cellphone@rh@portrait@camera@selfie@poses@storyped@female",
        clip: "lucia_buddy_gaze_var_lucia",
        looping: true,
    },
    NativeClip {
        label: "飞吻姿势",
        dict: "ambient@iteminteraction@cellphone@rh@portrait@camera@selfie@poses@storyped@female",
        clip: "lucia_buddy_kiss_var_lucia",
        looping: true,
    },
    NativeClip {
        label: "模特站姿",
        dict: "ambient@iteminteraction@cellphone@rh@portrait@camera@selfie@poses@storyped@female",
        clip: "lucia_buddy_base_var_lucia",
        looping: true,
    },
    NativeClip {
        label: "自信直视",
        dict: "ambient@iteminteraction@cellphone@rh@portrait@camera@selfie@poses@storyped@female",
        clip: "lucia_buddy_staredown_lucia",
        looping: true,
    },
    NativeClip {
        label: "舞者站姿循环",
        dict: "scripted@non_interactive_events@club@dancers_hangout@stand",
        clip: "stand_loop_ped_00",
        looping: true,
    },
    NativeClip {
        label: "诱惑待机 1",
        dict: "scripted@non_interactive_events@club@dancers_hangout@stand",
        clip: "stand_idle_01_ped_00",
        looping: true,
    },
    NativeClip {
        label: "诱惑待机 2",
        dict: "scripted@non_interactive_events@club@dancers_hangout@stand",
        clip: "stand_idle_02_ped_00",
        looping: true,
    },
    NativeClip {
        label: "诱惑待机 3",
        dict: "scripted@non_interactive_events@club@dancers_hangout@stand",
        clip: "stand_idle_03_ped_00",
        looping: true,
    },
    NativeClip {
        label: "诱惑待机 4",
        dict: "scripted@non_interactive_events@club@dancers_hangout@stand",
        clip: "stand_idle_04_ped_00",
        looping: true,
    },
    NativeClip {
        label: "俱乐部姿势 高位左",
        dict: "scripted@non_interactive_events@club@delights@dance_interactions@high",
        clip: "base_high_left_ped_00",
        looping: true,
    },
    NativeClip {
        label: "俱乐部动作 高位左",
        dict: "scripted@non_interactive_events@club@delights@dance_interactions@high",
        clip: "action_high_left_ped_00",
        looping: true,
    },
    NativeClip {
        label: "俱乐部姿势 高位右",
        dict: "scripted@non_interactive_events@club@delights@dance_interactions@high",
        clip: "base_high_right_ped_00",
        looping: true,
    },
    NativeClip {
        label: "俱乐部姿势 低位左",
        dict: "scripted@non_interactive_events@club@delights@dance_interactions@low",
        clip: "base_low_left_ped_00",
        looping: true,
    },
    NativeClip {
        label: "俱乐部动作 低位右",
        dict: "scripted@non_interactive_events@club@delights@dance_interactions@low",
        clip: "action_low_right_ped_00",
        looping: true,
    },
];

pub const WHEEL_SLOTS: [WheelSlotDef; 8] = [
    WheelSlotDef { category: "电臀舞", icon: IconKind::Twerk, kind: SlotKind::Native(SLOT_TWERK) },
    WheelSlotDef { category: "性感舞蹈", icon: IconKind::Dance, kind: SlotKind::Native(SLOT_DANCE) },
    WheelSlotDef { category: "脱衣挑逗", icon: IconKind::Tease, kind: SlotKind::Native(SLOT_TEASE) },
    WheelSlotDef { category: "地板与倚卧", icon: IconKind::Floor, kind: SlotKind::Native(SLOT_FLOOR) },
    WheelSlotDef { category: "调情与摆拍", icon: IconKind::Flirt, kind: SlotKind::Native(SLOT_FLIRT) },
    WheelSlotDef { category: "自定义姿势", icon: IconKind::Custom, kind: SlotKind::CustomPanim },
    WheelSlotDef { category: "面部神情", icon: IconKind::Mood, kind: SlotKind::CycleMood },
    WheelSlotDef { category: "停止表情", icon: IconKind::Stop, kind: SlotKind::StopEmote },
];

pub fn variant_count(slot: usize) -> usize {
    match WHEEL_SLOTS[slot % 8].kind {
        SlotKind::Native(clips) => clips.len().max(1),
        SlotKind::CustomPanim => custom_pose_count().max(1),
        SlotKind::CycleMood => 5,
        SlotKind::StopEmote => 1,
    }
}

pub fn variant_label(slot: usize, var_idx: usize) -> String {
    match WHEEL_SLOTS[slot % 8].kind {
        SlotKind::Native(clips) => clips[var_idx % clips.len()].label.to_string(),
        SlotKind::CustomPanim => {
            let n = custom_pose_count();
            if n == 0 {
                "把 .panim 放进 poses/".to_string()
            } else {
                custom_pose_label(var_idx % n).unwrap_or_else(|| "自定义姿势".to_string())
            }
        }
        SlotKind::CycleMood => crate::face::FaceMood::from_usize(var_idx % 5).label().to_string(),
        SlotKind::StopEmote => "停止当前表情".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_native_slots_have_valid_hashes() {
        let mut total_clips = 0usize;
        for slot in &WHEEL_SLOTS {
            if let SlotKind::Native(clips) = slot.kind {
                assert!(!clips.is_empty(), "empty native slot {}", slot.category);
                for c in clips {
                    assert_ne!(c.dict_hash(), 0, "zero dict hash for {}", c.label);
                    assert_ne!(c.clip_hash(), 0, "zero clip hash for {}", c.label);
                    total_clips += 1;
                }
            }
        }
        assert!(total_clips >= 70, "expected >= 70 native clips, got {total_clips}");
    }

    #[test]
    fn parses_compiled_solo_panim_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("poses");
        let mut parsed = 0usize;
        for entry in fs::read_dir(&dir).expect("poses dir") {
            let p = entry.unwrap().path();
            if p.extension().and_then(|s| s.to_str()) == Some("panim") {
                let bytes = fs::read(&p).unwrap();
                let pose = parse_solo_panim(&bytes, "test".into(), "test.panim".into()).expect("valid panim");
                assert_eq!(pose.actor.rig_kind, 1);
                assert!(pose.frame_count >= 1);
                assert!(pose.actor.tracks.len() >= 30);
                parsed += 1;
            }
        }
        assert_eq!(parsed, 12, "expected 12 compiled starter solo .panim poses");
    }
}
