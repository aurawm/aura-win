//! Moving the edges of windows.

use super::*;

#[test]
fn both_ways_of_resizing_move_the_same_boundary() {
    let mut desk = Desk::new(2);
    desk.shell
        .begin_resize(WindowId(1), vec2(700.0, 400.0), CORNER);
    desk.shell.resize_to(vec2(800.0, 500.0));
    desk.shell.end_resize();
    assert_eq!((desk.slot(1).w, desk.slot(2).w), (885.0, 685.0));

    desk.shell.focus(WindowId(2));
    desk.shell.resize_side(Side::Left, KEY_STEP);
    assert_eq!((desk.slot(1).w, desk.slot(2).w), (837.0, 733.0));

    let id = desk.open(Some(vec2(400.0, 300.0)));
    let before = desk.slot(id.0);
    desk.shell
        .begin_resize(id, before.at(vec2(0.1, 0.9)), CORNER);
    desk.shell
        .resize_to(before.at(vec2(0.1, 0.9)) + vec2(-50.0, 20.0));
    let expected = Rect::new(before.x - 50.0, before.y, 450.0, 320.0);
    assert_eq!(desk.slot(id.0), expected);
}

#[test]
fn a_resize_moves_only_the_edge_in_the_hand() {
    // 1 and 2 share the left side, next to each other, and 3 has the right one.
    let mut desk = Desk::new(2);
    desk.shell.pointer_moved(LEFT.at(vec2(0.5, 0.9)));
    desk.shell.focus(WindowId(1));
    let id = desk.open(None).0;
    desk.shell.toggle_split();
    desk.wait(2.0);
    let before = desk.slots();
    assert_eq!(before[0], Rect::new(10.0, 10.0, 388.0, 880.0));

    let corner = before[id as usize - 1].at(vec2(0.9, 0.9));
    desk.shell.begin_resize(WindowId(id), corner, CORNER);
    for by in [vec2(150.0, 0.0), vec2(-80.0, 20.0)] {
        desk.shell.resize_to(corner + by);
        assert_eq!(desk.slot(1), before[0]);
        assert_eq!(desk.slot(id).x, before[2].x);
        assert_eq!(desk.slot(id).w, before[2].w + by.x);
        assert_eq!(desk.slot(2).max(), before[1].max());
    }
    desk.shell.end_resize();
    desk.wait(2.0);
    desk.assert_at_rest();
}

/// Programs open and close windows, and keys move them, while one is held at a corner.
#[test]
fn a_resize_goes_on_from_where_the_windows_are_by_then() {
    let changes: [fn(&mut Shell); 9] = [
        |shell| _ = shell.open(shell.active_cell(), None),
        |shell| shell.close(WindowId(1)),
        |shell| shell.close(WindowId(3)),
        |shell| _ = shell.move_side(Side::Left, KEY_STEP),
        |shell| _ = shell.move_side(Side::Top, KEY_STEP),
        |shell| _ = shell.join_side(Side::Left),
        |shell| shell.toggle_split(),
        |shell| shell.toggle_floating(WindowId(2)),
        |shell| shell.resize_side(Side::Left, KEY_STEP),
    ];
    for (index, change) in changes.into_iter().enumerate() {
        for (corner, floats) in [(0.1, false), (0.9, false), (0.1, true), (0.9, true)] {
            let mut desk = Desk::new(4);
            if floats {
                desk.shell.toggle_floating(WindowId(2));
            }
            let start = desk.slot(2).at(vec2(corner, corner));
            let cursor = start + vec2(120.0, 90.0);
            desk.shell.begin_resize(WindowId(2), start, CORNER);
            desk.shell.resize_to(cursor);
            change(&mut desk.shell);
            let before = desk.slots();
            desk.shell.resize_to(cursor);
            assert_eq!(desk.slots(), before, "{index}: the cursor has not moved");

            desk.shell.resize_to(cursor + vec2(5.0, 5.0));
            let window = desk.shell.window(WindowId(2)).unwrap();
            let tree = &desk.shell.cells[desk.shell.view(0)].tree;
            assert_eq!(tree.contains(WindowId(2)), !window.is_floating());
            for (before, after) in before.iter().zip(desk.slots()) {
                let by = (after.min() - before.min()).length();
                let by = by.max((after.max() - before.max()).length());
                assert!(by < 10.0, "{index}: {before:?} became {after:?}");
            }
        }
    }
}

