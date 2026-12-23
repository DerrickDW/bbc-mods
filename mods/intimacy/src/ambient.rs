use crate::math::Vec3;
use crate::rva::{
    ActiveProtagonist, entity_handle, for_each_live_ped, get_interior_at_coords,
    is_ped_dead_or_dying, ped_current_vehicle,
};
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);

pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(super) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub(super) struct Candidate {
    pub ped: usize,
    pub handle: u32,
    pub pos: Vec3,
    pub club: Option<&'static str>,
}

pub(super) struct Schedule {
    next_ms: u64,
    rolls: u64,
}

fn chance_pct(player: ActiveProtagonist, in_club: bool, outdoors: bool) -> u32 {
    match (player, in_club, outdoors) {
        (ActiveProtagonist::Jason, true, _) => 1,
        (ActiveProtagonist::Lucia, true, _) => 5,
        (ActiveProtagonist::Lucia, false, true) => 3,
        _ => 0,
    }
}

pub(super) fn walk_target(
    player: Vec3,
    npc: Vec3,
    floor_at: impl Fn(f32, f32, f32) -> Option<Vec3>,
) -> Option<(Vec3, f32)> {
    let dist = player.dist_2d(npc);
    if !dist.is_finite() || dist < 0.05 || !player.z.is_finite() {
        return None;
    }
    let dir = npc.sub(player).scale(1.0 / dist);
    // The street ray can hit a low club ceiling. Check headroom and stay near the player's feet.
    for offset in [1.85, 1.0, 0.0] {
        let point = player.add(dir.scale(offset));
        if let Some(hit) = floor_at(point.x, point.y, player.z)
            && (0.45..=1.45).contains(&(player.z - hit.z))
        {
            return Some((hit, dir.x.atan2(-dir.y)));
        }
    }
    None
}

impl Schedule {
    pub const fn new() -> Self {
        Self {
            next_ms: 0,
            rolls: 0,
        }
    }

    fn due(&mut self, now: u64) -> bool {
        if self.next_ms == 0 {
            self.next_ms = now.saturating_add(8_000);
        }
        if now < self.next_ms {
            return false;
        }
        self.next_ms = now.saturating_add(1_500);
        true
    }

    pub fn defer(&mut self, now: u64, delay: u64) {
        self.next_ms = self.next_ms.max(now.saturating_add(delay));
    }

    pub fn poll(
        &mut self,
        now: u64,
        who: ActiveProtagonist,
        player: usize,
        pos: Vec3,
        cooldowns: &mut crate::flirt::CooldownList,
    ) -> Option<Candidate> {
        if !enabled() || crate::focus::held() || !self.due(now) {
            return None;
        }
        let club = crate::flirt::detect_club_context(pos);
        let interior = get_interior_at_coords(pos);
        let chance = chance_pct(who, club.is_some(), interior == 0);
        if chance == 0 {
            return None;
        }
        self.rolls = self.rolls.wrapping_add(1);
        if crate::flirt::roll_0_99(now, entity_handle(player)?, self.rolls) >= chance {
            return None;
        }

        let (min_dist, max_dz) = match who {
            ActiveProtagonist::Lucia => (4.0, 2.2),
            ActiveProtagonist::Jason => (3.5, 2.0),
        };
        let mut best = None;
        let mut best_score = f32::INFINITY;
        for_each_live_ped(player, |ped, target, _| {
            let distance = pos.dist_2d(target);
            let score = (distance - 9.0).abs();
            if !(min_dist..=18.0).contains(&distance)
                || (pos.z - target.z).abs() > max_dz
                || score >= best_score
                || is_ped_dead_or_dying(ped)
                || ped_current_vehicle(ped).is_some()
                || !crate::flirt::is_flirt_target(who, ped)
            {
                return;
            }
            let Some(handle) = entity_handle(ped) else {
                return;
            };
            if cooldowns.is_cooled_down(handle, now)
                || crate::bootycall::is_dismissing_ped(ped, handle)
                || get_interior_at_coords(target) != interior
            {
                return;
            }
            best_score = score;
            best = Some(Candidate {
                ped,
                handle,
                pos: target,
                club,
            });
        });
        if best.is_some() {
            self.defer(
                now,
                match who {
                    ActiveProtagonist::Jason => 240_000,
                    ActiveProtagonist::Lucia => 90_000,
                },
            );
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ActiveProtagonist::{Jason, Lucia};

    #[test]
    fn club_walk_rejects_overhead_hits_and_missing_floors() {
        let player = Vec3::new(-674.8, 473.1, 3.67);
        let npc = Vec3::new(-680.3, 468.6, 3.7);
        for z in [5.9, 3.65, 0.0, f32::NAN] {
            assert!(walk_target(player, npc, |x, y, _| Some(Vec3::new(x, y, z))).is_none());
        }
        assert!(walk_target(player, npc, |_, _, _| None).is_none());
        assert!(walk_target(player, player, |_, _, _| unreachable!()).is_none());
    }

    #[test]
    fn club_walk_uses_nearest_clear_alternative_and_faces_player() {
        let player = Vec3::new(0.0, 0.0, 3.67);
        let npc = Vec3::new(7.2, 0.0, 3.7);
        for limit in [1.85, 1.0, 0.0] {
            let (goal, yaw) = walk_target(player, npc, |x, y, z| {
                assert_eq!(z, player.z);
                (x <= limit + 0.001).then_some(Vec3::new(x, y, 2.72))
            })
            .unwrap();
            assert!(goal.dist(Vec3::new(limit, 0.0, 2.72)) < 0.001);
            assert!((yaw - std::f32::consts::FRAC_PI_2).abs() < 0.001);
        }
    }

    #[test]
    fn only_lucia_gets_street_offers_and_private_interiors_are_excluded() {
        for who in [Jason, Lucia] {
            assert_eq!(chance_pct(who, false, false), 0);
        }
        assert_eq!(chance_pct(Jason, false, true), 0);
        assert_eq!(chance_pct(Jason, true, false), 1);
        assert_eq!(chance_pct(Lucia, true, false), 5);
        assert_eq!(chance_pct(Lucia, false, true), 3);
    }

    #[test]
    fn approach_timing_has_a_grace_period_and_never_shortens_a_cooldown() {
        let mut schedule = Schedule::new();
        assert!(!schedule.due(500));
        assert!(!schedule.due(8_499));
        assert!(schedule.due(8_500));
        assert!(!schedule.due(9_999));
        assert!(schedule.due(10_000));
        schedule.defer(10_000, 90_000);
        schedule.defer(15_000, 45_000);
        assert!(!schedule.due(99_999));
        assert!(schedule.due(100_000));
    }
}
