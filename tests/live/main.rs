//! aura-win with real windows of real programs, on desktops that nobody sees. So nothing
//! here touches the windows of whoever runs this.
//!
//! What cannot be tested this way: Windows gives neither the focus nor any keys to a
//! desktop that is not on the screen. Keys that a program registers there are taken from
//! everybody all the same, so aura-win runs without any.
#![cfg(windows)]

mod autostart;
mod bars;
mod busy;
mod floating;
mod glide;
mod guide;
mod minimise;
mod mouse;
mod overview;
mod program;
mod slide;
mod stage;
mod status;
mod tabs;

use std::fs::File;
use std::io::Read;
use std::os::windows::io::OwnedHandle;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use aura_win::geom::{Rect, vec2};
use aura_win::manager::Os;
use stage::{Stage, is_close, until, wait};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE,
};

/// Not a test, but the program whose windows the others use.
#[test]
#[ignore = "the other tests start this"]
fn another_program() {
    if let Ok(count) = std::env::var(program::WINDOWS) {
        program::run(count.parse().unwrap());
    }
    if let Ok(command) = std::env::var(program::COMMAND) {
        program::start(&command);
    }
}

/// The screen without bars and the margin.
fn whole(stage: &Stage) -> Rect {
    stage.usable().inset(10.0)
}

#[test]
fn windows_become_tiles_and_workspaces_take_turns() {
    let stage = Stage::with("", 3);
    let all = ["app 0", "app 1", "app 2"];
    until("they are tiles", || stage.is_settled(&all));
    let area: f64 = all.iter().map(|title| stage.frame(title).area()).sum();
    assert!(area > whole(&stage).area() * 0.95);

    stage.act("workspace 2");
    until("they are gone", || {
        all.iter().all(|title| !stage.is_on_screen(title))
    });
    // Nobody hides them, so the taskbar still knows them.
    assert!(all.iter().all(|title| stage.look(title).is_shown));
    stage.tell("app 0", program::OPEN, 3);
    until("there is a new one", || {
        stage.find("app 3").is_some() && stage.is_settled(&["app 3"])
    });
    assert!(is_close(stage.frame("app 3"), whole(&stage)));

    stage.act("workspace 1");
    until("they are back", || {
        all.iter().all(|title| stage.is_on_screen(title)) && stage.is_settled(&all)
    });
    assert!(!stage.is_on_screen("app 3"));
    // One of them comes along to the other workspace, and goes back again.
    stage.act("take-to 2");
    until("two of them stay behind", || {
        let left = all.iter().filter(|title| !stage.is_on_screen(title));
        left.count() == 2 && stage.is_on_screen("app 3") && stage.is_settled(&all)
    });
    stage.act("take-to 1");
    until("they are together again", || {
        all.iter().all(|title| stage.is_on_screen(title)) && stage.is_settled(&all)
    });
    assert!(!stage.is_on_screen("app 3"));
    stage.tell("app 1", program::CLOSE, 0);
    stage.tell("app 2", program::CLOSE, 0);
    until("the last one has all the room", || {
        is_close(stage.frame("app 0"), whole(&stage))
    });
}

