//! What it means that somebody has turned the wheel of the mouse.

use std::iter::repeat_n;

use windows_sys::Win32::UI::WindowsAndMessaging::WHEEL_DELTA;

use crate::keys::Modifiers;
use crate::layout::Side;
use crate::manager::MouseUse;

/// How many whole notches the wheel has turned by now, and what is left of the next one. Some
/// wheels and all touchpads send less than one at a time.
pub fn notches(before: i32, turned: i32) -> (i32, i32) {
    let has_turned_back = before.signum() * turned.signum() < 0;
    let turned = if has_turned_back { 0 } else { before } + turned;
    let notch = WHEEL_DELTA as i32;
    (turned / notch, turned % notch)
}

/// Whether the wheel goes to the side if this is held, or up and down. Nothing if it is for
/// programs.
pub fn way_of_wheel(mouse: MouseUse, held: Modifiers) -> Option<bool> {
    let is_meant = mouse.scrolls && without_shift(held) == mouse.modifier;
    is_meant.then_some(held.shift)
}

/// Shift only says which way the wheel goes.
fn without_shift(held: Modifiers) -> Modifiers {
    Modifiers {
        shift: false,
        ..held
    }
}

/// How far the wheel has turned since the last whole notch.
#[derive(Debug, Default)]
pub struct Wheel {
    is_sideways: bool,
    rest: i32,
}

impl Wheel {
    /// Where to go if it turns on by so much, one screen for each notch.
    pub fn turn(&mut self, is_sideways: bool, turned: i32) -> impl Iterator<Item = Side> + use<> {
        let is_same_way = self.is_sideways == is_sideways;
        let before = if is_same_way { self.rest } else { 0 };
        let (count, rest) = notches(before, turned);
        *self = Self { is_sideways, rest };
        // It counts up when it turns away from the user.
        let side = match (is_sideways, count > 0) {
            (false, true) => Side::Top,
            (false, false) => Side::Bottom,
            (true, true) => Side::Left,
            (true, false) => Side::Right,
        };
        repeat_n(side, count.unsigned_abs() as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: MouseUse = MouseUse {
        modifier: Modifiers {
            ctrl: false,
            alt: true,
            shift: false,
            logo: false,
        },
        drags: true,
        scrolls: true,
    };

    #[test]
    fn a_wheel_counts_in_whole_notches() {
        assert_eq!(notches(0, 120), (1, 0));
        assert_eq!(notches(0, -360), (-3, 0));
        assert_eq!(notches(0, 50), (0, 50));
        assert_eq!(notches(50, 80), (1, 10));
        assert_eq!(notches(-100, -30), (-1, -10));
        // Whoever turns it back does not have to make up for what was there before.
        assert_eq!(notches(110, -120), (-1, 0));
    }

    #[test]
    fn the_wheel_goes_one_screen_for_each_notch() {
        let mut wheel = Wheel::default();
        let mut turn = |is_sideways, by| wheel.turn(is_sideways, by).collect::<Vec<_>>();
        assert_eq!(turn(false, 120), [Side::Top]);
        assert_eq!(turn(false, -240), [Side::Bottom; 2]);
        assert_eq!(turn(true, 120), [Side::Left]);
        assert_eq!(turn(true, -120), [Side::Right]);
        // A touchpad sends much less at a time.
        assert_eq!(turn(false, -70), []);
        assert_eq!(turn(false, -70), [Side::Bottom]);
        // What is left from one way does not count for the other.
        assert_eq!(turn(false, -90), []);
        assert_eq!(turn(true, -40), []);
        assert_eq!(turn(true, -80), [Side::Right]);
    }

    #[test]
    fn the_wheel_is_for_programs_unless_exactly_the_right_keys_are_held() {
        let alt = BOTH.modifier;
        let with_shift = Modifiers { shift: true, ..alt };
        assert_eq!(way_of_wheel(BOTH, alt), Some(false));
        assert_eq!(way_of_wheel(BOTH, with_shift), Some(true));
        let only_shift = Modifiers {
            alt: false,
            ..with_shift
        };
        let with_ctrl = Modifiers { ctrl: true, ..alt };
        for held in [Modifiers::default(), only_shift, with_ctrl] {
            assert_eq!(way_of_wheel(BOTH, held), None, "{held}");
        }
        let only_drags = MouseUse {
            scrolls: false,
            ..BOTH
        };
        assert_eq!(way_of_wheel(only_drags, alt), None);
    }
}
