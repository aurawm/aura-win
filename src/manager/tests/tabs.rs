//! The bars above windows that share a slot.

use super::mouse::HOLD;
use super::*;

const BAR: f64 = 26.0;
/// All of the room there is, with and without tabs.
const BELOW_TABS: Rect = Rect::new(10.0, 10.0 + BAR, 1900.0, 1020.0 - BAR);
const TABS: Rect = Rect::new(10.0, 10.0, 1900.0, BAR);

impl Room {
    /// The titles in each bar. The one that is shown is in brackets, and the one that is about
    /// to land there in curly ones.
    fn bars(&self) -> Vec<String> {
        let title = |tab: &Tab| match tab.look {
            TabLook::Shown => format!("[{}]", tab.title),
            TabLook::Hidden => tab.title.clone(),
            TabLook::Landing => format!("{{{}}}", tab.title),
        };
        let bar = |bar: &TabBar| bar.tabs.iter().map(title).collect::<Vec<_>>().join(" ");
        self.desktop().bars.of_windows.iter().map(bar).collect()
    }

    /// Two windows in one slot, of which the second one is shown.
    fn with_tabs(config: &str) -> (Self, [Handle; 2]) {
        let mut room = Self::with(config, |_| {});
        let [a, b] = ["a", "b"].map(|name| {
            let window = room.open(name);
            room.desktop().window(window).names.title = name.into();
            window
        });
        let side = match room.frame(b).x > room.frame(a).x {
            true => "join left",
            false => "join right",
        };
        room.act(side);
        (room, [a, b])
    }
}

