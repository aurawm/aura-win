//! Taking hold of a window anywhere, with a key and a button of the mouse.

use super::*;
use crate::keys::Modifiers;
use crate::manager::{Arrows, MouseUse, Purpose};

const FLOATS: &str = "[[rule]]\napp-id = \"f\"\nfloating = true";

impl Room {
    fn grasp(&mut self, window: Handle, at: Vec2, purpose: Purpose) {
        self.desktop().cursor = at;
        let now = self.desktop().now;
        self.manager.grasp(window, at, purpose, now);
        self.wait(FRAME);
    }

    /// Moves the cursor there bit by bit, and aura-win hears of that each time.
    fn pull(&mut self, to: Vec2) {
        let from = self.desktop().cursor;
        let steps = ((to - from).length() / 20.0).ceil().max(1.0);
        for step in 1..=steps as u32 {
            self.desktop().cursor = from + (to - from) * (f64::from(step) / steps);
            let now = self.desktop().now;
            self.manager.pull(now);
            self.wait(FRAME);
        }
    }

    fn ungrasp(&mut self) {
        let now = self.desktop().now;
        self.manager.release(now);
        self.wait(0.5);
    }

    fn use_of_mouse(&self) -> Option<MouseUse> {
        let gives_all_keys = self.manager.gives_all_keys();
        self.manager.use_of_mouse(gives_all_keys)
    }

    /// Two tiles, from the left to the right. The left one has the focus.
    fn pair(&mut self) -> [Handle; 2] {
        let mut both = [self.open("a"), self.open("b")];
        both.sort_by(|a, b| self.frame(*a).x.total_cmp(&self.frame(*b).x));
        self.desktop().activate(both[0]);
        self.wait(0.3);
        both
    }
}

#[test]
fn a_floating_window_goes_along_with_the_cursor() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let before = room.frame(f);
    let by = vec2(312.0, 145.0);
    room.grasp(f, before.center(), Purpose::Carry);
    room.pull(before.center() + by);
    room.wait(0.05);
    assert_eq!(room.frame(f), before.translated(by));
    room.ungrasp();
    assert_eq!(room.frame(f), before.translated(by));
    assert_eq!(room.window(f).slot(), before.translated(by));
    // It is out of the hand.
    room.point(vec2(20.0, 20.0));
    assert_eq!(room.frame(f), before.translated(by));
    assert!(room.requests_in(5.0).is_empty());
}

/// Nothing that makes room for it may come in front of it.
#[test]
fn windows_hears_which_one_is_carried() {
    let mut room = Room::new();
    let [left, right] = room.pair();
    assert_eq!(room.desktop().held, None);
    room.grasp(left, LEFT.center(), Purpose::Carry);
    assert_eq!(room.desktop().held, Some(left));
    room.ungrasp();
    assert_eq!(room.desktop().held, None);
    // An edge is no window in the hand, and Windows has a loop of its own for title bars.
    room.grasp(right, RIGHT.center(), Purpose::Resize);
    assert_eq!(room.desktop().held, None);
    room.ungrasp();
    room.take(right, vec2(200.0, 10.0));
    let by = vec2(-300.0, 200.0);
    let to = room.frame(right).translated(by);
    room.desktop().window(right).look.frame = to;
    room.desktop().window(right).look.outer = to;
    let cursor = room.desktop().cursor + by;
    room.desktop().cursor = cursor;
    room.wait(0.1);
    assert_eq!(room.desktop().held, Some(right));
    room.desktop().window(right).look.is_in_hand = false;
    room.wait(1.0);
    assert_eq!(room.desktop().held, None);
}

#[test]
fn the_pointer_says_which_way_a_window_goes() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    for (purpose, x, y, arrows) in [
        (Purpose::Carry, 0.1, 0.1, Arrows::All),
        (Purpose::Resize, 0.1, 0.1, Arrows::Falling),
        (Purpose::Resize, 0.9, 0.9, Arrows::Falling),
        (Purpose::Resize, 0.9, 0.1, Arrows::Rising),
        (Purpose::Resize, 0.1, 0.9, Arrows::Rising),
    ] {
        assert_eq!(room.desktop().arrows, None);
        let at = room.frame(f).at(vec2(x, y));
        room.grasp(f, at, purpose);
        assert_eq!(
            room.desktop().arrows,
            Some(arrows),
            "{purpose:?} at {x}, {y}"
        );
        room.pull(at + vec2(30.0, 30.0));
        assert_eq!(
            room.desktop().arrows,
            Some(arrows),
            "{purpose:?} at {x}, {y}"
        );
        room.ungrasp();
    }
    assert_eq!(room.desktop().arrows, None);
}

