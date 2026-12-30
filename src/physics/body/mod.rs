//! One window as a soft body.
//!
//! A body is 16 particles held together by shape matching: every step finds the
//! rigid pose that best explains where the particles are, and pulls each one
//! towards its place in that pose. Rotation, swing, stretch and wobble all fall
//! out of that single rule, and it has no failure mode where the mesh tangles. How
//! much of them there is depends on the parameters, down to a pane of glass that
//! neither bends nor turns.
//!
//! On top of that a body is in one of four situations: resting in a slot or
//! pulled into it, held by the cursor, falling from the hand into a slot, or
//! gliding free.

mod hit;
mod spring;
mod step;

use crate::geom::{Rect, Vec2, vec2};
use crate::physics::HARDEST_JOLT;
use crate::physics::params::Params;
use crate::physics::surface::{self, NODES, Nodes};

use spring::Follower;
pub(super) use spring::Spring;
use step::Fall;

/// How slowly the pull on a tile that sets off sets in, compared to the spring that does
/// the pulling. At 0 all of it would be there at once, and the tile would start with a jerk.
pub(super) const SOFT_START: f64 = 0.8;
/// Nothing on screen moves faster than this, in px/s.
pub const MAX_SPEED: f64 = 9_000.0;
/// Error in px, and speed in px/s, below which motion is invisible.
const REST_DISTANCE: f64 = 0.05;
/// A body whose outline is off by no more than this, in px, covers its slot.
const COVERS: f64 = 4.0;

/// Where and how firmly the cursor holds a body.
#[derive(Debug, Clone)]
struct Grab {
    /// Weights that locate the held point on the sheet.
    at: [f64; NODES],
    /// Share of the cursor's pull each node feels.
    pull: [f64; NODES],
    /// Cursor position at the start and at the end of the current frame.
    from: Vec2,
    to: Vec2,
    /// Where the hand was at the end of the last step, and how fast it moves.
    hand: Vec2,
    speed: Vec2,
    /// Slot the window has not been torn out of yet.
    slot: Option<Rect>,
    /// Size of the undeformed window in the hand, before `zoom`.
    size: Vec2,
    zoom: f64,
}

#[expect(clippy::large_enum_variant, reason = "there is one per window")]
#[derive(Debug, Clone)]
enum Mode {
    /// Pulled into a slot.
    Slot(Rect),
    /// Let go, on its way into a slot. The way is planned on the first step.
    Falling(Rect, Option<Fall>),
    Held(Grab),
    /// Flying freely inside the given bounds.
    Glide(Rect),
}

/// What a slot does with its window.
#[derive(Debug, Clone, Copy)]
enum Pace {
    /// It holds the window, which is there already or was dropped into it.
    Holds,
    /// It has the window keep up with a hand, or takes it back from one.
    Follows,
    /// It has the window come by itself. What pulls is this rectangle, which sets off
    /// where the window was and soon is where the slot is.
    Travels(Rect),
}

/// A window hitting its slot, or the edge of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    /// The outline of the window at that moment.
    pub slot: Rect,
    /// Where the window was going.
    pub direction: Vec2,
    /// Speed handed over to the surroundings, in px/s.
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// A window has arrived in its slot, which shakes the others.
    Impact(Impact),
    /// A gliding window has hit the edge of the screen.
    Bounce(Impact),
    /// A gliding window stopped and now belongs at this rectangle.
    CameToRest(Rect),
}

