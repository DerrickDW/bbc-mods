//! Local one-shot portrait. The worker can read only the checked game window.
//! The render hook frames the live companion. GPU wait and compression stay on a worker.
//! BC1 encoder and slot layout adapted from kob-apps' Strangers contribution to VISF.

use crate::math::Vec3;
use crate::rva::{self, entity_bone_world_pos, entity_handle, is_ped_live, local_player_ped};
use crate::strangers_frame::{self, GameWindow};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const W: usize = 512;
pub const H: usize = 1024;
const RAW_LEN: usize = W * H / 2;
#[derive(Clone, Copy)]
struct Shot {
    window: GameWindow,
    id: u64,
    ped: usize,
    handle: u32,
    slot: usize,
    generation: u64,
    start: u64,
    first_frame: Option<u64>,
    frames: u32,
    angle: f32,
    requested: bool,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static SHOT: Mutex<Option<Shot>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn cancel() {
    if let Ok(mut guard) = SHOT.lock() {
        *guard = None;
        ACTIVE.store(false, Ordering::Release);
    }
}

pub fn start(ped: usize, slot: usize, generation: u64) {
    let Some(window) = strangers_frame::foreground() else {
        tracing::info!("intimacy/strangers: game window not in focus, contact retained");
        return;
    };
    let Some(handle) = entity_handle(ped) else { return };
    // The adoption pump runs under the script lock. Keep world probes out of the camera hook.
    let Some((head, viewer)) = heads(ped) else { return };
    let Some(angle) = [0.48, -0.48, 0.85, -0.85].into_iter().find(|&a| {
        frame_portrait(head, viewer, a)
            .is_some_and(|(pos, at)| rva::probe_world_ray(at, pos, rva::WORLD_PROBE_FLAGS_MAP_AND_PROPS).is_none())
    }) else {
        tracing::info!("intimacy/strangers: no clear portrait angle, contact retained");
        return;
    };
    let Ok(mut guard) = SHOT.lock() else { return };
    *guard = Some(Shot {
        window,
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        ped,
        handle,
        slot,
        generation,
        start: crate::now_ms(),
        first_frame: None,
        frames: 0,
        angle,
        requested: false,
    });
    ACTIVE.store(true, Ordering::Release);
}

fn finish(id: u64) -> bool {
    let Ok(mut guard) = SHOT.lock() else { return false };
    if !guard.is_some_and(|s| s.id == id) {
        return false;
    }
    *guard = None;
    ACTIVE.store(false, Ordering::Release);
    true
}

fn take(shot: Shot) {
    let rgb = strangers_frame::capture(shot.window);
    if !finish(shot.id) {
        return;
    }
    if let Some(rgb) = rgb {
        let bytes = tile(&encode_bc1(&rgb));
        if crate::strangers::store_portrait(shot.slot, shot.generation, &bytes) {
            tracing::info!("intimacy/strangers: saved game-frame portrait in slot {}", shot.slot);
            return;
        }
    }
    tracing::warn!(
        "intimacy/strangers: portrait failed for slot {}, contact retained",
        shot.slot
    );
}

const FOV: f32 = 45.0;
const PORTRAIT_DISTANCE: f32 = 1.55;
fn heads(ped: usize) -> Option<(Vec3, Vec3)> {
    let tag = crate::math::joaat32("SKEL_Head");
    let viewer = local_player_ped().filter(|&p| is_ped_live(p) && rva::is_jason_ped(p))?;
    Some((entity_bone_world_pos(ped, tag)?, entity_bone_world_pos(viewer, tag)?))
}

fn frame_portrait(head: Vec3, viewer: Vec3, angle: f32) -> Option<(Vec3, Vec3)> {
    let flat = Vec3::new(viewer.x - head.x, viewer.y - head.y, 0.0);
    let d = flat.len_sq().sqrt();
    if !(0.3..=8.0).contains(&d) || !head.z.is_finite() || !viewer.z.is_finite() {
        return None;
    }
    let dir = flat.scale(1.0 / d).rotate_z(angle);
    let pos = head.add(dir.scale(PORTRAIT_DISTANCE)).add(Vec3::new(0.0, 0.0, 0.04));
    let at = head.add(Vec3::new(0.0, 0.0, -0.24));
    Some((pos, at))
}

/// Called by the native camera hook. Require a live subject and consecutive framed updates
/// before requesting a GPU readback. Cancel on a scene, UI, focus or entity change.
pub fn camera(scene_active: bool) -> Option<(Vec3, Vec3, f32)> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    let mut shot = (*SHOT.try_lock().ok()?)?;
    let now = crate::now_ms();
    if scene_active
        || !crate::is_enabled()
        || !crate::strangers::enabled()
        || strangers_frame::foreground() != Some(shot.window)
        || rva::is_game_paused()
        || rva::is_on_mission()
        || rva::is_cellphone_active()
        || now.saturating_sub(shot.start) > 1600
        || !is_ped_live(shot.ped)
        || entity_handle(shot.ped) != Some(shot.handle)
        || rva::is_ped_dead_or_dying(shot.ped)
    {
        finish(shot.id);
        return None;
    }
    // The adoption pump publishes the handle immediately after saving the contact.
    if crate::bootycall::active_companion_ped() != Some(shot.ped) {
        if shot.frames > 0 {
            finish(shot.id);
        }
        return None;
    }
    let Some((head, viewer)) = heads(shot.ped) else {
        finish(shot.id);
        return None;
    };
    let Some((pos, at)) = frame_portrait(head, viewer, shot.angle) else {
        finish(shot.id);
        return None;
    };
    let initial = *shot.first_frame.get_or_insert(now);
    shot.frames += 1;
    let trigger = !shot.requested && shot.frames >= 6 && now.saturating_sub(initial) >= 240;
    shot.requested |= trigger;
    {
        let mut guard = SHOT.try_lock().ok()?;
        if !guard.is_some_and(|s| s.id == shot.id) {
            return None;
        }
        *guard = Some(shot);
    }
    if trigger {
        if let Err(e) = std::thread::Builder::new()
            .name("visf-portrait".into())
            .spawn(move || take(shot))
        {
            finish(shot.id);
            tracing::warn!("intimacy/strangers: could not start photo worker: {e}");
        }
    }
    Some((pos, at, FOV))
}

