//! All parts of a workspace at once, with real windows.

use std::collections::HashSet;
use std::time::Instant;

use aura_win::geom::{Rect, Vec2, vec2};
use aura_win::manager::{Handle, Os};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetLayeredWindowAttributes, LWA_ALPHA, PostMessageW, WHEEL_DELTA, WM_CLOSE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
};

use crate::glide::SLOW;
use crate::photo::Photo;
use crate::program;
use crate::stage::{Stage, is_behind, until, wait};
use crate::status::LISTENER;

const MIDDLE: u32 = 4;
const RIGHT: u32 = 5;
const QUICK: &str = "[layout]\nglide-time = 100";

impl Stage {
    fn overview(&self) -> Option<Handle> {
        let all = self.overviews();
        assert!(all.len() < 2);
        all.first().copied()
    }

    fn post(&self, message: u32, wparam: u32, at: Vec2) {
        let overview = self.overview().expect("it is open");
        let at = (at.y as isize) << 16 | at.x as isize;
        // SAFETY: Windows checks the handle, and does not wait.
        unsafe { PostMessageW(overview.0 as HWND, message, wparam as usize, at) };
    }

    fn click_overview(&self, at: Vec2) {
        self.post(WM_LBUTTONDOWN, 0, at);
        self.post(WM_LBUTTONUP, 0, at);
    }

    /// Moves the mouse bit by bit while the button is down.
    fn drag_in_overview(&self, from: Vec2, to: Vec2) {
        self.post(WM_LBUTTONDOWN, 0, from);
        for step in 1..=20 {
            let share = f64::from(step) / 20.0;
            self.post(WM_MOUSEMOVE, 0, from + (to - from) * share);
            wait(0.01);
        }
    }

    fn photo(&self) -> Option<Photo> {
        Photo::of(self, self.overview()?)
    }

    /// Where one sees in this part what a program draws in its window with that number, once
    /// nothing moves any more.
    fn picture(&self, part: u32, number: usize) -> Rect {
        let look = || self.photo()?.find(program::color(number), self.part(part));
        let mut last = None;
        until("nothing moves", || {
            wait(0.05);
            let now = look();
            now.is_some() && now == std::mem::replace(&mut last, now)
        });
        last.unwrap()
    }

    fn open_overview(&self) {
        self.act("overview");
        until("one sees it", || self.overview().is_some());
        assert_eq!(self.state()["is_overview"], true);
    }

    fn is_closed(&self) {
        until("it is gone", || self.overview().is_none());
        assert_eq!(self.state()["is_overview"], false);
    }

    /// One of the nine, counted from the top left, as large as it is on the overview.
    fn part(&self, number: u32) -> Rect {
        let usable = self.usable();
        let size = usable.size() * (1.0 / 3.0);
        let at = vec2(f64::from(number % 3), f64::from(number / 3));
        Rect::from_min_size(usable.min() + at.scale(size), size)
    }
}

/// "a 0" is alone in the middle, and "b 0" and "b 1" are on the right of it.
fn stage(config: &str) -> Stage {
    let mut stage = Stage::new(config);
    stage.start();
    stage.open("a", 1);
    until("it is a tile", || stage.is_settled(&["a 0"]));
    stage.act("look right");
    stage.open("b", 2);
    until("they are tiles", || stage.is_settled(&["b 0", "b 1"]));
    stage.act("look left");
    until("it is back", || stage.is_on_screen("a 0"));
    until("nothing glides", || stage.curtains().is_empty());
    wait(0.3);
    stage
}

