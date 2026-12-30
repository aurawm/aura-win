//! Monitors that come and go, a locked screen and a computer that has slept, with all that
//! Windows does to windows meanwhile.

use super::*;
use crate::manager::os::Monitor;

/// What Windows does with the windows of a monitor that is gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Habit {
    /// Windows 11 does this unless somebody has turned it off in the settings.
    Minimises,
    Moves,
}

pub const HABITS: [Habit; 2] = [Habit::Minimises, Habit::Moves];

/// Where Windows has found windows before it did something to them.
pub type Places = Vec<(Handle, Rect)>;

pub fn small(name: &str) -> Monitor {
    Monitor {
        handle: 2,
        name: name.into(),
        area: Rect::new(0.0, 0.0, 1024.0, 768.0),
        usable: Rect::new(0.0, 0.0, 1024.0, 728.0),
    }
}

impl Desktop {
    /// Replaces the monitors, and does to windows what Windows does then: everything has to
    /// be within one of them, and as small as that.
    pub fn change_monitors(&mut self, monitors: Vec<Monitor>, habit: Habit) -> Places {
        let old = std::mem::replace(&mut self.monitors, monitors);
        let places: Places = (self.windows.iter())
            .filter(|w| !w.look.is_minimised)
            .map(|w| (w.handle, w.look.outer))
            .collect();
        for (handle, outer) in &places {
            let distance = |m: &&Monitor| m.area.distance_sq(outer.center());
            let closest = |all: &[Monitor]| {
                let closest = (all.iter()).min_by(|a, b| distance(a).total_cmp(&distance(b)));
                closest.cloned()
            };
            let (Some(was_on), Some(new)) = (closest(&old), closest(&self.monitors)) else {
                continue;
            };
            let is_there = |m: &Monitor| m.name == was_on.name;
            if habit == Habit::Minimises && !self.monitors.iter().any(is_there) {
                self.change(*handle, |look| look.is_minimised = true);
            } else if new != was_on {
                self.pull_in(*handle, new.usable);
            }
        }
        places
    }

    fn pull_in(&mut self, handle: Handle, area: Rect) {
        let window = self.window(handle);
        let frame = window.look.frame;
        let size = vec2(frame.w.min(area.w), frame.h.min(area.h));
        window.set_frame(Rect::from_min_size(frame.min(), size).moved_inside(area));
    }

    /// Windows remembers where windows were with the same monitors.
    pub fn put_back(&mut self, places: &Places) {
        for (handle, outer) in places {
            if self.has(*handle) {
                let window = self.window(*handle);
                window.look.is_minimised = false;
                window.set_outer(*outer);
            }
        }
    }
}

/// What a user could tell apart: where each window is, and which has the focus.
#[derive(Debug, PartialEq)]
struct Picture {
    windows: Vec<(Handle, Option<usize>, Option<Rect>)>,
    focus: Option<Handle>,
    shown: Vec<(String, usize)>,
}

impl Room {
    fn picture(&self) -> Picture {
        let shell = &self.manager.shell;
        let handles: Vec<_> = self.desktop().windows.iter().map(|w| w.handle).collect();
        let mut windows: Vec<_> = (handles.into_iter())
            .map(|handle| {
                let id = self.manager.ids.get(&handle);
                let workspace = id.map(|id| shell.window(*id).unwrap().cell().workspace);
                let is_seen = self.is_on_screen(handle);
                (handle, workspace, is_seen.then(|| self.frame(handle)))
            })
            .collect();
        windows.sort_by_key(|(handle, ..)| *handle);
        let shown = shell.screens().iter();
        Picture {
            windows,
            focus: self.desktop().foreground,
            shown: shown.map(|s| (s.name.clone(), s.workspace)).collect(),
        }
    }

    /// Two screens: a tile on the first one with a hidden workspace behind it, and two tiles
    /// and a floating window on the second one, also with a hidden workspace.
    fn desk() -> (Self, [Handle; 6]) {
        let mut room = Self::with("", |desktop| {
            desktop.monitors.push(monitor("B", 1920.0));
        });
        let a = room.open("a");
        room.act("workspace 5");
        let hidden_a = room.open("hidden a");
        room.act("workspace 1");
        room.act("workspace 2");
        let b = room.open("b");
        let c = room.open("c");
        let floating = room.open("floating");
        room.act("toggle-floating");
        let there = Rect::new(2300.0, 200.0, 700.0, 500.0);
        let id = room.manager.ids[&floating];
        room.manager.shell.float_at(id, there);
        room.wait(1.0);
        assert_eq!(room.frame(floating), there);
        room.desktop().cursor = vec2(2000.0, 900.0);
        room.act("workspace 6");
        let hidden_b = room.open("hidden b");
        room.act("workspace 2");
        room.wait(2.0);
        (room, [a, hidden_a, b, c, floating, hidden_b])
    }

