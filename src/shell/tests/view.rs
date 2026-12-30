//! Cells, scrolling and the overview.

use super::*;

/// Windows 1 and 2 are in the cell in the middle, and 3 is in the one to the right of it,
/// which is the one that can be seen.
fn desk_with_two_cells() -> Desk {
    let mut desk = Desk::new(2);
    assert!(desk.shell.look_side(Side::Right));
    desk.open(None);
    desk.wait(2.0);
    desk
}

#[test]
fn every_workspace_has_nine_cells_that_are_tiled_for_themselves() {
    let mut desk = Desk::new(0);
    let sides = [Side::Left, Side::Top, Side::Right, Side::Bottom];
    // Once around the one in the middle.
    let around = [
        Side::Top,
        Side::Right,
        Side::Bottom,
        Side::Bottom,
        Side::Left,
        Side::Left,
        Side::Top,
        Side::Top,
    ];
    desk.open(None);
    for (count, side) in around.into_iter().enumerate() {
        assert!(desk.shell.look_side(side));
        assert_eq!(desk.shell.focused(), None);
        let id = desk.open(None);
        assert_eq!(desk.shown(), [count as u32 + 2]);
        assert_eq!(desk.shell.window(id).unwrap().slot(), WHOLE);
    }
    desk.wait(2.0);
    desk.assert_at_rest();
    let summary = desk.shell.workspace(0);
    assert!(summary.is_shown && !summary.is_empty);
    for side in sides {
        let ends = (0..5).filter(|_| desk.shell.look_side(side)).count();
        assert!(ends < GRID, "there is an end on every side");
    }
}

#[test]
fn looking_around_moves_everything_as_one() {
    let mut desk = desk_with_two_cells();
    assert_eq!(on_screen(&desk, 3), WHOLE);
    desk.shell.look_side(Side::Left);
    assert_eq!(
        desk.slots(),
        [LEFT, RIGHT, WHOLE.translated(vec2(PITCH, 0.0))]
    );
    assert_eq!(desk.shown(), [1, 2], "clicks go by where windows belong");
    let mut last = -PITCH;
    for frame in 0..60 {
        let x = on_screen(&desk, 1).x - LEFT.x;
        assert!(x >= last, "frame {frame}: {x} after {last}");
        assert!((on_screen(&desk, 2).x - RIGHT.x - x).abs() < 1e-6);
        assert!((on_screen(&desk, 3).x - WHOLE.x - PITCH - x).abs() < 1e-6);
        if frame == 0 {
            assert_eq!(x, -PITCH, "nothing jumps");
        }
        // What passes by has to be drawn.
        for id in 1..=3 {
            let is_seen = on_screen(&desk, id).overlaps(SCREEN);
            assert!(!is_seen || desk.shell.is_around(WindowId(id)), "{id}");
        }
        last = x;
        desk.wait(FRAME);
    }
    desk.assert_at_rest();
    assert_eq!(on_screen(&desk, 1), LEFT);
    assert!(!desk.shell.is_around(WindowId(3)));
}

#[test]
fn fingers_pull_a_workspace_which_then_goes_on_to_a_cell() {
    // How far they pull, how fast, and how many cells further that is.
    for (by, seconds, expected) in [
        (vec2(300.0, 0.0), 0.5, vec2(0.0, 0.0)),
        (vec2(1000.0, 0.0), 0.5, vec2(1.0, 0.0)),
        (vec2(-1000.0, 40.0), 0.5, vec2(-1.0, 0.0)),
        (vec2(500.0, 0.0), 0.1, vec2(1.0, 0.0)),
        (vec2(60.0, 560.0), 0.5, vec2(0.0, 1.0)),
        (vec2(900.0, -600.0), 0.3, vec2(1.0, -1.0)),
        // Not further than one, however hard.
        (vec2(800.0, 0.0), 0.05, vec2(1.0, 0.0)),
    ] {
        let mut desk = Desk::new(2);
        let start = desk.shell.view(0).place();
        let frames = (seconds / FRAME).ceil();
        for _ in 0..frames as u32 {
            desk.shell.scroll(by * PULL / frames, desk.now);
            desk.wait(FRAME);
        }
        let seen = LEFT.min() - on_screen(&desk, 1).min();
        assert!((seen - by).length() < 1e-6, "{seen:?} for {by:?}");
        // Holding still is not letting go.
        if seconds > 0.4 {
            desk.wait(0.5);
            assert_eq!(LEFT.min() - on_screen(&desk, 1).min(), seen);
            assert!(!desk.shell.is_animating());
        }
        desk.shell.end_scroll(desk.now);
        assert_eq!(desk.shell.view(0).place() - start, expected, "{by:?}");
        desk.wait(2.0);
        desk.assert_at_rest();
        assert!(desk.shell.camera(0).is_plain());
    }
}

