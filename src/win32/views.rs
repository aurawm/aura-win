//! What screens show while they go to another part of a workspace, or to another one. This only
//! thinks, and does not ask Windows for anything.
//!
//! Everything that slides stays where it is, and only the view moves. So all of it keeps together,
//! even if somebody turns back on the way.

use crate::geom::{Rect, Vec2};
use crate::glide::Glide;
use crate::manager::Slide;

/// Where a screen looks, counted from where it has looked when it began to move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub screen: Rect,
    /// Where on the screen one sees that.
    pub part: Rect,
    /// Where it has begun. That may be so far away by now that a compositor cannot calculate with
    /// it precisely.
    start: Vec2,
    /// Of its corner.
    glide: Glide,
    /// Whether it is on its way already.
    has_started: bool,
}

impl View {
    fn new(slide: &Slide, now: f64) -> Self {
        let to = corner(slide.to - slide.from);
        let glide = Glide::new(corner(Vec2::ZERO), to, now, slide.time);
        Self {
            screen: slide.screen,
            part: slide.part,
            start: slide.from,
            glide: glide.unwrap_or_else(|| Glide::ended(to, now, slide.time)),
            has_started: false,
        }
    }

    /// Goes on to somewhere else, without a jolt.
    fn turn(&mut self, slide: &Slide, now: f64) {
        let to = corner(slide.to - self.start);
        if self.glide.goal() != to {
            let turned = self.glide.turn(to, now, slide.time);
            self.glide = turned.unwrap_or_else(|| Glide::ended(to, now, slide.time));
        }
        self.part = self.part.around(slide.part);
    }

    pub fn at(&self, now: f64) -> Vec2 {
        self.glide.place(now).min()
    }

    /// How that goes on.
    pub fn glide(&self) -> Glide {
        self.glide
    }

    pub fn goal(&self) -> Vec2 {
        self.glide.goal().min()
    }

    pub fn end(&self) -> f64 {
        self.glide.end()
    }

    pub fn is_over(&self, now: f64) -> bool {
        self.glide.is_over(now)
    }

    /// It starts with the first picture.
    fn go_on(&mut self, now: f64) {
        if !self.has_started {
            (self.glide, self.has_started) = (self.glide.starting(now), true);
        }
    }
}

fn corner(at: Vec2) -> Rect {
    Rect::from_min_size(at, Vec2::ZERO)
}

/// One for each screen that is on its way.
#[derive(Debug, Default)]
pub struct Views(Vec<View>);

impl Views {
    pub fn of(&self, screen: Option<Rect>) -> Option<&View> {
        self.0.iter().find(|view| Some(view.screen) == screen)
    }

    /// Has a screen look somewhere else.
    pub fn send(&mut self, slide: &Slide, now: f64) -> View {
        let known = self.0.iter_mut().find(|view| view.screen == slide.screen);
        if let Some(view) = known {
            view.turn(slide, now);
            return *view;
        }
        let view = View::new(slide, now);
        self.0.push(view);
        view
    }

    pub fn go_on(&mut self, now: f64) {
        self.0.iter_mut().for_each(|view| view.go_on(now));
    }

    pub fn retain(&mut self, is_needed: impl Fn(Rect) -> bool) {
        self.0.retain(|view| is_needed(view.screen));
    }
}
