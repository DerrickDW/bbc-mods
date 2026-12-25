//! Siren uses the native classifieds templates with its own immutable lists.
//! A roster index is local to Siren for its entire lifetime, including WhatUp!.
use super::*;
use std::ffi::CString;
use std::sync::OnceLock;

const DANCERS: usize = AD_COUNT;
const DATES: usize = crate::pester::PROFILE_COUNT;
const PEOPLE: usize = DANCERS + DATES;
const ROWS: usize = PEOPLE + 2;
const MEMBERS: usize = 4 + ROWS;
const ROOT: u32 = 0xBBC8_1000;
const TILE: u32 = ROOT + 1;
const FEED: u32 = ROOT + 2;
const FIELD: u32 = ROOT + 0x100;
const UID: u32 = ROOT + 0x200;
const NAME: u32 = ROOT + 0x300;
const TITLE: u32 = ROOT + 0x400;
const SUBTITLE: u32 = ROOT + 0x500;
const BODY: u32 = ROOT + 0x600;
const APP_LABEL: u32 = ROOT + 0x700;
const APP_ID: u32 = 0x5349_524E; // SIRN, separate from the stock Dating ID.
const ICON: u64 = 0xA846_CC4A_AF2D_03F0; // APP_ICON_DATING, native pink bee
const CHAT: i32 = 4000;
const MENU: u8 = 0;
const PAID: u8 = 1;
const FREE: u8 = 2;
const CLOSED: u8 = 3;
const LISTS: [(usize, usize); 3] = [(0, 2), (2, DANCERS), (2 + DANCERS, DATES)];

pub(crate) struct Profile {
    pub spec: CompanionSpec,
    pub portrait: u64,
    title: &'static CStr,
    sub: CString,
    body: CString,
    pub greeting: CString,
    pub invite: CString,
    pub sent: &'static CStr,
    pub home: &'static CStr,
    pub pickup: CString,
    pub again: &'static CStr,
}

// Keep the voice of the individual profile independent of Jason's dating copy.
const BIOS: [&str; PEOPLE] = [
    "Last song of the night is always mine. Tell me what you want to hear.",
    "You can call me Mona. If you pick the music, I get to pick the next song.",
    "I'm off the floor early tonight. Want to steal me away from the club?",
    "The heels stay on until I hear a song worth dancing barefoot to.",
    "I still get butterflies before a private show. Don't tell the girls.",
    "I take requests. Especially if you ask me in Spanish.",
    "I have an hour free after my set and a playlist I've been saving.",
    "I like a quiet room, a loud stereo and a woman who knows what she likes.",
    "Come get me after the last set. I'll bring the glitter.",
    "Downtown gets old fast. Let's have a little party of our own.",
    "I spot people all day. Tonight I want someone to catch me looking at her.",
    "Pilates at dawn, dancing after dark. I have a weakness for a crooked smile.",
    "Show me your favorite place to watch the city lights. I'll bring snacks.",
    "Salt in my hair, sand in the car. Want to stay out past sunset?",
    "I can get us into the pool party. I'd rather slip out the back with you.",
    "I spend all week on the water. Take me somewhere with a jukebox.",
    "My perfect date starts with iced coffee and ends with a missed alarm.",
    "I make a mean playlist. Let me have the aux for ten minutes.",
    "Race you to the corner. Loser buys the first round.",
    "I'll teach you the steps if you promise to lead the second dance.",
    "I can lift twice my weight and still get shy around pretty women.",
    "My next class got canceled. You free for a little trouble?",
    "I'm always in front of a camera. Let's leave our phones in the car.",
    "Looking for a girl who will split fries with me after leg day.",
    "I'll trade you a salsa lesson for a ride along the coast.",
    "I know a beach where you can still see the stars.",
    "I set the pace at work. Tonight you pick the destination.",
    "Sneakers over heels. Thrift stores over malls. Late nights over brunch.",
    "I collect old records and terrible jokes. Give me your worst one.",
    "Tell me about the scar and I'll tell you about the tattoo.",
    "I spend all night making plans for other people. Surprise me.",
    "The penthouse view is pretty. I'm hoping the company is prettier.",
    "Just wrapped a pool shoot. My hair is a mess and I feel fantastic.",
    "Off the clock. I'll make us something cold if you find the lime.",
    "Everyone knows me up on the roof. Let's go somewhere nobody does.",
    "My last track is playing. Come find me before the lights come on.",
    "I can tie six kinds of knots. Still can't tie a decent bikini bow.",
    "I saved the best cabana for two. Or we could get out of here.",
    "I design swimwear. Somehow I still borrow all my girlfriends' clothes.",
    "I know every pool in the city. Got a favorite I might have missed?",
    "I have sea legs and a terrible sense of direction. Pick me up?",
    "I can book any table in town. Tonight I just want takeout for two.",
    "My favorite moments never make it onto my feed.",
    "I'm done with the guest list. Tonight I only need one name.",
    "Studio all afternoon, club all night. Want to hear the demo?",
    "I've got a new verse stuck in my head. Give me a reason to change it.",
    "Best part of my job is knowing exactly when to leave the party.",
    "I can open champagne with a sword. Let's start with a soda.",
    "I know a little place by the water that stays open until dawn.",
    "No stage tonight. Just me, a change of shoes and a girl I like.",
    "I make a living turning heads. I like it when someone turns mine.",
    "My shift just ended. Tell me you're still up.",
    "I don't do small talk. What's the wildest thing you've done this week?",
    "I can fix your eyeliner in a moving car. Tested that one last night.",
    "I know the people at the door. We can skip the line or the whole club.",
    "I came for the music. I'm staying for a chance to meet you.",
    "Out of costume and in my favorite jeans. Where are we going?",
    "I dance under a spotlight. My favorite dates happen in the dark.",
    "One more birthday party and I'm going to scream. Take me for a drive.",
    "Last call is my favorite time of night. Everything gets honest.",
];