#[test]
fn one_sees_everything_get_small_and_large_again() {
    let stage = stage(SLOW);
    let before = ["a 0", "b 0", "b 1"].map(|title| stage.frame(title));
    let start = Instant::now();
    stage.open_overview();
    let mut edges = Vec::new();
    while start.elapsed().as_secs_f64() < 1.5 {
        let photo = stage.photo().unwrap();
        let Some(seen) = photo.find(program::color(0), stage.usable()) else {
            // Nobody can see the overview itself before everything is on it.
            assert!(edges.is_empty(), "it was there already");
            continue;
        };
        edges.push(seen.x as u32);
        // Nothing is cut off, neither of the window nor of the parts below. The next window has the
        // same colour, so only the height is sure to be the one of this window.
        let width = seen.h * before[0].w / before[0].h;
        let right = seen.min() + vec2(0.99 * width, 0.5 * seen.h);
        assert_eq!(photo.at(right), photo.at(seen.center()), "{seen:?}");
        let corners = [0, 8].map(|part| stage.part(part).min() + vec2(25.0, 25.0));
        if corners.iter().all(|it| !seen.inset(-30.0).contains(*it)) {
            assert_eq!(photo.at(corners[0]), photo.at(corners[1]), "{seen:?}");
        }
    }
    // Its left edge starts where the window is, and never goes back.
    println!("{edges:?}");
    assert!(edges.is_sorted() && f64::from(edges[0]) < 100.0);
    assert!(f64::from(edges[edges.len() - 1]) > stage.part(MIDDLE).x);
    assert!(edges.iter().collect::<HashSet<_>>().len() >= 5);
    let pictures = [(MIDDLE, 0), (RIGHT, 0), (RIGHT, 1)].map(|(p, n)| stage.picture(p, n));
    assert!(pictures[0].w > 1.9 * pictures[1].w);
    assert!((pictures[1].w - pictures[2].w).abs() <= 1.0);

    // Nobody has chosen any of the others, so they all look the same.
    let photo = stage.photo().unwrap();
    let corner = |part| photo.at(stage.part(part).min() + vec2(25.0, 25.0));
    let others: HashSet<_> = [0, 1, 2, 3, 6, 7, 8].map(corner).into();
    assert_eq!(others.len(), 1);
    assert!(!others.contains(&photo.at(stage.part(0).min() + vec2(3.0, 3.0))));
    // The windows themselves have not heard of anything.
    let after = ["a 0", "b 0", "b 1"].map(|title| stage.frame(title));
    assert_eq!(after, before);

    stage.act("overview");
    stage.is_closed();
    assert_eq!(stage.frame("a 0"), before[0]);
}

/// The colours of all of that are pictures as well, and Windows does not paint what is not on any
/// screen.
#[test]
fn the_frame_is_whole_and_everything_is_in_its_part() {
    const ACCENT: u32 = 0x00ff_cf7d;
    let stage = stage(QUICK);
    stage.open_overview();
    // Everything has got there by then.
    wait(0.4);
    // All parts are as large, and so far from each other, so that says where the middle is.
    let mut frames = Vec::new();
    for part in [0, 2, 6, 8] {
        let near = stage.part(part);
        stage.post(WM_MOUSEMOVE, 0, near.center());
        let mut last = None;
        until("the frame is there and does not move", || {
            wait(0.05);
            let now = stage.photo();
            let found = now.as_ref().and_then(|it| it.find(ACCENT, near));
            let is_large = found.is_some_and(|it| it.w > 0.8 * near.w && it.h > 0.8 * near.h);
            let before = last.replace((now, found));
            is_large && before.is_some_and(|(_, before)| before == found)
        });
        let (photo, frame) = last.unwrap();
        let (photo, frame) = (photo.unwrap(), frame.unwrap());
        for step in 0..=20 {
            let share = f64::from(step) / 20.0;
            let along = (frame.size() - vec2(3.0, 3.0)) * share + vec2(1.0, 1.0);
            let far = frame.size() - vec2(2.0, 2.0);
            for at in [
                vec2(along.x, 1.0),
                vec2(along.x, far.y),
                vec2(1.0, along.y),
                vec2(far.x, along.y),
            ] {
                let is_there = photo.at(frame.min() + at) == ACCENT.swap_bytes() >> 8;
                assert!(is_there, "part {part}: {at:?} of {frame:?}");
            }
        }
        frames.push(frame);
    }
    let [first, last] = [frames[0], frames[3]];
    let middle = first.translated((last.min() - first.min()) * 0.5);
    let (cell, window) = (middle.inset(3.0), stage.picture(MIDDLE, 0));
    assert!(cell.around(window) == cell, "{window:?} is not in {cell:?}");
}

#[test]
fn a_click_goes_to_a_window_or_to_an_empty_part() {
    let stage = stage(QUICK);
    stage.open_overview();
    stage.click_overview(stage.picture(RIGHT, 1).center());
    stage.is_closed();
    until("one sees them", || stage.is_settled(&["b 0", "b 1"]));
    assert!(stage.is_on_screen("b 1") && !stage.is_on_screen("a 0"));

    stage.open_overview();
    stage.picture(MIDDLE, 0);
    stage.click_overview(stage.part(0).center());
    stage.is_closed();
    until("they are gone", || !stage.is_on_screen("b 1"));
    assert!(!stage.is_on_screen("a 0") && !stage.is_on_screen("b 0"));
}

