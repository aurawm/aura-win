//! Minimising a window with a key, and bringing it back with another one.

use super::*;

impl Room {
    fn is_minimised(&self, window: Handle) -> bool {
        self.desktop().window(window).look.is_minimised
    }

    /// Why aura-win does not do something.
    fn refusal(&mut self, action: &str) -> String {
        let now = self.desktop().now;
        let action = action.parse().unwrap();
        self.manager.perform(&action, now).unwrap_err().to_string()
    }
}

#[test]
fn a_window_goes_and_comes_back_with_a_key() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("minimise");
    assert!(room.is_minimised(b));
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.desktop().foreground, Some(a));
    room.act("restore");
    assert!(!room.is_minimised(b));
    assert_eq!([room.frame(a).w, room.frame(b).w], [LEFT.w; 2]);
    assert_eq!(room.desktop().foreground, Some(b));
    assert_eq!(room.manager.shell.focused(), Some(room.manager.ids[&b]));
    room.wait(1.0);
    assert!(room.requests_in(30.0).is_empty());
}

#[test]
fn the_last_one_comes_back_first() {
    let mut room = Room::new();
    let all = ["a", "b", "c", "d"].map(|name| room.open(name));
    // It does not matter whether somebody has used the key or the mouse.
    room.act("minimise");
    room.desktop()
        .change(all[2], |look| look.is_minimised = true);
    room.wait(0.3);
    room.act("minimise");
    room.act("minimise");
    assert!(all.iter().all(|window| room.is_minimised(*window)));
    // One is closed meanwhile, and one has come back in another way.
    room.desktop().close(all[1]);
    room.desktop().window(all[0]).look.is_minimised = false;
    room.desktop().activate(all[0]);
    room.wait(0.3);
    room.act("restore");
    assert!(!room.is_minimised(all[2]) && room.is_minimised(all[3]));
    room.act("restore");
    assert!(!room.is_minimised(all[3]));
    assert_eq!(room.desktop().foreground, Some(all[3]));
    assert!(
        room.refusal("restore")
            .contains("no window has been minimised")
    );
}

/// Some programs hide their window once it is minimised, and only have an icon then.
#[test]
fn a_window_that_its_program_has_put_away_stays_there() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().change(a, |look| look.is_minimised = true);
    room.wait(0.3);
    room.desktop().change(b, |look| look.is_minimised = true);
    room.wait(0.3);
    room.desktop().window(b).look.is_shown = false;
    room.wait(0.3);
    room.act("restore");
    assert!(!room.is_minimised(a) && room.is_minimised(b));
    assert!(room.refusal("restore").contains("no window"));
}

#[test]
fn only_what_the_user_is_looking_at_is_minimised() {
    let mut room = Room::new();
    // There is nothing to do.
    room.act("minimise");
    let a = room.open("a");
    let menu = room.desktop().open("menu");
    room.desktop().window(menu).look.has_caption = false;
    room.desktop().window(menu).look.can_resize = false;
    room.wait(0.3);
    assert!(room.refusal("minimise").contains("another window"));
    room.desktop().close(menu);
    room.wait(0.3);
    // Windows does not offer it either.
    room.desktop().window(a).look.has_buttons = false;
    room.wait(1.1);
    assert!(room.refusal("minimise").contains("cannot be minimised"));
    assert!(!room.is_minimised(a));
}

#[test]
fn it_also_counts_right_after_monitors_have_changed() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().monitors.truncate(1);
    room.wait(1.0);
    // Whatever Windows minimises by itself now comes back.
    room.desktop().change(a, |look| look.is_minimised = true);
    room.wait(0.5);
    assert!(!room.is_minimised(a));
    room.desktop().activate(b);
    room.wait(0.1);
    room.act("minimise");
    room.wait(8.0);
    assert!(room.is_minimised(b));
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn whoever_brings_a_window_back_goes_where_it_belongs() {
    let rule = "[[rule]]\napp-id = \"mail\"\nworkspace = 4";
    let mut room = Room::with(rule, |_| {});
    let a = room.open("a");
    let mail = room.open("mail");
    room.act("workspace 4");
    assert_eq!(room.desktop().foreground, Some(mail));
    room.act("minimise");
    room.act("workspace 1");
    room.act("restore");
    assert_eq!(room.workspace(), 4);
    assert_eq!(room.desktop().foreground, Some(mail));
    assert_eq!(room.frame(mail), WHOLE);
    // Only this once. If it opens by itself, nobody has asked for it.
    room.desktop().close(mail);
    room.act("workspace 1");
    room.desktop().activate(a);
    room.open("mail");
    room.wait(1.0);
    assert_eq!(room.workspace(), 1);
}

#[test]
fn a_program_that_hangs_is_minimised_later() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().window(b).mood = Mood::Hung;
    room.act("minimise");
    room.wait(3.0);
    assert!(!room.is_minimised(b));
    room.desktop().window(b).mood = Mood::Obedient;
    room.wait(1.2);
    assert!(room.is_minimised(b));
    assert_eq!(room.frame(a), WHOLE);
}
