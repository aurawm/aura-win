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
    /// The one that was minimised last comes last.
    windows: Vec<Handle>,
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
        let Some(window) = self.minimised.windows.pop() else {
            bail!("no window has been minimised");
        };
        self.minimised.awaited = Some((window, self.now));
        self.os.restore(window);
        Ok(())
    }

    pub(super) fn remember_minimised(&mut self, window: Handle) {
        self.minimised.windows.push(window);
    }

    /// Some come back in another way, and some are closed meanwhile. Others are hidden by their
    /// program, which then has an icon to bring them back.
    pub(super) fn forget_restored(&mut self) {
        let os = &self.os;
        let is_waiting = |window: &Handle| {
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
