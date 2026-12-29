//! Asks Windows to put everything where the shell wants it.

use tracing::debug;

use super::errand::{Errand, Goal, Step};
use super::hand::Large;
use super::os::is_same;
use super::{App, Handle, Manager, Os};
use crate::config::FullscreenKind;
use crate::geom::{Rect, vec2};
use crate::shell::WindowId;

/// How far below all screens windows wait that nobody is looking at, in px. Their shadows
/// must not reach up there.
const DEPTH: f64 = 100.0;

impl<O: Os> Manager<O> {
    pub(super) fn apply(&mut self) {
        // While monitors come and go, Windows moves everything around, and so would we.
        if self.is_unsettled {
            return;
        }
        // What comes into sight goes first, so that one sees less of what is behind.
        let mut ids: Vec<_> = self.apps.keys().copied().collect();
        ids.sort_by_key(|id| !self.is_seen(*id));
        for id in ids {
            self.apply_to(id);
        }
        self.show_bars();
        self.mark_focused();
    }

    pub(super) fn goal(&self, id: WindowId) -> Option<Goal> {
        if let Some(rect) = self.carried_to(id) {
            return Some(Goal::At(rect));
        }
        match self.is_seen(id) {
            true => self.shell.contents(id).map(|rect| Goal::At(rect.round())),
            false => Some(Goal::Parked),
        }
    }

    /// Where a window is as long as Windows has maximised it and nobody minds.
    fn maximised(&self, id: WindowId) -> Option<Rect> {
        let is_meant = self.shell.fullscreen_kind(id) == Some(FullscreenKind::Pseudo);
        match self.apps[&id].large {
            Large::Maximised(outer) if is_meant => {
                let screen = self.shell.screen_of(id)?;
                let area = self.shell.screens().get(screen)?.area;
                Some(outer).filter(|outer| area.contains(outer.center()))
            }
            _ => None,
        }
    }

    fn is_there(&self, id: WindowId, goal: Goal) -> bool {
        let look = &self.apps[&id].look;
        match (goal, self.maximised(id)) {
            (Goal::Parked, _) => {
                let mut screens = self.shell.screens().iter();
                !screens.any(|screen| screen.area.overlaps(look.frame))
            }
            (Goal::At(_), Some(outer)) => look.is_maximised && is_same(look.outer, outer),
            (Goal::At(rect), None) => !look.is_maximised && is_same(look.frame, rect),
        }
    }

    fn apply_to(&mut self, id: WindowId) {
        let app = &self.apps[&id];
        if app.hand.is_some() || app.missing.is_some() || app.retreat.is_some() {
            return;
        }
        let Some(goal) = self.goal(id) else { return };
        let is_there = self.is_there(id, goal);
        let handle = self.apps[&id].handle;
        let is_hung = !is_there && self.os.is_hung(handle);
        let has_heard = is_there || self.os.has_heard(handle);
        let (now, is_in_flux) = (self.now, self.is_in_hand());
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        if app.errand.goal() != goal {
            // As long as something is in the hand there is a new goal all the time. A slow
            // program only gets the latest one, or it would be busy with all of them.
            if is_in_flux && app.errand.is_waiting(app.look.frame, now, is_hung) {
                return;
            }
            app.errand = Errand::new(goal);
        }
        app.errand.tell(has_heard, now);
        match app.errand.step(is_there, app.look.frame, now, is_hung) {
            Step::Nothing => {}
            Step::Send => self.send(id, goal),
            Step::Strayed | Step::Refused if self.can_choose(id, goal) => {
                self.give_in(id, goal);
            }
            Step::Strayed => self.insist(id, goal),
            Step::Refused => self.complain(id, goal),
        }
    }

    fn insist(&mut self, id: WindowId, goal: Goal) {
        let now = self.now;
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        match app.errand.insist(app.look.frame, now) {
            Step::Send => self.send(id, goal),
            _ => self.complain(id, goal),
        }
    }

    fn complain(&self, id: WindowId, goal: Goal) {
        let App { names, look, .. } = &self.apps[&id];
        debug!("{names} stays at {:?} instead of {goal:?}", look.frame);
    }

    /// Whether it is up to the program where the window is and how large.
    fn can_choose(&self, id: WindowId, goal: Goal) -> bool {
        let is_floating = self.shell.window(id).is_some_and(|w| w.is_floating());
        let is_usual = !self.shell.is_fullscreen(id) && !self.apps[&id].look.is_maximised;
        let is_carried = self.carried_to(id).is_some();
        is_floating && is_usual && !is_carried && goal != Goal::Parked && !self.is_upheaval()
    }

