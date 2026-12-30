//! The screens: each shows one workspace, and gets it back once it is there again.

use std::cmp::Ordering;

use super::{CellId, Home, SCRATCHPAD, Screen, Shell, WindowId};
use crate::config::WORKSPACES;
use crate::geom::{Rect, Vec2};

/// How much of the shorter side of a screen the margin takes at most, on each side.
const MOST_MARGIN: f64 = 0.2;

impl Shell {
    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    /// A screen that was here before gets its workspaces back, except for those
    /// that are shown somewhere else by now.
    pub fn add_screen(&mut self, name: String, area: Rect) {
        let taken = |ws: usize| self.screens.iter().any(|s| s.workspace == ws);
        // There was one before the last one went, and nobody has chosen another one since.
        let last = (self.screens.is_empty()).then_some(self.last_shown);
        let first_free = || (0..WORKSPACES).find(|ws| !taken(*ws));
        let Some(mut workspace) = last.or_else(first_free) else {
            return;
        };
        let mut arriving = Vec::new();
        for index in (0..=SCRATCHPAD).filter(|index| !taken(*index)) {
            let home = &mut self.workspaces[index].home;
            let home = home.take_if(|home| home.screen == name);
            if home.as_ref().is_some_and(|home| home.shown) {
                workspace = index;
            }
            if home.is_some() || self.screens.is_empty() {
                arriving.push(index);
            }
        }
        if !arriving.contains(&workspace) {
            arriving.push(workspace);
        }
        let origins: Vec<_> = (arriving.iter())
            .map(|index| self.area_around(*index))
            .collect();
        let screen = self.screens.len();
        self.screens.push(Screen {
            name,
            area,
            usable: area,
            workspace,
        });
        for (index, from) in arriving.into_iter().zip(origins) {
            self.workspaces[index].screen = screen;
            self.take_over_floating(index, from);
        }
        self.arrange();
    }

    pub fn screen_named(&self, name: &str) -> Option<usize> {
        self.screens.iter().position(|screen| screen.name == name)
    }

    pub fn update_screen(&mut self, name: &str, area: Rect, usable: Rect) {
        let Some(index) = self.screen_named(name) else {
            return;
        };
        let screen = &mut self.screens[index];
        if (screen.area, screen.usable) == (area, usable) {
            return;
        }
        let old = std::mem::replace(&mut screen.area, area);
        screen.usable = usable;
        for workspace in 0..=SCRATCHPAD {
            if self.workspaces[workspace].screen == index {
                self.take_over_floating(workspace, old);
            }
        }
        self.arrange();
    }

    /// Workspaces of a removed screen stay around, on the first one left.
    pub fn remove_screen(&mut self, name: &str) {
        let Some(removed) = self.screen_named(name) else {
            return;
        };
        let gone = self.screens.remove(removed);
        (self.dark, self.last_shown) = (gone.area, gone.workspace);
        self.active_screen = match self.active_screen.cmp(&removed) {
            Ordering::Less => self.active_screen,
            Ordering::Equal => 0,
            Ordering::Greater => self.active_screen - 1,
        };
        for index in 0..=SCRATCHPAD {
            let workspace = &mut self.workspaces[index];
            // It may have shown another one when it went away before, but that is over.
            if let Some(home) = workspace.home.as_mut().filter(|it| it.screen == gone.name) {
                home.shown = gone.workspace == index;
            }
            if workspace.screen == removed {
                workspace.screen = 0;
                workspace.home.get_or_insert_with(|| Home {
                    screen: gone.name.clone(),
                    shown: gone.workspace == index,
                });
                self.take_over_floating(index, gone.area);
            } else if workspace.screen > removed {
                workspace.screen -= 1;
            }
        }
        self.arrange();
    }

    /// The area of the screen a workspace is on.
    pub(super) fn area_around(&self, workspace: usize) -> Rect {
        let screen = self.screens.get(self.workspaces[workspace].screen);
        screen.map_or(self.dark, |screen| screen.area)
    }

    /// Fits the floating windows of a workspace to the screen it is on now,
    /// after it was on one that covered `from`.
    pub(super) fn take_over_floating(&mut self, index: usize, from: Rect) {
        let Some(screen) = self.screens.get(self.workspaces[index].screen) else {
            return;
        };
        for window in (self.windows.values_mut()).filter(|w| w.cell.workspace == index) {
            window.take_over(screen, from);
        }
    }

    /// The middle of the focused window, or of the screen if there is none. That is where
    /// the cursor goes when something else than the mouse picks a window.
    pub fn middle(&self) -> Option<Vec2> {
        let screen = self.screens.get(self.active_screen)?;
        let contents = self.focused().and_then(|id| self.contents(id));
        let center = contents.unwrap_or(screen.area).center();
        Some(screen.closest(self.lies_at(screen.workspace).show(center)))
    }

    /// The screen at `point`, or the closest one.
    pub fn screen_at(&self, point: Vec2) -> Option<usize> {
        (0..self.screens.len()).min_by(|a, b| {
            let distance = |i: usize| self.screens[i].area.distance_sq(point);
            distance(*a).total_cmp(&distance(*b))
        })
    }

    /// New windows and workspaces appear on the screen the pointer is on, and tiles on
    /// its side of the one they divide.
    pub fn pointer_moved(&mut self, point: Vec2) {
        self.pointer = Some(point);
        if let Some(screen) = self.screen_at(point) {
            self.active_screen = screen;
        }
    }

    /// The screen the user is using.
    pub fn active_screen(&self) -> usize {
        self.active_screen
    }

    /// The workspace the user is looking at, on the screen they are using.
    pub fn active_workspace(&self) -> usize {
        self.screens
            .get(self.active_screen)
            .map_or(0, |screen| screen.workspace)
    }

    /// The part of a screen that tiles share.
    pub fn tiling_area(&self, screen: usize) -> Rect {
        self.without_margin(self.screens[screen].usable)
    }

    /// What the margin leaves of a screen, however large somebody wants it to be.
    pub(super) fn without_margin(&self, usable: Rect) -> Rect {
        let shorter = usable.w.min(usable.h);
        let margin = self.margin.min((shorter * MOST_MARGIN).floor());
        usable.inset(margin)
    }

    /// What the tiles of a workspace share while it is on screen. Nothing if every screen
    /// is off.
    pub(super) fn area_of(&self, workspace: usize) -> Option<Rect> {
        let screen = self.workspaces[workspace].screen;
        (screen < self.screens.len()).then(|| self.tiling_area(screen))
    }

    /// Slots of a cell while it has the screen to itself, by the window shown there.
    pub(super) fn tiles(&self, cell: CellId) -> Vec<(WindowId, Rect)> {
        let Some(area) = self.area_of(cell.workspace) else {
            return Vec::new();
        };
        let cell = &self.cells[cell];
        let slots = cell.tree.arrange(area, self.gap).into_iter();
        slots.map(|(ids, slot)| (cell.shown(ids), slot)).collect()
    }
}