#[derive(Debug, Clone)]
pub struct Body {
    pos: Nodes,
    vel: Nodes,
    /// Size of the undeformed window before `zoom`.
    extent: Follower<Vec2>,
    zoom: Follower<f64>,
    /// 0 lying in its slot, 1 up in the air.
    lift: Follower<f64>,
    /// How far it is tilted out of the plane of the screen, in radians. It points to
    /// the side that is further away.
    swing: Follower<Vec2>,
    /// Weights that locate the point it was held at last. That one stays where it is
    /// while the rest swings.
    hinge: [f64; NODES],
    /// Whether it was a hand that tilted it. The air alone neither stretches nor bends
    /// a window.
    pulled: bool,
    /// Size it has in its slot, relative to that. Less than 1 if it is going away.
    stature: f64,
    /// How hard the body was hit a moment ago, 0 to 1.
    glow: f64,
    /// For how long, in seconds, touching an edge again is still the same hit, to
    /// the sides and up and down.
    touching: Vec2,
    mode: Mode,
    pace: Pace,
    awake: bool,
    /// Whether shock waves affect this body. Off for windows nobody can see.
    pub tangible: bool,
}

impl Body {
    /// A body that starts out centred on `slot` at `scale` times its size and
    /// is pulled into place from there.
    pub fn new(slot: Rect, scale: f64) -> Self {
        Self {
            pos: surface::flat(Rect::from_center_size(slot.center(), slot.size() * scale)),
            vel: [Vec2::ZERO; NODES],
            extent: Follower::at(slot.size()),
            zoom: Follower::at(scale),
            lift: Follower::at(0.0),
            swing: Follower::at(Vec2::ZERO),
            hinge: middle(),
            pulled: false,
            stature: 1.0,
            glow: 0.0,
            touching: Vec2::ZERO,
            mode: Mode::Slot(slot),
            pace: Pace::Travels(slot),
            awake: true,
            tangible: true,
        }
    }

    /// Where the window is, as if it was not tilted in depth.
    #[cfg(test)]
    pub fn nodes(&self) -> &Nodes {
        &self.pos
    }

    /// How far it is tilted in depth, in radians, towards the side further away.
    pub fn swung(&self) -> Vec2 {
        self.swing.value
    }

    /// Where the window can be seen: the side that is tilted away from the eye is
    /// smaller, and the near one is larger. The load that tilts it also stretches it
    /// along the way it is pulled, and bends it a little into a wide and shallow bowl,
    /// which shows as curved edges.
    pub(super) fn seen(&self, params: &Params) -> Nodes {
        let angle = self.swing.value.length();
        if angle == 0.0 {
            return self.pos;
        }
        let away = self.swing.value / angle;
        let (sin, cos) = angle.sin_cos();
        let size = self.extent.value * self.zoom.value;
        let length = size.x.max(size.y).max(1.0);
        let load = match self.pulled {
            true => (angle / params.swing.max_angle.to_radians()).min(1.0),
            false => 0.0,
        };
        let stretch = 1.0 + params.swing.stretch * load;
        let bend = params.swing.bend * load * length;
        let eye = length * params.swing.distance;
        let center = self.center();
        let mut seen = self.pos;
        for (i, pos) in seen.iter_mut().enumerate() {
            let offset = *pos - center;
            let flat = offset.dot(away);
            let along = flat * stretch;
            // From -0.5 in the middle, which comes closer, to 0.5 at the corners, so
            // that bending alone makes the window neither larger nor smaller.
            let outside = (surface::rest_uv(i) - vec2(0.5, 0.5)).length_sq() * 2.0 - 0.5;
            let depth = along * sin + bend * outside;
            // The limit only matters to a window that is bent out of all proportion.
            let shrink = (1.0 + depth / eye).max(0.2);
            *pos = center + (offset + away * (along * cos - flat)) / shrink;
        }
        let moved = surface::blend(&self.pos, &self.hinge) - surface::blend(&seen, &self.hinge);
        for node in &mut seen {
            *node += moved;
        }
        seen
    }

    /// Size of the undeformed window at normal zoom. This is the space window
    /// contents, borders and corners are laid out in.
    pub fn extent(&self) -> Vec2 {
        self.extent.value
    }

    pub fn lift(&self) -> f64 {
        self.lift.value.clamp(0.0, 1.0)
    }

    /// How hard the body was hit, from 0 to 1. Fades within a moment.
    pub fn glow(&self) -> f64 {
        self.glow
    }

