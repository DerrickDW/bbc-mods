//! Jason's private-dance offers. The shift and apartment lap dance flows stay in the parent module.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::{ClubVipBoothSpec, JACK_OF_HEARTS_ARCH_KEY, JACK_OF_HEARTS_VIP_BOOTHS,
    PED_STANDING_HALF_HEIGHT, PROMPT_CLEAR_PENDING};
use crate::furniture::{self, FurnitureTarget};
use crate::math::Vec3;
use crate::rva::{
    entity_handle, entity_world_pos, entity_yaw, for_each_live_ped, is_cellphone_active,
    is_lucia_ped, is_mandy_ped, is_ped_dead_or_dying, is_ped_female_human, is_ped_live,
    local_player_ped, ped_current_vehicle, ped_cz_staff_roster_hash_native,
    remove_player_cash_locked, snapshot_player_cash_locked,
};
use crate::undress;

// Interior keys, booth estimates and venue pricing from steviekeyz's venue expansion (#73).
const DELIGHTS_ARCH_KEY: u64 = 0x86D1_0D9D_9B90_027C;
const NINE_ONE_NINE_ARCH_KEY: u64 = 0x502E_30B4_2CAB_728D;

const DELIGHTS_CABARET_VIP_BOOTHS: &[ClubVipBoothSpec] = &[
    ClubVipBoothSpec {
        label: "Private VIP Room",
        seat_pos: Vec3::new(-6380.75, 3557.48, 7.62),
        floor_z: 7.12,
        surface_z: 7.62,
        heading_rad: 0.0,
    },
];

const NINE_ONE_NINE_VIP_BOOTHS: &[ClubVipBoothSpec] = &[
    ClubVipBoothSpec {
        label: "VIP Booth",
        seat_pos: Vec3::new(-671.88, 506.68, 7.56),
        floor_z: 7.06,
        surface_z: 7.56,
        heading_rad: 0.0,
    },
];

struct PatronVenue {
    name: &'static str,
    arch_key: u64,
    upsell_bonus_usd: u32,
    vip_booths: &'static [ClubVipBoothSpec],
}

const PATRON_VENUES: &[PatronVenue] = &[
    PatronVenue {
        name: "Jack of Hearts",
        arch_key: JACK_OF_HEARTS_ARCH_KEY,
        upsell_bonus_usd: super::CLUB_VENUES[0].upsell_bonus_usd,
        vip_booths: JACK_OF_HEARTS_VIP_BOOTHS,
    },
    PatronVenue {
        name: "Delights Cabaret",
        arch_key: DELIGHTS_ARCH_KEY,
        upsell_bonus_usd: 150,
        vip_booths: DELIGHTS_CABARET_VIP_BOOTHS,
    },
    PatronVenue {
        name: "NINE1NINE",
        arch_key: NINE_ONE_NINE_ARCH_KEY,
        upsell_bonus_usd: 500,
        vip_booths: NINE_ONE_NINE_VIP_BOOTHS,
    },
];

const PATRON_HAPPY_ENDING_FREE_LABEL: &str = "Accept FREE Happy Ending";
const PATRON_TIPS_FOR_OFFER: u32 = 4;
const PATRON_TIP_MAX_USD: i64 = 500;
const PATRON_WALLET_POLL_MS: u64 = 120;
const PATRON_SESSION_LOST_GRACE_MS: u64 = 1_500;
const PATRON_BOOTH_ZONE_RADIUS_M: f32 = 3.40;
const PATRON_DANCER_RANGE_M: f32 = 2.80;
const PATRON_DANCER_CLOSE_RANGE_M: f32 = 1.90;
const PATRON_DANCER_MAX_DZ_M: f32 = 1.70;
const PATRON_SCAN_INTERVAL_MS: u64 = 150;
const PATRON_POST_SCENE_COOLDOWN_MS: u64 = 20_000;
const PATRON_ENCORE_PROMPT_KEYWORDS: &[&str] = &["encore"];

#[derive(Clone, Copy)]
struct PatronLaunchTarget {
    target: furniture::FurnitureTarget,
    label: &'static str,
}

#[derive(Default)]
pub struct PatronInput {
    pub native_choice: bool,
    pub accept_pressed: bool,
    pub accept_held: bool,
}

#[derive(Clone, Copy)]
struct FloorReturn {
    venue_idx: usize,
    player: usize,
    pos: Vec3,
    yaw: f32,
}

impl PatronVenue {
    fn uses_timed_encore(&self) -> bool {
        matches!(self.arch_key, DELIGHTS_ARCH_KEY | NINE_ONE_NINE_ARCH_KEY)
    }

    fn in_vip_booth(&self, pos: Vec3) -> bool {
        self.vip_booths.iter().any(|booth| patron_player_in_booth(booth, pos))
    }

    fn near_nine_vip_entry(&self, pos: Vec3) -> bool {
        self.arch_key == NINE_ONE_NINE_ARCH_KEY && self.vip_booths.iter().any(|booth| {
            (pos.z - booth.seat_pos.z).abs() <= PATRON_DANCER_MAX_DZ_M
                && pos.dist_2d(patron_booth_center(booth)) <= 2.0 * PATRON_BOOTH_ZONE_RADIUS_M
        })
    }

