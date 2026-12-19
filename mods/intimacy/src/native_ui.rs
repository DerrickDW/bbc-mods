//! 100% Native in-game In-Game Choice Dialog (`FeedsRoot.ModalDialogFeed`, Channel 7).
//!
//! Uses the game's own `modal_dialogue_template` (`11f05000_bin.dat`):
//! - `ModalItemCtor` (`0x14237F610`), `PostModalDialog` (`0x14225CCB0`), `DismissFeedItem` (`0x14225D290`).
//! - Labels served natively through `bbc_mods::pause_entries::set_label` (`0xBEBE_5000..0xBEBE_5004`).
//! - Input handled natively by the game's own `uiScreenHotkeyBehavior` (`AcceptButton`, `OptionButton`,
//!   `BackButton`), which automatically displays Keyboard key caps / Xbox glyphs / PlayStation glyphs
//!   via `larp-game::prompts` and works seamlessly on Keyboard+Mouse AND Controller.
//! - Button events observed cleanly via `UIEventBus::Dispatch` (`0x14224CD60`, channel `0` =
//!   `UI_EVENT_CHANNEL_FEED`, `FeedAccept` / `FeedOption` / `FeedBack`).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::rva::{is_valid_ptr, rd};

pub static ORIG_UI_EVENT_DISPATCH: AtomicUsize = AtomicUsize::new(0);

// Disjoint custom label hashes (`native_screen` 0xBEBE_0xxx, `undress` 1xxx, `radio` 2xxx, `wardrobe` 3xxx-4xxx).
pub const TXT_KITCHEN_TITLE: u32 = 0xBEBE_5000;
pub const TXT_KITCHEN_BODY: u32 = 0xBEBE_5001;
pub const TXT_CHOICE_BIKINI: u32 = 0xBEBE_5002;
pub const TXT_CHOICE_NUDE: u32 = 0xBEBE_5003;
pub const TXT_CHOICE_DECLINE: u32 = 0xBEBE_5004;
pub const TXT_CRIB_BODY: u32 = 0xBEBE_5005;
pub const TXT_ESCORT_TITLE: u32 = 0xBEBE_5006;
pub const TXT_ESCORT_BODY: u32 = 0xBEBE_5007;
pub const TXT_CHOICE_KEEP_OUTFIT: u32 = 0xBEBE_5008;
pub const TXT_CHOICE_KEEP_OUTFITS_MALE: u32 = 0xBEBE_5009;
pub const TXT_STREET_TITLE: u32 = 0xBEBE_500A;
pub const TXT_STREET_BODY: u32 = 0xBEBE_500B;
pub const TXT_STREET_KEEP_OUTFIT: u32 = 0xBEBE_500C;
pub const TXT_STREET_NAKED: u32 = 0xBEBE_500D;
pub const TXT_STREET_DECLINE: u32 = 0xBEBE_500E;
pub const TXT_FLIRT_TITLE: u32 = 0xBEBE_5010;
pub const TXT_FLIRT_BODY: u32 = 0xBEBE_5011;
pub const TXT_FLIRT_SMOOTH: u32 = 0xBEBE_5012;
pub const TXT_FLIRT_BOLD: u32 = 0xBEBE_5013;
pub const TXT_FLIRT_BACK: u32 = 0xBEBE_5014;
pub const TXT_CLUB_CLOCKIN_TITLE: u32 = 0xBEBE_5020;
pub const TXT_CLUB_CLOCKIN_BODY: u32 = 0xBEBE_5021;
pub const TXT_CLUB_CLOCKIN_LINGERIE: u32 = 0xBEBE_5022;
pub const TXT_CLUB_CLOCKIN_KEEP: u32 = 0xBEBE_5023;
pub const TXT_CLUB_CLOCKIN_CANCEL: u32 = 0xBEBE_5024;
pub const TXT_CLUB_OFFER_TITLE: u32 = 0xBEBE_5025;
pub const TXT_CLUB_OFFER_BODY: u32 = 0xBEBE_5026;
pub const TXT_CLUB_OFFER_LAP: u32 = 0xBEBE_5027;
pub const TXT_CLUB_OFFER_VIP: u32 = 0xBEBE_5028;
pub const TXT_CLUB_OFFER_CANCEL: u32 = 0xBEBE_5029;
pub const TXT_CLUB_UPSELL_TITLE: u32 = 0xBEBE_502A;
pub const TXT_CLUB_UPSELL_BODY: u32 = 0xBEBE_502B;
pub const TXT_CLUB_UPSELL_HAPPY: u32 = 0xBEBE_502C;
pub const TXT_CLUB_UPSELL_STRIP: u32 = 0xBEBE_502D;
pub const TXT_CLUB_UPSELL_CANCEL: u32 = 0xBEBE_502E;
pub const TXT_LUCIA_LISTING_TITLE: u32 = 0xBEBE_5030;
pub const TXT_LUCIA_LISTING_BODY: u32 = 0xBEBE_5031;
pub const TXT_LUCIA_LISTING_STD: u32 = 0xBEBE_5032;
pub const TXT_LUCIA_LISTING_VIP: u32 = 0xBEBE_5033;
pub const TXT_LUCIA_LISTING_PAUSE: u32 = 0xBEBE_5034;
pub const TXT_INCALL_COUCH_TITLE: u32 = 0xBEBE_5035;
pub const TXT_INCALL_COUCH_BODY: u32 = 0xBEBE_5036;
pub const TXT_INCALL_COUCH_LAP: u32 = 0xBEBE_5037;
pub const TXT_INCALL_COUCH_VIP: u32 = 0xBEBE_5038;
pub const TXT_INCALL_COUCH_CANCEL: u32 = 0xBEBE_5039;
pub const TXT_INCALL_STAND_TITLE: u32 = 0xBEBE_5040;
pub const TXT_INCALL_STAND_BODY: u32 = 0xBEBE_5041;
pub const TXT_INCALL_STAND_DANCE: u32 = 0xBEBE_5042;
pub const TXT_INCALL_STAND_VIP: u32 = 0xBEBE_5043;
pub const TXT_INCALL_STAND_CANCEL: u32 = 0xBEBE_5044;

