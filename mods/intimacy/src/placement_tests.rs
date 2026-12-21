//! Deterministic moving curved surface fixture. No game process or actor assets.
use super::*;
use crate::math::Quat;

pub(crate) fn camera() -> LiveCamera {
    LiveCamera {
        pos: Vec3::new(-2355.38, -5521.0, 6.20),
        right: Vec3::new(1.0, 0.0, 0.0),
        fwd: Vec3::new(0.0, 1.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
        fov_deg: 52.0,
        near_clip: 0.08,
        valid: true,
    }
}

fn surface(t: f32) -> SurfaceAnchor {
    let q = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), -1.4 * t);
    SurfaceAnchor {
        pos: camera()
            .pos
            .add(Vec3::new(0.10 + 0.40 * t, 0.72, -0.10 + 0.07 * t)),
        normal: q.rotate_vec(Vec3::new(0.0, -1.0, 0.0)),
        right: q.rotate_vec(Vec3::new(1.0, 0.0, 0.0)),
        up: Vec3::new(0.0, 0.0, 1.0),
        profile: Profile::Rounded(0.10),
    }
}

fn fixture() -> (ClimaxRuntime, Flight) {
    let mut rt = ClimaxRuntime::new();
    let origin = camera().pos.add(Vec3::new(-0.34, 0.70, -0.06));
    spawn_ballistic_burst_to_surface(&mut rt, origin, BoneSlot::Chest, surface(0.0), 0, 1.0, 1.0);
    assert!(rt.projectiles.iter().all(|p| p.flight.is_some()));
    rt.projectiles.truncate(1);
    rt.droplets.clear();
    let flight = rt.projectiles[0].flight.unwrap();
    (rt, flight)
}

fn point(s: SurfaceAnchor, flight: Flight) -> Vec3 {
    s.pos.add(s.offset(flight.local_offset))
}

#[test]
fn moving_target_lands_on_the_same_local_point_at_multiple_frame_rates() {
    for hz in [24, 30, 60, 144] {
        let (mut rt, flight) = fixture();
        let dt = 1.0 / hz as f32;
        let mut t = 0.0;
        assert!(flight.sample(surface(0.0), 0.0, 0.85).dist(flight.origin) < 0.0001);
        assert!(
            flight
                .initial_target
                .dist(point(surface(flight.duration), flight))
                > 0.10
        );
        while t < flight.duration {
            t += dt;
            let s = surface(t);
            let a = LiveAnchors {
                female_chest: Some(s),
                ..Default::default()
            };
            step_physics(&mut rt, &a, dt);
            if t < flight.duration {
                let p = rt.projectiles[0];
                assert!(p.pos.dist(flight.sample(s, t, p.grav_scale)) < 0.001);
                assert!(p.vel.len_sq().sqrt() < 4.0, "discontinuous step at {hz} Hz");
            } else {
                assert!(rt.projectiles.is_empty());
                assert_eq!(rt.splatters.len(), 1);
                let hit = &rt.splatters[0];
                let decal = s.pos.add(s.offset(hit.local_pos));
                assert!(
                    decal.dist(point(s, flight)) < 0.001,
                    "{hz} Hz: shifted at impact"
                );
                assert!(decal.dist(flight.sample(s, t, 0.85)) < 0.001);
            }
        }
    }
}

#[test]
fn stationary_trajectory_matches_gravity() {
    let (rt, flight) = fixture();
    let p = rt.projectiles[0];
    for i in 0..=100 {
        let t = i as f32 * flight.duration / 100.0;
        let expected = flight.origin.add(p.vel.scale(t)).add(Vec3::new(
            0.0,
            0.0,
            -4.905 * p.grav_scale * t * t,
        ));
        assert!(flight.sample(surface(0.0), t, p.grav_scale).dist(expected) < 0.001);
    }
}

