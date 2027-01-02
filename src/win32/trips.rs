//! Where the pictures of gliding windows are, and when the windows themselves are asked to go. This
//! only thinks, and does not ask Windows for anything.
//!
//! A program that gets another size has to draw its window anew. Many begin with nothing, and then
//! it comes piece by piece. Nobody is to see that. So a still, a picture that does not change any
//! more, is in front of the live one before the program hears of its new size, and fades once it
//! has had time to draw.

use std::collections::{BTreeMap, BTreeSet};

use super::curtain::Moved;
use super::dissolve::Dissolve;
use super::fade::{BLEND, Fade};
use super::in_pixels;
use super::views::{View, Views};
use crate::geom::{Rect, Vec2, vec2};
use crate::glide::{Glide, Pace};
use crate::manager::{Handle, Slide, Way, is_same};

/// How long a picture waits at its goal for a window that has not done anything yet, counted from
/// when that was asked, in seconds.
const PATIENCE: f64 = 0.5;
/// So long after somebody has asked for it, in seconds, a window goes to its place even if one sees
/// that. If it still does not rest so long after the end, one sees the window itself from then on.
const LONGEST_WAIT: f64 = 1.0;
/// How long a program gets to draw its window after that has its new size, in seconds.
const EFFORT: f64 = 0.1;

/// The bar above a window, with its tabs.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tabs {
    bar: Handle,
    /// How far it is from the corner of the window, and how much wider it is.
    offset: Vec2,
    wider: f64,
    height: f64,
    /// Windows shows a live picture with the old size for a moment, so there is a still as well.
    front: Front,
}

impl Tabs {
    /// `place` is where it belongs if the window is at `outer`.
    fn new(bar: Handle, place: Rect, outer: Rect) -> Self {
        Self {
            bar,
            offset: place.min() - outer.min(),
            wider: place.w - outer.w,
            height: place.h,
            front: Front::Nothing,
        }
    }

    /// Has it be ready for another size, or not. `last` is what was in front of the bar before.
    fn ready(self, last: Option<Front>, changes_size: bool) -> Self {
        let front = Front::new(last, changes_size);
        Self { front, ..self }
    }

    /// The other way round.
    fn place(&self, outer: Rect) -> Rect {
        let size = vec2(outer.w + self.wider, self.height);
        Rect::from_min_size(outer.min() + self.offset, size)
    }

    /// The picture of the bar, if there is this one of the window.
    fn along(&self, window: Moved) -> Moved {
        Moved {
            glide: (window.glide).along_the_top(self.offset, self.wider, self.height),
            still: self.front.still(),
            ..window
        }
    }
}

pub fn is_inside(part: Rect, whole: Rect) -> bool {
    part.around(whole) == whole
}

/// What is in front of the live picture of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Front {
    /// Its program has nothing to draw, or there is no still.
    Nothing,
    /// There has to be a still before the window hears of its new size.
    Wanted,
    Still {
        picture: Handle,
        /// Not before this it is what it is called.
        is_still: bool,
        fade: Fade,
    },
}

impl Front {
    /// For a window that is to get another size, or not.
    fn new(last: Option<Self>, changes_size: bool) -> Self {
        match last {
            Some(still @ Self::Still { .. }) => still,
            _ if changes_size => Self::Wanted,
            _ => Self::Nothing,
        }
    }

    /// Whether nobody would see the program draw now.
    fn is_shut(self, now: f64) -> bool {
        match self {
            Self::Nothing => true,
            Self::Wanted => false,
            Self::Still { is_still, fade, .. } => is_still && fade.at(now) >= 1.0,
        }
    }

    /// Fades from now on, or comes back.
    fn turn(&mut self, is_to_fade: bool, now: f64) {
        let Self::Still {
            is_still: true,
            fade,
            ..
        } = self
        else {
            return;
        };
        *fade = fade.turned(is_to_fade, now);
        if fade.at(now) <= 0.0 {
            *self = Self::Nothing;
        }
    }

    /// The still, and how much of it there is to be seen.
    pub fn still(self) -> Option<(Handle, Fade)> {
        match self {
            Self::Still { picture, fade, .. } => Some((picture, fade)),
            _ => None,
        }
    }
}

