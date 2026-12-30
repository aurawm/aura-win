//! Windows that have the screen to themselves.

use super::*;

#[test]
fn fullscreen_covers_the_screen_and_gives_the_tile_back() {
    let mut desk = Desk::new(2);
    desk.shell.set_fullscreen(WindowId(1), Some(Real));
    assert_eq!(desk.slots(), [SCREEN, RIGHT]);
    assert_eq!(desk.shell.window_at(RIGHT.center()), Some(WindowId(1)));
    desk.shell.focus(WindowId(1));
    desk.shell.focus_side(Side::Right);
    assert_eq!(desk.shell.focused(), Some(WindowId(1)), "2 is covered");
    desk.shell.set_fullscreen(WindowId(1), None);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
}

#[test]
fn pseudo_fullscreen_leaves_room_for_bars_and_the_margin() {
    let mut desk = Desk::new(2);
    let usable = Rect::new(0.0, 30.0, 1600.0, 870.0);
    desk.shell.update_screen("A", SCREEN, usable);
    let tiles = desk.slots();
    let floating = desk.open(Some(vec2(400.0, 300.0)));
    desk.wait(2.0);

    desk.shell.hover(WindowId(1));
    desk.shell.set_fullscreen(WindowId(1), Some(Pseudo));
    assert_eq!(desk.slot(1), usable.inset(10.0));
    assert_eq!(desk.shell.covering(0), None, "bars are not covered");
    assert!(!desk.shell.covers_screen(WindowId(1)), "it has a border");
    let center = desk.slot(floating.0).center();
    assert_eq!(desk.shell.window_at(center), Some(WindowId(1)));
    desk.wait(2.0);
    desk.assert_at_rest();

    desk.shell.set_fullscreen(WindowId(1), Some(Real));
    assert_eq!(desk.slot(1), SCREEN);
    assert_eq!(desk.shell.covering(0), Some(WindowId(1)));
    desk.shell.set_fullscreen(WindowId(1), Some(Pseudo));
    assert_eq!(desk.slot(1), usable.inset(10.0));
    desk.shell.set_fullscreen(WindowId(1), None);
    assert_eq!(desk.slots()[..2], tiles);
    assert_eq!(desk.shell.window_at(center), Some(floating));
}

#[test]
fn a_program_knows_about_fullscreen_if_it_asked_or_has_the_whole_screen() {
    let id = WindowId(1);
    let mut desk = Desk::new(2);
    let knows = |desk: &Desk| desk.shell.is_fullscreen_to_program(id);
    let area = SCREEN.inset(10.0);

    desk.shell.set_fullscreen(id, Some(Pseudo));
    assert_eq!((desk.slot(1), knows(&desk)), (area, false));
    // A video in a window that the user has made larger already.
    desk.shell.request_fullscreen(id, Some(Pseudo));
    assert_eq!((desk.slot(1), knows(&desk)), (area, true));
    desk.shell.request_fullscreen(id, None);
    assert_eq!((desk.slot(1), knows(&desk)), (area, false));
    desk.shell.request_fullscreen(id, None);
    assert_eq!(desk.slot(1), area, "it was the user who wanted that");
    desk.shell.set_fullscreen(id, None);
    assert_eq!(desk.slot(1), LEFT);

    // A video in an ordinary window.
    desk.shell.request_fullscreen(id, Some(Pseudo));
    assert_eq!((desk.slot(1), knows(&desk)), (area, true));
    desk.shell.set_fullscreen(id, Some(Real));
    assert_eq!((desk.slot(1), knows(&desk)), (SCREEN, true));
    desk.shell.request_fullscreen(id, Some(Pseudo));
    assert_eq!(desk.slot(1), SCREEN, "asking again takes nothing away");
    desk.shell.request_fullscreen(id, None);
    assert_eq!((desk.slot(1), knows(&desk)), (LEFT, false));

    desk.shell.set_fullscreen(id, Some(Real));
    assert!(knows(&desk));
    desk.shell.request_fullscreen(id, None);
    assert_eq!(desk.slot(1), LEFT, "a program can always leave the screen");
}

#[test]
fn a_window_pulled_out_of_fullscreen_is_not_in_the_way() {
    for kind in [Pseudo, Real] {
        let mut desk = Desk::new(2);
        desk.shell.set_fullscreen(WindowId(1), Some(kind));
        desk.wait(2.0);
        desk.grab(1, vec2(0.5, 0.05));
        desk.move_to(desk.cursor + vec2(300.0, 200.0), 1.0);
        assert!(!desk.shell.is_fullscreen(WindowId(1)));
        let size = desk.shell.body(WindowId(1)).unwrap().extent();
        assert!((size - LEFT.size()).length() < 5.0, "it is {size:?}");
    }
}

