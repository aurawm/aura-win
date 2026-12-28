//! Locks the computer, switches the screens off, and knows whether they are.

use std::ffi::c_void;
use std::io;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tracing::{info, warn};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, PowerSettingRegisterNotification,
};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, DefWindowProcW, GetDesktopWindow, SC_MONITORPOWER, WM_SYSCOMMAND,
};

use super::keyboard::keys_down;

/// Has Windows switch the screens off, and not only have them use less power.
const OFF: isize = 2;
/// Whoever still holds a key after this long has put something on it.
const LONGEST_HOLD: Duration = Duration::from_secs(3);
const LOOK_EVERY: Duration = Duration::from_millis(15);
/// How long the hand may take to come to rest.
const REST: Duration = Duration::from_millis(300);

/// What Windows calls the states of the screens.
const DARK: u32 = 0;
/// Until Windows has said something.
const UNKNOWN: u32 = u32::MAX;
static STATE: AtomicU32 = AtomicU32::new(UNKNOWN);

/// Locks the computer, as super+l does. Windows only begins to do so here.
pub fn lock() -> Result<()> {
    // SAFETY: this takes nothing.
    let has_begun = unsafe { LockWorkStation() } != 0;
    match has_begun {
        true => Ok(()),
        false => Err(io::Error::last_os_error()).context("Windows does not lock the screen"),
    }
}

/// Switches all screens off, until somebody touches a key or the mouse.
pub fn switch_off() -> Result<()> {
    let work = || {
        // Letting go of the keys that have asked for this would switch them on again.
        wait_while(|| !keys_down().is_empty(), LONGEST_HOLD);
        thread::sleep(REST);
        info!("the screens go off");
        // SAFETY: this only takes numbers. It is what Windows does itself when a window hears
        // this, and the desktop is always there.
        unsafe {
            DefWindowProcW(
                GetDesktopWindow(),
                WM_SYSCOMMAND,
                SC_MONITORPOWER as usize,
                OFF,
            )
        };
    };
    let thread = thread::Builder::new().name("screens".into());
    thread
        .spawn(work)
        .context("cannot switch the screens off")?;
    Ok(())
}

fn wait_while(is_so: impl Fn() -> bool, longest: Duration) {
    let start = Instant::now();
    while is_so() && start.elapsed() < longest {
        thread::sleep(LOOK_EVERY);
    }
}

/// Whether nobody can see anything, because the screens are off. Any input switches them on.
pub fn are_dark() -> bool {
    STATE.load(Ordering::Relaxed) == DARK
}

/// Has Windows say from now on whether the screens are on. It begins with how they are now.
pub fn watch() {
    let (what, mut registration) = (GUID_CONSOLE_DISPLAY_STATE, null_mut());
    let whom = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(on_change),
        Context: null_mut(),
    };
    // SAFETY: Windows copies both structures, and the callback lives as long as the program.
    let error = unsafe {
        PowerSettingRegisterNotification(
            &raw const what,
            DEVICE_NOTIFY_CALLBACK,
            (&raw const whom).cast_mut().cast(),
            &raw mut registration,
        )
    };
    if error != ERROR_SUCCESS {
        let error = io::Error::from_raw_os_error(error as i32);
        warn!("nobody says whether the screens are on: {error}");
    }
}

unsafe extern "system" fn on_change(_: *const c_void, _: u32, setting: *const c_void) -> u32 {
    // SAFETY: Windows passes on such a structure for a setting that has changed. What the
    // screens do is a number of four bytes at its end.
    let state = unsafe {
        let setting = setting.cast::<POWERBROADCAST_SETTING>();
        if setting.is_null() || ((*setting).DataLength as usize) < size_of::<u32>() {
            return ERROR_SUCCESS;
        }
        (&raw const (*setting).Data).cast::<u32>().read_unaligned()
    };
    let before = STATE.swap(state, Ordering::Relaxed);
    match (before == DARK, state == DARK) {
        (false, true) => info!("the screens are off"),
        (true, false) => info!("the screens are on again"),
        _ => {}
    }
    ERROR_SUCCESS
}

// No test may lock the computer of whoever runs it, or switch the screens off there.
#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn windows_says_how_the_screens_are() {
        watch();
        wait_while(
            || STATE.load(Ordering::Relaxed) == UNKNOWN,
            Duration::from_secs(5),
        );
        // Off, on, or on with less light.
        assert!(STATE.load(Ordering::Relaxed) <= 2);
    }

    #[test]
    fn it_waits_for_keys_but_not_forever() {
        let looks = Cell::new(0);
        let is_held = || {
            looks.set(looks.get() + 1);
            looks.get() < 4
        };
        wait_while(is_held, Duration::from_secs(60));
        assert_eq!(looks.get(), 4);
        let start = Instant::now();
        wait_while(|| true, Duration::from_millis(50));
        assert!(start.elapsed() >= Duration::from_millis(50));
    }
}
