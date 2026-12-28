//! Windows that cannot be as small as their tile.
//!
//! The layout gives them the room they need, as far as the others can spare it. If they
//! cannot, the window that is furthest from fitting floats, until there is room again where it
//! has been.

use super::{CellId, Shell, Window, WindowId};
use crate::geom::{Rect, Vec2};
use crate::layout::Place;

/// What a window needs, and what has become of that.
#[derive(Debug, Default)]
pub(super) struct Need {
    /// The least size of its slot. Zero if any will do.
    pub size: Vec2,
    /// Where it was a tile, if it only floats because there is no room for it.
    pub left: Option<(CellId, Place<WindowId>)>,
    /// Whether somebody wants it to be a tile even if there is not enough room.
    pub is_tile_anyway: bool,
}

impl Shell {
    /// Says that a window cannot have less room for its contents than this. Zero takes that
    /// back. [`Shell::make_room`] has to come after it.
    pub fn set_need(&mut self, id: WindowId, contents: Vec2) {
        let size = match contents == Vec2::ZERO {
            true => Vec2::ZERO,
            false => self.with_border(contents),
        };
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        if window.need.size == size {
            return;
        }
        window.need.size = size;
        self.tell_trees(id, size);
        self.arrange();
    }

    /// All of them have to know, because a window can go from one to any other.
    pub(super) fn tell_trees(&mut self, id: WindowId, size: Vec2) {
        for cell in self.cells.iter_mut() {
            cell.tree.set_need(id, size);
        }
    }

    /// The least size of a window's contents, as far as anybody has said.
    pub fn need(&self, id: WindowId) -> Vec2 {
        let need = self.windows.get(&id).map(|window| window.need.size);
        match need.filter(|size| *size != Vec2::ZERO) {
            Some(size) => size - self.with_border(Vec2::ZERO),
            None => Vec2::ZERO,
        }
    }

    /// Whether a window only floats because there is not enough room for it as a tile.
    pub fn is_out_of_room(&self, id: WindowId) -> bool {
        (self.windows.get(&id)).is_some_and(|window| window.need.left.is_some())
    }

    #[cfg(test)]
    pub fn is_tile_anyway(&self, id: WindowId) -> bool {
        self.windows[&id].need.is_tile_anyway
    }

    /// Has a window stay a tile even if there is not enough room for it.
    pub fn keep_as_tile(&mut self, id: WindowId) {
        if let Some(window) = self.windows.get_mut(&id) {
            window.need.is_tile_anyway = true;
        }
    }

    /// Has tiles float that do not fit, and brings those back that do again. Nobody loses the
    /// focus by that.
    pub fn make_room(&mut self) {
        if self.drag.is_some() || self.resize.is_some() {
            return;
        }
        let cells: Vec<_> = CellId::all().collect();
        let changes = cells.into_iter().filter(|cell| self.make_room_in(*cell));
        if changes.count() > 0 {
            self.arrange();
        }
    }

    /// Says whether anything has changed.
    fn make_room_in(&mut self, index: CellId) -> bool {
        // Nobody can see the tiles then, and one that floats would be in front.
        let is_covered = self.cells[index].fullscreen.is_some();
        let Some(area) = self.area_of(index.workspace).filter(|_| !is_covered) else {
            return false;
        };
        let mut has_changed = false;
        while let Some(id) = self.cells[index].tree.misfit(area, self.gap)
            && !self.windows[&id].need.is_tile_anyway
            && self.take_out(id, index)
        {
            has_changed = true;
        }
        let waits = |window: &Window| {
            window.cell == index && window.closing.is_none() && window.need.left.is_some()
        };
        let waiting = self.windows.iter().filter(|(_, window)| waits(window));
        for id in waiting.map(|(id, _)| *id).collect::<Vec<_>>() {
            has_changed |= self.take_back(id, index, area);
        }
        has_changed
    }

    fn take_out(&mut self, id: WindowId, index: CellId) -> bool {
        let floating = self.place_to_float(id);
        let Some(place) = self.cells[index].tree.remove(id) else {
            return false;
        };
        let window = self.known(id);
        window.floating = floating;
        window.need.left = Some((index, place));
        true
    }

    fn take_back(&mut self, id: WindowId, index: CellId, area: Rect) -> bool {
        let place = match &self.windows[&id].need.left {
            Some((cell, place)) if *cell == index => place.clone(),
            // It has gone somewhere else since.
            _ => self.place_for_new(index, area),
        };
        let mut tree = self.cells[index].tree.clone();
        tree.insert(id, &place);
        if tree.misfit(area, self.gap).is_some() {
            return false;
        }
        self.cells[index].tree = tree;
        let corner = self.area_around(index.workspace).min();
        let window = self.known(id);
        // If it has to float again, it does so where it was, which may be up to the user.
        window.floated = window.floating.take().map(|rect| rect.translated(-corner));
        window.need.left = None;
        true
    }
}
