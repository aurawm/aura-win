//! Draws the bars above windows that share a slot, and hears when somebody clicks a tab.
//!
//! Each bar is a window that comes right behind the one that it belongs to, so whatever covers
//! that covers the bar as well. All of them go away together with aura-win, even if that crashes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, DT_CENTER, EndPaint, HDC, InvalidateRect, SRCCOPY, SetPixel,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, GW_HWNDNEXT, GWLP_USERDATA, GetMessageW,
    GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, MA_NOACTIVATE, MSG,
    PostThreadMessageW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, WM_APP,
    WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_PAINT, WM_QUIT,
};

use super::panel::{self, BACKGROUND, Font, TEXT};
use super::run::Message;
use super::{color_ref, to_pixels, to_rect};
use crate::config::{ACCENT, Color};
use crate::geom::{Rect, Vec2, vec2};
use crate::layout::tab_index;
use crate::manager::{Handle, Tab, TabBar, TabLook};

/// What Windows calls this kind of window.
pub const CLASS: &str = "aura-win tabs";
/// There are new bars to show.
const SHOW: u32 = WM_APP + 1;

/// Space around the marked tab and beside the titles, how round the mark is, and how large the
/// letters are, all of that as parts of the height.
const MARGIN: f64 = 0.12;
const PADDING: f64 = 0.4;
const RADIUS: f64 = 0.2;
const LETTERS: f64 = 0.54;
/// Behind the title of the tab that is shown.
const MARK: Color = Color([0x2f, 0x33, 0x48]);
/// How much of their colour titles have that are not shown, and the place where a window would
/// become a tab.
const HIDDEN: f64 = 0.6;
const LANDING: f64 = 0.3;
/// How many windows to go through at most. Their order may change meanwhile.
const MOST_WINDOWS: usize = 5000;

/// Tells the thread with the bars which ones there are to be.
pub struct TabBars {
    thread: u32,
    bars: Sender<Vec<TabBar>>,
    are_any: bool,
}

impl TabBars {
    pub fn new(clicks: Sender<Message>) -> Result<Self> {
        let (bars, new_bars) = channel();
        let work = move || work(&new_bars, clicks);
        let thread = panel::start("tabs", CLASS, Some(procedure), work)?;
        Ok(Self {
            thread,
            bars,
            are_any: false,
        })
    }

    /// It also has to hear what it knows already, because the order of the windows may be
    /// another one by now.
    pub fn show(&mut self, bars: Vec<TabBar>) {
        let were_any = std::mem::replace(&mut self.are_any, !bars.is_empty());
        if !were_any && !self.are_any {
            return;
        }
        let is_there = self.bars.send(bars).is_ok();
        if !is_there || !self.post(SHOW) {
            error!("nobody shows the tabs any more");
        }
    }

    fn post(&self, message: u32) -> bool {
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        unsafe { PostThreadMessageW(self.thread, message, 0, 0) != 0 }
    }
}

impl Drop for TabBars {
    fn drop(&mut self) {
        self.post(WM_QUIT);
    }
}

/// The window that a bar belongs to.
pub fn window_below(bar: HWND) -> Option<Handle> {
    // SAFETY: Windows checks the handle, and this is only a number.
    let window = unsafe { GetWindowLongPtrW(bar, GWLP_USERDATA) };
    (window != 0).then_some(Handle(window))
}

thread_local! {
    /// What the windows of this thread show.
    static SHOWN: RefCell<HashMap<HWND, TabBar>> = RefCell::new(HashMap::new());
    static CLICKS: RefCell<Option<Sender<Message>>> = const { RefCell::new(None) };
}

fn work(new_bars: &Receiver<Vec<TabBar>>, clicks: Sender<Message>) {
    CLICKS.set(Some(clicks));
    let mut strips = Vec::new();
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            if message.message == SHOW {
                // Only the last ones still matter.
                if let Some(bars) = new_bars.try_iter().last() {
                    strips = show_all(strips, bars);
                }
            } else {
                DispatchMessageW(&raw const message);
            }
        }
    }
}

/// A bar stays the same one as long as any of its windows is still there.
fn show_all(mut before: Vec<Strip>, bars: Vec<TabBar>) -> Vec<Strip> {
    let mut strips = Vec::new();
    for bar in bars {
        let same = before.iter().position(|strip| strip.is_for(&bar));
        let strip = same.map(|index| before.swap_remove(index));
        let Some(mut strip) = strip.or_else(|| Strip::new(bar.place.min())) else {
            error!("Windows does not open a window for tabs");
            continue;
        };
        strip.show(bar);
        strips.push(strip);
    }
    strips
}

