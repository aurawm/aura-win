//! What one sees when the view goes to another part of a workspace, or to another workspace, with
//! real windows.

use std::time::Instant;

use aura_win::geom::{Rect, Vec2, vec2};
use aura_win::manager::Os;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;

use crate::glide::SLOW;
use crate::overview::over_the_edge;
use crate::photo::Photo;
use crate::program;
use crate::stage::{Stage, is_close, until, wait};

const BOTH: [&str; 2] = ["a 0", "b 1"];
/// To another part of a workspace, or to another workspace, and back.
const RIGHT: [&str; 2] = ["look right", "look left"];
const DOWN: [&str; 2] = ["look down", "look up"];
const NEXT: [&str; 2] = ["workspace 2", "workspace 1"];
/// Slow, and workspaces slide past as well.
const PAST: &str = "[layout]\nglide-time = 600\n[animation]\nworkspaces = \"slide\"";
/// The tab that is shown.
const TAB: u32 = 0x0043_3431;

/// "a 0" is alone where one is at first, and "b 1" is alone where the first of these actions leads.
/// The other one leads back.
fn stage(config: &str, [there, back]: [&str; 2]) -> Stage {
    let mut stage = Stage::new(config);
    stage.start();
    stage.open("a", 1);
    until("it is a tile", || stage.is_settled(&["a 0"]));
    stage.act(there);
    stage.open("b", 2);
    until("they are tiles", || stage.is_settled(&["b 0", "b 1"]));
    // It has the same colour as the one in the middle.
    stage.tell("b 0", WM_CLOSE, 0);
    until("it is gone", || stage.find("b 0").is_none());
    until("the other one has all the room", || {
        stage.frame("b 1").w > stage.usable().w * 0.9 && stage.frame("b 1").h > 900.0
    });
    stage.act(back);
    rest(&stage, "a 0");
    stage
}

/// Waits until nothing moves, and this one is on the screen.
fn rest(stage: &Stage, title: &str) {
    until("everything is where it belongs", || {
        stage.is_on_screen(title) && stage.is_settled(&BOTH) && stage.curtains().is_empty()
    });
    wait(0.2);
}

/// What there is to be seen of both windows, picture by picture.
fn film(stage: &Stage, start: Instant, seconds: f64) -> Vec<[Option<Rect>; 2]> {
    let mut film = Vec::new();
    while start.elapsed().as_secs_f64() < seconds {
        let front = stage.curtains().first().copied();
        let Some(photo) = front.and_then(|curtain| Photo::of(stage, curtain)) else {
            wait(0.001);
            continue;
        };
        // Also where nothing of them is to be: over bars, and beyond the screen.
        let everywhere = stage.os.monitors()[0].area.inset(-200.0);
        let seen = [0, 1].map(|number| photo.find(program::color(number), everywhere));
        if film.last() != Some(&seen) {
            film.push(seen);
        }
    }
    // The last one may be of a curtain that is just closing, and the first one of a curtain with
    // nothing on it yet. One sees the windows themselves then.
    if film.last() == Some(&[None; 2]) {
        film.pop();
    }
    if film.first() == Some(&[None; 2]) {
        film.remove(0);
    }
    assert!(!film.contains(&[None; 2]), "{film:?}");
    film
}

/// How far the window that comes is behind the one that leaves, in each picture with both. That is
/// the space between the edges that face each other.
fn gaps(film: &[[Option<Rect>; 2]], leaves: usize, way: Vec2) -> Vec<f64> {
    let both = film.iter().filter_map(|seen| seen[0].zip(seen[1]));
    let gap = |(a, b): (Rect, Rect)| {
        let (goes, comes) = if leaves == 0 { (a, b) } else { (b, a) };
        match (way.x, way.y) {
            (1.0, _) => comes.x - goes.max().x,
            (-1.0, _) => goes.x - comes.max().x,
            (_, 1.0) => comes.y - goes.max().y,
            _ => goes.y - comes.max().y,
        }
    };
    both.map(gap).collect()
}

