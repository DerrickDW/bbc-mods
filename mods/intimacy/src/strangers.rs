//! Adapted from kob-apps' Strangers contribution in fxceless/VISF #33.
//! **Strangers**: remembers every woman Jason picks up (her model, everything she wears, her photo) and
//! shows them in their own phone app, where they can be called over again. `pester.rs` draws the app.
//!
//! Kept in `strangers\` beside the runner's exe, outside the mod's own files, so updates don't lose it:
//! - `people.txt`: one line per person,
//! - a small local BC1 portrait file for each saved contact.

use std::collections::HashSet;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::bootycall::CompanionSpec;
use crate::math::Vec3;
use crate::pester::{self, PESTER_PROFILES, PesterProfile};
use crate::rva::{entity_handle, is_ped_live, item_def_exists, ped_model_number};
use crate::strangers_photo as photo;
use crate::strangers_textures as art;
use crate::undress::{self, FemaleNudeProfile, Piece};

/// Phone pictures used as photo slots: card backs no screen shows. The last one is the "nobody yet" card.
pub(super) const SLOT_TEX: [u64; 32] = [
    0xACF6_200D_D84B_08CB,
    0x1197_7B20_A2ED_734D,
    0x5BB2_4284_6E6F_E854,
    0x2D7F_CE4F_E667_27B7,
    0x3311_07B3_E309_3DF0,
    0xF0DA_58E1_5405_CA32,
    0xF518_305D_1AC3_8C75,
    0xF387_5F81_1112_F940,
    0x5484_D1DC_68FA_B160,
    0xF9CC_5187_8D1F_8051,
    0xB35E_D78B_2153_395D,
    0x48AD_A443_7F04_1A66,
    0x67A0_2AB0_4573_C74A,
    0x469C_69E0_AE7C_882F,
    0xB7B1_EEDA_923D_4F38,
    0xD9C3_5D4E_D573_85BA,
    0xB980_07C6_D225_A863,
    0x1F91_9A7D_C59C_EC0B,
    0xFCE4_38A8_1C58_0E2E,
    0x8E76_54D8_6CB8_093B,
    0x7AA5_ECDF_2F3F_3D3C,
    0xA6AA_FBA1_A489_3901,
    0x9AF1_D3C8_3D28_D8E2,
    0xE9D3_9B3E_BE70_FE42,
    0xD538_7101_C6E8_995C,
    0x3CFC_92CE_84C7_6623,
    0x9BF8_50E7_7E9F_5B0A,
    0xEB41_51FA_0954_7563,
    0x8382_3401_60FE_D3CC,
    0xD7EA_697A_D468_7C39,
    0xD398_0305_B011_62B9,
    0xB92A_067A_477E_A2A9,
];
pub const CAPACITY: usize = 31;

const NAMES: [&str; 64] = [
    "Rosie",
    "Dani",
    "Marina",
    "Tiana",
    "Jess",
    "Noelle",
    "Alana",
    "Brooke",
    "Carla",
    "Dahlia",
    "Erika",
    "Faith",
    "Gemma",
    "Holly",
    "Inez",
    "Jolene",
    "Kayla",
    "Leah",
    "Maya",
    "Nadia",
    "Olivia",
    "Paige",
    "Quinn",
    "Renee",
    "Sasha",
    "Tori",
    "Uma",
    "Vera",
    "Wendy",
    "Ximena",
    "Yara",
    "Zara",
    "Abby",
    "Bella",
    "Corinne",
    "Delia",
    "Esme",
    "Fiona",
    "Grace",
    "Heidi",
    "Ivy",
    "Joanna",
    "Keira",
    "Lena",
    "Molly",
    "Nina",
    "Opal",
    "Penny",
    "Rhea",
    "Stella",
    "Trina",
    "Valentina",
    "Willow",
    "Yvonne",
    "Aaliyah",
    "Blair",
    "Carmela",
    "Destiny",
    "Eva",
    "Frankie",
    "Gwen",
    "Iris",
    "Josie",
    "Kelsey",
];