// Verified `UI_EVENT_CHANNEL_FEED` (`channel == 0`) button event hashes (`0x1427E6650`, `0x1428B9857`).
const UI_CHANNEL_FEED: u32 = 0;
const HASH_FEED_ACCEPT: u32 = 0x9840_1679; // joaat("feedaccept") -> AcceptButton (A / Cross / Enter)
const HASH_FEED_OPTION: u32 = 0x13AC_F073; // joaat("feedoption") -> OptionButton (X / Square / X)
const HASH_FEED_BACK: u32 = 0xE925_4527;   // joaat("feedback")   -> BackButton   (B / Circle / Backspace)

const CHOICE_NONE: u8 = 0;
const CHOICE_BIKINI: u8 = 1;
const CHOICE_NUDE: u8 = 2;
const CHOICE_DECLINE: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitchenChoice {
    Bikini,
    Nude,
    Decline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlirtApproach {
    Smooth,
    Bold,
    WalkAway,
}

const MODAL_KIND_CRIB: u8 = 0;
const MODAL_KIND_MISSION: u8 = 1;
const MODAL_KIND_STREET: u8 = 2;
const MODAL_KIND_FLIRT: u8 = 3;
const MODAL_KIND_CLUB_CLOCKIN: u8 = 4;
const MODAL_KIND_CLUB_OFFER: u8 = 5;
const MODAL_KIND_CLUB_UPSELL: u8 = 6;
const MODAL_KIND_LUCIA_LISTING: u8 = 7;
const MODAL_KIND_INCALL_COUCH: u8 = 8;
const MODAL_KIND_INCALL_STANDING: u8 = 9;

static MODAL_HANDLE: AtomicU32 = AtomicU32::new(0);
static MODAL_PENDING_OPEN: AtomicBool = AtomicBool::new(false);
static MODAL_FROM_MISSION: AtomicBool = AtomicBool::new(false);
static MODAL_KIND: AtomicU8 = AtomicU8::new(MODAL_KIND_CRIB);
static PENDING_CHOICE: AtomicU8 = AtomicU8::new(CHOICE_NONE);

/// Registers all native text labels for the Mandy kitchen choice modal via `bbc-mods`'s text lookup hook.
pub fn register_labels() {
    bbc_mods::pause_entries::set_label(TXT_KITCHEN_TITLE, Some(c"曼迪"));
    bbc_mods::pause_entries::set_label(
        TXT_KITCHEN_BODY,
        Some(c"Mandy 在厨房打开雪茄盒，凑近了你。你想怎么和她共度时光？"),
    );
    bbc_mods::pause_entries::set_label(
        TXT_CRIB_BODY,
        Some(c"Mandy 在你住处凑近了你。你想怎么和她共度时光？"),
    );
    bbc_mods::pause_entries::set_label(TXT_CHOICE_BIKINI, Some(c"做爱（她的比基尼）"));
    bbc_mods::pause_entries::set_label(TXT_CHOICE_KEEP_OUTFIT, Some(c"做爱（她的服装）"));
    bbc_mods::pause_entries::set_label(TXT_CHOICE_KEEP_OUTFITS_MALE, Some(c"做爱（保留服装）"));
    bbc_mods::pause_entries::set_label(TXT_CHOICE_NUDE, Some(c"做爱（完全裸体）"));
    bbc_mods::pause_entries::set_label(TXT_CHOICE_DECLINE, Some(c"暂不"));
    bbc_mods::pause_entries::set_label(TXT_ESCORT_TITLE, Some(c"FAPPAGES"));
    bbc_mods::pause_entries::set_label(
        TXT_ESCORT_BODY,
        Some(c"她在你住处凑近了你。你想怎么和她共度时光？"),
    );
    bbc_mods::pause_entries::set_label(TXT_STREET_TITLE, Some(c"街头客户"));
    bbc_mods::pause_entries::set_label(
        TXT_STREET_BODY,
        Some(c"司机摇下车窗，问你能提供什么服务。报个价吧："),
    );
    bbc_mods::pause_entries::set_label(TXT_STREET_KEEP_OUTFIT, Some(c"车内服务（保留衣着）- $200"));
    bbc_mods::pause_entries::set_label(TXT_STREET_NAKED, Some(c"车内服务（裸体）- $350"));
    bbc_mods::pause_entries::set_label(TXT_STREET_DECLINE, Some(c"挥手赶他走"));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_TITLE, Some(c"调情"));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_BODY, Some(c"她引起了你的注意。你打算怎么出手？"));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_SMOOTH, Some(c"温柔调情（更稳妥）"));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_BOLD, Some(c"大胆邀约回家（更冒险）"));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_BACK, Some(c"走开"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_CLOCKIN_TITLE, Some(c"THE JACK OF HEARTS"));
    bbc_mods::pause_entries::set_label(
        TXT_CLUB_CLOCKIN_BODY,
        Some(c"准备好打卡开始你的脱衣舞班次了吗？选择你的舞台服装："),
    );
    bbc_mods::pause_entries::set_label(TXT_CLUB_CLOCKIN_LINGERIE, Some(c"打卡上班（舞台内衣）"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_CLOCKIN_KEEP, Some(c"打卡上班（保留当前服装）"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_CLOCKIN_CANCEL, Some(c"暂不"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_TITLE, Some(c"私人舞蹈"));
    bbc_mods::pause_entries::set_label(
        TXT_CLUB_OFFER_BODY,
        Some(c"要邀请这位客人去 VIP 包厢吗？报出你的报价："),
    );
    bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_LAP, Some(c"标准大腿舞 - $150"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_VIP, Some(c"VIP 特殊服务 - $400"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_CANCEL, Some(c"算了"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_TITLE, Some(c"VIP 包厢"));
    bbc_mods::pause_entries::set_label(
        TXT_CLUB_UPSELL_BODY,
        Some(c"他已经被你的舞蹈迷住了。要就在 VIP 包厢里更进一步吗？"),
    );
    bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_HAPPY, Some(c"提供特殊服务（+$250）"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_STRIP, Some(c"脱衣 / 诱惑一层"));
    bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_CANCEL, Some(c"继续跳舞"));
    bbc_mods::pause_entries::set_label(TXT_LUCIA_LISTING_TITLE, Some(c"FAPPAGES — 我的陪侍广告"));
    bbc_mods::pause_entries::set_label(
        TXT_LUCIA_LISTING_BODY,
        Some(c"在 Fappages 上管理你的 Lucia 到店服务广告。客户会发消息预约公寓私人钢管舞秀、沙发大腿舞以及完整的 VIP 场次。"),
    );
    bbc_mods::pause_entries::set_label(
        TXT_LUCIA_LISTING_STD,
        Some(c"上线接单 — 标准价（$250-$450）"),
    );
    bbc_mods::pause_entries::set_label(
        TXT_LUCIA_LISTING_VIP,
        Some(c"上线接单 — VIP 价（$400-$750）"),
    );
    bbc_mods::pause_entries::set_label(TXT_LUCIA_LISTING_PAUSE, Some(c"暂停我的广告（离线）"));
    bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_TITLE, Some(c"公寓客户"));
    bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_CANCEL, Some(c"暂不"));
    bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_TITLE, Some(c"公寓客户"));
    bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_CANCEL, Some(c"暂不"));
}