/// The window of a bar, which goes away with this.
struct Strip {
    window: HWND,
    /// Nothing as long as nobody can see it.
    bar: Option<TabBar>,
}

impl Strip {
    fn new(point: Vec2) -> Option<Self> {
        let window = panel::new_window(CLASS, 0, point);
        if window.is_null() {
            return None;
        }
        panel::set(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUNDSMALL as u32,
        );
        panel::set(window, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        Some(Self { window, bar: None })
    }

    fn is_for(&self, bar: &TabBar) -> bool {
        let own = self.bar.iter().flat_map(|own| &own.tabs);
        own.into_iter()
            .any(|tab| bar.tabs.iter().any(|other| other.window == tab.window))
    }

    fn show(&mut self, bar: TabBar) {
        let before = self.bar.as_ref();
        let is_same_picture =
            before.is_some_and(|old| old.tabs == bar.tabs && old.place.size() == bar.place.size());
        let is_there = before.is_some_and(|old| old.place == bar.place);
        if !is_same_picture {
            SHOWN.with_borrow_mut(|shown| shown.insert(self.window, bar.clone()));
        }
        let below = bar.window.hwnd();
        if !is_there || !is_right_behind(self.window, below) {
            let [x, y, w, h] = to_pixels(bar.place);
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            // SAFETY: the bar belongs to this thread, and Windows checks the other handle.
            let is_done = unsafe { SetWindowPos(self.window, below, x, y, w, h, flags) } != 0;
            if !is_done {
                // That window has just closed, and somebody will notice soon.
                return;
            }
        }
        // SAFETY: the bar belongs to this thread, and the number is ours.
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, bar.window.0);
            if !is_same_picture {
                InvalidateRect(self.window, std::ptr::null(), 0);
            }
        }
        self.bar = Some(bar);
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        SHOWN.with_borrow_mut(|shown| shown.remove(&self.window));
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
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

// --- what a bar looks like -------------------------------------------------

/// So much of one colour on top of another one.
fn blend(on: Color, color: Color, share: f64) -> Color {
    let part = |i: usize| {
        let (on, color) = (f64::from(on.0[i]), f64::from(color.0[i]));
        (on + (color - on) * share.clamp(0.0, 1.0)).round() as u8
    };
    Color([part(0), part(1), part(2)])
}

fn draw(dc: HDC, bar: &TabBar) {
    let size = bar.place.size();
    let font = Font::new(size.y * LETTERS);
    panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), BACKGROUND);
    let share = size.x / bar.tabs.len().max(1) as f64;
    font.using(dc, || {
        for (index, tab) in bar.tabs.iter().enumerate() {
            let left = (share * index as f64).round();
            let right = (share * (index + 1) as f64).round();
            draw_tab(dc, tab, Rect::new(left, 0.0, right - left, size.y));
        }
    });
}

fn draw_tab(dc: HDC, tab: &Tab, place: Rect) {
    let (mark, text) = match tab.look {
        TabLook::Shown => (Some(MARK), TEXT),
        TabLook::Hidden => (None, blend(BACKGROUND, TEXT, HIDDEN)),
        TabLook::Landing => (Some(blend(BACKGROUND, ACCENT, LANDING)), TEXT),
    };
    if let Some(mark) = mark {
        let margin = (place.h * MARGIN).round();
        draw_mark(dc, place.inset(margin), mark, (place.h * RADIUS).round());
    }
    let padding = (place.h * PADDING).round();
    let room = Rect::new(place.x + padding, place.y, place.w - 2.0 * padding, place.h);
    if room.w >= 1.0 {
        // Programs may have anything in there.
        let title = tab.title.replace(char::is_control, " ");
        panel::write(dc, &title, room, text, DT_CENTER);
    }
}

/// Windows would only draw round corners with steps.
fn draw_mark(dc: HDC, place: Rect, color: Color, radius: f64) {
    if place.w < 2.0 * radius || place.h < 2.0 * radius {
        return;
    }
    panel::fill(dc, place, color);
    let steps = radius as i32;
    for (x, y) in (0..steps).flat_map(|y| (0..steps).map(move |x| (x, y))) {
        let at = vec2(f64::from(x) + 0.5, f64::from(y) + 0.5);
        let covered = radius - (vec2(radius, radius) - at).length() + 0.5;
        let color = color_ref(blend(BACKGROUND, color, covered));
        let [left, top] = [place.x as i32 + x, place.y as i32 + y];
        let [right, bottom] = [place.max().x as i32 - 1 - x, place.max().y as i32 - 1 - y];
        for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            // SAFETY: this only takes numbers, and Windows checks them.
            unsafe { SetPixel(dc, x, y, color) };
        }
    }
}

// --- what Windows says -----------------------------------------------------

