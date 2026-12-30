//! Thousands of random things happen, with programs that hang and events that get lost.
//! Whatever it was, once it is calm everything has to be in its place, and nobody may go on
//! asking for anything.

use super::away::{HABITS, small};
use super::fake::FakeWindow;
use super::*;
use crate::layout::Side;
use crate::manager::{Purpose, Touch};

/// How many lives to go through. Each has some 500 things happen.
const SEEDS: std::ops::Range<u64> = 1..13;

/// Whoever looks for something rare can ask for others, for example with AURA_WIN_SEEDS=100..5000.
pub fn seeds(usual: std::ops::Range<u64>) -> std::ops::Range<u64> {
    let Ok(wanted) = std::env::var("AURA_WIN_SEEDS") else {
        return usual;
    };
    let ends = wanted.split_once("..").expect("it has two ends");
    let [first, end] = [ends.0, ends.1].map(|end| end.parse().expect("it is a number"));
    first..end
}

/// Some windows take the user along when they open.
const RULE: &str = "[[rule]]\napp-id = \"guide\"\nworkspace = 3\nfollow = true";

/// Random enough, and the same every time.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % sides
    }

    pub fn pick<T: Copy>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.roll(from.len())])
    }
}

const ACTIONS: &[&str] = &[
    "focus left",
    "focus right",
    "focus up",
    "focus down",
    "move left",
    "move right",
    "move up",
    "move down",
    "join left",
    "join right",
    "resize left",
    "resize down",
    "look left",
    "look right",
    "look down",
    "workspace 1",
    "workspace 2",
    "workspace 3",
    "workspace next",
    "workspace last",
    "send-to 1",
    "send-to 2",
    "send-to 3",
    "take-to 1",
    "take-to 3",
    "send-to scratchpad",
    "scratchpad",
    "toggle-floating",
    "toggle-split",
    "toggle-fullscreen",
    "toggle-fullscreen real",
    "next-tab",
    "focus floating",
    "minimise",
    "restore",
    "overview",
];

impl Room {
    fn something_happens(&mut self, dice: &mut Dice) {
        let all: Vec<_> = self.desktop().windows.iter().map(|w| w.handle).collect();
        let place = Rect::new(
            dice.roll(3000) as f64,
            dice.roll(900) as f64,
            200.0 + dice.roll(900) as f64,
            150.0 + dice.roll(700) as f64,
        );
        let least = vec2(dice.roll(1300) as f64, dice.roll(700) as f64);
        let mut desktop = self.os.0.borrow_mut();
        desktop.cursor = place.center();
        let Some(handle) = dice.pick(&all).filter(|_| dice.roll(5) > 0) else {
            if all.len() < 14 {
                let name = if dice.roll(4) == 0 { "guide" } else { "app" };
                let handle = desktop.open(name);
                desktop.window(handle).look.can_resize = dice.roll(4) > 0;
                desktop.window(handle).look.is_on_top = dice.roll(4) == 0;
                desktop.window(handle).look.owner = dice.pick(&all).filter(|_| dice.roll(4) == 0);
                desktop.window(handle).set_frame(place);
            }
            return;
        };
        let look = desktop.window(handle).look.clone();
        let is_usable = look.is_shown && !look.is_minimised && !look.is_cloaked;
        match dice.roll(23) {
            0 | 1 => desktop.close(handle),
            2 => desktop.change(handle, |look| look.is_shown = !look.is_shown),
            3 => desktop.change(handle, |look| look.is_minimised = !look.is_minimised),
            4 => desktop.change(handle, |look| look.is_cloaked = !look.is_cloaked),
            5 | 6 if is_usable => desktop.activate(handle),
            7 if is_usable && !look.is_maximised && !desktop.monitors.is_empty() => {
                desktop.maximise(handle);
            }
            7 => desktop.window(handle).look.is_maximised = false,
            8 => desktop.window(handle).mood = Mood::Hung,
            9 => desktop.window(handle).mood = Mood::Obedient,
            13 => desktop.window(handle).mood = Mood::Busy,
            14 => desktop.window(handle).mood = Mood::Stubborn(least),
            10 if is_usable => {
                let is_in_hand = !look.is_in_hand;
                desktop.window(handle).look.is_in_hand = is_in_hand;
                desktop.window(handle).set_frame(place);
            }
            11 if is_usable => desktop.window(handle).set_frame(place),
            20 => desktop.window(handle).look.is_on_top = !look.is_on_top,
            // Its program makes a new frame for it.
            21 if !look.is_maximised => desktop.window(handle).set_title_bar(true),
            22 => {
                drop(desktop);
                let has_title_bars = dice.roll(3) == 0;
                let config = format!("title-bars = {has_title_bars}\n{RULE}");
                self.manager.reconfigure(Config::parse(&config).unwrap());
            }
            // Somebody drags it on, or pulls one of its edges.
            15 if look.is_in_hand => desktop
                .window(handle)
                .set_frame(Rect::from_min_size(place.min(), look.frame.size())),
            16 if look.is_in_hand => desktop
                .window(handle)
                .set_frame(Rect::from_min_size(look.frame.min(), place.size())),
            17 => {
                let all = [monitor("A", 0.0), monitor("B", 1920.0), small("none")];
                let left = match dice.roll(3) {
                    0 => all[..2].to_vec(),
                    1 => all[..1].to_vec(),
                    _ => all[2..].to_vec(),
                };
                let habit = dice.pick(&HABITS).unwrap();
                let places = desktop.change_monitors(left, habit);
                if dice.roll(2) == 0 {
                    desktop.put_back(&places);
                }
            }
            18 => {
                drop(desktop);
                self.is_locked = true;
            }
            19 => {
                drop(desktop);
                self.unlock();
            }
            12 => match desktop.monitors.len() {
                0 | 1 => desktop.monitors = vec![monitor("A", 0.0), monitor("B", 1920.0)],
                _ => desktop.monitors.truncate(dice.roll(2)),
            },
            _ => {}
        }
    }

