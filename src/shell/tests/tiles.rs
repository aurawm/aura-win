//! Tiles, and where one lands that is dropped.

use super::*;

#[test]
fn windows_tile_and_come_to_rest() {
    let desk = Desk::new(2);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    desk.assert_at_rest();
}

#[test]
fn a_client_is_told_the_size_it_will_actually_get() {
    for among_tabs in [false, true] {
        for floating in [None, Some(vec2(300.0, 200.0))] {
            for fullscreen in [None, Some(Pseudo), Some(Real)] {
                let mut desk = Desk::new(4);
                if among_tabs {
                    desk.shell.join_side(Side::Left);
                }
                let floats = floating.is_some();
                let promised =
                    desk.shell
                        .contents_for_new(desk.shell.active_cell(), floats, fullscreen);
                let id = desk.open(floating);
                desk.shell.set_fullscreen(id, fullscreen);
                let tabs = if among_tabs && !floats { 3 } else { 0 };
                assert_eq!(desk.tabs(id.0).len(), tabs);
                match (floats, fullscreen) {
                    (true, None) => assert_eq!(promised, None, "it can choose"),
                    _ => assert_eq!(promised, desk.shell.contents(id), "{fullscreen:?}"),
                }
            }
        }
    }
}

#[test]
fn contents_are_inside_the_border_and_below_the_tabs() {
    let mut desk = Desk::new(2);
    let contents = |desk: &Desk| desk.shell.contents(WindowId(2)).unwrap();
    assert_eq!(desk.slot(2), RIGHT);
    assert_eq!(contents(&desk), Rect::new(807.0, 12.0, 781.0, 876.0));

    desk.shell.join_side(Side::Left);
    let all = desk.shell.tiling_area(0);
    assert_eq!(desk.slot(2), all);
    assert_eq!(contents(&desk), Rect::new(12.0, 38.0, 1576.0, 850.0));

    desk.shell.set_fullscreen(WindowId(2), Some(Pseudo));
    assert_eq!(contents(&desk), Rect::new(12.0, 38.0, 1576.0, 850.0));
    desk.shell.set_fullscreen(WindowId(2), Some(Real));
    assert_eq!(contents(&desk), SCREEN);

    let size = desk.shell.with_border(vec2(300.0, 200.0));
    let id = desk.open(Some(size));
    assert_eq!(desk.shell.contents(id).unwrap().size(), vec2(300.0, 200.0));
    let room = desk.shell.room_on(0).unwrap();
    assert_eq!(room, Rect::new(2.0, 2.0, 1596.0, 896.0));
}

#[test]
fn a_small_tug_stretches_a_tile_but_moves_nothing() {
    let mut desk = Desk::new(2);
    desk.grab(1, vec2(0.5, 0.1));
    desk.move_to(desk.cursor + vec2(40.0, 0.0), 0.3);
    assert!(desk.shell.body(WindowId(1)).unwrap().is_held());
    assert!(desk.shell.body(LANDING_SPOT).is_none());
    desk.shell.end_drag(desk.now);
    desk.wait(2.0);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    desk.assert_at_rest();
}

