//! What all the keys do, on one page. It is made from the configuration, so it is right
//! whatever somebody has changed there.

use crate::config::{Action, Binding, Config, FullscreenKind, Item};
use crate::geom::{Rect, Vec2, vec2};
use crate::keys::Modifiers;

/// Around everything, between two columns, and between keys and what they do, in px.
const MARGIN: f64 = 22.0;
const GUTTER: f64 = 36.0;
const GAP: f64 = 16.0;
/// The height of a line, in px.
const LINE: f64 = 25.0;
/// No column is wider than this, in px. Commands can be long.
const MAX_KEYS: f64 = 260.0;
const MAX_PURPOSE: f64 = 330.0;
/// How much of a column the keys may take on a narrow screen.
const KEYS: f64 = 0.6;
/// How much of the screen it may cover at most, from top to bottom and across.
const SHARE: f64 = 0.9;

/// Some keys and what they do.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub keys: String,
    pub purpose: String,
}

/// Some text on the page, in real pixels from its corner. What does not fit is cut off.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    pub place: Rect,
    /// Whether these are keys, and not what they do.
    pub is_keys: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub size: Vec2,
    pub texts: Vec<Text>,
}

/// What the mouse does.
const MOUSE: [(&str, &str); 2] = [
    ("drag a title bar", "put a tile somewhere else"),
    ("drag an edge", "resize a tile and what is next to it"),
];
/// Only if windows can be taken anywhere, and after the key for that.
const ANYWHERE: [(&str, &str); 2] = [
    ("left drag", "move the window, wherever you hold it"),
    ("right drag", "resize it at the closest corner"),
];
/// Only if the wheel does this, and after the key for that.
const WHEEL: [(&str, &str); 2] = [
    ("scroll", "go to the screen above or below"),
    ("shift+scroll", "go to the screen on the left or right"),
];
/// Only if a bar shows this.
const BAR: [(Item, &str, &str); 2] = [
    (
        Item::Workspaces,
        "click a number in the bar",
        "go to that workspace",
    ),
    (
        Item::Windows,
        "click an icon in the bar",
        "go to that window, or minimise it",
    ),
];
/// Only if there are tabs.
const TABS: [(&str, &str); 2] = [
    ("click a tab", "show its window"),
    ("hold a tile on another", "make it a tab of that window"),
];

pub fn entries(config: &Config) -> Vec<Entry> {
    let (has_bar, has_tabs) = (config.layout.bar_height > 0, config.layout.tab_height > 0);
    let shows = |item: Item| has_bar && config.bar.items().any(|other| other == item);
    let bar = BAR.into_iter().filter(|(item, ..)| shows(*item));
    let mouse = MOUSE
        .into_iter()
        .chain(bar.map(|(_, hand, purpose)| (hand, purpose)));
    let mouse = mouse.chain(TABS.into_iter().filter(|_| has_tabs));
    let mouse = mouse.map(|(hand, purpose)| Entry {
        keys: hand.into(),
        purpose: purpose.into(),
    });
    let held = config.modifier.with(Modifiers::default());
    let anywhere = ANYWHERE.iter().filter(|_| config.drag_with_modifier);
    let wheel = WHEEL.iter().filter(|_| config.scroll_with_modifier);
    let with_key = anywhere.chain(wheel).map(|(hand, purpose)| Entry {
        keys: format!("{held}{hand}"),
        purpose: (*purpose).into(),
    });
    let mut entries = from_keys(&config.bindings(), config.layout.fullscreen);
    entries.extend(with_key.chain(mouse));
    entries
}

/// Keys that do the same share a line, and so do those that only differ in the direction or
/// the number.
fn from_keys(bindings: &[Binding], fullscreen: FullscreenKind) -> Vec<Entry> {
    let mut lines: Vec<(u32, String, Vec<String>)> = Vec::new();
    for binding in bindings {
        let Some((place, purpose)) = purpose(&binding.action, fullscreen) else {
            continue;
        };
        let keys = binding.to_string();
        match lines.iter_mut().find(|(_, other, _)| *other == purpose) {
            Some((.., all)) => all.push(keys),
            None => lines.push((place, purpose, vec![keys])),
        }
    }
    lines.sort_by_key(|(place, ..)| *place);
    let entry = |(_, purpose, keys): (_, _, Vec<_>)| Entry {
        keys: together(&keys),
        purpose,
    };
    lines.into_iter().map(entry).collect()
}

