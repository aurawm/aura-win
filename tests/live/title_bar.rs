//! Taking off the title bars that Windows draws, and what becomes of them afterwards.

use std::mem::zeroed;

use aura_win::geom::Rect;
use aura_win::manager::{Os, TitleBar};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetPropW, GetWindowLongW, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOWNOACTIVATE, WS_CAPTION, WS_THICKFRAME,
};
use windows_sys::core::w;

use crate::program;
use crate::stage::{BAR, Stage, is_close, until, wait};

const FRAME: u32 = WS_CAPTION | WS_THICKFRAME;
const BOTH: [&str; 2] = ["app 0", "app 1"];

/// All that aura-win changes about a window, as Windows itself says it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Facts {
    style: u32,
    outer: Rect,
    /// The part that its program draws.
    inside: Rect,
    corners: i32,
    has_note: bool,
}

impl Stage {
    fn facts(&self, title: &str) -> Facts {
        let hwnd = self.window(title).0 as HWND;
        // SAFETY: Windows checks the handle, and writes only to what is ours. The attribute is a
        // number of four bytes.
        unsafe {
            let (mut size, mut corner): (RECT, POINT) = (zeroed(), zeroed());
            GetClientRect(hwnd, &raw mut size);
            ClientToScreen(hwnd, &raw mut corner);
            let mut corners = -1;
            let attribute = DWMWA_WINDOW_CORNER_PREFERENCE as u32;
            DwmGetWindowAttribute(hwnd, attribute, (&raw mut corners).cast(), 4);
            let [x, y, w, h] = [corner.x, corner.y, size.right, size.bottom].map(f64::from);
            Facts {
                style: GetWindowLongW(hwnd, GWL_STYLE) as u32,
                outer: self.look(title).outer,
                inside: Rect::new(x, y, w, h),
                corners,
                has_note: !GetPropW(hwnd, w!("aura-win.title-bar")).is_null(),
            }
        }
    }

    /// Whether there is nothing left of a title bar, not even a strip, and it is still a tile.
    fn is_plain(&self, title: &str) -> bool {
        let (facts, look) = (self.facts(title), self.look(title));
        let is_all = facts.inside == facts.outer && look.frame == look.outer;
        is_all && facts.style & FRAME == 0 && look.title_bar == TitleBar::TakenOff
    }

    fn are_plain_tiles(&self) -> bool {
        self.is_settled(&BOTH) && BOTH.iter().all(|title| self.is_plain(title))
    }
}

#[test]
fn nothing_is_left_of_the_title_bar_of_a_tile() {
    let stage = Stage::with("", 2);
    until("they have none", || stage.are_plain_tiles());
    // It is still a usual window to everybody who asks aura-win.
    let look = stage.look("app 0");
    assert!(look.has_caption && look.can_resize);
    stage.act("toggle-split");
    stage.act("workspace 2");
    stage.act("workspace 1");
    until("they still have none", || stage.are_plain_tiles());
}

#[test]
fn windows_get_everything_back_whoever_ends_aura_win() {
    for is_crash in [false, true] {
        let mut stage = Stage::new("");
        stage.open("app", 2);
        let before = BOTH.map(|title| stage.facts(title));
        assert_eq!(before[0].style & FRAME, FRAME);
        stage.start();
        until("they have none", || stage.are_plain_tiles());
        match is_crash {
            true => stage.kill(),
            false => drop(stage.act("quit")),
        }
        until("they are as before", || {
            BOTH.map(|title| stage.facts(title)) == before
        });
    }
}

#[test]
fn a_minimised_window_gets_its_title_bar_back_as_well() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    let before = BOTH.map(|title| stage.facts(title));
    stage.start();
    until("they have none", || stage.are_plain_tiles());
    stage.tell("app 1", program::SHOW, SW_MINIMIZE as usize);
    until("it is minimised", || stage.look("app 1").is_minimised);
    wait(0.3);
    stage.act("quit");
    until("nobody has to do anything any more", || {
        BOTH.iter().all(|title| !stage.facts(title).has_note)
    });
    stage.tell("app 1", program::SHOW, SW_RESTORE as usize);
    until("they are as before", || {
        BOTH.map(|title| stage.facts(title)) == before
    });
}

#[test]
fn a_program_that_hangs_holds_up_nobody() {
    let mut stage = Stage::new("");
    stage.open("app", 1);
    stage.open("other", 1);
    stage.tell("app 0", program::FREEZE, 2500);
    wait(0.1);
    stage.start();
    until("the other one has none", || stage.is_plain("other 0"));
    let mut longest: f64 = 0.0;
    for action in ["workspace 2", "workspace 1", "toggle-split", "toggle-split"] {
        longest = longest.max(stage.act(action));
    }
    println!("the longest answer took {:.1} ms", longest * 1e3);
    assert!(longest < 0.1, "{longest}");
    until("neither has the one that has hung", || {
        stage.is_plain("app 0") && stage.is_settled(&["app 0", "other 0"])
    });
}

