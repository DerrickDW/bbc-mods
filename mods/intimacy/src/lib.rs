//! the Xbox title Paired Animation Framework & Mandy Sink Mission (`COM_KBOS_NEIGHB`) Scene Mod.
//!
//! Opt-in via Mod Settings -> "Intimacy" tab (`intimacy.enabled` in `mods.ini`) or `BBC_MOD_INTIMACY=1`.
//! Zero edits to `apps/larp`; every target RVA prologue is verified offline and checked at startup
//! before placing any detour (`3/3 hooks placed`).
//!
//! Controls while active (foreground game window only):
//! - `F7`: Accept Mandy during the `COM_KBOS_NEIGHB` post-sink bedroom window (replaces vanilla rejection)
//! - `F8`: Replay / dev trigger with nearby Mandy (or nearest live ped) without replaying the sink minigame
//! - `]` / `[` (or `PageUp` / `PageDown`): Next / Previous animation stage (0.35 s smooth cross-fade)
//! - `+` / `-`: Playback speed up / down (`0.4x`..`2.5x`)
//! - `F6`: Cycle scene camera (`Game` -> `Free Orbit` -> `Jason POV` -> `Mandy POV` -> `Cinematic Close-Up`)
//! - `I/J/K/L` + `O/P`: Orbit camera pitch/yaw/zoom
//! - `F9`: Cycle actor undress level (`Clothed` / `Top Off` / `Full Strip`)
//! - `Numpad 4/6/8/2/7/9`: Nudge active actor X/Y/Z alignment; `Numpad 0`: toggle actor 0/1; `Numpad 5`: reset offset
//! - `Numpad 1` / `Numpad 3`: Adjust Jason's erection angle down / up (`-35..+45 deg`)
//! - `F10` or `Backspace`: End scene cleanly, restore outfits & camera, hand mission back cleanly

mod audio;
mod bootycall;
mod camera;
mod dualsense;
mod escort;
mod face;
mod fappages;
mod female_skin_table;
mod flirt;
mod furniture;
mod furniture_catalog;
mod gamepad;
mod haptics;
mod keybinds;
mod mandy_sink;
mod math;
mod mouse;
mod native_ui;
mod pack;
mod pester;
mod phone;
mod prompt;
mod rva;
mod skeleton;
mod strip_club;
mod undress;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_E, VK_F, VK_RETURN, VK_SHIFT, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use bbc_mods::lang::tr;

use crate::math::Vec3;
use crate::pack::{AnimPack, StripLevel};
use crate::rva::{
    BASE, ENTRY_AI_TASK_UPDATE, ENTRY_ANIM_DIR_UPDATE_MOTION, ENTRY_ANIM_SCENE_ENTITY_STAGE,
    ENTRY_ANIM_SCENE_EVENTS_STAGE, ENTRY_ANIM_SCENE_MGR_UPDATE, ENTRY_ANIM_SCENE_UPDATE_STAGE, ENTRY_AUD_SPEECH_PLAY,
    ENTRY_AUDIO_UNPAUSE, ENTRY_CAN_PED_BE_DELETED, ENTRY_COMPUTE_SPEECH_TIMER_ID, ENTRY_CONV_DIR_UPDATE,
    ENTRY_CR_EXPR_PROCESS_ALL,
    ENTRY_CR_SKELETON_POSE_UPDATE, ENTRY_CR_SKELETON_UPDATE, ENTRY_DESTROY_PED, ENTRY_DESTROY_VEHICLE,
    ENTRY_ENTITY_SET_POSITION, ENTRY_EVERY_FRAME_STREAM,
    ENTRY_NATIVE_GET_GAME_TIMER_SECS, ENTRY_NATIVE_SIMPLE_TIMER, ENTRY_PED_SET_MATRIX, ENTRY_PROPAGATE_FRAME,
    ENTRY_QUEUE_DESTROY_ENTITY,
    ENTRY_SCR_FIBER_DRAIN, ENTRY_SCR_UPDATE_ALL, ENTRY_SECMO_INIT_NODE_FLAGS, ENTRY_SECMO_SYNC_NODE_FLAGS,
    ENTRY_SMH_BUILD_SIM_DISPATCH, ENTRY_SMH_UPDATE_BBOX, ENTRY_STOP_LIVE_SPEECH,
    ENTRY_UI_DATAMODEL_PATH_CANONICALIZE, ENTRY_UI_DATAMODEL_PUSH_PROP, ENTRY_UI_EVENT_BUS_DISPATCH,
    ENTRY_UI_ITEM_CREATOR_COLL_CHANGED, ENTRY_UI_ITEM_CREATOR_FULL_REFRESH, ENTRY_UI_OBJ_TEMPLATE_FULL_REFRESH,
    ENTRY_UI_SCRIPT_EVENT_PUSH, ENTRY_UNLOCK, ENTRY_IS_JUMP_OR_CLIMB_BLOCKED,
    ENTRY_IS_POS_IN_RESTRICTED_CLIMB_ZONE, ENTRY_PROCESS_PED_BLOCKING_PUSH_OUT,
    RIP_REL_EVERY_FRAME_STREAM, RVA_AI_TASK_UPDATE, RVA_ANIM_DIR_UPDATE_MOTION, RVA_ANIM_SCENE_ENTITY_STAGE,
    RVA_ANIM_SCENE_EVENTS_STAGE, RVA_ANIM_SCENE_MGR_UPDATE, RVA_ANIM_SCENE_UPDATE_STAGE, RVA_AUD_SPEECH_PLAY,
    RVA_AUDIO_UNPAUSE, RVA_CAN_PED_BE_DELETED, RVA_COMPUTE_SPEECH_TIMER_ID, RVA_CONV_DIR_UPDATE,
    RVA_CR_EXPR_PROCESS_ALL,
    RVA_CR_SKELETON_POSE_UPDATE, RVA_CR_SKELETON_UPDATE, RVA_DESTROY_PED, RVA_DESTROY_VEHICLE,
    RVA_ENTITY_SET_POSITION, RVA_EVERY_FRAME_STREAM,
    RVA_NATIVE_GET_FRAME_COUNT, RVA_NATIVE_GET_GAME_TIMER, RVA_NATIVE_GET_GAME_TIMER_SECS,
    RVA_NATIVE_GET_UNSCALED_TIMER, RVA_PED_SET_MATRIX, RVA_PROPAGATE_FRAME, RVA_QUEUE_DESTROY_ENTITY,
    RVA_SCR_FIBER_DRAIN, RVA_SCR_UPDATE_ALL,
    RVA_SECMO_INIT_NODE_FLAGS, RVA_SECMO_SYNC_NODE_FLAGS, RVA_SMH_BUILD_SIM_DISPATCH, RVA_SMH_UPDATE_BBOX,
    RVA_STOP_LIVE_SPEECH, RVA_UI_DATAMODEL_PATH_CANONICALIZE, RVA_UI_DATAMODEL_PUSH_PROP, RVA_UI_EVENT_BUS_DISPATCH,
    RVA_UI_ITEM_CREATOR_COLL_CHANGED, RVA_UI_ITEM_CREATOR_FULL_REFRESH, RVA_UI_OBJ_TEMPLATE_FULL_REFRESH,
    RVA_UI_SCRIPT_EVENT_PUSH, RVA_UNLOCK, RVA_IS_JUMP_OR_CLIMB_BLOCKED,
    RVA_IS_POS_IN_RESTRICTED_CLIMB_ZONE, RVA_PROCESS_PED_BLOCKING_PUSH_OUT,
    entity_world_pos, entity_yaw, find_mandy_near, find_nearest_ped, is_mandy_ped, is_ped_live, local_player_ped,
    verify_all_entries,
};

static START_INSTANT: OnceLock<Instant> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static AUTO_UNDRESS: AtomicBool = AtomicBool::new(true);
static SCENE_TOASTS: AtomicBool = AtomicBool::new(true);
const HAPTICS_NAMES: &[&str] = &["Off", "Subtle", "Medium", "Strong"];
const HAPTICS_GAINS: &[f32] = &[0.0, 0.55, 0.90, 1.30];
const RUMBLE_NAMES: &[&str] = &["Off", "Low", "Medium", "High"];
const RUMBLE_SCALES: &[f32] = &[0.0, 0.32, 0.62, 1.00];
static DS_HAPTICS_CHOICE: AtomicUsize = AtomicUsize::new(2);
static PELVIS_IMPACT: Mutex<haptics::PelvisImpactTracker> =
    Mutex::new(haptics::PelvisImpactTracker::new());
static LAST_THRUST_RUMBLE_MS: AtomicU64 = AtomicU64::new(0);
static LOGGED_FIRST_THRUST_RUMBLE: AtomicBool = AtomicBool::new(false);
static RUMBLE_CHOICE: AtomicUsize = AtomicUsize::new(1); // 0=Off, 1=Low (default), 2=Medium, 3=High
static DS_TRIGGERS_ON: AtomicBool = AtomicBool::new(true);

fn apply_haptics_setting() {
    let idx = DS_HAPTICS_CHOICE
        .load(Ordering::Acquire)
        .min(HAPTICS_GAINS.len() - 1);
    haptics::set_gain(HAPTICS_GAINS[idx]);
}

/// Computes standard controller rumble intensity (`0..=255`) for all controllers (wired DualSense,
/// Bluetooth DualSense, Xbox, DualShock 4) scaled by `RUMBLE_SCALES` (`Off / Low / Medium / High`).
#[inline]
fn compute_rumble_intensity(rumble_choice: usize, base_intensity: f32) -> i32 {
    if rumble_choice == 0 || !base_intensity.is_finite() {
        return 0;
    }
    let scale = RUMBLE_SCALES[rumble_choice.min(RUMBLE_SCALES.len() - 1)];
    if scale <= 0.001 {
        return 0;
    }
    (base_intensity * scale).round().clamp(0.0, 255.0) as i32
}

/// Fires native `PAD::SET_CONTROL_SHAKE` rumble on wired DualSense, Bluetooth DualSense, Xbox, and
/// other controllers scaled by the `intimacy.rumble_level` (`Off / Low / Medium / High`) setting.
pub(crate) fn trigger_pad_rumble_fallback(duration_ms: i32, base_intensity: f32) -> i32 {
    let intensity = compute_rumble_intensity(
        RUMBLE_CHOICE.load(Ordering::Acquire),
        base_intensity,
    );
    if intensity > 0 {
        rva::set_pad_shake(0, duration_ms, intensity);
    }
    intensity
}

fn mute_dualsense_outputs() {
    haptics::set_state(false, true, 1.0, 0.0, false);
    dualsense::update_triggers(rva::base(), dualsense::IntimacyTriggerState::Off);
}
static PACKS: OnceLock<Mutex<Vec<AnimPack>>> = OnceLock::new();
static SELECTED_PACK: AtomicUsize = AtomicUsize::new(0);
static SELECTED_STAGE: AtomicUsize = AtomicUsize::new(0);
/// Which keybind block the Intimacy pause menu is showing.
/// `0` = Keyboard & Mouse, `1` = Controller. Session-only: not written to mods.ini or intimacy-keys.ini.
static DEVICE_VIEW: AtomicUsize = AtomicUsize::new(0);

fn device_view_get() -> usize {
    DEVICE_VIEW.load(Ordering::Relaxed).min(1)
}

fn device_view_set(index: usize) {
    DEVICE_VIEW.store(index.min(1), Ordering::Relaxed);
}
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static LAST_REFRESH_MS: AtomicU64 = AtomicU64::new(0);
static DIAG_FOLLOWUP_AT_MS: AtomicU64 = AtomicU64::new(0);
static POST_EXIT_DIAG_AT_MS: AtomicU64 = AtomicU64::new(0);
static POST_EXIT_PEDS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static LAST_PAD_BTN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_KB_KEY_MS: AtomicU64 = AtomicU64::new(0);
/// Live last-used input device (`true` = Keyboard & Mouse, `false` = Controller) so the game's native
/// `CUiPrompt::m_controls` switches seamlessly between KB+M keycap icons and controller button icons.
static ACTIVE_INPUT_KBM: AtomicBool = AtomicBool::new(true);
/// Keyboard Numpad nudge target: `0` = Actor 0 (Jason), `1` = Actor 1 (Mandy), `2` = Whole Scene (Both).
static NUDGE_MODE: AtomicU8 = AtomicU8::new(2);

fn scene_toast(title: &str, body: &str, duration_secs: f32) {
    if SCENE_TOASTS.load(Ordering::Relaxed) {
        undress::request_toast(&tr(title), &tr(body), duration_secs);
    }
}