#[test]
fn a_program_that_hangs_holds_up_nobody() {
    let stage = Stage::with("", 1);
    stage.open("slow", 1);
    let both = ["app 0", "slow 0"];
    until("they are tiles", || stage.is_settled(&both));
    stage.tell("slow 0", program::FREEZE, 7000);
    let start = Instant::now();
    wait(0.1);
    let mut longest: f64 = 0.0;
    while start.elapsed() < Duration::from_millis(6500) {
        for action in ["workspace 2", "workspace 1", "toggle-split", "focus left"] {
            longest = longest.max(stage.act(action));
        }
        wait(0.05);
    }
    println!("the longest answer took {:.1} ms", longest * 1e3);
    assert!(longest < 0.1, "{longest}");
    assert!(stage.is_settled(&["app 0"]));
    until("it goes on where it belongs", || stage.is_settled(&both));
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
fn everything_is_as_before_once_it_has_stopped() {
    let mut stage = Stage::new("");
    stage.open("app", 3);
    let titles = ["app 0", "app 1", "app 2"];
    stage.tell("app 1", program::SHOW, SW_MAXIMIZE as usize);
    let screen = stage.usable();
    until("it is maximised", || {
        let look = stage.look("app 1");
        // Windows calls it that a moment before it gets any larger.
        look.is_maximised && look.outer.w >= screen.w
    });
    let before = titles.map(|title| stage.look(title));
    stage.start();
    until("they are tiles", || stage.is_settled(&titles));
    stage.act("workspace 2");
    until("one is out of sight", || !stage.is_on_screen("app 2"));
    stage.tell("app 2", program::SHOW, SW_MINIMIZE as usize);
    until("it is minimised", || stage.look("app 2").is_minimised);
    wait(0.3);
    stage.act("quit");
    until("they are back", || {
        let is_back = |i: usize| is_close(stage.look(titles[i]).outer, before[i].outer);
        is_back(0) && is_back(1) && stage.look("app 1").is_maximised
    });
    wait(0.5);
    stage.tell("app 2", program::SHOW, SW_RESTORE as usize);
    until("the minimised one is as well", || {
        is_close(stage.look("app 2").outer, before[2].outer)
    });
}

#[test]
fn a_flood_of_windows_does_not_drown_it() {
    let stage = Stage::with("", 2);
    stage.open("flood", 1);
    let all = ["app 0", "app 1", "flood 0"];
    until("they are tiles", || stage.is_settled(&all));
    let (before, start) = (stage.usage(), Instant::now());
    // Each of them makes several events, and Windows forgets those beyond 10,000.
    stage.tell("flood 0", program::FLOOD, 5_000);
    let mut longest: f64 = 0.0;
    while stage.find(program::FLOODED).is_none() {
        assert!(start.elapsed() < Duration::from_secs(60));
        for action in ["workspace 2", "workspace 1"] {
            longest = longest.max(stage.act(action));
        }
        wait(0.05);
    }
    let seconds = start.elapsed().as_secs_f64();
    let busy = (stage.usage().busy - before.busy) / seconds;
    println!("the longest answer took {:.1} ms", longest * 1e3);
    println!("it was busy for {:.1} % of {seconds:.1} s", busy * 100.0);
    assert!(longest < 0.25, "{longest}");
    let all = ["app 0", "app 1", program::FLOODED];
    until("they are where they belong", || stage.is_settled(&all));
    let windows = || stage.state()["windows"].as_array().unwrap().len();
    until("only those are left", || windows() == 3);
}

#[test]
fn nothing_piles_up() {
    // They still glide, but nobody waits long for them.
    let stage = Stage::with("[layout]\nglide-time = 10", 2);
    let round = |number: usize| {
        stage.tell("app 0", program::OPEN, number);
        let title = format!("app {number}");
        until("it is a tile", || {
            stage.find(&title).is_some() && stage.is_settled(&[&title])
        });
        stage.act("workspace 2");
        stage.act("workspace 1");
        stage.tell(&title, program::CLOSE, 0);
        until("it is gone", || stage.find(&title).is_none());
    };
    (10..60).for_each(round);
    wait(1.5);
    let before = stage.usage();
    (60..260).for_each(round);
    // What belongs to a window that has closed only goes once nothing moves any more.
    until("nothing is left", || stage.has_no_more_than(&before));
    wait(0.5);
    let after = stage.usage();
    println!("before 200 windows: {before:?}\nafterwards:         {after:?}");
    assert!(after.user_objects <= before.user_objects + 2);
    assert!(after.gdi_objects <= before.gdi_objects + 2);
    assert!(after.handles <= before.handles + 5);
    assert!(after.kilobytes <= before.kilobytes + 1024);
    assert_eq!(stage.state()["windows"].as_array().unwrap().len(), 2);
}

#[test]
fn it_costs_next_to_nothing_while_nothing_happens() {
    let stage = Stage::with("", 30);
    until("they are tiles", || {
        stage.state()["windows"].as_array().unwrap().len() == 30
    });
    wait(6.0);
    let before = stage.usage();
    wait(10.0);
    let busy = (stage.usage().busy - before.busy) / 10.0;
    println!("it was busy for {:.2} % of the time", busy * 100.0);
    assert!(busy < 0.01, "{busy}");
}

#[test]
fn windows_can_be_hidden_minimised_and_maximised() {
    let stage = Stage::with("", 2);
    let both = ["app 0", "app 1"];
    until("they are tiles", || stage.is_settled(&both));
    let half = stage.frame("app 1");
    for (away, back) in [(SW_HIDE, SW_SHOWNOACTIVATE), (SW_MINIMIZE, SW_RESTORE)] {
        stage.tell("app 1", program::SHOW, away as usize);
        until("the other one has all the room", || {
            is_close(stage.frame("app 0"), whole(&stage))
        });
        stage.tell("app 1", program::SHOW, back as usize);
        until("they share it again", || stage.is_settled(&both));
        assert_eq!(stage.frame("app 1").area().round(), half.area().round());
    }
    // It has to have been there for a while, or it only restores how it was last time.
    wait(2.5);
    stage.tell("app 1", program::PROUD, 0);
    stage.tell("app 1", program::SHOW, SW_MAXIMIZE as usize);
    until("it is maximised", || stage.look("app 1").is_maximised);
    wait(1.5);
    let large = stage.look("app 1");
    assert!(large.is_maximised);
    // Windows does not know of the bar at the top. The other edges are outside of what one sees.
    let usable = stage.usable();
    let (min, max) = (large.outer.min(), large.outer.max());
    let edges = [
        usable.x - min.x,
        max.x - usable.max().x,
        max.y - usable.max().y,
    ];
    assert!(
        edges.iter().all(|edge| (1.0..=8.0).contains(edge)),
        "{edges:?}"
    );
    assert_eq!(min.y, usable.y);
    stage.act("workspace 2");
    until("it is out of sight", || !stage.is_on_screen("app 1"));
    stage.act("workspace 1");
    until("it is back", || stage.look("app 1") == large);
    stage.tell("app 1", program::SHOW, SW_RESTORE as usize);
    until("they share the room again", || stage.is_settled(&both));
    assert!(!stage.look("app 1").is_maximised);
}

/// Windows makes one larger that was moved while it was maximised before.
#[test]
fn a_window_is_as_large_when_it_is_maximised_again() {
    let mut stage = Stage::new("");
    stage.open("app", 1);
    stage.start();
    until("it is a tile", || stage.is_settled(&["app 0"]));
    wait(2.5);
    let screen = stage.os.monitors()[0].usable;
    for _ in 0..3 {
        stage.tell("app 0", program::SHOW, SW_MAXIMIZE as usize);
        until(
            "it is below the bar, and not much larger than the screen",
            || {
                let look = stage.look("app 0");
                let edge = look.outer.max() - screen.max();
                let is_right = (0.0..=16.0).contains(&edge.x) && edge.x == edge.y;
                look.is_maximised && is_right && look.outer.y == stage.usable().y
            },
        );
        stage.tell("app 0", program::SHOW, SW_RESTORE as usize);
        until("it is a tile again", || stage.is_settled(&["app 0"]));
    }
}

/// While aura-win runs, a maximised window makes room for the bar. That is gone afterwards.
#[test]
fn a_maximised_window_has_the_whole_screen_again_once_it_has_stopped() {
    let mut stage = Stage::new("");
    stage.open("app", 1);
    stage.tell("app 0", program::SHOW, SW_MAXIMIZE as usize);
    let screen = stage.os.monitors()[0].usable;
    until("it is maximised", || stage.look("app 0").outer.w > screen.w);
    let before = stage.look("app 0").outer;
    stage.start();
    until("it is a tile", || stage.is_settled(&["app 0"]));
    wait(2.5);
    stage.tell("app 0", program::SHOW, SW_MAXIMIZE as usize);
    until("it is below the bar", || {
        let look = stage.look("app 0");
        look.is_maximised && look.outer.y == stage.usable().y
    });
    stage.act("quit");
    until("it is where it was", || {
        let look = stage.look("app 0");
        look.is_maximised && is_close(look.outer, before)
    });
}

/// Windows remembers where a maximised window was moved, and has it begin there the next time.
#[test]
fn a_window_can_be_maximised_once_aura_win_has_stopped() {
    for state in ["on the screen", "out of sight", "minimised"] {
        let mut stage = Stage::new("");
        stage.open("app", 1);
        let before = stage.look("app 0").outer;
        stage.start();
        until("it is a tile", || stage.is_settled(&["app 0"]));
        wait(2.5);
        let maximise = || stage.tell("app 0", program::SHOW, SW_MAXIMIZE as usize);
        maximise();
        until("it is below the bar", || {
            stage.look("app 0").outer.y == stage.usable().y
        });
        match state {
            "out of sight" => stage.act("workspace 2"),
            "minimised" => stage.act("minimise"),
            _ => 0.0,
        };
        wait(0.5);
        stage.act("quit");
        wait(0.5);
        if state == "minimised" {
            stage.tell("app 0", program::SHOW, SW_RESTORE as usize);
        }
        until("it is where it was", || {
            is_close(stage.look("app 0").outer, before)
        });
        wait(0.2);
        maximise();
        let screen = stage.os.monitors()[0].usable;
        until(&format!("it fills the screen after it was {state}"), || {
            let outer = stage.look("app 0").outer;
            let off = (outer.center() - screen.center()).length();
            outer.x < screen.x && outer.w > screen.w && off < 2.0
        });
    }
}

#[test]
fn a_dialog_floats_and_goes_with_its_window() {
    let stage = Stage::with("", 1);
    stage.tell("app 0", program::DIALOG, 7);
    until("there is a dialog", || {
        stage.find("app 7").is_some() && stage.is_settled(&["app 0", "app 7"])
    });
    assert!(is_close(stage.frame("app 0"), whole(&stage)));
    let place = stage.frame("app 7");
    assert!(place.w < 610.0);
    stage.act("workspace 2");
    until("both are gone", || {
        !stage.is_on_screen("app 0") && !stage.is_on_screen("app 7")
    });
    stage.act("workspace 1");
    until("both are back", || stage.is_settled(&["app 0", "app 7"]));
    assert!(is_close(stage.frame("app 7"), place));
}

#[test]
fn a_window_without_a_title_bar_is_a_tile_as_well() {
    let mut stage = Stage::new("");
    stage.open("app", 2);
    stage.tell("app 0", program::BARE, 0);
    until("it has no title bar", || !stage.look("app 0").has_caption);
    stage.start();
    until("both are tiles", || stage.is_settled(&["app 0", "app 1"]));
    stage.tell("app 1", program::BARE, 0);
    until("this has none either", || !stage.look("app 1").has_caption);
    wait(1.2);
    assert!(stage.is_settled(&["app 0", "app 1"]));
    let area = stage.frame("app 0").area() + stage.frame("app 1").area();
    assert!(area > whole(&stage).area() * 0.95);
}

#[test]
fn there_is_only_one_on_a_desktop() {
    let stage = Stage::with("", 1);
    let second = stage.launch();
    assert!(stage.has_ended(second));
    until("the first one goes on", || stage.is_settled(&["app 0"]));
}

#[test]
fn a_new_configuration_counts_and_a_broken_one_does_not() {
    let stage = Stage::with("[layout]\nmargin = 0", 1);
    let usable = stage.usable();
    until("there is no margin", || {
        is_close(stage.frame("app 0"), usable)
    });
    stage.rewrite_config("[layout]\nmargin = \"wide\"");
    let mistake = aura_win::win32::ask("do reload").unwrap_err().to_string();
    assert!(mistake.contains("line 2"), "{mistake}");
    stage.rewrite_config("[layout]\nmargin = 40");
    stage.act("reload");
    let smaller = usable.inset(40.0);
    until("there is a margin", || {
        is_close(stage.frame("app 0"), smaller)
    });
    let has_all_keys = || stage.state()["windows"][0]["has_all_keys"] == true;
    assert!(!has_all_keys());
    stage.rewrite_config("[[rule]]\nclass = \"AuraWinTest\"\nall-keys = true");
    stage.act("reload");
    assert!(has_all_keys());
    let mistake = aura_win::win32::ask("do fly").unwrap_err().to_string();
    assert!(mistake.contains("not an action"), "{mistake}");
    let mistake = aura_win::win32::ask("do take-keys")
        .unwrap_err()
        .to_string();
    assert!(mistake.contains("no keys"), "{mistake}");
}

#[test]
fn it_starts_and_stops_in_the_background() {
    let stage = Stage::new("[layout]\nmargin = \"wide\"");
    stage.open("app", 1);
    let before = stage.look("app 0").outer;
    let start = stage.command(&format!("start --no-keys --config \"{}\"", stage.config()));
    assert!(stage.has_ended(start));
    // The configuration is broken, so it goes by the usual one until somebody repairs it.
    until("it is a tile", || {
        is_close(stage.frame("app 0"), whole(&stage))
    });
    let log = stage.folder().join("aura-win").join("aura-win.log");
    let log = std::fs::read_to_string(log).unwrap();
    assert!(log.contains("line 2"), "{log}");
    stage.rewrite_config("[layout]\nmargin = 40");
    assert!(stage.has_ended(stage.command("do reload")));
    let usable = stage.usable();
    until("there is a margin", || {
        is_close(stage.frame("app 0"), usable.inset(40.0))
    });
    assert!(stage.has_ended(stage.command("stop")));
    until("it is where it was", || {
        is_close(stage.look("app 0").outer, before)
    });
    until("nobody answers", || aura_win::win32::ask("state").is_err());
}

#[test]
fn whoever_reads_what_start_says_does_not_wait_forever() {
    let stage = Stage::new("");
    let (mut reader, writer) = std::io::pipe().unwrap();
    let writer = File::from(OwnedHandle::from(writer));
    let args = format!("start --no-keys --config \"{}\"", stage.config());
    let start = stage.command_with(&args, Some(&writer));
    drop(writer);
    assert!(stage.has_ended(start));
    let (sender, is_over) = channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        sender.send(reader.read_to_string(&mut text).map(|_| text))
    });
    // It ends once nobody can write to it any more.
    let text = is_over.recv_timeout(Duration::from_secs(5));
    assert_eq!(text.expect("the output ends").unwrap(), "");
}

