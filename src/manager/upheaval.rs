//! What Windows does to windows when monitors come and go, the screen was locked or the
//! computer has slept: it moves them, makes them smaller, minimises them, and passes on the
//! focus. Nobody has asked for any of that, so it is undone.

use tracing::info;

use super::errand::Errand;
use super::{App, Manager, Os};
use crate::shell::WindowId;

/// For how long after the last change of the monitors it still goes on, in seconds.
const AFTERSHOCKS: f64 = 3.0;
/// The same for somebody who comes back. They may want to do something at once.
const WAKING: f64 = 1.0;
/// For how long to ask windows not to be minimised, and how often, in seconds.
const PATIENCE: f64 = 5.0;
const PAUSE: f64 = 1.0;

/// A window that Windows has minimised, and that is to come back.
#[derive(Debug, Clone, Copy)]
pub(super) struct Retreat {
    /// Since when it could have come back.
    since: f64,
    asked_at: f64,
}

impl Retreat {
    pub fn due(&self) -> f64 {
        self.asked_at + PAUSE
    }
}

impl<O: Os> Manager<O> {
    /// Somebody is back after the screen was locked or the computer has slept.
    pub fn wake(&mut self, now: f64) {
        self.calm_at = self.calm_at.max(now + WAKING);
        // Nobody has seen what they did, or whether they had the time to do it.
        for app in self.apps.values_mut() {
            app.errand.renew();
            if let Some(level) = &mut app.level {
                level.errand.renew();
            }
            if let Some(retreat) = &mut app.retreat {
                retreat.since = now;
            }
        }
    }

    pub(super) fn is_upheaval(&self) -> bool {
        self.is_unsettled || self.now < self.calm_at
    }

    pub(super) fn feel_monitors_change(&mut self) {
        self.calm_at = self.calm_at.max(self.now + AFTERSHOCKS);
    }

    /// Has a minimised window come back if that was not up to its user. Says whether it still
    /// belongs to the layout, and notes down how it was if it does not.
    pub(super) fn bring_back(&mut self, id: WindowId) -> bool {
        let (now, is_upheaval, is_unsettled) = (self.now, self.is_upheaval(), self.is_unsettled);
        let Some(app) = self.apps.get_mut(&id) else {
            return false;
        };
        if app.is_dismissed || (app.retreat.is_none() && !is_upheaval) {
            self.remember(id, false);
            return false;
        }
        let handle = app.handle;
        let retreat = app.retreat.get_or_insert(Retreat {
            since: now,
            asked_at: f64::NEG_INFINITY,
        });
        if is_unsettled {
            retreat.since = now;
            return true;
        }
        if now - retreat.since > PATIENCE {
            self.remember(id, true);
            return false;
        }
        if now < retreat.due() {
            return true;
        }
        retreat.asked_at = now;
        let goal = self.goal(id).filter(|_| !self.os.is_hung(handle));
        if let Some(goal) = goal {
            self.os.restore(handle);
            self.send(id, goal);
        }
        true
    }

    /// Notices that a window is not minimised any more.
    pub(super) fn welcome_back(&mut self, id: WindowId) {
        let now = self.now;
        let Some(App {
            retreat,
            errand,
            names,
            appeared,
            ..
        }) = self.apps.get_mut(&id)
        else {
            return;
        };
        if retreat.take().is_none() {
            return;
        }
        info!(
            "window {} ({}) was minimised by Windows",
            id.number(),
            names.app_id
        );
        *errand = Errand::new(errand.goal());
        *appeared = now;
        if self.shell.focused() == Some(id) {
            self.wish_for_focus(true);
        }
    }

    /// Whether the window that should have the focus cannot have it yet.
    pub(super) fn is_focused_away(&self) -> bool {
        let focused = self.shell.focused().and_then(|id| self.apps.get(&id));
        focused.is_some_and(|app| app.retreat.is_some())
    }
}
