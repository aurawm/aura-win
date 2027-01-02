//! How a window gets from one place to another so that one can follow it with one's eyes.
//!
//! Each of its edges glides, either as if a spring pulled it that comes to rest without swinging, or
//! smoothly, as slow at the beginning as in the end. All of them take the same time, so windows that
//! are next to each other stay so. If the window is to go somewhere else meanwhile, it turns without a
//! jolt. That is always up to a spring, because one that begins slowly would have to stop first.

use crate::curve::{Curve, Point};
use crate::geom::{Rect, Vec2, vec2};
use serde::Deserialize;

/// How fast the spring pulls: with this, one part in a hundred of the way is left after the time
/// that a glide is said to take.
const PACE: f64 = 6.64;
/// It goes on for this many times as long. What is left then is so little and so slow that nobody
/// sees it jump.
const REST: f64 = 1.25;
/// In so many pieces a compositor calculates it. That is less than half a pixel off, however long
/// the way is.
const PIECES: u32 = 24;
/// Nobody needs to follow a shorter way, in px.
const LEAST_WAY: f64 = 10.0;

/// How fast something is on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ease {
    /// Slow at first and in the end, and fast in between.
    #[default]
    Smooth,
    /// Fast at first, and slower and slower after that.
    Spring,
}

/// How something gets to its place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// How long it takes, in seconds.
    pub time: f64,
    pub ease: Ease,
}

impl Pace {
    pub fn spring(time: f64) -> Self {
        let ease = Ease::Spring;
        Self { time, ease }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    to: Rect,
    /// The corner at the top left and the one at the bottom right.
    corners: [Pull; 2],
    since: f64,
    pace: Pace,
}

/// How far a corner is from where it belongs at first, and how fast that changes, in px per
/// second.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pull {
    way: Vec2,
    speed: Vec2,
}

impl Pull {
    /// The same after so many seconds.
    fn after(self, seconds: f64, pace: Pace) -> Self {
        match pace.ease {
            Ease::Smooth => self.smoothly((seconds / pace.time).min(1.0), pace.time),
            Ease::Spring => self.pulled(seconds, PACE / pace.time),
        }
    }

    /// After this share of the time. It has rested at first.
    fn smoothly(self, share: f64, time: f64) -> Self {
        Self {
            way: self.way * (1.0 - share * share * (3.0 - 2.0 * share)),
            speed: self.way * (-6.0 * share * (1.0 - share) / time),
        }
    }

    fn pulled(self, seconds: f64, pace: f64) -> Self {
        let push = self.speed + self.way * pace;
        let rest = (-pace * seconds).exp();
        Self {
            way: (self.way + push * seconds) * rest,
            speed: (self.speed - push * (pace * seconds)) * rest,
        }
    }

    fn is_short(self) -> bool {
        self.way.x.abs().max(self.way.y.abs()) < LEAST_WAY
    }
}

impl Glide {
    /// Nothing if there is nothing to follow.
    pub fn new(from: Rect, to: Rect, now: f64, pace: Pace) -> Option<Self> {
        Self::at_speed(from, to, [Vec2::ZERO; 2], now, pace)
    }

    /// Goes on from where it is now to somewhere else.
    pub fn turn(&self, to: Rect, now: f64, pace: Pace) -> Option<Self> {
        let speeds = match self.is_over(now) {
            true => [Vec2::ZERO; 2],
            false => self.corners_at(now).map(|corner| corner.speed),
        };
        Self::at_speed(self.place(now), to, speeds, now, pace)
    }

    fn at_speed(from: Rect, to: Rect, speeds: [Vec2; 2], now: f64, pace: Pace) -> Option<Self> {
        let ways = [from.min() - to.min(), from.max() - to.max()];
        let corner = |index: usize| Pull {
            way: ways[index],
            speed: speeds[index],
        };
        let corners = [corner(0), corner(1)];
        let is_worth_it = pace.time > 0.0 && !corners.into_iter().all(Pull::is_short);
        is_worth_it.then_some(Self {
            to,
            corners,
            since: now,
            // Only from where it rests it can begin slowly.
            pace: match corners.iter().all(|corner| corner.speed == Vec2::ZERO) {
                true => pace,
                false => Pace::spring(pace.time),
            },
        })
    }

