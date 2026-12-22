use crate::{
    KeyLatch,
    gamepad::*,
    keybinds::{Bindings, PadAction, PadBind},
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};

const HOLD_MS: u64 = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Top,
    Bra,
    Bottoms,
    Underwear,
    Shoes,
    Accessories,
}

impl Group {
    const ALL: [Self; 6] = [
        Self::Top,
        Self::Bra,
        Self::Bottoms,
        Self::Underwear,
        Self::Shoes,
        Self::Accessories,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bra => "Bra / Pasties",
            Self::Bottoms => "Bottoms",
            Self::Underwear => "Underwear",
            Self::Shoes => "Shoes",
            Self::Accessories => "Accessories",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    pub ped: usize,
    pub female: bool,
    pub partner: bool,
    pub group: Group,
    pub keyboard: bool,
}

impl Focus {
    pub fn label(self, on: Option<bool>) -> String {
        let actor = if self.partner { "Partner" } else { "Player" };
        let state = match on {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Unavailable",
        };
        let hints = if self.keyboard {
            "Left/Right: Actor   Up/Down: Item   Enter: Toggle   Backspace: Close"
        } else {
            "D-pad L/R: Actor   U/D: Item   A: Toggle   B: Close"
        };
        format!(
            "~COLOR_MISSION_SIDE~{actor}~s~   {}   [{state}]~n~{hints}",
            self.group.name()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Idle,
    Cycle,
    Menu(Focus, bool),
    Close,
}

#[derive(Clone, Copy, Debug)]
enum Press {
    Pad(u32),
    Key(crate::keybinds::KeyChord),
}

impl Press {
    fn held(self, keys: &KeyLatch, pad: &PadState) -> bool {
        match self {
            Self::Pad(mask) => pad.held(mask),
            Self::Key(chord) => keys.chord_held(chord),
        }
    }

    fn detect(keys: &KeyLatch, pad: &PadState, binds: &Bindings) -> Option<Self> {
        let pair = binds.get(crate::keybinds::Action::CycleOutfit);
        let mods = binds.scene_used_kb_modifiers();
        for chord in [pair.0, pair.1] {
            if keys.chord_pressed_ex(chord, mods.as_slice()) {
                return Some(Self::Key(chord));
            }
        }
        let bind = binds.get_pad(PadAction::CycleOutfit);
        if pad.bind_pressed_ex(bind.modifier, bind.button, binds.scene_used_pad_modifiers()) {
            return Some(Self::Pad(bind.modifier | bind.button));
        }
        if bind == PadBind::combo(BTN_LB, BTN_Y)
            && pad.bind_pressed(BTN_LT, BTN_Y)
            && !PadAction::ALL
                .iter()
                .any(|&a| binds.get_pad(a) == PadBind::combo(BTN_LT, BTN_Y))
        {
            return Some(Self::Pad(BTN_LT | BTN_Y));
        }
        None
    }
}

pub struct Controls {
    pending: Option<(Press, u64)>,
    open: bool,
    partner: bool,
    row: usize,
    stick: Option<usize>,
    keyboard: bool,
}

impl Controls {
    pub const fn new() -> Self {
        Self {
            pending: None,
            open: false,
            partner: false,
            row: 2,
            stick: None,
            keyboard: false,
        }
    }

    pub fn cancel(&mut self) -> bool {
        self.pending = None;
        std::mem::take(&mut self.open)
    }

    pub fn poll(
        &mut self,
        now: u64,
        keys: &KeyLatch,
        pad: &PadState,
        binds: &Bindings,
        actors: [usize; 2],
        player_is_actor1: bool,
    ) -> Event {
        if !self.open {
            if self.pending.is_none() {
                self.pending = Press::detect(keys, pad, binds).map(|p| (p, now));
            }
            let Some((press, start)) = self.pending else {
                return Event::Idle;
            };
            if matches!(press, Press::Pad(_)) && !pad.connected() {
                self.pending = None;
                return Event::Idle;
            }
            if now.saturating_sub(start) < HOLD_MS {
                if press.held(keys, pad) {
                    return Event::Idle;
                }
                self.pending = None;
                return Event::Cycle;
            }
            self.pending = None;
            self.open = true;
            self.keyboard = matches!(press, Press::Key(_));
            self.stick = None;
        } else {
            let key = |vk| keys.pressed(vk as i32);
            let button = |btn| pad.bind_pressed_ex(0, btn, 0);
            if button(BTN_B) || key(VK_BACK) {
                self.cancel();
                return Event::Close;
            }
            let (x, y) = pad.right_stick();
            let stick = (x * x + y * y > 0.36).then(|| {
                let angle = x.atan2(y) / std::f32::consts::TAU;
                ((angle * Group::ALL.len() as f32).round() as isize).rem_euclid(Group::ALL.len() as isize) as usize
            });
            if key(VK_LEFT) || key(VK_RIGHT) || key(VK_UP) || key(VK_DOWN) || key(VK_RETURN) {
                self.keyboard = true;
            } else if stick.is_some()
                || pad.any_held(BTN_DPAD_LEFT | BTN_DPAD_RIGHT | BTN_DPAD_UP | BTN_DPAD_DOWN | BTN_A)
            {
                self.keyboard = false;
            }
            if key(VK_LEFT) || key(VK_RIGHT) || button(BTN_DPAD_LEFT) || button(BTN_DPAD_RIGHT) {
                self.partner = !self.partner;
            }
            if key(VK_UP) || button(BTN_DPAD_UP) {
                self.row = (self.row + Group::ALL.len() - 1) % Group::ALL.len();
            } else if key(VK_DOWN) || button(BTN_DPAD_DOWN) {
                self.row = (self.row + 1) % Group::ALL.len();
            } else if let Some(i) = stick.filter(|_| stick != self.stick) {
                self.row = i;
            }
            self.stick = stick;
            return self.selection(actors, player_is_actor1, button(BTN_A) || key(VK_RETURN));
        }
        self.selection(actors, player_is_actor1, false)
    }

    fn selection(&self, actors: [usize; 2], player_is_actor1: bool, toggle: bool) -> Event {
        let female = player_is_actor1 ^ self.partner;
        Event::Menu(
            Focus {
                ped: actors[female as usize],
                female,
                partner: self.partner,
                group: Group::ALL[self.row],
                keyboard: self.keyboard,
            },
            toggle,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybinds::{Action, KeyPair, Preset, VK_WHEEL_UP};

    fn button(c: &mut Controls, now: u64, prev: u32, cur: u32, lucia: bool) -> Event {
        c.poll(
            now,
            &KeyLatch::new(),
            &PadState::from_masks(prev, cur),
            &Bindings::for_preset(Preset::Default),
            [10, 20],
            lucia,
        )
    }

    #[test]
    fn tap_either_binding_once_and_cancel_on_focus_loss() {
        for mask in [BTN_LT | BTN_Y, BTN_LB | BTN_Y] {
            let mut c = Controls::new();
            assert_eq!(button(&mut c, 0, 0, mask, false), Event::Idle);
            assert_eq!(button(&mut c, 180, mask, BTN_Y, false), Event::Cycle);
            assert_eq!(button(&mut c, 250, BTN_Y, 0, false), Event::Idle);
            assert_eq!(button(&mut c, 300, 0, mask, false), Event::Idle);
            c.cancel();
            assert_eq!(button(&mut c, 330, mask, 0, false), Event::Idle);
        }
    }

    #[test]
    fn hold_then_release_select_each_actor_and_intercept_scene_exit() {
        let mask = BTN_LB | BTN_Y;
        for lucia in [false, true] {
            let mut c = Controls::new();
            let player = Focus {
                ped: if lucia { 20 } else { 10 },
                female: lucia,
                group: Group::Bottoms,
                partner: false,
                keyboard: false,
            };
            let other = Focus {
                ped: if lucia { 10 } else { 20 },
                female: !lucia,
                partner: true,
                ..player
            };
            assert_eq!(button(&mut c, 0, 0, mask, lucia), Event::Idle);
            assert_eq!(button(&mut c, HOLD_MS, mask, mask, lucia), Event::Menu(player, false));
            assert_eq!(button(&mut c, 450, mask, 0, lucia), Event::Menu(player, false));
            assert_eq!(button(&mut c, 500, 0, BTN_DPAD_RIGHT, lucia), Event::Menu(other, false));
            let lower = Focus {
                group: Group::Underwear,
                ..other
            };
            assert_eq!(
                button(&mut c, 550, BTN_DPAD_RIGHT, BTN_DPAD_DOWN, lucia),
                Event::Menu(lower, false)
            );
            assert_eq!(
                button(&mut c, 600, BTN_DPAD_DOWN, BTN_A, lucia),
                Event::Menu(lower, true)
            );
            assert_eq!(button(&mut c, 650, BTN_A, BTN_A, lucia), Event::Menu(lower, false));
            assert_eq!(button(&mut c, 700, BTN_A, BTN_LB | BTN_B, lucia), Event::Close);
            assert_eq!(button(&mut c, 750, BTN_LB | BTN_B, 0, lucia), Event::Idle);
        }
    }

    #[test]
    fn keyboard_hold_wheel_and_custom_bindings() {
        let mut binds = Bindings::for_preset(Preset::Default);
        let mut c = Controls::new();
        let pad = PadState::from_masks(0, 0);
        let f9 = KeyLatch::from_test_state(&[], &[0x78], 0);
        assert_eq!(c.poll(0, &f9, &pad, &binds, [10, 20], false), Event::Idle);
        assert!(matches!(
            c.poll(450, &f9, &pad, &binds, [10, 20], false),
            Event::Menu(Focus { keyboard: true, .. }, false)
        ));
        c.cancel();
        binds.keys[Action::CycleOutfit.idx()] = KeyPair::single(VK_WHEEL_UP);
        let scroll = KeyLatch::from_test_state(&[], &[], 120);
        assert_eq!(c.poll(500, &scroll, &pad, &binds, [10, 20], false), Event::Cycle);
        binds.pad[PadAction::CycleOutfit.idx()] = PadBind::NONE;
        assert!(Press::detect(&KeyLatch::new(), &PadState::from_masks(0, BTN_LT | BTN_Y), &binds).is_none());
    }

    #[test]
    fn alternate_combo_yields_to_an_explicit_binding() {
        let mut binds = Bindings::for_preset(Preset::Default);
        binds.pad[PadAction::CycleCamera.idx()] = PadBind::combo(BTN_LT, BTN_Y);
        let keys = KeyLatch::new();
        let pressed = |mask| Press::detect(&keys, &PadState::from_masks(0, mask), &binds);
        assert!(pressed(BTN_LT | BTN_Y).is_none());
        assert!(pressed(BTN_LB | BTN_Y).is_some());
    }

    #[test]
    fn keyboard_navigation_toggles_the_partner_and_consumes_backspace() {
        let binds = Bindings::for_preset(Preset::VodkaSafe);
        let mut controls = Controls::new();
        let mut poll = |now, prev: &[i32], cur: &[i32]| {
            controls.poll(
                now,
                &KeyLatch::from_test_state(prev, cur, 0),
                &PadState::new(),
                &binds,
                [10, 20],
                true,
            )
        };
        let f9 = &[0x78];
        assert_eq!(poll(0, &[], f9), Event::Idle);
        assert!(matches!(poll(HOLD_MS, f9, f9), Event::Menu(_, false)));
        let left = &[VK_LEFT as i32];
        let up = &[VK_UP as i32];
        let enter = &[VK_RETURN as i32];
        assert!(matches!(
            poll(450, f9, left),
            Event::Menu(
                Focus {
                    partner: true,
                    ped: 10,
                    ..
                },
                false
            )
        ));
        assert!(matches!(
            poll(500, left, up),
            Event::Menu(Focus { group: Group::Bra, .. }, false)
        ));
        assert!(matches!(
            poll(550, up, enter),
            Event::Menu(
                Focus {
                    ped: 10,
                    keyboard: true,
                    ..
                },
                true
            )
        ));
        assert!(matches!(poll(600, enter, enter), Event::Menu(_, false)));
        assert_eq!(poll(650, enter, &[VK_BACK as i32]), Event::Close);
    }
}
