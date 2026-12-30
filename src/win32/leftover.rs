//! The room that a taskbar has left behind.
//!
//! Explorer tells Windows how much of each screen its taskbar and other bars take. When it ends,
//! nobody takes that back: windows stay away from an edge where there is nothing any more. So
//! aura-win gives that room back. Explorer says it again as soon as it runs.

use std::io;
use std::mem::size_of;
use std::ptr::null_mut;
use std::thread;
use std::time::{Duration, Instant};

use tracing::{info, warn};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::StationsAndDesktops::{
    GetThreadDesktop, GetUserObjectInformationW, UOI_IO,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, SPI_SETWORKAREA, SPIF_SENDCHANGE, SystemParametersInfoW,
};
use windows_sys::core::BOOL;

use super::{monitors, to_pixels};

/// If Explorer has only crashed, or is about to start, it is there by then.
const PATIENCE: Duration = Duration::from_secs(5);

/// Gives the room back once Explorer is gone.
#[derive(Debug, Default)]
pub struct Leftover {
    /// When somebody has first seen that there is no Explorer.
    missing_since: Option<Instant>,
    /// Once is enough. Another bar may want some room later.
    is_done: bool,
}

impl Leftover {
    /// Goes by what there is now, so somebody has to call this again and again.
    pub fn see_to(&mut self) {
        // SAFETY: this only asks for a handle.
        let has_explorer = !unsafe { GetShellWindow() }.is_null();
        if self.is_due(has_explorer, Instant::now()) && has_input() {
            self.is_done = true;
            // Windows tells all programs about it, and some may not listen.
            if let Err(err) = thread::Builder::new()
                .name("leftover".into())
                .spawn(release)
            {
                warn!("the room of the taskbar stays empty: {err}");
            }
        }
    }

    fn is_due(&mut self, has_explorer: bool, now: Instant) -> bool {
        if has_explorer {
            *self = Self::default();
            return false;
        }
        let since = *self.missing_since.get_or_insert(now);
        !self.is_done && now.duration_since(since) >= PATIENCE
    }
}

/// Whether this is the desktop that somebody uses. All desktops share the same screens, so tests on
/// another one must not change anything there.
fn has_input() -> bool {
    let (mut has_input, size): (BOOL, _) = (0, size_of::<BOOL>() as u32);
    // SAFETY: nobody has to close the desktop of a thread, and Windows writes to a number that is
    // ours.
    let is_known = unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        let to = (&raw mut has_input).cast();
        GetUserObjectInformationW(desktop, UOI_IO, to, size, null_mut())
    };
    is_known != 0 && has_input != 0
}

/// Has windows use all of every screen.
fn release() {
    for area in monitors::partly_reserved() {
        let [x, y, w, h] = to_pixels(area);
        let mut all = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        // SAFETY: Windows only reads the structure, and finds the screen by what is in it.
        let is_done = unsafe {
            SystemParametersInfoW(SPI_SETWORKAREA, 0, (&raw mut all).cast(), SPIF_SENDCHANGE)
        };
        match is_done {
            0 => warn!("{area:?} stays as it is: {}", io::Error::last_os_error()),
            _ => info!("Explorer does not run, so windows can use all of {area:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_for_an_explorer_that_has_only_crashed() {
        let (mut leftover, start) = (Leftover::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        assert!(!leftover.is_due(true, after(0)));
        assert!(!leftover.is_due(false, after(10)));
        assert!(!leftover.is_due(false, after(14)));
        assert!(!leftover.is_due(true, after(14)));
        // It counts from the beginning.
        assert!(!leftover.is_due(false, after(16)));
        assert!(!leftover.is_due(false, after(20)));
        assert!(leftover.is_due(false, after(21)));
    }

    #[test]
    fn whoever_wants_room_afterwards_keeps_it_until_explorer_has_been_there_again() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut leftover = Leftover {
            missing_since: Some(start),
            is_done: true,
        };
        assert!(!leftover.is_due(false, after(100)));
        assert!(!leftover.is_due(true, after(101)));
        assert!(!leftover.is_due(false, after(102)));
        assert!(leftover.is_due(false, after(107)));
    }

    #[test]
    #[ignore = "changes how much of the screens windows can use for whoever runs this"]
    fn all_of_every_screen_is_free_again() {
        assert!(has_input());
        release();
        assert_eq!(monitors::partly_reserved(), []);
    }
}
