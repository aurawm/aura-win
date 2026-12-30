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

use crate::geom::{Rect, Vec2, vec2};

/// Windows are not split smaller than this, in px, if there is any choice.
const MIN_SIZE: f64 = 48.0;
/// Nobody has to give up so much that less than this is left, in px, only because another
/// window needs room.
const COMFORT: Vec2 = vec2(240.0, 160.0);
/// The middle of a slot is this far from all of its edges, as a fraction of its size. A
/// window that is dropped there can become a tab.
const TAB_ZONE: f64 = 0.3;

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

/// A spot a window can be put into.
#[derive(Debug, Clone, PartialEq)]
pub struct Place<Id> {
    /// The window whose slot it shares, and its position among the tabs there.
    /// If that window is gone the rest applies.
    tab: Option<(Id, usize)>,
    /// The slot or group of slots that makes room.
    beside: Path,
    side: Side,
    /// Share of the space the new window gets.
    share: f64,
}

impl<Id: Copy> Place<Id> {
    /// Half of what is at `path`.
    fn half(path: Path, side: Side) -> Self {
        Self {
            tab: None,
            beside: path,
            side,
            share: 0.5,
        }
    }

    /// The window it shares a slot with.
    pub fn companion(&self) -> Option<Id> {
        self.tab.map(|(id, _)| id)
    }

    /// Next to the slot instead of in it.
    pub fn outside(self, side: Side) -> Self {
        Self::half(self.beside, side)
    }
}

/// The boundary next to a window, and what was around it when somebody took hold of it.
#[derive(Debug)]
pub struct Edge {
    /// The split it belongs to.
    path: Path,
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

/// What it takes to put a window into a slot that is taken.
#[derive(Debug, Clone, Copy)]
pub struct Tabs<Id> {
    /// How much of a slot, from the top, the tabs take up, in px.
    pub height: f64,
    /// A window that has tabs already because the new one is about to join it.
    pub offered: Option<Id>,
    /// A window that may be all that is left of the tabs the new one comes from. It
    /// can go back there.
    pub home: Option<Id>,
    /// A window without tabs that takes in another one all the same, because somebody
    /// has waited for that.
    pub open: Option<Id>,
}

impl<Id: Copy + PartialEq> Tabs<Id> {
    /// The part of a slot that belongs to the tabs.
    fn height_in(&self, ids: &[Id], slot: Rect) -> f64 {
        let has_tabs = ids.len() > 1 || self.offered.is_some_and(|id| ids.contains(&id));
        if has_tabs {
            self.height.min(slot.h)
        } else {
            0.0
        }
    }

    /// Whether a window dropped at `point` in a slot becomes a tab there. One that is
    /// alone in its slot is usually divided instead.
    fn invite(&self, ids: &[Id], slot: Rect, point: Vec2) -> bool {
        let takes_in = |id: Option<Id>| id.is_some_and(|id| ids.contains(&id));
        (ids.len() > 1 || takes_in(self.home) || takes_in(self.open))
            && self.is_middle(ids, slot, point)
    }

