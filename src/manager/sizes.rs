//! Finds out how small windows can get.
//!
//! One would have to ask their programs, and wait for the answer. Instead this looks at what
//! becomes of a request. A window that has gone to its corner but is a lot larger than it was
//! asked to be does not get any smaller. Two other cases look much like that:
//!
//! - If it already was in that corner nothing happens at all, as with a program that is slow. If
//!   it does get smaller, that may be because of an earlier request.
//! - Terminals only come in whole characters, so they may be a bit too large at any size.
//!
//! So then there is a test: the window is asked to go a few px past its corner, and to be a
//! lot smaller than it should. What does not move is slow, what gets smaller is a terminal,
//! and the rest cannot get any smaller.

use tracing::info;

use super::errand::Goal;
use super::hand::Large;
use super::{App, Manager, Os};
use crate::geom::{Rect, Vec2, vec2};
use crate::shell::WindowId;

/// No character is larger than this, in px. What is off by less may be a terminal.
const CHARACTER: f64 = 32.0;
/// What is off by less than this, in px, is only rounding.
const ROUNDING: f64 = 1.5;
/// How far a window is to go past its corner in a test, and how much smaller it is to be.
const NUDGE: f64 = 4.0;
const SQUEEZE: f64 = 3.0 * CHARACTER;
/// The least to ask for, in px. If this was more, one could not tell the two apart in a very low
/// tile. Windows and programs know themselves how small a window can get.
const LEAST: f64 = 1.0;

/// What is known about the size of a window.
#[derive(Debug, Default)]
pub(super) struct Sizing {
    /// What it was asked last, which may have been a test.
    pub asked: Rect,
    /// The screen on which it has shown how small it can get.
    screen: Option<String>,
    is_terminal: bool,
}

pub(super) fn is_same_corner(a: Vec2, b: Vec2) -> bool {
    let off = a - b;
    off.x.abs().max(off.y.abs()) <= ROUNDING
}

fn has_same_corner(a: Rect, b: Rect) -> bool {
    is_same_corner(a.min(), b.min())
}

fn each(a: Vec2, b: Vec2, of: impl Fn(f64, f64) -> f64) -> Vec2 {
    vec2(of(a.x, b.x), of(a.y, b.y))
}

/// The size of a window that is a lot larger than it was asked to be. Zero for what is not.
fn refused(asked: Rect, frame: Rect) -> Vec2 {
    let if_larger = |is: f64, asked: f64| if is > asked + CHARACTER { is } else { 0.0 };
    match has_same_corner(asked, frame) {
        true => each(frame.size(), asked.size(), if_larger),
        false => Vec2::ZERO,
    }
}

/// What to ask of a window that is too large for its tile and does not say why. Nothing if
/// there is no need to.
fn test(tile: Rect, frame: Rect, is_terminal: bool) -> Option<Rect> {
    let is_close = |is: f64, tile: f64| (ROUNDING..=CHARACTER).contains(&(is - tile));
    let squeezed = each(tile.size(), frame.size(), |tile, is| {
        match is_close(is, tile) && !is_terminal {
            true => (tile - SQUEEZE).max(LEAST),
            false => tile,
        }
    });
    let is_unclear = squeezed != tile.size() || refused(tile, frame) != Vec2::ZERO;
    (is_unclear && has_same_corner(tile, frame))
        .then(|| Rect::from_min_size(tile.min() + vec2(NUDGE, 0.0), squeezed))
}

/// What is left of a need once the window has been seen at some size.
fn still_true(need: Vec2, seen: Vec2) -> Vec2 {
    each(
        need,
        seen,
        |need, seen| {
            if seen < need - CHARACTER { 0.0 } else { need }
        },
    )
}

impl<O: Os> Manager<O> {
    pub(super) fn learn_sizes(&mut self) {
        if self.is_unsettled {
            return;
        }
        for id in self.apps.keys().copied().collect::<Vec<_>>() {
            self.doubt_size(id);
            self.learn_size(id);
        }
    }

    /// Programs change their minds, and on another screen everything may be larger.
    fn doubt_size(&mut self, id: WindowId) {
        let need = self.shell.need(id);
        if need == Vec2::ZERO {
            return;
        }
        let screen = self.screen_name(id);
        let app = &self.apps[&id];
        let now = match app.sizing.screen == screen {
            true => still_true(need, app.look.frame.size()),
            false => Vec2::ZERO,
        };
        self.shell.set_need(id, now);
    }