    pub(super) fn lock(&mut self) {
        self.is_locked = true;
    }

    pub fn unlock(&mut self) {
        self.is_locked = false;
        let now = self.desktop().now;
        self.manager.wake(now);
    }
}

/// Nobody would see where the keys go. That has to work as often as it happens.
#[test]
fn a_window_that_nobody_sees_any_more_loses_the_focus_every_time() {
    for habit in HABITS {
        let mut room = Room::with("", |desktop| {
            desktop.monitors.push(monitor("B", 1920.0));
        });
        room.desktop().cursor = vec2(2000.0, 900.0);
        room.act("workspace 2");
        let window = room.open("a");
        let both = room.desktop().monitors.clone();
        for count in 0..3 {
            // Nobody hears of anything while the screen is locked.
            room.lock();
            room.act("workspace 2");
            assert_eq!(room.desktop().foreground, Some(window));
            room.desktop().change_monitors(both[..1].to_vec(), habit);
            room.unlock();
            room.wait(5.0);
            assert!(!room.is_on_screen(window));
            let foreground = room.desktop().foreground;
            assert_eq!(foreground, Some(DESKTOP), "{habit:?}, {count}");
            room.desktop().change_monitors(both.clone(), habit);
            room.wait(5.0);
            assert!(room.is_on_screen(window));
        }
    }
}

#[test]
fn windows_of_a_monitor_that_is_gone_stay_on_their_workspaces() {
    for habit in HABITS {
        let (mut room, all) = Room::desk();
        let before = room.picture();
        let workspaces = |room: &Room| -> Vec<_> {
            let windows = room.picture().windows;
            windows
                .into_iter()
                .map(|(_, workspace, _)| workspace)
                .collect()
        };
        let monitors = room.desktop().monitors.clone();
        let places = room
            .desktop()
            .change_monitors(monitors[..1].to_vec(), habit);
        room.wait(5.0);
        assert_eq!(workspaces(&room), workspaces_of(&before), "{habit:?}");
        // One can go to them on the monitor that is left.
        assert!(room.is_on_screen(all[0]), "{habit:?}");
        room.act("workspace 2");
        room.wait(1.0);
        for window in &all[2..5] {
            assert!(room.is_on_screen(*window), "{habit:?}");
            assert!(!room.desktop().window(*window).look.is_minimised);
        }
        room.act("workspace 1");
        room.wait(1.0);

        room.desktop().change_monitors(monitors, habit);
        room.desktop().put_back(&places);
        room.wait(5.0);
        room.act("workspace 2");
        room.wait(1.0);
        assert_eq!(room.picture().windows, before.windows, "{habit:?}");
        assert_eq!(room.picture().shown, before.shown, "{habit:?}");
    }
}

fn workspaces_of(picture: &Picture) -> Vec<Option<usize>> {
    picture
        .windows
        .iter()
        .map(|(_, workspace, _)| *workspace)
        .collect()
}

/// With DisplayPort, a monitor that is only switched off is gone as well.
#[test]
fn nothing_is_different_after_a_monitor_was_off_for_a_moment() {
    for habit in HABITS {
        for seconds in [0.1, 0.9, 1.5, 10.0] {
            let (mut room, _) = Room::desk();
            let before = room.picture();
            let monitors = room.desktop().monitors.clone();
            let places = room
                .desktop()
                .change_monitors(monitors[..1].to_vec(), habit);
            room.wait(seconds);
            room.desktop().change_monitors(monitors, habit);
            // This may take a moment, and sometimes does not happen at all.
            if seconds < 5.0 {
                room.wait(0.7);
                room.desktop().put_back(&places);
            }
            room.wait(6.0);
            let after = room.picture();
            // After a while without that monitor one is at the other one, and stays there.
            let focus = if seconds < 1.0 {
                before.focus
            } else {
                after.focus
            };
            assert_eq!(
                after,
                Picture { focus, ..before },
                "{habit:?} for {seconds} s"
            );
        }
    }
}

#[test]
fn nothing_is_different_after_the_screen_was_locked() {
    for habit in HABITS {
        let (mut room, _) = Room::desk();
        let before = room.picture();
        room.lock();
        let monitors = room.desktop().monitors.clone();
        room.wait(30.0);
        // All of them are off, and Windows makes do with one that does not exist.
        room.desktop().change_monitors(vec![small("none")], habit);
        room.wait(600.0);
        room.desktop().change_monitors(monitors, habit);
        room.wait(5.0);
        room.unlock();
        room.wait(6.0);
        assert_eq!(room.picture(), before, "{habit:?}");
    }
}