    /// It has been there for as long as it needs.
    pub fn ended(at: Rect, now: f64, pace: Pace) -> Self {
        let rest = Pull {
            way: Vec2::ZERO,
            speed: Vec2::ZERO,
        };
        Self {
            to: at,
            corners: [rest; 2],
            since: now - pace.time * REST,
            pace,
        }
    }

    /// The same, but it only starts now.
    pub fn starting(self, now: f64) -> Self {
        Self { since: now, ..self }
    }

    /// The same, but so far from there.
    pub fn translated(self, way: Vec2) -> Self {
        let to = self.to.translated(way);
        Self { to, ..self }
    }

    /// The same with each corner so far from there.
    pub fn reshaped(self, min: Vec2, max: Vec2) -> Self {
        let size = self.to.size() + max - min;
        let to = Rect::from_min_size(self.to.min() + min, size);
        Self { to, ..self }
    }

    /// Something that stays above this one: so far from its corner, so much wider, and always of
    /// the same height.
    pub fn along_the_top(self, offset: Vec2, wider: f64, height: f64) -> Self {
        let [min, max] = self.corners;
        let pull = |of: fn(Pull) -> Vec2| vec2(of(max).x, of(min).y);
        let size = vec2(self.to.w + wider, height);
        Self {
            to: Rect::from_min_size(self.to.min() + offset, size),
            corners: [
                min,
                Pull {
                    way: pull(|corner| corner.way),
                    speed: pull(|corner| corner.speed),
                },
            ],
            ..self
        }
    }

    /// The left edge, the top edge, the width and the height as time goes by.
    pub fn curves(&self) -> [Curve; 4] {
        let Rect { x, y, w, h } = self.to;
        let curve = |rest: f64, part: fn([Vec2; 2]) -> f64| {
            let [min, max] = self.corners;
            if part([min.way, max.way]) == 0.0 && part([min.speed, max.speed]) == 0.0 {
                return Curve::resting(rest);
            }
            let point = |number: u32| {
                let at = self.duration() * f64::from(number) / f64::from(PIECES);
                let [min, max] = self.corners_at(self.since + at);
                Point {
                    at,
                    value: rest + part([min.way, max.way]),
                    slope: part([min.speed, max.speed]),
                }
            };
            let points: Vec<_> = (0..=PIECES).map(point).collect();
            Curve::through(self.since, &points, rest)
        };
        [
            curve(x, |[min, _]| min.x),
            curve(y, |[min, _]| min.y),
            curve(w, |[min, max]| max.x - min.x),
            curve(h, |[min, max]| max.y - min.y),
        ]
    }

    pub fn goal(&self) -> Rect {
        self.to
    }

    /// Where the window is to be now.
    pub fn place(&self, now: f64) -> Rect {
        if self.is_over(now) {
            return self.to;
        }
        let [min, max] = self.corners_at(now).map(|corner| corner.way);
        Rect::from_min_size(self.to.min() + min, self.to.size() + max - min)
    }

    fn corners_at(&self, now: f64) -> [Pull; 2] {
        let seconds = self.passed(now);
        self.corners.map(|corner| corner.after(seconds, self.pace))
    }

    pub fn is_over(&self, now: f64) -> bool {
        self.passed(now) >= self.duration()
    }

    /// How long it takes until the window is there, in seconds.
    pub fn duration(&self) -> f64 {
        match self.pace.ease {
            Ease::Smooth => self.pace.time,
            Ease::Spring => self.pace.time * REST,
        }
    }

    /// When that is.
    pub fn end(&self) -> f64 {
        self.since + self.duration()
    }