#[test]
fn a_workspace_gives_a_little_beyond_its_last_cell() {
    let mut desk = Desk::at_the_end(Side::Left, 1);
    for _ in 0..40 {
        desk.shell.scroll(vec2(-100.0, 0.0) * PULL, desk.now);
        desk.wait(FRAME);
    }
    let x = on_screen(&desk, 1).x - WHOLE.x;
    assert!((50.0..250.0).contains(&x), "{x}");
    // The way back begins at once.
    desk.shell.scroll(vec2(600.0, 0.0) * PULL, desk.now);
    assert!(on_screen(&desk, 1).x < WHOLE.x + 40.0);
    desk.wait(0.2);
    desk.shell.end_scroll(desk.now);
    desk.wait(2.0);
    assert_eq!(on_screen(&desk, 1), WHOLE);
}

#[test]
fn keys_go_on_to_the_next_cell() {
    let mut desk = desk_with_two_cells();
    let next_door = desk.shell.active_cell();
    // The focus goes where a window is, and there to the one that is closest.
    assert!(desk.shell.focus_side(Side::Left));
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
    assert!(!desk.shell.focus_side(Side::Top));
    assert_eq!(desk.shell.active_cell(), desk.shell.view(0));
    assert!(desk.shell.focus_side(Side::Right));
    assert_eq!(desk.shell.active_cell(), next_door);
    assert!(!desk.shell.focus_side(Side::Right), "there is nothing");
    assert_eq!(desk.shell.focused(), Some(WindowId(3)));

    // From an empty cell, over another empty one.
    desk.shell.look_side(Side::Top);
    assert_eq!(desk.shell.focused(), None);
    assert!(desk.shell.focus_side(Side::Bottom));
    assert_eq!(desk.shell.focused(), Some(WindowId(3)));
    desk.shell.focus_side(Side::Left);
    desk.shell.look_side(Side::Left);
    desk.wait(2.0);
    assert!(desk.shell.focus_side(Side::Right));
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));

    // A window goes on once there is nothing left on its way, even to where nothing is.
    desk.shell.move_side(Side::Right, KEY_STEP);
    assert_eq!(desk.shell.active_cell(), next_door);
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
    desk.wait(2.0);
    assert_eq!(desk.slots()[1..], [LEFT, RIGHT], "it comes in on the left");
    desk.shell.move_side(Side::Left, KEY_STEP);
    desk.shell.move_side(Side::Left, KEY_STEP);
    desk.shell.move_side(Side::Left, KEY_STEP);
    desk.shell.move_side(Side::Left, KEY_STEP);
    assert_eq!(desk.shown(), [2]);
    desk.shell.move_side(Side::Left, KEY_STEP);
    desk.wait(2.0);
    assert_eq!(desk.slot(2), WHOLE, "this is where the workspace ends");
    desk.assert_at_rest();
}

#[test]
fn a_tile_that_goes_to_the_next_cell_never_leaves_the_screen() {
    let mut desk = Desk::new(1);
    desk.shell.move_side(Side::Right, KEY_STEP);
    for _ in 0..60 {
        // It is as large there, so all that moves is what is behind it.
        let (body, camera) = (desk.shell.body(WindowId(1)).unwrap(), desk.shell.camera(0));
        let off = (camera.show(body.center()) - WHOLE.center()).length();
        assert!(off < 5.0, "{off}");
        desk.wait(FRAME);
    }
    desk.assert_at_rest();
}

#[test]
fn a_floating_window_goes_on_to_the_next_cell_when_most_of_it_is_over_the_edge() {
    let mut desk = Desk::new(1);
    let id = desk.open(Some(vec2(400.0, 300.0)));
    let start = desk.shell.active_cell();
    let mut presses = 0;
    while desk.shell.active_cell() == start {
        desk.shell.move_side(Side::Right, KEY_STEP);
        presses += 1;
        assert!(presses < 30);
    }
    assert_eq!(presses, 17, "from the middle to the edge");
    assert_eq!(desk.shell.focused(), Some(id));
    desk.wait(2.0);
    let slot = desk.slot(id.0);
    assert!(slot.overlaps(SCREEN) && slot.x < 0.0, "{slot:?}");
    desk.assert_at_rest();
}

