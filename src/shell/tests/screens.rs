//! Screens that come, go and change.

use super::*;

#[test]
fn windows_stay_on_their_screen_when_it_moves() {
    let mut desk = Desk::new(2);
    desk.shell.toggle_floating(WindowId(2));
    desk.wait(2.0);
    let (tile, floating) = (desk.slot(1), desk.slot(2));

    let by = vec2(1920.0, 100.0);
    let area = SCREEN.translated(by);
    desk.shell.update_screen("A", area, area);
    desk.wait(2.0);
    assert_eq!(desk.slot(1), tile.translated(by));
    assert_eq!(desk.slot(2), floating.translated(by));
}

#[test]
fn floating_windows_stay_in_view_when_their_screen_shrinks() {
    let mut desk = Desk::new(1);
    let id = desk.open(Some(vec2(600.0, 400.0)));
    let corner = Rect::new(1000.0, 500.0, 600.0, 400.0);
    desk.shell.windows.get_mut(&id).unwrap().floating = Some(corner);

    // A bar takes some room but the screen is still the same.
    let below_bar = Rect::new(0.0, 40.0, 1600.0, 860.0);
    desk.shell.update_screen("A", SCREEN, below_bar);
    assert_eq!(desk.slot(2), corner);

    let small = Rect::new(0.0, 0.0, 1280.0, 720.0);
    desk.shell.update_screen("A", small, small);
    assert_eq!(desk.slot(2), Rect::new(680.0, 320.0, 600.0, 400.0));
}

#[test]
fn a_screen_that_comes_back_gets_its_workspaces_back() {
    let mut desk = Desk::new(1);
    let second = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), second);
    desk.shell.pointer_moved(second.center());
    desk.shell.switch_to(4);
    desk.open(None);
    desk.open(Some(vec2(300.0, 200.0)));
    desk.shell.switch_to(6);
    desk.open(None);
    desk.wait(2.0);
    let slots = desk.slots();

    // One screen after the other blinks, and then both of them do.
    for order in [&["B"][..], &["A"], &["A", "B"], &["B", "A"]] {
        for name in order {
            desk.shell.remove_screen(name);
            desk.wait(0.5);
        }
        for name in order {
            let area = if *name == "A" { SCREEN } else { second };
            desk.shell.add_screen((*name).into(), area);
            desk.wait(0.5);
        }
        desk.wait(2.0);
        let mut shown: Vec<_> = (desk.shell.screens().iter())
            .map(|s| (s.name.as_str(), s.workspace))
            .collect();
        shown.sort_unstable();
        assert_eq!(shown, [("A", 0), ("B", 6)], "after {order:?}");
        // The hidden workspace waits beside its own screen again.
        let visible = |id: u32| desk.shell.window(WindowId(id)).unwrap().is_visible();
        assert_eq!([1, 2, 3, 4].map(visible), [true, false, false, true]);
        assert_eq!(desk.slots(), slots, "after {order:?}");
        desk.assert_at_rest();
    }
}

/// The hardware backend adds every screen at the origin and moves it afterwards.
#[test]
fn floating_windows_are_where_they_were_when_a_screen_comes_back() {
    let small = Rect::new(0.0, 900.0, 1280.0, 720.0);
    let areas = [
        SCREEN.translated(vec2(1600.0, 0.0)),
        SCREEN.translated(vec2(0.0, 900.0)),
        small,
    ];
    for area in areas {
        // The workspace on the screen is the first, the middle and the last of three.
        for shown in 2..5 {
            let mut desk = Desk::new(0);
            desk.shell.update_screen("A", area, area);
            desk.shell.add_screen("B".into(), SCREEN);
            desk.shell.pointer_moved(SCREEN.center());
            for index in 2..5 {
                desk.shell.switch_to(index);
                desk.open(Some(vec2(300.0, 200.0)));
            }
            desk.shell.switch_to(shown);
            desk.wait(1.0);
            let slots = desk.slots();

            desk.shell.remove_screen("B");
            desk.wait(1.0);
            desk.shell.add_screen("B".into(), SCREEN);
            desk.shell.update_screen("B", SCREEN, SCREEN);
            desk.wait(1.0);
            assert_eq!(desk.shell.screens()[1].workspace, shown);
            assert_eq!(desk.slots(), slots, "beside {area:?}, showing {shown}");
        }
    }
}

/// Two screens, the second one smaller and with a bar, and a floating window on the
/// first at `place`.
fn desk_with_a_small_screen(place: Rect) -> Desk {
    let mut desk = Desk::new(0);
    let small = Rect::new(1600.0, 0.0, 800.0, 600.0);
    desk.shell.add_screen("B".into(), small);
    (desk.shell).update_screen("B", small, Rect::new(1600.0, 30.0, 800.0, 570.0));
    desk.shell.pointer_moved(SCREEN.center());
    let id = desk.open(Some(place.size()));
    desk.wait(1.0);
    desk.cursor = desk.slot(id.0).center();
    desk.shell.begin_drag(id, desk.cursor, desk.now);
    desk.move_to(place.center(), 0.5);
    desk.wait(0.5);
    desk.shell.end_drag(desk.now);
    desk.wait(1.0);
    assert_eq!(desk.slot(id.0), place);
    desk
}

