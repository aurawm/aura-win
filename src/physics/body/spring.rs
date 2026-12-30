//! Values that go to a target like the particles do.

use std::f64::consts::TAU;
use std::ops::{Add, Mul, Sub};

/// A damped spring, precomputed from a frequency in Hz and a damping ratio.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub stiffness: f64,
    damping: f64,
}

impl Spring {
    pub fn new(frequency: f64, ratio: f64) -> Self {
        let omega = TAU * frequency;
        Self {
            stiffness: omega * omega,
            damping: 2.0 * ratio * omega,
        }
    }

    /// Fraction of velocity left after `h` seconds. Damping is integrated
    /// exactly so that no amount of it can destabilise a step.
    pub fn decay(self, h: f64) -> f64 {
        (-self.damping * h).exp()
    }
}

/// A value that follows a target like the particles do.
#[derive(Debug, Clone, Copy)]
pub(super) struct Follower<T> {
    pub value: T,
    pub velocity: T,
}

impl<T> Follower<T>
where
    T: Copy + Default + Add<Output = T> + Sub<Output = T> + Mul<f64, Output = T>,
{
    pub fn at(value: T) -> Self {
        Self {
            value,
            velocity: T::default(),
        }
    }

    pub fn follow(&mut self, target: T, spring: Spring, h: f64) {
        let pull = (target - self.value) * spring.stiffness;
        self.velocity = (self.velocity + pull * h) * spring.decay(h);
        self.value = self.value + self.velocity * h;
    }
}
