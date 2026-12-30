//! Windows that somebody maximises.

use super::*;

#[test]
fn a_window_that_somebody_maximises_is_fullscreen_until_they_restore_it() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    room.wait(3.0);
    room.desktop().activate(a);
    let before = room.frame(a);
    room.desktop().maximise(a);
    room.wait(0.5);
    let large = room.frame(a);
    assert_eq!(large, Rect::new(0.0, 0.0, 1920.0, 1040.0));
    assert!(room.requests_in(5.0).is_empty());

    // It is still maximised after a look at another workspace.
    room.act("workspace 2");
    assert!(!room.is_on_screen(a));
    room.act("workspace 1");
    assert_eq!(room.frame(a), large);
    assert!(room.desktop().window(a).look.is_maximised);

    room.desktop().window(a).look.is_maximised = false;
    room.desktop().window(a).set_frame(before);
    room.wait(0.5);
    assert_eq!(room.frame(a), before);
    assert_eq!(room.frame(b).w, before.w);
}

/// Others may open or close meanwhile, so it may not have been where it belongs yet.
#[test]
fn a_window_that_somebody_maximises_on_its_way_stays_so() {
    for pause in [0.02, 0.05, 0.1, 0.2, 0.4] {
        let mut room = Room::new();
        let a = room.open("a");
        room.wait(3.0);
        room.desktop().open("b");
        room.wait(pause);
        room.desktop().activate(a);
        room.desktop().maximise(a);
        room.wait(1.0);
        assert!(
            room.desktop().window(a).look.is_maximised,
            "after {pause} s"
        );
        assert_eq!(room.frame(a), Rect::new(0.0, 0.0, 1920.0, 1040.0));
        room.desktop().window(a).look.is_maximised = false;
        room.wait(1.0);
        assert!(room.frame(a).w < 1000.0, "after {pause} s");
    }
}

/// That is not a program that insists on something.
#[test]
fn a_window_can_be_maximised_again_and_again() {
    for pause in [0.02, 0.05, 0.1, 0.3, 0.9] {
        let mut room = Room::with_bar("", |_| {});
        let a = room.open("a");
        room.wait(3.0);
        let tile = room.frame(a);
        for _ in 0..12 {
            room.desktop().maximise(a);
            room.wait(pause);
            room.desktop().window(a).look.is_maximised = false;
            room.wait(pause);
        }
        room.wait(1.0);
        assert_eq!(room.frame(a), tile, "{pause}");
        room.desktop().maximise(a);
        room.wait(1.0);
        let large = room.desktop().window(a).look.outer;
        assert_eq!(large, Rect::new(0.0, 26.0, 1920.0, 1014.0), "{pause}");
    }
}

/// Somebody may restore it and maximise it again before anybody looks.
#[test]
fn a_maximised_window_that_keeps_coming_back_too_large_is_not_given_up() {
    let mut room = Room::with_bar("", |_| {});
    let a = room.open("a");
    room.wait(3.0);
    for _ in 0..12 {
        room.desktop().maximise(a);
        room.wait(0.2);
    }
    room.wait(8.0);
    let large = Rect::new(0.0, 26.0, 1920.0, 1014.0);
    assert_eq!(room.desktop().window(a).look.outer, large);
    // The same so fast that nobody ever sees it where it belongs.
    for _ in 0..600 {
        room.desktop().advance(FRAME);
        room.desktop().maximise(a);
        let now = room.desktop().now;
        room.manager.reconcile(now);
    }
    assert_ne!(room.desktop().window(a).look.outer, large);
    room.wait(12.0);
    assert_eq!(room.desktop().window(a).look.outer, large);
}

#[test]
fn a_window_that_starts_maximised_is_a_tile() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    room.wait(0.05);
    room.desktop().maximise(a);
    room.wait(1.0);
    assert!(!room.desktop().window(a).look.is_maximised);
    assert_eq!(room.frame(a), WHOLE);
}