#[test]
fn missing_anchors_do_not_create_phantom_impacts() {
    let (mut rt, _) = fixture();
    let missing = LiveAnchors::default();
    assert!(!spawn_contraction_pulse(&mut rt, &missing, 0));
    for _ in 0..40 {
        step_physics(&mut rt, &missing, 1.0 / 60.0);
    }
    assert!(rt.projectiles.is_empty() && rt.splatters.is_empty());
    rt.delivery = DeliveryMode::InternalCreampie;
    let a = LiveAnchors {
        female_pelvis: Some(surface(0.0)),
        ..Default::default()
    };
    assert!(spawn_contraction_pulse(&mut rt, &a, 0));
    assert_eq!(rt.splatters.len(), 1);
}

#[test]
fn late_clip_return_fires_exactly_once_and_stage_switch_cancels_the_previous_burst() {
    let (mut rt, _) = fixture();
    rt.climax_start_ms = 100;
    rt.body_clip_finished_emitted = false;
    rt.climax_active = false;
    assert!(!rt.take_clip_end(12_000, Some(false)));
    assert!(rt.take_clip_end(12_500, Some(true)));
    assert!(!rt.take_clip_end(12_501, Some(true)));
    rt.climax_active = true;
    rt.body_clip_finished_emitted = false;
    rt.pending_audio_burst = true;
    rt.cancel_burst();
    assert!(!rt.take_clip_end(15_000, Some(true)));
    assert!(!rt.climax_active && !rt.pending_audio_burst);
    assert!(rt.projectiles.is_empty() && rt.droplets.is_empty());
}

#[test]
fn pause_stage_change_and_toggle_keep_the_scene_usable() {
    on_scene_start(
        ContactMode::Oral,
        OralRole::FemaleToMale,
        "oral",
        "Oral",
        100,
    );
    let s = surface(0.0);
    publish_female_target_frames(0, Some(s), None, None);
    assert!(trigger_climax(200, "test").is_some());
    assert_eq!(tick_main(220, false, Some(false)), ClimaxTickEvent::None);
    // The missing source should defer the first pulse, not send it from a guess.
    assert_eq!(RUNTIME.lock().unwrap().next_pulse_idx, 0);
    assert_eq!(tick_main(10_220, true, Some(false)), ClimaxTickEvent::None);
    let base = s.pos.sub(Vec3::new(0.0, 0.55, 0.0));
    publish_male_penis_anchors(Some([
        base,
        base.add(Vec3::new(0.0, 0.05, 0.0)),
        base.add(Vec3::new(0.0, 0.10, 0.0)),
    ]));
    assert_eq!(tick_main(10_240, false, Some(false)), ClimaxTickEvent::None);
    assert_eq!(RUNTIME.lock().unwrap().next_pulse_idx, 1);
    on_stage_change(ContactMode::Vaginal, OralRole::None, "bed", "Bed", 10_250);
    assert!(read_anchors().female_head.is_none());
    assert!(RUNTIME.lock().unwrap().projectiles.is_empty());
    assert!(trigger_climax(10_270, "test").is_some());
    set_enabled(false);
    set_enabled(true);
    assert_eq!(
        tick_main(10_280, false, Some(false)),
        ClimaxTickEvent::BodyClipFinished { end_scene: false }
    );
    assert_eq!(tick_main(10_300, false, None), ClimaxTickEvent::None);
    assert!(trigger_climax(10_320, "test").is_some());
    on_scene_stop();
    assert!(trigger_climax(10_340, "test").is_none());
}

#[test]
fn back_facing_decal_does_not_show_through_the_plane() {
    let extents = [MeshExtent {
        tip: Vec3::ZERO,
        length: 1.0,
    }; 3];
    let mut rt = ClimaxRuntime::new();
    let s = surface(0.0);
    let a = LiveAnchors {
        female_pelvis: Some(s),
        ..Default::default()
    };
    spawn_surface_splatter(&mut rt, &a, BoneSlot::Pelvis, Vec3::ZERO, 1.0);
    rt.splatters[0].age_s = 1.0;
    assert!(build_render_batch(&camera(), &extents, &a, &rt).is_some());
    let behind = LiveCamera {
        pos: s.pos.add(Vec3::new(0.0, 1.0, 0.0)),
        fwd: camera().fwd.scale(-1.0),
        right: camera().right.scale(-1.0),
        ..camera()
    };
    assert!(build_render_batch(&behind, &extents, &a, &rt).is_none());
}

