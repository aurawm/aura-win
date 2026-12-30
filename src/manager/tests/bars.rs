//! The bar at the top of each screen.

use std::ops::RangeInclusive;

use super::*;

const HEIGHT: f64 = 26.0;
/// All of the room below the bar.
const BELOW_BAR: Rect = Rect::new(10.0, 10.0 + HEIGHT, 1900.0, 1020.0 - HEIGHT);

impl Room {
    /// The numbers and the title in each bar. The workspace that is shown is in brackets, and a
    /// star says that the user is there.
    fn screen_bars(&self) -> Vec<String> {
        let number = |workspace: &WorkspaceMark| match workspace.is_shown {
            true => format!("[{}]", workspace.number),
            false => workspace.number.to_string(),
        };
        let bar = |bar: &ScreenBar| {
            let numbers: Vec<_> = bar.workspaces.iter().map(number).collect();
            let star = if bar.is_active { "*" } else { "" };
            format!("{star}{} {}", numbers.join(" "), bar.title)
        };
        self.desktop().bars.of_screens.iter().map(bar).collect()
    }

    fn open_titled(&mut self, title: &str) -> Handle {
        let window = self.open(title);
        self.desktop().window(window).names.title = title.into();
        window
    }

    fn click_workspace(&mut self, number: usize) {
        let now = self.desktop().now;
        self.manager.show_workspace(number, now);
        self.wait(0.3);
    }
}

fn with_two_screens() -> Room {
    Room::with_bar("", |desktop| desktop.monitors.push(monitor("B", 1920.0)))
}

#[test]
fn a_bar_says_where_one_is_and_leaves_the_rest_to_the_windows() {
    let mut room = Room::with_bar("", |_| {});
    assert_eq!(room.screen_bars(), ["*[1] "]);
    let a = room.open_titled("a");
    room.wait(1.1);
    assert_eq!(room.screen_bars(), ["*[1] a"]);
    let place = room.desktop().bars.of_screens[0].place;
    assert_eq!(place, Rect::new(0.0, 0.0, 1920.0, HEIGHT));
    assert_eq!(room.frame(a), BELOW_BAR);
    // Only those with windows are worth a visit.
    room.act("workspace 3");
    assert_eq!(room.screen_bars(), ["*1 [3] "]);
    room.open_titled("b");
    room.wait(1.1);
    assert_eq!(room.screen_bars(), ["*1 [3] b"]);
    room.act("workspace 1");
    assert_eq!(room.screen_bars(), ["*[1] 3 a"]);
}

#[test]
fn a_click_on_a_number_shows_that_workspace() {
    let mut room = Room::with_bar("", |_| {});
    let a = room.open_titled("a");
    room.act("workspace 2");
    let cursor = vec2(15.0, 13.0);
    room.desktop().cursor = cursor;
    room.click_workspace(1);
    assert!(room.is_on_screen(a));
    assert_eq!(room.desktop().foreground, Some(a));
    // The hand is on the mouse already.
    assert_eq!(room.desktop().cursor, cursor);
    room.click_workspace(4);
    assert!(!room.is_on_screen(a));
    for nonsense in [0, 11, usize::MAX] {
        room.click_workspace(nonsense);
    }
    assert_eq!(room.screen_bars(), ["*1 [4] "]);
}

#[test]
fn every_screen_has_a_bar_with_its_own_workspaces() {
    let mut room = with_two_screens();
    assert_eq!(room.screen_bars(), ["*[1] ", "[2] "]);
    room.act("workspace 2");
    room.open_titled("b");
    room.wait(1.1);
    assert_eq!(room.screen_bars(), ["[1] ", "*[2] b"]);
    room.act("workspace 5");
    assert_eq!(room.screen_bars(), ["[1] ", "*2 [5] "]);
    // It belongs to the other screen, so that is where it comes up.
    room.click_workspace(1);
    assert_eq!(room.screen_bars(), ["*[1] ", "2 [5] "]);
    room.click_workspace(2);
    assert_eq!(room.screen_bars(), ["[1] ", "*[2] b"]);
    let bars = room.desktop().bars.of_screens.clone();
    assert!(bars.iter().map(|bar| bar.place.x).eq([0.0, 1920.0]));
}

#[test]
fn a_bar_makes_way_for_the_taskbar() {
    let mut room = Room::with_bar("", |_| {});
    let a = room.open("a");
    room.desktop().monitors[0].usable = Rect::new(0.0, 40.0, 1920.0, 1040.0);
    room.wait(1.5);
    let place = room.desktop().bars.of_screens[0].place;
    assert_eq!(place, Rect::new(0.0, 40.0, 1920.0, HEIGHT));
    assert_eq!(room.frame(a).y, 40.0 + HEIGHT + 10.0);
}