    fn on_public_floor(&self, pos: Vec3) -> bool {
        match self.arch_key {
            DELIGHTS_ARCH_KEY => {
                const DOOR_Y: f32 = 3565.59;
                const PUBLIC_FLOOR_Z: f32 = 7.72;
                pos.y > DOOR_Y + 2.0 && (pos.z - PUBLIC_FLOOR_Z).abs() < 0.45
            }
            NINE_ONE_NINE_ARCH_KEY => {
                // Standing player heights measured at the entrance and after a native VIP exit.
                const PUBLIC_LEVELS: [f32; 2] = [3.66, 7.66];
                PUBLIC_LEVELS.iter().any(|z| (pos.z - z).abs() < 0.30)
                    && !self.near_nine_vip_entry(pos)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct Booking {
    player: super::Performer,
    dancer: super::Performer,
    price: u32,
    target: PatronLaunchTarget,
    venue_idx: Option<usize>,
}

#[derive(Clone, Copy)]
struct Charge {
    player: super::Performer,
    price: u32,
}

struct ClubPatronState {
    dancer_ped: usize,
    launch_target: Option<PatronLaunchTarget>,
    session_active: bool,
    tip_count: u32,
    last_wallet_cash: Option<i64>,
    last_wallet_check_ms: u64,
    last_candidate_seen_ms: u64,
    dance_started_ms: u64,
    offer_window_open: bool,
    accept_started_ms: Option<u64>,
    vip_cash: Option<crate::vip_cash::Watcher>,
    encore_choice: Option<crate::encore::Watcher>,
    floor_return: Option<FloorReturn>,
    offer_free: bool,
    last_status_log_ms: u64,
    last_visible_prompts: String,
    last_prompt_log_ms: u64,
    prompt_wanted: bool,
    pending_purchase: bool,
    pending_launch: Option<Booking>,
    charge: Option<Charge>,
    last_prompt_scan: Option<u64>,
    scene_active: bool,
    cooldown_until_ms: u64,
    last_scan_ms: u64,
    last_diag_ped: usize,
    last_diag_cz: u32,
    last_diag_club: &'static str,
    last_diag_ms: u64,
    in_strip_club: bool,
    venue_idx: Option<usize>,
}

impl ClubPatronState {
    fn session_key(&self) -> (Option<usize>, usize, u64) {
        (self.venue_idx, self.dancer_ped, self.dance_started_ms)
    }

    fn finish_launch(&mut self, booking: Booking, started: bool, now: u64) {
        patron_reset_session(self);
        if started {
            self.scene_active = true;
            self.dancer_ped = booking.dancer.ped;
            self.charge = (booking.price > 0).then_some(Charge {
                player: booking.player, price: booking.price,
            });
            self.cooldown_until_ms = now.saturating_add(PATRON_POST_SCENE_COOLDOWN_MS);
        }
    }

    fn needs_seat(&self) -> bool {
        self.offer_window_open && self.launch_target.is_none()
            && !self.pending_purchase && self.pending_launch.is_none() && !self.scene_active
    }

    fn at_jack_of_hearts(&self) -> bool {
        self.venue_idx.is_some_and(|i| PATRON_VENUES[i].arch_key == JACK_OF_HEARTS_ARCH_KEY)
    }

    fn uses_timed_encore(&self) -> bool {
        self.venue_idx.is_some_and(|i| PATRON_VENUES[i].uses_timed_encore())
    }

    // The native exit may finish while actors are locked. Keep the public position
    // across dancer changes, but never transfer it to another player or venue.
    fn track_public_floor(&mut self, venue_idx: Option<usize>, player: usize, pos: Vec3, yaw: f32) {
        if let Some(saved) = self.floor_return {
            let same_venue = venue_idx.map_or_else(
                || {
                    let venue = &PATRON_VENUES[saved.venue_idx];
                    venue.in_vip_booth(pos) || venue.near_nine_vip_entry(pos)
                },
                |i| i == saved.venue_idx,
            );
            if saved.player != player || !same_venue {
                self.floor_return = None;
            }
        }
        let Some(i) = venue_idx else { return };
        let venue = &PATRON_VENUES[i];
        if pos.x.is_finite() && pos.y.is_finite() && yaw.is_finite() && venue.on_public_floor(pos) {
            if self.floor_return.is_none_or(|saved| (saved.pos.z - pos.z).abs() > 1.0) {
                tracing::info!("intimacy[club-patron]: {} public floor detected at {pos:?}", venue.name);
            }
            self.floor_return = Some(FloorReturn { venue_idx: i, player, pos, yaw });
        }
    }

    fn set_encore_exit(&self, player: usize, target: &mut FurnitureTarget) -> bool {
        if !self.uses_timed_encore() {
            return true;
        }
        let Some(saved) = self.floor_return else { return false };
        if player != saved.player || Some(saved.venue_idx) != self.venue_idx {
            return false;
        }
        let Some((player_exit, _)) = target.exit_spots.as_mut() else { return false };
        *player_exit = (saved.pos, saved.yaw);
        tracing::info!(
            "intimacy[club-patron]: {} public floor return player={player:#x} pos=({:.2},{:.2},{:.2}) yaw={:.2}",
            PATRON_VENUES[saved.venue_idx].name, saved.pos.x, saved.pos.y, saved.pos.z, saved.yaw
        );
        true
    }

    fn uses_direct_accept(&self) -> bool {
        self.at_jack_of_hearts() || self.uses_timed_encore()
    }

    fn choice_live(&self) -> bool {
        self.offer_window_open && self.encore_choice.as_ref().is_none_or(crate::encore::Watcher::open)
    }

    fn vip_prompt_price(&self) -> u32 {
        if !self.uses_direct_accept() || !self.choice_live() || !self.prompt_wanted
            || self.pending_purchase || self.pending_launch.is_some() || self.scene_active
        {
            return VIP_HIDDEN;
        }
        if self.offer_free || self.at_jack_of_hearts() {
            return 0;
        }
        self.venue_idx.map_or(VIP_HIDDEN, |i| PATRON_VENUES[i].upsell_bonus_usd)
    }

    fn direct_accept(&mut self, input: &PatronInput, now: u64) -> bool {
        if !self.uses_direct_accept() || !self.prompt_wanted || !input.accept_held
            || (self.uses_timed_encore() && (input.native_choice || !self.choice_live()))
        {
            self.accept_started_ms = None;
        } else if input.accept_pressed {
            self.accept_started_ms = Some(now);
        } else if self.accept_started_ms.is_some_and(|start| {
            // A hold can finish between HUD polls. Wait for a confirmation
            // from the end of the hold, even if the banner is still visible.
            let ready = start.saturating_add(650);
            now >= ready && self.encore_choice.as_ref().is_none_or(|w| w.confirmed_since(ready))
        }) {
            self.accept_started_ms = None;
            return true;
        }
        false
    }

    fn take_live_booking(&mut self, input: &PatronInput) -> Option<Booking> {
        let booking = self.pending_launch.take()?;
        if self.uses_timed_encore() && (input.native_choice || !self.choice_live()) {
            self.launch_target = None;
            self.offer_window_open = false;
            return None;
        }
        Some(booking)
    }

    fn update_offer(&mut self, encore: bool, now: u64) -> bool {
        if !self.at_jack_of_hearts() {
            return encore;
        }
        if self.offer_window_open {
            return true;
        }
        if now.saturating_sub(self.dance_started_ms) < 500 {
            return false;
        }
        self.vip_cash.get_or_insert_with(crate::vip_cash::Watcher::start).eligible()
    }

    const fn new() -> Self {
        Self {
            dancer_ped: 0,
            launch_target: None,
            session_active: false,
            tip_count: 0,
            last_wallet_cash: None,
            last_wallet_check_ms: 0,
            last_candidate_seen_ms: 0,
            dance_started_ms: 0,
            offer_window_open: false,
            accept_started_ms: None,
            vip_cash: None,
            encore_choice: None,
            floor_return: None,
            offer_free: false,
            last_status_log_ms: 0,
            last_visible_prompts: String::new(),
            last_prompt_log_ms: 0,
            prompt_wanted: false,
            pending_purchase: false,
            pending_launch: None,
            charge: None,
            last_prompt_scan: None,
            scene_active: false,
            cooldown_until_ms: 0,
            last_scan_ms: 0,
            last_diag_ped: 0,
            last_diag_cz: 0,
            last_diag_club: "",
            last_diag_ms: 0,
            in_strip_club: false,
            venue_idx: None,
        }
    }
}

static PATRON_STATE: Mutex<ClubPatronState> = Mutex::new(ClubPatronState::new());
static PATRON_ENABLED: AtomicBool = AtomicBool::new(true);
static PATRON_PROMPT_OWNED: AtomicBool = AtomicBool::new(false);
static PATRON_PROMPT_SHOWN: AtomicBool = AtomicBool::new(false);
const VIP_HIDDEN: u32 = u32::MAX;
static TIMED_BANNER_ACTIVE: AtomicBool = AtomicBool::new(false);
static VIP_DISPLAYED_PRICE: AtomicU32 = AtomicU32::new(VIP_HIDDEN);
static PATRON_WORK: AtomicBool = AtomicBool::new(false);
static PATRON_ENCORE_PROMPT_VISIBLE: AtomicBool = AtomicBool::new(false);
static PATRON_VISIBLE_PROMPT_TEXTS: Mutex<String> = Mutex::new(String::new());

pub fn patron_enabled() -> bool {
    PATRON_ENABLED.load(Ordering::Relaxed)
}

pub fn set_patron_enabled(on: bool) {
    PATRON_ENABLED.store(on, Ordering::Relaxed);
    if !on {
        patron_clear_prompt("patron switch off");
    }
}

fn patron_is_strip_club_name(name: Option<&str>) -> bool {
    matches!(name, Some("Jack of Hearts" | "Delights Cabaret" | "NINE1NINE" | "Vice Strip Club"))
}

fn patron_venue_index(name: Option<&str>) -> Option<usize> {
    let name = name?;
    PATRON_VENUES.iter().position(|v| v.name == name)
}

/// True while a strip-club private dance / encore offer / Happy Ending overlay is active.
pub fn patron_private_dance_active() -> bool {
    PATRON_STATE
        .lock()
        .map(|ps| {
            ps.in_strip_club
                && (ps.session_active
                    || ps.offer_window_open
                    || ps.prompt_wanted
                    || ps.pending_purchase
                    || ps.pending_launch.is_some()
                    || ps.scene_active)
        })
        .unwrap_or(false)
}

fn patron_booth_center(spec: &ClubVipBoothSpec) -> Vec3 {
    let outward = Vec3::new(-spec.heading_rad.sin(), spec.heading_rad.cos(), 0.0);
    Vec3::new(
        spec.seat_pos.x + outward.x * 1.40,
        spec.seat_pos.y + outward.y * 1.40,
        spec.floor_z + PED_STANDING_HALF_HEIGHT,
    )
}

fn patron_player_in_booth(spec: &ClubVipBoothSpec, ppos: Vec3) -> bool {
    let center = patron_booth_center(spec);
    let dz = ppos.z - center.z;
    ppos.dist_2d(center) <= PATRON_BOOTH_ZONE_RADIUS_M && (-1.15..=1.85).contains(&dz)
}

fn patron_can_scan(venue_idx: Option<usize>, club_name: Option<&str>, pos: Vec3) -> bool {
    match venue_idx {
        Some(i) => PATRON_VENUES[i].in_vip_booth(pos),
        None => club_name == Some("Vice Strip Club"),
    }
}

fn patron_is_encore_prompt_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    PATRON_ENCORE_PROMPT_KEYWORDS.iter().any(|k| lower.contains(*k))
}

/// Picks the seat/target for the VISF Happy Ending scene: verified Jack of Hearts booths when
/// applicable, otherwise the closest club VIP seat around the player, with a floor fallback.
fn patron_select_launch_target(ppos: Vec3, player: usize, venue: Option<&PatronVenue>) -> Option<PatronLaunchTarget> {
    let booth = venue.and_then(|v| {
        v.vip_booths.iter()
            .filter(|spec| patron_player_in_booth(spec, ppos))
            .min_by(|a, b| {
                ppos.dist_2d(patron_booth_center(a)).total_cmp(&ppos.dist_2d(patron_booth_center(b)))
            })
    });
    // Only the upstairs Jack of Hearts seats have calibrated heights and headings.
    if booth.is_none() || !venue.is_some_and(|v| v.arch_key == JACK_OF_HEARTS_ARCH_KEY) {
        if let Some(target) = furniture::scan_club_vip_seats(ppos, PATRON_BOOTH_ZONE_RADIUS_M, ppos.z)
            .into_iter()
            .filter(|seat| (seat.surface_z - ppos.z).abs() <= PATRON_DANCER_MAX_DZ_M)
            .min_by(|a, b| a.dist_to_player.total_cmp(&b.dist_to_player))
        {
            return Some(PatronLaunchTarget { target, label: "Scanned Club Seat" });
        }
    }
    if let Some(spec) = booth {
        let target = furniture::build_verified_club_booth_target(
            spec.seat_pos, spec.floor_z, spec.surface_z, spec.heading_rad, ppos,
        );
        return Some(PatronLaunchTarget { target, label: spec.label });
    }
    let floor_z = ppos.z - PED_STANDING_HALF_HEIGHT;
    let seat_pos = Vec3::new(ppos.x, ppos.y, floor_z + 0.46);
    let target = furniture::build_verified_club_booth_target(
        seat_pos,
        floor_z,
        floor_z + 0.46,
        entity_yaw(player),
        ppos,
    );
    Some(PatronLaunchTarget { target, label: "Club Floor Fallback" })
}

fn patron_dancer_score(distance_m: f32, cz_hash: Option<u32>, joh_vip: bool) -> Option<f32> {
    if !(0.25..=PATRON_DANCER_RANGE_M).contains(&distance_m) {
        return None;
    }
    if !joh_vip && cz_hash.is_none() && distance_m > PATRON_DANCER_CLOSE_RANGE_M {
        return None;
    }
    Some(distance_m - if cz_hash.is_some() { 0.25 } else { 0.0 })
}

fn patron_tip_counts_as_tip(drop_usd: i64) -> bool {
    (1..=PATRON_TIP_MAX_USD).contains(&drop_usd)
}

fn patron_offer_price_usd(tip_count: u32, venue: &PatronVenue) -> u32 {
    if tip_count >= PATRON_TIPS_FOR_OFFER { 0 } else { venue.upsell_bonus_usd }
}

fn patron_offer_label(tip_count: u32, venue: &PatronVenue) -> String {
    if tip_count >= PATRON_TIPS_FOR_OFFER {
        PATRON_HAPPY_ENDING_FREE_LABEL.to_owned()
    } else {
        format!("Accept Happy Ending (+${})", venue.upsell_bonus_usd)
    }
}

fn patron_reset_session(ps: &mut ClubPatronState) {
    ps.pending_purchase = false;
    ps.pending_launch = None;
    ps.last_prompt_scan = None;
    ps.session_active = false;
    ps.tip_count = 0;
    ps.dancer_ped = 0;
    ps.last_candidate_seen_ms = 0;
    ps.last_wallet_cash = None;
    ps.last_wallet_check_ms = 0;
    ps.dance_started_ms = 0;
    ps.offer_window_open = false;
    ps.vip_cash = None;
    ps.encore_choice = None;
    ps.accept_started_ms = None;
    ps.offer_free = false;
    ps.last_status_log_ms = 0;
    ps.prompt_wanted = false;
    ps.launch_target = None;
}

pub(super) fn patron_clear_prompt(_reason: &str) {
    let had_prompt = if let Ok(mut ps) = PATRON_STATE.lock() {
        let had = ps.prompt_wanted || ps.pending_purchase || ps.pending_launch.is_some() || ps.session_active;
        ps.pending_purchase = false;
        ps.pending_launch = None;
        ps.charge = None;
        patron_reset_session(&mut ps);
        ps.floor_return = None;
        had
    } else {
        false
    };
    if had_prompt || patron_prompt_live() {
        PATRON_WORK.store(true, Ordering::Release);
    }
}

pub(super) fn patron_prompt_live() -> bool {
    PATRON_PROMPT_OWNED.load(Ordering::Acquire) || PATRON_PROMPT_SHOWN.load(Ordering::Acquire)
        || TIMED_BANNER_ACTIVE.load(Ordering::Acquire)
        || VIP_DISPLAYED_PRICE.load(Ordering::Acquire) != VIP_HIDDEN
}

fn patron_sync_work_flag() {
    let busy_state = PATRON_STATE
        .lock()
        .map(|ps| {
            if ps.charge.is_some() || ps.vip_prompt_price() != VIP_DISPLAYED_PRICE.load(Ordering::Acquire) {
                return true;
            }
            if ps.at_jack_of_hearts() {
                ps.pending_purchase || (ps.offer_window_open && ps.launch_target.is_none())
            } else {
                ps.session_active || ps.prompt_wanted || ps.pending_purchase || ps.pending_launch.is_some()
            }
        })
        .unwrap_or(false);
    let shown = PATRON_PROMPT_SHOWN.load(Ordering::Acquire) || PATRON_PROMPT_OWNED.load(Ordering::Acquire);
    let work = busy_state || shown || TIMED_BANNER_ACTIVE.load(Ordering::Acquire);
    if !work {
        PATRON_ENCORE_PROMPT_VISIBLE.store(false, Ordering::Release);
        if let Ok(mut texts) = PATRON_VISIBLE_PROMPT_TEXTS.lock() {
            texts.clear();
        }
    }
    PATRON_WORK.store(work, Ordering::Release);
}

pub(super) fn patron_on_scene_stopped(user_exit: bool) {
    let now = crate::now_ms();
    let was_scene = if let Ok(mut ps) = PATRON_STATE.lock() {
        let was = ps.scene_active;
        ps.floor_return = None;
        ps.scene_active = false;
        ps.pending_purchase = false;
        ps.pending_launch = None;
        ps.charge = None;
        patron_reset_session(&mut ps);
        if was {
            ps.cooldown_until_ms = now.saturating_add(PATRON_POST_SCENE_COOLDOWN_MS);
        }
        was
    } else {
        false
    };
    if was_scene {
        undress::clear_protected_escort_entities();
        crate::prompt::reset_escort_latches();
        tracing::info!(
            "intimacy[club-patron]: VIP Happy Ending scene stopped (user_exit={user_exit}) -> patron cooldown {}ms",
            PATRON_POST_SCENE_COOLDOWN_MS
        );
    }
}

/// Monitors Wallet cash drops during the native private dance to count tips.
fn patron_monitor_tips(now_ms: u64) {
    let mut tip_event: Option<(i64, i64, u32)> = None;
    let session = {
        let Ok(mut ps) = PATRON_STATE.lock() else { return };
        if !ps.session_active || ps.scene_active || ps.pending_purchase || ps.pending_launch.is_some() {
            return;
        }
        // Jack of Hearts debits a whole cash stack, independent of individual throws.
        if ps.at_jack_of_hearts() {
            return;
        }
        if now_ms.saturating_sub(ps.last_wallet_check_ms) < PATRON_WALLET_POLL_MS {
            return;
        }
        ps.last_wallet_check_ms = now_ms;
        ps.session_key()
    };
    let Some(snap) = (unsafe { snapshot_player_cash_locked() }) else { return };
    {
        let Ok(mut ps) = PATRON_STATE.lock() else { return };
        if ps.session_key() != session || ps.last_wallet_check_ms != now_ms
            || !ps.session_active || ps.scene_active || ps.pending_purchase || ps.pending_launch.is_some()
        {
            return;
        }
        let cur = snap.sp_96f2;
        if let Some(prev) = ps.last_wallet_cash {
            if cur < prev {
                let drop = prev - cur;
                if patron_tip_counts_as_tip(drop) {
                    ps.tip_count = ps.tip_count.saturating_add(1);
                    tip_event = Some((drop, cur, ps.tip_count));
                }
            }
        }
        ps.last_wallet_cash = Some(cur);
    }
    if let Some((drop, cur, count)) = tip_event {
        tracing::info!(
            "intimacy[club-patron]: tip detected (-${drop}, wallet=${cur}, tips={count}/{PATRON_TIPS_FOR_OFFER})"
        );
        if count == PATRON_TIPS_FOR_OFFER {
            tracing::info!(
                "intimacy[club-patron]: {} tips reached -> finish the dance for a FREE Happy Ending offer",
                PATRON_TIPS_FOR_OFFER
            );
            undress::request_toast(
                "SHE'S IMPRESSED",
                "She's impressed - finish the dance for a special offer.",
                3.5,
            );
        }
    }
}

fn vip_prompt_label(price: u32) -> Option<String> {
    match price {
        VIP_HIDDEN => None,
        0 => Some("Hold for Happy Ending (Free)".into()),
        _ => Some(format!("Hold for Happy Ending (+${price})")),
    }
}

/// Runs on the script thread under RVA_NATIVES_LOCK: syncs the patron prompt and handles cash payment.
pub(super) unsafe fn patron_pump_script_thread_locked(now_ms: u64) {
    if !has_script_work() {
        return;
    }
    // Consume a successful launch once. Only the script thread can touch the wallet.
    // Never hold the patron lock across a native call.
    let (charge, scan_prompts, pool) = {
        let Ok(mut ps) = PATRON_STATE.lock() else { return };
        let scan = ps.session_active && !ps.at_jack_of_hearts()
            && ps.last_prompt_scan.is_none_or(|prev| now_ms.saturating_sub(prev) >= 100);
        if scan {
            ps.last_prompt_scan = Some(now_ms);
        }
        let pool = ps.encore_choice.as_ref().filter(|_| scan).map(|w| w.pool_at.clone());
        (ps.charge.take(), scan, pool)
    };
    if let Some(Charge { player, price }) = charge {
        let same_player = local_player_ped() == Some(player.ped)
            && player.live() && crate::rva::is_jason_ped(player.ped);
        if same_player && unsafe { snapshot_player_cash_locked() }.is_some_and(|s| s.sp_96f2 >= i64::from(price)) {
            let paid = unsafe { remove_player_cash_locked(price) }.map(|r| r.deducted_usd);
            if paid != Some(i64::from(price)) {
                tracing::warn!("intimacy[club-patron]: payment incomplete after launch, requested {price}, paid {paid:?}");
            }
        } else {
            tracing::warn!("intimacy[club-patron]: player or wallet changed since launch, skipping charge");
        }
    }
    if scan_prompts {
        let (visible, controls) = crate::prompt::visible_prompt_texts();
        let encore = visible.iter().any(|t| patron_is_encore_prompt_text(t));
        let labels = visible.join(" | ");
        if let Some(pool) = pool {
            let choice = controls.choice().unwrap_or_else(|| encore || crate::encore::native_choice(&labels));
            pool.store(if choice { now_ms } else { 0 }, Ordering::Release);
        }
        PATRON_ENCORE_PROMPT_VISIBLE.store(encore, Ordering::Release);
        if let Ok(mut texts) = PATRON_VISIBLE_PROMPT_TEXTS.lock() {
            *texts = labels;
        }
    }
    patron_monitor_tips(now_ms);
    // Resolve the scene seat target once on the script thread (furniture scans must not run on
    // the render/frame thread: they can block on the native lock and TDR the GPU).
    let seat_request = PATRON_STATE.lock().ok()
        .filter(|ps| ps.needs_seat())
        .map(|ps| ps.session_key());
    if let Some(session) = seat_request {
        if let Some(player) = local_player_ped() {
            if let Some(ppos) = entity_world_pos(player) {
                let venue = session.0.and_then(|idx| PATRON_VENUES.get(idx));
                let resolved = patron_select_launch_target(ppos, player, venue);
                if let Ok(mut ps) = PATRON_STATE.lock() {
                    if ps.session_key() == session && ps.needs_seat() {
                        ps.launch_target = resolved;
                        if let Some(lt) = resolved {
                            tracing::info!(
                                "intimacy[club-patron]: resolved Happy Ending seat target '{}' anchor=({:.2},{:.2},{:.2})",
                                lt.label,
                                lt.target.anchor_pos.x,
                                lt.target.anchor_pos.y,
                                lt.target.anchor_pos.z
                            );
                        } else {
                            tracing::warn!(
                                "intimacy[club-patron]: no seat target resolved for player=({:.2},{:.2},{:.2})",
                                ppos.x,
                                ppos.y,
                                ppos.z
                            );
                        }
                    }
                }
            }
        }
    }
    let (want_prompt, vip_price, pending_purchase, offer_free, tip_count, venue, session) = {
        let Ok(ps) = PATRON_STATE.lock() else { return };
        let venue = ps.venue_idx.and_then(|i| PATRON_VENUES.get(i)).unwrap_or(&PATRON_VENUES[0]);
        (
            ps.prompt_wanted && !ps.uses_direct_accept(),
            ps.vip_prompt_price(),
            ps.pending_purchase,
            ps.offer_free,
            ps.tip_count,
            venue,
            ps.session_key(),
        )
    };

    let timed_offer = venue.uses_timed_encore() && vip_price != VIP_HIDDEN;
    if timed_offer != TIMED_BANNER_ACTIVE.load(Ordering::Acquire) {
        let title = timed_offer.then(|| patron_offer_label(tip_count, venue));
        undress::set_timed_offer_locked(title.as_deref(), now_ms);
        TIMED_BANNER_ACTIVE.store(timed_offer, Ordering::Release);
    }

    if vip_price != VIP_DISPLAYED_PRICE.load(Ordering::Acquire) {
        let label = vip_prompt_label(vip_price);
        if crate::prompt::set_vip_prompt(label.as_deref()) {
            VIP_DISPLAYED_PRICE.store(vip_price, Ordering::Release);
            if label.is_some() {
                PATRON_PROMPT_OWNED.store(false, Ordering::Release);
                PATRON_PROMPT_SHOWN.store(false, Ordering::Release);
                PROMPT_CLEAR_PENDING.store(false, Ordering::Release);
            }
            tracing::info!("intimacy[club-patron]: native VIP prompt club={} label={label:?}", venue.name);
        }
    }

    if VIP_DISPLAYED_PRICE.load(Ordering::Acquire) == VIP_HIDDEN {
        if want_prompt {
            if !PATRON_PROMPT_SHOWN.load(Ordering::Acquire) {
                let offer_label = patron_offer_label(tip_count, venue);
                if crate::prompt::set_escort_prompts(None, Some(offer_label.as_str()), None) {
                    PATRON_PROMPT_OWNED.store(true, Ordering::Release);
                    PATRON_PROMPT_SHOWN.store(true, Ordering::Release);
                    PROMPT_CLEAR_PENDING.store(false, Ordering::Release);
                } else {
                    PATRON_WORK.store(true, Ordering::Release);
                }
            }
        } else if PATRON_PROMPT_SHOWN.load(Ordering::Acquire) || PATRON_PROMPT_OWNED.load(Ordering::Acquire) {
            if crate::prompt::set_escort_prompts(None, None, None) {
                PATRON_PROMPT_OWNED.store(false, Ordering::Release);
                PATRON_PROMPT_SHOWN.store(false, Ordering::Release);
            } else {
                PATRON_WORK.store(true, Ordering::Release);
            }
        }
    }

    if !pending_purchase {
        patron_sync_work_flag();
        return;
    }

    // This is only a preflight. The frame thread can still reject the scene.
    let price = if offer_free { 0 } else { patron_offer_price_usd(tip_count, venue) };
    let player = local_player_ped().and_then(super::Performer::capture);
    let dancer = super::Performer::capture(session.1);
    let in_booth = player.and_then(|p| entity_world_pos(p.ped)).is_some_and(|pos| venue.in_vip_booth(pos));
    let enough = price == 0 || unsafe { snapshot_player_cash_locked() }.is_some_and(|s| s.sp_96f2 >= i64::from(price));
    let Ok(mut ps) = PATRON_STATE.lock() else { return };
    if ps.session_key() != session || !ps.pending_purchase {
        return;
    }
    ps.pending_purchase = false;
    if let (Some(player), Some(dancer), Some(mut target)) = (player, dancer, ps.launch_target) {
        if ps.uses_direct_accept() && !in_booth {
            patron_reset_session(&mut ps);
        } else if !ps.set_encore_exit(player.ped, &mut target.target) {
            patron_reset_session(&mut ps);
            drop(ps);
            undress::request_toast(venue.name, "No safe return. Start a new dance from the main floor.", 4.0);
            patron_sync_work_flag();
            return;
        } else if !enough {
            ps.prompt_wanted = ps.offer_window_open;
            drop(ps);
            undress::request_toast("VIP HAPPY ENDING", &format!("You need ${price} cash for a Happy Ending."), 3.5);
            patron_sync_work_flag();
            return;
        } else {
            ps.pending_launch = Some(Booking { player, dancer, price, target, venue_idx: session.0 });
        }
    } else {
        patron_reset_session(&mut ps);
    }
    drop(ps);
    patron_sync_work_flag();
}

#[derive(Default)]
struct PatronScan {
    dancer: Option<(usize, f32, Option<u32>)>,
    closest: Option<(usize, u32, f32, f32, u32)>,
}

// The script pump can own the native lock while waiting for PATRON_STATE.
// Never hold PATRON_STATE across game calls on the frame thread.
fn patron_scan_dancers(player: usize, ppos: Vec3, joh_vip: bool, pinned: Option<usize>) -> PatronScan {
    let mut scan = PatronScan::default();
    for_each_live_ped(player, |ped, pos, _| {
        let dz = (pos.z - ppos.z).abs();
        let d = ppos.dist_2d(pos);
        if dz > PATRON_DANCER_MAX_DZ_M || d > PATRON_DANCER_RANGE_M + 0.8 {
            return;
        }
        if is_ped_dead_or_dying(ped) || ped_current_vehicle(ped).is_some()
            || !is_ped_female_human(ped) || is_lucia_ped(ped) || is_mandy_ped(ped)
        {
            return;
        }
        let cz = ped_cz_staff_roster_hash_native(ped);
        if scan.closest.is_none_or(|(_, _, prior, _, _)| d < prior) {
            scan.closest = Some((ped, entity_handle(ped).unwrap_or(0), d, dz, cz.unwrap_or(0)));
        }
        if pinned.is_none_or(|fixed| fixed == ped)
            && patron_dancer_score(d, cz, joh_vip).is_some()
            && scan.dancer.is_none_or(|(_, prior, _)| d < prior)
        {
            scan.dancer = Some((ped, d, cz));
        }
    });
    scan
}

fn tick_jason_patron_frame(
    player: usize,
    ppos: Vec3,
    in_veh: Option<usize>,
    game_foreground: bool,
    game_paused: bool,
    now: u64,
    input: PatronInput,
) {
    let launch = PATRON_STATE.lock().ok().and_then(|mut ps| ps.take_live_booking(&input));
    if let Some(booking) = launch {
        let dancer_ped = booking.dancer.ped;
        let timed = booking.venue_idx.is_some_and(|i| PATRON_VENUES[i].uses_timed_encore());
        let valid = game_foreground && !game_paused && in_veh.is_none()
            && player == booking.player.ped && booking.player.live() && booking.dancer.live()
            && patron_enabled() && crate::is_enabled()
            && booking.venue_idx.is_none_or(|i| PATRON_VENUES[i].in_vip_booth(ppos))
            && entity_world_pos(dancer_ped).is_some_and(|pos| {
                pos.dist_2d(ppos) <= PATRON_DANCER_RANGE_M
                    && (pos.z - ppos.z).abs() <= PATRON_DANCER_MAX_DZ_M
            });
        let started = valid && {
            if timed {
                undress::track_encore_dancer(dancer_ped);
            }
            undress::set_protected_escort_entities(dancer_ped, 0);
            let profile = undress::detect_female_profile_for_ped(dancer_ped);
            undress::register_ped_nude_profile(dancer_ped, profile);
            crate::start_escort_scene(dancer_ped, 0, true, Some(booking.target.target))
        };
        if valid && !started {
            undress::clear_protected_escort_entities();
            if timed {
                undress::cancel_encore_dancer(dancer_ped);
            }
            undress::request_toast("VIP HAPPY ENDING", "Could not start scene. No payment taken.", 3.0);
        }
        if let Ok(mut ps) = PATRON_STATE.lock() {
            ps.finish_launch(booking, started, now);
        }
        patron_sync_work_flag();
        return;
    }

    let in_scene = PATRON_STATE.lock().map(|ps| ps.scene_active).unwrap_or(false);
    if in_scene {
        if let Ok(mut ps) = PATRON_STATE.lock() {
            ps.prompt_wanted = false;
            ps.pending_purchase = false;
        }
        patron_sync_work_flag();
        return;
    }

    let gating_ok = game_foreground
        && !game_paused
        && in_veh.is_none()
        && !is_cellphone_active()
        && !crate::native_ui::is_modal_open()
        && crate::bootycall::active_companion_ped().is_none();
    if !gating_ok {
        if let Ok(mut ps) = PATRON_STATE.lock() {
            if ps.session_active || ps.prompt_wanted || ps.dancer_ped != 0 {
                patron_reset_session(&mut ps);
            }
        }
        patron_sync_work_flag();
        return;
    }

    let scan_due = PATRON_STATE
        .lock()
        .map(|ps| now.saturating_sub(ps.last_scan_ms) >= PATRON_SCAN_INTERVAL_MS)
        .unwrap_or(false);
    let mut offer_toast = None;
    if scan_due {
        let encore_visible = PATRON_ENCORE_PROMPT_VISIBLE.load(Ordering::Acquire);
        let prompts_joined = PATRON_VISIBLE_PROMPT_TEXTS
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        let club_name = crate::flirt::detect_club_context(ppos);
        let venue_idx = patron_venue_index(club_name);
        let can_scan = patron_can_scan(venue_idx, club_name, ppos);
        let joh_vip = can_scan && club_name == Some("Jack of Hearts");
        let yaw = entity_yaw(player);
        if let Ok(mut ps) = PATRON_STATE.lock() {
            ps.last_scan_ms = now;
            if venue_idx.is_some_and(|i| PATRON_VENUES[i].uses_timed_encore()) || ps.floor_return.is_some() {
                ps.track_public_floor(venue_idx, player, ppos, yaw);
            }
            ps.in_strip_club = patron_is_strip_club_name(club_name);
            if ps.session_active && ps.venue_idx != venue_idx && !ps.pending_purchase {
                patron_reset_session(&mut ps);
            }
            if !ps.offer_window_open && !ps.pending_purchase {
                ps.venue_idx = venue_idx;
            }
            if (club_name.is_some() || encore_visible)
                && prompts_joined != ps.last_visible_prompts
                && now.saturating_sub(ps.last_prompt_log_ms) >= 500
            {
                ps.last_visible_prompts = prompts_joined.clone();
                ps.last_prompt_log_ms = now;
                tracing::info!(
                    "intimacy[club-patron]: visible prompts club={:?} encore={} [{}]",
                    club_name,
                    encore_visible,
                    prompts_joined
                );
            }
            if now < ps.cooldown_until_ms || !can_scan {
                if ps.session_active
                    || ps.prompt_wanted
                    || ps.dancer_ped != 0
                    || ps.launch_target.is_some()
                {
                    patron_reset_session(&mut ps);
                }
            } else {
                let pinned = (joh_vip && ps.vip_cash.is_some()).then_some(ps.dancer_ped);
                let session = ps.session_key();
                drop(ps);
                let scan = patron_scan_dancers(player, ppos, joh_vip, pinned);
                let Ok(mut ps) = PATRON_STATE.lock() else { return };
                if ps.session_key() != session || ps.scene_active || ps.pending_purchase || ps.pending_launch.is_some()
                    || !PATRON_ENABLED.load(Ordering::Relaxed) || now < ps.cooldown_until_ms
                {
                    drop(ps);
                    patron_sync_work_flag();
                    return;
                }
                if let Some((ped, d, cz)) = scan.dancer {
                    let is_new_session = !ps.session_active || ps.dancer_ped != ped;
                    if is_new_session {
                        let old_tips = ps.tip_count;
                        patron_reset_session(&mut ps);
                        ps.session_active = true;
                        ps.dancer_ped = ped;
                        ps.last_candidate_seen_ms = now;
                        ps.dance_started_ms = now;
                        ps.last_wallet_cash = None;
                        ps.last_wallet_check_ms = 0;
                        ps.tip_count = 0;
                        tracing::info!(
                            "intimacy[club-patron]: private dance session started club={:?} player={ppos:?} dancer={ped:#x} dist={d:.2}m cz={:#x} (tips 0/{PATRON_TIPS_FOR_OFFER}, prev_tips={old_tips})",
                            club_name,
                            cz.unwrap_or(0)
                        );
                    } else {
                        ps.last_candidate_seen_ms = now;
                    }
                    let timed_venue = ps.venue_idx.map(|i| &PATRON_VENUES[i]).filter(|v| v.uses_timed_encore());
                    let encore_visible = timed_venue.map_or(encore_visible, |venue| {
                        now.saturating_sub(ps.dance_started_ms) >= 1_000
                            && ps.encore_choice.get_or_insert_with(|| crate::encore::Watcher::start(venue.name)).open()
                    });
                    let open = ps.update_offer(encore_visible, now);
                    if timed_venue.is_some() && !open && !ps.pending_purchase {
                        ps.accept_started_ms = None;
                        ps.launch_target = None;
                    }
                    let free = joh_vip || ps.tip_count >= PATRON_TIPS_FOR_OFFER;
                    if open && (!ps.offer_window_open || ps.offer_free != free) {
                        let venue = &PATRON_VENUES[ps.venue_idx.unwrap_or(0)];
                        let price = if free { 0 } else { venue.upsell_bonus_usd };
                        offer_toast = Some((price, ps.tip_count, venue));
                        PATRON_PROMPT_SHOWN.store(false, Ordering::Release);
                        tracing::info!(
                            "intimacy[club-patron]: offer club={club_name:?} dancer={ped:#x} tips={} price={price} encore={encore_visible}",
                            ps.tip_count
                        );
                    }
                    ps.offer_free = free;
                    ps.offer_window_open = open;
                    ps.prompt_wanted = open && !ps.pending_purchase && ps.pending_launch.is_none();
                    if now.saturating_sub(ps.last_status_log_ms) >= 5_000 {
                        ps.last_status_log_ms = now;
                        tracing::info!(
                            "intimacy[club-patron]: session club={:?} dancer={ped:#x} tips={}/{} encore_visible={} window_open={}",
                            club_name,
                            ps.tip_count,
                            PATRON_TIPS_FOR_OFFER,
                            encore_visible,
                            ps.offer_window_open
                        );
                    }
                } else {
                    if ps.session_active
                        && now.saturating_sub(ps.last_candidate_seen_ms) <= PATRON_SESSION_LOST_GRACE_MS
                    {
                        // Keep the tip count through brief detection flickers while she is still near.
                    } else if ps.session_active || ps.prompt_wanted || ps.dancer_ped != 0 {
                        let had_tips = ps.tip_count;
                        patron_reset_session(&mut ps);
                        if had_tips > 0 {
                            tracing::info!(
                                "intimacy[club-patron]: private dance session ended/lost with {had_tips} tip(s) -> reset"
                            );
                        }
                    }
                    if let Some((ped, handle, d, dz, cz_val)) = scan.closest {
                        let club_id = club_name.unwrap_or("");
                        let changed = ps.last_diag_ped != ped
                            || ps.last_diag_cz != cz_val
                            || ps.last_diag_club != club_id
                            || now.saturating_sub(ps.last_diag_ms) >= 5_000;
                        if changed {
                            ps.last_diag_ped = ped;
                            ps.last_diag_cz = cz_val;
                            ps.last_diag_club = club_id;
                            ps.last_diag_ms = now;
                            tracing::info!(
                                "intimacy[club-patron]: diag club={:?} player=({:.2},{:.2},{:.2}) closest_female ped={ped:#x} handle={handle:#x} dist={d:.2}m dz={dz:.2}m cz={cz_val:#x} accepted=false",
                                club_name,
                                ppos.x,
                                ppos.y,
                                ppos.z
                            );
                        }
                    }
                }
            }
        }
    }
    if let Some((price, tip_count, venue)) = offer_toast {
        let offer_free = price == 0;
        if venue.arch_key == JACK_OF_HEARTS_ARCH_KEY {
            undress::request_toast("FREE VIP HAPPY ENDING", undress::VIP_ACCEPT_HINT, 5.0);
        } else if !venue.uses_timed_encore() && offer_free {
            undress::request_toast(
                "SHE'S OFFERING",
                "She's offering you a FREE VIP Happy Ending after those tips!",
                4.0,
            );
        } else if !venue.uses_timed_encore() {
            undress::request_toast(
                "VIP HAPPY ENDING",
                &format!("She's offering you a VIP Happy Ending (+${price})."),
                4.0,
            );
        }
        tracing::info!(
            "intimacy[club-patron]: dancer offers Happy Ending (free={offer_free}, tips={tip_count}/{PATRON_TIPS_FOR_OFFER})"
        );
    }

    let (direct, should_poll, session) = {
        let Ok(mut ps) = PATRON_STATE.lock() else { return };
        let direct = ps.direct_accept(&input, now)
            && ps.venue_idx.is_some_and(|i| PATRON_VENUES[i].in_vip_booth(ppos))
            && now.saturating_sub(ps.last_candidate_seen_ms) <= PATRON_SCAN_INTERVAL_MS * 2;
        (direct, !ps.uses_direct_accept() && ps.prompt_wanted && !ps.pending_purchase, ps.session_key())
    };
    let encore_accept = should_poll && PATRON_PROMPT_SHOWN.load(Ordering::Acquire)
        && crate::prompt::poll_escort_triggered().1;
    let dancer = session.1;
    if (direct || encore_accept) && dancer != 0 && is_ped_live(dancer) && !is_ped_dead_or_dying(dancer) {
        if let Ok(mut ps) = PATRON_STATE.lock() {
            if ps.session_key() == session && ps.prompt_wanted
                && !ps.pending_purchase
                && (!direct || ps.launch_target.is_some())
            {
                ps.pending_purchase = true;
                ps.prompt_wanted = false;
                tracing::info!(
                    "intimacy[club-patron]: player requested VIP Happy Ending (direct={direct}, dancer={:#x}, seat='{}')",
                    ps.dancer_ped,
                    ps.launch_target.map(|t| t.label).unwrap_or("none")
                );
            }
        }
    }
    patron_sync_work_flag();
}

pub(super) fn has_script_work() -> bool {
    PATRON_WORK.load(Ordering::Acquire)
}

pub(super) fn tick(
    player: usize, ppos: Vec3, in_veh: Option<usize>, game_foreground: bool, game_paused: bool,
    scene_active: bool, now: u64, input: PatronInput,
) {
    if scene_active {
        if let Ok(mut ps) = PATRON_STATE.lock() {
            ps.pending_purchase = false;
            patron_reset_session(&mut ps);
        }
        patron_sync_work_flag();
        return;
    }
    if PATRON_ENABLED.load(Ordering::Relaxed) && crate::is_enabled() {
        if game_foreground && !game_paused {
            tick_jason_patron_frame(player, ppos, in_veh, game_foreground, game_paused, now, input);
        } else if let Ok(mut ps) = PATRON_STATE.lock() {
            ps.pending_launch = None;
            ps.pending_purchase = false;
            ps.prompt_wanted = false;
            ps.accept_started_ms = None;
            drop(ps);
            patron_sync_work_flag();
        } else {
            patron_sync_work_flag();
        }
    } else {
        patron_clear_prompt("patron disabled");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_successful_paid_launches_queue_a_single_charge() {
        let b = &DELIGHTS_CABARET_VIP_BOOTHS[0];
        for (started, price, expected) in [(false, 150, None), (true, 0, None), (true, 150, Some(150))] {
            let mut ps = ClubPatronState::new();
            let booking = Booking {
                player: super::super::Performer { ped: 1, handle: 10 },
                dancer: super::super::Performer { ped: 2, handle: 20 },
                venue_idx: Some(1),
                price,
                target: PatronLaunchTarget {
                    label: b.label,
                    target: furniture::build_verified_club_booth_target(
                        b.seat_pos, b.floor_z, b.surface_z, b.heading_rad, b.seat_pos,
                    ),
                },
            };
            ps.pending_launch = Some(booking);
            ps.finish_launch(booking, started, 100);
            assert!(ps.pending_launch.is_none());
            assert_eq!(ps.scene_active, started);
            assert_eq!(ps.cooldown_until_ms > 100, started);
            assert_eq!(ps.charge.take().map(|charge| charge.price), expected);
            assert!(ps.charge.is_none());
        }
    }

    #[test]
    fn direct_vip_row_tracks_offer_price_and_lifetime() {
        let mut ps = ClubPatronState::new();
        ps.venue_idx = patron_venue_index(Some("Delights Cabaret"));
        assert_eq!(vip_prompt_label(ps.vip_prompt_price()), None);
        ps.offer_window_open = true;
        ps.prompt_wanted = true;
        assert_eq!(vip_prompt_label(ps.vip_prompt_price()).as_deref(), Some("Hold for Happy Ending (+$150)"));
        ps.offer_free = true;
        assert_eq!(vip_prompt_label(ps.vip_prompt_price()).as_deref(), Some("Hold for Happy Ending (Free)"));
        ps.pending_purchase = true;
        assert_eq!(ps.vip_prompt_price(), VIP_HIDDEN);
        ps.pending_purchase = false;
        ps.offer_window_open = false;
        assert_eq!(ps.vip_prompt_price(), VIP_HIDDEN);
        ps.venue_idx = patron_venue_index(Some("Jack of Hearts"));
        ps.offer_window_open = true;
        ps.offer_free = false;
        assert_eq!(ps.vip_prompt_price(), 0);
        ps.prompt_wanted = false;
        assert_eq!(ps.vip_prompt_price(), VIP_HIDDEN);
        ps.prompt_wanted = true;
        ps.venue_idx = patron_venue_index(Some("NINE1NINE"));
        assert_eq!(ps.vip_prompt_price(), 500);
        ps.offer_free = true;
        assert_eq!(ps.vip_prompt_price(), 0);
        patron_reset_session(&mut ps);
        assert_eq!(ps.vip_prompt_price(), VIP_HIDDEN);
    }

    #[test]
    fn joh_accept_requires_a_fresh_uninterrupted_hold() {
        let mut ps = ClubPatronState::new();
        ps.venue_idx = patron_venue_index(Some("Jack of Hearts"));
        let down = PatronInput { accept_pressed: true, accept_held: true, ..Default::default() };
        let held = PatronInput { accept_held: true, ..Default::default() };
        assert!(!ps.direct_accept(&down, 0));
        ps.prompt_wanted = true;
        assert!(!ps.direct_accept(&held, 1000));
        assert!(!ps.direct_accept(&down, 1100));
        assert!(!ps.direct_accept(&held, 1749));
        assert!(!ps.direct_accept(&PatronInput::default(), 1750));
        assert!(!ps.direct_accept(&held, 1900));
        assert!(!ps.direct_accept(&down, 2000));
        assert!(ps.direct_accept(&held, 2650));
        assert!(!ps.direct_accept(&held, 3400));
        ps.venue_idx = None;
        assert!(!ps.direct_accept(&down, 3500));
        assert!(!ps.direct_accept(&held, 4500));
    }

    #[test]
    fn delights_uses_the_last_public_position_for_jason_only() {
        let mut ps = ClubPatronState::new();
        let club = patron_venue_index(Some("Delights Cabaret"));
        let chair = Vec3::new(-6380.62, 3557.45, 7.72);
        let hall = Vec3::new(-6381.57, 3565.59, 7.72);
        let floor = Vec3::new(-6369.34, 3577.06, 7.72);
        let mut target = furniture::build_verified_club_booth_target(
            DELIGHTS_CABARET_VIP_BOOTHS[0].seat_pos, 7.12, 7.62, 0.0, chair,
        );
        let original = target.exit_spots.unwrap();
        ps.venue_idx = club;
        ps.track_public_floor(club, 1, hall, 0.0);
        assert!(!ps.set_encore_exit(1, &mut target));
        ps.track_public_floor(club, 1, Vec3::new(-6372.19, 3592.64, 7.72), 0.0);
        ps.track_public_floor(club, 1, floor, 1.2);
        patron_reset_session(&mut ps);
        ps.track_public_floor(None, 1, chair, 0.0);
        ps.track_public_floor(club, 1, chair, 0.0);
        ps.track_public_floor(club, 1, hall, 0.0);
        assert!(!ps.set_encore_exit(2, &mut target));
        assert!(ps.set_encore_exit(1, &mut target));
        assert_eq!(target.exit_spots, Some(((floor, 1.2), original.1)));
        ps.track_public_floor(None, 1, floor, 0.0);
        assert!(ps.floor_return.is_none());
        ps.track_public_floor(club, 1, floor, 0.0);
        ps.track_public_floor(patron_venue_index(Some("Jack of Hearts")), 1, chair, 0.0);
        assert!(ps.floor_return.is_none());
        ps.venue_idx = patron_venue_index(Some("Jack of Hearts"));
        target.exit_spots = Some(original);
        assert!(ps.set_encore_exit(1, &mut target));
        assert_eq!(target.exit_spots, Some(original));
    }

    #[test]
    fn timed_encore_accept_is_scoped_to_the_choice_and_respects_native_input() {
        for club in ["Delights Cabaret", "NINE1NINE"] {
            let mut ps = ClubPatronState::new();
            ps.venue_idx = patron_venue_index(Some(club));
            let down = PatronInput { accept_pressed: true, accept_held: true, ..Default::default() };
            let held = PatronInput { accept_held: true, ..Default::default() };
            let choice = PatronInput { native_choice: true, accept_held: true, ..Default::default() };
            ps.tip_count = 8;
            assert!(!ps.update_offer(false, 10));
            ps.offer_window_open = ps.update_offer(true, 20);
            ps.prompt_wanted = ps.offer_window_open;
            assert!(!ps.direct_accept(&down, 30));
            assert!(!ps.direct_accept(&choice, 680));
            assert!(!ps.direct_accept(&held, 690));
            assert!(!ps.direct_accept(&down, 700));
            assert!(ps.direct_accept(&held, 1350));
            assert!(!ps.direct_accept(&down, 1400));
            ps.offer_window_open = ps.update_offer(false, 1470);
            assert!(!ps.direct_accept(&held, 2050));
            ps.offer_window_open = true;
            assert!(!ps.direct_accept(&down, 2100));
            assert!(ps.direct_accept(&held, 2750));
        }
    }

    #[test]
    fn timed_hold_needs_a_fresh_confirmation_and_cannot_cross_dances() {
        for club in ["Delights Cabaret", "NINE1NINE"] {
            let mut ps = ClubPatronState::new();
            ps.venue_idx = patron_venue_index(Some(club));
            ps.offer_window_open = true;
            ps.prompt_wanted = true;
            ps.encore_choice = Some(crate::encore::Watcher::default());
            let down = PatronInput { accept_pressed: true, accept_held: true, ..Default::default() };
            let held = PatronInput { accept_held: true, ..Default::default() };
            let start = crate::now_ms() + 1000;
            ps.encore_choice.as_ref().unwrap().set_confirmation(start);
            assert!(!ps.direct_accept(&down, start));
            ps.encore_choice.as_ref().unwrap().set_confirmation(start + 600);
            assert!(!ps.direct_accept(&held, start + 650));
            ps.encore_choice.as_ref().unwrap().set_confirmation(0);
            assert!(!ps.direct_accept(&held, start + 700));
            assert_eq!(ps.vip_prompt_price(), VIP_HIDDEN);
            ps.encore_choice.as_ref().unwrap().set_confirmation(start + 800);
            assert!(!ps.direct_accept(&held, start + 800));
            assert!(!ps.direct_accept(&down, start + 900));
            ps.encore_choice.as_ref().unwrap().set_confirmation(start + 1550);
            assert!(ps.direct_accept(&held, start + 1550));
        }
    }

    #[test]
    fn expired_or_declined_booking_cannot_launch_or_charge() {
        let mut ps = ClubPatronState::new();
        ps.venue_idx = patron_venue_index(Some("Delights Cabaret"));
        let b = &DELIGHTS_CABARET_VIP_BOOTHS[0];
        let booking = Booking {
            player: super::super::Performer { ped: 1, handle: 10 },
            dancer: super::super::Performer { ped: 2, handle: 20 },
            venue_idx: ps.venue_idx,
            price: 150,
            target: PatronLaunchTarget {
                label: b.label,
                target: furniture::build_verified_club_booth_target(
                    b.seat_pos, b.floor_z, b.surface_z, b.heading_rad, b.seat_pos,
                ),
            },
        };
        for (live, native_choice) in [(false, false), (true, true), (true, false)] {
            ps.offer_window_open = live;
            ps.pending_launch = Some(booking);
            let input = PatronInput { native_choice, ..Default::default() };
            assert_eq!(ps.take_live_booking(&input).is_some(), live && !native_choice);
            assert!(ps.pending_launch.is_none());
            assert!(ps.charge.is_none());
        }
    }

    #[test]
    fn seat_request_expires_on_acceptance_or_dance_change() {
        let mut ps = ClubPatronState::new();
        ps.venue_idx = patron_venue_index(Some("NINE1NINE"));
        ps.dancer_ped = 1;
        ps.dance_started_ms = 100;
        assert!(!ps.needs_seat());
        ps.offer_window_open = true;
        assert!(ps.needs_seat());
        let request = ps.session_key();
        ps.pending_purchase = true;
        assert!(!ps.needs_seat());
        ps.pending_purchase = false;
        ps.dancer_ped = 2;
        assert_ne!(ps.session_key(), request);
        ps.dancer_ped = 1;
        ps.dance_started_ms += 1;
        assert_ne!(ps.session_key(), request);
        patron_reset_session(&mut ps);
        assert!(!ps.needs_seat());
        assert_ne!(ps.session_key(), request);
    }

    #[test]
    fn public_npcs_cannot_start_dances_or_suppress_flirt() {
        let nine = Some("NINE1NINE");
        let idx = patron_venue_index(nine);
        for pos in [
            Vec3::new(-674.39, 473.52, 3.66),
            Vec3::new(-674.07, 471.33, 3.66),
            Vec3::new(-673.93, 471.17, 3.66),
            Vec3::new(-671.88, 506.68, 5.46),
            Vec3::new(-670.38, 506.18, 6.54),
        ] {
            assert!(!patron_can_scan(idx, nine, pos));
        }
        assert!(patron_can_scan(idx, nine, NINE_ONE_NINE_VIP_BOOTHS[0].seat_pos));
        let del = Some("Delights Cabaret");
        let idx = patron_venue_index(del);
        assert!(!patron_can_scan(idx, del, Vec3::new(-6368.74, 3576.08, 7.72)));
        assert!(!patron_can_scan(idx, del, Vec3::new(-6381.72, 3565.14, 7.71)));
        assert!(patron_can_scan(idx, del, Vec3::new(-6380.62, 3557.45, 7.72)));
    }

    #[test]
    fn nine1nine_hold_keeps_the_last_public_level_through_the_booth_transition() {
        let nine = patron_venue_index(Some("NINE1NINE"));
        let venue = &PATRON_VENUES[nine.unwrap()];
        let entrance = Vec3::new(-674.39, 473.52, 3.66);
        let balcony = Vec3::new(-673.697, 501.182, 7.659);
        let seat = Vec3::new(-672.2175, 507.5166, 7.655508);
        let doorway = Vec3::new(-672.5, 503.5, 7.66);
        let booth = &venue.vip_booths[0];
        assert!(!venue.on_public_floor(Vec3::new(-679.38, 497.18, 5.46)));
        assert!(!venue.on_public_floor(Vec3::new(-678.91833, 465.9443, 5.878949)));
        assert!(!venue.on_public_floor(doorway));
        assert!(!venue.on_public_floor(seat));
        for upstairs in [false, true] {
            let mut ps = ClubPatronState::new();
            ps.venue_idx = nine;
            ps.track_public_floor(nine, 1, entrance, 0.4);
            let expected = if upstairs {
                ps.track_public_floor(nine, 1, balcony, 1.3);
                (balcony, 1.3)
            } else {
                (entrance, 0.4)
            };
            ps.track_public_floor(nine, 1, doorway, 1.8);
            ps.track_public_floor(None, 1, doorway, 1.8);
            ps.track_public_floor(nine, 1, seat, 2.2);
            patron_reset_session(&mut ps);
            ps.session_active = true;
            ps.tip_count = 6;
            ps.offer_free = ps.tip_count >= PATRON_TIPS_FOR_OFFER;
            ps.offer_window_open = ps.update_offer(true, 1000);
            ps.prompt_wanted = ps.offer_window_open;
            assert_eq!(ps.vip_prompt_price(), 0);
            let down = PatronInput { accept_pressed: true, accept_held: true, ..Default::default() };
            let held = PatronInput { accept_held: true, ..Default::default() };
            assert!(!ps.direct_accept(&down, 1000));
            assert!(ps.direct_accept(&held, 1650));
            let mut target = furniture::build_verified_club_booth_target(
                booth.seat_pos, booth.floor_z, booth.surface_z, booth.heading_rad, seat,
            );
            assert!(ps.set_encore_exit(1, &mut target));
            assert_eq!(target.exit_spots.unwrap().0, expected);
            ps.track_public_floor(None, 1, entrance, 0.0);
            assert!(!ps.set_encore_exit(1, &mut target));
        }
    }

    #[test]
    fn nine1nine_returns_to_its_own_floor_and_preserves_the_dancer_exit() {
        let mut ps = ClubPatronState::new();
        let nine = patron_venue_index(Some("NINE1NINE"));
        let delights = patron_venue_index(Some("Delights Cabaret"));
        let venue = &PATRON_VENUES[nine.unwrap()];
        let booth = &venue.vip_booths[0];
        let floor = Vec3::new(-673.697, 501.182, 7.659);
        let mut target = furniture::build_verified_club_booth_target(
            booth.seat_pos, booth.floor_z, booth.surface_z, booth.heading_rad, booth.seat_pos,
        );
        let original = target.exit_spots.unwrap();
        ps.venue_idx = nine;
        ps.track_public_floor(delights, 1, Vec3::new(-6369.34, 3577.06, 7.72), 0.0);
        assert!(!ps.set_encore_exit(1, &mut target));
        ps.track_public_floor(nine, 1, booth.seat_pos, 0.0);
        assert!(ps.floor_return.is_none());
        ps.track_public_floor(nine, 1, floor, 1.3);
        ps.track_public_floor(nine, 1, Vec3::new(-679.38, 497.18, 5.74), 0.0);
        ps.track_public_floor(nine, 1, booth.seat_pos, 0.0);
        patron_reset_session(&mut ps);
        assert!(!ps.set_encore_exit(2, &mut target));
        assert!(ps.set_encore_exit(1, &mut target));
        assert_eq!(target.exit_spots, Some(((floor, 1.3), original.1)));
        assert_eq!(patron_offer_price_usd(3, venue), 500);
        assert_eq!(patron_offer_price_usd(4, venue), 0);
        ps.track_public_floor(delights, 1, booth.seat_pos, 0.0);
        assert!(ps.floor_return.is_none());
    }

    #[test]
    fn joh_offer_is_latched_until_session_reset() {
        let mut ps = ClubPatronState::new();
        ps.venue_idx = patron_venue_index(Some("Jack of Hearts"));
        let venue = &PATRON_VENUES[ps.venue_idx.unwrap()];
        assert!(venue.in_vip_booth(Vec3::new(-683.29, 1230.32, 6.65)));
        assert!(!venue.in_vip_booth(Vec3::new(-683.29, 1230.32, 3.65)));
        assert!(patron_dancer_score(1.95, None, true).is_some());
        assert!(!ps.update_offer(true, 0));
        ps.offer_window_open = true;
        assert!(ps.update_offer(false, 600));
        patron_reset_session(&mut ps);
        assert!(!ps.update_offer(false, 0));
        ps.venue_idx = patron_venue_index(Some("Delights Cabaret"));
        assert!(!ps.update_offer(false, 600));
        assert!(ps.update_offer(true, 600));
    }

    #[test]
    fn patron_happy_ending_detection_prefers_staff_dancers_and_booth_zones() {
        let joh = &PATRON_VENUES[0];
        assert_eq!(joh.upsell_bonus_usd, 250);
        assert_eq!(PATRON_HAPPY_ENDING_FREE_LABEL, "Accept FREE Happy Ending");
        assert_eq!(PATRON_TIPS_FOR_OFFER, 4);
        assert_eq!(patron_offer_price_usd(0, joh), 250);
        assert_eq!(patron_offer_price_usd(3, joh), 250);
        assert_eq!(patron_offer_price_usd(4, joh), 0);
        assert_eq!(patron_offer_price_usd(9, joh), 0);
        assert_eq!(patron_offer_label(3, joh), "Accept Happy Ending (+$250)");
        assert_eq!(patron_offer_label(3, &PATRON_VENUES[1]), "Accept Happy Ending (+$150)");
        assert_eq!(patron_offer_label(3, &PATRON_VENUES[2]), "Accept Happy Ending (+$500)");
        assert_eq!(patron_offer_label(4, joh), PATRON_HAPPY_ENDING_FREE_LABEL);
        assert!(patron_tip_counts_as_tip(1));
        assert!(patron_tip_counts_as_tip(250));
        assert!(patron_tip_counts_as_tip(500));
        assert!(!patron_tip_counts_as_tip(0));
        assert!(!patron_tip_counts_as_tip(-20));
        assert!(!patron_tip_counts_as_tip(501));
        let b1 = &joh.vip_booths[0];
        let b2 = &joh.vip_booths[1];
        let c1 = patron_booth_center(b1);
        let c2 = patron_booth_center(b2);
        assert!(c1.dist_2d(c2) > 6.0);
        assert!(patron_player_in_booth(b1, c1));
        assert!(!patron_player_in_booth(b1, c2));
        assert!(patron_player_in_booth(b1, Vec3::new(c1.x, c1.y, c1.z + 0.8)));
        assert!(!patron_player_in_booth(b1, Vec3::new(c1.x, c1.y, c1.z - 2.0)));
        assert!(patron_dancer_score(2.4, Some(0xabc), false).is_some());
        assert!(patron_dancer_score(2.4, None, false).is_none());
        assert!(patron_dancer_score(1.5, None, false).is_some());
        assert!(patron_dancer_score(0.1, Some(1), false).is_none());
        assert!(patron_dancer_score(3.5, Some(1), false).is_none());
        assert!(patron_is_encore_prompt_text("Encore"));
        assert!(patron_is_encore_prompt_text("Private Dance Encore"));
        assert!(patron_is_encore_prompt_text("[Y] ENCORE"));
        assert!(!patron_is_encore_prompt_text("Accept FREE Happy Ending"));
        assert!(!patron_is_encore_prompt_text("Flirt"));
        assert!(patron_is_strip_club_name(Some("Jack of Hearts")));
        assert!(patron_is_strip_club_name(Some("Delights Cabaret")));
        assert!(patron_is_strip_club_name(Some("Vice Strip Club")));
        assert!(patron_is_strip_club_name(Some("NINE1NINE")));
        assert!(!patron_is_strip_club_name(Some("The Vault")));
        assert!(!patron_is_strip_club_name(None));
        assert_eq!(PATRON_VENUES.len(), 3);
        for (i, name) in ["Jack of Hearts", "Delights Cabaret", "NINE1NINE"].iter().enumerate() {
            assert_eq!(patron_venue_index(Some(name)), Some(i));
            assert_eq!(patron_offer_price_usd(3, &PATRON_VENUES[i]), [250, 150, 500][i]);
            assert_eq!(patron_offer_price_usd(4, &PATRON_VENUES[i]), 0);
        }
        assert_eq!(PATRON_VENUES[1].name, "Delights Cabaret");
        assert_eq!(PATRON_VENUES[2].name, "NINE1NINE");
    }
}