    fn learn_size(&mut self, id: WindowId) {
        let (Some(tile), known) = (self.tile_asked(id), self.shell.need(id)) else {
            return;
        };
        let (now, screen) = (self.now, self.screen_name(id));
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        let (asked, frame) = (app.sizing.asked, app.look.frame);
        let is_answered = app.errand.is_answered(frame, now) && app.errand.is_proof(asked.min());
        if !is_answered || !has_same_corner(asked, frame) {
            return;
        }
        let size = refused(asked, frame);
        app.sizing.is_terminal |= size == Vec2::ZERO && asked.size() != tile.size();
        let need = known.max(size);
        if need != known {
            app.sizing.screen = screen;
            info!("window {} needs {} by {} px", id.number(), need.x, need.y);
            self.shell.set_need(id, need);
        }
    }

    /// The tile that a window was asked to fill, if it is up to us how large it is.
    fn tile_asked(&self, id: WindowId) -> Option<Rect> {
        let App {
            look,
            errand,
            hand,
            missing,
            large,
            ..
        } = self.apps.get(&id)?;
        let is_free = hand.is_none() && missing.is_none() && *large == Large::No;
        let is_tile = !self.shell.window(id)?.is_floating() && !self.shell.is_fullscreen(id);
        match errand.goal() {
            Goal::At(rect) if is_free && is_tile && !look.is_maximised => Some(rect),
            _ => None,
        }
    }

    fn screen_name(&self, id: WindowId) -> Option<String> {
        let screen = self.shell.screens().get(self.shell.screen_of(id)?)?;
        Some(screen.name.clone())
    }

    /// What to ask of a window that belongs at `goal`: to go there, or something else to find
    /// out why it does not.
    pub(super) fn request(&self, id: WindowId, goal: Rect) -> Rect {
        let App {
            look,
            errand,
            sizing,
            ..
        } = &self.apps[&id];
        let tile = self.tile_asked(id).filter(|_| errand.is_time_to_test());
        tile.and_then(|tile| test(tile, look.frame, sizing.is_terminal))
            .unwrap_or(goal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TILE: Rect = Rect::new(10.0, 500.0, 300.0, 200.0);

    fn at(x: f64, w: f64, h: f64) -> Rect {
        Rect::new(x, 500.0, w, h)
    }

    #[test]
    fn a_window_that_is_a_lot_larger_than_asked_does_not_get_smaller() {
        assert_eq!(refused(TILE, at(10.0, 800.0, 200.0)), vec2(800.0, 0.0));
        assert_eq!(refused(TILE, at(10.0, 800.0, 420.0)), vec2(800.0, 420.0));
        // It may be a terminal, or has not gone there yet.
        assert_eq!(refused(TILE, at(10.0, 312.0, 210.0)), Vec2::ZERO);
        assert_eq!(refused(TILE, at(400.0, 800.0, 420.0)), Vec2::ZERO);
    }

    #[test]
    fn a_test_tells_a_terminal_from_a_window_that_cannot_get_smaller() {
        let asked = test(TILE, at(10.0, 312.0, 200.0), false).unwrap();
        assert_eq!(asked, at(14.0, 204.0, 200.0));
        assert_eq!(refused(asked, at(14.0, 312.0, 200.0)), vec2(312.0, 0.0));
        assert_eq!(refused(asked, at(14.0, 208.0, 200.0)), Vec2::ZERO);
    }

    #[test]
    fn a_test_also_works_for_a_very_low_tile() {
        for h in [40.0, 48.0, 57.0, 90.0] {
            let tile = Rect::new(10.0, 500.0, 300.0, h);
            for more in [2.0, 8.0, 32.0] {
                let least = h + more;
                let asked = test(tile, at(10.0, 300.0, least), false).unwrap();
                let answer = refused(asked, at(14.0, 300.0, least));
                assert_eq!(answer, vec2(0.0, least), "{h} px");
            }
        }
    }

    #[test]
    fn there_is_no_test_without_a_question() {
        assert_eq!(test(TILE, TILE, false), None);
        assert_eq!(test(TILE, at(10.0, 312.0, 200.0), true), None);
        assert_eq!(test(TILE, at(400.0, 800.0, 200.0), false), None);
        // Whether it does anything at all.
        assert_eq!(
            test(TILE, at(10.0, 800.0, 200.0), true),
            Some(at(14.0, 300.0, 200.0))
        );
    }

    #[test]
    fn what_was_seen_smaller_can_get_smaller() {
        let need = vec2(800.0, 420.0);
        assert_eq!(still_true(need, vec2(800.0, 900.0)), need);
        assert_eq!(still_true(need, vec2(795.0, 420.0)), need);
        assert_eq!(still_true(need, vec2(600.0, 420.0)), vec2(0.0, 420.0));
    }
}
