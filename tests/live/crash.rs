//! What becomes of the windows, and of aura-win, after a crash, and if somebody else ends it.

use aura_win::win32::ask;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, SMTO_NORMAL, SendMessageTimeoutW,
    WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
};
use windows_sys::core::w;

use crate::program;
use crate::stage::{Stage, is_close, until, wait};

/// What a program ends with after a mistake of its own.
const CRASHED: u32 = 101;

impl Stage {
    /// The number of the aura-win that shows a bar here.
    fn background(&self) -> Option<u32> {
        let bar = self.screen_bars().first()?.0 as HWND;
        let mut process = 0;
        // SAFETY: Windows checks the handle, and writes to a number that is ours.
        let thread = unsafe { GetWindowThreadProcessId(bar, &raw mut process) };
        (thread != 0).then_some(process)
    }

    /// Ends that one. Says which it was.
    fn end_background(&self, code: u32) -> u32 {
        let process = self.background().expect("it has a bar");
        // SAFETY: this is the process of the window on our own desktop, and it is closed again.
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, process);
            assert_ne!(TerminateProcess(handle, code), 0);
            CloseHandle(handle);
        }
        process
    }

    fn crash(&self) -> u32 {
        self.end_background(CRASHED)
    }

    fn has_message(&self) -> bool {
        // SAFETY: both texts end with a zero.
        !unsafe { FindWindowW(w!("#32770"), w!("aura-win")) }.is_null()
    }
}

#[test]
fn windows_come_back_after_a_crash() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    let before = ["app 0", "app 1"].map(|title| stage.look(title).outer);
    stage.start();
    until("one is out of sight", || {
        stage.act("send-to 2");
        ["app 0", "app 1"]
            .iter()
            .any(|title| !stage.is_on_screen(title))
    });
    stage.kill();
    until("both are where they were", || {
        let now = ["app 0", "app 1"].map(|title| stage.look(title).outer);
        now.iter()
            .zip(&before)
            .all(|(now, before)| is_close(*now, *before))
    });
}

#[test]
fn a_window_that_hangs_during_a_crash_comes_back_later() {
    let mut stage = Stage::new("");
    stage.open("app", 1);
    let before = stage.look("app 0").outer;
    stage.start();
    until("it is a tile", || stage.is_settled(&["app 0"]));
    stage.act("workspace 2");
    until("it is out of sight", || !stage.is_on_screen("app 0"));
    stage.tell("app 0", program::FREEZE, 4000);
    wait(0.1);
    stage.kill();
    wait(1.0);
    assert!(!stage.is_on_screen("app 0"));
    until("it is where it was", || {
        is_close(stage.look("app 0").outer, before)
    });
}

#[test]
fn it_starts_again_after_a_crash_unless_that_does_not_help() {
    let stage = Stage::new("[layout]\nmargin = 40");
    stage.open("app", 1);
    let before = stage.look("app 0").outer;
    let is_tile = || is_close(stage.frame("app 0"), stage.usable().inset(40.0));
    let start = stage.command(&format!("start --no-keys --config \"{}\"", stage.config()));
    assert!(stage.has_ended(start));
    until("it is a tile", is_tile);
    let first = stage.crash();
    // With the same options.
    until("there is another one", || {
        stage.background().is_some_and(|now| now != first) && ask("state").is_ok()
    });
    until("it is a tile again", is_tile);
    let log = std::fs::read_to_string(stage.log()).unwrap();
    assert!(log.contains("after a crash"), "{log}");

    stage.crash();
    until("it is where it was", || {
        is_close(stage.look("app 0").outer, before)
    });
    until("somebody hears of it", || stage.has_message());
    assert!(ask("state").is_err() && stage.background().is_none());
}

#[test]
fn whoever_ends_it_does_not_get_it_back() {
    let stage = Stage::new("");
    stage.open("app", 1);
    let before = stage.look("app 0").outer;
    let start = stage.command(&format!("start --no-keys --config \"{}\"", stage.config()));
    assert!(stage.has_ended(start));
    until("it has a bar", || stage.background().is_some());
    // As the task manager does.
    stage.end_background(1);
    until("it is where it was", || {
        is_close(stage.look("app 0").outer, before)
    });
    wait(1.0);
    assert!(ask("state").is_err() && !stage.has_message());
}

