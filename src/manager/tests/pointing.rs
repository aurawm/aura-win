//! Windows that get the focus because somebody points at them, and the cursor that comes along
//! when a key gives it to one.

use super::fake::TASKBAR;
use super::*;

/// Two tiles beside each other, the left one first, with the focus on the right one.
fn two(config: &str) -> (Room, [Handle; 2]) {
    let mut room = Room::with(config, |_| {});
    let mut both = [room.open("a"), room.open("b")];
    both.sort_by(|a, b| room.frame(*a).x.total_cmp(&room.frame(*b).x));
    assert_eq!(both.map(|window| room.frame(window)), [LEFT, RIGHT]);
    let number = room.manager.ids[&both[1]].number();
    room.act(&format!("show-window {number}"));
    room.point(RIGHT.center());
    assert_eq!(room.focused(), [Some(both[1]); 2]);
    (room, both)
}

impl Room {
    /// What has the focus: in Windows, and in the shell.
    fn focused(&self) -> [Option<Handle>; 2] {
        let id = self.manager.shell.focused();
        let handle = id.map(|id| self.manager.apps[&id].handle);
        [self.desktop().foreground, handle]
    }

    /// Opens a window that aura-win leaves alone, such as a launcher.
    fn open_launcher(&mut self) -> Handle {
        let handle = self.desktop().open("launcher");
        self.desktop().change(handle, |look| look.is_tool = true);
        self.desktop()
            .window(handle)
            .set_frame(Rect::new(800.0, 300.0, 400.0, 300.0));
        self.wait(0.2);
        assert!(!self.manager.ids.contains_key(&handle));
        handle
    }
}

#[test]
fn a_window_gets_the_focus_when_somebody_points_at_it() {
    let (mut room, [left, right]) = two("");
    room.point(LEFT.center());
    assert_eq!(room.focused(), [Some(left); 2]);
    assert!(room.desktop().window(left).has_border);
    room.point(RIGHT.center());
    assert_eq!(room.focused(), [Some(right); 2]);
    // The gap between them belongs to nobody.
    room.point(vec2(960.0, 500.0));
    assert_eq!(room.focused(), [Some(right); 2]);
}

#[test]
fn nobody_has_to_like_that() {
    let (mut room, [_, right]) = two("focus-follows-mouse = false");
    room.point(LEFT.center());
    assert_eq!(room.focused(), [Some(right); 2]);
}

#[test]
fn only_a_mouse_that_moves_counts() {
    let (mut room, [left, _]) = two("cursor-follows-focus = false");
    room.act("focus left");
    // A wheel or a button also says that something happens to the mouse.
    room.point(RIGHT.center());
    assert_eq!(room.focused(), [Some(left); 2]);
    // Nobody moves it if a window opens below it.
    let new = room.open("c");
    assert_eq!(room.focused(), [Some(new); 2]);
}

#[test]
fn the_first_thing_that_the_mouse_does_changes_nothing() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    let other = if room.frame(a) == LEFT { LEFT } else { RIGHT };
    room.point(other.center());
    assert_eq!(room.focused(), [Some(b); 2]);
    room.point(other.center() + vec2(1.0, 0.0));
    assert_eq!(room.focused(), [Some(a); 2]);
}

#[test]
fn pointing_does_not_bring_a_window_to_the_front() {
    let (mut room, [left, right]) = two("");
    room.act("toggle-floating");
    let floating = room.frame(right);
    let beside = vec2(WHOLE.x + 20.0, WHOLE.max().y - 20.0);
    assert!(!floating.contains(beside));
    room.point(beside);
    assert_eq!(room.focused(), [Some(left); 2]);
    assert_eq!(room.desktop().windows[0].handle, right);
    room.point(floating.center());
    assert_eq!(room.focused(), [Some(right); 2]);
}

