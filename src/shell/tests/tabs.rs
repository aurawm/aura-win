//! Windows that share a slot.

use super::*;

#[test]
fn a_tile_dropped_on_the_middle_of_tabs_becomes_one_of_them() {
    let mut desk = desk_with_tabs();
    // 3 is on the right of the other two.
    desk.open(None);
    desk.shell.move_side(Side::Right, KEY_STEP);
    desk.wait(2.0);
    desk.grab(3, vec2(0.5, 0.1));
    desk.move_to(vec2(1400.0, 700.0), 0.3);
    desk.move_to(SCREEN.center(), 0.3);
    desk.wait(0.3);
    assert!(desk.shell.is_landing_among_tabs());
    assert_eq!(
        desk.tabs(2),
        [1, 2, LANDING_SPOT.0],
        "seen before it happens"
    );
    assert_eq!(desk.slot(2), WHOLE, "nobody has to make room");

    desk.shell.end_drag(desk.now);
    assert_eq!(desk.tabs(2), [1, 2, 3]);
    assert_eq!(desk.shown(), [3]);
    // One can see the last tab through it, until there is nothing left of that.
    let mut left = 1.0;
    let mut steps = 0;
    while desk.shell.tab_behind(WindowId(3)) == Some(WindowId(2)) {
        let now = desk.shell.opacity_behind(WindowId(3));
        assert!(now <= left && left - now < 0.3, "from {left} to {now}");
        assert!(desk.shell.is_airborne(WindowId(3)), "it has landed");
        left = now;
        steps += 1;
        desk.wait(1.0 / 60.0);
    }
    assert!(steps > 5 && left < 0.05, "{left} left after {steps} steps");
    desk.wait(2.0);
    assert_eq!(desk.slots(), [WHOLE; 3]);
    desk.assert_at_rest();
}

#[test]
fn only_a_tile_that_stayed_for_a_moment_becomes_a_tab() {
    let desk = |preview: bool| {
        let mut desk = Desk::with_preview(preview, 2);
        desk.shell.join_side(Side::Left);
        desk.open(None);
        desk.shell.move_side(Side::Right, KEY_STEP);
        desk.wait(2.0);
        assert_eq!((desk.tabs(1), desk.slot(3)), (vec![1, 2], RIGHT));
        desk
    };
    for preview in [false, true] {
        // Dropped as soon as it got there.
        let mut hasty = desk(preview);
        hasty.grab(3, vec2(0.5, 0.1));
        hasty.move_to(vec2(1400.0, 700.0), 0.3);
        hasty.wait(0.2);
        hasty.cursor = SCREEN.center();
        hasty.shell.drag_to(hasty.cursor, hasty.now);
        hasty.shell.end_drag(hasty.now + 0.06);
        assert_eq!(hasty.tabs(1), [1, 2]);

        // Thrown so that it lands in the middle.
        let mut thrown = desk(preview);
        thrown.grab(3, vec2(0.5, 0.5));
        thrown.move_to(vec2(1300.0, 450.0), 0.2);
        thrown.move_to(vec2(1120.0, 450.0), 0.1);
        thrown.shell.end_drag(thrown.now);
        assert_eq!(thrown.tabs(1), [1, 2]);
        assert_ne!(thrown.slot(1), thrown.slot(3));

        let mut patient = desk(preview);
        patient.grab(3, vec2(0.5, 0.5));
        patient.move_to(SCREEN.center(), 0.3);
        patient.wait(0.2);
        patient.shell.end_drag(patient.now);
        assert_eq!(patient.tabs(1), [1, 2, 3]);
    }
}

/// How long the cursor has to rest over a tile until that takes in another one.
const LONG_ENOUGH: f64 = 0.7;

/// Two tiles, and the second one is carried to `point`, which is over the first.
fn desk_with_one_over_another(preview: bool, point: Vec2) -> Desk {
    let mut desk = Desk::with_preview(preview, 2);
    desk.grab(2, vec2(0.5, 0.1));
    desk.move_to(vec2(1400.0, 700.0), 0.2);
    desk.move_to(point, 0.3);
    desk
}

#[test]
fn a_tile_that_rests_on_the_middle_of_another_one_becomes_a_tab() {
    for preview in [false, true] {
        let mut desk = desk_with_one_over_another(preview, SCREEN.center());
        desk.wait(0.3);
        assert_eq!(desk.shell.inviting(), None, "it is only passing by");
        desk.wait(LONG_ENOUGH);
        assert_eq!(desk.shell.inviting(), Some(WindowId(1)));
        assert_eq!(desk.shell.is_landing_among_tabs(), preview);

        // It does not take a steady hand from then on.
        desk.move_to(SCREEN.at(vec2(0.6, 0.6)), 0.3);
        desk.wait(0.2);
        assert_eq!(desk.shell.inviting(), Some(WindowId(1)));
        desk.shell.end_drag(desk.now);
        assert_eq!(desk.shell.inviting(), None);
        assert_eq!(desk.tabs(1), [1, 2]);
        assert_eq!(desk.shown(), [2]);
        desk.wait(2.0);
        assert_eq!(desk.slots(), [WHOLE; 2]);
        desk.assert_at_rest();
    }
}

