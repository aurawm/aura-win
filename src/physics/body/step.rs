//! What happens to a body in one step of the simulation.

use std::f64::consts::TAU;

use super::{
    Body, Event, Follower, Grab, MAX_SPEED, Mode, Pace, REST_DISTANCE, SOFT_START, Spring, mean,
    rest_offset,
};
use crate::geom::{Rect, Vec2, vec2};
use crate::physics::params::Params;
use crate::physics::surface::{self, NODES, Nodes};

/// Tilt, in radians, at which the pull back upright has doubled. Keeps a hard
/// flick from spinning a window round.
const TILT_STIFFENING: f64 = 0.4;
/// How much harder a tile clings to its slot than it is pulled into it.
const CLING: f64 = 1.7;
/// How much faster than it goes to its slot a tile leans and levels out again, at least.
/// Otherwise it would still be tilted when it is there already.
const LEVELING: f64 = 1.9;
/// How fast a window follows a slot that a hand moves, in Hz, at least. The hand would
/// notice if it took its time.
const BY_HAND: f64 = 6.0;
/// Seconds it takes the pane to notice what the hand does. The position of a mouse
/// comes in uneven portions, and a hand is no vice either.
const SOFT_HAND: f64 = 0.02;
/// Shortest and longest time, in seconds, a window takes to fall into its slot
/// from the hand. A thrown one may be faster.
const MIN_FALL: f64 = 0.13;
const MAX_FALL: f64 = 0.24;
/// How long it shows that a body was hit, in seconds.
const AFTERGLOW: f64 = 0.13;
const REST_SPEED: f64 = 1.5;

/// The best rigid explanation of where the particles are and how they move.
#[derive(Debug, Clone, Copy)]
struct Pose {
    center: Vec2,
    velocity: Vec2,
    angle: f64,
    /// Angular velocity in rad/s.
    spin: f64,
}

impl Pose {
    fn velocity_at(&self, offset: Vec2) -> Vec2 {
        self.velocity + offset.perp() * self.spin
    }
}

/// The way from the hand into a slot: a parabola that ends on it. Unlike a
/// spring, which brakes on arrival, it is fastest at the very end.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fall {
    /// Seconds until the window arrives.
    left: f64,
    acceleration: Vec2,
    /// Has the window upright by then.
    upright: Spring,
}

impl Fall {
    /// Plans a fall under an acceleration of `pull` px/s², in steps of `h`
    /// seconds.
    fn new(pose: &Pose, target: Vec2, pull: f64, h: f64) -> Self {
        let way = target - pose.center;
        let distance = way.length();
        let approach = pose.velocity.dot(way.normalized());
        let mut time = ((approach * approach + 2.0 * pull * distance).sqrt() - approach) / pull;
        time = time
            .clamp(MIN_FALL, MAX_FALL)
            .max(2.0 * distance / MAX_SPEED);
        if approach > 0.0 {
            // What is already fast enough is not slowed down again.
            time = time.min(distance / approach);
        }
        // Anything but whole steps would carry it past its slot.
        let time = (time / h).ceil().max(1.0) * h;
        Self {
            left: time,
            acceleration: (way - pose.velocity * time) * (2.0 / (time * (time + h))),
            upright: Spring::new(1.0 / time, 1.0),
        }
    }
}

