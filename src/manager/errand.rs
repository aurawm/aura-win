//! Getting a window to where it belongs, without ever waiting for it or insisting forever.
//!
//! A request to move only ends up in the queue of a program. That may be busy, may have
//! its own idea of a size, or may move the window again. So somebody has to look what
//! became of it, ask again, and know when to leave it at that.

use super::os::is_same;
use super::sizes::is_same_corner;
use crate::geom::{Rect, Vec2};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    /// What one is to see of the window.
    At(Rect),
    /// Anywhere that nobody can see.
    Parked,
}

/// What to do about a window now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Send,
    /// It was there, and has gone somewhere else by itself.
    Strayed,
    /// It does not do as it is told.
    Refused,
}

/// How long to wait before looking whether a request has come true, in seconds. This
/// doubles each time.
const PATIENCE: f64 = 0.08;
const TRIES: u32 = 6;
/// The tries that may be used to find out what is wrong.
const TESTS: [u32; 2] = [3, 5];
/// How long to wait before looking at a program that hangs again. The last request is
/// still in its queue, and more of them would not help.
const WHILE_HUNG: f64 = 1.0;
/// How long to leave a window alone that does not do as it is told, in seconds.
const TRUCE: f64 = 5.0;
/// How often a window may stray within how many seconds before it gets its will.
const STRAYS: u32 = 5;
const STRAY_TIME: f64 = 10.0;
const NO_STRAYS: (u32, f64) = (0, f64::NEG_INFINITY);
/// The time for which a window is left alone does not get longer any more after so many times.
const MOST_TRUCES: u32 = 10;

fn patience(tries: u32) -> f64 {
    PATIENCE * f64::from(1 << (tries - 1))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Due,
    Sent { tries: u32, again_at: f64 },
    Done,
    Refused { at: Rect, since: f64 },
}

#[derive(Debug, Clone)]
pub struct Errand {
    goal: Goal,
    state: State,
    /// How often it has strayed, and since when that has been counted.
    strays: (u32, f64),
    /// How often it has got another chance after it has refused.
    truces: u32,
    /// Where the window was when it was asked first.
    from: Rect,
    /// The same for the last time. What it was asked in between may have been a test.
    last_from: Rect,
    /// Whether the window has heard of the last request.
    has_heard: bool,
}

impl Errand {
    pub fn new(goal: Goal) -> Self {
        Self {
            goal,
            state: State::Due,
            strays: NO_STRAYS,
            truces: 0,
            from: Rect::default(),
            last_from: Rect::default(),
            has_heard: true,
        }
    }

    pub fn goal(&self) -> Goal {
        self.goal
    }

    pub fn is_done(&self) -> bool {
        self.state == State::Done
    }

    /// Goes on with a window that somebody has just looked at and that was at `at`.
    pub fn step(&mut self, is_there: bool, at: Rect, now: f64, is_hung: bool) -> Step {
        match self.state {
            State::Due => self.send_first(at, now),
            State::Done if is_there => Step::Nothing,
            State::Done => Step::Strayed,
            _ if is_there => {
                self.state = State::Done;
                Step::Nothing
            }
            State::Sent { again_at, .. } if now < again_at => Step::Nothing,
            State::Sent { tries, .. } if is_hung => {
                let again_at = now + WHILE_HUNG;
                self.state = State::Sent { tries, again_at };
                Step::Nothing
            }
            State::Sent { tries, .. } if tries < TRIES => self.send(tries + 1, at, now),
            State::Sent { .. } => {
                self.state = State::Refused { at, since: now };
                Step::Refused
            }
            State::Refused { at: last, since } => match is_same(at, last) || now - since < TRUCE {
                true => Step::Nothing,
                false => self.send_first(at, now),
            },
        }
    }

    /// The same for what is never up to the window. Says whether to ask it now.
    pub fn pursue(&mut self, is_there: bool, at: Rect, now: f64, is_hung: bool) -> bool {
        let step = match self.step(is_there, at, now, is_hung) {
            Step::Strayed => self.insist(at, now),
            step => step,
        };
        step == Step::Send
    }

    /// Whether the window has been asked for the first time just now.
    pub fn is_first_try(&self) -> bool {
        matches!(self.state, State::Sent { tries: 1, .. })
    }

    /// Says whether the window has heard of the last request yet. Its time only starts then.
    pub fn tell(&mut self, has_heard: bool, now: f64) {
        let had_heard = std::mem::replace(&mut self.has_heard, has_heard);
        if let State::Sent { tries, again_at } = &mut self.state
            && !(had_heard && has_heard)
        {
            *again_at = now + patience(*tries);
        }
    }

    /// Whether the window is to go somewhere and may still do so.
    pub fn is_under_way(&self) -> bool {
        matches!(self.state, State::Due | State::Sent { .. })
    }

    /// Whether the window has been asked, and was last seen where it was before that.
    pub fn is_open(&self, at: Rect) -> bool {
        matches!(self.state, State::Sent { .. }) && is_same(at, self.from)
    }

