//! Tiles are one layer, and the windows that float above them are another one.

use super::{Shell, WindowId};

impl Shell {
    /// Goes from the tiles to the floating windows of the same screen, or back: to the one that
    /// was used last there. Says whether there is one.
    pub fn focus_other_layer(&mut self) -> bool {
        let next = self.last_of_other_layer();
        if let Some(id) = next {
            self.focus(id);
        }
        next.is_some()
    }

    fn last_of_other_layer(&self) -> Option<WindowId> {
        let is_floating = |id: WindowId| self.windows[&id].is_floating();
        let from = is_floating(self.focused()?);
        let recent = self.cells[self.active_cell()].focus.iter().rev().copied();
        // A floating window comes to the front, but a tile would stay behind a fullscreen one.
        recent
            .filter(|id| is_floating(*id) != from)
            .find(|id| !from || !self.is_behind_fullscreen(*id))
    }
}
