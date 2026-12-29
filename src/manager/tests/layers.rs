//! Going from the tiles to the windows that float, and back.

use super::*;

#[test]
fn a_key_goes_to_the_floating_windows_and_back() {
    let mut room = Room::new();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| room.open(name));
    for window in [c, d] {
        room.desktop().activate(window);
        room.wait(0.2);
        room.act("toggle-floating");
    }
    room.desktop().activate(a);
    room.wait(0.2);
    // Always the one that was used last.
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(d));
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    room.desktop().activate(b);
    room.wait(0.2);
    room.desktop().activate(c);
    room.wait(0.2);
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(b));
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(c));
    // It is in front of the other one, and the cursor has come along.
    let front = room.desktop().windows[0].handle;
    assert_eq!(front, c);
    let cursor = room.desktop().cursor;
    assert!(room.frame(c).contains(cursor), "{cursor:?}");
}

#[test]
fn it_stays_where_it_is_if_there_is_nothing_else() {
    let mut room = Room::new();
    room.act("focus floating");
    let a = room.open("a");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    room.act("toggle-floating");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    // Other workspaces do not count.
    room.act("workspace 2");
    let b = room.open("b");
    room.act("focus floating");
    assert_eq!(room.workspace(), 2);
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn a_floating_window_comes_in_front_of_a_fullscreen_one() {
    let mut room = Room::new();
    let [a, b, c] = ["a", "b", "c"].map(|name| room.open(name));
    room.act("toggle-floating");
    room.desktop().activate(a);
    room.wait(0.2);
    room.desktop().activate(b);
    room.wait(0.2);
    room.desktop().activate(a);
    room.wait(0.2);
    room.act("toggle-fullscreen");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(c));
    assert_eq!(room.desktop().windows[0].handle, c);
    // Nobody could see the other tile.
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    assert_eq!(room.frame(a), WHOLE);
}
