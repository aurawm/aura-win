//! The windows of all bars, on a thread of their own, and the clicks on them.
//!
//! A bar above windows that share a slot comes right behind the one that it belongs to, so
//! whatever covers that covers the bar as well. The one of a screen comes behind all windows. All of
//! them go away together with aura-win, even if that crashes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUNDSMALL,
    DwmEnableBlurBehindWindow,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateRectRgn, DeleteObject, EndPaint, HDC, InvalidateRect, SRCCOPY,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GW_HWNDNEXT, GWLP_USERDATA, GetMessageW, GetWindow,
    GetWindowLongPtrW, GetWindowRect, HWND_BOTTOM, IsWindowVisible, KillTimer, MA_NOACTIVATE, MSG,
    PostThreadMessageW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowLongPtrW, SetWindowPos,
    WHEEL_DELTA, WM_APP, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_MOUSEWHEEL, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_SIZE, WM_TIMER,
};

use super::background;
use super::desktop::{class_of, shown_windows};
use super::feed::Click;
use super::glider::Escort;
use super::icons::{Icons, Wanted};
use super::lettering::size_of_icons;
use super::run::Message;
use super::sheet::paint_glass;
use super::status::{self, Drawing, Thing};
use super::{panel, tabs, to_pixels, to_rect};
use crate::config::{Bar, Color, Item};
use crate::geom::{Rect, Vec2};
use crate::manager::{Bars, Handle, ScreenBar, TabBar};

/// What Windows calls these kinds of windows.
pub const TABS: &str = "aura-win tabs";
const STATUS: &str = "aura-win bar";
/// There are new bars to show.
const SHOW: u32 = WM_APP + 1;
/// There are new icons.
const ICONS: u32 = WM_APP + 2;
/// How many windows to go through at most. Their order may change meanwhile.
const MOST_WINDOWS: usize = 5000;

/// Tells the thread with the bars which ones there are to be.
pub struct BarWindows {
    thread: u32,
    bars: Sender<Bars>,
    are_any: bool,
}

impl BarWindows {
    pub fn new(clicks: Sender<Message>, escort: Escort) -> Result<Self> {
        let (bars, new_bars) = channel();
        let work = move || work(&new_bars, clicks, &escort);
        let thread = panel::start("bars", &[TABS, STATUS], Some(procedure), work)?;
        Ok(Self {
            thread,
            bars,
            are_any: false,
        })
    }

    /// It also has to hear what it knows already, because the order of the windows and the time
    /// may be others by now.
    pub fn show(&mut self, bars: Bars) {
        let are_any = !bars.of_screens.is_empty() || !bars.of_windows.is_empty();
        let were_any = std::mem::replace(&mut self.are_any, are_any);
        if !were_any && !are_any {
            return;
        }
        let is_there = self.bars.send(bars).is_ok();
        if !is_there || !self.post(SHOW) {
            error!("nobody shows the bars any more");
        }
    }

    fn post(&self, message: u32) -> bool {
        post(self.thread, message)
    }
}

/// Says whether it will get there. The thread has a queue since it is ready.
fn post(thread: u32, message: u32) -> bool {
    // SAFETY: this only takes numbers.
    unsafe { PostThreadMessageW(thread, message, 0, 0) != 0 }
}

impl Drop for BarWindows {
    fn drop(&mut self) {
        self.post(WM_QUIT);
    }
}

/// The window that a bar with tabs belongs to.
pub fn window_below(bar: HWND) -> Option<Handle> {
    // SAFETY: Windows checks the handle, and this is only a number.
    let window = unsafe { GetWindowLongPtrW(bar, GWLP_USERDATA) };
    (window != 0).then_some(Handle(window))
}

/// The bar with the tabs of a window, and where it is.
pub fn tabs_of(window: Handle) -> Option<(Handle, Rect)> {
    let is_it = |bar: &HWND| class_of(*bar) == TABS && window_below(*bar) == Some(window);
    let bar = shown_windows().into_iter().find(is_it)?;
    Some((bar.into(), place_of(bar)))
}

