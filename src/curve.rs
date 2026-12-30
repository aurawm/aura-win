//! A number that changes as time goes by, in pieces that a compositor can calculate on its own.
//!
//! Whoever moves something picture by picture misses some of them as soon as they are late. The
//! compositor is never late for its own pictures, but it only knows polynomials.

/// From here on until the next piece, the number is `a + b t + c t² + d t³`, with `t` in seconds
/// since the start of the piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    /// In seconds since the start of the curve.
    pub start: f64,
    pub factors: [f64; 4],
}

/// What the number is at a time in seconds since the start of the curve, and how fast it changes
/// then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: f64,
    pub value: f64,
    pub slope: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// When it starts, in seconds since the computer has.
    pub since: f64,
    pub pieces: Vec<Piece>,
    /// How long it takes, and what the number is from then on.
    pub time: f64,
    pub last: f64,
}

impl Curve {
    /// It is the same all the time.
    pub fn resting(value: f64) -> Self {
        Self {
            since: 0.0,
            pieces: Vec::new(),
            time: 0.0,
            last: value,
        }
    }

    /// Goes through all of these without a jolt, and rests at `last` after that. The first point
    /// is where it starts.
    pub fn through(since: f64, points: &[Point], last: f64) -> Self {
        let pieces = points.windows(2).map(|two| between(two[0], two[1]));
        Self {
            since,
            pieces: pieces.collect(),
            time: points.last().map_or(0.0, |point| point.at),
            last,
        }
    }

    /// Goes straight from each of these to the next one: when, and what the number is then.
    pub fn straight(since: f64, points: &[(f64, f64)]) -> Self {
        let pieces = points.windows(2).filter(|two| two[1].0 > two[0].0);
        let pieces = pieces.map(|two| {
            let ((start, from), (end, to)) = (two[0], two[1]);
            Piece {
                start,
                factors: [from, (to - from) / (end - start), 0.0, 0.0],
            }
        });
        let (time, last) = points.last().copied().unwrap_or_default();
        Self {
            since,
            pieces: pieces.collect(),
            time,
            last,
        }
    }

    /// The same, but all of it so many times as large.
    pub fn times(self, share: f64) -> Self {
        let pieces = self.pieces.into_iter().map(|piece| Piece {
            factors: piece.factors.map(|factor| factor * share),
            ..piece
        });
        Self {
            pieces: pieces.collect(),
            last: self.last * share,
            ..self
        }
    }

    pub fn is_resting(&self) -> bool {
        self.pieces.is_empty()
    }

    /// What the number is at a time, as the compositor calculates it.
    pub fn at(&self, now: f64) -> f64 {
        let passed = (now - self.since).max(0.0);
        let mut pieces = self.pieces.iter().rev();
        let piece = pieces.find(|piece| passed >= piece.start && passed < self.time);
        piece.map_or(self.last, |piece| {
            let [a, b, c, d] = piece.factors;
            let t = passed - piece.start;
            a + t * (b + t * (c + t * d))
        })
    }
}

/// The only polynomial of this kind that is right at both ends, and as fast there.
fn between(from: Point, to: Point) -> Piece {
    let time = to.at - from.at;
    let mean = (to.value - from.value) / time;
    let c = (3.0 * mean - 2.0 * from.slope - to.slope) / time;
    let d = (from.slope + to.slope - 2.0 * mean) / (time * time);
    Piece {
        start: from.at,
        factors: [from.value, from.slope, c, d],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_through_all_points_without_a_jolt() {
        let point = |at: f64| Point {
            at,
            value: (at * 5.0).sin() * 100.0,
            slope: (at * 5.0).cos() * 500.0,
        };
        let points: Vec<_> = (0..=10).map(|n| point(f64::from(n) * 0.1)).collect();
        let curve = Curve::through(7.0, &points, 3.0);
        for step in 0..1000 {
            let at = f64::from(step) / 1000.0;
            assert!((curve.at(7.0 + at) - point(at).value).abs() < 0.03, "{at}");
        }
        assert_eq!(
            (curve.at(6.0), curve.at(8.0), curve.at(99.0)),
            (0.0, 3.0, 3.0)
        );
        assert!((curve.clone().times(0.5).at(7.33) - curve.at(7.33) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn it_can_be_straight_or_rest() {
        // Two at the same time are a jump.
        let curve = Curve::straight(2.0, &[(0.0, 1.0), (0.1, 1.0), (0.1, 0.5), (0.3, 0.0)]);
        let seen = [2.0, 2.05, 2.2, 2.3, 9.0].map(|now| (curve.at(now) * 100.0).round());
        assert_eq!(seen, [100.0, 100.0, 25.0, 0.0, 0.0]);
        assert!(!curve.is_resting());
        let resting = Curve::resting(4.0);
        assert!(resting.is_resting() && resting.at(0.0) == 4.0 && resting.at(9.0) == 4.0);
    }
}
