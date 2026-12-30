//! Taking off the title bars that Windows draws, and putting them back.

use super::fake::EDGE;
use super::*;
use crate::config::FullscreenKind;

const SCREEN: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
const KEEP: &str = "title-bars = true";

impl Room {
    fn title_bar(&self, window: Handle) -> TitleBar {
        self.desktop().window(window).look.title_bar
    }

    fn reload(&mut self, config: &str) {
        self.manager.reconfigure(without_bar(config));
        self.wait(1.0);
    }

    fn kind(&self, window: Handle) -> Option<FullscreenKind> {
        self.manager
            .shell
            .fullscreen_kind(self.manager.ids[&window])
    }
}

/// How often a window was asked for each of these.
fn count(requests: &[String], what: &str, window: Handle) -> usize {
    let is_it = |it: &&String| it.starts_with(what) && it.ends_with(&format!("{window:?}"));
    requests.iter().filter(is_it).count()
}

#[test]
fn a_window_loses_its_title_bar_before_it_goes_to_its_place() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    let requests = room.requests_in(1.0);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    // Without edges nothing of it is out of sight, and it still is where it belongs.
    assert_eq!(room.desktop().window(a).look.outer, WHOLE);
    assert_eq!(room.frame(a), WHOLE);
    // It hears of either only once.
    assert_eq!(count(&requests, "TitleBar(false)", a), 1, "{requests:?}");
    assert_eq!(count(&requests, "Place", a), 1, "{requests:?}");
    assert_eq!(room.requests_in(60.0), [""; 0]);
}

#[test]
fn windows_keep_their_title_bar_if_their_user_wants_that() {
    let mut room = Room::with(KEEP, |_| {});
    let a = room.open("a");
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    assert_eq!(room.frame(a), WHOLE);
    assert!(room.requests_in(5.0).is_empty());
}

#[test]
fn a_rule_counts_more_than_the_setting() {
    for (setting, rule, expected) in [
        ("", "true", TitleBar::Shown),
        (KEEP, "false", TitleBar::TakenOff),
    ] {
        let rule = format!("{setting}\n[[rule]]\napp-id = \"a\"\ntitle-bar = {rule}");
        let mut room = Room::with(&rule, |_| {});
        let (a, b) = (room.open("a"), room.open("b"));
        assert_eq!(room.title_bar(a), expected);
        assert_ne!(room.title_bar(b), expected);
    }
}

/// What is in it is made for its size, and would not fill it any more.
#[test]
fn a_window_of_a_fixed_size_keeps_its_title_bar() {
    let rule = "[[rule]]\napp-id = \"b\"\ntitle-bar = false";
    let mut room = Room::with(rule, |_| {});
    let [a, b] = ["a", "b"].map(|name| {
        let window = room.desktop().open(name);
        room.desktop().window(window).look.can_resize = false;
        room.wait(0.5);
        window
    });
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    // Unless somebody says so.
    assert_eq!(room.title_bar(b), TitleBar::TakenOff);
}

#[test]
fn a_window_that_floats_is_as_large_as_before() {
    let mut room = Room::with("[[rule]]\napp-id = \"a\"\nfloating = true", |_| {});
    let a = room.desktop().open("a");
    let before = room.frame(a);
    room.wait(1.0);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), before);
    room.reload(&format!(
        "{KEEP}\n[[rule]]\napp-id = \"a\"\nfloating = true"
    ));
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    assert_eq!(room.frame(a), before);
}

#[test]
fn what_programs_draw_themselves_stays() {
    let mut room = Room::new();
    let a = room.desktop().open("browser");
    room.desktop().window(a).look.title_bar = TitleBar::None;
    let requests = room.requests_in(2.0);
    assert_eq!(count(&requests, "TitleBar", a), 0, "{requests:?}");
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_new_configuration_changes_windows_that_are_there() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    let before = [room.frame(a), room.frame(b)];
    for (config, expected) in [(KEEP, TitleBar::Shown), ("", TitleBar::TakenOff)] {
        room.reload(config);
        assert_eq!([room.title_bar(a), room.title_bar(b)], [expected; 2]);
        assert_eq!([room.frame(a), room.frame(b)], before);
        assert!(room.requests_in(5.0).is_empty());
    }
}

/// Also when there is more than the taskbar that takes room from it.
#[test]
fn a_maximised_window_without_a_title_bar_leaves_the_bars_in_sight() {
    let usable = Rect::new(60.0, 0.0, 1860.0, 1040.0);
    let mut room = Room::with("", |desktop| desktop.monitors[0].usable = usable);
    let a = room.open("a");
    room.wait(3.0);
    let before = room.frame(a);
    room.desktop().maximise(a);
    assert_eq!(room.frame(a), SCREEN);
    room.wait(0.5);
    assert_eq!(room.frame(a), usable);
    assert_eq!(room.kind(a), Some(FullscreenKind::Pseudo));
    // How large it is goes by its edges, so those stay as they are for now.
    room.reload(KEEP);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), usable);
    room.desktop().window(a).look.is_maximised = false;
    room.wait(1.0);
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    assert_eq!(room.frame(a), before);
}