/// The bar of a screen that is at `point`, and where it is.
pub fn status_at(point: Vec2) -> Option<(HWND, Rect)> {
    let all = status_bars().into_iter().map(|bar| (bar, place_of(bar)));
    { all }.find(|(_, place)| place.contains(point))
}

/// The bars of all screens.
pub fn status_bars() -> Vec<HWND> {
    let all = shown_windows().into_iter();
    all.filter(|window| class_of(*window) == STATUS).collect()
}

/// What one of the windows shows, and what it looks like.
#[derive(Clone, PartialEq)]
enum Picture {
    Tabs(TabBar, Rc<Bar>),
    /// With the time.
    Status(ScreenBar, Rc<Bar>, String),
}

impl Picture {
    fn all(bars: Bars) -> impl Iterator<Item = Self> {
        let clock = status::clock(&bars.look.clock);
        let look = Rc::new(bars.look);
        let same = Rc::clone(&look);
        let of_screens = bars.of_screens.into_iter();
        let of_screens =
            of_screens.map(move |bar| Self::Status(bar, Rc::clone(&same), clock.clone()));
        let of_windows = bars.of_windows.into_iter();
        of_screens.chain(of_windows.map(move |bar| Self::Tabs(bar, Rc::clone(&look))))
    }

    /// Whether one can see what is behind it.
    fn is_glass(&self) -> bool {
        matches!(self, Self::Status(_, look, _) if look.opacity < 1.0)
    }

    fn class(&self) -> &'static str {
        match self {
            Self::Tabs(..) => TABS,
            Self::Status(..) => STATUS,
        }
    }

    fn place(&self) -> Rect {
        match self {
            Self::Tabs(bar, _) => bar.place,
            Self::Status(bar, ..) => bar.place,
        }
    }

    /// The same for a window of this size. One that glides is not yet as large as it will be.
    fn as_large_as(&self, size: Vec2) -> Self {
        match self {
            Self::Tabs(bar, look) => {
                let place = Rect::from_min_size(bar.place.min(), size);
                let bar = bar.clone();
                Self::Tabs(TabBar { place, ..bar }, Rc::clone(look))
            }
            Self::Status(..) => self.clone(),
        }
    }

    /// The window that this comes right behind, if it is not behind all of them.
    fn front(&self) -> Option<Handle> {
        match self {
            Self::Tabs(bar, _) => Some(bar.window),
            Self::Status(..) => None,
        }
    }

    /// Whether this is what has become of another one. A bar with tabs stays the same one as long
    /// as any of its windows is still there.
    fn continues(&self, before: &Self) -> bool {
        match (self, before) {
            (Self::Tabs(now, _), Self::Tabs(before, _)) => {
                let is_in = |bar: &TabBar, window| bar.tabs.iter().any(|tab| tab.window == window);
                now.tabs.iter().any(|tab| is_in(before, tab.window))
            }
            (Self::Status(now, ..), Self::Status(before, ..)) => now.place == before.place,
            _ => false,
        }
    }

    fn draw(&self, dc: HDC, behind: Color) {
        match self {
            Self::Tabs(bar, look) => tabs::draw(dc, bar, look),
            Self::Status(bar, look, clock) => Drawing::new(bar, look, clock).draw(dc, behind),
        }
    }

    /// What it is for if somebody does this at `x`, from the left edge.
    fn click(&self, window: HWND, x: f64, click: Click) -> Option<Message> {
        let is_left = click == Click::Left;
        match self {
            Self::Tabs(bar, _) => tabs::tab_under(bar, x)
                .filter(|_| is_left)
                .map(Message::Tab),
            Self::Status(bar, look, clock) => {
                let drawing = Drawing::new(bar, look, clock);
                match panel::with_dc_of(window, |dc| drawing.thing_at(dc, x))? {
                    Thing::Workspace(mark) => is_left.then_some(Message::Workspace(mark.number)),
                    Thing::Window(window) => is_left.then_some(Message::Icon(window)),
                    Thing::Status(part, _) => Some(Message::Status(part, click)),
                    Thing::Icon(_) | Thing::Title(_) | Thing::Clock(_) => None,
                }
            }
        }
    }
}