#[test]
fn a_tile_that_does_not_rest_divides_the_other_one() {
    let dropped = |desk: &mut Desk| {
        assert_eq!(desk.shell.inviting(), None);
        desk.shell.end_drag(desk.now);
        assert!(desk.tabs(1).is_empty());
        assert_ne!(desk.slot(1), desk.slot(2));
    };
    for preview in [false, true] {
        // Dropped too early.
        let mut desk = desk_with_one_over_another(preview, SCREEN.center());
        desk.wait(0.2);
        dropped(&mut desk);

        // On the move all the time, but never out of the middle.
        let mut desk = desk_with_one_over_another(preview, SCREEN.center());
        for i in 0..6 {
            let x = [0.4, 0.6][i % 2];
            desk.move_to(SCREEN.at(vec2(x, 0.5)), 0.3);
        }
        dropped(&mut desk);

        // Close to an edge.
        let mut desk = desk_with_one_over_another(preview, SCREEN.at(vec2(0.2, 0.5)));
        desk.wait(2.0);
        dropped(&mut desk);

        // The offer ends where the middle does.
        let mut desk = desk_with_one_over_another(preview, SCREEN.center());
        desk.wait(LONG_ENOUGH);
        assert!(desk.shell.inviting().is_some());
        desk.move_to(SCREEN.at(vec2(0.85, 0.5)), 0.3);
        desk.wait(0.2);
        dropped(&mut desk);
    }

    // What floats has no tabs.
    let mut desk = Desk::new(1);
    let id = desk.open(Some(vec2(300.0, 200.0)));
    desk.wait(1.0);
    desk.grab(id.0, vec2(0.5, 0.5));
    desk.move_to(SCREEN.at(vec2(0.55, 0.5)), 0.2);
    desk.wait(2.0);
    assert_eq!(desk.shell.inviting(), None);
    desk.shell.end_drag(desk.now);
    assert!(desk.shell.window(id).unwrap().is_floating());
}

#[test]
fn tabs_say_that_they_would_take_in_what_is_over_them() {
    let mut desk = Desk::new(2);
    desk.shell.join_side(Side::Left);
    desk.open(None);
    desk.shell.move_side(Side::Right, KEY_STEP);
    desk.wait(2.0);
    desk.grab(3, vec2(0.5, 0.5));
    desk.move_to(SCREEN.center(), 0.3);
    // They have tabs already, so nobody has to wait.
    desk.wait(0.2);
    assert_eq!(desk.shell.inviting(), Some(WindowId(2)));
    desk.move_to(SCREEN.at(vec2(0.1, 0.5)), 0.3);
    desk.wait(0.2);
    assert_eq!(desk.shell.inviting(), None);
}

#[test]
fn another_tab_is_there_at_once_and_moves_like_the_last_one() {
    let mut desk = desk_with_tabs();
    desk.shell.focus_tab(true);
    assert_eq!(desk.shown(), [1]);
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.assert_at_rest();

    // While the slot is being resized.
    desk.open(None);
    desk.shell.move_side(Side::Right, KEY_STEP);
    desk.shell.focus_side(Side::Left);
    desk.wait(0.05);
    let before = *desk.shell.body(WindowId(1)).unwrap().nodes();
    desk.shell.focus_tab(false);
    assert_eq!(desk.shown(), [2, 3]);
    assert_eq!(*desk.shell.body(WindowId(2)).unwrap().nodes(), before);
    assert_eq!(desk.shell.tab_behind(WindowId(2)), None);
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn a_tab_is_pulled_out_and_put_back() {
    let mut desk = desk_with_tabs();
    let tab = |index: f64| WHOLE.min() + vec2(WHOLE.w * (index + 0.5) / 2.0, 14.0);
    assert_eq!(desk.shell.tab_at(tab(0.0)), Some(WindowId(1)));
    assert_eq!(desk.shell.tab_at(tab(1.0)), Some(WindowId(2)));
    assert_eq!(desk.shell.tab_at(SCREEN.center()), None);

    // A click shows it, and that is all.
    desk.cursor = tab(0.0);
    desk.shell.begin_drag(WindowId(1), desk.cursor, desk.now);
    assert_eq!(desk.shown(), [1]);
    assert_eq!(desk.shell.tab_behind(WindowId(1)), Some(WindowId(2)));
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.tabs(1), [1, 2]);

    // To the other end.
    desk.shell.begin_drag(WindowId(1), desk.cursor, desk.now);
    desk.move_to(tab(1.0), 0.3);
    desk.wait(0.2);
    assert_eq!(desk.tabs(2), [2, LANDING_SPOT.0]);
    assert!(desk.tabs(1).is_empty(), "it is out");
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.tabs(1), [2, 1]);

    // Out and back into the middle, where it keeps its place.
    desk.wait(1.0);
    desk.cursor = tab(0.0);
    desk.shell.begin_drag(WindowId(2), desk.cursor, desk.now);
    desk.move_to(vec2(1500.0, 450.0), 0.4);
    desk.wait(0.2);
    assert!(desk.tabs(1).is_empty());
    assert_eq!(desk.slot(1), LEFT);
    desk.move_to(SCREEN.center(), 0.4);
    desk.wait(0.2);
    assert_eq!(desk.tabs(1), [LANDING_SPOT.0, 1]);

    // And right beside the slot it comes from.
    desk.move_to(vec2(1500.0, 450.0), 0.4);
    desk.wait(0.2);
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    assert_eq!(desk.shown(), [1, 2]);
    desk.wait(2.0);
    desk.assert_at_rest();
}