fn profiles() -> &'static [Profile; PEOPLE] {
    static PEOPLE_DATA: OnceLock<[Profile; PEOPLE]> = OnceLock::new();
    PEOPLE_DATA.get_or_init(|| std::array::from_fn(|i| {
        let paid = i < DANCERS;
        let (mut spec, portrait, title, line) = if paid {
            let ad = &FAPPAGES_ADS[i];
            (ad.to_companion_spec(i), ad.portrait_tex_id, ad.display_name_cstr,
             format!("{}  |  ${}",ad.club_name,ad.rate_usd))
        } else {
            let j = i-DANCERS;
            let p = &crate::pester::PESTER_PROFILES[j];
            (p.to_companion_spec(j), p.portrait_tex_id, p.card_name_cstr,
             p.occupation_cstr.to_string_lossy().into_owned())
        };
        spec.prompt_name_hash = NAME+i as u32;
        let (who,place,fee)=(spec.display_name,spec.pickup_area_name,spec.rate_usd);
        let (action, greeting, invite, sent, home, again) = if paid {
            ("Text to Book", format!("Hi Lucia, it's {who}. I'm free tonight. My rate is ${fee}. Shall I save you a spot?"),
             format!("Book {who} for ${fee}"), c"Sounds good. Let's book tonight.",
             c"Perfect. I'm on my way to your place.", c"Book again")
        } else {
            ("Invite for Free", format!("Hey Lucia, it's {who} from Siren. Want to meet up tonight?"),
             format!("Invite {who}"), c"I'd love to. Let's meet up.",
             c"Give me a few minutes. See you at yours!", c"Want to hang out again?")
        };
        Profile {
            spec, portrait, title, sub:CString::new(line).unwrap(),
            body:CString::new(format!("{}~n~~n~Meet me at {place} or invite me over from your place.~n~~n~~g~~INPUT_CELLPHONE_SELECT~ {action} on WhatUp!~s~",BIOS[i])).unwrap(),
            greeting:CString::new(greeting).unwrap(), invite:CString::new(invite).unwrap(),
            sent, home, again, pickup:CString::new(format!("Pick me up at {place}. See you soon!")).unwrap(),
        }
    }))
}

pub(crate) fn profile(slot: i32) -> Option<&'static Profile> {
    profiles().get(slot.checked_sub(CHAT)? as usize)
}
pub(crate) fn is_chat(slot: i32) -> bool {
    (CHAT..CHAT + PEOPLE as i32).contains(&slot)
}
pub(crate) fn is_guest(spec: &CompanionSpec) -> bool {
    (NAME..NAME + PEOPLE as u32).contains(&spec.prompt_name_hash)
}

pub(super) fn labels() {
    use bbc_mods::pause_entries::set_label;
    set_label(APP_LABEL, Some(c"Siren"));
    set_label(TITLE, Some(c"Dancers"));
    set_label(SUBTITLE, Some(c"Private bookings  |  $180 - $350"));
    set_label(TITLE + 1, Some(c"Dates"));
    set_label(SUBTITLE + 1, Some(c"Meet women nearby  |  Free"));
    for (i, p) in profiles().iter().enumerate() {
        let row = i as u32 + 2;
        let name = if i < DANCERS {
            FAPPAGES_ADS[i].display_name_cstr
        } else {
            crate::pester::PESTER_PROFILES[i - DANCERS].display_name_cstr
        };
        set_label(p.spec.prompt_name_hash, Some(name));
        set_label(TITLE + row, Some(p.title));
        set_label(SUBTITLE + row, Some(&p.sub));
        set_label(BODY + row, Some(&p.body));
    }
}

