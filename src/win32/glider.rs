//! Has windows glide, on a thread of its own.
//!
//! The windows themselves go to their place at once, behind a curtain with live pictures of them.
//! Only the pictures glide. So a program draws its window once at its new size, however long one
//! sees it on its way, and even one that is slow or hangs does not make anything stutter. Where
//! a program draws, there is a still in front of its live picture meanwhile. Each picture ends
//! where its window really is, which is not always where it was asked to go.

use std::collections::BTreeMap;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tracing::{debug, error};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW, WM_APP, WM_QUIT,
};
use windows_sys::core::BOOL;

use super::curtain::{self, CURTAIN, Curtain, Moved, clock, is_topmost, outer_of};
use super::desktop::{is_in_hand, place};
use super::panel;
use super::still::{STILL, Still};
use super::trips::{Order, Trip, Trips, around, is_inside};
use crate::geom::Rect;
use crate::manager::Handle;

/// There is a window that is to glide.
const GO: u32 = WM_APP + 1;
/// How long the curtain takes to vanish, in seconds. What pictures do not show comes back during
/// that: shadows, and what is blurred behind a window.
const FADE: f64 = 0.08;
/// So much wider than needed is a curtain on each side, in px. Bars above windows only say later
/// that they come along, and then it is large enough for them.
const MARGIN: f64 = 40.0;

fn obey(orders: impl IntoIterator<Item = Order>) {
    for (window, to) in orders {
        place(window.hwnd(), to);
    }
}

/// Curtains in front of each other. If one is too small, there is a larger one in front of it,
/// and it goes once that hides it.
#[derive(Default)]
struct Curtains {
    /// With how many pictures of the screen there have been since then.
    all: Vec<(Curtain, u32)>,
}

impl Curtains {
    /// One more picture has been on the screen.
    fn count(&mut self) {
        let Some((_, age)) = self.all.last_mut() else {
            return;
        };
        *age += 1;
        if *age >= 2 {
            self.all.drain(..self.all.len() - 1);
        }
    }

    /// Makes sure that there is one for this part of the screen. Says whether that has worked.
    fn cover(&mut self, region: Rect) -> bool {
        let front = self.all.last().map(|(curtain, _)| curtain.region());
        if front.is_some_and(|front| is_inside(region, front)) {
            return true;
        }
        let region = front.map_or(region, |front| around(front, region));
        let region = region.inset(-MARGIN);
        let curtain = Curtain::new(region).map(|curtain| (curtain, 0));
        let is_there = curtain.is_some();
        self.all.extend(curtain);
        is_there
    }

    /// What one that has been there for at least so many pictures hides. After one, pictures can
    /// be somewhere else than their windows. After two, nobody sees the windows themselves any
    /// more.
    fn hides_since(&self, least: u32) -> Option<Rect> {
        let mut all = self.all.iter().rev().filter(|(_, age)| *age >= least);
        all.next().map(|(curtain, _)| curtain.region())
    }

    fn show(&mut self, places: &BTreeMap<Handle, Moved>, opacity: f64) {
        for (curtain, age) in &mut self.all {
            curtain.show(&curtain::scene(curtain.region(), places));
            // A new one has to have all its pictures before anybody sees it.
            curtain.set_opacity(if *age == 0 { 0.0 } else { opacity });
        }
    }
}

/// One for each window that has ever needed one, with how many pictures of the screen there have
/// been since it was frozen.
#[derive(Default)]
struct Stills(BTreeMap<Handle, (Still, Option<u32>)>);

impl Stills {
    /// So many pictures later nothing that a program draws gets on it any more.
    const AGE: u32 = 2;

    /// Freezes what a window looks like. Nothing if that does not work.
    fn take(&mut self, window: Handle) -> Option<Handle> {
        // If the window is gone, another one may have its number.
        self.0
            .retain(|of, (still, _)| *of != window || still.freeze());
        if let Some((still, age)) = self.0.get_mut(&window) {
            *age = Some(0);
            return Some(still.handle());
        }
        let mut still = Still::new(window)?;
        let handle = still.handle();
        let is_frozen = still.freeze();
        is_frozen.then(|| self.0.insert(window, (still, Some(0))))?;
        Some(handle)
    }