fn check(stage: &Stage, action: &str, leaves: usize, way: Vec2) {
    let start = Instant::now();
    stage.act(action);
    let film = film(stage, start, 1.5);
    println!("{action}: {} pictures, {film:?}", film.len());
    let gaps = gaps(&film, leaves, way);
    assert!(film.len() >= 6 && gaps.len() >= 3, "{action}: {film:?}");
    // They always keep the same distance, up to rounding.
    assert!(
        gaps.iter()
            .all(|gap| *gap > 0.0 && (gap - gaps[0]).abs() <= 2.0),
        "{action}: {gaps:?}"
    );
    let usable = stage.usable();
    for place in film.iter().flatten().flatten() {
        assert_eq!(place.around(usable), usable, "{action}: {place:?}");
    }
    // The one that leaves is there from the start, and in the end there is only the other one.
    let [first, last] = [film[0], film[film.len() - 1]];
    assert!(first[leaves].is_some(), "{action}: {first:?}");
    let share = last[1 - leaves].map_or(0.0, |place| place.area() / usable.area());
    assert!(share > 0.8 && last[leaves].is_none(), "{action}: {last:?}");
    assert!(stage.is_settled(&BOTH) && stage.curtains().is_empty());
    assert!(stage.is_on_screen(BOTH[1 - leaves]) && !stage.is_on_screen(BOTH[leaves]));
}

#[test]
fn one_sees_the_parts_next_to_each_other_slide_past() {
    let stage = stage(SLOW, RIGHT);
    check(&stage, "look right", 0, Vec2 { x: 1.0, y: 0.0 });
    check(&stage, "look left", 1, Vec2 { x: -1.0, y: 0.0 });
}

#[test]
fn one_sees_workspaces_slide_past() {
    let stage = stage(PAST, NEXT);
    check(&stage, "workspace 2", 0, Vec2 { x: 1.0, y: 0.0 });
    check(&stage, "workspace 1", 1, Vec2 { x: -1.0, y: 0.0 });
}

/// Both are as large and in the same place, so only the colour changes.
#[test]
fn one_sees_a_workspace_turn_into_another_one() {
    let stage = stage(SLOW, NEXT);
    for (action, goes, comes) in [("workspace 2", 0, 1), ("workspace 1", 1, 0)] {
        let start = Instant::now();
        stage.act(action);
        let mut seen = Vec::new();
        while start.elapsed().as_secs_f64() < 1.5 {
            let front = stage.curtains().first().copied();
            let photo = front.and_then(|curtain| Photo::of(&stage, curtain));
            let Some(photo) = photo else {
                wait(0.001);
                continue;
            };
            let middle = stage.usable().center();
            seen.push(photo.at(middle).to_be_bytes());
        }
        seen.dedup();
        println!("{action}: {seen:02x?}");
        // A colour that is written as Windows does begins with its red part.
        let [from, to] = [goes, comes].map(|number| {
            let [r, g, b, _] = program::color(number).to_le_bytes();
            [0, r, g, b]
        });
        let is = |a: &[u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 4);
        let between = seen.iter().filter(|it| !is(it, from) && !is(it, to));
        assert!(between.count() >= 4, "{action}: {seen:02x?}");
        assert!(is(&seen[seen.len() - 1], to), "{action}: {seen:02x?}");
        until("the curtain is gone", || stage.curtains().is_empty());
        assert!(stage.is_settled(&BOTH));
        assert!(stage.is_on_screen(BOTH[comes]) && !stage.is_on_screen(BOTH[goes]));
    }
}

#[test]
fn one_sees_the_parts_above_each_other_slide_past() {
    let stage = stage(SLOW, DOWN);
    check(&stage, "look down", 0, Vec2 { x: 0.0, y: 1.0 });
    check(&stage, "look up", 1, Vec2 { x: 0.0, y: -1.0 });
}

#[test]
fn whoever_goes_back_and_forth_ends_up_in_the_right_place() {
    for way in [RIGHT, NEXT] {
        go_back_and_forth(way);
    }
}

fn go_back_and_forth(way: [&str; 2]) {
    let stage = stage("", way);
    let before = BOTH.map(|title| stage.frame(title));
    for pause in [0.0, 0.03, 0.08, 0.15] {
        for action in way.repeat(5) {
            stage.act(action);
            wait(pause);
        }
        rest(&stage, "a 0");
        let after = BOTH.map(|title| stage.frame(title));
        assert!(is_close(before[0], after[0]) && !stage.is_on_screen("b 1"));
        assert_eq!(before[1].size(), after[1].size());
    }
    stage.act(way[0]);
    rest(&stage, "b 1");
    assert!(!stage.is_on_screen("a 0"));
}

