//! Windows that cannot be as small as their tile.

use super::*;

impl Room {
    /// Opens a window that never gets smaller than this.
    pub fn open_stubborn(&mut self, name: &str, least: Vec2) -> Handle {
        let handle = self.desktop().open(name);
        self.desktop().window(handle).mood = Mood::Stubborn(least);
        self.wait(1.0);
        handle
    }

    fn is_tile(&self, handle: Handle) -> bool {
        !self.window(handle).is_floating()
    }

    fn need(&self, handle: Handle) -> Vec2 {
        self.manager.shell.need(self.manager.ids[&handle])
    }

    fn assert_no_overlap(&self, windows: &[Handle]) {
        for (index, a) in windows.iter().enumerate() {
            for b in &windows[index + 1..] {
                let (a, b) = (self.frame(*a), self.frame(*b));
                assert!(!a.overlaps(b), "{a:?} covers {b:?}");
            }
        }
    }
}

#[test]
fn a_new_window_gets_the_room_it_needs() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.desktop().open("b");
    room.desktop().window(b).mood = Mood::Stubborn(vec2(1200.0, 700.0));
    // One does not see it for long.
    room.wait(0.25);
    assert_eq!(room.frame(b).w, 1200.0);
    assert_eq!(room.frame(a).w, 690.0);
    room.assert_no_overlap(&[a, b]);
    room.desktop().close(b);
    room.wait(0.5);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_window_that_does_not_move_at_all_gets_the_room_it_needs() {
    let mut room = Room::new();
    // The new one opens at the right, so this one stays in its corner.
    room.desktop().cursor = vec2(1900.0, 500.0);
    let a = room.open_stubborn("a", vec2(1200.0, 0.0));
    let b = room.open("b");
    room.wait(1.0);
    assert_eq!(room.frame(a), Rect::new(10.0, 10.0, 1200.0, 1020.0));
    room.assert_no_overlap(&[a, b]);
    assert!(room.requests_in(30.0).is_empty());
}

#[test]
fn a_program_that_is_only_slow_does_not_get_more_room() {
    for seconds in [0.1, 0.3, 0.7, 2.0, 4.0] {
        let mut room = Room::new();
        room.desktop().cursor = vec2(1900.0, 500.0);
        let a = room.open("a");
        room.desktop().window(a).mood = Mood::Busy;
        let b = room.open("b");
        room.wait(seconds);
        assert_eq!(room.need(a), Vec2::ZERO, "after {seconds} s");
        room.desktop().window(a).mood = Mood::Obedient;
        room.wait(8.0);
        assert_eq!([a, b].map(|w| room.frame(w)), [LEFT, RIGHT]);
    }
}

#[test]
fn a_terminal_does_not_get_more_room() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().window(a).mood = Mood::Terminal(22.0);
    let b = room.open("b");
    for _ in 0..5 {
        room.act("resize left");
        room.act("resize right");
    }
    room.wait(5.0);
    assert_eq!(room.need(a), Vec2::ZERO);
    assert_eq!(room.window(a).slot().w, room.window(b).slot().w);
}

#[test]
fn a_window_that_does_not_fit_floats_until_it_does() {
    let mut room = Room::new();
    let a = room.open_stubborn("a", vec2(900.0, 0.0));
    let b = room.open_stubborn("b", vec2(1400.0, 600.0));
    assert!(room.is_tile(a) && !room.is_tile(b));
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.frame(b).w, 1400.0);
    assert_eq!(room.desktop().foreground, Some(b));
    assert!(
        room.manager
            .report()
            .unwrap()
            .contains("\"is_out_of_room\":true")
    );
    assert!(room.requests_in(30.0).is_empty());
    room.desktop().close(a);
    room.wait(0.5);
    assert!(room.is_tile(b));
    assert_eq!(room.frame(b), WHOLE);
}

#[test]
fn whoever_wants_a_tile_gets_one_all_the_same() {
    let mut room = Room::new();
    let a = room.open_stubborn("a", vec2(900.0, 0.0));
    let b = room.open_stubborn("b", vec2(1400.0, 600.0));
    room.act("toggle-floating");
    room.wait(6.0);
    assert!(room.is_tile(a) && room.is_tile(b));
    assert!(room.requests_in(30.0).is_empty());
    room.act("toggle-floating");
    room.wait(2.0);
    assert!(!room.is_tile(b));

    let rule = "[[rule]]\napp-id = \"b\"\nfloating = false";
    let mut room = Room::with(rule, |_| {});
    room.open_stubborn("a", vec2(900.0, 0.0));
    let b = room.open_stubborn("b", vec2(1400.0, 600.0));
    assert!(room.is_tile(b));
}

