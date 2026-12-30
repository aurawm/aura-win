//! How one sees windows get to their place.

use std::time::Instant;

use aura_win::geom::{Rect, vec2};
use aura_win::manager::{Handle, Os};

use crate::photo::{HOLE, Photo};
use crate::program;
use crate::stage::{Stage, is_close, until, wait};

/// So slow that there is time for enough photos, even while a game keeps the graphics card busy.
pub const SLOW: &str = "[layout]\nglide-time = 600";
const ALL: [&str; 4] = ["app 0", "app 1", "app 2", "app 3"];
/// No window is that narrow, in px. While a still fades, a few pixels may have the colour of one by
/// chance.
const SMALLEST: f64 = 100.0;

/// Windows with their titles, and what happens to them.
struct Film {
    /// The places of the windows themselves, whenever one has changed.
    real: Vec<Vec<Rect>>,
    /// What one sees of them on a curtain, one after the other.
    seen: Vec<Vec<Rect>>,
    /// What one sees of a window that has not drawn itself yet.
    unfinished: Vec<Rect>,
    /// When there was a curtain first and last, in seconds.
    from: f64,
    to: f64,
}

/// Looks at the windows "app 0" and so on for so long.
fn film(stage: &Stage, count: usize, start: Instant, seconds: f64) -> Film {
    let windows: Vec<_> = (0..count)
        .map(|n| stage.window(&format!("app {n}")))
        .collect();
    let mut film = Film {
        real: vec![Vec::new(); count],
        seen: vec![Vec::new(); count],
        unfinished: Vec::new(),
        from: f64::INFINITY,
        to: 0.0,
    };
    while start.elapsed().as_secs_f64() < seconds {
        for (window, places) in windows.iter().zip(&mut film.real) {
            note(places, stage.os.look(*window).unwrap().frame);
        }
        let front = stage.curtains().first().copied();
        // A photo takes a while, above all the first one.
        let now = start.elapsed().as_secs_f64();
        let Some(photo) = front.and_then(|curtain: Handle| Photo::of(stage, curtain)) else {
            wait(0.001);
            continue;
        };
        (film.from, film.to) = (film.from.min(now), now);
        let unfinished = photo.find(program::UNFINISHED, stage.usable());
        film.unfinished.extend(unfinished);
        for (number, places) in film.seen.iter_mut().enumerate() {
            photo
                .find(program::color(number), stage.usable())
                .filter(|place| place.w > SMALLEST)
                .into_iter()
                .for_each(|place| note(places, place));
        }
    }
    film
}

fn note(places: &mut Vec<Rect>, place: Rect) {
    if places.last() != Some(&place) {
        places.push(place);
    }
}

/// Two tiles that are next to each other.
fn two(stage: &Stage) -> [&'static str; 2] {
    let both = [ALL[0], ALL[1]];
    until("they are tiles", || stage.is_settled(&both));
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.5);
    both
}

/// The part of a window that its program draws, without the title bar and the edges.
fn is_inside(part: Rect, frame: Rect) -> bool {
    let (left, right) = (part.x - frame.x, frame.max().x - part.max().x);
    let (top, bottom) = (part.y - frame.y, frame.max().y - part.max().y);
    [left, right, bottom]
        .iter()
        .all(|off| (-3.0..12.0).contains(off))
        && (0.0..70.0).contains(&top)
}

#[test]
fn one_sees_tiles_glide_although_they_are_there_at_once() {
    let stage = Stage::with(SLOW, 2);
    let both = two(&stage);
    for action in ["toggle-split", "resize up", "toggle-split", "resize left"] {
        let before = both.map(|title| stage.frame(title));
        let start = Instant::now();
        let answer = stage.act(action);
        let film = film(&stage, 2, start, 1.5);
        println!(
            "{action}: answer after {:.0} ms, curtain from {:.0} to {:.0} ms, places seen {:?}",
            answer * 1000.0,
            film.from * 1000.0,
            film.to * 1000.0,
            film.seen.iter().map(Vec::len).collect::<Vec<_>>()
        );
        assert!(film.from < 0.15, "{action}: {}", film.from);
        assert!(film.to < 1.3, "{action}: {}", film.to);
        assert!(stage.curtains().is_empty(), "{action}");
        for (number, title) in both.iter().enumerate() {
            let (real, seen) = (&film.real[number], &film.seen[number]);
            // Its program has only heard of it once.
            assert_eq!(real.len(), 2, "{action}: {real:?}");
            assert!(seen.len() >= 5, "{action}: {seen:?}");
            // One sees it where it was, then where it is, and in between nothing jumps.
            assert!(
                is_inside(seen[0], before[number]) || seen[0] != seen[1],
                "{seen:?}"
            );
            let last = seen[seen.len() - 1];
            assert!(
                is_inside(last, stage.frame(title)),
                "{action}: {last:?} {real:?}"
            );
        }
        assert!(stage.is_settled(&both));
    }
}

