//! What people do with the mouse, and what they see meanwhile.

use super::*;

/// The title bar of a window, a bit from its left edge.
pub const HOLD: Vec2 = vec2(60.0, 15.0);

impl Room {
    pub fn take(&mut self, window: Handle, hold: Vec2) {
        let at = self.frame(window).min() + hold;
        self.desktop().cursor = at;
        self.desktop().window(window).look.is_in_hand = true;
        self.wait(0.03);
    }

    /// Moves the cursor, and has something happen to the window each time.
    fn move_hand(&mut self, window: Handle, by: Vec2, change: impl Fn(Rect, Vec2) -> Rect) {
        let start = self.frame(window);
        let cursor = self.desktop().cursor;
        let steps = (by.length() / 10.0).ceil().max(1.0);
        for step in 1..=steps as u32 {
            let by = by * (f64::from(step) / steps);
            self.desktop().cursor = cursor + by;
            self.desktop()
                .window(window)
                .set_frame(change(start, by).round());
            self.wait(FRAME);
        }
    }

    pub fn carry(&mut self, window: Handle, to: Vec2) {
        let by = to - self.desktop().cursor;
        self.move_hand(window, by, Rect::translated);
    }

    pub fn pull_corner(&mut self, window: Handle, by: Vec2) {
        self.move_hand(window, by, |frame, by| {
            Rect::from_min_size(frame.min(), frame.size() + by)
        });
    }

    pub fn release(&mut self, window: Handle) {
        self.desktop().window(window).look.is_in_hand = false;
        self.wait(0.5);
    }

    fn frames(&self, windows: &[Handle]) -> Vec<Rect> {
        windows.iter().map(|window| self.frame(*window)).collect()
    }

    /// One tile on the left, and two above each other on the right.
    fn three(&mut self) -> [Handle; 3] {
        let a = self.open("a");
        self.desktop().cursor = vec2(1900.0, 500.0);
        let b = self.open("b");
        self.desktop().cursor = vec2(1450.0, 1020.0);
        let c = self.open("c");
        self.wait(0.5);
        let [left, top, bottom] = [a, b, c].map(|window| self.frame(window));
        assert_eq!(left, LEFT);
        assert!(top.x > left.x && top.x == bottom.x && top.y < bottom.y);
        [a, b, c]
    }
}

#[test]
fn a_tile_lands_where_the_others_have_made_room() {
    for from in 0..3 {
        for x in 0..12 {
            for y in 0..6 {
                let mut room = Room::new();
                let all = room.three();
                let (window, spot) = (
                    all[from],
                    vec2(80.0 + 160.0 * f64::from(x), 90.0 + 170.0 * f64::from(y)),
                );
                let others: Vec<_> = all.into_iter().filter(|w| *w != window).collect();
                room.take(window, HOLD);
                room.carry(window, spot);
                // Nobody has a perfectly steady hand, but this is how long one looks at it.
                room.wait(0.2);
                let before = room.frames(&others);
                room.release(window);
                assert_eq!(room.frames(&others), before, "{from} to {spot:?}");
                let landed = room.frame(window);
                assert!(landed.inset(-6.0).contains(spot), "{landed:?} for {spot:?}");
                for other in &before {
                    assert!(!landed.overlaps(*other), "{landed:?} on {other:?}");
                }
            }
        }
    }
}

#[test]
fn the_others_make_room_while_a_tile_is_in_the_hand() {
    let mut room = Room::new();
    let [a, b, c] = room.three();
    let before = room.frames(&[b, c]);
    room.take(a, HOLD);
    // As long as it is close to where it was, nothing happens.
    room.carry(a, vec2(100.0, 40.0));
    room.wait(1.0);
    assert_eq!(room.frames(&[b, c]), before);
    room.carry(a, vec2(1800.0, 900.0));
    room.wait(0.3);
    assert_ne!(room.frames(&[b, c]), before);
    // Whoever changes their mind and brings it back changes nothing.
    room.carry(a, vec2(70.0, 25.0));
    room.wait(0.3);
    assert_eq!(room.frames(&[b, c]), before);
    room.release(a);
    assert_eq!(room.frames(&[b, c]), before);
    assert_eq!(room.frame(a), LEFT);
}