/// The edges of the screen stay where they are.
#[test]
fn the_pointer_only_shows_where_a_tile_can_go() {
    let mut room = Room::new();
    let a = room.open("a");
    room.grasp(a, WHOLE.center(), Purpose::Resize);
    assert_eq!(room.desktop().arrows, None);
    room.ungrasp();
    room.desktop().close(a);
    room.wait(0.5);
    let [left, _] = room.pair();
    room.grasp(left, LEFT.center(), Purpose::Resize);
    assert_eq!(room.desktop().arrows, Some(Arrows::Across));
    room.ungrasp();
    assert_eq!(room.desktop().arrows, None);
}

/// What shows the arrows would keep all clicks from programs.
#[test]
fn the_pointer_is_as_usual_once_nobody_holds_the_window() {
    let held = || {
        let mut room = Room::new();
        let [left, _] = room.pair();
        room.grasp(left, LEFT.center(), Purpose::Carry);
        assert_eq!(room.desktop().arrows, Some(Arrows::All));
        (room, left)
    };
    let (mut room, left) = held();
    room.desktop().close(left);
    room.wait(0.5);
    assert_eq!(room.desktop().arrows, None);

    let (mut room, _) = held();
    room.desktop().has_cursor = false;
    room.wait(0.1);
    assert_eq!(room.desktop().arrows, None);

    // Nothing is moved while monitors come and go.
    let (mut room, _) = held();
    room.manager.is_unsettled = true;
    let now = room.desktop().now;
    room.manager.release(now);
    assert_eq!(room.desktop().arrows, None);
}

#[test]
fn a_tile_goes_along_and_the_others_make_room() {
    let mut room = Room::new();
    let [left, right] = room.pair();
    room.grasp(left, LEFT.center(), Purpose::Carry);
    let to = vec2(1880.0, 500.0);
    room.pull(to);
    room.wait(0.3);
    let carried = LEFT.translated(to - LEFT.center()).round();
    assert_eq!(room.frame(left), carried);
    assert_ne!(room.frame(right), RIGHT);
    let made_room = room.frame(right);
    room.ungrasp();
    assert_eq!(room.frame(right), made_room);
    assert!(room.frame(left).x > made_room.x);
    assert!(room.requests_in(5.0).is_empty());
}

#[test]
fn a_click_that_goes_nowhere_only_gives_the_focus() {
    for purpose in [Purpose::Carry, Purpose::Resize] {
        let mut room = Room::new();
        let [left, right] = room.pair();
        room.grasp(right, RIGHT.center(), purpose);
        room.ungrasp();
        assert_eq!([room.frame(left), room.frame(right)], [LEFT, RIGHT]);
        assert_eq!(room.desktop().foreground, Some(right));
    }
}

#[test]
fn a_tile_is_resized_at_the_closest_corner() {
    let mut room = Room::new();
    let [left, right] = room.pair();
    let at = LEFT.max() - vec2(200.0, 200.0);
    room.grasp(left, at, Purpose::Resize);
    room.pull(at + vec2(150.0, 0.0));
    room.wait(0.1);
    assert_eq!(room.frame(left).w, LEFT.w + 150.0);
    assert_eq!(room.frame(right).x, RIGHT.x + 150.0);
    room.ungrasp();
    assert_eq!(room.frame(left).w, LEFT.w + 150.0);
    assert_eq!(room.frame(right).w, RIGHT.w - 150.0);
}

/// Between two looks only the window in the hand is looked at. The others must not have to wait for
/// the mouse to rest.
#[test]
fn the_others_keep_up_with_a_mouse_that_never_rests() {
    let mut room = Room::new();
    let [left, right] = room.pair();
    let at = LEFT.max() - vec2(20.0, 200.0);
    room.grasp(left, at, Purpose::Resize);
    room.has_events = false;
    let mut furthest = 0.0_f64;
    for step in 1..=80 {
        room.desktop().cursor = at + vec2(5.0 * f64::from(step), 0.0);
        let now = room.desktop().now;
        room.manager.pull(now);
        room.wait(FRAME);
        let gap = room.frame(right).x - room.frame(left).max().x;
        furthest = furthest.max((gap - 10.0).abs());
    }
    assert!(furthest <= 20.0, "{furthest} px behind");
}

