//! The boundary next to a window, and what moves with it.

use super::{Axis, Node, Path, Room, Side, Tree};
use crate::geom::Rect;

/// The boundary next to a window, and what was around it when somebody took hold of it.
#[derive(Debug)]
pub struct Edge {
    /// The split it belongs to.
    pub(super) path: Path,
    ratio: f64,
    /// Length in px that `ratio` divides.
    length: f64,
    /// What else would move because it is between the window and the far end of that
    /// split, outermost first.
    kept: Vec<Kept>,
    /// The ratios of what is not where its ratio says, because somebody needs more room.
    held_up: Vec<(Path, f64)>,
    axis: Axis,
    /// Whether there was enough room for everybody along `axis`.
    is_enough: bool,
}

/// The part of a split that keeps its size.
#[derive(Debug)]
struct Kept {
    path: Path,
    child: usize,
    /// In px.
    length: f64,
}

impl<Id: Copy + PartialEq> Tree<Id> {
    /// The boundary on the given side of window `id`, to move it with
    /// [`Tree::move_edge`]. At the edge of the screen there is none, so the one on the
    /// opposite side stands in.
    pub fn edge(&self, id: Id, side: Side, area: Rect, gap: f64) -> Option<Edge> {
        let path = (self.boundary(id, side)).or_else(|| self.boundary(id, side.opposite()))?;
        let (ratio, length) = self.split_at(&path, area, gap)?;
        let to_window = self.path_to(id)?;
        let mut kept = Vec::new();
        for depth in path.len() + 1..to_window.len() {
            let (inner, child) = (to_window[..depth].to_vec(), 1 - to_window[depth]);
            if let Some((Node::Split(split), room)) = self.room_at(&inner, area, gap)
                && split.axis == side.axis()
            {
                let part = self.divide(split, room, gap)[child].area;
                kept.push(Kept {
                    path: inner,
                    child,
                    length: split.total(part),
                });
            }
        }
        Some(Edge {
            path,
            ratio,
            length: length.max(1.0),
            kept,
            held_up: self.held_up(side.axis(), area, gap),
            axis: side.axis(),
            is_enough: self.is_enough(side.axis(), area, gap),
        })
    }

    /// The boundaries along `axis` that are not where their ratios say, because somebody needs
    /// more room, and the ratios that would put them where they are.
    fn held_up(&self, axis: Axis, area: Rect, gap: f64) -> Vec<(Path, f64)> {
        let mut found = Vec::new();
        let whole = Room { area, plain: area };
        let mut left: Vec<_> = (self.root.iter())
            .map(|root| (Path::new(), root, whole))
            .collect();
        while let Some((path, node, room)) = left.pop() {
            let Node::Split(split) = node else {
                continue;
            };
            let rooms = self.divide(split, room, gap);
            let first = split.total(rooms[0].area);
            if split.axis == axis && first != split.total(split.divide(room.area, gap)[0]) {
                let ratio = first / split.length(room.area, gap).max(1.0);
                found.push((path.clone(), ratio));
            }
            for (child, room) in rooms.into_iter().enumerate() {
                let path = [path.as_slice(), &[child]].concat();
                left.push((path, &split.children[child], room));
            }
        }
        found
    }

    /// Moves a boundary `by` px from where it was at first. On the side of the window it
    /// was taken from, that changes the size of what is right next to it, and nothing
    /// that is behind.
    ///
    /// It goes no further than there is room, so that nobody has to leave because of that.
    pub fn move_edge(&mut self, edge: &Edge, by: f64, area: Rect, gap: f64) {
        self.put_edge(edge, by, area, gap);
        if !edge.is_enough || self.is_enough(edge.axis, area, gap) {
            return;
        }
        let (mut near, mut far) = (0.0, by);
        while (far - near).abs() > 1.0 {
            let middle = (near + far) * 0.5;
            self.put_edge(edge, middle, area, gap);
            match self.is_enough(edge.axis, area, gap) {
                true => near = middle,
                false => far = middle,
            }
        }
        self.put_edge(edge, near, area, gap);
    }

    fn put_edge(&mut self, edge: &Edge, by: f64, area: Rect, gap: f64) {
        // Otherwise the parts that are divided would change as well.
        for (path, ratio) in &edge.held_up {
            self.set_ratio(path, *ratio);
        }
        self.set_ratio(&edge.path, edge.ratio + by / edge.length);
        for kept in &edge.kept {
            // How large it would be if nobody needed more: that decides how small what is
            // next to the boundary may get.
            if let Some((Node::Split(split), room)) = self.room_at(&kept.path, area, gap) {
                let share = kept.length / split.length(room.plain, gap).max(1.0);
                self.set_ratio(&kept.path, [share, 1.0 - share][kept.child]);
            }
        }
    }

    /// The split whose boundary is the given side of window `id`, if that side
    /// is not the edge of the screen.
    pub(super) fn boundary(&self, id: Id, side: Side) -> Option<Path> {
        let path = self.path_to(id)?;
        let mut found = None;
        let mut node = self.root.as_ref()?;
        for (depth, &child) in path.iter().enumerate() {
            let Node::Split(split) = node else { break };
            if split.axis == side.axis() && child != side.child() {
                found = Some(depth);
            }
            node = &split.children[child];
        }
        found.map(|depth| path[..depth].to_vec())
    }

    /// The ratio of the split at `path` and the length in px it divides.
    fn split_at(&self, path: &Path, area: Rect, gap: f64) -> Option<(f64, f64)> {
        let (Node::Split(split), room) = self.room_at(path, area, gap)? else {
            return None;
        };
        let length = split.length(room.area, gap);
        let first = split.total(self.divide(split, room, gap)[0].area);
        let is_as_wanted = first == split.total(split.divide(room.area, gap)[0]);
        // If somebody needs more, the boundary is not where the ratio says.
        let ratio = if is_as_wanted {
            split.ratio
        } else {
            first / length
        };
        Some((ratio, length))
    }

    pub(super) fn set_ratio(&mut self, path: &Path, ratio: f64) {
        if let Some(Node::Split(split)) = self.node_mut(path) {
            split.ratio = ratio.clamp(0.05, 0.95);
        }
    }
}
