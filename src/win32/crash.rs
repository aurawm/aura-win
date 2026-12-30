//! What happens if aura-win ends because of a mistake of its own.
//!
//! It does not go on without one of its threads, because somebody would only notice that keys or
//! windows do nothing any more. So a mistake in any of them ends all of it. A second aura-win waits
//! for that. It starts another one, unless the first has run in somebody's console, or brings the
//! windows back.

use std::mem::zeroed;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use tracing::{error, warn};
use windows_sys::Win32::Foundation::{CloseHandle, STATUS_CONTROL_C_EXIT};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, TerminateProcess,
    WaitForSingleObject,
};

use super::run::{Options, log_path};
use super::tray::Leftover;
use super::{home, pipe, process, show_message};

/// What a program in Rust ends with after a mistake.
const CRASHED: u32 = 101;
/// Windows ends a program with a number from here on if that has done something forbidden.
const FORBIDDEN: u32 = 0xC000_0000;
/// If the next one does not even live for this long, there is no use in starting more of them.
const LEAST_LIFE: Duration = Duration::from_secs(60);
/// How long to try to get windows back once aura-win is gone. Some programs may hang.
const RESCUE_TIME: Duration = Duration::from_secs(60);

/// Has a mistake in any thread end the whole program, after a line in the log.
pub fn end_after_mistakes() {
    std::panic::set_hook(Box::new(|mistake| {
        error!("{mistake}");
        // SAFETY: the handle stands for this process itself. Windows has nobody clean up first, so
        // nothing can hold this up.
        unsafe { TerminateProcess(GetCurrentProcess(), CRASHED) };
    }));
}

fn is_crash(code: u32) -> bool {
    code == CRASHED || code >= FORBIDDEN && code != STATUS_CONTROL_C_EXIT as u32
}

/// Sees to it that somebody would bring the windows back if this program was gone.
pub struct Watchdog {
    options: Options,
    child: Option<Child>,
    started_at: Option<f64>,
}

impl Watchdog {
    /// How often to start another one at most, in seconds.
    const PAUSE: f64 = 60.0;

    pub fn new(options: Options) -> Self {
        Self {
            options,
            child: None,
            started_at: None,
        }
    }

    pub fn look(&mut self, now: f64) {
        let is_there = |child: &mut Child| matches!(child.try_wait(), Ok(None));
        if self.child.as_mut().is_some_and(is_there) {
            return;
        }
        if self.started_at.is_some_and(|at| now - at < Self::PAUSE) {
            return;
        }
        self.started_at = Some(now);
        self.child = start_watchdog(&self.options)
            .inspect_err(|err| warn!("nobody would bring windows back after a crash: {err}"))
            .ok();
    }
}

fn start_watchdog(options: &Options) -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    let own = std::process::id().to_string();
    command.args(["rescue", "--after", &own]);
    if options.is_in_background {
        process::pass_on(options, command.arg("--then-start"));
    }
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    process::quiet(&mut command).creation_flags(flags).spawn()
}

/// Waits for another aura-win to end, if there is one. After a crash, starts it again with these
/// options, if there are any. Otherwise brings back all windows, and says how many are still
/// missing.
pub fn watch_over(process: Option<u32>, options: Option<&Options>) -> usize {
    let start = Instant::now();
    let icon = process.and_then(Leftover::of);
    let has_crashed = process.and_then(wait_for).is_some_and(is_crash);
    let options = options.filter(|_| has_crashed);
    let may_help = |options: &&Options| !options.is_after_crash || start.elapsed() > LEAST_LIFE;
    let is_back = options.filter(may_help).is_some_and(start_again);
    // If there is a new one by then, the windows are in its hands.
    let left = home::restore_all(RESCUE_TIME, || !pipe::is_running());
    // The taskbar may be busy, and the windows are more urgent.
    icon.into_iter().for_each(Leftover::remove);
    if options.is_some() && !is_back {
        show_message(&format!(
            "aura-win has ended because of a mistake of its own. {} says which.\n\n\
             \"aura start\" starts it again.",
            log_path().display()
        ));
    }
    left
}

fn start_again(options: &Options) -> bool {
    let options = Options {
        is_after_crash: true,
        ..options.clone()
    };
    process::start(&options).is_ok() || pipe::is_running()
}

/// Waits until a process ends, and says what with. Nothing if it is gone already.
fn wait_for(process: u32) -> Option<u32> {
    let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: the process is closed again. If it is gone already there is no handle.
    unsafe {
        let handle = OpenProcess(rights, 0, process);
        if handle.is_null() {
            return None;
        }
        WaitForSingleObject(handle, INFINITE);
        let mut code = zeroed();
        let is_known = GetExitCodeProcess(handle, &raw mut code) != 0;
        CloseHandle(handle);
        is_known.then_some(code)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn a_mistake_in_any_thread_ends_the_whole_program() {
        const IS_IT: &str = "AURA_WIN_TEST_MISTAKE";
        if std::env::var_os(IS_IT).is_some() {
            end_after_mistakes();
            let _ = thread::spawn(|| panic!("this is one")).join();
            std::process::exit(0);
        }
        let mut again = Command::new(std::env::current_exe().unwrap());
        let name = thread::current().name().unwrap().to_owned();
        again.args(["--exact", &name]).env(IS_IT, "1");
        let status = process::quiet(&mut again).status().unwrap();
        assert!(status.code().is_some_and(|code| is_crash(code as u32)));
    }

    #[test]
    fn only_a_mistake_is_a_crash() {
        // Windows ends a program with these: that has read what it may not, or has no more stack.
        for code in [CRASHED, 0xC000_0005, 0xC000_00FD, 0xC000_0409] {
            assert!(is_crash(code), "{code:#x}");
        }
        // It has ended by itself, or somebody has ended it, with ctrl+c for example.
        for code in [0, 1, 9, 0xC000_013A, 0x4001_0004] {
            assert!(!is_crash(code), "{code:#x}");
        }
    }
}