    /// Whether `point` is in the middle of a slot.
    fn is_middle(&self, ids: &[Id], slot: Rect, point: Vec2) -> bool {
        // Tabs that are only offered do not count. If they moved the middle of the
        // slot the cursor might not be in it any more, the offer would be taken back,
        // and that would put the cursor into the middle again.
        let there = Self {
            offered: None,
            ..*self
        };
        let head = there.height_in(ids, slot);
        let uv = Rect::new(slot.x, slot.y + head, slot.w, slot.h - head).uv_of(point);
        [uv.x, 1.0 - uv.x, uv.y, 1.0 - uv.y]
            .iter()
            .all(|distance| *distance > TAB_ZONE)
    }
}

/// Which of `count` tabs along the top of `slot` is at `x`.
pub fn tab_index(slot: Rect, count: usize, x: f64) -> usize {
    let along = (x - slot.x) / slot.w.max(1.0) * count as f64;
    (along.max(0.0) as usize).min(count.saturating_sub(1))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tree<Id> {
    root: Option<Node<Id>>,
    /// Windows that cannot be smaller than this. They need not be in the tree.
    needs: Vec<(Id, Vec2)>,
    /// How much of a slot the tabs take from its windows, if there are several, in px.
    tab_height: f64,
}

/// A part of the screen.
#[derive(Debug, Clone, Copy)]
struct Room {
    /// What is there for some part of the tree.
    area: Rect,
    /// What would be if every window was content with any size.
    plain: Rect,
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

    // --- windows that need room --------------------------------------------

    /// From now on `id` gets at least this much room, if there is any way. Zero for one that
    /// is content with any size.
    pub fn set_need(&mut self, id: Id, need: Vec2) {
        self.needs.retain(|(other, _)| *other != id);
        if need != Vec2::ZERO {
            self.needs.push((id, need));
        }
    }

    pub fn set_tab_height(&mut self, height: f64) {
        self.tab_height = height;
    }

    /// What the windows of a slot need, together with their tabs.
    fn need(&self, ids: &[Id]) -> Vec2 {
        let needs = self.needs.iter().filter(|(id, _)| ids.contains(id));
        let need = needs.fold(Vec2::ZERO, |all, (_, need)| all.max(*need));
        match need.y > 0.0 {
            true => need + vec2(0.0, self.tabs_of(ids)),
            false => need,
        }
    }

    fn tabs_of(&self, ids: &[Id]) -> f64 {
        if ids.len() > 1 { self.tab_height } else { 0.0 }
    }

    /// How small a part of the tree can be that would be at `plain` otherwise.
    fn least(&self, node: &Node<Id>, plain: Rect, gap: f64) -> Vec2 {
        let split = match node {
            Node::Slot(ids) => return plain.size().min(COMFORT).max(self.need(ids)),
            Node::Split(split) => split,
        };
        // The gap may be smaller at `plain`, but not wherever it will be in the end.
        let [a, b] = self.least_of(split, plain, gap);
        match split.axis {
            Axis::X => vec2(a.x + gap + b.x, a.y.max(b.y)),
            Axis::Y => vec2(a.x.max(b.x), a.y + gap + b.y),
        }
    }

    fn least_of(&self, split: &Split<Id>, plain: Rect, gap: f64) -> [Vec2; 2] {
        let parts = split.divide(plain, gap);
        [0, 1].map(|child| self.least(&split.children[child], parts[child], gap))
    }

    fn divide(&self, split: &Split<Id>, room: Room, gap: f64) -> [Room; 2] {
        let plain = split.divide(room.plain, gap);
        let areas = match self.needs.is_empty() {
            true => split.divide(room.area, gap),
            false => split.divide_for(self.least_of(split, room.plain, gap), room.area, gap),
        };
        [0, 1].map(|child| Room {
            area: areas[child],
            plain: plain[child],
        })
    }

    fn is_enough(&self, axis: Axis, area: Rect, gap: f64) -> bool {
        let Some(root) = self.root.as_ref().filter(|_| !self.needs.is_empty()) else {
            return true;
        };
        let least = self.least(root, area, gap);
        match axis {
            Axis::X => least.x <= area.w,
            Axis::Y => least.y <= area.h,
        }
    }

    /// If there is not enough room for all, the window whose slot is furthest from what it
    /// needs. The others have a better chance without it.
    pub fn misfit(&self, area: Rect, gap: f64) -> Option<Id> {
        let axes = [Axis::X, Axis::Y];
        if axes.into_iter().all(|axis| self.is_enough(axis, area, gap)) {
            return None;
        }
        let content = Self {
            root: self.root.clone(),
            ..Self::default()
        };
        let lack = |(ids, slot): (&[Id], Rect)| {
            let needs = self.needs.iter().filter(|(id, _)| ids.contains(id));
            let height = (slot.h - self.tabs_of(ids)).max(1.0);
            let lacks = needs.map(|(id, need)| (*id, (need.x / slot.w).max(need.y / height)));
            lacks.max_by(|a, b| a.1.total_cmp(&b.1))
        };
        let slots = content.arrange(area, gap);
        let worst = (slots.into_iter().filter_map(lack)).max_by(|a, b| a.1.total_cmp(&b.1));
        worst.map(|(id, _)| id)
    }

    /// The way to the slot closest to `point`.
    fn path_at(&self, point: Vec2, area: Rect, gap: f64) -> Path {
        let mut path = Path::new();
        let mut room = Room { area, plain: area };
        let mut node = self.root.as_ref();
        while let Some(Node::Split(split)) = node {
            let rooms = self.divide(split, room, gap);
            let areas = rooms.map(|room| room.area);
            let middle = (areas[0].max() + areas[1].min()) * 0.5;
            let child = usize::from(match split.axis {
                Axis::X => point.x > middle.x,
                Axis::Y => point.y > middle.y,
            });
            path.push(child);
            room = rooms[child];
            node = Some(&split.children[child]);
        }
        path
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

    /// Where a new window goes: into the slot of `beside`, or else the one closest to
    /// `point`. It gets the half of it that `point` is in, or on the side of. If there
    /// are tabs in that slot, it becomes one of them.
    pub fn place_for_new(
        &self,
        beside: Option<Id>,
        point: Vec2,
        area: Rect,
        gap: f64,
    ) -> Place<Id> {
        let path = beside
            .and_then(|id| self.path_to(id))
            .unwrap_or_else(|| self.path_at(point, area, gap));
        if let Some((Node::Slot(ids), _)) = self.follow(&path, area, gap)
            && let [_, .., last] = ids.as_slice()
            && let neighbour = beside.filter(|id| ids.contains(id)).unwrap_or(*last)
            && let Some(place) = self.place_among(neighbour)
        {
            return place;
        }
        self.half_of(path, point, area, gap)
    }

    /// The half at `point` of the slot at `path`.
    fn half_of(&self, path: Path, point: Vec2, area: Rect, gap: f64) -> Place<Id> {
        let tile = self.follow(&path, area, gap).map_or(area, |(_, tile)| tile);
        Place::half(path, Side::of_half(tile, point))
    }

    /// The place right after `id` among the tabs in its slot.
    pub fn place_among(&self, id: Id) -> Option<Place<Id>> {
        let index = self.tabs(id).iter().position(|other| *other == id)?;
        Some(Place {
            tab: Some((id, index + 1)),
            ..Place::half(self.path_to(id)?, Side::Right)
        })
    }

    /// The place among the tabs that are at `point`, if there are any.
    pub fn place_among_tabs_at(
        &self,
        point: Vec2,
        area: Rect,
        gap: f64,
        tabs: Tabs<Id>,
    ) -> Option<Place<Id>> {
        let slots = self.arrange(area, gap);
        let (ids, slot) = (slots.into_iter()).find(|(_, slot)| slot.contains(point))?;
        if point.y - slot.y >= tabs.height_in(ids, slot) {
            return None;
        }
        // It will have a tab as well, and that should be at the cursor.
        let index = tab_index(slot, ids.len() + 1, point.x);
        Some(Place {
            tab: Some((ids[0], index)),
            ..self.place_among(ids[0])?
        })
    }

    /// The window that has the slot at `point` to itself, if that is in the middle of it.
    pub fn alone_at(&self, point: Vec2, area: Rect, gap: f64, tabs: Tabs<Id>) -> Option<Id> {
        let path = self.path_at(point, area, gap);
        match self.follow(&path, area, gap)? {
            (Node::Slot(ids), slot) if ids.len() == 1 => {
                tabs.is_middle(ids, slot, point).then_some(ids[0])
            }
            _ => None,
        }
    }

    /// Where a window dropped at `point` goes: into the half under the cursor of the
    /// slot that is closest to it. In the middle of a slot with tabs it becomes one of
    /// them, if `tabs` allows for that.
    pub fn place_at(&self, point: Vec2, area: Rect, gap: f64, tabs: Option<Tabs<Id>>) -> Place<Id> {
        let path = self.path_at(point, area, gap);
        if let Some(tabs) = tabs
            && let Some((Node::Slot(ids), slot)) = self.follow(&path, area, gap)
            && tabs.invite(ids, slot, point)
            && let Some(place) = ids.last().and_then(|last| self.place_among(*last))
        {
            return place;
        }
        self.half_of(path, point, area, gap)
    }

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
    fn boundary(&self, id: Id, side: Side) -> Option<Path> {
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

    fn set_ratio(&mut self, path: &Path, ratio: f64) {
        if let Some(Node::Split(split)) = self.node_mut(path) {
            split.ratio = ratio.clamp(0.05, 0.95);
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

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(10.0, 40.0, 1580.0, 850.0);
    const GAP: f64 = 10.0;

    impl<Id: Copy + PartialEq> Tree<Id> {
        pub fn contains(&self, id: Id) -> bool {
            self.path_to(id).is_some()
        }
    }

    fn rect_of(tree: &Tree<u32>, id: u32) -> Rect {
        let windows = tree.arrange(AREA, GAP);
        let slot = windows.iter().find(|(ids, _)| ids.contains(&id));
        slot.unwrap().1
    }

    const TABS: Tabs<u32> = Tabs {
        height: 28.0,
        offered: None,
        home: None,
        open: None,
    };

    fn grown(count: u32) -> Tree<u32> {
        let mut tree = Tree::default();
        for id in 0..count {
            let place = tree.place_for_new(id.checked_sub(1), AREA.max(), AREA, GAP);
            tree.insert(id, &place);
        }
        tree
    }

    fn assert_tiles(tree: &Tree<u32>) {
        let windows = tree.arrange(AREA, GAP);
        for (i, (_, a)) in windows.iter().enumerate() {
            assert!(a.x >= AREA.x && a.y >= AREA.y);
            assert!(a.max().x <= AREA.max().x && a.max().y <= AREA.max().y);
            assert_eq!(*a, a.round(), "tiles are aligned to whole pixels");
            for (_, b) in &windows[i + 1..] {
                let apart_x = (b.x - a.max().x).max(a.x - b.max().x);
                let apart_y = (b.y - a.max().y).max(a.y - b.max().y);
                let roomy = [a, b].iter().all(|r| r.w.min(r.h) >= 2.0 * GAP);
                let expected = if roomy { GAP } else { 0.0 };
                assert!(apart_x.max(apart_y) >= expected, "{a:?} touches {b:?}");
            }
        }
    }

    fn random(seed: &mut u64) -> f64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 11) as f64 / (1_u64 << 53) as f64
    }

    #[test]
    fn one_window_fills_the_screen_and_more_spiral_inwards() {
        assert_eq!(rect_of(&grown(1), 0), AREA);
        let tree = grown(3);
        assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 785.0, 850.0));
        assert_eq!(rect_of(&tree, 1), Rect::new(805.0, 40.0, 785.0, 420.0));
        assert_eq!(rect_of(&tree, 2), Rect::new(805.0, 470.0, 785.0, 420.0));
    }

    #[test]
    fn windows_never_overlap_and_land_under_the_cursor() {
        let mut seed = 42;
        let mut tree = grown(1);
        let mut ids = vec![0];
        for id in 1..400 {
            if ids.len() > 7 {
                let victim = ids.swap_remove((random(&mut seed) * ids.len() as f64) as usize);
                let before = tree.clone();
                let place = tree.remove(victim).unwrap();
                assert!(!tree.contains(victim));
                assert_tiles(&tree);

                let mut undone = tree.clone();
                undone.insert(victim, &place);
                assert_eq!(
                    before.arrange(AREA, GAP),
                    undone.arrange(AREA, GAP),
                    "a window can be put back exactly where it was"
                );
            }
            let point = AREA.at(vec2(random(&mut seed), random(&mut seed)));
            let tabs = (random(&mut seed) < 0.5).then_some(TABS);
            let place = tree.place_at(point, AREA, GAP, tabs);
            assert!(tabs.is_some() || place.companion().is_none());
            tree.insert(id, &place);
            ids.push(id);
            assert_tiles(&tree);
            let miss = rect_of(&tree, id).distance_sq(point).sqrt();
            assert!(miss <= GAP, "dropped at {point:?}, landed {miss}px away");
        }
    }

    #[test]
    fn a_window_gets_the_half_that_the_cursor_is_in() {
        // 0 on the left, 1 above 2 on the right.
        let tree = grown(3);
        for opened in [false, true] {
            // How 9 and the one that was there are arranged then.
            let halves = |id: u32, x: f64, y: f64| {
                let point = rect_of(&tree, id).at(vec2(x, y));
                let place = match opened {
                    // The cursor is over some other window, which does not matter.
                    true => tree.place_for_new(Some(id), point, AREA, GAP),
                    false => tree.place_at(point, AREA, GAP, Some(TABS)),
                };
                let mut tree = tree.clone();
                tree.insert(9, &place);
                assert_tiles(&tree);
                let (new, old) = (rect_of(&tree, 9), rect_of(&tree, id));
                (new.x.total_cmp(&old.x), new.y.total_cmp(&old.y))
            };
            use std::cmp::Ordering::{Equal, Greater, Less};
            // One that is higher than wide is always cut across its height, however
            // close to another edge the cursor is.
            for x in [0.01, 0.5, 0.99] {
                assert_eq!(halves(0, x, 0.05), (Equal, Less));
                assert_eq!(halves(0, x, 0.45), (Equal, Less));
                assert_eq!(halves(0, x, 0.55), (Equal, Greater));
            }
            for y in [0.01, 0.5, 0.99] {
                assert_eq!(halves(1, 0.05, y), (Less, Equal));
                assert_eq!(halves(1, 0.45, y), (Less, Equal));
                assert_eq!(halves(1, 0.55, y), (Greater, Equal));
            }
        }
    }

    #[test]
    fn a_window_without_a_focused_one_opens_where_the_cursor_is() {
        let tree = grown(3);
        for (id, rect) in [0, 1, 2].map(|id| (id, rect_of(&tree, id))) {
            let place = tree.place_for_new(None, rect.at(vec2(0.2, 0.2)), AREA, GAP);
            let mut tree = tree.clone();
            tree.insert(9, &place);
            assert_eq!(rect_of(&tree, 9).min(), rect.min(), "in place of {id}");
        }
        // Next to it if it is somewhere else.
        let place = tree.place_for_new(None, vec2(5000.0, 60.0), AREA, GAP);
        let mut tree = tree;
        tree.insert(9, &place);
        assert_eq!(rect_of(&tree, 9).max().x, AREA.max().x);
        assert_eq!(rect_of(&tree, 9).y, AREA.y);
    }

    /// The windows from left to right in each row, going by where they start.
    fn rows(tree: &Tree<u32>) -> Vec<Vec<u32>> {
        let mut rows = std::collections::BTreeMap::<i64, Vec<(i64, u32)>>::new();
        for (ids, rect) in tree.arrange(AREA, GAP) {
            let row = rows.entry(rect.y as i64).or_default();
            row.push((rect.x as i64, ids[0]));
        }
        let sorted = |mut row: Vec<(i64, u32)>| {
            row.sort_unstable();
            row.into_iter().map(|(_, id)| id).collect()
        };
        rows.into_values().map(sorted).collect()
    }

    #[test]
    fn a_window_moves_past_its_neighbour_or_into_the_next_split() {
        let after = |id: u32, sides: &[Side]| {
            let mut tree = grown(3);
            for side in sides {
                tree.shift(id, *side, AREA, GAP);
                assert_tiles(&tree);
            }
            rows(&tree)
        };
        use Side::{Bottom, Left, Right, Top};
        assert_eq!(after(2, &[]), [vec![0, 1], vec![2]]);
        // What it shares a split with goes the other way.
        assert_eq!(after(2, &[Top]), [vec![0, 2], vec![1]]);
        assert_eq!(after(2, &[Top, Bottom]), [vec![0, 1], vec![2]]);
        // It divides what is next to it, and comes back the same way.
        assert_eq!(after(2, &[Left]), [vec![0, 1], vec![2]]);
        let mut tree = grown(3);
        tree.shift(2, Left, AREA, GAP);
        assert_eq!(rect_of(&tree, 2), Rect::new(10.0, 470.0, 785.0, 420.0));
        assert_eq!(rect_of(&tree, 1).h, AREA.h, "it has the side to itself");
        tree.shift(2, Right, AREA, GAP);
        assert_eq!(tree, grown(3));
        // The others take its room first, and then make way where it has gone.
        assert_eq!(after(0, &[Right]), [vec![1, 0], vec![2]]);
        assert_eq!(after(0, &[Right, Bottom]), [vec![1], vec![2, 0]]);
        // At the edge it goes beside what is above or below it, and then stays there.
        assert_eq!(after(1, &[Right]), [[0, 2, 1]]);
        assert_eq!(after(1, &[Right, Right]), [[0, 2, 1]]);
        assert_eq!(after(2, &[Right]), [[0, 1, 2]]);

        let mut alone = grown(1);
        alone.shift(0, Left, AREA, GAP);
        assert_eq!(alone, grown(1));
    }

    #[test]
    fn a_window_goes_above_or_below_the_one_beside_it() {
        use Side::{Bottom, Left, Right, Top};
        for (id, side, expected) in [
            (0, Top, [[0], [1]]),
            (0, Bottom, [[1], [0]]),
            (1, Top, [[1], [0]]),
            (1, Bottom, [[0], [1]]),
        ] {
            let mut tree = grown(2);
            tree.shift(id, side, AREA, GAP);
            assert_tiles(&tree);
            assert_eq!(rows(&tree), expected, "{id} to {side:?}");
            let stacked = tree.clone();
            tree.shift(id, side, AREA, GAP);
            assert_eq!(tree, stacked, "there is nothing beyond the edge");
            // The other two sides put them next to each other again.
            tree.shift(id, Left, AREA, GAP);
            assert_eq!(rows(&tree), [[id, 1 - id]]);
            tree.shift(id, Right, AREA, GAP);
            assert_eq!(rows(&tree), [[1 - id, id]]);
        }

        // Only the split around the window turns.
        let mut tree = grown(3);
        tree.turn(2);
        assert_eq!(rows(&tree), [[0, 1, 2]]);
        tree.shift(1, Bottom, AREA, GAP);
        assert_eq!(rows(&tree), [vec![0, 2], vec![1]]);
        assert_eq!(rect_of(&tree, 0).h, AREA.h);
    }

    #[test]
    fn a_window_at_the_end_of_a_stack_goes_past_what_is_beside_it() {
        use Side::{Bottom, Left, Right, Top};
        // 0 on the left, 1 above 2 on the right.
        for (id, side, expected) in [
            (1, Top, [vec![1], vec![0, 2]]),
            (2, Bottom, [vec![0, 1], vec![2]]),
        ] {
            let mut tree = grown(3);
            tree.shift(id, side, AREA, GAP);
            assert_tiles(&tree);
            assert_eq!(rows(&tree), expected, "{id} to {side:?}");
            assert_eq!(rect_of(&tree, id).w, AREA.w);
            // Now there is nothing left to go past, and it keeps the size it has.
            tree.set_ratio(&Path::new(), 0.3);
            let done = tree.clone();
            tree.shift(id, side, AREA, GAP);
            assert_eq!(tree, done);
        }

        // One row at a time: 2 and 3 are next to each other below 1.
        let mut tree = grown(4);
        assert_eq!(rows(&tree), [vec![0, 1], vec![2, 3]]);
        tree.shift(3, Bottom, AREA, GAP);
        assert_eq!(rect_of(&tree, 3).w, rect_of(&tree, 1).w);
        tree.shift(3, Bottom, AREA, GAP);
        assert_eq!(rect_of(&tree, 3).w, AREA.w);
        assert_eq!(rect_of(&tree, 3).max(), AREA.max());

        // The same to the left and right: 2 next to 0 above, and 1 below.
        let mut start = grown(2);
        start.turn(0);
        let place = start.place_at(AREA.min(), AREA, GAP, None);
        start.insert(2, &place);
        assert_eq!(rows(&start), [vec![2, 0], vec![1]]);
        for (id, side, expected) in [
            (2, Left, [vec![2, 0], vec![1]]),
            (0, Right, [vec![2, 0], vec![1]]),
        ] {
            let mut tree = start.clone();
            tree.shift(id, side, AREA, GAP);
            assert_tiles(&tree);
            assert_eq!(rows(&tree), expected, "{id} to {side:?}");
            assert_eq!(rect_of(&tree, id).h, AREA.h);
            assert_eq!(rect_of(&tree, 1).w, rect_of(&tree, 2 - id).w);
            let done = tree.clone();
            tree.shift(id, side, AREA, GAP);
            assert_eq!(tree, done);
        }
    }

    #[test]
    fn every_side_leads_to_the_edge_of_the_screen_without_detours() {
        /// Every way to divide the screen among `ids`, in this order.
        fn trees(ids: &[u32], ratio: f64) -> Vec<Node<u32>> {
            if let [id] = ids {
                return vec![Node::Slot(vec![*id])];
            }
            let mut out = Vec::new();
            for cut in 1..ids.len() {
                for first in trees(&ids[..cut], ratio) {
                    for second in trees(&ids[cut..], ratio) {
                        for axis in [Axis::X, Axis::Y] {
                            let children = [first.clone(), second.clone()];
                            out.push(Node::Split(Box::new(Split {
                                axis,
                                ratio,
                                children,
                            })));
                        }
                    }
                }
            }
            out
        }

        let ids = [0, 1, 2, 3, 4];
        for ratio in [0.5, 0.3, 0.7] {
            for root in (2..=ids.len()).flat_map(|count| trees(&ids[..count], ratio)) {
                let start = Tree {
                    root: Some(root),
                    ..Tree::default()
                };
                let count = start.arrange(AREA, GAP).len();
                let sides = [Side::Left, Side::Right, Side::Top, Side::Bottom];
                for (id, side) in (ids[..count].iter()).flat_map(|id| sides.map(|side| (*id, side)))
                {
                    // Where it is along the way it goes, and how large the other way.
                    let measure = |rect: Rect| match side.axis() {
                        Axis::X => ((rect.x, rect.max().x), rect.h),
                        Axis::Y => ((rect.y, rect.max().y), rect.w),
                    };
                    let mut tree = start.clone();
                    for press in 0.. {
                        let (before, was) = (tree.clone(), measure(rect_of(&tree, id)));
                        tree.shift(id, side, AREA, GAP);
                        assert_tiles(&tree);
                        if tree == before {
                            break;
                        }
                        let is = measure(rect_of(&tree, id));
                        assert!(
                            is.0 != was.0 || is.1 > was.1,
                            "{id} to {side:?} in {before:?}"
                        );
                        // It divides each of the others at most once, and then passes it.
                        assert!(press < 2 * count, "{id} to {side:?} in {start:?}");
                    }
                    let (is, all) = (measure(rect_of(&tree, id)), measure(AREA));
                    let at_edge = match side.child() {
                        0 => is.0.0 == all.0.0,
                        _ => is.0.1 == all.0.1,
                    };
                    assert!(at_edge && is.1 == all.1, "{id} to {side:?} in {start:?}");
                }
            }
        }
    }

    #[test]
    fn a_split_keeps_the_direction_it_was_given() {
        let mut tree = grown(2);
        tree.turn(0);
        assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 1580.0, 420.0));
        assert_eq!(rect_of(&tree, 1), Rect::new(10.0, 470.0, 1580.0, 420.0));
        // Also when the two change places.
        tree.shift(0, Side::Bottom, AREA, GAP);
        assert_eq!(rows(&tree), [[1], [0]]);

        // Only the split around the window turns.
        let mut tree = grown(3);
        tree.turn(2);
        assert_eq!(rows(&tree), [[0, 1, 2]]);
        tree.remove(0);
        assert_eq!(rows(&tree), [[1, 2]]);
        tree.turn(2);
        assert_eq!(rows(&tree), [[1], [2]], "though the screen is wide");

        let mut alone = grown(1);
        alone.turn(0);
        assert_eq!(alone, grown(1));
    }