#[test]
fn a_floating_window_is_resized_at_the_closest_corner() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let before = room.frame(f);
    let at = before.min() + vec2(50.0, 50.0);
    room.grasp(f, at, Purpose::Resize);
    room.pull(at - vec2(60.0, 40.0));
    room.ungrasp();
    let min = before.min() - vec2(60.0, 40.0);
    let grown = Rect::from_min_size(min, before.max() - min);
    assert_eq!(room.frame(f), grown);
}

#[test]
fn one_that_fills_the_screen_becomes_a_tile_under_the_cursor() {
    for is_maximised in [false, true] {
        let mut room = Room::new();
        let [left, _] = room.pair();
        room.wait(3.0);
        match is_maximised {
            true => room.desktop().maximise(left),
            false => room.act("toggle-fullscreen"),
        }
        room.wait(0.5);
        assert!(room.frame(left).w >= WHOLE.w);
        let at = vec2(1500.0, 300.0);
        room.grasp(left, at, Purpose::Carry);
        room.wait(0.2);
        let frame = room.frame(left);
        assert_eq!(frame.size(), LEFT.size());
        assert!(frame.contains(at), "{frame:?}");
        room.pull(LEFT.center());
        room.ungrasp();
        assert_eq!(room.frame(left).size(), LEFT.size());
        assert!(room.requests_in(5.0).is_empty());
    }
}

#[test]
fn a_program_that_fills_the_screen_itself_stays_as_it_is() {
    let mut room = Room::new();
    let a = room.open("a");
    let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    {
        let mut desktop = room.desktop();
        let window = desktop.window(a);
        (window.look.has_caption, window.look.can_resize) = (false, false);
        window.look.frame = screen;
        window.look.outer = screen;
    }
    room.wait(0.3);
    // It hears of its clicks itself.
    assert_eq!(room.use_of_mouse(), None);
    room.grasp(a, screen.center(), Purpose::Carry);
    room.pull(vec2(300.0, 300.0));
    assert_eq!(room.frame(a), screen);
}

#[test]
fn nobody_takes_hold_of_what_is_not_managed() {
    let mut room = Room::new();
    let a = room.open("a");
    for window in [DESKTOP, Handle(4711)] {
        room.grasp(window, WHOLE.center(), Purpose::Carry);
        room.pull(vec2(100.0, 100.0));
        room.ungrasp();
        assert_eq!(room.frame(a), WHOLE);
    }
}

#[test]
fn the_window_may_disappear_while_it_is_held() {
    for purpose in [Purpose::Carry, Purpose::Resize] {
        let mut room = Room::new();
        let [left, right] = room.pair();
        room.grasp(left, LEFT.center(), purpose);
        room.pull(vec2(700.0, 500.0));
        room.desktop().close(left);
        room.pull(vec2(900.0, 500.0));
        room.wait(0.5);
        assert!(!room.manager.is_in_hand());
        assert_eq!(room.frame(right), WHOLE);
        room.ungrasp();
        assert_eq!(room.frame(right), WHOLE);
    }
}

/// While the screen is locked nobody can say where the cursor is, or that a button came up.
#[test]
fn it_is_let_go_when_nobody_knows_where_the_cursor_is() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let before = room.frame(f);
    room.grasp(f, before.center(), Purpose::Carry);
    room.pull(before.center() + vec2(100.0, 0.0));
    room.desktop().has_cursor = false;
    room.wait(0.1);
    room.desktop().has_cursor = true;
    room.pull(vec2(1800.0, 900.0));
    assert!(!room.manager.is_in_hand());
    assert_eq!(room.frame(f), before.translated(vec2(100.0, 0.0)));
}

#[test]
fn a_slow_program_only_gets_the_latest_place() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let before = room.frame(f);
    room.grasp(f, before.center(), Purpose::Carry);
    room.desktop().window(f).mood = Mood::Hung;
    room.desktop().requests.clear();
    room.pull(before.center() + vec2(600.0, 0.0));
    let requests = std::mem::take(&mut room.desktop().requests);
    let own = requests.iter().filter(|r| r.contains(&format!("{f:?}")));
    assert!(own.count() <= 2, "{requests:?}");
    room.desktop().window(f).mood = Mood::Obedient;
    room.wait(1.5);
    room.ungrasp();
    assert_eq!(room.frame(f), before.translated(vec2(600.0, 0.0)));
}