/// Maps a `UI_EVENT_CHANNEL_FEED` hash payload to a `KitchenChoice`.
#[inline]
pub(crate) fn map_feed_event_hash(hash: u32) -> Option<KitchenChoice> {
    match hash {
        HASH_FEED_ACCEPT => Some(KitchenChoice::Bikini),
        HASH_FEED_OPTION => Some(KitchenChoice::Nude),
        HASH_FEED_BACK => Some(KitchenChoice::Decline),
        _ => None,
    }
}

/// Returns true if our native kitchen choice modal is currently open or queued to open.
pub fn is_modal_open() -> bool {
    MODAL_HANDLE.load(Ordering::Acquire) != 0 || MODAL_PENDING_OPEN.load(Ordering::Acquire)
}

/// Queues opening the game's native Modal Choice Dialog on the next script-thread pump.
pub fn open_kitchen_choice_modal(from_mission: bool) {
    if is_modal_open() {
        return;
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(from_mission, Ordering::Release);
    MODAL_KIND.store(if from_mission { MODAL_KIND_MISSION } else { MODAL_KIND_CRIB }, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_KITCHEN_TITLE,
        TXT_KITCHEN_BODY,
        TXT_CHOICE_BIKINI,
        TXT_CHOICE_NUDE,
        TXT_CHOICE_DECLINE,
    );
    tracing::info!("intimacy: queued native in-game modal choice dialog (from_mission={from_mission})");
}

/// Queues opening the game's native Modal Choice Dialog for any companion safehouse hangout (`from_mission = false`).
pub fn open_companion_crib_choice_modal(display_name: &str, is_mandy: bool, is_male_partner: bool) {
    if is_mandy {
        open_crib_choice_modal();
        return;
    }
    if is_modal_open() {
        return;
    }
    if let Ok(title) = std::ffi::CString::new(display_name.to_uppercase()) {
        bbc_mods::pause_entries::set_label(TXT_ESCORT_TITLE, Some(Box::leak(title.into_boxed_c_str())));
    }
    // `他` / `她` is the only interpolated piece of this sentence, so it is translated on its
    // own: the surrounding Chinese template is translated later by the host text-lookup hook
    // (`translate_ptr`), which keeps the interpolated pronoun verbatim.
    let pronoun = if is_male_partner {
        bbc_mods::lang::tr("他")
    } else {
        bbc_mods::lang::tr("她")
    };
    if let Ok(body) = std::ffi::CString::new(format!(
        "{display_name} 在你住处凑近了你。你想怎么和{}共度时光？",
        pronoun.as_ref()
    )) {
        bbc_mods::pause_entries::set_label(TXT_ESCORT_BODY, Some(Box::leak(body.into_boxed_c_str())));
    }
    let accept_lbl = if is_male_partner { TXT_CHOICE_KEEP_OUTFITS_MALE } else { TXT_CHOICE_KEEP_OUTFIT };
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_CRIB, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_ESCORT_TITLE,
        TXT_ESCORT_BODY,
        accept_lbl,
        TXT_CHOICE_NUDE,
        TXT_CHOICE_DECLINE,
    );
    tracing::info!(
        "intimacy: queued native in-game companion crib modal choice dialog ({display_name}, male={is_male_partner})"
    );
}

