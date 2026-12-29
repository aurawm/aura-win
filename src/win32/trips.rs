//! Where the pictures of gliding windows are, and when the windows themselves are asked to go. This
//! only thinks, and does not ask Windows for anything.
//!
//! A program that gets another size has to draw its window anew. Many begin with nothing, and then
//! it comes piece by piece. Nobody is to see that. So a still, a picture that does not change any
//! more, is in front of the live one before the program hears of its new size, and fades once it
//! has had time to draw.

use std::collections::BTreeMap;

use super::curtain::Moved;
use crate::geom::{Rect, Vec2, vec2};
use crate::glide::Glide;
use crate::manager::{Handle, is_same};

/// How long a picture waits at its goal for a window that has not done anything yet, counted from
/// when that was asked, in seconds.
const PATIENCE: f64 = 0.5;
/// How long a program gets to draw its window after that has its new size, in seconds.
const EFFORT: f64 = 0.1;
/// How long a still takes to fade, in seconds. If there is time, it does so at the end of the way,
/// where the picture hardly moves any more.
const BLEND: f64 = 0.1;

/// The bar above a window, with its tabs.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tabs {
    bar: Handle,
    /// How far it is from the corner of the window, and how much wider it is.
    offset: Vec2,
    wider: f64,
    height: f64,
}

impl Tabs {
    /// `place` is where it belongs if the window is at `outer`.
    fn new(bar: Handle, place: Rect, outer: Rect) -> Self {
        Self {
            bar,
            offset: place.min() - outer.min(),
            wider: place.w - outer.w,
            height: place.h,
        }
    }

    /// The other way round.
    fn place(&self, outer: Rect) -> Rect {
        let size = vec2(outer.w + self.wider, self.height);
        Rect::from_min_size(outer.min() + self.offset, size)
    }
}

/// Rounds all edges, so that windows next to each other stay so.
fn in_pixels(place: Rect) -> Rect {
    let (min, max) = (place.min().round(), place.max().round());
    Rect::from_min_size(min, max - min)
}

pub fn around(a: Rect, b: Rect) -> Rect {
    let (min, max) = (a.min().min(b.min()), a.max().max(b.max()));
    Rect::from_min_size(min, max - min)
}

pub fn is_inside(part: Rect, whole: Rect) -> bool {
    around(part, whole) == whole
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
        opacity: f64,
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
    fn is_shut(self) -> bool {
        match self {
            Self::Nothing => true,
            Self::Wanted => false,
            Self::Still {
                is_still, opacity, ..
            } => is_still && opacity >= 1.0,
        }
    }

    /// Fades for so many seconds, or comes back.
    fn turn(&mut self, is_to_fade: bool, seconds: f64) {
        let Self::Still {
            is_still: true,
            opacity,
            ..
        } = self
        else {
            return;
        };
        let step = seconds / BLEND;
        *opacity = (*opacity + if is_to_fade { -step } else { step }).clamp(0.0, 1.0);
        if *opacity <= 0.0 {
            *self = Self::Nothing;
        }
    }

    /// The still, and how much of it there is to be seen.
    pub fn still(self) -> Option<(Handle, f64)> {
        match self {
            Self::Still {
                picture, opacity, ..
            } => Some((picture, opacity)),
            _ => None,
        }
    }
}

