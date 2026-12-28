//! Signing in, as far as one can do that on a desktop that nobody sees.

use aura_win::win32::{self, Options};

use crate::stage::{Stage, is_close, until};
use crate::whole;

/// The programs that Windows starts when somebody signs in come from one without a console.
/// So a console program gets a new one, with a window, unless it says that it wants none.
/// Windows only listens to that since Windows 11 24H2.
#[test]
fn nobody_sees_a_console_when_it_starts_at_sign_in() {
    let stage = Stage::new("");
    stage.open("app", 1);
    let options = Options {
        config: Some(stage.config_path().to_owned()),
        without_keys: true,
        ..Options::default()
    };
    // The command is about the program that asks for it, and here that is a test.
    let own = std::env::current_exe().unwrap().display().to_string();
    let command = win32::autostart_command(&options).unwrap();
    assert!(command.contains(&own));
    stage.sign_in(&command.replace(&own, env!("CARGO_BIN_EXE_aura-win")));
    until("aura-win answers", || {
        assert!(!stage.has_console_window(), "there is a console");
        win32::ask("state").is_ok()
    });
    until("it is a tile", || {
        assert!(!stage.has_console_window(), "there is a console");
        is_close(stage.frame("app 0"), whole(&stage))
    });
    win32::ask("do quit").unwrap();
    until("nobody answers", || win32::ask("state").is_err());

    // Other programs do get one, so this would have seen it.
    stage.sign_in("cmd.exe /D /K");
    until("there is a console", || stage.has_console_window());
}
