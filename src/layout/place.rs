//! Where a window goes that is new, or was dropped somewhere.

use super::{Axis, Node, Path, Room, Side, Tree};
use crate::geom::{Rect, Vec2};

/// The middle of a slot is this far from all of its edges, as a fraction of its size. A
/// window that is dropped there can become a tab.
const TAB_ZONE: f64 = 0.3;

/// A spot a window can be put into.
#[derive(Debug, Clone, PartialEq)]
pub struct Place<Id> {
    /// The window whose slot it shares, and its position among the tabs there.
    /// If that window is gone the rest applies.
    pub(super) tab: Option<(Id, usize)>,
    /// The slot or group of slots that makes room.
    pub(super) beside: Path,
    pub(super) side: Side,
    /// Share of the space the new window gets.
    pub(super) share: f64,
}

impl<Id: Copy> Place<Id> {
    /// Half of what is at `path`.
    pub(super) fn half(path: Path, side: Side) -> Self {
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

impl<Id: Copy + PartialEq> Tree<Id> {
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
}