/// A mouse can say a thousand times a second that it has moved.
#[test]
fn a_window_does_not_follow_a_fast_mouse_all_the_time() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let (id, at) = (room.manager.ids[&f], room.frame(f).center());
    room.grasp(f, at, Purpose::Carry);
    let (mut last, mut count) = (room.manager.carried_to(id), 0);
    for step in 0..1000 {
        let now = {
            let mut desktop = room.desktop();
            desktop.cursor = at + vec2(f64::from(step), 0.0);
            desktop.advance(0.001);
            desktop.now
        };
        room.manager.pull(now);
        let place = room.manager.carried_to(id);
        count += usize::from(place != last);
        last = place;
    }
    assert!((100..=150).contains(&count), "{count}");
}

#[test]
fn a_program_cannot_change_its_window_while_somebody_carries_it() {
    let mut room = Room::with(FLOATS, |_| {});
    let f = room.open("f");
    let before = room.frame(f);
    let by = vec2(200.0, 100.0);
    room.grasp(f, before.center(), Purpose::Carry);
    room.pull(before.center() + by);
    room.wait(0.1);
    let larger = Rect::new(50.0, 50.0, 1000.0, 700.0);
    room.desktop().window(f).set_frame(larger);
    room.wait(0.1);
    assert_eq!(room.frame(f), before.translated(by));
    room.ungrasp();
    assert_eq!(room.frame(f), before.translated(by));
}

#[test]
fn the_focus_stays_with_the_window_in_the_hand() {
    let mut room = Room::new();
    let [left, right] = room.pair();
    room.point(LEFT.center());
    room.grasp(left, LEFT.center(), Purpose::Resize);
    room.point(RIGHT.center());
    assert_eq!(room.desktop().foreground, Some(left));
    // The right one is smaller now.
    room.ungrasp();
    let at = room.frame(right).center();
    room.point(at);
    assert_eq!(room.desktop().foreground, Some(right));
}

/// The wheel does this with the same key that holds the window.
#[test]
fn another_screen_can_come_while_somebody_holds_a_window() {
    for purpose in [Purpose::Carry, Purpose::Resize] {
        let mut room = Room::new();
        let [left, right] = room.pair();
        let before = [room.frame(left), room.frame(right)];
        room.grasp(left, LEFT.center(), purpose);
        room.act("look down");
        room.pull(LEFT.center() + vec2(40.0, 40.0));
        room.ungrasp();
        room.wait(1.0);
        assert!(!room.manager.is_in_hand(), "{purpose:?}");
        let is_carried = purpose == Purpose::Carry;
        // Only one that somebody carries comes along.
        assert_eq!(room.is_on_screen(left), is_carried, "{purpose:?}");
        assert!(!room.is_on_screen(right), "{purpose:?}");
        room.act("look up");
        room.wait(1.0);
        assert!(room.is_on_screen(right), "{purpose:?}");
        if !is_carried {
            assert_eq!([room.frame(left), room.frame(right)], before);
        }
        assert!(room.requests_in(5.0).is_empty(), "{purpose:?}");
    }
}

#[test]
fn the_mouse_is_left_alone_if_its_user_or_a_program_wants_that() {
    let both = MouseUse {
        modifier: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        drags: true,
        scrolls: true,
    };
    let mut room = Room::new();
    room.open("a");
    assert_eq!(room.use_of_mouse(), Some(both));
    // A game gets all keys, and all that the mouse does as well.
    room.act("take-keys");
    assert_eq!(room.use_of_mouse(), None);
    room.act("take-keys");
    assert_eq!(room.use_of_mouse(), Some(both));
    // One does not need the other.
    let (drag, scroll) = ("drag-with-modifier = false", "scroll-with-modifier = false");
    room.manager.reconfigure(without_bar(drag));
    let only_scrolls = MouseUse {
        drags: false,
        ..both
    };
    assert_eq!(room.use_of_mouse(), Some(only_scrolls));
    room.manager.reconfigure(without_bar(scroll));
    let only_drags = MouseUse {
        scrolls: false,
        ..both
    };
    assert_eq!(room.use_of_mouse(), Some(only_drags));
    let neither = format!("{drag}\n{scroll}");
    room.manager.reconfigure(without_bar(&neither));
    assert_eq!(room.use_of_mouse(), None);
}