fn apply_scene_nudge(dxyz_world: Vec3, dyaw: f32, reset: bool, immediate_move: bool) -> bool {
    let Some((new_anchor, new_yaw, off, yaw_off)) = skeleton::nudge_scene(dxyz_world, dyaw, reset) else {
        return false;
    };
    camera::update_anchor(new_anchor, new_yaw);
    if let Ok(mut s) = SESSION.lock() {
        if s.active {
            s.anchor = new_anchor;
            s.anchor_yaw = new_yaw;
        }
    }
    for i in 0..2 {
        if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(i) {
            if immediate_move {
                undress::request_move_actor(ped, pos, wyaw);
            } else {
                undress::update_locked_target(ped, pos, wyaw);
            }
        }
    }
    if reset {
        tracing::info!("intimacy: scene position reset to ({:.2}, {:.2}, {:.2}), yaw={:.2}", new_anchor.x, new_anchor.y, new_anchor.z, new_yaw);
    } else if immediate_move {
        tracing::info!(
            "intimacy: scene offset = ({:+.2}, {:+.2}, {:+.2}), yaw={:+.1}deg",
            off.x,
            off.y,
            off.z,
            yaw_off.to_degrees()
        );
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutfitChoice {
    Auto,
    /// Mandy wears her exact bikini (`0x662d_9bf7` + `0x191c_995c`); Jason strips completely (shirt + pants off).
    MandyBikini,
    /// Both actors strip completely nude.
    FullNude,
}

static SCENE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Post-press delay after tapping the End Scene combination before stopping the animation.
const USER_EXIT_DELAY_MS: u64 = 500;
static PENDING_USER_EXIT_AT_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingExitStep {
    Idle,
    Armed { exit_at_ms: u64 },
    Waiting,
    Fire,
}

/// Advances the post-press delayed scene exit countdown:
/// - When idle (`pending_exit_at_ms == 0`) and `exit_pressed` is true, arms a `USER_EXIT_DELAY_MS`
///   countdown (`500 ms`).
/// - While armed, ignores duplicate exit presses and returns `Fire` once `now_ms >= pending_exit_at_ms`.
#[inline]
fn step_pending_user_exit(now_ms: u64, pending_exit_at_ms: u64, exit_pressed: bool) -> PendingExitStep {
    if pending_exit_at_ms != 0 {
        if now_ms >= pending_exit_at_ms {
            PendingExitStep::Fire
        } else {
            PendingExitStep::Waiting
        }
    } else if exit_pressed {
        PendingExitStep::Armed {
            exit_at_ms: now_ms.saturating_add(USER_EXIT_DELAY_MS).max(1),
        }
    } else {
        PendingExitStep::Idle
    }
}

pub(crate) fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn is_scene_active() -> bool {
    SCENE_ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn is_kbm_input_active() -> bool {
    ACTIVE_INPUT_KBM.load(Ordering::Relaxed)
}

struct SceneSession {
    active: bool,
    from_mandy_sink: bool,
    bikini_mode: bool,
    player_is_actor1: bool,
    anchor_filter: Option<&'static str>,
    car_exit: Option<((Vec3, f32), (Vec3, f32))>,
    locked_vehicle: Option<usize>,
    car_constraint: Option<furniture::CarSceneConstraint>,
    actor0: usize,
    actor1: usize,
    anchor: Vec3,
    anchor_yaw: f32,
    pack_idx: usize,
    stage_idx: usize,
    speed: f32,
    strip_level: StripLevel,
}

static SESSION: Mutex<SceneSession> = Mutex::new(SceneSession {
    active: false,
    from_mandy_sink: false,
    bikini_mode: false,
    player_is_actor1: false,
    anchor_filter: None,
    car_exit: None,
    locked_vehicle: None,
    car_constraint: None,
    actor0: 0,
    actor1: 0,
    anchor: Vec3::ZERO,
    anchor_yaw: 0.0,
    pack_idx: 0,
    stage_idx: 0,
    speed: 1.0,
    strip_level: StripLevel::None,
});

/// Role-decoupled pairing for VISF scenes:
/// - **Jason + Female Partner:** `actor0 = Jason (mr1)`, `actor1 = Partner (fr1)`, `player_is_actor1 = false`.
/// - **Lucia + Male Partner:** `actor0 = Partner (mr1)`, `actor1 = Lucia (fr1)`, `player_is_actor1 = true`.
/// Keeping `actor0 = mr1` and `actor1 = fr1` preserves all 89 existing `.panim` clips, furniture/car/wall
/// anchors, Lucia's breast/butt physics + VICBBE body morphs + `lucia_01`/`lucia_02` VOFX moans, and
/// male erection posing on the male partner!
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneRoles {
    actor0: usize,
    actor1: usize,
    player_is_actor1: bool,
}

#[inline]
fn resolve_scene_roles_for(player: usize, partner: usize, player_is_lucia: bool) -> SceneRoles {
    if player_is_lucia {
        SceneRoles { actor0: partner, actor1: player, player_is_actor1: true }
    } else {
        SceneRoles { actor0: player, actor1: partner, player_is_actor1: false }
    }
}

#[inline]
fn resolve_scene_roles(player: usize, partner: usize) -> SceneRoles {
    resolve_scene_roles_for(player, partner, rva::is_lucia_ped(player))
}

struct KeyLatch {
    prev: [bool; 256],
    cur: [bool; 256],
    wheel: i32,
}

impl KeyLatch {
    const fn new() -> Self {
        Self { prev: [false; 256], cur: [false; 256], wheel: 0 }
    }

    fn clear(&mut self) {
        self.prev = [false; 256];
        self.cur = [false; 256];
        self.wheel = 0;
    }

    /// Snapshots Win32 keyboard + mouse button state once per frame (mirroring `PadState::poll`),
    /// so multiple actions sharing a modifier or key read consistent, idempotent edges.
    fn poll_frame(&mut self, wheel_delta: i32) {
        self.prev = self.cur;
        self.wheel = wheel_delta;
        self.cur[0] = false;
        for vk in 1..=254usize {
            self.cur[vk] = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
        }
        self.cur[255] = false;
    }

    #[inline]
    fn held(&self, vk: i32) -> bool {
        if vk <= 0 || vk > 254 {
            return false;
        }
        self.cur[vk as usize]
    }

    #[inline]
    fn prev_held(&self, vk: i32) -> bool {
        if vk <= 0 || vk > 254 {
            return false;
        }
        self.prev[vk as usize]
    }

    #[inline]
    fn pressed(&self, vk: i32) -> bool {
        if vk == keybinds::VK_WHEEL_UP {
            return self.wheel > 0;
        }
        if vk == keybinds::VK_WHEEL_DOWN {
            return self.wheel < 0;
        }
        self.held(vk) && !self.prev_held(vk)
    }

    /// Modifier-aware KB+M chord rising-edge check (exact mirror of `PadState::bind_pressed_ex`):
    /// - 2-input combo (`modifier != 0`): fires on rising edge when BOTH are held (or on wheel tick while modifier is held).
    /// - Singular key/mouse/wheel (`modifier == 0`): fires ONLY when no colliding modifier in `exclude_mods` is held.
    #[inline]
    fn chord_pressed_ex(&self, chord: keybinds::KeyChord, exclude_mods: &[i32]) -> bool {
        if chord.is_none() {
            return false;
        }
        if chord.is_wheel() {
            let fired = (chord.key == keybinds::VK_WHEEL_UP && self.wheel > 0)
                || (chord.key == keybinds::VK_WHEEL_DOWN && self.wheel < 0);
            if !fired {
                return false;
            }
            if chord.modifier != 0 {
                return self.held(chord.modifier);
            }
            return !exclude_mods.iter().any(|&m| m != 0 && self.held(m));
        }
        if chord.modifier != 0 {
            let now_both = self.held(chord.modifier) && self.held(chord.key);
            let prev_both = self.prev_held(chord.modifier) && self.prev_held(chord.key);
            now_both && !prev_both
        } else {
            let excluded = exclude_mods.iter().any(|&m| m != 0 && m != chord.key && self.held(m));
            !excluded && self.held(chord.key) && !self.prev_held(chord.key)
        }
    }

    #[inline]
    fn chord_held(&self, chord: keybinds::KeyChord) -> bool {
        if chord.is_none() || chord.is_wheel() {
            return false;
        }
        if chord.modifier != 0 {
            self.held(chord.modifier) && self.held(chord.key)
        } else {
            self.held(chord.key)
        }
    }

    #[inline]
    fn action_pressed_ex(&self, b: &keybinds::Bindings, a: keybinds::Action, exclude_mods: &[i32]) -> bool {
        let kp = b.get(a);
        self.chord_pressed_ex(kp.0, exclude_mods) || self.chord_pressed_ex(kp.1, exclude_mods)
    }

    #[inline]
    fn any_vk_held(&self, vks: &[i32]) -> bool {
        vks.iter().any(|&vk| vk != 0 && self.held(vk))
    }

    #[inline]
    fn prev_any_vk_held(&self, vks: &[i32]) -> bool {
        vks.iter().any(|&vk| vk != 0 && self.prev_held(vk))
    }

    #[inline]
    fn action_held(&self, b: &keybinds::Bindings, a: keybinds::Action) -> bool {
        let kp = b.get(a);
        self.chord_held(kp.0) || self.chord_held(kp.1)
    }

    /// True if any physical keyboard key, mouse button (`LMB..Mouse5`), or scroll wheel is active.
    fn any_keyboard_key_held(&self) -> bool {
        if self.wheel != 0 {
            return true;
        }
        const RANGES: &[(i32, i32)] = &[
            (0x01, 0x02), // LMB, RMB
            (0x04, 0x06), // MMB, Mouse4, Mouse5
            (0x08, 0x09), // Backspace, Tab
            (0x0D, 0x0D), // Enter
            (0x10, 0x12), // Shift, Ctrl, Alt
            (0x1B, 0x1B), // Esc
            (0x20, 0x2E), // Space, PageUp/Down, End, Home, Arrows, Ins, Del
            (0x30, 0x39), // 0..9
            (0x41, 0x5A), // A..Z
            (0x60, 0x6F), // Numpad
            (0x70, 0x87), // F1..F24
            (0xBA, 0xC0), // OEM ; = , - . / `
            (0xDB, 0xDF), // OEM [ \ ] '
        ];
        for &(lo, hi) in RANGES {
            for vk in lo..=hi {
                if self.held(vk) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg(test)]
    fn from_test_state(prev_vks: &[i32], cur_vks: &[i32], wheel: i32) -> Self {
        let mut s = Self::new();
        for &vk in prev_vks {
            if (1..=254).contains(&vk) {
                s.prev[vk as usize] = true;
            }
        }
        for &vk in cur_vks {
            if (1..=254).contains(&vk) {
                s.cur[vk as usize] = true;
            }
        }
        s.wheel = wheel;
        s
    }
}

/// True ONLY when a physical keyboard key is actively driving the native `CUiPrompt` (and NOT during
/// or right after a controller button press/release, preventing bare `Y`/`X` release-frame lag from
/// ever taking the keyboard prompt fallback).
#[inline]
fn is_kb_prompt_active(
    now_ms: u64,
    pad_now: bool,
    pad_prev: bool,
    last_pad_ms: u64,
    kb_now: bool,
    last_kb_ms: u64,
) -> bool {
    if pad_now || pad_prev {
        return false;
    }
    if last_pad_ms != 0 && now_ms.saturating_sub(last_pad_ms) < 200 {
        return false;
    }
    kb_now || (last_kb_ms != 0 && now_ms.saturating_sub(last_kb_ms) <= 150)
}

/// Suppresses `ioPad` polling while foreground keyboard/mouse keys are held (plus an 80 ms
/// release tail) so Vodka's `bindings.ini` KB+M -> GameInput synthesis never double-fires
/// controller binds or flips `ACTIVE_INPUT_KBM` while using KB+M.
#[inline]
fn should_suppress_iopad(foreground: bool, kb_any: bool, now_ms: u64, last_kb_ms: u64) -> bool {
    foreground && (kb_any || (last_kb_ms != 0 && now_ms.saturating_sub(last_kb_ms) < 80))
}

/// Decides whether the game's native `CUiPrompt` trigger for a crib slot (`0` = Spend Time, `1` = Send Home)
/// should be accepted on this frame:
/// - On keyboard (`kb_active`), allow native default `[F]`/`[Space]` only when that slot has no custom KB key.
/// - On controller with a 2-button combo (`pad_bind.modifier != 0`), allow native `CUiPrompt` ONLY when
///   `slot_pad_matched` is true (so `CUiPrompt::m_controls` holds BOTH controls and `eval_slot_down` requires
///   both simultaneously). When the modifier was stripped to keep both prompts in disjoint `CPromptSystem`
///   buckets (`slot_pad_matched == false`), return `false` so bare `Y`/`X` NEVER fires and XInput handles the combo.
/// - On controller with a singular bind (`PadBind::NONE` default or custom singular button like `Y`/`X`),
///   keep it 100% enabled unless a colliding combo modifier from the other crib prompt is currently held
///   (or was held on the previous frame), preventing any double-trigger or 1-frame release-lag leak.
#[inline]
fn should_allow_native_crib_slot(
    kb_active: bool,
    kb_custom: bool,
    pad_bind: keybinds::PadBind,
    default_pad_btn: u32,
    slot_pad_matched: bool,
    crib_mods: u32,
    pad: &gamepad::PadState,
    crib_kb_mods: &[i32],
    keys: &KeyLatch,
) -> bool {
    if kb_active {
        if kb_custom {
            return false;
        }
        return !(keys.any_vk_held(crib_kb_mods) || keys.prev_any_vk_held(crib_kb_mods));
    }
    if pad_bind.modifier != 0 {
        return slot_pad_matched;
    }
    let matched = pad_bind == keybinds::PadBind::NONE || slot_pad_matched;
    if !matched {
        return false;
    }
    let eff_btn = if pad_bind == keybinds::PadBind::NONE { default_pad_btn } else { pad_bind.button };
    let colliding_mods = crib_mods & !eff_btn;
    !(pad.any_held(colliding_mods) || pad.prev_any_held(colliding_mods))
}

static KEYS: Mutex<KeyLatch> = Mutex::new(KeyLatch::new());
static PAD: Mutex<gamepad::PadState> = Mutex::new(gamepad::PadState::new());

pub(crate) fn now_ms() -> u64 {
    START_INSTANT.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn game_is_foreground() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn packs() -> &'static Mutex<Vec<AnimPack>> {
    PACKS.get_or_init(|| Mutex::new(pack::load_all_packs()))
}

/// Returns true if `pack` belongs to the active anchor filter.
/// - `Some("bed" | "couch" | "chair" | "table")`: strictly matches `pack.anchor_type`.
/// - `None` (free-standing `Spend Time With <Name>` / `F7` / `F8`): matches general/bed packs (`"bed"` or empty)
///   so furniture-specific couch/chair/table poses never play on an empty floor.
#[inline]
fn pack_matches_anchor(pack: &AnimPack, anchor_filter: Option<&str>) -> bool {
    match anchor_filter {
        Some(want) => pack.anchor_type.eq_ignore_ascii_case(want),
        None => pack.anchor_type.is_empty() || pack.anchor_type.eq_ignore_ascii_case("bed"),
    }
}

static PACK_MANUALLY_SELECTED: AtomicBool = AtomicBool::new(false);

fn select_matching_pack_index(
    packs: &[AnimPack],
    preferred: usize,
    anchor_filter: Option<&str>,
    prefer_lucia: bool,
    manual_pack: bool,
) -> Option<usize> {
    if manual_pack
        && packs
            .get(preferred)
            .is_some_and(|p| pack_matches_anchor(p, anchor_filter))
    {
        return Some(preferred);
    }
    if prefer_lucia {
        if let Some(idx) = packs
            .iter()
            .position(|p| pack_matches_anchor(p, anchor_filter) && p.id.starts_with("lucia_"))
        {
            return Some(idx);
        }
    }
    if packs
        .get(preferred)
        .is_some_and(|p| pack_matches_anchor(p, anchor_filter))
    {
        return Some(preferred);
    }
    packs.iter().position(|p| pack_matches_anchor(p, anchor_filter))
}

/// Pure helper advancing `delta` (`+1` or `-1`) across ALL packs matching `anchor_filter`,
/// seamlessly stepping into the next/previous matching pack when crossing stage boundaries.
/// Returns `(new_pack_idx, new_stage_idx, pack_pos_1based, matching_pack_total)`.
fn step_stage_across_packs(
    packs: &[AnimPack],
    cur_pack: usize,
    cur_stage: usize,
    anchor_filter: Option<&str>,
    delta: isize,
) -> Option<(usize, usize, usize, usize)> {
    let matching: Vec<usize> = packs
        .iter()
        .enumerate()
        .filter_map(|(i, p)| (pack_matches_anchor(p, anchor_filter) && !p.stages.is_empty()).then_some(i))
        .collect();
    if matching.is_empty() {
        return None;
    }
    let mpos = matching.iter().position(|&i| i == cur_pack).unwrap_or(0);
    let actual_pack = matching[mpos];
    let n = packs[actual_pack].stages.len();
    let raw = cur_stage as isize + delta;
    if raw >= 0 && (raw as usize) < n {
        return Some((actual_pack, raw as usize, mpos + 1, matching.len()));
    }
    if matching.len() == 1 {
        let wrapped = raw.rem_euclid(n as isize) as usize;
        return Some((actual_pack, wrapped, 1, 1));
    }
    if raw >= n as isize {
        let next_mpos = (mpos + 1) % matching.len();
        let next_pack = matching[next_mpos];
        Some((next_pack, 0, next_mpos + 1, matching.len()))
    } else {
        let prev_mpos = (mpos + matching.len() - 1) % matching.len();
        let prev_pack = matching[prev_mpos];
        let last_stage = packs[prev_pack].stages.len().saturating_sub(1);
        Some((prev_pack, last_stage, prev_mpos + 1, matching.len()))
    }
}

#[allow(clippy::too_many_arguments)]
fn start_scene(
    actor0: usize,
    actor1: usize,
    player_is_actor1: bool,
    anchor: Vec3,
    anchor_yaw: f32,
    from_mandy_sink: bool,
    outfit_choice: OutfitChoice,
    anchor_filter: Option<&'static str>,
    car_exit: Option<((Vec3, f32), (Vec3, f32))>,
    lock_veh: Option<usize>,
    car_constraint: Option<furniture::CarSceneConstraint>,
) -> bool {
    let preferred_pack = SELECTED_PACK.load(Ordering::Relaxed);
    let manual_pack = PACK_MANUALLY_SELECTED.load(Ordering::Relaxed);
    let (
        pack_idx,
        pack_name,
        first_person_pack,
        stage_id,
        stage_label,
        stage_total,
        fps,
        fc,
        looping,
        speed,
        strip,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        clips,
    ) = {
        let Ok(guard) = packs().lock() else { return false };
        let Some(resolved_idx) =
            select_matching_pack_index(&guard, preferred_pack, anchor_filter, player_is_actor1, manual_pack)
        else {
            let hint = pack::expected_packs_dir_hint();
            if let Some(want) = anchor_filter {
                tracing::error!(
                    "intimacy: cannot start '{want}' furniture scene — 0 matching .panim packs loaded! Expected packs in '{}'",
                    hint.display()
                );
                native_ui::dismiss_kitchen_choice_modal();
                undress::request_toast(
                    &tr("VISF - 缺少动画包"),
                    &tr(&format!("未找到 '{want}' 家具动画包，请检查 mods\\intimacy\\packs\\！")),
                    6.0,
                );
            } else {
                tracing::error!(
                    "intimacy: cannot start scene — 0 .panim animation packs loaded! Expected packs in '{}'",
                    hint.display()
                );
                native_ui::dismiss_kitchen_choice_modal();
                mandy_sink::release_modal_pause_token();
                undress::request_toast(
                    &tr("VISF - 缺少动画包"),
                    &tr("未找到动画包！请把 mods\\intimacy\\packs\\ 解压到你的 LARP 目录，或通过 BBC Mod Manager 重新安装。"),
                    8.0,
                );
            }
            return false;
        };
        let p = &guard[resolved_idx];
        let stage = &p.stages[0];
        (
            resolved_idx,
            p.name.clone(),
            p.first_person_pack,
            stage.id.clone(),
            stage.label.clone(),
            p.stages.len(),
            stage.clip.fps,
            stage.clip.frame_count,
            stage.clip.looping,
            stage.default_speed,
            stage.strip,
            stage.penis_bend_deg,
            stage.oral_mouth_open,
            stage.oral_role,
            stage.contact_mode,
            stage.depth_limit_m,
            stage.clip.actors.clone(),
        )
    };
    SELECTED_PACK.store(pack_idx, Ordering::Relaxed);

    // Capture pre-teleport positions & headings BEFORE binding the skeleton so Pipework returns
    // Mandy to her counter mark and free-standing scenes restore mutually separated exit positions.
    let jason_pre_pos = entity_world_pos(actor0).unwrap_or(anchor);
    let jason_pre_yaw = entity_yaw(actor0);
    let mandy_pre_pos = entity_world_pos(actor1).unwrap_or(anchor);
    let mandy_pre_yaw = entity_yaw(actor1);

    if !skeleton::set_stage(
        anchor,
        anchor_yaw,
        [actor0, actor1],
        fps,
        fc,
        looping,
        &clips,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        car_constraint,
        false,
    ) {
        tracing::warn!("intimacy: failed to bind skeletons for actor0={actor0:#x}, actor1={actor1:#x}");
        return false;
    }

    // Only hide nearby handheld mission props (Mandy's cigar box) during the Pipework sink scene —
    // NEVER hide crib furniture props (beds, couches, chairs, tables, counters) during free-roam scenes!
    if from_mandy_sink {
        undress::request_hide_nearby_props(mandy_pre_pos, anchor);
    }

    // Lock both actors cleanly on the script thread: clear stale AI tasks (on free-roam scenes),
    // disable capsule collision, teleport both peds to their exact shared anchor transform, and freeze solid.
    // Record grounded, mutually separated exit spots (`car_exit`) so `stop_scene` steps both peds cleanly
    // clear of walls, furniture, and vehicles BEFORE re-enabling collision.
    let (_, pos0, yaw0) = skeleton::actor_world_transform(0).unwrap_or((actor0, anchor, anchor_yaw));
    let (_, pos1, yaw1) = skeleton::actor_world_transform(1).unwrap_or((actor1, anchor, anchor_yaw));
    let (restore_a0, restore_a1) = if let Some((e0, e1)) = car_exit {
        // `car_exit` is ordered `(player_exit, companion_exit)`; keep each actor paired with its own exit spot!
        if player_is_actor1 { (Some(e1), Some(e0)) } else { (Some(e0), Some(e1)) }
    } else if from_mandy_sink {
        (None, Some((mandy_pre_pos, mandy_pre_yaw)))
    } else {
        // Free-standing scene: step actors at least 0.90 m apart on exit so ped capsules never overlap.
        let sep_a1 = if jason_pre_pos.dist_2d(mandy_pre_pos) >= 0.85 {
            (mandy_pre_pos, mandy_pre_yaw)
        } else {
            let (sy, cy) = jason_pre_yaw.sin_cos();
            let right = Vec3::new(cy, sy, 0.0);
            (jason_pre_pos.add(right.scale(0.95)), jason_pre_yaw)
        };
        (Some((jason_pre_pos, jason_pre_yaw)), Some(sep_a1))
    };
    undress::request_lock_actors(
        actor0,
        pos0,
        yaw0,
        actor1,
        pos1,
        yaw1,
        restore_a0,
        restore_a1,
        !from_mandy_sink,
    );
    if let Some(veh) = lock_veh {
        undress::request_lock_vehicle(veh);
    }

    let companion_name = tr(bootycall::active_companion_name());
    if player_is_actor1 {
        let male_pov = format!("{companion_name} 视角");
        camera::set_pov_labels(&male_pov, "Lucia 视角");
    } else {
        let fem_pov = if is_mandy_ped(actor1) {
            "Mandy 视角".to_string()
        } else {
            format!("{companion_name} 视角")
        };
        camera::set_pov_labels("Jason 视角", &fem_pov);
    }
    camera::set_scene(true, anchor, anchor_yaw, actor0, actor1);
    camera::on_pack_stage_changed(first_person_pack, contact_mode, oral_role);
    native_ui::dismiss_kitchen_choice_modal();
    if from_mandy_sink {
        mandy_sink::set_mission_paused(true);
        mandy_sink::set_suppress_reject(true);
    } else if bootycall::active_companion_ped().is_some_and(|p| p == actor0 || p == actor1) {
        bootycall::on_scene_started();
    }

    let (bikini_mode, applied_strip) = match outfit_choice {
        OutfitChoice::MandyBikini => {
            if player_is_actor1 {
                // Lucia + Male Partner ("Have Sex (Keep Outfits)"): keep Lucia's outfit intact and strip
                // male partner's bottoms/underwear only so his shirt/jacket stays on while exposing genitals.
                undress::request_strip(actor0, StripLevel::BottomsOnly, false);
                undress::request_strip(actor1, StripLevel::Bikini, true);
            } else {
                undress::request_strip(actor0, StripLevel::Full, false);
                undress::request_strip(actor1, StripLevel::Bikini, true);
            }
            (true, StripLevel::Bikini)
        }
        OutfitChoice::FullNude => {
            undress::request_strip(actor0, StripLevel::Full, false);
            undress::request_strip(actor1, StripLevel::Full, true);
            (false, StripLevel::Full)
        }
        OutfitChoice::Auto => {
            let lvl = if AUTO_UNDRESS.load(Ordering::Relaxed) { strip } else { StripLevel::None };
            if lvl != StripLevel::None {
                undress::request_strip(actor0, lvl, false);
                undress::request_strip(actor1, lvl, true);
            }
            (false, lvl)
        }
    };
    undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());

    SELECTED_STAGE.store(0, Ordering::Relaxed);
    NUDGE_MODE.store(2, Ordering::Relaxed);
    PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
    if let Ok(mut imp) = PELVIS_IMPACT.lock() {
        imp.reset();
    }
    LAST_THRUST_RUMBLE_MS.store(0, Ordering::Release);
    SCENE_ACTIVE.store(true, Ordering::Release);
    if let Ok(mut s) = SESSION.lock() {
        *s = SceneSession {
            active: true,
            from_mandy_sink,
            bikini_mode,
            player_is_actor1,
            anchor_filter,
            car_exit,
            locked_vehicle: lock_veh,
            car_constraint,
            actor0,
            actor1,
            anchor,
            anchor_yaw,
            pack_idx,
            stage_idx: 0,
            speed,
            strip_level: applied_strip,
        };
    }

    let now = now_ms();
    haptics::ensure_started();
    haptics::trigger_scene_start();
    trigger_pad_rumble_fallback(130, 110.0);
    audio::start_scene_audio(actor0, actor1, &stage_id, &stage_label, oral_mouth_open, oral_role, speed, now);
    face::start_scene(&stage_id, &stage_label, oral_mouth_open, oral_role, speed, now);
    DIAG_FOLLOWUP_AT_MS.store(now + 4500, Ordering::Relaxed);
    let outfit_tag = tr(if bikini_mode {
        " [比基尼]"
    } else if applied_strip == StripLevel::Full {
        " [裸体]"
    } else {
        ""
    });
    let anchor_tag = tr(match anchor_filter {
        Some("bed") => "[床] ",
        Some("couch") => "[沙发] ",
        Some("chair") => "[椅子] ",
        Some("table") => "[桌子] ",
        Some("wall") => "[墙] ",
        Some("car_front") => "[前座] ",
        Some("car_rear") => "[后座] ",
        _ => "",
    });
    let (pack_pos, pack_total) = packs()
        .lock()
        .ok()
        .map(|guard| {
            let matching: Vec<usize> = guard
                .iter()
                .enumerate()
                .filter_map(|(i, p)| (pack_matches_anchor(p, anchor_filter) && !p.stages.is_empty()).then_some(i))
                .collect();
            let pos = matching.iter().position(|&i| i == pack_idx).map_or(1, |idx| idx + 1);
            (pos, matching.len().max(1))
        })
        .unwrap_or((1, 1));
    let pack_tag = if pack_total > 1 {
        tr(&format!("动画包 {pack_pos}/{pack_total}：{pack_name} | ")).into_owned()
    } else {
        String::new()
    };
    scene_toast(
        "亲密",
        &format!("{anchor_tag}{pack_tag}{stage_label}{outfit_tag} [1/{stage_total}] | [/]: 阶段 | \\/Ins (L1/LB+X/A): 动画包 | L1/LB+Circle/B: 退出"),
        6.0,
    );
    tracing::info!(
        "intimacy: scene STARTED — pack='{pack_name}', stage='{stage_label}', outfit={outfit_choice:?}, anchor=({:.2}, {:.2}, {:.2}), yaw={:.2}, is_mandy={}, from_mandy_sink={from_mandy_sink}",
        anchor.x,
        anchor.y,
        anchor.z,
        anchor_yaw,
        is_mandy_ped(actor1),
    );
    skeleton::log_diagnostics("start");
    undress::log_worn_summary("start actor0", actor0);
    undress::log_worn_summary("start actor1", actor1);
    true
}

fn switch_pack_delta(delta: isize) {
    let (
        actor0,
        actor1,
        player_is_actor1,
        anchor,
        anchor_yaw,
        from_mandy_sink,
        bikini_mode,
        anchor_filter,
        car_exit,
        locked_vehicle,
        car_constraint,
        cur_pack,
    ) = {
        let Ok(s) = SESSION.lock() else { return };
        if !s.active {
            return;
        }
        (
            s.actor0,
            s.actor1,
            s.player_is_actor1,
            s.anchor,
            s.anchor_yaw,
            s.from_mandy_sink,
            s.bikini_mode,
            s.anchor_filter,
            s.car_exit,
            s.locked_vehicle,
            s.car_constraint,
            s.pack_idx,
        )
    };
    let next = {
        let Ok(guard) = packs().lock() else { return };
        let matching: Vec<usize> = guard
            .iter()
            .enumerate()
            .filter_map(|(i, p)| (pack_matches_anchor(p, anchor_filter) && !p.stages.is_empty()).then_some(i))
            .collect();
        if matching.len() <= 1 {
            return;
        }
        let pos = matching.iter().position(|&i| i == cur_pack).unwrap_or(0);
        let idx = (pos as isize + delta).rem_euclid(matching.len() as isize) as usize;
        matching[idx]
    };
    PACK_MANUALLY_SELECTED.store(true, Ordering::Relaxed);
    SELECTED_PACK.store(next, Ordering::Relaxed);
    let (live_anchor, live_yaw) = skeleton::current_scene_anchor().unwrap_or((anchor, anchor_yaw));
    let choice = if bikini_mode { OutfitChoice::MandyBikini } else { OutfitChoice::Auto };
    start_scene(
        actor0,
        actor1,
        player_is_actor1,
        live_anchor,
        live_yaw,
        from_mandy_sink,
        choice,
        anchor_filter,
        car_exit,
        locked_vehicle,
        car_constraint,
    );
}

fn switch_stage(delta: isize) {
    let (
        actor0,
        actor1,
        anchor,
        anchor_yaw,
        pack_idx,
        cur_stage,
        cur_strip,
        bikini_mode,
        anchor_filter,
        car_constraint,
    ) = {
        let Ok(s) = SESSION.lock() else { return };
        if !s.active {
            return;
        }
        (
            s.actor0,
            s.actor1,
            s.anchor,
            s.anchor_yaw,
            s.pack_idx,
            s.stage_idx,
            s.strip_level,
            s.bikini_mode,
            s.anchor_filter,
            s.car_constraint,
        )
    };

    let (
        new_pack_idx,
        pack_pos,
        pack_total,
        pack_name,
        first_person_pack,
        new_idx,
        stage_total,
        stage_id,
        label,
        fps,
        fc,
        looping,
        speed,
        strip,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        clips,
    ) = {
        let Ok(guard) = packs().lock() else { return };
        let Some((next_pack, next_stage, p_pos, p_total)) =
            step_stage_across_packs(&guard, pack_idx, cur_stage, anchor_filter, delta)
        else {
            return;
        };
        let p = &guard[next_pack];
        let st = &p.stages[next_stage];
        (
            next_pack,
            p_pos,
            p_total,
            p.name.clone(),
            p.first_person_pack,
            next_stage,
            p.stages.len(),
            st.id.clone(),
            st.label.clone(),
            st.clip.fps,
            st.clip.frame_count,
            st.clip.looping,
            st.default_speed,
            st.strip,
            st.penis_bend_deg,
            st.oral_mouth_open,
            st.oral_role,
            st.contact_mode,
            st.depth_limit_m,
            st.clip.actors.clone(),
        )
    };

    if skeleton::set_stage(
        anchor,
        anchor_yaw,
        [actor0, actor1],
        fps,
        fc,
        looping,
        &clips,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        car_constraint,
        true,
    ) {
        let crossed_pack = new_pack_idx != pack_idx;
        if crossed_pack {
            SELECTED_PACK.store(new_pack_idx, Ordering::Relaxed);
        }
        SELECTED_STAGE.store(new_idx, Ordering::Relaxed);
        if let Some((ped0, pos0, yaw0)) = skeleton::actor_world_transform(0) {
            undress::update_locked_target(ped0, pos0, yaw0);
        }
        if let Some((ped1, pos1, yaw1)) = skeleton::actor_world_transform(1) {
            undress::update_locked_target(ped1, pos1, yaw1);
        }
        // Never downgrade from Full Nude to Top when seamlessly flowing into another pack's Stage 0.
        let effective_strip = if cur_strip == StripLevel::Full { StripLevel::Full } else { strip };
        if !bikini_mode
            && AUTO_UNDRESS.load(Ordering::Relaxed)
            && effective_strip != StripLevel::None
            && effective_strip != cur_strip
        {
            undress::request_strip(actor0, effective_strip, false);
            undress::request_strip(actor1, effective_strip, true);
        }
        camera::on_pack_stage_changed(first_person_pack, contact_mode, oral_role);
        undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());
        if let Ok(mut s) = SESSION.lock() {
            s.pack_idx = new_pack_idx;
            s.stage_idx = new_idx;
            s.speed = speed;
            if !bikini_mode && AUTO_UNDRESS.load(Ordering::Relaxed) && effective_strip != StripLevel::None {
                s.strip_level = effective_strip;
            }
        }
        let toast_body = if crossed_pack && pack_total > 1 {
            format!("{pack_name}（动画包 {pack_pos}/{pack_total}）— {label} [{}/{stage_total}]", new_idx + 1)
        } else if pack_total > 1 {
            format!("{label} [{}/{stage_total}]（动画包 {pack_pos}/{pack_total}）", new_idx + 1)
        } else {
            format!("{label} [{}/{stage_total}]", new_idx + 1)
        };
        scene_toast("亲密", &toast_body, if crossed_pack { 4.5 } else { 3.5 });
        let now = now_ms();
        haptics::trigger_stage_pulse();
        trigger_pad_rumble_fallback(75, 95.0);
        audio::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        face::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        if crossed_pack {
            tracing::info!(
                "intimacy: seamlessly advanced to pack #{new_pack_idx} '{pack_name}' ({pack_pos}/{pack_total}) stage #{new_idx} '{label}' (speed={speed:.2}x, mouth_open={oral_mouth_open:.2}, oral_role={oral_role:?})"
            );
        } else {
            tracing::info!(
                "intimacy: switched to stage #{new_idx} '{label}' (speed={speed:.2}x, mouth_open={oral_mouth_open:.2}, oral_role={oral_role:?})"
            );
        }
    }
}

fn stop_scene(reason: &str) {
    SCENE_ACTIVE.store(false, Ordering::Release);
    PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
    if let Ok(mut imp) = PELVIS_IMPACT.lock() {
        imp.reset();
    }
    mute_dualsense_outputs();
    let (was_active, was_from_mandy_sink, a0, a1) = {
        let Ok(mut s) = SESSION.lock() else { return };
        let a = s.active;
        let ms = s.from_mandy_sink;
        let p0 = s.actor0;
        let p1 = s.actor1;
        s.active = false;
        s.from_mandy_sink = false;
        s.bikini_mode = false;
        s.anchor_filter = None;
        s.car_exit = None;
        s.locked_vehicle = None;
        s.car_constraint = None;
        (a, ms, p0, p1)
    };
    if !was_active {
        return;
    }
    skeleton::clear();
    face::clear();
    audio::request_stop_scene_audio();
    camera::set_scene(false, Vec3::ZERO, 0.0, 0, 0);
    // Queue clothing restoration BEFORE unlocking so `request_unlock_all` sees pending restore
    // batches and holds `EntityCmd::Unlock` until clothes re-apply (~220 ms), preventing
    // `CEventShockingSeenNaked` flee triggers on companion peds right after scene exit.
    undress::request_restore_all();
    undress::request_unlock_all();
    undress::request_restore_hidden_props();
    let now = now_ms();
    POST_EXIT_PEDS[0].store(a0, Ordering::Release);
    POST_EXIT_PEDS[1].store(a1, Ordering::Release);
    POST_EXIT_DIAG_AT_MS.store(now.saturating_add(1500), Ordering::Release);
    if was_from_mandy_sink {
        undress::arm_post_resume_warp_watch(a1, 3500);
        mandy_sink::mark_completed_mission_scene(now);
    }
    mandy_sink::release_modal_pause_token();
    mandy_sink::set_suppress_reject(false);
    mandy_sink::set_mission_paused(false);
    bootycall::on_scene_stopped(reason == "user exit");
    escort::on_scene_stopped(reason == "user exit");
    strip_club::on_scene_stopped(reason == "user exit");
    scene_toast("亲密", "场景结束 — 服装与控制已恢复", 3.0);
    tracing::info!("intimacy: scene STOPPED ({reason}); outfits & camera restored");
}

/// Launches VISF's native scene for Lucia's Street Escort loop once the male client has parked at a
/// secluded spot — supports inside-car (`CarFront`, `CarRear`), pickup `TruckBed`, exterior parked
/// car (`CarHood`, `CarTrunk`, `CarSide`), alley/building `Wall`, indoor furniture, OR open public
/// street (`target == None`, `WorldProbe`-adjusted at Lucia's standing position).
pub(crate) fn start_escort_scene(
    client_ped: usize,
    client_veh: usize,
    naked: bool,
    target: Option<furniture::FurnitureTarget>,
) -> bool {
    let Some(player) = local_player_ped() else {
        return false;
    };
    if !is_ped_live(client_ped) {
        return false;
    }
    let Some(ppos) = entity_world_pos(player) else {
        return false;
    };
    let outfit = if naked {
        OutfitChoice::FullNude
    } else {
        OutfitChoice::MandyBikini
    };
    let roles = resolve_scene_roles(player, client_ped);
    let (anchor, yaw, anchor_filter, exit_spots, lock_veh, car_constraint, kind_label) = if let Some(ft) = target {
        let veh = if ft.kind.is_car() && ft.entity != 0 && rva::is_vehicle_live(ft.entity) {
            Some(ft.entity)
        } else if ft.kind.is_car() && client_veh != 0 && rva::is_vehicle_live(client_veh) {
            Some(client_veh)
        } else {
            None
        };
        tracing::info!(
            "intimacy[escort]: launching {:?} scene (client={client_ped:#x}, veh={:?}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, floor_z={:.2}, surf_z={:.2}, naked={naked})",
            ft.kind,
            veh,
            ft.anchor_pos.x,
            ft.anchor_pos.y,
            ft.anchor_pos.z,
            ft.anchor_yaw,
            ft.floor_z,
            ft.surface_z,
        );
        (
            ft.anchor_pos,
            ft.anchor_yaw,
            Some(ft.kind.anchor_type()),
            ft.exit_spots,
            veh,
            ft.car_constraint,
            ft.kind.prompt_noun(),
        )
    } else {
        let y = entity_yaw(player);
        let adj = rva::adjust_anchor_for_boundaries(ppos, y);
        tracing::info!(
            "intimacy[escort]: launching public/street scene (client={client_ped:#x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, naked={naked})",
            adj.x,
            adj.y,
            adj.z,
            y,
        );
        (adj, y, None, None, None, None, "Public")
    };
    let ok = start_scene(
        roles.actor0,
        roles.actor1,
        roles.player_is_actor1,
        anchor,
        yaw,
        false,
        outfit,
        anchor_filter,
        exit_spots,
        lock_veh,
        car_constraint,
    );
    if !ok {
        tracing::warn!("intimacy[escort]: start_scene returned false for kind={kind_label}");
    }
    ok
}

/// Runs once per frame from the `PropagateFrame` camera tick.
fn tick_frame() {
    let now = now_ms();
    let prev = LAST_TICK_MS.swap(now, Ordering::Relaxed);
    let dt = if prev == 0 { 0.016 } else { ((now.saturating_sub(prev)) as f32 / 1000.0).clamp(0.001, 0.1) };

    if !ENABLED.load(Ordering::Relaxed) {
        stop_scene("mod disabled");
        bootycall::request_abort();
        escort::request_abort("mod disabled");
        flirt::request_abort("mod disabled");
        strip_club::request_abort("mod disabled");
        return;
    }

    phone::tick();
    fappages::tick();
    pester::tick();

    // Validate live actors while scene is running.
    let (active, speed, actor0, actor1) = {
        let Ok(s) = SESSION.lock() else { return };
        (s.active, s.speed, s.actor0, s.actor1)
    };
    if active {
        if !is_ped_live(actor0) || !is_ped_live(actor1) {
            stop_scene("actor despawned");
            return;
        }
        skeleton::advance_clock(dt, speed);
        camera::update_collision_probe();
        undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());
        if skeleton::take_cabin_auto_dirty() {
            if let Some((ped0, pos0, yaw0)) = skeleton::actor_world_transform(0) {
                undress::update_locked_target(ped0, pos0, yaw0);
            }
            if let Some((ped1, pos1, yaw1)) = skeleton::actor_world_transform(1) {
                undress::update_locked_target(ped1, pos1, yaw1);
            }
        }
        if now.saturating_sub(LAST_REFRESH_MS.load(Ordering::Relaxed)) >= 1000 {
            LAST_REFRESH_MS.store(now, Ordering::Relaxed);
            skeleton::refresh_attached_bones();
        }
        let diag_at = DIAG_FOLLOWUP_AT_MS.load(Ordering::Relaxed);
        if diag_at != 0 && now >= diag_at && DIAG_FOLLOWUP_AT_MS.swap(0, Ordering::Relaxed) != 0 {
            skeleton::refresh_attached_bones();
            skeleton::log_diagnostics("t+2.5s");
            undress::log_worn_summary("t+2.5s actor0", actor0);
            undress::log_worn_summary("t+2.5s actor1", actor1);
            let (ev_skips, ent_skips, task_skips, anim_skips) = mandy_sink::pause_skip_counts();
            let pos_blocks = undress::pos_block_count();
            let (del_blocks, qd_blocks, dp_blocks, dv_blocks) = undress::despawn_block_counts();
            tracing::info!(
                "intimacy[diag] t+2.5s mission_lock: events_stage_skips={ev_skips} entity_stage_skips={ent_skips} ai_task_skips={task_skips} anim_dir_skips={anim_skips} pos_blocks={pos_blocks} despawn_blocks=(can_del={del_blocks}, queue_destroy={qd_blocks}, destroy_ped={dp_blocks}, destroy_veh={dv_blocks})"
            );
        }
    }

    let foreground = game_is_foreground();
    let game_paused = rva::is_game_paused();
    let binds = keybinds::current();
    let (wheel_delta, mouse_active) = if foreground {
        (mouse::take_bind_wheel(), mouse::take_mouse_activity())
    } else {
        mouse::set_capture(false);
        let _ = mouse::take_bind_wheel();
        let _ = mouse::take_mouse_activity();
        (0, false)
    };

    let Ok(mut keys) = KEYS.lock() else { return };
    let Ok(mut pad) = PAD.lock() else { return };
    if foreground {
        keys.poll_frame(wheel_delta);
    } else {
        keys.clear();
    }

    let kb_any = foreground && keys.any_keyboard_key_held();
    let stamp = now.max(1);
    if kb_any {
        LAST_KB_KEY_MS.store(stamp, Ordering::Relaxed);
    }
    let suppress_iopad = should_suppress_iopad(
        foreground,
        kb_any,
        stamp,
        LAST_KB_KEY_MS.load(Ordering::Relaxed),
    );
    pad.poll(suppress_iopad, foreground);

    let pad_any = pad.any_input_active();
    if kb_any || mouse_active {
        ACTIVE_INPUT_KBM.store(true, Ordering::Relaxed);
    } else if pad_any {
        ACTIVE_INPUT_KBM.store(false, Ordering::Relaxed);
    }

    let kb_move_held = foreground && active && !game_paused && keys.action_held(&binds, keybinds::Action::MoveMod);
    let pole_cam_orbit = foreground
        && !active
        && !game_paused
        && !native_ui::is_modal_open()
        && escort::is_pole_cam_active();
    let want_mouse = (foreground
        && active
        && !game_paused
        && ((camera::enabled() && camera::mode() == camera::CamMode::Orbit) || kb_move_held))
        || pole_cam_orbit;
    mouse::set_capture(want_mouse);

    let fappages_book_visible = !active && !game_paused && fappages::wants_book_prompt();
    let pester_match_visible = !active && !game_paused && pester::wants_match_message_prompt();
    if fappages_book_visible || pester_match_visible {
        let prompt_fired = prompt::poll_phone_book_triggered();
        let any_held = pad.held(gamepad::BTN_A)
            || pad.held(gamepad::BTN_Y)
            || keys.held(VK_RETURN as i32)
            || keys.held(VK_SPACE as i32)
            || keys.held(VK_E as i32)
            || keys.held(VK_F as i32);
        let any_pressed = pad.pressed(gamepad::BTN_A)
            || pad.pressed(gamepad::BTN_Y)
            || keys.pressed(VK_RETURN as i32)
            || keys.pressed(VK_SPACE as i32)
            || keys.pressed(VK_E as i32)
            || keys.pressed(VK_F as i32);
        if fappages_book_visible && fappages::step_book_input(now, any_held, any_pressed, prompt_fired) {
            fappages::on_book_prompt_triggered();
        } else if pester_match_visible && pester::step_match_message_input(now, any_held, any_pressed, prompt_fired) {
            pester::on_match_message_triggered();
        }
    } else {
        prompt::reset_phone_book_latch();
    }

    let crib_mods = binds.crib_used_pad_modifiers();
    let freeroam_mods = binds.freeroam_used_pad_modifiers();
    let scene_mods = binds.scene_used_pad_modifiers();
    let crib_kb_mods = binds.crib_used_kb_modifiers();
    let freeroam_kb_mods = binds.freeroam_used_kb_modifiers();
    let scene_kb_mods = binds.scene_used_kb_modifiers();
    let pad_act_ex = |a: keybinds::PadAction, exclude_mods: u32| {
        let pb = binds.get_pad(a);
        pad.bind_pressed_ex(pb.modifier, pb.button, exclude_mods)
    };
    let kb_act_ex = |a: keybinds::Action, exclude_mods: &keybinds::KbModSet| {
        keys.action_pressed_ex(&binds, a, exclude_mods.as_slice())
    };
    let crib_vis = !active && !game_paused && bootycall::crib_prompts_visible();
    let spend_k = binds.get(keybinds::Action::SpendTime);
    let spend_kb_custom = !spend_k.is_none();
    let spend_p = binds.get_pad(keybinds::PadAction::SpendTime);
    let dismiss_k = binds.get(keybinds::Action::SendHome);
    let dismiss_kb_custom = !dismiss_k.is_none();
    let dismiss_kb_is_combo = dismiss_k.0.modifier != 0 || dismiss_k.1.modifier != 0;
    let dismiss_p = binds.get_pad(keybinds::PadAction::SendHome);

    let spend_custom = crib_vis
        && (kb_act_ex(keybinds::Action::SpendTime, &crib_kb_mods)
            || pad_act_ex(keybinds::PadAction::SpendTime, crib_mods));
    let dismiss_kb_pressed = !active && !game_paused && kb_act_ex(keybinds::Action::SendHome, &crib_kb_mods);
    let dismiss_pad_pressed =
        !active && !game_paused && pad_act_ex(keybinds::PadAction::SendHome, crib_mods);
    // Singular binds (e.g. `R`/`V`/`C` on KB or `Y`/`X` on pad) only dismiss at the crib while the
    // prompt is shown so reloading, entering cars, or jumping outside the crib never accidentally
    // dismisses Mandy/escorts; 2-input combos (e.g. `Ctrl+R`, `LB+X`, `LT+X`) dismiss anytime.
    let dismiss_crib = crib_vis && (dismiss_kb_pressed || dismiss_pad_pressed);
    let dismiss_anytime = !active
        && !game_paused
        && bootycall::active_companion_ped().is_some()
        && ((dismiss_kb_is_combo && dismiss_kb_pressed) || (dismiss_p.modifier != 0 && dismiss_pad_pressed));
    let pad_now = pad.any_button_held();
    let pad_prev = pad.prev_any_button_held();
    if pad_now || pad_prev {
        LAST_PAD_BTN_MS.store(stamp, Ordering::Relaxed);
    }
    let kb_active = is_kb_prompt_active(
        stamp,
        pad_now,
        pad_prev,
        LAST_PAD_BTN_MS.load(Ordering::Relaxed),
        kb_any,
        LAST_KB_KEY_MS.load(Ordering::Relaxed),
    );
    let (prompt_primary, prompt_secondary) = if crib_vis {
        prompt::poll_triggered(kb_active)
    } else {
        prompt::reset_trigger_latches();
        (false, false)
    };
    let (furn_primary, furn_secondary) = if !active && !game_paused && bootycall::furniture_prompt_visible() && furniture::has_active_target() {
        prompt::poll_furniture_triggered()
    } else {
        prompt::reset_furniture_latch();
        (false, false)
    };
    let allow_native_primary = should_allow_native_crib_slot(
        kb_active,
        spend_kb_custom,
        spend_p,
        gamepad::BTN_Y,
        prompt::slot_pad_matched(0),
        crib_mods,
        &pad,
        crib_kb_mods.as_slice(),
        &keys,
    );
    let allow_native_secondary = should_allow_native_crib_slot(
        kb_active,
        dismiss_kb_custom,
        dismiss_p,
        gamepad::BTN_X,
        prompt::slot_pad_matched(1),
        crib_mods,
        &pad,
        crib_kb_mods.as_slice(),
        &keys,
    );
    bootycall::tick_frame(
        (prompt_primary && allow_native_primary) || spend_custom,
        (prompt_secondary && allow_native_secondary) || dismiss_crib,
        furn_primary,
        furn_secondary,
        dismiss_anytime,
    );

    let kb_twerk_toggle = !active
        && !game_paused
        && !keys.held(keybinds::VK_CONTROL)
        && !keys.held(keybinds::VK_MENU)
        && !keys.held(VK_SHIFT as i32)
        && keys.pressed(b'T' as i32);
    let pad_twerk_toggle =
        !active && !game_paused && pad.bind_pressed_ex(gamepad::BTN_LB, gamepad::BTN_DPAD_DOWN, 0);
    strip_club::tick_frame(true, game_paused, active);
    escort::tick_frame(true, game_paused, active, kb_twerk_toggle || pad_twerk_toggle);
    flirt::tick_frame(true, game_paused, active);

    if !active {
        let post_diag = POST_EXIT_DIAG_AT_MS.load(Ordering::Acquire);
        if post_diag != 0 && now >= post_diag && POST_EXIT_DIAG_AT_MS.swap(0, Ordering::AcqRel) != 0 {
            let p0 = POST_EXIT_PEDS[0].swap(0, Ordering::AcqRel);
            let p1 = POST_EXIT_PEDS[1].swap(0, Ordering::AcqRel);
            if p0 != 0 && is_ped_live(p0) {
                undress::log_worn_summary("post-exit actor0", p0);
            }
            if p1 != 0 && is_ped_live(p1) {
                undress::log_worn_summary("post-exit actor1", p1);
                if let Some(pos) = entity_world_pos(p1) {
                    tracing::info!(
                        "intimacy[diag] post-exit actor1 pos=({:.2}, {:.2}, {:.2})",
                        pos.x,
                        pos.y,
                        pos.z
                    );
                }
            }
        }

        // 0) Fire any scheduled post-sink cigar-box modal (`ig7_crash1_10 + 6.0 s`).
        mandy_sink::poll_pending_modal();

        // 1) Process any selection made on the game's native Modal Choice Dialog (works on KB+M & Controller).
        if let Some((choice, from_mission)) = native_ui::take_choice() {
            match choice {
                native_ui::KitchenChoice::Decline => {
                    furniture::clear_pending_scene();
                    if from_mission {
                        mandy_sink::mark_declined(now);
                    }
                    tracing::info!("intimacy: player declined native choice modal (from_mission={from_mission})");
                }
                native_ui::KitchenChoice::Bikini | native_ui::KitchenChoice::Nude => {
                    let pending_furniture = if !from_mission {
                        furniture::take_pending_scene()
                    } else {
                        furniture::clear_pending_scene();
                        None
                    };
                    if let Some(player) = local_player_ped() {
                        if let Some(ppos) = entity_world_pos(player) {
                            let bootycall_partner = if !from_mission {
                                bootycall::active_scene_partner_ped()
                                    .and_then(|ped| entity_world_pos(ped).map(|pos| (ped, pos)))
                            } else {
                                None
                            };
                            let partner = bootycall_partner
                                .or_else(|| find_mandy_near(player, ppos, 16.0))
                                .or_else(|| find_nearest_ped(player, ppos, 10.0));
                            if let Some((ped, _mpos)) = partner {
                                let (anchor, yaw, anchor_filter, exit_spots, lock_veh, car_constraint) = if let Some(ft) = pending_furniture {
                                    let veh = (ft.kind.is_car() && ft.entity != 0).then_some(ft.entity);
                                    tracing::info!(
                                        "intimacy: launching {:?} context scene (anchor_type='{}', key={:#018x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, exit_spots={}, lock_veh={:?})",
                                        ft.kind,
                                        ft.kind.anchor_type(),
                                        ft.key64,
                                        ft.anchor_pos.x,
                                        ft.anchor_pos.y,
                                        ft.anchor_pos.z,
                                        ft.anchor_yaw,
                                        ft.exit_spots.is_some(),
                                        veh,
                                    );
                                    (ft.anchor_pos, ft.anchor_yaw, Some(ft.kind.anchor_type()), ft.exit_spots, veh, ft.car_constraint)
                                } else {
                                    let y = entity_yaw(player);
                                    (rva::adjust_anchor_for_boundaries(ppos, y), y, None, None, None, None)
                                };
                                let outfit = if choice == native_ui::KitchenChoice::Bikini {
                                    OutfitChoice::MandyBikini
                                } else {
                                    OutfitChoice::FullNude
                                };
                                let roles = resolve_scene_roles(player, ped);
                                if !start_scene(
                                    roles.actor0,
                                    roles.actor1,
                                    roles.player_is_actor1,
                                    anchor,
                                    yaw,
                                    from_mission,
                                    outfit,
                                    anchor_filter,
                                    exit_spots,
                                    lock_veh,
                                    car_constraint,
                                ) && from_mission
                                {
                                    undress::request_unlock_all();
                                    mandy_sink::set_mission_paused(false);
                                }
                            } else if from_mission {
                                undress::request_unlock_all();
                                mandy_sink::set_mission_paused(false);
                            }
                        } else if from_mission {
                            undress::request_unlock_all();
                            mandy_sink::set_mission_paused(false);
                        }
                    } else if from_mission {
                        undress::request_unlock_all();
                        mandy_sink::set_mission_paused(false);
                    }
                }
            }
            return;
        }

        // While the native in-game choice dialog is open, let the game's native modal UI own all input.
        if native_ui::is_modal_open() {
            return;
        }

        if game_paused {
            return;
        }
        // Gamepad moving / repositioning controls during solo Pole Dancing and Private VIP Lap Dancing:
        // Hold pad_move_mod (RB by default) + Left Stick (XY), Right Stick / D-Pad (Z + Yaw),
        // or ResetPos (RB + L3) to snap back to default alignment.
        if escort::is_pole_dancing().is_some() || strip_club::is_lap_dancing() {
            let mv_mod = binds.move_mod_mask();
            if pad_act_ex(keybinds::PadAction::ResetPos, freeroam_mods) {
                if escort::nudge_active_pole_dance(Vec3::ZERO, 0.0, true) {
                    undress::request_toast(&tr("位置"), &tr("钢管舞位置已重置"), 2.0);
                } else if strip_club::nudge_active_lap_dance(Vec3::ZERO, 0.0, true) {
                    undress::request_toast(&tr("位置"), &tr("膝上舞位置已重置"), 2.0);
                }
            } else if pad.connected() && mv_mod != 0 && pad.held(mv_mod) {
                let (lx, ly) = pad.left_stick();
                let (rx, ry) = pad.right_stick();
                let dpad_z = (if pad.held(gamepad::BTN_DPAD_UP) { 1.0f32 } else { 0.0 })
                    - (if pad.held(gamepad::BTN_DPAD_DOWN) { 1.0f32 } else { 0.0 });
                let dpad_yaw = (if pad.held(gamepad::BTN_DPAD_LEFT) { 1.0f32 } else { 0.0 })
                    - (if pad.held(gamepad::BTN_DPAD_RIGHT) { 1.0f32 } else { 0.0 });
                let dz_in = if ry.abs() > 0.0 { ry } else { dpad_z };
                let yaw_in = if rx.abs() > 0.0 { -rx } else { dpad_yaw };
                if lx != 0.0 || ly != 0.0 || dz_in != 0.0 || yaw_in != 0.0 {
                    let (cam_right, cam_fwd) = camera::horizontal_basis();
                    let move_speed = 0.85 * dt;
                    let z_speed = 0.65 * dt;
                    let yaw_speed = 1.50 * dt;
                    let dxyz = cam_right
                        .scale(lx * move_speed)
                        .add(cam_fwd.scale(ly * move_speed))
                        .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                    let dyaw = yaw_in * yaw_speed;
                    if !escort::nudge_active_pole_dance(dxyz, dyaw, false) {
                        let _ = strip_club::nudge_active_lap_dance(dxyz, dyaw, false);
                    }
                }
            } else if pole_cam_orbit {
                // Native `camScriptDirector` third-person pole camera orbit (Mouse + Wheel, Right Stick + LT/RT)
                let (mdx, mdy, mwheel) = mouse::take_deltas();
                let mut dyaw = 0.0f32;
                let mut dpitch = 0.0f32;
                let mut ddist = 0.0f32;
                if mdx != 0 {
                    dyaw += (mdx as f32) * 0.0042;
                }
                if mdy != 0 {
                    dpitch += (mdy as f32) * 0.0034;
                }
                if mwheel != 0 {
                    ddist -= (mwheel as f32 / 120.0) * 0.14;
                }
                if pad.connected() && !binds.any_action_mod_held(&pad) {
                    let (rx, ry) = pad.right_stick();
                    let (lt, rt) = pad.triggers();
                    dyaw += rx * 2.1 * dt;
                    dpitch += ry * 1.45 * dt;
                    ddist += (lt - rt) * 1.2 * dt;
                }
                if dyaw != 0.0 || dpitch != 0.0 || ddist != 0.0 {
                    escort::adjust_pole_cam_orbit(dyaw, dpitch, ddist);
                }
            }
        }
        // Open Choice Dialog (KB default F7 / VODKA-Safe F5, optional custom KB+M or controller bind)
        let quick_uses_shift = binds.get(keybinds::Action::QuickStart).0.modifier == keybinds::VK_SHIFT
            || binds.get(keybinds::Action::QuickStart).1.modifier == keybinds::VK_SHIFT;
        let shift_held = !quick_uses_shift && keys.held(VK_SHIFT as i32);
        if kb_act_ex(keybinds::Action::OpenModal, &freeroam_kb_mods)
            || pad_act_ex(keybinds::PadAction::OpenModal, freeroam_mods)
        {
            if let Some(player) = local_player_ped() {
                if let Some(ppos) = entity_world_pos(player) {
                    let partner = bootycall::active_scene_partner_ped()
                        .and_then(|ped| entity_world_pos(ped).map(|pos| (ped, pos)))
                        .or_else(|| find_mandy_near(player, ppos, 16.0))
                        .or_else(|| find_nearest_ped(player, ppos, 10.0));
                    if let Some((ped, _)) = partner {
                        let is_lucia = rva::is_lucia_ped(player);
                        let in_house = !is_lucia && mandy_sink::is_in_mandy_house(ppos);
                        if in_house {
                            undress::request_freeze_for_modal(player, ped);
                            mandy_sink::set_mission_paused(true);
                            native_ui::open_kitchen_choice_modal(true);
                        } else if is_lucia {
                            let name = if rva::is_jason_ped(ped) { "Jason" } else { bootycall::active_companion_name() };
                            native_ui::open_companion_crib_choice_modal(&tr(name), false, true);
                        } else if rva::is_lucia_ped(ped) {
                            native_ui::open_companion_crib_choice_modal("Lucia", false, false);
                        } else {
                            native_ui::open_kitchen_choice_modal(false);
                        }
                    } else {
                        undress::request_toast(&tr("亲密"), &tr("附近没有可互动的伙伴"), 3.0);
                    }
                }
            }
        }
        // Quick Start (KB default F8, Controller default LB+DpadUp): Instant start / replay near Mandy or partner
        let quick_start = kb_act_ex(keybinds::Action::QuickStart, &freeroam_kb_mods)
            || pad_act_ex(keybinds::PadAction::QuickStart, freeroam_mods);
        if quick_start {
            if let Some(player) = local_player_ped() {
                if let Some(ppos) = entity_world_pos(player) {
                    let partner = bootycall::active_scene_partner_ped()
                        .and_then(|ped| entity_world_pos(ped).map(|pos| (ped, pos)))
                        .or_else(|| find_mandy_near(player, ppos, 14.0))
                        .or_else(|| find_nearest_ped(player, ppos, 8.0));
                    if let Some((ped, _pos)) = partner {
                        // Anchor directly where player is standing, refined via native WorldProbe against
                        // floor surface height and nearby walls/furniture.
                        let yaw = entity_yaw(player);
                        let anchor = rva::adjust_anchor_for_boundaries(ppos, yaw);
                        let roles = resolve_scene_roles(player, ped);
                        let in_house = !roles.player_is_actor1 && mandy_sink::is_in_mandy_house(ppos);
                        let choice = if shift_held { OutfitChoice::MandyBikini } else { OutfitChoice::Auto };
                        start_scene(
                            roles.actor0,
                            roles.actor1,
                            roles.player_is_actor1,
                            anchor,
                            yaw,
                            in_house,
                            choice,
                            None,
                            None,
                            None,
                            None,
                        );
                    } else {
                        undress::request_toast(&tr("亲密"), &tr("附近没有可互动的伙伴（8 米内）"), 3.0);
                        tracing::info!("intimacy: quick-start pressed but no nearby partner ped found within 8 m");
                    }
                }
            }
        }
        mute_dualsense_outputs();
        return;
    }

    // Active scene controls (Keyboard + Mouse + XInput / DualSense Controller — all customizable via intimacy-keys.ini).
    // Yield completely while the game's Pause Menu / Mod Settings is open so menu navigation never triggers scene binds.
    if game_paused {
        mute_dualsense_outputs();
        return;
    }
    let mut wheel_consumed = false;
    let check_kb_scene = |a: keybinds::Action, wc: &mut bool| -> bool {
        let hit = kb_act_ex(a, &scene_kb_mods);
        if hit && binds.get(a).uses_wheel() {
            *wc = true;
        }
        hit
    };
    let exit_pressed = check_kb_scene(keybinds::Action::EndScene, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::EndScene, scene_mods);
    match step_pending_user_exit(
        now,
        PENDING_USER_EXIT_AT_MS.load(Ordering::Acquire),
        exit_pressed,
    ) {
        PendingExitStep::Fire => {
            PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
            stop_scene("user exit");
            return;
        }
        PendingExitStep::Armed { exit_at_ms } => {
            PENDING_USER_EXIT_AT_MS.store(exit_at_ms, Ordering::Release);
            scene_toast("INTIMACY", "Ending scene...", 0.6);
            tracing::info!(
                "intimacy: user exit requested -> ending scene in {USER_EXIT_DELAY_MS}ms"
            );
        }
        PendingExitStep::Waiting | PendingExitStep::Idle => {}
    }
    if check_kb_scene(keybinds::Action::NextStage, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::NextStage, scene_mods)
    {
        switch_stage(1);
    } else if check_kb_scene(keybinds::Action::PrevStage, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::PrevStage, scene_mods)
    {
        switch_stage(-1);
    }
    if check_kb_scene(keybinds::Action::NextPack, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::NextPack, scene_mods)
    {
        switch_pack_delta(1);
    } else if check_kb_scene(keybinds::Action::PrevPack, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::PrevPack, scene_mods)
    {
        switch_pack_delta(-1);
    }
    if check_kb_scene(keybinds::Action::SpeedUp, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::SpeedUp, scene_mods)
    {
        if let Ok(mut s) = SESSION.lock() {
            s.speed = (s.speed + 0.2).clamp(0.4, 2.5);
            audio::update_speed(s.speed);
            face::update_speed(s.speed);
            scene_toast("亲密", &format!("速度：{:.1} 倍", s.speed), 2.0);
            tracing::info!("intimacy: speed -> {:.2}x", s.speed);
        }
    } else if check_kb_scene(keybinds::Action::SpeedDown, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::SpeedDown, scene_mods)
    {
        if let Ok(mut s) = SESSION.lock() {
            s.speed = (s.speed - 0.2).clamp(0.4, 2.5);
            audio::update_speed(s.speed);
            face::update_speed(s.speed);
            scene_toast("亲密", &format!("速度：{:.1} 倍", s.speed), 2.0);
            tracing::info!("intimacy: speed -> {:.2}x", s.speed);
        }
    }
    if check_kb_scene(keybinds::Action::CycleCamera, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::CycleCamera, scene_mods)
    {
        let m = camera::cycle_mode();
        let lbl = m.label();
        scene_toast("镜头", &lbl, 2.5);
        tracing::info!("intimacy: camera -> {lbl}");
    }
    if check_kb_scene(keybinds::Action::CycleOutfit, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::CycleOutfit, scene_mods)
    {
        let (next, bikini_mode, player_is_actor1) = {
            let Ok(mut s) = SESSION.lock() else { return };
            let (nl, bm) = match s.strip_level {
                StripLevel::None => (StripLevel::Bikini, true),
                StripLevel::Bikini => (StripLevel::Top, false),
                StripLevel::Top => (StripLevel::Full, false),
                _ => (StripLevel::None, false),
            };
            s.strip_level = nl;
            s.bikini_mode = bm;
            (nl, bm, s.player_is_actor1)
        };
        let toast_label = if bikini_mode {
            if player_is_actor1 {
                undress::request_strip(actor0, StripLevel::BottomsOnly, false);
                undress::request_strip(actor1, StripLevel::Bikini, true);
                "保留服装"
            } else {
                undress::request_strip(actor0, StripLevel::Full, false);
                undress::request_strip(actor1, StripLevel::Bikini, true);
                if is_mandy_ped(actor1) { "Mandy 的比基尼" } else { "伙伴的服装" }
            }
        } else if next == StripLevel::None {
            undress::request_restore_all();
            "原始服装"
        } else if next == StripLevel::Top {
            undress::request_strip(actor0, StripLevel::Top, false);
            undress::request_strip(actor1, StripLevel::Top, true);
            "上身脱衣"
        } else {
            undress::request_strip(actor0, StripLevel::Full, false);
            undress::request_strip(actor1, StripLevel::Full, true);
            "全裸"
        };
        scene_toast("服装", toast_label, 2.5);
        tracing::info!("intimacy: outfit mode -> {toast_label} (level={next:?}, bikini_mode={bikini_mode})");
    }

    // Drain raw mouse deltas once so orbit camera & optional `kb_move_mod` never fight over them.
    let (mdx, mdy, mwheel) = if want_mouse { mouse::take_deltas() } else { (0, 0, 0) };

    // Orbit camera: Mouse move + Mouse Wheel zoom, I/J/K/L + O/P keys, and Controller Right Stick + LT/RT
    let mut dyaw = 0.0f32;
    let mut dpitch = 0.0f32;
    let mut ddist = 0.0f32;
    if want_mouse && !kb_move_held && camera::enabled() && camera::mode() == camera::CamMode::Orbit {
        if mdx != 0 {
            dyaw += (mdx as f32) * 0.0045;
        }
        if mdy != 0 {
            dpitch += (mdy as f32) * 0.0038;
        }
        if mwheel != 0 && !wheel_consumed {
            // Scroll up (+120) zooms in (-dist), scroll down (-120) zooms out (+dist).
            ddist -= (mwheel as f32 / 120.0) * 0.18;
        }
    }
    if !kb_move_held {
        if keys.action_held(&binds, keybinds::Action::CamYawLeft) { dyaw -= 1.6 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamYawRight) { dyaw += 1.6 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamPitchUp) { dpitch += 1.2 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamPitchDown) { dpitch -= 1.2 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamZoomIn) { ddist -= 1.5 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamZoomOut) { ddist += 1.5 * dt; }
    }
    if pad.connected()
        && !binds.any_action_mod_held(&pad)
        && camera::mode() == camera::CamMode::Orbit
    {
        let (rx, ry) = pad.right_stick();
        let (lt, rt) = pad.triggers();
        dyaw += rx * 2.0 * dt;
        dpitch += ry * 1.4 * dt;
        ddist += (lt - rt) * 1.6 * dt;
    }
    if dyaw != 0.0 || dpitch != 0.0 || ddist != 0.0 {
        camera::adjust_orbit(dyaw, dpitch, ddist);
    }

    // Whole-scene positioning on KB+M: Hold `kb_move_mod` + WASD (move), E/Space (up), Q/C (down), Mouse X (rotate).
    if kb_move_held {
        let kx = (if keys.held(b'D' as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'A' as i32) { 1.0f32 } else { 0.0 });
        let ky = (if keys.held(b'W' as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'S' as i32) { 1.0f32 } else { 0.0 });
        let kz = (if keys.held(b'E' as i32) || keys.held(VK_SPACE as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'Q' as i32) || keys.held(b'C' as i32) { 1.0f32 } else { 0.0 });
        let kyaw = -(mdx as f32) * 0.0055;
        if kx != 0.0 || ky != 0.0 || kz != 0.0 || kyaw != 0.0 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let move_speed = 1.10 * dt;
            let z_speed = 0.85 * dt;
            let dxyz = cam_right
                .scale(kx * move_speed)
                .add(cam_fwd.scale(ky * move_speed))
                .add(Vec3::new(0.0, 0.0, kz * z_speed));
            apply_scene_nudge(dxyz, kyaw, false, false);
        }
    }

    // Whole-scene & individual-actor positioning on Controller:
    // - `RB + R3`: cycle nudge target (Whole Scene -> Actor 1 -> Actor 0 -> Whole Scene)
    // - `RB + L3` (`ResetPos`): reset active target (whole scene or selected actor)
    // - Hold `pad_move_mod` (`RB` by default) + Left Stick (XY), Right Stick / D-Pad (Z + Yaw)
    let mv_mod = binds.move_mod_mask();
    let cycle_nudge_target = || {
        let prev = NUDGE_MODE.load(Ordering::Relaxed);
        let next = match prev {
            2 => 1,
            1 => 0,
            _ => 2,
        };
        NUDGE_MODE.store(next, Ordering::Relaxed);
        let p_is_a1 = SESSION.lock().map(|s| s.player_is_actor1).unwrap_or(false);
        let lbl = match (next, p_is_a1) {
            (2, _) => "整个场景（双方）",
            (1, true) => "玩家（Lucia）",
            (0, true) => "伙伴",
            (1, false) => "伙伴",
            _ => "玩家（Jason）",
        };
        scene_toast("位置", &format!("微调目标：{}", tr(lbl)), 2.0);
        tracing::info!("intimacy: alignment nudge target -> {lbl} ({next})");
    };
    if pad.connected()
        && mv_mod != 0
        && pad.bind_pressed_ex(mv_mod, gamepad::BTN_RTHUMB, scene_mods & !mv_mod)
    {
        cycle_nudge_target();
    }
    if pad_act_ex(keybinds::PadAction::ResetPos, scene_mods) {
        let cur_mode = NUDGE_MODE.load(Ordering::Relaxed);
        if cur_mode == 2 {
            if apply_scene_nudge(Vec3::ZERO, 0.0, true, true) {
                scene_toast("位置", "场景位置已重置", 2.0);
            }
        } else {
            let target = cur_mode as usize;
            let _ = skeleton::nudge_actor(target, Vec3::ZERO, 0.0, true);
            if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                undress::request_move_actor(ped, pos, wyaw);
            }
            scene_toast("位置", "角色位置已重置", 2.0);
        }
    } else if pad.connected() && mv_mod != 0 && pad.held(mv_mod) {
        let (lx, ly) = pad.left_stick();
        let (rx, ry) = pad.right_stick();
        let dpad_z = (if pad.held(gamepad::BTN_DPAD_UP) { 1.0f32 } else { 0.0 })
            - (if pad.held(gamepad::BTN_DPAD_DOWN) { 1.0f32 } else { 0.0 });
        let dpad_yaw = (if pad.held(gamepad::BTN_DPAD_LEFT) { 1.0f32 } else { 0.0 })
            - (if pad.held(gamepad::BTN_DPAD_RIGHT) { 1.0f32 } else { 0.0 });
        let dz_in = if ry.abs() > 0.0 { ry } else { dpad_z };
        let yaw_in = if rx.abs() > 0.0 { -rx } else { dpad_yaw };
        if lx != 0.0 || ly != 0.0 || dz_in != 0.0 || yaw_in != 0.0 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let cur_mode = NUDGE_MODE.load(Ordering::Relaxed);
            if cur_mode == 2 {
                let move_speed = 1.10 * dt;
                let z_speed = 0.85 * dt;
                let yaw_speed = 1.65 * dt;
                let dxyz = cam_right
                    .scale(lx * move_speed)
                    .add(cam_fwd.scale(ly * move_speed))
                    .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                let dyaw = yaw_in * yaw_speed;
                apply_scene_nudge(dxyz, dyaw, false, false);
            } else {
                let target = cur_mode as usize;
                let move_speed = 0.38 * dt;
                let z_speed = 0.30 * dt;
                let yaw_speed = 1.20 * dt;
                let dxyz_w = cam_right
                    .scale(lx * move_speed)
                    .add(cam_fwd.scale(ly * move_speed))
                    .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                let (_, anchor_yaw) = skeleton::current_scene_anchor().unwrap_or((Vec3::ZERO, 0.0));
                let local_dxyz = dxyz_w.rotate_z(-anchor_yaw);
                let dyaw = yaw_in * yaw_speed;
                let _ = skeleton::nudge_actor(target, local_dxyz, dyaw, false);
                if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                    undress::request_move_actor(ped, pos, wyaw);
                }
            }
        }
    }

    // Live erection angle adjustment (KB default Numpad 1/3 + optional KB+M combo or controller binds)
    if check_kb_scene(keybinds::Action::ErectDown, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::ErectDown, scene_mods)
    {
        let deg = skeleton::adjust_penis_bend(-5.0);
        tracing::info!("intimacy: penis bend -> {deg:+.0} deg");
    } else if check_kb_scene(keybinds::Action::ErectUp, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::ErectUp, scene_mods)
    {
        let deg = skeleton::adjust_penis_bend(5.0);
        tracing::info!("intimacy: penis bend -> {deg:+.0} deg");
    }

    // Live scene & actor alignment nudge (default Numpad, or Arrow/TKL preset, or custom intimacy-keys.ini)
    if check_kb_scene(keybinds::Action::NudgeTarget, &mut wheel_consumed) {
        cycle_nudge_target();
    }
    let shift_scene = keys.held(VK_SHIFT as i32)
        && !scene_kb_mods.as_slice().contains(&keybinds::VK_SHIFT);
    let mode = if shift_scene { 2 } else { NUDGE_MODE.load(Ordering::Relaxed) };
    let step = if mode == 2 { 0.05f32 } else { 0.02f32 };
    let mut n = Vec3::ZERO;
    if check_kb_scene(keybinds::Action::NudgeLeft, &mut wheel_consumed) { n.x -= step; }
    if check_kb_scene(keybinds::Action::NudgeRight, &mut wheel_consumed) { n.x += step; }
    if check_kb_scene(keybinds::Action::NudgeForward, &mut wheel_consumed) { n.y += step; }
    if check_kb_scene(keybinds::Action::NudgeBack, &mut wheel_consumed) { n.y -= step; }
    if check_kb_scene(keybinds::Action::NudgeDown, &mut wheel_consumed) { n.z -= step; }
    if check_kb_scene(keybinds::Action::NudgeUp, &mut wheel_consumed) { n.z += step; }
    let mut rot_step = 0.0f32;
    if check_kb_scene(keybinds::Action::NudgeRotLeft, &mut wheel_consumed) { rot_step += 15.0f32.to_radians(); }
    if check_kb_scene(keybinds::Action::NudgeRotRight, &mut wheel_consumed) { rot_step -= 15.0f32.to_radians(); }
    let reset = check_kb_scene(keybinds::Action::NudgeReset, &mut wheel_consumed);
    if reset || n != Vec3::ZERO || rot_step != 0.0 {
        if mode == 2 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let dxyz = cam_right
                .scale(n.x)
                .add(cam_fwd.scale(n.y))
                .add(Vec3::new(0.0, 0.0, n.z));
            if apply_scene_nudge(dxyz, rot_step, reset, true) && reset {
                scene_toast("位置", "场景位置已重置", 2.0);
            }
        } else {
            let target = mode as usize;
            let (off, yaw) = skeleton::nudge_actor(target, n, rot_step, reset);
            if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                undress::request_move_actor(ped, pos, wyaw);
            }
            tracing::info!(
                "intimacy: actor {target} alignment offset = ({:.3}, {:.3}, {:.3}), yaw={:.2}",
                off.x,
                off.y,
                off.z,
                yaw
            );
        }
    }

    // Drive DualSense USB HD Haptics & Adaptive Triggers synced to live scene state.
    let (cur_speed, cur_pack_idx, cur_stage_idx) = SESSION
        .lock()
        .map(|s| (s.speed, s.pack_idx, s.stage_idx))
        .unwrap_or((1.0, 0, 0));
    let stage_total = packs()
        .lock()
        .ok()
        .and_then(|g| g.get(cur_pack_idx).map(|p| p.stages.len().max(1)))
        .unwrap_or(1);
    let intensity = ((cur_stage_idx + 1) as f32 / stage_total as f32).clamp(0.25, 1.0);
    let blending = skeleton::is_blending();
    let orbit_zoom_active = camera::enabled()
        && camera::mode() == camera::CamMode::Orbit
        && pad.connected()
        && !binds.any_action_mod_held(&pad)
        && {
            let (lt, rt) = pad.triggers();
            lt > 0.05 || rt > 0.05
        };
    if !blending {
        let pelvis_dist = skeleton::actor_pelvis_distance();
        let mut fired_impact = false;
        if let Some(dist) = pelvis_dist {
            if let Ok(mut imp) = PELVIS_IMPACT.lock() {
                if let Some(strength) = imp.step(dist, dt, now) {
                    fired_impact = true;
                    LAST_THRUST_RUMBLE_MS.store(now, Ordering::Release);
                    haptics::trigger_impact_pulse(strength);
                    let rumble = trigger_pad_rumble_fallback(125, 110.0 + 135.0 * strength);
                    if !LOGGED_FIRST_THRUST_RUMBLE.swap(true, Ordering::AcqRel) {
                        tracing::info!(
                            "intimacy[rumble]: first thrust rumble fired (source=pelvis, dist={dist:.3}m, strength={strength:.2}, rumble={rumble})"
                        );
                    }
                }
            }
        }
        // Rhythmic fallback for poses where pelvises move together or stay close (e.g. oral/grinding):
        // ensures a steady speed-synced beat pulse if no discrete pelvis bottom-out fired recently.
        if !fired_impact {
            let cadence_ms = ((820.0 / cur_speed.clamp(0.4, 2.5)) as u64).clamp(280, 1400);
            let last_ms = LAST_THRUST_RUMBLE_MS.load(Ordering::Acquire);
            if last_ms == 0 || now.saturating_sub(last_ms) >= cadence_ms {
                LAST_THRUST_RUMBLE_MS.store(now, Ordering::Release);
                let beat_strength = (0.45 + 0.40 * intensity).clamp(0.45, 0.90);
                haptics::trigger_impact_pulse(beat_strength);
                let rumble = trigger_pad_rumble_fallback(105, 95.0 + 115.0 * intensity);
                if !LOGGED_FIRST_THRUST_RUMBLE.swap(true, Ordering::AcqRel) {
                    tracing::info!(
                        "intimacy[rumble]: first thrust rumble fired (source=rhythm, dist={pelvis_dist:?}, intensity={intensity:.2}, rumble={rumble})"
                    );
                }
            }
        }
    }
    haptics::set_state(true, false, cur_speed, intensity, blending);
    let trig_state = dualsense::classify_trigger_state(
        true,
        false,
        DS_TRIGGERS_ON.load(Ordering::Acquire),
        orbit_zoom_active,
        blending,
        cur_speed,
        intensity,
    );
    dualsense::update_triggers(rva::base(), trig_state);
}

