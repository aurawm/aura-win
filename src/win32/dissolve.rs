//! How a picture appears or goes away while it stays where it is.

use crate::curve::{Curve, Point};

/// How opaque a picture is as time goes by: slowly at first and in the end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dissolve {
    /// From 0 to 1.
    from: f64,
    to: f64,
    since: f64,
    /// In seconds.
    time: f64,
}

impl Dissolve {
    /// One sees all of it.
    pub const WHOLE: Self = Self::resting(1.0);
    /// One sees nothing of it.
    pub const GONE: Self = Self::resting(0.0);

    const fn resting(opacity: f64) -> Self {
        Self {
            from: opacity,
            to: opacity,
            since: 0.0,
            time: 0.0,
        }
    }

    pub fn at(&self, now: f64) -> f64 {
        if self.is_over(now) {
            return self.to;
        }
        let share = ((now - self.since) / self.time).max(0.0);
        self.from + (self.to - self.from) * share * share * (3.0 - 2.0 * share)
    }

    /// Appears from now on, or goes away. One that does so already goes on.
    pub fn turned(self, appears: bool, now: f64, time: f64) -> Self {
        let to = if appears { 1.0 } else { 0.0 };
        if self.to == to {
            return self;
        }
        Self {
            from: self.at(now),
            to,
            since: now,
            time,
        }
    }

    /// The same, but it only starts now.
    pub fn starting(self, now: f64) -> Self {
        Self { since: now, ..self }
    }

    pub fn end(&self) -> f64 {
        self.since + self.time
    }

    pub fn is_over(&self, now: f64) -> bool {
        self.from == self.to || now >= self.end()
    }

    pub fn curve(&self) -> Curve {
        if self.from == self.to || self.time <= 0.0 {
            return Curve::resting(self.to);
        }
        let point = |at: f64, value: f64| Point {
            at,
            value,
            slope: 0.0,
        };
        let points = [point(0.0, self.from), point(self.time, self.to)];
        Curve::through(self.since, &points, self.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: f64 = 0.2;

    #[test]
    fn it_turns_around_where_it_is() {
        let comes = Dissolve::GONE.turned(true, 3.0, TIME);
        assert_eq!((comes.at(3.0), comes.at(3.0 + TIME)), (0.0, 1.0));
        assert!((comes.at(3.1) - 0.5).abs() < 1e-9);
        assert_eq!(comes.turned(true, 3.1, TIME), comes);
        let goes = comes.turned(false, 3.1, TIME);
        assert!((goes.at(3.1) - 0.5).abs() < 1e-9);
        assert!(!goes.is_over(3.2) && goes.is_over(3.31) && goes.at(3.31) == 0.0);
        assert!(Dissolve::WHOLE.is_over(0.0) && Dissolve::WHOLE.at(0.0) == 1.0);
    }

    #[test]
    fn a_compositor_shows_what_it_says() {
        let comes = Dissolve::GONE.turned(true, 3.0, TIME);
        let all = [Dissolve::WHOLE, comes, comes.turned(false, 3.07, TIME)];
        for dissolve in all {
            let curve = dissolve.curve();
            for step in 0..300 {
                let now = 3.07 + f64::from(step) / 1000.0;
                assert!((curve.at(now) - dissolve.at(now)).abs() < 1e-9);
            }
        }
    }
}
