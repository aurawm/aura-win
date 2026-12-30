//! What time it is, and when the screen shows its next picture.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// It never takes longer than this until the compositor begins with its next picture, in
/// milliseconds.
const LONGEST_BEAT: u32 = 100;
/// While the screens are off, Windows may not wait for the next picture.
const LEAST_PAUSE: Duration = Duration::from_millis(4);

/// How many times Windows counts in a second.
fn frequency() -> f64 {
    let mut second = 1;
    // SAFETY: Windows writes to a number that is ours, and always knows it.
    unsafe { QueryPerformanceFrequency(&raw mut second) };
    second as f64
}

/// Since the computer has started, in seconds.
pub fn clock() -> f64 {
    let mut now = 0;
    // SAFETY: Windows writes to a number that is ours, and always knows it.
    unsafe { QueryPerformanceCounter(&raw mut now) };
    now as f64 / frequency()
}

/// The same time as Windows counts it.
pub fn ticks(seconds: f64) -> i64 {
    (seconds * frequency()).round() as i64
}

/// Waits until everything that this program has changed so far can be seen. As a rule that takes
/// two pictures of the screen, so nobody who waits like this can change every single one.
pub fn wait_until_seen() {
    let start = Instant::now();
    // SAFETY: this only waits.
    unsafe { DwmFlush() };
    thread::sleep(LEAST_PAUSE.saturating_sub(start.elapsed()));
}

/// Waits until the compositor begins with its next picture. Whoever changes something each time
/// has it in every single one, as long as that takes less time than there is between two of them.
pub fn wait_for_beat() {
    let start = Instant::now();
    // SAFETY: this only waits, and for nothing else.
    unsafe { DCompositionWaitForCompositorClock(None, LONGEST_BEAT) };
    thread::sleep(LEAST_PAUSE.saturating_sub(start.elapsed()));
}