extern "C" fn hook_propagate_frame_with_tick(frame: usize) {
    tick_frame();
    camera::hook_propagate_frame(frame);
}

fn env_on(name: &str) -> Option<bool> {
    std::env::var(name).ok().map(|v| {
        let s = v.trim();
        s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes")
    })
}

fn register_switches() {
    use bbc_mods::switches::{Choice, Switch, register, register_choice};

    register(Switch {
        group: "亲密",
        key: "intimacy.enabled",
        label: "亲密框架",
        help: "启用双人动画框架（Mandy 修完水槽后按 F7 触发，靠近 Mandy/NPC 按 F8 重播，[ ] 切换阶段，F6 切换镜头，F10 退出）。",
        get: || ENABLED.load(Ordering::Relaxed),
        set: |on| {
            ENABLED.store(on, Ordering::Relaxed);
            if !on {
                stop_scene("switch off");
                bootycall::request_abort();
                escort::request_abort("switch off");
                strip_club::request_abort("switch off");
            }
        },
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.escort_dance",
        label: "钢管舞与街头电臀舞（Lucia）",
        help: "允许 Lucia/Mandy/Vicki 在真实的脱衣舞钢管上跳舞（[Y/E]），并可在任意地点站立状态跳电臀舞（T / LB+方向键下）。",
        get: escort::enabled,
        set: escort::set_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.escort_solicit",
        label: "街头陪侍招揽",
        help: "当 Lucia 在马路边户外跳电臀舞时，路过的男性 NPC 司机可能会停车，谈好价格后驱车前往僻静地点，在车内发生关系，并支付真实钱包现金。",
        get: escort::solicit_enabled,
        set: escort::set_solicit_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.strip_club_job",
        label: "脱衣舞俱乐部工作（The Jack of Hearts）",
        help: "允许 Lucia/Mandy/Vicki 在 The Jack of Hearts 打卡上班，在舞台上跳钢管舞赚取现场观众打赏，邀请客人进行原版 VIP 膝上舞，并提供 VISF VIP 特别服务以赚取真实钱包现金。",
        get: strip_club::enabled,
        set: strip_club::set_enabled,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.lucia_fappages_mode",
        label: "Lucia Fappages Mode",
        help: "Choose whether Lucia's Fappages app lists her as an escort/dancer taking paying apartment incall clients (earn cash + 3D tips) or hires male escorts (pay cash).",
        values: || vec![
            "Take Paying Clients (Earn Cash)".to_owned(),
            "Hire Male Escorts (Pay Cash)".to_owned(),
        ],
        get: fappages::lucia_fappages_mode_choice,
        set: fappages::set_lucia_fappages_mode_choice,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.mandy_sink",
        label: "Mandy 修水槽任务挂钩",
        help: "修好 Mandy 的水槽后（COM_KBOS_NEIGHB）选择留下来陪她，而不是让 Jason 拒绝她。",
        get: mandy_sink::trigger_enabled,
        set: mandy_sink::set_trigger_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.mandy_bootycall",
        label: "Mandy 手机联系人（约炮）",
        help: "修水管任务后（COM_KBOS_NEIGHB）把 Mandy 添加到 Jason 原版的通讯录与 WhatUp! 应用中，让你在自由漫游时随时给她发消息。",
        get: phone::enabled,
        set: phone::set_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.safehouse_interactions",
        label: "公寓家具互动提示",
        help: "在公寓与安全屋的床、沙发、椅子、桌子、台面和墙上显示情境亲密提示（关闭后只保留共度时光、车内/户外以及原版的床/沙发/电视提示）。",
        get: bootycall::safehouse_interactions_enabled,
        set: bootycall::set_safehouse_interactions_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.auto_undress",
        label: "自动脱去角色服装",
        help: "自动按每个阶段定义的衣物层脱衣，补上 Mandy 的裸体身体部件，并在退出时恢复原始服装。",
        get: || AUTO_UNDRESS.load(Ordering::Relaxed),
        set: |on| AUTO_UNDRESS.store(on, Ordering::Relaxed),
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.erect_pose",
        label: "男性生殖器骨骼摆位",
        help: "在场景进行中把 Jason 内置的 MH_C_PenisBase..Tip 骨骼竖立摆位（小键盘 1/3 可实时调整角度）。",
        get: skeleton::erect_enabled,
        set: skeleton::set_erect_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.breast_physics",
        label: "胸部晃动物理",
        help: "对女性 SEC_L/R_Full_Breast 与 SEC_L/R_Mid_Breast 骨骼应用实时 3D 弹簧-阻尼物理。",
        get: skeleton::breast_physics_enabled,
        set: skeleton::set_breast_physics_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.butt_physics",
        label: "臀部晃动物理",
        help: "对女性 MH_L_Butt、MH_R_Butt 与 BM_pelvisRear 骨骼应用实时 3D 弹簧-阻尼物理。",
        get: skeleton::butt_physics_enabled,
        set: skeleton::set_butt_physics_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.auto_size_align",
        label: "自动尺寸与穿插对齐",
        help: "实时结合 VICBBE/OBody 的躯干/肢体间隙处理、阴道/口腔对准，以及防穿透深度保护。",
        get: skeleton::auto_size_align_enabled,
        set: skeleton::set_auto_size_align_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.scene_camera",
        label: "场景环绕与视角镜头",
        help: "允许在场景中用 F6 / L1+R1 / LB+RB 循环切换自由环绕、Jason 视角、Mandy 视角和特写镜头角度。",
        get: camera::enabled,
        set: camera::set_enabled,
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.scene_toasts",
        label: "场景状态通知",
        help: "开始场景或切换阶段、镜头/视角、速度、服装时显示屏幕弹窗（关闭可获得干净的 HUD）。",
        get: || SCENE_TOASTS.load(Ordering::Relaxed),
        set: |on| SCENE_TOASTS.store(on, Ordering::Relaxed),
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.flirt",
        label: "俱乐部与街头调情（Jason）",
        help: "在罪恶城的俱乐部与街头对女性显示原版调情提示 —— 可选温柔或大胆的开场白，并带有真实的被拒概率；如果她对你感兴趣就带她回家！",
        get: || flirt::is_enabled(),
        set: |on| flirt::set_enabled(on),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.flirt_difficulty",
        label: "调情被拒几率",
        help: "调整俱乐部与街头女性拒绝 Jason 调情的频率（Pester 交友应用的匹配对象绝不会拒绝）。",
        values: || flirt::FlirtDifficulty::labels().iter().map(|&s| s.to_owned()).collect(),
        get: || flirt::difficulty_idx(),
        set: |i| flirt::set_difficulty_idx(i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.rumble_level",
        label: "手柄震动",
        help: "推进冲击、场景开始、阶段切换与调情接受时的震动强度（关闭 / 低 / 中 / 高），覆盖 DualSense、Xbox 与蓝牙手柄。",
        values: || RUMBLE_NAMES.iter().map(|&s| s.to_owned()).collect(),
        get: || RUMBLE_CHOICE.load(Ordering::Acquire),
        set: |i| RUMBLE_CHOICE.store(i.min(RUMBLE_NAMES.len() - 1), Ordering::Release),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.dismiss_all_followers",
        label: "解散所有跟随者",
        help: "立即解散当前同伴，并把所有 NPC 跟随者从玩家队伍中移除。",
        values: || vec![
            "就绪（按右方向键以解散）".to_owned(),
            "正在解散所有跟随者…".to_owned(),
        ],
        get: || usize::from(bootycall::is_dismiss_all_pending()),
        set: |i| {
            if i == 1 {
                if is_scene_active() {
                    stop_scene("dismiss all followers");
                }
                bootycall::request_dismiss_all_followers();
            }
        },
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.ds_haptics",
        label: "DualSense HD 触觉反馈",
        help: "与场景节奏和阶段切换同步的 48 kHz DualSense USB 音圈触觉反馈强度。",
        values: || HAPTICS_NAMES.iter().map(|&s| s.to_owned()).collect(),
        get: || DS_HAPTICS_CHOICE.load(Ordering::Acquire),
        set: |i| {
            DS_HAPTICS_CHOICE.store(i.min(HAPTICS_NAMES.len() - 1), Ordering::Release);
            apply_haptics_setting();
        },
    });
    register(Switch {
        group: "亲密",
        key: "intimacy.ds_triggers",
        label: "DualSense 自适应扳机",
        help: "在亲密场景进行期间为 PlayStation DualSense 手柄驱动 L2/R2 自适应扳机反馈。",
        get: || DS_TRIGGERS_ON.load(Ordering::Acquire),
        set: |on| {
            DS_TRIGGERS_ON.store(on, Ordering::Release);
            if !on {
                dualsense::update_triggers(rva::base(), dualsense::IntimacyTriggerState::Off);
            }
        },
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pack",
        label: "动画包",
        help: "选择场景开始时播放哪个动画包（即插即用动画包放在 mods/intimacy/packs/ 下）。",
        values: || {
            let Ok(g) = packs().lock() else { return vec!["默认".into()] };
            if g.is_empty() {
                return vec!["缺失！请解压 mods/intimacy/packs/".into()];
            }
            g.iter().map(|p| format!("{}（{} 个阶段）", p.name, p.stages.len())).collect()
        },
        get: || SELECTED_PACK.load(Ordering::Relaxed),
        set: |i| {
            SELECTED_PACK.store(i, Ordering::Relaxed);
            SELECTED_STAGE.store(0, Ordering::Relaxed);
        },
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.device_view",
        label: "显示按键绑定",
        help: "只显示键鼠绑定或只显示手柄绑定。不会更改预设或 intimacy-keys.ini。",
        values: || vec!["键鼠".to_owned(), "手柄".to_owned()],
        get: device_view_get,
        set: device_view_set,
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_preset",
        label: "键鼠预设",
        help: "一次性切换所有 VISF 键鼠绑定（默认完整键盘、无小键盘的 TKL/60%、不含 F7/F10 的 VODKA 安全版，或 intimacy-keys.ini / BBC Mod Manager 中的自定义）。",
        values: || vec![
            keybinds::Preset::Default.label().to_owned(),
            keybinds::Preset::Tkl.label().to_owned(),
            keybinds::Preset::VodkaSafe.label().to_owned(),
            keybinds::Preset::VodkaTkl.label().to_owned(),
            keybinds::Preset::Custom.label().to_owned(),
        ],
        get: || keybinds::current().preset as usize,
        set: |i| keybinds::apply_preset(keybinds::Preset::from_choice_idx(i)),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.controller_swap",
        label: "手柄预设",
        help: "一次性切换所有 VISF 手柄绑定（标准 L1/LB 动作 / R1/RB 移动、交换 R1/RB 动作 / L1/LB 移动，或 BBC Mod Manager 中的自定义）。支持 Xbox 与 PlayStation DualSense。",
        values: || vec![
            "标准（L1/LB 动作 / R1/RB 移动）".to_owned(),
            "交换（R1/RB 动作 / L1/LB 移动）".to_owned(),
            "自定义（intimacy-keys.ini）".to_owned(),
        ],
        get: || match keybinds::current().detect_pad_preset() {
            "standard" => 0,
            "swapped" => 1,
            _ => 2,
        },
        set: |i| match i {
            0 => keybinds::set_controller_swap(false),
            1 => keybinds::set_controller_swap(true),
            _ => {}
        },
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_spend_time",
        label: "手柄：共度时光（伙伴）",
        help: "可选的定制手柄组合键，用于在安全屋与 Mandy / 陪侍『共度时光』。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpendTime),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpendTime),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpendTime, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_send_home",
        label: "手柄：送走伙伴",
        help: "可选的定制手柄组合键，用于在约会期间随时把 Mandy / 陪侍送回家。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SendHome),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SendHome),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SendHome, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_quick_start",
        label: "手柄：快速开始",
        help: "用于在 Mandy 或陪侍附近快速开始或重播场景的手柄组合键（保存在 intimacy-keys.ini）。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::QuickStart),
        get: || keybinds::pad_choice_get(keybinds::PadAction::QuickStart),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::QuickStart, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_end_scene",
        label: "手柄：结束场景",
        help: "用于结束当前场景并恢复服装与镜头的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::EndScene),
        get: || keybinds::pad_choice_get(keybinds::PadAction::EndScene),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::EndScene, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_open_modal",
        label: "手柄：选择对话框",
        help: "可选的定制手柄组合键，用于打开原版选择对话框。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::OpenModal),
        get: || keybinds::pad_choice_get(keybinds::PadAction::OpenModal),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::OpenModal, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_next_stage",
        label: "手柄：下一阶段",
        help: "用于前进到下一动画阶段的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::NextStage),
        get: || keybinds::pad_choice_get(keybinds::PadAction::NextStage),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::NextStage, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_prev_stage",
        label: "手柄：上一阶段",
        help: "用于回到上一动画阶段的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::PrevStage),
        get: || keybinds::pad_choice_get(keybinds::PadAction::PrevStage),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::PrevStage, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_speed_up",
        label: "手柄：加速",
        help: "用于提高场景播放速度的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpeedUp),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpeedUp),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpeedUp, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_speed_down",
        label: "手柄：减速",
        help: "用于降低场景播放速度的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpeedDown),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpeedDown),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpeedDown, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_cycle_camera",
        label: "手柄：切换镜头",
        help: "用于循环切换环绕 / 视角 / 特写镜头角度的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::CycleCamera),
        get: || keybinds::pad_choice_get(keybinds::PadAction::CycleCamera),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::CycleCamera, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_cycle_outfit",
        label: "手柄：切换服装",
        help: "用于循环切换比基尼 / 上身脱衣 / 全裸 / 原始服装的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::CycleOutfit),
        get: || keybinds::pad_choice_get(keybinds::PadAction::CycleOutfit),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::CycleOutfit, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_next_pack",
        label: "手柄：下一个动画包",
        help: "用于在场景中途跳到下一个动画包的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::NextPack),
        get: || keybinds::pad_choice_get(keybinds::PadAction::NextPack),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::NextPack, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_prev_pack",
        label: "手柄：上一个动画包",
        help: "用于在场景中途跳到上一个动画包的手柄组合键。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::PrevPack),
        get: || keybinds::pad_choice_get(keybinds::PadAction::PrevPack),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::PrevPack, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.pad_move_mod",
        label: "手柄：移动场景（按住）",
        help: "按住该手柄按键并配合摇杆/方向键，可移动、升降并旋转整个场景。",
        values: || keybinds::pad_choice_values(keybinds::PadAction::MoveMod),
        get: || keybinds::pad_choice_get(keybinds::PadAction::MoveMod),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::MoveMod, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_spend_time",
        label: "键鼠：共度时光（伙伴）",
        help: "带原生键帽图标的键鼠绑定（例如游戏提示 F、E、Ctrl+E、Q+E），用于在安全屋与 Mandy / 陪侍『共度时光』。",
        values: || keybinds::choice_values(keybinds::Action::SpendTime),
        get: || keybinds::choice_get(keybinds::Action::SpendTime),
        set: |i| keybinds::choice_set(keybinds::Action::SpendTime, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_send_home",
        label: "键鼠：送走伙伴",
        help: "带原生键帽图标的键鼠绑定（例如游戏提示 Space、Ctrl+R、Shift+R、Q+R），用于把 Mandy / 陪侍送回家。",
        values: || keybinds::choice_values(keybinds::Action::SendHome),
        get: || keybinds::choice_get(keybinds::Action::SendHome),
        set: |i| keybinds::choice_set(keybinds::Action::SendHome, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_quick_start",
        label: "键鼠：快速开始",
        help: "用于在 Mandy 或陪侍附近快速开始或重播场景的键鼠按键、组合键或鼠标按键（保存在 intimacy-keys.ini）。",
        values: || keybinds::choice_values(keybinds::Action::QuickStart),
        get: || keybinds::choice_get(keybinds::Action::QuickStart),
        set: |i| keybinds::choice_set(keybinds::Action::QuickStart, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_end_scene",
        label: "键鼠：结束场景",
        help: "用于结束当前场景并恢复服装与镜头的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::EndScene),
        get: || keybinds::choice_get(keybinds::Action::EndScene),
        set: |i| keybinds::choice_set(keybinds::Action::EndScene, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_open_modal",
        label: "键鼠：选择对话框",
        help: "用于打开原版选择对话框的键鼠按键或组合键（保存在 intimacy-keys.ini）。",
        values: || keybinds::choice_values(keybinds::Action::OpenModal),
        get: || keybinds::choice_get(keybinds::Action::OpenModal),
        set: |i| keybinds::choice_set(keybinds::Action::OpenModal, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_next_stage",
        label: "键鼠：下一阶段",
        help: "用于前进到下一动画阶段的键鼠按键、组合键、鼠标按键或滚轮。",
        values: || keybinds::choice_values(keybinds::Action::NextStage),
        get: || keybinds::choice_get(keybinds::Action::NextStage),
        set: |i| keybinds::choice_set(keybinds::Action::NextStage, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_prev_stage",
        label: "键鼠：上一阶段",
        help: "用于回到上一动画阶段的键鼠按键、组合键、鼠标按键或滚轮。",
        values: || keybinds::choice_values(keybinds::Action::PrevStage),
        get: || keybinds::choice_get(keybinds::Action::PrevStage),
        set: |i| keybinds::choice_set(keybinds::Action::PrevStage, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_speed_up",
        label: "键鼠：加速",
        help: "用于提高场景播放速度的键鼠按键、组合键或滚轮。",
        values: || keybinds::choice_values(keybinds::Action::SpeedUp),
        get: || keybinds::choice_get(keybinds::Action::SpeedUp),
        set: |i| keybinds::choice_set(keybinds::Action::SpeedUp, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_speed_down",
        label: "键鼠：减速",
        help: "用于降低场景播放速度的键鼠按键、组合键或滚轮。",
        values: || keybinds::choice_values(keybinds::Action::SpeedDown),
        get: || keybinds::choice_get(keybinds::Action::SpeedDown),
        set: |i| keybinds::choice_set(keybinds::Action::SpeedDown, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_cycle_camera",
        label: "键鼠：切换镜头",
        help: "用于循环切换环绕 / 视角 / 特写镜头角度的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::CycleCamera),
        get: || keybinds::choice_get(keybinds::Action::CycleCamera),
        set: |i| keybinds::choice_set(keybinds::Action::CycleCamera, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_cycle_outfit",
        label: "键鼠：切换服装",
        help: "用于循环切换比基尼 / 上身脱衣 / 全裸 / 原始服装的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::CycleOutfit),
        get: || keybinds::choice_get(keybinds::Action::CycleOutfit),
        set: |i| keybinds::choice_set(keybinds::Action::CycleOutfit, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_next_pack",
        label: "键鼠：下一个动画包",
        help: "用于在场景中途跳到下一个动画包的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::NextPack),
        get: || keybinds::choice_get(keybinds::Action::NextPack),
        set: |i| keybinds::choice_set(keybinds::Action::NextPack, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_prev_pack",
        label: "键鼠：上一个动画包",
        help: "用于在场景中途跳到上一个动画包的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::PrevPack),
        get: || keybinds::choice_get(keybinds::Action::PrevPack),
        set: |i| keybinds::choice_set(keybinds::Action::PrevPack, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_move_mod",
        label: "键鼠：移动场景（按住）",
        help: "可选的键鼠修饰键（Alt、Ctrl、Shift、RMB、Mouse4/5），与 WASD / E / Q + 鼠标拖动一同按住可移动、升降并旋转整个场景。",
        values: || keybinds::choice_values(keybinds::Action::MoveMod),
        get: || keybinds::choice_get(keybinds::Action::MoveMod),
        set: |i| keybinds::choice_set(keybinds::Action::MoveMod, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_nudge_reset",
        label: "键鼠：重置位置",
        help: "用于重置场景与角色对齐偏移的键鼠按键、组合键或鼠标按键。",
        values: || keybinds::choice_values(keybinds::Action::NudgeReset),
        get: || keybinds::choice_get(keybinds::Action::NudgeReset),
        set: |i| keybinds::choice_set(keybinds::Action::NudgeReset, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_erect_up",
        label: "键鼠：勃起角度调高",
        help: "用于在场景进行中把男性生殖器姿态向上调整角度的键鼠按键或组合键。",
        values: || keybinds::choice_values(keybinds::Action::ErectUp),
        get: || keybinds::choice_get(keybinds::Action::ErectUp),
        set: |i| keybinds::choice_set(keybinds::Action::ErectUp, i),
    });
    register_choice(Choice {
        group: "亲密",
        key: "intimacy.key_erect_down",
        label: "键鼠：勃起角度调低",
        help: "用于在场景进行中把男性生殖器姿态向下调整角度的键鼠按键或组合键。",
        values: || keybinds::choice_values(keybinds::Action::ErectDown),
        get: || keybinds::choice_get(keybinds::Action::ErectDown),
        set: |i| keybinds::choice_set(keybinds::Action::ErectDown, i),
    });
}

/// Installs the Intimacy Framework hooks before the title starts.
pub fn install(base: usize) {
    let _ = START_INSTANT.set(Instant::now());
    keybinds::init();
    if env_on("BBC_MOD_INTIMACY") == Some(false) {
        tracing::info!("intimacy: disabled by BBC_MOD_INTIMACY=0 (no hooks placed)");
        return;
    }
    if env_on("BBC_MOD_INTIMACY") == Some(true) {
        ENABLED.store(true, Ordering::Relaxed);
    }

    let hooks: &[(&str, usize, &[u8], usize, &AtomicUsize)] = &[
        (
            "crSkeleton::Update",
            RVA_CR_SKELETON_UPDATE,
            ENTRY_CR_SKELETON_UPDATE,
            skeleton::hook_skel_update as *const () as usize,
            &skeleton::ORIG_SKEL_UPDATE,
        ),
        (
            "crSkeleton::PoseAndUpdateFused",
            RVA_CR_SKELETON_POSE_UPDATE,
            ENTRY_CR_SKELETON_POSE_UPDATE,
            skeleton::hook_pose_update as *const () as usize,
            &skeleton::ORIG_POSE_UPDATE,
        ),
        (
            "crExpressions::ProcessAll (FaceEngine)",
            RVA_CR_EXPR_PROCESS_ALL,
            ENTRY_CR_EXPR_PROCESS_ALL,
            skeleton::hook_expr_process_all as *const () as usize,
            &skeleton::ORIG_EXPR_PROCESS_ALL,
        ),
        (
            "smhGroomInstance::UpdateBBox",
            RVA_SMH_UPDATE_BBOX,
            ENTRY_SMH_UPDATE_BBOX,
            skeleton::hook_update_groom_bbox as *const () as usize,
            &skeleton::ORIG_SMH_UPDATE_BBOX,
        ),
        (
            "smhGroomInstance::BuildSimDispatch (scene strand-hair sim suppression)",
            RVA_SMH_BUILD_SIM_DISPATCH,
            ENTRY_SMH_BUILD_SIM_DISPATCH,
            skeleton::hook_smh_build_sim_dispatch as *const () as usize,
            &skeleton::ORIG_SMH_BUILD_SIM_DISPATCH,
        ),
        (
            "CAnimDirectorComponentSecMo::SyncNodeFlags (scene cloth/secmo suppression)",
            RVA_SECMO_SYNC_NODE_FLAGS,
            ENTRY_SECMO_SYNC_NODE_FLAGS,
            skeleton::hook_secmo_sync_node_flags as *const () as usize,
            &skeleton::ORIG_SECMO_SYNC_NODE_FLAGS,
        ),
        (
            "CAnimDirectorComponentSecMo::InitNodeFlags (scene cloth/secmo init suppression)",
            RVA_SECMO_INIT_NODE_FLAGS,
            ENTRY_SECMO_INIT_NODE_FLAGS,
            skeleton::hook_secmo_init_node_flags as *const () as usize,
            &skeleton::ORIG_SECMO_INIT_NODE_FLAGS,
        ),
        (
            "camManager::PropagateFrame",
            RVA_PROPAGATE_FRAME,
            ENTRY_PROPAGATE_FRAME,
            hook_propagate_frame_with_tick as *const () as usize,
            &camera::ORIG_PROPAGATE,
        ),
        (
            "aud_speech_line_play_q",
            RVA_AUD_SPEECH_PLAY,
            ENTRY_AUD_SPEECH_PLAY,
            mandy_sink::hook_speech_line_play as *const () as usize,
            &mandy_sink::ORIG_SPEECH_PLAY,
        ),
        (
            "scrThread::UpdateAll (Pipework mission pause)",
            RVA_SCR_UPDATE_ALL,
            ENTRY_SCR_UPDATE_ALL,
            mandy_sink::hook_scr_update_all as *const () as usize,
            &mandy_sink::ORIG_SCR_UPDATE_ALL,
        ),
        (
            "CControl::Update (scene gameplay control lock)",
            rva::RVA_CONTROL_UPDATE,
            rva::ENTRY_CONTROL_UPDATE,
            mandy_sink::hook_control_update as *const () as usize,
            &mandy_sink::ORIG_CONTROL_UPDATE,
        ),
        (
            "scrFiberScheduler::DrainPending (Pipework async fibers)",
            RVA_SCR_FIBER_DRAIN,
            ENTRY_SCR_FIBER_DRAIN,
            mandy_sink::hook_scr_fiber_drain as *const () as usize,
            &mandy_sink::ORIG_SCR_FIBER_DRAIN,
        ),
        (
            "CConversationDirector::Update (Pipework dialogue pause)",
            RVA_CONV_DIR_UPDATE,
            ENTRY_CONV_DIR_UPDATE,
            mandy_sink::hook_conv_dir_update as *const () as usize,
            &mandy_sink::ORIG_CONV_DIR_UPDATE,
        ),
        (
            "audNorthAudioEngine::UnPause (Phase B speech-only audio pause)",
            RVA_AUDIO_UNPAUSE,
            ENTRY_AUDIO_UNPAUSE,
            mandy_sink::hook_audio_unpause as *const () as usize,
            &mandy_sink::ORIG_AUDIO_UNPAUSE,
        ),
        (
            "ComputeSpeechTimerId (isolate gameplay speech onto Timer[6])",
            RVA_COMPUTE_SPEECH_TIMER_ID,
            ENTRY_COMPUTE_SPEECH_TIMER_ID,
            mandy_sink::hook_compute_speech_timer_id as *const () as usize,
            &mandy_sink::ORIG_COMPUTE_SPEECH_TIMER_ID,
        ),
        (
            "StopLiveSpeech (intimacy vocalization stop-reason observer)",
            RVA_STOP_LIVE_SPEECH,
            ENTRY_STOP_LIVE_SPEECH,
            audio::hook_stop_live_speech as *const () as usize,
            &audio::ORIG_STOP_LIVE_SPEECH,
        ),
        (
            "CAnimSceneManager::Update (Pipework AnimScene pause)",
            RVA_ANIM_SCENE_MGR_UPDATE,
            ENTRY_ANIM_SCENE_MGR_UPDATE,
            mandy_sink::hook_anim_scene_mgr_update as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_MGR_UPDATE,
        ),
        (
            "CAnimSceneManager::UpdateStage (Pipework AnimScene transform pause)",
            RVA_ANIM_SCENE_UPDATE_STAGE,
            ENTRY_ANIM_SCENE_UPDATE_STAGE,
            mandy_sink::hook_anim_scene_update_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_UPDATE_STAGE,
        ),
        (
            "CAnimSceneManager::UpdateEventsStage (Pipework AnimScene events 0..8)",
            RVA_ANIM_SCENE_EVENTS_STAGE,
            ENTRY_ANIM_SCENE_EVENTS_STAGE,
            mandy_sink::hook_anim_scene_events_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_EVENTS_STAGE,
        ),
        (
            "CAnimSceneEntity::UpdateAllStages (Pipework AnimSceneEntity list)",
            RVA_ANIM_SCENE_ENTITY_STAGE,
            ENTRY_ANIM_SCENE_ENTITY_STAGE,
            mandy_sink::hook_anim_scene_entity_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_ENTITY_STAGE,
        ),
        (
            "aiTaskTree::UpdateTask (per-actor CTask freeze)",
            RVA_AI_TASK_UPDATE,
            ENTRY_AI_TASK_UPDATE,
            mandy_sink::hook_ai_task_update as *const () as usize,
            &mandy_sink::ORIG_AI_TASK_UPDATE,
        ),
        (
            "fwAnimDirector::UpdateMotionTree (per-actor clip freeze)",
            RVA_ANIM_DIR_UPDATE_MOTION,
            ENTRY_ANIM_DIR_UPDATE_MOTION,
            mandy_sink::hook_anim_dir_update_motion as *const () as usize,
            &mandy_sink::ORIG_ANIM_DIR_UPDATE_MOTION,
        ),
        (
            "Native::GET_GAME_TIMER (script pause-delta compensation)",
            RVA_NATIVE_GET_GAME_TIMER,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_game_timer as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER,
        ),
        (
            "Native::GET_UNSCALED_TIMER (script pause-delta compensation)",
            RVA_NATIVE_GET_UNSCALED_TIMER,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_unscaled_timer as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_UNSCALED_TIMER,
        ),
        (
            "Native::GET_FRAME_COUNT (script pause-delta compensation)",
            RVA_NATIVE_GET_FRAME_COUNT,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_frame_count as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_FRAME_COUNT,
        ),
        (
            "Native::GET_GAME_TIMER_SECS (script pause-delta compensation)",
            RVA_NATIVE_GET_GAME_TIMER_SECS,
            ENTRY_NATIVE_GET_GAME_TIMER_SECS,
            mandy_sink::hook_native_get_game_timer_secs as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER_SECS,
        ),
        (
            "CPed::SetMatrix (locked actor snap-back guard)",
            RVA_PED_SET_MATRIX,
            ENTRY_PED_SET_MATRIX,
            undress::hook_ped_set_matrix as *const () as usize,
            &undress::ORIG_PED_SET_MATRIX,
        ),
        (
            "CEntity::SetPosition (locked actor snap-back guard)",
            RVA_ENTITY_SET_POSITION,
            ENTRY_ENTITY_SET_POSITION,
            undress::hook_entity_set_position as *const () as usize,
            &undress::ORIG_ENTITY_SET_POSITION,
        ),
        (
            "CanPedBeDeleted (active scene partner despawn guard)",
            RVA_CAN_PED_BE_DELETED,
            ENTRY_CAN_PED_BE_DELETED,
            undress::hook_can_ped_be_deleted as *const () as usize,
            &undress::ORIG_CAN_PED_BE_DELETED,
        ),
        (
            "CEntity::QueueDestroy (active scene partner destroy guard)",
            RVA_QUEUE_DESTROY_ENTITY,
            ENTRY_QUEUE_DESTROY_ENTITY,
            undress::hook_queue_destroy_entity as *const () as usize,
            &undress::ORIG_QUEUE_DESTROY_ENTITY,
        ),
        (
            "CPed::Destroy (direct ped destroy guard)",
            RVA_DESTROY_PED,
            ENTRY_DESTROY_PED,
            undress::hook_destroy_ped as *const () as usize,
            &undress::ORIG_DESTROY_PED,
        ),
        (
            "CVehicle::Destroy (direct vehicle destroy guard)",
            RVA_DESTROY_VEHICLE,
            ENTRY_DESTROY_VEHICLE,
            undress::hook_destroy_vehicle as *const () as usize,
            &undress::ORIG_DESTROY_VEHICLE,
        ),
        (
            "ReqApply (own atomic outfit allow-list)",
            rva::RVA_REQ_APPLY,
            rva::ENTRY_REQ_APPLY,
            undress::hook_req_apply as *const () as usize,
            &undress::ORIG_REQ_APPLY,
        ),
        (
            "APPLY_OUTFIT (stripped scene actor anti-redress guard)",
            rva::RVA_APPLY_OUTFIT,
            rva::ENTRY_APPLY_OUTFIT,
            undress::hook_apply_outfit as *const () as usize,
            &undress::ORIG_APPLY_OUTFIT,
        ),
        (
            "RVA_UNLOCK (standalone script pump)",
            RVA_UNLOCK,
            ENTRY_UNLOCK,
            undress::hook_unlock as *const () as usize,
            &undress::ORIG_UNLOCK,
        ),
        (
            "UIEventBus::Dispatch (native modal choice)",
            RVA_UI_EVENT_BUS_DISPATCH,
            ENTRY_UI_EVENT_BUS_DISPATCH,
            native_ui::hook_ui_event_dispatch as *const () as usize,
            &native_ui::ORIG_UI_EVENT_DISPATCH,
        ),
        (
            "UIItemCreator::OnFullRefresh (native Contacts & WhatUp! Mandy injection)",
            RVA_UI_ITEM_CREATOR_FULL_REFRESH,
            ENTRY_UI_ITEM_CREATOR_FULL_REFRESH,
            phone::hook_ui_item_creator_full_refresh as *const () as usize,
            &phone::ORIG_UI_ITEM_CREATOR_FULL_REFRESH,
        ),
        (
            "UIItemCreator::OnCollectionChanged (Mandy chatroom protection)",
            RVA_UI_ITEM_CREATOR_COLL_CHANGED,
            ENTRY_UI_ITEM_CREATOR_COLL_CHANGED,
            phone::hook_ui_item_creator_coll_changed as *const () as usize,
            &phone::ORIG_UI_ITEM_CREATOR_COLL_CHANGED,
        ),
        (
            "UIObjTemplate::OnFullRefresh (Mandy phone binding probe)",
            RVA_UI_OBJ_TEMPLATE_FULL_REFRESH,
            ENTRY_UI_OBJ_TEMPLATE_FULL_REFRESH,
            phone::hook_ui_obj_template_full_refresh as *const () as usize,
            &phone::ORIG_UI_OBJ_TEMPLATE_FULL_REFRESH,
        ),
        (
            "UIDataModelPath::Canonicalize (Mandy chatroom native binding router)",
            RVA_UI_DATAMODEL_PATH_CANONICALIZE,
            ENTRY_UI_DATAMODEL_PATH_CANONICALIZE,
            phone::hook_ui_datamodel_path_canonicalize as *const () as usize,
            &phone::ORIG_UI_DATAMODEL_PATH_CANONICALIZE,
        ),
        (
            "UIDataModel::PushPropertyToTarget (Fappages home screen app banner)",
            RVA_UI_DATAMODEL_PUSH_PROP,
            ENTRY_UI_DATAMODEL_PUSH_PROP,
            fappages::hook_ui_datamodel_push_prop as *const () as usize,
            &fappages::ORIG_UI_DATAMODEL_PUSH_PROP,
        ),
        (
            "IsJumpOrClimbBlocked (club shift stage climb unlock)",
            RVA_IS_JUMP_OR_CLIMB_BLOCKED,
            ENTRY_IS_JUMP_OR_CLIMB_BLOCKED,
            strip_club::hook_is_jump_or_climb_blocked as *const () as usize,
            &strip_club::ORIG_IS_JUMP_OR_CLIMB_BLOCKED,
        ),
        (
            "IsPosInRestrictedClimbZone (club shift stage ledge unlock)",
            RVA_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
            ENTRY_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
            strip_club::hook_is_pos_in_restricted_climb_zone as *const () as usize,
            &strip_club::ORIG_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
        ),
        (
            "ProcessPedBlockingVolumePushOut (club shift stage surface unlock)",
            RVA_PROCESS_PED_BLOCKING_PUSH_OUT,
            ENTRY_PROCESS_PED_BLOCKING_PUSH_OUT,
            strip_club::hook_process_ped_blocking_push_out as *const () as usize,
            &strip_club::ORIG_PROCESS_PED_BLOCKING_PUSH_OUT,
        ),
    ];

    let total_hooks = hooks.len() + 2;
    BASE.store(base, Ordering::Release);
    if let Err(e) = verify_all_entries(base) {
        tracing::warn!(
            "intimacy: entry-byte check failed ({e}) — 0/{total_hooks} hooks placed (different game build?)"
        );
        return;
    }

    let mut placed = 0usize;
    for &(name, rva, entry, hook_fn, orig) in hooks {
        match bbc_mods::host::detour(base + rva, entry, hook_fn, orig) {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("intimacy: failed to hook {name} (+{rva:#x}): {e}"),
        }
    }
    let push_was_hooked = !rva::check_bytes(base + RVA_UI_SCRIPT_EVENT_PUSH, ENTRY_UI_SCRIPT_EVENT_PUSH);
    match bbc_mods::host::detour(
        base + RVA_UI_SCRIPT_EVENT_PUSH,
        ENTRY_UI_SCRIPT_EVENT_PUSH,
        phone::hook_ui_script_event_push as *const () as usize,
        &phone::ORIG_UI_SCRIPT_EVENT_PUSH,
    ) {
        Ok(()) => {
            placed += 1;
            if push_was_hooked {
                tracing::info!("intimacy: chained UIScriptEventMgr::PushEvent (+{RVA_UI_SCRIPT_EVENT_PUSH:#x}) cleanly ahead of existing detour");
            }
        }
        Err(e) => tracing::warn!("intimacy: failed to hook UIScriptEventMgr::PushEvent (+{RVA_UI_SCRIPT_EVENT_PUSH:#x}): {e}"),
    }
    match bbc_mods::host::detour_rip(
        base + RVA_EVERY_FRAME_STREAM,
        ENTRY_EVERY_FRAME_STREAM,
        RIP_REL_EVERY_FRAME_STREAM,
        undress::hook_every_frame_stream as *const () as usize,
        &undress::ORIG_EVERY_FRAME_STREAM,
    ) {
        Ok(()) => placed += 1,
        Err(e) => tracing::warn!(
            "intimacy: failed to hook EveryFrameStreamTick (+{RVA_EVERY_FRAME_STREAM:#x}): {e}"
        ),
    }

    native_ui::register_labels();
    phone::register_labels();
    fappages::register_labels();
    pester::register_labels();
    let pack_count = packs().lock().map(|g| g.len()).unwrap_or(0);
    mouse::start();
    let (pad_ok, ds_trig_ok) = dualsense::install_pad_hooks(base);
    register_switches();
    apply_haptics_setting();
    let _ = Duration::from_millis(0);
    let ini_display = bbc_mods::switches::resolved_ini_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<none>".into());
    tracing::info!(
        "intimacy: {placed}/{total_hooks} hooks placed + pad={pad_ok} ds_trig={ds_trig_ok} ({pack_count} animation pack(s) ready, enabled={}, phone={}, fappages={}, pester={}, ds_haptics={}, ds_triggers={}, ini={ini_display})",
        is_enabled(),
        phone::enabled(),
        fappages::is_enabled(),
        pester::is_enabled(),
        HAPTICS_NAMES[DS_HAPTICS_CHOICE.load(Ordering::Acquire)],
        DS_TRIGGERS_ON.load(Ordering::Acquire),
    );
}

#[cfg(test)]
mod anchor_filter_tests {
    use super::*;

    fn stub_pack(id: &str, anchor_type: &str) -> AnimPack {
        AnimPack {
            id: id.into(),
            name: id.into(),
            anchor_type: anchor_type.into(),
            first_person_pack: false,
            stages: Vec::new(),
        }
    }

    #[test]
    fn anchor_filter_selects_strictly_matching_packs() {
        let list = vec![
            stub_pack("mandy_bedroom_core", "bed"),
            stub_pack("crib_couch", "couch"),
            stub_pack("crib_chair", "chair"),
            stub_pack("crib_table", "table"),
            stub_pack("crib_bed_extra", "bed"),
            stub_pack("public_wall", "wall"),
            stub_pack("car_front", "car_front"),
            stub_pack("car_rear", "car_rear"),
        ];
        // Standing/free-roam (`None`) must return bed/general packs, never couch/chair/table/wall/car.
        assert_eq!(select_matching_pack_index(&list, 1, None, false, false), Some(0));
        assert_eq!(select_matching_pack_index(&list, 4, None, false, false), Some(4));
        // Context-specific furniture, wall & car filters strictly select matching anchor_type.
        assert_eq!(select_matching_pack_index(&list, 0, Some("couch"), false, false), Some(1));
        assert_eq!(select_matching_pack_index(&list, 0, Some("chair"), false, false), Some(2));
        assert_eq!(select_matching_pack_index(&list, 0, Some("table"), false, false), Some(3));
        assert_eq!(select_matching_pack_index(&list, 1, Some("bed"), false, false), Some(0));
        assert_eq!(select_matching_pack_index(&list, 0, Some("wall"), false, false), Some(5));
        assert_eq!(select_matching_pack_index(&list, 0, Some("car_front"), false, false), Some(6));
        assert_eq!(select_matching_pack_index(&list, 0, Some("car_rear"), false, false), Some(7));
        // Unknown anchor_type must return None (zero silent fallback).
        assert_eq!(select_matching_pack_index(&list, 0, Some("hot_tub"), false, false), None);

        // Role-decoupled pairing check: Jason -> (player, partner), Lucia -> (partner, player)
        let j_roles = resolve_scene_roles_for(0x1000, 0x2000, false);
        assert_eq!(j_roles, SceneRoles { actor0: 0x1000, actor1: 0x2000, player_is_actor1: false });
        let l_roles = resolve_scene_roles_for(0x1000, 0x2000, true);
        assert_eq!(l_roles, SceneRoles { actor0: 0x2000, actor1: 0x1000, player_is_actor1: true });

        // Lucia auto-prioritizes `lucia_*` packs unless the player manually switched packs.
        let mut with_lucia = list;
        with_lucia.push(stub_pack("lucia_pleasure_bed", "bed"));
        with_lucia.push(stub_pack("lucia_furniture_pleasure", "couch"));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, true, false), Some(8));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, Some("bed"), true, false), Some(8));
        assert_eq!(select_matching_pack_index(&with_lucia, 1, Some("couch"), true, false), Some(9));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, true, true), Some(0));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, false, false), Some(0));

        // Seamless cross-pack stage cycling across matching bed packs (Lucia -> Jason bedroom packs).
        let stub_with_stages = |id: &str, anchor: &str, count: usize| {
            let mut p = stub_pack(id, anchor);
            p.stages = (0..count)
                .map(|i| crate::pack::Stage {
                    id: format!("s{i}"),
                    label: format!("Stage {i}"),
                    strip: crate::pack::StripLevel::Full,
                    default_speed: 1.0,
                    penis_bend_deg: 0.0,
                    oral_mouth_open: 0.0,
                    oral_role: crate::pack::OralRole::None,
                    contact_mode: crate::pack::ContactMode::Vaginal,
                    depth_limit_m: 0.145,
                    clip: crate::pack::PanimClip { fps: 30.0, frame_count: 1, duration: 0.0, looping: true, actors: Vec::new() },
                })
                .collect();
            p
        };
        let multi = vec![
            stub_with_stages("mandy_bedroom_core", "bed", 11),
            stub_with_stages("lucia_pleasure_bed", "bed", 14),
            stub_with_stages("crib_couch", "couch", 10),
            stub_with_stages("lucia_femdom_riding", "bed", 12),
        ];
        // Within `lucia_pleasure_bed` (idx 1, bed pack 2/3)
        assert_eq!(step_stage_across_packs(&multi, 1, 0, None, 1), Some((1, 1, 2, 3)));
        // Past last stage of `lucia_pleasure_bed` -> seamlessly enters `lucia_femdom_riding` (idx 3, stage 0)
        assert_eq!(step_stage_across_packs(&multi, 1, 13, None, 1), Some((3, 0, 3, 3)));
        // Past last stage of `lucia_femdom_riding` -> seamlessly enters `mandy_bedroom_core` (idx 0, stage 0)
        assert_eq!(step_stage_across_packs(&multi, 3, 11, None, 1), Some((0, 0, 1, 3)));
        // Stepping backward from stage 0 of `mandy_bedroom_core` -> wraps to last stage of `lucia_femdom_riding`
        assert_eq!(step_stage_across_packs(&multi, 0, 0, None, -1), Some((3, 11, 3, 3)));
        // Single matching couch pack wraps within itself
        assert_eq!(step_stage_across_packs(&multi, 2, 9, Some("couch"), 1), Some((2, 0, 1, 1)));
    }
}

#[cfg(test)]
mod device_view_tests {
    use super::{device_view_get, device_view_set, DEVICE_VIEW};
    use std::sync::atomic::Ordering;

    #[test]
    fn device_view_clamps_to_keyboard_or_controller() {
        DEVICE_VIEW.store(0, Ordering::Relaxed);
        assert_eq!(device_view_get(), 0);
        device_view_set(1);
        assert_eq!(device_view_get(), 1);
        device_view_set(4);
        assert_eq!(device_view_get(), 1);
        device_view_set(0);
        assert_eq!(device_view_get(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::{is_kb_prompt_active, should_allow_native_crib_slot, should_suppress_iopad};
    use crate::gamepad::{BTN_LB, BTN_LT, BTN_X, BTN_Y, PadState};
    use crate::keybinds::PadBind;
    use crate::prompt::slots_share_physical_button;

    #[test]
    fn unfocused_window_keeps_iopad_live_while_foreground_kbm_suppresses_it() {
        assert!(!should_suppress_iopad(false, false, 1000, 995));
        assert!(!should_suppress_iopad(false, true, 1000, 1000));
        assert!(should_suppress_iopad(true, true, 1000, 1000));
        assert!(should_suppress_iopad(true, false, 1050, 1000));
        assert!(!should_suppress_iopad(true, false, 1080, 1000));
    }

    #[test]
    fn kb_prompt_active_never_fires_on_controller_release_frame() {
        // Controller pressed Y at t=1000, released at t=1016 (no KB key held).
        assert!(!is_kb_prompt_active(1000, true, false, 1000, false, 0));
        assert!(!is_kb_prompt_active(1016, false, true, 1016, false, 0));
        assert!(!is_kb_prompt_active(1050, false, false, 1016, false, 0));
        assert!(!is_kb_prompt_active(2000, false, false, 1016, false, 0));
        // Even if a KB key had been pressed earlier, pad release cooldown (<200ms) keeps kb_active=false.
        assert!(!is_kb_prompt_active(1100, false, false, 1016, true, 1100));
        // Pure keyboard player pressing F (with optional 1-frame release lag) activates cleanly.
        assert!(is_kb_prompt_active(5000, false, false, 0, true, 5000));
        assert!(is_kb_prompt_active(5016, false, false, 0, false, 5000));
        assert!(!is_kb_prompt_active(5200, false, false, 0, false, 5000));
        // Switching from controller to keyboard after >=200ms works immediately.
        assert!(is_kb_prompt_active(1300, false, false, 1016, true, 1300));
    }

    #[test]
    fn crib_slot_rules_preserve_singular_binds_and_prevent_combo_double_glitch() {
        use super::KeyLatch;
        use crate::keybinds::VK_CONTROL;
        let idle_keys = KeyLatch::from_test_state(&[], &[], 0);
        let no_kb_mods: &[i32] = &[];

        // Case 1: Spend = Y (singular), Dismiss = LT+X (combo)
        let spend_p = PadBind::single(BTN_Y);
        let dismiss_p = PadBind::combo(BTN_LT, BTN_X);
        assert!(!slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        let tap_y = PadState::from_masks(0, BTN_Y);
        let tap_x = PadState::from_masks(0, BTN_X);
        let combo_lt_x = PadState::from_masks(BTN_LT, BTN_LT | BTN_X);
        assert!(should_allow_native_crib_slot(false, false, spend_p, BTN_Y, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(!tap_x.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(combo_lt_x.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 2: Spend = LT+X (combo), Dismiss = Y (singular) -> bare Y dismisses cleanly!
        let spend_p = PadBind::combo(BTN_LT, BTN_X);
        let dismiss_p = PadBind::single(BTN_Y);
        assert!(!slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 3: Spend = LT+Y (combo), Dismiss = Y (singular) sharing Y!
        // Native FLAG_ALLOW_SHARED_CONTROL keeps BOTH prompts visible with full glyphs;
        // bare Y -> Dismiss ONLY; LT+Y -> Spend ONLY (no double glitch, including 1-frame release lag!).
        let spend_p = PadBind::combo(BTN_LT, BTN_Y);
        let dismiss_p = PadBind::single(BTN_Y);
        assert!(slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        let combo_lt_y = PadState::from_masks(BTN_LT, BTN_LT | BTN_Y);
        let release_lt_lag = PadState::from_masks(BTN_LT | BTN_Y, BTN_Y);
        assert!(!tap_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(combo_lt_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(!should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &combo_lt_y, no_kb_mods, &idle_keys));
        assert!(!combo_lt_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(!should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &release_lt_lag, no_kb_mods, &idle_keys));
        assert!(!release_lt_lag.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 4: Shared modifier Spend = LB+Y, Dismiss = LB+X -> BOTH keep full native 2-control
        // glyphs via FLAG_ALLOW_SHARED_CONTROL (flag 13); bare Y/X blocked by eval_slot_down(2,...)
        // and bind_pressed_ex; combos & default KB still fire cleanly!
        let spend_p = PadBind::combo(BTN_LB, BTN_Y);
        let dismiss_p = PadBind::combo(BTN_LB, BTN_X);
        assert!(slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        assert!(should_allow_native_crib_slot(false, false, spend_p, BTN_Y, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_x, no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(true, false, dismiss_p, BTN_X, true, mods, &PadState::from_masks(0, 0), no_kb_mods, &idle_keys));
        assert!(PadState::from_masks(BTN_LB, BTN_LB | BTN_Y).bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(PadState::from_masks(BTN_LB, BTN_LB | BTN_X).bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 5: KB default slot (`F`) must NOT fire when another KB crib combo holds `Ctrl` (e.g. `Ctrl+F`)!
        let ctrl_f = KeyLatch::from_test_state(&[VK_CONTROL], &[VK_CONTROL, b'F' as i32], 0);
        let kb_mods = [VK_CONTROL];
        assert!(!should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), &kb_mods, &ctrl_f));
        let bare_f = KeyLatch::from_test_state(&[], &[b'F' as i32], 0);
        assert!(should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), &kb_mods, &bare_f));
    }

    #[test]
    fn kbm_chords_combos_mouse_and_wheel_coexist_without_double_trigger() {
        use super::KeyLatch;
        use crate::keybinds::{KeyChord, VK_CONTROL, VK_MENU, VK_WHEEL_UP, VK_XBUTTON1};

        let alt_e = KeyChord::combo(VK_MENU, b'E' as i32);
        let bare_e = KeyChord::single(b'E' as i32);
        let mouse4 = KeyChord::single(VK_XBUTTON1);
        let ctrl_wheel = KeyChord::combo(VK_CONTROL, VK_WHEEL_UP);
        let bare_wheel = KeyChord::single(VK_WHEEL_UP);
        let mods = [VK_MENU, VK_CONTROL];

        // Bare E fires when no modifier held, does NOT fire Alt+E.
        let k_e = KeyLatch::from_test_state(&[], &[b'E' as i32], 0);
        assert!(k_e.chord_pressed_ex(bare_e, &mods));
        assert!(!k_e.chord_pressed_ex(alt_e, &mods));

        // Alt+E fires Alt+E and suppresses bare E!
        let k_alt_e = KeyLatch::from_test_state(&[VK_MENU], &[VK_MENU, b'E' as i32], 0);
        assert!(k_alt_e.chord_pressed_ex(alt_e, &mods));
        assert!(!k_alt_e.chord_pressed_ex(bare_e, &mods));
        // Holding Alt+E next frame does not re-fire.
        let k_held = KeyLatch::from_test_state(&[VK_MENU, b'E' as i32], &[VK_MENU, b'E' as i32], 0);
        assert!(!k_held.chord_pressed_ex(alt_e, &mods));

        // Mouse4 single click fires cleanly.
        let k_m4 = KeyLatch::from_test_state(&[], &[VK_XBUTTON1], 0);
        assert!(k_m4.chord_pressed_ex(mouse4, &mods));

        // Ctrl+WheelUp fires Ctrl+WheelUp and suppresses bare WheelUp; bare WheelUp fires without Ctrl.
        let k_cw = KeyLatch::from_test_state(&[VK_CONTROL], &[VK_CONTROL], 120);
        assert!(k_cw.chord_pressed_ex(ctrl_wheel, &mods));
        assert!(!k_cw.chord_pressed_ex(bare_wheel, &mods));
        let k_w = KeyLatch::from_test_state(&[], &[], 120);
        assert!(k_w.chord_pressed_ex(bare_wheel, &mods));
        assert!(!k_w.chord_pressed_ex(ctrl_wheel, &mods));
    }

    #[test]
    fn user_exit_waits_for_post_press_delay_before_stopping() {
        use super::{PendingExitStep, USER_EXIT_DELAY_MS, step_pending_user_exit};

        assert_eq!(step_pending_user_exit(1000, 0, false), PendingExitStep::Idle);
        let armed = step_pending_user_exit(1000, 0, true);
        assert_eq!(
            armed,
            PendingExitStep::Armed {
                exit_at_ms: 1000 + USER_EXIT_DELAY_MS,
            }
        );
        let exit_at = 1000 + USER_EXIT_DELAY_MS;
        // Mid-countdown frames wait and ignore duplicate presses without extending the timer.
        assert_eq!(
            step_pending_user_exit(1000 + USER_EXIT_DELAY_MS / 3, exit_at, false),
            PendingExitStep::Waiting
        );
        assert_eq!(
            step_pending_user_exit(1000 + (USER_EXIT_DELAY_MS * 2) / 3, exit_at, true),
            PendingExitStep::Waiting
        );
        assert_eq!(
            step_pending_user_exit(exit_at - 1, exit_at, false),
            PendingExitStep::Waiting
        );
        // Once the delay elapses, exit fires cleanly.
        assert_eq!(step_pending_user_exit(exit_at, exit_at, false), PendingExitStep::Fire);
        assert_eq!(
            step_pending_user_exit(exit_at + 40, exit_at, false),
            PendingExitStep::Fire
        );
    }

    #[test]
    fn standard_rumble_scales_for_all_controllers_and_respects_toggle() {
        use super::compute_rumble_intensity;

        // Off (0) stays silent.
        assert_eq!(compute_rumble_intensity(0, 240.0), 0);
        // Low (1) < Medium (2) < High (3) with clear spacing and safe 0..=255 clamp.
        let low = compute_rumble_intensity(1, 220.0);
        let med = compute_rumble_intensity(2, 220.0);
        let high = compute_rumble_intensity(3, 220.0);
        assert!(low > 0 && low < 90, "expected gentle low rumble, got {low}");
        assert!(med > low + 40 && med < 170, "expected balanced medium rumble, got {med}");
        assert_eq!(high, 220);
        assert_eq!(compute_rumble_intensity(3, 300.0), 255);
    }
}