thread_local! {
    /// What the windows of this thread show.
    static SHOWN: RefCell<HashMap<HWND, Picture>> = RefCell::new(HashMap::new());
    /// How far the wheel has turned since the last whole notch.
    static TURNED: Cell<i32> = const { Cell::new(0) };
    static CLICKS: RefCell<Option<Sender<Message>>> = const { RefCell::new(None) };
}

fn work(new_bars: &Receiver<Bars>, clicks: Sender<Message>, escort: &Escort) {
    CLICKS.set(Some(clicks));
    let mut show = Show::default();
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            match message.message {
                SHOW => {
                    // Only the last ones still matter.
                    if let Some(bars) = new_bars.try_iter().last() {
                        show.begin(bars, escort);
                    }
                }
                ICONS => show.take_icons(),
                // Those of windows come with one.
                WM_TIMER if message.hwnd.is_null() => show.tick(escort),
                _ => {
                    DispatchMessageW(&raw const message);
                }
            }
        }
    }
}

/// All that is there, and what it takes to keep it as it should be.
#[derive(Default)]
struct Show {
    bars: Bars,
    strips: Vec<Strip>,
    /// Only there once somebody has wanted icons.
    icons: Option<Icons>,
    /// Goes off as soon as the clock is to say something else. 0 if there is none.
    timer: usize,
}

impl Show {
    fn begin(&mut self, bars: Bars, escort: &Escort) {
        self.want_icons(&bars);
        self.bars = bars;
        self.strips = show_all(std::mem::take(&mut self.strips), self.bars.clone(), escort);
        self.wait_for_clock();
    }

    fn tick(&mut self, escort: &Escort) {
        // SAFETY: the timer belongs to this thread, and Windows checks its number.
        unsafe { KillTimer(null_mut(), self.timer) };
        self.timer = 0;
        self.strips = show_all(std::mem::take(&mut self.strips), self.bars.clone(), escort);
        self.wait_for_clock();
    }

    /// Whoever does not want to see seconds hears of new bars often enough.
    fn wait_for_clock(&mut self) {
        let is_wanted = self.bars.look.clock.has_seconds() && !self.bars.of_screens.is_empty();
        if is_wanted && self.timer == 0 {
            // SAFETY: this only takes numbers, and there is nothing to call.
            self.timer = unsafe { SetTimer(null_mut(), 0, status::until_next_second(), None) };
        }
    }

    fn want_icons(&mut self, bars: &Bars) {
        let has = |item: Item| bars.look.items().any(|other| other == item);
        let (all, focused) = (has(Item::Windows), has(Item::Icon));
        let Some(first) = bars.of_screens.first().filter(|_| all || focused) else {
            return;
        };
        let windows = bars.of_screens.iter().flat_map(|bar| {
            let windows = bar.windows.iter().filter(|_| all);
            windows
                .chain(bar.window.iter().filter(|_| focused))
                .copied()
        });
        let wanted = Wanted {
            windows: windows.collect(),
            size: size_of_icons(&bars.look, first.place.h) as usize,
        };
        // SAFETY: this only gives a number.
        let thread = unsafe { GetCurrentThreadId() };
        let ring = move || {
            post(thread, ICONS);
        };
        if self.icons.is_none() {
            self.icons = Icons::new(ring);
        }
        self.icons
            .iter()
            .for_each(|icons| icons.want(wanted.clone()));
    }

    fn take_icons(&self) {
        if self.icons.as_ref().is_some_and(Icons::take) {
            self.strips.iter().for_each(Strip::redraw);
        }
    }
}

fn show_all(mut before: Vec<Strip>, bars: Bars, escort: &Escort) -> Vec<Strip> {
    let mut strips = Vec::new();
    for picture in Picture::all(bars) {
        let is_same = |strip: &Strip| (strip.picture.iter()).any(|old| picture.continues(old));
        let same = before.iter().position(is_same);
        let strip = same.map(|index| before.swap_remove(index));
        let Some(mut strip) = strip.or_else(|| Strip::new(&picture)) else {
            error!("Windows does not open a window for a bar");
            continue;
        };
        strip.show(picture, escort);
        strips.push(strip);
    }
    strips
}