    #[test]
    fn a_small_window_gets_past_a_large_one() {
        let mut tree = grown(2);
        tree.set_ratio(&Path::new(), 0.2);
        tree.shift(0, Side::Right, AREA, GAP);
        assert_eq!(rows(&tree), [[1, 0]]);
        assert_eq!(rect_of(&tree, 0).w, rect_of(&tree, 1).w);
    }

    #[test]
    fn a_stale_place_still_inserts_the_window() {
        let mut tree = grown(5);
        let place = tree.remove(4).unwrap();
        tree.remove(3);
        tree.remove(2);
        tree.insert(4, &place);
        assert!(tree.contains(4));
        assert_tiles(&tree);
    }

    #[test]
    fn neighbors_are_found_by_what_is_on_screen() {
        let tree = grown(3);
        let slots = tree.arrange(AREA, GAP);
        let windows: Vec<_> = slots.iter().map(|(ids, rect)| (ids[0], *rect)).collect();
        assert_eq!(neighbor(&windows, 2, Side::Left), Some(0));
        assert_eq!(neighbor(&windows, 2, Side::Top), Some(1));
        assert_eq!(neighbor(&windows, 1, Side::Bottom), Some(2));
        assert_eq!(neighbor(&windows, 1, Side::Right), None);
        assert_eq!(neighbor(&windows, 0, Side::Top), None);
    }