// All four views use the same registration, with three fixed-size lists.
// Once bound, no list changes address, length or row identity.
#[repr(C, align(8))]
struct Data {
    home: HomeTileData,
    feeds: [NewsAppData; 3],
    rows: [AdItemData; ROWS],
}
#[repr(C, packed)]
struct Blob {
    flags: u8,
    count: u16,
    offsets: [u16; MEMBERS],
    fields: [ParMemberStructData; MEMBERS],
}
const fn feed() -> NewsAppData {
    NewsAppData {
        enable_inputs: 1,
        _pad: [0; 3],
        back_prompt_text_label: TXT_FAPPAGES_BACK,
        details_header_text: 0,
        details_image_txn: 0,
        details_author_txn: 0,
        details_author_name: 0,
        details_body_text: 0,
        _pad2: 0,
        details_image_tiled_tex_id: 0,
        details_image_txd: 0,
        details_author_tiled_tex_id: ICON,
        details_author_txd: 0,
        articles_list: DynamicListStorage { raw: [0; 0x138] },
    }
}
static DATA: SyncCell<Data> = SyncCell::new(Data {
    home: HomeTileData {
        cellphone_app_id: APP_ID,
        is_app_enabled: 1,
        app_tiled_tex_id: ICON,
        notification_visible: 0,
        trigger_pulse_anim: 0,
        _pad: [0; 6],
    },
    feeds: [const { feed() }; 3],
    rows: [AdItemData {
        unique_id: 0,
        header_text: 0,
        author_name: 0,
        _pad: 0,
        image_tiled_tex_id: 0,
        author_tiled_tex_id: ICON,
    }; ROWS],
});
static BLOB: SyncCell<Blob> = SyncCell::new(Blob {
    flags: 0,
    count: MEMBERS as u16,
    offsets: [0; MEMBERS],
    fields: [ParMemberStructData::new_embedded(0); MEMBERS],
});
static PAR: SyncCell<ParStructureStaticData<MEMBERS>> = SyncCell::new(ParStructureStaticData {
    par_struct: 0,
    blob_ptr: 0,
    struct_name_hash: ROOT,
    struct_size: size_of::<Data>() as u32,
    flags: 0x0180,
    member_offsets: [0; MEMBERS],
});
static NODE: SyncCell<SharedPtr16> = SyncCell::new(SharedPtr16 { ptr: 0, ctrl: 0 });
static READY: OnceLock<bool> = OnceLock::new();
fn list_addr(i: usize) -> usize {
    unsafe { core::ptr::addr_of!((*DATA.get()).feeds[i].articles_list) as usize }
}
pub(super) fn list_range(ptr: usize) -> Option<(usize, usize)> {
    LISTS
        .iter()
        .enumerate()
        .find(|(i, _)| list_addr(*i) == ptr)
        .map(|(_, r)| *r)
}
pub(super) fn row_path(first: usize, idx: usize) -> UiDataModelPathBuf {
    UiDataModelPathBuf::pair(ROOT, FIELD + (first + idx) as u32)
}

fn member(i: usize) -> (u32, usize) {
    match i {
        0 => (TILE, core::mem::offset_of!(Data, home)),
        1..=3 => (
            FEED + (i - 1) as u32,
            core::mem::offset_of!(Data, feeds) + (i - 1) * size_of::<NewsAppData>(),
        ),
        _ => (
            FIELD + (i - 4) as u32,
            core::mem::offset_of!(Data, rows) + (i - 4) * size_of::<AdItemData>(),
        ),
    }
}

fn row(i: usize) -> AdItemData {
    let id = i as u32;
    let person = match i {
        0 => 0,
        1 => DANCERS,
        _ => i - 2,
    };
    AdItemData {
        unique_id: UID + id,
        header_text: TITLE + id,
        author_name: SUBTITLE + id,
        _pad: 0,
        image_tiled_tex_id: profiles()[person].portrait,
        author_tiled_tex_id: ICON,
    }
}

