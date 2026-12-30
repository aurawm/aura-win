//! Going from the tiles to the windows that float, and back.

use super::*;

#[test]
fn a_key_goes_to_the_floating_windows_and_back() {
    let mut room = Room::new();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| room.open(name));
    for window in [c, d] {
        room.desktop().activate(window);
        room.wait(0.2);
        room.act("toggle-floating");
    }
    room.desktop().activate(a);
    room.wait(0.2);
    // Always the one that was used last.
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(d));
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    room.desktop().activate(b);
    room.wait(0.2);
    room.desktop().activate(c);
    room.wait(0.2);
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(b));
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(c));
    // It is in front of the other one, and the cursor has come along.
    let front = room.desktop().windows[0].handle;
    assert_eq!(front, c);
    let cursor = room.desktop().cursor;
    assert!(room.frame(c).contains(cursor), "{cursor:?}");
}

#[test]
fn it_stays_where_it_is_if_there_is_nothing_else() {
    let mut room = Room::new();
    room.act("focus floating");
    let a = room.open("a");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    room.act("toggle-floating");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    // Other workspaces do not count.
    room.act("workspace 2");
    let b = room.open("b");
    room.act("focus floating");
    assert_eq!(room.workspace(), 2);
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn a_floating_window_comes_in_front_of_a_fullscreen_one() {
    let mut room = Room::new();
    let [a, b, c] = ["a", "b", "c"].map(|name| room.open(name));
    room.act("toggle-floating");
    room.desktop().activate(a);
    room.wait(0.2);
    room.desktop().activate(b);
    room.wait(0.2);
    room.desktop().activate(a);
    room.wait(0.2);
    room.act("toggle-fullscreen");
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(c));
    assert_eq!(room.desktop().windows[0].handle, c);
    // Nobody could see the other tile.
    room.act("focus floating");
    assert_eq!(room.desktop().foreground, Some(a));
    assert_eq!(room.frame(a), WHOLE);
}

const VIDEO: &str = "[[rule]]\napp-id = \"video\"\nfloating = true\n";

impl Room {
    fn is_on_top(&self, window: Handle) -> bool {
        self.desktop().window(window).look.is_on_top
    }
}

#[test]
fn only_floating_windows_are_always_on_top() {
    let mut room = Room::with(VIDEO, |_| {});
    let [video, tile] = ["video", "tile"].map(|name| room.open(name));
    assert!(room.is_on_top(video) && !room.is_on_top(tile));
    // Some programs can be told to do that by themselves.
    room.desktop().window(tile).look.is_on_top = true;
    room.wait(0.5);
    assert!(room.is_on_top(video) && !room.is_on_top(tile));
    for is_floating in [true, false] {
        room.act("toggle-floating");
        assert_eq!(room.is_on_top(tile), is_floating);
    }
    // Windows itself takes care that no tile gets in front of it.
    room.desktop().requests.clear();
    room.desktop().activate(tile);
    assert_eq!(room.desktop().windows[0].handle, video);
    room.wait(0.5);
    assert!(room.desktop().requests.is_empty());
}

#[test]
fn a_program_that_hangs_for_long_still_has_its_window_on_top_afterwards() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("toggle-floating");
    // It does not have to go anywhere for this, only down and up again.
    room.act("overview");
    assert!(!room.is_on_top(a));
    room.desktop().window(a).mood = Mood::Hung;
    room.act("overview");
    room.wait(20.0);
    assert!(!room.is_on_top(a));
    // It does what it was asked, and then something else, before anybody looks.
    room.desktop().window(a).mood = Mood::Obedient;
    room.desktop().advance(FRAME);
    room.desktop().window(a).look.is_on_top = false;
    room.wait(5.0);
    assert!(room.is_on_top(a));
    assert!(room.requests_in(30.0).is_empty());
}