    fn give_in(&mut self, id: WindowId, goal: Goal) {
        let frame = self.apps[&id].look.frame;
        self.shell.float_at(id, frame);
        self.settle();
        match self.goal(id) {
            Some(Goal::At(rect)) if is_same(rect, frame) => {
                if let Some(app) = self.apps.get_mut(&id) {
                    app.errand.settle_for(Goal::At(rect));
                }
            }
            // There it could not be reached.
            _ => self.insist(id, goal),
        }
    }

    pub(super) fn send(&mut self, id: WindowId, goal: Goal) {
        let maximised = self.maximised(id);
        let App { handle, look, .. } = &self.apps[&id];
        let handle = *handle;
        let rect = match (goal, maximised) {
            (Goal::At(_), Some(outer)) => return self.os.place(handle, outer),
            (Goal::Parked, _) => return self.os.move_to(handle, self.parking_spot(id)),
            (Goal::At(rect), None) => rect,
        };
        let asked = self.request(id, rect);
        let (outer, is_maximised) = (look.outer_for(asked), look.is_maximised);
        if is_maximised {
            self.os.restore(handle);
        }
        if self.glides(id) {
            let time = f64::from(self.config.layout.glide_time) / 1000.0;
            self.os.glide(handle, outer, time);
        } else {
            self.os.place(handle, outer);
        }
        let has_heard = self.os.has_heard(handle);
        if let Some(app) = self.apps.get_mut(&id) {
            app.sizing.asked = asked;
            app.errand.tell(has_heard, self.now);
        }
    }

    /// Whether one is to see how a window gets to its place. That is only so on the screen where
    /// it is already, so windows of another workspace are there at once. If somebody pulls at an
    /// edge or carries the window, it has to be where the hand is.
    fn glides(&self, id: WindowId) -> bool {
        let App { look, errand, .. } = &self.apps[&id];
        let screen = self.shell.screen_of(id);
        let screen = screen.and_then(|index| self.shell.screens().get(index));
        let is_here = screen.is_some_and(|screen| screen.area.contains(look.frame.center()));
        let is_held = self.carried_to(id).is_some() || self.shell.is_any_resizing();
        self.config.layout.glide_time > 0
            && errand.is_first_try()
            && is_here
            && !look.is_maximised
            && !self.is_upheaval()
            && !is_held
    }

    /// Below its own screen, so that the window does not take on the scale of another one.
    fn parking_spot(&self, id: WindowId) -> crate::geom::Vec2 {
        let screens = self.shell.screens();
        let bottom = screens.iter().map(|screen| screen.area.max().y);
        let own = self
            .shell
            .screen_of(id)
            .and_then(|index| screens.get(index));
        vec2(
            own.map_or(0.0, |screen| screen.area.x),
            bottom.fold(f64::NEG_INFINITY, f64::max) + DEPTH,
        )
    }

    /// The border says where the keys of aura-win go, so a window that gets all keys has none.
    fn mark_focused(&mut self) {
        let focused = self.shell.focused().and_then(|id| self.apps.get(&id));
        let focused = (focused.map(|app| app.handle)).filter(|window| !self.has_all_keys(*window));
        if focused == self.marked || self.config.border_focused.is_none() {
            return;
        }
        if let Some(last) = self.marked {
            self.os.set_border(last, None);
        }
        if let Some(handle) = focused {
            self.os.set_border(handle, self.config.border_focused);
        }
        self.marked = focused;
    }

    // --- what is on top ----------------------------------------------------

    /// Has floating and fullscreen windows stay in front of tiles, even if Windows has just
    /// put a tile on top because somebody has clicked it. `windows` is the order they are
    /// in, front to back.
    pub(super) fn restack(&mut self, windows: &[Handle]) {
        let order = self.shell.stacking();
        if order != self.stacking.0 {
            self.stacking = (order, Errand::new(Goal::Parked));
        }
        let wrong = self.wrongly_on_top(windows);
        let (nowhere, errand) = (Rect::default(), &mut self.stacking.1);
        let step = match errand.step(wrong.is_empty(), nowhere, self.now, false) {
            Step::Strayed => errand.insist(nowhere, self.now),
            step => step,
        };
        if step == Step::Send {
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
        let below = |(index, (id, handle, place)): (usize, &(WindowId, Handle, usize))| {
            let above = order[..index].iter().filter(|(other, _, its_place)| {
                its_place > place && self.shell.is_raised(*other) && overlap(*other, *id)
            });
            let lowest = above.max_by_key(|(_, _, place)| *place)?;
            Some((*handle, lowest.1))
        };
        order.iter().enumerate().filter_map(below).collect()
    }
}