/// A window whose picture is on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trip {
    glide: Glide,
    /// How long that is to take.
    time: f64,
    /// Whether one has seen the picture move.
    has_started: bool,
    /// Where the window itself was before it was asked to go to the goal, and when that was.
    from: Rect,
    asked_at: Option<f64>,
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
    pub fn new(from: Rect, to: Rect, now: f64, time: f64, last: Option<Self>) -> Option<Self> {
        let glide = match &last {
            Some(last) => last.glide.turn(to, now, time),
            None => Glide::new(from, to, now, time),
        };
        let changes_size = from.size().round() != to.size().round();
        glide.map(|glide| Self {
            glide,
            time,
            has_started: last.is_some_and(|last| last.has_started),
            from,
            asked_at: None,
            earlier: last.map(|last| last.glide.goal()),
            real: from,
            since: now,
            front: Front::new(last.map(|last| last.front), changes_size),
            bar: last.and_then(|last| last.bar),
        })
    }

    pub fn goal(&self) -> Rect {
        self.glide.goal()
    }

    pub fn has_been_asked(&self) -> bool {
        self.asked_at.is_some()
    }

    /// All of the screen where there may be something to see of it.
    fn region(&self, now: f64) -> Rect {
        let goal = self.glide.goal();
        let windows = around(around(self.from, goal), in_pixels(self.glide.place(now)));
        self.bar.map_or(windows, |tabs| {
            around(windows, around(tabs.place(self.from), tabs.place(goal)))
        })
    }

    fn is_behind(&self, curtain: Option<Rect>, now: f64) -> bool {
        curtain.is_some_and(|curtain| is_inside(self.region(now), curtain))
    }

    /// Where the window itself and its bar belong.
    pub fn orders(&self, window: Handle) -> impl Iterator<Item = Order> + use<> {
        let goal = self.glide.goal();
        let bar = self.bar.map(|tabs| (tabs.bar, tabs.place(goal)));
        [(window, goal)].into_iter().chain(bar)
    }

    /// Goes on while the window itself is at `real`, `seconds` after the last picture. Says whether
    /// there is still something else to see than the window where it is.
    fn step(&mut self, real: Rect, now: f64, seconds: f64) -> bool {
        if real != self.real {
            (self.real, self.since) = (real, now);
        }
        let (goal, is_over) = (self.glide.goal(), self.glide.is_over(now));
        let Some(asked_at) = self.asked_at else {
            self.front.turn(false, seconds);
            return true;
        };
        if is_same(real, goal) {
            let has_drawn = now >= self.since + EFFORT && now >= self.glide.end() - BLEND;
            self.front.turn(has_drawn, seconds);
            return !is_over || self.front != Front::Nothing;
        }
        let is_late = |earlier| is_same(real, earlier);
        if real == self.from || self.earlier.is_some_and(is_late) {
            // Its program has not got to it yet.
            return !is_over || now - asked_at < PATIENCE;
        }
        // It does not want that size, or somebody else has moved it.
        let turned = self.glide.turn(real, now, self.time);
        self.glide = turned.unwrap_or_else(|| Glide::ended(real, now, self.time));
        turned.is_some() || self.front != Front::Nothing
    }
}

/// A window, and where it is to go.
pub type Order = (Handle, Rect);

#[derive(Default)]
pub struct Trips {
    pub all: BTreeMap<Handle, Trip>,
    /// When the last picture was.
    pub last: f64,
    pub is_over: bool,
}

impl Trips {
    pub fn region(&self) -> Option<Rect> {
        let regions = self.all.values().map(|trip| trip.region(self.last));
        regions.reduce(around)
    }

    /// Where the pictures are to be at `now`, unless they show windows where they are. `real` says
    /// where a window itself is, if something may happen to it.
    pub fn go_on(
        &mut self,
        now: f64,
        visible: Option<Rect>,
        real: impl Fn(Handle) -> Option<Rect>,
    ) -> BTreeMap<Handle, Moved> {
        let last = std::mem::replace(&mut self.last, now);
        let mut places = BTreeMap::new();
        self.all.retain(|window, trip| {
            if !trip.has_started {
                trip.has_started = trip.is_behind(visible, now);
                // The picture before this one has shown it where it was.
                trip.glide = trip
                    .glide
                    .starting(if trip.has_started { last } else { now });
            }
            let goes_on = real(*window).is_some_and(|real| trip.step(real, now, now - last));
            if goes_on {
                let place = in_pixels(trip.glide.place(now));
                let still = trip.front.still();
                places.insert(*window, Moved { place, still });
                let bar = trip.bar.map(|tabs| (tabs.bar, tabs.place(place).into()));
                places.extend(bar);
            }
            goes_on
        });
        places
    }