#[test]
fn a_floating_window_gets_its_place_back_after_a_smaller_screen() {
    for place in [
        Rect::new(200.0, 100.0, 300.0, 200.0),
        Rect::new(1250.0, 650.0, 300.0, 200.0),
        // Partly out of sight.
        Rect::new(1450.0, 800.0, 300.0, 200.0),
        Rect::new(-120.0, 400.0, 300.0, 200.0),
        // Too large for the other screen.
        Rect::new(100.0, 50.0, 1400.0, 800.0),
    ] {
        let mut desk = desk_with_a_small_screen(place);
        for is_looked_at in [false, true] {
            desk.shell.remove_screen("A");
            if is_looked_at {
                desk.shell.switch_to(0);
                desk.wait(1.0);
                let there = desk.slot(1);
                let Screen { area, usable, .. } = desk.shell.screens()[0].clone();
                assert_eq!(there, there.moved_inside(usable));
                // Bars come and go, which is no reason to move it.
                desk.shell.update_screen("B", area, area);
                assert_eq!(desk.slot(1), there);
                desk.shell.update_screen("B", area, usable);
                assert_eq!(desk.slot(1), there);
                desk.shell.switch_to(1);
            }
            desk.shell.add_screen("A".into(), SCREEN);
            desk.wait(1.0);
            assert_eq!(desk.slot(1), place);
            desk.assert_at_rest();
        }

        // It stays where somebody looks at it, until that screen shows it again.
        desk.shell.remove_screen("A");
        desk.shell.switch_to(0);
        desk.shell.add_screen("A".into(), SCREEN);
        assert!(desk.slot(1).x >= 1600.0);
        desk.shell.pointer_moved(vec2(2000.0, 300.0));
        desk.shell.switch_to(5);
        desk.shell.pointer_moved(SCREEN.center());
        desk.shell.switch_to(0);
        assert_eq!(desk.slot(1), place);

        // The same if the screen itself is smaller for a while, step by step.
        for (w, h) in [(1280.0, 720.0), (800.0, 600.0), (1024.0, 768.0)] {
            let area = Rect::new(0.0, 0.0, w, h);
            desk.shell.update_screen("A", area, area);
            assert_eq!(desk.slot(1), desk.slot(1).moved_inside(area));
        }
        desk.shell.update_screen("A", SCREEN, SCREEN);
        assert_eq!(desk.slot(1), place);
    }
}

#[test]
fn a_floating_window_that_was_moved_meanwhile_stays_there() {
    let place = Rect::new(1250.0, 650.0, 300.0, 200.0);
    let mut desk = desk_with_a_small_screen(place);
    let away = |desk: &mut Desk| {
        desk.shell.remove_screen("A");
        desk.shell.switch_to(0);
        desk.wait(1.0);
    };
    let back = |desk: &mut Desk| {
        desk.shell.switch_to(1);
        desk.shell.add_screen("A".into(), SCREEN);
        desk.wait(1.0);
    };
    // Another size is no other place, whoever has chosen it.
    for size in [vec2(310.0, 190.0), vec2(340.0, 240.0)] {
        away(&mut desk);
        desk.shell.resize_floating(WindowId(1), size);
        back(&mut desk);
        assert_eq!(desk.slot(1), Rect::from_min_size(place.min(), size));
    }

    away(&mut desk);
    let there = desk.slot(1);
    desk.shell.focus(WindowId(1));
    desk.shell.move_side(Side::Left, KEY_STEP);
    let moved = desk.slot(1);
    assert!(moved.x < there.x);
    back(&mut desk);
    assert_eq!(desk.slot(1), moved.translated(vec2(-1600.0, 0.0)));
}

#[test]
fn a_second_screen_is_reached_by_dragging_and_by_keyboard() {
    let mut desk = Desk::new(2);
    let second = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), second);
    desk.grab(2, vec2(0.5, 0.5));
    desk.move_to(second.center(), 0.5);
    desk.wait(0.2);
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.slots(), [SCREEN.inset(10.0), second.inset(10.0)]);
    assert_eq!(desk.shell.screen_of(WindowId(2)), Some(1));

    desk.shell.focus_side(Side::Left);
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.shell.move_side(Side::Right, KEY_STEP);
    assert_eq!(desk.shell.screen_of(WindowId(1)), Some(1));

    desk.shell.remove_screen("B");
    assert_eq!(desk.shell.screens().len(), 1);
    desk.shell.switch_to(1);
    desk.wait(2.0);
    for slot in desk.slots() {
        assert_eq!(slot, slot.moved_inside(SCREEN));
    }
    desk.assert_at_rest();
}