/// Public pickup spots: nobody is asked to wait inside a club.
const SPOTS: [(Vec3, &str); 8] = [
    (pester::GYM_AJAX_POS, "North Vice Beach"),
    (pester::GYM_VENUS_POS, "South Beach"),
    (pester::GYM_ZENITH_POS, "Downtown South"),
    (pester::GYM_DYNAMIX_POS, "Crosstown"),
    (pester::SPOT_OCEAN_BEACH_POS, "Ocean Beach"),
    (pester::SPOT_RICO_HUXLEY_POS, "the Rico Huxley Hotel"),
    (pester::CLUB_THE_VAULT_POS, "The Vault"),
    (pester::CLUB_DOIGT_DOR_POS, "Doigt d'Or"),
];

#[derive(Clone, Debug, PartialEq)]
struct Person {
    slot: usize,
    name: String,
    age: u32,
    model_key: u64,
    is_club: bool,
    met_day: u64,
    pos: [f32; 3],
    pieces: Vec<Piece>,
}

struct LookJob {
    ped: usize,
    handle: u32,
    pieces: Vec<Piece>,
    next_ms: u64,
    /// How many of the model's stock looks were asked to load so far.
    look_idx: u32,
    first_look: u32,
    tries: u32,
}

struct Book {
    loaded: bool,
    people: Vec<Person>,
    roster: Option<Arc<[PesterProfile]>>,
    generation: [u64; CAPACITY],
    read_only: bool,
}

impl Book {
    // The game may retain a loaded texture by ID. A deleted slot becomes eligible on next launch.
    fn free_slot(&self) -> Option<usize> {
        (0..CAPACITY).find(|&s| self.generation[s] == 0 && !self.people.iter().any(|p| p.slot == s))
    }

    const fn new() -> Self {
        Self {
            loaded: false,
            people: Vec::new(),
            roster: None,
            generation: [0; CAPACITY],
            read_only: false,
        }
    }
}
static BOOK: Mutex<Book> = Mutex::new(Book::new());
static JOB: Mutex<Option<LookJob>> = Mutex::new(None);
static HAS_JOB: AtomicBool = AtomicBool::new(false);

static ENABLED: AtomicBool = AtomicBool::new(false);
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}
pub fn set_enabled(on: bool) {
    if on && !art::ready() {
        tracing::warn!("intimacy/strangers: unavailable on this game or runner build");
        return;
    }
    if on {
        // Publish saved photos before the first UI streaming request can cache
        // a blank card. Keep all filesystem access out of the storage callback.
        with_book(|_| ());
    }
    ENABLED.store(on, Ordering::Release);
    if !on {
        photo::cancel();
    }
}

pub(super) fn dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.join("strangers"))
}

/// Recheck the generation under the book lock so a late worker can't overwrite a new contact.
pub fn store_portrait(slot: usize, generation: u64, data: &[u8]) -> bool {
    if !enabled() || slot >= CAPACITY {
        return false;
    }
    with_book(|b| b.generation[slot] == generation && b.people.iter().any(|p| p.slot == slot) && art::store(slot, data))
}

/// Photo slot shown by `tex`, if it is one of ours.
pub fn slot_of_tex(tex: u64) -> Option<usize> {
    SLOT_TEX.iter().position(|&t| t == tex)
}

// ---------------------------------------------------------------------------------------------------
// people.txt
// ---------------------------------------------------------------------------------------------------

fn to_line(p: &Person) -> String {
    let pieces: Vec<String> = p
        .pieces
        .iter()
        .map(|c| format!("{:08x}:{:08x}:{:08x}", c.item, c.variant, c.slot))
        .collect();
    format!(
        "{}|{}|{}|{:016x}|{}|{}|{:.2},{:.2},{:.2}|{}",
        p.slot,
        p.name,
        p.age,
        p.model_key,
        p.is_club as u8,
        p.met_day,
        p.pos[0],
        p.pos[1],
        p.pos[2],
        pieces.join(",")
    )
}

fn piece_from(text: &str) -> Option<Piece> {
    let v: Vec<u32> = text
        .split(':')
        .map(|s| u32::from_str_radix(s, 16).ok())
        .collect::<Option<_>>()?;
    let [item, variant, slot] = v.try_into().ok()?;
    Some(Piece { item, variant, slot })
}

