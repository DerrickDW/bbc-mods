//! Persistent per-protagonist Hair & Face Swap configuration (`hair-face-swap.ini`).
//!
//! Stored beside `mods.ini` in the VODKA / LARP launcher root so GTA VI save files are NEVER modified.
//! Zero external crate dependencies (matches `mods.ini`, `salon-plus.ini`, and `character-swap.ini`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::rva::{Protag, launcher_root};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FaceGroup {
    #[default]
    Stock,
    Cast,
    LocalsAG,
    LocalsHP,
    LocalsQZ,
}

impl FaceGroup {
    pub const ALL: [FaceGroup; 5] = [
        FaceGroup::Stock,
        FaceGroup::Cast,
        FaceGroup::LocalsAG,
        FaceGroup::LocalsHP,
        FaceGroup::LocalsQZ,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Stock => 0,
            Self::Cast => 1,
            Self::LocalsAG => 2,
            Self::LocalsHP => 3,
            Self::LocalsQZ => 4,
        }
    }

    #[inline]
    pub const fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Cast,
            2 => Self::LocalsAG,
            3 => Self::LocalsHP,
            4 => Self::LocalsQZ,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Cast => "cast",
            Self::LocalsAG => "locals_ag",
            Self::LocalsHP => "locals_hp",
            Self::LocalsQZ => "locals_qz",
        }
    }

    #[inline]
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "cast" => Self::Cast,
            "locals_ag" => Self::LocalsAG,
            "locals_hp" => Self::LocalsHP,
            "locals_qz" => Self::LocalsQZ,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stock => "Stock (Default)",
            Self::Cast => "Cast (Story NPCs)",
            Self::LocalsAG => "Locals (A-G)",
            Self::LocalsHP => "Locals (H-P)",
            Self::LocalsQZ => "Locals (Q-Z)",
        }
    }

    #[inline]
    pub fn matches_local_label(self, label: &str) -> bool {
        let first = label
            .chars()
            .find(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('A');
        match self {
            Self::LocalsAG => ('A'..='G').contains(&first),
            Self::LocalsHP => ('H'..='P').contains(&first),
            Self::LocalsQZ => !('A'..='P').contains(&first),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HairSource {
    #[default]
    Stock,
    Story,
    Barber,
    CastNpc,
    LocalsAM,
    LocalsNZ,
}

impl HairSource {
    pub const ALL: [HairSource; 6] = [
        HairSource::Stock,
        HairSource::Story,
        HairSource::Barber,
        HairSource::CastNpc,
        HairSource::LocalsAM,
        HairSource::LocalsNZ,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Stock => 0,
            Self::Story => 1,
            Self::Barber => 2,
            Self::CastNpc => 3,
            Self::LocalsAM => 4,
            Self::LocalsNZ => 5,
        }
    }

    #[inline]
    pub const fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Story,
            2 => Self::Barber,
            3 => Self::CastNpc,
            4 => Self::LocalsAM,
            5 => Self::LocalsNZ,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Story => "story",
            Self::Barber => "barber",
            Self::CastNpc => "cast_npc",
            Self::LocalsAM => "locals_am",
            Self::LocalsNZ => "locals_nz",
        }
    }

    #[inline]
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "story" => Self::Story,
            "barber" => Self::Barber,
            "cast_npc" => Self::CastNpc,
            "locals_am" => Self::LocalsAM,
            "locals_nz" => Self::LocalsNZ,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stock => "Stock / Game Default",
            Self::Story => "Story Hairstyles",
            Self::Barber => "Barber Hairstyles",
            Self::CastNpc => "Cast NPC Hair",
            Self::LocalsAM => "Locals Hair (A-M)",
            Self::LocalsNZ => "Locals Hair (N-Z)",
        }
    }

    #[inline]
    pub const fn is_npc_source(self) -> bool {
        matches!(self, Self::CastNpc | Self::LocalsAM | Self::LocalsNZ)
    }

    #[inline]
    pub fn matches_local_label(self, label: &str) -> bool {
        let first = label
            .chars()
            .find(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('A');
        match self {
            Self::LocalsAM => ('A'..='M').contains(&first),
            Self::LocalsNZ => !('A'..='M').contains(&first),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BeardSource {
    #[default]
    Stock,
    Story,
    Barber,
}

impl BeardSource {
    pub const ALL: [BeardSource; 3] = [
        BeardSource::Stock,
        BeardSource::Story,
        BeardSource::Barber,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Stock => 0,
            Self::Story => 1,
            Self::Barber => 2,
        }
    }

    #[inline]
    pub const fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Story,
            2 => Self::Barber,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Story => "story",
            Self::Barber => "barber",
        }
    }

    #[inline]
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "story" => Self::Story,
            "barber" => Self::Barber,
            _ => Self::Stock,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stock => "Stock / Game Default",
            Self::Story => "Story Beards",
            Self::Barber => "Barber Beards",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtagSwapConfig {
    pub face_group: FaceGroup,
    /// `0` = Stock face; non-zero = 64-bit `mm3_64` donor NPC model key.
    pub face_key: u64,
    pub hair_source: HairSource,
    /// When `hair_source.is_npc_source()`, 64-bit `mm3_64` donor NPC model key (`0` = none).
    pub hair_npc_key: u64,
    /// When `hair_source` is `Story` or `Barber`, 32-bit `joaat` `SLOT_HAIR` item hash (`0` = none).
    pub hair_item: u32,
    /// Optional 32-bit `SLOT_HAIRCOLOR` override (`0` = Donor / Game Default).
    pub hair_color_item: u32,
    /// Jason-only facial hair source (`Stock` / `Story` / `Barber`).
    pub beard_source: BeardSource,
    /// Jason-only 32-bit `SLOT_BEARD` item hash (`0` = none).
    pub beard_item: u32,
    /// Jason-only 32-bit `SLOT_BEARDCOLOR` item hash (`0` = default).
    pub beard_color_item: u32,
    /// Automatically apply the swapped face's native `SLOT_SKINTONE` to avoid neck seams.
    pub auto_skin_tone: bool,
}

impl Default for ProtagSwapConfig {
    fn default() -> Self {
        Self {
            face_group: FaceGroup::Stock,
            face_key: 0,
            hair_source: HairSource::Stock,
            hair_npc_key: 0,
            hair_item: 0,
            hair_color_item: 0,
            beard_source: BeardSource::Stock,
            beard_item: 0,
            beard_color_item: 0,
            auto_skin_tone: true,
        }
    }
}

impl ProtagSwapConfig {
    pub fn is_stock(&self) -> bool {
        self.face_key == 0
            && self.hair_source == HairSource::Stock
            && self.hair_npc_key == 0
            && self.hair_item == 0
            && self.hair_color_item == 0
            && self.beard_source == BeardSource::Stock
            && self.beard_item == 0
            && self.beard_color_item == 0
    }

    pub fn reset_to_stock(&mut self) {
        let auto_skin = self.auto_skin_tone;
        *self = Self::default();
        self.auto_skin_tone = auto_skin;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistState {
    pub schema_version: u32,
    pub enabled: bool,
    pub persist_across_reloads: bool,
    pub lucia: ProtagSwapConfig,
    pub jason: ProtagSwapConfig,
}

impl Default for PersistState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            enabled: true,
            persist_across_reloads: true,
            lucia: ProtagSwapConfig::default(),
            jason: ProtagSwapConfig::default(),
        }
    }
}