    /// Somebody takes hold of a window with a key and a button, moves the mouse or lets go. The
    /// button may come up without anybody hearing of it.
    fn use_mouse(&mut self, dice: &mut Dice) {
        let all: Vec<_> = self.desktop().windows.iter().map(|w| w.handle).collect();
        let now = self.desktop().now;
        let at = self.desktop().cursor;
        match dice.roll(8) {
            0 | 1 if !self.is_locked => {
                let purpose = [Purpose::Carry, Purpose::Resize][dice.roll(2)];
                if let Some(window) = dice.pick(&all) {
                    self.manager.grasp(window, at, purpose, now);
                }
            }
            2 | 3 if !self.is_locked => self.manager.pull(now),
            4 => self.manager.release(now),
            _ => {}
        }
    }

    /// Somebody does something with the overview, whether it is open or not.
    fn use_overview(&mut self, dice: &mut Dice) {
        let now = self.desktop().now;
        let at = vec2(dice.roll(3900) as f64 - 30.0, dice.roll(1100) as f64);
        let side = [Side::Left, Side::Right, Side::Top, Side::Bottom][dice.roll(4)];
        let touch = match dice.roll(12) {
            0..5 => Touch::Move(at),
            5..7 => Touch::Press(at),
            7..9 => Touch::Release(at),
            9 => Touch::Look(side),
            10 => Touch::Enter,
            _ => Touch::Leave,
        };
        if !self.is_locked {
            self.manager.touch(touch, now);
        }
    }

    /// Everybody lets go, and all programs go on.
    fn calm_down(&mut self) {
        self.unlock();
        let now = self.desktop().now;
        self.manager.release(now);
        // It goes with this, and nothing else may be necessary.
        self.manager.touch(Touch::Leave, now);
        {
            let mut desktop = self.desktop();
            if desktop.monitors.is_empty() {
                desktop.monitors = vec![monitor("A", 0.0)];
            }
            for window in &mut desktop.windows {
                window.look.is_in_hand = false;
                if !matches!(window.mood, Mood::Stubborn(_)) {
                    window.mood = Mood::Obedient;
                }
            }
        }
        self.wait(20.0);
    }