    /// One more picture has been on the screen.
    fn count(&mut self) {
        let ages = self.0.values_mut().filter_map(|(_, age)| age.as_mut());
        ages.for_each(|age| *age += 1);
    }

    /// Those that do not change any more.
    fn ready(&self) -> impl Iterator<Item = Handle> {
        let is_old = |age: &Option<u32>| age.is_some_and(|age| age >= Self::AGE);
        let old = self.0.values().filter(move |(_, age)| is_old(age));
        old.map(|(still, _)| still.handle())
    }

    fn release(&mut self, is_needed: impl Fn(Handle) -> bool) {
        for (still, age) in self.0.values_mut() {
            if age.is_some() && !is_needed(still.handle()) {
                *age = None;
                still.thaw();
            }
        }
    }

    /// Nothing moves now, so there is time to get everything ready for the next time.
    fn tidy_up(&mut self) {
        self.release(|_| false);
        self.0.retain(|_, (still, _)| still.fit());
    }
}

struct Shared {
    /// Whoever asks a window to move holds this meanwhile. So nobody asks for an old place after
    /// a new one.
    trips: Mutex<Trips>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Trips> {
        self.trips.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        // SAFETY: this is about the thread itself. The message is ours, and Windows fills it in
        // before anybody uses it.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let (mut message, mut stills): (MSG, _) = (zeroed(), Stills::default());
            while !self.lock().is_over && GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                match message.message {
                    GO => {
                        self.play(&mut stills);
                        stills.tidy_up();
                    }
                    _ => _ = DispatchMessageW(&raw const message),
                }
            }
        }
    }

    fn ask(&self, safe: Option<Rect>) {
        let mut trips = self.lock();
        obey(trips.ask(safe, real_place_of));
    }

    /// Freezes what those windows look like that need it. Whoever wants to move a window does not
    /// have to wait for that.
    fn make(&self, stills: &mut Stills) {
        let wanted = self.lock().without_still();
        for window in wanted {
            let still = stills.take(window);
            self.lock().take_still(window, still);
        }
    }

    /// Where the pictures are to be at `now`.
    fn go_on(&self, now: f64, curtains: &Curtains, stills: &Stills) -> BTreeMap<Handle, Moved> {
        let mut trips = self.lock();
        stills.ready().for_each(|still| trips.freeze(still));
        trips.go_on(now, curtains.hides_since(1), real_place_of)
    }

    /// Goes on until everything is where it belongs and the curtain is gone.
    fn play(&self, stills: &mut Stills) {
        let mut curtains = Curtains::default();
        let (mut count, mut longest, mut quiet_since) = (0, 0.0_f64, None);
        loop {
            answer_messages();
            self.make(stills);
            let now = curtain::next_picture();
            let (region, last) = {
                let trips = self.lock();
                (trips.region(), trips.last)
            };
            if region.is_some_and(|region| !curtains.cover(region)) {
                error!("Windows does not open a window for pictures of others");
                let mut trips = self.lock();
                return obey(trips.jump());
            }
            let places = self.go_on(now, &curtains, stills);
            quiet_since = (places.is_empty()).then(|| quiet_since.unwrap_or(now));
            let opacity = quiet_since.map_or(1.0, |since| 1.0 - (now - since) / FADE);
            if opacity <= 0.0 {
                break;
            }
            curtains.show(&places, opacity);
            // Only now, because Windows is busy with that, and so the programs have the rest of
            // the time until the next picture.
            self.ask(curtains.hides_since(2));
            curtain::wait_for_picture();
            curtains.count();
            stills.count();
            let trips = self.lock();
            stills.release(|still| trips.needs(still));
            drop(trips);
            longest = longest.max(if count > 0 { now - last } else { 0.0 });
            count += 1;
        }
        debug!(
            "showed {count} pictures, the longest one for {:.0} ms",
            longest * 1000.0
        );
    }
}

