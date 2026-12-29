//! What a command of the user says in the bar at the top of the screen.

use crate::stage::{Stage, until};

/// Says something, and then goes on with another program.
fn command(word: &str) -> String {
    format!("status-command = 'echo {word}& ping -n 1000 127.0.0.1 >nul'\n")
}

impl Stage {
    fn status(&self) -> String {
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
    until("it goes on", || stage.processes() > before + 1);
    let most = stage.processes();
    for _ in 0..5 {
        stage.act("reload");
    }
    until("it has said that again", || stage.status() == "two");
    until("there is only one", || stage.processes() <= most);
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