/// The window of a bar, which goes away with this.
struct Strip {
    window: HWND,
    /// Nothing as long as nobody can see it.
    picture: Option<Picture>,
    is_glass: bool,
}

impl Strip {
    fn new(picture: &Picture) -> Option<Self> {
        let window = panel::new_window(picture.class(), 0, picture.place().min());
        if window.is_null() {
            return None;
        }
        // That of a screen goes from edge to edge.
        let corners = match picture {
            Picture::Tabs(..) => DWMWCP_ROUNDSMALL,
            Picture::Status(..) => DWMWCP_DONOTROUND,
        };
        panel::set(window, DWMWA_WINDOW_CORNER_PREFERENCE, corners as u32);
        panel::set(window, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        Some(Self {
            window,
            picture: None,
            is_glass: false,
        })
    }

    fn redraw(&self) {
        // SAFETY: the window belongs to this thread.
        unsafe { InvalidateRect(self.window, null(), 0) };
    }

    fn show(&mut self, picture: Picture, escort: &Escort) {
        let is_same = self.picture.as_ref() == Some(&picture);
        if !self.is_there(&picture) && !self.put(&picture, escort) {
            // Its window has just closed, and somebody will notice soon.
            return;
        }
        if is_same {
            return;
        }
        SHOWN.with_borrow_mut(|shown| shown.insert(self.window, picture.clone()));
        if self.is_glass != picture.is_glass() {
            self.is_glass = picture.is_glass();
            shine_through(self.window, self.is_glass);
        }
        let front = picture.front().map_or(0, |window| window.0);
        // SAFETY: the bar belongs to this thread, and the number is ours.
        unsafe { SetWindowLongPtrW(self.window, GWLP_USERDATA, front) };
        self.redraw();
        self.picture = Some(picture);
    }

    fn is_there(&self, picture: &Picture) -> bool {
        let was_put_there = self.picture.as_ref().map(Picture::place) == Some(picture.place());
        was_put_there
            && match picture.front() {
                // It goes along with its window, which may still be on its way.
                Some(front) => is_right_behind(self.window, front.hwnd()),
                // Windows moves it when a monitor changes.
                None => place_of(self.window) == picture.place(),
            }
    }

    /// Says whether that has worked.
    fn put(&self, picture: &Picture, escort: &Escort) -> bool {
        let place = picture.place();
        let place = picture.front().map_or(place, |front| {
            escort.attach(self.window.into(), front, place)
        });
        let [x, y, w, h] = to_pixels(place);
        let after = picture.front().map_or(HWND_BOTTOM, Handle::hwnd);
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: the bar belongs to this thread, and Windows checks the other handle.
        let is_there = unsafe { SetWindowPos(self.window, after, x, y, w, h, flags) != 0 };
        if after == HWND_BOTTOM {
            background::keep_in_place();
        }
        is_there
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        SHOWN.with_borrow_mut(|shown| shown.remove(&self.window));
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
    }
}

/// Has the compositor go by how opaque each pixel of a window is, or not. This also blurs what is
/// behind a part of it, so that part is empty.
fn shine_through(window: HWND, is_wanted: bool) {
    // SAFETY: the window belongs to this thread. Windows only reads the structure, and the region
    // goes away after that.
    unsafe {
        let nothing = CreateRectRgn(0, 0, -1, -1);
        let how = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: is_wanted.into(),
            hRgnBlur: nothing,
            fTransitionOnMaximized: 0,
        };
        DwmEnableBlurBehindWindow(window, &raw const how);
        DeleteObject(nothing);
    }
}

fn place_of(window: HWND) -> Rect {
    // SAFETY: Windows checks the handle, and writes to a rectangle that is ours.
    unsafe {
        let mut place: RECT = zeroed();
        GetWindowRect(window, &raw mut place);
        to_rect(place)
    }
}

