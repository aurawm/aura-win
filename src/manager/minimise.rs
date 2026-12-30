//! Windows that their user has minimised, and how a key brings them back.
//!
//! They are not part of the layout, and nobody could go there with a key. So the manager
//! keeps in mind in which order they went, whether that was with a key or with the mouse.

use anyhow::{Result, bail, ensure};

use super::{Manager, Os};
use crate::manager::os::Handle;
use crate::shell::WindowId;

/// How long a window may take to come back, in seconds. After that, its user has gone on with
/// something else, and it does not get the focus any more.
const PATIENCE: f64 = 1.5;

#[derive(Debug, Default)]
pub(super) struct Minimised {
    /// The one that was minimised last comes last. With the workspace that each of them was on.
    windows: Vec<(Handle, usize)>,
    /// The one that is to come back, and since when.
    awaited: Option<(Handle, f64)>,
}

impl<O: Os> Manager<O> {
    pub(super) fn minimise_focused(&mut self) -> Result<()> {
        let Some(id) = self.meant()? else {
            return Ok(());
        };
        let Some(app) = self.apps.get_mut(&id) else {
            return Ok(());
        };
        // Such a window may not be on the taskbar, and then the mouse could not bring it back.
        ensure!(app.look.has_buttons, "this window cannot be minimised");
        app.is_dismissed = true;
        self.os.minimise(app.handle);
        Ok(())
    }

    /// Brings back the window that was minimised last. It gets the focus once it is there.
    pub(super) fn restore_last(&mut self) -> Result<()> {
        self.forget_restored();
        let Some((window, _)) = self.minimised.windows.pop() else {
            bail!("no window has been minimised");
        };
        self.restore(window);
        Ok(())
    }

    pub(super) fn restore(&mut self, window: Handle) {
        self.minimised.awaited = Some((window, self.now));
        self.os.restore(window);
    }

    pub(super) fn remember_minimised(&mut self, id: WindowId, window: Handle) {
        let workspace = self.shell.window(id).map(|it| it.cell().workspace);
        let workspace = workspace.unwrap_or_else(|| self.shell.active_cell().workspace);
        self.minimised.windows.push((window, workspace));
    }

    /// Those that were on this screen, or would be there now.
    pub(super) fn minimised_on(&self, screen: usize) -> impl Iterator<Item = Handle> {
        let windows = self.minimised.windows.iter();
        windows
            .filter(move |(_, workspace)| self.shell.workspace(*workspace).screen == screen)
            .map(|(window, _)| *window)
    }

    pub(super) fn is_minimised(&self, window: Handle) -> bool {
        let mut windows = self.minimised.windows.iter();
        windows.any(|(other, _)| *other == window)
    }

    /// Some come back in another way, and some are closed meanwhile. Others are hidden by their
    /// program, which then has an icon to bring them back.
    pub(super) fn forget_restored(&mut self) {
        let os = &self.os;
        let is_waiting = |(window, _): &(Handle, usize)| {
            let look = os.look(*window);
            look.is_some_and(|look| look.is_minimised && look.is_shown)
        };
        self.minimised.windows.retain(is_waiting);
    }

    /// Takes the user to a window that has just opened, if they have brought it back.
    pub(super) fn go_to_restored(&mut self, id: WindowId, window: Handle) {
        let awaited = (self.minimised.awaited).take_if(|(awaited, _)| *awaited == window);
        if awaited.is_none_or(|(_, since)| self.now - since > PATIENCE) {
            return;
        }
        self.shell.show(id);
        self.settle();
        self.wish_for_focus(false);
        self.bring_cursor();
    }
}