/// As with the escape key, which has Windows put it back at once.
#[test]
fn a_tile_that_goes_back_by_itself_changes_nothing() {
    let mut room = Room::new();
    let all = room.three();
    let before = room.frames(&all);
    room.take(all[0], HOLD);
    room.carry(all[0], vec2(1800.0, 900.0));
    room.wait(0.3);
    room.desktop().window(all[0]).set_frame(before[0]);
    room.release(all[0]);
    assert_eq!(room.frames(&all), before);
}

/// Windows says first that nobody holds it any more, and puts it back or snaps it after that.
#[test]
fn a_tile_may_go_somewhere_right_after_it_was_let_go() {
    let mut room = Room::new();
    let all = room.three();
    let before = room.frames(&all);
    room.take(all[0], HOLD);
    room.carry(all[0], vec2(1800.0, 900.0));
    room.wait(0.3);
    assert_ne!(room.frames(&all[1..]), before[1..]);
    room.desktop().window(all[0]).look.is_in_hand = false;
    room.wait(FRAME);
    room.desktop().window(all[0]).set_frame(before[0]);
    room.wait(0.5);
    assert_eq!(room.frames(&all), before);
}

/// With the keyboard, for example. The cursor is anywhere then.
#[test]
fn a_tile_can_be_moved_without_the_cursor() {
    let landed = |cursor: Vec2| {
        let mut room = Room::new();
        let all = room.three();
        room.desktop().cursor = cursor;
        room.desktop().window(all[0]).look.is_in_hand = true;
        room.wait(0.03);
        room.move_hand(all[0], vec2(500.0, 600.0), Rect::translated);
        room.wait(0.3);
        room.release(all[0]);
        room.frames(&all)
    };
    let expected = landed(LEFT.min() + vec2(LEFT.w / 2.0, 15.0));
    assert!(expected[0].x > LEFT.x);
    for cursor in [vec2(1900.0, 5.0), vec2(1000.0, 1035.0), vec2(3.0, 1060.0)] {
        assert_eq!(landed(cursor), expected, "{cursor:?}");
    }
}

#[test]
fn it_counts_where_the_window_was_let_go_and_not_the_cursor_later() {
    let mut room = Room::new();
    let [a, b, c] = room.three();
    room.take(a, HOLD);
    room.carry(a, vec2(1800.0, 900.0));
    room.wait(0.3);
    let before = room.frames(&[b, c]);
    room.desktop().cursor = vec2(30.0, 30.0);
    room.release(a);
    assert_eq!(room.frames(&[b, c]), before);
    assert!(room.frame(a).contains(vec2(1800.0, 900.0)));
}

/// Windows makes a window larger that is let go at the edge of the screen.
#[test]
fn a_tile_that_windows_snaps_to_an_edge_lands_there_as_a_tile() {
    let mut room = Room::new();
    let [a, b, c] = room.three();
    room.take(a, HOLD);
    room.carry(a, vec2(1918.0, 900.0));
    room.wait(0.3);
    let before = room.frames(&[b, c]);
    let half = Rect::new(960.0, 0.0, 960.0, 1040.0);
    room.desktop().window(a).set_frame(half);
    room.desktop().cursor = vec2(30.0, 30.0);
    room.release(a);
    assert_eq!(room.frames(&[b, c]), before);
    assert!(room.frame(a).x >= 960.0 && room.frame(a) != half);
}

#[test]
fn it_may_take_a_moment_until_somebody_notices_the_hand() {
    let mut room = Room::new();
    let [a, b, c] = room.three();
    room.has_events = false;
    room.wait(1.5);
    let start = room.frame(a).min() + HOLD;
    // It has gone half of the way by the first look, or almost all of it.
    for part in [0.5, 0.95] {
        room.desktop().cursor = start;
        room.desktop().window(a).look.is_in_hand = true;
        let way = vec2(1800.0, 900.0) - start;
        room.desktop().cursor = start + way * part;
        let frame = room.frame(a).translated(way * part).round();
        room.desktop().window(a).set_frame(frame);
        room.wait(1.1);
        room.carry(a, vec2(1800.0, 900.0));
        room.wait(0.3);
        let before = room.frames(&[b, c]);
        room.release(a);
        room.wait(1.0);
        assert_eq!(room.frames(&[b, c]), before);
        assert!(room.frame(a).contains(vec2(1800.0, 900.0)), "{part}");
        // And back.
        room.take(a, HOLD);
        room.wait(1.1);
        room.carry(a, vec2(30.0, 500.0));
        room.wait(0.3);
        room.release(a);
        room.wait(1.0);
    }
}