    #[test]
    fn a_boundary_can_be_dragged_from_either_side() {
        let tree = grown(3);
        assert!(tree.edge(0, Side::Top, AREA, GAP).is_none());
        // On the right there is only the screen, so the left one stands in.
        for (id, side) in [(0, Side::Right), (2, Side::Left), (1, Side::Right)] {
            let mut tree = tree.clone();
            let edge = tree.edge(id, side, AREA, GAP).unwrap();
            for by in [-300.0, 40.0, 100.0] {
                tree.move_edge(&edge, by, AREA, GAP);
                assert_eq!(rect_of(&tree, 0).w, 785.0 + by);
                assert_eq!(rect_of(&tree, 2).w, 785.0 - by);
            }
        }
    }

    #[test]
    fn only_the_edge_in_the_hand_moves() {
        // 0 and 1 share the left side, next to each other, and 2 has the right one.
        let mut tree = grown(2);
        let place = tree.place_at(vec2(20.0, 50.0), AREA, GAP, None);
        tree.insert(2, &place);
        tree.turn(2);
        assert_eq!(rows(&tree), [[2, 0, 1]]);
        let before = [2, 0, 1].map(|id| rect_of(&tree, id));

        let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
        for by in [120.0, -90.0, 33.0] {
            tree.move_edge(&edge, by, AREA, GAP);
            assert_eq!(rect_of(&tree, 2), before[0], "it is behind the window");
            assert_eq!(rect_of(&tree, 0).x, before[1].x);
            assert_eq!(rect_of(&tree, 0).w, before[1].w + by);
            assert_eq!(rect_of(&tree, 1).max(), before[2].max());
            assert_tiles(&tree);
        }
        // Far beyond what there is room for.
        for by in [-5000.0, 5000.0] {
            tree.move_edge(&edge, by, AREA, GAP);
            assert_tiles(&tree);
        }
        tree.move_edge(&edge, 0.0, AREA, GAP);
        assert_eq!([2, 0, 1].map(|id| rect_of(&tree, id)), before);
    }

