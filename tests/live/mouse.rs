//! Dragging and resizing, in the very loop in which Windows does that.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use aura_win::geom::{Rect, Vec2, vec2};
use aura_win::manager::Os;
use aura_win::win32::Win32;
use windows_sys::Win32::UI::WindowsAndMessaging::{WMSZ_LEFT, WMSZ_RIGHT};

use crate::program;
use crate::stage::{self, Stage, is_behind, is_close, wait};

const TITLE_BAR: u32 = 0;
const BOTH: [&str; 2] = ["app 0", "app 1"];
/// How often to start over. If it is aura-win that takes windows out of the hand, it does so
/// every time.
const MOST_TRIES: usize = 6;

/// Windows follows the real cursor, whatever the desktop. So while somebody uses the computer, it
/// sometimes ends its loop although nobody has let go, or maximises the window as if somebody had
/// taken it to the top of the screen. That says nothing about aura-win, and the test starts over.
fn undisturbed(test: impl Fn(&Stage)) {
    for tries_left in (0..MOST_TRIES).rev() {
        // Without a title bar and edges there is nothing to take hold of as Windows does it.
        let stage = Stage::with("title-bars = true", 2);
        let result = catch_unwind(AssertUnwindSafe(|| test(&stage)));
        let Err(reason) = result else { return };
        if tries_left == 0 || !is_disturbed(&stage) {
            resume_unwind(reason);
        }
    }
}

fn is_disturbed(stage: &Stage) -> bool {
    let screen = stage.usable();
    // Both are tiles beside each other, so none of them gets that wide by itself.
    let is_maximised = |title: &str| stage.look(title).frame.w >= screen.w;
    let is_there = |title: &str| stage.find(title).is_some();
    let mut there = BOTH.iter().filter(|title| is_there(title));
    there.any(|title| stage.is_lost(title) || is_maximised(title))
}

/// Does not wait for something that cannot happen any more.
fn until(stage: &Stage, what: &str, is_so: impl Fn() -> bool) {
    stage::until(what, || {
        assert!(!is_disturbed(stage), "somebody uses the computer");
        is_so()
    });
}

/// Two tiles beside each other, from the left to the right.
fn two(stage: &Stage) -> [&'static str; 2] {
    let mut both = BOTH;
    until(stage, "they are tiles", || stage.is_settled(&both));
    both.sort_by(|a, b| stage.frame(a).x.total_cmp(&stage.frame(b).x));
    assert!(stage.frame(both[0]).max().x < stage.frame(both[1]).x);
    both
}

fn take(stage: &Stage, title: &str, edge: u32) {
    stage.tell(title, program::TAKE, edge as usize);
    until(stage, "it is in the hand", || stage.look(title).is_in_hand);
}

/// Moves the window like a hand, a bit at a time.
fn move_by(stage: &Stage, title: &str, min: Vec2, max: Vec2) {
    let start = stage.look(title).outer;
    for step in 1..=20 {
        let part = f64::from(step) / 20.0;
        let (min, max) = (start.min() + min * part, start.max() + max * part);
        stage.pull(title, Rect::from_min_size(min, max - min));
        wait(0.01);
    }
}

fn let_go(stage: &Stage, title: &str, how: u32) {
    stage.tell(title, how, 0);
    until(stage, "nobody holds it", || !stage.look(title).is_in_hand);
}