    /// Which windows are to go to their place now, because nobody sees that any more.
    pub fn ask(&mut self, safe: Option<Rect>, real: impl Fn(Handle) -> Option<Rect>) -> Vec<Order> {
        let now = self.last;
        let mut orders = Vec::new();
        for (window, trip) in &mut self.all {
            let is_hidden = trip.front.is_shut() && trip.is_behind(safe, now);
            if trip.asked_at.is_some() || !is_hidden {
                continue;
            }
            if let Some(real) = real(*window) {
                (trip.from, trip.asked_at) = (real, Some(now));
                orders.extend(trip.orders(*window));
            }
        }
        orders
    }

    /// Which windows need a still.
    pub fn without_still(&self) -> Vec<Handle> {
        let all = self.all.iter();
        let are_waiting = all.filter(|(_, trip)| trip.front == Front::Wanted);
        are_waiting.map(|(window, _)| *window).collect()
    }

    /// There is a picture that is about to become a still, or none.
    pub fn take_still(&mut self, window: Handle, picture: Option<Handle>) {
        if let Some(trip) = self.all.get_mut(&window) {
            trip.front = picture.map_or(Front::Nothing, |picture| Front::Still {
                picture,
                is_still: false,
                opacity: 0.0,
            });
        }
    }

    /// From now on this picture does not change any more. It looks the same as the live one until
    /// the program draws something.
    pub fn freeze(&mut self, still: Handle) {
        for trip in self.all.values_mut() {
            if let Front::Still {
                picture,
                is_still: is_still @ false,
                opacity,
            } = &mut trip.front
                && *picture == still
            {
                (*is_still, *opacity) = (true, 1.0);
            }
        }
    }

    pub fn needs(&self, still: Handle) -> bool {
        let stills = self.all.values().filter_map(|trip| trip.front.still());
        { stills }.any(|(picture, _)| picture == still)
    }

    /// Has a bar go along with its window if that is on its way. `place` is where it belongs in
    /// the end. Says where it belongs now.
    pub fn attach(&mut self, bar: Handle, window: Handle, place: Rect) -> Rect {
        let is_it = |trip: &&mut Trip| trip.bar.is_some_and(|tabs| tabs.bar == bar);
        for trip in self.all.values_mut().filter(is_it) {
            trip.bar = None;
        }
        let Some(trip) = self.all.get_mut(&window) else {
            return place;
        };
        let tabs = Tabs::new(bar, place, trip.glide.goal());
        trip.bar = Some(tabs);
        match trip.asked_at {
            Some(_) => place,
            None => tabs.place(trip.from),
        }
    }