#[test]
fn a_window_is_dragged_somewhere_else() {
    let stage = stage(QUICK);
    stage.open_overview();
    let from = stage.picture(RIGHT, 1);
    let to = stage.part(0).center();
    stage.drag_in_overview(from.center(), to);
    // One sees it at the cursor, and where it would be.
    let held = stage.state();
    assert_eq!(held["is_overview"], true);
    until("the other one has all the room", || {
        stage.picture(RIGHT, 0).w > 1.9 * from.w
    });
    stage.post(WM_LBUTTONUP, 0, to);
    until("it is there", || stage.picture(0, 1).w > 1.9 * from.w);
    // Its program has drawn the other one as well, although that is not where one would go now.
    until("it is large", || {
        stage.frame("b 0").w > 0.95 * stage.usable().w
    });
    wait(0.3);
    let other = stage.picture(RIGHT, 0);
    assert!(other.w > 1.9 * from.w);
    let photo = stage.photo().unwrap();
    let share = |x: f64, y: f64| photo.at(other.min() + vec2(x, y).scale(other.size()));
    let corners = [(0.05, 0.05), (0.95, 0.05), (0.05, 0.95), (0.95, 0.95)];
    assert!(
        corners
            .iter()
            .all(|(x, y)| share(*x, *y) == share(0.5, 0.5))
    );
    stage.post(WM_KEYDOWN, VK_ESCAPE.into(), Vec2::ZERO);
    stage.is_closed();
    until("it has all of the screen", || stage.is_settled(&["b 1"]));
    let (alone, usable) = (stage.frame("b 1"), stage.usable());
    assert!(alone.w > 0.95 * usable.w && alone.h > 0.95 * usable.h);
    assert!(!stage.is_on_screen("a 0") && !stage.is_on_screen("b 0"));
}

#[test]
fn keys_go_to_another_part_and_back() {
    let stage = stage(QUICK);
    stage.open_overview();
    stage.post(WM_KEYDOWN, VK_RIGHT.into(), Vec2::ZERO);
    stage.post(WM_KEYDOWN, VK_RETURN.into(), Vec2::ZERO);
    stage.is_closed();
    until("one sees them", || stage.is_on_screen("b 1"));
    stage.open_overview();
    stage.post(WM_KEYDOWN, VK_LEFT.into(), Vec2::ZERO);
    stage.post(WM_KEYDOWN, VK_ESCAPE.into(), Vec2::ZERO);
    stage.is_closed();
    until("one sees it", || stage.is_on_screen("a 0"));
    // Alt+F4 only leaves it.
    stage.open_overview();
    stage.post(WM_CLOSE, 0, Vec2::ZERO);
    stage.is_closed();
    assert!(stage.is_on_screen("a 0"));
}

#[test]
fn a_program_that_hangs_does_not_hold_it_up() {
    let stage = stage(QUICK);
    stage.tell("b 0", program::FREEZE, 3000);
    let start = Instant::now();
    stage.open_overview();
    let place = stage.picture(RIGHT, 1);
    stage.click_overview(place.center());
    stage.is_closed();
    let seconds = start.elapsed().as_secs_f64();
    println!("{seconds:.2} s");
    assert!(seconds < 2.0);
    until("they are there", || stage.is_settled(&["b 0", "b 1"]));
}

#[test]
fn whoever_presses_the_keys_again_and_again_ends_up_where_they_were() {
    let stage = stage(QUICK);
    let before = stage.frame("a 0");
    for round in 0..40 {
        stage.act("overview");
        wait(f64::from(round % 8) * 0.02);
    }
    stage.is_closed();
    assert_eq!(stage.frame("a 0"), before);
    assert!(!stage.is_on_screen("b 0"));
}

#[test]
fn nothing_is_left_of_it_and_nobody_is_busy_with_it() {
    let stage = stage(QUICK);
    let round = || {
        stage.open_overview();
        stage.act("overview");
        stage.is_closed();
    };
    (0..5).for_each(|_| round());
    let before = stage.usage();
    (0..40).for_each(|_| round());
    until("nothing is left", || stage.has_no_more_than(&before));

    stage.open_overview();
    wait(1.0);
    let before = stage.usage();
    wait(5.0);
    let busy = stage.usage().busy - before.busy;
    println!("busy for {busy:.3} s of 5 s");
    assert!(busy < 0.1);
}

