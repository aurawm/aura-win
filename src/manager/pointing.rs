//! The mouse and the focus: a window gets it when somebody points at it, and the cursor comes
//! along when a key gives it to another one. Otherwise the next movement of the mouse would take
//! it back.

use super::os::Handle;
use super::{Manager, Os};
use crate::shell::WindowId;

impl<O: Os> Manager<O> {
    /// Has to be called when somebody may have moved the mouse. What it points at gets the focus
    /// if that is wanted, but does not come to the front.
    pub fn point(&mut self, now: f64) {
        self.now = now;
        let Some(cursor) = self.os.cursor() else {
            return;
        };
        // A wheel, a button, or aura-win itself does not count.
        let last = self.pointed_to.replace(cursor);
        if last.is_none_or(|last| last == cursor) || !self.follows_mouse() {
            return;
        }
        let Some(window) = self.os.pointed_at() else {
            return;
        };
        if let Some(id) = self.ids.get(&window).copied() {
            if !self.is_to_be_pointed_at(id) || self.has_focus(id, window) {
                return;
            }
            self.shell.hover(id);
        } else if self.os.is_desktop(window)
            && self.shell.screen_at(cursor) != Some(self.shell.active_screen())
        {
            // This is how one goes to a screen without windows.
            self.shell.pointer_moved(cursor);
        } else {
            return;
        }
        self.settle();
        self.wish_for_focus(false);
        self.apply();
    }

    /// Takes the cursor to what has the focus in the shell.
    pub(super) fn bring_cursor(&mut self) {
        // Whatever is in the hand would come along.
        if !self.config.cursor_follows_focus || self.is_in_hand() {
            return;
        }
        if let Some(middle) = self.shell.middle() {
            self.os.move_cursor(middle);
            // Something else may be in front of it there, and nobody has pointed at that.
            self.pointed_to = self.os.cursor();
        }
    }

    /// Whether the cursor is somewhere else than what has the focus in the shell.
    pub(super) fn is_cursor_elsewhere(&self) -> bool {
        let focused = self.shell.focused();
        let under = self
            .os
            .cursor()
            .and_then(|cursor| self.shell.window_at(cursor));
        focused.is_some() && under != focused
    }

    fn follows_mouse(&self) -> bool {
        self.config.focus_follows_mouse
            && !self.is_unsettled
            && !self.is_in_hand()
            && !self.shell.is_overview()
            && !self.os.foreground().is_some_and(|w| self.is_attached(w))
    }

    /// Whether a window that aura-win leaves alone would not like to lose the focus, such as a
    /// launcher or the start menu, which would go away.
    fn is_attached(&self, window: Handle) -> bool {
        let is_known =
            self.ids.contains_key(&window) || self.os.is_desktop(window) || self.os.is_bar(window);
        !is_known && (self.os.look(window)).is_some_and(|look| look.is_shown && !look.is_cloaked)
    }

    /// Right after a key was pressed, the cursor may be over a window that is about to go
    /// somewhere else.
    fn is_to_be_pointed_at(&self, id: WindowId) -> bool {
        !self.apps[&id].errand.is_under_way()
    }

    fn has_focus(&self, id: WindowId, window: Handle) -> bool {
        self.shell.focused() == Some(id) && self.os.foreground() == Some(window)
    }
}