/// Windows wants to be sure that a thread with windows is still there.
fn answer_messages() {
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

/// Nothing if the window is gone, or if somebody holds it and has to see where it really is.
fn real_place_of(window: Handle) -> Option<Rect> {
    outer_of(window.hwnd()).filter(|_| !is_in_hand(window.hwnd()))
}

/// Whether the user of this computer wants to see anything move at all.
fn are_animations_on() -> bool {
    let mut is_on: BOOL = 1;
    // SAFETY: for this question Windows writes such a number, and this one is ours.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut is_on).cast(), 0) };
    is_on != 0
}

pub struct Glider {
    shared: Arc<Shared>,
    /// Without it, windows jump.
    thread: Option<u32>,
}

impl Glider {
    pub fn new() -> Self {
        let trips = Mutex::default();
        let shared = Arc::new(Shared { trips });
        let work = {
            let shared = shared.clone();
            move || shared.work()
        };
        let thread = panel::start("glider", &[CURTAIN, STILL], Some(curtain::procedure), work)
            .inspect_err(|err| error!("windows jump to their place: {err:#}"))
            .ok();
        Self { shared, thread }
    }

    /// Has a window glide to a place.
    pub fn send(&self, window: Handle, to: Rect, time: f64) {
        let to = to.round();
        let mut trips = self.shared.lock();
        let (last, now) = (trips.all.remove(&window), clock().max(trips.last));
        let can_glide = are_animations_on() && !is_topmost(window.hwnd());
        let from = outer_of(window.hwnd()).filter(|_| can_glide);
        let trip = from.and_then(|from| Trip::new(from, to, now, time, last));
        match trip.filter(|_| self.post(GO)) {
            Some(trip) => _ = trips.all.insert(window, trip),
            None => place(window.hwnd(), to),
        }
    }

    /// Whether a window has been asked to go where it belongs. That takes until nobody sees it.
    pub fn has_asked(&self, window: Handle) -> bool {
        let trips = self.shared.lock();
        let trip = trips.all.get(&window);
        trip.is_none_or(Trip::has_been_asked)
    }

    /// Has a window be somewhere at once. If its picture is on its way there, it goes on.
    pub fn place(&self, window: Handle, to: Rect) {
        let trips = self.shared.lock();
        let is_on_its_way = |trip: &Trip| trip.goal() == to.round();
        match trips.all.get(&window).filter(|trip| is_on_its_way(trip)) {
            Some(trip) if !trip.has_been_asked() => {}
            Some(_) => place(window.hwnd(), to),
            None => {
                drop(trips);
                self.instead(window, || place(window.hwnd(), to));
            }
        }
    }

    /// Does something else with a window that may be on its way.
    pub fn instead(&self, window: Handle, act: impl FnOnce()) {
        let mut trips = self.shared.lock();
        if let Some(last) = trips.all.remove(&window) {
            obey(last.orders(window).skip(1));
        }
        act();
    }

    /// For the thread of the bars.
    pub fn escort(&self) -> Escort {
        Escort(self.shared.clone())
    }

    fn post(&self, message: u32) -> bool {
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        let post = |thread| unsafe { PostThreadMessageW(thread, message, 0, 0) != 0 };
        self.thread.is_some_and(post)
    }
}

/// Has bars go along with their windows.
pub struct Escort(Arc<Shared>);

impl Escort {
    /// Says where a bar belongs now if it belongs to `place` in the end.
    pub fn attach(&self, bar: Handle, window: Handle, place: Rect) -> Rect {
        self.0.lock().attach(bar, window, place)
    }
}

/// Nothing moves any more after this.
impl Drop for Glider {
    fn drop(&mut self) {
        let mut trips = self.shared.lock();
        obey(trips.jump());
        trips.is_over = true;
        drop(trips);
        self.post(WM_QUIT);
    }
}
