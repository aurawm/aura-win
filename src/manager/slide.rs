//! What one sees when the view goes to another part of a workspace, or to another workspace.
//!
//! The shell knows where the windows of all parts are, seen from the one that is shown: beside the
//! screen. Other workspaces are there as well, those with a higher number on the right. So nothing
//! but the view has to move, and with it goes everything that comes into sight, leaves, or lies in
//! between. The windows themselves are where they belong long before that.
//!
//! From one workspace it is as far to any other one, so not all of them can lie side by side. If
//! somebody goes on before the view has arrived, what comes next may have to be where something
//! else still is. Then all of that is over, and one only sees the last step.
//!
//! If the user wants that, one workspace turns into another one instead. Then both are in the same
//! place, and the view does not move at all.

use super::errand::Goal;
use super::{App, Manager, Os};
use crate::config::Passage;
use crate::geom::{Rect, Vec2};
use crate::glide::Pace;
use crate::shell::{CellId, Window, WindowId};

/// The view of a screen on its way to another part of a workspace, or to another workspace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    pub screen: Rect,
    /// The part of the screen where one is to see that. Bars do not move.
    pub part: Rect,
    /// Where the view was and where it goes, in px. Only how far that is means something, and that
    /// it goes on from where it went last.
    pub from: Vec2,
    pub to: Vec2,
    /// How it gets there.
    pub pace: Pace,
    /// Whether what leaves goes away where it is, and what comes appears there. Then the view stays
    /// where it is.
    pub dissolves: bool,
}

/// What a window does meanwhile, everything with the edges that nobody sees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    /// Where the window itself goes. Nobody sees that. If it leaves, it stays as large as it is.
    pub to: Rect,
    /// Where it is at first and in the end, seen from where the view goes. If it only comes along
    /// with the view, that is the same.
    pub seen: [Rect; 2],
    /// The screen while it shows the part that the window is in, seen the same way. Nothing of the
    /// window is to be seen outside of that: its program has not drawn what is on no screen. There
    /// is none if it goes from one part to another itself.
    pub within: Option<Rect>,
}

/// What a screen shows, and where that is if everything that it goes to lies side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    screen: Rect,
    cell: CellId,
    at: Vec2,
}

/// A view that has just been sent to another part, or to another workspace.
#[derive(Debug, Clone, Copy)]
struct Move {
    last: CellId,
    now: CellId,
    slide: Slide,
}

/// The views on their way.
#[derive(Debug, Default)]
pub(super) struct Sliding {
    /// What each screen has shown last.
    views: Vec<View>,
    /// What may still be to be seen of all that a screen has shown.
    seen: Vec<View>,
    moves: Vec<Move>,
}

impl<O: Os> Manager<O> {
    /// Finds out which screens show another part of a workspace now, or another workspace.
    pub(super) fn begin_slides(&mut self) {
        // Whoever comes from the overview has already seen how they get there.
        let is_overview = self.shell.is_overview() || self.viewing.is_shown();
        let is_wanted = self.config.layout.glide_time > 0 && !is_overview;
        let is_wanted = is_wanted && !self.is_upheaval() && !self.is_in_hand();
        let screens = self.shell.screens().iter();
        let shown = screens.map(|screen| (screen.area, self.shell.view(screen.workspace)));
        let shown: Vec<_> = shown.collect();
        let last = std::mem::take(&mut self.sliding.views);
        self.sliding.moves.clear();
        for gone in &last {
            if !shown.iter().any(|(screen, _)| *screen == gone.screen) {
                self.stop(gone.screen);
            }
        }
        for (screen, cell) in shown {
            let last = last.iter().find(|last| last.screen == screen);
            let at = match last {
                Some(last) if last.cell == cell => last.at,
                Some(last) if is_wanted => self.go(*last, cell),
                Some(last) => {
                    self.stop(screen);
                    last.at
                }
                None => Vec2::ZERO,
            };
            self.sliding.views.push(View { screen, cell, at });
        }
    }

    /// Has a view go somewhere else. Says where that is.
    fn go(&mut self, last: View, cell: CellId) -> Vec2 {
        let screen = last.screen;
        if !self.os.is_sliding(screen) {
            self.sliding.seen.retain(|view| view.screen != screen);
        }
        if self.dissolves(last.cell, cell) {
            return self.dissolve(last, cell);
        }
        let usable = self.shell.place_of_cell(cell);
        let far = usable.min() - self.shell.place_of_cell(last.cell).min();
        let others = self.sliding.seen.iter();
        let mut others = others.filter(|view| view.screen == screen);
        // Whoever turns back finds everything where it was.
        let known = others.clone().find(|view| view.cell == cell);
        let to = known.map_or(last.at + far, |known| known.at);
        let is_there = |at: Vec2| usable.translated(at).overlaps(usable.translated(to));
        if others.any(|view| view.cell != cell && is_there(view.at)) {
            self.stop(screen);
        }
        let next = View {
            screen,
            cell,
            at: to,
        };
        for view in [last, next] {
            if !self.sliding.seen.contains(&view) {
                self.sliding.seen.push(view);
            }
        }
        let slide = self.slide(last, next);
        self.sliding.moves.push(Move {
            last: last.cell,
            now: cell,
            slide,
        });
        to
    }

