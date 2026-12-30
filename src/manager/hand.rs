//! What people do to windows without aura-win: they drag them by the title bar or an edge,
//! maximise them, or have a video fill the screen. Windows does all of that by itself.
//!
//! While a tile is in the hand the shell hears all the time where that is, so that the
//! others make room for it or follow its edge. What counts is where the window is, and not
//! the cursor: by the time that somebody looks, that may have gone on.

use tracing::info;

use super::errand::{Errand, Goal};
use super::os::{Look, TitleBar, covers, is_same};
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

/// Windows says that nobody holds a window any more before it puts it back or snaps it to an
/// edge. So where it was let go is only clear after this. In seconds.
const LAST_MOVE: f64 = 0.015;
/// How far from a window the cursor may be that holds it, in px. Its edges can be taken from
/// outside.
const REACH: f64 = 16.0;

/// A window that somebody has taken hold of.
#[derive(Debug, Clone, Copy)]
pub struct Hand {
    /// Where the window was at first, and the cursor.
    frame: Rect,
    cursor: Vec2,
    /// Where the cursor was when somebody looked last.
    at: Vec2,
    grip: Grip,
    /// Since when nobody holds it any more.
    free_since: Option<f64>,
}

/// What the hand turned out to do. It does not change its mind before it lets go.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    Unknown,
    Carries,
    Resizes(Edges),
}

impl Hand {
    /// Somebody may look only after the window has already gone some way.
    fn new(before: Rect, now: Rect, cursor: Option<Vec2>) -> Self {
        let way = match deed(before, now) {
            Deed::Moved if is_same_size(before, now) => now.min() - before.min(),
            _ => Vec2::ZERO,
        };
        // Otherwise it is the keyboard that moves it, as if by the title bar.
        let start = (cursor.map(|cursor| cursor - way))
            .filter(|start| before.inset(-REACH).contains(*start))
            .unwrap_or(vec2(before.center().x, before.y));
        Self {
            frame: before,
            cursor: start,
            at: start + way,
            grip: Grip::Unknown,
            free_since: None,
        }
    }

    /// Finds out what the hand is up to, unless that is clear already. Says whether that is
    /// news.
    fn find_grip(&mut self, frame: Rect) -> bool {
        if self.grip != Grip::Unknown {
            return false;
        }
        self.grip = match deed(self.frame, frame) {
            Deed::Nothing => Grip::Unknown,
            Deed::Moved => Grip::Carries,
            Deed::Resized(edges) => Grip::Resizes(self.corner(edges)),
        };
        self.grip != Grip::Unknown
    }

    /// Where the hand is if the window is at `frame` now. Windows changes the size of some
    /// that are carried, and then only the cursor says that, as long as nobody has let go.
    fn follow(&mut self, frame: Rect, cursor: Option<Vec2>) {
        if is_same_size(self.frame, frame) {
            self.at = self.cursor + (frame.min() - self.frame.min());
        } else if let Some(cursor) = cursor {
            self.at = cursor;
        }
    }

    /// How far each of these edges has been pulled.
    fn pulled(&self, frame: Rect, edges: Edges) -> Vec2 {
        let (min, max) = (
            frame.min() - self.frame.min(),
            frame.max() - self.frame.max(),
        );
        let x = match edges[0] {
            Some(Side::Left) => min.x,
            _ => max.x,
        };
        let y = match edges[1] {
            Some(Side::Top) => min.y,
            _ => max.y,
        };
        vec2(x, y)
    }

    /// Both edges of the corner that is closest, unless it is clear that others are meant.
    /// One of them may only move later, and does no harm if it never does.
    fn corner(&self, edges: Edges) -> Edges {
        let middle = self.frame.center();
        let is_first = [self.cursor.x < middle.x, self.cursor.y < middle.y];
        let [x, y] = [
            [Side::Right, Side::Left][usize::from(is_first[0])],
            [Side::Bottom, Side::Top][usize::from(is_first[1])],
        ];
        [edges[0].or(Some(x)), edges[1].or(Some(y))]
    }
}

/// Where a window was when somebody took hold of it: usually where it was `before`. But it may
/// have been on its way then, and nobody has seen it arrive.
fn start_of(errand: &Errand, before: Rect, now: Rect) -> Rect {
    if is_same(before, now) || !errand.is_open(before) {
        return before;
    }
    match errand.goal() {
        Goal::At(goal) if is_same_size(goal, now) || deed(goal, now) != Deed::Moved => goal,
        _ => now,
    }
}