/// Also if what comes next has to be where something else still is.
#[test]
fn one_can_leave_the_workspace_on_the_way() {
    let stage = stage(SLOW, RIGHT);
    stage.act("look right");
    for workspaces in [&["workspace 2"][..], &["workspace 3", "workspace 2"]] {
        stage.act("workspace 1");
        rest(&stage, "b 1");
        for action in ["look left", "look right"].iter().chain(workspaces) {
            stage.act(action);
            wait(0.2);
        }
        until("nothing slides", || stage.curtains().is_empty());
        until("they are gone", || {
            !BOTH.iter().any(|title| stage.is_on_screen(title))
        });
    }
    stage.act("workspace 1");
    rest(&stage, "b 1");
}

#[test]
fn one_does_not_see_that_a_program_is_slow_to_leave_or_come() {
    let stage = stage(SLOW, RIGHT);
    for title in BOTH {
        stage.tell(title, program::FREEZE, 250);
    }
    check(&stage, "look right", 0, Vec2 { x: 1.0, y: 0.0 });
}

#[test]
fn tabs_slide_with_their_window() {
    let mut stage = Stage::new(PAST);
    stage.open("a", 2);
    stage.start();
    until("they are tiles", || stage.is_settled(&["a 0", "a 1"]));
    for side in ["left", "right", "up", "down"] {
        stage.act(&format!("join {side}"));
        wait(0.1);
        if !stage.bars().is_empty() {
            break;
        }
    }
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.3);
    let place = |stage: &Stage| stage.os.look(stage.bars()[0]).unwrap().outer;
    let before = place(&stage);
    for action in RIGHT.into_iter().chain(NEXT) {
        let start = Instant::now();
        stage.act(action);
        let mut seen = Vec::new();
        while start.elapsed().as_secs_f64() < 1.5 {
            let front = stage.curtains().first().copied();
            let photo = front.and_then(|curtain| Photo::of(&stage, curtain));
            let Some(photo) = photo else {
                wait(0.001);
                continue;
            };
            let area = stage.usable();
            let contents = [0, 1].map(|number| photo.find(program::color(number), area));
            let contents = contents.into_iter().flatten().next();
            if let Some((tab, window)) = photo.find(TAB, area).zip(contents) {
                assert!(tab.y < window.y, "{tab:?} and {window:?}");
                seen.push((window.max().x, window.max().x - tab.max().x));
            }
        }
        seen.dedup();
        println!("{action}: {seen:?}");
        // It is always as far from the right edge of its window.
        let is_even = |(_, off): &(f64, f64)| (off - seen[0].1).abs() <= 2.0;
        assert!(
            seen.len() >= 3 && seen.iter().all(is_even),
            "{action}: {seen:?}"
        );
        until("nothing moves", || stage.curtains().is_empty());
    }
    assert_eq!(place(&stage), before);
}

/// How far to the right one sees the first window in this row that has this colour.
fn end_of_first(photo: &Photo, y: f64, color: u32) -> Option<f64> {
    let is_it = |x: &u32| {
        let seen = photo.at(vec2(f64::from(*x), y)).to_be_bytes();
        // A colour that is written as Windows does begins with its red part, as does this one.
        let parts = seen[1..].iter().zip(color.to_le_bytes());
        parts.into_iter().all(|(a, b)| a.abs_diff(b) <= 4)
    };
    let start = (0..1920).find(is_it)?;
    let end = (start..1920).find(|x| !is_it(x))?;
    Some(f64::from(end))
}

/// Its program has not drawn what is beyond the edge of the screen.
#[test]
fn a_window_over_the_edge_of_the_screen_covers_nothing_that_comes() {
    let stage = over_the_edge("[layout]\nglide-time = 700");
    let float = stage.frame("b 1");
    // Further down Windows itself may say which keyboard there is, at the right edge.
    let rows = [float.y - 20.0, float.y + 60.0];
    let start = Instant::now();
    stage.act("look left");
    let mut count = 0;
    while start.elapsed().as_secs_f64() < 0.6 {
        let curtain = stage.curtains().first().copied();
        let photo = curtain.and_then(|curtain| Photo::of(&stage, curtain));
        // Above that window one sees where the tile that comes really ends.
        let ends = photo.map(|photo| rows.map(|y| end_of_first(&photo, y, program::color(0))));
        if let Some([Some(above), Some(beside)]) = ends {
            assert!((above - beside).abs() < 3.0, "{above} {beside}");
            count += 1;
        }
        wait(0.005);
    }
    assert!(count >= 5, "{count}");
}