#[test]
fn a_window_gets_the_width_that_it_needs() {
    let both = ["app 0", "app 1"];
    for (shares, wide) in [([0.7, 0.0], "app 0"), ([0.0, 0.7], "app 1")] {
        let stage = Stage::new_with_least(&shares);
        until("it has more than half", || {
            stage.frame(wide).w > whole(&stage).w * 0.65 && stage.is_settled(&both)
        });
        assert!(!stage.frame("app 0").overlaps(stage.frame("app 1")));
        // It can get smaller after all, and somebody takes it out and puts it back.
        stage.tell(wide, program::LEAST, 0);
        let state = stage.state();
        let mut windows = state["windows"].as_array().unwrap().iter();
        let id = &windows.find(|w| w["title"] == wide).unwrap()["id"];
        stage.act(&format!("show-window {id}"));
        stage.act("toggle-floating");
        stage.act("toggle-floating");
        until("they have as much as each other", || {
            let [a, b] = both.map(|title| stage.frame(title).area());
            (a - b).abs() < 0.02 * a && stage.is_settled(&both)
        });
    }
}

#[test]
fn a_window_without_enough_room_floats_until_there_is() {
    let stage = Stage::new_with_least(&[0.6, 0.7]);
    let is_out = |title: &str| {
        let state = stage.state();
        let mut windows = state["windows"].as_array().unwrap().iter();
        windows.any(|w| w["title"] == title && w["is_out_of_room"] == true)
    };
    until("there is no room for the larger one", || {
        is_out("app 1") && stage.is_settled(&["app 0", "app 1"])
    });
    assert!(is_close(stage.frame("app 0"), whole(&stage)));
    stage.tell("app 0", program::CLOSE, 0);
    until("there is room", || {
        is_close(stage.frame("app 1"), whole(&stage))
    });
    assert!(!is_out("app 1"));
}