    fn passed(&self, now: f64) -> f64 {
        (now - self.since).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Rect = Rect::new(10.0, 10.0, 945.0, 1020.0);
    const RIGHT: Rect = Rect::new(965.0, 10.0, 945.0, 1020.0);
    const WHOLE: Rect = Rect::new(10.0, 10.0, 1900.0, 1020.0);
    const TIME: f64 = 0.15;
    const PACE: Pace = Pace {
        time: TIME,
        ease: Ease::Spring,
    };
    const SMOOTH: Pace = Pace {
        ease: Ease::Smooth,
        ..PACE
    };

    #[test]
    fn it_starts_where_the_window_was_and_ends_where_it_belongs() {
        let glide = Glide::new(LEFT, RIGHT, 7.0, PACE).unwrap();
        assert_eq!(glide.place(7.0), LEFT);
        assert_eq!(glide.place(6.0), LEFT);
        let left = |now: f64| RIGHT.x - glide.place(now).x;
        assert!(
            (left(7.0 + TIME) - 9.55).abs() < 0.2,
            "{}",
            left(7.0 + TIME)
        );
        let end = 7.0 + glide.duration();
        assert!(left(end - 1e-6) < 3.0 && !glide.is_over(end - 1e-6));
        assert_eq!(glide.place(end + 1e-6), RIGHT);
        assert!(glide.is_over(end + 1e-6));
    }

    #[test]
    fn it_never_goes_back_or_too_far() {
        let glide = Glide::new(LEFT, RIGHT, 0.0, PACE).unwrap();
        let mut last = LEFT.x;
        for step in 0..=300 {
            let place = glide.place(f64::from(step) / 1000.0);
            assert!(place.x >= last && place.x <= RIGHT.x);
            assert_eq!((place.y, place.size()), (RIGHT.y, RIGHT.size()));
            last = place.x;
        }
    }

    #[test]
    fn one_that_has_ended_can_turn() {
        let glide = Glide::ended(LEFT, 3.0, PACE);
        assert!(glide.is_over(3.0) && glide.place(3.0) == LEFT && glide.goal() == LEFT);
        let next = glide.turn(RIGHT, 4.0, PACE).unwrap();
        assert_eq!((next.place(4.0), next.place(next.end())), (LEFT, RIGHT));
    }

    #[test]
    fn it_does_not_glide_if_there_is_nothing_to_see() {
        let beside = Rect::new(LEFT.x + 2.0, LEFT.y - 3.0, LEFT.w - 4.0, LEFT.h);
        assert_eq!(Glide::new(LEFT, beside, 0.0, PACE), None);
        assert_eq!(Glide::new(LEFT, RIGHT, 0.0, Pace::spring(0.0)), None);
    }

    #[test]
    fn windows_next_to_each_other_stay_so() {
        // The edge between two tiles moves, and they change from side by side to one above the
        // other.
        let narrow = Rect::new(10.0, 10.0, 600.0, 1020.0);
        let wide = Rect::new(620.0, 10.0, 1290.0, 1020.0);
        let glides = [(LEFT, narrow), (RIGHT, wide)];
        let [left, right] = glides.map(|(from, to)| Glide::new(from, to, 0.0, PACE).unwrap());
        for step in 0..100 {
            let now = f64::from(step) / 400.0;
            let (left, right) = (left.place(now), right.place(now));
            assert!((right.x - left.max().x - 10.0).abs() < 1e-6);
            assert_eq!([left.x, left.y, left.h], [10.0, 10.0, 1020.0]);
            assert!((right.max().x - RIGHT.max().x).abs() < 1e-6);
        }
    }

    #[test]
    fn a_compositor_shows_what_it_says() {
        let there = Glide::new(LEFT, RIGHT, 100.0, PACE).unwrap();
        let small = Rect::new(1500.0, 800.0, 200.0, 150.0);
        let turned = there.turn(small, 100.05, PACE).unwrap();
        let ended = Glide::ended(LEFT, 100.0, PACE);
        for glide in [there, turned, ended] {
            let curves = glide.curves();
            for step in 0..400 {
                let now = 100.05 + f64::from(step) / 1000.0;
                let Rect { x, y, w, h } = glide.place(now);
                for (curve, value) in curves.iter().zip([x, y, w, h]) {
                    assert!((curve.at(now) - value).abs() < 0.4, "{glide:?} {now}");
                }
            }
        }
        // It only has to do something for what changes.
        assert_eq!(
            there.curves().map(|curve| curve.is_resting()),
            [false, true, true, true]
        );
        assert!(ended.curves().iter().all(Curve::is_resting));
    }

    #[test]
    fn others_go_along() {
        let small = Rect::new(1500.0, 800.0, 200.0, 150.0);
        let glide = Glide::new(LEFT, small, 0.0, PACE).unwrap();
        // The part that one sees, without the edges.
        let frame = glide.reshaped(vec2(7.0, 0.0), vec2(-7.0, -7.0));
        let tabs = glide.along_the_top(vec2(7.0, -26.0), -14.0, 26.0);
        for step in 0..30 {
            let now = f64::from(step) / 100.0;
            let Rect { x, y, w, h } = glide.place(now);
            let all = [
                (frame, Rect::new(x + 7.0, y, w - 14.0, h - 7.0)),
                (tabs, Rect::new(x + 7.0, y - 26.0, w - 14.0, 26.0)),
            ];
            for (glide, wanted) in all {
                let place = glide.place(now);
                let off = [place.min() - wanted.min(), place.max() - wanted.max()];
                assert!(off.iter().all(|off| off.length() < 1e-9), "{place:?}");
            }
        }
    }

    /// However often it turns, it is never outside of all the places where it was to go, nor
    /// smaller than the smallest of them.
    #[test]
    fn it_never_swings_beyond_the_places_where_it_was_to_go() {
        let bottom = Rect::new(10.0, 525.0, 1900.0, 505.0);
        let small = Rect::new(1500.0, 800.0, 200.0, 150.0);
        let all = [
            LEFT, WHOLE, small, RIGHT, bottom, small, LEFT, bottom, WHOLE, small,
        ];
        for pause in [0.01, 0.03, 0.06, 0.1] {
            let (mut now, mut glide) = (0.0, Glide::new(RIGHT, LEFT, 0.0, PACE).unwrap());
            for to in all.into_iter().cycle().take(60) {
                for _ in 0..10 {
                    now += pause / 10.0;
                    let place = glide.place(now);
                    let is_inside = place.x > 9.99 && place.y > 9.99;
                    let is_inside = is_inside && place.max().x < 1910.01;
                    assert!(is_inside && place.max().y < 1030.01, "{place:?}");
                    assert!(place.w > 199.99 && place.h > 149.99, "{place:?}");
                }
                glide = glide.turn(to, now, PACE).unwrap_or(glide);
            }
        }
    }

    #[test]
    fn it_turns_without_a_jolt() {
        let there = Glide::new(LEFT, RIGHT, 0.0, PACE).unwrap();
        let now = 0.04;
        let back = there.turn(LEFT, now, PACE).unwrap();
        assert!((back.place(now).x - there.place(now).x).abs() < 1e-9);
        // It is as fast as before right after that.
        let step = 1e-5;
        let speed = |glide: &Glide, at: f64| (glide.place(at + step).x - glide.place(at).x) / step;
        let (before, after) = (speed(&there, now - step), speed(&back, now));
        assert!(before > 1000.0 && (after / before - 1.0).abs() < 0.01);
        assert_eq!(back.place(now + back.duration() + 1e-6), LEFT);
    }

    #[test]
    fn it_can_begin_as_slowly_as_it_ends() {
        let glide = Glide::new(LEFT, RIGHT, 7.0, SMOOTH).unwrap();
        let share = |at: f64| (glide.place(7.0 + at * TIME).x - LEFT.x) / (RIGHT.x - LEFT.x);
        for (at, wanted) in [(0.0, 0.0), (0.25, 0.15625), (0.5, 0.5), (1.0, 1.0)] {
            assert!((share(at) - wanted).abs() < 1e-9, "{at}: {}", share(at));
        }
        assert_eq!(glide.duration(), TIME);
        let curve = &glide.curves()[0];
        for step in 0..=200 {
            let now = 7.0 + f64::from(step) / 1000.0;
            assert!((curve.at(now) - glide.place(now).x).abs() < 1e-6, "{now}");
        }
    }

    #[test]
    fn one_that_has_begun_slowly_turns_without_a_jolt() {
        let there = Glide::new(LEFT, RIGHT, 0.0, SMOOTH).unwrap();
        for now in [0.03, 0.075, 0.12] {
            let back = there.turn(LEFT, now, SMOOTH).unwrap();
            let step = 1e-5;
            let speed = |glide: &Glide, at| (glide.place(at + step).x - glide.place(at).x) / step;
            let (before, after) = (speed(&there, now - step), speed(&back, now));
            assert!((after / before - 1.0).abs() < 0.01, "{now}");
            for step in 0..300 {
                let place = back.place(now + f64::from(step) / 1000.0);
                assert!(place.x >= LEFT.x - 0.01 && place.x < RIGHT.x + 5.0);
                assert!((place.w - LEFT.w).abs() < 1e-6);
            }
        }
        // Once it rests, it begins slowly again.
        let next = there.turn(LEFT, 1.0, SMOOTH).unwrap();
        assert_eq!(next.pace, SMOOTH);
    }
}
