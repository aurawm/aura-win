//! Windows itself: the only place with system calls.
//!
//! None of what the manager calls may wait for another program, because that may hang. So
//! windows are only moved with calls that put a request into the queue of their program,
//! and whatever cannot be done that way happens on a thread of its own.

mod arrows;
mod autostart;
mod away;
mod background;
mod bars;
mod buttons;
mod canvas;
mod clock;
mod compositor;
mod crash;
mod curtain;
mod desktop;
mod dissolve;
mod emblem;
mod fade;
mod feed;
mod glider;
mod guide;
mod hands;
mod home;
mod hook;
mod icons;
mod image;
mod keyboard;
mod leftover;
mod lettering;
mod listener;
mod monitors;
mod mouse;
mod opacity;
mod overview;
mod panel;
mod pipe;
mod process;
mod queue;
mod raw;
mod registry;
mod run;
mod scenery;
mod screens;
mod sheet;
mod status;
mod still;
mod stubs;
mod swatch;
mod tabs;
mod tint;
mod title_bar;
mod tray;
mod trips;
mod views;
mod wallpaper;
mod wheel;

pub use autostart::{Autostart, Status, command as autostart_command};
pub use crash::watch_over;
pub use desktop::Win32;
pub use pipe::{ask, is_running};
pub use process::start;
pub use run::{Options, run};
pub use screens::{are_dark as are_screens_dark, watch as watch_screens};

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
};

use crate::config::Color;
use crate::geom::Rect;
use crate::manager::Handle;

/// Has Windows speak in real pixels. Without this, coordinates on monitors with different
/// scales would not fit together.
pub fn use_real_pixels() {
    // SAFETY: this only changes a setting of our own process.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Text as Windows wants it.
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Text from a buffer that Windows has written to, up to the end or the first zero.
fn narrow(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&buffer[..end.unwrap_or(buffer.len())])
}

impl Handle {
    fn hwnd(self) -> HWND {
        self.0 as HWND
    }
}

impl From<HWND> for Handle {
    fn from(hwnd: HWND) -> Self {
        Self(hwnd as isize)
    }
}

fn to_rect(rect: RECT) -> Rect {
    Rect::new(
        rect.left.into(),
        rect.top.into(),
        (rect.right - rect.left).into(),
        (rect.bottom - rect.top).into(),
    )
}

/// The same for Windows, in whole pixels.
fn from_rect(rect: Rect) -> RECT {
    let [left, top, w, h] = to_pixels(rect);
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// Windows has blue first.
fn color_ref(Color([r, g, b]): Color) -> u32 {
    u32::from_be_bytes([0, b, g, r])
}

/// Rounds all edges, so that what is next to each other stays so.
fn in_pixels(place: Rect) -> Rect {
    let (min, max) = (place.min().round(), place.max().round());
    Rect::from_min_size(min, max - min)
}

/// Left, top, width and height in whole pixels.
fn to_pixels(rect: Rect) -> [i32; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(|value| value.round() as i32)
}

/// Shows a message, and waits until somebody has read it.
fn show_message(message: &str) {
    let (text, title) = (wide(message), wide("aura-win"));
    let style = MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: both texts end with a zero and live until somebody has read them.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
}
