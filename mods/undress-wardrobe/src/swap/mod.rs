//! Character Swap (ELEVEN 12-07: "make our own menu with a nice UI that allows you to swap characters"): Lucia or
//! Jason plays as a side character, with that character's face, body, hair and outfits and the lead's own moves,
//! phone, missions and cutscenes. Menu: pause menu > Mod Settings > Character Swap (selectors, pad and keyboard).
//! Choices live in `character-swap.ini` beside `mods.ini`, read again every second.
//!
//! The engine (`hook`, `mem`, `settings`, `wears`) is the Protagonist Swap mod's alpha 1.4
//! (github.com/Sweet-Victory/protagonist-swap-mod, GPL-3.0-or-later), ported: its own Windows declarations instead of
//! windows-sys (larp-mods must not add windows-sys features), its hooks written at install (before the title runs)
//! instead of with every thread suspended, and our menu in place of its F5 window. Its hook sites (+0x2778520 dress,
//! +0xdc3fb0 build, +0x19e4ec8 repeat filter, +0x26738d0 session, +0x21f1fe4 every frame) are used by nothing else in
//! larp, larp-mods or bbc-mods (checked 12-07). Game: game_scarlett_master.exe 1.0.2.1 (its code is compared first).
//!
//! How it works: the lead keeps its own model; wherever the game dresses or builds a ped of the lead's model, the
//! appearance handed over is the chosen character's look. A change shows at once; the game's wardrobe needs one save
//! and load after a change of character (the original's note).

mod hook;
mod mem;
pub mod settings;
mod wears;

use std::io::Write;
use std::sync::Mutex;


static LOG: Mutex<()> = Mutex::new(());

/// `logs/character-swap.log` in the launcher's root folder (parent of `bin\` for LARP, or exe dir for flat VODKA), capped at 4 MB.
pub(crate) fn log(line: &str) {
    let Some(path) = std::env::current_exe().ok().and_then(|e| {
        let dir = e.parent()?;
        let root = if dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("bin") || n.eq_ignore_ascii_case("native"))
        {
            dir.parent().unwrap_or(dir)
        } else {
            dir
        };
        Some(root.join("logs").join("character-swap.log"))
    })
    else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _held = LOG.lock().unwrap_or_else(|e| e.into_inner());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 4 * 1024 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {line}", crate::undress_log::ms());
    }
}

const GROUP: &str = "Undress";

/// For Undress: the model key of the character Lucia plays as (0 = Lucia herself).
pub fn lucia_plays_as() -> u64 {
    settings::character(0).key
}

/// For Undress: put Lucia-as-Vicki on Vicki's look 0x738ab724 (her nude model's outfit) for this session.
pub fn wear_vicki_nude_base() {
    wears::wear_outfit(0);
}

/// For Undress: have the game load Mandy-tone nipple + genitals files (`packs.rpf@3a60010`,
/// pieces `0x768f_20fb` and `0x1ee1_efb2`) for Mandy.
pub fn load_mandy_nipple_files() {
    wears::load_mandy_nipple_files(0);
}

/// For Undress: have the game load Vicki-tone genitals files (`packs.rpf@42a1010`,
/// piece `0x0d0f_4c0d`, lower diffuse `0x58bbf89c48a2b1f6`) for Vicki.
pub fn load_vicki_genital_files() {
    wears::load_vicki_genital_files(0);
}

/// For Undress: have the game load lead `lead`'s own look's files (0 Lucia, 1 Jason) while they wear someone else.
pub fn load_own_look_files(lead: usize) {
    wears::load_own_look_files(lead);
}

/// For Wardrobe: ensure a character's clothing pack is loaded for Lucia's model (0 Lucia, 1 Mandy, 2 Vicki).
pub fn load_wardrobe_pack(pack: u8) {
    wears::load_wardrobe_pack(pack);
}

fn names(lead: usize) -> Vec<String> {
    settings::roster(lead).iter().map(|c| c.name.to_string()).collect()
}

pub fn install(base: usize) {
    if !wears::code_ready(base) {
        tracing::warn!("character swap: the game's code is not where this mod knows it (another game version?): mod off");
        return;
    }
    if let Some(line) = settings::reload() {
        log(&line);
    }
    if let Err(e) = wears::install(base) {
        tracing::warn!("character swap: hooks NOT placed, mod off: {e}");
        log(&format!("the hooks were NOT placed, the mod stays off: {e}"));
        return;
    }
    use bbc_mods::switches::{Choice, register_choice};
    let help_lead = "Play as this character: their face, body and hair, with the lead's own moves, phone and missions. They wear the lead's clothes from the wardrobe and shops; Undress takes them off.";
    register_choice(Choice {
        group: GROUP,
        key: "swap.lucia",
        label: "Lucia plays as",
        help: help_lead,
        values: || names(0),
        get: || settings::character_index(0),
        set: |i| settings::set_character(0, i),
    });
    // ELEVEN 12-07: only Lucia, Mandy and Vicki for now (the "Jason plays as" row is gone; Jason stays himself).
    settings::set_character(1, 0);
    let _ = std::thread::Builder::new().name("character-swap".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if let Some(line) = settings::reload() {
                log(&line);
            }
        }
    });
    log("Character Swap installed (engine: Protagonist Swap alpha 1.4)");
    tracing::info!("character swap: installed (pause menu > Mod Settings > Character Swap)");
}