#[test]
fn the_overview_shows_all_cells_and_goes_to_the_one_that_is_picked() {
    let mut desk = desk_with_two_cells();
    desk.shell.set_fullscreen(WindowId(3), Some(Real));
    assert_eq!(desk.shell.covering(0), Some(WindowId(3)));
    desk.shell.toggle_overview();
    assert_eq!(desk.shell.covering(0), None);
    desk.wait(2.0);
    assert!(!desk.shell.is_animating());
    let cells = desk.shell.cells_seen(0).unwrap();
    assert_eq!(desk.shell.far(), 1.0);
    for (i, (cell, is_marked)) in cells.iter().enumerate() {
        assert_eq!(SCREEN.nearest(cell.min()), cell.min(), "{cell:?}");
        assert!(SCREEN.contains(cell.max()), "{cell:?}");
        assert!(!cells[..i].iter().any(|(other, _)| other.overlaps(*cell)));
        assert!(!is_marked, "the window in it is");
    }
    // Every window can be seen in its cell, as it is but smaller, as far as one can tell.
    for (id, cell) in [(1, 4), (2, 4), (3, 5)] {
        let seen = on_screen(&desk, id);
        assert!(cells[cell].0.inset(-0.1).contains(seen.min()), "{id}");
        assert!(cells[cell].0.inset(-0.1).contains(seen.max()), "{id}");
        assert_eq!(desk.shell.window_at(seen.center()), Some(WindowId(id)));
        let slot = desk.slot(id);
        let stretch = (seen.w / slot.w) / (seen.h / slot.h);
        assert!((1.0..1.02).contains(&stretch), "{stretch}");
    }
    assert_eq!(desk.shown(), [1, 2, 3]);

    // Pointing at an empty cell chooses it, and at a window as well.
    desk.shell.point_out(cells[6].0.center());
    assert!(desk.shell.cells_seen(0).unwrap()[6].1);
    assert_eq!(desk.shell.focused(), None);
    assert!(!desk.shell.is_animating(), "nothing has moved");
    desk.shell.focus(WindowId(1));
    let before = on_screen(&desk, 1);
    desk.shell.toggle_overview();
    assert!((on_screen(&desk, 1).min() - before.min()).length() < 1e-6);
    desk.wait(2.0);
    assert_eq!(on_screen(&desk, 1), LEFT);
    assert_eq!(desk.shown(), [1, 2]);
    assert_eq!(desk.shell.cells_seen(0), None);
    desk.assert_at_rest();
}

#[test]
fn the_overview_has_the_same_space_everywhere() {
    let upright = Rect::new(0.0, 0.0, 900.0, 1600.0);
    for (area, usable) in [
        (SCREEN, SCREEN),
        (upright, upright),
        // With a bar at the top, and one on the left.
        (SCREEN, Rect::new(0.0, 40.0, 1600.0, 860.0)),
        (SCREEN, Rect::new(50.0, 0.0, 1550.0, 900.0)),
    ] {
        let mut desk = Desk::new(1);
        desk.shell.update_screen("A", area, usable);
        desk.shell.toggle_overview();
        desk.wait(2.0);
        let cells = desk.shell.cells_seen(0).unwrap().map(|(cell, _)| cell);
        let (first, last) = (cells[0], cells[CELLS - 1]);
        let mut spaces = vec![first.x - usable.x, first.y - usable.y];
        spaces.push(usable.max().x - last.max().x);
        spaces.push(usable.max().y - last.max().y);
        for i in 0..CELLS {
            if i % GRID > 0 {
                spaces.push(cells[i].x - cells[i - 1].max().x);
            }
            if i >= GRID {
                spaces.push(cells[i].y - cells[i - GRID].max().y);
            }
        }
        let least = spaces.iter().copied().fold(f64::MAX, f64::min);
        let most = spaces.iter().copied().fold(0.0, f64::max);
        assert!(least > 5.0 && most < 17.0, "{spaces:?}");
        assert!(most - least < 0.5, "{spaces:?}");
    }

    // Bars that leave nothing are no reason to lose track of everything.
    let mut desk = Desk::new(1);
    desk.shell
        .update_screen("A", SCREEN, Rect::new(0.0, 900.0, 1600.0, 0.0));
    desk.shell.toggle_overview();
    desk.wait(2.0);
    let (_, _, point) = desk.shell.locate(SCREEN.center()).unwrap();
    assert!(point.is_finite());
}