impl PersistState {
    #[inline]
    pub fn for_protag(&self, protag: Protag) -> &ProtagSwapConfig {
        match protag {
            Protag::Lucia => &self.lucia,
            Protag::Jason => &self.jason,
        }
    }

    #[inline]
    pub fn for_protag_mut(&mut self, protag: Protag) -> &mut ProtagSwapConfig {
        match protag {
            Protag::Lucia => &mut self.lucia,
            Protag::Jason => &mut self.jason,
        }
    }
}

fn parse_bool(s: &str, default: bool) -> bool {
    match s.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}

fn parse_hex_u64(s: &str) -> u64 {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).unwrap_or(0)
    } else {
        t.parse::<u64>().unwrap_or(0)
    }
}

fn parse_hex_u32(s: &str) -> u32 {
    parse_hex_u64(s) as u32
}

pub fn serialize_ini(state: &PersistState) -> String {
    let mut out = String::with_capacity(512);
    let _ = writeln!(out, "; Hair & Face Swap configuration (zero save-file edits)");
    let _ = writeln!(out, "[general]");
    let _ = writeln!(out, "schema_version = {}", state.schema_version);
    let _ = writeln!(out, "enabled = {}", if state.enabled { 1 } else { 0 });
    let _ = writeln!(
        out,
        "persist_across_reloads = {}",
        if state.persist_across_reloads { 1 } else { 0 }
    );
    let _ = writeln!(out);

    for protag in Protag::ALL {
        let c = state.for_protag(protag);
        let _ = writeln!(out, "[{}]", protag.key_name());
        let _ = writeln!(out, "face_group = {}", c.face_group.as_str());
        let _ = writeln!(out, "face_key = {:#018x}", c.face_key);
        let _ = writeln!(out, "hair_source = {}", c.hair_source.as_str());
        let _ = writeln!(out, "hair_npc_key = {:#018x}", c.hair_npc_key);
        let _ = writeln!(out, "hair_item = {:#010x}", c.hair_item);
        let _ = writeln!(out, "hair_color_item = {:#010x}", c.hair_color_item);
        let _ = writeln!(out, "beard_source = {}", c.beard_source.as_str());
        let _ = writeln!(out, "beard_item = {:#010x}", c.beard_item);
        let _ = writeln!(out, "beard_color_item = {:#010x}", c.beard_color_item);
        let _ = writeln!(
            out,
            "auto_skin_tone = {}",
            if c.auto_skin_tone { 1 } else { 0 }
        );
        let _ = writeln!(out);
    }
    out
}

