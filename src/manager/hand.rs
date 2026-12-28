//! What people do to windows without aura-win: they drag them by the title bar or an edge,
//! maximise them, or have a video fill the screen. Windows does all of that by itself, and
//! the shell only hears what came of it.

use super::errand::Errand;
use super::os::{Look, covers};
use super::{App, Manager, Os};
use crate::config::FullscreenKind;
use crate::geom::{Rect, Vec2, vec2};
use crate::layout::Side;
use crate::shell::{Edges, WindowId};

/// How far an edge has to have moved to count, in px.
const MOVED: f64 = 2.0;
/// Programs that maximise their window right after they have started only restore how it
/// was the last time. Nobody has asked for that now. In seconds.
const STARTING_TIME: f64 = 2.0;

/// Where a window was when somebody took hold of it.
#[derive(Debug, Clone, Copy)]
pub struct Hand {
    cursor: Vec2,
    frame: Rect,
}

/// Why a window is larger than its slot, if that was not the shell's idea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Large {
    No,
    /// With what Windows called its rectangle then.
    Maximised(Rect),
    /// The program fills the screen.
    Covering,
}

/// What somebody did with a window in the hand.
#[derive(Debug, PartialEq)]
enum Deed {
    Nothing,
    Moved,
    /// These edges, by so much.
    Resized(Edges, Vec2),
}

fn deed(before: Rect, after: Rect) -> Deed {
    let min = after.min() - before.min();
    let max = after.max() - before.max();
    let edge = |min: f64, max: f64, sides: [Side; 2]| match (min.abs() > MOVED, max.abs() > MOVED) {
        (false, false) => Some((None, 0.0)),
        (true, false) => Some((Some(sides[0]), min)),
        (false, true) => Some((Some(sides[1]), max)),
        (true, true) => None,
    };
    let across = edge(min.x, max.x, [Side::Left, Side::Right]);
    let down = edge(min.y, max.y, [Side::Top, Side::Bottom]);
    match (across, down) {
        (Some((None, _)), Some((None, _))) => Deed::Nothing,
        (Some((x, by_x)), Some((y, by_y))) => Deed::Resized([x, y], vec2(by_x, by_y)),
        _ => Deed::Moved,
    }
}

impl<O: Os> Manager<O> {
    /// Takes in what a window that can be seen looks like now.
    pub(super) fn look_at_app(&mut self, id: WindowId, look: Look) {
        let cursor = self.os.cursor();
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        app.missing = None;
        let before = std::mem::replace(&mut app.look, look);
        match (app.hand, app.look.is_in_hand) {
            (None, false) => self.look_at_size(id),
            (None, true) => {
                app.hand = Some(Hand {
                    cursor: cursor.unwrap_or(before.frame.center()),
                    frame: before.frame,
                });
            }
            (Some(_), true) => {}
            (Some(hand), false) => {
                app.hand = None;
                app.errand = Errand::new(app.errand.goal());
                self.let_go(id, hand, cursor);
            }
        }
    }

    fn let_go(&mut self, id: WindowId, hand: Hand, cursor: Option<Vec2>) {
        let frame = self.apps[&id].look.frame;
        if self.shell.window(id).is_some_and(|w| w.is_floating()) {
            return self.shell.float_at(id, frame);
        }
        match deed(hand.frame, frame) {
            Deed::Nothing => {}
            Deed::Moved => {
                // Slowly enough that it is not a throw.
                self.shell.begin_drag(id, hand.cursor, self.clock);
                let to = cursor.unwrap_or(frame.center());
                self.shell.drag_to(to, self.clock + 1.0);
                self.shell.end_drag(self.clock + 2.0);
                self.clock += 2.0;
            }
            Deed::Resized(edges, by) => {
                self.shell.begin_resize(id, hand.cursor, edges);
                self.shell.resize_to(hand.cursor + by);
                self.shell.end_resize();
            }
        }
    }

    /// Notices when a window has been maximised or fills the screen, and when that is over.
    fn look_at_size(&mut self, id: WindowId) {
        let is_seen = self.is_seen(id);
        let screen = self.shell.screen_of(id);
        let area = screen.and_then(|index| Some(self.shell.screens().get(index)?.area));
        let kind = self.shell.fullscreen_kind(id);
        let (now, Some(app)) = (self.now, self.apps.get_mut(&id)) else {
            return;
        };
        let App { look, large, .. } = app;
        match *large {
            Large::No if !is_seen || !app.errand.is_done() => {}
            Large::No if look.is_maximised => {
                if now - app.since > STARTING_TIME {
                    *large = Large::Maximised(look.outer);
                    self.shell.set_fullscreen(id, Some(FullscreenKind::Pseudo));
                }
            }
            Large::No => {
                if look.is_bare() && area.is_some_and(|area| covers(look.frame, area)) {
                    *large = Large::Covering;
                    (self.shell).request_fullscreen(id, Some(FullscreenKind::Real));
                }
            }
            Large::Maximised(_) if !look.is_maximised => {
                *large = Large::No;
                if kind == Some(FullscreenKind::Pseudo) {
                    self.shell.set_fullscreen(id, None);
                }
            }
            // The shell wants it to be a tile again, or to have the whole screen.
            Large::Maximised(_) if kind != Some(FullscreenKind::Pseudo) => *large = Large::No,
            Large::Covering if !look.is_bare() => {
                *large = Large::No;
                self.shell.request_fullscreen(id, None);
            }
            Large::Maximised(_) | Large::Covering => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_somebody_did_shows_in_the_edges() {
        let before = Rect::new(100.0, 100.0, 400.0, 300.0);
        assert_eq!(deed(before, before), Deed::Nothing);
        let moved = before.translated(vec2(80.0, 0.0));
        assert_eq!(deed(before, moved), Deed::Moved);
        // Dragged to the edge of the screen, where Windows makes it larger.
        let snapped = Rect::new(0.0, 0.0, 960.0, 1080.0);
        assert_eq!(deed(before, snapped), Deed::Moved);
        let wider = Rect::new(100.0, 100.0, 450.0, 300.0);
        let right = Deed::Resized([Some(Side::Right), None], vec2(50.0, 0.0));
        assert_eq!(deed(before, wider), right);
        let corner = Rect::new(70.0, 100.0, 430.0, 280.0);
        let edges = [Some(Side::Left), Some(Side::Bottom)];
        let resized = Deed::Resized(edges, vec2(-30.0, -20.0));
        assert_eq!(deed(before, corner), resized);
    }
}
