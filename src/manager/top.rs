//! What is on top of what.
//!
//! Windows that float are always on top, so Windows itself takes care that no tile ever hides them.
//! Tiles are not, even if their program wants that: they would hide those that float. Only where
//! that is not enough, among several that float or fill the screen, windows are put in order.

use super::errand::{Errand, Goal};
use super::os::covers;
use super::{Handle, Manager, Os};
use crate::geom::Rect;
use crate::shell::WindowId;

/// How long to wait before looking again whether the picture of a window has arrived, in seconds.
const ON_ITS_WAY: f64 = 0.05;

/// Having a window always be on top, or be like any other.
#[derive(Debug)]
pub(super) struct Level {
    is_on_top: bool,
    pub errand: Errand,
}

impl<O: Os> Manager<O> {
    // --- always on top -----------------------------------------------------

    /// Whether a window should always be on top. Nothing if that does not matter.
    fn level(&self, id: WindowId) -> Option<bool> {
        let window = self.shell.window(id)?;
        if self.shell.is_fullscreen(id) {
            // Nobody would see any other program. So whatever aura-win has done is undone, but a
            // game may still put itself on top.
            let is_raised = self.raised.contains(&self.apps.get(&id)?.handle);
            return is_raised.then_some(false);
        }
        let is_open = self.shell.is_overview() || self.viewing.is_shown();
        let is_shown = is_open || self.os.is_overview_there();
        if !window.is_floating() || is_shown || self.shell.is_behind_fullscreen(id) {
            return Some(false);
        }
        let is_free = self.is_seen(id) && !self.is_behind_game(id);
        is_free.then_some(true)
    }

    /// Has a window be on top if it should. One that is on its way is left alone until it is there.
    pub(super) fn apply_level(&mut self, id: WindowId) {
        let wanted = self.level(id);
        let now = self.now;
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        let is_free = !self.os.is_on_its_way(app.handle);
        let Some(is_on_top) = wanted.filter(|_| is_free) else {
            app.level = None;
            return;
        };
        let (is_right, at) = (app.look.is_on_top == is_on_top, app.look.frame);
        let is_hung = !is_right && self.os.is_hung(app.handle);
        // Even if it is not on top right now: the request for that may still be on its way.
        let is_to_undo = !is_on_top && self.raised.contains(&app.handle);
        let mut last = app.level.take().filter(|it| it.is_on_top == is_on_top);
        if last.is_none() && (!is_right || is_to_undo) {
            let errand = Errand::new(Goal::Parked);
            last = Some(Level { is_on_top, errand });
        }
        let Some(mut level) = last else { return };
        if level.errand.pursue(is_right, at, now, is_hung) {
            self.os.set_on_top(app.handle, is_on_top);
            if is_on_top {
                self.raised.insert(app.handle);
            }
        }
        if is_to_undo && level.errand.is_done() {
            self.raised.remove(&app.handle);
        }
        app.level = Some(level);
    }

    /// When a window may have arrived that has to be on top then. If nobody has asked for that yet,
    /// it was still on its way at the last look. It may be there by now, and nobody would say so.
    pub(super) fn level_due(&self) -> Option<f64> {
        let mut apps = self.apps.iter().filter(|(_, app)| app.is_at_hand());
        let waits = apps.any(|(id, app)| {
            let wanted = self.level(*id).filter(|it| *it != app.look.is_on_top);
            let asked = app.level.as_ref().map(|level| level.is_on_top);
            wanted.is_some() && wanted != asked
        });
        // The same goes for the overview, which has to be gone first.
        let is_leaving = !self.shell.is_overview() && self.os.is_overview_there();
        (waits || is_leaving).then_some(self.looked_at + ON_ITS_WAY)
    }

    // --- games -------------------------------------------------------------

    /// Finds out whether somebody uses a window that fills a screen although aura-win leaves it
    /// alone, such as a game or a remote desktop. Windows that float would be in the way there.
    pub(super) fn look_for_game(&mut self) {
        let last = self.game;
        let still = last.filter(|(window, area)| self.filled_by(*window) == Some(*area));
        let is_in = |window, area: Rect| {
            let look = self.os.look(window);
            look.is_some_and(|look| area.contains(look.frame.center()))
        };
        self.game = match self.os.foreground() {
            Some(window) => match self.filled_by(window) {
                Some(area) => Some((window, area)),
                None if self.os.is_desktop(window) => still,
                // It is in front of the game if it is on the same screen.
                None => still.filter(|(_, area)| !is_in(window, *area)),
            },
            None => still,
        };
        if self.game != last {
            self.stacking.1 = Errand::new(Goal::Parked);
        }
    }

