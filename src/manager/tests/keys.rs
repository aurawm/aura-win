//! Windows that get all keys, also those that something is bound to.

use super::fake::TASKBAR;
use super::*;

impl Room {
    fn try_to(&mut self, action: Action) -> anyhow::Result<Request> {
        let now = self.desktop().now;
        self.manager.perform(&action, now)
    }

    fn gives_all_keys(&self) -> bool {
        self.manager.gives_all_keys()
    }
}

#[test]
fn a_window_gets_all_keys_until_somebody_takes_them_back() {
    let mut room = Room::new();
    let game = room.open("game");
    assert!(!room.gives_all_keys());
    room.act("take-keys");
    assert!(room.gives_all_keys());
    // One can see that, because nothing else says so.
    assert!(!room.desktop().window(game).has_border);
    room.act("take-keys");
    assert!(!room.gives_all_keys());
    assert!(room.desktop().window(game).has_border);
}

#[test]
fn only_that_window_gets_them() {
    let mut room = Room::new();
    let game = room.open("game");
    room.act("take-keys");
    let other = room.open("other");
    assert!(!room.gives_all_keys());
    assert!(room.desktop().window(other).has_border);
    room.desktop().activate(game);
    room.wait(0.2);
    assert!(room.gives_all_keys());
    assert!(!room.desktop().window(game).has_border);
    room.desktop().foreground = Some(DESKTOP);
    assert!(!room.gives_all_keys());
}

#[test]
fn a_window_that_aura_win_leaves_alone_can_have_them_as_well() {
    let rule = "[[rule]]\napp-id = \"game\"\nignore = true";
    let mut room = Room::with(rule, |_| {});
    let game = room.open("game");
    assert!(!room.manager.ids.contains_key(&game));
    room.act("take-keys");
    assert!(room.gives_all_keys());
}

#[test]
fn there_has_to_be_a_window() {
    let mut room = Room::new();
    for nothing in [None, Some(DESKTOP), Some(TASKBAR)] {
        room.desktop().foreground = nothing;
        let mistake = room.try_to(Action::TakeKeys).unwrap_err().to_string();
        assert_eq!(mistake, "no window has the focus");
        assert!(!room.gives_all_keys());
    }
}

#[test]
fn it_forgets_windows_that_are_gone() {
    let mut room = Room::new();
    let game = room.open("game");
    room.act("take-keys");
    room.desktop().close(game);
    room.wait(0.2);
    assert!(room.manager.with_all_keys.is_empty());
}

#[test]
fn only_the_key_to_take_them_back_is_left() {
    let own = "[binds]\n\"mod+f9\" = \"take-keys\"";
    let room = Room::with(own, |_| {});
    let all = room.manager.bindings(false);
    assert_eq!(all, room.manager.config.bindings());
    let left = room.manager.bindings(true);
    let left: Vec<_> = left.iter().map(ToString::to_string).collect();
    assert_eq!(left, ["alt+f9", "alt+shift+g"]);
}

#[test]
fn programs_can_ask_who_has_them() {
    let mut room = Room::new();
    room.open("game");
    room.act("take-keys");
    room.open("other");
    let report: serde_json::Value = serde_json::from_str(&room.manager.report().unwrap()).unwrap();
    let has = |index: usize| report["windows"][index]["has_all_keys"].clone();
    assert_eq!([has(0), has(1)], [true, false]);
}
