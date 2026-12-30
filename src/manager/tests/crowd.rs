//! Random things happen to windows that mostly cannot get small, on a single screen. Whatever
//! it was, no tile may cover another one afterwards.

use super::mouse::HOLD;
use super::random::{Dice, seeds};
use super::*;

/// How many lives to go through. Each has some 300 things happen.
const SEEDS: std::ops::Range<u64> = 1..11;
const MOST_WINDOWS: usize = 7;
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
    "resize left",
    "resize right",
    "resize up",
    "toggle-split",
    "toggle-floating",
    "toggle-fullscreen",
    "next-tab",
    "send-to 2",
    "workspace 1",
    "workspace 1",
    "workspace 2",
];

fn mood(dice: &mut Dice) -> Mood {
    let least = vec2(dice.roll(1300) as f64, dice.roll(700) as f64);
    match dice.roll(6) {
        0 => Mood::Obedient,
        1 => Mood::Terminal(10.0 + dice.roll(20) as f64),
        _ => Mood::Stubborn(least),
    }
}

impl Room {
    fn something_happens_in_a_crowd(&mut self, dice: &mut Dice) {
        let all: Vec<_> = self.desktop().windows.iter().map(|w| w.handle).collect();
        let mut desktop = self.desktop();
        desktop.cursor = vec2(dice.roll(1920) as f64, dice.roll(1040) as f64);
        match dice.roll(10) {
            0..3 if all.len() < MOST_WINDOWS => {
                let handle = desktop.open("app");
                desktop.window(handle).mood = mood(dice);
            }
            3 => dice.pick(&all).into_iter().for_each(|w| desktop.close(w)),
            // A program shows something else, that needs more room or less. A terminal stays one.
            4 => {
                let is_terminal = |mood| matches!(mood, Mood::Terminal(_));
                let new = mood(dice);
                if let Some(window) = dice.pick(&all).map(|w| desktop.window(w))
                    && !is_terminal(window.mood)
                    && !is_terminal(new)
                {
                    window.mood = new;
                }
            }
            8 | 9 => {
                drop(desktop);
                self.somebody_drags(dice);
            }
            _ => {
                drop(desktop);
                self.act(dice.pick(ACTIONS).unwrap());
            }
        }
    }

    fn somebody_drags(&mut self, dice: &mut Dice) {
        let shown: Vec<_> = (self.manager.apps.iter())
            .filter(|(id, _)| self.manager.is_seen(**id))
            .map(|(_, app)| app.handle)
            .filter(|window| self.desktop().has(*window))
            .collect();
        let Some(window) = dice.pick(&shown) else {
            return;
        };
        let to = vec2(dice.roll(1920) as f64, dice.roll(1040) as f64);
        self.take(window, HOLD);
        match dice.roll(2) {
            0 => self.carry(window, to),
            _ => self.pull_corner(window, (to - vec2(960.0, 520.0)) * 0.4),
        }
        self.wait(dice.roll(30) as f64 * 0.01);
        self.release(window);
    }

    /// Says how many windows are out of room.
    fn check_crowd(&mut self) -> usize {
        let requests = self.requests_in(5.0);
        assert!(requests.is_empty(), "it goes on: {requests:?}");
        let (shell, desktop) = (&self.manager.shell, self.desktop());
        let is_forced = self.manager.apps.keys().any(|id| shell.is_tile_anyway(*id));
        let is_seen = |id: &WindowId| shell.window(*id).unwrap().is_visible();
        let mut seen = self.manager.apps.keys().filter(|id| is_seen(id));
        // Nobody sees the tiles behind it, so they only get their room once it is gone.
        let is_covered = seen.any(|id| shell.is_fullscreen(*id));
        let mut tiles = Vec::new();
        for (id, app) in &self.manager.apps {
            let is_floating = shell.window(*id).unwrap().is_floating();
            if !is_seen(id) || is_floating || is_covered || is_forced {
                continue;
            }
            let fake = desktop.windows.iter().find(|w| w.handle == app.handle);
            let (fake, slot) = (fake.unwrap(), shell.contents(*id).unwrap());
            let frame = fake.look.frame;
            match fake.mood {
                Mood::Terminal(_) => {
                    let off = frame.size() - slot.size();
                    assert!(off.x.abs().max(off.y.abs()) < 32.0, "{fake:?} for {slot:?}");
                }
                _ => assert!(os::is_same(frame, slot), "{fake:?} for {slot:?}"),
            }
            tiles.push(slot);
        }
        for (index, a) in tiles.iter().enumerate() {
            let covers = tiles[index + 1..].iter().find(|b| a.overlaps(**b));
            assert_eq!(covers, None, "{a:?} covers it");
        }
        let apps = self.manager.apps.keys();
        apps.filter(|id| shell.is_out_of_room(**id)).count()
    }
}

#[test]
fn no_tile_covers_another_one() {
    let mut out_of_room = 0;
    for seed in seeds(SEEDS) {
        let mut dice = Dice(seed * 0x2545_F491);
        let mut room = Room::new();
        for _ in 0..15 {
            for _ in 0..20 {
                room.something_happens_in_a_crowd(&mut dice);
                room.wait(dice.roll(20) as f64 * 0.01);
            }
            room.wait(12.0);
            out_of_room += room.check_crowd();
        }
    }
    assert!(out_of_room > 25, "that was no crowd: {out_of_room}");
}