fn from_line(line: &str) -> Option<Person> {
    let f: Vec<&str> = line.trim().split('|').collect();
    if f.len() != 8 {
        return None;
    }
    let pos: Vec<f32> = f[6].split(',').map(|v| v.parse().ok()).collect::<Option<_>>()?;
    let p = Person {
        slot: f[0].parse().ok()?,
        name: f[1].replace('\0', ""),
        age: f[2].parse().ok()?,
        model_key: u64::from_str_radix(f[3], 16).ok()?,
        is_club: f[4] == "1",
        met_day: f[5].parse().ok()?,
        pos: pos.try_into().ok()?,
        pieces: f[7].split(',').map(piece_from).collect::<Option<_>>()?,
    };
    (p.slot < CAPACITY
        && (18..=99).contains(&p.age)
        && NAMES.contains(&p.name.as_str())
        && p.model_key != 0
        && p.met_day < 1_000_000
        && matches!(f[4], "0" | "1")
        && p.pos.iter().all(|v| v.is_finite() && v.abs() < 100_000.0)
        && (1..=400).contains(&p.pieces.len()))
    .then_some(p)
}

fn load_people(path: &Path) -> Result<Vec<Person>, String> {
    let meta = match path.metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
        Ok(m) => m,
    };
    if meta.len() > 512 * 1024 {
        return Err("contact file too large".into());
    }
    let mut out: Vec<Person> = Vec::new();
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let p = from_line(line).ok_or("invalid contact record")?;
        if out.iter().any(|q| q.slot == p.slot || q.name == p.name) {
            return Err("duplicate contact record".into());
        }
        out.push(p);
    }
    Ok(out)
}

fn save_to(d: &Path, people: &[Person]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(d)?;
    let tmp = d.join(format!("people-{}-{}.tmp", std::process::id(), crate::now_ms()));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        for p in people {
            writeln!(f, "{}", to_line(p))?;
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, d.join("people.txt"))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn save_people(b: &Book) -> bool {
    if b.read_only {
        return false;
    }
    let Some(d) = dir() else { return false };
    if let Err(e) = save_to(&d, &b.people) {
        tracing::warn!("intimacy/strangers: contacts unchanged on disk: {e}");
        return false;
    }
    true
}

// Native UI can keep label pointers beyond the card's lifetime. Allocate the fixed
// name/area vocabulary once and use VISF's dynamic label ring for the visible date.
struct Labels {
    name: CString,
    matched: CString,
    invite: CString,
}
fn labels(i: usize) -> &'static Labels {
    static LABELS: OnceLock<[Labels; NAMES.len()]> = OnceLock::new();
    &LABELS.get_or_init(|| {
        std::array::from_fn(|i| {
            let name = NAMES[i];
            Labels {
                name: CString::new(name).unwrap(),
                matched: CString::new(format!("Message {name} on WhatUp!")).unwrap(),
                invite: CString::new(format!("Meet up with {name}?")).unwrap(),
            }
        })
    })[i]
}

pub fn details(slot: usize) -> Option<String> {
    with_book(|b| {
        b.people.iter().find(|p| p.slot == slot).map(|p| {
            let (_, area) = nearest_spot(Vec3::new(p.pos[0], p.pos[1], p.pos[2]));
            format!(
                "Met near {area} on {}. Press Y or Delete twice to remove.",
                day_text(p.met_day)
            )
        })
    })
}

/// Calendar date from days since 1970 (Howard Hinnant's algorithm).
fn day_text(day: u64) -> String {
    const M: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let z = day as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{} {} {y}", doy - (153 * mp + 2) / 5 + 1, M[(m - 1) as usize])
}

fn nearest_spot(p: Vec3) -> (Vec3, &'static str) {
    SPOTS
        .into_iter()
        .min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)))
        .unwrap_or(SPOTS[0])
}