// UI thread only, after the common phone structures have been registered.
unsafe fn register(b: usize, mgr: usize) -> bool {
    unsafe {
        let common = ROOT_BLOB.get();
        let home =
            core::ptr::read_unaligned(core::ptr::addr_of!((*common).m_home_tile.structure_ptr));
        let news = core::ptr::read_unaligned(core::ptr::addr_of!((*common).m_news.structure_ptr));
        let card = core::ptr::read_unaligned(core::ptr::addr_of!((*common).m_ad0.structure_ptr));
        if ![home, news, card]
            .into_iter()
            .all(|v| is_valid_ptr(v as usize))
        {
            return false;
        }
        for i in 0..ROWS {
            (*DATA.get()).rows[i] = row(i);
        }
        for (i, (_, count)) in LISTS.iter().enumerate() {
            if init_articles_dynamic_list(b, list_addr(i), *count as u32).is_none() {
                return false;
            }
        }
        let blob = BLOB.get();
        for i in 0..MEMBERS {
            let (field, offset) = member(i);
            let mut m = ParMemberStructData::new_embedded(field);
            m.structure_ptr = match i {
                0 => home,
                1..=3 => news,
                _ => card,
            };
            let off = core::mem::offset_of!(Blob, fields) + i * size_of::<ParMemberStructData>();
            core::ptr::addr_of_mut!((*blob).offsets)
                .cast::<u16>()
                .add(i)
                .write_unaligned(off as u16);
            core::ptr::addr_of_mut!((*blob).fields)
                .cast::<ParMemberStructData>()
                .add(i)
                .write_unaligned(m);
            core::ptr::addr_of_mut!((*PAR.get()).member_offsets)
                .cast::<u32>()
                .add(i)
                .write_unaligned(offset as u32);
        }
        let Some(ps) =
            register_par_structure(b, PAR.get(), blob.cast(), b + RVA_PAR_ATTR_BINDING_RW)
        else {
            return false;
        };
        bind_and_register_node(b, mgr, ROOT, ps, DATA.get() as usize, NODE.get())
    }
}

static TILE_VISIBLE: AtomicBool = AtomicBool::new(false);
static FOCUS: AtomicBool = AtomicBool::new(false);
static OWNER: AtomicU32 = AtomicU32::new(0);
static PAGE: AtomicU8 = AtomicU8::new(CLOSED);
static FOCUSED_ROW: AtomicU32 = AtomicU32::new(0);
static PROFILE_ROW: AtomicU32 = AtomicU32::new(0);
static MOUNTED: AtomicBool = AtomicBool::new(false);
static REOPEN: AtomicBool = AtomicBool::new(false);
static DEADLINE: AtomicU64 = AtomicU64::new(0);
static REFRESH: AtomicBool = AtomicBool::new(false);

fn player() -> Option<u32> {
    if !crate::phone::enabled() || !crate::is_enabled() {
        return None;
    }
    let ped = local_player_ped()?;
    if !is_ped_live(ped)
        || !crate::rva::is_lucia_ped(ped)
        || is_on_mission()
        || crate::rva::is_ped_dead_or_dying(ped)
    {
        return None;
    }
    crate::rva::entity_handle(ped)
}
fn same_owner(handle: u32, current: Option<u32>) -> bool {
    handle != 0 && current == Some(handle)
}
pub(crate) fn owns_player() -> bool {
    let handle = OWNER.load(Ordering::Acquire);
    same_owner(handle, player())
}
pub(crate) unsafe fn inject(b: usize, creator: usize, container: usize) {
    TILE_VISIBLE.store(false, Ordering::Release);
    clear_focus();
    if player().is_none() || !ensure_registered_ui_thread() {
        return;
    }
    let Some(mgr) = get_ui_datamodel_mgr(b) else {
        return;
    };
    let Some(before) = (unsafe { rd::<u32>(container + 0x16C) }) else {
        return;
    };
    if before >= 24 {
        tracing::warn!("intimacy/siren: no free home slot ({before})");
        return;
    }
    if !*READY.get_or_init(|| unsafe { register(b, mgr) }) {
        tracing::warn!("intimacy/siren: unable to bind Siren data model");
        return;
    }
    unsafe { insert_tile(b, creator, container, before, ROOT, TILE) };
    let after = unsafe { rd::<u32>(container + 0x16C) };
    if after == Some(before + 1) {
        TILE_VISIBLE.store(true, Ordering::Release);
        tracing::info!(
            "intimacy/siren: Lucia home tile added ({before} -> {})",
            before + 1
        );
    } else {
        tracing::warn!("intimacy/siren: tile insertion failed before={before} after={after:?}");
    }
}

