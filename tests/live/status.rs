//! What a command of the user says in the bar at the top of the screen.

use aura_win::manager::Os;

use crate::stage::{Stage, click, right_click, turn_wheel, until, wait};

/// Says something, and then goes on with another program.
fn command(word: &str) -> String {
    format!("status-command = 'echo {word}& ping -n 1000 127.0.0.1 >nul'\n")
}

/// The processes of such a command: the one that reads it, its console, and the other program.
const COMMAND: u32 = 3;

impl Stage {
    pub fn status(&self) -> String {
        self.state()["status"].as_str().unwrap().into()
    }
}

#[test]
fn a_bar_shows_what_a_command_says_as_long_as_somebody_wants_that() {
    let stage = Stage::with("", 1);
    assert_eq!(stage.status(), "");
    let before = stage.processes();
    for word in ["one", "two"] {
        stage.rewrite_config(&command(word));
        stage.act("reload");
        until("the command has said something", || stage.status() == word);
    }
    until("it goes on", || stage.processes() == before + COMMAND);
    for _ in 0..5 {
        stage.act("reload");
    }
    until("it has said that again", || stage.status() == "two");
    until("there is only one", || {
        stage.processes() == before + COMMAND
    });
    // Nobody could read it.
    stage.rewrite_config(&format!("{}[layout]\nbar-height = 0", command("three")));
    stage.act("reload");
    until("it is gone", || stage.processes() == before);
    until("so is what it has said", || stage.status().is_empty());
}

#[test]
fn a_command_ends_together_with_aura_win() {
    let mut stage = Stage::new(&command("here"));
    stage.open("app", 1);
    let before = stage.processes();
    stage.start();
    until("the command has said something", || {
        stage.status() == "here"
    });
    stage.act("quit");
    until("nothing is left of it", || stage.processes() == before);
    stage.start();
    until("it has said that again", || stage.status() == "here");
    stage.kill();
    until("a crash leaves nothing behind", || {
        stage.processes() == before
    });
}

/// Says what it has heard last, and something long next to it.
pub const LISTENER: &str = "powershell -NoProfile -Command \"$line = 'on'; while ($line) { \
    $line + [char]9 + 'word ' * 40; $line = [Console]::In.ReadLine() }\"";

#[test]
fn a_command_hears_what_the_mouse_does_with_its_text() {
    let stage = Stage::with(&format!("status-command = {LISTENER:?}"), 1);
    let has_heard = |what: &str| stage.status().split('\t').next() == Some(what);
    until("the command has said something", || has_heard("on"));
    // The bar may still show what was there before.
    wait(0.2);
    let bar = stage.screen_bars()[0];
    let place = stage.os.look(bar).unwrap().outer;
    let on_text = place.w - 400.0;
    click(bar, on_text);
    until("it has heard of the click", || has_heard("2 left"));
    right_click(bar, on_text);
    until("it has heard of that as well", || has_heard("2 right"));
    turn_wheel(bar, place.x + on_text, 1);
    until("it has heard of the wheel", || has_heard("2 up"));
    turn_wheel(bar, place.x + on_text, -1);
    until("it has heard that it turns back", || has_heard("2 down"));
    // Neither the clock nor the number of a workspace belongs to the command.
    right_click(bar, place.w - 40.0);
    right_click(bar, 14.0);
    turn_wheel(bar, place.x + 14.0, 1);
    wait(0.3);
    assert!(has_heard("2 down"));
}
