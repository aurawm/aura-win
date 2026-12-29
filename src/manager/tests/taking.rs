//! Taking a window along to another workspace.

use super::*;

#[test]
fn whoever_takes_a_window_along_goes_with_it() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("take-to 3");
    assert_eq!(room.workspace(), 3);
    assert_eq!(room.frame(b), WHOLE);
    assert!(!room.is_on_screen(a));
    assert_eq!(room.desktop().foreground, Some(b));
    room.wait(1.0);
    assert!(room.requests_in(30.0).is_empty());
    // It is the last one that was used there as well.
    room.act("workspace last");
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.desktop().foreground, Some(a));
    room.act("take-to 3");
    assert_eq!([room.frame(a).w, room.frame(b).w], [LEFT.w; 2]);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn one_that_floats_goes_on_floating() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("toggle-floating");
    let place = room.frame(a);
    room.act("take-to 2");
    assert_eq!(room.workspace(), 2);
    assert!(room.window(a).is_floating());
    assert_eq!(room.frame(a), place);
}

#[test]
fn nobody_goes_anywhere_without_a_window() {
    let mut room = Room::new();
    room.act("take-to 3");
    assert_eq!(room.workspace(), 1);
    let a = room.open("a");
    room.act("take-to 1");
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn it_goes_to_the_screen_that_shows_the_workspace() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    room.act("take-to 2");
    assert_eq!(room.workspace(), 2);
    let area = Rect::new(1920.0, 0.0, 1920.0, 1080.0);
    assert!(area.contains(room.frame(a).center()));
    assert_eq!(room.desktop().foreground, Some(a));
    // The cursor comes along, or the next window would open on the other screen.
    let cursor = room.desktop().cursor;
    assert!(area.contains(cursor), "{cursor:?}");
}

#[test]
fn a_window_from_the_scratchpad_stays_where_it_is_taken() {
    let mut room = Room::new();
    room.open("a");
    let b = room.open("b");
    room.act("send-to scratchpad");
    room.act("scratchpad");
    assert_eq!(room.desktop().foreground, Some(b));
    room.act("take-to 4");
    assert_eq!(room.workspace(), 4);
    room.act("scratchpad");
    assert!(room.is_on_screen(b));
    assert_eq!(room.window(b).cell().workspace, 3);
}