    /// Whether the window has not done anything yet since it was asked, although it still has
    /// time, or cannot.
    pub fn is_waiting(&self, at: Rect, now: f64, is_hung: bool) -> bool {
        let State::Sent { again_at, .. } = self.state else {
            return false;
        };
        self.is_open(at) && (is_hung || now < again_at)
    }

    /// Whether the window has done something since it was asked last, and has had its time. If it
    /// is not where it should be then, that is its answer. If it has not done anything, its
    /// program may only be slow.
    pub fn is_answered(&self, at: Rect, now: f64) -> bool {
        let is_over = match self.state {
            State::Sent { again_at, .. } => now >= again_at,
            State::Refused { .. } => true,
            State::Due | State::Done => false,
        };
        is_over && !is_same(at, self.last_from)
    }

    /// Whether the window can only be where it is because of the last request, if that has asked
    /// for this corner. Otherwise it may still be busy with an earlier one.
    pub fn is_proof(&self, corner: Vec2) -> bool {
        !is_same_corner(self.last_from.min(), corner)
    }

    /// Whether the request that is about to be sent may ask for something else, to find out
    /// why the window is not where it should be. The one after it asks for the goal again.
    pub fn is_time_to_test(&self) -> bool {
        matches!(self.state, State::Sent { tries, .. } if TESTS.contains(&tries))
    }

    fn send_first(&mut self, at: Rect, now: f64) -> Step {
        self.from = at;
        self.send(1, at, now)
    }

    fn send(&mut self, tries: u32, at: Rect, now: f64) -> Step {
        self.last_from = at;
        let again_at = now + patience(tries);
        self.state = State::Sent { tries, again_at };
        self.has_heard = true;
        Step::Send
    }

    /// Has a window that has strayed come back, unless that keeps happening.
    pub fn insist(&mut self, at: Rect, now: f64) -> Step {
        let (count, since) = self.strays;
        self.strays = match now - since < STRAY_TIME {
            true => (count + 1, since),
            false => (1, now),
        };
        if self.strays.0 > STRAYS {
            self.state = State::Refused { at, since: now };
            return Step::Refused;
        }
        self.send_first(at, now)
    }

    /// Starts over, whatever the window has done so far. One that is where it belongs is only
    /// asked again if it does not stay there.
    pub fn renew(&mut self) {
        (self.strays, self.truces) = (NO_STRAYS, 0);
        if !self.is_done() {
            self.state = State::Due;
        }
    }

    /// Tries it again after a while with a window that has refused, even if it is still where it was
    /// then. This is for those that others move without having seen what became of the last request.
    /// One that does not do as it is told whatever happens is left alone for longer each time.
    pub fn forgive(&mut self, now: f64) {
        let truce = TRUCE * f64::from(1 << self.truces.min(MOST_TRUCES));
        if matches!(self.state, State::Refused { since, .. } if now - since >= truce) {
            self.truces += 1;
            self.strays = NO_STRAYS;
            self.state = State::Due;
        }
    }

    /// The window has got its will, and that is where it belongs now.
    pub fn settle_for(&mut self, goal: Goal) {
        (self.goal, self.state) = (goal, State::Done);
    }