    /// Whether one workspace turns into another one where it is.
    fn dissolves(&self, last: CellId, now: CellId) -> bool {
        last.workspace != now.workspace && self.config.animation.workspaces == Passage::Fade
    }

    /// Has a view show another workspace in the same place. Says where that is.
    fn dissolve(&mut self, last: View, cell: CellId) -> Vec2 {
        let screen = last.screen;
        // What still slides would have to do both.
        let mut others = self.sliding.seen.iter();
        if others.any(|view| view.screen == screen && view.at != last.at) {
            self.stop(screen);
        }
        let slide = self.slide(last, View { cell, ..last });
        self.sliding.moves.push(Move {
            last: last.cell,
            now: cell,
            slide,
        });
        last.at
    }

    /// Has everything that slides on a screen be where it belongs.
    fn stop(&mut self, screen: Rect) {
        self.sliding.seen.retain(|view| view.screen != screen);
        self.os.end_slide(screen);
    }

    fn slide(&self, last: View, now: View) -> Slide {
        let usable = self.shell.place_of_cell(now.cell);
        // One that fills the screen, or that somebody has put across its edge.
        let sticks_out = self.apps.keys().any(|id| {
            let own = self.shell.window(*id).map(|window| window.cell());
            let place = self.shell.contents_in_cell(*id).map(Rect::round);
            let is_out = place.is_some_and(|place| place.around(usable) != usable);
            [Some(last.cell), Some(now.cell)].contains(&own) && is_out
        });
        Slide {
            screen: now.screen,
            part: if sticks_out { now.screen } else { usable },
            from: last.at,
            to: now.at,
            pace: self.config.pace(),
            dissolves: self.dissolves(last.cell, now.cell),
        }
    }

    fn move_of(&self, id: WindowId) -> Option<Move> {
        let workspace = self.shell.window(id)?.cell().workspace;
        let mut moves = self.sliding.moves.iter();
        let is_its = |it: &&Move| [it.last.workspace, it.now.workspace].contains(&workspace);
        moves.find(is_its).copied()
    }

    /// Has a window go to `to` while the view moves. Says whether that is so.
    pub(super) fn slides(&mut self, id: WindowId, goal: Goal, to: Rect) -> bool {
        let App { look, errand, .. } = &self.apps[&id];
        let Some(Move { last, slide, .. }) = self.move_of(id).filter(|_| errand.is_first_try())
        else {
            return false;
        };
        let is_here = slide.screen.overlaps(look.frame);
        let back = slide.from - slide.to;
        let before = look.outer.translated(back);
        let cell = self.shell.window(id).map(Window::cell);
        let was_here = cell == Some(last);
        let within = match goal {
            Goal::At(_) => (!is_here).then_some(slide.screen),
            Goal::Parked => was_here.then(|| slide.screen.translated(back)),
        };
        let seen = match goal {
            Goal::At(_) => [if is_here { before } else { to }, to],
            Goal::Parked if is_here => [before; 2],
            Goal::Parked => {
                // It was about to come, and has not got there yet.
                let is_covered = self.shell.window(id).is_none_or(Window::is_covered);
                let place = self.shell.contents_in_cell(id);
                let Some(place) = place.filter(|_| was_here && !is_covered) else {
                    return false;
                };
                [look.outer_for(place.round()).translated(back); 2]
            }
        };
        let way = Way { to, seen, within };
        self.os.slide(self.apps[&id].handle, way, slide);
        true
    }

    /// Shows what the view only passes by on its way.
    pub(super) fn end_slides(&mut self) {
        for id in self.apps.keys().copied().collect::<Vec<_>>() {
            if let Some((way, slide)) = self.passes_by(id) {
                self.os.slide(self.apps[&id].handle, way, slide);
            }
        }
        self.sliding.moves.clear();
    }

    fn passes_by(&self, id: WindowId) -> Option<(Way, Slide)> {
        // There is nothing between two workspaces.
        let is_inside = |it: &Move| it.last.workspace == it.now.workspace;
        let Move { last, slide, .. } = self.move_of(id).filter(is_inside)?;
        let app = self.apps.get(&id)?;
        let window = self
            .shell
            .window(id)
            .filter(|window| !window.is_covered())?;
        let is_there = app.missing.is_none() && app.retreat.is_none() && app.errand.is_done();
        let is_other = window.cell() != last && !self.is_seen(id);
        // Seen from the part that is shown.
        let at = app.look.outer_for(self.shell.contents(id)?.round());
        let passed = at.around(at.translated(slide.to - slide.from));
        let is_passed = passed.overlaps(slide.part);
        let way = Way {
            to: app.look.outer,
            seen: [at; 2],
            within: Some(self.shell.screen_of_cell(window.cell())),
        };
        (is_there && is_other && is_passed).then_some((way, slide))
    }
}