/// Windows makes it as large as if there were no bar.
#[test]
fn a_window_that_somebody_maximises_leaves_the_bar_in_sight() {
    leaves_the_bar_in_sight("title-bars = true", 1.0..=8.0);
    // It has no edges that could be out of sight.
    leaves_the_bar_in_sight("", 0.0..=0.0);
}

fn leaves_the_bar_in_sight(config: &str, hidden: RangeInclusive<f64>) {
    let mut room = Room::with_bar(config, |_| {});
    let a = room.open("a");
    room.wait(3.0);
    let is_there = |room: &Room, usable: Rect| {
        let look = room.desktop().window(a).look.clone();
        // Nobody sees its edges at the sides and at the bottom. That at the top would hide some of
        // the bar.
        let (min, max) = (look.outer.min(), look.outer.max());
        let edges = [
            usable.x - min.x,
            max.x - usable.max().x,
            max.y - usable.max().y,
        ];
        let is_right = edges.iter().all(|edge| hidden.contains(edge));
        look.is_maximised && is_right && min.y == usable.y + HEIGHT
    };
    let usable = room.desktop().monitors[0].usable;
    room.desktop().maximise(a);
    room.wait(0.5);
    assert!(is_there(&room, usable), "{:?}", room.frame(a));
    assert!(room.requests_in(5.0).is_empty());
    room.act("workspace 2");
    room.act("workspace 1");
    assert!(is_there(&room, usable), "{:?}", room.frame(a));

    // The same again.
    room.desktop().window(a).look.is_maximised = false;
    room.wait(0.5);
    assert_eq!(room.frame(a), BELOW_BAR);
    room.desktop().maximise(a);
    room.wait(0.5);
    assert!(is_there(&room, usable), "{:?}", room.frame(a));

    // The screen gets smaller, and Windows has it fill that.
    let small = Rect::new(0.0, 0.0, 1280.0, 680.0);
    room.desktop().monitors[0].area = Rect::new(0.0, 0.0, 1280.0, 720.0);
    room.desktop().monitors[0].usable = small;
    room.desktop().maximise(a);
    room.wait(6.0);
    assert!(is_there(&room, small), "{:?}", room.frame(a));

    room.manager.reconfigure(without_bar(config));
    room.wait(0.5);
    assert_eq!(room.frame(a), small);
}

#[test]
fn a_bar_can_be_at_the_bottom() {
    let config = "[bar]\nposition = \"bottom\"";
    let mut room = Room::with_bar(config, |_| {});
    let a = room.open("a");
    let usable = room.desktop().monitors[0].usable;
    let place = |room: &Room| room.desktop().bars.of_screens[0].place;
    let bottom = Rect::new(0.0, usable.h - HEIGHT, 1920.0, HEIGHT);
    assert_eq!(place(&room), bottom);
    let above = BELOW_BAR.translated(vec2(0.0, -HEIGHT));
    assert_eq!(room.frame(a), above);

    // Until then aura-win takes that back, because programs do it by themselves.
    room.wait(3.0);
    room.desktop().maximise(a);
    room.wait(1.0);
    let look = room.desktop().window(a).look.clone();
    assert!(look.is_maximised);
    assert_eq!(look.outer.max().y, bottom.y);
    assert!(room.requests_in(5.0).is_empty());

    room.manager.reconfigure(Config::default());
    room.wait(0.5);
    assert_eq!(place(&room).y, 0.0);
}

impl Room {
    /// The windows that each bar has an icon for.
    fn icons(&self) -> Vec<Vec<Handle>> {
        let bars = self.desktop().bars.of_screens.clone();
        bars.into_iter().map(|bar| bar.windows).collect()
    }

    fn click_icon(&mut self, window: Handle) {
        let now = self.desktop().now;
        self.manager.click_icon(window, now);
        self.wait(0.5);
    }
}

