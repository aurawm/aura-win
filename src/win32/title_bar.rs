//! Takes off the title bars that Windows draws, and puts them back.
//!
//! Windows asks a program before it changes the style of its window, and waits for the answer. So
//! every change has a thread of its own that nobody waits for, and a program that hangs only holds
//! up the one that is about its own window.
//!
//! As with where a window was, the window itself carries a note about what was taken off. So it
//! gets that back whatever happens to aura-win.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use tracing::error;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMNCRP_ENABLED, DWMNCRP_USEWINDOWSTYLE, DWMWA_NCRENDERING_POLICY,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea,
};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetPropW, GetWindowLongPtrW, RemovePropW, SM_CYCAPTION, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SendMessageW,
    SetPropW, SetWindowLongPtrW, SetWindowPos, WM_NULL, WS_CAPTION, WS_POPUP, WS_THICKFRAME,
};
use windows_sys::core::{PCWSTR, w};

use super::desktop::attribute;
use super::panel;
use crate::manager::Handle;

const NOTE: PCWSTR = w!("aura-win.title-bar");
/// What there is to take off: with the edges alone, Windows would leave a strip of them at the top.
const PARTS: u32 = WS_CAPTION | WS_THICKFRAME;
/// The compositor only draws the border of a window if the frame reaches at least this far into it,
/// in px. That is as wide as the border, so one sees nothing else of it.
const BORDER: i32 = 1;

/// The windows that somebody is busy with.
static BUSY: Mutex<BTreeSet<Handle>> = Mutex::new(BTreeSet::new());
/// Whether windows are to go back to how they were. Nobody takes anything off any more then.
static IS_OVER: AtomicBool = AtomicBool::new(false);

/// What a window was like before.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Note {
    style: u32,
    /// Whether it was up to Windows how round its corners are. Without a frame they would not be.
    is_rounded: bool,
}

/// A note is a number of 64 bits. This one says that there is a note at all.
const IS_NOTE: u64 = 1 << 63;
const IS_ROUNDED: u64 = 1 << 32;

impl Note {
    fn to_number(self) -> u64 {
        let rounded = if self.is_rounded { IS_ROUNDED } else { 0 };
        IS_NOTE | rounded | u64::from(self.style)
    }

    fn from_number(number: u64) -> Option<Self> {
        (number & IS_NOTE != 0).then_some(Self {
            style: number as u32,
            is_rounded: number & IS_ROUNDED != 0,
        })
    }

    /// What there is to put back for a window that has this style now. Nothing if its program has
    /// made another kind of window of it since, as many do to fill the screen, or has given it a
    /// title bar itself. That it has other buttons means neither.
    fn missing(self, style: u32) -> Option<u32> {
        let is_same_kind = (self.style ^ style) & WS_POPUP == 0;
        let has_title_bar = style & WS_CAPTION == WS_CAPTION;
        (is_same_kind && !has_title_bar).then_some(self.style & PARTS)
    }

    fn of(hwnd: HWND) -> Option<Self> {
        // SAFETY: Windows checks the handle, and the property is only a number.
        Self::from_number(unsafe { GetPropW(hwnd, NOTE) } as usize as u64)
    }

    /// Says whether that has worked.
    fn attach(self, hwnd: HWND) -> bool {
        // SAFETY: Windows checks the handle, and the property is only a number to it.
        unsafe { SetPropW(hwnd, NOTE, self.to_number() as usize as _) != 0 }
    }
}

/// What a window with this style would have if aura-win had not taken it off. Nothing if it has
/// not.
pub fn taken_off(hwnd: HWND, style: u32) -> Option<u32> {
    // With a part of its frame, it is not as aura-win has left it.
    let note = (style & PARTS == 0).then(|| Note::of(hwnd)).flatten();
    note.and_then(|note| note.missing(style))
}

/// Whether Windows draws a title bar for a window with this style that begins at `top`. Programs
/// that draw their own also say that they have one, but what is in their window begins further up.
pub fn is_drawn(hwnd: HWND, style: u32, top: f64) -> bool {
    if style & WS_CAPTION != WS_CAPTION {
        return false;
    }
    let mut inside = POINT { x: 0, y: 0 };
    // SAFETY: Windows checks the handle and only writes to a point that is ours. It does not ask
    // the program for any of this.
    let height = unsafe {
        ClientToScreen(hwnd, &raw mut inside);
        GetSystemMetricsForDpi(SM_CYCAPTION, GetDpiForWindow(hwnd))
    };
    f64::from(inside.y) - top >= f64::from(height)
}

/// Whether a window has nothing to get back, and nobody is about to change that.
pub fn is_as_before(hwnd: HWND) -> bool {
    !busy().contains(&hwnd.into()) && Note::of(hwnd).is_none()
}

fn busy() -> MutexGuard<'static, BTreeSet<Handle>> {
    BUSY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does something with a window that has to wait for its program, and something else after that.
/// Neither if somebody is busy with that window already.
fn change(window: Handle, act: fn(HWND), then: impl FnOnce() + Send + 'static) {
    if !busy().insert(window) {
        return;
    }
    let work = move || {
        act(window.hwnd());
        then();
        busy().remove(&window);
    };
    let thread = thread::Builder::new().name("title bar".into());
    if let Err(err) = thread.spawn(work) {
        busy().remove(&window);
        error!("nobody can change the title bar of a window: {err}");
    }
}