// Return the actual instances submitted to the renderer. The reference point is
// evaluated independently so readback can check the position on the output image.
pub(crate) fn samples(extents: &[MeshExtent; 3]) -> Vec<(OcumRenderBatch, Vec3)> {
    let (mut rt, flight) = fixture();
    let mut out = Vec::new();
    let dt = flight.duration / 11.5;
    for frame in 1..=16 {
        let t = frame as f32 * dt;
        let s = surface(t);
        crate::live_mesh::fixture(s);
        let a = LiveAnchors {
            female_ped:12345,
            female_chest: Some(s),
            ..Default::default()
        };
        step_physics(&mut rt, &a, dt);
        rt.droplets.clear();
        let batch = build_render_batch(&camera(), extents, &a, &rt).unwrap();
        let expected = if frame < 12 {
            let m = batch.meshes[0][0];
            let tip = extents[0].tip;
            let transform = |row: [f32; 4]| Vec3::new(row[0], row[1], row[2]).dot(tip) + row[3];
            let world = camera().pos.add(Vec3::new(
                transform(m.row0),
                transform(m.row1),
                transform(m.row2),
            ));
            assert!(world.dist(rt.projectiles[0].pos) < 0.001);
            rt.projectiles[0].pos
        } else {
            assert!(!batch.sprites.is_empty() && batch.sprites.iter().all(|v|v.meta[0]==2.));
            point(s, flight)
        };
        out.push((batch, expected));
    }
    crate::live_mesh::clear();
    out
}

#[test]
fn paired_depth_follows_independent_landmarks_and_merges_repeat_hits() {
    let mut s = surface(0.0);
    let peak = Vec3::new(0.065, 0.0, 0.08);
    let other = Vec3::new(-0.065, 0.0, 0.075);
    s.profile = Profile::Paired([peak, other]);
    let off = s.offset(peak);
    let mut rt = ClimaxRuntime::new();
    let mut a = LiveAnchors { female_chest: Some(s), ..Default::default() };
    for _ in 0..4 { spawn_surface_splatter(&mut rt, &a, BoneSlot::Chest, off, 1.0); }
    assert_eq!(rt.splatters.len(), 1);
    let uv = rt.splatters[0].local_pos;
    let mut moved = peak;
    moved.z += 0.018;
    s.profile = Profile::Paired([moved, other]);
    assert!((s.offset(uv).sub(off).dot(s.normal)-0.018).abs() < 1e-5);
    assert!((s.offset(other).dot(s.normal)-0.075).abs() < 1e-5);
    a.female_chest = Some(s);
    let extents = [MeshExtent {tip: Vec3::ZERO, length: 1.0}; 3];
    let batch = build_render_batch(&camera(), &extents, &a, &rt).unwrap();
    let mut min = f32::MAX;
    let mut max = f32::MIN;
    for tile in batch.sprites {
        let [x,y,z,_] = tile.center_scale;
        let d = Vec3::new(x,y,z).sub(s.pos.sub(camera().pos)).dot(s.normal);
        min = min.min(d);
        max = max.max(d);
    }
    assert!(max-min > 0.005 && (max-moved.z).abs() < 1e-5);
}

#[test]
fn only_foreground_intersections_block_contact() {
    let ray = Vec3::new(0.0, 1.0, 0.0);
    assert!(blocked(Vec3::ZERO, ray, [ray.scale(0.4); 3]));
    assert!(!blocked(Vec3::ZERO, ray, [ray.scale(1.4); 3]));
    assert!(!blocked(Vec3::ZERO, ray, [ray.scale(-0.4); 3]));
    assert!(!blocked(Vec3::ZERO, ray, [Vec3::new(0.3,0.4,0.0); 3]));
}
