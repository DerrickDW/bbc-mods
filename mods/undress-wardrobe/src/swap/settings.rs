//! Ported from the Protagonist Swap mod alpha 1.4 (github.com/Sweet-Victory/protagonist-swap-mod, commit 7340045,
//! GPL-3.0-or-later; its hooks from Darner's callhook by TrustNo1 and contributors, GPL-3.0-or-later) for ELEVEN's
//! own character-swap menu (12-07). Reviewed line by line before the port: no network, no processes, no registry.
//! The mod's settings: `protagonist-swap.ini` beside the DLL, read again every second while the game
//! runs, and set from the F5 menu (which writes the file). For each of the two leads: which
//! character's look they wear, and which of that character's looks.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wardrobe {
    Off,
    On,
    Auto,
}

/// A character a lead can wear the look of: the name in the file, the name in the menu, and the
/// game's 64-bit key of the character's model (0: the lead as the game has them). The keys are
/// those of Menyoo DX12 3.1.0's names.json (MIT), whose keys for cs_vicki and the two leads are
/// the ones this mod had already.
pub struct Character {
    pub id: &'static str,
    pub name: &'static str,
    pub key: u64,
}

/// The leads: 0 Lucia, 1 Jason.
pub const LEADS: usize = 2;

const LUCIA_AS: &[Character] = &[
    // ELEVEN 12-07: "only switch to lucia mandy and vicki for now so only 3 options" (Bae-Luxe 0x83b2_f7d6_6155_d398,
    // Roxy 0x607d_06da_3e30_8a2c left out for now).
    Character { id: "lucia", name: "Lucia (herself)", key: 0 },
    Character { id: "mandy", name: "Mandy", key: 0x9546_0bfd_b390_7738 },
    Character { id: "vicki", name: "Vicki", key: 0x6307_3d1e_e4a0_783a },
];
const JASON_AS: &[Character] = &[
    Character { id: "jason", name: "Jason (himself)", key: 0 },
    Character { id: "cal", name: "Cal", key: 0x78b2_6fde_4636_0cd8 },
    Character { id: "boobie", name: "Boobie Ike", key: 0x1ac3_3233_2a7e_7c3f },
    Character { id: "drequan", name: "Dre'Quan", key: 0x7bec_e054_2858_499b },
    Character { id: "raul", name: "Raul", key: 0x0520_920f_df95_1443 },
    Character { id: "brian", name: "Brian Heder", key: 0xb691_2a80_ed6c_91a8 },
];

/// The characters offered for a lead.
pub fn roster(lead: usize) -> &'static [Character] {
    if lead == 0 { LUCIA_AS } else { JASON_AS }
}

/// Both leads start as themselves; a character is chosen in the menu.
static CHARACTER: [AtomicUsize; LEADS] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static LOOK: [AtomicUsize; LEADS] = [AtomicUsize::new(0), AtomicUsize::new(0)];
/// On unless the file says off: Lucia's 2 (the wardrobe's things go on, an outfit made for
/// Lucia herself does not), Jason's 1.
/// The file's wardrobe values (kept in the file only: `wardrobe` always answers the game's clothes, larp-mods 12-07).
static WARDROBE: [AtomicU8; LEADS] = [AtomicU8::new(2), AtomicU8::new(1)];
/// larp-mods: whether the outfit was picked in the menu (else a character's bikini, if they have one, is the default).
static PICKED: [AtomicBool; LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static RESTORE: AtomicBool = AtomicBool::new(false);
/// "Swap places" (alpha 1.3): the character a lead plays as is shown as that lead wherever the
/// game has them, so that no scene shows the same character twice (off unless the file or the
/// menu says on).
static PLACES: AtomicBool = AtomicBool::new(false);
/// Whether Lucia has ever played as another character with this settings file. Only then does
/// the mod give her her own look back when she is herself again (`wears::Lead::worn`, "the way
/// back"). Before alpha 1.3.1 that ran for everyone, also with nothing chosen yet: a report of
/// 2026-12-06 (alpha 1.2 and 1.3, another build of the runtime, nobody chosen) crashed at every
/// load right after the mod had read an outfit of Lucia's own with only her head in it, which
/// that rule took for one made as another character.
static SWAPPED: [AtomicBool; LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
/// Held while the file is read or written, so that a read never puts back what the menu has
/// just changed.
static FILE: Mutex<()> = Mutex::new(());

pub fn character_index(lead: usize) -> usize {
    CHARACTER[lead].load(Relaxed).min(roster(lead).len() - 1)
}

pub fn character(lead: usize) -> &'static Character {
    &roster(lead)[character_index(lead)]
}

pub fn look(lead: usize) -> usize {
    // larp-mods: a look set for this session (Undress's nude base) wins over the file, which is re-read every second
    // (run 16: the re-read put "look 0" back one second after Vicki's nude base went on, and she reverted).
    match SESSION_LOOK[lead].load(Relaxed) {
        usize::MAX => LOOK[lead].load(Relaxed),
        n => n,
    }
}

/// larp-mods: the session look (usize::MAX = none).
static SESSION_LOOK: [AtomicUsize; LEADS] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(usize::MAX)];