    /// 0 on the left, and on the right 1 with two more as tabs.
    fn with_tabs() -> Tree<u32> {
        let mut tree = grown(2);
        for id in [2, 3] {
            let place = tree.place_among(id - 1).unwrap();
            tree.insert(id, &place);
        }
        tree
    }

    #[test]
    fn a_window_dropped_on_the_middle_of_tabs_becomes_one_of_them() {
        let tree = with_tabs();
        let slot = rect_of(&tree, 1);
        let tabs = |tree: &Tree<u32>, point: Vec2, tabs| {
            let mut tree = tree.clone();
            let place = tree.place_at(point, AREA, GAP, tabs);
            tree.insert(9, &place);
            assert_tiles(&tree);
            tree.tabs(9).to_vec()
        };
        assert_eq!(tabs(&tree, slot.center(), Some(TABS)), [1, 2, 3, 9]);
        assert_eq!(
            tabs(&tree, slot.center(), None),
            [9],
            "only if that was wanted"
        );
        assert_eq!(tabs(&tree, slot.at(vec2(0.2, 0.5)), Some(TABS)), [9]);

        // A window without tabs is divided, unless they all came from there.
        let alone = rect_of(&tree, 0).center();
        assert_eq!(tabs(&tree, alone, Some(TABS)), [9]);
        let home = Some(0);
        assert_eq!(tabs(&tree, alone, Some(Tabs { home, ..TABS })), [0, 9]);
        // Or somebody has waited for it.
        let open = Some(Tabs { open: home, ..TABS });
        assert_eq!(tabs(&tree, alone, open), [0, 9]);
        let edge = rect_of(&tree, 0).at(vec2(0.5, 0.2));
        assert_eq!(tabs(&tree, edge, open), [9]);
        let found = |point| tree.alone_at(point, AREA, GAP, TABS);
        assert_eq!(found(alone), Some(0));
        assert_eq!([found(edge), found(slot.center())], [None; 2]);
    }