#[test]
fn a_window_is_carried_to_another_cell_in_the_overview() {
    for floats in [false, true] {
        let mut desk = desk_with_two_cells();
        if floats {
            desk.shell.toggle_floating(WindowId(3));
        }
        desk.shell.toggle_overview();
        desk.wait(2.0);
        let cells = desk.shell.cells_seen(0).unwrap();
        desk.cursor = on_screen(&desk, 3).center();
        let before = on_screen(&desk, 3);
        desk.shell.begin_drag(WindowId(3), desk.cursor, desk.now);
        assert!((on_screen(&desk, 3).min() - before.min()).length() < 1e-6);
        desk.move_to(cells[1].0.center(), 0.5);
        desk.wait(0.3);
        let carried = on_screen(&desk, 3);
        assert!(
            (carried.center() - desk.cursor).length() < 30.0,
            "{carried:?}"
        );
        assert!(
            carried.w < 500.0,
            "it is as small as the others: {carried:?}"
        );
        assert!(desk.shell.cells_seen(0).unwrap()[1].1, "it would go there");
        assert!(!desk.shell.cells_seen(0).unwrap()[5].1);
        desk.shell.end_drag(desk.now);
        let dropped = on_screen(&desk, 3);
        assert!((carried.min() - dropped.min()).length() < 1e-6, "no jump");
        desk.wait(2.0);
        assert!(
            cells[1].0.contains(on_screen(&desk, 3).center()),
            "{floats}"
        );
        assert_eq!(Some(desk.shell.view(0)), CellId::of(0).nth(1));
        assert!(!desk.shell.cells_seen(0).unwrap()[1].1);
        desk.shell.toggle_overview();
        desk.wait(2.0);
        assert_eq!(desk.shown(), [3]);
        assert_eq!(
            desk.shell.window(WindowId(3)).unwrap().is_floating(),
            floats
        );
        if !floats {
            assert_eq!(desk.slot(3), WHOLE);
        }
        desk.assert_at_rest();
    }
}

#[test]
fn a_window_in_the_hand_comes_along_when_the_workspace_scrolls() {
    let mut desk = Desk::new(2);
    desk.grab(2, vec2(0.5, 0.5));
    // Even one that still clings to its slot.
    desk.shell.look_side(Side::Bottom);
    for _ in 0..40 {
        let held = on_screen(&desk, 2);
        assert!(held.contains(desk.cursor), "{held:?}");
        desk.wait(FRAME);
    }
    desk.shell.end_drag(desk.now);
    desk.wait(2.0);
    assert_eq!(desk.shown(), [2]);
    assert_eq!(desk.slot(2), WHOLE);
    desk.shell.look_side(Side::Top);
    desk.wait(2.0);
    assert_eq!(desk.slot(1), WHOLE, "the other one has the room to itself");
    desk.assert_at_rest();
}

#[test]
fn another_workspace_takes_the_place_of_all_that_can_be_seen() {
    for overview in [false, true] {
        let mut desk = desk_with_two_cells();
        let there = desk.shell.open(desk.shell.view(1), None);
        if overview {
            desk.shell.toggle_overview();
        } else {
            // On the way from one cell to the other both can be seen.
            desk.shell.look_side(Side::Left);
        }
        desk.wait(if overview { 2.0 } else { 0.1 });
        desk.shell.switch_to(1);
        let mut last: Vec<_> = (1..=4).map(|id| on_screen(&desk, id).x).collect();
        for _ in 0..90 {
            desk.wait(FRAME);
            for id in 1..=4 {
                let (seen, last) = (on_screen(&desk, id), &mut last[id as usize - 1]);
                let is_drawn = desk.shell.is_around(WindowId(id));
                let is_near = seen.overlaps(SCREEN) || *last > -1600.0 && *last < 1600.0;
                if is_drawn && is_near {
                    assert!((seen.x - *last).abs() < 500.0, "{id} jumped");
                }
                *last = seen.x;
            }
        }
        assert_eq!(desk.shown(), [there.0]);
        for id in 1..=3 {
            assert!(!desk.shell.is_around(WindowId(id)), "{id} is still there");
        }
        assert!(on_screen(&desk, there.0).overlaps(SCREEN));
        if overview {
            desk.shell.toggle_overview();
            desk.wait(2.0);
        }
        desk.assert_at_rest();
    }
}

