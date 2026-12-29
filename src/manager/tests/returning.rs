//! Windows that were put away and come back the way they were.

use super::*;

const PLACE: Rect = Rect::new(700.0, 200.0, 600.0, 400.0);

impl Room {
    fn floats(&self, window: Handle) -> bool {
        self.window(window).is_floating()
    }

    /// Has the focused window float, and puts it somewhere.
    fn float(&mut self, window: Handle, place: Rect) {
        self.act("toggle-floating");
        assert!(self.floats(window));
        self.desktop().window(window).set_frame(place);
        self.wait(0.5);
        assert_eq!(self.frame(window), place);
    }

    fn minimise_with_mouse(&mut self, window: Handle) {
        self.desktop()
            .change(window, |look| look.is_minimised = true);
        self.wait(0.3);
    }

    fn click_in_taskbar(&mut self, window: Handle) {
        self.desktop().window(window).look.is_minimised = false;
        self.desktop().activate(window);
        self.wait(0.3);
    }
}

#[test]
fn a_window_that_floats_still_does_after_it_was_minimised() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.float(b, PLACE);
    room.act("minimise");
    room.act("restore");
    assert!(room.floats(b));
    assert_eq!([room.frame(a), room.frame(b)], [WHOLE, PLACE]);
    assert_eq!(room.desktop().foreground, Some(b));
    // With the mouse it is no different.
    room.minimise_with_mouse(b);
    room.click_in_taskbar(b);
    assert!(room.floats(b));
    assert_eq!(room.frame(b), PLACE);
    // Once it is a tile again, that is how it comes back.
    room.act("toggle-floating");
    room.act("minimise");
    room.act("restore");
    assert!(!room.floats(b));
    assert_eq!([room.frame(a).w, room.frame(b).w], [LEFT.w; 2]);
    room.wait(1.0);
    assert!(room.requests_in(30.0).is_empty());
}

#[test]
fn it_is_in_the_same_place_on_another_workspace() {
    let mut room = Room::new();
    let a = room.open("a");
    room.float(a, PLACE);
    room.act("workspace 2");
    // Now it is parked where nobody can see it, and does not know its place any more.
    room.minimise_with_mouse(a);
    room.click_in_taskbar(a);
    assert_eq!(room.workspace(), 2);
    assert!(room.floats(a));
    assert_eq!(room.frame(a), PLACE);
}

#[test]
fn on_another_screen_it_keeps_its_size() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    room.float(a, PLACE);
    room.minimise_with_mouse(a);
    room.act("workspace 2");
    room.act("restore");
    assert!(room.floats(a));
    let frame = room.frame(a);
    assert_eq!(frame.size(), PLACE.size());
    assert!(Rect::new(1920.0, 0.0, 1920.0, 1080.0).contains(frame.center()));
}

#[test]
fn what_its_user_has_done_counts_more_than_a_rule() {
    let rule =
        "[[rule]]\napp-id = \"f\"\nfloating = true\nsize = [500, 300]\nposition = [1.0, 1.0]";
    let mut room = Room::with(rule, |_| {});
    let f = room.open("f");
    assert_eq!(room.frame(f).size(), vec2(500.0, 300.0));
    room.desktop().window(f).set_frame(PLACE);
    room.wait(0.5);
    room.act("minimise");
    room.act("restore");
    assert_eq!(room.frame(f), PLACE);
    room.act("toggle-floating");
    assert_eq!(room.frame(f), WHOLE);
    room.act("minimise");
    room.act("restore");
    assert!(!room.floats(f));
    assert_eq!(room.frame(f), WHOLE);
    // A new one is not the same window.
    room.desktop().close(f);
    room.wait(0.5);
    let new = room.open("f");
    assert_eq!(room.frame(new).size(), vec2(500.0, 300.0));
}

#[test]
fn one_that_only_floats_for_want_of_room_is_a_tile_again() {
    let mut room = Room::new();
    let a = room.open_stubborn("a", vec2(900.0, 0.0));
    let b = room.open_stubborn("b", vec2(1400.0, 600.0));
    assert!(room.floats(b));
    room.act("minimise");
    room.desktop().close(a);
    room.wait(0.5);
    room.act("restore");
    room.wait(0.5);
    assert!(!room.floats(b));
    assert_eq!(room.frame(b), WHOLE);
}

/// Windows hides those that are on another one of its own desktops.
#[test]
fn it_also_floats_when_it_comes_back_from_another_desktop() {
    let mut room = Room::new();
    let a = room.open("a");
    room.float(a, PLACE);
    room.desktop().change(a, |look| look.is_cloaked = true);
    room.wait(1.0);
    assert!(!room.manager.ids.contains_key(&a));
    room.desktop().window(a).look.is_cloaked = false;
    room.wait(0.3);
    assert!(room.floats(a));
    assert_eq!(room.frame(a), PLACE);
}