#[test]
fn a_window_that_nobody_sees_slips_out_of_the_hand() {
    let changes: [fn(&mut Shell); 3] = [
        |shell| shell.send_to(3),
        |shell| _ = shell.switch_to(3),
        |shell| shell.set_fullscreen(WindowId(2), Some(Pseudo)),
    ];
    for change in changes {
        let mut desk = Desk::new(3);
        let start = desk.slot(2).at(vec2(0.1, 0.9));
        desk.shell.begin_resize(WindowId(2), start, CORNER);
        change(&mut desk.shell);
        let before = desk.slots();
        desk.shell.resize_to(start + vec2(200.0, -200.0));
        assert_eq!(desk.slots(), before);
        assert!(!desk.shell.is_resizing(WindowId(2)));
    }
}

#[test]
fn nobody_takes_hold_of_a_window_that_has_left_the_screen() {
    // A program may ask for it, and be late.
    for floating in [None, Some(vec2(300.0, 200.0))] {
        for by_edge in [false, true] {
            let mut desk = Desk::new(2);
            let id = desk.open(floating);
            desk.wait(1.0);
            let point = desk.slot(id.0).at(vec2(0.4, 0.4));
            desk.shell.switch_to(1);
            desk.wait(FRAME);
            match by_edge {
                false => desk.shell.begin_drag(id, point, desk.now),
                true => desk.shell.begin_resize(id, point, CORNER),
            }
            assert!(!desk.shell.is_dragging(id) && !desk.shell.is_resizing(id));
            desk.shell.end_drag(desk.now);
            desk.shell.end_resize();
            desk.wait(2.0);
            desk.assert_at_rest();
        }
    }
}

#[test]
fn a_program_can_say_which_edges_of_its_window_move() {
    let (left, right) = (Some(Side::Left), Some(Side::Right));
    let (top, bottom) = (Some(Side::Top), Some(Side::Bottom));
    for (edges, expected) in [
        ([None, right], [0.0, 0.0, 30.0, 0.0]),
        ([bottom, None], [0.0, 0.0, 0.0, 20.0]),
        ([top, left], [30.0, 20.0, 0.0, 0.0]),
        ([bottom, right], [0.0, 0.0, 30.0, 20.0]),
        // Nobody says so, and this is the lower left corner.
        ([None, None], [30.0, 0.0, 0.0, 20.0]),
    ] {
        let [down, across] = edges;
        let mut desk = Desk::new(0);
        let id = desk.open(Some(vec2(400.0, 300.0)));
        let before = desk.slot(id.0);
        let start = before.at(vec2(0.1, 0.9));
        desk.shell.begin_resize(id, start, [across, down]);
        desk.shell.resize_to(start + vec2(30.0, 20.0));
        let after = desk.slot(id.0);
        let (min, max) = (after.min() - before.min(), after.max() - before.max());
        assert_eq!([min.x, min.y, max.x, max.y], expected, "{edges:?}");
    }
}

#[test]
fn the_hand_knows_which_edges_can_move() {
    // The only tile has nowhere to go.
    let mut desk = Desk::new(1);
    desk.shell
        .begin_resize(WindowId(1), vec2(300.0, 200.0), CORNER);
    assert_eq!(desk.shell.edges_in_hand(), [None, None]);
    desk.shell.end_resize();
    // Two side by side share an edge, whichever half of them is held.
    desk.open(None);
    for (x, side) in [(100.0, Side::Left), (700.0, Side::Right)] {
        desk.shell.begin_resize(WindowId(1), vec2(x, 200.0), CORNER);
        assert_eq!(desk.shell.edges_in_hand(), [Some(side), None]);
        desk.shell.end_resize();
    }
    let id = desk.open(Some(vec2(400.0, 300.0)));
    let corner = desk.slot(id.0).at(vec2(0.9, 0.1));
    desk.shell.begin_resize(id, corner, CORNER);
    let expected = [Some(Side::Right), Some(Side::Top)];
    assert_eq!(desk.shell.edges_in_hand(), expected);
}
