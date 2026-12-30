//! Windows that open and close, also dialogs.

use super::*;

#[test]
fn a_window_that_closes_shrinks_around_its_middle() {
    let mut desk = Desk::new(1);
    let before = desk.seen(1);
    desk.shell.close(WindowId(1));
    let mut last = before;
    while let Some(nodes) = desk.shell.seen(WindowId(1)) {
        let now = Rect::from_min_size(nodes[0], nodes[surface::NODES - 1] - nodes[0]);
        assert!(now.w <= last.w && now.h <= last.h, "{last:?} {now:?}");
        assert!((now.center() - before.center()).length() < 1e-6);
        assert!((now.w / now.h - before.w / before.h).abs() < 1e-6);
        // The size of its contents is not what changes.
        assert_eq!(desk.seen(1).size(), before.size());
        last = now;
        desk.wait(FRAME);
    }
    assert!(last.w < before.w * 0.95, "{last:?}");
}

#[test]
fn closing_a_window_hands_on_focus_and_space() {
    let mut desk = Desk::new(3);
    desk.shell.focus(WindowId(2));
    desk.shell.close(WindowId(2));
    assert_eq!(desk.shell.focused(), Some(WindowId(3)));
    assert_eq!(desk.slot(3), RIGHT);
    assert_eq!(desk.shell.window_at(RIGHT.center()), Some(WindowId(3)));
    desk.wait(2.0);
    assert!(desk.shell.window(WindowId(2)).is_none());
    desk.assert_at_rest();
}

#[test]
fn a_carried_window_may_close_and_a_screen_may_go_away() {
    let mut desk = Desk::new(3);
    desk.grab(2, vec2(0.5, 0.5));
    desk.move_to(vec2(200.0, 300.0), 0.2);
    desk.wait(0.2);
    desk.shell.close(WindowId(2));
    desk.shell.end_drag(desk.now);
    desk.wait(2.0);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);

    desk.grab(3, vec2(0.5, 0.5));
    desk.move_to(vec2(200.0, 300.0), 0.2);
    desk.shell.remove_screen("A");
    desk.shell.end_drag(desk.now);
    desk.wait(0.5);
    desk.shell.add_screen("B".into(), SCREEN);
    desk.wait(2.0);
    assert_eq!(desk.slots(), [LEFT, RIGHT], "nothing got lost");
    desk.assert_at_rest();
}

/// aura draws only as long as something is going on, and nothing happens without that.
#[test]
fn a_window_closed_out_of_sight_does_not_stay_forever() {
    let mut desk = Desk::new(2);
    let hidden = desk.shell.open(desk.shell.view(4), None);
    desk.shell.close(hidden);
    while desk.shell.is_animating() {
        desk.wait(FRAME);
    }
    assert!(desk.shell.window(hidden).is_none());
}

#[test]
fn a_window_can_open_out_of_sight() {
    let mut desk = Desk::new(2);
    let before = desk.slots();
    let there = desk.shell.open(desk.shell.view(3), None);
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
    assert_eq!(desk.shell.active_workspace(), 0);
    assert_eq!(desk.slots()[..2], before);
    assert!(!desk.shell.window(there).unwrap().is_visible());
    assert!(
        !desk.shell.is_animating(),
        "nobody sees it, so nothing moves"
    );
    assert!(!desk.shell.workspace(3).is_empty);

    let position = vec2(1.0, 0.0);
    let size = vec2(400.0, 300.0);
    let floating = desk.shell.open(
        desk.shell.view(3),
        Some(Floating {
            size,
            spot: Spot::Share(position),
        }),
    );
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
    desk.shell.switch_to(3);
    assert_eq!(desk.shell.focused(), Some(floating));
    desk.wait(2.0);
    assert_eq!(desk.seen(3).round(), SCREEN.inset(10.0));
    let corner = Rect::new(1600.0 - 10.0 - 400.0, 10.0, 400.0, 300.0);
    assert_eq!(desk.slot(4), corner);
    assert_eq!(desk.seen(4).round(), corner);
}

#[test]
fn a_window_appears_and_disappears_gradually() {
    let mut desk = Desk::new(1);
    let opacity = |desk: &Desk, id| desk.shell.window(id).map(Window::opacity);
    let id = desk.open(None);
    let mut last = opacity(&desk, id).unwrap();
    assert!(last < 0.2);
    while last < 1.0 {
        desk.wait(FRAME);
        let now = opacity(&desk, id).unwrap();
        assert!(now > last);
        last = now;
    }
    assert!(desk.now < 102.2, "took until {}", desk.now);
    // Nobody waits for one that opens out of sight, and it is all there when
    // somebody goes to look.
    let hidden = desk.shell.open(desk.shell.view(4), None);
    assert_eq!(opacity(&desk, hidden), Some(1.0));
    // One that is closed at once does not become more visible before it goes.
    let id = desk.open(None);
    desk.wait(FRAME);
    desk.shell.close(id);
    let before = opacity(&desk, id).unwrap();
    assert!(before < 0.3);
    desk.wait(1.0);
    assert_eq!(opacity(&desk, id), None);
    desk.assert_at_rest();
}