fn card(p: &Person) -> PesterProfile {
    let met = Vec3::new(p.pos[0], p.pos[1], p.pos[2]);
    let (spot, area) = nearest_spot(met);
    let i = NAMES.iter().position(|n| *n == p.name).expect("validated contact name");
    let l = labels(i);
    PesterProfile {
        display_name: NAMES[i],
        display_name_cstr: &l.name,
        card_name_cstr: &l.name,
        occupation_cstr: if p.is_club {
            c"Met at a club"
        } else {
            c"Met on the street"
        },
        bio_cstr: c"Press Y or Delete twice to remove.",
        matched_cstr: &l.matched,
        model_key: p.model_key,
        outfit_id: None,
        portrait_tex_id: SLOT_TEX[p.slot],
        pickup_pos: if p.is_club { spot } else { met },
        pickup_area_name: if p.is_club { area } else { "the spot where you met" },
        nude_profile: undress::detect_ambient_female_profile_from_worn(&p.pieces)
            .unwrap_or_else(FemaleNudeProfile::lucia_default),
        chat_opening_cstr: c"Hey you! Wasn't sure you'd ever text me. What are you up to?",
        chat_resp_cstr: &l.invite,
        chat_reply_crib_cstr: c"Yeah, I'm free. Send me the address, I'm on my way!",
        chat_reply_spot_cstr: if p.is_club {
            c"Sure! Pick me up at the spot I sent you."
        } else {
            c"Sure! I'm right where we met, come pick me up."
        },
    }
}

fn nobody() -> PesterProfile {
    PesterProfile {
        display_name: "Nobody yet",
        display_name_cstr: c"Nobody yet",
        card_name_cstr: c"Nobody yet",
        occupation_cstr: c"Strangers you pick up show up here",
        bio_cstr: c"Flirt with someone on the street or in a club. If she says yes, she gets saved here.",
        matched_cstr: c"Nobody yet",
        model_key: 0,
        portrait_tex_id: SLOT_TEX[CAPACITY],
        outfit_id: None,
        ..PESTER_PROFILES[0]
    }
}

fn refresh(b: &mut Book) {
    let mut cards: Vec<PesterProfile> = b.people.iter().map(card).collect();
    if cards.is_empty() {
        cards.push(nobody());
    }
    pester::register_profile_labels(&cards);
    b.roster = Some(Arc::from(cards));
}

fn with_book<R>(f: impl FnOnce(&mut Book) -> R) -> R {
    let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    if !b.loaded {
        b.loaded = true;
        match dir()
            .ok_or_else(|| "missing runner path".to_owned())
            .and_then(|d| load_people(&d.join("people.txt")))
        {
            Ok(people) => {
                for p in &people {
                    art::load(p.slot);
                }
                b.people = people;
            }
            Err(e) => {
                b.read_only = true;
                tracing::warn!("intimacy/strangers: contacts read-only: {e}");
            }
        }
        tracing::info!("intimacy/strangers: {} saved", b.people.len());
        refresh(&mut b);
    }
    f(&mut b)
}

/// Cards for the Strangers app, oldest first; never empty ("nobody yet" has `model_key == 0`).
pub fn roster() -> Arc<[PesterProfile]> {
    with_book(|b| b.roster.as_ref().expect("initialized roster").clone())
}

/// A WhatUp! reply can arrive after the deck has been closed, reordered or shortened.
pub fn chat_profile(cards: &[PesterProfile], slot: usize) -> Option<PesterProfile> {
    if slot >= CAPACITY {
        return None;
    }
    cards
        .iter()
        .find(|p| p.model_key != 0 && p.portrait_tex_id == SLOT_TEX[slot])
        .copied()
}

fn pick_name(taken: &HashSet<&str>, seed: u64) -> &'static str {
    let start = (seed % NAMES.len() as u64) as usize;
    (0..NAMES.len())
        .map(|i| NAMES[(start + i) % NAMES.len()])
        .find(|n| !taken.contains(n))
        .unwrap_or(NAMES[start])
}

fn same_person(p: &Person, model_key: u64, pieces: &[Piece]) -> bool {
    p.model_key == model_key && p.pieces.len() == pieces.len() && p.pieces.iter().all(|x| pieces.contains(x))
}