/// A window whose picture is on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trip {
    /// Of the picture. If a view shows it, that is where it is in the workspace.
    glide: Glide,
    /// The screen of that view.
    screen: Option<Rect>,
    /// The part of the workspace outside of which there is nothing to be seen of it.
    within: Option<Rect>,
    /// Where the window itself belongs.
    to: Rect,
    /// Whether it goes where nobody sees it. Then it stays as large as it is.
    leaves: bool,
    /// How it gets there.
    pace: Pace,
    /// How much of the picture there is to be seen.
    dissolve: Dissolve,
    /// Whether the picture is on its way already.
    has_started: bool,
    /// Where the window itself was before it was asked to go there, and when that was.
    from: Rect,
    asked_at: Option<f64>,
    /// Since when the window waits to be asked, wherever it was to go meanwhile.
    sent_at: f64,
    /// Where it was asked to go before that. Its program may still be busy with it.
    earlier: Option<Rect>,
    /// Where the window itself was last, and since when.
    real: Rect,
    since: f64,
    front: Front,
    bar: Option<Tabs>,
}

impl Trip {
    /// Nothing if there is nothing to follow. `from` is where the window itself is, and `last` how
    /// it was on its way to somewhere else.
    pub fn new(from: Rect, to: Rect, now: f64, pace: Pace, last: Option<Self>) -> Option<Self> {
        let glide = match &last {
            // The way may be too short to follow, but one still sees the picture.
            Some(last) => last.glide.turn(to, now, pace).or_else(|| {
                let is_needed = !last.has_been_asked() || !last.is_bare();
                is_needed.then(|| Glide::ended(to, now, pace))
            }),
            None => Glide::new(from, to, now, pace),
        };
        glide.map(|glide| Self::with(glide, [from, to], now, pace, last))
    }

    /// The same for one that a view shows.
    fn turn_in(self, view: &View, [from, to]: [Rect; 2], now: f64, pace: Pace) -> Self {
        let goal = to.translated(view.goal());
        let glide = self.glide.turn(goal, now, pace);
        let glide = glide.unwrap_or_else(|| Glide::ended(goal, now, pace));
        Self {
            within: self.within_goal(view),
            ..Self::with(glide, [from, to], now, pace, Some(self))
        }
    }

    /// What it is in, if that is where the view goes. Then it is still in there, although it may
    /// have been about to leave.
    fn within_goal(&self, view: &View) -> Option<Rect> {
        let part = view.screen.translated(view.goal());
        let is_it = |within: &Rect| self.screen == Some(view.screen) && is_same(*within, part);
        self.within.filter(is_it)
    }

    /// For one that comes along with a view.
    fn along(
        view: &View,
        from: Rect,
        way: Way,
        now: f64,
        slide: &Slide,
        last: Option<Self>,
    ) -> Self {
        let pace = slide.pace;
        let leaves = way.seen[1] != way.to;
        let to = if leaves {
            from.moved_to(way.to.min())
        } else {
            way.to
        };
        let [seen, goal] = way.seen.map(|place| place.translated(view.goal()));
        let before = last.map(|last| match last.screen == Some(view.screen) {
            true => last.glide,
            // From now on it is in the workspace, and not on the screen.
            false => last.glide.translated(view.at(now)),
        });
        let glide = match before {
            // It leaves, or only passes by.
            Some(before) if leaves => Some(before),
            Some(before) => before.turn(goal, now, pace),
            None => Glide::new(seen, goal, now, pace),
        };
        let glide = glide.unwrap_or_else(|| Glide::ended(goal, now, pace));
        let is_there = from == to && last.is_none_or(|last| !last.has_been_asked());
        let dissolve = match (slide.dissolves, &last) {
            // It has been on the screen before, and stays there.
            (true, None) if !leaves && way.within.is_none() => Dissolve::WHOLE,
            (true, None) if !leaves => Dissolve::GONE,
            (_, Some(last)) => last.dissolve,
            _ => Dissolve::WHOLE,
        };
        let dissolve = match slide.dissolves {
            true => dissolve.turned(!leaves, now, pace.time),
            // It may have been about to go, and comes back.
            false if !leaves => dissolve.turned(true, now, pace.time),
            false => dissolve,
        };
        let within = way.within.map(|within| within.translated(view.goal()));
        Self {
            screen: Some(view.screen),
            within: within.or_else(|| last.and_then(|last| last.within_goal(view))),
            leaves,
            asked_at: is_there.then_some(now),
            dissolve,
            ..Self::with(glide, [from, to], now, pace, last)
        }
    }