/// What a click at `x` is for, from the left edge of the bar.
fn tab_under(bar: &TabBar, x: f64) -> Option<Handle> {
    let whole = Rect::from_min_size(Vec2::ZERO, bar.place.size());
    let tab = bar.tabs.get(tab_index(whole, bar.tabs.len(), x))?;
    (tab.look != TabLook::Landing).then_some(tab.window)
}

fn click(window: HWND, x: f64) {
    let tab = SHOWN.with_borrow(|shown| tab_under(shown.get(&window)?, x));
    let Some(tab) = tab else { return };
    // If nobody listens any more, aura-win is about to end.
    CLICKS.with_borrow(|clicks| {
        let _ = clicks.as_ref().map(|clicks| clicks.send(Message::Tab(tab)));
    });
}

/// All at once, so that nobody sees it without its titles.
fn paint(dc: HDC, bar: &TabBar) {
    let size = bar.place.size();
    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    panel::in_memory(dc, size, |picture| {
        draw(picture, bar);
        // SAFETY: both are there, and Windows checks the numbers.
        unsafe { BitBlt(dc, 0, 0, w, h, picture, 0, 0, SRCCOPY) };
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
            SHOWN.with_borrow(|shown| shown.get(&window).iter().for_each(|bar| paint(dc, bar)));
            EndPaint(window, &raw const change);
            0
        },
        // The picture covers all of it.
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            click(window, f64::from(lparam as i16));
            0
        }
        // Its size is right already.
        WM_DPICHANGED => 0,
        // SAFETY: this passes on what Windows has said.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(size: Vec2, looks: &[TabLook]) -> TabBar {
        let tab = |(index, look): (usize, &TabLook)| Tab {
            window: Handle(index as isize + 1),
            title: format!("some\ntitle {index}"),
            look: *look,
        };
        TabBar {
            place: Rect::from_min_size(vec2(300.0, 200.0), size),
            window: Handle(1),
            tabs: looks.iter().enumerate().map(tab).collect(),
        }
    }

    const ALL: [TabLook; 3] = [TabLook::Shown, TabLook::Hidden, TabLook::Landing];

    #[test]
    fn a_click_is_for_the_tab_under_it() {
        let bar = bar(vec2(300.0, 26.0), &ALL);
        assert_eq!(tab_under(&bar, 0.0), Some(Handle(1)));
        assert_eq!(tab_under(&bar, 99.0), Some(Handle(1)));
        assert_eq!(tab_under(&bar, 100.0), Some(Handle(2)));
        // That is still in the hand.
        assert_eq!(tab_under(&bar, 299.0), None);
    }

    #[test]
    fn one_can_tell_the_tabs_apart() {
        let size = vec2(600.0, 26.0);
        let bar = bar(size, &ALL);
        let pixels = panel::picture(size, |dc| draw(dc, &bar));
        let at = |x: usize, y: usize| pixels[y * 600 + x];
        let hidden = color_ref(blend(BACKGROUND, TEXT, HIDDEN));
        let landing = color_ref(blend(BACKGROUND, ACCENT, LANDING));
        let columns = |from: usize| (from..from + 200).flat_map(|x| (0..26).map(move |y| (x, y)));
        let has = |from: usize, color: u32| columns(from).any(|(x, y)| at(x, y) == color);
        assert_eq!([at(0, 0), at(100, 1)], [color_ref(BACKGROUND); 2]);
        assert_eq!(at(10, 5), color_ref(MARK));
        assert_eq!(at(210, 5), color_ref(BACKGROUND));
        assert_eq!(at(410, 5), landing);
        assert!(has(0, color_ref(TEXT)) && has(400, color_ref(TEXT)));
        assert!(has(200, hidden) && !has(200, color_ref(TEXT)));
        // Its corners are round.
        let corner = at(3, 3);
        assert!(corner != color_ref(MARK), "{corner:#x}");
    }

    #[test]
    fn windows_without_a_title_have_a_tab_as_well() {
        let size = vec2(600.0, 26.0);
        let mut bar = bar(size, &ALL);
        for tab in &mut bar.tabs {
            tab.title.clear();
        }
        let pixels = panel::picture(size, |dc| draw(dc, &bar));
        assert_eq!(pixels[5 * 600 + 10], color_ref(MARK));
    }

    #[test]
    fn it_can_draw_bars_that_are_far_too_small() {
        for size in [vec2(1.0, 1.0), vec2(30.0, 26.0), vec2(5.0, 200.0)] {
            let bar = bar(size, &[TabLook::Shown; 9]);
            assert!(!panel::picture(size, |dc| draw(dc, &bar)).is_empty());
        }
    }
}