    #[test]
    fn a_tab_goes_where_the_cursor_is_among_the_others() {
        let tree = with_tabs();
        let slot = rect_of(&tree, 1);
        let at = |x: f64, y: f64| {
            let point = vec2(slot.x + slot.w * x, slot.y + y);
            let place = tree.place_among_tabs_at(point, AREA, GAP, TABS)?;
            let mut tree = tree.clone();
            tree.insert(9, &place);
            Some(tree.tabs(9).to_vec())
        };
        assert_eq!(at(0.1, 5.0), Some(vec![9, 1, 2, 3]));
        assert_eq!(at(0.6, 5.0), Some(vec![1, 2, 9, 3]));
        assert_eq!(at(0.99, 5.0), Some(vec![1, 2, 3, 9]));
        assert_eq!(at(0.6, 40.0), None, "below the tabs");

        // A window has no tabs, unless one is being offered.
        let point = rect_of(&tree, 0).at(vec2(0.1, 0.01));
        let offered = Tabs {
            offered: Some(0),
            ..TABS
        };
        let place = |tabs| tree.place_among_tabs_at(point, AREA, GAP, tabs);
        assert_eq!(place(TABS), None);
        assert_eq!(place(offered).unwrap().tab, Some((0, 0)));
    }

    #[test]
    fn new_windows_join_tabs_but_never_start_them() {
        let mut tree = with_tabs();
        let slots = tree.arrange(AREA, GAP).len();
        let place = tree.place_for_new(Some(2), AREA.min(), AREA, GAP);
        tree.insert(4, &place);
        assert_eq!(tree.tabs(4), [1, 2, 4, 3], "right after the one in use");
        assert_eq!(tree.arrange(AREA, GAP).len(), slots);

        // 9 is in somebody's hand.
        let place = tree.place_for_new(Some(9), rect_of(&tree, 1).center(), AREA, GAP);
        let mut changed = tree.clone();
        changed.insert(5, &place);
        assert_eq!(changed.tabs(5), [1, 2, 4, 3, 5]);

        let place = tree.place_for_new(Some(0), AREA.min(), AREA, GAP);
        tree.insert(5, &place);
        assert_eq!(tree.tabs(5), [5]);
    }