#[test]
fn it_waits_as_long_as_a_button_is_held_or_a_menu_is_open() {
    let (mut room, [left, right]) = two("");
    room.desktop().is_mouse_busy = true;
    room.point(LEFT.center());
    assert_eq!(room.focused(), [Some(right); 2]);
    // Letting go is not pointing, for somebody who has selected a text up to here.
    room.desktop().is_mouse_busy = false;
    room.point(LEFT.center());
    assert_eq!(room.focused(), [Some(right); 2]);
    room.point(LEFT.center() + vec2(1.0, 0.0));
    assert_eq!(room.focused(), [Some(left); 2]);
}

#[test]
fn a_launcher_keeps_the_focus() {
    let (mut room, [left, _]) = two("");
    let launcher = room.open_launcher();
    for at in [LEFT.min() + vec2(9.0, 9.0), vec2(900.0, 400.0)] {
        room.point(at);
        assert_eq!(room.focused()[0], Some(launcher));
    }
    // One that is out of sight does not need it any more.
    room.desktop().window(launcher).look.is_cloaked = true;
    room.point(LEFT.center());
    assert_eq!(room.focused(), [Some(left); 2]);
}

#[test]
fn the_desktop_and_the_taskbar_give_it_away() {
    for from in [DESKTOP, TASKBAR] {
        let (mut room, [left, right]) = two("");
        room.desktop().foreground = Some(from);
        room.wait(0.2);
        room.point(vec2(500.0, 1060.0));
        assert_eq!(room.focused()[0], Some(from));
        room.point(RIGHT.center());
        assert_eq!(room.focused(), [Some(right); 2]);
        room.point(LEFT.center());
        assert_eq!(room.focused(), [Some(left); 2]);
    }
}

#[test]
fn an_empty_screen_can_be_pointed_at() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    room.point(WHOLE.center());
    room.point(vec2(2500.0, 500.0));
    assert_eq!(room.focused(), [Some(DESKTOP), None]);
    let b = room.open("b");
    assert!(room.frame(b).x > 1920.0);
    room.point(WHOLE.center());
    assert_eq!(room.focused(), [Some(a); 2]);
}

#[test]
fn nothing_happens_while_monitors_come_and_go() {
    let (mut room, [left, right]) = two("");
    let with = room.desktop().monitors.clone();
    room.desktop().monitors.push(monitor("B", 1920.0));
    room.wait(0.02);
    assert!(room.manager.is_unsettled);
    room.desktop().cursor = LEFT.center();
    let now = room.desktop().now;
    room.manager.point(now);
    assert_eq!(room.focused(), [Some(right); 2]);
    room.desktop().monitors = with;
    room.wait(1.0);
    // Nobody has to wait any longer than that.
    room.point(LEFT.center() + vec2(1.0, 0.0));
    assert_eq!(room.focused(), [Some(left); 2]);

    room.desktop().monitors.clear();
    room.wait(20.0);
    room.desktop().requests.clear();
    room.point(vec2(960.0, 500.0));
    assert_eq!(room.desktop().requests, [""; 0]);
}

#[test]
fn a_window_that_is_on_its_way_is_not_meant() {
    let (mut room, [left, right]) = two("");
    room.desktop().window(left).mood = Mood::Hung;
    let now = room.desktop().now;
    let action: Action = "move left".parse().unwrap();
    room.manager.perform(&action, now).unwrap();
    // The other one is still where the cursor is now.
    room.point(LEFT.center() + vec2(5.0, 0.0));
    assert_eq!(room.focused(), [Some(right); 2]);
}

#[test]
fn a_window_that_does_not_leave_takes_nobody_to_its_workspace() {
    let (mut room, [left, right]) = two("");
    room.desktop().window(right).mood = Mood::Restless(RIGHT);
    room.act("send-to 2");
    // It has been asked often enough by then.
    room.wait(30.0);
    assert_eq!(room.frame(right), RIGHT);
    room.desktop().activate(right);
    room.desktop().foreground = Some(left);
    room.point(RIGHT.center() + vec2(5.0, 0.0));
    assert_eq!(room.os.pointed_at(), Some(right));
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.manager.shell.focused(), Some(room.manager.ids[&left]));
}