/// Queues opening the game's native Modal Choice Dialog for Street Escort client negotiation.
pub fn open_street_escort_modal(keep_outfit_usd: u32, naked_usd: u32) {
    if is_modal_open() {
        return;
    }
    if let Ok(a) = std::ffi::CString::new(format!("车内服务（保留衣着）- ${keep_outfit_usd}")) {
        bbc_mods::pause_entries::set_label(TXT_STREET_KEEP_OUTFIT, Some(Box::leak(a.into_boxed_c_str())));
    }
    if let Ok(o) = std::ffi::CString::new(format!("车内服务（裸体）- ${naked_usd}")) {
        bbc_mods::pause_entries::set_label(TXT_STREET_NAKED, Some(Box::leak(o.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_STREET, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_STREET_TITLE,
        TXT_STREET_BODY,
        TXT_STREET_KEEP_OUTFIT,
        TXT_STREET_NAKED,
        TXT_STREET_DECLINE,
    );
    tracing::info!(
        "intimacy: queued native in-game street escort negotiation modal (${keep_outfit_usd} / ${naked_usd})"
    );
}

/// Queues opening the game's native Modal Choice Dialog for Jason's Club or Street Flirt interaction.
pub fn open_flirt_choice_modal(is_club: bool, club_name: Option<&str>) {
    if is_modal_open() {
        return;
    }
    let title_cstr: &'static std::ffi::CStr = match (is_club, club_name) {
        (true, Some("Jack of Hearts")) => c"JACK OF HEARTS",
        (true, Some("Delights Cabaret")) => c"DELIGHTS CABARET",
        (true, Some("NINE1NINE")) => c"NINE1NINE",
        (true, Some("The Vault")) => c"THE VAULT",
        (true, Some("Doigt d'Or")) => c"DOIGT D'OR",
        (true, Some("Malibu Club")) => c"MALIBU CLUB",
        (true, Some("Vice Strip Club")) => c"VICE STRIP CLUB",
        (true, Some("Shore Club")) => c"SHORE CLUB",
        (true, Some("The Rusty Anchor")) => c"THE RUSTY ANCHOR",
        (true, Some("Thirty Wolf")) => c"THIRTY WOLF",
        (true, Some("Jacob's Tavern")) => c"JACOB'S TAVERN",
        (true, _) => c"俱乐部调情",
        (false, _) => c"VICE CITY 调情",
    };
    let body_cstr: &'static std::ffi::CStr = if is_club {
        c"她隔着俱乐部的舞池与你对上眼。你打算怎么出招？"
    } else {
        c"你在街上与她对上眼。放手一搏吧："
    };
    let smooth_cstr: &'static std::ffi::CStr = if is_club {
        c"顺滑台词 — 请她喝一杯并约她出去"
    } else {
        c"顺滑夸赞 — 秀两句口才并邀她同行"
    };
    let bold_cstr: &'static std::ffi::CStr = if is_club {
        c"大胆出招 — 提出直接带她回家"
    } else {
        c"大胆出招 — 直接邀她去你家"
    };
    bbc_mods::pause_entries::set_label(TXT_FLIRT_TITLE, Some(title_cstr));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_BODY, Some(body_cstr));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_SMOOTH, Some(smooth_cstr));
    bbc_mods::pause_entries::set_label(TXT_FLIRT_BOLD, Some(bold_cstr));
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_FLIRT, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_FLIRT_TITLE,
        TXT_FLIRT_BODY,
        TXT_FLIRT_SMOOTH,
        TXT_FLIRT_BOLD,
        TXT_FLIRT_BACK,
    );
    tracing::info!("intimacy: queued native in-game flirt modal choice dialog (is_club={is_club}, club={club_name:?})");
}

