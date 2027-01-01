//! What keys are called, and the numbers Windows knows them by.
//!
//! The names are those of aura's configuration, as far as there is such a key on Windows.
//! Punctuation is named after the US keyboard, because Windows numbers those keys by
//! position and not by what is printed on them.

use std::fmt;

/// A virtual key, as Windows numbers them.
pub type Key = u16;

/// The modifiers that are held, or have to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key.
    pub logo: bool,
}

impl Modifiers {
    /// Whether all of these are held as well.
    pub fn include(self, others: Self) -> bool {
        let Self {
            ctrl,
            alt,
            shift,
            logo,
        } = others;
        (self.ctrl || !ctrl) && (self.alt || !alt) && (self.shift || !shift) && (self.logo || !logo)
    }
}

/// In front of a key, with a plus after each.
impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let all = [
            (self.logo, "super+"),
            (self.ctrl, "ctrl+"),
            (self.alt, "alt+"),
            (self.shift, "shift+"),
        ];
        let mut held = all.iter().filter(|(is_held, _)| *is_held);
        held.try_for_each(|(_, name)| f.write_str(name))
    }
}

/// Every key that is not a letter, a digit or a function key. The first name of a key is
/// the one it is shown by.
const NAMES: &[(&str, Key)] = &[
    ("backspace", 0x08),
    ("tab", 0x09),
    ("return", 0x0D),
    ("enter", 0x0D),
    ("pause", 0x13),
    ("escape", 0x1B),
    ("space", 0x20),
    ("page_up", 0x21),
    ("prior", 0x21),
    ("page_down", 0x22),
    ("next", 0x22),
    ("end", 0x23),
    ("home", 0x24),
    ("left", 0x25),
    ("up", 0x26),
    ("right", 0x27),
    ("down", 0x28),
    ("print", 0x2C),
    ("insert", 0x2D),
    ("delete", 0x2E),
    ("menu", 0x5D),
    ("kp_multiply", 0x6A),
    ("kp_add", 0x6B),
    ("kp_subtract", 0x6D),
    ("kp_decimal", 0x6E),
    ("kp_divide", 0x6F),
    ("semicolon", 0xBA),
    ("equal", 0xBB),
    ("comma", 0xBC),
    ("minus", 0xBD),
    ("period", 0xBE),
    ("slash", 0xBF),
    ("grave", 0xC0),
    ("bracketleft", 0xDB),
    ("backslash", 0xDC),
    ("bracketright", 0xDD),
    ("apostrophe", 0xDE),
    ("less", 0xE2),
];

const F1: Key = 0x70;
const F_KEYS: Key = 24;
const KEYPAD_0: Key = 0x60;

/// The key of that name. Case does not matter.
pub fn from_name(name: &str) -> Option<Key> {
    let name = name.to_ascii_lowercase();
    if let [letter @ (b'a'..=b'z' | b'0'..=b'9')] = name.as_bytes() {
        return Some(letter.to_ascii_uppercase().into());
    }
    let number = |prefix: &str| name.strip_prefix(prefix)?.parse::<Key>().ok();
    if let Some(number @ 1..=F_KEYS) = number("f") {
        return Some(F1 + number - 1);
    }
    if let Some(number @ 0..=9) = number("kp_") {
        return Some(KEYPAD_0 + number);
    }
    let named = NAMES.iter().find(|(other, _)| *other == name);
    named.map(|(_, key)| *key)
}

/// What a key is called, for keys that [`from_name`] knows.
pub fn name_of(key: Key) -> String {
    match key {
        0x30..=0x39 | 0x41..=0x5A => char::from(key as u8).to_ascii_lowercase().to_string(),
        KEYPAD_0..=0x69 => format!("kp_{}", key - KEYPAD_0),
        F1..=0x87 => format!("f{}", key - F1 + 1),
        _ => {
            let named = NAMES.iter().find(|(_, other)| *other == key);
            named.map_or_else(|| format!("key {key:#04x}"), |(name, _)| (*name).to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_include_those_that_are_held_among_others() {
        let nothing = Modifiers::default();
        let alt = Modifiers {
            alt: true,
            ..nothing
        };
        let both = Modifiers { ctrl: true, ..alt };
        assert!(alt.include(alt) && both.include(alt) && alt.include(nothing));
        assert!(!alt.include(both) && !nothing.include(alt));
    }

    #[test]
    fn keys_have_the_numbers_of_windows() {
        for (name, key) in [
            ("a", 0x41),
            ("Z", 0x5A),
            ("0", 0x30),
            ("9", 0x39),
            ("f1", 0x70),
            ("F24", 0x87),
            ("Return", 0x0D),
            ("page_down", 0x22),
            ("kp_7", 0x67),
            ("slash", 0xBF),
        ] {
            assert_eq!(from_name(name), Some(key), "{name}");
        }
        for name in ["", "nokey", "f0", "f25", "kp_10", "ä", "+"] {
            assert_eq!(from_name(name), None, "{name:?}");
        }
    }

    #[test]
    fn every_key_is_found_by_the_name_it_is_shown_by() {
        let all = (0..=0xFF).filter(|key| !name_of(*key).starts_with("key "));
        let all: Vec<_> = all.collect();
        assert!(all.len() > 100, "{}", all.len());
        for key in all {
            assert_eq!(from_name(&name_of(key)), Some(key), "{key:#x}");
        }
    }
}
