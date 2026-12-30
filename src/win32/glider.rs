//! Has windows glide, on a thread of its own.
//!
//! The windows themselves go to their place at once, behind a curtain with live pictures of them.
//! Only the pictures glide, and the compositor of Windows moves them, in every single picture of
//! the screen. This thread only says once where they go, and then sees to it that every window
//! hears of its place while nobody sees that. So a program draws its window once at its new size,
//! however long one sees it on its way, and nothing stutters, however busy the programs or this
//! thread are. Where a program draws, there is a still in front of its live picture meanwhile. Each
//! picture ends where its window really is, which is not always where it was asked to go.

use std::collections::BTreeMap;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use tracing::{debug, error, warn};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW,
    SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW, WM_APP, WM_QUIT,
};
use windows_sys::core::BOOL;

use super::bars::tabs_of;
use super::clock::{clock, wait_for_beat, wait_until_seen};
use super::curtain::{self, CURTAIN, Curtain, FADE, GROUND, Moved, outer_of};
use super::desktop::{is_in_hand, move_to, place_as_it_is};
use super::panel;
use super::still::{STILL, Still};
use super::trips::{Order, Trip, Trips};
use crate::geom::{Rect, Vec2};
use crate::manager::{Handle, Slide, Way};

/// There is a window that is to glide.
const GO: u32 = WM_APP + 1;
/// How often to look for windows that set out while others get ready. They wait for each other, but
/// not without end.
const MOST_LOOKS: u32 = 4;

fn obey(orders: impl IntoIterator<Item = Order>) {
    // Nobody restores a window that is on its way, so one that is maximised stays so.
    for (window, to) in orders {
        place_as_it_is(window.hwnd(), to);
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
        // SAFETY: this is about the thread itself.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
        // It takes a while to make one, so there is one before anybody needs it.
        let (mut curtain, mut stills) = (new_curtain(), Stills::default());
        // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
        unsafe {
            let mut message: MSG = zeroed();
            while !self.lock().is_over && GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                match message.message {
                    GO => {
                        if curtain.as_ref().is_some_and(|curtain| !curtain.works()) {
                            warn!("Windows has another compositor now");
                            (curtain, stills) = (None, Stills::default());
                        }
                        curtain = self.perform(curtain.or_else(new_curtain), &mut stills);
                        stills.tidy_up();
                    }
                    _ => _ = DispatchMessageW(&raw const message),
                }
            }
        }
    }

    /// Has everything get to its place, whatever happens. Gives the curtain back if it still works.
    fn perform(&self, curtain: Option<Curtain>, stills: &mut Stills) -> Option<Curtain> {
        let played = curtain.map(|mut curtain| self.play(&mut curtain, stills).map(|()| curtain));
        match played {
            Some(Ok(curtain)) => return Some(curtain),
            Some(Err(err)) => error!("the curtain does not work any more: {err:#}"),
            None => {}
        }
        obey(self.lock().jump());
        None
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

    /// How the pictures go on from `now` on.
    fn go_on(&self, now: f64, stills: &Stills) -> BTreeMap<Handle, Moved> {
        let mut trips = self.lock();
        stills.ready().for_each(|still| trips.freeze(still));
        trips.go_on(now, real_place_of)
    }

    /// Has the curtain hide all windows that are on their way, and gets their pictures. The first
    /// one is heard of as soon as it sets out, and the others right after that. If nobody looked
    /// again, one would see those that are always on top stay where they are, while everything
    /// else moves already.
    fn get_ready(&self, curtain: &mut Curtain) -> Result<()> {
        let mut is_new = false;
        for _ in 0..MOST_LOOKS {
            let (region, windows, held) = {
                let trips = self.lock();
                (trips.region(), trips.windows(), trips.held)
            };
            region
                .into_iter()
                .for_each(|region| curtain.cover(region, held));
            curtain.climb(&windows);
            is_new |= curtain.prepare(&windows)?;
            let are_all = || self.lock().windows().is_subset(&windows);
            if !are_all() {
                continue;
            }
            if !std::mem::take(&mut is_new) {
                break;
            }
            wait_for_beat();
            if are_all() {
                break;
            }
        }
        Ok(())
    }

    /// Goes on until everything is where it belongs and the curtain is gone.
    fn play(&self, curtain: &mut Curtain, stills: &mut Stills) -> Result<()> {
        let (start, mut ready, mut quiet_since) = (clock(), None, None);
        loop {
            answer_messages();
            self.get_ready(curtain)?;
            let now = clock();
            let places = self.go_on(now, stills);
            quiet_since = (places.is_empty()).then(|| quiet_since.unwrap_or(now));
            if quiet_since.is_some_and(|since| now >= since + FADE) || !curtain.is_open() {
                break;
            }
            curtain.show(&places, quiet_since)?;
            ready = ready.or_else(|| Some(clock()));
            self.make(stills);
            self.ask(curtain.hides());
            if wait_until_seen() {
                curtain.count();
                stills.count();
            }
            // The compositor may take its time, and nobody else is to wait for it.
            let needed = self.lock().stills();
            stills.release(|still| needed.contains(&still));
        }
        curtain.close()?;
        let after = |time: f64| (time - start) * 1000.0;
        debug!(
            "it moved after {:.1} ms, and was over after {:.0} ms",
            after(ready.unwrap_or(start)),
            after(clock())
        );
        Ok(())
    }
}