#[test]
fn windows_that_share_a_slot_have_tabs_and_take_turns() {
    let (mut room, [a, b]) = Room::with_tabs("");
    assert_eq!(room.bars(), ["a [b]"]);
    let bar = room.desktop().bars.of_windows[0].clone();
    assert_eq!((bar.place, bar.window), (TABS, b));
    assert_eq!(room.frame(b), BELOW_TABS);
    assert!(!room.is_on_screen(a));
    room.act("next-tab");
    assert_eq!(room.bars(), ["[a] b"]);
    assert_eq!(room.frame(a), BELOW_TABS);
    assert!(!room.is_on_screen(b));
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn programs_hear_where_the_windows_are_without_their_tabs() {
    let (mut room, _) = Room::with_tabs("");
    for action in ["workspace 1", "workspace 2"] {
        room.act(action);
        let report: serde_json::Value =
            serde_json::from_str(&room.manager.report().unwrap()).unwrap();
        for window in report["windows"].as_array().unwrap() {
            let value = |name: &str| window[name].as_f64().unwrap();
            let [x, y, w, h] = ["x", "y", "width", "height"].map(value);
            assert_eq!(Rect::new(x, y, w, h), BELOW_TABS);
        }
    }
}

#[test]
fn a_click_on_a_tab_shows_its_window() {
    let (mut room, [a, b]) = Room::with_tabs("");
    let cursor = TABS.center();
    for (window, bar) in [(a, "[a] b"), (a, "[a] b"), (b, "a [b]")] {
        room.desktop().cursor = cursor;
        let now = room.desktop().now;
        room.manager.show_tab(window, now);
        room.wait(0.3);
        assert_eq!(room.bars(), [bar]);
        assert_eq!(room.desktop().foreground, Some(window));
        // The hand is on the mouse already.
        assert_eq!(room.desktop().cursor, cursor);
    }
    room.desktop().close(a);
    let now = room.desktop().now;
    room.manager.show_tab(a, now);
    room.wait(0.3);
    room.manager.show_tab(a, now + 1.0);
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn a_window_that_is_alone_again_has_no_tabs() {
    let (mut room, [a, b]) = Room::with_tabs("");
    room.act("move left");
    assert!(room.bars().is_empty());
    assert_eq!(room.frame(a).h, WHOLE.h);
    assert_eq!(room.frame(b).h, WHOLE.h);
    let (mut room, [a, b]) = Room::with_tabs("");
    room.desktop().close(b);
    room.wait(0.5);
    assert!(room.bars().is_empty());
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn tabs_are_only_where_their_windows_can_be_seen() {
    let (mut room, _) = Room::with_tabs("");
    for (action, count) in [
        ("workspace 2", 0),
        ("workspace 1", 1),
        // This one has the whole screen to itself.
        ("toggle-fullscreen real", 0),
        ("toggle-fullscreen real", 1),
        ("toggle-fullscreen pseudo", 1),
        ("toggle-fullscreen pseudo", 1),
    ] {
        room.act(action);
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let bars = room.desktop().bars.of_windows.clone();
        let there = bars.iter().filter(|bar| bar.place.overlaps(screen));
        assert_eq!(there.count(), count, "after {action}");
    }
}

#[test]
fn a_new_title_shows_up() {
    let (mut room, [a, _]) = Room::with_tabs("");
    room.desktop().window(a).names.title = "news".into();
    room.wait(1.1);
    assert_eq!(room.bars(), ["news [b]"]);
    assert!(room.requests_in(5.0).is_empty());
}

#[test]
fn whoever_wants_no_tabs_gets_none() {
    let (mut room, [_, b]) = Room::with_tabs("[layout]\ntab-height = 0");
    assert!(room.bars().is_empty());
    assert_eq!(room.frame(b), WHOLE);
    room.manager.reconfigure(without_bar(""));
    room.wait(0.5);
    assert_eq!(room.bars(), ["a [b]"]);
    assert_eq!(room.frame(b), BELOW_TABS);
}

#[test]
fn a_window_that_cannot_get_small_has_enough_room_below_its_tabs() {
    let mut room = Room::new();
    let a = room.open_stubborn("a", vec2(0.0, 700.0));
    let others = ["b", "c"].map(|name| room.open(name));
    room.desktop().activate(a);
    room.wait(0.2);
    room.act("join left");
    room.wait(6.0);
    assert_eq!(room.bars().len(), 1);
    assert_eq!(room.frame(a).h, 700.0);
    let alone = others.into_iter().find(|other| room.is_on_screen(*other));
    let gap = 10.0;
    let left = WHOLE.h - gap - BAR - 700.0;
    assert_eq!(room.frame(alone.unwrap()).h, left);
}

#[test]
fn a_tile_that_rests_on_another_one_becomes_a_tab_of_it() {
    let mut room = Room::new();
    let [a, b] = ["a", "b"].map(|name| {
        let window = room.open(name);
        room.desktop().window(window).names.title = name.into();
        window
    });
    room.take(b, HOLD);
    // As long as it is in the hand, the other one has all of the room.
    room.carry(b, WHOLE.center());
    assert!(room.bars().is_empty());
    room.wait(2.0);
    assert_eq!(room.bars(), ["[a] {b}"]);
    assert_eq!(room.frame(a), BELOW_TABS);
    room.release(b);
    assert_eq!(room.bars(), ["a [b]"]);
    assert_eq!(room.frame(b), BELOW_TABS);
}

#[test]
fn a_tab_that_is_dragged_away_becomes_a_tile() {
    let (mut room, [a, b]) = Room::with_tabs("");
    room.take(b, HOLD);
    assert_eq!(room.bars(), ["a [b]"]);
    room.carry(b, vec2(1800.0, 600.0));
    room.wait(1.0);
    // What is in the hand has no bar, and there is only one window left besides it.
    assert!(room.bars().is_empty(), "{:?}", room.bars());
    assert!(room.is_on_screen(a));
    room.release(b);
    assert!(room.bars().is_empty());
    assert_eq!([room.frame(a).h, room.frame(b).h], [WHOLE.h; 2]);
}

#[test]
fn pointing_at_a_bar_is_like_pointing_at_the_window_below_it() {
    let (mut room, [_, b]) = Room::with_tabs("");
    // Next to tabs, a new window becomes one of them.
    let c = room.open("c");
    assert_eq!(room.desktop().bars.of_windows[0].tabs.len(), 3);
    room.act("move right");
    assert_eq!(room.desktop().foreground, Some(c));
    let bar = room.desktop().bars.of_windows[0].clone();
    assert_eq!(bar.window, b);
    for by in [0.0, 5.0] {
        room.desktop().cursor = bar.place.center() + vec2(by, 0.0);
        let now = room.desktop().now;
        room.manager.point(now);
        room.wait(0.2);
    }
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn there_is_no_bar_above_a_window_that_is_gone_for_a_moment() {
    let (mut room, [_, b]) = Room::with_tabs("");
    room.desktop().window(b).look.is_cloaked = true;
    room.wait(0.02);
    let now = room.desktop().now;
    room.manager.reconcile(now);
    assert!(room.bars().is_empty());
    room.desktop().window(b).look.is_cloaked = false;
    room.wait(1.1);
    assert_eq!(room.bars(), ["a [b]"]);
}

#[test]
fn a_floating_window_that_only_covers_a_bar_stays_in_front_of_it() {
    let rule = "[[rule]]\napp-id = \"f\"\nfloating = true";
    let (mut room, [_, b]) = Room::with_tabs(rule);
    let f = room.open("f");
    let place = Rect::new(700.0, 10.0, 300.0, BAR - 4.0);
    room.desktop().window(f).set_frame(place);
    room.wait(0.5);
    assert_eq!(room.frame(f), place);
    // The bar comes right behind its window, wherever that is.
    room.desktop().activate(b);
    room.wait(0.2);
    assert_eq!(room.desktop().windows[0].handle, f);
}
