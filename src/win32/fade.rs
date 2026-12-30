//! How a still in front of a live picture comes and goes.

use crate::curve::Curve;

/// How long a still takes to fade, in seconds.
pub const BLEND: f64 = 0.1;
/// How opaque the still is, and the live picture behind it. Both together always let through about
/// as much as one of them alone, whether that is a usual window or one of glass: for one that is
/// 90 % opaque, this is exact.
const STEPS: [(f64, f64); 8] = [
    (0.0, 1.0),
    (0.3, 0.959),
    (0.6, 0.87),
    (0.8, 0.714),
    (0.9, 0.526),
    (0.95, 0.345),
    (0.98, 0.169),
    (1.0, 0.0),
];

/// Where it was at a time, and what happens since then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    /// From 0 to 1.
    from: f64,
    since: f64,
    leaves: bool,
}

impl Fade {
    /// There is nothing to be seen of the still.
    pub const GONE: Self = Self {
        from: 0.0,
        since: 0.0,
        leaves: true,
    };
    /// There is nothing to be seen of what is behind it.
    pub const WHOLE: Self = Self {
        from: 1.0,
        since: 0.0,
        leaves: false,
    };

    /// How opaque the still is.
    pub fn at(&self, now: f64) -> f64 {
        let way = (now - self.since).max(0.0) / BLEND;
        let way = if self.leaves { -way } else { way };
        (self.from + way).clamp(0.0, 1.0)
    }

    /// Goes on from there in this direction.
    pub fn turned(self, leaves: bool, now: f64) -> Self {
        if self.leaves == leaves {
            return self;
        }
        Self {
            from: self.at(now),
            since: now,
            leaves,
        }
    }

    /// How opaque the still is, and the live picture behind it.
    pub fn curves(&self) -> [Curve; 2] {
        let end = if self.leaves { 0.0 } else { 1.0 };
        let when = |opacity: f64| (opacity - self.from).abs() * BLEND;
        let (least, most) = (self.from.min(end), self.from.max(end));
        let is_between = |opacity: &f64| least < *opacity && *opacity < most;
        let steps = STEPS.map(|(opacity, _)| opacity);
        let mut all: Vec<_> = steps.into_iter().filter(is_between).collect();
        all.extend([self.from, end]);
        all.sort_by(|a, b| when(*a).total_cmp(&when(*b)));
        let behind = all.iter().map(|it| (when(*it), behind_a_still(*it)));
        [
            Curve::straight(self.since, &[(0.0, self.from), (when(end), end)]),
            Curve::straight(self.since, &behind.collect::<Vec<_>>()),
        ]
    }
}

fn behind_a_still(opacity: f64) -> f64 {
    let pairs = STEPS.windows(2).map(|pair| (pair[0], pair[1]));
    let mut from = pairs.skip_while(|(_, (end, _))| *end < opacity);
    from.next().map_or(0.0, |((start, a), (end, b))| {
        a + (b - a) * (opacity - start) / (end - start)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(fade: Fade, now: f64) {
        let [still, live] = fade.curves();
        for step in 0..150 {
            let at = now + f64::from(step) / 1000.0;
            let opacity = fade.at(at);
            assert!((still.at(at) - opacity).abs() < 1e-9, "{fade:?} {at}");
            assert!(
                (live.at(at) - behind_a_still(opacity)).abs() < 1e-9,
                "{fade:?} {at}"
            );
        }
    }

    /// Neither does one see through a usual window, nor does glass get much darker.
    #[test]
    fn a_window_looks_the_same_while_its_still_goes_away() {
        let [still, live] = Fade::WHOLE.turned(true, 0.0).curves();
        for (own, most) in [(1.0, 0.07), (0.8, 0.07), (0.6, 0.11), (0.4, 0.12)] {
            for step in 0..=100 {
                let at = BLEND * f64::from(step) / 100.0;
                let through = (1.0 - own * still.at(at)) * (1.0 - own * live.at(at));
                let off = (1.0 - through - own).abs();
                assert!(off < most, "{own}: {off:.3} off after {at:.3} s");
            }
        }
    }

    #[test]
    fn a_compositor_shows_what_it_says() {
        assert_eq!((Fade::GONE.at(5.0), Fade::WHOLE.at(5.0)), (0.0, 1.0));
        let leaves = Fade::WHOLE.turned(true, 3.0);
        assert_eq!((leaves.at(3.0), leaves.at(3.0 + BLEND)), (1.0, 0.0));
        let comes = leaves.turned(false, 3.06);
        assert!((comes.at(3.06) - 0.4).abs() < 1e-9 && comes.at(3.2) == 1.0);
        assert_eq!(comes.turned(false, 3.07), comes);
        for (fade, now) in [
            (Fade::GONE, 3.0),
            (Fade::WHOLE, 3.0),
            (leaves, 3.0),
            (comes, 3.06),
            (leaves.turned(false, 3.01), 3.01),
        ] {
            check(fade, now);
        }
    }
}