/// Whether a bar comes after its window, and nothing in between covers it.
fn is_right_behind(bar: HWND, window: HWND) -> bool {
    let place = place_of(bar);
    // SAFETY: Windows checks the handles, and does not ask the programs.
    let next = |window: &HWND| unsafe { GetWindow(*window, GW_HWNDNEXT) };
    let mut behind = std::iter::successors(Some(next(&window)), |window| Some(next(window)))
        .take(MOST_WINDOWS)
        .take_while(|window| !window.is_null());
    // SAFETY: as above.
    let covers =
        |window: HWND| unsafe { IsWindowVisible(window) != 0 && place_of(window).overlaps(place) };
    behind.find(|other| *other == bar || covers(*other)) == Some(bar)
}

/// How many whole notches the wheel has turned by now, and what is left of the next one. Some
/// wheels and all touchpads send less than one at a time.
fn notches(before: i32, turned: i32) -> (i32, i32) {
    let has_turned_back = before.signum() * turned.signum() < 0;
    let turned = if has_turned_back { 0 } else { before } + turned;
    let notch = WHEEL_DELTA as i32;
    (turned / notch, turned % notch)
}

fn turn_wheel(window: HWND, turned: i32, x: f64) {
    let (count, rest) = notches(TURNED.get(), turned);
    TURNED.set(rest);
    let way = if count > 0 { Click::Up } else { Click::Down };
    for _ in 0..count.abs() {
        click(window, x, way);
    }
}

fn click(window: HWND, x: f64, click: Click) {
    let message = SHOWN.with_borrow(|shown| shown.get(&window)?.click(window, x, click));
    let Some(message) = message else { return };
    // If nobody listens any more, aura-win is about to end.
    CLICKS.with_borrow(|clicks| {
        let _ = clicks.as_ref().map(|clicks| clicks.send(message));
    });
}

/// All at once, so that nobody sees it without its texts.
fn paint(dc: HDC, picture: &Picture) {
    let size = picture.place().size();
    if picture.is_glass() {
        return paint_glass(dc, size, |dc, behind| picture.draw(dc, behind));
    }
    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    panel::in_memory(dc, size, |memory| {
        picture.draw(memory, Color::default());
        // SAFETY: both are there, and Windows checks the numbers.
        unsafe { BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY) };
    });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // SAFETY: Windows fills in the structure, and hears when this is done.
        WM_PAINT => unsafe {
            let mut change = zeroed();
            let dc = BeginPaint(window, &raw mut change);
            let size = place_of(window).size();
            SHOWN.with_borrow(|shown| {
                let picture = shown.get(&window).map(|picture| picture.as_large_as(size));
                picture.iter().for_each(|picture| paint(dc, picture));
            });
            EndPaint(window, &raw const change);
            0
        },
        // The picture covers all of it, and is another one at another size.
        WM_ERASEBKGND => 1,
        // SAFETY: this only takes the window.
        WM_SIZE => unsafe {
            InvalidateRect(window, null(), 0);
            0
        },
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let is_left = message == WM_LBUTTONDOWN;
            let which = if is_left { Click::Left } else { Click::Right };
            click(window, f64::from(lparam as i16), which);
            0
        }
        // This one says where it is on the screen, and not in the window.
        WM_MOUSEWHEEL => {
            let x = f64::from(lparam as i16) - place_of(window).x;
            turn_wheel(window, i32::from((wparam >> 16) as i16), x);
            0
        }
        // Its size is right already.
        WM_DPICHANGED => 0,
        _ => panel::answer(window, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wheel_counts_in_whole_notches() {
        assert_eq!(notches(0, 120), (1, 0));
        assert_eq!(notches(0, -360), (-3, 0));
        assert_eq!(notches(0, 50), (0, 50));
        assert_eq!(notches(50, 80), (1, 10));
        assert_eq!(notches(-100, -30), (-1, -10));
        // Whoever turns it back does not have to make up for what was there before.
        assert_eq!(notches(110, -120), (-1, 0));
    }
}
