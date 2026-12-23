//! Guest-specific rest-pose calibration for the three ground MMF clips.
//! The same standing skeleton can have different attachment offsets. Classify
//! each guest once in pelvis space. Never steer joints toward moving targets.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Standard,
    Low,
    High,
}

fn shape(v: Vec3) -> Shape {
    // Recorded in pelvis space, independent of scene yaw and guest order.
    // Leave unmeasured rigs alone, including the converter's standard bind.
    if v.dist(Vec3::new(0.159, 0.121, 0.0)) <= 0.006 {
        Shape::Low
    } else if v.dist(Vec3::new(0.108, 0.124, 0.0)) <= 0.006 {
        Shape::High
    } else {
        Shape::Standard
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Together,
    Turn,
    Squat,
}

fn stage(id: &str, roles: &[u16], baked: bool) -> Option<Stage> {
    if !baked || roles != [0, 1, 0] {
        return None;
    }
    match id {
        "01_kneeling_together" => Some(Stage::Together),
        "02_kneeling_turn" => Some(Stage::Turn),
        "03_low_squat" => Some(Stage::Squat),
        _ => None,
    }
}

fn rotation(xyz: [f32; 3]) -> Quat {
    let v = Vec3::new(xyz[0], xyz[1], xyz[2]);
    let angle = v.len_sq().sqrt();
    if angle < 1e-5 {
        return Quat::IDENTITY;
    }
    Quat::from_axis_angle(v.scale(1.0 / angle), angle.min(20.0).to_radians())
}

// Calibrated local rotation vectors in degrees. Each row contains two joints,
// proximal first. Guest 0 changes hands in Squat, guest 2 changes to the head
// in Turn. No edits to the guest, finger tracks, body scales or foot support.
fn trim(stage: Stage, guest: usize, shape: Shape) -> (usize, [Quat; 2]) {
    use Shape::*;
    use Stage::*;
    let first = match (stage, guest) {
        (Turn, 1) => 4,
        (Squat, 1) | (Together | Turn, 0) => 0,
        _ => 2,
    };
    let vectors = match (stage, guest, shape) {
        (Together, 0, Low) => [[0.19, 0.01, -1.44], [0.02, -2.54, -0.02]],
        (Together, 0, High) => [[0.05, -1.32, 12.42], [0., -0.52, -1.73]],
        (Together, 1, Low) => [[-0.19, -0.06, -1.83], [-0.02, 2.49, 0.20]],
        (Together, 1, High) => [[-0.06, 1.28, 11.97], [0., 0.64, -1.48]],
        (Turn, 0, Low) => [[0.17, 0.13, -2.28], [0.02, -2.73, 1.48]],
        (Turn, 0, High) => [[0., -0.46, 12.65], [-0.02, 0.67, -4.86]],
        (Turn, 1, Low) => [[0.47, 1.42, 6.01], [0.05, 0.02, 3.49]],
        (Turn, 1, High) => [[-0.64, -2.09, -8.46], [0.33, 0.08, -6.71]],
        (Squat, 0, Low) => [[-0.20, -0.16, -2.31], [-0.02, 2.70, 1.35]],
        (Squat, 0, High) => [[-0.03, 1.37, 11.56], [0., 0.07, -2.83]],
        (Squat, 1, Low) => [[0.19, 0.89, -4.75], [0., -2.91, 2.42]],
        (Squat, 1, High) => [[0.02, -1.44, 10.48], [0.01, -0.02, -3.00]],
        _ => [[0.; 3]; 2],
    };
    (first, vectors.map(rotation))
}

#[derive(Clone, Copy)]
struct Guest {
    profile: Option<Shape>,
    candidate: Option<Vec3>,
    last_tick: u64,
    since: f32,
}

const UNBOUND: Guest = Guest {
    profile: None,
    candidate: None,
    last_tick: u64::MAX,
    since: 0.0,
};
const NEUTRAL: [Quat; 6] = [Quat::IDENTITY; 6];

#[derive(Clone, Copy)]
pub(super) struct Fit {
    stage: Option<Stage>,
    guests: [Guest; 2],
    previous: [Quat; 6],
    pub(super) current: [Quat; 6],
}

impl Fit {
    pub(super) fn pending(&self, idx: usize) -> bool {
        self.stage.is_some() && matches!(idx, 0 | 2) && self.guests[idx / 2].profile.is_none()
    }

    pub(super) const EMPTY: Self = Self {
        stage: None,
        guests: [UNBOUND; 2],
        previous: NEUTRAL,
        current: NEUTRAL,
    };

    pub(super) fn begin(
        st: &DriverState,
        id: &str,
        baked: bool,
        peds: &[usize],
        clips: &[ActorClip],
        crossfade: bool,
    ) -> Self {
        let [a, b, c] = clips else { return Self::EMPTY };
        let Some(stage) = stage(id, &[a.rig_kind, b.rig_kind, c.rig_kind], baked) else {
            return Self::EMPTY;
        };
        let same = crossfade
            && st.guest_fit.stage.is_some()
            && st
                .actors
                .iter()
                .zip(peds)
                .all(|(old, ped)| old.as_ref().is_some_and(|a| a.ped == *ped));
        let mut out = Self {
            stage: Some(stage),
            ..Self::EMPTY
        };
        if same {
            out.previous = st.guest_fit.current;
            out.current = out.previous;
            for (next, old) in out.guests.iter_mut().zip(st.guest_fit.guests) {
                if old.profile.is_some() {
                    next.profile = old.profile;
                    next.since = -1.0;
                }
            }
        }
        out
    }

    pub(super) fn update(&mut self, time: f32, blend: f32) {
        let Some(stage) = self.stage else { return };
        let mut target = NEUTRAL;
        for (guest, g) in self.guests.iter().enumerate() {
            let Some(profile) = g.profile else { continue };
            let (first, qs) = trim(stage, guest, profile);
            let w = smoothstep((time - g.since) / 0.35);
            for (n, q) in qs.into_iter().enumerate() {
                target[first + n] = Quat::IDENTITY.slerp(q, w);
            }
        }
        for (n, q) in target.into_iter().enumerate() {
            self.current[n] = self.previous[n].slerp(q, smoothstep(blend));
        }
    }

    pub(super) fn adjusted(&self, rig: &ArmClearanceRig, idx: i32, q: Quat) -> Quat {
        if self.stage.is_none() {
            return q;
        }
        let bones = [
            rig.arms[0][0],
            rig.arms[0][1],
            rig.arms[1][0],
            rig.arms[1][1],
            rig.neck0_idx,
            rig.head_idx,
        ];
        match bones.iter().position(|&bone| bone == idx) {
            Some(n) if self.current[n] != Quat::IDENTITY => q.mul(self.current[n]).normalize(),
            _ => q,
        }
    }
}

// Use two distinct stable pose frames only after all attachment bones have
// streamed. Measurements use the same remapped object transforms as playback.
pub(super) unsafe fn observe(st: &mut DriverState, skel: usize, slot: usize) {
    if st.guest_fit.stage.is_none() || !matches!(slot, 0 | 2) || st.blend < 1.0 {
        return;
    }
    let g = &mut st.guest_fit.guests[slot / 2];
    if g.profile.is_some() || g.last_tick == st.sim_frame {
        return;
    }
    let Some(actor) = st.actors[slot].as_ref().filter(|a| a.skel == skel) else {
        return;
    };
    if actor.penis_bones.len() != PENIS_CHAIN.len() {
        return;
    }
    let Some((q, pelvis)) = (unsafe { read_object_qt(skel, actor.arm_rig.pelvis_idx) }) else {
        return;
    };
    let Some(base) = (unsafe { read_bone_obj_translation(skel, actor.penis_bones[0].bone_idx) })
    else {
        return;
    };
    let offset = q.conj().rotate_vec(base.sub(pelvis));
    if !(0.10..0.26).contains(&offset.len_sq().sqrt()) {
        return;
    }
    g.last_tick = st.sim_frame;
    let Some(prev) = g.candidate.replace(offset) else {
        return;
    };
    if prev.dist(offset) > 0.003 {
        return;
    }
    let profile = shape(prev.lerp(offset, 0.5));
    g.profile = Some(profile);
    g.since = st.time_secs;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_measured_guest_shapes_enable_correction() {
        assert_eq!(shape(Vec3::new(0.144, 0.1108, 0.)), Shape::Standard);
        assert_eq!(shape(Vec3::new(0.159, 0.121, -0.0005)), Shape::Low);
        assert_eq!(shape(Vec3::new(0.107, 0.123, 0.)), Shape::High);
        assert_eq!(shape(Vec3::new(0.115, 0.115, 0.)), Shape::Standard);
        assert_eq!(shape(Vec3::new(f32::NAN, 0.121, 0.)), Shape::Standard);
        for roles in [&[0, 1][..], &[0, 1, 1], &[1, 1, 1]] {
            assert!(stage("01_kneeling_together", roles, true).is_none());
        }
        assert!(stage("other", &[0, 1, 0], true).is_none());
        assert!(stage("01_kneeling_together", &[0, 1, 0], false).is_none());
    }

    #[test]
    fn independent_guests_and_continuous_stage_change() {
        let mut fit = Fit {
            stage: Some(Stage::Together),
            ..Fit::EMPTY
        };
        fit.guests[1].profile = Some(Shape::High);
        fit.guests[1].since = 1.;
        fit.update(1., 1.);
        assert_eq!(fit.current, NEUTRAL);
        fit.update(1.175, 1.);
        let half = fit.current[2];
        fit.update(1.36, 1.);
        assert_eq!(fit.current[0], Quat::IDENTITY);
        assert!(half.z > 0. && half.z < fit.current[2].z);
        let old = fit.current;
        fit.previous = old;
        fit.stage = Some(Stage::Squat);
        fit.guests[1].since = -1.;
        fit.update(0., 0.);
        assert_eq!(fit.current, old);
        fit.update(0.3, 1.);
        assert_ne!(fit.current[0], Quat::IDENTITY);
        assert_eq!(fit.current[2], Quat::IDENTITY);
        fit.stage = Some(Stage::Turn);
        fit.update(0.3, 1.);
        assert_ne!(fit.current[4], Quat::IDENTITY);
        assert_eq!(fit.current[0], Quat::IDENTITY);
    }

    #[test]
    fn measured_corrections_stay_below_twist_limit() {
        for s in [Stage::Together, Stage::Turn, Stage::Squat] {
            for g in 0..2 {
                for p in [Shape::Standard, Shape::Low, Shape::High] {
                    let (_, qs) = trim(s, g, p);
                    for q in qs {
                        assert!((2.0 * q.w.acos()).to_degrees() < 20.);
                        if p == Shape::Standard {
                            assert_eq!(q, Quat::IDENTITY);
                        }
                    }
                }
            }
        }
    }
}
