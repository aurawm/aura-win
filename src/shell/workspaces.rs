//! Going to another workspace, and taking a window there.

use super::{CellId, SCRATCHPAD, Shell, Summary, WindowId};
use crate::config::WORKSPACES;
use crate::geom::Vec2;

impl Shell {
    pub fn workspace(&self, index: usize) -> Summary {
        Summary {
            screen: self.workspaces[index].screen,
            is_shown: self.is_shown(index),
            is_empty: CellId::of(index).all(|cell| self.cells[cell].focus.is_empty()),
        }
    }

    /// Shows a workspace. One that is already on another screen is focused
    /// there rather than pulled over. Says whether the user is on another screen now.
    pub fn switch_to(&mut self, index: usize) -> bool {
        self.go_to(index, self.active_screen)
    }

    /// The same, but on the screen where the workspace is or was last.
    pub fn show_workspace(&mut self, index: usize) -> bool {
        self.go_to(index, self.workspaces[index].screen)
    }

    /// The next workspace of this screen that has a window, or the previous one. After the
    /// last one comes the first.
    pub fn workspace_beside(&self, back: bool) -> Option<usize> {
        let here = self.active_workspace();
        let is_next = |index: &usize| {
            let workspace = self.workspace(*index);
            workspace.screen == self.active_screen && !workspace.is_empty
        };
        (1..WORKSPACES)
            .map(|steps| if back { WORKSPACES - steps } else { steps })
            .map(|steps| (here + steps) % WORKSPACES)
            .find(is_next)
    }

    /// The workspace the user was on before this one.
    pub fn last_workspace(&self) -> Option<usize> {
        self.last_workspace
    }

    fn go_to(&mut self, index: usize, screen: usize) -> bool {
        let last = self.active_workspace();
        let before = std::mem::replace(&mut self.active_screen, screen);
        match self.screens.iter().position(|s| s.workspace == index) {
            Some(screen) => self.active_screen = screen,
            None => self.bring(index),
        }
        if self.active_workspace() != last {
            self.last_workspace = Some(last);
        }
        self.active_screen != before
    }

    /// Shows a workspace that is on no screen on the one the user is using.
    fn bring(&mut self, index: usize) {
        let Some(last) = self.screens.get(self.active_screen) else {
            return;
        };
        let last = last.workspace;
        // Fingers that still pull at it have to let go.
        self.look_at(self.view(last));
        // What was only passing by leaves as well.
        for id in self.windows.keys().copied().collect::<Vec<_>>() {
            let window = &self.windows[&id];
            if window.cell.workspace == last && !window.covered && self.is_in_sight(window.cell) {
                self.known(id).visible = true;
            }
        }
        self.look_at(self.view(index));
        self.screens[self.active_screen].workspace = index;
        let from = self.area_around(index);
        self.workspaces[index].screen = self.active_screen;
        self.take_over_floating(index, from);
        self.arrange();
    }

    /// Focuses a window wherever it is, going to another cell or workspace if need be.
    /// Says whether the user is on another screen now.
    pub fn show(&mut self, id: WindowId) -> bool {
        let Some(window) = self.windows.get(&id) else {
            return false;
        };
        let cell = window.cell;
        if cell.workspace == SCRATCHPAD {
            self.fetch();
            self.focus(id);
            return false;
        }
        self.look_at(cell);
        let is_elsewhere = self.show_workspace(cell.workspace);
        self.focus(id);
        is_elsewhere
    }

    /// Sends the focused window to another workspace, to the cell that one shows, without
    /// following it.
    pub fn send_to(&mut self, index: usize) {
        let Some(id) = self.focused().filter(|id| !self.is_dragging(*id)) else {
            return;
        };
        // While every screen is off there is no place for it.
        if self.windows[&id].cell.workspace == index || self.screens.is_empty() {
            return;
        }
        let floating = self.windows[&id].floating;
        self.leave(id);
        self.known(id).from_scratchpad = false;
        let to = self.workspace(index);
        if to.is_empty && !to.is_shown {
            // As in Hyprland, where it only comes into being now. So it is on this screen.
            self.workspaces[index].screen = self.active_screen;
        }
        self.attach(id, self.view(index), None);
        self.arrange();
        // The next one is what was behind it.
        if let Some(next) = floating.and_then(|rect| self.window_at(rect.center())) {
            self.hover(next);
        }
    }

    /// Puts a detached window into another cell. A tile that comes `from` the next screen or
    /// cell divides what is closest to it there.
    pub(super) fn attach(&mut self, id: WindowId, index: CellId, from: Option<Vec2>) {
        let before = self.camera_of(id);
        let to = self.workspaces[index.workspace].screen;
        let Some(screen) = self.screens.get(to) else {
            return;
        };
        let area = self.tiling_area(to);
        let place = match from {
            Some(point) => (self.cells[index].tree).place_at(point, area, self.gap, None),
            None => self.place_for_new(index, area),
        };
        let old_area = self.area_around(self.windows[&id].cell.workspace);
        let window = self.windows.get_mut(&id).expect("the window exists");
        window.cell = index;
        let cell = &mut self.cells[index];
        if window.is_floating() {
            window.take_over(screen, old_area);
        } else {
            cell.tree.insert(id, &place);
        }
        self.make_way(id);
        self.cells[index].promote(id);
        self.raise(id);
        self.keep_in_place(id, before);
    }
}