    fn check(&mut self) {
        let requests = self.requests_in(5.0);
        assert!(requests.is_empty(), "it goes on: {requests:?}");
        let windows = self.desktop().windows.clone();
        for window in &windows {
            let look = &window.look;
            let is_usable = look.is_shown && !look.is_minimised && !look.is_cloaked;
            let id = self.manager.ids.get(&window.handle);
            assert_eq!(id.is_some(), is_usable, "{window:?}");
            let Some(id) = id else { continue };
            let shell = &self.manager.shell;
            // One that has filled the screen gets it back once somebody sees it as large as others.
            let is_covering = self.manager.apps[id].large == hand::Large::Covering;
            if !look.is_maximised && !is_covering {
                let keeps_it = self.manager.config.title_bars || !look.can_resize;
                let has_it = look.title_bar == TitleBar::Shown;
                assert_eq!(has_it, keeps_it, "{window:?}");
            }
            let is_tile = !shell.window(*id).unwrap().is_floating() && !shell.is_fullscreen(*id);
            assert!(!(is_tile && look.is_on_top), "{window:?}");
            let floats = shell.window(*id).unwrap().is_floating() && !shell.is_fullscreen(*id);
            let is_hidden = !shell.window(*id).unwrap().is_visible()
                || shell.is_behind_fullscreen(*id)
                || shell.is_overview();
            assert!(!floats || is_hidden || look.is_on_top, "{window:?}");
            let is_large = shell.is_behind_fullscreen(*id);
            assert!(!(floats && is_large && look.is_on_top), "{window:?}");
            if !shell.window(*id).unwrap().is_visible() {
                assert!(!self.is_on_screen(window.handle), "{window:?}");
            } else if !look.is_maximised {
                let slots = self.slots_for(*id, window);
                let is_there = slots.iter().any(|slot| os::is_same(look.frame, *slot));
                assert!(is_there, "{window:?} for {slots:?}");
            }
        }
        let apps = &self.manager.apps;
        assert_eq!(apps.len(), self.manager.ids.len());
        assert!(apps.values().all(|app| self.desktop().has(app.handle)));
        assert!(!shell_is_open(self));
        self.check_focus();
        self.check_tab_bars();
        self.check_screen_bars();
    }