#[test]
fn a_window_that_opens_on_another_screen_leaves_the_focus_alone() {
    let mut desk = Desk::new(1);
    let right = SCREEN.translated(vec2(1600.0, 0.0));
    desk.shell.add_screen("B".into(), right);
    let there = desk.shell.workspaces.iter().position(|w| w.screen == 1);
    let id = desk.shell.open(desk.shell.view(there.unwrap()), None);
    assert!(desk.shell.window(id).unwrap().is_visible());
    assert_eq!(desk.slot(2), right.inset(10.0));
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.shell.show(id);
    assert_eq!(desk.shell.focused(), Some(id));
}

#[test]
fn a_floating_window_opens_on_the_screen_whatever_its_size() {
    for (size, at) in [(vec2(300.0, 200.0), 0.0), (vec2(4000.0, 2000.0), 1.0)] {
        let mut desk = Desk::new(0);
        let position = vec2(at, at);
        desk.shell.open(
            desk.shell.view(0),
            Some(Floating {
                size,
                spot: Spot::Share(position),
            }),
        );
        assert!(SCREEN.contains(desk.slot(1).min()), "{size:?}");
    }
}

#[test]
fn a_dialog_gives_the_focus_back_to_where_it_came_from() {
    let mut desk = Desk::new(2);
    desk.shell.hover(WindowId(1));
    let size = vec2(300.0, 200.0);
    let position = vec2(0.9, 0.5);
    let dialog = desk.shell.open(
        desk.shell.view(0),
        Some(Floating {
            size,
            spot: Spot::Share(position),
        }),
    );
    desk.shell.close(dialog);
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));

    // Whoever sends it away goes on with what was behind it.
    desk.shell.open(
        desk.shell.view(0),
        Some(Floating {
            size,
            spot: Spot::Share(position),
        }),
    );
    desk.shell.send_to(4);
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
}

#[test]
fn a_dialog_leaves_its_window_as_large_as_it_is() {
    for kind in [Pseudo, Real] {
        let mut desk = Desk::new(2);
        desk.shell.set_fullscreen(WindowId(1), Some(kind));
        let large = desk.slot(1);
        let (size, spot) = (vec2(300.0, 200.0), Spot::Over(WindowId(1)));
        let cell = desk.shell.active_cell();
        let dialog = desk.shell.open(cell, Some(Floating { size, spot }));
        desk.wait(1.0);
        assert_eq!(desk.slot(1), large);
        assert_eq!(desk.shell.focused(), Some(dialog));
        assert_eq!(desk.shell.window_at(SCREEN.center()), Some(dialog));
        assert_eq!(desk.slot(dialog.0).center(), large.center());

        // Whoever moves it, with a key or by hand, has not asked for anything else.
        desk.shell.move_side(Side::Left, KEY_STEP);
        desk.grab(dialog.0, vec2(0.5, 0.5));
        desk.move_to(vec2(400.0, 300.0), 0.3);
        desk.shell.end_drag(desk.now);
        assert!(desk.shell.is_fullscreen(WindowId(1)));
        assert_eq!(desk.shell.window_at(vec2(400.0, 300.0)), Some(dialog));
        desk.shell.close(dialog);
        assert_eq!(desk.shell.focused(), Some(WindowId(1)));
        assert_eq!(desk.slot(1), large);
    }
}

#[test]
fn a_dialog_opens_in_front_of_its_window() {
    let mut desk = Desk::new(2);
    let open = |desk: &mut Desk, owner: u32, size| {
        let spot = Spot::Over(WindowId(owner));
        let cell = desk.shell.window(WindowId(owner)).unwrap().cell();
        let id = desk.shell.open(cell, Some(Floating { size, spot }));
        desk.slot(id.0)
    };
    let size = vec2(300.0, 200.0);
    assert_eq!(open(&mut desk, 1, size).center(), LEFT.center().round());
    assert_eq!(open(&mut desk, 2, size).center(), RIGHT.center().round());
    // All of it is on the screen, even if it is wider than its window.
    let wide = open(&mut desk, 1, vec2(1200.0, 200.0));
    assert_eq!((wide.x, wide.center().y), (0.0, LEFT.center().y));

    // The same in a cell that nobody is looking at.
    desk.shell.look_side(Side::Right);
    desk.wait(1.0);
    let there = open(&mut desk, 2, size);
    let off = there.center() - desk.slot(2).center();
    assert!(off.length() < 1.0, "off by {off:?}");
    desk.shell.look_side(Side::Left);
    // And if its window is gone, in the middle.
    desk.shell.close(WindowId(2));
    desk.wait(1.0);
    let spot = Spot::Over(WindowId(2));
    let cell = desk.shell.active_cell();
    let id = desk.shell.open(cell, Some(Floating { size, spot }));
    assert_eq!(desk.slot(id.0).center(), SCREEN.center());
}