fn rotated(v: Vec2, sin: f64, cos: f64) -> Vec2 {
    vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

/// What acts on a body as a whole in one step.
#[derive(Default)]
struct Forces {
    /// Where a slot wants each particle, and how hard it pulls.
    slot: Option<(Nodes, Spring)>,
    pull: Vec2,
    /// How much the air brakes it.
    drag: f64,
    /// Turns it upright again.
    upright: Option<Spring>,
}

impl Body {
    /// Advances by `h` seconds, ending `progress` (0..=1) through the frame.
    pub(in crate::physics) fn step(
        &mut self,
        h: f64,
        progress: f64,
        params: &Params,
    ) -> Option<Event> {
        let size = self.extent.value * self.zoom.value;
        let pose = self.pose(size, params.hold.rotate);
        let tile = Spring::new(self.eagerness(params), params.tile.damping);
        let forces = self.forces(&pose, tile, params, h);
        let before = self.pos;
        self.move_nodes(&pose, size, &forces, params, h);

        self.resize(tile, h);
        self.swing(progress, params, h);
        self.glow *= (-h / AFTERGLOW).exp();
        self.stay_in_hand(progress, params);
        for i in 0..NODES {
            self.vel[i] = ((self.pos[i] - before[i]) / h).clamp_length(MAX_SPEED);
        }
        self.arrive(pose.spin, params, h)
    }

    /// Finds out what acts on the body as a whole, which depends on the situation it is in.
    fn forces(&mut self, pose: &Pose, tile: Spring, params: &Params, h: f64) -> Forces {
        let eagerness = self.eagerness(params);
        if let (Mode::Slot(slot), Pace::Travels(from)) = (&self.mode, &mut self.pace) {
            *from = from.lerp(*slot, 1.0 - (-h * TAU * eagerness / SOFT_START).exp());
        }
        let pulling = self.pulling();
        let hanging = Spring::new(params.hold.upright, params.hold.upright_damping);
        match &mut self.mode {
            Mode::Slot(rect) => {
                let rect = pulling.unwrap_or(*rect);
                let place = Rect::from_center_size(rect.center(), rect.size() * self.stature);
                Forces {
                    slot: Some((surface::flat(place), tile)),
                    ..Forces::default()
                }
            }
            Mode::Falling(rect, fall) => {
                let fall = fall
                    .get_or_insert_with(|| Fall::new(pose, rect.center(), params.impact.pull, h));
                Forces {
                    pull: fall.acceleration,
                    upright: Some(fall.upright),
                    ..Forces::default()
                }
            }
            Mode::Held(Grab {
                slot: Some(rect), ..
            }) => {
                let cling = Spring::new(params.tile.frequency * CLING, params.tile.damping);
                Forces {
                    slot: Some((surface::flat(*rect), cling)),
                    ..Forces::default()
                }
            }
            Mode::Held(_) => Forces {
                pull: vec2(0.0, params.hold.gravity),
                drag: params.hold.air_drag,
                upright: Some(hanging),
                slot: None,
            },
            Mode::Glide(_) => Forces {
                drag: params.throw.friction,
                upright: Some(hanging),
                ..Forces::default()
            },
        }
    }

    /// Moves every particle on, as those forces and its place in the rigid pose have it.
    fn move_nodes(&mut self, pose: &Pose, size: Vec2, forces: &Forces, params: &Params, h: f64) {
        let jelly = Spring::new(params.jelly.frequency, params.jelly.damping);
        let growth =
            self.extent.velocity * self.zoom.value + self.extent.value * self.zoom.velocity;
        let (sin, cos) = pose.angle.sin_cos();
        let spin_change = forces.upright.map_or(0.0, |spring| {
            let stiffening = 1.0 + (pose.angle / TILT_STIFFENING).powi(2);
            let torque = -pose.angle * spring.stiffness * stiffening;
            (pose.spin + torque * h) * spring.decay(h) - pose.spin
        });

        // The slot and the air only brake the window as a whole. How long it
        // keeps wobbling is up to the jelly.
        let wobble_left = jelly.decay(h);
        let braked = forces.slot.as_ref().map_or(1.0, |(_, s)| s.decay(h));
        let speed_left = (-forces.drag * h).exp() * braked;

        for i in 0..NODES {
            let offset = self.pos[i] - pose.center;
            let goal = pose.center + rotated(rest_offset(i, size), sin, cos);

            // Moving, turning and changing size is not wobbling.
            let rigid = pose.velocity_at(offset) + rotated(rest_offset(i, growth), sin, cos);
            let wobble = self.vel[i] - rigid + (goal - self.pos[i]) * (jelly.stiffness * h);
            let mut vel = rigid + offset.perp() * spin_change + forces.pull * h;
            if let Some((home, spring)) = &forces.slot {
                vel += (home[i] - self.pos[i]) * (spring.stiffness * h);
            }
            self.vel[i] = vel * speed_left + wobble * wobble_left;
            self.pos[i] += self.vel[i] * h;
        }
    }

    /// Has the held point follow the cursor, and nothing stretch too far.
    fn stay_in_hand(&mut self, progress: f64, params: &Params) {
        if let Mode::Held(grab) = &self.mode {
            let error = grab.from.lerp(grab.to, progress) - surface::blend(&self.pos, &grab.at);
            for (pos, pull) in self.pos.iter_mut().zip(&grab.pull) {
                *pos += error * *pull;
            }
        }
        self.limit_stretch(self.extent.value * self.zoom.value, params);
        if let Mode::Held(grab) = &self.mode {
            // Whatever the limit undid comes back as motion of the whole
            // window: the held point is under the cursor, always.
            let error = grab.from.lerp(grab.to, progress) - surface::blend(&self.pos, &grab.at);
            for pos in &mut self.pos {
                *pos += error;
            }
        }
    }

    /// What becomes of a body that is in its slot now, at the edge of the screen, or at rest.
    fn arrive(&mut self, spin: f64, params: &Params, h: f64) -> Option<Event> {
        match &mut self.mode {
            Mode::Falling(slot, Some(fall)) => {
                let slot = *slot;
                fall.left -= h;
                if fall.left > h * 0.5 {
                    return None;
                }
                self.mode = Mode::Slot(slot);
                // It is level by now, and the hand is long gone.
                self.pulled = false;
                self.hit(slot, params.impact.transfer).map(Event::Impact)
            }
            Mode::Glide(bounds) => {
                let bounds = *bounds;
                // What stops at the edge has hit it first.
                self.bounce(bounds, params, h)
                    .map(Event::Bounce)
                    .or_else(|| self.come_to_rest(bounds, spin))
            }
            Mode::Slot(_) | Mode::Falling(_, None) | Mode::Held(_) => None,
        }
    }

    /// Called once all steps of a frame are done.
    pub(in crate::physics) fn end_frame(&mut self) {
        match &mut self.mode {
            Mode::Held(grab) => grab.from = grab.to,
            Mode::Slot(slot) => {
                let slot = *slot;
                if self.is_settled(slot) {
                    self.teleport(slot);
                }
            }
            Mode::Falling(..) | Mode::Glide(_) => {}
        }
        debug_assert!(self.pos.iter().all(|p| p.is_finite()));
    }

    /// Advances the undeformed size. It obeys the same spring as the particles,
    /// so a window that merely changes size is never under tension.
    fn resize(&mut self, tile: Spring, h: f64) {
        let (extent, zoom, lift) = match &self.mode {
            Mode::Slot(slot) | Mode::Falling(slot, _) => {
                let slot = self.pulling().unwrap_or(*slot);
                (slot.size(), self.stature, 0.0)
            }
            Mode::Held(grab) if grab.slot.is_some() => (grab.size, 1.0, 0.35),
            Mode::Held(grab) => (grab.size, grab.zoom, 1.0),
            Mode::Glide(_) => (self.extent.value, 1.0, 1.0),
        };
        self.extent.follow(extent, tile, h);
        self.zoom.follow(zoom, tile, h);
        self.lift.follow(lift, Spring::new(3.2, 1.0), h);
    }

    /// How fast the slot pulls it in, in Hz.
    fn eagerness(&self, params: &Params) -> f64 {
        match self.pace {
            Pace::Holds => params.tile.frequency,
            Pace::Follows => params.tile.travel.max(BY_HAND),
            Pace::Travels(_) => params.tile.travel,
        }
    }

    /// What it is pulled to instead of its slot while it travels.
    fn pulling(&self) -> Option<Rect> {
        match self.pace {
            Pace::Travels(from) => Some(from),
            Pace::Holds | Pace::Follows => None,
        }
    }

    /// Tilts the window in depth. In the hand it hangs from that and is slow to follow,
    /// and the air holds it back. On the way to another slot it is only the air, which
    /// does less. In free flight nothing pulls at one side of it, so it levels out.
    fn swing(&mut self, progress: f64, params: &Params, h: f64) {
        let swing = &params.swing;
        let most = swing.max_angle.to_radians();
        let mut spring = Spring::new(swing.frequency, swing.damping);
        // It resists more and more, so it nears the limit but never hits it.
        let resisted = |load: Vec2| match most > 0.0 {
            true => load.normalized() * (most * (load.length() / most).tanh()),
            false => Vec2::ZERO,
        };
        let travel = self.travel();
        // Where the window would hang if all of this went on.
        let mut balance = Vec2::ZERO;
        match &mut self.mode {
            Mode::Held(grab) => {
                let hand = grab.from.lerp(grab.to, progress);
                let speed = ((hand - grab.hand) / h).clamp_length(MAX_SPEED);
                let faster = (speed - grab.speed) * (1.0 - (-h / SOFT_HAND).exp());
                grab.hand = hand;
                grab.speed += faster;
                balance = resisted((faster / h + grab.speed * swing.air_drag) / swing.weight);
            }
            Mode::Slot(_) => {
                let frequency = swing.frequency.max(self.eagerness(params) * LEVELING);
                spring = Spring::new(frequency, swing.damping);
                balance = resisted(travel * (swing.air_drag / swing.weight)) * swing.tiles;
            }
            // It lands flat.
            Mode::Falling(_, Some(fall)) => spring = fall.upright,
            Mode::Falling(_, None) | Mode::Glide(_) => {}
        }
        self.swing.follow(balance, spring, h);

        // Only a window that swings freely, or a new limit, gets it here.
        let Follower { value, velocity } = &mut self.swing;
        if value.length() > most {
            let away = value.normalized();
            *value = away * most;
            *velocity -= away * velocity.dot(away).max(0.0);
        }
    }

    /// How fast the window goes somewhere, which is not the same as getting larger: what
    /// counts for each direction is the edge that moves less.
    fn travel(&self) -> Vec2 {
        let (first, last) = (self.vel[0], self.vel[NODES - 1]);
        let common = |a: f64, b: f64| match a * b > 0.0 {
            true => a.abs().min(b.abs()) * a.signum(),
            false => 0.0,
        };
        vec2(common(first.x, last.x), common(first.y, last.y))
    }

    /// If the body does not rotate its pose is always upright. Whatever would turn
    /// it then counts as a deformation, which the jelly undoes.
    fn pose(&self, size: Vec2, rotates: bool) -> Pose {
        let center = mean(&self.pos);
        let velocity = mean(&self.vel);
        let (mut angle, mut spin) = (0.0, 0.0);
        if rotates {
            let (mut inertia, mut momentum) = (0.0, 0.0);
            for (pos, vel) in self.pos.iter().zip(&self.vel) {
                let offset = *pos - center;
                inertia += offset.length_sq();
                momentum += offset.cross(*vel - velocity);
            }
            angle = self.angle(center, size);
            spin = momentum / inertia.max(1.0);
        }
        Pose {
            center,
            velocity,
            angle,
            spin,
        }
    }

    /// The tilt that explains best where the particles are.
    fn angle(&self, center: Vec2, size: Vec2) -> f64 {
        let (mut along, mut across) = (0.0, 0.0);
        for (i, pos) in self.pos.iter().enumerate() {
            let rest = rest_offset(i, size);
            along += rest.dot(*pos - center);
            across += rest.cross(*pos - center);
        }
        across.atan2(along)
    }

    /// Keeps every node within reach of its place in the rigid pose.
    fn limit_stretch(&mut self, size: Vec2, params: &Params) {
        let limit = size.x.min(size.y) * params.jelly.max_stretch;
        let center = mean(&self.pos);
        let angle = match params.hold.rotate {
            true => self.angle(center, size),
            false => 0.0,
        };
        let (sin, cos) = angle.sin_cos();
        for (i, pos) in self.pos.iter_mut().enumerate() {
            let goal = center + rotated(rest_offset(i, size), sin, cos);
            *pos = goal + (*pos - goal).clamp_length(limit);
        }
    }

    fn is_settled(&self, slot: Rect) -> bool {
        if self.stature != 1.0 {
            return false;
        }
        let home = surface::flat(slot);
        let still = |distance: f64, speed: f64| distance < REST_DISTANCE && speed < REST_SPEED;
        self.pos
            .iter()
            .zip(&home)
            .zip(&self.vel)
            .all(|((pos, home), vel)| still((*pos - *home).length(), vel.length()))
            && still(
                (self.extent.value - slot.size()).length(),
                self.extent.velocity.length(),
            )
            && still(
                (self.zoom.value - 1.0).abs() * slot.w.max(slot.h),
                self.zoom.velocity.abs() * slot.w.max(slot.h),
            )
            && still(
                self.swing.value.length() * slot.w.max(slot.h),
                self.swing.velocity.length() * slot.w.max(slot.h),
            )
            && self.lift.value.abs() < 0.004
            && self.glow < 0.01
    }
}