#[test]
fn every_window_has_an_icon_on_its_screen() {
    let mut room = with_two_screens();
    let (a, b) = (room.open("a"), room.open("b"));
    assert_eq!(room.icons(), [vec![a, b], vec![]]);
    room.act("workspace 2");
    let c = room.open("c");
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![a, b], vec![c]]);
    let focused = |room: &Room| {
        let bars = room.desktop().bars.of_screens.clone();
        bars.into_iter().map(|bar| bar.window).collect::<Vec<_>>()
    };
    assert_eq!(focused(&room), [Some(b), Some(c)]);
    // One does not see those of another workspace, and that is what icons are for.
    room.act("workspace 5");
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![a, b], vec![c]]);
    assert_eq!(focused(&room), [Some(b), None]);
    // What somebody has put away is not on the way.
    room.act("workspace 2");
    room.act("send-to scratchpad");
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![a, b], vec![]]);
    room.desktop().close(a);
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![b], vec![]]);
}

#[test]
fn a_click_on_an_icon_goes_to_its_window_or_minimises_it() {
    let mut room = with_two_screens();
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("workspace 3");
    room.click_icon(a);
    assert!(room.is_on_screen(a));
    assert_eq!(room.desktop().foreground, Some(a));
    // It has the focus already.
    room.click_icon(a);
    assert!(room.desktop().window(a).look.is_minimised);
    assert_eq!(room.desktop().foreground, Some(b));
    // It is gone from the layout, but not from the bar.
    assert_eq!(room.icons(), [vec![b, a], vec![]]);
    room.click_icon(a);
    assert!(!room.desktop().window(a).look.is_minimised);
    assert_eq!(room.desktop().foreground, Some(a));
    assert_eq!(room.icons(), [vec![b, a], vec![]]);
    // Nobody has looked since it has closed.
    room.desktop().close(a);
    let now = room.desktop().now;
    room.manager.click_icon(a, now);
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![b], vec![]]);
}

#[test]
fn a_window_that_cannot_be_minimised_stays_after_a_click_on_its_icon() {
    let mut room = Room::with_bar("", |_| {});
    let a = room.open("a");
    room.desktop().window(a).look.has_buttons = false;
    room.wait(1.1);
    room.click_icon(a);
    assert!(!room.desktop().window(a).look.is_minimised);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn a_minimised_window_has_its_icon_where_it_was() {
    let mut room = with_two_screens();
    room.act("workspace 2");
    let a = room.open("a");
    room.act("minimise");
    room.act("workspace 1");
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![], vec![a]]);
    // Its program has hidden it, and has an icon of its own for that.
    room.desktop().window(a).look.is_shown = false;
    room.wait(1.1);
    assert_eq!(room.icons(), [vec![], vec![]]);
}

#[test]
fn whoever_wants_no_bar_gets_none() {
    let none = "[layout]\nbar-height = 0";
    let mut room = Room::with_bar(none, |_| {});
    let a = room.open("a");
    assert!(room.screen_bars().is_empty());
    assert_eq!(room.frame(a), WHOLE);
    room.manager.reconfigure(Config::default());
    room.wait(0.5);
    assert_eq!(room.screen_bars().len(), 1);
    assert_eq!(room.frame(a), BELOW_BAR);
    room.manager.reconfigure(Config::parse(none).unwrap());
    room.wait(0.5);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn every_bar_shows_what_the_command_says() {
    let mut room = with_two_screens();
    let status = |room: &Room| {
        let bars = room.desktop().bars.of_screens.clone();
        bars.into_iter().map(|bar| bar.status).collect::<Vec<_>>()
    };
    assert_eq!(status(&room), ["", ""]);
    room.manager.set_status("CPU 5 %".into());
    room.wait(1.1);
    assert_eq!(status(&room), ["CPU 5 %"; 2]);
    let report: serde_json::Value = serde_json::from_str(&room.manager.report().unwrap()).unwrap();
    assert_eq!(report["status"], "CPU 5 %");
    // That comes several times a second, so nobody looks at all windows for it.
    room.manager.show_status(String::new());
    assert_eq!(status(&room), ["", ""]);
}

#[test]
fn a_bar_is_never_most_of_a_screen() {
    let room = Room::with_bar("[layout]\nbar-height = 5000", |_| {});
    let bar = room.desktop().bars.of_screens[0].place;
    assert!(bar.h <= 1040.0 * 0.4, "{bar:?}");
}

#[test]
fn only_fullscreen_on_the_whole_screen_covers_a_bar() {
    let mut room = Room::with_bar("", |_| {});
    let a = room.open("a");
    room.act("toggle-fullscreen pseudo");
    assert_eq!(room.frame(a), BELOW_BAR);
    room.act("toggle-fullscreen pseudo");
    room.act("toggle-fullscreen real");
    assert_eq!(room.frame(a), Rect::new(0.0, 0.0, 1920.0, 1080.0));
}