/// Queues opening the game's native Modal Choice Dialog for clocking in at a strip club.
pub fn open_club_clockin_modal(club_name: &str) {
    if is_modal_open() {
        return;
    }
    if let Ok(t) = std::ffi::CString::new(club_name.to_uppercase()) {
        bbc_mods::pause_entries::set_label(TXT_CLUB_CLOCKIN_TITLE, Some(Box::leak(t.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_CLUB_CLOCKIN, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_CLUB_CLOCKIN_TITLE,
        TXT_CLUB_CLOCKIN_BODY,
        TXT_CLUB_CLOCKIN_LINGERIE,
        TXT_CLUB_CLOCKIN_KEEP,
        TXT_CLUB_CLOCKIN_CANCEL,
    );
    tracing::info!("intimacy[club]: queued native clock-in modal for '{club_name}'");
}

/// Queues opening the game's native Modal Choice Dialog for inviting a club patron to a VIP booth.
pub fn open_club_offer_modal(lap_usd: u32, vip_usd: u32) {
    if is_modal_open() {
        return;
    }
    if let Ok(a) = std::ffi::CString::new(format!("标准大腿舞 - ${lap_usd}")) {
        bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_LAP, Some(Box::leak(a.into_boxed_c_str())));
    }
    if let Ok(o) = std::ffi::CString::new(format!("VIP 特殊服务 - ${vip_usd}")) {
        bbc_mods::pause_entries::set_label(TXT_CLUB_OFFER_VIP, Some(Box::leak(o.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_CLUB_OFFER, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_CLUB_OFFER_TITLE,
        TXT_CLUB_OFFER_BODY,
        TXT_CLUB_OFFER_LAP,
        TXT_CLUB_OFFER_VIP,
        TXT_CLUB_OFFER_CANCEL,
    );
    tracing::info!("intimacy[club]: queued native private dance offer modal (${lap_usd} / ${vip_usd})");
}

/// Queues opening the game's native Modal Choice Dialog for mid-dance VIP Happy Ending upsell or strip.
pub fn open_club_upsell_modal(bonus_usd: u32, strip_label: &str) {
    if is_modal_open() {
        return;
    }
    if let Ok(a) = std::ffi::CString::new(format!("提供特殊服务（+${bonus_usd}）")) {
        bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_HAPPY, Some(Box::leak(a.into_boxed_c_str())));
    }
    if let Ok(o) = std::ffi::CString::new(strip_label) {
        bbc_mods::pause_entries::set_label(TXT_CLUB_UPSELL_STRIP, Some(Box::leak(o.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_CLUB_UPSELL, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_CLUB_UPSELL_TITLE,
        TXT_CLUB_UPSELL_BODY,
        TXT_CLUB_UPSELL_HAPPY,
        TXT_CLUB_UPSELL_STRIP,
        TXT_CLUB_UPSELL_CANCEL,
    );
    tracing::info!("intimacy[club]: queued native VIP booth upsell modal (+${bonus_usd}, strip='{strip_label}')");
}

/// Queues opening the native 3-choice modal to manage Lucia's own Fappages escort listing tier.
pub fn open_lucia_listing_modal(status_summary: &str) {
    if is_modal_open() {
        return;
    }
    if let Ok(b) = std::ffi::CString::new(format!(
        "Current status: {status_summary}. Choose your Fappages incall rates or pause incoming requests:"
    )) {
        bbc_mods::pause_entries::set_label(TXT_LUCIA_LISTING_BODY, Some(Box::leak(b.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_LUCIA_LISTING, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_LUCIA_LISTING_TITLE,
        TXT_LUCIA_LISTING_BODY,
        TXT_LUCIA_LISTING_STD,
        TXT_LUCIA_LISTING_VIP,
        TXT_LUCIA_LISTING_PAUSE,
    );
    tracing::info!("intimacy/fappages: queued native Lucia listing modal ({status_summary})");
}

/// Queues opening the native 3-choice modal when Lucia interacts with an apartment Couch/Chair
/// alongside a paying incall client (Private Lap Dance vs Full VIP Session).
pub fn open_incall_couch_modal(client_name: &str, rate_usd: u32, already_paid_base: bool, upsell_usd: u32) {
    if is_modal_open() {
        return;
    }
    if let Ok(t) = std::ffi::CString::new(client_name.to_uppercase()) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_TITLE, Some(Box::leak(t.into_boxed_c_str())));
    }
    if let Ok(b) = std::ffi::CString::new(format!(
        "{client_name} is ready on your couch. Give him a private lap dance or jump straight into a full VIP session:"
    )) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_BODY, Some(Box::leak(b.into_boxed_c_str())));
    }
    let lap_str = if already_paid_base {
        "Give Private Lap Dance (Bonus Show)".to_owned()
    } else {
        format!("Give Private Lap Dance (+${rate_usd})")
    };
    let vip_str = if already_paid_base {
        format!("Full VIP Session — VISF (+${upsell_usd} Upsell)")
    } else {
        format!("Full VIP Session — VISF (+${rate_usd})")
    };
    if let Ok(l) = std::ffi::CString::new(lap_str) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_LAP, Some(Box::leak(l.into_boxed_c_str())));
    }
    if let Ok(v) = std::ffi::CString::new(vip_str) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_COUCH_VIP, Some(Box::leak(v.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_INCALL_COUCH, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_INCALL_COUCH_TITLE,
        TXT_INCALL_COUCH_BODY,
        TXT_INCALL_COUCH_LAP,
        TXT_INCALL_COUCH_VIP,
        TXT_INCALL_COUCH_CANCEL,
    );
    tracing::info!(
        "intimacy[incall]: queued apartment couch modal for '{client_name}' (rate=${rate_usd}, paid_base={already_paid_base})"
    );
}

/// Queues opening the native 3-choice modal when Lucia interacts with a paying incall client on
/// foot in any apartment/house (Private Twerk & Strip Show vs Full VIP VISF Session — works with
/// or without a stripper pole!).
pub fn open_incall_standing_modal(client_name: &str, rate_usd: u32, already_paid_base: bool, upsell_usd: u32) {
    if is_modal_open() {
        return;
    }
    if let Ok(t) = std::ffi::CString::new(client_name.to_uppercase()) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_TITLE, Some(Box::leak(t.into_boxed_c_str())));
    }
    if let Ok(b) = std::ffi::CString::new(format!(
        "{client_name} is ready for a private show at your place. Twerk & strip for cash tips, or start a full VIP session:"
    )) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_BODY, Some(Box::leak(b.into_boxed_c_str())));
    }
    let dance_str = if already_paid_base {
        "Private Twerk & Strip Show (+3D Tips)".to_owned()
    } else {
        format!("Private Twerk & Strip Show (+${rate_usd} + Tips)")
    };
    let vip_str = if already_paid_base {
        format!("Full VIP Session — VISF (+${upsell_usd} Upsell)")
    } else {
        format!("Full VIP Session — VISF (+${rate_usd})")
    };
    if let Ok(d) = std::ffi::CString::new(dance_str) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_DANCE, Some(Box::leak(d.into_boxed_c_str())));
    }
    if let Ok(v) = std::ffi::CString::new(vip_str) {
        bbc_mods::pause_entries::set_label(TXT_INCALL_STAND_VIP, Some(Box::leak(v.into_boxed_c_str())));
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_INCALL_STANDING, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_INCALL_STAND_TITLE,
        TXT_INCALL_STAND_BODY,
        TXT_INCALL_STAND_DANCE,
        TXT_INCALL_STAND_VIP,
        TXT_INCALL_STAND_CANCEL,
    );
    tracing::info!(
        "intimacy[incall]: queued apartment standing show modal for '{client_name}' (rate=${rate_usd}, paid_base={already_paid_base})"
    );
}