    /// When somebody has to look at the window again.
    pub fn due(&self) -> Option<f64> {
        match self.state {
            State::Due => Some(f64::NEG_INFINITY),
            State::Sent { again_at, .. } => Some(again_at),
            State::Done | State::Refused { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THERE: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);
    const ELSEWHERE: Rect = Rect::new(50.0, 50.0, 700.0, 500.0);

    fn errand() -> Errand {
        Errand::new(Goal::At(THERE))
    }

    /// How often it sends something in so many seconds to a window that stays put.
    fn requests(errand: &mut Errand, at: impl Fn(f64) -> Rect, hung: bool, seconds: f64) -> u32 {
        let steps = (seconds / 0.01) as u32;
        let steps = (0..steps).map(|i| f64::from(i) * 0.01);
        let sent = steps.map(|now| {
            let at = at(now);
            match errand.step(at == THERE, at, now, hung) {
                Step::Send => 1,
                Step::Strayed => u32::from(errand.insist(at, now) == Step::Send),
                _ => 0,
            }
        });
        sent.sum()
    }

    #[test]
    fn a_window_has_its_time_once_it_has_heard_of_it() {
        let mut errand = errand();
        assert_eq!(errand.step(false, ELSEWHERE, 0.0, false), Step::Send);
        for step in 0..100 {
            let now = f64::from(step) / 50.0;
            errand.tell(false, now);
            assert_eq!(errand.step(false, ELSEWHERE, now, false), Step::Nothing);
            assert!(errand.due().is_some_and(|due| due > now));
        }
        for now in [2.0, 2.05] {
            errand.tell(true, now);
            assert_eq!(errand.step(false, ELSEWHERE, now, false), Step::Nothing);
        }
        errand.tell(true, 2.1);
        assert_eq!(errand.step(false, ELSEWHERE, 2.1, false), Step::Send);
    }

    #[test]
    fn a_window_that_obeys_is_asked_once() {
        let mut errand = errand();
        let at = |now| if now < 0.03 { ELSEWHERE } else { THERE };
        assert_eq!(requests(&mut errand, at, false, 60.0), 1);
        assert!(errand.is_done());
        assert_eq!(errand.due(), None);
    }

    #[test]
    fn a_window_that_never_moves_is_left_alone_after_a_while() {
        let mut errand = errand();
        assert_eq!(requests(&mut errand, |_| ELSEWHERE, false, 60.0), TRIES);
        assert_eq!(errand.due(), None);
    }

    #[test]
    fn a_program_that_hangs_is_not_flooded_and_not_given_up() {
        let mut errand = errand();
        assert_eq!(requests(&mut errand, |_| ELSEWHERE, true, 60.0), 1);
        assert!(errand.due().is_some());
        // The request comes true as soon as it goes on.
        assert_eq!(errand.step(true, THERE, 61.0, false), Step::Nothing);
        assert!(errand.is_done());
    }

    #[test]
    fn a_window_that_strays_comes_back() {
        let mut errand = errand();
        errand.step(false, ELSEWHERE, 0.0, false);
        errand.step(true, THERE, 0.1, false);
        assert_eq!(errand.step(false, ELSEWHERE, 1.0, false), Step::Strayed);
        assert_eq!(errand.insist(ELSEWHERE, 1.0), Step::Send);
    }

    #[test]
    fn a_window_that_always_fights_back_gets_its_will() {
        let mut errand = errand();
        // It obeys, and moves again a moment later, all the time.
        let at = |now: f64| match (now * 10.0) as u32 % 2 {
            0 => THERE,
            _ => ELSEWHERE,
        };
        let sent = requests(&mut errand, at, false, 60.0);
        assert!(sent < 120, "{sent}");
    }

    #[test]
    fn a_window_that_is_forgiven_gets_fewer_and_fewer_chances() {
        let mut errand = errand();
        let mut chances = Vec::new();
        for step in 0..60_000 {
            let now = f64::from(step) * 0.01;
            errand.forgive(now);
            if errand.step(false, ELSEWHERE, now, false) == Step::Send && errand.is_first_try() {
                chances.push(now);
            }
        }
        let pauses: Vec<_> = chances.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!((5.0..11.0).contains(&pauses[0]), "{pauses:?}");
        assert!(
            pauses.windows(2).all(|pair| pair[1] > pair[0] + 4.0),
            "{pauses:?}"
        );
        assert_eq!(chances.len(), 7, "{pauses:?}");
        // Once it has done as it is told nobody remembers that.
        errand.step(true, THERE, 600.0, false);
        errand.renew();
        for _ in 0..=STRAYS {
            errand.insist(ELSEWHERE, 601.0);
        }
        errand.forgive(601.0 + TRUCE);
        assert_eq!(errand.step(false, ELSEWHERE, 606.0, false), Step::Send);
    }

    #[test]
    fn a_window_has_only_answered_once_it_has_done_something() {
        let mut errand = errand();
        errand.step(false, ELSEWHERE, 0.0, false);
        assert!(!errand.is_answered(ELSEWHERE, 1.0));
        let other = ELSEWHERE.translated(crate::geom::vec2(30.0, 0.0));
        assert!(!errand.is_answered(other, 0.01));
        assert!(errand.is_answered(other, 1.0));
    }

    #[test]
    fn a_program_has_something_to_do_until_its_window_changes() {
        let mut errand = errand();
        assert!(!errand.is_waiting(ELSEWHERE, 0.0, false));
        errand.step(false, ELSEWHERE, 0.0, false);
        assert!(errand.is_waiting(ELSEWHERE, 0.01, false));
        assert!(!errand.is_waiting(ELSEWHERE, 1.0, false));
        assert!(errand.is_waiting(ELSEWHERE, 1.0, true));
        assert!(!errand.is_waiting(THERE, 0.01, false));
    }

    #[test]
    fn the_last_request_is_never_a_test() {
        let mut errand = errand();
        let tests = (1..=TRIES).map(|i| {
            assert_eq!(
                errand.step(false, ELSEWHERE, f64::from(i) * 9.0, false),
                Step::Send
            );
            errand.is_time_to_test()
        });
        assert_eq!(
            tests.collect::<Vec<_>>(),
            [false, false, true, false, true, false]
        );
    }

    #[test]
    fn a_window_that_refused_gets_another_chance_once_it_changes() {
        let mut errand = errand();
        requests(&mut errand, |_| ELSEWHERE, false, 10.0);
        let other = Rect::new(60.0, 60.0, 600.0, 400.0);
        assert_eq!(errand.step(false, other, 20.0, false), Step::Send);
    }
}