fn clear_focus() {
    if FOCUS.swap(false, Ordering::AcqRel)
        && CUSTOM_BANNER_LABEL.load(Ordering::Acquire) == APP_LABEL
    {
        set_custom_home_banner(None);
    }
}
pub(crate) fn blur() {
    FOCUS.store(false, Ordering::Release);
}
pub(crate) fn owner_changed() -> bool {
    OWNER.load(Ordering::Acquire) != 0 && !owns_player()
}

pub(crate) fn open() -> bool {
    PAGE.load(Ordering::Acquire) < CLOSED
}
pub(super) fn binding(prop: u32) -> Option<(u32, u32)> {
    let page = PAGE.load(Ordering::Acquire);
    if page >= CLOSED || REOPEN.load(Ordering::Acquire) {
        return None;
    }
    // Observe actual binding of the selected list or article before accepting input.
    let detail = PROFILE_ROW.load(Ordering::Acquire) != 0;
    if prop
        == if detail {
            HASH_DETAILS_BODY_TEXT
        } else {
            HASH_ITEM_SOURCE_ARTICLES_LIST
        }
    {
        if !MOUNTED.swap(true, Ordering::AcqRel) {
            tracing::info!("intimacy/siren: bound page={page} detail={detail}");
        }
    }
    Some((ROOT, FEED + page as u32))
}
fn selected() -> Option<usize> {
    person(PROFILE_ROW.load(Ordering::Acquire))
}
fn person(uid: u32) -> Option<usize> {
    let i = uid.checked_sub(UID + 2)? as usize;
    (i < PEOPLE).then_some(i)
}
fn valid(page: u8, uid: u32) -> bool {
    LISTS.get(page as usize).is_some_and(|&(start, n)| {
        let first = UID + start as u32;
        (first..first + n as u32).contains(&uid)
    })
}
fn banner(page: u8) {
    let (heading, back): (&CStr, &CStr) = match page {
        PAID => (c"SIREN  |  DANCERS", c"Siren > Dancers"),
        FREE => (c"SIREN  |  DATES", c"Siren > Dates"),
        _ => (c"SIREN  |  MEET WOMEN", c"Siren"),
    };
    bbc_mods::pause_entries::set_label(STOCK_LABEL_BREAKING_NEWS, Some(heading));
    bbc_mods::pause_entries::set_label(STOCK_LABEL_CAF_GOBACK, Some(back));
}
fn close() {
    let was_open = PAGE.swap(CLOSED, Ordering::AcqRel) < CLOSED;
    REOPEN.store(false, Ordering::Release);
    REFRESH.store(false, Ordering::Release);
    MOUNTED.store(false, Ordering::Release);
    PROFILE_ROW.store(0, Ordering::Release);
    FOCUSED_ROW.store(0, Ordering::Release);
    SELECTED.store(false, Ordering::Release);
    RETRY_AT.store(0, Ordering::Release);
    if was_open {
        BOOK_INPUT_ARMED.store(false, Ordering::Release);
        apply_stock_news_overrides(false);
    }
}
// The home screen may be tearing down. Drop our banner without pushing
// another update into it. Keep the owner of already-sent invitations.
pub(crate) fn leave_screen() {
    blur();
    let _ = CUSTOM_BANNER_LABEL.compare_exchange(APP_LABEL, 0, Ordering::AcqRel, Ordering::Acquire);
    close();
}
fn pocket() {
    TILE_VISIBLE.store(false, Ordering::Release);
    leave_screen();
}
pub(crate) fn reset() {
    pocket();
    OWNER.store(0, Ordering::Release);
}
fn await_mount() {
    MOUNTED.store(false, Ordering::Release);
    DEADLINE.store(crate::now_ms().saturating_add(4000), Ordering::Release);
}
fn show_page(page: u8, remount: bool) {
    // app_news_main has no direct transition to a second main list.
    // Leave the current list intact until exit_app accepts the request.
    if remount && !request_cellphone_transition(TRANS_EXIT_APP) {
        tracing::warn!("intimacy/siren: exit declined before page {page}");
        return;
    }
    REOPEN.store(remount, Ordering::Release);
    PROFILE_ROW.store(0, Ordering::Release);
    FOCUSED_ROW.store(UID + LISTS[page as usize].0 as u32, Ordering::Release);
    await_mount();
    banner(page);
    PAGE.store(page, Ordering::Release);
    if !remount && !request_cellphone_transition(TRANS_TO_APP_NEWS) {
        tracing::warn!("intimacy/siren: initial directory transition declined");
        close();
    }
}