#[test]
fn the_bar_at_the_top_hears_of_the_mouse_all_the_same() {
    let config = format!("status-command = {LISTENER:?}\n{QUICK}");
    let stage = Stage::with(&config, 2);
    let has_heard = |what: &str| stage.status().split('\t').next() == Some(what);
    until("the command has said something", || has_heard("on"));
    wait(0.2);
    let bar = stage.os.look(stage.screen_bars()[0]).unwrap().outer;
    let on_text = vec2(bar.max().x - 400.0, bar.center().y);
    stage.open_overview();
    stage.click_overview(on_text);
    until("it has heard of the click", || has_heard("2 left"));
    stage.post(WM_RBUTTONDOWN, 0, on_text);
    until("it has heard of that as well", || has_heard("2 right"));
    stage.post(WM_MOUSEWHEEL, WHEEL_DELTA << 16, on_text);
    until("it has heard of the wheel", || has_heard("2 up"));
    // None of that is about the overview.
    assert_eq!(stage.state()["is_overview"], true);
}

/// "b 1" floats over the left edge of the part on the right, and one sees that part.
pub fn over_the_edge(config: &str) -> Stage {
    let stage = stage(config);
    stage.act("look right");
    stage.act("focus right");
    stage.act("toggle-floating");
    (0..25).for_each(|_| _ = stage.act("move left"));
    until("nothing glides", || stage.curtains().is_empty());
    wait(0.3);
    let frame = stage.frame("b 1");
    assert!(frame.x < -200.0 && frame.center().x > 0.0, "{frame:?}");
    stage
}

/// Its program has not drawn what is beyond the edge of the screen, and nobody has seen that before.
#[test]
fn a_window_over_the_edge_of_the_screen_covers_nothing_in_the_next_part() {
    let stage = over_the_edge(QUICK);
    let float = stage.frame("b 1");
    stage.open_overview();
    let (tile, own) = (stage.picture(MIDDLE, 0), stage.picture(RIGHT, 1));
    let photo = stage.photo().unwrap();
    // Everything that is to be seen of the tile next to it.
    for x in 1..60 {
        let at = vec2(tile.max().x - 2.0 * f64::from(x), own.center().y);
        assert_eq!(photo.at(at), photo.at(tile.center()), "{at:?}");
    }
    // What is there of it is as large as it would be if nothing was cut off.
    let zoom = tile.w / stage.frame("a 0").w;
    let expected = float.max().x * zoom;
    println!("{} px wide, and {expected} px without borders", own.w);
    assert!((own.w - expected).abs() < 5.0);
}

/// It would be there twice: itself, and its picture that is still on its way.
#[test]
fn a_floating_window_is_not_in_front_of_the_overview_that_goes_away() {
    let stage = Stage::with(SLOW, 2);
    let both = ["app 0", "app 1"];
    until("they are tiles", || stage.is_settled(&both));
    until("nothing glides", || stage.curtains().is_empty());
    wait(0.3);
    stage.act("toggle-floating");
    let floating = || both.iter().find(|title| stage.look(title).is_on_top);
    until("one of them floats", || floating().is_some());
    let window = stage.window(floating().unwrap());
    until("nothing glides", || stage.curtains().is_empty());
    stage.open_overview();
    wait(0.8);
    let start = Instant::now();
    stage.act("overview");
    let mut looks = 0;
    while let Some(overview) = stage.overview() {
        let seconds = start.elapsed().as_secs_f64();
        // It may go away between the two looks.
        let is_right = is_behind(overview, window) || stage.overview().is_none();
        assert!(is_right, "it was in front after {seconds:.3} s");
        looks += 1;
        wait(0.002);
    }
    assert!(looks > 50, "{looks}");
    let gone = Instant::now();
    until("it is on top again", || floating().is_some());
    let took = gone.elapsed().as_secs_f64();
    assert!(took < 0.2, "{took:.3} s");
}

/// 255 is all of it.
fn opacity_of(window: Handle) -> Option<u8> {
    let (mut opacity, mut flags) = (0, 0);
    let (color, window) = (std::ptr::null_mut(), window.0 as HWND);
    // SAFETY: Windows checks the handle, and only writes to numbers that are ours.
    let is_there =
        unsafe { GetLayeredWindowAttributes(window, color, &raw mut opacity, &raw mut flags) != 0 };
    (is_there && flags & LWA_ALPHA != 0).then_some(opacity)
}

/// The same goes for a curtain: windows of glass would shine through it, and one would see them
/// twice.
#[test]
fn it_goes_away_all_at_once() {
    let stage = stage(QUICK);
    let mut seen = Vec::new();
    for _ in 0..3 {
        stage.open_overview();
        wait(0.3);
        stage.act("overview");
        while let Some(overview) = stage.overview() {
            seen.extend(opacity_of(overview));
            wait(0.002);
        }
    }
    let is_one_or_the_other = seen.iter().all(|opacity| [0, u8::MAX].contains(opacity));
    assert!(seen.len() > 30 && is_one_or_the_other, "{seen:?}");
}