pub fn deserialize_ini(text: &str) -> PersistState {
    let mut state = PersistState::default();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match section.as_str() {
            "general" | "" => match key.as_str() {
                "schema_version" => state.schema_version = val.parse().unwrap_or(1),
                "enabled" => state.enabled = parse_bool(val, true),
                "persist_across_reloads" => state.persist_across_reloads = parse_bool(val, true),
                _ => {}
            },
            "lucia" | "jason" => {
                let protag = if section == "jason" {
                    Protag::Jason
                } else {
                    Protag::Lucia
                };
                let c = state.for_protag_mut(protag);
                match key.as_str() {
                    "face_group" => c.face_group = FaceGroup::parse(val),
                    "face_key" => c.face_key = parse_hex_u64(val),
                    "hair_source" => c.hair_source = HairSource::parse(val),
                    "hair_npc_key" => c.hair_npc_key = parse_hex_u64(val),
                    "hair_item" => c.hair_item = parse_hex_u32(val),
                    "hair_color_item" => c.hair_color_item = parse_hex_u32(val),
                    "beard_source" => c.beard_source = BeardSource::parse(val),
                    "beard_item" => c.beard_item = parse_hex_u32(val),
                    "beard_color_item" => c.beard_color_item = parse_hex_u32(val),
                    "auto_skin_tone" => c.auto_skin_tone = parse_bool(val, true),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    state
}

pub fn config_path() -> PathBuf {
    launcher_root().join("hair-face-swap.ini")
}

pub fn load_from_path(path: &Path) -> PersistState {
    let Ok(text) = std::fs::read_to_string(path) else {
        return PersistState::default();
    };
    deserialize_ini(&text)
}

pub fn save_to_path(path: &Path, state: &PersistState) -> Result<(), String> {
    let text = serialize_ini(state);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("ini.tmp");
    if std::fs::write(&tmp, &text).is_ok() && std::fs::rename(&tmp, path).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(path, &text).map_err(|e| e.to_string())
}

pub fn load_disk() -> PersistState {
    load_from_path(&config_path())
}

pub fn save_disk(state: &PersistState) {
    let _ = save_to_path(&config_path(), state);
}
