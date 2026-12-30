//! Bodies that arrive in their slot, or hit the edge of the screen.

use std::f64::consts::TAU;

use super::{Body, Event, Impact, Mode, REST_DISTANCE, glow_after, rest_offset};
use crate::geom::{Rect, Vec2, vec2};
use crate::physics::params::Params;

/// Landings slower than this, in px/s, do not register as an impact.
const MIN_IMPACT_SPEED: f64 = 250.0;
/// How much more than its share of an impact the leading edge takes.
const SQUASH: f64 = 0.8;
/// How much of that comes out again at the sides.
const BULGE: f64 = 0.45;
/// Nodes that reach the edge of the screen within this many seconds of each other
/// belong to the same hit.
const SAME_HIT: f64 = 0.1;
/// A gliding window slower than this, in px/s, comes to rest.
const MIN_GLIDE_SPEED: f64 = 45.0;

/// Returns the speed at which it went over the edge.
fn bounce_axis(pos: &mut f64, vel: &mut f64, min: f64, max: f64, restitution: f64) -> f64 {
    let speed = *vel;
    if *pos < min {
        *pos = min;
        *vel = speed.abs() * restitution;
        speed.min(0.0)
    } else if *pos > max {
        *pos = max;
        *vel = -speed.abs() * restitution;
        speed.max(0.0)
    } else {
        0.0
    }
}

impl Body {
    /// Hands part of the momentum over to the surroundings as the body arrives
    /// in its slot. The leading edge hits first, so it loses more than the
    /// trailing one: the window squashes, and bulges at the sides.
    pub(super) fn hit(&mut self, slot: Rect, transfer: f64) -> Option<Impact> {
        let velocity = self.velocity();
        let speed = velocity.length();
        if speed < MIN_IMPACT_SPEED {
            return None;
        }
        let (direction, side) = (velocity / speed, (velocity / speed).perp());
        let reach = |axis: Vec2| (slot.w * axis.x.abs() + slot.h * axis.y.abs()).max(1.0) * 0.5;
        let (depth, breadth) = (reach(direction), reach(side));
        let lost = speed * transfer;
        for (i, vel) in self.vel.iter_mut().enumerate() {
            let place = rest_offset(i, slot.size());
            let lead = place.dot(direction) / depth;
            let aside = place.dot(side) / breadth;
            *vel -= direction * (lost * (1.0 + SQUASH * lead));
            *vel += side * (lost * SQUASH * BULGE * aside);
        }
        self.glow = self.glow.max(glow_after(lost));
        Some(Impact {
            slot,
            direction,
            speed: lost,
        })
    }

    /// Bounces off the bounds. A soft window does so node by node: it flattens
    /// against a screen edge before it comes back, and the first of them counts as
    /// the hit. One that cannot bend hits the edge as a whole.
    pub(super) fn bounce(&mut self, bounds: Rect, params: &Params, h: f64) -> Option<Impact> {
        let restitution = params.throw.bounce;
        let mut hit = match params.jelly.max_stretch > 0.0 {
            true => self.bounce_nodes(bounds, restitution),
            false => self.bounce_whole(bounds, params, h),
        };
        for (hit, touching) in [
            (&mut hit.x, &mut self.touching.x),
            (&mut hit.y, &mut self.touching.y),
        ] {
            *touching -= h;
            if *hit != 0.0 {
                let is_new = *touching <= 0.0;
                *touching = SAME_HIT;
                *hit = if is_new { *hit } else { 0.0 };
            }
        }
        let speed = hit.length();
        (speed >= MIN_IMPACT_SPEED).then(|| Impact {
            slot: self.upright_rect(),
            direction: hit / speed,
            speed: speed * (1.0 - restitution),
        })
    }

    /// Returns the speed at which it went over the edge, to the sides and up and
    /// down.
    fn bounce_nodes(&mut self, bounds: Rect, restitution: f64) -> Vec2 {
        let size = self.extent.value;
        let (min, max) = (bounds.min(), bounds.max());
        let fits = (size.x < bounds.w, size.y < bounds.h);
        let mut hit = Vec2::ZERO;
        let harder = |a: f64, b: f64| if a.abs() > b.abs() { a } else { b };
        for (pos, vel) in self.pos.iter_mut().zip(&mut self.vel) {
            if fits.0 {
                let speed = bounce_axis(&mut pos.x, &mut vel.x, min.x, max.x, restitution);
                hit.x = harder(speed, hit.x);
            }
            if fits.1 {
                let speed = bounce_axis(&mut pos.y, &mut vel.y, min.y, max.y, restitution);
                hit.y = harder(speed, hit.y);
            }
        }
        hit
    }

    /// The same for a window that cannot bend. One that was let go beyond the edge
    /// is pulled back instead of jumping.
    fn bounce_whole(&mut self, bounds: Rect, params: &Params, h: f64) -> Vec2 {
        let (center, velocity) = (self.center(), self.velocity());
        let (mut low, mut high) = (center, center);
        for pos in &self.pos {
            low = vec2(low.x.min(pos.x), low.y.min(pos.y));
            high = vec2(high.x.max(pos.x), high.y.max(pos.y));
        }
        let pulled = 1.0 - (-TAU * params.tile.frequency * h).exp();
        // Returns the speed of the hit, the new speed, and the way back.
        let axis = |low: f64, high: f64, min: f64, max: f64, speed: f64| {
            let over = (high - max).max(0.0) + (low - min).min(0.0);
            if over == 0.0 || high - low >= max - min {
                return (0.0, speed, 0.0);
            }
            let hit = if speed * over > 0.0 { speed } else { 0.0 };
            let after = if hit == 0.0 {
                speed
            } else {
                -speed * params.throw.bounce
            };
            let just_now = over.abs() <= hit.abs() * h * 1.01 + REST_DISTANCE;
            (hit, after, if just_now { -over } else { -over * pulled })
        };
        let (min, max) = (bounds.min(), bounds.max());
        let x = axis(low.x, high.x, min.x, max.x, velocity.x);
        let y = axis(low.y, high.y, min.y, max.y, velocity.y);
        let (faster, back) = (vec2(x.1, y.1) - velocity, vec2(x.2, y.2));
        for (pos, vel) in self.pos.iter_mut().zip(&mut self.vel) {
            *pos += back;
            *vel += faster;
        }
        vec2(x.0, y.0)
    }

    pub(super) fn come_to_rest(&mut self, bounds: Rect, spin: f64) -> Option<Event> {
        if self.velocity().length() > MIN_GLIDE_SPEED || spin.abs() > 0.3 {
            return None;
        }
        let slot = self.upright_rect().round().moved_inside(bounds);
        self.mode = Mode::Slot(slot);
        Some(Event::CameToRest(slot))
    }
}
