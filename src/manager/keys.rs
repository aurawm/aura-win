//! Windows that get all keys, also those that something is bound to: games, remote desktops and
//! virtual machines. They get them while they have the focus, until their user takes them back.

use anyhow::{Context, Result};
use tracing::info;

use super::{Manager, Os};
use crate::config::{Action, Binding};

impl<O: Os> Manager<O> {
    pub fn gives_all_keys(&self) -> bool {
        let foreground = self.os.foreground();
        foreground.is_some_and(|window| self.with_all_keys.contains(&window))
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
            .filter(|window| !self.os.is_desktop(*window) && !self.os.is_bar(*window))
            .context("no window has the focus")?;
        let names = self.os.names(window);
        if self.with_all_keys.remove(&window) {
            info!("{names} does not get all keys any more");
        } else {
            info!("{names} gets all keys");
            self.with_all_keys.insert(window);
        }
        Ok(())
    }

    /// Windows may call another window the same later.
    pub(super) fn forget_keys(&mut self) {
        let Self {
            with_all_keys, os, ..
        } = self;
        with_all_keys.retain(|window| os.look(*window).is_some());
    }
}