#[test]
fn keys_change_nothing_behind_a_fullscreen_window() {
    for kind in [Pseudo, Real] {
        for floats in [false, true] {
            let mut desk = Desk::new(3);
            if floats {
                desk.shell.toggle_floating(WindowId(1));
            }
            desk.shell.focus(WindowId(1));
            let before = desk.slots();
            desk.shell.set_fullscreen(WindowId(1), Some(kind));
            desk.shell.resize_side(Side::Right, KEY_STEP);
            desk.shell.toggle_split();
            assert!(
                !desk.shell.move_side(Side::Right, KEY_STEP),
                "there is nowhere to go"
            );
            assert!(desk.shell.is_fullscreen(WindowId(1)));
            desk.shell.set_fullscreen(WindowId(1), None);
            assert_eq!(desk.slots(), before);
        }
    }
}

#[test]
fn a_window_dropped_on_another_screen_leaves_no_fullscreen_behind() {
    let mut desk = Desk::new(1);
    let right = SCREEN.translated(vec2(1600.0, 0.0));
    desk.shell.add_screen("B".into(), right);
    let id = desk.open(Some(vec2(400.0, 300.0)));
    desk.grab(id.0, vec2(0.5, 0.5));
    desk.shell.request_fullscreen(id, Some(Real));
    desk.move_to(right.center(), 0.3);
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.shell.screen_of(id), Some(1));
    assert_eq!([0, 1].map(|screen| desk.shell.covering(screen)), [None; 2]);
}

#[test]
fn what_has_the_focus_is_not_behind_a_fullscreen_window() {
    for kind in [Pseudo, Real] {
        // A program that brings up a tile ends the fullscreen of another one.
        let mut desk = Desk::new(2);
        desk.shell.set_fullscreen(WindowId(1), Some(kind));
        desk.shell.show(WindowId(2));
        assert_eq!(desk.shell.focused(), Some(WindowId(2)));
        assert!(!desk.shell.is_fullscreen(WindowId(1)));
        assert_eq!(desk.slots(), [LEFT, RIGHT]);

        // One that floats comes to the front instead.
        let floating = desk.open(Some(vec2(300.0, 200.0)));
        desk.shell.set_fullscreen(WindowId(1), Some(kind));
        assert_eq!(desk.shell.focused(), Some(WindowId(1)));
        assert_eq!(desk.shell.window_at(SCREEN.center()), Some(WindowId(1)));
        desk.shell.show(floating);
        assert_eq!(desk.shell.focused(), Some(floating));
        assert_eq!(desk.shell.window_at(SCREEN.center()), Some(floating));
        assert!(desk.shell.is_fullscreen(WindowId(1)));

        // A program that covers everything gets the focus along with that.
        desk.shell.set_fullscreen(WindowId(1), None);
        desk.shell.focus(WindowId(2));
        desk.shell.request_fullscreen(WindowId(1), Some(kind));
        assert_eq!(desk.shell.focused(), Some(WindowId(1)));

        // Nobody means a window of which only the edge looks out behind it.
        desk.shell.hover(floating);
        desk.shell.hover(WindowId(2));
        assert_eq!(desk.shell.focused(), Some(WindowId(1)));
        assert!(desk.shell.is_fullscreen(WindowId(1)));
    }
}

#[test]
fn a_window_sent_to_a_fullscreen_one_can_be_seen_there() {
    let mut desk = Desk::new(1);
    desk.shell.set_fullscreen(WindowId(1), Some(Pseudo));
    desk.shell.switch_to(3);
    let floating = desk.open(Some(vec2(300.0, 200.0)));
    desk.shell.send_to(0);
    let tile = desk.open(None);
    desk.shell.switch_to(0);
    assert_eq!(desk.shell.focused(), Some(floating));
    assert!(desk.shell.is_fullscreen(WindowId(1)));
    desk.shell.switch_to(3);
    desk.shell.focus(tile);
    desk.shell.send_to(0);
    desk.shell.switch_to(0);
    assert_eq!(desk.shell.focused(), Some(tile));
    assert!(!desk.shell.is_fullscreen(WindowId(1)));
}
