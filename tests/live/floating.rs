//! Windows that float are always on top, but not of their own pictures.

use std::time::Instant;

use aura_win::manager::{Handle, Os};
use aura_win::win32::Win32;

use crate::glide::SLOW;
use crate::photo::Photo;
use crate::program;
use crate::stage::{Stage, is_behind, until, wait};

const BOTH: [&str; 2] = ["app 0", "app 1"];

/// With one tile, and one window that floats in front of it.
fn stage(config: &str) -> Stage {
    let stage = Stage::with(config, 2);
    until("they are tiles", || stage.is_settled(&BOTH));
    rest(&stage);
    stage.act("toggle-floating");
    until("one of them floats", || {
        BOTH.iter().any(|title| stage.look(title).is_on_top)
    });
    rest(&stage);
    stage
}

fn rest(stage: &Stage) {
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.3);
}

/// Which one floats depends on which one had the focus.
fn who(stage: &Stage) -> [&'static str; 2] {
    let [a, b] = BOTH;
    if stage.look(a).is_on_top {
        [a, b]
    } else {
        [b, a]
    }
}

/// Does something, and says how often one has seen a curtain meanwhile, and how often this window
/// itself was in front of it.
fn watch(stage: &Stage, action: &str, window: Handle) -> [usize; 2] {
    let start = Instant::now();
    stage.act(action);
    let mut seen = [0; 2];
    // Before that it may not be there yet, and after that the window has arrived.
    while start.elapsed().as_secs_f64() < 0.5 {
        if let Some(curtain) = stage.curtains().first().copied()
            && start.elapsed().as_secs_f64() > 0.1
        {
            seen[0] += 1;
            seen[1] += usize::from(!is_behind(curtain, window));
        }
        wait(0.005);
    }
    println!("{action}: {seen:?}");
    seen
}

#[test]
fn it_is_always_on_top_until_aura_ends() {
    let stage = stage("");
    let [float, tile] = who(&stage);
    let [front, back] = [float, tile].map(|title| stage.window(title));
    assert!(!stage.look(tile).is_on_top && is_behind(front, back));
    stage.act("toggle-floating");
    until("it is a tile", || !stage.look(float).is_on_top);
    stage.act("toggle-floating");
    until("it floats again", || stage.look(float).is_on_top);
    // As if a game that is left alone came in front of it.
    stage.without_aura(|| {
        Win32::new().put_below(front, back);
        until("it is behind the other one", || is_behind(back, front));
        assert!(!stage.look(float).is_on_top);
    });
    until("it is on top again", || stage.look(float).is_on_top);
    stage.act("quit");
    until("both are as before", || {
        !stage.look(float).is_on_top && !stage.look(tile).is_on_top
    });
}

/// It is in front of the tile, so nothing hides a part of it.
#[test]
fn its_picture_is_in_front_of_the_tile() {
    let stage = stage(SLOW);
    let [float, _] = who(&stage);
    let number = float.trim_start_matches("app ").parse().unwrap();
    let before = stage.frame(float);
    let start = Instant::now();
    stage.act("resize left");
    let mut widths = Vec::new();
    while start.elapsed().as_secs_f64() < 1.0 {
        let curtain = stage.curtains().first().copied();
        let photo = curtain.and_then(|curtain| Photo::of(&stage, curtain));
        let place = photo.and_then(|photo| photo.find(program::color(number), stage.usable()));
        widths.extend(place.map(|place| place.w as i64));
        wait(0.001);
    }
    widths.dedup();
    let after = stage.frame(float);
    println!("from {} to {}: {widths:?}", before.w, after.w);
    let between = |width: &&i64| (**width as f64 - before.w) * (**width as f64 - after.w) < 0.0;
    assert!(widths.iter().filter(between).count() >= 4, "{widths:?}");
}

#[test]
fn one_sees_it_glide_all_the_same() {
    let stage = stage(SLOW);
    let [float, _] = who(&stage);
    let window = stage.window(float);
    for action in [
        "move left",
        "resize up",
        "toggle-floating",
        "toggle-floating",
    ] {
        let [curtain, in_front] = watch(&stage, action, window);
        assert!(
            curtain > 10 && in_front == 0,
            "{action}: {curtain} {in_front}"
        );
        rest(&stage);
    }
    until("it is on top again", || stage.look(float).is_on_top);
}

/// Then the window itself stays where it is for a while.
#[test]
fn one_sees_it_glide_even_if_its_program_hangs() {
    let stage = stage(SLOW);
    let [float, _] = who(&stage);
    let window = stage.window(float);
    stage.tell(float, program::FREEZE, 400);
    wait(0.05);
    let [curtain, in_front] = watch(&stage, "move left", window);
    assert!(curtain > 10 && in_front == 0, "{curtain} {in_front}");
}

#[test]
fn it_slides_with_the_part_that_it_is_in() {
    let stage = stage(SLOW);
    let [float, _] = who(&stage);
    let window = stage.window(float);
    for action in ["look right", "look left"] {
        let [curtain, in_front] = watch(&stage, action, window);
        assert!(
            curtain > 10 && in_front == 0,
            "{action}: {curtain} {in_front}"
        );
        rest(&stage);
    }
    until("it is on top again", || stage.look(float).is_on_top);
    assert!(stage.is_on_screen(float));
}

#[test]
fn the_overview_is_in_front_of_it() {
    let stage = stage("");
    let [float, _] = who(&stage);
    let window = stage.window(float);
    stage.act("overview");
    until("the overview is there", || !stage.overviews().is_empty());
    until("it is in front", || is_behind(stage.overviews()[0], window));
    wait(0.5);
    assert!(is_behind(stage.overviews()[0], window));
    stage.act("overview");
    until("it is on top again", || stage.look(float).is_on_top);
}

#[test]
fn a_fullscreen_window_is_in_front_of_it() {
    let stage = stage("");
    let [float, tile] = who(&stage);
    let [small, large] = [float, tile].map(|title| stage.window(title));
    stage.act("focus floating");
    stage.act("toggle-fullscreen");
    until("the tile is in front", || is_behind(large, small));
    rest(&stage);
    assert!(is_behind(large, small) && !stage.look(float).is_on_top);
    stage.act("toggle-fullscreen");
    until("it is on top again", || stage.look(float).is_on_top);
    assert!(is_behind(small, large));
}

/// All that a view shows sets out together. The pictures begin to move after two or three hundredths
/// of a second, and nobody is to see the window itself in front of them.
#[test]
fn it_does_not_stay_in_front_when_the_view_goes_away() {
    let stage = stage("[layout]\nglide-time = 200");
    let [float, _] = who(&stage);
    let window = stage.window(float);
    let mut times: Vec<_> = (0..8)
        .map(|_| {
            stage.act("look right");
            let mut since = None;
            let start = Instant::now();
            while start.elapsed().as_secs_f64() < 0.15 {
                let Some(curtain) = stage.curtains().first().copied() else {
                    continue;
                };
                let since = since.get_or_insert_with(Instant::now);
                if is_behind(curtain, window) {
                    return since.elapsed().as_secs_f64();
                }
            }
            panic!("it stays in front");
        })
        .inspect(|_| {
            rest(&stage);
            stage.act("look left");
            until("it is back", || stage.is_on_screen(float));
            rest(&stage);
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("in front for {times:.3?} s");
    // Not all of them, because the computer may be busy with something else.
    assert!(times[times.len() * 5 / 8] < 0.012, "{times:.3?}");
}