    /// Every screen has one, and only what fills the screen covers it.
    fn check_screen_bars(&self) {
        let shell = &self.manager.shell;
        let bars = self.desktop().bars.of_screens.clone();
        assert_eq!(bars.len(), self.desktop().monitors.len());
        assert_eq!(bars.iter().filter(|bar| bar.is_active).count(), 1);
        for (bar, screen) in bars.iter().zip(shell.screens()) {
            assert!(!bar.place.overlaps(screen.usable), "{bar:?}");
            assert!(screen.area.contains(bar.place.center()));
            let mut shown = bar.workspaces.iter().filter(|mark| mark.is_shown);
            assert_eq!(
                shown.next().map(|mark| mark.number),
                Some(screen.workspace + 1)
            );
            assert_eq!(shown.next(), None);
        }
        let numbers = bars.iter().flat_map(|bar| &bar.workspaces);
        let mut numbers: Vec<_> = numbers.map(|mark| mark.number).collect();
        let count = numbers.len();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers.len(), count, "{bars:?}");
    }

    /// Every window that shares its slot and can be seen has a bar, and that covers no tile.
    fn check_tab_bars(&self) {
        let shell = &self.manager.shell;
        let is_there = |id: &WindowId| {
            let window = shell.window(*id).unwrap();
            window.tabs().len() > 1 && !shell.covers_screen(*id) && !window.is_covered()
        };
        let with_tabs: Vec<_> = self.manager.apps.keys().copied().filter(is_there).collect();
        let bars = self.desktop().bars.of_windows.clone();
        assert_eq!(bars.len(), with_tabs.len());
        for (bar, id) in bars.iter().zip(with_tabs) {
            assert_eq!(bar.window, self.manager.apps[&id].handle);
            assert_eq!(bar.tabs.len(), shell.window(id).unwrap().tabs().len());
            let mut shown = bar.tabs.iter().filter(|tab| tab.look != TabLook::Hidden);
            assert_eq!(shown.next().map(|tab| tab.window), Some(bar.window));
            assert_eq!(shown.next(), None);
            let mut screens = shell.screens().iter();
            let is_there = screens.any(|screen| screen.area.overlaps(bar.place));
            assert_eq!(is_there, self.manager.is_seen(id), "{bar:?}");
            let tiles = (self.manager.apps.keys()).filter(|other| {
                let is_tile = !shell.is_raised(**other) && !shell.is_raised(id);
                is_tile && self.manager.is_seen(**other)
            });
            for tile in tiles {
                let contents = shell.contents(*tile).unwrap().round();
                assert!(!bar.place.overlaps(contents), "{bar:?} and {contents:?}");
            }
        }
    }

    /// Where a window may be. No room is made for one that fills the screen, or is behind one
    /// that does, or next to one that is a tile because somebody wants that. So there it may be
    /// too large.
    fn slots_for(&self, id: WindowId, window: &FakeWindow) -> Vec<Rect> {
        let shell = &self.manager.shell;
        let slot = shell.contents(id).unwrap();
        let cell = shell.window(id).unwrap().cell();
        let is_tight = (self.manager.apps.keys())
            .filter(|id| shell.window(**id).unwrap().cell() == cell)
            .any(|id| shell.is_fullscreen(*id) || shell.is_tile_anyway(*id));
        match window.mood {
            Mood::Stubborn(least) if is_tight => {
                let too_large = Rect::from_min_size(slot.min(), slot.size().max(least));
                vec![slot, too_large]
            }
            _ => vec![slot],
        }
    }

    fn check_focus(&self) {
        let foreground = self.desktop().foreground;
        if let Some(id) = foreground.and_then(|handle| self.manager.ids.get(&handle)) {
            assert_eq!(self.manager.shell.focused(), Some(*id));
            assert!(self.manager.is_seen(*id));
        }
        let marked: Vec<_> = (self.desktop().windows.iter())
            .filter(|window| window.has_border)
            .map(|window| window.handle)
            .collect();
        assert_eq!(marked, self.manager.marked.into_iter().collect::<Vec<_>>());
    }
}

fn shell_is_open(room: &Room) -> bool {
    let is_open = room.manager.shell.is_overview();
    assert_eq!(room.desktop().overview.is_open, is_open);
    is_open
}

fn live_through(seed: u64, has_events: bool) {
    let mut dice = Dice(seed);
    let mut room = Room::with_config(Config::parse(RULE).unwrap(), |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    room.has_events = has_events;
    for _ in 0..12 {
        for _ in 0..40 {
            if dice.roll(2) == 0 {
                room.something_happens(&mut dice);
            } else if !room.manager.shell.screens().is_empty() {
                let action = dice.pick(ACTIONS).unwrap().parse().unwrap();
                let now = room.desktop().now;
                let result = room.manager.perform(&action, now);
                // There may be nothing to minimise, or nothing that has been. And the overview does
                // not open while a window is in the hand.
                let may_refuse = matches!(
                    action,
                    Action::Minimise | Action::Restore | Action::Overview
                );
                assert!(may_refuse || result.is_ok(), "{action:?}: {result:?}");
            }
            if dice.roll(3) == 0 && !room.is_locked {
                let now = room.desktop().now;
                room.manager.point(now);
            }
            room.use_mouse(&mut dice);
            (0..dice.roll(4)).for_each(|_| room.use_overview(&mut dice));
            room.wait(dice.roll(20) as f64 * 0.01);
        }
        room.calm_down();
        room.check();
    }
}

#[test]
fn everything_is_in_place_whatever_has_happened() {
    for seed in seeds(SEEDS) {
        live_through(seed * 0x9E37_79B9, true);
    }
}

#[test]
fn everything_is_in_place_even_if_events_get_lost() {
    for seed in seeds(SEEDS) {
        live_through(seed * 0x51_7CC1, false);
    }
}
