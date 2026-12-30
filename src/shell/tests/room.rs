//! Windows that need room.

use super::*;

/// What this window needs is more than half of the screen.
const LARGE: Vec2 = vec2(1000.0, 500.0);

impl Desk {
    fn need(&mut self, id: WindowId, contents: Vec2) {
        self.shell.set_need(id, contents);
        self.shell.make_room();
        self.wait(2.0);
    }

    fn contents(&self, id: WindowId) -> Rect {
        self.shell.contents(id).unwrap()
    }

    fn is_tile(&self, id: WindowId) -> bool {
        !self.shell.windows[&id].is_floating()
    }
}

#[test]
fn a_tile_that_needs_room_gets_it_from_the_one_beside_it() {
    let mut desk = Desk::new(2);
    let [a, b] = [WindowId(1), WindowId(2)];
    desk.need(a, LARGE);
    assert_eq!(desk.contents(a).w, LARGE.x);
    assert_eq!(desk.shell.need(a), LARGE);
    assert!(desk.contents(b).x > desk.contents(a).max().x);
    desk.need(a, Vec2::ZERO);
    assert_eq!(desk.contents(a).w, desk.contents(b).w);
}

#[test]
fn a_tile_that_does_not_fit_floats_until_it_does() {
    let mut desk = Desk::new(2);
    let [a, b] = [WindowId(1), WindowId(2)];
    let before = [a, b].map(|id| desk.shell.windows[&id].slot());
    desk.need(a, LARGE);
    desk.need(b, vec2(600.0, 0.0));
    // It is the one that lacks more.
    assert!(!desk.is_tile(a) && desk.is_tile(b));
    assert!(desk.shell.is_out_of_room(a));
    assert_eq!(desk.contents(a).w, LARGE.x);
    assert!(desk.contents(a).h >= LARGE.y);
    let (slot, usable) = (desk.shell.windows[&a].slot(), desk.shell.screens[0].usable);
    assert_eq!(slot.within(usable), Some(slot));
    assert_eq!(desk.shell.focused(), Some(b));
    let moved = desk.shell.windows[&a].slot().translated(vec2(30.0, 20.0));
    desk.shell.float_at(a, moved);
    desk.need(b, Vec2::ZERO);
    assert!(desk.is_tile(a) && !desk.shell.is_out_of_room(a));
    // It floats again where somebody has put it.
    desk.need(b, vec2(600.0, 0.0));
    assert_eq!(desk.shell.windows[&a].slot(), moved);
    desk.need(b, Vec2::ZERO);
    desk.need(a, Vec2::ZERO);
    assert_eq!([a, b].map(|id| desk.shell.windows[&id].slot()), before);
}

#[test]
fn a_tile_that_did_not_fit_is_one_again_where_there_is_room() {
    let mut desk = Desk::new(2);
    let [a, b] = [WindowId(1), WindowId(2)];
    desk.need(b, vec2(600.0, 0.0));
    desk.need(a, LARGE);
    desk.shell.focus(a);
    desk.shell.send_to(4);
    desk.shell.make_room();
    desk.shell.switch_to(4);
    desk.wait(2.0);
    assert!(desk.is_tile(a));
    assert_eq!(desk.shell.windows[&a].slot(), desk.shell.tiling_area(0));
}

#[test]
fn whoever_wants_a_tile_gets_one_without_enough_room_as_well() {
    let mut desk = Desk::new(2);
    let [a, b] = [WindowId(1), WindowId(2)];
    desk.need(b, vec2(600.0, 0.0));
    desk.need(a, LARGE);
    assert!(!desk.is_tile(a));
    for is_tile in [true, false] {
        desk.shell.toggle_floating(a);
        desk.shell.make_room();
        assert_eq!(desk.is_tile(a), is_tile);
        assert!(desk.is_tile(b));
        // It floats because somebody wants that, so it stays that way.
        assert!(!desk.shell.is_out_of_room(a));
    }
}

#[test]
fn nothing_floats_in_front_of_a_video() {
    let mut desk = Desk::new(2);
    let [a, b] = [WindowId(1), WindowId(2)];
    desk.shell.set_fullscreen(b, Some(Real));
    desk.need(b, vec2(600.0, 0.0));
    desk.need(a, LARGE);
    assert!(desk.is_tile(a));
    desk.shell.set_fullscreen(b, None);
    desk.shell.make_room();
    assert!(!desk.is_tile(a));
}

#[test]
fn a_window_that_is_gone_needs_nothing() {
    let mut desk = Desk::new(2);
    desk.need(WindowId(1), LARGE);
    desk.shell.close(WindowId(1));
    desk.shell.make_room();
    desk.wait(2.0);
    assert_eq!(desk.shell.need(WindowId(1)), Vec2::ZERO);
    let slot = desk.shell.windows[&WindowId(2)].slot();
    assert_eq!(slot, desk.shell.tiling_area(0));
}
