//! Minimising windows with a key, bringing them back, and going to those that float.

use aura_win::geom::Rect;
use aura_win::manager::Os;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_RESTORE;

use crate::program;
use crate::stage::{Stage, is_close, until, wait};

const ALL: [&str; 3] = ["app 0", "app 1", "app 2"];

impl Stage {
    /// The title of the window that has the focus as far as aura-win knows.
    pub fn focused(&self) -> String {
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

/// Without Explorer, Windows leaves a small part of them at the bottom of the screen.
#[test]
fn nothing_is_left_on_the_screen_of_minimised_windows() {
    let mut stage = Stage::new("");
    stage.open("app", 3);
    let before = ALL.map(|title| stage.look(title).outer);
    stage.start();
    until("they are tiles", || stage.is_settled(&ALL));
    for _ in 0..2 {
        let title = stage.focused();
        stage.act("minimise");
        until("it is minimised", || stage.look(&title).is_minimised);
        until("nobody sees it any more", || !stage.is_on_screen(&title));
        stage.act("restore");
        until("it is back", || stage.is_settled(&ALL));
    }
    let title = stage.focused();
    stage.act("minimise");
    until("nobody sees it any more", || !stage.is_on_screen(&title));
    stage.act("quit");
    // There is nothing else to click, so it is as if aura-win had never been there.
    until("one can click it again", || stage.is_on_screen(&title));
    assert!(stage.look(&title).is_minimised);
    stage.tell(&title, program::SHOW, SW_RESTORE as usize);
    let place = ALL.iter().position(|other| *other == title);
    until("it is where it was at first", || {
        is_close(stage.look(&title).outer, before[place.unwrap()])
    });
}

#[test]
fn a_key_goes_to_the_floating_window_and_back() {
    let stage = Stage::with("", 3);
    until("they are tiles", || stage.is_settled(&ALL));
    let floating = stage.focused();
    stage.act("toggle-floating");
    stage.act("focus floating");
    let tile = stage.focused();
    assert_ne!(tile, floating);
    stage.act("focus floating");
    assert_eq!(stage.focused(), floating);
    let [front, back] = [&floating, &tile].map(|title| stage.window(title));
    until("it is in front", || {
        let windows = stage.os.windows();
        let place = |window| windows.iter().position(|other| *other == window);
        place(front) < place(back)
    });
}

#[test]
fn a_floating_window_comes_back_from_being_minimised_where_it_was() {
    let mut stage = Stage::with("", 2);
    let both = ["app 0", "app 1"];
    until("they are tiles", || stage.is_settled(&both));
    let title = stage.focused();
    let place = Rect::new(640.0, 260.0, 700.0, 500.0);
    stage.act("toggle-floating");
    until("it floats", || stage.is_settled(&both));
    // Until aura-win has seen that it is there, it would only be sent there again.
    wait(0.3);
    let window = stage.window(&title);
    stage.os.place(window, place);
    wait(0.3);
    assert_eq!(stage.look(&title).outer, place);
    assert!(stage.is_settled(&both));
    for _ in 0..3 {
        stage.act("minimise");
        until("it is minimised", || stage.look(&title).is_minimised);
        until("aura-win has let go of it", || stage.focused() != title);
        stage.act("restore");
        until("it has the focus again", || stage.focused() == title);
        until("everything is in place", || stage.is_settled(&both));
        assert_eq!(stage.look(&title).outer, place);
    }
}