fn is_same_size(a: Rect, b: Rect) -> bool {
    let off = a.size() - b.size();
    off.x.abs().max(off.y.abs()) <= MOVED
}

/// Why a window is larger than its slot, if that was not the shell's idea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Large {
    No,
    /// With how far its corners were from those of the part of the screen that Windows leaves to
    /// windows. Their edges are outside of it.
    Maximised([Vec2; 2]),
    /// The program fills the screen.
    Covering,
}

/// How far the corners of a window belong from those of `usable`, which it fills. Only its size
/// says that: Windows has it begin where somebody has moved it the last time that it was maximised,
/// and makes it larger by as much. But only in that direction, and its edges are equally wide
/// everywhere.
fn edges_of(outer: Rect, usable: Rect) -> [Vec2; 2] {
    let more = outer.size() - usable.size();
    let edge = more.x.min(more.y) / 2.0;
    if edge < 0.0 {
        // It does not get that large.
        return [Vec2::ZERO, more];
    }
    [vec2(-edge, -edge), vec2(edge, edge)]
}

/// Whether a program fills the screen with a window that it does not have to fill it with. It
/// usually takes off everything then that its user could move the window by. If aura-win has done
/// that already, only the place of the window says so.
fn is_covering(look: &Look, area: Rect, goal: Goal) -> bool {
    let is_meant = matches!(goal, Goal::At(rect) if covers(rect, area));
    let is_taken_off = look.title_bar == TitleBar::TakenOff;
    (look.is_bare() || is_taken_off && !is_meant) && covers(look.frame, area)
}

/// What somebody did with a window in the hand.
#[derive(Debug, PartialEq)]
enum Deed {
    Nothing,
    Moved,
    Resized(Edges),
}

fn deed(before: Rect, after: Rect) -> Deed {
    let min = after.min() - before.min();
    let max = after.max() - before.max();
    let edge = |min: f64, max: f64, sides: [Side; 2]| match (min.abs() > MOVED, max.abs() > MOVED) {
        (false, false) => Some(None),
        (true, false) => Some(Some(sides[0])),
        (false, true) => Some(Some(sides[1])),
        (true, true) => None,
    };
    let across = edge(min.x, max.x, [Side::Left, Side::Right]);
    let down = edge(min.y, max.y, [Side::Top, Side::Bottom]);
    match (across, down) {
        (Some(None), Some(None)) => Deed::Nothing,
        (Some(across), Some(down)) => Deed::Resized([across, down]),
        _ => Deed::Moved,
    }
}

impl<O: Os> Manager<O> {
    /// Takes in what a window that can be seen looks like now.
    pub(super) fn look_at_app(&mut self, id: WindowId, look: Look) {
        let (cursor, now) = (self.os.cursor(), self.now);
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        if app.missing.take().is_some() {
            app.appeared = now;
        }
        let before = std::mem::replace(&mut app.look, look);
        if before.is_maximised && !app.look.is_maximised {
            // Only now one can see how wide its edges are, so its place was a guess.
            app.errand.renew();
        } else if !before.is_maximised && app.look.is_maximised {
            // Aura-win never does that by itself, so somebody wants it, wherever the window was
            // about to go. It has not strayed either, however often they do it.
            app.errand.renew();
            app.errand.settle_for(app.errand.goal());
        }
        let is_refitted = matches!(
            (before.title_bar, app.look.title_bar),
            (TitleBar::Shown, TitleBar::TakenOff) | (TitleBar::TakenOff, TitleBar::Shown)
        );
        if is_refitted {
            // It has other edges now, so it is not where it belongs, and nobody has wanted that.
            app.errand = Errand::new(app.errand.goal());
        }
        let frame = app.look.frame;
        let is_held = app.look.is_in_hand;
        let Some(hand) = &mut app.hand else {
            if !is_held {
                return self.look_at_size(id);
            }
            let start = start_of(&app.errand, before.frame, frame);
            app.hand = Some(Hand::new(start, frame, cursor));
            self.abandon_overview();
            return self.follow_hand(id, cursor);
        };
        if is_held {
            hand.free_since = None;
            return self.follow_hand(id, cursor);
        }
        let is_over = self.now - *hand.free_since.get_or_insert(self.now) >= LAST_MOVE;
        self.follow_hand(id, None);
        if is_over {
            self.let_go(id);
        }
    }

    /// Whether somebody moves or resizes a window right now, or carries its picture.
    pub fn is_in_hand(&self) -> bool {
        let is_held = self.apps.values().any(|app| app.hand.is_some());
        is_held || self.grasp.is_some() || self.is_picture_carried()
    }

