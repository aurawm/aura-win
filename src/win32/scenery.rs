//! Where everything in the overview is at a moment, and how it gets there. This only thinks, and
//! does not ask Windows for anything.
//!
//! Every screen has a map with its whole workspace, as large as that is without the overview.
//! Opening it makes the map smaller, and all windows on it with it. The parts of the workspace are
//! not on there: they only appear below the windows, right where they belong.

use std::collections::BTreeMap;

use super::in_pixels;
use crate::geom::{Rect, Vec2};
use crate::glide::{Glide, Pace};
use crate::manager::{Handle, Overview, Thing, What};

/// How well one sees the parts of a workspace, and how much lighter the one is that somebody has
/// chosen.
const CELL: f64 = 0.55;
const CHOSEN: f64 = 0.16;
/// The window in the hand does not hide all of what is below it.
const CARRIED: f64 = 0.85;
/// How wide the frame around what is marked is, in px.
const FRAME: f64 = 3.0;

/// What something is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    Window(Handle),
    Cell,
    /// On top of a cell.
    Light,
    Tabs,
    /// The frame around what is marked, above and below it.
    Edge,
    /// The same on the left and on the right.
    Side,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub paint: Paint,
    /// In whole pixels.
    pub place: Rect,
    /// The part of that place where there is something to be seen of it.
    pub seen: Rect,
    /// From 0 to 1.
    pub opacity: f64,
}

/// The whole workspace of a screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Map {
    /// Where it is without the overview.
    near: Rect,
    glide: Glide,
}

impl Map {
    /// Where something on the map is on the screens.
    fn show(&self, rect: Rect, now: f64) -> Rect {
        let (place, zoom) = self.lies_at(now);
        Rect::from_min_size(place + rect.min().scale(zoom), rect.size().scale(zoom))
    }

    /// Where on the map something is that is there on the screens.
    fn find(&self, rect: Rect, now: f64) -> Rect {
        let (place, zoom) = self.lies_at(now);
        let corner = (rect.min() - place).unscale(zoom);
        Rect::from_min_size(corner, rect.size().unscale(zoom))
    }

    /// How much smaller it is across and down is not quite the same: bars take up space.
    fn lies_at(&self, now: f64) -> (Vec2, Vec2) {
        let place = self.glide.place(now);
        (place.min(), place.size().unscale(self.near.size()))
    }
}

/// What places are counted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Base {
    /// The map of a screen.
    Map(usize),
    Cursor,
}

/// Something on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Actor {
    glide: Glide,
    /// The part of it that is to be seen. In the hand that is all of it.
    seen: Glide,
    base: Base,
}

pub struct Scenery {
    overview: Overview,
    maps: Vec<Map>,
    actors: BTreeMap<What, Actor>,
    /// What is below the windows. That stays until the overview is gone.
    floor: Vec<Stroke>,
    /// How much there is of what only the overview has, from 0 to 1.
    presence: f64,
    last: f64,
}

impl Scenery {
    /// Everything is where it is without the overview, for now.
    pub fn new(overview: Overview, now: f64) -> Self {
        let maps = areas(&overview).into_iter().map(|(near, _)| Map {
            near,
            glide: Glide::ended(near, now, Pace::spring(overview.time)),
        });
        let mut scenery = Self {
            maps: maps.collect(),
            overview: Overview::default(),
            actors: BTreeMap::new(),
            floor: floor(&overview),
            presence: 0.0,
            last: now,
        };
        scenery.actors = scenery.next_actors(&overview, &scenery.maps, now, Vec2::ZERO);
        scenery.overview = overview;
        scenery
    }

    /// There is something new to see. What is there already goes to its new place.
    pub fn change(&mut self, overview: Overview, now: f64, cursor: Vec2) {
        if !self.is_moving() {
            // Until now nothing has moved, however long that was.
            self.last = now;
        }
        let pace = Pace::spring(overview.time);
        let maps = areas(&overview).into_iter().enumerate();
        let maps = maps.map(|(screen, (near, place))| {
            let last = self
                .maps
                .get(screen)
                .map(|map| turned(map.glide, place, now, pace));
            let glide = last.unwrap_or_else(|| Glide::ended(place, now, pace));
            Map { near, glide }
        });
        let maps: Vec<_> = maps.collect();
        self.actors = self.next_actors(&overview, &maps, now, cursor);
        self.maps = maps;
        if overview.is_open {
            self.floor = floor(&overview);
        }
        self.overview = overview;
    }