/// Nobody can wait for it, but somebody stays behind.
#[test]
fn a_program_that_hangs_at_the_end_gets_it_back_later() {
    let mut stage = Stage::new("");
    stage.open("app", 1);
    let before = stage.facts("app 0");
    stage.start();
    until("it has none", || stage.is_plain("app 0"));
    stage.tell("app 0", program::FREEZE, 4000);
    wait(0.1);
    stage.act("quit");
    until("it is as before", || stage.facts("app 0") == before);
}

#[test]
fn a_new_configuration_puts_them_back_and_takes_them_off() {
    let stage = Stage::with("title-bars = true", 2);
    let have_them = || {
        let has_it = |title: &&str| stage.facts(title).style & FRAME == FRAME;
        BOTH.iter().all(has_it) && stage.is_settled(&BOTH)
    };
    until("they are tiles", have_them);
    wait(0.5);
    assert!(have_them() && !stage.facts("app 0").has_note);
    let frames = BOTH.map(|title| stage.frame(title));
    let are_there = || {
        let mut both = BOTH.iter().zip(&frames);
        both.all(|(title, frame)| is_close(stage.frame(title), *frame))
    };
    for _ in 0..2 {
        stage.rewrite_config("");
        stage.act("reload");
        until("they have none", || stage.are_plain_tiles() && are_there());
        stage.rewrite_config("title-bars = true");
        stage.act("reload");
        until("they have them again", || have_them() && are_there());
        assert!(!stage.facts("app 0").has_note);
    }
}

#[test]
fn a_maximised_window_without_a_title_bar_begins_below_the_bar() {
    let stage = Stage::with("", 2);
    until("they have none", || stage.are_plain_tiles());
    // Until then it could be the program that has opened it like that.
    wait(2.5);
    let usable = stage.os.monitors()[0].usable;
    let expected = Rect::new(usable.x, usable.y + BAR, usable.w, usable.h - BAR);
    stage.tell("app 0", program::SHOW, SW_MAXIMIZE as usize);
    until("it has the room below the bar", || {
        stage.look("app 0").is_maximised && is_close(stage.facts("app 0").inside, expected)
    });
    wait(0.5);
    assert!(is_close(stage.frame("app 0"), expected));
    stage.tell("app 0", program::SHOW, SW_SHOWNOACTIVATE as usize);
    until("they are tiles again", || stage.are_plain_tiles());
}

/// Browsers do that, and Windows still says that they have a title bar.
#[test]
fn a_window_whose_program_draws_its_title_bar_stays_as_it_is() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    stage.tell("app 0", program::OWN_TITLE_BAR, 0);
    until("it is a part of what is inside", || {
        let facts = stage.facts("app 0");
        facts.inside.y == facts.outer.y
    });
    let before = stage.facts("app 0");
    stage.start();
    until("they are tiles", || {
        stage.is_settled(&BOTH) && stage.is_plain("app 1")
    });
    wait(1.0);
    let now = stage.facts("app 0");
    assert_eq!((now.style, now.has_note), (before.style, false));
}

#[test]
fn a_program_can_fill_the_screen_and_come_back() {
    let stage = Stage::with("", 2);
    until("they have none", || stage.are_plain_tiles());
    let frames = BOTH.map(|title| stage.frame(title));
    let area = stage.os.monitors()[0].area;
    // As long as it is on its way to its place, that counts more.
    wait(0.3);
    stage.tell("app 0", program::FILL, 1);
    until("it has the screen", || is_close(stage.frame("app 0"), area));
    wait(1.0);
    assert!(is_close(stage.frame("app 0"), area));
    stage.tell("app 0", program::FILL, 0);
    until("both are where they were", || {
        let mut both = BOTH.iter().zip(&frames);
        stage.are_plain_tiles() && both.all(|(title, frame)| is_close(stage.frame(title), *frame))
    });
}

/// Some do that for a while, and have nothing else in mind.
#[test]
fn a_window_that_loses_its_buttons_still_gets_its_title_bar_back() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    let before = BOTH.map(|title| stage.facts(title));
    stage.start();
    until("they have none", || stage.are_plain_tiles());
    stage.tell("app 0", program::NO_BUTTON, 0);
    stage.tell("app 1", program::NO_BUTTON, 1);
    wait(1.2);
    assert!(stage.are_plain_tiles());
    stage.act("quit");
    until("they have a title bar again", || {
        let mut both = BOTH.iter().zip(&before);
        both.all(|(title, before)| {
            let now = stage.facts(title);
            (now.style & FRAME, now.outer, now.inside, now.has_note)
                == (FRAME, before.outer, before.inside, false)
        })
    });
}

#[test]
fn a_program_that_makes_a_new_frame_loses_that_as_well() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    let before = BOTH.map(|title| stage.facts(title));
    stage.start();
    until("they have none", || stage.are_plain_tiles());
    stage.tell("app 0", program::NEW_FRAME, 0);
    wait(0.2);
    until("it has none again", || stage.are_plain_tiles());
    stage.act("quit");
    // Its corners as well, although nobody could see any more what they were like.
    until("they are as before", || {
        BOTH.map(|title| stage.facts(title)) == before
    });
}