/// Explorer does not run on this desktop, so there is no picture of what is behind all windows. But
/// these are at their new place already, and nobody is to see them there next to their pictures.
#[test]
fn one_does_not_see_the_windows_themselves_through_the_curtain() {
    let stage = Stage::with(SLOW, 2);
    two(&stage);
    let start = Instant::now();
    stage.act("toggle-split");
    // Between the windows and the edge of the screen, where none of them ever is.
    let beside = stage.usable().min() + vec2(3.0, 300.0);
    let mut seen = Vec::new();
    while start.elapsed().as_secs_f64() < 0.5 {
        let front = stage.curtains().first().copied();
        let is_whole = start.elapsed().as_secs_f64() > 0.15;
        let photo = front.and_then(|curtain| Photo::of(&stage, curtain));
        seen.extend(photo.filter(|_| is_whole).map(|photo| photo.at(beside)));
        wait(0.001);
    }
    println!("there is {seen:06x?}");
    assert!(seen.len() >= 5 && !seen.contains(&HOLE), "{seen:06x?}");
}

/// The live picture of a window of glass blurs what is behind the curtain. If that got lighter bit by
/// bit, it would be the window itself, and one would see its colours twice.
#[test]
fn a_curtain_goes_away_all_at_once() {
    let stage = Stage::with("[layout]\nglide-time = 200", 2);
    two(&stage);
    let beside = stage.usable().min() + vec2(3.0, 300.0);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let start = Instant::now();
        stage.act("toggle-split");
        while start.elapsed().as_secs_f64() < 0.8 {
            let front = stage.curtains().first().copied();
            // It is whole by then.
            let is_whole = start.elapsed().as_secs_f64() > 0.1;
            let photo = front.and_then(|curtain| Photo::of(&stage, curtain));
            // It may have gone while the photo was taken.
            let is_there = is_whole && stage.curtains().first().copied() == front;
            seen.extend(photo.filter(|_| is_there).map(|photo| photo.at(beside)));
            wait(0.001);
        }
    }
    println!("there is {seen:06x?}");
    let is_same = seen.iter().all(|color| *color == seen[0]);
    assert!(seen.len() >= 10 && is_same, "{seen:06x?}");
}

/// Some terminals can be told to be on top of everything. No curtain could cover them there.
#[test]
fn one_sees_a_tile_glide_that_was_always_on_top() {
    let mut stage = Stage::new(SLOW);
    stage.open("app", 2);
    stage.tell("app 1", program::ON_TOP, 0);
    until("it is on top", || stage.look("app 1").is_on_top);
    stage.start();
    let both = two(&stage);
    assert!(!stage.look("app 1").is_on_top);
    let start = Instant::now();
    stage.act("toggle-split");
    let film = film(&stage, 2, start, 1.5);
    let places: Vec<_> = film.seen.iter().map(Vec::len).collect();
    assert!(places.iter().all(|count| *count >= 5), "{places:?}");
    assert!(stage.is_settled(&both));
    stage.act("quit");
    until("it is on top again", || stage.look("app 1").is_on_top);
    assert!(!stage.look("app 0").is_on_top);
}

#[test]
fn one_does_not_see_that_a_program_is_slow() {
    let stage = Stage::with(SLOW, 2);
    let both = two(&stage);
    stage.tell(both[0], program::FREEZE, 150);
    let start = Instant::now();
    stage.act("toggle-split");
    let film = film(&stage, 2, start, 1.5);
    assert!(
        film.seen.iter().all(|seen| seen.len() >= 5),
        "{:?}",
        film.seen
    );
    assert_eq!(film.real[0].len(), 2, "{:?}", film.real);
    assert!(stage.is_settled(&both) && stage.curtains().is_empty());
}

