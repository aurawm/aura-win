//! Running programs, and the second aura-win that looks after the first.

use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use tracing::warn;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, INFINITE, OpenProcess,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

use super::run::Options;
use super::{home, pipe};

/// How long aura-win may take to start.
const STARTING_TIME: Duration = Duration::from_secs(10);
/// How long to try to get windows back once aura-win is gone. Some programs may hang.
const RESCUE_TIME: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(50);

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

/// Keeps what we read from and write to for ourselves. Otherwise a program that we start has
/// it as well, and whoever reads what we say waits until that program ends too.
pub fn keep_output() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: Windows checks the handle, and it only changes who else gets it.
        unsafe { SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0) };
    }
}

fn quiet(command: &mut Command) -> &mut Command {
    let command = command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null())
}

/// Starts aura-win without a console, and waits until it is there.
pub fn start(options: &Options) -> Result<()> {
    ensure!(!pipe::is_running(), "aura-win is running already");
    keep_output();
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["run", "--in-background"]);
    if let Some(config) = &options.config {
        command.arg("--config").arg(config);
    }
    if options.without_keys {
        command.arg("--no-keys");
    }
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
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

/// Starts a second aura-win that brings all windows back as soon as this one is gone, no
/// matter why.
pub fn start_watchdog() -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    let own = std::process::id().to_string();
    command.args(["rescue", "--after", &own]);
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    quiet(&mut command).creation_flags(flags).spawn()
}

/// Waits for another process to end, if there is one, and brings back all windows then.
/// Says how many are still missing.
pub fn watch_over(process: Option<u32>) -> usize {
    if let Some(process) = process {
        // SAFETY: the process is closed again. If it is gone already there is no handle.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
            if !handle.is_null() {
                WaitForSingleObject(handle, INFINITE);
                CloseHandle(handle);
            }
        }
    }
    // If there is a new one by then, the windows are in its hands.
    home::restore_all(RESCUE_TIME, || !pipe::is_running())
}