    /// Has all windows be where they belong, without anything to see.
    pub fn jump(&mut self) -> Vec<Order> {
        let all = std::mem::take(&mut self.all).into_iter();
        let waiting = all.filter(|(_, trip)| trip.asked_at.is_none());
        let orders = waiting.flat_map(|(window, trip)| trip.orders(window));
        orders.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Handle = Handle(1);
    const BAR: Handle = Handle(3);
    const STILL: Handle = Handle(4);
    const FROM: Rect = Rect::new(0.0, 0.0, 500.0, 400.0);
    const TO: Rect = Rect::new(1000.0, 200.0, 800.0, 300.0);
    const SCREEN: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    const TIME: f64 = 0.2;
    const PICTURE: f64 = 1.0 / 60.0;

    fn trip(from: Rect, to: Rect, last: Option<Trip>) -> Trip {
        Trip::new(from, to, 0.0, TIME, last).unwrap()
    }

    /// One window behind a curtain, which does what it is asked a while later.
    struct Scene {
        trips: Trips,
        window: Rect,
        delay: f64,
        /// When it does what.
        queue: Vec<(f64, Rect)>,
        now: f64,
        count: u32,
        /// What there is if somebody needs one, and since which picture.
        still: Option<Handle>,
        still_since: u32,
    }

    impl Scene {
        fn new(delay: f64) -> Self {
            let all = [(WINDOW, trip(FROM, TO, None))].into();
            Self {
                trips: Trips {
                    all,
                    ..Trips::default()
                },
                window: FROM,
                delay,
                queue: Vec::new(),
                now: 0.0,
                count: 0,
                still: Some(STILL),
                still_since: 0,
            }
        }

        /// Where the pictures are next, and what the windows are asked then. `answer` says what
        /// a window makes of a place.
        fn step(&mut self, answer: impl Fn(Rect) -> Rect) -> (BTreeMap<Handle, Moved>, Vec<Order>) {
            self.now += PICTURE;
            let since = |least| (self.count >= least).then_some(SCREEN);
            let (visible, safe) = (since(1), since(2));
            self.count += 1;
            let due = |(at, _): &(f64, Rect)| *at <= self.now;
            while self.queue.first().is_some_and(due) {
                self.window = answer(self.queue.remove(0).1);
            }
            for window in self.trips.without_still() {
                self.trips.take_still(window, self.still);
                self.still_since = self.count;
            }
            if self.count >= self.still_since + 2 {
                self.trips.freeze(STILL);
            }
            let places = self.trips.go_on(self.now, visible, |_| Some(self.window));
            let orders = self.trips.ask(safe, |_| Some(self.window));
            let at = self.now + self.delay;
            self.queue.extend(orders.iter().map(|(_, to)| (at, *to)));
            (places, orders)
        }

        /// The same, with the window itself if there is no picture of it.
        fn picture(&mut self, answer: impl Fn(Rect) -> Rect) -> (Rect, Vec<Order>) {
            let (places, orders) = self.step(answer);
            let place = places.get(&WINDOW).map(|moved| moved.place);
            (place.unwrap_or(self.window), orders)
        }

        fn film(&mut self, count: usize, answer: impl Fn(Rect) -> Rect) -> Vec<Rect> {
            (0..count).map(|_| self.picture(&answer).0).collect()
        }

        /// How much there is to be seen of the still, picture by picture, and whether the window
        /// has got its new size meanwhile and for how long.
        fn stills(&mut self, count: usize) -> Vec<(f64, Option<f64>)> {
            let mut since = None;
            let mut picture = |_| {
                let moved = self.step(|to| to).0.get(&WINDOW).copied();
                if self.window == TO {
                    since = since.or(Some(self.now));
                }
                let still = moved.and_then(|moved| moved.still);
                (
                    still.map_or(0.0, |still| still.1),
                    since.map(|since| self.now - since),
                )
            };
            (0..count).map(&mut picture).collect()
        }
    }

    fn longest_step(film: &[Rect]) -> f64 {
        let step = |two: &[Rect]| {
            let (min, max) = (two[1].min() - two[0].min(), two[1].max() - two[0].max());
            min.length().max(max.length())
        };
        film.windows(2).map(step).fold(0.0, f64::max)
    }

    #[test]
    fn a_window_only_hears_of_it_once_the_curtain_hides_it() {
        let mut scene = Scene::new(0.0);
        assert_eq!(scene.picture(|to| to), (FROM, vec![]));
        // The curtain is there, and the picture moves.
        let (second, orders) = scene.picture(|to| to);
        assert!(second.x > FROM.x && orders.is_empty());
        assert_eq!(scene.picture(|to| to).1, [(WINDOW, TO)]);
        // Once is enough.
        for _ in 0..60 {
            assert!(scene.picture(|to| to).1.is_empty());
        }
        assert!(scene.trips.all.is_empty());
    }

    #[test]
    fn one_does_not_see_how_long_the_program_takes() {
        let films = [0.0, 0.03, 0.1, 0.24].map(|delay| Scene::new(delay).film(30, |to| to));
        assert!(films.iter().all(|film| *film == films[0]), "{films:?}");
        let film = &films[0];
        assert!(film.windows(2).all(|two| two[1].x >= two[0].x), "{film:?}");
        assert!(longest_step(film) < 300.0, "{film:?}");
        assert_eq!(film[29], TO);
        // If it takes even longer, the picture waits for it, but not forever.
        assert_eq!(Scene::new(0.4).film(60, |to| to)[..30], film[..]);
        let hung = Scene::new(9.0).film(60, |to| to);
        assert_eq!((hung[25], hung[59]), (TO, FROM));
    }

    #[test]
    fn a_picture_ends_where_its_window_really_is() {
        // This one is never narrower than that, and only comes in whole characters.
        let least = |to: Rect| Rect::new(to.x, to.y, to.w.max(1000.0), to.h - 13.0);
        for delay in [0.0, 0.05, 0.1] {
            let mut scene = Scene::new(delay);
            let film = scene.film(60, least);
            assert_eq!(film[59], least(TO));
            assert!(longest_step(&film) < 300.0, "{film:?}");
            // It does not get there with a jump.
            assert!(longest_step(&film[10..]) < 60.0, "{film:?}");
        }
    }

    #[test]
    fn a_picture_does_not_go_where_its_window_was_to_go_before() {
        let middle = Rect::new(300.0, 0.0, 500.0, 400.0);
        let mut scene = Scene::new(0.08);
        let last = Trip {
            has_started: true,
            asked_at: Some(0.0),
            ..trip(FROM, middle, None)
        };
        scene.trips.all = [(WINDOW, trip(FROM, TO, Some(last)))].into();
        // It has not even begun with that.
        scene.queue = vec![(0.07, middle)];
        let film = scene.film(60, |to| to);
        assert!(film.windows(2).all(|two| two[1].x >= two[0].x), "{film:?}");
        assert_eq!(film[59], TO);
    }

    #[test]
    fn one_does_not_see_a_program_draw() {
        for delay in [0.0, 0.05, 0.2] {
            let stills = Scene::new(delay).stills(60);
            for (still, since) in &stills {
                // Nothing of the live picture until the program has had time to draw.
                let is_hidden = since.is_none_or(|since| since < EFFORT);
                assert!(!is_hidden || since.is_none() || *still == 1.0, "{stills:?}");
            }
            // Then it fades, without a jump and without coming back.
            let fading = &stills[stills
                .iter()
                .position(|(_, since)| since.is_some())
                .unwrap()..];
            let steps = fading.windows(2).map(|two| two[0].0 - two[1].0);
            let is_even = |step: f64| (-1e-9..=PICTURE / BLEND + 1e-9).contains(&step);
            assert!({ steps }.all(is_even), "{stills:?}");
            assert_eq!(stills[59].0, 0.0);
        }
    }

    #[test]
    fn a_window_has_to_wait_for_its_still() {
        let mut scene = Scene::new(0.0);
        assert_eq!(scene.trips.without_still(), [WINDOW]);
        // One that is only about to become one hides nothing.
        scene.trips.take_still(WINDOW, Some(STILL));
        for _ in 0..3 {
            scene.trips.go_on(0.1, Some(SCREEN), |_| Some(FROM));
            assert!(scene.trips.ask(Some(SCREEN), |_| Some(FROM)).is_empty());
        }
        assert!(scene.trips.needs(STILL) && scene.trips.without_still().is_empty());
        scene.trips.freeze(STILL);
        let orders = scene.trips.ask(Some(SCREEN), |_| Some(FROM));
        assert_eq!(orders, [(WINDOW, TO)]);
    }

    #[test]
    fn windows_also_glide_without_stills() {
        // Windows does not make any, or a window only moves and there is nothing to draw.
        let mut scene = Scene::new(0.0);
        scene.still = None;
        let mut only_moves = Scene::new(0.0);
        let beside = FROM.translated(vec2(700.0, 0.0));
        only_moves.trips.all = [(WINDOW, trip(FROM, beside, None))].into();
        assert!(only_moves.trips.without_still().is_empty());
        for (mut scene, goal) in [(scene, TO), (only_moves, beside)] {
            scene.film(2, |to| to);
            assert_eq!(scene.picture(|to| to).1, [(WINDOW, goal)]);
            assert_eq!(scene.film(40, |to| to)[39], goal);
            assert!(scene.trips.all.is_empty());
        }
    }

    #[test]
    fn a_still_comes_back_before_a_window_changes_again() {
        let mut scene = Scene::new(0.0);
        // It has begun to fade.
        let half = (0..60).find(|_| {
            let still = scene.step(|to| to).0[&WINDOW].still;
            still.is_some_and(|(_, opacity)| (0.2..0.8).contains(&opacity))
        });
        assert!(half.is_some());
        let last = scene.trips.all.get(&WINDOW).copied();
        let next = Trip::new(scene.window, FROM, scene.now, TIME, last).unwrap();
        scene.trips.all.insert(WINDOW, next);
        assert!(scene.trips.without_still().is_empty());
        let mut last = 0.0;
        loop {
            let (places, orders) = scene.step(|to| to);
            let opacity = places[&WINDOW].still.unwrap().1;
            assert!(opacity > last);
            last = opacity;
            if !orders.is_empty() {
                break;
            }
        }
        assert_eq!(last, 1.0);
        scene.film(60, |to| to);
        assert!(scene.trips.all.is_empty() && scene.window == FROM);
    }

    #[test]
    fn a_window_that_somebody_takes_is_where_it_is() {
        let mut scene = Scene::new(0.0);
        scene.film(5, |to| to);
        let places = scene.trips.go_on(0.1, Some(SCREEN), |_| None);
        assert!(places.is_empty());
        assert!(scene.trips.all.is_empty());
    }

    #[test]
    fn nothing_moves_where_there_is_no_curtain() {
        let mut trips = Trips {
            all: [(WINDOW, trip(FROM, TO, None))].into(),
            ..Trips::default()
        };
        let small = Some(Rect::new(0.0, 0.0, 1000.0, 1000.0));
        for picture in 1..60 {
            let places = trips.go_on(f64::from(picture) * PICTURE, small, |_| Some(FROM));
            assert_eq!(places[&WINDOW].place, FROM);
            assert!(trips.ask(small, |_| Some(FROM)).is_empty());
        }
        assert_eq!(trips.region(), Some(around(FROM, TO)));
        assert_eq!(trips.jump(), [(WINDOW, TO)]);
    }

    #[test]
    fn a_bar_is_always_right_above_its_window() {
        // The window has an invisible edge of 7 px on both sides.
        let above = |outer: Rect| Rect::new(outer.x + 7.0, outer.y - 26.0, outer.w - 14.0, 26.0);
        let mut scene = Scene::new(0.0);
        assert_eq!(scene.trips.attach(BAR, Handle(2), above(TO)), above(TO));
        // It stays where it is until the curtain hides it as well.
        assert_eq!(scene.trips.attach(BAR, WINDOW, above(TO)), above(FROM));
        let mut orders = Vec::new();
        for _ in 0..10 {
            let (places, new) = scene.step(|to| to);
            assert_eq!(places[&BAR], above(places[&WINDOW].place).into());
            orders.extend(new);
        }
        // That is above the screen at first, so the curtain has to be larger.
        assert_eq!(orders, []);
        assert_eq!(scene.trips.jump(), [(WINDOW, TO), (BAR, above(TO))]);
    }

    #[test]
    fn a_bar_goes_with_the_window_that_can_be_seen() {
        let bar = Rect::new(1000.0, 174.0, 800.0, 26.0);
        let mut trips = Trips::default();
        let (one, other) = (Handle(1), Handle(2));
        trips.all = [one, other].map(|w| (w, trip(FROM, TO, None))).into();
        trips.attach(BAR, one, bar);
        trips.attach(BAR, other, bar);
        assert_eq!(trips.all[&one].bar, None);
        assert_eq!(trips.all[&other].bar.map(|tabs| tabs.bar), Some(BAR));
        if let Some(trip) = trips.all.get_mut(&other) {
            trip.asked_at = Some(0.0);
        }
        // Its own window is there already, and only the picture is not.
        assert_eq!(trips.attach(BAR, other, bar), bar);
    }
}