    fn with(glide: Glide, [from, to]: [Rect; 2], now: f64, pace: Pace, last: Option<Self>) -> Self {
        let changes_size = from.size().round() != to.size().round();
        let has_waited = last.filter(|last| !last.has_been_asked());
        let bar = last.and_then(|last| last.bar);
        Self {
            glide,
            screen: last.and_then(|last| last.screen),
            within: None,
            to,
            leaves: false,
            pace,
            dissolve: last.map_or(Dissolve::WHOLE, |last| last.dissolve),
            has_started: last.is_some_and(|last| last.has_started),
            from,
            asked_at: None,
            sent_at: has_waited.map_or(now, |last| last.sent_at),
            earlier: last.map(|last| last.to),
            real: from,
            since: now,
            front: Front::new(last.map(|last| last.front), changes_size),
            bar: bar.map(|tabs| tabs.ready(Some(tabs.front), changes_size)),
        }
    }

    /// What is in front of its live picture, and in front of that of its bar.
    fn fronts(&self) -> impl Iterator<Item = Front> + use<> {
        let bar = self.bar.map(|tabs| tabs.front);
        [self.front].into_iter().chain(bar)
    }

    fn fronts_mut(&mut self) -> impl Iterator<Item = &mut Front> {
        let bar = self.bar.as_mut().map(|tabs| &mut tabs.front);
        [&mut self.front].into_iter().chain(bar)
    }

    fn turn_fronts(&mut self, is_to_fade: bool, now: f64) {
        self.fronts_mut()
            .for_each(|front| front.turn(is_to_fade, now));
    }

    /// Its program draws from now on, so it is too late for a still that is not there yet.
    fn forget_stills_to_be(&mut self) {
        let wanted = self.fronts_mut().filter(|front| **front == Front::Wanted);
        wanted.for_each(|front| *front = Front::Nothing);
    }

    fn is_bare(&self) -> bool {
        self.fronts().all(|front| front == Front::Nothing)
    }

    /// Where the window itself belongs.
    pub fn goal(&self) -> Rect {
        self.to
    }

    /// What there is to be seen of it, from now on.
    fn seen(&self, view: Option<&View>) -> Moved {
        Moved {
            glide: self.glide,
            view: view.map(|view| (view.part, view.glide())),
            within: self.within,
            still: self.front.still(),
            dissolve: self.dissolve,
        }
    }

    pub fn has_been_asked(&self) -> bool {
        self.asked_at.is_some()
    }

    /// All of the screen where there may be something to see of it.
    fn region(&self, view: Option<&View>, now: f64) -> Rect {
        if let Some(view) = view {
            return view.part;
        }
        let goal = self.to;
        let windows = self
            .from
            .around(goal)
            .around(in_pixels(self.glide.place(now)));
        self.bar.map_or(windows, |tabs| {
            windows
                .around(tabs.place(self.from))
                .around(tabs.place(goal))
        })
    }

    fn is_behind(&self, curtain: Option<Rect>, view: Option<&View>, now: f64) -> bool {
        curtain.is_some_and(|curtain| is_inside(self.region(view, now), curtain))
    }

    /// Where the window itself and its bar belong.
    pub fn orders(&self, window: Handle) -> impl Iterator<Item = Order> + use<> {
        let goal = self.to;
        let bar = self.bar.map(|tabs| (tabs.bar, tabs.place(goal)));
        [(window, goal)].into_iter().chain(bar)
    }

    /// Goes on while the window itself is at `real`. Says whether there is still something else to
    /// see than the window where it is.
    fn step(&mut self, view: Option<&View>, real: Rect, now: f64) -> bool {
        if real != self.real {
            (self.real, self.since) = (real, now);
        }
        let is_over = self.glide.is_over(now) && self.dissolve.is_over(now);
        let is_over = is_over && view.is_none_or(|view| view.is_over(now));
        let end = view.map_or(f64::NEG_INFINITY, View::end);
        let end = self.glide.end().max(self.dissolve.end()).max(end);
        let Some(asked_at) = self.asked_at else {
            self.turn_fronts(false, now);
            return true;
        };
        if now > asked_at + self.pace.time + LONGEST_WAIT {
            return false;
        }
        if is_same(real, self.to) {
            let has_drawn = now >= self.since + EFFORT && now >= end - BLEND;
            self.turn_fronts(has_drawn, now);
            return !is_over || !self.is_bare();
        }
        let is_late = |earlier| is_same(real, earlier);
        if real == self.from || self.earlier.is_some_and(is_late) {
            // Its program has not got to it yet.
            return !is_over || now - asked_at < PATIENCE;
        }
        // It does not want that size, or somebody else has moved it. In a workspace it is as far
        // from its place as on the screen.
        let goal = self.glide.goal();
        let (min, max) = (real.min() - self.to.min(), real.max() - self.to.max());
        let goal = Rect::from_min_size(goal.min() + min, goal.size() + max - min);
        let turned = self.glide.turn(goal, now, self.pace);
        self.glide = turned.unwrap_or_else(|| Glide::ended(goal, now, self.pace));
        self.to = real;
        turned.is_some() || !is_over || !self.is_bare()
    }
}