/// Saves the woman Jason just picked up and returns the name she goes by from now on.
pub fn remember(ped: usize, model_key: u64, pos: Vec3, is_club: bool) -> Option<&'static str> {
    if !enabled()
        || !pester::is_enabled()
        || !is_ped_live(ped)
        || model_key == 0
        || ![pos.x, pos.y, pos.z].iter().all(|x| x.is_finite())
    {
        return None;
    }
    let pieces = undress::worn_pieces(ped);
    if pieces.is_empty() {
        return None;
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let seed = since.as_nanos() as u64 ^ model_key.rotate_left(17);
    let result = with_book(|b| {
        if b.read_only {
            return Err("Could not read contacts. Your original file was left alone.");
        }
        let (slot, name, fresh) = if let Some(i) = b.people.iter().position(|p| same_person(p, model_key, &pieces)) {
            (b.people[i].slot, b.roster.as_ref().unwrap()[i].display_name, false)
        } else {
            let Some(slot) = b.free_slot() else {
                return Err(if b.people.len() == CAPACITY {
                    "Your list is full. Remove a contact and restart to free space."
                } else {
                    "Restart the game to reuse removed contacts' photo slots."
                });
            };
            // Never let an orphaned portrait pass to a newly assigned contact.
            if !art::clear(slot) {
                return Err("Could not clear an old photo. Check the Strangers folder.");
            }
            let taken = b.people.iter().map(|p| p.name.as_str()).collect();
            let name = pick_name(&taken, seed);
            let p = Person {
                slot,
                name: name.into(),
                age: 21 + ((seed >> 8) % 14) as u32,
                model_key,
                is_club,
                met_day: since.as_secs() / 86_400,
                pos: [pos.x, pos.y, pos.z],
                pieces,
            };
            if from_line(&to_line(&p)).is_none() {
                return Err("Could not read this outfit.");
            }
            b.people.push(p);
            if !save_people(b) {
                b.people.pop();
                return Err("Could not save this contact. Check the Strangers folder.");
            }
            refresh(b);
            (slot, name, true)
        };
        b.generation[slot] = b.generation[slot].wrapping_add(1);
        Ok((slot, name, fresh, b.generation[slot]))
    });
    match result {
        Err(msg) => {
            undress::request_toast("STRANGERS", msg, 4.5);
            None
        }
        Ok((slot, name, fresh, generation)) => {
            if fresh {
                undress::request_toast("STRANGERS", &format!("{name} was added to your phone."), 4.0);
            }
            tracing::info!("intimacy/strangers: contact {name}, slot={slot}, new={fresh}");
            if !art::has_photo(slot) {
                photo::start(ped, slot, generation);
            }
            Some(name)
        }
    }
}

pub fn forget(tex: u64) {
    let Some(slot) = slot_of_tex(tex).filter(|&s| s < CAPACITY) else {
        return;
    };
    let result = with_book(|b| {
        let Some(i) = b.people.iter().position(|p| p.slot == slot) else {
            return None;
        };
        if b.read_only || !art::clear(slot) {
            return Some("Could not clear the portrait. Contact kept.".to_owned());
        }
        b.generation[slot] = b.generation[slot].wrapping_add(1);
        let p = b.people.remove(i);
        if !save_people(b) {
            b.people.insert(i, p);
            return Some("Picture cleared but the contact could not be removed.".to_owned());
        }
        refresh(b);
        Some(format!("{} was removed.", p.name))
    });
    if let Some(s) = result {
        undress::request_toast("STRANGERS", &s, 3.0);
    }
}

// ---------------------------------------------------------------------------------------------------
// Giving a called-over stranger her saved look back
// ---------------------------------------------------------------------------------------------------

/// Called right after a companion is spawned: the model appears in a stock look, so queue the saved one.
pub fn on_companion_spawned(ped: usize, spec: &CompanionSpec) {
    if !enabled() || spec.outfit_id.is_some() || spec.is_male() {
        return;
    }
    let pieces = with_book(|b| {
        b.people
            .iter()
            .find(|p| p.model_key == spec.model_key && p.name == spec.display_name)
            .map(|p| p.pieces.clone())
    });
    let (Some(pieces), Some(handle)) = (pieces, entity_handle(ped)) else {
        return;
    };
    let next_ms = crate::now_ms() + 250;
    if let Ok(mut j) = JOB.lock() {
        *j = Some(LookJob {
            ped,
            handle,
            pieces,
            next_ms,
            look_idx: 0,
            first_look: 0,
            tries: 0,
        });
        HAS_JOB.store(true, Ordering::Release);
    }
}

pub fn has_script_work() -> bool {
    HAS_JOB.load(Ordering::Acquire)
}