    fn follow_hand(&mut self, id: WindowId, cursor: Option<Vec2>) {
        // One that floats goes where it likes, and the shell hears of it in the end.
        let is_tile = self.shell.window(id).is_some_and(|w| !w.is_floating());
        let Some(app) = self.apps.get_mut(&id).filter(|_| is_tile) else {
            return;
        };
        let (frame, Some(hand)) = (app.look.frame, &mut app.hand) else {
            return;
        };
        hand.follow(frame, cursor);
        let is_new = hand.find_grip(frame);
        let hand = *hand;
        if is_new {
            // A program that hangs may have never let go of the last one.
            self.shell.end_drag(self.clock);
            self.shell.end_resize();
            match hand.grip {
                Grip::Unknown => {}
                Grip::Carries => self.shell.begin_drag(id, hand.cursor, self.clock),
                Grip::Resizes(edges) => self.shell.begin_resize(id, hand.cursor, edges),
            }
        }
        match hand.grip {
            Grip::Carries if self.shell.is_dragging(id) => {
                self.shell.drag_to(hand.at, self.clock);
            }
            Grip::Resizes(edges) if self.shell.is_resizing(id) => {
                let to = hand.cursor + hand.pulled(frame, edges);
                self.shell.resize_to(to);
            }
            _ => {}
        }
    }

    fn let_go(&mut self, id: WindowId) {
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        let Some(hand) = app.hand.take() else { return };
        app.errand = Errand::new(app.errand.goal());
        let frame = app.look.frame;
        if self.shell.is_dragging(id) {
            info!(
                "window {} was dropped at {}, {}",
                id.number(),
                hand.at.x,
                hand.at.y
            );
            // Late enough that it is not a throw.
            self.clock += 1.0;
            self.shell.end_drag(self.clock);
        } else if self.shell.is_resizing(id) {
            info!(
                "window {} was resized to {} by {} px",
                id.number(),
                frame.w,
                frame.h
            );
            self.shell.end_resize();
        } else if self.shell.window(id).is_some_and(|w| w.is_floating()) {
            self.shell.float_at(id, frame);
        }
    }

    /// Notices when a window has been maximised or fills the screen, and when that is over.
    fn look_at_size(&mut self, id: WindowId) {
        let is_seen = self.is_seen(id);
        let screen = self.shell.screen_of(id);
        let screen = screen.and_then(|index| self.shell.screens().get(index));
        let area = screen.map(|screen| screen.area);
        let usable = screen.and_then(|screen| self.screens.usable(&screen.name));
        let kind = self.shell.fullscreen_kind(id);
        let (now, Some(app)) = (self.now, self.apps.get_mut(&id)) else {
            return;
        };
        let App { look, large, .. } = app;
        match *large {
            Large::No if !is_seen || !app.errand.is_done() => {}
            Large::No if look.is_maximised => {
                if let Some(usable) = usable.filter(|_| now - app.since > STARTING_TIME) {
                    *large = Large::Maximised(match look.title_bar {
                        TitleBar::TakenOff => [Vec2::ZERO; 2],
                        _ => edges_of(look.outer, usable),
                    });
                    self.shell.set_fullscreen(id, Some(FullscreenKind::Pseudo));
                }
            }
            Large::No => {
                if area.is_some_and(|area| is_covering(look, area, app.errand.goal())) {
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
            Large::Covering => {
                // Out of sight it is still as large, unless its program has made it smaller.
                let place = match (is_seen, area) {
                    (false, Some(area)) => Rect::from_min_size(area.min(), look.frame.size()),
                    _ => look.frame,
                };
                let fills = area.is_none_or(|area| covers(place, area));
                let is_over = match look.title_bar {
                    TitleBar::TakenOff => app.errand.is_done() && !fills,
                    _ => !look.is_bare(),
                };
                if is_over {
                    *large = Large::No;
                    self.shell.request_fullscreen(id, None);
                }
            }
            Large::Maximised(_) => {}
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
        let right = Deed::Resized([Some(Side::Right), None]);
        assert_eq!(deed(before, wider), right);
        let corner = Rect::new(70.0, 100.0, 430.0, 280.0);
        let edges = [Some(Side::Left), Some(Side::Bottom)];
        assert_eq!(deed(before, corner), Deed::Resized(edges));
        let hand = Hand::new(before, before, None);
        assert_eq!(hand.pulled(corner, edges), vec2(-30.0, -20.0));
    }
}