    /// How everything goes on that is not a part of a workspace.
    fn next_actors(
        &self,
        overview: &Overview,
        maps: &[Map],
        now: f64,
        cursor: Vec2,
    ) -> BTreeMap<What, Actor> {
        let things = overview.things.iter();
        let next = things.filter_map(|thing| {
            let map = maps.get(thing.screen)?;
            let hold = overview
                .carried
                .filter(|(it, _)| thing.what == What::Window(*it));
            let (base, goals) = match hold {
                Some((_, hold)) => {
                    let place = Rect::from_min_size(Vec2::ZERO - hold, thing.place.size());
                    (Base::Cursor, [place; 2])
                }
                None => (Base::Map(thing.screen), on_map(thing, map)),
            };
            let pace = Pace::spring(overview.time);
            let last = self.actors.get(&thing.what);
            let places = last.map(|last| self.places(last, now, cursor));
            let glide = |index: usize| {
                let to = goals[index];
                let ended = || Glide::ended(to, now, pace);
                let (Some(last), Some(places)) = (last, places) else {
                    return ended();
                };
                if last.base == base {
                    return turned([last.glide, last.seen][index], to, now, pace);
                }
                let from = match base {
                    Base::Map(_) => map.find(places[index], now),
                    Base::Cursor => places[index].translated(Vec2::ZERO - cursor),
                };
                Glide::new(from, to, now, pace).unwrap_or_else(ended)
            };
            let (glide, seen) = (glide(0), glide(1));
            Some((thing.what, Actor { glide, seen, base }))
        });
        next.collect()
    }

    /// Where on the screens something is, and the part of that where one sees it.
    fn places(&self, actor: &Actor, now: f64, cursor: Vec2) -> [Rect; 2] {
        [actor.glide, actor.seen].map(|glide| {
            let place = glide.place(now);
            match actor.base {
                Base::Map(screen) => {
                    (self.maps.get(screen)).map_or(place, |map| map.show(place, now))
                }
                Base::Cursor => place.translated(cursor),
            }
        })
    }

    /// One more picture is about to be shown.
    pub fn go_on(&mut self, now: f64) {
        let seconds = now - std::mem::replace(&mut self.last, now);
        let step = match self.overview.time > 0.0 {
            true => seconds / self.overview.time,
            false => 1.0,
        };
        let step = if self.overview.is_open { step } else { -step };
        self.presence = (self.presence + step).clamp(0.0, 1.0);
    }

    pub fn is_open(&self) -> bool {
        self.overview.is_open
    }

    pub fn is_carrying(&self) -> bool {
        self.overview.carried.is_some()
    }

    /// Whether it does not look the same all the time.
    pub fn is_moving(&self) -> bool {
        let is_there = self.presence == f64::from(u8::from(self.overview.is_open));
        let actors = self.actors.values();
        let mut glides = (self.maps.iter().map(|map| &map.glide))
            .chain(actors.flat_map(|actor| [&actor.glide, &actor.seen]));
        !is_there || !glides.all(|glide| glide.is_over(self.last))
    }

    /// The parts of all workspaces, and how well one sees all of that. What there is to be drawn
    /// with is always the same.
    pub fn floor(&self) -> (&[Stroke], f64) {
        (&self.floor, self.presence)
    }

    /// Everything in front of that, back to front. What there is to be drawn with only changes if
    /// there is something else to see, so that nobody has to begin anew all the time.
    pub fn strokes(&self, cursor: Vec2) -> Vec<Stroke> {
        let things = self.overview.things.iter().filter_map(|thing| {
            let paint = match thing.what {
                What::Cell { .. } => return None,
                What::Tabs(_) => Paint::Tabs,
                What::Window(window) => Paint::Window(window),
            };
            let actor = self.actors.get(&thing.what)?;
            let is_held = actor.base == Base::Cursor;
            let places = self.places(actor, self.last, cursor);
            let opacity = if is_held { CARRIED } else { 1.0 };
            Some((is_held, cut(paint, places, opacity)))
        });
        let (held, lying): (Vec<_>, Vec<_>) = things.partition(|(is_held, _)| *is_held);
        let own = |(_, stroke)| stroke;
        let (held, lying) = (held.into_iter().map(own), lying.into_iter().map(own));
        lying.chain(self.mark(cursor)).chain(held).collect()
    }

