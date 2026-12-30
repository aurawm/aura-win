//! The bar at the top of the screen.

use std::ptr::null_mut;

use aura_win::geom::Rect;
use aura_win::manager::Os;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SetWindowPos};

use crate::photo::colors;
use crate::stage::{BAR, Stage, click, is_behind, is_close, until, wait};

/// The background, the title, and the workspace that is shown.
const COLORS: [u32; 3] = [0x001f_1514, 0x00f5_cac0, 0x00ff_cf7d];

/// The middle of the first number, and of the second one.
const NUMBERS: [f64; 2] = [14.0, 43.0];

#[test]
fn a_bar_shows_the_workspaces_and_a_click_goes_to_one() {
    let stage = Stage::with("", 2);
    let both = ["app 0", "app 1"];
    until("they are tiles", || stage.is_settled(&both));
    until("there is a bar", || stage.screen_bars().len() == 1);
    let bar = stage.screen_bars()[0];
    let place = stage.os.look(bar).unwrap().outer;
    let screen = stage.os.monitors()[0].usable;
    assert_eq!(place, Rect::new(screen.x, screen.y, screen.w, BAR));
    for title in both {
        assert!(!stage.frame(title).overlaps(place));
        assert!(is_behind(stage.window(title), bar));
    }
    until("one can read it", || {
        let colors = colors(bar, place.size());
        COLORS.iter().all(|color| colors.contains(color))
    });

    stage.act("workspace 4");
    until("they are gone", || {
        both.iter().all(|title| !stage.is_on_screen(title))
    });
    let shown = || {
        let state = stage.state();
        let all = state["workspaces"].as_array().unwrap().clone();
        let shown = all.iter().find(|workspace| workspace["is_shown"] == true);
        shown.unwrap()["number"].as_u64().unwrap()
    };
    assert_eq!(shown(), 4);
    // Now there are two numbers: the one with the windows, and this one.
    wait(0.1);
    click(bar, NUMBERS[0]);
    until("they are back", || stage.is_settled(&both) && shown() == 1);
    assert!(both.iter().all(|title| stage.is_on_screen(title)));
    // Nothing is there any more.
    wait(0.1);
    click(bar, NUMBERS[1]);
    click(bar, place.w / 2.0);
    wait(0.3);
    assert_eq!(shown(), 1);
    assert_eq!(stage.screen_bars(), [bar]);
    assert_eq!(stage.state()["windows"].as_array().unwrap().len(), 2);
}

/// Windows moves all windows around when the monitors change.
#[test]
fn a_bar_that_somebody_moves_comes_back() {
    let stage = Stage::with("", 1);
    until("there is a bar", || stage.screen_bars().len() == 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let bar = stage.screen_bars()[0];
    let place = || stage.os.look(bar).unwrap().outer;
    let before = place();
    let [x, y, w, h] = [300, 400, 500, 30];
    // SAFETY: Windows checks the handle.
    unsafe { SetWindowPos(bar.0 as HWND, null_mut(), x, y, w, h, SWP_NOACTIVATE) };
    until("it is back", || place() == before);
    assert!(is_behind(stage.window("app 0"), bar));
}

#[test]
fn a_bar_goes_when_nobody_wants_it_and_after_a_crash() {
    let none = "[layout]\nbar-height = 0";
    let mut stage = Stage::with(none, 1);
    let whole = stage.os.monitors()[0].usable.inset(10.0);
    until("it has all the room", || {
        is_close(stage.frame("app 0"), whole)
    });
    assert!(stage.screen_bars().is_empty());
    stage.rewrite_config("");
    stage.act("reload");
    until("there is a bar", || stage.screen_bars().len() == 1);
    until("there is room for it", || {
        is_close(stage.frame("app 0"), stage.usable().inset(10.0))
    });
    stage.rewrite_config(none);
    stage.act("reload");
    until("it is gone", || stage.screen_bars().is_empty());
    until("all the room is back", || {
        is_close(stage.frame("app 0"), whole)
    });
    stage.rewrite_config("");
    stage.act("reload");
    until("it is there again", || stage.screen_bars().len() == 1);
    stage.kill();
    until("a crash leaves none behind", || {
        stage.screen_bars().is_empty()
    });
}
