//! Which window has the focus, and which one gets it next.

use super::{Shell, Window, WindowId};
use crate::layout::{self, Side};

impl Shell {
    pub fn focused(&self) -> Option<WindowId> {
        self.cells[self.active_cell()].focus.last().copied()
    }

    /// The window that would have the focus if the user went to that screen.
    pub fn focused_on(&self, screen: usize) -> Option<WindowId> {
        let workspace = self.screens.get(screen)?.workspace;
        self.cells[self.view(workspace)].focus.last().copied()
    }

    /// Focuses a window and brings it to the front, even if another one is fullscreen.
    pub fn focus(&mut self, id: WindowId) {
        self.give_focus(id);
        self.raise(id);
    }

    pub(super) fn raise(&mut self, id: WindowId) {
        if let Some(index) = self.stack.iter().position(|other| *other == id) {
            self.stack.remove(index);
            self.stack.push(id);
        }
    }

    /// Focuses a window that is pointed at, but leaves it where it is in the stack. That
    /// is not meant if only an edge of it looks out from behind a fullscreen one.
    pub fn hover(&mut self, id: WindowId) {
        if self.windows.contains_key(&id) && !self.is_behind_fullscreen(id) {
            self.give_focus(id);
        }
    }

    /// If it is a tab behind another one, it is shown now.
    fn give_focus(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id).filter(|w| w.closing.is_none()) else {
            return;
        };
        let (index, covered) = (window.cell, window.covered);
        self.cells[index].promote(id);
        self.active_screen = self.workspaces[index.workspace].screen;
        let was_hidden = self.make_way(id);
        // One in the hand does not know that another tab is shown in its place.
        if covered || was_hidden || self.is_dragging(id) {
            self.arrange();
        }
        if self.is_overview {
            self.look_at(index);
        }
    }

    /// Shows the next tab in the focused slot, or the previous one.
    pub fn focus_tab(&mut self, forward: bool) {
        let Some(id) = self.focused().filter(|id| !self.is_dragging(*id)) else {
            return;
        };
        let tabs = self.cells[self.windows[&id].cell].tree.tabs(id);
        let Some(index) = tabs.iter().position(|other| *other == id) else {
            return;
        };
        let step = if forward { 1 } else { tabs.len() - 1 };
        self.focus(tabs[(index + step) % tabs.len()]);
    }

    /// Focuses the next window on the given side, even if it is in another cell of the
    /// workspace. Says whether there is one.
    pub fn focus_side(&mut self, side: Side) -> bool {
        let next = (self.focused()).and_then(|id| self.neighbor(id, side, |_| true));
        let next = next.or_else(|| self.beyond(side));
        if let Some(id) = next {
            self.look_at(self.windows[&id].cell);
            self.focus(id);
        }
        next.is_some()
    }

    /// The next window in the cells on a side of the one that the user is looking at. That
    /// is the one next to the focused window, or else the one that was used last there.
    fn beyond(&self, side: Side) -> Option<WindowId> {
        let cells = std::iter::successors(Some(self.active_cell()), |cell| cell.beside(side));
        let there = (cells.skip(1)).find(|cell| !self.cells[*cell].focus.is_empty())?;
        let cell = &self.cells[there];
        if let Some(fullscreen) = cell.fullscreen {
            return Some(fullscreen.id);
        }
        let from = self.focused();
        let windows: Vec<_> = (self.windows.iter())
            .filter(|(_, w)| w.cell == there && w.closing.is_none() && !w.covered)
            .map(|(id, _)| *id)
            .chain(from)
            .map(|id| (id, self.windows[&id].slot))
            .collect();
        from.and_then(|from| layout::neighbor(&windows, from, side))
            .or(cell.focus.last().copied())
    }

    /// The window next to `from`, on whatever screen that is, out of those that
    /// can be seen and that `counts` is true for.
    pub(super) fn neighbor(
        &self,
        from: WindowId,
        side: Side,
        counts: impl Fn(WindowId) -> bool,
    ) -> Option<WindowId> {
        // Whatever a fullscreen window covers cannot be seen. In the overview the other cells
        // can, but one after the other.
        let hidden = |id: WindowId, window: &Window| {
            self.is_behind_fullscreen(id) || self.view(window.cell.workspace) != window.cell
        };
        let windows: Vec<_> = (self.windows.iter())
            .filter(|(id, w)| {
                let seen = w.visible && w.closing.is_none() && !hidden(**id, w);
                **id == from || (seen && counts(**id))
            })
            .map(|(id, window)| (*id, window.slot))
            .collect();
        layout::neighbor(&windows, from, side)
    }
}
