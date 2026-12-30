//! Windows that cannot be as small as their share. The boundaries around them give way.

use super::{Axis, Node, Split, Tree};
use crate::geom::{Rect, Vec2, vec2};

/// Nobody has to give up so much that less than this is left, in px, only because another
/// window needs room.
pub(super) const COMFORT: Vec2 = vec2(240.0, 160.0);

/// A part of the screen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Room {
    /// What is there for some part of the tree.
    pub area: Rect,
    /// What would be if every window was content with any size.
    pub plain: Rect,
}

impl<Id: Copy + PartialEq> Tree<Id> {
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
    pub(super) fn need(&self, ids: &[Id]) -> Vec2 {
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

    pub(super) fn divide(&self, split: &Split<Id>, room: Room, gap: f64) -> [Room; 2] {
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

    pub(super) fn is_enough(&self, axis: Axis, area: Rect, gap: f64) -> bool {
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
}
