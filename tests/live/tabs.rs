//! The bars above windows that share a slot.

use aura_win::geom::Rect;
use aura_win::manager::{Handle, Os};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GetWindow, PostMessageW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetWindowPos, WM_LBUTTONDOWN,
};

use crate::program;
use crate::stage::{Stage, colors, is_close, until, wait};

const HEIGHT: f64 = 26.0;
/// The background, the tab that is shown, and its title.
const COLORS: [u32; 3] = [0x001f_1514, 0x0048_332f, 0x00f5_cac0];

fn place_of(stage: &Stage, bar: Handle) -> Rect {
    stage.os.look(bar).unwrap().outer
}

/// Whether there is only one bar, and that is where it belongs above this window.
fn is_above(stage: &Stage, title: &str) -> bool {
    let bars = stage.bars();
    let [bar] = bars.as_slice() else { return false };
    let frame = stage.frame(title);
    let place = Rect::new(frame.x, frame.y - HEIGHT, frame.w, HEIGHT);
    stage.is_settled(&[title]) && is_close(place_of(stage, *bar), place)
}

/// Whether the second window comes somewhere behind the first one.
fn is_behind(front: Handle, back: Handle) -> bool {
    // SAFETY: Windows checks the handle, and does not ask the programs.
    let next = |window: &HWND| unsafe { GetWindow(*window, GW_HWNDNEXT) };
    let mut behind = std::iter::successors(Some(front.0 as HWND), |window| Some(next(window)))
        .take_while(|window| !window.is_null());
    behind.any(|window| window == back.0 as HWND)
}

fn put_behind(window: Handle, front: Handle) {
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: Windows checks both handles, and does not wait for the program.
    unsafe { SetWindowPos(window.0 as HWND, front.0 as HWND, 0, 0, 0, 0, flags) };
}

/// Clicks a bar so far from its left edge, as a part of its width.
fn click(stage: &Stage, bar: Handle, share: f64) {
    let x = (place_of(stage, bar).w * share) as isize;
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { PostMessageW(bar.0 as HWND, WM_LBUTTONDOWN, 0, x | (5 << 16)) };
}

