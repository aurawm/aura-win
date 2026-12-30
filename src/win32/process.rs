//! Running programs, and aura-win as one of them.

use std::mem::zeroed;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use tracing::warn;
use windows_sys::Win32::Foundation::{FILETIME, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, GetCurrentProcess,
    GetCurrentThread, GetThreadTimes, HIGH_PRIORITY_CLASS, SetPriorityClass,
    SetProcessShutdownParameters,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

use super::pipe;
use super::run::Options;

/// How long aura-win may take to start.
const STARTING_TIME: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(50);
/// Windows begins with the programs that have the highest number if somebody signs out. No program
/// may have a higher one than this.
const FIRST_TO_LEAVE: u32 = 0x3FF;

/// Runs a command as the start menu would. That can take a while, for example because a virus
/// scanner looks at the program first.
pub fn run(command: &str) {
    // SAFETY: this only takes a number. The key was ours, and whatever starts now may have
    // the focus instead.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let line = format!("/D /C start \"\" {command}");
    let work = move || {
        let mut cmd = Command::new("cmd.exe");
        let cmd = quiet(cmd.raw_arg(&line)).creation_flags(CREATE_NO_WINDOW);
        match cmd.status() {
            Ok(status) if status.success() => {}
            Ok(status) => warn!("{line:?} ended with {status}"),
            Err(err) => warn!("cannot run {line:?}: {err}"),
        }
    };
    if let Err(err) = thread::Builder::new().name("spawn".into()).spawn(work) {
        warn!("cannot run anything: {err}");
    }
}

/// Opens a file with the program that its user has for this kind.
pub fn open(path: &Path) {
    // No path on Windows can have quotes in it.
    run(&format!("\"{}\"", path.display()));
}

/// Keeps what we read from and write to for ourselves. Otherwise a program that we start has
/// it as well, and whoever reads what we say waits until that program ends too.
pub fn keep_output() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: Windows checks the handle, and it only changes who else gets it.
        unsafe { SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Has Windows interrupt other programs as soon as aura-win has something to do. Otherwise it
/// would wait for its turn, which can take seconds while a game loads. It is always done within a
/// moment, so nobody misses that time. Programs that it runs are as urgent as any other.
pub fn go_first() {
    // SAFETY: this only takes a number and a handle that stands for this process itself.
    if unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) } == 0 {
        let err = std::io::Error::last_os_error();
        warn!("aura-win may be slow while other programs are busy: {err}");
    }
}

/// Has Windows end aura-win before all others if its user signs out, so that they still find their
/// windows where these were. Many programs write that down at the end.
pub fn leave_first() {
    // SAFETY: this only takes numbers.
    if unsafe { SetProcessShutdownParameters(FIRST_TO_LEAVE, 0) } == 0 {
        let err = std::io::Error::last_os_error();
        warn!("other programs may end before aura-win: {err}");
    }
}

/// How long this thread has been at work so far, in seconds. While it waits for its turn, this
/// does not grow. Windows only counts in steps of about 0.016 s.
pub fn time_at_work() -> f64 {
    // SAFETY: the handle stands for this thread itself, and Windows only writes to structures
    // that are ours.
    let [kernel, user] = unsafe {
        let mut times: [FILETIME; 4] = zeroed();
        let [created, ended, kernel, user] = times.each_mut().map(|time| &raw mut *time);
        GetThreadTimes(GetCurrentThread(), created, ended, kernel, user);
        [times[2], times[3]]
    };
    let seconds = |time: FILETIME| {
        let high = u64::from(time.dwHighDateTime) << 32;
        (high | u64::from(time.dwLowDateTime)) as f64 * 1e-7
    };
    seconds(kernel) + seconds(user)
}

pub fn quiet(command: &mut Command) -> &mut Command {
    let command = command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null())
}

/// Has another aura-win have the same options.
pub fn pass_on(options: &Options, command: &mut Command) {
    if let Some(config) = &options.config {
        command.arg("--config").arg(config);
    }
    if options.without_keys {
        command.arg("--no-keys");
    }
    if options.is_after_crash {
        command.arg("--after-crash");
    }
}

/// Starts aura-win without a console, and waits until it is there.
pub fn start(options: &Options) -> Result<()> {
    ensure!(!pipe::is_running(), "aura-win is running already");
    keep_output();
    let mut command = Command::new(std::env::current_exe()?);
    pass_on(options, command.args(["run", "--in-background"]));
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Nobody could rename or delete the folder that somebody has started it in. And the programs
    // that it runs begin where it is itself.
    if let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) {
        command.current_dir(home);
    }
    let child = quiet(&mut command).creation_flags(flags).spawn();
    let mut child = child.context("cannot start aura-win")?;
    let start = Instant::now();
    while !pipe::is_running() {
        if let Some(status) = child.try_wait()? {
            bail!(
                "aura-win ended with {status}. {} says why",
                super::run::log_path().display()
            );
        }
        ensure!(start.elapsed() < STARTING_TIME, "aura-win does not answer");
        thread::sleep(PAUSE);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::GetProcessShutdownParameters;

    use super::*;

    #[test]
    fn it_ends_before_all_others() {
        leave_first();
        let (mut level, mut flags) = (0, 0);
        // SAFETY: Windows writes to numbers that are ours.
        unsafe { GetProcessShutdownParameters(&raw mut level, &raw mut flags) };
        assert_eq!((level, flags), (FIRST_TO_LEAVE, 0));
    }

    #[test]
    fn only_work_counts_as_work() {
        let before = time_at_work();
        thread::sleep(Duration::from_millis(200));
        assert!(time_at_work() - before < 0.1);
        let start = Instant::now();
        while time_at_work() - before < 0.1 {
            assert!(start.elapsed().as_secs() < 20, "it never counts");
        }
        assert!(start.elapsed().as_secs_f64() > 0.05);
    }
}