    /// The four sides of the frame. Without one they are there as well, but one does not see them.
    fn mark(&self, cursor: Vec2) -> [Stroke; 4] {
        let mut things = self.overview.things.iter();
        let marked = things.find(|it| Some(it.what) == self.overview.marked);
        let place = marked.map(|it| match self.actors.get(&it.what) {
            Some(actor) => self.places(actor, self.last, cursor)[1],
            None => it.place,
        });
        let opacity = if place.is_some() { self.presence } else { 0.0 };
        let sides = frame(in_pixels(place.unwrap_or_default()));
        sides.map(|(paint, side)| stroke(paint, side, opacity))
    }
}

/// The parts of all workspaces, each with the light on the one that somebody has chosen.
fn floor(overview: &Overview) -> Vec<Stroke> {
    let is_cell = |it: &&Thing| matches!(it.what, What::Cell { .. });
    let cells = || overview.things.iter().filter(is_cell);
    let screens = areas(overview).len();
    let light = |screen| {
        let mut own = cells().filter(move |it| it.screen == screen);
        let chosen = own.find(|it| overview.chosen.contains(&it.what));
        let opacity = if chosen.is_some() { CHOSEN } else { 0.0 };
        let place = chosen.map_or(Rect::default(), |it| it.place);
        stroke(Paint::Light, place, opacity)
    };
    let all = cells().map(|it| stroke(Paint::Cell, it.place, CELL));
    all.chain((0..screens).map(light)).collect()
}

/// For each screen, where the map is without the overview and now.
fn areas(overview: &Overview) -> Vec<(Rect, Rect)> {
    let mut all: BTreeMap<usize, (Rect, Rect)> = BTreeMap::new();
    for thing in &overview.things {
        if let What::Cell { screen, .. } = thing.what {
            let (near, place) = all.entry(screen).or_insert((thing.near, thing.place));
            (*near, *place) = (near.around(thing.near), place.around(thing.place));
        }
    }
    all.into_values().collect()
}

/// Where something is on the map, and the part of that where one is to see it.
fn on_map(thing: &Thing, map: &Map) -> [Rect; 2] {
    let nowhere = Rect::from_min_size(thing.near.min(), Vec2::ZERO);
    let seen = thing.near.within(thing.within).unwrap_or(nowhere);
    [thing.near, seen].map(|place| place.translated(Vec2::ZERO - map.near.min()))
}

/// Goes on to `to`, if that is somewhere else.
fn turned(glide: Glide, to: Rect, now: f64, pace: Pace) -> Glide {
    if glide.goal() == to {
        return glide;
    }
    glide
        .turn(to, now, pace)
        .unwrap_or_else(|| Glide::ended(to, now, pace))
}

fn stroke(paint: Paint, place: Rect, opacity: f64) -> Stroke {
    cut(paint, [place; 2], opacity)
}

/// Something of which one only sees the second of these.
fn cut(paint: Paint, places: [Rect; 2], opacity: f64) -> Stroke {
    let [place, seen] = places.map(in_pixels);
    let nowhere = Rect::from_min_size(place.min(), Vec2::ZERO);
    Stroke {
        paint,
        place,
        // On the way it may be a bit off.
        seen: seen.within(place).unwrap_or(nowhere),
        opacity,
    }
}

/// The four sides around something.
fn frame(place: Rect) -> [(Paint, Rect); 4] {
    let Rect { x, y, w, h } = place;
    let whole = w + 2.0 * FRAME;
    [
        (Paint::Edge, Rect::new(x - FRAME, y - FRAME, whole, FRAME)),
        (Paint::Edge, Rect::new(x - FRAME, y + h, whole, FRAME)),
        (Paint::Side, Rect::new(x - FRAME, y, FRAME, h)),
        (Paint::Side, Rect::new(x + w, y, FRAME, h)),
    ]
}

#[cfg(test)]
mod tests;