/// Whether the game's own composed outfits (its wardrobe, barber, shops, a save's) go on a
/// lead who wears a character. AUTO is Lucia's only; for Jason it counts as ON.
pub fn wardrobe(lead: usize) -> Wardrobe {
    // larp-mods (ELEVEN 12-07: "make it so you can wear any clothes as Mandy ... get rid of those options"): always the
    // game's clothes: Lucia's AUTO (her wardrobe and shops dress the character; an outfit made for Lucia's own body is
    // not laid over them), Jason's ON. The file's wardrobe lines are ignored.
    if lead == 0 { Wardrobe::Auto } else { Wardrobe::On }
}

/// The mod off: nobody is dressed in another look, and Lucia gets her own look back.
pub fn restore() -> bool {
    RESTORE.load(Relaxed)
}

/// Whether a lead has ever played as another character (see [`SWAPPED`]).
pub fn swapped(lead: usize) -> bool {
    SWAPPED[lead].load(Relaxed)
}

/// Whether the character a lead plays as is shown as that lead (the two swap places).
pub fn swap_places() -> bool {
    PLACES.load(Relaxed)
}

const HEAD: &str = "\
; Character Swap (pause menu > Mod Settings > Character Swap; engine from the Protagonist Swap mod). Read again while the game runs.
; The menu sets all of these; its changes are written here.
; mod: on, or off (both leads as the game has them).
; lucia: lucia (herself), vicki, mandy, baelux, roxy.   lucia_look: that character's outfit, from 0.
; wardrobe: off (always the look above) or on (the game's wardrobe, barber and shops on Lucia).
; jason_wardrobe: off or on, the same for Jason.
; jason: jason (himself), cal, boobie, drequan, raul, brian.   jason_look: that character's outfit, from 0.
; swap_places: on, the character a lead plays as is shown as that lead (no doubles in scenes); off, as the game has them.
; lucia_was_swapped, jason_was_swapped: kept by the mod (yes once that lead has played as someone else: only then is their own look given back).
";

/// `character-swap.ini` beside `mods.ini` (launcher root: parent of `bin\` for LARP, or exe dir for flat VODKA).
pub fn file() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let root = if dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("native"))
    {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    };
    Some(root.join("character-swap.ini"))
}

fn text_now() -> String {
    let head: String = HEAD.lines().map(|l| format!("{l}\r\n")).collect();
    format!(
        "{head}mod = {}\r\nlucia = {}\r\nlucia_look = {}\r\nwardrobe = {}\r\njason = {}\r\njason_look = {}\r\njason_wardrobe = {}\r\nswap_places = {}\r\nlucia_was_swapped = {}\r\njason_was_swapped = {}\r\nlucia_look_picked = {}\r\njason_look_picked = {}\r\n",
        if restore() { "off" } else { "on" },
        character(0).id,
        look(0),
        if wardrobe(0) == Wardrobe::Off { "off" } else { "on" },
        character(1).id,
        look(1),
        if wardrobe(1) == Wardrobe::Off { "off" } else { "on" },
        if swap_places() { "on" } else { "off" },
        if swapped(0) { "yes" } else { "no" },
        if swapped(1) { "yes" } else { "no" },
        if look_picked(0) { "yes" } else { "no" },
        if look_picked(1) { "yes" } else { "no" },
    )
}

fn summary() -> String {
    format!(
        "settings: mod {}, Lucia as {} look {}, wardrobe {:?}, Jason as {} look {}, wardrobe {:?}, swap places {}",
        if restore() { "OFF" } else { "ON" },
        character(0).name,
        look(0),
        wardrobe(0),
        character(1).name,
        look(1),
        wardrobe(1),
        if swap_places() { "ON" } else { "OFF" }
    )
}