/// A window, and where it is to go.
pub type Order = (Handle, Rect);

#[derive(Default)]
pub struct Trips {
    pub all: BTreeMap<Handle, Trip>,
    views: Views,
    /// The window that somebody carries.
    pub held: Option<Handle>,
    /// When the last picture was.
    pub last: f64,
    pub is_over: bool,
}

impl Trips {
    /// Has a window glide to `to`. It is at `from` itself. Says whether there is something to see.
    pub fn send(&mut self, window: Handle, from: Rect, to: Rect, now: f64, pace: Pace) -> bool {
        let last = self.all.remove(&window);
        // It may have been about to go.
        let last = last.map(|last| Trip {
            dissolve: last.dissolve.turned(true, now, pace.time),
            ..last
        });
        let view = last.and_then(|last| self.views.of(last.screen).copied());
        let trip = match (last, view) {
            (Some(last), Some(view)) => Some(last.turn_in(&view, [from, to], now, pace)),
            _ => Trip::new(from, to, now, pace, last),
        };
        let is_any = trip.is_some();
        self.all.extend(trip.map(|trip| (window, trip)));
        is_any
    }

    /// Has a window come along with a view.
    pub fn slide(&mut self, window: Handle, from: Rect, way: Way, slide: &Slide, now: f64) {
        let view = self.views.send(slide, now);
        let last = self.all.remove(&window);
        let trip = Trip::along(&view, from, way, now, slide, last);
        self.all.insert(window, trip);
    }

    /// Whether a window comes along with a view, and nobody knows whether it has tabs.
    pub fn is_without_bar(&self, window: Handle) -> bool {
        let trip = self.all.get(&window);
        trip.is_some_and(|trip| trip.screen.is_some() && trip.bar.is_none())
    }

    /// Whether the view of this screen is still on its way.
    pub fn is_sliding(&self, screen: Rect, now: f64) -> bool {
        self.views
            .of(Some(screen))
            .is_some_and(|view| !view.is_over(now))
    }

    /// Has everything that slides on this screen be where it belongs.
    pub fn end_slide(&mut self, screen: Rect) -> Vec<Order> {
        let is_it = |trip: &Trip| trip.screen == Some(screen);
        let (ended, others) = std::mem::take(&mut self.all)
            .into_iter()
            .partition(|(_, trip)| is_it(trip));
        self.all = others;
        self.views.retain(|other| other != screen);
        last_orders(ended)
    }

    /// All windows and bars that are on their way.
    pub fn windows(&self) -> BTreeSet<Handle> {
        let all = self.all.iter();
        let orders = all.flat_map(|(window, trip)| trip.orders(*window));
        orders.map(|(window, _)| window).collect()
    }

    pub fn region(&self) -> Option<Rect> {
        let view = |trip: &Trip| self.views.of(trip.screen);
        let regions = (self.all.values()).map(|trip| trip.region(view(trip), self.last));
        regions.reduce(Rect::around)
    }

    /// How the pictures go on from `now` on, unless they show windows where they are. `real` says
    /// where a window itself is, if something may happen to it.
    pub fn go_on(
        &mut self,
        now: f64,
        real: impl Fn(Handle) -> Option<Rect>,
    ) -> BTreeMap<Handle, Moved> {
        self.last = now;
        self.views.go_on(now);
        let views = &self.views;
        let mut places = BTreeMap::new();
        self.all.retain(|window, trip| {
            let view = views.of(trip.screen);
            if !trip.has_started {
                (trip.glide, trip.has_started) = (trip.glide.starting(now), true);
                trip.dissolve = trip.dissolve.starting(now);
            }
            let goes_on = real(*window).is_some_and(|it| trip.step(view, it, now));
            if goes_on {
                let moved = trip.seen(view);
                places.insert(*window, moved);
                let bar = trip.bar.map(|tabs| (tabs.bar, tabs.along(moved)));
                places.extend(bar);
            }
            goes_on
        });
        self.forget_views();
        places
    }

    /// Which windows are to go to their place now, because nobody sees that any more.
    pub fn ask(&mut self, safe: Option<Rect>, real: impl Fn(Handle) -> Option<Rect>) -> Vec<Order> {
        self.ask_at(self.last, safe, real)
    }

    /// Which windows are to go to their place now, even if one sees that, because they have waited
    /// for too long. This does not need a new picture.
    pub fn ask_overdue(&mut self, now: f64, real: impl Fn(Handle) -> Option<Rect>) -> Vec<Order> {
        self.ask_at(now, None, real)
    }

