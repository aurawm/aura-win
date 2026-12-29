//! Minimising windows with a key, and bringing them back.

use aura_win::geom::Rect;

use crate::stage::{Stage, is_close, until};

const ALL: [&str; 3] = ["app 0", "app 1", "app 2"];

impl Stage {
    /// The title of the window that has the focus as far as aura-win knows.
    fn focused(&self) -> String {
        let state = self.state();
        let mut windows = state["windows"].as_array().unwrap().iter();
        let focused = windows.find(|window| window["is_focused"] == true);
        focused.map_or(String::new(), |it| it["title"].as_str().unwrap().into())
    }

    fn whole(&self) -> Rect {
        self.usable().inset(10.0)
    }
}

#[test]
fn minimised_windows_come_back_one_after_the_other() {
    let stage = Stage::with("", 3);
    until("they are tiles", || stage.is_settled(&ALL));
    let mut gone = Vec::new();
    for _ in 0..2 {
        let title = stage.focused();
        stage.act("minimise");
        until("it is minimised", || stage.look(&title).is_minimised);
        until("aura-win knows", || stage.focused() != title);
        gone.push(title);
    }
    let last = stage.focused();
    until("the last one has all the room", || {
        is_close(stage.frame(&last), stage.whole())
    });
    while let Some(title) = gone.pop() {
        stage.act("restore");
        until("it has the focus again", || stage.focused() == title);
        assert!(!stage.look(&title).is_minimised);
    }
    until("they are tiles again", || stage.is_settled(&ALL));
    assert!(ALL.iter().all(|title| !stage.look(title).is_minimised));
}