/// Reads the file (writing one if there is none). Returns a line for the log when something
/// changed.
pub fn reload() -> Option<String> {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let path = file()?;
    if !path.exists() {
        let _ = std::fs::write(&path, text_now());
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let before = summary();
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
        let number = v.parse::<usize>().ok().filter(|n| *n < 64);
        let named = |lead: usize| roster(lead).iter().position(|c| c.id == v);
        match k.as_str() {
            "mod" => RESTORE.store(matches!(v.as_str(), "off" | "0"), Relaxed),
            "wardrobe" | "lucia_wardrobe" => WARDROBE[0].store(
                match v.as_str() {
                    // "on" is what "auto" was (and "auto" is still read): the menu has
                    // only OFF and ON for Lucia since 0.6.0.
                    "on" | "1" | "auto" => 2,
                    _ => 0,
                },
                Relaxed,
            ),
            "jason_wardrobe" => WARDROBE[1].store(if matches!(v.as_str(), "off" | "0") { 0 } else { 1 }, Relaxed),
            "swap_places" => PLACES.store(matches!(v.as_str(), "on" | "1"), Relaxed),
            "lucia_was_swapped" => {
                // Never taken back by the file: once yes, yes.
                if matches!(v.as_str(), "yes" | "on" | "1") {
                    SWAPPED[0].store(true, Relaxed);
                }
            }
            "jason_was_swapped" => {
                if matches!(v.as_str(), "yes" | "on" | "1") {
                    SWAPPED[1].store(true, Relaxed);
                }
            }
            // `look` is alpha 4.0's name for Lucia's.
            "look" | "lucia_look" => {
                if let Some(n) = number {
                    LOOK[0].store(n, Relaxed);
                }
            }
            "lucia_look_picked" => PICKED[0].store(matches!(v.as_str(), "yes" | "on" | "1"), Relaxed),
            "jason_look_picked" => PICKED[1].store(matches!(v.as_str(), "yes" | "on" | "1"), Relaxed),
            "jason_look" => {
                if let Some(n) = number {
                    LOOK[1].store(n, Relaxed);
                }
            }
            "lucia" => {
                if let Some(i) = named(0) {
                    CHARACTER[0].store(i, Relaxed);
                }
            }
            "jason" => {
                if let Some(i) = named(1) {
                    CHARACTER[1].store(i, Relaxed);
                }
            }
            _ => {}
        }
    }
    // A file of an earlier version, or one written by hand, with a character for Lucia: she has
    // played as someone else. Kept in the file from here on.
    for lead in 0..LEADS {
        if character(lead).key != 0 && !SWAPPED[lead].swap(true, Relaxed) {
            save();
        }
    }
    let after = summary();
    (after != before).then_some(after)
}

/// The menu's changes: applied at once and written to the file, so the next start keeps them.
///
/// A look picked in the menu is kept: the lead's wardrobe goes off with it, so that the game's
/// own outfit is not laid over the look the next time the game dresses the lead or a save is
/// loaded (2026-12-05: outfit 12 picked with the wardrobe on was back under the save's clothes
/// fifteen seconds later, and again after every load, while the menu still said 12). Turning
/// the wardrobe on in the menu gives the clothes back to the game. The last of the two wins.
pub fn set_look(lead: usize, n: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    LOOK[lead].store(n.min(63), Relaxed);
    WARDROBE[lead].store(0, Relaxed);
    PICKED[lead].store(true, Relaxed);
    save();
}

/// larp-mods: a look for this session only (Undress's nude base), not written to the file.
pub fn set_look_session(lead: usize, n: usize) {
    SESSION_LOOK[lead].store(n.min(63), Relaxed);
}

/// larp-mods: whether the outfit was picked in the menu.
pub fn look_picked(lead: usize) -> bool {
    PICKED[lead].load(Relaxed)
}

/// larp-mods: the default outfit chosen by the mod (a character's bikini), not a pick: kept in the file.
pub fn set_look_default(lead: usize, n: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    LOOK[lead].store(n.min(63), Relaxed);
    save();
}

/// Another character for a lead: their looks are numbered anew, so the look goes back to 0.
pub fn set_character(lead: usize, index: usize) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    CHARACTER[lead].store(index.min(roster(lead).len() - 1), Relaxed);
    LOOK[lead].store(0, Relaxed);
    SESSION_LOOK[lead].store(usize::MAX, Relaxed);
    PICKED[lead].store(false, Relaxed);
    if character(lead).key != 0 {
        SWAPPED[lead].store(true, Relaxed);
    }
    save();
}

pub fn set_wardrobe(lead: usize, w: Wardrobe) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    WARDROBE[lead].store(
        match w {
            Wardrobe::Off => 0,
            Wardrobe::On => 1,
            Wardrobe::Auto => 2,
        },
        Relaxed,
    );
    save();
}

pub fn set_swap_places(on: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    PLACES.store(on, Relaxed);
    save();
}

pub fn set_restore(off: bool) {
    let _held = FILE.lock().unwrap_or_else(|e| e.into_inner());
    RESTORE.store(off, Relaxed);
    save();
}

/// Writes the file with the current values (to a new file, then put in place, so that a read
/// never sees half of it). Called with [`FILE`] held.
fn save() {
    let Some(path) = file() else { return };
    let tmp = path.with_extension("ini.new");
    if std::fs::write(&tmp, text_now()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