    fn ask_at(
        &mut self,
        now: f64,
        safe: Option<Rect>,
        real: impl Fn(Handle) -> Option<Rect>,
    ) -> Vec<Order> {
        let mut orders = Vec::new();
        for (window, trip) in &mut self.all {
            let is_behind = trip.is_behind(safe, self.views.of(trip.screen), now);
            let is_hidden = is_behind && trip.fronts().all(|front| front.is_shut(now));
            let is_overdue = now > trip.sent_at + LONGEST_WAIT;
            if trip.asked_at.is_some() || !(is_hidden || is_overdue) {
                continue;
            }
            if let Some(real) = real(*window) {
                (trip.from, trip.asked_at) = (real, Some(now));
                trip.forget_stills_to_be();
                if trip.leaves {
                    trip.to = real.moved_to(trip.to.min());
                }
                orders.extend(trip.orders(*window));
            }
        }
        orders
    }

    /// Which windows and bars need a still.
    pub fn without_still(&self) -> Vec<Handle> {
        let fronts = self.all.iter().flat_map(|(window, trip)| {
            let bar = trip.bar.map(|tabs| (tabs.bar, tabs.front));
            [(*window, trip.front)].into_iter().chain(bar)
        });
        let are_waiting = fronts.filter(|(_, front)| *front == Front::Wanted);
        are_waiting.map(|(window, _)| window).collect()
    }

    /// There is a picture that is about to become a still, or none. It may have taken so long that
    /// nobody wants it any more.
    pub fn take_still(&mut self, window: Handle, picture: Option<Handle>) {
        let new = picture.map_or(Front::Nothing, |picture| Front::Still {
            picture,
            is_still: false,
            fade: Fade::GONE,
        });
        let own = self.all.get_mut(&window).map(|trip| &mut trip.front);
        if let Some(front) = own.filter(|front| **front == Front::Wanted) {
            *front = new;
        }
        let bars = self.all.values_mut().filter_map(|trip| trip.bar.as_mut());
        bars.filter(|tabs| tabs.bar == window && tabs.front == Front::Wanted)
            .for_each(|tabs| tabs.front = new);
    }

    /// From now on this picture does not change any more. It looks the same as the live one until
    /// the program draws something.
    pub fn freeze(&mut self, still: Handle) {
        for front in self.all.values_mut().flat_map(Trip::fronts_mut) {
            if let Front::Still {
                picture,
                is_still: is_still @ false,
                fade,
            } = front
                && *picture == still
            {
                (*is_still, *fade) = (true, Fade::WHOLE);
            }
        }
    }

    /// The stills that are in front of something.
    pub fn stills(&self) -> BTreeSet<Handle> {
        let fronts = self.all.values().flat_map(Trip::fronts);
        let stills = fronts.filter_map(Front::still);
        stills.map(|(picture, _)| picture).collect()
    }

    /// Has a bar go along with its window if that is on its way. `place` is where it belongs in
    /// the end. Says where it belongs now.
    pub fn attach(&mut self, bar: Handle, window: Handle, place: Rect) -> Rect {
        let is_it = |trip: &&mut Trip| trip.bar.is_some_and(|tabs| tabs.bar == bar);
        let others = self.all.values_mut().filter(is_it);
        let last = others.filter_map(|trip| trip.bar.take()).last();
        let Some(trip) = self.all.get_mut(&window) else {
            return place;
        };
        let tabs = Tabs::new(bar, place, trip.to);
        let now = tabs.place(trip.from);
        let is_there = trip.has_been_asked();
        let changes_size = !is_there && now.size().round() != place.size().round();
        trip.bar = Some(tabs.ready(last.map(|last| last.front), changes_size));
        if is_there { place } else { now }
    }

    /// Has all windows be where they belong, without anything to see.
    pub fn jump(&mut self) -> Vec<Order> {
        self.views = Views::default();
        last_orders(std::mem::take(&mut self.all))
    }

    fn forget_views(&mut self) {
        let all = &self.all;
        let is_needed = |screen| all.values().any(|trip| trip.screen == Some(screen));
        self.views.retain(is_needed);
    }
}

/// What windows and bars still have to hear if nobody is to see any more how they get there.
fn last_orders(trips: BTreeMap<Handle, Trip>) -> Vec<Order> {
    let waiting = trips.into_iter().filter(|(_, trip)| !trip.has_been_asked());
    let orders = waiting.flat_map(|(window, trip)| trip.orders(window));
    orders.collect()
}

#[cfg(test)]
mod tests;