fn show_profile(page: u8, uid: u32) {
    let Some(i) = person(uid) else { return };
    // Field updates run on the UI thread. Notifications are deferred to tick.
    unsafe {
        let news = &mut (*DATA.get()).feeds[page as usize];
        news.details_header_text = TITLE + 2 + i as u32;
        news.details_author_name = SUBTITLE + 2 + i as u32;
        news.details_body_text = BODY + 2 + i as u32;
        news.details_image_tiled_tex_id = profiles()[i].portrait;
    }
    SELECTED.store(false, Ordering::Release);
    AD_OPENED_AT_MS.store(crate::now_ms(), Ordering::Release);
    BOOK_INPUT_ARMED.store(false, Ordering::Release);
    await_mount();
    PROFILE_ROW.store(uid, Ordering::Release);
    if request_cellphone_transition(TRANS_TO_NEWS_ARTICLE) {
        REFRESH.store(true, Ordering::Release);
        tracing::info!("intimacy/siren: requested profile {i}");
    } else {
        PROFILE_ROW.store(0, Ordering::Release);
        MOUNTED.store(true, Ordering::Release);
        tracing::warn!("intimacy/siren: declined profile {i}");
    }
}
fn back(page: u8) {
    if selected().is_some() {
        if request_cellphone_transition(TRANS_ARTICLE_BACK) {
            BOOK_INPUT_ARMED.store(false, Ordering::Release);
            BACK_RETURNED_AT_MS.store(crate::now_ms(), Ordering::Release);
            PROFILE_ROW.store(0, Ordering::Release);
            REFRESH.store(false, Ordering::Release);
            MOUNTED.store(true, Ordering::Release);
        } else {
            tracing::warn!("intimacy/siren: article back declined");
        }
    } else if page != MENU {
        show_page(MENU, true);
    } else if request_cellphone_transition(TRANS_EXIT_APP) {
        close();
    } else {
        tracing::warn!("intimacy/siren: directory exit declined");
    }
}

pub(crate) fn owns_item(value: u32) -> bool {
    value == APP_ID || (UID..UID + ROWS as u32).contains(&value)
}

pub(crate) fn handle(event: u32, value: u32) -> bool {
    let page = PAGE.load(Ordering::Acquire);
    let clicked = event == EV_TYPE_ITEM_SELECTED;
    let focus = event == EV_TYPE_ITEM_FOCUSED;
    let launch = matches!(event, EV_LAUNCH_FOCUSED_CI | EV_LAUNCH_FOCUSED_CS)
        || matches!(value, EV_LAUNCH_FOCUSED_CI | EV_LAUNCH_FOCUSED_CS);
    if page == CLOSED {
        if focus && value != APP_ID {
            clear_focus();
            return false;
        }
        if !TILE_VISIBLE.load(Ordering::Acquire) || is_open() || crate::pester::is_open() {
            return false;
        }
        if focus && value == APP_ID {
            if !is_cellphone_active() || player().is_none() {
                return true;
            }
            clear_tile_focus();
            crate::pester::clear_tile_focus();
            FOCUS.store(true, Ordering::Release);
            set_custom_home_banner(Some(APP_LABEL));
            return true;
        }
        if (clicked && value == APP_ID) || (launch && FOCUS.load(Ordering::Acquire)) {
            if !is_cellphone_active() {
                pocket();
                return true;
            }
            clear_focus();
            if let Some(owner) = player() {
                OWNER.store(owner, Ordering::Release);
                show_page(MENU, false);
            }
            return true;
        }
        return false;
    }
    let exit = is_exit_event_hash(event) || is_exit_event_hash(value);
    let accept = matches!(event, EV_ACCEPT_CI | EV_ACCEPT_CS)
        || matches!(value, EV_ACCEPT_CI | EV_ACCEPT_CS);
    if !owns_player() {
        crate::phone::reset_siren();
        return exit || accept || clicked || launch;
    }
    if REOPEN.load(Ordering::Acquire) {
        if exit {
            close();
        }
        return exit || accept || clicked || launch;
    }
    if exit {
        back(page);
        return true;
    }
    if selected().is_some() {
        // A mouse click may be delivered as native ACCEPT without a key edge.
        if accept && MOUNTED.load(Ordering::Acquire) && BOOK_INPUT_ARMED.load(Ordering::Acquire) {
            SELECTED.store(true, Ordering::Release);
        }
        return accept || clicked || launch;
    }
    if focus && valid(page, value) {
        FOCUSED_ROW.store(value, Ordering::Release);
        MOUNTED.store(true, Ordering::Release);
        return true;
    }
    if !accept && !clicked {
        return launch;
    }
    let uid = if valid(page, value) {
        value
    } else if accept {
        FOCUSED_ROW.load(Ordering::Acquire)
    } else {
        0
    };
    if valid(page, uid)
        && MOUNTED.load(Ordering::Acquire)
        && crate::now_ms().saturating_sub(BACK_RETURNED_AT_MS.load(Ordering::Acquire)) >= 250
    {
        FOCUSED_ROW.store(uid, Ordering::Release);
        if page == MENU {
            show_page(if uid == UID { PAID } else { FREE }, true);
        } else {
            show_profile(page, uid);
        }
    }
    true
}

