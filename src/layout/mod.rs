//! Tiling: a binary tree of splits in which every leaf is a slot. A slot has one
//! window in it, or several as tabs. The rules are those of Hyprland's dwindle layout
//! with `preserve_split`: a window that comes in halves the slot it meets across its
//! longer side, and that split keeps its direction from then on.
//!
//! Some windows cannot be as small as that. Then the boundaries around them give way, and if
//! that is not enough, [`Tree::misfit`] says which window should not be here.
//!
//! Like `physics`, this knows nothing about Wayland. It answers three
//! questions: where does each window go, where would a window dropped at this
//! point go, and what is next to this window.

mod edge;
mod place;
mod room;
#[cfg(test)]
mod tests;

use crate::geom::{Rect, Vec2, vec2};

pub use edge::Edge;
pub use place::{Place, Tabs, tab_index};
use room::Room;

/// Windows are not split smaller than this, in px, if there is any choice.
const MIN_SIZE: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::X,
            Side::Top | Side::Bottom => Axis::Y,
        }
    }

    /// Which child of a split along [`Side::axis`] is on this side.
    fn child(self) -> usize {
        match self {
            Side::Left | Side::Top => 0,
            Side::Right | Side::Bottom => 1,
        }
    }

    fn of_child(axis: Axis, child: usize) -> Self {
        match (axis, child) {
            (Axis::X, 0) => Side::Left,
            (Axis::X, _) => Side::Right,
            (Axis::Y, 0) => Side::Top,
            (Axis::Y, _) => Side::Bottom,
        }
    }

    fn opposite(self) -> Self {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }

    /// The half of `tile` at `point`, if it is divided across its longer side.
    fn of_half(tile: Rect, point: Vec2) -> Self {
        let center = tile.center();
        if tile.w > tile.h {
            Self::of_child(Axis::X, usize::from(point.x >= center.x))
        } else {
            Self::of_child(Axis::Y, usize::from(point.y >= center.y))
        }
    }

    pub fn direction(self) -> Vec2 {
        match self {
            Side::Left => vec2(-1.0, 0.0),
            Side::Right => vec2(1.0, 0.0),
            Side::Top => vec2(0.0, -1.0),
            Side::Bottom => vec2(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Node<Id> {
    /// The windows in a slot, in the order of their tabs. There is at least one.
    Slot(Vec<Id>),
    Split(Box<Split<Id>>),
}

#[derive(Debug, Clone, PartialEq)]
struct Split<Id> {
    axis: Axis,
    /// Share of the space the first child gets.
    ratio: f64,
    children: [Node<Id>; 2],
}

/// Which child to take at each split, starting at the root.
type Path = Vec<usize>;

#[derive(Debug, Clone, PartialEq)]
pub struct Tree<Id> {
    root: Option<Node<Id>>,
    /// Windows that cannot be smaller than this. They need not be in the tree.
    needs: Vec<(Id, Vec2)>,
    /// How much of a slot the tabs take from its windows, if there are several, in px.
    tab_height: f64,
}

impl<Id> Default for Tree<Id> {
    fn default() -> Self {
        Self {
            root: None,
            needs: Vec::new(),
            tab_height: 0.0,
        }
    }
}

impl<Id: Copy + PartialEq> Tree<Id> {
    /// Puts `id` at `place`. A place that no longer exists because the tree
    /// changed in the meantime resolves to the closest one that does.
    pub fn insert(&mut self, id: Id, place: &Place<Id>) {
        if let Some((companion, index)) = place.tab
            && let Some(tabs) = self.slot_mut(companion)
        {
            tabs.insert(index.min(tabs.len()), id);
            return;
        }
        let new = Node::Slot(vec![id]);
        let Some(mut node) = self.root.as_mut() else {
            self.root = Some(new);
            return;
        };
        for &child in &place.beside {
            match node {
                Node::Split(split) => node = &mut split.children[child],
                Node::Slot(_) => break,
            }
        }
        let old = std::mem::replace(node, Node::Slot(Vec::new()));
        let (ratio, children) = match place.side.child() {
            0 => (place.share, [new, old]),
            _ => (1.0 - place.share, [old, new]),
        };
        *node = Node::Split(Box::new(Split {
            axis: place.side.axis(),
            ratio,
            children,
        }));
    }

    /// Takes `id` out. Inserting it at the returned place undoes the removal.
    pub fn remove(&mut self, id: Id) -> Option<Place<Id>> {
        fn remove<Id: Copy + PartialEq>(node: &mut Node<Id>, id: Id) -> Option<Place<Id>> {
            let Node::Split(split) = node else {
                return None;
            };
            for child in 0..2 {
                if split.children[child].is_only(id) {
                    let share = [split.ratio, 1.0 - split.ratio][child];
                    let side = Side::of_child(split.axis, child);
                    let gone = Node::Slot(Vec::new());
                    let survivor = std::mem::replace(&mut split.children[1 - child], gone);
                    *node = survivor;
                    return Some(Place {
                        tab: None,
                        beside: Vec::new(),
                        side,
                        share,
                    });
                }
                if let Some(mut place) = remove(&mut split.children[child], id) {
                    place.beside.insert(0, child);
                    return Some(place);
                }
            }
            None
        }

        let slot = Place::half(self.path_to(id)?, Side::Right);
        if let Some(tabs) = self.slot_mut(id).filter(|tabs| tabs.len() > 1) {
            let index = tabs.iter().position(|other| *other == id)?;
            tabs.remove(index);
            return Some(Place {
                tab: Some((tabs[0], index)),
                ..slot
            });
        }
        let root = self.root.as_mut()?;
        if root.is_only(id) {
            self.root = None;
            return Some(slot);
        }
        remove(root, id)
    }

    /// Moves a window that has a slot to itself towards `side`. It changes places with
    /// the slot it shares a split with, if that is where it goes. Otherwise it leaves,
    /// and divides whatever is next to where it was once the others have taken its room.
    ///
    /// At the edge of the screen it would often stay where it is, or go somewhere else than
    /// towards `side`. So if the slot it would divide is in the same row, or the same
    /// column for left and right, it goes to that side of it, though that may not be across
    /// the longer side. And the first or last of several in a line towards the edge goes
    /// past all that is beside that line as well. It stays if there is nothing beside it.
    pub fn shift(&mut self, id: Id, side: Side, area: Rect, gap: f64) {
        let slots = self.arrange(area, gap);
        let Some((_, slot)) = slots.into_iter().find(|(ids, _)| ids.contains(&id)) else {
            return;
        };
        let to_edge = match side.axis() {
            Axis::X => slot.w,
            Axis::Y => slot.h,
        } * 0.5;
        let beyond = slot.center() + side.direction() * (to_edge + gap + 1.0);
        let at_edge = self.boundary(id, side).is_none();
        // The closest split around it that is divided the other way.
        let across = match side.axis() {
            Axis::X => [Side::Top, Side::Bottom],
            Axis::Y => [Side::Left, Side::Right],
        };
        let around = (across.into_iter())
            .filter_map(|side| self.boundary(id, side))
            .max_by_key(Vec::len);
        if at_edge && around.is_none() {
            return;
        }
        let Some(old) = self.remove(id) else { return };
        let place = match around {
            Some(beside) if at_edge && old.side == side => Place::half(beside, side),
            _ => {
                let other = self.follow(&old.beside, area, gap);
                let trades =
                    old.side == side.opposite() && matches!(other, Some((Node::Slot(_), _)));
                let place = self.place_at(beyond, area, gap, None);
                let in_line = (self.follow(&place.beside, area, gap)).is_some_and(|(_, tile)| {
                    match side.axis() {
                        Axis::X => (tile.x, tile.w) == (slot.x, slot.w),
                        Axis::Y => (tile.y, tile.h) == (slot.y, slot.h),
                    }
                });
                if trades {
                    old.outside(side)
                } else if in_line {
                    place.outside(side)
                } else {
                    place
                }
            }
        };
        self.insert(id, &place);
    }

    /// Turns the split that the slot of `id` is a half of: what was side by side is
    /// above each other then, and the other way round.
    pub fn turn(&mut self, id: Id) {
        let Some(mut path) = self.path_to(id) else {
            return;
        };
        if path.pop().is_some()
            && let Some(Node::Split(split)) = self.node_mut(&path)
        {
            split.axis = match split.axis {
                Axis::X => Axis::Y,
                Axis::Y => Axis::X,
            };
        }
    }

    /// The windows in the same slot as `id`, itself included, in the order of
    /// their tabs.
    pub fn tabs(&self, id: Id) -> &[Id] {
        fn find<Id: Copy + PartialEq>(node: &Node<Id>, id: Id) -> Option<&[Id]> {
            match node {
                Node::Slot(ids) => ids.contains(&id).then_some(ids),
                Node::Split(split) => split.children.iter().find_map(|child| find(child, id)),
            }
        }
        (self.root.as_ref())
            .and_then(|root| find(root, id))
            .unwrap_or_default()
    }

    fn slot_mut(&mut self, id: Id) -> Option<&mut Vec<Id>> {
        let path = self.path_to(id)?;
        match self.node_mut(&path)? {
            Node::Slot(ids) => Some(ids),
            Node::Split(_) => None,
        }
    }

    fn node_mut(&mut self, path: &Path) -> Option<&mut Node<Id>> {
        let mut node = self.root.as_mut()?;
        for &child in path {
            let Node::Split(split) = node else {
                return None;
            };
            node = &mut split.children[child];
        }
        Some(node)
    }

    /// What is at `path`, and where that goes when the tree fills `area`.
    fn follow(&self, path: &Path, area: Rect, gap: f64) -> Option<(&Node<Id>, Rect)> {
        let (node, room) = self.room_at(path, area, gap)?;
        Some((node, room.area))
    }

    fn room_at(&self, path: &Path, area: Rect, gap: f64) -> Option<(&Node<Id>, Room)> {
        let mut room = Room { area, plain: area };
        let mut node = self.root.as_ref()?;
        for &child in path {
            let Node::Split(split) = node else {
                return None;
            };
            room = self.divide(split, room, gap)[child];
            node = &split.children[child];
        }
        Some((node, room))
    }

    /// Where every slot goes when the tree fills `area`, and what is in it.
    pub fn arrange(&self, area: Rect, gap: f64) -> Vec<(&[Id], Rect)> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            self.arrange_part(root, Room { area, plain: area }, gap, &mut out);
        }
        out
    }

    fn arrange_part<'a>(
        &self,
        node: &'a Node<Id>,
        room: Room,
        gap: f64,
        out: &mut Vec<(&'a [Id], Rect)>,
    ) {
        match node {
            Node::Slot(ids) => out.push((ids, room.area)),
            Node::Split(split) => {
                let rooms = self.divide(split, room, gap);
                for (child, room) in split.children.iter().zip(rooms) {
                    self.arrange_part(child, room, gap, out);
                }
            }
        }
    }

    fn path_to(&self, id: Id) -> Option<Path> {
        fn find<Id: Copy + PartialEq>(node: &Node<Id>, id: Id, path: &mut Path) -> bool {
            match node {
                Node::Slot(ids) => ids.contains(&id),
                Node::Split(split) => (0..2).any(|child| {
                    path.push(child);
                    let found = find(&split.children[child], id, path);
                    if !found {
                        path.pop();
                    }
                    found
                }),
            }
        }
        let mut path = Path::new();
        find(self.root.as_ref()?, id, &mut path).then_some(path)
    }
}

impl<Id: PartialEq> Node<Id> {
    /// Whether this is a slot with nothing but `id` in it.
    fn is_only(&self, id: Id) -> bool {
        matches!(self, Node::Slot(ids) if *ids == [id])
    }
}

impl<Id> Split<Id> {
    /// The gap that is actually used: a tile too thin for a full gap gets a
    /// smaller one rather than spilling over its neighbours.
    fn gap(&self, area: Rect, gap: f64) -> f64 {
        gap.min((self.total(area) * 0.25).floor())
    }

    fn total(&self, area: Rect) -> f64 {
        match self.axis {
            Axis::X => area.w,
            Axis::Y => area.h,
        }
    }

    fn length(&self, area: Rect, gap: f64) -> f64 {
        self.total(area) - self.gap(area, gap)
    }

    fn divide(&self, area: Rect, gap: f64) -> [Rect; 2] {
        self.divide_for([Vec2::ZERO; 2], area, gap)
    }

    /// Moves the boundary as far as it takes to give both children what they need. If there
    /// is not enough for both, they share what there is in proportion.
    fn divide_for(&self, least: [Vec2; 2], area: Rect, gap: f64) -> [Rect; 2] {
        let gap = self.gap(area, gap);
        let length = self.total(area) - gap;
        let min = MIN_SIZE.min((length * 0.5).floor());
        let [a, b] = least.map(|least| match self.axis {
            Axis::X => least.x,
            Axis::Y => least.y,
        });
        let wanted = (length * self.ratio).round();
        let first = if a + b <= length {
            // Nobody gets smaller than `min`, unless the other one needs that.
            let (lowest, highest) = (min.min(length - b).max(a), (length - min).max(a));
            wanted.clamp(lowest, highest.min(length - b))
        } else {
            (length * a / (a + b)).round().clamp(min, length - min)
        };
        let second = length - first;
        match self.axis {
            Axis::X => [
                Rect::new(area.x, area.y, first, area.h),
                Rect::new(area.x + first + gap, area.y, second, area.h),
            ],
            Axis::Y => [
                Rect::new(area.x, area.y, area.w, first),
                Rect::new(area.x, area.y + first + gap, area.w, second),
            ],
        }
    }
}

/// The window next to `from` on the given side: the closest one, and among
/// equally close ones the one that is most directly beside it.
pub fn neighbor<Id: Copy + PartialEq>(windows: &[(Id, Rect)], from: Id, side: Side) -> Option<Id> {
    let (_, origin) = *windows.iter().find(|(id, _)| *id == from)?;
    let direction = side.direction();
    windows
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, rect)| {
            let ahead = (rect.center() - origin.center()).dot(direction);
            let distance = match side {
                Side::Left => origin.x - rect.max().x,
                Side::Right => rect.x - origin.max().x,
                Side::Top => origin.y - rect.max().y,
                Side::Bottom => rect.y - origin.max().y,
            };
            let overlap = match side.axis() {
                Axis::X => origin.max().y.min(rect.max().y) - origin.y.max(rect.y),
                Axis::Y => origin.max().x.min(rect.max().x) - origin.x.max(rect.x),
            };
            (ahead > 0.0 && overlap > 0.0).then_some((*id, distance.max(0.0), overlap))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
        .map(|(id, _, _)| id)
}