/// That is how Windows ends programs that have windows, as long as nobody uses force.
#[test]
fn it_ends_as_usual_if_somebody_closes_its_windows() {
    for class in [
        w!("aura-win bar"),
        w!("aura-win tabs"),
        w!("aura-win curtain"),
    ] {
        let stage = Stage::with("", 2);
        stage.act("join left");
        until("there are tabs", || stage.bars().len() == 1);
        // SAFETY: the name ends with a zero, and Windows checks the handle.
        unsafe {
            let window = FindWindowW(class, std::ptr::null());
            assert!(!window.is_null());
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
        until("nobody answers", || ask("state").is_err());
        until("the windows are there without it", || {
            let is_there = |title: &&str| stage.is_on_screen(title);
            ["app 0", "app 1"].iter().all(is_there) && stage.background().is_none()
        });
    }
}

/// Windows ends a program as soon as that has answered, so all of it has to be over by then.
#[test]
fn windows_are_back_before_the_user_has_signed_out() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    let before = ["app 0", "app 1"].map(|title| stage.look(title).outer);
    stage.start();
    until("they are tiles", || stage.is_settled(&["app 0", "app 1"]));
    stage.act("workspace 2");
    until("nobody sees them", || !stage.is_on_screen("app 0"));
    // SAFETY: the name ends with a zero. Windows checks the handle, and writes to a number that is
    // ours.
    let tell = |message, is_over: usize| unsafe {
        let window = FindWindowW(w!("aura-win bar"), std::ptr::null());
        assert!(!window.is_null());
        let mut answer = 0;
        SendMessageTimeoutW(
            window,
            message,
            is_over,
            0,
            SMTO_NORMAL,
            10_000,
            &raw mut answer,
        );
        answer
    };
    // Another program may still have Windows stay.
    assert_eq!(tell(WM_QUERYENDSESSION, 0), 1);
    tell(WM_ENDSESSION, 0);
    wait(0.5);
    assert!(ask("state").is_ok() && !stage.is_on_screen("app 0"));
    tell(WM_ENDSESSION, 1);
    let now = ["app 0", "app 1"].map(|title| stage.look(title).outer);
    assert!(
        is_close(now[0], before[0]) && is_close(now[1], before[1]),
        "{now:?}"
    );
    assert!(ask("state").is_err());
}

/// The watchdog of the last one does the same after a crash.
#[test]
fn nobody_brings_windows_back_while_there_is_an_aura_win() {
    let stage = Stage::with("", 1);
    stage.act("workspace 2");
    until("nobody sees it", || !stage.is_on_screen("app 0"));
    // No process ever has this number, so the last one is gone.
    for command in ["rescue", "rescue --after 4294967292"] {
        stage.without_aura(|| {
            assert!(stage.has_ended(stage.command(command)));
            wait(0.5);
            assert!(!stage.is_on_screen("app 0"), "{command}");
        });
    }
}

#[test]
fn the_log_says_why_it_does_not_start() {
    let stage = Stage::with("", 0);
    assert!(stage.has_ended(stage.command("run --no-keys --in-background")));
    let log = std::fs::read_to_string(stage.log()).unwrap();
    assert!(log.contains("running already"), "{log}");
}

/// Somebody may be reading the old one, for example.
#[test]
fn it_also_starts_if_a_large_log_has_to_stay() {
    let stage = Stage::new("");
    let log = stage.log();
    // Nothing can take the place of a folder.
    std::fs::create_dir_all(log.with_extension("old.log")).unwrap();
    std::fs::write(&log, " ".repeat(2 << 20)).unwrap();
    let start = stage.command(&format!("start --no-keys --config \"{}\"", stage.config()));
    assert!(stage.has_ended(start));
    assert!(ask("state").is_ok());
    assert!(std::fs::read_to_string(log).unwrap().contains("starts"));
}

/// Windows does not let anybody rename or delete a folder that a program is in.
#[test]
fn it_does_not_hold_on_to_the_folder_that_somebody_has_started_it_in() {
    let stage = Stage::new("");
    let folder = stage.folder().join("downloads");
    std::fs::create_dir_all(&folder).unwrap();
    let args = format!("start --no-keys --config \"{}\"", stage.config());
    assert!(stage.has_ended(stage.command_in(&folder, &args)));
    until("it has a bar", || stage.background().is_some());
    // The watchdog is there as well by then.
    wait(1.0);
    std::fs::remove_dir(&folder).unwrap();
    assert!(ask("state").is_ok());
}