pub(super) fn wants_prompt() -> bool {
    open() && MOUNTED.load(Ordering::Acquire) && selected().is_some() && is_cellphone_active()
}
pub(super) fn prompt() -> Option<String> {
    let p = &profiles()[selected()?].spec;
    Some(if p.rate_usd == 0 {
        format!("Invite {} (Free)", p.display_name)
    } else {
        format!("Text {} to Book (${})", p.display_name, p.rate_usd)
    })
}
pub(super) fn book() {
    if !wants_prompt() || !owns_player() {
        return;
    }
    let Some(i) = selected() else { return };
    if !request_cellphone_transition(TRANS_EXIT_APP) {
        tracing::warn!("intimacy/siren: unable to leave profile {i} for WhatUp!");
        return;
    }
    close();
    crate::phone::open_siren_chat(CHAT + i as i32);
}

static SELECTED: AtomicBool = AtomicBool::new(false);
pub(super) fn take_accept() -> bool {
    SELECTED.swap(false, Ordering::AcqRel)
}
static RETRY_AT: AtomicU64 = AtomicU64::new(0);
pub(crate) fn tick() {
    if !is_cellphone_active() {
        if TILE_VISIBLE.load(Ordering::Acquire) || open() || FOCUS.load(Ordering::Acquire) {
            pocket();
        }
        return;
    }
    let page = PAGE.load(Ordering::Acquire);
    if page >= CLOSED {
        return;
    }
    let now = crate::now_ms();
    if !MOUNTED.load(Ordering::Acquire) && now >= DEADLINE.load(Ordering::Acquire) {
        tracing::warn!(
            "intimacy/siren: mount timed out page={page} row={} reopen={}",
            PROFILE_ROW.load(Ordering::Acquire),
            REOPEN.load(Ordering::Acquire)
        );
        if !REOPEN.load(Ordering::Acquire) {
            let _ = request_cellphone_transition(TRANS_EXIT_APP);
        }
        close();
        return;
    }
    if REOPEN.load(Ordering::Acquire) && now >= RETRY_AT.load(Ordering::Acquire) {
        // Only an accepted transition followed by a real list binding allows selection.
        REOPEN.store(false, Ordering::Release);
        if !request_cellphone_transition(TRANS_TO_APP_NEWS) {
            REOPEN.store(true, Ordering::Release);
            RETRY_AT.store(now.saturating_add(80), Ordering::Release);
        } else {
            tracing::info!("intimacy/siren: requested directory {page}");
        }
    }
    if REFRESH.swap(false, Ordering::AcqRel) && selected().is_some() {
        for key in [
            HASH_DETAILS_HEADER_TEXT,
            HASH_DETAILS_AUTHOR_NAME,
            HASH_DETAILS_BODY_TEXT,
            HASH_DETAILS_IMAGE_TILED_TEX_ID,
            HASH_DETAILS_AUTHOR_TILED_TEX_ID,
        ] {
            notify_datamodel_property(&[ROOT, FEED + page as u32, key]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn native_directory_fields_match_row_storage() {
        assert!(size_of::<Blob>() < u16::MAX as usize);
        let mut ids = HashSet::new();
        let mut prev = 0;
        for i in 0..MEMBERS {
            let (id, offset) = member(i);
            assert!(ids.insert(id));
            assert_eq!(prev, offset);
            prev += match i {
                0 => size_of::<HomeTileData>(),
                1..=3 => size_of::<NewsAppData>(),
                _ => size_of::<AdItemData>(),
            };
        }
        assert_eq!(prev, size_of::<Data>());
        let mut covered = HashSet::new();
        for (i, (first, n)) in LISTS.into_iter().enumerate() {
            let addr = list_addr(i);
            assert_eq!(addr % 8, 0);
            assert_eq!(list_range(addr), Some((first, n)));
            assert_eq!(list_range(addr + 8), None);
            for j in 0..n {
                let k = first + j;
                assert!(covered.insert(k));
                let path = row_path(first, j);
                assert_eq!(&path.hashes[..2], &[ROOT, FIELD + k as u32]);
                assert_eq!(path.count, 2);
                let data = row(k);
                assert_eq!(data.unique_id, UID + k as u32);
                assert_eq!(data.header_text, TITLE + k as u32);
                assert_eq!(data.author_name, SUBTITLE + k as u32);
                assert_ne!(data.image_tiled_tex_id, 0);
                for page in [MENU, PAID, FREE, CLOSED] {
                    assert_eq!(valid(page, data.unique_id), page == i as u8);
                }
            }
        }
        assert_eq!(covered.len(), 62);
        assert_eq!(
            list_range(unsafe {
                core::ptr::addr_of!((*ROOT_DATA.get()).news.articles_list) as usize
            }),
            None
        );
    }

    #[test]
    fn directory_and_rosters_cannot_alias_each_other() {
        for uid in [
            0,
            UID - 1,
            UID,
            UID + 1,
            UID + ROWS as u32,
            u32::MAX,
            FAPPAGES_AD_ID_BASE,
            EV_EXIT_CI,
            EV_ACCEPT_CI,
        ] {
            assert_eq!(person(uid), None);
        }
        for (uid, who) in [
            (UID + 2, "Pricilla Pace"),
            (UID + 11, "Serena"),
            (UID + 12, "Valeria"),
            (UID + 61, "Audrey"),
        ] {
            assert_eq!(profiles()[person(uid).unwrap()].spec.display_name, who);
        }
        for idx in [-1, 0, 9, 1000, 1500, 2000, 3000, 3999, 4060, i32::MAX] {
            assert!(!is_chat(idx));
            assert!(profile(idx).is_none());
        }
        assert_ne!(APP_ID, crate::pester::PESTER_APP_ID);
        assert_ne!(APP_ID, FAPPAGES_APP_ID);
    }

    #[test]
    fn all_sixty_women_have_stable_identity_and_the_right_terms() {
        let mut identities = HashSet::new();
        let mut labels = HashSet::new();
        for (i, p) in profiles().iter().enumerate() {
            let ad = p.spec;
            assert!(labels.insert(ad.prompt_name_hash));
            assert!(is_guest(&ad) && !ad.is_male() && !ad.is_paying_client);
            assert!(
                ad.client_request_kind.is_none() && !ad.is_mandy_bootycall && !ad.requires_pipework
            );
            assert!(ad.model_key != 0 && identities.insert((ad.model_key, ad.outfit_id)));
            assert_eq!(row(i + 2).image_tiled_tex_id, p.portrait);
            assert!(p.greeting.to_str().unwrap().contains(ad.display_name));
            assert!(p.invite.to_str().unwrap().contains(ad.display_name));
            assert!(p.pickup.to_str().unwrap().contains(ad.pickup_area_name));
            assert!(!p.body.to_str().unwrap().contains("Pester"));
            let (original, pic) = if i < DANCERS {
                let a = FAPPAGES_ADS[i];
                assert_eq!(ad.rate_usd, a.rate_usd);
                assert!(
                    p.invite
                        .to_str()
                        .unwrap()
                        .contains(&format!("${}", a.rate_usd))
                );
                assert_eq!(crate::rva::compute_cash_deduction(ad.rate_usd, 99), 99);
                assert_eq!(crate::rva::compute_cash_deduction(ad.rate_usd, 0), 0);
                (a.to_companion_spec(i), a.portrait_tex_id)
            } else {
                let a = crate::pester::PESTER_PROFILES[i - DANCERS];
                assert_eq!(ad.rate_usd, 0);
                assert_eq!(crate::rva::compute_cash_deduction(ad.rate_usd, 500), 0);
                assert!(
                    a.card_name_cstr
                        .to_str()
                        .unwrap()
                        .rsplit_once(", ")
                        .unwrap()
                        .1
                        .parse::<u32>()
                        .unwrap()
                        >= 18
                );
                (a.to_companion_spec(i - DANCERS), a.portrait_tex_id)
            };
            assert!(!is_guest(&original));
            assert_eq!(p.portrait, pic);
            assert_eq!(original.model_key, ad.model_key);
            assert_eq!(original.outfit_id, ad.outfit_id);
            assert_eq!(original.pickup_area_name, ad.pickup_area_name);
        }
    }

    #[test]
    fn owner_must_be_the_same_live_lucia_handle() {
        assert!(same_owner(415, Some(415)));
        assert!(!same_owner(415, None));
        assert!(!same_owner(415, Some(416)));
        assert!(!same_owner(0, Some(0)));
    }
}