#[test]
fn a_window_is_shown_in_whatever_cell_it_is() {
    let mut desk = desk_with_two_cells();
    desk.shell.show(WindowId(1));
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.wait(2.0);
    assert_eq!(on_screen(&desk, 1), LEFT);
    // From another workspace it comes like any other, and does not scroll meanwhile.
    desk.shell.switch_to(4);
    desk.wait(2.0);
    desk.shell.show(WindowId(3));
    assert!(on_screen(&desk, 3).y == WHOLE.y);
    desk.wait(2.0);
    assert_eq!(on_screen(&desk, 3), WHOLE);
    desk.assert_at_rest();
}

#[test]
fn each_screen_looks_at_a_cell_of_its_own() {
    let mut desk = Desk::new(1);
    let area = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), area);
    desk.shell.pointer_moved(vec2(2000.0, 500.0));
    let there = desk.open(None);
    assert!(desk.shell.look_side(Side::Right));
    let next = desk.open(None);
    desk.wait(2.0);
    assert_eq!(on_screen(&desk, 1), WHOLE);
    assert_eq!(on_screen(&desk, next.0), area.inset(10.0));
    assert!(!desk.shell.is_around(there));

    // In the overview each has its own, and a window goes from one to the other.
    desk.shell.toggle_overview();
    desk.wait(2.0);
    let [here, over_there] = [0, 1].map(|screen| desk.shell.cells_seen(screen).unwrap());
    assert!(area.contains(on_screen(&desk, there.0).center()));
    desk.cursor = on_screen(&desk, 1).center();
    desk.shell.begin_drag(WindowId(1), desk.cursor, desk.now);
    desk.move_to(over_there[0].0.center(), 0.5);
    desk.wait(0.2);
    desk.shell.end_drag(desk.now);
    desk.wait(2.0);
    assert!(over_there[0].0.contains(on_screen(&desk, 1).center()));
    assert!(
        !here
            .iter()
            .any(|(cell, _)| cell.contains(on_screen(&desk, 1).center()))
    );
    desk.shell.toggle_overview();
    desk.wait(2.0);
    assert_eq!(desk.slot(1), area.inset(10.0));
    desk.assert_at_rest();
}

#[test]
fn a_workspace_that_is_left_while_fingers_pull_at_it_still_goes_to_a_cell() {
    let mut desk = Desk::new(2);
    desk.shell.scroll(vec2(300.0, -90.0) * PULL, desk.now);
    desk.wait(FRAME);
    let before = on_screen(&desk, 1);
    desk.shell.switch_to(1);
    assert_eq!(on_screen(&desk, 1), before, "nothing jumps");
    desk.shell.end_scroll(desk.now);
    desk.wait(2.0);
    assert!(desk.shell.camera(0).is_plain());
    desk.assert_at_rest();
}

#[test]
fn a_window_knows_what_can_be_seen_of_it() {
    let mut desk = Desk::new(2);
    let right = desk.shell.contents(WindowId(2)).unwrap();
    assert_eq!(desk.shell.contents_in_view(WindowId(2)), Some(right));
    // Only the part that is on the screen, if it hangs over the edge.
    let id = desk.open(Some(vec2(400.0, 300.0)));
    desk.shell.begin_resize(id, vec2(610.0, 310.0), CORNER);
    desk.shell.end_resize();
    for _ in 0..25 {
        desk.shell.move_side(Side::Bottom, HELD_STEP);
    }
    let seen = desk.shell.contents_in_view(id).unwrap();
    assert!(seen.h < desk.shell.contents(id).unwrap().h, "{seen:?}");
    assert_eq!(seen.max().y, SCREEN.max().y);

    // The same place on the screen in another cell, and nothing from elsewhere.
    desk.shell.look_side(Side::Right);
    desk.wait(1.0);
    assert_eq!(desk.shell.contents_in_view(WindowId(2)), None);
    let there = desk.open(None);
    let seen = desk.shell.contents_in_view(there).unwrap();
    assert_eq!(seen, seen.within(SCREEN).unwrap());
    // They are smaller in the overview.
    desk.shell.toggle_overview();
    assert_eq!(desk.shell.contents_in_view(there), None);
}