#[test]
fn a_computer_with_one_monitor_goes_on_where_it_was() {
    for habit in HABITS {
        for is_locked in [true, false] {
            let mut room = Room::new();
            room.open("a");
            room.act("workspace 3");
            let maximised = room.open("maximised");
            room.act("workspace 4");
            room.open("b");
            room.open("c");
            room.wait(4.0);
            room.act("workspace 3");
            room.desktop().maximise(maximised);
            room.wait(2.0);
            room.act("workspace 4");
            room.wait(2.0);
            let before = room.picture();
            assert_eq!(before.shown[0].1, 3);
            let monitors = room.desktop().monitors.clone();
            room.is_locked = is_locked;
            room.desktop().change_monitors(vec![small("none")], habit);
            room.wait(20.0);
            room.desktop().change_monitors(monitors, habit);
            room.wait(2.0);
            if is_locked {
                room.unlock();
            }
            room.wait(8.0);
            assert_eq!(room.picture(), before, "{habit:?} {is_locked}");
            room.act("workspace 3");
            room.wait(1.0);
            let look = room.desktop().window(maximised).look.clone();
            assert!(look.is_maximised, "{habit:?} {is_locked}: {:?}", look.frame);
        }
    }
}

/// The only monitor may be slow to wake up, or be there with another size at first.
#[test]
fn nothing_is_different_after_a_smaller_screen() {
    for name in ["A", "none"] {
        for least in [0.0, 500.0, 700.0] {
            for habit in HABITS {
                let mut room = Room::new();
                let all = ["a", "b", "c", "d"].map(|name| room.open(name));
                for window in &all[1..3] {
                    room.desktop().window(*window).mood = Mood::Stubborn(vec2(least, 300.0));
                }
                room.act("toggle-split");
                room.act("resize left");
                room.wait(8.0);
                let before = room.picture();
                let monitors = room.desktop().monitors.clone();
                room.desktop().change_monitors(vec![small(name)], habit);
                room.wait(20.0);
                room.desktop().change_monitors(monitors, habit);
                room.wait(20.0);
                assert_eq!(room.picture(), before, "{name} {least} {habit:?}");
            }
        }
    }
}

#[test]
fn windows_may_move_windows_long_after_the_monitors_are_back() {
    for habit in HABITS {
        for after in [0.2, 1.2, 2.5] {
            let (mut room, _) = Room::desk();
            let before = room.picture();
            let monitors = room.desktop().monitors.clone();
            room.desktop()
                .change_monitors(monitors[..1].to_vec(), habit);
            room.wait(0.5);
            room.desktop().change_monitors(monitors, habit);
            // All of them where they were at some other time.
            let elsewhere: Places = (room.desktop().windows.iter().enumerate())
                .map(|(i, w)| {
                    (
                        w.handle,
                        Rect::new(10.0 + 90.0 * i as f64, 40.0, 900.0, 800.0),
                    )
                })
                .collect();
            for _ in 0..3 {
                room.wait(after / 3.0);
                room.desktop().put_back(&elsewhere);
            }
            room.wait(10.0);
            assert_eq!(room.picture(), before, "{habit:?} {after} s later");
            let needs = room.manager.ids.values();
            assert!(
                needs
                    .into_iter()
                    .all(|id| room.manager.shell.need(*id) == Vec2::ZERO)
            );
        }
    }
}

#[test]
fn whoever_minimises_a_window_still_gets_rid_of_it() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.wait(10.0);
    room.desktop().change(a, |look| look.is_minimised = true);
    room.wait(1.0);
    assert_eq!(room.frame(b), WHOLE);
    // Those are left alone as well when something happens to the monitors.
    room.lock();
    room.wait(5.0);
    room.unlock();
    let monitors = room.desktop().monitors.clone();
    room.desktop()
        .change_monitors(vec![small("A")], Habit::Moves);
    room.wait(3.0);
    room.desktop().change_monitors(monitors, Habit::Moves);
    room.wait(10.0);
    assert!(room.desktop().window(a).look.is_minimised);
    assert!(!room.manager.ids.contains_key(&a));
    assert_eq!(room.frame(b), WHOLE);
}

