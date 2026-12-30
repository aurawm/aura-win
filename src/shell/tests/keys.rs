//! Moving windows with keys.

use super::*;

#[test]
fn keyboard_moves_go_past_the_neighbour_or_divide_it() {
    let (upper, lower) = (
        Rect::new(805.0, 10.0, 785.0, 435.0),
        Rect::new(805.0, 455.0, 785.0, 435.0),
    );
    // 1 on the left; 2 above 3 on the right.
    let mut desk = Desk::new(3);
    assert_eq!(desk.slots(), [LEFT, upper, lower]);
    desk.shell.move_side(Side::Top, KEY_STEP);
    assert_eq!(desk.slots(), [LEFT, lower, upper]);
    desk.shell.move_side(Side::Left, KEY_STEP);
    assert_eq!(desk.slot(2), RIGHT);
    assert_eq!(desk.slot(3), Rect::new(10.0, 10.0, 785.0, 435.0));
    assert_eq!(desk.slot(1), Rect::new(10.0, 455.0, 785.0, 435.0));
    desk.shell.move_side(Side::Right, KEY_STEP);
    assert_eq!(desk.slots(), [LEFT, lower, upper]);
    assert_eq!(desk.shell.focused(), Some(WindowId(3)));
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn keyboard_moves_put_windows_above_each_other() {
    let upper = Rect::new(10.0, 10.0, 1580.0, 435.0);
    let lower = Rect::new(10.0, 455.0, 1580.0, 435.0);
    let mut desk = Desk::new(2);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    desk.shell.move_side(Side::Bottom, KEY_STEP);
    assert_eq!(desk.slots(), [upper, lower]);
    desk.shell.move_side(Side::Top, KEY_STEP);
    assert_eq!(desk.slots(), [lower, upper]);
    desk.shell.move_side(Side::Right, KEY_STEP);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn keyboard_moves_at_the_edge_go_past_what_is_beside_a_window() {
    use Side::{Bottom, Left, Right, Top};
    let upper = Rect::new(10.0, 10.0, 1580.0, 435.0);
    let lower = Rect::new(10.0, 455.0, 1580.0, 435.0);
    let last = Rect::new(1203.0, 10.0, 387.0, 880.0);
    // 1 on the left; 2 above 3 on the right.
    for (id, sides, expected) in [
        (2, vec![Top], upper),
        (3, vec![Bottom], lower),
        // Beside the one it was above or below.
        (2, vec![Right], last),
        (3, vec![Right], last),
    ] {
        let mut desk = Desk::at_the_end(sides[0], 3);
        desk.shell.focus(WindowId(id));
        for side in &sides {
            desk.shell.move_side(*side, KEY_STEP);
        }
        assert_eq!(desk.slot(id), expected, "{id} to {sides:?}");
        // There is nothing left to go past.
        let before = desk.slots();
        desk.shell.move_side(sides[sides.len() - 1], KEY_STEP);
        assert_eq!(desk.slots(), before, "{id} to {sides:?}");
        assert_eq!(desk.shell.focused(), Some(WindowId(id)));
        desk.wait(2.0);
        desk.assert_at_rest();
    }

    // Out of a row that has another one below it, which makes room as well.
    let mut desk = Desk::new(3);
    desk.shell.move_side(Bottom, KEY_STEP);
    assert_eq!(desk.slot(3), lower);
    desk.shell.focus(WindowId(1));
    desk.shell.move_side(Left, KEY_STEP);
    assert_eq!(desk.slot(1), LEFT);
    assert_eq!(desk.slot(3), Rect::new(805.0, 455.0, 785.0, 435.0));
}

#[test]
fn a_keyboard_move_to_the_next_screen_arrives_at_the_same_height() {
    for (height, y) in [(Side::Top, 10.0), (Side::Bottom, 455.0)] {
        // 1 on the left; 2 above 3 on the right. The next screen has 4 above 5.
        let mut desk = Desk::new(3);
        let next = SCREEN.translated(vec2(1600.0, 0.0));
        desk.shell.add_screen("B".into(), next);
        desk.shell.pointer_moved(next.center());
        desk.open(None);
        desk.open(None);
        desk.shell.toggle_split();
        desk.shell.pointer_moved(vec2(50.0, 50.0));
        desk.shell.focus(WindowId(2));
        desk.shell.focus_side(height);
        let id = desk.shell.focused().unwrap();
        desk.shell.move_side(Side::Right, KEY_STEP);
        assert_eq!(desk.shell.screen_of(id), Some(1));
        assert_eq!(desk.slot(id.0), Rect::new(1610.0, y, 785.0, 435.0));
        desk.shell.move_side(Side::Left, KEY_STEP);
        assert_eq!(desk.shell.screen_of(id), Some(0));
        assert_eq!(desk.slot(id.0), Rect::new(805.0, y, 785.0, 435.0));
    }
}

#[test]
fn the_cursor_has_a_place_to_go_to_with_the_focus() {
    let mut desk = Desk::at_the_end(Side::Left, 2);
    let middle = |desk: &Desk| desk.shell.middle().unwrap();
    assert!(desk.shell.focus_side(Side::Left));
    assert_eq!(middle(&desk), LEFT.center());
    assert!(!desk.shell.focus_side(Side::Left), "nothing is there");
    assert!(!desk.shell.join_side(Side::Left));
    assert!(
        desk.shell.move_side(Side::Left, KEY_STEP),
        "it stays, but is meant"
    );
    assert!(!desk.shell.switch_to(0), "the screen is the same");

    // Tabs are not a part of the contents.
    assert!(desk.shell.join_side(Side::Right));
    let contents = desk.shell.contents(WindowId(1)).unwrap();
    assert_eq!(middle(&desk), contents.center());
    assert!(contents.center().y > desk.slot(1).center().y);

    // One that is mostly out of sight.
    let floating = desk.open(Some(vec2(400.0, 300.0)));
    for _ in 0..20 {
        desk.shell.move_side(Side::Left, KEY_STEP);
    }
    assert_eq!(desk.shell.focused(), Some(floating));
    assert_eq!(middle(&desk), vec2(0.0, 450.0));

    // Another screen without any windows.
    let next = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), next);
    let there = desk.shell.screens()[1].workspace;
    assert!(desk.shell.switch_to(there));
    assert_eq!(middle(&desk), next.center());
}

#[test]
fn a_held_key_moves_in_smaller_steps() {
    let mut desk = Desk::new(2);
    desk.shell.resize_side(Side::Left, KEY_STEP);
    assert_eq!(desk.slot(2).w, RIGHT.w + KEY_STEP);
    desk.shell.resize_side(Side::Left, HELD_STEP);
    assert_eq!(desk.slot(2).w, RIGHT.w + KEY_STEP + HELD_STEP);
    desk.shell.toggle_floating(WindowId(2));
    let before = desk.slot(2);
    desk.shell.move_side(Side::Top, HELD_STEP);
    let expected = before.translated(vec2(0.0, -HELD_STEP));
    assert_eq!(desk.slot(2), expected);
}
