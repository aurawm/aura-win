//! Going from one workspace to another.

use super::*;

#[test]
fn hidden_workspaces_never_fly_across_the_screen() {
    let mut desk = Desk::new(1);
    for workspace in [2, 4] {
        desk.shell.switch_to(workspace);
        desk.open(None);
        desk.wait(1.5);
    }
    // From 4 back to 0: workspace 2 changes sides without being shown.
    desk.shell.switch_to(0);
    for _ in 0..90 {
        desk.wait(FRAME);
        let hidden = desk.seen(2);
        let on_screen = hidden.x < SCREEN.w && hidden.max().x > 0.0;
        assert!(!on_screen, "{hidden:?}");
    }
    assert!(desk.shell.window(WindowId(1)).unwrap().is_visible());
    assert!(!desk.shell.window(WindowId(3)).unwrap().is_visible());
    assert_eq!(desk.seen(1), SCREEN.inset(10.0));
}

#[test]
fn a_window_that_leaves_goes_all_the_way_even_if_the_next_switch_comes_early() {
    let mut desk = Desk::new(1);
    for workspace in [2, 4] {
        desk.shell.switch_to(workspace);
        desk.open(None);
        desk.wait(1.5);
    }
    desk.shell.switch_to(2);
    desk.wait(1.5);
    // Workspace 2 leaves to the left, and belongs on the right before it is gone.
    desk.shell.switch_to(4);
    desk.wait(0.05);
    let mut last = desk.seen(2);
    assert!(last.x < 0.0 && last.max().x > 0.0, "{last:?}");
    desk.shell.switch_to(0);
    let in_sight = |rect: Rect| rect.x < SCREEN.w && rect.max().x > 0.0;
    for _ in 0..90 {
        desk.wait(FRAME);
        let now = desk.seen(2);
        if in_sight(last) {
            assert!(now.x <= last.x, "it turned around: {last:?} {now:?}");
        } else {
            assert!(!in_sight(now), "it came back: {now:?}");
        }
        last = now;
    }
    assert_eq!(last, desk.slot(2));
    assert!(last.x > SCREEN.w, "it waits on its side: {last:?}");
    desk.assert_at_rest();
}

#[test]
fn a_window_that_is_called_back_on_its_way_out_turns_around() {
    let mut desk = Desk::new(1);
    desk.shell.switch_to(2);
    desk.wait(0.05);
    let left = desk.seen(1);
    assert!(left.x < 0.0 && left.max().x > 0.0, "{left:?}");
    desk.shell.switch_to(0);
    desk.wait(FRAME);
    let step = (desk.seen(1).x - left.x).abs();
    assert!(step < SCREEN.w * 0.2, "it jumped by {step} px");
    desk.wait(1.5);
    assert_eq!(desk.seen(1), SCREEN.inset(10.0));
    desk.assert_at_rest();
}

#[test]
fn workspaces_tell_whether_they_are_shown_and_used() {
    let mut desk = Desk::new(1);
    desk.shell
        .add_screen("B".into(), Rect::new(1600.0, 0.0, 1280.0, 1024.0));
    let overview = |desk: &Desk, index| {
        let workspace = desk.shell.workspace(index);
        (workspace.screen, workspace.is_shown, workspace.is_empty)
    };
    assert_eq!(overview(&desk, 0), (0, true, false));
    assert_eq!(overview(&desk, 1), (1, true, true));
    assert_eq!(overview(&desk, 2), (0, false, true));

    // Pulled over to the second screen, it belongs there from then on.
    desk.shell.pointer_moved(vec2(2000.0, 500.0));
    desk.shell.switch_to(2);
    desk.open(None);
    desk.shell.switch_to(1);
    assert_eq!(overview(&desk, 2), (1, false, false));
    desk.shell.pointer_moved(SCREEN.center());
    desk.shell.show_workspace(2);
    assert_eq!(overview(&desk, 2), (1, true, false));
    assert_eq!(overview(&desk, 0), (0, true, false));
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));

    // Nobody can see a window that is closing on a hidden workspace.
    desk.shell.show_workspace(1);
    desk.shell.close(WindowId(2));
    assert_eq!(overview(&desk, 2), (1, false, true));
}

#[test]
fn there_is_a_next_workspace_among_those_that_are_used() {
    let mut desk = Desk::new(0);
    assert_eq!(desk.shell.workspace_beside(false), None);
    for index in [1, 4, 8] {
        desk.shell.switch_to(index);
        desk.open(None);
    }
    let mut go = |back| {
        let next = desk.shell.workspace_beside(back).unwrap();
        desk.shell.switch_to(next);
        next
    };
    assert_eq!([go(false), go(false), go(false)], [1, 4, 8]);
    assert_eq!([go(true), go(true), go(true)], [4, 1, 8]);
    // From an empty one it goes to its neighbours.
    desk.shell.switch_to(5);
    assert_eq!(desk.shell.workspace_beside(false), Some(8));
    assert_eq!(desk.shell.workspace_beside(true), Some(4));

    // Each screen has its own.
    desk.shell
        .add_screen("B".into(), Rect::new(1600.0, 0.0, 1280.0, 1024.0));
    desk.shell.pointer_moved(vec2(2000.0, 500.0));
    assert_eq!(desk.shell.workspace_beside(false), None);
}

#[test]
fn the_last_workspace_and_this_one_take_turns() {
    let mut desk = Desk::new(1);
    assert_eq!(desk.shell.last_workspace(), None);
    desk.shell.switch_to(0);
    assert_eq!(
        desk.shell.last_workspace(),
        None,
        "it has not gone anywhere"
    );
    desk.shell.switch_to(3);
    desk.shell.switch_to(6);
    for expected in [3, 6, 3] {
        assert_eq!(desk.shell.last_workspace(), Some(expected));
        desk.shell.switch_to(expected);
    }
    // A window may take somebody along as well.
    desk.shell.show(WindowId(1));
    assert_eq!(desk.shell.last_workspace(), Some(3));
}

#[test]
fn a_window_can_be_carried_to_another_workspace() {
    let mut desk = Desk::new(2);
    desk.grab(1, vec2(0.5, 0.5));
    desk.move_to(desk.cursor + vec2(200.0, 0.0), 0.2);
    desk.shell.switch_to(3);
    desk.wait(0.3);
    desk.shell.end_drag(desk.now);
    assert_eq!(desk.slot(1), SCREEN.inset(10.0));
    assert_eq!(desk.shell.focused(), Some(WindowId(1)));
    desk.shell.switch_to(0);
    assert_eq!(desk.slot(2), SCREEN.inset(10.0));
    assert_eq!(desk.shell.focused(), Some(WindowId(2)));
}

#[test]
fn a_window_sent_to_an_empty_workspace_stays_on_its_screen() {
    let mut desk = Desk::new(1);
    let right = SCREEN.translated(vec2(1600.0, 0.0));
    desk.shell.add_screen("B".into(), right);
    desk.shell.pointer_moved(right.center());
    for (workspace, screen) in [(5, 1), (0, 0)] {
        let id = desk.open(None);
        desk.shell.send_to(workspace);
        assert_eq!(desk.shell.screen_of(id), Some(screen));
        desk.wait(2.0);
    }
    // One that has windows stays where it is, even if nobody sees it.
    desk.shell.pointer_moved(SCREEN.center());
    let id = desk.open(None);
    desk.shell.send_to(5);
    assert_eq!(desk.shell.screen_of(id), Some(1));
}
