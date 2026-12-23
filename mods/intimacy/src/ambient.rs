use crate::math::Vec3;
use crate::rva::{
    ActiveProtagonist, entity_handle, for_each_live_ped, get_interior_at_coords,
    is_ped_dead_or_dying, ped_current_vehicle,
};
use std::sync::atomic::{AtomicBool, Ordering};

mod guard;

static ENABLED: AtomicBool = AtomicBool::new(false);

// Renewed only while the same live actor remains eligible. Let these expire
// instead of resetting the NPC's entire task tree when the interaction ends.
pub(super) const COMMAND_MS: i32 = 2_000;

pub(super) fn allowed() -> bool {
    enabled() && guard::free_roam()
}

fn same_unowned_actor(
    handle: u32,
    mut current: impl FnMut() -> Option<u32>,
    unowned: impl FnOnce() -> bool,
) -> bool {
    handle != 0 && current() == Some(handle) && unowned() && current() == Some(handle)
}

/// Only the script pump may run the two entity queries. Recheck the generation
/// both before and after resolving the entity reference.
pub(super) unsafe fn eligible_locked(who: ActiveProtagonist, ped: usize, handle: u32) -> bool {
    if !allowed() || !crate::is_enabled() || crate::rva::active_protagonist() != Some(who) {
        return false;
    }
    let Some(player) = crate::rva::local_player_ped() else {
        return false;
    };
    player != ped
        && crate::rva::is_ped_live(player)
        && !is_ped_dead_or_dying(player)
        && ped_current_vehicle(player).is_none()
        && !crate::rva::is_cellphone_active()
        && crate::bootycall::active_companion_ped().is_none()
        && same_unowned_actor(
            handle,
            || {
                crate::rva::is_ped_live(ped)
                    .then(|| entity_handle(ped))
                    .flatten()
            },
            || {
                !is_ped_dead_or_dying(ped)
                    && ped_current_vehicle(ped).is_none()
                    && crate::flirt::is_flirt_target(who, ped)
                    && unsafe { guard::unowned_locked(ped) }
            },
        )
}

pub(super) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(super) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    tracing::info!("intimacy/ambient: automatic offers enabled={on}");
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
    // Skip protected candidates on subsequent automatic scans without
    // changing the player's manual interaction cooldowns.
    skipped: crate::flirt::CooldownList,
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
            skipped: crate::flirt::CooldownList::new(),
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

    pub fn skip(&mut self, handle: u32, now: u64) {
        self.skipped.record(handle, now);
    }

    pub fn poll(
        &mut self,
        now: u64,
        who: ActiveProtagonist,
        player: usize,
        pos: Vec3,
        cooldowns: &mut crate::flirt::CooldownList,
    ) -> Option<Candidate> {
        if !enabled() || crate::focus::held() || !self.due(now) || !guard::free_roam() {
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
                || self.skipped.is_cooled_down(handle, now)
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
        best
    }

    // Don't spend the global cooldown on a protected actor.
    pub fn started(&mut self, now: u64, who: ActiveProtagonist) {
        let normal = match who {
            ActiveProtagonist::Jason => 240_000,
            ActiveProtagonist::Lucia => 90_000,
        };
        self.defer(now, normal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ActiveProtagonist::{Jason, Lucia};

    #[test]
    fn replacement_or_missing_actor_never_qualifies() {
        for current in [None, Some(17)] {
            assert!(!same_unowned_actor(42, || current, || unreachable!()));
        }
        let mut ids = [42, 17].into_iter();
        assert!(!same_unowned_actor(42, || ids.next(), || true));
        assert!(!same_unowned_actor(42, || Some(42), || false));
        assert!(same_unowned_actor(42, || Some(42), || true));
    }

    #[test]
    fn normal_cooldowns_start_only_on_confirmed_approach() {
        for (who, delay) in [(Lucia, 90_000), (Jason, 240_000)] {
            let mut schedule = Schedule::new();
            schedule.skip(42, 10);
            assert_eq!(schedule.next_ms, 0);
            schedule.started(1000, who);
            assert!(!schedule.due(1000 + delay - 1));
            assert!(schedule.due(1000 + delay));
        }
    }

    #[test]
    fn automatic_offers_require_explicit_opt_in() {
        assert!(!enabled());
        assert!(!allowed());
    }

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