/// Writes down several combinations. Modifiers that they share are only mentioned once.
fn together(all: &[String]) -> String {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for combination in all {
        let start = combination.rfind('+').map_or(0, |plus| plus + 1);
        let (held, key) = combination.split_at(start);
        match groups.iter_mut().find(|(other, _)| *other == held) {
            Some((_, keys)) => keys.push(key),
            None => groups.push((held, vec![key])),
        }
    }
    let groups: Vec<_> = (groups.iter())
        .map(|(held, keys)| format!("{held}{}", in_short(keys)))
        .collect();
    groups.join(", ")
}

/// Keys that everybody knows by one name go last, under that.
fn in_short(keys: &[&str]) -> String {
    let has = |wanted: &[&str]| wanted.iter().all(|key| keys.contains(key));
    let known: Vec<_> = [(&DIGITS[..], "1 to 0"), (&ARROWS[..], "arrows")]
        .into_iter()
        .filter(|(wanted, _)| has(wanted))
        .collect();
    let is_left = |key: &&&str| !known.iter().any(|(covered, _)| covered.contains(key));
    let rest: Vec<_> = (keys.iter().filter(is_left))
        .map(|key| spoken(key))
        .collect();
    let rest = (!rest.is_empty()).then(|| rest.join(" "));
    let names = known.iter().map(|(_, name)| (*name).to_owned());
    let names: Vec<_> = rest.into_iter().chain(names).collect();
    names.join(" or ")
}

const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
const ARROWS: [&str; 4] = ["left", "down", "up", "right"];

/// What is printed on a key, if the configuration calls it something else.
fn spoken(key: &str) -> String {
    let printed = match key {
        "return" => "enter",
        "slash" => "/",
        "comma" => ",",
        "period" => ".",
        "minus" => "-",
        "equal" => "=",
        "grave" => "`",
        "semicolon" => ";",
        "apostrophe" => "'",
        "backslash" => "\\",
        "bracketleft" => "[",
        "bracketright" => "]",
        key => key,
    };
    printed.replace("kp_", "keypad ").replace('_', " ")
}

/// What a key is there for, and where on the page that belongs.
fn purpose(action: &Action, fullscreen: FullscreenKind) -> Option<(u32, String)> {
    let (place, purpose) = match action {
        Action::Terminal => (0, "open a terminal"),
        Action::Close => (1, "close the window"),
        Action::Minimise => (2, "minimise the window"),
        Action::Restore => (3, "bring back the window that was minimised last"),
        Action::Focus(_) => (4, "go to the window on that side"),
        Action::FocusFloating => (5, "go to the floating windows, or back"),
        Action::Move(_) => (6, "move the window to that side"),
        Action::Resize(_) => (7, "move the edge of the window, while held"),
        Action::ToggleSplit => (8, "put two tiles above or beside each other"),
        Action::ToggleFloating => (9, "let the window float, or make it a tile"),
        Action::ToggleFullscreen(kind) => match kind.unwrap_or(fullscreen) {
            FullscreenKind::Pseudo => (10, "fill the screen, except for the taskbar"),
            FullscreenKind::Real => (11, "give the window the whole screen"),
        },
        Action::Join(_) => (12, "make it a tab of the window on that side"),
        Action::NextTab => (13, "show the next tab"),
        Action::PreviousTab => (14, "show the previous tab"),
        Action::Workspace(_) => (15, "show a workspace"),
        Action::SendTo(_) => (16, "send the window to a workspace"),
        Action::TakeTo(_) => (17, "go to a workspace with the window"),
        Action::WorkspaceBeside { back: false } => (18, "go to the next workspace in use"),
        Action::WorkspaceBeside { back: true } => (19, "go to the previous workspace in use"),
        Action::LastWorkspace => (20, "go back to the last workspace"),
        Action::Look(_) => (21, "go to another screen of the workspace"),
        Action::Overview => (22, "see all nine screens of the workspace"),
        Action::Scratchpad => (23, "bring the scratchpad, or put it away"),
        Action::Stow => (24, "put the window into the scratchpad"),
        Action::ShowWindow(number) => return Some((25, format!("go to window {number}"))),
        Action::Spawn(command) => return Some((26, command.clone())),
        Action::ShowKeys => (27, "show this page"),
        Action::TakeKeys => (28, "give all keys to the window, or take them back"),
        Action::Lock => (29, "lock the screen"),
        Action::ScreensOff => (30, "switch the screens off"),
        Action::Reload => (31, "read the configuration again"),
        Action::Quit => (32, "end aura-win"),
        Action::None => return None,
    };
    Some((place, purpose.into()))
}