#[test]
fn others_make_room_where_a_carried_tile_would_land() {
    let mut desk = Desk::with_preview(true, 2);
    desk.grab(1, vec2(0.5, 0.1));
    desk.move_to(desk.cursor + vec2(100.0, 50.0), 0.3);
    desk.wait(0.5);
    assert_eq!(desk.slot(2), RIGHT, "the spot it came from stays reserved");

    desk.move_to(vec2(1450.0, 450.0), 0.4);
    desk.wait(1.0);
    assert_eq!(desk.slot(2), LEFT, "window 2 moved over");
    let outline = desk.shell.body(LANDING_SPOT).unwrap().upright_rect();
    assert!((outline.center() - RIGHT.center()).length() < 1.0);

    desk.shell.end_drag(desk.now);
    assert_eq!(desk.slots(), [RIGHT, LEFT]);
    assert!(desk.shell.body(LANDING_SPOT).is_none());
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn changing_your_mind_restores_the_layout() {
    for preview in [false, true] {
        let mut desk = Desk::with_preview(preview, 4);
        desk.shell.focus(WindowId(1));
        desk.shell.resize_side(Side::Left, KEY_STEP);
        let before = desk.slots();
        for id in 1..=4 {
            desk.grab(id, vec2(0.4, 0.4));
            let home = desk.cursor;
            desk.move_to(vec2(1500.0, 100.0), 0.3);
            desk.move_to(vec2(100.0, 800.0), 0.3);
            desk.wait(0.2);
            desk.move_to(home + vec2(30.0, -40.0), 0.3);
            desk.wait(0.2);
            desk.shell.end_drag(desk.now);
            assert_eq!(desk.slots(), before, "window {id}, preview {preview}");
        }
    }
}

#[test]
fn a_dropped_tile_divides_the_one_under_the_cursor() {
    // 1 on the left; 2 above 3 on the right. Without 1 these two are as wide as the
    // screen, so it lands beside one of them, also where it has been before.
    let (upper, lower) = (10.0, 455.0);
    for preview in [false, true] {
        for (point, corner) in [
            (vec2(30.0, 100.0), vec2(LEFT.x, upper)),
            (vec2(790.0, 400.0), vec2(LEFT.x, upper)),
            (vec2(810.0, 30.0), vec2(RIGHT.x, upper)),
            (vec2(1590.0, 440.0), vec2(RIGHT.x, upper)),
            (vec2(400.0, 890.0), vec2(LEFT.x, lower)),
            (SCREEN.center() + vec2(1.0, 10.0), vec2(RIGHT.x, lower)),
        ] {
            let mut desk = Desk::with_preview(preview, 3);
            desk.grab(1, vec2(0.5, 0.5));
            desk.move_to(point, 0.4);
            desk.wait(0.3);
            desk.shell.end_drag(desk.now);
            let expected = Rect::from_min_size(corner, vec2(785.0, 435.0));
            assert_eq!(desk.slot(1), expected, "at {point:?}, preview {preview}");
            assert!(desk.tabs(1).is_empty());
            desk.wait(2.0);
            desk.assert_at_rest();
        }
    }
}

#[test]
fn a_new_window_opens_on_the_side_of_the_cursor() {
    for (pointer, first) in [(vec2(100.0, 800.0), true), (vec2(1500.0, 20.0), false)] {
        let mut desk = Desk::new(1);
        desk.shell.pointer_moved(pointer);
        desk.open(None);
        let expected = if first { [RIGHT, LEFT] } else { [LEFT, RIGHT] };
        assert_eq!(desk.slots(), expected);

        // It divides the focused one, even if the cursor is over the other one.
        desk.shell
            .pointer_moved(vec2(expected[0].center().x, pointer.y));
        desk.open(None);
        assert_eq!(desk.slot(1), expected[0]);
        assert_eq!(desk.slot(3).x, expected[1].x);
        assert_eq!(desk.slot(3).y < desk.slot(2).y, pointer.y < 450.0);
    }

    // Where there is no focused tile it is the one under the cursor that counts.
    let mut desk = Desk::new(2);
    let floating = desk.open(Some(vec2(300.0, 200.0)));
    desk.shell.pointer_moved(LEFT.at(vec2(0.5, 0.2)));
    assert_eq!(desk.shell.focused(), Some(floating));
    desk.open(None);
    assert_eq!(desk.slot(2), RIGHT);
    assert_eq!(desk.slot(4), Rect::new(10.0, 10.0, 785.0, 435.0));

    // That goes for windows that are sent somewhere else, and for floating ones that
    // become tiles.
    desk.shell.focus(WindowId(4));
    desk.shell.send_to(3);
    desk.shell.focus(WindowId(2));
    desk.shell.send_to(3);
    desk.shell.switch_to(3);
    assert_eq!([desk.slot(2), desk.slot(4)], [LEFT, RIGHT]);
    desk.shell.switch_to(0);
    desk.shell.pointer_moved(SCREEN.at(vec2(0.9, 0.5)));
    desk.shell.toggle_floating(floating);
    assert_eq!([desk.slot(1), desk.slot(3)], [LEFT, RIGHT]);
}

#[test]
fn without_a_preview_the_others_close_the_gap_and_wait() {
    let mut desk = Desk::new(3);
    let before = desk.slots();
    desk.grab(1, vec2(0.5, 0.1));
    desk.move_to(desk.cursor + vec2(100.0, 50.0), 0.3);
    desk.wait(0.5);
    let closed = desk.slots();
    assert_ne!(closed[1..], before[1..], "they take the space");
    // Across all of them, with stops at an edge and in the middle of a tile.
    for (x, y) in [
        (1500.0, 450.0),
        (1200.0, 850.0),
        (800.0, 225.0),
        (30.0, 450.0),
    ] {
        desk.move_to(vec2(x, y), 0.4);
        desk.wait(0.5);
        assert_eq!(desk.slots()[1..], closed[1..], "at {x}, {y}");
        assert!(desk.shell.body(LANDING_SPOT).is_none(), "at {x}, {y}");
        assert!(!desk.shell.is_landing_among_tabs(), "at {x}, {y}");
        assert!([2, 3].iter().all(|id| desk.tabs(*id).is_empty()));
    }
    desk.move_to(vec2(1580.0, 225.0), 0.4);
    desk.wait(0.5);
    desk.shell.end_drag(desk.now);
    assert_ne!(desk.slots()[1..], closed[1..], "now they make room");
    assert!(desk.slot(1).x > 700.0, "it is on the right");
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn a_tile_lands_in_the_same_place_with_and_without_a_preview() {
    let mut different = Vec::new();
    for y in 0..12 {
        for x in 0..20 {
            let point = vec2(15.0, 15.0) + vec2(f64::from(x) * 82.0, f64::from(y) * 78.0);
            let drop = |preview: bool| {
                let mut desk = Desk::with_preview(preview, 4);
                desk.grab(2, vec2(0.5, 0.2));
                desk.move_to(point, 0.4);
                desk.wait(0.3);
                desk.shell.end_drag(desk.now);
                (
                    desk.slots(),
                    (1..=4).map(|id| desk.tabs(id)).collect::<Vec<_>>(),
                )
            };
            if drop(false) != drop(true) {
                different.push(point);
            }
        }
    }
    assert!(different.is_empty(), "{different:?}");
}

#[test]
fn a_preview_holds_still_as_long_as_the_cursor_does() {
    for windows in [4, 8] {
        let mut restless = Vec::new();
        let mut desk = Desk::with_preview(true, windows);
        desk.shell.join_side(Side::Left);
        desk.wait(1.0);
        desk.grab(1, vec2(0.5, 0.2));
        // Down through all tiles, close enough to hit any narrow band.
        for x in [90.0, 400.0, 800.0, 1000.0, 1250.0, 1500.0] {
            for y in (12..888).step_by(6) {
                let point = vec2(x, f64::from(y));
                desk.move_to(point, 0.05);
                desk.wait(0.15);
                let shown = desk.shell.previewed().cloned();
                for _ in 0..15 {
                    desk.wait(FRAME);
                    if desk.shell.previewed() != shown.as_ref() {
                        restless.push(point);
                        break;
                    }
                }
            }
        }
        assert!(restless.is_empty(), "{windows} windows: {restless:?}");
    }
}

#[test]
fn passing_quickly_over_tiles_does_not_stir_them_up() {
    let mut desk = Desk::with_preview(true, 4);
    desk.grab(1, vec2(0.9, 0.5));
    desk.move_to(desk.cursor + vec2(-80.0, 0.0), 0.2);
    let before = desk.slots();
    let crossing = desk.cursor + vec2(850.0, 0.0);
    let start = desk.cursor;
    for frame in 1..=10 {
        desk.move_to(start.lerp(crossing, f64::from(frame) / 10.0), FRAME);
        assert_eq!(desk.slots(), before, "frame {frame}");
    }
}

#[test]
fn a_split_can_be_turned() {
    let mut desk = Desk::new(2);
    desk.shell.toggle_split();
    let stacked = [
        Rect::new(10.0, 10.0, 1580.0, 435.0),
        Rect::new(10.0, 455.0, 1580.0, 435.0),
    ];
    assert_eq!(desk.slots(), stacked);
    desk.shell.move_side(Side::Top, KEY_STEP);
    assert_eq!(
        desk.slots(),
        [stacked[1], stacked[0]],
        "and stays like that"
    );

    desk.shell.set_fullscreen(WindowId(2), Some(Pseudo));
    desk.shell.toggle_split();
    desk.shell.set_fullscreen(WindowId(2), None);
    assert_eq!(
        desk.slots(),
        [stacked[1], stacked[0]],
        "nobody could see it"
    );
    let floating = desk.open(Some(vec2(300.0, 200.0)));
    desk.shell.toggle_split();
    assert_eq!(desk.slots()[..2], [stacked[1], stacked[0]]);
    desk.shell.close(floating);
    desk.shell.toggle_split();
    assert_eq!(desk.slots()[..2], [RIGHT, LEFT]);
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn a_tile_that_opens_at_a_cursor_in_the_middle_comes_second() {
    // Hyprland 0.57 does the same.
    let mut desk = Desk::new(1);
    let open = |desk: &mut Desk| {
        desk.shell.pointer_moved(desk.shell.middle().unwrap());
        let id = desk.open(None);
        desk.slot(id.0).center()
    };
    let second = open(&mut desk);
    assert!(second.x > desk.slot(1).center().x);
    desk.shell.focus_side(Side::Left);
    let third = open(&mut desk);
    assert!(third.y > desk.slot(1).center().y);
}

#[test]
fn what_takes_the_place_of_the_focused_tile_gets_the_focus() {
    // 1 is the left half, 2 the upper right quarter and 3 the lower one.
    let leave: [fn(&mut Shell); 2] = [|shell| shell.close(WindowId(3)), |shell| shell.send_to(4)];
    for leave in leave {
        let mut desk = Desk::new(3);
        desk.shell.hover(WindowId(1));
        desk.shell.hover(WindowId(3));
        leave(&mut desk.shell);
        assert_eq!(desk.shell.focused(), Some(WindowId(2)), "not the last one");
        assert_eq!(desk.slots()[1], RIGHT);
    }

    // One that has a tab leaves the slot to that.
    let mut desk = Desk::new(3);
    desk.shell.join_side(Side::Top);
    desk.shell.hover(WindowId(1));
    desk.shell.hover(WindowId(3));
    desk.shell.close(WindowId(3));
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));

    // Closing one that is not focused changes nothing.
    let mut desk = Desk::new(3);
    desk.shell.hover(WindowId(1));
    desk.shell.close(WindowId(3));
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
}