/// Other programs can still send commands meanwhile, but nobody sees what comes of them.
#[test]
fn a_window_is_on_top_after_the_screen_was_locked() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("toggle-floating");
    room.act("overview");
    assert!(!room.is_on_top(a));
    room.is_locked = true;
    room.act("overview");
    for _ in 0..30 {
        room.act("next-tab");
    }
    room.desktop().window(a).look.is_on_top = false;
    room.unlock();
    room.wait(5.0);
    assert!(room.is_on_top(a));
    assert!(room.requests_in(30.0).is_empty());
}

#[test]
fn a_floating_window_is_not_on_top_of_a_fullscreen_one_that_is_in_use() {
    let mut room = Room::with(VIDEO, |_| {});
    let [video, tile] = ["video", "tile"].map(|name| room.open(name));
    room.act("toggle-fullscreen");
    assert!(!room.is_on_top(video));
    assert_eq!(room.desktop().windows[0].handle, tile);
    room.act("focus floating");
    assert!(room.is_on_top(video));
    room.act("focus floating");
    assert!(!room.is_on_top(video));
    assert_eq!(room.desktop().windows[0].handle, tile);
    // A game may put itself on top while it fills the screen.
    room.desktop().window(tile).look.is_on_top = true;
    room.wait(1.0);
    assert!(room.is_on_top(tile));
    room.act("toggle-fullscreen");
    assert!(room.is_on_top(video) && !room.is_on_top(tile));
    assert!(room.requests_in(5.0).is_empty());
}

/// Whoever goes to another program with alt and tab would not see it.
#[test]
fn a_floating_window_that_fills_the_screen_is_only_on_top_if_it_wants_that_itself() {
    let mut room = Room::with(VIDEO, |_| {});
    let video = room.open("video");
    assert!(room.is_on_top(video));
    room.act("toggle-fullscreen");
    assert!(!room.is_on_top(video));
    room.desktop().window(video).look.is_on_top = true;
    room.wait(1.0);
    assert!(room.is_on_top(video));
    room.act("toggle-fullscreen");
    assert!(room.is_on_top(video));
    assert!(room.requests_in(5.0).is_empty());
}

/// It does not matter how long ago aura-win has put it on top, nor what has happened since.
#[test]
fn a_floating_window_that_fills_the_screen_does_not_stay_on_top() {
    for (glide_time, actions) in [
        (0, &["workspace 2", "workspace 1"][..]),
        (0, &["minimise", "restore"]),
        (200, &[]),
    ] {
        let mut config = without_bar(VIDEO);
        config.layout.glide_time = glide_time;
        let mut room = Room::with_config(config, |_| {});
        let video = room.open("video");
        room.wait(1.0);
        actions.iter().for_each(|action| room.act(action));
        room.wait(1.0);
        assert!(room.is_on_top(video));
        room.act("toggle-fullscreen");
        room.wait(1.0);
        assert!(!room.is_on_top(video), "{glide_time} ms, {actions:?}");
        assert!(room.requests_in(5.0).is_empty());
    }
}

/// It has to be there first, and only a look finds that it is.
#[test]
fn a_window_that_has_glided_is_on_top_soon_even_if_the_mouse_never_rests() {
    let mut config = without_bar("");
    config.layout.glide_time = 150;
    let mut room = Room::with_config(config, |_| {});
    room.open("a");
    let b = room.open("b");
    room.wait(1.0);
    room.has_events = false;
    let now = room.desktop().now;
    let action = "toggle-floating".parse().unwrap();
    room.manager.perform(&action, now).unwrap();
    let middle = room.frame(b).center();
    for step in 0..50 {
        room.desktop().cursor = middle + vec2(f64::from(step % 2), 0.0);
        let now = room.desktop().now;
        room.manager.point(now);
        room.wait(FRAME);
    }
    assert!(room.is_on_top(b));
}