/// Nothing says when a window has got where it was sent, so the last look may be older.
#[test]
fn a_window_can_be_taken_right_after_it_was_sent_somewhere() {
    let taken_early = || {
        let mut room = Room::new();
        let both = ["a", "b"].map(|name| room.open(name));
        room.has_events = false;
        room.wait(1.5);
        let before = room.frames(&both);
        // This looks at once, and not again while it happens.
        let now = room.desktop().now;
        let action = "toggle-split".parse().unwrap();
        room.manager.perform(&action, now).unwrap();
        while room
            .frames(&both)
            .iter()
            .zip(&before)
            .any(|(now, before)| now == before)
        {
            room.desktop().advance(FRAME);
        }
        let upper = both
            .into_iter()
            .find(|window| room.frame(*window).y < 100.0);
        (room, upper.unwrap(), both)
    };
    // Somebody only clicks.
    let (mut room, upper, both) = taken_early();
    let before = room.frames(&both);
    room.take(upper, HOLD);
    room.release(upper);
    room.wait(1.5);
    assert_eq!(room.frames(&both), before);

    let (mut room, upper, both) = taken_early();
    let lower = both.into_iter().find(|window| *window != upper).unwrap();
    let before = room.frame(upper);
    room.take(upper, before.size() - vec2(1.0, 1.0));
    room.pull_corner(upper, vec2(0.0, -100.0));
    room.wait(1.0);
    room.release(upper);
    room.wait(1.5);
    assert_eq!(room.frame(upper).h, before.h - 100.0);
    assert!((room.frame(lower).y - room.frame(upper).max().y - 10.0).abs() <= 1.0);
}

/// There is no bar that would show it, so the other one would seem to be gone.
#[test]
fn a_tile_that_rests_on_another_one_does_not_hide_it() {
    let mut room = Room::new();
    let all = room.three();
    let middle = room.frame(all[2]).center();
    room.take(all[0], HOLD);
    room.carry(all[0], middle);
    room.wait(3.0);
    room.release(all[0]);
    let frames = room.frames(&all);
    for (index, frame) in frames.iter().enumerate() {
        assert!(room.is_on_screen(all[index]));
        assert!(
            frames[index + 1..]
                .iter()
                .all(|other| !other.overlaps(*frame))
        );
    }
}

#[test]
fn a_tile_can_be_carried_to_another_screen() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let [a, b, c] = room.three();
    // Nobody is there yet, and then there is somebody.
    for (window, others) in [(a, [b, c]), (b, [a, c])] {
        let spot = vec2(2100.0, 500.0);
        room.take(window, HOLD);
        room.carry(window, spot);
        room.wait(0.3);
        let before = room.frames(&others);
        room.release(window);
        assert_eq!(room.frames(&others), before);
        assert!(room.frame(window).contains(spot));
    }
    assert_eq!(room.frame(c), WHOLE);
    assert_eq!(room.frame(a).w, LEFT.w);
}

#[test]
fn what_is_next_to_an_edge_follows_it() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    let [left, right] = match room.frame(a).x < room.frame(b).x {
        true => [a, b],
        false => [b, a],
    };
    room.take(left, vec2(945.0, 500.0));
    for by in [100.0, 200.0, -400.0, 50.0] {
        room.pull_corner(left, vec2(by, 0.0));
        room.wait(0.2);
        let (l, r) = (room.frame(left), room.frame(right));
        assert!((r.x - l.max().x - 10.0).abs() <= 1.0, "{l:?} {r:?}");
    }
    let before = room.frame(right);
    room.release(left);
    assert_eq!(room.frame(right), before);
    assert!((room.frame(left).w - 895.0).abs() <= 1.0);
}

/// Windows does not say that a window moves, so somebody has to look. But the mouse that moves it
/// says something all the time, and that must not keep anybody from looking.
#[test]
fn what_is_next_to_an_edge_keeps_up_with_a_mouse_that_never_rests() {
    let mut room = Room::new();
    let [left, right, _] = room.three();
    room.take(left, vec2(945.0, 500.0));
    room.has_events = false;
    let (start, cursor) = (room.frame(left), room.desktop().cursor);
    let mut furthest = 0.0_f64;
    for step in 1..=80 {
        let by = vec2(5.0 * f64::from(step), 0.0);
        room.desktop().cursor = cursor + by;
        let wider = Rect::from_min_size(start.min(), start.size() + by);
        room.desktop().window(left).set_frame(wider);
        let now = room.desktop().now;
        room.manager.point(now);
        room.wait(FRAME);
        let gap = room.frame(right).x - room.frame(left).max().x;
        furthest = furthest.max((gap - 10.0).abs());
    }
    assert!(furthest <= 40.0, "{furthest} px behind");
}