    #[test]
    fn a_tab_can_leave_and_come_back() {
        let tree = with_tabs();
        for id in 1..=3 {
            let mut changed = tree.clone();
            let place = changed.remove(id).unwrap();
            assert!(changed.tabs(id).is_empty());
            let mut next_to_it = changed.clone();
            changed.insert(id, &place);
            assert_eq!(changed, tree);

            next_to_it.insert(id, &place.outside(Side::Left));
            assert_eq!(next_to_it.tabs(id), [id]);
            assert_eq!(rect_of(&next_to_it, id).x, rect_of(&tree, id).x);
            assert_tiles(&next_to_it);
        }

        // Nobody is left to share a slot with.
        let mut tree = grown(2);
        let place = tree.place_among(1).unwrap();
        tree.remove(1);
        tree.insert(2, &place);
        assert_eq!(tree.tabs(2), [2]);
    }

    #[test]
    fn a_window_gets_the_room_it_needs() {
        let mut tree = grown(2);
        tree.set_need(0, vec2(1000.0, 0.0));
        assert_eq!(rect_of(&tree, 0), Rect::new(10.0, 40.0, 1000.0, 850.0));
        assert_eq!(rect_of(&tree, 1), Rect::new(1020.0, 40.0, 570.0, 850.0));
        // It has more than that anyway.
        tree.set_need(0, vec2(500.0, 300.0));
        assert_eq!(rect_of(&tree, 0).w, 785.0);
        tree.set_need(0, Vec2::ZERO);
        assert_eq!(tree, grown(2));
    }

    #[test]
    fn those_further_away_make_room_before_a_neighbour_gets_too_small() {
        // 0 | 1 above 2 | 3, with 2 and 3 a quarter of the screen wide.
        let mut tree = grown(4);
        assert_eq!(rect_of(&tree, 3).w, 387.0);
        tree.set_need(3, vec2(600.0, 0.0));
        assert_eq!(rect_of(&tree, 3).w, 600.0);
        assert_eq!(rect_of(&tree, 2).w, COMFORT.x);
        assert_eq!(rect_of(&tree, 0).w, 1580.0 - 600.0 - COMFORT.x - 2.0 * GAP);
        assert_eq!(tree.misfit(AREA, GAP), None);
        assert_tiles(&tree);
    }

    #[test]
    fn the_one_that_is_furthest_from_fitting_does_not_fit() {
        let mut tree = grown(4);
        tree.set_need(0, vec2(800.0, 0.0));
        tree.set_need(3, vec2(1000.0, 400.0));
        assert_eq!(tree.misfit(AREA, GAP), Some(3));
        tree.remove(3);
        assert_eq!(tree.misfit(AREA, GAP), None);
        assert_eq!(rect_of(&tree, 0).w, 800.0);
    }