fn to565(c: [f32; 3]) -> u16 {
    let q = |v: f32, m: f32| (v.clamp(0.0, 255.0) * m / 255.0 + 0.5) as u16;
    (q(c[0], 31.0) << 11) | (q(c[1], 63.0) << 5) | q(c[2], 31.0)
}

fn from565(v: u16) -> [f32; 3] {
    [
        (v >> 11) as f32 * 255.0 / 31.0,
        ((v >> 5) & 63) as f32 * 255.0 / 63.0,
        (v & 31) as f32 * 255.0 / 31.0,
    ]
}

fn encode_block(px: &[[f32; 3]; 16]) -> [u8; 8] {
    let mut mean = [0.0f32; 3];
    for p in px {
        for c in 0..3 {
            mean[c] += p[c] / 16.0;
        }
    }
    // Main colour direction of the block (a few power iterations on its covariance).
    let mut cov = [[0.0f32; 3]; 3];
    for p in px {
        for a in 0..3 {
            for b in 0..3 {
                cov[a][b] += (p[a] - mean[a]) * (p[b] - mean[b]);
            }
        }
    }
    let mut axis = [0.6f32, 0.6, 0.5];
    // Start from the strongest row, so a direction at right angles to the first guess is still found.
    if let Some(row) = cov.iter().max_by(|a, b| dot(a, a).total_cmp(&dot(b, b)))
        && dot(row, row) > 1e-3
    {
        axis = *row;
    }
    for _ in 0..6 {
        let n = [dot(&cov[0], &axis), dot(&cov[1], &axis), dot(&cov[2], &axis)];
        let len = dot(&n, &n).sqrt();
        if len < 1e-3 {
            break;
        }
        axis = n.map(|v| v / len);
    }
    let len = dot(&axis, &axis).sqrt();
    axis = axis.map(|v| v / len);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for p in px {
        let t = dot(&[p[0] - mean[0], p[1] - mean[1], p[2] - mean[2]], &axis);
        lo = lo.min(t);
        hi = hi.max(t);
    }
    let inset = (hi - lo) / 32.0;
    let at = |t: f32| [mean[0] + axis[0] * t, mean[1] + axis[1] * t, mean[2] + axis[2] * t];
    let (mut c0, mut c1) = (to565(at(hi - inset)), to565(at(lo + inset)));
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let mut bits = 0u32;
    if c0 != c1 {
        let (a, b) = (from565(c0), from565(c1));
        let mix = |t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        let pal = [a, b, mix(1.0 / 3.0), mix(2.0 / 3.0)];
        for (i, p) in px.iter().enumerate() {
            let err = |q: &[f32; 3]| (0..3).map(|c| (p[c] - q[c]) * (p[c] - q[c])).sum::<f32>();
            let best = (0..4)
                .min_by(|&x, &y| err(&pal[x]).total_cmp(&err(&pal[y])))
                .unwrap_or(0);
            bits |= (best as u32) << (2 * i);
        }
    }
    let mut out = [0u8; 8];
    out[..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..].copy_from_slice(&bits.to_le_bytes());
    out
}

fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `rgb`: `W * H` 8-bit pixels. Returns BC1 blocks row by row.
fn encode_bc1(rgb: &[[u8; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(RAW_LEN);
    for by in 0..H / 4 {
        for bx in 0..W / 4 {
            let mut px = [[0.0f32; 3]; 16];
            for (i, p) in px.iter_mut().enumerate() {
                *p = rgb[(by * 4 + i / 4) * W + bx * 4 + i % 4].map(f32::from);
            }
            out.extend_from_slice(&encode_block(&px));
        }
    }
    out
}

/// Byte offset of block `(x, y)` in the phone's tiled layout (confirmed on the shipped portraits).
fn tiled_offset(x: usize, y: usize) -> usize {
    let bit = |v: usize, from: usize, to: usize| ((v >> from) & 1) << to;
    let micro = bit(x, 0, 3) | bit(y, 0, 4) | bit(x, 1, 5) | bit(x, 2, 6) | bit(y, 1, 7);
    let upper = bit(y, 2, 8)
        | bit(x, 3, 9)
        | bit(y, 3, 10)
        | bit(x, 4, 11)
        | bit(y, 4, 12)
        | bit(x, 5, 13)
        | bit(y, 5, 14)
        | bit(x, 6, 15);
    (y / 64) * 65536 + (micro | upper)
}

fn tile(blocks: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; RAW_LEN];
    for y in 0..H / 4 {
        for x in 0..W / 4 {
            let (s, d) = ((y * (W / 4) + x) * 8, tiled_offset(x, y));
            out[d..d + 8].copy_from_slice(&blocks[s..s + 8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiled_layout_uses_every_block_once() {
        let mut seen = vec![false; RAW_LEN / 8];
        for y in 0..H / 4 {
            for x in 0..W / 4 {
                let o = tiled_offset(x, y);
                assert_eq!(o % 8, 0);
                assert!(!std::mem::replace(&mut seen[o / 8], true));
            }
        }
    }

    #[test]
    fn encoded_portrait_matches_native_slot() {
        let rgb = vec![[30, 80, 210]; W * H];
        assert_eq!(tile(&encode_bc1(&rgb)).len(), 262144);
    }

    #[test]
    fn blocks_keep_their_colours() {
        let mut px = [[200.0, 40.0, 30.0]; 16];
        px[8..].fill([20.0, 60.0, 180.0]);
        let b = encode_block(&px);
        let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
        assert!(c0 > c1, "four-colour mode");
        let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        for (i, want) in [(0usize, px[0]), (15, px[15])] {
            let got = from565(if (idx >> (2 * i)) & 3 == 0 { c0 } else { c1 });
            assert!((0..3).all(|c| (got[c] - want[c]).abs() < 14.0), "{got:?} vs {want:?}");
        }
    }

    #[test]
    fn portrait_centres_the_face_above_the_midline() {
        let a = Vec3::new(0.0, 0.0, 1.64);
        let b = Vec3::new(0.0, 1.5, 1.82);
        let (pos, at) = frame_portrait(a, b, 0.48).unwrap();
        let half = pos.dist(at) * (0.5 * FOV.to_radians()).tan() * 0.8;
        assert!(at.z + half > a.z + 0.16 && at.z < a.z && pos.x.abs() > 0.55);
        assert!(frame_portrait(a, a, 0.48).is_none());
    }
}