#[test]
fn a_window_that_leaves_goes_to_its_place_even_if_its_monitor_is_unplugged() {
    let mut desk = Desk::new(1);
    let other = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), other);
    desk.shell.pointer_moved(other.center());
    desk.open(None);
    desk.shell.switch_to(4);
    desk.wait(1.0);
    desk.shell.switch_to(3);
    desk.wait(1.0);
    desk.open(None);
    desk.wait(1.0);
    desk.shell.switch_to(4);
    desk.wait(FRAME * 3.0);
    desk.shell.remove_screen("B");
    desk.wait(2.0);
    desk.assert_at_rest();
}

#[test]
fn the_user_stays_on_their_screen_when_another_one_goes_away() {
    let mut desk = Desk::new(1);
    let next = |x| Rect::new(x, 0.0, 1280.0, 1024.0);
    desk.shell.add_screen("B".into(), next(1600.0));
    desk.shell.add_screen("C".into(), next(2880.0));
    let there = desk.shell.screens()[1].workspace;
    desk.shell.switch_to(there);
    desk.shell.remove_screen("A");
    assert_eq!(desk.shell.active_workspace(), there);

    // Its workspaces are on the first screen left, and so is the user.
    desk.shell.add_screen("A".into(), SCREEN);
    desk.shell.remove_screen("B");
    assert_eq!(desk.shell.active_screen, 0);
}

#[test]
fn keys_lose_no_window_while_every_screen_is_off() {
    let keys: [fn(&mut Shell); 7] = [
        |shell| shell.send_to(4),
        |shell| _ = shell.move_side(Side::Left, KEY_STEP),
        |shell| _ = shell.join_side(Side::Left),
        |shell| _ = shell.switch_to(3),
        |shell| shell.toggle_floating(WindowId(2)),
        |shell| shell.toggle_split(),
        |shell| shell.resize_side(Side::Left, KEY_STEP),
    ];
    for floats in [false, true] {
        let mut desk = Desk::new(2);
        if floats {
            desk.shell.toggle_floating(WindowId(2));
        }
        desk.shell.remove_screen("A");
        for key in keys {
            key(&mut desk.shell);
        }
        desk.shell.add_screen("A".into(), SCREEN);
        for id in [WindowId(1), WindowId(2)] {
            let cell = &desk.shell.cells[desk.shell.window(id).unwrap().cell];
            assert!(cell.focus.contains(&id));
            let is_tile = !desk.shell.window(id).unwrap().is_floating();
            assert_eq!(cell.tree.contains(id), is_tile);
        }
    }
}

/// Whoever puts their computer into a dock, or takes another cable, still has only one screen.
#[test]
fn another_screen_instead_of_the_only_one_shows_the_same_workspace() {
    let mut desk = Desk::new(1);
    desk.shell.switch_to(4);
    let window = desk.open(None);
    desk.wait(2.0);
    desk.shell.remove_screen("A");
    desk.shell.add_screen("B".into(), SCREEN);
    desk.wait(2.0);
    assert_eq!(desk.shell.screens()[0].workspace, 4);
    assert!(desk.shell.window(window).unwrap().is_visible());
    // One that was here before still shows what it did then.
    desk.shell.switch_to(2);
    desk.shell.remove_screen("B");
    desk.shell.add_screen("A".into(), SCREEN);
    assert_eq!(desk.shell.screens()[0].workspace, 4);
}

#[test]
fn a_screen_comes_back_with_what_it_showed_last_and_nothing_older() {
    let mut desk = Desk::new(1);
    let second = Rect::new(1600.0, 0.0, 1280.0, 1024.0);
    let show = |desk: &mut Desk, screen: Rect, workspace: usize| {
        desk.shell.pointer_moved(screen.center());
        desk.shell.switch_to(workspace);
    };
    let shown = |desk: &Desk| {
        let screen = |name: &str| desk.shell.screen_named(name).unwrap();
        ["A", "B"].map(|name| desk.shell.screens()[screen(name)].workspace)
    };
    desk.shell.add_screen("B".into(), second);
    show(&mut desk, second, 6);
    desk.shell.remove_screen("B");
    // The first one shows that when the second one comes back, and something else later.
    show(&mut desk, SCREEN, 6);
    desk.shell.add_screen("B".into(), second);
    show(&mut desk, second, 1);
    show(&mut desk, SCREEN, 3);
    assert_eq!(shown(&desk), [3, 1]);
    // It may also show one that it has lost before.
    for last in [6, 1, 6] {
        show(&mut desk, second, last);
        for _ in 0..2 {
            desk.shell.remove_screen("B");
            desk.shell.add_screen("B".into(), second);
            assert_eq!(shown(&desk), [3, last]);
        }
    }
}
