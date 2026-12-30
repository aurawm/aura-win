//! What is around the contents of a window: its border, and the bar with its tabs.

use super::{CellId, Shell, WindowId};
use crate::config::FullscreenKind;
use crate::geom::{Rect, Vec2, vec2};

impl Shell {
    /// Where the contents of a window belong on screen.
    pub fn contents(&self, id: WindowId) -> Option<Rect> {
        self.contents_of(id, self.windows.get(&id)?.slot)
    }

    /// The same, but where they are while its cell is shown.
    pub fn contents_in_cell(&self, id: WindowId) -> Option<Rect> {
        self.contents_of(id, self.place_in_cell(id))
    }

    fn contents_of(&self, id: WindowId, slot: Rect) -> Option<Rect> {
        let window = self.windows.get(&id)?;
        Some(match self.covers_screen(id) {
            true => slot,
            false => self.inside(slot, !window.tabs.is_empty()),
        })
    }

    /// The part of its contents that can be seen, and where on the screens, unless they are
    /// shown smaller than they are.
    pub fn contents_in_view(&self, id: WindowId) -> Option<Rect> {
        let window = self.windows.get(&id)?;
        let screen = self.screens.get(self.screen_of(id)?)?;
        let camera = self.lies_at(screen.workspace);
        let is_here = !window.covered && window.cell == self.view(screen.workspace);
        let contents = self
            .contents(id)
            .filter(|_| is_here && camera.is_life_size())?;
        camera.show_rect(contents).round().within(screen.area)
    }

    /// Where those of a new window will belong, so that the client can draw at the right
    /// size before it is shown. Only a floating window that is not fullscreen may choose
    /// for itself, and gets none.
    pub fn contents_for_new(
        &self,
        cell: CellId,
        floats: bool,
        fullscreen: Option<FullscreenKind>,
    ) -> Option<Rect> {
        let index = self.workspaces[cell.workspace].screen;
        let screen = self.screens.get(index)?;
        let tile = (!floats).then(|| self.slot_for_new(cell)).flatten();
        match fullscreen {
            Some(FullscreenKind::Real) => Some(screen.area),
            Some(FullscreenKind::Pseudo) => {
                let has_tabs = tile.is_some_and(|(_, has_tabs)| has_tabs);
                Some(self.inside(self.tiling_area(index), has_tabs))
            }
            None => tile.map(|(slot, has_tabs)| self.inside(slot, has_tabs)),
        }
    }

    /// The part of a screen that windows of a workspace can use for their contents.
    pub fn room_on(&self, workspace: usize) -> Option<Rect> {
        let screen = self.screens.get(self.workspaces[workspace].screen)?;
        Some(self.inside(screen.usable, false))
    }

    /// Size of a window including the border around `contents`.
    pub fn with_border(&self, contents: Vec2) -> Vec2 {
        contents + vec2(self.border, self.border) * 2.0
    }

    /// How much room a window leaves for tabs, below the border.
    pub fn tab_height(&self, id: WindowId) -> f64 {
        let window = self.windows.get(&id).filter(|w| !w.tabs.is_empty());
        window.map_or(0.0, |window| self.tab_height_in(window.slot))
    }

    /// Where the tabs above a window belong that can be seen, if there are any.
    pub fn tab_bar(&self, id: WindowId) -> Option<Rect> {
        let is_visible = self.windows.get(&id)?.visible;
        self.tab_bar_beside_screen(id).filter(|_| is_visible)
    }

    /// The same for a window in another cell, wherever that lies.
    pub fn tab_bar_beside_screen(&self, id: WindowId) -> Option<Rect> {
        let window = self.windows.get(&id).filter(|window| !window.covered)?;
        let height = self.tab_height(id);
        let is_there = height > 0.0 && !self.covers_screen(id);
        let inside = window.slot.inset(self.border);
        is_there.then(|| Rect::new(inside.x, inside.y, inside.w, height))
    }

    fn tab_height_in(&self, slot: Rect) -> f64 {
        // Something has to be left for the window.
        self.tab_height.min((slot.h * 0.4).floor())
    }

    /// The part of a slot that is left for the client.
    fn inside(&self, slot: Rect, has_tabs: bool) -> Rect {
        let mut inside = slot.inset(self.border);
        if has_tabs {
            let tabs = self.tab_height_in(slot);
            inside.y += tabs;
            inside.h -= tabs;
        }
        inside
    }
}
