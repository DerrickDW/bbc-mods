//! Scene camera controller hooking `camManager::PropagateFrame` (`0x00F5_1CB0`).
//!
//! Zero hook conflict with `first-person` (which hooks `camManager::Update` at `0x00C6_C630`
//! and its call site at `0x00C6_CB20`). When no scene is active or camera mode is `Game`,
//! this hook passes straight through untouched.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::math::{Vec3, joaat32, pack_world_pos, unpack_world_pos};
use crate::pack::{ContactMode, OralRole};
use crate::rva::{
    WORLD_PROBE_FLAGS_MAP_AND_PROPS, entity_bone_world_pos, is_ped_live, is_valid_ptr, probe_world_ray,
};

/// `camFrame` offsets (verified in `bbc-mods/mods/first-person/src/lib.rs`).
const F_RIGHT: usize = 0x00;
const F_FORWARD: usize = 0x10;
const F_UP: usize = 0x20;
const F_POS: usize = 0x30;
const F_FOV: usize = 0x50;
const F_NEAR: usize = 0x54;

const SKEL_HEAD: u32 = 0x34C5_3E77; // joaat("SKEL_Head")
const SKEL_SPINE3: u32 = 0x2B3F_A955; // joaat("SKEL_Spine3") — verified against joaat32!

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CamMode {
    Game = 0,
    Orbit = 1,
    Actor0Pov = 2,
    Actor1Pov = 3,
    CinematicSide = 4,
}

impl CamMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Orbit,
            2 => Self::Actor0Pov,
            3 => Self::Actor1Pov,
            4 => Self::CinematicSide,
            _ => Self::Game,
        }
    }

    pub fn next(self) -> Self {
        Self::from_u8(((self as u8) + 1) % 5)
    }

    pub fn label(self) -> String {
        match self {
            Self::Game => "Game Camera".to_string(),
            Self::Orbit => "Scene Free Orbit".to_string(),
            Self::Actor0Pov => {
                POV_LABELS
                    .lock()
                    .ok()
                    .filter(|l| !l.0.is_empty())
                    .map(|l| l.0.clone())
                    .unwrap_or_else(|| "Jason POV".to_string())
            }
            Self::Actor1Pov => {
                POV_LABELS
                    .lock()
                    .ok()
                    .filter(|l| !l.1.is_empty())
                    .map(|l| l.1.clone())
                    .unwrap_or_else(|| "Mandy POV".to_string())
            }
            Self::CinematicSide => "Cinematic Close-Up".to_string(),
        }
    }
}

static POV_LABELS: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// Sets the dynamic POV camera labels shown when cycling camera modes (e.g. `"Jason POV"` / `"Mandy POV"`
/// or `"Raul POV"` / `"Lucia POV"`).
pub fn set_pov_labels(actor0_pov: &str, actor1_pov: &str) {
    if let Ok(mut l) = POV_LABELS.lock() {
        l.0.clear();
        l.0.push_str(actor0_pov);
        l.1.clear();
        l.1.push_str(actor1_pov);
    }
}

pub static ORIG_PROPAGATE: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(true);
static MODE: AtomicU8 = AtomicU8::new(CamMode::Orbit as u8);
/// True ONLY while playing a pack flagged `"first_person_pack": true` (e.g. `sfm_pov_pack`).
/// All 14 existing 3rd-person packs keep this `false` and run `origin/main`'s untouched camera.
static IN_FIRST_PERSON_PACK: AtomicBool = AtomicBool::new(false);
/// Player's previous 3rd-person `CamMode` saved upon entering a first-person pack, restored
/// immediately upon swiping/switching back out into any normal 3rd-person pack or ending the scene.
static SAVED_NON_FP_MODE: AtomicU8 = AtomicU8::new(CamMode::Orbit as u8);
static POV_HIDE_UPPER_ACTIVE: AtomicBool = AtomicBool::new(false);
static STAGE_CONTACT_MODE: AtomicU8 = AtomicU8::new(ContactMode::Vaginal as u8);
static STAGE_ORAL_ROLE: AtomicU8 = AtomicU8::new(OralRole::None as u8);
static POV_SMOOTH_POS: Mutex<Option<(Vec3, Vec3)>> = Mutex::new(None);
static LAST_LOGGED_POV_ARCH: AtomicU8 = AtomicU8::new(255);

static ANCHOR_X: AtomicU32 = AtomicU32::new(0);
static ANCHOR_Y: AtomicU32 = AtomicU32::new(0);
static ANCHOR_Z: AtomicU32 = AtomicU32::new(0);
static ANCHOR_YAW: AtomicU32 = AtomicU32::new(0);
static ACTOR0_PED: AtomicUsize = AtomicUsize::new(0);
static ACTOR1_PED: AtomicUsize = AtomicUsize::new(0);

static ORBIT_YAW: AtomicU32 = AtomicU32::new(0x3F49_0FDB); // ~0.785 rad (45 deg)
static ORBIT_PITCH: AtomicU32 = AtomicU32::new(0x3E4C_CCCD); // ~0.20 rad
static ORBIT_DIST: AtomicU32 = AtomicU32::new(0x3F93_3333); // 1.15 m default
static CAM_COLLISION_DIST_BITS: AtomicU32 = AtomicU32::new(0x3F93_3333);
static INDOORS: AtomicBool = AtomicBool::new(false);

/// POV look-around. Until the player looks, the POV keeps aiming at the partner by itself.
/// Afterwards the view direction is the player's (the eye still follows the head).
static POV_FREE: AtomicBool = AtomicBool::new(false);
/// Free-look yaw relative to the scene yaw, so rotating the scene turns the view with it.
static POV_YAW: AtomicU32 = AtomicU32::new(0);
static POV_PITCH: AtomicU32 = AtomicU32::new(0);
static POV_FOV: AtomicU32 = AtomicU32::new(POV_FOV_DEFAULT.to_bits());
/// Automatic (partner-facing) direction of the last POV frame, where free look starts from.
static POV_BASE_YAW: AtomicU32 = AtomicU32::new(0);
static POV_BASE_PITCH: AtomicU32 = AtomicU32::new(0);
const POV_FOV_DEFAULT: f32 = 65.0;
const POV_PITCH_MAX: f32 = 1.45;
/// Furthest the view turns from facing the partner: beyond this it would look back through the head.
const POV_YAW_MAX: f32 = 2.0;

/// Close-up camera offsets from its preset angle.
static CINE_YAW: AtomicU32 = AtomicU32::new(0);
static CINE_PITCH: AtomicU32 = AtomicU32::new(0);
static CINE_ZOOM: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0

fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn store_f32(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

/// Unit view direction for `yaw` (clockwise from +Y, so increasing looks right) and `pitch` (up).
fn dir_from_angles(yaw: f32, pitch: f32) -> Vec3 {
    let cp = pitch.cos();
    Vec3::new(yaw.sin() * cp, yaw.cos() * cp, pitch.sin())
}

fn angles_from_dir(d: Vec3) -> (f32, f32) {
    (d.x.atan2(d.y), d.z.clamp(-1.0, 1.0).asin())
}

fn wrap_pi(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

/// Adds look input to a world `(yaw, pitch)`, keeping it within reach of the automatic direction.
fn step_look(yaw: f32, pitch: f32, base_yaw: f32, base_pitch: f32, dyaw: f32, dup: f32) -> (f32, f32) {
    let p = (pitch + dup).clamp(-POV_PITCH_MAX, POV_PITCH_MAX);
    let mut y = yaw + dyaw;
    // Facing almost straight up/down the automatic yaw means nothing, so there is nothing to limit against.
    if base_pitch.abs() < 1.1 {
        y = base_yaw + wrap_pi(y - base_yaw).clamp(-POV_YAW_MAX, POV_YAW_MAX);
    }
    (wrap_pi(y), p)
}

/// Looks around in a POV camera: `dyaw` right, `dup` up (radians), `dfov` zoom out (degrees).
pub fn adjust_pov(dyaw: f32, dup: f32, dfov: f32) {
    if dfov != 0.0 {
        store_f32(&POV_FOV, (load_f32(&POV_FOV) + dfov).clamp(30.0, 90.0));
    }
    if dyaw == 0.0 && dup == 0.0 {
        return;
    }
    let ayaw = load_f32(&ANCHOR_YAW);
    let (by, bp) = (load_f32(&POV_BASE_YAW), load_f32(&POV_BASE_PITCH));
    let (y, p) = if POV_FREE.load(Ordering::Acquire) {
        (load_f32(&POV_YAW) - ayaw, load_f32(&POV_PITCH))
    } else {
        (by, bp)
    };
    let (y, p) = step_look(y, p, by, bp, dyaw, dup);
    store_f32(&POV_YAW, y + ayaw);
    store_f32(&POV_PITCH, p);
    POV_FREE.store(true, Ordering::Release);
}

// Use the same adjusted ray for the collision query and for rendering.
fn closeup_pose(center: Vec3, anchor_z: f32, yaw: f32, indoors: bool) -> (Vec3, f32) {
    let scale = if indoors { 0.72 } else { 1.0 };
    let side = Vec3::new(1.35 * scale, 0.35 * scale, 0.30 * scale).rotate_z(yaw);
    let (sy, sp) = angles_from_dir(side.normalize());
    let pitch = (sp + load_f32(&CINE_PITCH)).clamp(-0.65, 1.35);
    let limit = if indoors { 1.55 } else { 4.5 };
    let dist = (side.len_sq().sqrt() * load_f32(&CINE_ZOOM)).clamp(0.45, limit);
    let mut pos = center.add(dir_from_angles(sy + load_f32(&CINE_YAW), pitch).scale(dist));
    pos.z = pos.z.clamp(anchor_z - 0.55, anchor_z + 1.25);
    (pos, pos.dist(center).max(0.42))
}

/// Moves the close-up camera around the couple (same directions as the free orbit camera).
pub fn adjust_closeup(dyaw: f32, dpitch: f32, dzoom: f32) {
    store_f32(&CINE_YAW, wrap_pi(load_f32(&CINE_YAW) + dyaw));
    store_f32(&CINE_PITCH, (load_f32(&CINE_PITCH) + dpitch).clamp(-0.85, 1.10));
    store_f32(&CINE_ZOOM, (load_f32(&CINE_ZOOM) + dzoom).clamp(0.45, 1.8));
}

/// Points the POV back at the partner (new position or camera); the zoom is kept.
pub fn recenter_pov() {
    POV_FREE.store(false, Ordering::Release);
}

static CAM_FWD_X: AtomicU32 = AtomicU32::new(0);
static CAM_FWD_Y: AtomicU32 = AtomicU32::new(0x3F80_0000); // (0, 1) default

/// Live world-space camera snapshot captured every frame from `camManager::PropagateFrame`
/// for exact 3D world -> clip projection in `ocum_d3d12.rs`.
#[derive(Clone, Copy, Debug)]
pub struct LiveCamera {
    pub pos: Vec3,
    pub right: Vec3,
    pub fwd: Vec3,
    pub up: Vec3,
    pub fov_deg: f32,
    pub near_clip: f32,
    pub valid: bool,
}

impl LiveCamera {
    const INVALID: Self = Self {
        pos: Vec3::ZERO,
        right: Vec3::new(1.0, 0.0, 0.0),
        fwd: Vec3::new(0.0, 1.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        fov_deg: 52.0,
        near_clip: 0.08,
        valid: false,
    };

    /// Builds a row-major D3D12 camera-relative -> clip matrix (`z in [0, 1]`) for
    /// `mul(float4(wp - cam.pos, 1.0), gViewProj)`. Subtracting `cam.pos` on the CPU eliminates
    /// large-world-coordinate `f32` precision loss across Vice City (`~(-2355, -5520)`).
    pub fn view_proj_cam_relative(&self, aspect: f32) -> [[f32; 4]; 4] {
        let fov_rad = self.fov_deg.clamp(15.0, 130.0).to_radians();
        let fy = 1.0 / (fov_rad * 0.5).tan();
        let fx = fy / aspect.max(0.25);
        let n = self.near_clip.clamp(0.01, 2.0);
        let f = 250.0f32;
        let a = f / (f - n);
        let b = -(f * n) / (f - n);

        let r = self.right;
        let u = self.up;
        let d = self.fwd;
        [
            [r.x * fx, u.x * fy, d.x * a, d.x],
            [r.y * fx, u.y * fy, d.y * a, d.y],
            [r.z * fx, u.z * fy, d.z * a, d.z],
            [0.0, 0.0, b, 0.0],
        ]
    }

    /// Projects a world-space point into D3D12 NDC `(ndc_x, ndc_y, depth_m)`.
    pub fn project_world_ndc(&self, wp: Vec3, aspect: f32) -> Option<(f32, f32, f32)> {
        let dp = wp.sub(self.pos);
        let z = dp.dot(self.fwd);
        if z <= self.near_clip {
            return None;
        }
        let m = self.view_proj_cam_relative(aspect);
        let cx = dp.x * m[0][0] + dp.y * m[1][0] + dp.z * m[2][0];
        let cy = dp.x * m[0][1] + dp.y * m[1][1] + dp.z * m[2][1];
        let cw = dp.x * m[0][3] + dp.y * m[1][3] + dp.z * m[2][3];
        if cw.abs() < 1e-6 {
            return None;
        }
        Some((cx / cw, cy / cw, z))
    }

    /// Builds a row-major D3D12 world -> clip matrix (`z in [0, 1]`) for `mul(float4(wp, 1.0), gViewProj)`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn view_proj_row_major(&self, aspect: f32) -> [[f32; 4]; 4] {
        let fov_rad = self.fov_deg.clamp(15.0, 130.0).to_radians();
        let fy = 1.0 / (fov_rad * 0.5).tan();
        let fx = fy / aspect.max(0.25);
        let n = self.near_clip.clamp(0.01, 2.0);
        let f = 250.0f32;
        let a = f / (f - n);
        let b = -(f * n) / (f - n);

        let r = self.right;
        let u = self.up;
        let d = self.fwd;
        let p = self.pos;
        [
            [r.x * fx, u.x * fy, d.x * a, d.x],
            [r.y * fx, u.y * fy, d.y * a, d.y],
            [r.z * fx, u.z * fy, d.z * a, d.z],
            [-p.dot(r) * fx, -p.dot(u) * fy, -p.dot(d) * a + b, -p.dot(d)],
        ]
    }
}

static LIVE_CAMERA: Mutex<LiveCamera> = Mutex::new(LiveCamera::INVALID);

pub fn live_camera() -> Option<LiveCamera> {
    let cam = LIVE_CAMERA.try_lock().ok().map(|g| *g)?;
    cam.valid.then_some(cam)
}

unsafe fn capture_live_camera(frame: usize) {
    if !is_valid_ptr(frame) {
        return;
    }
    let (Some(r), Some(f), Some(u), Some(p_raw), Some(fov), Some(near)) = (
        unsafe { crate::rva::rd::<[f32; 3]>(frame + F_RIGHT) },
        unsafe { crate::rva::rd::<[f32; 3]>(frame + F_FORWARD) },
        unsafe { crate::rva::rd::<[f32; 3]>(frame + F_UP) },
        unsafe { crate::rva::rd::<[u32; 4]>(frame + F_POS) },
        unsafe { crate::rva::rd::<f32>(frame + F_FOV) },
        unsafe { crate::rva::rd::<f32>(frame + F_NEAR) },
    ) else {
        return;
    };
    let right = Vec3::new(r[0], r[1], r[2]);
    let fwd = Vec3::new(f[0], f[1], f[2]);
    let up = Vec3::new(u[0], u[1], u[2]);
    let pos = unpack_world_pos(p_raw);
    if !pos.x.is_finite()
        || !pos.y.is_finite()
        || !pos.z.is_finite()
        || !fov.is_finite()
        || fov < 10.0
        || fov > 150.0
        || fwd.len_sq() < 0.25
        || right.len_sq() < 0.25
        || up.len_sq() < 0.25
    {
        return;
    }
    if let Ok(mut g) = LIVE_CAMERA.try_lock() {
        *g = LiveCamera {
            pos,
            right: right.normalize(),
            fwd: fwd.normalize(),
            up: up.normalize(),
            fov_deg: fov,
            near_clip: if near.is_finite() && near > 0.005 { near } else { 0.08 },
            valid: true,
        };
    }
}

/// Updates the live camera anchor when the player repositions/rotates the whole scene.
/// Compensates `ORBIT_YAW` by `-delta_yaw` so the Free Orbit camera stays steady in world space
/// while the player watches the couple rotate to line up with beds/furniture.
pub fn update_anchor(anchor: Vec3, anchor_yaw: f32) {
    let old_yaw = f32::from_bits(ANCHOR_YAW.swap(anchor_yaw.to_bits(), Ordering::Relaxed));
    let dyaw = anchor_yaw - old_yaw;
    if dyaw.is_finite() && dyaw.abs() > 1e-6 {
        let cur_orbit = f32::from_bits(ORBIT_YAW.load(Ordering::Relaxed));
        ORBIT_YAW.store((cur_orbit - dyaw).to_bits(), Ordering::Relaxed);
    }
    ANCHOR_X.store(anchor.x.to_bits(), Ordering::Relaxed);
    ANCHOR_Y.store(anchor.y.to_bits(), Ordering::Relaxed);
    ANCHOR_Z.store(anchor.z.to_bits(), Ordering::Relaxed);
}

/// Returns the current camera's horizontal `(right, forward)` unit vectors in world XY space
/// so scene positioning moves intuitively left/right/forward/back relative to the player's view.
pub fn horizontal_basis() -> (Vec3, Vec3) {
    let fx = f32::from_bits(CAM_FWD_X.load(Ordering::Relaxed));
    let fy = f32::from_bits(CAM_FWD_Y.load(Ordering::Relaxed));
    let len = (fx * fx + fy * fy).sqrt();
    let fwd = if len > 1e-4 && fx.is_finite() && fy.is_finite() {
        Vec3::new(fx / len, fy / len, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    // Right-handed Z-up: right = fwd x (0, 0, 1) = (fwd.y, -fwd.x, 0)
    let right = Vec3::new(fwd.y, -fwd.x, 0.0);
    (right, fwd)
}

fn record_cam_fwd(fwd: Vec3) {
    let len = (fwd.x * fwd.x + fwd.y * fwd.y).sqrt();
    if len > 1e-4 && fwd.x.is_finite() && fwd.y.is_finite() {
        CAM_FWD_X.store((fwd.x / len).to_bits(), Ordering::Relaxed);
        CAM_FWD_Y.store((fwd.y / len).to_bits(), Ordering::Relaxed);
    }
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn mode() -> CamMode {
    CamMode::from_u8(MODE.load(Ordering::Relaxed))
}

#[inline]
pub fn is_actor0_pov_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
        && ENABLED.load(Ordering::Relaxed)
        && mode() == CamMode::Actor0Pov
}

#[inline]
pub fn is_actor1_pov_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
        && ENABLED.load(Ordering::Relaxed)
        && mode() == CamMode::Actor1Pov
}

/// Returns true ONLY when inside a `"first_person_pack": true` pack in `CamMode::Actor0Pov`
/// and the live archetype benefits from temporarily hiding Actor0's `BODYUPPERS` + chest hair
/// (never touches any of the 14 existing 3rd-person packs, and restores immediately on exit/switch).
#[inline]
pub fn should_hide_actor0_upper_for_pov() -> bool {
    is_actor0_pov_active()
        && IN_FIRST_PERSON_PACK.load(Ordering::Acquire)
        && POV_HIDE_UPPER_ACTIVE.load(Ordering::Acquire)
}

#[inline]
fn contact_mode_from_u8(v: u8) -> ContactMode {
    match v {
        0 => ContactMode::None,
        1 => ContactMode::Foreplay,
        2 => ContactMode::Oral,
        4 => ContactMode::Anal,
        _ => ContactMode::Vaginal,
    }
}

/// Pose-aware first-person POV archetypes used ONLY during `"first_person_pack": true` packs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PovArchetype {
    RearDoggy,
    Cowgirl,
    ReverseCowgirl,
    Oral,
    SixtyNine,
    Facesitting,
    Cunnilingus,
    Spooning,
    Missionary,
}

/// Computes Actor 1's unit chest-front normal in world space from verified RAGE9 skeleton bones
/// (`SKEL_Pelvis -> SKEL_Spine3` crossed with `SKEL_L_UpperArm -> SKEL_R_UpperArm`).
pub fn compute_chest_fwd(pelv: Vec3, spine3: Vec3, l_arm: Vec3, r_arm: Vec3) -> Vec3 {
    let up = spine3.sub(pelv);
    let lr = r_arm.sub(l_arm);
    let c = up.cross(lr);
    let len2 = c.len_sq();
    if len2 > 1e-6 {
        c.scale(1.0 / len2.sqrt())
    } else {
        Vec3::new(0.0, -1.0, 0.0)
    }
}

/// Context-aware 3D POV archetype classifier combining `pack.json` `contact_mode`/`oral_role`
/// with live 3D bone geometry (`SKEL_Head`, `SKEL_Pelvis`, `SKEL_Spine3`, `chest_fwd1`).
pub fn classify_pov_archetype_ctx(
    head0: Vec3,
    pelv0: Vec3,
    head1: Vec3,
    pelv1: Vec3,
    spine3_1: Vec3,
    chest_fwd1: Vec3,
    contact_mode: ContactMode,
    oral_role: OralRole,
) -> PovArchetype {
    let d_h1_p0 = head1.sub(pelv0).len_sq().sqrt();
    let d_p1_p0 = pelv1.sub(pelv0).len_sq().sqrt();
    let d_p1_h0 = pelv1.sub(head0).len_sq().sqrt();
    let d_p1_h0_xy = ((pelv1.x - head0.x).powi(2) + (pelv1.y - head0.y).powi(2)).sqrt();

    // 1) Explicit or geometric 69 & Oral
    if oral_role == OralRole::Mutual69 {
        return PovArchetype::SixtyNine;
    }
    if oral_role == OralRole::FemaleToMale
        || (contact_mode == ContactMode::Oral && oral_role != OralRole::MaleToFemale)
        || (d_h1_p0 < 0.48 && d_h1_p0 < d_p1_p0 * 0.90)
    {
        if (pelv1.z - head0.z) > 0.04 && d_p1_h0 < 0.72 {
            return PovArchetype::SixtyNine;
        }
        return PovArchetype::Oral;
    }

    // 2) Explicit or geometric Facesitting & Cunnilingus
    if oral_role == OralRole::MaleToFemale
        || (d_p1_p0 > 0.45 && d_p1_h0 < 0.48 && (pelv1.z - head0.z) > 0.06)
    {
        if (pelv1.z - head0.z) > 0.06 && d_p1_h0_xy < 0.40 {
            return PovArchetype::Facesitting;
        }
        return PovArchetype::Cunnilingus;
    }

    // 3) Facing helper (`+1` = she faces toward Actor0, `-1` = she faces away)
    let to_a0 = head0.sub(spine3_1);
    let to_len = to_a0.len_sq().sqrt();
    let facing_me = if to_len > 1e-4 {
        (chest_fwd1.x * to_a0.x + chest_fwd1.y * to_a0.y + chest_fwd1.z * to_a0.z) / to_len
    } else {
        1.0
    };

    if matches!(contact_mode, ContactMode::Foreplay | ContactMode::None) && d_p1_p0 < 0.55 {
        return PovArchetype::Missionary;
    }

    // 4) Cowgirl & Reverse Cowgirl
    let p_dir = pelv1.sub(pelv0);
    let p_hlen = (p_dir.x * p_dir.x + p_dir.y * p_dir.y).sqrt();
    let p_fwd = if p_hlen > 1e-4 {
        Vec3::new(p_dir.x / p_hlen, p_dir.y / p_hlen, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let a0_recline = (head0.x - pelv0.x) * p_fwd.x + (head0.y - pelv0.y) * p_fwd.y;
    let a0_lying_or_reclined = (head0.z - pelv0.z) < 0.42
        || (a0_recline < -0.02 && (head0.z - pelv0.z) < 0.62)
        || (a0_recline < 0.04 && (head0.z - pelv0.z) < 0.56);
    if (pelv1.z - pelv0.z) > 0.05 && a0_lying_or_reclined && p_hlen < 0.42 {
        if facing_me >= -0.08 {
            return PovArchetype::Cowgirl;
        }
        return PovArchetype::ReverseCowgirl;
    }

    // 5) Prone / Spooning when both actors are lying nearly horizontal
    let d_h0_s3 = head0.sub(spine3_1).len_sq().sqrt();
    if (head0.z - pelv0.z).abs() < 0.30 && (head1.z - pelv1.z).abs() < 0.30 {
        if chest_fwd1.z < -0.35 {
            return PovArchetype::RearDoggy;
        }
        let s0 = Vec3::new(head0.x - pelv0.x, head0.y - pelv0.y, 0.0);
        let s1 = Vec3::new(head1.x - pelv1.x, head1.y - pelv1.y, 0.0);
        let l0 = (s0.x * s0.x + s0.y * s0.y).sqrt();
        let l1 = (s1.x * s1.x + s1.y * s1.y).sqrt();
        let parallel_spines = l0 > 0.20 && l1 > 0.20 && ((s0.x * s1.x + s0.y * s1.y) / (l0 * l1)) > 0.55;
        if chest_fwd1.z.abs() < 0.42 && (parallel_spines || d_h0_s3 < 0.58) {
            return PovArchetype::Spooning;
        }
    }

    // 6) Rear Doggy / Prone / Standing Rear: she faces DOWN or AWAY from Actor0 (never face-up Missionary)
    let her_chest_away = chest_fwd1.x * p_fwd.x + chest_fwd1.y * p_fwd.y;
    let d_h1_h0_sq = head1.sub(head0).len_sq();
    let d_p1_h0_sq = pelv1.sub(head0).len_sq();
    if (head0.z - pelv1.z) > 0.20 && chest_fwd1.z < 0.30 && d_h1_h0_sq > d_p1_h0_sq * 1.05 {
        return PovArchetype::RearDoggy;
    }
    if (head0.z - pelv0.z) > 0.35 && her_chest_away > 0.35 && chest_fwd1.z < 0.40 {
        return PovArchetype::RearDoggy;
    }

    // 7) Missionary / Mating Press / Standing Face-to-Face
    PovArchetype::Missionary
}

/// Pure SFM POV camera pose solver `(pos, target, fov_deg, fwd_xy)` with C1-continuous clearance guards.
pub fn compute_pov_pose(
    arch: PovArchetype,
    head0: Vec3,
    pelv0: Vec3,
    head1: Vec3,
    pelv1: Vec3,
    spine3_1: Vec3,
    chest_fwd1: Vec3,
) -> (Vec3, Vec3, f32, Vec3) {
    let is_lying_missionary = chest_fwd1.z > 0.30 || (head1.z - pelv1.z).abs() < 0.30;
    let dir_ref = match arch {
        PovArchetype::RearDoggy => pelv1.sub(pelv0),
        PovArchetype::Spooning => head1.sub(pelv1),
        PovArchetype::Oral => head1.sub(pelv0),
        PovArchetype::SixtyNine => pelv1.sub(head0),
        PovArchetype::Facesitting => head0.sub(pelv0),
        PovArchetype::Cunnilingus => head1.sub(pelv1),
        PovArchetype::Cowgirl | PovArchetype::ReverseCowgirl => pelv1.lerp(spine3_1, 0.45).sub(head0),
        PovArchetype::Missionary => {
            if is_lying_missionary {
                head1.sub(pelv1)
            } else {
                head1.sub(head0)
            }
        }
    };
    let horiz_len = (dir_ref.x * dir_ref.x + dir_ref.y * dir_ref.y).sqrt();
    let fwd_xy = if horiz_len > 1e-4 {
        Vec3::new(dir_ref.x / horiz_len, dir_ref.y / horiz_len, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let right_xy = Vec3::new(fwd_xy.y, -fwd_xy.x, 0.0);

    let push_clear = |mut pos: Vec3, blocker: Vec3, min_clear: f32| -> Vec3 {
        let d = pos.sub(blocker).len_sq().sqrt();
        if d < min_clear {
            let need = (min_clear - d).min(0.38);
            pos = pos.sub(fwd_xy.scale(need));
        }
        pos
    };

    let (pos, tgt, fov) = match arch {
        PovArchetype::RearDoggy => {
            let upright_t = (((head1.z - pelv1.z) - 0.28) / 0.26).clamp(0.0, 1.0);
            let mut cam_s = -0.34 - 0.16 * upright_t;
            let a0_prone = (head0.z - pelv0.z) < 0.36;
            if a0_prone {
                let p0_s = (pelv0.x - pelv1.x) * fwd_xy.x + (pelv0.y - pelv1.y) * fwd_xy.y;
                let min_s = (p0_s + 0.22).min(-0.14);
                cam_s = cam_s.max(min_s);
            }
            let p = Vec3::new(
                pelv1.x + fwd_xy.x * cam_s,
                pelv1.y + fwd_xy.y * cam_s,
                pelv1.z + 0.45 + 0.18 * upright_t,
            );
            let t = Vec3::new(
                pelv1.x + fwd_xy.x * (0.10 - 0.02 * upright_t),
                pelv1.y + fwd_xy.y * (0.10 - 0.02 * upright_t),
                pelv1.z + 0.02 + 0.22 * upright_t,
            );
            (p, t, 56.0 + 4.0 * upright_t)
        }
        PovArchetype::Oral => {
            let d_oral_xy = ((head1.x - pelv0.x).powi(2) + (head1.y - pelv0.y).powi(2)).sqrt();
            let a0_lying = (head0.z - pelv0.z) < 0.34;
            let she_inverted = (pelv1.z - head1.z) > 0.06 && (head1.z - pelv0.z).abs() < 0.28;
            let fwd_step = if a0_lying {
                (d_oral_xy * 0.45).max(0.18).min(d_oral_xy - 0.12).max(0.12)
            } else if she_inverted {
                (d_oral_xy * 0.35).max(0.16)
            } else {
                (d_oral_xy * 0.60).max(0.22).min(d_oral_xy + 0.06)
            };
            let cam_z = if a0_lying {
                (head1.z + 0.36).max(pelv0.z + 0.32)
            } else {
                (head1.z + 0.34).max(pelv0.z + 0.30).min((head0.z - 0.06).max(head1.z + 0.26))
            };
            let mut p = Vec3::new(
                pelv0.x + fwd_xy.x * fwd_step,
                pelv0.y + fwd_xy.y * fwd_step,
                cam_z,
            );
            let d_h1 = p.sub(head1).len_sq().sqrt();
            if d_h1 < 0.38 {
                let need = (0.38 - d_h1).min(0.28);
                p = p.sub(fwd_xy.scale(need * 0.7)).add(Vec3::new(0.0, 0.0, need * 0.7));
            }
            let t = Vec3::new(
                head1.x + fwd_xy.x * 0.08,
                head1.y + fwd_xy.y * 0.08,
                head1.z - 0.02,
            );
            (p, t, 48.0f32)
        }
        PovArchetype::SixtyNine => {
            let mut p = head0
                .add(right_xy.scale(0.68))
                .sub(fwd_xy.scale(0.10))
                .add(Vec3::new(0.0, 0.0, 0.36));
            p = push_clear(p, pelv1, 0.56);
            let t = pelv1.lerp(head1, 0.44);
            (p, t, 52.0f32)
        }
        PovArchetype::Facesitting => {
            let mut p = head0
                .add(fwd_xy.scale(0.36))
                .add(right_xy.scale(0.58))
                .add(Vec3::new(0.0, 0.0, 0.34));
            p = push_clear(p, pelv1, 0.52);
            let t = pelv1.lerp(spine3_1, 0.45);
            (p, t, 54.0f32)
        }
        PovArchetype::Cunnilingus => {
            let cam_z = (head0.z + 0.18).clamp(pelv1.z + 0.14, pelv1.z + 0.44);
            let mut p = Vec3::new(
                pelv1.x - fwd_xy.x * 0.40,
                pelv1.y - fwd_xy.y * 0.40,
                cam_z,
            );
            p = push_clear(p, pelv1, 0.42);
            let t = pelv1.lerp(spine3_1, 0.56).lerp(head1, 0.30);
            (p, t, 58.0f32)
        }
        PovArchetype::Cowgirl => {
            let mid_belly = pelv1.lerp(spine3_1, 0.55);
            let mut p = head0.sub(fwd_xy.scale(0.20)).add(Vec3::new(0.0, 0.0, 0.12));
            p = push_clear(p, mid_belly, 0.48);
            p = push_clear(p, spine3_1, 0.48);
            p = push_clear(p, head1, 0.46);
            let t = spine3_1.lerp(head1, 0.62);
            (p, t, 58.0f32)
        }
        PovArchetype::ReverseCowgirl => {
            let p_z = (head0.z + 0.26).max(pelv1.z + 0.38).max(pelv0.z + 0.40);
            let mut p = Vec3::new(
                head0.x - fwd_xy.x * 0.12,
                head0.y - fwd_xy.y * 0.12,
                p_z,
            );
            p = push_clear(p, pelv1, 0.46);
            p = push_clear(p, spine3_1, 0.44);
            let t = pelv1.lerp(spine3_1, 0.72);
            (p, t, 50.0f32)
        }
        PovArchetype::Spooning => {
            let side_dir = pelv1.sub(pelv0);
            let side_xy = Vec3::new(side_dir.x, side_dir.y, 0.0);
            let side_len = (side_xy.x * side_xy.x + side_xy.y * side_xy.y).sqrt();
            let toward_her = if side_len > 1e-4 {
                side_xy.scale(1.0 / side_len)
            } else {
                right_xy
            };
            let cam_z = head0.z.max(pelv1.z) + 0.38;
            let mut p = Vec3::new(
                head0.x - fwd_xy.x * 0.24 - toward_her.x * 0.24,
                head0.y - fwd_xy.y * 0.24 - toward_her.y * 0.24,
                cam_z,
            );
            p = push_clear(p, pelv1, 0.52);
            p = push_clear(p, spine3_1, 0.44);
            let t = pelv1.lerp(spine3_1, 0.55);
            (p, t, 54.0f32)
        }
        PovArchetype::Missionary => {
            if is_lying_missionary {
                let cam_z = (head0.z + 0.08).clamp(pelv1.z + 0.48, pelv1.z + 0.68);
                let mut p = Vec3::new(
                    pelv1.x - fwd_xy.x * 0.12,
                    pelv1.y - fwd_xy.y * 0.12,
                    cam_z,
                );
                p = push_clear(p, pelv1, 0.42);
                p = push_clear(p, spine3_1, 0.42);
                let t = pelv1.lerp(spine3_1, 0.62).lerp(head1, 0.34);
                (p, t, 54.0f32)
            } else {
                let d_heads = head0.sub(head1).len_sq().sqrt();
                let kiss_t = ((0.42 - d_heads) / 0.12).clamp(0.0, 1.0);
                let kiss_s = kiss_t * kiss_t * (3.0 - 2.0 * kiss_t);
                let mut p_stand = head0.sub(fwd_xy.scale(0.30)).add(Vec3::new(0.0, 0.0, 0.10));
                p_stand = push_clear(p_stand, head1, 0.50);
                p_stand = push_clear(p_stand, spine3_1, 0.48);
                let t_stand = spine3_1.lerp(head1, 0.58);
                let p_kiss = head0
                    .sub(fwd_xy.scale(0.34))
                    .add(right_xy.scale(0.22))
                    .add(Vec3::new(0.0, 0.0, 0.08));
                let t_kiss = head1.lerp(spine3_1, 0.24);
                (p_stand.lerp(p_kiss, kiss_s), t_stand.lerp(t_kiss, kiss_s), 58.0 - 8.0 * kiss_s)
            }
        }
    };
    (pos, tgt, fov, fwd_xy)
}

/// Updates the active pack/stage camera context on scene start, pack switch, or stage swipe:
/// - Entering a `"first_person_pack": true` pack saves the player's current 3rd-person `CamMode`
///   and automatically activates `CamMode::Actor0Pov` (SFM First-Person POV).
/// - Swiping through stages inside the first-person pack keeps SFM POV active and resets smoothing
///   cleanly per stage.
/// - Leaving the first-person pack (swiping or pack-switching back to any normal 3rd-person pack)
///   immediately restores the saved 3rd-person `CamMode` and disables `BODYUPPERS` hiding.
/// - All transitions between normal 3rd-person packs leave the player's camera 100% untouched.
pub fn on_pack_stage_changed(
    first_person_pack: bool,
    contact_mode: ContactMode,
    oral_role: OralRole,
) {
    STAGE_CONTACT_MODE.store(contact_mode as u8, Ordering::Release);
    STAGE_ORAL_ROLE.store(oral_role as u8, Ordering::Release);
    if let Ok(mut g) = POV_SMOOTH_POS.lock() {
        *g = None;
    }
    LAST_LOGGED_POV_ARCH.store(255, Ordering::Relaxed);

    let was_fp = IN_FIRST_PERSON_PACK.swap(first_person_pack, Ordering::AcqRel);
    if !was_fp && first_person_pack {
        let prev = mode();
        SAVED_NON_FP_MODE.store(prev as u8, Ordering::Release);
        MODE.store(CamMode::Actor0Pov as u8, Ordering::Release);
        POV_HIDE_UPPER_ACTIVE.store(true, Ordering::Release);
        tracing::info!(
            "intimacy [cam]: entered first-person pack -> SFM POV (saved previous mode={prev:?})"
        );
    } else if was_fp && !first_person_pack {
        POV_HIDE_UPPER_ACTIVE.store(false, Ordering::Release);
        let restored = CamMode::from_u8(SAVED_NON_FP_MODE.load(Ordering::Acquire));
        MODE.store(restored as u8, Ordering::Release);
        tracing::info!(
            "intimacy [cam]: left first-person pack -> restored {restored:?}"
        );
    } else if !first_person_pack {
        POV_HIDE_UPPER_ACTIVE.store(false, Ordering::Release);
    }
}

/// Main-thread synchronous `WorldProbe` wall/furniture camera collision check.
/// Runs safely on the script tick and publishes a smooth collision-clamped distance
/// lock-free to `hook_propagate_frame` so `Orbit` and `CinematicSide` never clip through walls.
pub fn update_collision_probe() {
    if !ACTIVE.load(Ordering::Acquire) || !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let m = mode();
    if !matches!(m, CamMode::Orbit | CamMode::CinematicSide) {
        return;
    }
    let anchor = Vec3::new(
        f32::from_bits(ANCHOR_X.load(Ordering::Relaxed)),
        f32::from_bits(ANCHOR_Y.load(Ordering::Relaxed)),
        f32::from_bits(ANCHOR_Z.load(Ordering::Relaxed)),
    );
    let ayaw = f32::from_bits(ANCHOR_YAW.load(Ordering::Relaxed));
    let look_center = crate::skeleton::scene_look_center()
        .unwrap_or_else(|| Vec3::new(anchor.x, anchor.y, anchor.z - 0.15));

    let (desired_pos, desired_dist) = match m {
        CamMode::Orbit => {
            let yaw = ayaw + f32::from_bits(ORBIT_YAW.load(Ordering::Relaxed));
            let pitch = f32::from_bits(ORBIT_PITCH.load(Ordering::Relaxed));
            let dist = f32::from_bits(ORBIT_DIST.load(Ordering::Relaxed));
            let cp = pitch.cos();
            let offset = Vec3::new(yaw.sin() * cp * dist, yaw.cos() * cp * dist, pitch.sin() * dist);
            (look_center.add(offset), dist)
        }
        CamMode::CinematicSide => closeup_pose(look_center, anchor.z, ayaw, INDOORS.load(Ordering::Relaxed)),
        _ => return,
    };

    if !desired_dist.is_finite() || desired_dist < 0.42 {
        return;
    }
    let target_dist = if let Some(hit) = probe_world_ray(look_center, desired_pos, WORLD_PROBE_FLAGS_MAP_AND_PROPS) {
        let hit_d = hit.dist(look_center);
        (hit_d - 0.16).clamp(0.42, desired_dist)
    } else {
        desired_dist
    };

    let prev = f32::from_bits(CAM_COLLISION_DIST_BITS.load(Ordering::Relaxed));
    let next = if prev.is_finite() && prev > 0.25 && prev < 10.0 {
        let alpha = if target_dist < prev { 1.0 } else { 0.16 };
        prev + (target_dist - prev) * alpha
    } else {
        target_dist
    };
    CAM_COLLISION_DIST_BITS.store(next.clamp(0.42, desired_dist).to_bits(), Ordering::Release);
}

pub fn cycle_mode() -> CamMode {
    let next = mode().next();
    MODE.store(next as u8, Ordering::Relaxed);
    recenter_pov();
    next
}

pub fn adjust_view(mode: CamMode, yaw: f32, pitch: f32, zoom: f32, mouse_x: f32, mouse_y: f32) {
    let input = [yaw, pitch, zoom, mouse_x, mouse_y];
    if input.iter().any(|v| !v.is_finite()) || input.iter().all(|v| *v == 0.0) {
        return;
    }
    match mode {
        CamMode::Actor0Pov | CamMode::Actor1Pov =>
            adjust_pov(yaw + mouse_x * 0.5, pitch - mouse_y * 0.5, zoom * 25.0),
        CamMode::CinematicSide => adjust_closeup(yaw + mouse_x, pitch + mouse_y, zoom * 0.7),
        CamMode::Orbit => adjust_orbit(yaw + mouse_x, pitch + mouse_y, zoom),
        CamMode::Game => {}
    }
}

pub fn adjust_orbit(dyaw: f32, dpitch: f32, ddist: f32) {
    let yaw = f32::from_bits(ORBIT_YAW.load(Ordering::Relaxed)) + dyaw;
    let pitch = (f32::from_bits(ORBIT_PITCH.load(Ordering::Relaxed)) + dpitch).clamp(-0.65, 1.35);
    let max_d = if INDOORS.load(Ordering::Relaxed) { 1.60 } else { 4.5 };
    let dist = (f32::from_bits(ORBIT_DIST.load(Ordering::Relaxed)) + ddist).clamp(0.45, max_d);
    ORBIT_YAW.store(yaw.to_bits(), Ordering::Relaxed);
    ORBIT_PITCH.store(pitch.to_bits(), Ordering::Relaxed);
    ORBIT_DIST.store(dist.to_bits(), Ordering::Relaxed);
}

pub fn set_scene(active: bool, anchor: Vec3, anchor_yaw: f32, actor0: usize, actor1: usize) {
    let indoors = active
        && (crate::mandy_sink::is_in_mandy_house(anchor) || crate::bootycall::is_in_any_safehouse(anchor));
    ANCHOR_X.store(anchor.x.to_bits(), Ordering::Relaxed);
    ANCHOR_Y.store(anchor.y.to_bits(), Ordering::Relaxed);
    ANCHOR_Z.store(anchor.z.to_bits(), Ordering::Relaxed);
    ANCHOR_YAW.store(anchor_yaw.to_bits(), Ordering::Relaxed);
    ACTOR0_PED.store(actor0, Ordering::Relaxed);
    ACTOR1_PED.store(actor1, Ordering::Relaxed);
    INDOORS.store(indoors, Ordering::Relaxed);
    if active {
        let default_dist: f32 = if indoors { 1.15 } else { 1.80 };
        ORBIT_DIST.store(default_dist.to_bits(), Ordering::Relaxed);
        CAM_COLLISION_DIST_BITS.store(default_dist.to_bits(), Ordering::Release);
        recenter_pov();
        store_f32(&POV_FOV, POV_FOV_DEFAULT);
        store_f32(&CINE_YAW, 0.0);
        store_f32(&CINE_PITCH, 0.0);
        store_f32(&CINE_ZOOM, 1.0);
    } else {
        if IN_FIRST_PERSON_PACK.swap(false, Ordering::AcqRel) {
            let restored = CamMode::from_u8(SAVED_NON_FP_MODE.load(Ordering::Acquire));
            MODE.store(restored as u8, Ordering::Release);
            tracing::info!("intimacy [cam]: scene ended in first-person pack -> restored {restored:?}");
        }
        POV_HIDE_UPPER_ACTIVE.store(false, Ordering::Release);
        if let Ok(mut g) = POV_SMOOTH_POS.lock() {
            *g = None;
        }
        LAST_LOGGED_POV_ARCH.store(255, Ordering::Relaxed);
    }
    ACTIVE.store(active, Ordering::Release);
}

unsafe fn write_cam_frame(frame: usize, pos: Vec3, target: Vec3, fov: f32, near: f32) {
    let fwd = target.sub(pos).normalize();
    record_cam_fwd(fwd);
    let world_up = Vec3::new(0.0, 0.0, 1.0);
    let mut right = fwd.cross(world_up);
    if right.len_sq() < 1e-4 {
        right = Vec3::new(1.0, 0.0, 0.0);
    } else {
        right = right.normalize();
    }
    let up = right.cross(fwd).normalize();
    let packed = pack_world_pos(pos);

    unsafe {
        std::ptr::write_unaligned((frame + F_RIGHT) as *mut [f32; 4], [right.x, right.y, right.z, 0.0]);
        std::ptr::write_unaligned((frame + F_FORWARD) as *mut [f32; 4], [fwd.x, fwd.y, fwd.z, 0.0]);
        std::ptr::write_unaligned((frame + F_UP) as *mut [f32; 4], [up.x, up.y, up.z, 0.0]);
        std::ptr::write_unaligned((frame + F_POS) as *mut [u32; 4], packed);
        std::ptr::write_unaligned((frame + F_FOV) as *mut f32, fov);
        std::ptr::write_unaligned((frame + F_NEAR) as *mut f32, near);
    }
}

/// POV frame from the head at `eye`: aims at `tgt` until the player looks around.
unsafe fn write_pov_frame(frame: usize, eye: Vec3, tgt: Vec3, ayaw: f32) {
    let base = tgt.sub(eye).normalize();
    let (by, bp) = angles_from_dir(base);
    store_f32(&POV_BASE_YAW, by);
    store_f32(&POV_BASE_PITCH, bp);
    let fov = load_f32(&POV_FOV);
    if !POV_FREE.load(Ordering::Acquire) {
        unsafe { write_cam_frame(frame, eye.add(base.scale(0.11)), tgt, fov, 0.06) };
        return;
    }
    let look = dir_from_angles(load_f32(&POV_YAW) - ayaw, load_f32(&POV_PITCH));
    // Stay in front of the face: follow sideways looks, but don't sink into the neck when looking down.
    let lead = base.add(Vec3::new(look.x, look.y, look.z * 0.25).scale(0.8));
    let lead = if lead.len_sq() > 0.05 { lead.normalize() } else { base };
    let pos = eye.add(lead.scale(0.11));
    unsafe { write_cam_frame(frame, pos, pos.add(look), fov, 0.06) };
}

/// Look-around inside the first-person pack: same input as the plain POV, applied to its own pose.
fn pov_look(pos: Vec3, tgt: Vec3, fov: f32, ayaw: f32) -> (Vec3, f32) {
    let (by, bp) = angles_from_dir(tgt.sub(pos).normalize());
    store_f32(&POV_BASE_YAW, by);
    store_f32(&POV_BASE_PITCH, bp);
    let fov = (fov + load_f32(&POV_FOV) - POV_FOV_DEFAULT).clamp(30.0, 100.0);
    if !POV_FREE.load(Ordering::Acquire) {
        return (tgt, fov);
    }
    (pos.add(dir_from_angles(load_f32(&POV_YAW) - ayaw, load_f32(&POV_PITCH))), fov)
}

/// Detour of `camManager::PropagateFrame(camFrame*)`.
pub extern "C" fn hook_propagate_frame(frame: usize) {
    if is_valid_ptr(frame) {
        if let Some((pos, at, fov)) = crate::strangers_photo::camera(ACTIVE.load(Ordering::Acquire)) {
            unsafe { write_cam_frame(frame, pos, at, fov, 0.06) };
        }
        let active = ACTIVE.load(Ordering::Acquire);
        let m = mode();
        if !active || !ENABLED.load(Ordering::Relaxed) || m == CamMode::Game {
            if let Some(f) = unsafe { crate::rva::rd::<[f32; 3]>(frame + F_FORWARD) } {
                record_cam_fwd(Vec3::new(f[0], f[1], f[2]));
            }
        }
    }
    if ACTIVE.load(Ordering::Acquire) && ENABLED.load(Ordering::Relaxed) && is_valid_ptr(frame) {
        let m = mode();
        let in_fp_pack = IN_FIRST_PERSON_PACK.load(Ordering::Acquire);
        if m != CamMode::Actor0Pov || !in_fp_pack {
            POV_HIDE_UPPER_ACTIVE.store(false, Ordering::Release);
        }
        if m != CamMode::Game {
            let anchor = Vec3::new(
                f32::from_bits(ANCHOR_X.load(Ordering::Relaxed)),
                f32::from_bits(ANCHOR_Y.load(Ordering::Relaxed)),
                f32::from_bits(ANCHOR_Z.load(Ordering::Relaxed)),
            );
            let ayaw = f32::from_bits(ANCHOR_YAW.load(Ordering::Relaxed));
            let a0 = ACTOR0_PED.load(Ordering::Relaxed);
            let a1 = ACTOR1_PED.load(Ordering::Relaxed);
            // Jitter-free `.panim` pelvis midpoint from `skeleton.rs` (computed directly from
            // `st.anchor` in actor Z-up space — never chases Mandy's mission walk/CPed matrix).
            let look_center = crate::skeleton::scene_look_center()
                .unwrap_or_else(|| Vec3::new(anchor.x, anchor.y, anchor.z - 0.15));
            let indoors = INDOORS.load(Ordering::Relaxed);

            match m {
                CamMode::Orbit => {
                    // Clean baseline 360° free orbit camera (Mouse / Scroll / Controller Right Stick /
                    // LT-RT / IJKL / OP) — completely independent of Pipework's `MANDY [LT]` camera.
                    let yaw = ayaw + f32::from_bits(ORBIT_YAW.load(Ordering::Relaxed));
                    let pitch = f32::from_bits(ORBIT_PITCH.load(Ordering::Relaxed));
                    let raw_dist = f32::from_bits(ORBIT_DIST.load(Ordering::Relaxed));
                    let probed_dist = f32::from_bits(CAM_COLLISION_DIST_BITS.load(Ordering::Acquire));
                    let dist = if probed_dist.is_finite() && probed_dist >= 0.40 {
                        raw_dist.min(probed_dist)
                    } else {
                        raw_dist
                    };
                    let cp = pitch.cos();
                    let offset = Vec3::new(yaw.sin() * cp * dist, yaw.cos() * cp * dist, pitch.sin() * dist);
                    let mut pos = look_center.add(offset);
                    if indoors {
                        // Only clamp to Mandy's kitchen walls when the scene anchor is actually in her kitchen
                        // (never yank the camera if F8 is triggered in Mandy's bedroom or driveway).
                        let in_kitchen = anchor.x >= -2213.2
                            && anchor.x <= -2207.5
                            && anchor.y >= -5454.5
                            && anchor.y <= -5450.5;
                        if in_kitchen {
                            pos.x = pos.x.clamp(-2213.0, -2207.5);
                            pos.y = pos.y.clamp(-5454.25, -5450.5);
                        } else if crate::bootycall::is_in_any_safehouse(anchor) {
                            // Keep orbit tightly framed inside safehouse room walls around the anchor.
                            let dx = pos.x - anchor.x;
                            let dy = pos.y - anchor.y;
                            let r2 = dx * dx + dy * dy;
                            let max_r = 1.55f32;
                            if r2 > max_r * max_r {
                                let s = max_r / r2.sqrt();
                                pos.x = anchor.x + dx * s;
                                pos.y = anchor.y + dy * s;
                            }
                        }
                        pos.z = pos.z.clamp(anchor.z - 0.50, anchor.z + 1.25);
                    }
                    unsafe { write_cam_frame(frame, pos, look_center, 52.0, 0.08) };
                }
                CamMode::Actor0Pov => {
                    if is_ped_live(a0) && is_ped_live(a1) {
                        if in_fp_pack {
                            let head0 = entity_bone_world_pos(a0, SKEL_HEAD).unwrap_or(look_center);
                            let pelv1 = crate::skeleton::actor_pelvis_world(1)
                                .or_else(|| entity_bone_world_pos(a1, joaat32("SKEL_Pelvis")))
                                .unwrap_or(look_center);
                            let spine3_opt = entity_bone_world_pos(a1, SKEL_SPINE3);
                            let spine3 = spine3_opt.unwrap_or(look_center);
                            let head1 = entity_bone_world_pos(a1, SKEL_HEAD).unwrap_or(spine3);
                            let pelv0 = crate::skeleton::actor_pelvis_world(0)
                                .or_else(|| entity_bone_world_pos(a0, joaat32("SKEL_Pelvis")))
                                .unwrap_or(head0);
                            let l_arm1 = entity_bone_world_pos(a1, joaat32("SKEL_L_UpperArm"))
                                .unwrap_or_else(|| spine3.add(Vec3::new(0.16, 0.0, 0.0)));
                            let r_arm1 = entity_bone_world_pos(a1, joaat32("SKEL_R_UpperArm"))
                                .unwrap_or_else(|| spine3.add(Vec3::new(-0.16, 0.0, 0.0)));
                            let chest_fwd1 = compute_chest_fwd(pelv1, spine3, l_arm1, r_arm1);
                            let cm = contact_mode_from_u8(STAGE_CONTACT_MODE.load(Ordering::Acquire));
                            let orole = OralRole::from_u8(STAGE_ORAL_ROLE.load(Ordering::Acquire));
                            let arch = classify_pov_archetype_ctx(
                                head0, pelv0, head1, pelv1, spine3, chest_fwd1, cm, orole,
                            );
                            let hide_upper = !matches!(
                                arch,
                                PovArchetype::SixtyNine | PovArchetype::Facesitting | PovArchetype::Spooning
                            );
                            POV_HIDE_UPPER_ACTIVE.store(hide_upper, Ordering::Release);
                            let arch_u8 = arch as u8;
                            if LAST_LOGGED_POV_ARCH.swap(arch_u8, Ordering::Relaxed) != arch_u8 {
                                tracing::info!(
                                    "intimacy [pov]: arch={arch:?} (hide_upper={hide_upper}, sp3_ok={}, chest_z={:+.2}, dz_h0p0={:+.2}, dz_p1p0={:+.2})",
                                    spine3_opt.is_some(),
                                    chest_fwd1.z,
                                    head0.z - pelv0.z,
                                    pelv1.z - pelv0.z,
                                );
                            }

                            let (raw_pos, raw_tgt, fov_deg, fwd_xy) =
                                compute_pov_pose(arch, head0, pelv0, head1, pelv1, spine3, chest_fwd1);

                            let smooth_alpha = if arch == PovArchetype::RearDoggy { 0.42f32 } else { 0.28f32 };
                            let (mut pos, mut tgt) = if let Ok(mut guard) = POV_SMOOTH_POS.lock() {
                                let (sp, st) = match *guard {
                                    Some((pp, pt)) if pp.sub(raw_pos).len_sq() < 1.0 => (
                                        pp.lerp(raw_pos, smooth_alpha),
                                        pt.lerp(raw_tgt, smooth_alpha),
                                    ),
                                    _ => (raw_pos, raw_tgt),
                                };
                                *guard = Some((sp, st));
                                (sp, st)
                            } else {
                                (raw_pos, raw_tgt)
                            };

                            let (impact_ms, strength) = crate::skeleton::last_thrust_impact();
                            let dt_imp = crate::now_ms().saturating_sub(impact_ms);
                            if impact_ms > 0 && dt_imp < 240 && strength > 0.0 {
                                let t = (dt_imp as f32) * 0.001;
                                let kick = (-t * 13.0).exp() * (t * 26.0).sin() * strength;
                                pos.z -= 0.018 * kick;
                                tgt.z -= 0.022 * kick;
                                pos = pos.add(fwd_xy.scale(0.016 * kick));
                            }

                            let (tgt, fov_deg) = pov_look(pos, tgt, fov_deg, ayaw);
                            unsafe { write_cam_frame(frame, pos, tgt, fov_deg, 0.045) };
                        } else {
                            let eye = entity_bone_world_pos(a0, SKEL_HEAD).unwrap_or(look_center);
                            let tgt = entity_bone_world_pos(a1, SKEL_SPINE3).unwrap_or(look_center);
                            unsafe { write_pov_frame(frame, eye, tgt, ayaw) };
                        }
                    }
                }
                CamMode::Actor1Pov => {
                    if is_ped_live(a0) && is_ped_live(a1) {
                        let eye = entity_bone_world_pos(a1, SKEL_HEAD).unwrap_or(look_center);
                        let tgt = entity_bone_world_pos(a0, joaat32("SKEL_Head")).unwrap_or(look_center);
                        unsafe { write_pov_frame(frame, eye, tgt, ayaw) };
                    }
                }
                CamMode::CinematicSide => {
                    let (mut pos, dist) = closeup_pose(look_center, anchor.z, ayaw, indoors);
                    let probed = load_f32(&CAM_COLLISION_DIST_BITS);
                    if probed.is_finite() && probed >= 0.40 && probed < dist {
                        pos = look_center.add(pos.sub(look_center).scale(probed / dist));
                    }
                    unsafe { write_cam_frame(frame, pos, look_center, 42.0, 0.08) };
                }
                CamMode::Game => {}
            }
        }
    }

    if is_valid_ptr(frame) {
        unsafe { capture_live_camera(frame) };
    }

    let orig_addr = ORIG_PROPAGATE.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: extern "C" fn(usize) = unsafe { std::mem::transmute(orig_addr) };
        orig(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardcoded_camera_bone_hashes_match_joaat32() {
        assert_eq!(SKEL_HEAD, joaat32("SKEL_Head"));
        assert_eq!(SKEL_SPINE3, joaat32("SKEL_Spine3"));
    }

    #[test]
    fn first_person_pack_scopes_pov_camera_and_restores_previous_mode() {
        // 1) Normal 3rd-person scene starts in Orbit and NEVER activates SFM POV or hides BODYUPPERS.
        ACTIVE.store(true, Ordering::Release);
        ENABLED.store(true, Ordering::Release);
        IN_FIRST_PERSON_PACK.store(false, Ordering::Release);
        MODE.store(CamMode::Orbit as u8, Ordering::Release);
        on_pack_stage_changed(false, ContactMode::Vaginal, OralRole::None);
        assert_eq!(mode(), CamMode::Orbit);
        assert!(!should_hide_actor0_upper_for_pov());

        // Swiping between normal 3rd-person packs preserves player's chosen camera (e.g., CinematicSide).
        MODE.store(CamMode::CinematicSide as u8, Ordering::Release);
        on_pack_stage_changed(false, ContactMode::Oral, OralRole::FemaleToMale);
        assert_eq!(mode(), CamMode::CinematicSide);
        assert!(!should_hide_actor0_upper_for_pov());

        // 2) Entering `sfm_pov_pack` saves CinematicSide and switches into SFM POV (`Actor0Pov`).
        on_pack_stage_changed(true, ContactMode::Vaginal, OralRole::None);
        assert_eq!(mode(), CamMode::Actor0Pov);
        assert!(should_hide_actor0_upper_for_pov());

        // 3) Swiping through stages inside `sfm_pov_pack` keeps SFM POV active.
        on_pack_stage_changed(true, ContactMode::Oral, OralRole::FemaleToMale);
        assert_eq!(mode(), CamMode::Actor0Pov);
        assert!(should_hide_actor0_upper_for_pov());

        // 4) Leaving `sfm_pov_pack` into a normal 3rd-person pack restores CinematicSide & unhides BODYUPPERS.
        on_pack_stage_changed(false, ContactMode::Vaginal, OralRole::None);
        assert_eq!(mode(), CamMode::CinematicSide);
        assert!(!should_hide_actor0_upper_for_pov());

        // 5) Exiting the scene while inside `sfm_pov_pack` restores the saved 3rd-person mode cleanly.
        MODE.store(CamMode::Orbit as u8, Ordering::Release);
        on_pack_stage_changed(true, ContactMode::Vaginal, OralRole::None);
        assert_eq!(mode(), CamMode::Actor0Pov);
        set_scene(false, Vec3::ZERO, 0.0, 0, 0);
        assert_eq!(mode(), CamMode::Orbit);
        assert!(!should_hide_actor0_upper_for_pov());
    }

    #[test]
    fn sfm_pov_archetypes_classify_all_core_positions_cleanly() {
        // Rear Doggy (face-down)
        assert_eq!(
            classify_pov_archetype_ctx(
                Vec3::new(0.0, -0.35, 1.05),
                Vec3::new(0.0, -0.30, 0.55),
                Vec3::new(0.0, 0.45, 0.65),
                Vec3::new(0.0, 0.05, 0.55),
                Vec3::new(0.0, 0.30, 0.60),
                Vec3::new(0.0, 0.0, -1.0),
                ContactMode::Vaginal,
                OralRole::None,
            ),
            PovArchetype::RearDoggy
        );
        // Kneeling Oral
        assert_eq!(
            classify_pov_archetype_ctx(
                Vec3::new(0.0, -0.25, 1.35),
                Vec3::new(0.0, -0.25, 0.72),
                Vec3::new(0.0, 0.05, 0.68),
                Vec3::new(0.0, 0.30, 0.25),
                Vec3::new(0.0, 0.16, 0.50),
                Vec3::new(0.0, -1.0, 0.0),
                ContactMode::Oral,
                OralRole::FemaleToMale,
            ),
            PovArchetype::Oral
        );
        // Face-up Mating Press / Missionary (must NEVER misclassify as Spooning!)
        assert_eq!(
            classify_pov_archetype_ctx(
                Vec3::new(0.0, 0.10, 0.55),
                Vec3::new(0.0, -0.25, 0.35),
                Vec3::new(0.0, 0.45, 0.30),
                Vec3::new(0.0, 0.0, 0.25),
                Vec3::new(0.0, 0.28, 0.28),
                Vec3::new(0.0, 0.0, 1.0),
                ContactMode::Vaginal,
                OralRole::None,
            ),
            PovArchetype::Missionary
        );
        // Cowgirl (facing Actor0)
        assert_eq!(
            classify_pov_archetype_ctx(
                Vec3::new(0.0, -0.45, 0.28),
                Vec3::new(0.0, 0.0, 0.22),
                Vec3::new(0.0, 0.02, 0.92),
                Vec3::new(0.0, 0.05, 0.36),
                Vec3::new(0.0, 0.03, 0.68),
                Vec3::new(0.0, -1.0, 0.0),
                ContactMode::Vaginal,
                OralRole::None,
            ),
            PovArchetype::Cowgirl
        );
        // Reverse Cowgirl (facing away from Actor0)
        assert_eq!(
            classify_pov_archetype_ctx(
                Vec3::new(0.0, -0.45, 0.28),
                Vec3::new(0.0, 0.0, 0.22),
                Vec3::new(0.0, 0.05, 0.92),
                Vec3::new(0.0, 0.05, 0.36),
                Vec3::new(0.0, 0.05, 0.68),
                Vec3::new(0.0, 1.0, 0.0),
                ContactMode::Vaginal,
                OralRole::None,
            ),
            PovArchetype::ReverseCowgirl
        );
    }

    #[test]
    fn view_inputs_control_both_povs_and_the_closeup_probe() {
        for mode in [CamMode::Actor0Pov, CamMode::Actor1Pov] {
            recenter_pov();
            store_f32(&POV_FOV, POV_FOV_DEFAULT);
            adjust_view(mode, 0.0, 0.0, -0.2, 0.4, -0.1);
            assert!(POV_FREE.load(Ordering::Acquire));
            assert_eq!(load_f32(&POV_FOV), 60.0);
            recenter_pov();
            assert!(!POV_FREE.load(Ordering::Acquire));
        }
        store_f32(&POV_FOV, POV_FOV_DEFAULT);
        let base = closeup_pose(Vec3::ZERO, 0.0, 0.0, true);
        adjust_view(CamMode::CinematicSide, 1.0, 0.1, -0.4, 0.0, 0.0);
        let (eye, distance) = closeup_pose(Vec3::ZERO, 0.0, 0.0, true);
        assert!(eye.dist(base.0) > 0.3 && distance < base.1);
        assert!((eye.len_sq().sqrt() - distance).abs() < 1e-5);
        adjust_view(CamMode::Game, 0.2, 0.2, 0.2, 0.2, 0.2);
        assert!((load_f32(&CINE_YAW) - 1.0).abs() < 1e-5);
        store_f32(&CINE_YAW, 0.0);
        store_f32(&CINE_PITCH, 0.0);
        store_f32(&CINE_ZOOM, 1.0);
    }

    #[test]
    fn look_angles_round_trip_and_turn_the_right_way() {
        for &(y, p) in &[(0.0f32, 0.0f32), (1.2, 0.4), (-2.7, -1.2), (3.0, 1.0)] {
            let (y2, p2) = angles_from_dir(dir_from_angles(y, p));
            assert!((wrap_pi(y2 - y)).abs() < 1e-3 && (p2 - p).abs() < 1e-3);
        }
        // Facing +Y, the right-hand side is +X (same basis as `write_cam_frame`).
        assert!(dir_from_angles(0.3, 0.0).x > 0.0);
        assert!(dir_from_angles(0.0, 0.3).z > 0.0);
    }

    #[test]
    fn look_is_limited_around_partner_even_across_the_wrap() {
        let (y, p) = step_look(3.0, 0.0, 3.0, 0.0, 9.0 - std::f32::consts::TAU, 5.0);
        assert!((wrap_pi(y - 3.0) - POV_YAW_MAX).abs() < 1e-3);
        assert!((p - POV_PITCH_MAX).abs() < 1e-6);
        // Partner straight below: free to turn all the way.
        let (y, _) = step_look(0.0, -1.4, 0.0, -1.4, 2.6, 0.0);
        assert!((y - 2.6).abs() < 1e-3);
    }
}
