//! What one sees behind all windows while Explorer does not run.
//!
//! Usually Explorer has a window there, with the wallpaper and the icons. Without it the screen has
//! one plain colour, and there is nothing that could have the focus on an empty workspace. So
//! aura-win has a window there itself, for as long as there is no other one. Windows knows nothing
//! of what it is for: if it was the shell, Explorer would not take its place again when somebody
//! starts it. So Windows does not keep it behind all others either, and that is up to aura-win.

use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Instant;

use tracing::{debug, error, info, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::Graphics::Gdi::{BitBlt, InvalidateRect, SRCCOPY, ValidateRect};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, FindWindowW, GW_HWNDNEXT, GWL_EXSTYLE, GetForegroundWindow,
    GetMessageW, GetShellWindow, GetWindow, HWND_BOTTOM, IsWindowVisible, MSG, PostThreadMessageW,
    SC_CLOSE, SPI_SETDESKWALLPAPER, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetForegroundWindow, SetWindowLongW, SetWindowPos, WINDOWPOS, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_PAINT, WM_QUIT, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_SYSCOMMAND,
    WM_WINDOWPOSCHANGING, WS_EX_TOOLWINDOW,
};

use super::curtain::{all_screens, outer_of};
use super::desktop::attribute;
use super::wallpaper::Wallpaper;
use super::{monitors, panel, to_pixels, wide};
use crate::geom::{Rect, Vec2};
use crate::manager::Handle;

/// What Windows calls this kind of window.
pub const BACKGROUND: &str = "aura-win background";
/// How many windows to go through at most. Their order may change meanwhile.
const MOST_WINDOWS: usize = 5000;
/// What a window is asked to do. Windows uses the last four bits itself.
const COMMAND: WPARAM = 0xFFF0;

/// Sees to it that there is something behind all windows.
#[derive(Default)]
pub struct Background {
    is_needed: bool,
    /// Has the window, if there is one.
    thread: Option<u32>,
}

impl Background {
    /// Goes by what there is now, so somebody has to call this again and again.
    pub fn see_to(&mut self, is_wanted: bool) {
        // SAFETY: this only asks for a handle.
        let is_needed = is_wanted && unsafe { GetShellWindow() }.is_null();
        if self.is_needed == is_needed {
            if is_needed {
                keep_in_place();
            }
            return;
        }
        // If it does not work, it will not do so a moment later either.
        self.is_needed = is_needed;
        match is_needed {
            true => self.open(),
            false => self.close(),
        }
    }

    fn open(&mut self) {
        info!("Explorer does not run, so aura-win shows the wallpaper");
        self.thread = panel::start("background", &[BACKGROUND], Some(procedure), work)
            .inspect_err(|err| error!("there is no background: {err:#}"))
            .ok();
    }

    fn close(&mut self) {
        if let Some(thread) = self.thread.take() {
            // SAFETY: this only takes numbers. The thread has a queue since it is ready.
            unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
        }
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.close();
    }
}

/// Null if there is none.
pub fn window() -> HWND {
    let class = wide(BACKGROUND);
    // SAFETY: the text ends with a zero.
    unsafe { FindWindowW(class.as_ptr(), null()) }
}

/// For whoever has put something behind all windows. That belongs in front of this.
pub fn keep_in_place() {
    let window = window();
    if !window.is_null() && !is_in_place(window) {
        put(window);
    }
}

/// Whether it is as large as all screens, and nothing that one could see is behind it.
fn is_in_place(window: HWND) -> bool {
    // SAFETY: Windows checks the handle, and does not ask the programs.
    let next = |window: &HWND| unsafe { GetWindow(*window, GW_HWNDNEXT) };
    let mut behind = std::iter::successors(Some(next(&window)), |window| Some(next(window)))
        .take(MOST_WINDOWS)
        .take_while(|window| !window.is_null());
    // SAFETY: as above.
    let is_shown = |window: HWND| unsafe { IsWindowVisible(window) != 0 };
    let is_seen = |window: HWND| is_shown(window) && attribute(window, DWMWA_CLOAKED, 0_u32) == 0;
    outer_of(window) == Some(all_screens()) && !behind.any(is_seen)
}

/// Does not wait for its thread.
fn put(window: HWND) {
    let [x, y, w, h] = to_pixels(all_screens());
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: Windows checks the handle.
    unsafe { SetWindowPos(window, HWND_BOTTOM, x, y, w, h, flags) };
}

