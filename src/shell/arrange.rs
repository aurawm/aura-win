//! Works out where everything belongs, and lets time pass until it is there.

use super::{
    AIRBORNE, CellId, LANDING_SPOT, Outcome, POP_SCALE, Shell, Window, WindowId, grow_older,
};
use crate::config::FullscreenKind;
use crate::geom::{Rect, Vec2};
use crate::physics::{Body, Event, Impact};

impl Shell {
    /// Works out the slot of every window and sends the bodies there.
    pub(super) fn arrange(&mut self) {
        for cell in CellId::all() {
            self.arrange_cell(cell);
        }
        if self.previewed().is_none() {
            self.world.remove(LANDING_SPOT);
        }
    }

    fn arrange_cell(&mut self, index: CellId) {
        let Some(area) = self.area_of(index.workspace) else {
            return;
        };
        let cell = &self.cells[index];
        let screen = &self.screens[self.workspaces[index.workspace].screen];
        let visible = self.is_in_reach(index);
        let shift = self.offset(index);

        let mut tree = cell.tree.clone();
        if let Some(target) = self.previewed().filter(|target| target.cell == index) {
            tree.insert(LANDING_SPOT, &target.place);
            if let Some(window) = self.carried().and_then(|id| self.windows.get(&id)) {
                tree.set_need(LANDING_SPOT, window.need.size);
            }
        }
        let tiles: Vec<_> = (tree.arrange(area, self.gap).into_iter())
            .map(|(ids, slot)| (ids, cell.shown(ids), slot))
            .collect();
        let floating: Vec<_> = (self.windows.iter())
            .filter(|(_, w)| w.cell == index && w.closing.is_none())
            .filter_map(|(id, window)| Some((*id, window.floating?)))
            .collect();
        let large = (cell.fullscreen).map(|fullscreen| match fullscreen.kind {
            FullscreenKind::Pseudo => (fullscreen.id, area),
            FullscreenKind::Real => (fullscreen.id, screen.area),
        });
        let settle = |id: WindowId, slot: Rect| {
            let large = large.filter(|(large, _)| *large == id);
            large.map_or(slot, |(_, slot)| slot).translated(shift)
        };

        for (ids, shown, slot) in tiles {
            if visible {
                self.change_tabs(ids, shown);
            }
            for id in ids {
                let covered = ![shown, LANDING_SPOT].contains(id);
                let tabs = if ids.len() > 1 { ids } else { &[] };
                self.place(*id, settle(*id, slot), tabs, covered, visible);
            }
        }
        for (id, slot) in floating {
            self.place(id, settle(id, slot), &[], false, visible);
        }
    }

    /// Prepares for showing another window of a slot that is on screen.
    fn change_tabs(&mut self, tabs: &[WindowId], shown: WindowId) {
        let is_shown =
            |id: &&WindowId| **id != shown && self.windows.get(id).is_some_and(|w| w.visible);
        let Some(last) = tabs.iter().find(is_shown).copied() else {
            return;
        };
        let was_there = self.windows[&last].tabs.contains(&shown);
        if !was_there {
            // It is on its way, so the last one stays in sight for now.
            self.known(shown).arriving = true;
        } else if self.world.body(last).is_some_and(|body| !body.is_held()) {
            // Only what is on it changes, the sheet stays the same.
            self.world.take_over(last, shown);
        }
    }

    fn place(&mut self, id: WindowId, slot: Rect, tabs: &[WindowId], covered: bool, visible: bool) {
        let visible = visible && !covered;
        let is_passing =
            !covered && (self.windows.get(&id)).is_some_and(|window| self.is_in_sight(window.cell));
        let Some(leaves) = self.note_place(id, slot, tabs, covered, visible) else {
            return;
        };
        let Some(body) = self.world.body_mut(id) else {
            let mut body = Body::new(slot, POP_SCALE);
            if !visible {
                body.tangible = false;
                body.teleport(slot);
            }
            self.world.insert(id, body);
            return;
        };
        body.tangible = visible && id != LANDING_SPOT;
        if self.resize.is_some() && visible {
            body.follow(slot);
        } else if visible || leaves || is_passing || id == LANDING_SPOT {
            body.send_to(slot);
        } else {
            // Nobody sees it move, so it must not fly across the screen.
            body.teleport(slot);
        }
    }