#[test]
fn a_corner_moves_both_edges_even_if_one_of_them_comes_later() {
    let mut room = Room::new();
    let all = room.three();
    // Those on the right are above each other, and this is the upper one.
    let (a, b, c) = (all[0], all[1], all[2]);
    let before = room.frame(b);
    let bottom_left = vec2(2.0, before.h - 2.0);
    room.take(b, bottom_left);
    let pull =
        |frame: Rect, by: Vec2| Rect::new(frame.x + by.x, frame.y, frame.w - by.x, frame.h + by.y);
    room.move_hand(b, vec2(-150.0, 0.0), pull);
    room.move_hand(b, vec2(0.0, 120.0), pull);
    room.wait(0.2);
    let expected = Rect::new(
        before.x - 150.0,
        before.y,
        before.w + 150.0,
        before.h + 120.0,
    );
    let others = room.frames(&[a, c]);
    room.release(b);
    assert!(os::is_same(room.frame(b), expected), "{:?}", room.frame(b));
    assert_eq!(room.frames(&[a, c]), others);
    assert!((room.frame(a).max().x + 10.0 - expected.x).abs() <= 1.0);
    assert!((room.frame(c).y - expected.max().y - 10.0).abs() <= 1.0);
}

#[test]
fn an_edge_stops_where_there_is_no_more_room() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().cursor = vec2(1900.0, 500.0);
    let b = room.open("b");
    room.desktop().window(b).mood = Mood::Stubborn(vec2(700.0, 0.0));
    room.take(a, vec2(945.0, 500.0));
    room.pull_corner(a, vec2(600.0, 0.0));
    room.wait(1.0);
    room.release(a);
    room.wait(1.0);
    assert_eq!(room.frame(b).w, 700.0);
    assert_eq!(room.frame(a).w, 1190.0);
    // It comes back at once, and not only after the way it could not go.
    room.take(a, vec2(1190.0, 500.0));
    room.pull_corner(a, vec2(-100.0, 0.0));
    room.release(a);
    assert_eq!(room.frame(b).w, 800.0);
}

/// Otherwise it would still be busy with them long after the hand has let go.
#[test]
fn a_slow_program_does_not_get_a_pile_of_requests() {
    for (mood, most) in [(Mood::Busy, 30), (Mood::Hung, 6)] {
        let mut room = Room::new();
        let a = room.open("a");
        room.desktop().cursor = vec2(1900.0, 500.0);
        let b = room.open("b");
        room.desktop().window(b).mood = mood;
        room.take(a, vec2(945.0, 500.0));
        room.desktop().requests.clear();
        for by in [500.0, -500.0, 500.0, -500.0] {
            room.pull_corner(a, vec2(by, 0.0));
        }
        room.pull_corner(a, vec2(200.0, 0.0));
        let requests = room.desktop().requests.len();
        assert!(requests <= most, "{requests} for {mood:?}");
        room.release(a);
        room.desktop().window(b).mood = Mood::Obedient;
        room.wait(3.0);
        assert_eq!(room.frame(b).w, 745.0);
    }
}

#[test]
fn keys_and_other_windows_may_come_in_between() {
    for step in [
        "workspace 2",
        "focus right",
        "move right",
        "toggle-split",
        "toggle-floating",
        "send-to 2",
        "close",
    ] {
        for resizes in [false, true] {
            let mut room = Room::new();
            let all = room.three();
            room.take(all[0], HOLD);
            match resizes {
                true => room.pull_corner(all[0], vec2(200.0, 0.0)),
                false => room.carry(all[0], vec2(1500.0, 800.0)),
            }
            match step {
                "close" => room.desktop().close(all[0]),
                _ => room.act(step),
            }
            room.wait(0.3);
            let d = room.open("d");
            if room.desktop().has(all[0]) {
                room.release(all[0]);
            }
            room.wait(3.0);
            let requests = room.requests_in(10.0);
            assert!(requests.is_empty(), "{step}: {requests:?}");
            assert!(room.manager.ids.contains_key(&d));
        }
    }
}