fn work() {
    let window = panel::new_window(BACKGROUND, 0, Vec2::ZERO);
    if window.is_null() {
        // It goes on all the same: if this thread ended, another program might get its number, and
        // hear from `close`.
        error!("Windows does not open a window for the background");
    }
    let corners = DWMWCP_DONOTROUND as u32;
    panel::set(window, DWMWA_WINDOW_CORNER_PREFERENCE, corners);
    // SAFETY: the window belongs to this thread, and Windows checks whether it is there. The message
    // is ours, and Windows fills it in before anybody uses it.
    unsafe {
        // Unlike the others it can have the focus, as that of Explorer can.
        SetWindowLongW(window, GWL_EXSTYLE, WS_EX_TOOLWINDOW as i32);
        PAINTER.set(painter_of(window.into()));
        put(window);
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
        // Otherwise Windows would give it to any window, also to one that is out of sight.
        let shell = GetShellWindow();
        if GetForegroundWindow() == window && !shell.is_null() {
            SetForegroundWindow(shell);
        }
        DestroyWindow(window);
    }
}

thread_local! {
    /// Draws the window of this thread whenever somebody asks for it.
    static PAINTER: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
}

/// It may take long to read a picture, for example from another computer. If the thread with the
/// window did that, the window could neither go behind a new bar nor make way for Explorer
/// meanwhile.
fn painter_of(window: Handle) -> Option<Sender<()>> {
    let (sender, wishes) = channel();
    let work = move || {
        while wishes.recv().is_ok() {
            // One picture will do for all of them.
            wishes.try_iter().for_each(drop);
            paint(window.hwnd());
        }
    };
    let thread = thread::Builder::new().name("painter".into()).spawn(work);
    let thread = thread.inspect_err(|err| error!("nobody draws the background: {err}"));
    thread.ok().map(|_| sender)
}

/// All at once, so that nobody sees it without the picture. This does not happen often, so nobody
/// has to remember what it looks like.
fn paint(window: HWND) {
    let start = Instant::now();
    let place = outer_of(window).unwrap_or_default();
    let on_window = |area: Rect| area.moved_to(area.min() - place.min());
    let screens: Vec<_> = monitors::areas().into_iter().map(on_window).collect();
    let [.., w, h] = to_pixels(place);
    let is_there = panel::with_dc_of(window, |dc| {
        panel::in_memory(dc, place.size(), |memory| {
            Wallpaper::chosen().draw(memory, &screens);
            // SAFETY: both are there unless the window is gone, and Windows checks that.
            unsafe { BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY) != 0 }
        })
    });
    match is_there {
        true => debug!("it took {:?} to draw the background", start.elapsed()),
        false => warn!("Windows does not draw the background"),
    }
}

fn draw_again(window: HWND) {
    // SAFETY: the window belongs to this thread.
    unsafe { InvalidateRect(window, null(), 0) };
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // SAFETY: the window belongs to this thread.
        WM_PAINT => unsafe {
            ValidateRect(window, null());
            PAINTER.with_borrow(|painter| painter.as_ref().map(|painter| painter.send(())));
        },
        // The picture covers all of it.
        WM_ERASEBKGND => return 1,
        // Whoever gets the focus also comes to the front, and this one must not.
        // SAFETY: Windows has made this structure for the message, and reads it afterwards.
        WM_WINDOWPOSCHANGING => unsafe {
            (*(lparam as *mut WINDOWPOS)).hwndInsertAfter = HWND_BOTTOM;
        },
        WM_DISPLAYCHANGE => {
            put(window);
            // The screens may have changed places.
            draw_again(window);
        }
        WM_SIZE | WM_SYSCOLORCHANGE => draw_again(window),
        WM_SETTINGCHANGE if wparam == SPI_SETDESKWALLPAPER as WPARAM => draw_again(window),
        // Its size is that of the screens, whatever their scale is.
        WM_DPICHANGED => {}
        // That is alt+f4 on an empty workspace, and not a wish to end aura-win.
        WM_SYSCOMMAND if wparam & COMMAND == SC_CLOSE as WPARAM => {}
        _ => return panel::answer(window, message, wparam, lparam),
    }
    0
}