/// Then it comes back later, when somebody clicks it in the taskbar.
#[test]
fn a_window_that_stays_minimised_returns_to_its_workspace() {
    let (mut room, all) = Room::desk();
    let c = all[3];
    room.desktop().window(c).mood = Mood::Hung;
    let monitors = room.desktop().monitors.clone();
    let left = monitors[..1].to_vec();
    room.desktop().change_monitors(left, Habit::Minimises);
    room.wait(60.0);
    assert!(room.requests_in(5.0).is_empty());
    room.desktop().change_monitors(monitors, Habit::Minimises);
    room.wait(60.0);
    room.act("workspace 1");
    room.desktop().window(c).mood = Mood::Obedient;
    room.desktop().window(c).look.is_minimised = false;
    room.desktop().activate(c);
    room.wait(2.0);
    let id = room.manager.ids[&c];
    assert_eq!(room.manager.shell.window(id).unwrap().cell().workspace, 1);
    assert!(room.is_on_screen(c));
}

/// Nobody has seen what became of it, so it cannot be given up on.
#[test]
fn a_program_that_was_busy_when_the_screen_was_locked_gets_another_chance() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().window(b).mood = Mood::Busy;
    room.act("resize left");
    let id = room.manager.ids[&b];
    let expected = room.manager.shell.contents(id).unwrap();
    // By then it has been asked for the last time.
    room.wait(3.0);
    room.lock();
    room.wait(1.0);
    room.desktop().window(b).mood = Mood::Obedient;
    room.wait(1.0);
    let elsewhere = Rect::new(700.0, 300.0, 400.0, 300.0);
    room.desktop().window(b).set_frame(elsewhere);
    room.wait(20.0);
    room.unlock();
    room.wait(8.0);
    assert_eq!(room.frame(b), expected);
    assert!(!room.frame(a).overlaps(room.frame(b)));
}

/// How wide its edges are can only be seen once it is not maximised any more.
#[test]
fn a_window_that_is_restored_at_the_last_try_still_gets_its_exact_place() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().window(b).mood = Mood::Busy;
    room.act("resize left");
    room.wait(1.2);
    room.desktop().maximise(b);
    room.wait(0.8);
    room.desktop().window(b).mood = Mood::Obedient;
    room.wait(15.0);
    let (a, b) = (room.frame(a), room.frame(b));
    assert_eq!((a.y, a.h, b.y, b.h), (10.0, 1020.0, 10.0, 1020.0));
    assert_eq!(a.w + b.w, 1890.0, "{a:?} {b:?}");
}

/// To find out why it is too large, a window is asked to go somewhere else for a moment. If
/// everything starts over right then, that must not look like the place it always had.
#[test]
fn a_least_size_is_found_out_even_if_somebody_comes_back_meanwhile() {
    let mut room = Room::new();
    let (_, b) = (room.open("a"), room.open("b"));
    room.wait(1.0);
    let id = room.manager.ids[&b];
    let tile = room.frame(b);
    // Too little to tell it from a terminal without a test.
    let least = vec2(tile.w + 15.0, 300.0);
    room.desktop().window(b).mood = Mood::Stubborn(least);
    room.act("toggle-split");
    room.act("toggle-split");
    let is_tested = |room: &Room| {
        let x = room.manager.shell.contents(id).unwrap().x;
        room.frame(b).x == x + 4.0
    };
    for _ in 0..100 {
        if is_tested(&room) {
            break;
        }
        room.wait(FRAME);
    }
    assert!(is_tested(&room));
    room.lock();
    room.unlock();
    room.wait(10.0);
    assert_eq!(room.manager.shell.need(id), vec2(least.x, 0.0));
    assert_eq!(room.frame(b), room.manager.shell.contents(id).unwrap());
}

/// The time in which nobody can do anything does not count.
#[test]
fn a_minimised_window_still_comes_back_after_a_long_sleep() {
    let (mut room, all) = Room::desk();
    let before = room.picture();
    let monitors = room.desktop().monitors.clone();
    room.desktop().window(all[3]).mood = Mood::Hung;
    room.desktop()
        .change_monitors(monitors[..1].to_vec(), Habit::Minimises);
    room.wait(0.2);
    room.desktop().change_monitors(monitors, Habit::Minimises);
    room.wait(0.5);
    room.lock();
    room.wait(3600.0);
    room.desktop().window(all[3]).mood = Mood::Obedient;
    room.unlock();
    room.wait(6.0);
    assert_eq!(room.picture(), before);
}

/// Whoever is back wants to go on, and may do so with a window that cannot be seen.
#[test]
fn one_can_go_to_a_hidden_window_soon_after_coming_back() {
    let (mut room, all) = Room::desk();
    room.lock();
    room.wait(60.0);
    room.unlock();
    room.wait(1.2);
    room.desktop().activate(all[1]);
    room.wait(1.0);
    assert!(room.is_on_screen(all[1]));
    assert_eq!(room.desktop().foreground, Some(all[1]));
}