    #[test]
    fn what_a_window_needs_is_what_its_tabs_leave() {
        let mut tree = Tree::default();
        tree.set_tab_height(26.0);
        tree.set_need(0, vec2(0.0, 700.0));
        assert_eq!(tree.need(&[0]), vec2(0.0, 700.0));
        assert_eq!(tree.need(&[1, 0]), vec2(0.0, 726.0));
        // Whoever is content with any height does not need more for that.
        tree.set_need(0, vec2(500.0, 0.0));
        assert_eq!(tree.need(&[1, 0]), vec2(500.0, 0.0));
    }

    #[test]
    fn whatever_windows_need_they_have_it_or_do_not_fit() {
        let mut seed = 7;
        for _ in 0..2000 {
            let mut tree = grown(1);
            for id in 1..2 + (random(&mut seed) * 6.0) as u32 {
                let point = AREA.min() + AREA.size().scale(vec2(random(&mut seed), 0.5));
                tree.insert(id, &tree.place_at(point, AREA, GAP, None));
                // Somebody leaves next to nothing to one of them.
                if let Some(edge) = tree.edge(id, Side::Left, AREA, GAP) {
                    let by = (random(&mut seed) - 0.5) * 4.0 * AREA.w;
                    tree.move_edge(&edge, by.round(), AREA, GAP);
                }
                if random(&mut seed) < 0.4 {
                    let need = vec2(random(&mut seed) * 1200.0, random(&mut seed) * 600.0);
                    tree.set_need(id, need.round());
                }
            }
            while let Some(id) = tree.misfit(AREA, GAP) {
                assert!(tree.need(&[id]) != Vec2::ZERO);
                tree.remove(id);
            }
            assert_tiles(&tree);
            let mut content = tree.clone();
            content.needs.clear();
            let plain = content.arrange(AREA, GAP);
            for ((ids, slot), (_, plain)) in tree.arrange(AREA, GAP).into_iter().zip(plain) {
                let least = plain.size().min(COMFORT).max(tree.need(ids));
                assert!(slot.w >= least.x && slot.h >= least.y, "{slot:?} {least:?}");
            }
        }
    }

    /// Some windows, of which some need room. All of them fit.
    fn crowd(seed: &mut u64) -> Tree<u32> {
        let mut tree = grown(1);
        for id in 1..2 + (random(seed) * 6.0) as u32 {
            let point = AREA.min() + AREA.size().scale(vec2(random(seed), random(seed)));
            tree.insert(id, &tree.place_at(point, AREA, GAP, None));
            if random(seed) < 0.4 {
                let need = vec2(random(seed) * 1200.0, random(seed) * 600.0);
                tree.set_need(id, need.round());
            }
        }
        while let Some(id) = tree.misfit(AREA, GAP) {
            tree.remove(id);
        }
        tree
    }

    #[test]
    fn a_window_that_is_made_larger_does_not_get_smaller() {
        let mut seed = 11;
        for _ in 0..2000 {
            let tree = crowd(&mut seed);
            let slots: Vec<_> = (tree.arrange(AREA, GAP).into_iter())
                .map(|(ids, slot)| (ids[0], slot))
                .collect();
            let (id, before) = slots[(random(&mut seed) * slots.len() as f64) as usize];
            let side = [Side::Left, Side::Right, Side::Top, Side::Bottom]
                [(random(&mut seed) * 4.0) as usize];
            let Some(edge) = tree.edge(id, side, AREA, GAP) else {
                continue;
            };
            let size = |tree: &Tree<u32>, id| match side.axis() {
                Axis::X => rect_of(tree, id).w,
                Axis::Y => rect_of(tree, id).h,
            };
            let (is_first, is) = (
                tree.path_to(id).unwrap()[edge.path.len()] == 0,
                size(&tree, id),
            );
            let mut moved = tree.clone();
            for by in [48.0, -48.0, 300.0, -300.0, 0.0] {
                moved.move_edge(&edge, by, AREA, GAP);
                let (now, outward) = (size(&moved, id), if is_first { by } else { -by });
                let what = format!("{id} at {side:?} by {by}: {is} to {now}, {tree:?}");
                assert!((now - is) * outward >= 0.0, "{what}");
                assert!((now - is).abs() <= by.abs() + 2.0, "{what}");
                assert_tiles(&moved);
                for (other, _) in &slots {
                    let (slot, need) = (rect_of(&moved, *other), moved.need(&[*other]));
                    assert!(slot.w >= need.x && slot.h >= need.y, "{other} of {what}");
                }
            }
            // Back where it was, everything is as before.
            assert_eq!(rect_of(&moved, id), before);
            for (other, slot) in &slots {
                assert_eq!(rect_of(&moved, *other), *slot, "{tree:?}");
            }
        }
    }

    #[test]
    fn a_boundary_that_was_held_up_moves_back_at_once() {
        let mut tree = grown(2);
        tree.set_need(1, vec2(700.0, 0.0));
        for _ in 0..10 {
            let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
            tree.move_edge(&edge, 40.0, AREA, GAP);
        }
        assert_eq!(rect_of(&tree, 1).w, 700.0);
        let edge = tree.edge(0, Side::Right, AREA, GAP).unwrap();
        tree.move_edge(&edge, -40.0, AREA, GAP);
        assert_eq!(rect_of(&tree, 1).w, 740.0);
    }
}