#[test]
fn a_program_that_was_only_busy_gets_no_more_room() {
    let stage = Stage::with("", 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    stage.tell("app 0", program::FREEZE, 3000);
    stage.open("other", 1);
    wait(2.5);
    assert!(is_close(stage.frame("app 0"), whole(&stage)));
    let both = ["app 0", "other 0"];
    until("both have as much", || {
        let [a, b] = both.map(|title| stage.frame(title).w);
        (a - b).abs() < 3.0 && stage.is_settled(&both)
    });
}

/// This is how windows come back that Windows itself has minimised, as it does when a monitor
/// is gone. No monitor can come or go here.
#[test]
fn minimised_windows_come_back_to_where_they_are_sent() {
    let mut stage = Stage::new("");
    stage.open("app", 3);
    let [maximised, tile, parked] = ["app 0", "app 1", "app 2"];
    stage.tell(maximised, program::SHOW, SW_MAXIMIZE as usize);
    // Windows says so a moment before it is as large as the screen.
    let whole = stage.usable();
    until("it is maximised", || {
        let look = stage.look(maximised);
        look.is_maximised && look.outer.w >= whole.w
    });
    let before = [maximised, tile, parked].map(|title| stage.look(title).outer);
    let slot = Rect::new(300.0, 200.0, 500.0, 400.0);
    for title in [maximised, tile, parked] {
        stage.tell(title, program::SHOW, SW_MINIMIZE as usize);
        until("it is minimised", || stage.look(title).is_minimised);
        let window = stage.window(title);
        stage.os.restore(window);
    }
    let windows = [tile, parked].map(|title| stage.window(title));
    stage.os.place(windows[0], slot);
    stage.os.move_to(windows[1], vec2(0.0, 5000.0));
    until("they are back", || {
        [maximised, tile, parked]
            .iter()
            .all(|title| !stage.look(title).is_minimised)
    });
    wait(0.1);
    assert!(stage.look(maximised).is_maximised);
    assert_eq!(stage.look(maximised).outer, before[0]);
    assert_eq!(stage.look(tile).outer, slot);
    let corner = vec2(0.0, 5000.0);
    let expected = Rect::from_min_size(corner, before[2].size());
    assert_eq!(stage.look(parked).outer, expected);
}