/// Takes off the title bar of a window and its edges. Does `then` once that is over.
pub fn take_off(window: Handle, then: impl FnOnce() + Send + 'static) {
    change(window, strip, then);
}

/// Puts back what was taken off, and does `then` after that. If there is nothing to put back, that
/// is now.
pub fn put_back(window: Handle, then: impl FnOnce() + Send + 'static) {
    match is_as_before(window.hwnd()) {
        true => then(),
        false => change(window, restore, then),
    }
}

/// From now on nobody takes anything off. What somebody is about to take off can be put back once
/// they are done.
pub fn stop() {
    IS_OVER.store(true, Ordering::SeqCst);
}

/// The style of a window, once its program listens. What was true before that may not be any more.
fn style_of(hwnd: HWND) -> u32 {
    // SAFETY: Windows checks the handle, and this message means nothing.
    unsafe {
        SendMessageW(hwnd, WM_NULL, 0, 0);
        GetWindowLongPtrW(hwnd, GWL_STYLE) as u32
    }
}

/// Says which style the window has then. Its program may want another one.
fn set_style(hwnd: HWND, style: u32) -> u32 {
    // SAFETY: Windows checks the handle, and a style is only a number.
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
        GetWindowLongPtrW(hwnd, GWL_STYLE) as u32
    }
}

fn strip(hwnd: HWND) {
    let style = style_of(hwnd);
    if IS_OVER.load(Ordering::SeqCst) || style & WS_CAPTION != WS_CAPTION {
        return;
    }
    let corners = DWMWA_WINDOW_CORNER_PREFERENCE;
    let is_usual = attribute(hwnd, corners, DWMWCP_DONOTROUND) == DWMWCP_DEFAULT;
    // If its program has put the title bar back, the corners are still as aura-win wants them.
    let was_usual = Note::of(hwnd).is_some_and(|note| note.is_rounded);
    let is_rounded = is_usual || was_usual;
    // First of all, so that there is no moment at which nobody could undo this.
    if !(Note { style, is_rounded }).attach(hwnd) {
        return;
    }
    if set_style(hwnd, style & !PARTS) & PARTS != 0 {
        return restore(hwnd);
    }
    // Without a frame, a window would have no border, no shadow and no round corners.
    draw_border(hwnd, DWMNCRP_ENABLED, BORDER);
    if is_rounded {
        panel::set(hwnd, corners, DWMWCP_ROUND as u32);
    }
    fit(hwnd);
}

fn restore(hwnd: HWND) {
    let Some(note) = Note::of(hwnd) else {
        return;
    };
    let style = style_of(hwnd);
    if let Some(missing) = note.missing(style) {
        set_style(hwnd, style | missing);
    }
    draw_border(hwnd, DWMNCRP_USEWINDOWSTYLE, 0);
    if note.is_rounded {
        let corners = DWMWA_WINDOW_CORNER_PREFERENCE;
        panel::set(hwnd, corners, DWMWCP_DEFAULT as u32);
    }
    fit(hwnd);
    // Last of all, for the same reason.
    // SAFETY: Windows checks the handle. The property is only a number, so there is nothing to
    // free.
    unsafe { RemovePropW(hwnd, NOTE) };
}

/// Says when the compositor draws a border and a shadow, and how far the frame reaches into the
/// window.
fn draw_border(hwnd: HWND, policy: i32, width: i32) {
    panel::set(hwnd, DWMWA_NCRENDERING_POLICY, policy as u32);
    let margins = MARGINS {
        cxLeftWidth: width,
        cxRightWidth: width,
        cyTopHeight: width,
        cyBottomHeight: width,
    };
    // SAFETY: Windows checks the handle and only reads the margins.
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &raw const margins) };
}

/// Has Windows work out once more how much of a window is its frame.
fn fit(hwnd: HWND) {
    let stays = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    let (nobody, flags) = (std::ptr::null_mut(), SWP_FRAMECHANGED | stays);
    // SAFETY: Windows checks the handle.
    unsafe { SetWindowPos(hwnd, nobody, 0, 0, 0, 0, flags) };
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        WS_DISABLED, WS_MAXIMIZE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    use super::*;

    const USUAL: u32 = WS_OVERLAPPEDWINDOW | WS_VISIBLE;

    #[test]
    fn a_note_says_what_a_window_was_like() {
        for style in [0, USUAL, u32::MAX] {
            for is_rounded in [false, true] {
                let note = Note { style, is_rounded };
                assert_eq!(Note::from_number(note.to_number()), Some(note));
            }
        }
        assert_eq!(Note::from_number(0), None);
    }

    #[test]
    fn a_window_gets_back_what_it_does_not_have_any_more() {
        let note = Note {
            style: USUAL,
            is_rounded: true,
        };
        let left = USUAL & !PARTS;
        let changed = [WS_MAXIMIZE, WS_DISABLED, WS_THICKFRAME].map(|more| left | more);
        // Programs also take buttons away and give them back.
        for style in [left, WS_VISIBLE].into_iter().chain(changed) {
            assert_eq!(note.missing(style), Some(PARTS), "{style:#x}");
        }
        // It fills the screen, or its program has given it a title bar, with or without edges.
        for style in [WS_POPUP | WS_VISIBLE, USUAL, USUAL & !WS_THICKFRAME] {
            assert_eq!(note.missing(style), None, "{style:#x}");
        }
    }
}