/// Without one, windows jump.
fn new_curtain() -> Option<Curtain> {
    let curtain = Curtain::new();
    curtain
        .inspect_err(|err| error!("windows jump to their place: {err:#}"))
        .ok()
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
pub fn are_animations_on() -> bool {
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
        let thread = panel::start(
            "glider",
            &[CURTAIN, GROUND, STILL],
            Some(curtain::procedure),
            work,
        )
        .inspect_err(|err| error!("windows jump to their place: {err:#}"))
        .ok();
        Self { shared, thread }
    }

    /// Has all windows that are still on their way be there at once.
    pub fn finish(&self) {
        obey(self.shared.lock().jump());
    }

    /// Has a window glide to a place.
    pub fn send(&self, window: Handle, to: Rect, time: f64) {
        let to = to.round();
        let mut trips = self.shared.lock();
        let now = clock().max(trips.last);
        let from = self.start_of(window);
        if !from.is_some_and(|from| trips.send(window, from, to, now, time)) {
            trips.all.remove(&window);
            place_as_it_is(window.hwnd(), to);
        }
    }

    /// Where a window is, if it can be seen on its way from there.
    fn start_of(&self, window: Handle) -> Option<Rect> {
        let from = outer_of(window.hwnd()).filter(|_| are_animations_on());
        from.filter(|_| self.post(GO))
    }

    /// Somebody carries this window, so one sees the window itself.
    pub fn hold(&self, window: Option<Handle>) {
        self.shared.lock().held = window;
    }

    /// Has a window come along with a view.
    pub fn slide(&self, window: Handle, way: Way, slide: &Slide) {
        let to = way.to.round();
        // First of all, because the thread looks for it as soon as it has heard of it.
        let mut trips = self.shared.lock();
        let Some(from) = self.start_of(window) else {
            drop(trips);
            return self.instead(window, || place_as_it_is(window.hwnd(), to));
        };
        let now = clock().max(trips.last);
        trips.slide(window, from, Way { to, ..way }, slide, now);
        if let Some((bar, at)) = tabs_of(window).filter(|_| trips.is_without_bar(window)) {
            let place = at.translated(to.min() - from.min());
            trips.attach(bar, window, place);
        }
    }

    /// Whether the view of a screen is still on its way.
    pub fn is_sliding(&self, screen: Rect) -> bool {
        self.shared.lock().is_sliding(screen, clock())
    }

    /// Has everything that slides on a screen be there at once.
    pub fn end_slide(&self, screen: Rect) {
        obey(self.shared.lock().end_slide(screen));
    }

    /// Whether one sees the picture of a window on its way.
    pub fn is_on_its_way(&self, window: Handle) -> bool {
        self.shared.lock().all.contains_key(&window)
    }

    /// Whether a window has been asked to go where it belongs. That takes until nobody sees it, but
    /// not for too long: the thread may have to wait for the compositor, so this does not rely on it.
    pub fn has_asked(&self, window: Handle) -> bool {
        let mut trips = self.shared.lock();
        obey(trips.ask_overdue(clock(), real_place_of));
        let trip = trips.all.get(&window);
        trip.is_none_or(Trip::has_been_asked)
    }

    /// Has a window be somewhere at once, as `act` does that. If its picture is on its way there,
    /// it goes on.
    pub fn place(&self, window: Handle, to: Rect, act: fn(HWND, Rect)) {
        let trips = self.shared.lock();
        let is_on_its_way = |trip: &Trip| trip.goal() == to.round();
        match trips.all.get(&window).filter(|trip| is_on_its_way(trip)) {
            Some(trip) if !trip.has_been_asked() => {}
            Some(_) => act(window.hwnd(), to),
            None => {
                drop(trips);
                self.instead(window, || act(window.hwnd(), to));
            }
        }
    }

    /// Has a window be somewhere at once, as large as it is.
    pub fn move_to(&self, window: Handle, corner: Vec2) {
        let trips = self.shared.lock();
        let is_on_its_way = |trip: &&Trip| trip.goal().min() == corner.round();
        match trips.all.get(&window).filter(is_on_its_way) {
            Some(trip) if !trip.has_been_asked() => {}
            Some(_) => move_to(window.hwnd(), corner),
            None => {
                drop(trips);
                self.instead(window, || move_to(window.hwnd(), corner));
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
