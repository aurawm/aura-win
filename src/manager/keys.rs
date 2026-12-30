//! Windows that get all keys, also those that something is bound to: games, remote desktops and
//! virtual machines. They get them while they have the focus, until their user takes them back.

use anyhow::{Context, Result};
use tracing::info;

use super::{Handle, Manager, Os};
use crate::config::{Action, Binding};
use crate::rules::Rule;

impl<O: Os> Manager<O> {
    /// Whether the window with the focus is to get them now.
    pub fn gives_all_keys(&self) -> bool {
        let foreground = self.os.foreground().filter(|_| !self.shell.is_overview());
        foreground.is_some_and(|window| self.has_all_keys(window))
    }

    /// Whether a window gets them while it has the focus. What its user has said counts more than
    /// a rule.
    pub(super) fn has_all_keys(&self, window: Handle) -> bool {
        let chosen = self.chosen_keys.get(&window).copied();
        chosen.unwrap_or_else(|| {
            let rule = || Rule::combined(&self.config.rule, &self.os.names(window));
            self.can_have_keys(window) && rule().all_keys == Some(true)
        })
    }

    /// Without its keys nobody could leave an empty workspace.
    fn can_have_keys(&self, window: Handle) -> bool {
        let is_other = self.os.is_desktop(window) || self.os.is_overview(window);
        !is_other && !self.os.is_bar(window)
    }

    /// What the keys do. If a window gets all of them, only the one is left that takes them back.
    pub fn bindings(&self, gives_all_keys: bool) -> Vec<Binding> {
        let is_ours = |binding: &Binding| !gives_all_keys || binding.action == Action::TakeKeys;
        let all = self.config.bindings().into_iter();
        all.filter(is_ours).collect()
    }

    /// Gives all keys to the window with the focus, or takes them back.
    pub(super) fn take_keys(&mut self) -> Result<()> {
        let window = (self.os.foreground())
            .filter(|window| self.can_have_keys(*window))
            .context("no window has the focus")?;
        let gets_them = !self.has_all_keys(window);
        let names = self.os.names(window);
        match gets_them {
            true => info!("{names} gets all keys"),
            false => info!("{names} does not get all keys any more"),
        }
        self.chosen_keys.insert(window, gets_them);
        Ok(())
    }

    /// Windows may call another window the same later.
    pub(super) fn forget_keys(&mut self) {
        let Self {
            chosen_keys, os, ..
        } = self;
        chosen_keys.retain(|window, _| os.look(*window).is_some());
    }
}
