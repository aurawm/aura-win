//! The workspace that comes to wherever the user is.

use super::*;

#[test]
fn the_scratchpad_comes_to_wherever_the_user_is() {
    let mut desk = Desk::new(2);
    let id = WindowId(2);
    desk.shell.stow(id);
    // What is left takes the room and the focus.
    assert_eq!(desk.slot(1), Rect::new(10.0, 10.0, 1580.0, 880.0));
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    assert!(desk.shell.is_stowed(id) && !desk.shell.windows[&id].is_visible());
    desk.wait(1.0);
    assert!(!desk.shell.is_around(id));
    let area = Rect::new(10.0, 10.0, 1580.0, 880.0);

    for workspace in [0, 3] {
        desk.shell.switch_to(workspace);
        desk.shell.toggle_scratchpad();
        assert_eq!(desk.shell.focused(), Some(id));
        assert!(desk.shell.windows[&id].is_floating());
        assert_eq!(desk.slot(2).center(), area.center());
        desk.wait(1.0);
        // It is an ordinary window there, and comes back to where it was left.
        desk.shell.toggle_scratchpad();
        assert!(desk.shell.is_stowed(id));
        assert_ne!(desk.shell.focused(), Some(id));
        desk.wait(1.0);
    }
}

#[test]
fn the_scratchpad_remembers_places_and_the_order_of_windows() {
    let mut desk = Desk::new(1);
    let [a, b] = [0, 1].map(|_| desk.open(Some(vec2(400.0, 300.0))));
    for _ in 0..3 {
        desk.shell.move_side(Side::Left, KEY_STEP);
    }
    let places = [desk.slot(a.0), desk.slot(b.0)];
    assert_ne!(places[0], places[1]);
    desk.shell.stow(b);
    desk.shell.stow(a);
    desk.shell.toggle_scratchpad();
    assert_eq!([desk.slot(a.0), desk.slot(b.0)], places);
    let order = desk.shell.stacking();
    desk.shell.toggle_scratchpad();
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.shell.toggle_scratchpad();
    assert_eq!(desk.shell.stacking(), order);

    // One that somebody makes a tile, or sends elsewhere, does not go back.
    desk.shell.toggle_floating(a);
    desk.shell.focus(b);
    desk.shell.send_to(5);
    desk.shell.toggle_scratchpad();
    assert!(!desk.shell.is_stowed(a) && !desk.shell.is_stowed(b));
}

#[test]
fn former_tiles_in_the_scratchpad_do_not_hide_each_other() {
    let mut desk = Desk::new(12);
    for id in 1..=12 {
        desk.shell.stow(WindowId(id));
    }
    desk.shell.toggle_scratchpad();
    let area = Rect::new(10.0, 10.0, 1580.0, 880.0);
    let places: Vec<_> = (1..=4).map(|id| desk.slot(id)).collect();
    for (i, place) in places.iter().enumerate() {
        assert_eq!(place.within(area), Some(*place));
        assert!(!places[..i].contains(place), "{places:?}");
    }
}

#[test]
fn a_window_from_the_scratchpad_can_be_in_front_of_a_fullscreen_one() {
    let mut desk = Desk::new(2);
    desk.shell.stow(WindowId(2));
    desk.shell.set_fullscreen(WindowId(1), Some(Real));
    desk.shell.toggle_scratchpad();
    let middle = desk.slot(2).center();
    assert_eq!(desk.shell.window_at(middle), Some(WindowId(2)));
    // If it is behind, somebody who asks for it wants to see it.
    desk.shell.focus(WindowId(1));
    desk.shell.toggle_scratchpad();
    assert_eq!(desk.shell.window_at(middle), Some(WindowId(2)));
    assert!(desk.shell.is_fullscreen(WindowId(1)));
    desk.shell.toggle_scratchpad();
    assert!(desk.shell.is_stowed(WindowId(2)));
}

#[test]
fn a_program_can_show_its_window_from_the_scratchpad() {
    let mut desk = Desk::new(1);
    let ids = [0, 1].map(|_| desk.open(Some(vec2(400.0, 300.0))));
    desk.shell.stow(ids[0]);
    desk.shell.stow(ids[1]);
    desk.shell.show(ids[0]);
    assert_eq!(desk.shell.focused(), Some(ids[0]));
    assert_eq!(desk.shell.active_workspace(), 0);
    // A dialog goes where the window goes that it belongs to.
    let spot = Spot::Over(ids[0]);
    let size = vec2(200.0, 100.0);
    let dialog = (desk.shell).open(desk.shell.active_cell(), Some(Floating { size, spot }));
    desk.shell.toggle_scratchpad();
    assert!(desk.shell.is_stowed(dialog));
}

#[test]
fn the_scratchpad_works_on_every_screen() {
    let mut desk = Desk::new(1);
    let small = Rect::new(1600.0, 0.0, 1280.0, 720.0);
    let id = desk.open(Some(vec2(700.0, 500.0)));
    let place = desk.slot(id.0);
    desk.shell.stow(id);
    desk.wait(1.0);
    desk.shell.add_screen("B".into(), small);
    desk.shell.pointer_moved(small.center());
    desk.shell.toggle_scratchpad();
    let there = desk.slot(id.0);
    assert_eq!(there.within(small), Some(there));
    // It came from above, and not across the other screen.
    let body = desk.shell.body(id).unwrap().upright_rect();
    assert!(body.max().y <= 0.0 && body.x >= small.x, "{body:?}");
    desk.shell.toggle_scratchpad();
    desk.shell.remove_screen("B");
    desk.shell.toggle_scratchpad();
    assert_eq!(desk.slot(id.0), place);
}
