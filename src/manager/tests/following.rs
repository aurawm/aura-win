//! Rules that take the user along to where a window opens.

use super::*;

const MAIL: &str = "[[rule]]\napp-id = \"mail\"\nworkspace = 4\nfollow = true";

fn room() -> Room {
    Room::with(MAIL, |_| {})
}

impl Room {
    /// Opens a window that does not get the focus, as Windows has it for programs that nobody
    /// has just started.
    fn open_behind(&mut self, name: &str) -> Handle {
        let handle = {
            let mut desktop = self.desktop();
            let before = desktop.foreground;
            let handle = desktop.open(name);
            desktop.foreground = before;
            handle
        };
        self.wait(0.3);
        handle
    }
}

/// The menu of aura-win itself had it, for example.
#[test]
fn the_focused_window_can_have_the_focus_back() {
    let mut room = room();
    let nobody = Some(Handle(9999));
    for name in ["", "a"] {
        let window = match name {
            "" => DESKTOP,
            name => room.open(name),
        };
        room.desktop().foreground = nobody;
        room.wait(2.0);
        assert_eq!(room.desktop().foreground, nobody);
        let now = room.desktop().now;
        room.manager.take_focus_back(now);
        room.wait(0.1);
        assert_eq!(room.desktop().foreground, Some(window), "{name}");
    }
}

#[test]
fn a_program_that_somebody_starts_takes_them_along() {
    let mut room = room();
    let a = room.open("a");
    let mail = room.open("mail");
    assert_eq!(room.workspace(), 4);
    assert_eq!(room.frame(mail), WHOLE);
    assert_eq!(room.desktop().foreground, Some(mail));
    // Nobody has to stay there, not even for a moment.
    room.act("workspace last");
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.desktop().foreground, Some(a));
    room.wait(5.0);
    assert_eq!(room.workspace(), 1);
    assert!(!room.is_on_screen(mail));
}

#[test]
fn a_program_that_starts_by_itself_does_not() {
    let mut room = room();
    let a = room.open("a");
    let mail = room.open_behind("mail");
    room.wait(5.0);
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.desktop().foreground, Some(a));
    assert_eq!(room.window(mail).cell().workspace, 3);
    // Only once somebody wants to see it.
    room.desktop().activate(mail);
    room.wait(0.3);
    assert_eq!(room.workspace(), 4);
}

#[test]
fn the_focus_may_come_a_moment_later() {
    let mut room = room();
    room.open("a");
    let mail = room.open_behind("mail");
    assert_eq!(room.workspace(), 1);
    room.desktop().activate(mail);
    room.wait(0.3);
    assert_eq!(room.workspace(), 4);
    assert_eq!(room.desktop().foreground, Some(mail));
}

#[test]
fn a_window_that_closes_just_before_makes_no_difference() {
    let mut room = room();
    let a = room.open("a");
    // Many programs show a picture of themselves until they are ready.
    let picture = room.open("picture");
    room.desktop().close(picture);
    room.wait(0.05);
    let mail = room.open("mail");
    room.wait(1.0);
    assert_eq!(room.workspace(), 4);
    assert_eq!(room.desktop().foreground, Some(mail));
    assert!(!room.is_on_screen(a));
}

#[test]
fn what_is_there_when_it_starts_takes_nobody_along() {
    let mut mail = DESKTOP;
    let mut room = Room::with(MAIL, |desktop| {
        mail = desktop.open("mail");
        desktop.open("a");
    });
    room.wait(2.0);
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.window(mail).cell().workspace, 3);
}

#[test]
fn a_later_rule_can_say_no() {
    let but = "[[rule]]\napp-id = \"mail\"\nclass = \"mail window\"\nfollow = false";
    let mut room = Room::with(&format!("{MAIL}\n{but}"), |_| {});
    let a = room.open("a");
    room.open("mail");
    room.wait(1.0);
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn it_goes_there_again_when_a_window_comes_out_of_the_tray() {
    let mut room = room();
    room.open("a");
    let mail = room.open("mail");
    room.desktop().window(mail).look.is_shown = false;
    room.desktop().foreground = Some(DESKTOP);
    room.wait(1.0);
    room.act("workspace 1");
    room.wait(3.0);
    room.desktop().window(mail).look.is_shown = true;
    room.desktop().activate(mail);
    room.wait(0.3);
    assert_eq!(room.workspace(), 4);
    assert_eq!(room.desktop().foreground, Some(mail));
}

#[test]
fn the_cursor_comes_along_to_another_screen() {
    for (follows, expected) in [(true, 1), (false, 0)] {
        let config = format!("cursor-follows-focus = {follows}\n{MAIL}");
        let mut room = Room::with(&config, |desktop| {
            desktop.monitors.push(monitor("B", 1920.0));
        });
        room.act("workspace 1");
        room.open("a");
        let there = room.manager.shell.workspace(1).screen;
        assert_eq!(there, 1, "the second screen has the second workspace");
        // The fourth one has not been anywhere yet, so somebody has to take it there.
        room.act("workspace 2");
        room.act("workspace 4");
        room.act("workspace 2");
        room.act("workspace 1");
        room.desktop().cursor = vec2(10.0, 10.0);
        let mail = room.open("mail");
        assert_eq!(room.workspace(), 4);
        assert_eq!(room.manager.shell.active_screen(), 1);
        assert_eq!(room.desktop().foreground, Some(mail));
        let cursor = room.desktop().cursor;
        let screen = room.manager.shell.screen_at(cursor);
        assert_eq!(screen, Some(expected), "{cursor:?}");
    }
}
