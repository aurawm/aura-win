//! What keys and programs do with a window: move it, have it float, or fill the screen with it.

use super::{Fullscreen, Shell, Window, WindowId};
use crate::config::FullscreenKind;
use crate::geom::{Rect, Vec2, vec2};
use crate::layout::{self, Side};

/// Part of a floating window that has to stay on screen, in px.
pub(super) const REACHABLE: f64 = 48.0;

impl Shell {
    /// Moves the focused window: a tab leaves its slot, and other tiles go past their
    /// neighbour or divide it, as [`Tree::shift`] says. At the edge of a screen they go
    /// on to the next one, or to the next cell of the workspace once there is nothing left
    /// to go past. One that floats moves by `step` px. Says whether there is a window to
    /// move.
    pub fn move_side(&mut self, side: Side, step: f64) -> bool {
        // Nobody would see it behind a fullscreen window. Hyprland does not move one either.
        let is_free = |id: &WindowId| !self.is_dragging(*id) && !self.is_fullscreen(*id);
        let Some(id) = self.focused().filter(is_free) else {
            return false;
        };
        let index = self.windows[&id].cell;
        if let Some(rect) = self.windows[&id].floating {
            self.move_floating(id, rect.translated(side.direction() * step), side);
        } else if self.cells[index].tree.tabs(id).len() > 1 {
            let tree = &mut self.cells[index].tree;
            if let Some(place) = tree.remove(id) {
                tree.insert(id, &place.outside(side));
            }
        } else {
            let tiles = self.tiles(index);
            let Some((_, tile)) = tiles.iter().find(|(other, _)| *other == id) else {
                return false;
            };
            let screen = self.workspaces[index.workspace].screen;
            let is_last = layout::neighbor(&tiles, id, side).is_none();
            match self.screen_beside(screen, side).filter(|_| is_last) {
                Some(next) => self.carry_over(id, self.screens[next].workspace, tile.center()),
                None => {
                    let area = self.tiling_area(screen);
                    let before = self.cells[index].tree.clone();
                    (self.cells[index].tree).shift(id, side, area, self.gap);
                    if is_last
                        && self.cells[index].tree == before
                        && let Some(next) = index.beside(side)
                    {
                        // It comes in on the side that is closest to where it was.
                        let way = self.offset(next) - self.offset(index);
                        self.detach(id);
                        self.attach(id, next, Some(tile.center() - way));
                        self.look_at(next);
                    }
                }
            }
        }
        self.focus(id);
        self.arrange();
        true
    }

    /// Has a tile go to the screen that shows a workspace, `from` a point beside it.
    fn carry_over(&mut self, id: WindowId, workspace: usize, from: Vec2) {
        self.detach(id);
        self.attach(id, self.view(workspace), Some(from));
    }

    /// Moves a floating window to `rect`. Once most of it is beyond the edge of the screen it
    /// belongs to what is there: another screen, or else the next cell.
    fn move_floating(&mut self, id: WindowId, rect: Rect, side: Side) {
        let index = self.windows[&id].cell;
        let (area, center) = (self.area_around(index.workspace), rect.center());
        let is_beyond = (center - area.nearest(center)).dot(side.direction()) > 0.0;
        let is_on_screen = self.screens.iter().any(|s| s.area.contains(center));
        let next = index.beside(side).filter(|_| is_beyond && !is_on_screen);
        if let Some(next) = next {
            let way = self.offset(next) - self.offset(index);
            self.move_to_cell(id, next);
            self.float(id, rect.translated(-way));
            self.look_at(next);
            return;
        }
        if let Some(screen) = self.screen_at(center) {
            let before = self.camera_of(id);
            self.move_to_cell(id, self.view(self.screens[screen].workspace));
            self.keep_in_place(id, before);
        }
        self.float(id, rect);
    }

    /// Puts the focused tile and what it shares a split with above each other if they
    /// are side by side, and the other way round.
    pub fn toggle_split(&mut self) {
        // Nobody would see it behind a fullscreen window.
        let Some(id) = self.focused().filter(|id| !self.is_fullscreen(*id)) else {
            return;
        };
        self.cells[self.windows[&id].cell].tree.turn(id);
        self.arrange();
    }

    /// Makes the focused tile a tab in the slot on the given side. Says whether there is
    /// one.
    pub fn join_side(&mut self, side: Side) -> bool {
        let is_tile = |id: WindowId| self.windows[&id].floating.is_none() && !self.is_dragging(id);
        let Some(id) = self.focused().filter(|id| is_tile(*id)) else {
            return false;
        };
        let Some(other) = self.neighbor(id, side, is_tile) else {
            return false;
        };
        let index = self.windows[&other].cell;
        let Some(place) = self.cells[index].tree.place_among(other) else {
            return false;
        };
        let before = self.camera_of(id);
        self.detach(id);
        self.cells[index].tree.insert(id, &place);
        self.known(id).cell = index;
        self.keep_in_place(id, before);
        self.focus(id);
        self.arrange();
        true
    }

    fn screen_beside(&self, screen: usize, side: Side) -> Option<usize> {
        let areas: Vec<_> = self.screens.iter().map(|s| s.area).enumerate().collect();
        layout::neighbor(&areas, screen, side)
    }