/// The request to be on top may still wait for the program then.
#[test]
fn a_floating_window_that_fills_the_screen_at_once_does_not_end_up_on_top() {
    let mut room = Room::with(VIDEO, |_| {});
    let video = room.desktop().open("video");
    room.desktop().window(video).mood = Mood::Busy;
    room.wait(0.3);
    room.act("toggle-fullscreen");
    room.desktop().window(video).mood = Mood::Obedient;
    room.wait(3.0);
    assert!(!room.is_on_top(video));
}

#[test]
fn a_floating_window_is_not_on_top_of_a_game_that_is_left_alone() {
    let config = format!("{VIDEO}[[rule]]\napp-id = \"game\"\nignore = true");
    let mut room = Room::with(&config, |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let [video, tile] = ["video", "tile"].map(|name| room.open(name));
    let game = room.desktop().open("game");
    let screens = room.desktop().monitors.clone();
    room.desktop().window(game).set_frame(screens[1].area);
    room.wait(0.5);
    assert!(room.is_on_top(video), "it is on another screen");
    room.desktop().window(game).set_frame(screens[0].area);
    room.wait(0.5);
    assert!(!room.is_on_top(video));
    assert_eq!(room.desktop().windows[0].handle, game);
    // Whoever does something on the other screen still sees the game.
    room.desktop().foreground = Some(DESKTOP);
    room.wait(0.5);
    assert!(!room.is_on_top(video));
    room.desktop().activate(tile);
    room.wait(0.5);
    assert!(room.is_on_top(video));
    room.desktop().activate(game);
    room.wait(0.5);
    assert!(!room.is_on_top(video));
    room.desktop().close(game);
    room.wait(0.5);
    assert!(room.is_on_top(video));
    assert!(room.requests_in(5.0).is_empty());
}

/// When monitors change, Windows minimises some, and aura-win has them come back.
#[test]
fn a_window_that_is_about_to_come_back_takes_nothing_off_the_top() {
    let mut room = Room::with(VIDEO, |_| {});
    let [below, above] = ["video", "video"].map(|name| room.open(name));
    assert!(room.frame(below).overlaps(room.frame(above)));
    room.wait(10.0);
    room.lock();
    room.unlock();
    room.desktop().window(above).mood = Mood::Hung;
    room.desktop().change(above, |look| {
        (look.is_minimised, look.is_on_top) = (true, false);
    });
    for _ in 0..50 {
        room.wait(0.02);
        assert!(room.is_on_top(below));
    }
    assert!(room.manager.ids.contains_key(&above), "it is not given up");
    room.desktop().window(above).mood = Mood::Obedient;
    room.wait(3.0);
    assert!(room.is_on_top(above) && room.is_on_top(below));
}

/// One would see it twice: itself, and its picture on the way to its place.
#[test]
fn nothing_is_on_top_of_an_overview_that_goes_away() {
    let mut config = Config::parse(VIDEO).unwrap();
    config.layout.glide_time = 800;
    let mut room = Room::with_config(config, |_| {});
    let [video, _] = ["video", "tile"].map(|name| room.open(name));
    room.wait(1.0);
    assert!(room.is_on_top(video));
    // Only the time tells that it is over.
    room.has_events = false;
    room.act("overview");
    room.wait(1.0);
    assert!(!room.is_on_top(video));
    room.act("overview");
    let end = room.desktop().overview_leaves;
    let left = end - room.desktop().now;
    assert!(left > 0.3, "{left}");
    for _ in 1..(left / FRAME) as u32 {
        room.wait(FRAME);
        assert!(!room.is_on_top(video));
    }
    room.wait(0.1);
    assert!(room.is_on_top(video));
}

#[test]
fn nothing_is_on_top_of_the_overview() {
    let mut room = Room::with(VIDEO, |_| {});
    let [video, _] = ["video", "tile"].map(|name| room.open(name));
    room.act("overview");
    assert!(room.manager.shell.is_overview() && !room.is_on_top(video));
    room.act("overview");
    assert!(!room.manager.shell.is_overview() && room.is_on_top(video));
    assert!(room.requests_in(5.0).is_empty());
}
