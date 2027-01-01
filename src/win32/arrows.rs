//! Has the mouse pointer show which way a window goes that somebody holds with a key and a button.
//!
//! Windows asks the window below the pointer what that is to look like, and nobody else. So
//! meanwhile there is one in front of all others, on all screens, with nothing on it to be seen. It
//! gets every click as well, so it must not be there any longer than that.

use std::cell::Cell;
use std::ptr::null_mut;

use anyhow::{Context, Result};
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW,
    MA_NOACTIVATE, SetCursor, WM_APP, WM_MOUSEACTIVATE, WM_SETCURSOR, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOPMOST,
};
use windows_sys::core::PCWSTR;

use super::canvas::tell_no_game;
use super::curtain::all_screens;
use super::panel;
use super::queue::{self, Queue};
use crate::geom::Rect;
use crate::manager::Arrows;

/// What Windows calls this kind of window.
pub const CLASS: &str = "aura-win arrows";
/// Which arrows to show is in `wparam`, as the place in `ALL`. Any other number is for none.
const SHOW: u32 = WM_APP + 1;
const NONE: usize = usize::MAX;
const ALL: [Arrows; 5] = [
    Arrows::All,
    Arrows::Across,
    Arrows::UpAndDown,
    Arrows::Falling,
    Arrows::Rising,
];

/// Tells the thread with the window what to show.
pub struct ArrowPane {
    thread: Queue,
}

impl ArrowPane {
    pub fn new() -> Result<Self> {
        Self::over(all_screens)
    }

    /// `area` says where the window is to be each time it comes.
    fn over(area: fn() -> Rect) -> Result<Self> {
        let thread = panel::start("arrows", &[CLASS], Some(procedure), move || work(area));
        let thread = thread.context("the pointer cannot show arrows")?;
        Ok(Self { thread })
    }

    pub fn show(&self, arrows: Option<Arrows>) {
        let number = arrows.and_then(|arrows| ALL.iter().position(|other| *other == arrows));
        if !self.thread.post(SHOW, number.unwrap_or(NONE)) {
            error!("nobody shows arrows any more");
        }
    }
}

impl Drop for ArrowPane {
    fn drop(&mut self) {
        self.thread.end();
    }
}

thread_local! {
    /// What the window on this thread has the pointer look like.
    static SHOWN: Cell<Arrows> = const { Cell::new(Arrows::All) };
}

fn work(area: fn() -> Rect) {
    let mut pane = None;
    while let Some(message) = queue::next() {
        match message.message {
            SHOW => {
                let arrows = ALL.get(message.wParam).copied();
                pane = arrows.and_then(|arrows| {
                    SHOWN.set(arrows);
                    pane.take().or_else(|| Pane::open(area()))
                });
            }
            _ => queue::deliver(&message),
        }
    }
}

/// It goes away with this.
struct Pane(HWND);

impl Pane {
    fn open(area: Rect) -> Option<Self> {
        let kind = WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let window = panel::new_window(CLASS, kind, area.min());
        if window.is_null() {
            error!("Windows does not open a window for the arrows");
            return None;
        }
        let pane = Self(window);
        tell_no_game(window);
        // Windows asks it for the pointer at once, even if the mouse rests.
        panel::show(window, HWND_TOPMOST, area).then_some(pane)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        panel::destroy(self.0);
    }
}

fn name_of(arrows: Arrows) -> PCWSTR {
    match arrows {
        Arrows::All => IDC_SIZEALL,
        Arrows::Across => IDC_SIZEWE,
        Arrows::UpAndDown => IDC_SIZENS,
        Arrows::Falling => IDC_SIZENWSE,
        Arrows::Rising => IDC_SIZENESW,
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_SETCURSOR => {
            // SAFETY: these arrows belong to Windows, and stay as long as it runs.
            unsafe { SetCursor(LoadCursorW(null_mut(), name_of(SHOWN.get()))) };
            1
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => panel::answer(window, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CURSORINFO, GetCursorInfo, GetCursorPos, GetForegroundWindow, SendMessageW, WindowFromPoint,
    };

    use super::super::desktop::class_of;
    use super::*;

    fn until(what: &str, is_so: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed() < Duration::from_secs(5), "{what}");
            sleep(Duration::from_millis(1));
        }
    }

    fn window_at(x: i32, y: i32) -> Option<HWND> {
        // SAFETY: this only takes numbers and asks for a handle.
        let window = unsafe { WindowFromPoint(POINT { x, y }) };
        (class_of(window) == CLASS).then_some(window)
    }

    /// It would keep all clicks from programs if it stayed.
    #[test]
    fn it_takes_the_mouse_and_not_the_focus_until_nobody_needs_it() {
        // On no screen, so nobody notices.
        let pane = ArrowPane::over(|| Rect::new(31_000.0, 31_000.0, 40.0, 40.0)).unwrap();
        let is_there = || window_at(31_020, 31_020).is_some();
        for _ in 0..3 {
            assert!(!is_there());
            for arrows in ALL {
                pane.show(Some(arrows));
                until("it is there", is_there);
            }
            let window = window_at(31_020, 31_020).unwrap();
            // SAFETY: Windows checks the handle, and both messages only have numbers.
            let answers = [WM_SETCURSOR, WM_MOUSEACTIVATE]
                .map(|message| unsafe { SendMessageW(window, message, 0, 0) });
            assert_eq!(answers, [1, MA_NOACTIVATE as LRESULT]);
            // SAFETY: this only asks for a handle.
            assert_ne!(unsafe { GetForegroundWindow() }, window);
            pane.show(None);
            until("it is gone", || !is_there());
        }
        pane.show(Some(Arrows::All));
        until("it is there", is_there);
        drop(pane);
        until("it goes with aura-win", || !is_there());
    }

    #[test]
    #[ignore = "changes the mouse pointer of whoever runs this for a moment"]
    fn the_pointer_shows_the_arrows() {
        let shown = || {
            // SAFETY: Windows fills in a structure that is ours and says how large it is.
            unsafe {
                let mut info: CURSORINFO = std::mem::zeroed();
                info.cbSize = size_of::<CURSORINFO>() as u32;
                assert_ne!(GetCursorInfo(&raw mut info), 0);
                info.hCursor
            }
        };
        let at_pointer = || {
            let mut at = POINT::default();
            // SAFETY: Windows writes to a structure that is ours.
            unsafe { GetCursorPos(&raw mut at) };
            Rect::new(
                f64::from(at.x) - 200.0,
                f64::from(at.y) - 200.0,
                400.0,
                400.0,
            )
        };
        let before = shown();
        let pane = ArrowPane::over(at_pointer).unwrap();
        for arrows in ALL {
            pane.show(Some(arrows));
            // SAFETY: these belong to Windows.
            let expected = unsafe { LoadCursorW(null_mut(), name_of(arrows)) };
            until(&format!("{arrows:?}"), || shown() == expected);
        }
        pane.show(None);
        until("it is as before", || shown() == before);
    }
}
