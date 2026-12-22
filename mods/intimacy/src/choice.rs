//! Choice dialogs must follow a particular live entity, even across a delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub handle: u32,
    pub name: &'static str,
    pub male: bool,
    pub mandy: bool,
}

impl Target {
    pub fn identify(
        handle: u32,
        mandy: bool,
        companion: Option<(&'static str, bool)>,
    ) -> Option<Self> {
        if handle == 0 { return None; }
        let (name, male) = if mandy {
            ("Mandy", false)
        } else {
            let (name, male) = companion?;
            if name.trim().is_empty() || name.eq_ignore_ascii_case("Mandy") { return None; }
            (name, male)
        };
        Some(Self { handle, name, male, mandy })
    }

    pub fn kitchen(self, in_house: bool, playing_lucia: bool) -> bool {
        self.mandy && in_house && !playing_lucia
    }

    pub fn matches(self, expected: u32, mission: bool) -> bool {
        self.handle == expected && (!mission || self.mandy)
    }
}

#[cfg(test)]
mod tests {
    use super::Target;
    #[test]
    fn nearby_stranger_is_not_a_partner() {
        assert!(Target::identify(9, false, None).is_none());
        assert!(Target::identify(9, false, Some(("Mandy", false))).is_none());
        assert!(Target::identify(0, true, None).is_none());
    }
    #[test]
    fn active_companions_keep_their_names_even_in_the_house() {
        for (name, male) in [("Valeria",false), ("Lucia",false), ("Jason",true)] {
            let person = Target::identify(9, false, Some((name,male))).unwrap();
            assert_eq!((person.name,person.male), (name,male));
            assert!(!person.kitchen(true,false));
            assert!(!person.matches(9,true));
            assert!(person.matches(9,false));
        }
    }
    #[test]
    fn only_verified_mandy_can_open_the_kitchen_choice() {
        let person = Target::identify(7,true,None).unwrap();
        assert!(person.kitchen(true,false));
        assert!(!person.kitchen(false,false));
        assert!(!person.kitchen(true,true));
        assert!(person.matches(7,true));
    }
    #[test]
    fn changing_the_target_cancels_the_choice() {
        let person = Target::identify(0x1_0007,false,Some(("Valeria",false))).unwrap();
        assert!(!person.matches(0x2_0007,false));
        assert!(!person.matches(0,false));
    }
}