/// It was reserved for whoever changes their mind right away.
#[test]
fn tabs_next_door_do_not_reach_into_a_reserved_spot() {
    let mut desk = Desk::with_preview(true, 3);
    desk.shell.join_side(Side::Top);
    desk.wait(1.0);
    assert_eq!(desk.tabs(2), [2, 3]);
    let before = desk.slots();
    // Held at its upper edge, as high up as the tabs of the others are.
    desk.cursor = LEFT.min() + vec2(200.0, 10.0);
    desk.shell.begin_drag(WindowId(1), desk.cursor, desk.now);
    desk.move_to(desk.cursor + vec2(150.0, 0.0), 0.3);
    desk.move_to(desk.cursor - vec2(110.0, 0.0), 0.3);
    desk.wait(0.3);
    assert!(desk.shell.drag.as_ref().is_some_and(Drag::is_out));
    assert_eq!(desk.tabs(3), [2, 3]);
    assert_eq!(desk.slots(), before);
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.slots(), before);
}

#[test]
fn a_slot_shows_the_tab_used_last_when_one_goes_away() {
    let mut desk = desk_with_tabs();
    desk.open(None);
    assert_eq!(desk.tabs(1), [1, 2, 3]);
    desk.shell.focus_tab(true);
    assert_eq!(desk.shown(), [1]);
    desk.shell.close(WindowId(1));
    assert_eq!(desk.shown(), [3]);
    assert_eq!(desk.shell.focused(), Some(WindowId(3)));

    // Out of the slot, and into it again.
    desk.shell.move_side(Side::Top, KEY_STEP);
    assert_eq!(desk.shown(), [2, 3]);
    assert!(desk.slot(3).y < desk.slot(2).y);
    desk.shell.toggle_floating(WindowId(3));
    desk.shell.join_side(Side::Bottom);
    assert!(desk.tabs(2).is_empty(), "only tiles have tabs");
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn fullscreen_goes_from_tab_to_tab() {
    let mut desk = desk_with_tabs();
    desk.shell.set_fullscreen(WindowId(2), Some(Real));
    desk.shell.focus_tab(true);
    assert!(desk.shell.is_fullscreen(WindowId(1)));
    assert_eq!(desk.slot(1), SCREEN);
    assert_eq!(desk.shown(), [1]);
    assert_eq!(desk.shell.tab_at(vec2(800.0, 12.0)), None, "no tabs there");

    // With a border there is room for tabs, too.
    desk.shell.set_fullscreen(WindowId(1), Some(Pseudo));
    assert_eq!(desk.slot(1), SCREEN.inset(10.0));
    assert!(desk.shell.tab_at(vec2(800.0, 22.0)).is_some());
    desk.shell.request_fullscreen(WindowId(1), Some(Pseudo));
    desk.shell.focus_tab(true);
    assert_eq!((desk.slot(2), desk.shown()), (SCREEN.inset(10.0), vec![2]));
    assert!(!desk.shell.is_fullscreen_to_program(WindowId(2)));
    desk.shell.focus_tab(true);

    // A client may ask for it while nobody sees it.
    desk.shell.set_fullscreen(WindowId(1), None);
    desk.shell.set_fullscreen(WindowId(2), Some(Real));
    assert_eq!(desk.shown(), [2]);

    // A window that is sent here is seen.
    desk.shell.switch_to(1);
    let sent = desk.open(None);
    desk.shell.send_to(0);
    desk.shell.switch_to(0);
    assert_eq!(desk.shown(), [sent.0]);
    assert_eq!(desk.shell.covering(0), None);
}

/// It is only stuck to its slot at first, and still one of the tabs there.
#[test]
fn a_tab_in_the_hand_can_be_shown_again_after_another_one_was() {
    let mut desk = desk_with_tabs();
    desk.shell.focus(WindowId(2));
    desk.grab(2, vec2(0.5, 0.5));
    desk.shell.set_fullscreen(WindowId(1), Some(Pseudo));
    assert!(!desk.shell.window(WindowId(1)).unwrap().is_covered());
    desk.shell.hover(WindowId(2));
    assert!(desk.shell.window(WindowId(1)).unwrap().is_covered());
}