/// How wide the keys and the purposes of a column are, but no wider than `limits`.
fn widest(column: &[Entry], limits: (f64, f64), width_of: impl Fn(&str) -> f64) -> (f64, f64) {
    let widest = |text_of: fn(&Entry) -> &str, limit: f64| {
        let widths = column.iter().map(|entry| width_of(text_of(entry)).ceil());
        widths.fold(1.0, f64::max).min(limit.max(0.0))
    };
    (
        widest(|entry| &entry.keys, limits.0),
        widest(|entry| &entry.purpose, limits.1),
    )
}

/// Puts all of it on a page that fits on a screen with this much `room`, in real pixels.
/// `scale` is how much larger than usual everything is there, and `width_of` says how wide a text
/// is.
pub fn arrange(entries: &[Entry], room: Vec2, scale: f64, width_of: impl Fn(&str) -> f64) -> Page {
    let room = room * SHARE;
    let [margin, gutter, gap, line] = [MARGIN, GUTTER, GAP, LINE].map(|it| (it * scale).round());
    // As few columns as possible, and each as wide as what is in it.
    let lines = (((room.y - 2.0 * margin) / line) as usize).max(1);
    let count = entries.len().div_ceil(lines).max(1);
    let lines = entries.len().div_ceil(count).max(1);
    let columns: Vec<&[Entry]> = entries.chunks(lines).collect();
    let count = columns.len().max(1) as f64;
    let around = 2.0 * margin + (count - 1.0) * gutter;
    let share = ((room.x - around) / count).max(0.0);

    let max_keys = (MAX_KEYS * scale).min(share * KEYS - gap);
    let limits = (max_keys, MAX_PURPOSE * scale);
    let widths = columns
        .iter()
        .map(|column| widest(column, limits, &width_of));
    let widths: Vec<(f64, f64)> = widths.collect();
    // If there is not enough room, the keys are what one has to see.
    let keys: f64 = widths.iter().map(|(keys, _)| keys + gap).sum();
    let purposes: f64 = widths.iter().map(|(_, purpose)| purpose).sum();
    let share = ((room.x - around - keys) / purposes.max(1.0)).clamp(0.0, 1.0);

    let mut texts = Vec::new();
    let mut left = margin;
    for (column, (keys, purpose)) in columns.iter().zip(widths) {
        let purpose = (purpose * share).floor();
        for (index, entry) in column.iter().enumerate() {
            let top = margin + index as f64 * line;
            let both = [
                (&entry.keys, left, keys, true),
                (&entry.purpose, left + keys + gap, purpose, false),
            ];
            texts.extend(both.map(|(text, x, width, is_keys)| Text {
                text: text.clone(),
                place: Rect::new(x, top, width, line),
                is_keys,
            }));
        }
        left += keys + gap + purpose + gutter;
    }
    Page {
        size: vec2(left - gutter + margin, lines as f64 * line + 2.0 * margin),
        texts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(own: &str) -> Vec<Entry> {
        entries(&Config::parse(own).unwrap())
    }

    fn keys<'a>(page: &'a [Entry], purpose: &str) -> Option<&'a str> {
        let entry = page.iter().find(|entry| entry.purpose == purpose)?;
        Some(&entry.keys)
    }

    #[test]
    fn keys_that_belong_together_share_a_line() {
        let page = page("");
        let keys = |purpose| keys(&page, purpose).unwrap();
        assert_eq!(keys("open a terminal"), "alt+enter");
        assert_eq!(
            keys("go to the window on that side"),
            "alt+h j k l or arrows"
        );
        assert_eq!(keys("show a workspace"), "alt+1 to 0");
        assert_eq!(keys("send the window to a workspace"), "alt+shift+1 to 0");
        assert_eq!(keys("show this page"), "alt+shift+/");
        assert_eq!(
            keys("go to another screen of the workspace"),
            "ctrl+alt+arrows"
        );
        assert_eq!(keys("go to the next workspace in use"), "alt+page down");
        assert_eq!(keys("resize a tile and what is next to it"), "drag an edge");
        assert_eq!(keys("resize it at the closest corner"), "alt+right drag");
        assert_eq!(keys("go to the screen above or below"), "alt+scroll");
        assert_eq!(
            keys("go to the screen on the left or right"),
            "alt+shift+scroll"
        );
    }

    #[test]
    fn the_page_shows_what_the_configuration_says() {
        let page = page(
            "modifier = \"super\"\n[layout]\nfullscreen = \"real\"\n[binds]\n\
             \"mod+return\" = \"none\"\n\"mod+t\" = \"terminal\"\n\"ctrl+alt+t\" = \"terminal\"\n\
             \"f9\" = \"spawn firefox\"\n\"kp_5\" = \"show-window 7\"",
        );
        let keys = |purpose| keys(&page, purpose);
        assert_eq!(keys("open a terminal"), Some("ctrl+alt+t, super+t"));
        assert_eq!(keys("firefox"), Some("f9"));
        assert_eq!(keys("go to window 7"), Some("keypad 5"));
        let whole = keys("give the window the whole screen");
        assert_eq!(whole, Some("super+f, super+shift+f"));
        assert_eq!(keys("fill the screen, except for the taskbar"), None);
        let anywhere = "move the window, wherever you hold it";
        assert_eq!(keys(anywhere), Some("super+left drag"));
        let page = self::page("drag-with-modifier = false");
        assert_eq!(super::tests::keys(&page, anywhere), None);
        let above = "go to the screen above or below";
        assert_eq!(super::tests::keys(&page, above), Some("alt+scroll"));
        let page = self::page("scroll-with-modifier = false");
        assert_eq!(super::tests::keys(&page, above), None);
        assert_eq!(super::tests::keys(&page, anywhere), Some("alt+left drag"));
    }

    /// As if every letter was 7 px wide.
    fn put(entries: &[Entry], room: Vec2, scale: f64) -> Page {
        arrange(entries, room, scale, |text| {
            text.chars().count() as f64 * 7.0 * scale
        })
    }

    fn some(count: usize, text: &str) -> Vec<Entry> {
        let entry = Entry {
            keys: text.into(),
            purpose: text.into(),
        };
        vec![entry; count]
    }

    #[test]
    fn it_gets_another_column_when_it_is_too_long_for_the_screen() {
        let room = vec2(1600.0, 860.0);
        let short = put(&some(10, "some keys"), room, 1.0).size;
        let long = put(&some(50, "some keys"), room, 1.0).size;
        assert!(
            long.x > 2.0 * short.x - 40.0 && long.y <= room.y,
            "{long:?}"
        );
        let twice = put(&some(50, "some keys"), room * 2.0, 2.0).size;
        assert_eq!(twice, long * 2.0);
    }

    #[test]
    fn whatever_is_bound_fits_on_the_screen() {
        let long = "x".repeat(10_000);
        for text in ["", "a\0b\nc", "端末 🦀", &long] {
            for room in [
                vec2(1600.0, 860.0),
                vec2(780.0, 560.0),
                vec2(1280.0, 700.0),
                vec2(600.0, 1900.0),
            ] {
                for count in [0, 1, 28, 45] {
                    let page = put(&some(count, text), room, 1.0);
                    assert!(page.size.x <= room.x, "{:?} in {room:?}", page.size);
                    assert!(page.size.y <= room.y, "{:?} in {room:?}", page.size);
                    let whole = Rect::from_min_size(Vec2::ZERO, page.size);
                    let is_inside = |text: &Text| {
                        let place = text.place;
                        whole.contains(place.min()) && whole.contains(place.max() - vec2(1.0, 1.0))
                    };
                    assert!(page.texts.iter().all(is_inside));
                    assert_eq!(page.texts.len(), 2 * count);
                }
            }
        }
    }

    #[test]
    fn nothing_is_on_top_of_something_else() {
        let page = put(&page(""), vec2(1920.0, 700.0), 1.0);
        for (index, a) in page.texts.iter().enumerate() {
            for b in &page.texts[index + 1..] {
                assert!(!a.place.overlaps(b.place), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn tabs_and_the_bar_are_only_mentioned_if_there_are_any() {
        let has = |hand: &str, config: &str| {
            let entries = entries(&Config::parse(config).unwrap());
            entries.iter().any(|entry| entry.keys == hand)
        };
        let (tab, number) = ("click a tab", "click a number in the bar");
        assert!(has(tab, "") && has(number, ""));
        assert!(!has(tab, "[layout]\ntab-height = 0"));
        assert!(!has(number, "[layout]\nbar-height = 0"));
        let icon = "click an icon in the bar";
        let windows = "[bar]\nleft = [\"windows\"]";
        assert!(has(icon, windows) && !has(icon, ""));
        assert!(!has(number, windows));
        assert!(!has(icon, &format!("[layout]\nbar-height = 0\n{windows}")));
    }
}
