//! What is known of windows that were put away, so that they come back the way they were.
//!
//! Only their user makes a window float that would be a tile, or the other way round. Nothing
//! about the window itself says so, and judging it once more would undo that.

use super::{Manager, Os};
use crate::geom::Rect;
use crate::shell::{CellId, WindowId};

#[derive(Debug, Clone, Copy)]
pub(super) struct Memory {
    /// Where it belongs, if it was not up to its user that it went away. Otherwise it comes to
    /// wherever they are.
    pub cell: Option<CellId>,
    /// Where it was if it was not a tile.
    pub floating: Option<Rect>,
}

impl<O: Os> Manager<O> {
    /// Notes down how a window is that is about to be dropped.
    pub(super) fn remember(&mut self, id: WindowId, keeps_cell: bool) {
        let Some((app, window)) = self.apps.get(&id).zip(self.shell.window(id)) else {
            return;
        };
        // Whether there is enough room for it may be different by then.
        let is_choice = !self.shell.is_out_of_room(id);
        let memory = Memory {
            cell: keeps_cell.then(|| window.cell()),
            floating: window.floating().filter(|_| is_choice),
        };
        self.remembered.insert(app.handle, memory);
    }
}
