//! Plain colours for the compositor. It only shows pictures of windows, so each colour is a window
//! of its own.

use std::mem::zeroed;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CLR_INVALID, EndPaint, GetPixel, UpdateWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWLP_USERDATA, GetDesktopWindow, GetSystemMetrics, GetWindowLongPtrW,
    HWND_BOTTOM, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowLongPtrW,
    SetWindowPos, WindowFromPoint,
};

use super::curtain::outer_of;
use super::{panel, to_pixels};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::manager::Handle;

/// Behind everything, if there is no picture of the desktop.
pub const BACKDROP: Color = Color([0x0b, 0x0c, 0x12]);
/// In front of a colour, so that black is not the same as nothing.
const KNOWN: u8 = 1;
/// How far it is from one place to the next one where there may be no window, in px. No gap that one
/// would notice is narrower.
const STEP: usize = 4;

/// A window with nothing but a colour. Nobody sees it, only pictures of it. Those must not be
/// a lot larger than the window: far from the corner of the overview Windows does not show pictures
/// that it has to enlarge that much, and does not say so either.
pub struct Swatch {
    window: HWND,
    pub size: Vec2,
}

impl Swatch {
    /// It is no larger than the main screen, because Windows only paints what is on a screen. The
    /// procedure of this class has to call [`paint`].
    pub fn new(class: &str, color: Color, size: Vec2) -> Option<Self> {
        let screen = main_screen();
        let size = vec2(size.x.min(screen.x), size.y.min(screen.y)).round();
        let window = panel::new_window(class, 0, Vec2::ZERO);
        if window.is_null() {
            return None;
        }
        // From here on it goes away with this, whatever happens.
        let swatch = Self { window, size };
        panel::set(window, DWMWA_CLOAK, 1);
        panel::set(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND as u32,
        );
        let Color([r, g, b]) = color;
        let color = u32::from_be_bytes([KNOWN, r, g, b]) as isize;
        let [_, _, w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: the window is ours, and the number as well.
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, color);
            SetWindowPos(window, HWND_BOTTOM, 0, 0, w, h, flags);
            UpdateWindow(window);
        }
        Some(swatch)
    }

    pub fn handle(&self) -> Handle {
        self.window.into()
    }
}

impl Drop for Swatch {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
    }
}

pub fn main_screen() -> Vec2 {
    // SAFETY: this only takes a number.
    let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|what| unsafe { GetSystemMetrics(what) });
    vec2(w.into(), h.into())
}

/// The colour of a window of this thread, if it is a [`Swatch`].
pub fn color_of(window: HWND) -> Option<Color> {
    // SAFETY: Windows checks the handle, and this is only a number.
    let number = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as u32;
    let [known, r, g, b] = number.to_be_bytes();
    (known == KNOWN).then_some(Color([r, g, b]))
}

/// Has a window of this thread be nothing but a colour.
pub fn paint(window: HWND, color: Color) {
    let size = outer_of(window).unwrap_or_default().size();
    // SAFETY: Windows fills in the structure, and hears when this is done.
    unsafe {
        let mut paint = zeroed();
        let dc = BeginPaint(window, &raw mut paint);
        panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), color);
        EndPaint(window, &raw const paint);
    }
}

/// The colour of the screen where there is no window, if there is such a place. Windows does not say
/// it anywhere else. This takes as long as one picture of the screen.
pub fn bare_color() -> Option<Color> {
    let at = bare_places(main_screen()).find(|at| is_bare(*at))?;
    let color = panel::with_dc_of(std::ptr::null_mut(), |dc| {
        // SAFETY: Windows checks the device context, and the rest are numbers.
        unsafe { GetPixel(dc, at.x, at.y) }
    });
    let [r, g, b, _] = color.to_le_bytes();
    (color != CLR_INVALID).then_some(Color([r, g, b]))
}

/// Where to look for that: first in the corners, where no shadow of a window is, and then once
/// across the screen and once down.
fn bare_places(screen: Vec2) -> impl Iterator<Item = POINT> {
    let [w, h] = [screen.x as i32, screen.y as i32];
    let corners = [(0, h - 1), (w - 1, h - 1), (0, 0), (w - 1, 0)];
    let across = (0..w).step_by(STEP).map(move |x| (x, h / 2));
    let down = (0..h).step_by(STEP).map(move |y| (w / 2, y));
    let all = corners.into_iter().chain(across).chain(down);
    all.map(|(x, y)| POINT { x, y })
}

/// Windows looks through what clicks go through.
fn is_bare(at: POINT) -> bool {
    // SAFETY: this only takes numbers and asks for handles.
    let (window, desktop) = unsafe { (WindowFromPoint(at), GetDesktopWindow()) };
    window.is_null() || window == desktop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_for_a_bare_place_on_the_screen_only() {
        let places: Vec<_> = bare_places(vec2(1920.0, 1080.0)).collect();
        let is_on_screen = |at: &POINT| (0..1920).contains(&at.x) && (0..1080).contains(&at.y);
        assert!(places.iter().all(is_on_screen));
        // A gap of 8 px between two windows, wherever it is.
        let is_in_gap = |x: i32| places.iter().any(|at| (x..x + 8).contains(&at.x));
        assert!((0..1912).all(is_in_gap));
    }
}