/// Queues opening the game's native Modal Choice Dialog for Mandy's safehouse hangout (`from_mission = false`).
pub fn open_crib_choice_modal() {
    if is_modal_open() {
        return;
    }
    PENDING_CHOICE.store(CHOICE_NONE, Ordering::Release);
    MODAL_FROM_MISSION.store(false, Ordering::Release);
    MODAL_KIND.store(MODAL_KIND_CRIB, Ordering::Release);
    MODAL_PENDING_OPEN.store(true, Ordering::Release);
    crate::undress::request_open_modal(
        TXT_KITCHEN_TITLE,
        TXT_CRIB_BODY,
        TXT_CHOICE_BIKINI,
        TXT_CHOICE_NUDE,
        TXT_CHOICE_DECLINE,
    );
    tracing::info!("intimacy: queued native in-game crib hangout modal choice dialog");
}

/// Called by `undress.rs` on the script thread right after `post_modal_dialog_locked` returns.
pub(crate) fn on_modal_posted(handle: u32) {
    MODAL_PENDING_OPEN.store(false, Ordering::Release);
    if handle != 0 {
        MODAL_HANDLE.store(handle, Ordering::Release);
        tracing::info!("intimacy: native in-game modal choice dialog opened (handle={handle})");
        if MODAL_FROM_MISSION.load(Ordering::Acquire) {
            crate::mandy_sink::acquire_modal_pause_token();
        }
    } else {
        tracing::warn!("intimacy: post_modal_dialog_locked returned 0 (feed manager not ready)");
    }
}

