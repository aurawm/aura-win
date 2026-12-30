//! What time it is, and when the screen shows its next picture.

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use tracing::{debug, error};
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows_sys::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// If Windows says that the next picture comes later than this, in seconds, it is wrong.
const LONGEST_WAIT: f64 = 0.1;
/// Nor does it take longer than this until the compositor begins with its next picture, in
/// milliseconds.
const LONGEST_BEAT: u32 = 100;
/// How long to wait until something can be seen. That is six pictures even on a slow screen.
const LONGEST_LOOK: Duration = Duration::from_millis(100);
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

/// Asks the compositor on a thread of its own when something can be seen. It usually says so after
/// two pictures, but now and then only after many seconds, and nobody can tell it to hurry.
struct Viewer {
    questions: Sender<()>,
    answers: Receiver<()>,
    /// Whether there is still an answer to come.
    is_late: bool,
}

impl Viewer {
    fn new(wait: impl Fn() + Send + 'static) -> Self {
        let (questions, asked) = channel();
        let (tell, answers) = channel();
        let work = move || {
            while asked.recv().is_ok() {
                wait();
                if tell.send(()).is_err() {
                    return;
                }
            }
        };
        if let Err(err) = thread::Builder::new().name("viewer".into()).spawn(work) {
            error!("nobody says when something can be seen: {err}");
        }
        Self {
            questions,
            answers,
            is_late: false,
        }
    }

    /// Whether everything up to now can be seen, or nobody knows after `patience`.
    fn has_seen(&mut self, patience: Duration) -> bool {
        // An answer to the last question says nothing about what has changed since then.
        if self.is_late && self.answers.recv_timeout(patience).is_err() {
            return false;
        }
        let has_answer =
            self.questions.send(()).is_ok() && self.answers.recv_timeout(patience).is_ok();
        self.is_late = !has_answer;
        has_answer
    }
}

fn flush() {
    // SAFETY: this only waits.
    unsafe { DwmFlush() };
}

thread_local! {
    static VIEWER: RefCell<Viewer> = RefCell::new(Viewer::new(flush));
}

/// Waits until everything that this program has changed so far can be seen, and says whether that
/// is so. As a rule it takes two pictures of the screen, so nobody who waits like this can change
/// every single one. It does not wait for long: whoever has something in front of all windows must
/// be able to take it away again.
pub fn wait_until_seen() -> bool {
    let start = Instant::now();
    let has_seen = VIEWER.with_borrow_mut(|viewer| viewer.has_seen(LONGEST_LOOK));
    if !has_seen {
        debug!("the compositor does not say what can be seen");
    }
    thread::sleep(LEAST_PAUSE.saturating_sub(start.elapsed()));
    has_seen
}

/// Waits until the compositor begins with its next picture. Whoever changes something each time
/// has it in every single one, as long as that takes less time than there is between two of them.
pub fn wait_for_beat() {
    let start = Instant::now();
    // SAFETY: this only waits, and for nothing else.
    unsafe { DCompositionWaitForCompositorClock(None, LONGEST_BEAT) };
    thread::sleep(LEAST_PAUSE.saturating_sub(start.elapsed()));
}

/// When the screen shows its next picture. These times have the same distance from each other
/// even if this thread gets to work a bit earlier or later, so everything moves evenly.
pub fn next_picture() -> f64 {
    // SAFETY: the size tells Windows which structure this is.
    let ticks = unsafe {
        let mut timing: DWM_TIMING_INFO = zeroed();
        timing.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
        match DwmGetCompositionTimingInfo(null_mut(), &raw mut timing) {
            0 => timing.qpcVBlank,
            _ => 0,
        }
    };
    let (next, now) = (ticks as f64 / frequency(), clock());
    match (next - now).abs() < LONGEST_WAIT {
        true => next,
        false => now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_forever_for_the_compositor() {
        let (sender, pictures) = channel();
        let mut viewer = Viewer::new(move || _ = pictures.recv());
        let patience = Duration::from_millis(50);
        let start = Instant::now();
        assert!(!viewer.has_seen(patience));
        assert!(!viewer.has_seen(patience));
        assert!(start.elapsed() < Duration::from_secs(2));
        // The first answer is about something that is long over.
        sender.send(()).unwrap();
        assert!(!viewer.has_seen(patience));
        sender.send(()).unwrap();
        sender.send(()).unwrap();
        assert!(viewer.has_seen(Duration::from_secs(5)));
    }

    #[test]
    fn the_times_of_pictures_never_go_back_and_are_close() {
        let mut last = 0.0;
        for _ in 0..200 {
            let next = next_picture();
            assert!((next - clock()).abs() < LONGEST_WAIT + 0.05);
            assert!(next >= last - 0.02, "{next} after {last}");
            last = next;
        }
        assert!((ticks(last) as f64 / frequency() - last).abs() < 1e-6);
    }
}
