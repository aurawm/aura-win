//! Asks Windows to put everything where the shell wants it.

use tracing::debug;

use super::errand::{Errand, Goal, Step};
use super::hand::Large;
use super::os::is_same;
use super::{App, Manager, Os};
use crate::config::{FullscreenKind, Position};
use crate::geom::{Rect, Vec2, vec2};
use crate::shell::WindowId;

/// How far below all screens windows wait that nobody is looking at, in px. Their shadows
/// must not reach up there.
const DEPTH: f64 = 100.0;
/// How long Windows shows how a window opens, in seconds.
const OPENING: f64 = 0.25;

impl<O: Os> Manager<O> {
    pub(super) fn apply(&mut self) {
        // Also while monitors change: what shows the arrows keeps all clicks from programs.
        self.tell_arrows();
        // While monitors come and go, Windows moves everything around, and so would we.
        if self.is_unsettled {
            return;
        }
        // Whoever carries the picture of a window has not decided anything yet.
        if !self.is_picture_carried() {
            self.move_windows();
        }
        self.show_overview();
        self.show_bars();
        self.mark_focused();
    }

    fn move_windows(&mut self) {
        self.tell_held();
        self.wake_tiles();
        self.begin_slides();
        // What comes into sight goes first, so that one sees less of what is behind.
        let mut ids: Vec<_> = self.apps.keys().copied().collect();
        ids.sort_by_key(|id| !self.is_seen(*id));
        for id in ids {
            self.apply_to(id);
        }
        self.end_slides();
    }

    fn tell_arrows(&mut self) {
        let arrows = self.arrows();
        if arrows != self.arrows {
            self.arrows = arrows;
            self.os.show_arrows(arrows);
        }
    }

    /// Before anything makes room for it.
    fn tell_held(&mut self) {
        let held = self.shell.carried().and_then(|id| self.apps.get(&id));
        let held = held.map(|app| app.handle);
        if held != self.held {
            self.held = held;
            self.os.hold(held);
        }
    }

    pub(super) fn goal(&self, id: WindowId) -> Option<Goal> {
        if let Some(rect) = self.carried_to(id) {
            return Some(Goal::At(rect));
        }
        match self.is_seen(id) {
            true => self.shell.contents(id).map(|rect| Goal::At(rect.round())),
            false => Some(self.waiting_place(id).map_or(Goal::Parked, Goal::At)),
        }
    }

    /// Where a window belongs as long as Windows has maximised it and nobody minds: as if the
    /// screen ended at the bar. Windows does not know of that.
    fn maximised(&self, id: WindowId) -> Option<Rect> {
        let is_meant = self.shell.fullscreen_kind(id) == Some(FullscreenKind::Pseudo);
        match self.apps[&id].large {
            Large::Maximised([min, max]) if is_meant => {
                let screen = self.shell.screen_of(id)?;
                let screen = self.shell.screens().get(screen)?;
                let usable = screen.usable;
                // The edge at that side would hide some of the bar.
                let has_bar = self.screens.usable(&screen.name)? != usable;
                let (min, max) = match self.config.bar.position {
                    Position::Top if has_bar => (vec2(min.x, 0.0), max),
                    Position::Bottom if has_bar => (min, vec2(max.x, 0.0)),
                    _ => (min, max),
                };
                let size = usable.size() + max - min;
                Some(Rect::from_min_size(usable.min() + min, size))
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
        if !self.apps[&id].is_at_hand() {
            return;
        }
        // Where the window has to be for that depends on its edges, so those come first.
        self.apply_title_bar(id);
        let goal = self.goal(id).filter(|_| !self.apps[&id].is_refitted());
        if let Some(goal) = goal {
            self.apply_goal(id, goal);
        }
        // Only now it is clear whether it goes anywhere.
        self.apply_level(id);
    }

    fn apply_goal(&mut self, id: WindowId, goal: Goal) {
        let is_there = self.is_there(id, goal);
        let handle = self.apps[&id].handle;
        let is_hung = !is_there && self.os.is_hung(handle);
        let has_heard = is_there || self.os.has_heard(handle);
        let (now, is_in_flux) = (self.now, self.is_in_hand());
        let is_maximised = self.maximised(id).is_some();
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
        if is_maximised {
            // Whenever somebody maximises it again Windows moves it, and that may be so soon after
            // the last time that nobody has seen it anywhere else.
            app.errand.forgive(now);
        }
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
            (Goal::At(_), Some(outer)) => {
                if !self.slides(id, goal, outer) {
                    self.os.place_maximised(handle, outer);
                }
                return;
            }
            (Goal::Parked, _) => {
                let spot = self.parking_spot(id);
                if !self.slides(id, goal, Rect::from_min_size(spot, look.outer.size())) {
                    self.os.move_to(handle, spot);
                }
                return;
            }
            (Goal::At(rect), None) => rect,
        };
        let asked = self.request(id, rect);
        let (outer, is_maximised) = (look.outer_for(asked), look.is_maximised);
        if is_maximised {
            self.os.restore(handle);
        }
        if !is_maximised && self.slides(id, goal, outer) {
            // Everything there comes along.
        } else if self.glides(id) {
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
    /// it is already, so windows of another screen are there at once. If somebody pulls at an
    /// edge or carries the window, it has to be where the hand is. While a window opens, Windows
    /// shows that in front of everything, so one would see the window itself and its picture.
    fn glides(&self, id: WindowId) -> bool {
        let App {
            handle,
            look,
            errand,
            appeared,
            ..
        } = &self.apps[&id];
        let screen = self.shell.screen_of(id);
        let screen = screen.and_then(|index| self.shell.screens().get(index));
        let is_here = screen.is_some_and(|screen| screen.area.contains(look.frame.center()));
        // One may see it already, although it is not there yet.
        let is_here = is_here || !self.os.has_heard(*handle);
        let is_held = self.carried_to(id).is_some() || self.shell.is_any_resizing();
        self.config.layout.glide_time > 0
            && errand.is_first_try()
            && is_here
            && self.now - appeared >= OPENING
            && !look.is_maximised
            && !self.is_upheaval()
            && !is_held
            && !self.shell.is_overview()
    }

    /// Below its own screen, so that the window does not take on the scale of another one.
    pub(super) fn parking_spot(&self, id: WindowId) -> Vec2 {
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
}