/// Queues dismissing our native modal dialog cleanly if it is open and releases any Phase A pause token.
pub fn dismiss_kitchen_choice_modal() {
    MODAL_PENDING_OPEN.store(false, Ordering::Release);
    crate::mandy_sink::release_modal_pause_token();
    let handle = MODAL_HANDLE.swap(0, Ordering::AcqRel);
    if handle != 0 {
        crate::undress::request_dismiss_modal(handle);
        tracing::info!("intimacy: queued dismiss for native modal (handle={handle})");
    }
}

/// Takes any completed player choice from the native modal dialog: `(choice, from_mission)`.
/// Only consumes Mission/Crib choices (leaves StreetEscort, Flirt & StripClub choices for their own consumers).
pub fn take_choice() -> Option<(KitchenChoice, bool)> {
    let kind = MODAL_KIND.load(Ordering::Acquire);
    if kind != MODAL_KIND_CRIB && kind != MODAL_KIND_MISSION {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    let choice = match raw {
        CHOICE_BIKINI => KitchenChoice::Bikini,
        CHOICE_NUDE => KitchenChoice::Nude,
        CHOICE_DECLINE => KitchenChoice::Decline,
        _ => return None,
    };
    Some((choice, MODAL_FROM_MISSION.load(Ordering::Acquire)))
}

/// Takes any completed player choice from the native Club / Street Flirt modal dialog.
pub fn take_flirt_choice() -> Option<FlirtApproach> {
    if MODAL_KIND.load(Ordering::Acquire) != MODAL_KIND_FLIRT {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    match raw {
        CHOICE_BIKINI => Some(FlirtApproach::Smooth),
        CHOICE_NUDE => Some(FlirtApproach::Bold),
        CHOICE_DECLINE => Some(FlirtApproach::WalkAway),
        _ => None,
    }
}

fn take_choice_for_kind(expected_kind: u8) -> Option<KitchenChoice> {
    if MODAL_KIND.load(Ordering::Acquire) != expected_kind {
        return None;
    }
    let raw = PENDING_CHOICE.swap(CHOICE_NONE, Ordering::AcqRel);
    match raw {
        CHOICE_BIKINI => Some(KitchenChoice::Bikini),
        CHOICE_NUDE => Some(KitchenChoice::Nude),
        CHOICE_DECLINE => Some(KitchenChoice::Decline),
        _ => None,
    }
}

/// Takes any completed player choice from the native Street Escort negotiation modal.
pub fn take_street_escort_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_STREET)
}