    /// The screen that a window fills which is none of ours.
    fn filled_by(&self, window: Handle) -> Option<Rect> {
        let is_known = self.ids.contains_key(&window)
            || self.os.is_desktop(window)
            || self.os.is_bar(window)
            || self.os.is_overview(window);
        let look = self.os.look(window).filter(|_| !is_known)?;
        let is_there = look.is_shown && !look.is_cloaked && !look.is_minimised;
        let mut areas = self.shell.screens().iter().map(|screen| screen.area);
        areas.find(|area| is_there && covers(look.frame, *area))
    }

    fn is_behind_game(&self, id: WindowId) -> bool {
        let screen = self.shell.screen_of(id);
        let screen = screen.and_then(|index| self.shell.screens().get(index));
        let area = self.game.map(|(_, area)| area);
        area.is_some() && area == screen.map(|screen| screen.area)
    }

    // --- in order ----------------------------------------------------------

    /// Has floating and fullscreen windows stay in front of tiles, even if Windows has just
    /// put a tile on top because somebody has clicked it. `windows` is the order they are
    /// in, front to back.
    pub(super) fn restack(&mut self, windows: &[Handle]) {
        let order = self.shell.stacking();
        if order != self.stacking.0 {
            self.stacking = (order, Errand::new(Goal::Parked));
        }
        let mut wrong = self.wrongly_on_top(windows);
        wrong.extend(self.in_front_of_game(windows));
        let (nowhere, errand) = (Rect::default(), &mut self.stacking.1);
        if errand.pursue(wrong.is_empty(), nowhere, self.now, false) {
            for (handle, above) in wrong {
                self.os.put_below(handle, above);
            }
        }
    }

    /// Windows that hide another one that should be in front of them, with that.
    fn wrongly_on_top(&self, windows: &[Handle]) -> Vec<(Handle, Handle)> {
        let place = |id: WindowId| {
            let handle = self.apps.get(&id).filter(|app| app.hand.is_none())?.handle;
            let place = windows.iter().position(|other| *other == handle)?;
            Some((id, handle, place))
        };
        let order = self.stacking.0.iter().copied();
        let order: Vec<_> = (order.filter(|id| self.is_seen(*id)))
            .filter_map(place)
            .collect();
        // The tabs are always next to their window.
        let parts = |id: WindowId| [self.shell.contents(id), self.shell.tab_bar(id)];
        let overlap = |a: WindowId, b: WindowId| {
            let mut a = parts(a).into_iter().flatten();
            a.any(|a| parts(b).into_iter().flatten().any(|b| a.overlaps(b)))
        };
        // Behind a usual one, a window would not be on top any more. If that one is only about to
        // be, it comes in front of the others by itself.
        let can_be_below = |id: WindowId, other: WindowId| {
            self.apps[&other].look.is_on_top || self.level(id) != Some(true)
        };
        let below = |(index, (id, handle, place)): (usize, &(WindowId, Handle, usize))| {
            let above = order[..index].iter().filter(|(other, _, its_place)| {
                let is_wrong = its_place > place && self.shell.is_raised(*other);
                is_wrong && can_be_below(*id, *other) && overlap(*other, *id)
            });
            let lowest = above.max_by_key(|(_, _, place)| *place)?;
            Some((*handle, lowest.1))
        };
        order.iter().enumerate().filter_map(below).collect()
    }

    /// The same for a game. One that is always on top itself does not need that.
    fn in_front_of_game(&self, windows: &[Handle]) -> Vec<(Handle, Handle)> {
        let is_usual = |game| self.os.look(game).is_some_and(|look| !look.is_on_top);
        let game = self.game.map(|(game, _)| game);
        let Some(game) = game.filter(|game| is_usual(*game)) else {
            return Vec::new();
        };
        let in_front = windows.iter().take_while(|window| **window != game);
        let is_in_the_way = |id: &WindowId| self.is_seen(*id) && self.is_behind_game(*id);
        let floats = |window: &&Handle| {
            let app = self.ids.get(window).filter(|id| is_in_the_way(id));
            app.is_some_and(|id| self.apps[id].look.is_on_top)
        };
        in_front.filter(floats).map(|it| (*it, game)).collect()
    }
}