#[test]
fn the_other_tile_makes_room_for_one_that_is_carried() {
    undisturbed(|stage| {
        let [left, right] = two(stage);
        let before = stage.frame(right);
        // Whoever takes a window clicks it, which brings it to the front.
        Win32::new().put_below(stage.window(right), stage.window(left));
        until(stage, "it is in front", || {
            is_behind(stage.window(left), stage.window(right))
        });
        take(stage, left, TITLE_BAR);
        let way = vec2(before.x - stage.frame(left).x + 40.0, 120.0);
        let carried = stage.frame(left).translated(way);
        move_by(stage, left, way, way);
        // One sees the window itself in front of everything that glides.
        until(stage, "something glides", || !stage.curtains().is_empty());
        let curtain = stage.curtains()[0];
        assert!(is_behind(stage.window(left), curtain));
        assert!(is_behind(curtain, stage.window(right)));
        until(stage, "there is room", || {
            !is_close(stage.frame(right), before)
        });
        wait(0.5);
        // Nobody pulls it out of the hand meanwhile.
        assert_eq!(stage.frame(left), carried);
        let made_room = stage.frame(right);
        let_go(stage, left, program::RELEASE);
        until(stage, "it has landed", || {
            !is_close(stage.frame(left), carried) && stage.is_settled(&[left, right])
        });
        wait(0.3);
        assert!(is_close(stage.frame(right), made_room));
        assert!(!stage.frame(left).overlaps(made_room));
    });
}

#[test]
fn the_escape_key_puts_everything_back() {
    undisturbed(|stage| {
        let both = two(stage);
        let before = both.map(|title| stage.frame(title));
        let across = vec2(before[1].x - before[0].x + 40.0, 120.0);
        for (edge, min, max) in [
            (TITLE_BAR, across, across),
            (WMSZ_RIGHT, Vec2::ZERO, vec2(200.0, 0.0)),
        ] {
            take(stage, both[0], edge);
            move_by(stage, both[0], min, max);
            until(stage, "the other one has moved", || {
                !is_close(stage.frame(both[1]), before[1])
            });
            let_go(stage, both[0], program::CANCEL);
            let is_as_before = || {
                let now = both.map(|title| stage.frame(title));
                is_close(now[0], before[0]) && is_close(now[1], before[1])
            };
            until(stage, "all is as before", is_as_before);
            wait(0.3);
            assert!(stage.is_settled(&both) && is_as_before());
        }
    });
}

#[test]
fn the_tile_next_to_an_edge_follows_it() {
    undisturbed(|stage| {
        let [left, right] = two(stage);
        let gap = || stage.frame(right).x - stage.frame(left).max().x;
        let expected = gap();
        for (title, edge) in [(left, WMSZ_RIGHT), (right, WMSZ_LEFT)] {
            take(stage, title, edge);
            for by in [200.0, -300.0] {
                let by = vec2(by, 0.0);
                let (min, max) = match edge {
                    WMSZ_LEFT => (by, Vec2::ZERO),
                    _ => (Vec2::ZERO, by),
                };
                move_by(stage, title, min, max);
                until(stage, "the other one is there", || {
                    (gap() - expected).abs() <= 2.0
                });
            }
            let before = [left, right].map(|title| stage.frame(title));
            let_go(stage, title, program::RELEASE);
            wait(0.3);
            assert!(stage.is_settled(&[left, right]));
            let now = [left, right].map(|title| stage.frame(title));
            assert!(is_close(now[0], before[0]) && is_close(now[1], before[1]));
        }
    });
}

#[test]
fn an_edge_goes_back_to_where_there_is_no_more_room() {
    undisturbed(|stage| {
        let [left, right] = two(stage);
        let area = [stage.frame(left).w, stage.frame(right).w];
        let least = (area[1] - 100.0).round();
        stage.tell(right, program::LEAST, least as usize);
        take(stage, left, WMSZ_RIGHT);
        move_by(stage, left, Vec2::ZERO, vec2(400.0, 0.0));
        wait(0.5);
        let_go(stage, left, program::RELEASE);
        until(stage, "they do not overlap", || {
            let [l, r] = [left, right].map(|title| stage.frame(title));
            !l.overlaps(r) && stage.is_settled(&[left, right])
        });
        let [l, r] = [left, right].map(|title| stage.frame(title).w);
        println!("{area:?} became {l} and {r}, and the right one needs {least}");
        assert!(l > area[0] && r < area[1] && r >= least - 16.0);
    });
}