/// Takes any completed player choice from the native Strip Club clock-in modal.
pub fn take_club_clockin_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_CLOCKIN)
}

/// Takes any completed player choice from the native Strip Club private-dance offer modal.
pub fn take_club_offer_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_OFFER)
}

/// Takes any completed player choice from the native Strip Club mid-dance VIP upsell modal.
pub fn take_club_upsell_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_CLUB_UPSELL)
}

/// Takes any completed player choice from Lucia's native Fappages listing tier modal.
pub fn take_lucia_listing_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_LUCIA_LISTING)
}

/// Takes any completed player choice from Lucia's apartment couch/chair paying-client modal.
pub fn take_incall_couch_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_INCALL_COUCH)
}

/// Takes any completed player choice from Lucia's apartment standing paying-client modal.
pub fn take_incall_standing_choice() -> Option<KitchenChoice> {
    take_choice_for_kind(MODAL_KIND_INCALL_STANDING)
}

/// Detour of `UIEventBus::Dispatch(bus, uiEvent*)` (`0x14224CD60`).
/// Intercepts `UI_EVENT_CHANNEL_FEED` (`channel == 0`) button events ONLY while our native kitchen
/// choice modal is open, records the chosen option, dismisses the modal cleanly, and swallows the
/// event so no vanilla feed handler reacts to our custom modal.
pub extern "system" fn hook_ui_event_dispatch(bus: usize, event: usize) {
    if is_modal_open() && is_valid_ptr(event) {
        let channel = unsafe { rd::<u32>(event + 0x08) }.unwrap_or(u32::MAX);
        if channel == UI_CHANNEL_FEED {
            let data = unsafe { rd::<usize>(event + 0x18) }.unwrap_or(0);
            if is_valid_ptr(data) {
                let hash = unsafe { rd::<u32>(data + 0x08) }.unwrap_or(0);
                if let Some(choice) = map_feed_event_hash(hash) {
                    let code = match choice {
                        KitchenChoice::Bikini => CHOICE_BIKINI,
                        KitchenChoice::Nude => CHOICE_NUDE,
                        KitchenChoice::Decline => CHOICE_DECLINE,
                    };
                    PENDING_CHOICE.store(code, Ordering::Release);
                    dismiss_kitchen_choice_modal();
                    tracing::info!("intimacy: native modal choice received -> {choice:?} (hash={hash:#010x})");
                    return;
                }
            }
        }
    }

    let orig_addr = ORIG_UI_EVENT_DISPATCH.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: extern "system" fn(usize, usize) = unsafe { std::mem::transmute(orig_addr) };
        orig(bus, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_native_feed_event_hashes() {
        assert_eq!(map_feed_event_hash(HASH_FEED_ACCEPT), Some(KitchenChoice::Bikini));
        assert_eq!(map_feed_event_hash(HASH_FEED_OPTION), Some(KitchenChoice::Nude));
        assert_eq!(map_feed_event_hash(HASH_FEED_BACK), Some(KitchenChoice::Decline));
        assert_eq!(map_feed_event_hash(0xDEAD_BEEF), None);
    }
}