/// Most programs take off everything then, and make a new frame afterwards.
#[test]
fn a_program_can_still_fill_the_screen() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().activate(a);
    room.wait(0.2);
    let before = [room.frame(a), room.frame(b)];
    let usual = room.desktop().window(a).look.clone();
    {
        let mut desktop = room.desktop();
        let look = &mut desktop.window(a).look;
        (look.has_caption, look.can_resize) = (false, false);
        look.title_bar = TitleBar::None;
        desktop.window(a).set_frame(SCREEN);
    }
    room.wait(1.0);
    assert_eq!(room.frame(a), SCREEN);
    assert_eq!(room.kind(a), Some(FullscreenKind::Real));
    room.desktop().window(a).look = Look {
        title_bar: TitleBar::Shown,
        ..usual
    };
    room.wait(1.0);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!([room.frame(a), room.frame(b)], before);
}

/// Some only take off what aura-win has taken off already, so nothing but its place says so.
#[test]
fn a_program_can_fill_the_screen_with_nothing_left_to_take_off() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().activate(a);
    room.wait(0.2);
    let before = [room.frame(a), room.frame(b)];
    room.desktop().window(a).set_frame(SCREEN);
    room.wait(1.0);
    assert_eq!(room.frame(a), SCREEN);
    assert_eq!(room.kind(a), Some(FullscreenKind::Real));
    // It still does after a look at another workspace.
    room.act("workspace 2");
    room.act("workspace 1");
    room.wait(1.0);
    assert_eq!(room.frame(a), SCREEN);
    assert_eq!(room.kind(a), Some(FullscreenKind::Real));
    room.desktop().window(a).set_frame(before[0]);
    room.wait(1.0);
    assert_eq!([room.frame(a), room.frame(b)], before);
    assert_eq!(room.kind(a), None);
}

#[test]
fn a_tile_that_has_the_whole_screen_does_not_count_as_a_video() {
    let mut room = Room::with("[layout]\nmargin = 0", |desktop| {
        desktop.monitors[0].usable = SCREEN;
    });
    let a = room.open("a");
    room.wait(2.0);
    assert_eq!(room.frame(a), SCREEN);
    assert_eq!(room.kind(a), None);
}

#[test]
fn a_program_that_puts_its_title_bar_back_loses_it_again() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().window(a).set_title_bar(true);
    assert_ne!(room.frame(a), WHOLE);
    room.wait(0.5);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_program_that_insists_on_its_title_bar_keeps_it() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    room.desktop().window(a).mood = Mood::Formal;
    room.wait(0.5);
    // Nobody waits for that forever.
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    room.wait(20.0);
    assert!(room.requests_in(60.0).is_empty());
}

#[test]
fn nobody_keeps_looking_at_a_program_that_hangs() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    room.desktop().window(a).mood = Mood::Hung;
    room.wait(0.1);
    let requests = room.requests_in(10.0);
    assert!(requests.is_empty(), "{requests:?}");
    let now = room.desktop().now;
    assert!(room.manager.due().is_none_or(|due| due > now));
    room.desktop().window(a).mood = Mood::Obedient;
    room.wait(1.5);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_slow_program_ends_up_without_a_title_bar_as_well() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    room.desktop().window(a).mood = Mood::Slow(0.7);
    room.wait(10.0);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.requests_in(30.0), [""; 0]);
}

/// The note on it says that it has one, so nobody mistakes it for a menu.
#[test]
fn an_aura_win_that_starts_later_knows_a_window_without_its_title_bar() {
    let mut before = None;
    let mut room = Room::with("", |desktop| {
        let a = desktop.open("a");
        desktop.window(a).set_title_bar(false);
        before = Some(a);
    });
    let a = before.unwrap();
    assert_eq!(room.frame(a), WHOLE);
    room.reload(KEEP);
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    let outer = room.desktop().window(a).look.outer;
    assert_eq!(outer.w, WHOLE.w + 2.0 * EDGE);
}

/// It still has to go out of sight, even if it only hears of that later.
#[test]
fn a_program_that_hangs_is_asked_to_go_all_the_same() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    room.desktop().window(a).mood = Mood::Hung;
    room.wait(1.0);
    room.desktop().requests.clear();
    room.act("workspace 2");
    let requests = room.desktop().requests.clone();
    assert_eq!(count(&requests, "Move", a), 1, "{requests:?}");
}

#[test]
fn a_video_that_ends_where_nobody_sees_it_is_a_tile_again() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.desktop().activate(a);
    room.wait(0.2);
    let before = [room.frame(a), room.frame(b)];
    room.desktop().window(a).set_frame(SCREEN);
    room.wait(1.0);
    room.act("workspace 2");
    room.desktop().window(a).set_frame(before[0]);
    room.wait(1.0);
    assert!(!room.is_on_screen(a));
    room.act("workspace 1");
    room.wait(1.0);
    assert_eq!(room.kind(a), None);
    assert_eq!([room.frame(a), room.frame(b)], before);
}

/// Its program remembers what the window was like before, and that was without a title bar.
#[test]
fn a_window_that_fills_the_screen_only_gets_its_title_bar_back_afterwards() {
    let mut room = Room::new();
    let a = room.open("a");
    room.open("b");
    room.desktop().activate(a);
    room.wait(0.2);
    let before = room.frame(a);
    room.desktop().window(a).set_frame(SCREEN);
    room.wait(1.0);
    room.reload(KEEP);
    assert_eq!(room.title_bar(a), TitleBar::TakenOff);
    assert_eq!(room.frame(a), SCREEN);
    room.desktop().window(a).set_frame(before);
    room.wait(1.0);
    assert_eq!(room.title_bar(a), TitleBar::Shown);
    assert_eq!(room.frame(a), before);
}
