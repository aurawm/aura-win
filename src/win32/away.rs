//! Whether anybody can be there: not while the screen is locked or the computer sleeps.
//!
//! Windows sends messages about both, but those can get lost like all others. What this looks
//! at can be asked for at any time.

use std::time::Duration;

use tracing::info;
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

/// What Windows says about a session that is locked.
const IS_LOCKED: i32 = 0;
/// Both clocks only tick every 16 ms, so a difference may be less than that and mean nothing.
const SHORTEST_SLEEP: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Here,
    Locked,
    /// Somebody is here again, for the first time since the last look.
    Back,
}

#[derive(Debug)]
pub struct Away {
    is_locked: bool,
    /// For how long the computer had slept until the last look, since it was started.
    slept: Duration,
}

impl Away {
    pub fn new() -> Self {
        Self {
            is_locked: false,
            slept: slept(),
        }
    }

    pub fn look(&mut self) -> Presence {
        self.go_by(is_locked(), slept())
    }

    fn go_by(&mut self, is_locked: bool, slept: Duration) -> Presence {
        let nap = slept.saturating_sub(std::mem::replace(&mut self.slept, slept));
        let was_locked = std::mem::replace(&mut self.is_locked, is_locked);
        let has_slept = nap >= SHORTEST_SLEEP;
        if has_slept {
            info!("the computer has slept for {} s", nap.as_secs());
        }
        match (was_locked, is_locked) {
            (false, true) => info!("the screen is locked"),
            (true, false) => info!("the screen is not locked any more"),
            _ => {}
        }
        match is_locked {
            true => Presence::Locked,
            false if was_locked || has_slept => Presence::Back,
            false => Presence::Here,
        }
    }
}

/// For how long the computer has slept since it was started: one clock goes on meanwhile, and
/// the other one does not.
fn slept() -> Duration {
    let mut awake = 0;
    // SAFETY: Windows writes to a number that is ours. This comes first, so that the
    // difference is never too small.
    let (is_known, all) = unsafe { (QueryUnbiasedInterruptTime(&raw mut awake), GetTickCount64()) };
    if is_known == 0 {
        return Duration::ZERO;
    }
    // This one counts in steps of 100 ns.
    Duration::from_millis(all).saturating_sub(Duration::from_micros(awake / 10))
}

/// Whether the screen is locked. Windows moves neither windows nor the focus for us then.
fn is_locked() -> bool {
    let (mut info, mut size) = (std::ptr::null_mut::<u16>(), 0);
    // SAFETY: Windows allocates a structure of this kind, which is freed after it was read.
    unsafe {
        let server = std::ptr::null_mut();
        let (to, kind) = (&raw mut info, WTSSessionInfoEx);
        if WTSQuerySessionInformationW(server, WTS_CURRENT_SESSION, kind, to, &raw mut size) == 0 {
            return false;
        }
        let is_whole = size as usize >= size_of::<WTSINFOEXW>();
        let is_locked = is_whole && {
            let info = &*info.cast::<WTSINFOEXW>();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == IS_LOCKED
        };
        WTSFreeMemory(info.cast());
        is_locked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awake() -> Away {
        Away {
            is_locked: false,
            slept: Duration::from_secs(100),
        }
    }

    #[test]
    fn somebody_is_back_once_after_the_screen_was_locked() {
        let (mut away, slept) = (awake(), Duration::from_secs(100));
        assert_eq!(away.go_by(false, slept), Presence::Here);
        assert_eq!(away.go_by(true, slept), Presence::Locked);
        assert_eq!(away.go_by(true, slept), Presence::Locked);
        assert_eq!(away.go_by(false, slept), Presence::Back);
        assert_eq!(away.go_by(false, slept), Presence::Here);
    }

    #[test]
    fn somebody_is_back_once_after_the_computer_has_slept() {
        let mut away = awake();
        let a_bit_more = Duration::from_millis(100_016);
        assert_eq!(away.go_by(false, a_bit_more), Presence::Here);
        let slept = Duration::from_secs(4000);
        assert_eq!(away.go_by(false, slept), Presence::Back);
        assert_eq!(away.go_by(false, slept), Presence::Here);
        // Most computers are locked after that.
        assert_eq!(away.go_by(true, slept * 2), Presence::Locked);
        assert_eq!(away.go_by(false, slept * 2), Presence::Back);
    }

    #[test]
    fn a_computer_that_is_awake_does_not_sleep() {
        let before = slept();
        std::thread::sleep(Duration::from_millis(200));
        let after = slept();
        let difference = after.max(before) - after.min(before);
        assert!(difference < Duration::from_millis(50), "{difference:?}");
    }
}