    pub fn is_awake(&self) -> bool {
        self.awake
    }

    pub fn is_held(&self) -> bool {
        matches!(self.mode, Mode::Held(_))
    }

    pub fn is_gliding(&self) -> bool {
        matches!(self.mode, Mode::Glide(_))
    }

    /// Whether it arrived in its slot, even if it still wobbles a little.
    pub fn covers_slot(&self) -> bool {
        let Mode::Slot(slot) = &self.mode else {
            return false;
        };
        let home = surface::flat(*slot);
        (self.pos.iter().zip(&home)).all(|(pos, home)| (*pos - *home).length() < COVERS)
    }

    pub fn center(&self) -> Vec2 {
        mean(&self.pos)
    }

    pub fn velocity(&self) -> Vec2 {
        mean(&self.vel)
    }

    /// Where the window would be if it were neither tilted, bent nor zoomed.
    pub fn upright_rect(&self) -> Rect {
        Rect::from_center_size(self.center(), self.extent.value)
    }

    /// Sends the body to `slot`. Whatever momentum it has, it keeps: coming from
    /// the hand it slams into the slot, otherwise it is drawn there smoothly.
    pub fn send_to(&mut self, slot: Rect) {
        let (mode, pace) = match &self.mode {
            Mode::Slot(current) | Mode::Falling(current, _) if *current == slot => return,
            Mode::Slot(_) => {
                let from = match self.pace {
                    Pace::Travels(from) => from,
                    Pace::Holds | Pace::Follows => self.upright_rect(),
                };
                (Mode::Slot(slot), Pace::Travels(from))
            }
            Mode::Held(Grab { slot: Some(_), .. }) => (Mode::Slot(slot), Pace::Follows),
            Mode::Falling(..) | Mode::Held(_) | Mode::Glide(_) => {
                (Mode::Falling(slot, None), Pace::Holds)
            }
        };
        self.mode = mode;
        self.pace = pace;
        self.awake = true;
    }

    /// The same for a slot that a hand moves right now, so the body keeps up with it.
    pub fn follow(&mut self, slot: Rect) {
        self.send_to(slot);
        if let Pace::Travels(_) = self.pace {
            self.pace = Pace::Follows;
        }
    }

    /// Moves the body and its slot together, without any visible motion
    /// relative to each other.
    pub fn teleport(&mut self, slot: Rect) {
        self.pos = surface::flat(slot);
        self.vel = [Vec2::ZERO; NODES];
        self.extent = Follower::at(slot.size());
        self.zoom = Follower::at(1.0);
        self.lift = Follower::at(0.0);
        self.swing = Follower::at(Vec2::ZERO);
        self.hinge = middle();
        self.pulled = false;
        self.stature = 1.0;
        self.glow = 0.0;
        self.mode = Mode::Slot(slot);
        self.pace = Pace::Holds;
        self.awake = false;
    }

    /// Moves the body together with everything it goes by, as if the space around it had
    /// moved the other way. Whatever it was doing, it goes on with.
    pub fn shift(&mut self, by: Vec2) {
        if let Mode::Slot(slot) = self.mode
            && !self.awake
        {
            // One that lies still covers its slot exactly, there as well as here.
            return self.teleport(slot.translated(by));
        }
        for pos in &mut self.pos {
            *pos += by;
        }
        match &mut self.mode {
            Mode::Slot(rect) | Mode::Falling(rect, _) | Mode::Glide(rect) => {
                *rect = rect.translated(by);
            }
            Mode::Held(grab) => {
                for point in [&mut grab.from, &mut grab.to, &mut grab.hand] {
                    *point += by;
                }
                grab.slot = grab.slot.map(|slot| slot.translated(by));
            }
        }
        if let Pace::Travels(from) = &mut self.pace {
            *from = from.translated(by);
        }
    }

