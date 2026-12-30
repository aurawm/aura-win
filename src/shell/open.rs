//! Windows that open, close, or go from one cell to another.

use super::{CellId, Floating, LANDING_SPOT, Need, POP_SCALE, Shell, Spot, Window, WindowId};
use crate::geom::{Rect, Vec2};
use crate::layout::Place;

impl Shell {
    /// Where a new tile goes in a cell whose tiles share `area`: next to the one the user
    /// works in, or to the pointer if that is somewhere else.
    pub(super) fn place_for_new(&self, cell: CellId, area: Rect) -> Place<WindowId> {
        let focused = self.cells[cell].focus.last().copied();
        let beside =
            focused.filter(|id| cell == self.active_cell() && self.windows[id].floating.is_none());
        let point = self.pointer_in_cell().map(|(_, point)| point);
        let point = point.unwrap_or(area.max());
        (self.cells[cell].tree).place_for_new(beside, point, area, self.gap)
    }

    /// The cell that the pointer is over, and where in there it is.
    pub(super) fn pointer_in_cell(&self) -> Option<(CellId, Vec2)> {
        let (_, cell, point) = self.locate(self.pointer?)?;
        Some((cell, point))
    }

    /// The slot a new tile will get in a cell, and whether it will be a tab there.
    pub(super) fn slot_for_new(&self, cell: CellId) -> Option<(Rect, bool)> {
        let area = self.area_of(cell.workspace)?;
        let mut tree = self.cells[cell].tree.clone();
        tree.insert(LANDING_SPOT, &self.place_for_new(cell, area));
        tree.arrange(area, self.gap)
            .into_iter()
            .find(|(ids, _)| ids.contains(&LANDING_SPOT))
            .map(|(ids, slot)| (slot, ids.len() > 1))
    }

    /// The window that another one is to open in front of.
    fn owner_at(&self, spot: Spot) -> Option<&Window> {
        match spot {
            Spot::Over(owner) => self.windows.get(&owner),
            Spot::Share(_) => None,
        }
    }

    /// Where a floating window opens if tiles have this area.
    fn rect_of(&self, Floating { size, spot }: Floating, area: Rect) -> Rect {
        match (self.owner_at(spot), spot) {
            (Some(owner), _) => {
                let middle = owner.slot.center() - self.offset(owner.cell);
                Rect::from_center_size(middle, size)
            }
            (None, Spot::Share(share)) => {
                Rect::from_min_size(area.min() + (area.size() - size).scale(share), size)
            }
            (None, Spot::Over(_)) => Rect::from_center_size(area.center(), size),
        }
    }

    /// Adds a window to a cell, as the focused one there. The user stays where they are.
    pub fn open(&mut self, index: CellId, floating: Option<Floating>) -> WindowId {
        self.last_id += 1;
        let id = WindowId(self.last_id);
        let screen = self.workspaces[index.workspace].screen;
        let usable = self.screens.get(screen).map_or(self.dark, |s| s.usable);
        let area = self.without_margin(usable);
        let owner = floating.and_then(|floating| self.owner_at(floating.spot));
        let from_scratchpad = owner.is_some_and(|owner| owner.from_scratchpad);
        let floating = floating.map(|floating| {
            let rect = self.rect_of(floating, area);
            rect.round().moved_inside(usable)
        });
        let place = (floating.is_none()).then(|| self.place_for_new(index, area));
        let cell = &mut self.cells[index];
        if let Some(place) = place {
            cell.tree.insert(id, &place);
            // One that floats is in front of whatever is fullscreen.
            cell.fullscreen = None;
        }
        cell.promote(id);
        self.windows.insert(
            id,
            Window {
                cell: index,
                floating,
                floated: None,
                from_scratchpad,
                before: None,
                need: Need::default(),
                slot: floating.unwrap_or(usable),
                tabs: Vec::new(),
                covered: false,
                arriving: false,
                visible: true,
                leaving: false,
                opening: Some(0.0),
                closing: None,
            },
        );
        self.stack.push(id);
        self.arrange();
        id
    }

    /// Takes a window off the workspace. It stays in the simulation until its
    /// closing animation is over, which [`Shell::tick`] reports.
    pub fn close(&mut self, id: WindowId) {
        if self.is_dragging(id) {
            let in_hand = self.camera_of(id);
            self.drag = None;
            self.world.remove(LANDING_SPOT);
            self.keep_in_place(id, in_hand);
        }
        if self.resize.as_ref().is_some_and(|resize| resize.id == id) {
            self.resize = None;
        }
        self.leave(id);
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        window.closing = Some(0.0);
        window.need = Need::default();
        if let Some(body) = self.world.body_mut(id) {
            let rect = body.upright_rect();
            body.tangible = false;
            body.send_to(rect);
            body.recede(POP_SCALE);
        }
        self.tell_trees(id, Vec2::ZERO);
        self.arrange();
    }

    /// Removes a window from its cell for good. If it is the focused tile, what
    /// takes its place gets the focus as in Hyprland, and not the last one that had it:
    /// that is where the cursor is.
    pub(super) fn leave(&mut self, id: WindowId) {
        let Some(index) = self.windows.get(&id).map(|window| window.cell) else {
            return;
        };
        let is_focused = self.cells[index].focus.last() == Some(&id);
        let tiles = self.tiles(index);
        let tile = tiles.iter().find(|(shown, _)| *shown == id);
        self.detach(id);
        let middle = tile.filter(|_| is_focused).map(|(_, slot)| slot.center());
        // Nobody sees what is behind a fullscreen window.
        let Some(middle) = middle.filter(|_| self.cells[index].fullscreen.is_none()) else {
            return;
        };
        let distance = |slot: Rect| slot.distance_sq(middle);
        let next = (self.tiles(index).into_iter())
            .min_by(|(_, a), (_, b)| distance(*a).total_cmp(&distance(*b)));
        if let Some((next, _)) = next {
            self.cells[index].promote(next);
        }
    }

    /// Removes a window from its cell without forgetting about it.
    pub(super) fn detach(&mut self, id: WindowId) {
        for cell in self.cells.iter_mut() {
            cell.tree.remove(id);
            cell.focus.retain(|other| *other != id);
            cell.fullscreen.take_if(|f| f.id == id);
        }
    }

    /// Makes a window part of a cell where it can be seen once it has the focus. If it is a
    /// tile, it still needs a place in the tree.
    pub(super) fn move_to_cell(&mut self, id: WindowId, index: CellId) {
        self.detach(id);
        self.known(id).cell = index;
        self.make_way(id);
    }

    /// Ends the fullscreen of another window that would hide this one. One that floats can
    /// be in front of it instead.
    pub(super) fn make_way(&mut self, id: WindowId) -> bool {
        let window = &self.windows[&id];
        let is_tile = window.floating.is_none();
        let large = &mut self.cells[window.cell].fullscreen;
        large.take_if(|large| is_tile && large.id != id).is_some()
    }

    /// Whether another window of the same cell is fullscreen and in front of this one. Among
    /// tabs it goes from one to the other, so none of them is behind it.
    pub fn is_behind_fullscreen(&self, id: WindowId) -> bool {
        let window = &self.windows[&id];
        let place = |id| self.stack.iter().position(|other| *other == id);
        let cell = &self.cells[window.cell];
        cell.fullscreen.is_some_and(|large| match window.floating {
            Some(_) => place(id) < place(large.id),
            None => !cell.tree.tabs(id).contains(&large.id),
        })
    }
}