#[test]
fn whoever_moves_on_gets_the_last_one() {
    let (mut room, [left, right]) = two("");
    let last = room.open("c");
    let all = [left, right, last];
    for (index, window) in all.into_iter().cycle().take(20).enumerate() {
        let at = room.frame(window).center() + vec2(index as f64, 0.0);
        room.desktop().cursor = at;
        let now = room.desktop().now;
        room.manager.point(now);
        room.wait(0.02);
    }
    room.wait(0.5);
    assert_eq!(room.focused(), [Some(all[19 % 3]); 2]);
}

#[test]
fn a_window_that_windows_denies_the_focus_is_not_asked_for_forever() {
    let (mut room, [_, right]) = two("");
    room.desktop().is_focus_locked = true;
    room.point(LEFT.center());
    room.wait(2.0);
    assert_eq!(room.focused(), [Some(right); 2]);
    assert_eq!(room.requests_in(5.0), [""; 0]);
}

#[test]
fn the_cursor_goes_along_with_a_key() {
    let (mut room, [left, _]) = two("");
    room.act("focus left");
    assert_eq!(room.desktop().cursor, LEFT.center());
    assert_eq!(room.focused(), [Some(left); 2]);
    // So the next movement does not take the focus back.
    let at = room.desktop().cursor + vec2(3.0, 0.0);
    room.point(at);
    assert_eq!(room.focused(), [Some(left); 2]);
    // With nothing on that side there is nowhere to go.
    room.act("focus left");
    assert_eq!(room.desktop().cursor, at);
}

#[test]
fn what_is_in_front_where_the_cursor_goes_does_not_take_the_focus() {
    let rule = "[[rule]]\napp-id = \"b\"\nfloating = true\nposition = [0.5, 0.5]";
    let mut room = Room::with(rule, |_| {});
    let (tile, floating) = (room.open("a"), room.open("b"));
    assert!(room.frame(floating).contains(WHOLE.center()));
    room.point(WHOLE.center() + vec2(9.0, 0.0));
    assert_eq!(room.focused(), [Some(floating); 2]);
    let number = room.manager.ids[&tile].number();
    room.act(&format!("show-window {number}"));
    assert_eq!(room.desktop().cursor, WHOLE.center());
    assert_eq!(room.focused(), [Some(tile); 2]);
    // aura-win itself moves the mouse by nothing to be allowed to change the focus.
    room.point(WHOLE.center());
    assert_eq!(room.focused(), [Some(tile); 2]);
}

#[test]
fn the_cursor_can_stay_where_it_is() {
    let (mut room, _) = two("cursor-follows-focus = false");
    room.act("focus left");
    assert_eq!(room.desktop().cursor, RIGHT.center());
}

#[test]
fn the_cursor_goes_to_another_screen_as_well() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    room.open("a");
    room.act("workspace 2");
    assert_eq!(room.desktop().cursor.x, 2880.0);
    room.act("workspace 1");
    assert_eq!(room.desktop().cursor, WHOLE.center());
}

#[test]
fn the_cursor_goes_to_what_comes_from_the_scratchpad() {
    let (mut room, [left, right]) = two("");
    room.act("send-to scratchpad");
    let corner = vec2(20.0, 20.0);
    room.point(corner);
    assert_eq!(room.focused(), [Some(left); 2]);
    room.act("scratchpad");
    assert_eq!(room.focused(), [Some(right); 2]);
    let cursor = room.desktop().cursor;
    assert_eq!(cursor, room.frame(right).center());
    // It goes nowhere if it is there already.
    room.act("scratchpad");
    let near = cursor + vec2(30.0, 20.0);
    room.point(near);
    room.act("scratchpad");
    assert_eq!(room.desktop().cursor, near);
}

#[test]
fn the_cursor_stays_with_a_window_in_the_hand() {
    let (mut room, [_, right]) = two("");
    let at = RIGHT.min() + vec2(100.0, 5.0);
    room.point(at);
    room.desktop().change(right, |look| look.is_in_hand = true);
    room.wait(0.1);
    room.act("focus left");
    assert_eq!(room.desktop().cursor, at);
}