    /// Notes where a window belongs, and says whether it leaves the screen. Nothing if its body
    /// is to go on with what it is doing.
    fn note_place(
        &mut self,
        id: WindowId,
        slot: Rect,
        tabs: &[WindowId],
        covered: bool,
        visible: bool,
    ) -> Option<bool> {
        let is_held = self.is_dragging(id);
        let body = self.world.body(id);
        let (is_new, is_gliding) = (body.is_none(), body.is_some_and(Body::is_gliding));
        let Some(window) = self.windows.get_mut(&id) else {
            // This is the landing spot.
            return Some(false);
        };
        window.tabs = tabs.to_vec();
        if is_held {
            return None;
        }
        window.covered = covered;
        window.arriving &= visible;
        let was_visible = std::mem::replace(&mut window.visible, visible);
        let leaves = !visible && !covered && (was_visible || window.leaving);
        if leaves && window.leaving {
            // It goes on to where it was going, even if it belongs on the other side
            // by now. Nobody would understand why it turns around or disappears.
            window.slot = slot;
            return None;
        }
        window.leaving = leaves;
        let old = std::mem::replace(&mut window.slot, slot);
        // A thrown window flies on until it is given another place.
        let is_as_before = (old.min() - slot.min()).length() < 1e-6 && old.size() == slot.size();
        if visible && is_as_before && is_gliding {
            return None;
        }
        if is_new && !visible {
            window.opening = None;
        }
        Some(leaves)
    }

    /// What has left the screen waits next to it from then on, on the side it belongs to.
    fn put_away(&mut self) {
        let leaving = |(id, window): (&WindowId, &Window)| window.leaving.then_some(*id);
        let leaving: Vec<_> = self.windows.iter().filter_map(leaving).collect();
        for id in leaving {
            let window = &self.windows[&id];
            let around = self.in_view(window.cell.workspace);
            let slot = window.slot;
            let Some(body) = self.world.body_mut(id) else {
                continue;
            };
            // It may have gone to where that was before its monitor was unplugged.
            if !body.upright_rect().overlaps(around) || !body.is_awake() {
                body.teleport(slot);
            }
            let is_out = !body.is_awake();
            self.known(id).leaving = !is_out;
        }
    }

    /// Where the contents of a window are at the moment, which is what its menus go by.
    pub fn contents_now(&self, id: WindowId) -> Option<Vec2> {
        let frame = self.contents(id)?.min() - self.windows.get(&id)?.slot.min();
        let corner = self.world.body(id)?.upright_rect().min() + frame;
        Some(self.camera_of(id).show(corner))
    }

    /// Windows that fly freely, and where they are.
    fn gliding(&self) -> Vec<(WindowId, Rect)> {
        let body = |id: &WindowId| self.world.body(*id).filter(|body| body.is_gliding());
        (self.windows.keys())
            .filter_map(|id| Some((*id, body(id)?.upright_rect())))
            .collect()
    }

    /// Advances the simulation, and says what has hit something where somebody can see it.
    fn move_bodies(&mut self, dt: f64) -> Vec<Impact> {
        let mut impacts = Vec::new();
        for (id, event) in self.world.advance(dt) {
            let Some(offset) = self.windows.get(&id).map(|w| self.offset(w.cell)) else {
                continue;
            };
            let window = self.known(id);
            match event {
                Event::Impact(impact) | Event::Bounce(impact) if window.visible => {
                    let slot = impact.slot.translated(-offset);
                    impacts.push(Impact { slot, ..impact });
                }
                Event::Impact(_) | Event::Bounce(_) => {}
                Event::CameToRest(rect) => {
                    window.floating = Some(rect.translated(-offset));
                    window.slot = rect;
                }
            }
        }
        impacts
    }

    /// Advances everything by `dt` seconds.
    pub fn tick(&mut self, dt: f64, now: f64) -> Outcome {
        self.retarget(now);
        self.look_on(dt);

        let in_the_air: Vec<_> = (self.windows.keys().copied())
            .filter(|id| self.is_airborne(*id))
            .collect();
        let impacts = self.move_bodies(dt);
        // A gliding window can be caught wherever it currently is.
        for (id, rect) in self.gliding() {
            let offset = self.offset(self.windows[&id].cell);
            let window = self.known(id);
            window.slot = rect;
            window.floating = Some(rect.translated(-offset));
        }
        let mut closed = Vec::new();
        for (id, window) in &mut self.windows {
            if grow_older(&mut window.opening, &mut window.closing, dt) {
                closed.push(*id);
            }
            let landed = |body: &Body| {
                body.covers_slot() || in_the_air.contains(id) && body.lift() <= AIRBORNE
            };
            window.arriving &= !self.world.body(*id).is_none_or(landed);
        }

        self.put_away();
        for id in &closed {
            self.windows.remove(id);
            self.stack.retain(|other| other != id);
            self.world.remove(*id);
        }
        Outcome { closed, impacts }
    }
}
