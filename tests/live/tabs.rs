//! The bars above windows that share a slot.

use std::time::Instant;

use aura_win::geom::{Rect, Vec2};
use aura_win::manager::{Handle, Os};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
};

use crate::glide::SLOW;
use crate::photo::{Photo, colors};
use crate::program;
use crate::stage::{Stage, click, is_behind, is_close, until, wait};

const HEIGHT: f64 = 26.0;
/// The background, the tab that is shown, and its title.
const COLORS: [u32; 3] = [0x001f_1514, 0x0043_3431, 0x00f5_cac0];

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

fn put_behind(window: Handle, front: Handle) {
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: Windows checks both handles, and does not wait for the program.
    unsafe { SetWindowPos(window.0 as HWND, front.0 as HWND, 0, 0, 0, 0, flags) };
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
        click(bar, place_of(&stage, bar).w * share);
        wait(0.3);
    }
    let first = [hidden, shown].into_iter().find(|t| is_above(&stage, t));
    let first = first.unwrap();
    click(bar, place_of(&stage, bar).w * 0.75);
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
    until("it is out of sight with its workspace", || {
        let screen = stage.os.monitors()[0].area;
        let mut bars = stage.bars().into_iter();
        !bars.any(|bar| place_of(&stage, bar).overlaps(screen))
    });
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
        let is_wide = place_of(&stage, *bar).w > stage.usable().w * 0.9;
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
        let whole = stage.usable().inset(10.0);
        is_close(stage.frame(shown), whole)
    });
}

#[test]
fn nothing_is_left_of_bars_that_are_gone() {
    let stage = Stage::with("", 2);
    let titles = ["app 0", "app 1"];
    join(&stage, &titles);
    let round = || {
        for action in ["next-tab", "toggle-fullscreen real"] {
            stage.act(action);
        }
        until("there is none", || stage.bars().is_empty());
        stage.act("toggle-fullscreen real");
        until("there is one", || stage.bars().len() == 1);
    };
    (0..5).for_each(|_| round());
    let before = stage.usage();
    (0..40).for_each(|_| round());
    until("nothing is left", || stage.has_no_more_than(&before));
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

#[test]
fn a_bar_glides_along_with_its_window() {
    let stage = Stage::with(SLOW, 3);
    let [_, shown] = join(&stage, &["app 0", "app 1", "app 2"]);
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.5);
    let number = shown.trim_start_matches("app ").parse().unwrap();
    let before = stage.frame(shown);
    let start = Instant::now();
    stage.act("toggle-split");
    let mut pairs = Vec::new();
    while start.elapsed().as_secs_f64() < 1.5 {
        let curtain = stage.curtains().first().copied();
        let Some(photo) = curtain.and_then(|curtain| Photo::of(&stage, curtain)) else {
            wait(0.001);
            continue;
        };
        let usable = stage.usable();
        let Some(window) = photo.find(program::color(number), usable) else {
            continue;
        };
        // A title bar may be of glass, and the letters in the next one below are as dark as a bar
        // at their edges.
        let area = usable.within(Rect::from_min_size(Vec2::ZERO, window.max()));
        let bar = area.and_then(|area| photo.find(COLORS[0], area));
        pairs.extend(bar.map(|bar| (window, bar)));
    }
    assert!(is_above(&stage, shown) && stage.curtains().is_empty());
    let after = stage.frame(shown);
    assert!((after.w - before.w).abs() > 100.0, "{before:?} {after:?}");
    let mut widths: Vec<_> = pairs.iter().map(|(window, _)| window.w as i64).collect();
    widths.dedup();
    println!("it had these widths: {widths:?}");
    assert!(widths.len() >= 5, "{pairs:?}");
    for (window, bar) in &pairs {
        let off = [bar.x - window.x, bar.max().x - window.max().x];
        assert!(off.iter().all(|off| off.abs() < 6.0), "{bar:?} {window:?}");
        // The title bar is in between.
        let title = window.y - bar.max().y;
        assert!((0.0..60.0).contains(&title), "{bar:?} {window:?}");
    }
}