    /// Gives the body another slot as if that had been its slot all along: it has the new
    /// size at once, and is still as far away as before.
    pub fn refit(&mut self, slot: Rect) {
        let Mode::Slot(old) = self.mode else {
            return self.teleport(slot);
        };
        let center = slot.center() + (self.center() - old.center());
        let size = slot.size() * self.zoom.value;
        self.pos = surface::flat(Rect::from_center_size(center, size));
        self.extent = Follower::at(slot.size());
        if let Pace::Travels(from) = &mut self.pace {
            let center = slot.center() + (from.center() - old.center());
            *from = Rect::from_center_size(center, slot.size());
        }
        self.mode = Mode::Slot(slot);
    }

    /// Has the body shrink to `scale` times the size of its slot, as if it went away from
    /// the eye. It never comes to rest like that, so somebody has to take it away.
    pub fn recede(&mut self, scale: f64) {
        self.stature = scale;
        self.awake = true;
    }

    /// Takes hold of the body at `cursor`. If `slot` is given the body keeps
    /// clinging to it until [`Body::tear`] is called.
    pub fn grab(&mut self, uv: Vec2, cursor: Vec2, slot: Option<Rect>, zoom: f64, params: &Params) {
        let at = surface::weights(uv);
        let norm: f64 = at.iter().map(|w| w * w).sum();
        let grip = params.hold.grip;
        let size = match &self.mode {
            Mode::Slot(slot) | Mode::Falling(slot, _) => slot.size(),
            Mode::Held(grab) => grab.size,
            Mode::Glide(_) => self.extent.value,
        };
        let from = surface::blend(&self.pos, &at);
        self.hinge = at;
        self.pulled = true;
        self.mode = Mode::Held(Grab {
            at,
            pull: at.map(|w| (1.0 - grip) * w / norm + grip),
            from,
            to: cursor,
            hand: from,
            speed: Vec2::ZERO,
            slot,
            size,
            zoom,
        });
        self.pace = Pace::Holds;
        self.awake = true;
    }

    pub fn drag_to(&mut self, cursor: Vec2) {
        if let Mode::Held(grab) = &mut self.mode {
            grab.to = cursor;
        }
    }

    /// Lets go of the slot the body was still clinging to.
    pub fn tear(&mut self) {
        if let Mode::Held(grab) = &mut self.mode {
            grab.slot = None;
        }
    }

    /// Lets the body fly until friction stops it.
    pub fn glide(&mut self, bounds: Rect) {
        self.mode = Mode::Glide(bounds);
        self.pace = Pace::Holds;
        self.awake = true;
    }

    /// Changes the velocity of the whole body to `velocity`, preserving wobble.
    pub fn set_velocity(&mut self, velocity: Vec2) {
        let change = velocity.clamp_length(MAX_SPEED) - self.velocity();
        for v in &mut self.vel {
            *v += change;
        }
        self.awake = true;
    }

    /// Adds velocity to each node as given by `kick(node position)`.
    pub(super) fn kick(&mut self, mut kick: impl FnMut(Vec2) -> Vec2) {
        for (pos, vel) in self.pos.iter().zip(&mut self.vel) {
            let change = kick(*pos);
            if change != Vec2::ZERO {
                *vel += change;
                self.glow = self.glow.max(glow_after(change.length()));
                self.awake = true;
            }
        }
    }
}

/// How bright a sudden change of speed makes a body glow.
fn glow_after(change: f64) -> f64 {
    (change / HARDEST_JOLT).tanh()
}

/// Weights that locate the middle of a sheet.
fn middle() -> [f64; NODES] {
    surface::weights(vec2(0.5, 0.5))
}

fn rest_offset(i: usize, size: Vec2) -> Vec2 {
    (surface::rest_uv(i) - vec2(0.5, 0.5)).scale(size)
}

fn mean(nodes: &Nodes) -> Vec2 {
    let mut sum = Vec2::ZERO;
    for node in nodes {
        sum += *node;
    }
    sum / NODES as f64
}
