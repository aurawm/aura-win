//! Has the borders of windows turn from one colour into another, and windows get more or less opaque,
//! on a thread of its own.
//!
//! Windows has no call that does this bit by bit, so the thread says it anew for every picture of the
//! screen. It sleeps as long as nothing changes. If the focus comes back before all of it is over,
//! everything turns around where it is.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};

use tracing::error;
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;

use super::canvas::OPAQUE;
use super::clock::{clock, wait_for_beat};
use super::glider::are_animations_on;
use super::opacity::{self, State};
use super::{color_ref, home, panel};
use crate::config::Color;
use crate::manager::Handle;

enum Order {
    /// Nothing for the usual one.
    Border(Handle, Option<Color>, f64),
    /// Nothing if nobody is to be able to see through it.
    Opacity(Handle, Option<f64>, f64),
}

/// Some numbers on their way to others.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Change<const N: usize> {
    from: [f64; N],
    to: [f64; N],
    since: f64,
    /// In seconds.
    time: f64,
    ease: Ease,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ease {
    /// A colour is to answer to the focus at once.
    FastAtFirst,
    Smooth,
}

impl Ease {
    fn of(self, share: f64) -> f64 {
        match self {
            Self::FastAtFirst => 1.0 - (1.0 - share).powi(3),
            Self::Smooth => share * share * (3.0 - 2.0 * share),
        }
    }
}

impl<const N: usize> Change<N> {
    fn resting(at: [f64; N], ease: Ease) -> Self {
        Self {
            from: at,
            to: at,
            since: 0.0,
            time: 0.0,
            ease,
        }
    }

    fn at(&self, now: f64) -> [f64; N] {
        if self.is_over(now) {
            return self.to;
        }
        let share = self.ease.of(((now - self.since) / self.time).max(0.0));
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * share)
    }

    fn is_over(&self, now: f64) -> bool {
        now >= self.since + self.time
    }

    /// Goes on from where it is. If it is on its way there already, nothing changes.
    fn turned(self, to: [f64; N], now: f64, time: f64) -> Self {
        if self.to == to {
            return self;
        }
        Self {
            from: self.at(now),
            to,
            since: now,
            time,
            ..self
        }
    }
}

struct Border {
    change: Change<3>,
    shown: Option<Color>,
}

struct Sheet {
    change: Change<1>,
    shown: Option<u8>,
    /// Whether nobody is to be able to see through it in the end.
    leaves: bool,
    /// Whether its window has been asked to become one that can be seen through.
    is_asked: bool,
    /// Whether one could see a change already.
    is_ready: bool,
}

impl Sheet {
    /// Goes on. Says whether there is still something to do for it.
    fn step(&mut self, window: Handle, now: f64) -> bool {
        match opacity::state_of(window) {
            State::Busy => true,
            State::Gone | State::Foreign => false,
            // Either it is as before again, or its program does not want it.
            State::Usual if self.leaves || self.is_asked => false,
            State::Usual => {
                (self.is_asked, self.is_ready) = (true, false);
                opacity::prepare(window);
                true
            }
            State::Ready => {
                if !std::mem::replace(&mut self.is_ready, true) {
                    self.change.since = now;
                }
                self.show(window, now)
            }
        }
    }

    fn show(&mut self, window: Handle, now: f64) -> bool {
        let [share] = self.change.at(now);
        let opacity = (share * f64::from(OPAQUE)).round() as u8;
        if self.shown.replace(opacity) != Some(opacity) {
            panel::set_opacity(window.hwnd(), opacity);
        }
        let is_over = self.change.is_over(now);
        if is_over && self.leaves {
            opacity::put_back(window);
        }
        !is_over || self.leaves
    }
}

#[derive(Default)]
struct Tint {
    borders: BTreeMap<Handle, Border>,
    sheets: BTreeMap<Handle, Sheet>,
}

fn parts(Color(color): Color) -> [f64; 3] {
    color.map(f64::from)
}

impl Tint {
    fn obey(&mut self, order: Order, now: f64) {
        match order {
            Order::Border(window, None, _) => {
                self.borders.remove(&window);
                home::set_border(window.hwnd(), None);
            }
            Order::Border(window, Some(color), time) => {
                // Nobody knows the colour that Windows has given it, so the first one is there at
                // once.
                let border = self.borders.entry(window).or_insert_with(|| Border {
                    change: Change::resting(parts(color), Ease::FastAtFirst),
                    shown: None,
                });
                border.change = border.change.turned(parts(color), now, time);
            }
            Order::Opacity(window, share, time) => {
                let sheet = self.sheets.entry(window).or_insert_with(|| Sheet {
                    change: Change::resting([1.0], Ease::Smooth),
                    shown: None,
                    leaves: false,
                    is_asked: false,
                    is_ready: false,
                });
                sheet.change = sheet.change.turned([share.unwrap_or(1.0)], now, time);
                (sheet.leaves, sheet.is_asked) = (share.is_none(), false);
            }
        }
    }