/// Whoever moves pictures one by one misses some of them as soon as something else keeps them busy.
#[test]
fn windows_glide_evenly_even_if_aura_has_no_time() {
    let stage = Stage::with(SLOW, 2);
    let both = two(&stage);
    let before = stage.frame(both[1]);
    let start = Instant::now();
    stage.act("toggle-split");
    until("it has its new place", || stage.frame(both[1]) != before);
    let film = stage.without_aura(|| film(&stage, 2, start, 1.1));
    // Without any help it gets to its goal, and until then every photo shows it somewhere else.
    let after = stage.frame(both[1]);
    let seen = &film.seen[1];
    println!(
        "{} places while nobody moved anything: {seen:?}",
        seen.len()
    );
    assert!(is_inside(seen[seen.len() - 1], after), "{after:?}");
    // If aura-win had to move it, there would be one or two. More depends on how fast these photos
    // are, and other tests may keep the processor busy.
    assert!(seen.len() >= 5, "{seen:?}");
    let steps = seen
        .windows(2)
        .map(|two| (two[1].max() - two[0].max()).length());
    assert!({ steps }.all(|step| step < 250.0), "{seen:?}");
    until("it goes on", || stage.curtains().is_empty());
    assert!(stage.is_settled(&both));
}

/// As Explorer does and many others that draw with the processor: first nothing, and then piece by
/// piece.
#[test]
fn one_does_not_see_programs_draw() {
    let stage = Stage::with(SLOW, 2);
    let both = two(&stage);
    for title in both {
        stage.tell(title, program::DAWDLE, 60);
    }
    for action in ["toggle-split", "resize up", "toggle-split", "resize right"] {
        let start = Instant::now();
        stage.act(action);
        let film = film(&stage, 2, start, 1.5);
        assert_eq!(film.unfinished, [], "{action}");
        let seen = &film.seen;
        assert!(
            seen.iter().all(|seen| seen.len() >= 5),
            "{action}: {seen:?}"
        );
        assert!(stage.is_settled(&both) && stage.curtains().is_empty());
    }
}

#[test]
fn many_changes_in_a_row_end_in_the_right_place() {
    let stage = Stage::with("", 4);
    until("they are tiles", || stage.is_settled(&ALL));
    for action in ["move left", "move up", "resize right", "move down"].repeat(5) {
        stage.act(action);
        wait(0.05);
    }
    until("everything is in place", || stage.is_settled(&ALL));
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.5);
    assert!(stage.is_settled(&ALL) && stage.curtains().is_empty());
}

#[test]
fn windows_jump_if_somebody_wants_that() {
    let stage = Stage::with("[layout]\nglide-time = 0", 2);
    let both = two(&stage);
    let start = Instant::now();
    stage.act("toggle-split");
    let film = film(&stage, 2, start, 0.4);
    assert!(film.seen.iter().all(Vec::is_empty) && film.to == 0.0);
    assert!(stage.is_settled(&both));
}

#[test]
fn ten_windows_glide_at_once() {
    // Without a title bar some of them would be too small to find them in a photo.
    let stage = Stage::with(&format!("title-bars = true\n{SLOW}"), 10);
    let titles: Vec<_> = (0..10).map(|number| format!("app {number}")).collect();
    let titles: Vec<_> = titles.iter().map(String::as_str).collect();
    until("they are tiles", || stage.is_settled(&titles));
    until("nothing moves", || stage.curtains().is_empty());
    wait(0.5);
    let before: Vec<_> = titles.iter().map(|title| stage.frame(title)).collect();
    // One of them goes, and the others share what it leaves.
    let start = Instant::now();
    stage.act("resize right");
    let film = film(&stage, 10, start, 1.5);
    let has_moved = |n: &usize| !is_close(before[*n], stage.frame(titles[*n]));
    let moved: Vec<_> = (0..10).filter(has_moved).collect();
    let counts: Vec<_> = film.seen.iter().map(Vec::len).collect();
    println!("{} windows, places seen {counts:?}", moved.len());
    assert!(
        moved.len() >= 2 && moved.iter().all(|n| film.real[*n].len() == 2),
        "{:?}",
        film.real
    );
    assert!(
        moved.iter().all(|n| film.seen[*n].len() >= 3),
        "{:?}",
        film.seen
    );
    assert!(stage.is_settled(&titles) && stage.curtains().is_empty());
}