/// Has two of the windows share a slot, and says which ones: the one behind, and the one that is
/// shown.
fn join(stage: &Stage, titles: &[&'static str]) -> [&'static str; 2] {
    until("they are tiles", || stage.is_settled(titles));
    // Nothing has the focus on a desktop that nobody sees, but aura-win knows who would.
    for side in ["left", "right", "up", "down"] {
        stage.act(&format!("join {side}"));
        wait(0.1);
        if !stage.bars().is_empty() {
            break;
        }
    }
    let is_shown = |title: &&&str| is_above(stage, title);
    until("a window has a bar", || {
        titles.iter().any(|title| is_shown(&title))
    });
    let hidden = titles.iter().find(|title| !stage.is_on_screen(title));
    [hidden.unwrap(), titles.iter().find(is_shown).unwrap()]
}

#[test]
fn a_click_on_a_tab_shows_the_window_behind() {
    let stage = Stage::with("", 2);
    let [hidden, shown] = join(&stage, &["app 0", "app 1"]);
    let bar = stage.bars()[0];
    let place = place_of(&stage, bar);
    assert!(is_behind(stage.window(shown), bar));
    let colors = colors(bar, place.size());
    for color in COLORS {
        assert!(colors.contains(&color), "{color:#x} is missing");
    }

    // The order of the tabs stays the same, so one of these two is the one behind.
    for share in [0.25, 0.75, 0.25] {
        click(&stage, bar, share);
        wait(0.3);
    }
    let first = [hidden, shown].into_iter().find(|t| is_above(&stage, t));
    let first = first.unwrap();
    click(&stage, bar, 0.75);
    let second = if first == hidden { shown } else { hidden };
    until("the other one is shown", || {
        is_above(&stage, second) && !stage.is_on_screen(first)
    });
    // It is still the same bar, and none of the windows.
    assert_eq!(stage.bars(), [bar]);
    assert_eq!(stage.state()["windows"].as_array().unwrap().len(), 2);
    until("it is behind the new one", || {
        is_behind(stage.window(second), bar)
    });
}

#[test]
fn a_bar_comes_and_goes_with_its_window() {
    let mut stage = Stage::with("", 3);
    let titles = ["app 0", "app 1", "app 2"];
    let [_, shown] = join(&stage, &titles);
    let is_gone = |stage: &Stage| stage.bars().is_empty();
    stage.act("workspace 2");
    until("it is gone with its workspace", || is_gone(&stage));
    stage.act("workspace 1");
    until("it is back", || is_above(&stage, shown));

    stage.act("toggle-fullscreen real");
    until("nothing is above a window that covers all", || {
        is_gone(&stage)
    });
    stage.act("toggle-fullscreen real");
    until("it is back again", || is_above(&stage, shown));
    // Now it covers the tile beside it, and the bar has to do so as well.
    stage.act("toggle-fullscreen pseudo");
    let alone = titles
        .iter()
        .find(|title| **title != shown && stage.is_on_screen(title) && stage.frame(title).w > 0.0);
    let alone = stage.window(alone.unwrap());
    until("both are in front", || {
        let bars = stage.bars();
        let [bar] = bars.as_slice() else { return false };
        let is_wide = place_of(&stage, *bar).w > stage.os.monitors()[0].usable.w * 0.9;
        is_wide && is_behind(stage.window(shown), *bar) && is_behind(*bar, alone)
    });
    // As if somebody had clicked both of them. Windows only puts the windows on top.
    let bar = stage.bars()[0];
    until("the bar is covered", || {
        // aura-win may be faster than this can look.
        put_behind(alone, stage.window(shown));
        wait(0.005);
        is_behind(alone, bar)
    });
    until("it is in front again", || is_behind(bar, alone));
    assert!(is_behind(stage.window(shown), bar));
    stage.act("toggle-fullscreen pseudo");
    until("it is as small as before", || is_above(&stage, shown));

    stage.kill();
    until("a crash leaves none behind", || is_gone(&stage));
}

#[test]
fn a_bar_is_gone_once_its_window_is_alone() {
    let stage = Stage::with("", 2);
    let [hidden, shown] = join(&stage, &["app 0", "app 1"]);
    stage.tell(hidden, program::CLOSE, 0);
    until("there is none", || stage.bars().is_empty());
    until("its window has all the room", || {
        let whole = stage.os.monitors()[0].usable.inset(10.0);
        is_close(stage.frame(shown), whole)
    });
}

#[test]
fn nothing_is_left_of_bars_that_are_gone() {
    let stage = Stage::with("", 2);
    let titles = ["app 0", "app 1"];
    join(&stage, &titles);
    let round = || {
        for action in ["next-tab", "workspace 2"] {
            stage.act(action);
        }
        until("there is none", || stage.bars().is_empty());
        stage.act("workspace 1");
        until("there is one", || stage.bars().len() == 1);
    };
    (0..5).for_each(|_| round());
    let before = stage.usage();
    (0..40).for_each(|_| round());
    let after = stage.usage();
    assert!(
        after.gdi_objects <= before.gdi_objects + 2
            && after.user_objects <= before.user_objects + 2,
        "{before:?} {after:?}"
    );
}

#[test]
fn a_bar_that_nobody_touches_keeps_nobody_busy() {
    let stage = Stage::with("", 6);
    let titles = ["app 0", "app 1", "app 2", "app 3", "app 4", "app 5"];
    join(&stage, &titles);
    wait(4.0);
    let before = stage.usage();
    wait(8.0);
    let busy = (stage.usage().busy - before.busy) / 8.0;
    println!("it was busy for {:.2} % of the time", busy * 100.0);
    assert!(busy < 0.01, "{busy}");
}
