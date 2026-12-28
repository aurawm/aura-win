//! Waiting for monitors to make up their mind.
//!
//! When a computer wakes up or somebody docks a laptop, monitors come and go for a second
//! or two. Taking each of these steps seriously would send every window around for
//! nothing, so a change only counts once it has lasted.

use super::os::Monitor;
use crate::geom::Rect;

/// How long a change has to last, in seconds.
const SETTLING_TIME: f64 = 1.0;

#[derive(Debug, PartialEq)]
pub enum Change {
    Nothing,
    /// Something is going on, so this is not the time to move windows.
    Unsettled,
    /// These are the monitors from now on.
    Settled(Vec<Monitor>),
}

#[derive(Debug, Default)]
pub struct Screens {
    known: Vec<Monitor>,
    /// What there is instead, and since when.
    next: Option<(Vec<Monitor>, f64)>,
}

/// They are where they were, but at least one was gone in between.
fn is_replaced(a: &[Monitor], b: &[Monitor]) -> bool {
    let handles = |all: &[Monitor]| all.iter().map(|m| m.handle).collect::<Vec<_>>();
    is_same_place(a, b) && handles(a) != handles(b)
}

fn is_same_place(a: &[Monitor], b: &[Monitor]) -> bool {
    let place = |m: &Monitor| (m.name.clone(), m.area);
    a.iter().map(place).eq(b.iter().map(place))
}

impl Screens {
    pub fn look(&mut self, found: Vec<Monitor>, now: f64) -> Change {
        // While all of them are off, everything stays where it is.
        if found.is_empty() || found == self.known {
            let was_going_on = self.next.take_if(|_| !found.is_empty()).is_some();
            return match found.is_empty() || was_going_on {
                true => Change::Unsettled,
                false => Change::Nothing,
            };
        }
        if is_replaced(&self.known, &found) {
            self.next = None;
            for (known, found) in self.known.iter_mut().zip(&found) {
                known.handle = found.handle;
            }
            return Change::Unsettled;
        }
        // Only a bar has come or gone.
        if self.known.is_empty() || is_same_place(&found, &self.known) {
            self.next = None;
            self.known.clone_from(&found);
            return Change::Settled(found);
        }
        let since = match &self.next {
            Some((next, since)) if is_same_place(next, &found) => *since,
            _ => now,
        };
        if now - since < SETTLING_TIME {
            self.next = Some((found, since));
            return Change::Unsettled;
        }
        self.next = None;
        self.known.clone_from(&found);
        Change::Settled(found)
    }

    /// The monitors that count for now.
    pub fn known(&self) -> &[Monitor] {
        &self.known
    }

    /// The part of one of them that Windows leaves to windows.
    pub fn usable(&self, name: &str) -> Option<Rect> {
        let monitor = self.known.iter().find(|monitor| monitor.name == name);
        monitor.map(|monitor| monitor.usable)
    }

    /// When somebody has to look again.
    pub fn due(&self) -> Option<f64> {
        self.next.as_ref().map(|(_, since)| since + SETTLING_TIME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;

    fn monitor(name: &str, x: f64) -> Monitor {
        let area = Rect::new(x, 0.0, 1920.0, 1080.0);
        Monitor {
            handle: 1,
            name: name.into(),
            area,
            usable: area,
        }
    }

    fn two() -> Vec<Monitor> {
        vec![monitor("a", 0.0), monitor("b", 1920.0)]
    }

    #[test]
    fn the_first_ones_count_at_once() {
        let mut screens = Screens::default();
        assert_eq!(screens.look(two(), 0.0), Change::Settled(two()));
        assert_eq!(screens.look(two(), 0.1), Change::Nothing);
    }

    #[test]
    fn a_monitor_that_is_only_gone_for_a_moment_was_never_gone() {
        let mut screens = Screens::default();
        screens.look(two(), 0.0);
        assert_eq!(screens.look(two()[..1].to_vec(), 1.0), Change::Unsettled);
        assert_eq!(screens.look(Vec::new(), 1.5), Change::Unsettled);
        // Windows may have moved some windows meanwhile, so somebody should look.
        assert_eq!(screens.look(two(), 1.7), Change::Unsettled);
        assert_eq!(screens.look(two(), 1.8), Change::Nothing);
    }

    #[test]
    fn a_change_that_lasts_counts() {
        let mut screens = Screens::default();
        screens.look(two(), 0.0);
        let one = two()[1..].to_vec();
        assert_eq!(screens.look(one.clone(), 1.0), Change::Unsettled);
        assert_eq!(screens.due(), Some(2.0));
        assert_eq!(screens.look(one.clone(), 2.1), Change::Settled(one));
        assert_eq!(screens.due(), None);
    }

    #[test]
    fn somebody_may_have_missed_that_a_monitor_was_gone() {
        let mut screens = Screens::default();
        screens.look(two(), 0.0);
        let mut again = two();
        again[1].handle = 2;
        again[0].usable = Rect::new(0.0, 30.0, 1920.0, 1050.0);
        assert_eq!(screens.look(again.clone(), 1.0), Change::Unsettled);
        let change = screens.look(again.clone(), 1.1);
        assert_eq!(change, Change::Settled(again.clone()));
        assert_eq!(screens.look(again, 1.2), Change::Nothing);
    }

    #[test]
    fn a_bar_counts_at_once() {
        let mut screens = Screens::default();
        screens.look(two(), 0.0);
        let mut with_bar = two();
        with_bar[0].usable = Rect::new(0.0, 30.0, 1920.0, 1050.0);
        let change = screens.look(with_bar.clone(), 1.0);
        assert_eq!(change, Change::Settled(with_bar));
    }
}