#[test]
fn a_window_that_can_get_smaller_after_all_does() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open_stubborn("b", vec2(1200.0, 0.0));
    assert_eq!(room.need(b).x, 1200.0);
    // Its program shows something else, and makes it smaller by itself.
    room.desktop().window(b).mood = Mood::Obedient;
    let frame = room.frame(b);
    let small = Rect::new(frame.x, frame.y, 700.0, frame.h);
    room.desktop().window(b).set_frame(small);
    room.wait(1.0);
    assert_eq!(room.need(b), Vec2::ZERO);
    assert_eq!(room.frame(a).w, room.frame(b).w);
}

#[test]
fn what_a_window_needs_on_one_screen_says_nothing_about_another() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    let b = room.open_stubborn("b", vec2(1200.0, 0.0));
    assert_eq!(room.need(b).x, 1200.0);
    room.desktop().window(b).mood = Mood::Stubborn(vec2(600.0, 0.0));
    room.act("move right");
    room.act("move right");
    room.wait(1.0);
    assert!(room.frame(b).x >= 1920.0);
    assert_eq!(room.need(b), Vec2::ZERO);
    assert_eq!(room.frame(a), WHOLE);
}

/// As it was on a real desktop.
#[test]
fn six_windows_on_one_screen_do_not_cover_each_other() {
    let mut room = Room::with("", |desktop| {
        for (name, least) in [
            ("thunderbird", vec2(450.0, 120.0)),
            ("waterfox", vec2(450.0, 120.0)),
            ("LM Studio", vec2(500.0, 300.0)),
            ("waterfox", vec2(450.0, 120.0)),
            ("AppleMusic", vec2(1082.0, 421.0)),
            ("alacritty", vec2(100.0, 80.0)),
        ] {
            let handle = desktop.open(name);
            desktop.window(handle).mood = Mood::Stubborn(least);
        }
    });
    room.wait(3.0);
    let all: Vec<_> = room.desktop().windows.iter().map(|w| w.handle).collect();
    let (tiles, floating): (Vec<_>, Vec<_>) = all.iter().partition(|w| room.is_tile(**w));
    room.assert_no_overlap(&tiles);
    let floating: Vec<_> = floating
        .iter()
        .map(|w| room.desktop().window(*w).names.app_id.clone())
        .collect();
    assert_eq!(floating, ["AppleMusic"]);
    assert!(room.requests_in(30.0).is_empty());
}

/// On a real desktop the terminal got narrower by that.
#[test]
fn a_tile_between_two_that_need_room_can_be_made_larger() {
    let mut room = Room::new();
    let widths = [450.0, 450.0, 500.0, 502.0, 100.0];
    let all = widths.map(|w| room.open_stubborn("app", vec2(w, 80.0)));
    for step in ["move left", "move right", "toggle-split", "toggle-split"] {
        room.act(step);
    }
    room.wait(1.0);
    for step in ["resize right", "resize left"] {
        let before = room.frame(all[4]).w;
        room.act(step);
        room.wait(1.0);
        let now = room.frame(all[4]).w;
        assert!(now >= before, "{step}: {before} to {now}");
        room.assert_no_overlap(&all);
    }
}

/// While it is still busy with what it was asked before, it looks as if it did not get smaller.
#[test]
fn a_slow_program_that_somebody_resizes_with_a_key_can_still_get_small() {
    for glide_time in [0, 200] {
        for pace in [0.05, 0.12, 0.25] {
            let mut config = without_bar("");
            config.layout.glide_time = glide_time;
            let mut room = Room::with_config(config, |_| {});
            room.desktop().cursor = vec2(1900.0, 500.0);
            let a = room.open("a");
            let b = room.open("b");
            room.wait(1.0);
            assert_eq!([room.frame(a), room.frame(b)], [LEFT, RIGHT]);
            room.desktop().window(a).mood = Mood::Slow(pace);
            for _ in 0..8 {
                let now = room.desktop().now;
                room.manager
                    .perform(&"resize left".parse().unwrap(), now)
                    .unwrap();
                room.wait(0.033);
                assert_eq!(room.need(a), Vec2::ZERO, "{glide_time} {pace}");
            }
            for _ in 0..100 {
                room.wait(0.05);
                assert_eq!(room.need(a), Vec2::ZERO, "{glide_time} {pace}");
            }
            let edge = room.frame(a).max().x;
            assert!(edge < LEFT.max().x - 300.0, "{edge}");
            assert_eq!(room.frame(b).x, edge + 10.0);
        }
    }
}