    /// Makes a tile of a window that floats, and the other way round. It floats again where
    /// it did the last time.
    pub fn toggle_floating(&mut self, id: WindowId) {
        let Some(window) = self.windows.get(&id) else {
            return;
        };
        let index = window.cell;
        let Some(area) = (self.area_of(index.workspace)).filter(|_| !self.is_dragging(id)) else {
            return;
        };
        // Over another cell it says nothing about this one.
        let pointer = self.pointer_in_cell().filter(|(cell, _)| *cell == index);
        let place = self.place_to_float(id);
        let corner = self.area_around(index.workspace).min();
        let mut floated = window.floated;
        self.cells[index].fullscreen = None;
        let tree = &mut self.cells[index].tree;
        let floating = match window.floating {
            Some(rect) => {
                let point = pointer.map_or(rect.center(), |(_, point)| point);
                let place = tree.place_at(point, area, self.gap, None);
                tree.insert(id, &place);
                floated = Some(rect.translated(-corner));
                None
            }
            None => {
                tree.remove(id);
                place
            }
        };
        let window = self.known(id);
        (window.floating, window.floated) = (floating, floated);
        window.from_scratchpad &= floating.is_some();
        // It is a tile again because somebody wants that, whether there is room or not.
        window.need.is_tile_anyway = window.need.left.take().is_some();
        self.focus(id);
        self.arrange();
    }

    /// Where a tile goes when it is to float: where it did the last time, or else around the
    /// middle of its slot. Nothing if every screen is off.
    pub(super) fn place_to_float(&self, id: WindowId) -> Option<Rect> {
        let window = self.windows.get(&id)?;
        let (index, workspace) = (window.cell, window.cell.workspace);
        let (area, screen) = (self.area_of(workspace)?, self.workspaces[workspace].screen);
        let (corner, usable) = (self.screens[screen].area.min(), self.screens[screen].usable);
        let need = window.need.size;
        Some(match window.floated {
            Some(last) => {
                let size = last.size().max(need).min(usable.size());
                Rect::from_min_size(corner + last.min(), size).moved_inside(usable)
            }
            None => {
                let slot = window.slot.translated(-self.offset(index));
                let size = slot.size().min(area.size() * 0.7).max(need);
                let size = size.min(usable.size());
                (Rect::from_center_size(slot.center(), size).round()).moved_inside(usable)
            }
        })
    }

    /// Called when a floating client picks a new size for itself.
    pub fn resize_floating(&mut self, id: WindowId, size: Vec2) {
        if let Some(rect) = self.windows.get(&id).and_then(|window| window.floating)
            && rect.size() != size
        {
            self.float(id, Rect::from_min_size(rect.min(), size));
            self.arrange();
        }
    }

    /// Called when a floating window has gone somewhere without the shell. It belongs to the
    /// screen that its middle is on.
    pub fn float_at(&mut self, id: WindowId, rect: Rect) {
        let is_floating = |window: &Window| window.is_floating() && window.closing.is_none();
        if !self.windows.get(&id).is_some_and(is_floating) || self.is_stowed(id) {
            return;
        }
        let next = self.screen_at(rect.center());
        if let Some(screen) = next.filter(|_| self.screen_of(id) != next) {
            let was_focused = self.focused() == Some(id);
            let cell = self.view(self.screens[screen].workspace);
            self.move_to_cell(id, cell);
            self.cells[cell].promote(id);
            if was_focused {
                self.focus(id);
            }
        }
        self.float(id, rect);
        self.arrange();
    }

    /// Gives a floating window its place on the screen it is on, or the closest one where
    /// enough of it can be seen to take hold of it. Says which one that is.
    pub(super) fn float(&mut self, id: WindowId, rect: Rect) -> Rect {
        let screen = self.screen_of(id).and_then(|index| self.screens.get(index));
        let rect = screen.map_or(rect, |screen| reachable(rect, screen.usable));
        self.known(id).floating = Some(rect);
        rect
    }

    /// What the user wants, which is also what happens.
    pub fn set_fullscreen(&mut self, id: WindowId, kind: Option<FullscreenKind>) {
        let by_program = self.fullscreen(id).is_some_and(|now| now.by_program);
        let next = kind.map(|kind| Fullscreen {
            id,
            kind,
            by_user: true,
            by_program,
        });
        self.change_fullscreen(id, next);
    }

    /// What the program asks for. It cannot take away the room that the user has
    /// given it.
    pub fn request_fullscreen(&mut self, id: WindowId, kind: Option<FullscreenKind>) {
        let now = self.fullscreen(id);
        let next = match kind {
            Some(kind) => Some(Fullscreen {
                id,
                kind: match now {
                    Some(now) if now.kind == FullscreenKind::Real => now.kind,
                    _ => kind,
                },
                by_user: now.is_some_and(|now| now.by_user),
                by_program: true,
            }),
            None => now
                .filter(|now| now.by_user && now.kind == FullscreenKind::Pseudo)
                .map(|now| Fullscreen {
                    by_program: false,
                    ..now
                }),
        };
        self.change_fullscreen(id, next);
    }

    fn change_fullscreen(&mut self, id: WindowId, next: Option<Fullscreen>) {
        let Some(window) = self.windows.get(&id) else {
            return;
        };
        if self.fullscreen(id) == next {
            return;
        }
        let cell = &mut self.cells[window.cell];
        cell.fullscreen = next;
        if next.is_some() {
            // Nobody could see any more what else has the focus. Floating windows go below
            // it, until somebody wants to see them.
            cell.promote(id);
            self.raise(id);
        }
        self.arrange();
    }
}

/// Moves a window so far that enough of it stays on screen to grab it again.
fn reachable(rect: Rect, screen: Rect) -> Rect {
    let keep = vec2(REACHABLE.min(rect.w), REACHABLE.min(rect.h));
    let min = screen.min() - rect.size() + keep;
    let max = screen.max() - keep;
    Rect::from_min_size(
        vec2(
            rect.x.clamp(min.x, max.x.max(min.x)),
            rect.y.clamp(min.y, max.y.max(min.y)),
        ),
        rect.size(),
    )
}
