//! Windows without the title bar that Windows draws for them.
//!
//! One needs none of what is on it: keys and the mouse move and close windows, and the bar at the
//! top of the screen says what they are called. The edges go as well, because Windows would leave a
//! strip of them where the title bar was. Whatever programs draw themselves stays.

use super::errand::{Errand, Goal};
use super::hand::Large;
use super::os::TitleBar;
use super::{App, Manager, Os};
use crate::rules::Rule;
use crate::shell::WindowId;

/// Having a window lose its title bar, or get it back.
#[derive(Debug)]
pub(super) struct Refit {
    is_shown: bool,
    pub errand: Errand,
    /// Whether it is likely to happen right away.
    is_soon: bool,
}

impl App {
    /// Whether it is about to lose its edges, or to get them back. Where it has to go depends on
    /// them. If that takes long, or its program hangs, it has to go there all the same.
    pub(super) fn is_refitted(&self) -> bool {
        self.refit.as_ref().is_some_and(|refit| refit.is_soon)
    }

    /// Finds out what the rules say about its title bar.
    pub(super) fn go_by(&mut self, rules: &[Rule]) {
        self.title_bar = Rule::combined(rules, &self.names).title_bar;
    }
}

impl<O: Os> Manager<O> {
    /// Whether Windows is to draw the title bar of a window. Nothing if that has to wait: how large
    /// a maximised one is goes by its edges, one that glides has a picture with them, and a program
    /// that fills the screen remembers what its window was like before.
    fn has_title_bar(&self, id: WindowId) -> Option<bool> {
        let app = self.apps.get(&id)?;
        let is_large = app.look.is_maximised || app.large == Large::Covering;
        let is_free = !is_large && !self.os.is_on_its_way(app.handle);
        // What is in a window of a fixed size is made for that, and would not fill it any more.
        let is_usual = self.config.title_bars || !app.look.can_resize;
        is_free.then(|| app.title_bar.unwrap_or(is_usual))
    }

    /// Has a window lose its title bar or get it back, if that is not so yet.
    pub(super) fn apply_title_bar(&mut self, id: WindowId) {
        let (wanted, now) = (self.has_title_bar(id), self.now);
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        let Some(is_shown) = wanted else {
            app.refit = None;
            return;
        };
        let wrong = match is_shown {
            true => TitleBar::TakenOff,
            false => TitleBar::Shown,
        };
        let is_right = app.look.title_bar != wrong;
        let last = app.refit.take().filter(|it| it.is_shown == is_shown);
        let new = || {
            (!is_right).then(|| Refit {
                is_shown,
                errand: Errand::new(Goal::Parked),
                is_soon: false,
            })
        };
        let Some(mut refit) = last.or_else(new) else {
            return;
        };
        let is_hung = !is_right && self.os.is_hung(app.handle);
        if (refit.errand).pursue(is_right, app.look.frame, now, is_hung) {
            self.os.set_title_bar(app.handle, is_shown);
        }
        refit.is_soon = refit.errand.is_first_try() && !is_hung;
        app.refit = Some(refit);
    }
}