/// `(pieces to take off, pieces to put on)` to turn `worn` into `saved`.
fn look_steps(worn: &[Piece], saved: &[Piece]) -> (Vec<Piece>, Vec<Piece>) {
    let same =
        |a: &Piece, b: &Piece| a.item == b.item && undress::wear_variant(a.variant) == undress::wear_variant(b.variant);
    (
        worn.iter()
            .filter(|w| !saved.iter().any(|s| same(s, w)))
            .copied()
            .collect(),
        saved
            .iter()
            .filter(|s| !worn.iter().any(|w| same(s, w)))
            .copied()
            .collect(),
    )
}

/// Script thread, under the natives lock.
pub fn pump_script_thread_locked(now_ms: u64) {
    let Ok(mut guard) = JOB.try_lock() else { return };
    let finished = match guard.as_mut() {
        Some(job) if now_ms < job.next_ms => return,
        Some(job) => step_look_job(job, now_ms),
        None => true,
    };
    if finished {
        *guard = None;
        HAS_JOB.store(false, Ordering::Release);
    }
}

/// Returns true when finished.
fn step_look_job(job: &mut LookJob, now_ms: u64) -> bool {
    if !enabled()
        || crate::bootycall::active_companion_ped() != Some(job.ped)
        || !is_ped_live(job.ped)
        || entity_handle(job.ped) != Some(job.handle)
        || undress::is_outfit_in_use(job.ped)
    {
        return true;
    }
    let worn = undress::worn_pieces(job.ped);
    let (off, on) = look_steps(&worn, &job.pieces);
    if off.is_empty() && on.is_empty() {
        tracing::info!(
            "intimacy/strangers: saved look is on (ped={:#x}, {} tries)",
            job.ped,
            job.tries
        );
        return true;
    }
    // Her pieces may belong to another stock look of the same model: load those one after another.
    let missing = on.iter().filter(|p| !item_def_exists(p.item)).count();
    if missing > 0 && job.look_idx < 40 {
        if let Some(model) = ped_model_number(job.ped)
            && let Some(look) = crate::rva::default_model_look(model, job.look_idx)
        {
            let id = u32::from_le_bytes([look[0], look[1], look[2], look[3]]);
            if job.look_idx == 0 {
                job.first_look = id;
            }
            if job.look_idx == 0 || id != job.first_look {
                undress::request_preload_look(model, look);
                job.look_idx += 1;
                job.next_ms = now_ms + 150;
                return false;
            }
        }
        job.look_idx = 40;
        job.next_ms = now_ms + 1_500;
        return false;
    }
    if job.tries >= 4 {
        tracing::warn!(
            "intimacy/strangers: saved look incomplete on ped={:#x}: {} extra, {} missing, {missing} not loaded",
            job.ped,
            off.len(),
            on.len()
        );
        return true;
    }
    // Keep a stock piece in place when its saved replacement isn't available, so nothing goes missing.
    let ready: Vec<Piece> = on.into_iter().filter(|p| item_def_exists(p.item)).collect();
    let off: Vec<Piece> = off
        .into_iter()
        .filter(|w| missing == 0 || ready.iter().any(|r| r.slot == w.slot))
        .collect();
    if let Err(e) = unsafe { undress::apply_contact_outfit_locked(job.ped, &off, &ready) } {
        tracing::warn!("intimacy/strangers: outfit request error={e}");
    }
    job.tries += 1;
    job.next_ms = now_ms + 2_000;
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(item: u32, variant: u32, slot: u32) -> Piece {
        Piece { item, variant, slot }
    }

    fn person() -> Person {
        Person {
            slot: 3,
            name: "Rosie".into(),
            age: 26,
            model_key: 0x34AC_974D_6DDD_663E,
            is_club: true,
            met_day: 20_804,
            pos: [1407.91, -12.5, 7.4],
            pieces: vec![piece(1, 0, 9), piece(0xFFFF_FFFF, 2, 8)],
        }
    }

    #[test]
    fn list_lines_survive_a_round_trip() {
        assert_eq!(from_line(&to_line(&person())), Some(person()));
        for bad in [
            "",
            "1|x",
            "40|Rosie|26|0|0|0|0,0,0|1:2:3",
            "1|Rosie|26|0|0|0|0,0|1:2:3",
            "1|Rosie|26|0|0|0|0,0,0|1:2",
        ] {
            assert_eq!(from_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn dates_read_right() {
        assert_eq!(day_text(0), "1 Jan 1970");
        assert_eq!(day_text(19_782), "29 Feb 2024");
        assert_eq!(day_text(20_804), "17 Dec 2026");
    }

    #[test]
    fn names_are_unique_and_not_in_pester() {
        let all: HashSet<&str> = NAMES.into_iter().collect();
        assert_eq!(all.len(), NAMES.len());
        assert!(PESTER_PROFILES.iter().all(|p| !all.contains(p.display_name)));
        let taken: HashSet<&str> = NAMES[..10].iter().copied().collect();
        assert_eq!(pick_name(&taken, 4), NAMES[10]);
    }

    #[test]
    fn photo_slots_are_unique_and_unused_by_pester() {
        let all: HashSet<u64> = SLOT_TEX.into_iter().collect();
        assert_eq!(all.len(), CAPACITY + 1);
        assert!(PESTER_PROFILES.iter().all(|p| !all.contains(&p.portrait_tex_id)));
    }

    #[test]
    fn look_steps_only_touch_what_differs() {
        let worn = [piece(1, undress::wear_variant(0), 9), piece(2, 5, 8)];
        let saved = [piece(1, 0, 9), piece(3, 1, 8)];
        assert_eq!(look_steps(&worn, &saved), (vec![worn[1]], vec![saved[1]]));
        assert_eq!(look_steps(&saved, &saved), (vec![], vec![]));
    }

    #[test]
    fn deleted_photos_are_never_reassigned_in_session() {
        let mut b = Book::new();
        b.generation[0] = 2;
        b.people.push(Person { slot: 1, ..person() });
        assert_eq!(b.free_slot(), Some(2));
        b.generation.fill(1);
        assert_eq!(b.free_slot(), None);
        assert_eq!(Book::new().free_slot(), Some(0));
    }

    #[test]
    fn contact_file_survives_reopen_and_delete() {
        let dir = std::env::temp_dir().join(format!("strangers-book-{}-{}", std::process::id(), crate::now_ms()));
        let file = dir.join("people.txt");
        assert!(load_people(&file).unwrap().is_empty());
        save_to(&dir, &[person()]).unwrap();
        let original = load_people(&file).unwrap();
        assert_eq!(original, [person()]);
        assert!(same_person(&original[0], person().model_key, &person().pieces));
        save_to(&dir, &[]).unwrap();
        assert!(load_people(&file).unwrap().is_empty());
        std::fs::write(&file, "bad\n").unwrap();
        assert!(load_people(&file).is_err());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn refresh_releases_old_card_snapshots() {
        let mut b = Book::new();
        b.people.push(person());
        refresh(&mut b);
        let old = Arc::downgrade(b.roster.as_ref().unwrap());
        b.people.clear();
        refresh(&mut b);
        assert!(old.upgrade().is_none());
        assert_eq!(b.roster.unwrap()[0].model_key, 0);
    }

    #[test]
    fn pending_chat_follows_the_slot_after_removing_an_earlier_card() {
        let rosie = card(&person());
        let maya = card(&Person {
            slot: 8,
            name: "Maya".into(),
            model_key: 0x1234,
            ..person()
        });
        let original = chat_profile(&[rosie, maya], 8).unwrap().to_companion_spec(1);
        let remaining = chat_profile(&[maya], 8).unwrap().to_companion_spec(0);
        assert_eq!(remaining.display_name, "Maya");
        assert_eq!(remaining.model_key, 0x1234);
        assert_eq!(remaining.prompt_name_hash, original.prompt_name_hash);
        assert_eq!(remaining.rate_usd, 0);
        assert!(chat_profile(&[maya], 3).is_none());
        assert!(chat_profile(&[nobody()], CAPACITY).is_none());
        assert!(chat_profile(&PESTER_PROFILES, 8).is_none());
    }

    #[test]
    fn empty_card_cannot_be_called() {
        assert_eq!(nobody().model_key, 0);
        let c = card(&person());
        assert_eq!((c.display_name, slot_of_tex(c.portrait_tex_id)), ("Rosie", Some(3)));
    }
}
