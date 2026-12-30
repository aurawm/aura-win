//! How fast the cursor was moving.

use std::collections::VecDeque;

use crate::geom::Vec2;

/// Recent cursor positions, to know how fast it was moving when a button was
/// released. Single events are too noisy for that.
#[derive(Debug, Default)]
pub(super) struct Trail(VecDeque<(f64, Vec2)>);

impl Trail {
    /// How far back to look, in seconds.
    const WINDOW: f64 = 0.08;
    /// A cursor that has not moved for this long is not moving.
    const PAUSE: f64 = 0.05;

    pub fn push(&mut self, now: f64, point: Vec2) {
        self.0.push_back((now, point));
        while self.0.front().is_some_and(|(t, _)| now - t > Self::WINDOW) {
            self.0.pop_front();
        }
    }

    pub fn velocity(&self, now: f64) -> Vec2 {
        match (self.0.front(), self.0.back()) {
            (Some((t0, p0)), Some((t1, p1))) if now - t1 < Self::PAUSE && t1 - t0 > 0.008 => {
                (*p1 - *p0) / (t1 - t0)
            }
            _ => Vec2::ZERO,
        }
    }
}