    /// Goes on. Says whether anything still changes.
    fn step(&mut self, now: f64) -> bool {
        // SAFETY: Windows checks the handle.
        let is_there = |window: &Handle| unsafe { IsWindow(window.hwnd()) } != 0;
        self.borders.retain(|window, _| is_there(window));
        self.sheets.retain(|window, _| is_there(window));
        let mut goes_on = false;
        for (window, border) in &mut self.borders {
            let color = Color(border.change.at(now).map(|part| part.round() as u8));
            if border.shown.replace(color) != Some(color) {
                home::set_border(window.hwnd(), Some(color_ref(color)));
            }
            goes_on |= !border.change.is_over(now);
        }
        for (window, sheet) in &mut self.sheets {
            goes_on |= sheet.step(*window, now);
        }
        goes_on
    }

    fn work(mut self, orders: &Receiver<Order>) {
        while let Ok(first) = orders.recv() {
            self.obey(first, clock());
            loop {
                match orders.try_recv() {
                    Ok(order) => {
                        self.obey(order, clock());
                        continue;
                    }
                    Err(TryRecvError::Disconnected) => return,
                    Err(TryRecvError::Empty) => {}
                }
                if !self.step(clock()) {
                    break;
                }
                wait_for_beat();
            }
        }
    }
}

pub struct Tinter {
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Tinter {
    pub fn new() -> Self {
        let (sender, orders) = channel();
        let work = move || Tint::default().work(&orders);
        let thread = thread::Builder::new().name("tint".into()).spawn(work);
        let thread = thread
            .inspect_err(|err| error!("borders stay as they are: {err}"))
            .ok();
        Self {
            orders: Some(sender),
            thread,
        }
    }

    pub fn set_border(&self, window: Handle, color: Option<Color>, time: f64) {
        self.send(Order::Border(window, color, time_to_see(time)));
    }

    pub fn set_opacity(&self, window: Handle, share: Option<f64>, time: f64) {
        self.send(Order::Opacity(window, share, time_to_see(time)));
    }

    fn send(&self, order: Order) {
        // If there is no thread, its start has said so.
        let _ = self.orders.as_ref().map(|orders| orders.send(order));
    }
}

fn time_to_see(time: f64) -> f64 {
    if are_animations_on() { time } else { 0.0 }
}

/// Nobody changes anything any more after this, so everything can be put back.
impl Drop for Tinter {
    fn drop(&mut self) {
        self.orders = None;
        if self.thread.take().is_some_and(|it| it.join().is_err()) {
            error!("the thread for borders has crashed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: [f64; 3] = [59.0, 66.0, 97.0];
    const LIGHT: [f64; 3] = [125.0, 207.0, 255.0];
    const TIME: f64 = 0.2;

    #[test]
    fn a_colour_turns_around_where_it_is() {
        let rest = Change::resting(DARK, Ease::FastAtFirst);
        assert_eq!(rest.at(9.0), DARK);
        let there = rest.turned(LIGHT, 5.0, TIME);
        assert_eq!((there.at(5.0), there.at(5.2)), (DARK, LIGHT));
        let reds = (0..=20).map(|step| there.at(5.0 + f64::from(step) / 100.0)[0]);
        assert!(reds.clone().is_sorted());
        // Fast at first.
        assert!(there.at(5.05)[0] > f64::midpoint(DARK[0], LIGHT[0]));
        // The same wish again does not start over.
        assert_eq!(there.turned(LIGHT, 5.05, TIME), there);
        let back = there.turned(DARK, 5.05, TIME);
        assert_eq!(back.at(5.05), there.at(5.05));
        assert!(back.at(5.1)[0] < there.at(5.05)[0] && back.at(5.26) == DARK);
    }

    #[test]
    fn without_a_time_it_is_there_at_once() {
        let there = Change::resting([1.0], Ease::Smooth).turned([0.9], 5.0, 0.0);
        assert!(there.is_over(5.0));
        assert_eq!(there.at(5.0), [0.9]);
    }
}
