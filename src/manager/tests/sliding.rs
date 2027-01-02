//! What one sees when the view goes to another part of a workspace, or to another workspace.

use super::*;
use crate::config::Passage;
use crate::layout::Side;
use crate::manager::{Slide, Touch, Way};

/// Until a window has arrived, and somebody has seen that.
const ALL: f64 = 0.5;
const SCREEN: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
/// Without the taskbar.
const USABLE: Rect = Rect::new(0.0, 0.0, 1920.0, 1040.0);

fn sliding(more: &str) -> Room {
    let mut config = without_bar(more);
    config.layout.glide_time = 150;
    config.animation.workspaces = Passage::Slide;
    Room::with_config(config, |_| {})
}

/// One workspace turns into another one.
fn fading() -> Room {
    let mut config = without_bar("");
    config.layout.glide_time = 150;
    Room::with_config(config, |_| {})
}

impl Room {
    /// What there was to see since the last time.
    fn slides(&mut self) -> Vec<(Handle, Way, Slide)> {
        self.desktop().requests.clear();
        std::mem::take(&mut self.desktop().slides)
    }

    /// Does something, and says what one sees. Everything is where it belongs afterwards.
    fn slides_after(&mut self, action: &str) -> Vec<(Handle, Way, Slide)> {
        self.wait(ALL);
        self.slides();
        self.act(action);
        self.wait(ALL);
        let jumps = ["Place", "Glide", "MoveTo"];
        let has_jumped = |request: &String| jumps.iter().any(|how| request.starts_with(how));
        let mut others = self.desktop().requests.clone();
        others.retain(has_jumped);
        let slides = self.slides();
        assert!(
            slides.is_empty() || others.is_empty(),
            "{action}: {others:?}"
        );
        slides
    }

    /// One right after the other, before any window has heard of the first one.
    fn hurry(&mut self, actions: &[&str]) {
        self.go_through(actions, 0.02);
    }

    /// One after the other, with a pause after each. Says how the view went.
    fn go_through(&mut self, actions: &[&str], pause: f64) -> Vec<[Vec2; 2]> {
        let mut go = |action: &&str| {
            self.slides();
            let now = self.desktop().now;
            self.manager.perform(&action.parse().unwrap(), now).unwrap();
            let slides = self.slides();
            self.wait(pause);
            let slide = slides.first().map(|(_, _, slide)| [slide.from, slide.to]);
            slide.expect("something slides")
        };
        actions.iter().map(&mut go).collect()
    }

    fn outer(&self, window: Handle) -> Rect {
        self.desktop().window(window).look.outer
    }
}

fn way_of(slides: &[(Handle, Way, Slide)], window: Handle) -> Way {
    let own: Vec<_> = slides.iter().filter(|it| it.0 == window).collect();
    assert_eq!(own.len(), 1, "{slides:?}");
    own[0].1
}

/// Two windows in the middle, and one on the right of them. One sees the middle.
fn three() -> (Room, [Handle; 3]) {
    let mut room = sliding("");
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("look right");
    let c = room.open("c");
    room.act("look left");
    room.wait(ALL);
    (room, [a, b, c])
}

#[test]
fn everything_slides_past_when_somebody_goes_to_another_part() {
    let (mut room, [a, b, c]) = three();
    let before = [a, b].map(|window| room.outer(window));
    let slides = room.slides_after("look right");
    assert_eq!(slides.len(), 3);
    let slide = slides[0].2;
    assert!(slides.iter().all(|it| it.2 == slide));
    assert_eq!(
        (slide.screen, slide.part, slide.pace.time),
        (SCREEN, USABLE, 0.15)
    );
    // A bit further than the screen is wide, and not up or down.
    let far = slide.to - slide.from;
    assert!(far.x > 1920.0 && far.x < 2100.0 && far.y == 0.0);
    // What was there leaves to the left, as far as the view goes to the right.
    for (window, before) in [a, b].into_iter().zip(before) {
        let way = way_of(&slides, window);
        assert_eq!(way.seen, [before.translated(-far); 2]);
        assert_eq!(way.within, Some(SCREEN.translated(-far)));
        assert!(!room.is_on_screen(window) && room.outer(window) == way.to);
    }
    // What comes is where it belongs all the time. It is the view that moves.
    let way = way_of(&slides, c);
    assert_eq!((way.seen, way.to), ([room.outer(c); 2], room.outer(c)));
    assert_eq!(way.within, Some(SCREEN));

    // The same way back.
    let back = room.slides_after("look left");
    assert_eq!(back.len(), 3);
    assert_eq!((back[0].2.from, back[0].2.to), (slide.to, slide.from));
    assert_eq!([a, b].map(|window| room.outer(window)), before);
    let down = room.slides_after("look down");
    let far = down[0].2.to - down[0].2.from;
    assert!(far.x == 0.0 && far.y > 1040.0 && far.y < 1200.0);
    assert!(room.requests_in(5.0).is_empty());
}

/// A window on each of the first three workspaces. One sees the first of them.
fn three_workspaces() -> (Room, [Handle; 3]) {
    let mut room = sliding("");
    let windows = [1, 2, 3].map(|number| {
        room.act(&format!("workspace {number}"));
        room.open(&format!("app {number}"))
    });
    room.act("workspace 1");
    room.wait(ALL);
    (room, windows)
}

#[test]
fn everything_slides_past_when_somebody_goes_to_another_workspace() {
    let (mut room, [a, b, _]) = three();
    room.act("workspace 3");
    let d = room.open("d");
    room.act("workspace 1");
    room.wait(ALL);
    let before = [a, b].map(|window| room.outer(window));
    // What is in another part of either workspace is not on the way.
    let slides = room.slides_after("workspace 3");
    assert_eq!(slides.len(), 3);
    let slide = slides[0].2;
    assert!(slides.iter().all(|it| it.2 == slide));
    assert_eq!(
        (slide.screen, slide.part, slide.pace.time),
        (SCREEN, USABLE, 0.15)
    );
    // They are next to each other in the order of their numbers, whatever is in between.
    let far = slide.to - slide.from;
    assert!(far.x > 1920.0 && far.x < 2100.0 && far.y == 0.0);
    for (window, before) in [a, b].into_iter().zip(before) {
        let way = way_of(&slides, window);
        assert_eq!(way.seen, [before.translated(-far); 2]);
        assert!(!room.is_on_screen(window) && room.outer(window) == way.to);
    }
    let way = way_of(&slides, d);
    assert_eq!((way.seen, way.to), ([room.outer(d); 2], room.outer(d)));

    let back = room.slides_after("workspace 1");
    assert_eq!(back.len(), 3);
    assert_eq!((back[0].2.from, back[0].2.to), (slide.to, slide.from));
    assert_eq!([a, b].map(|window| room.outer(window)), before);
    assert!(room.requests_in(5.0).is_empty());
}

#[test]
fn a_window_that_somebody_takes_to_another_workspace_comes_along() {
    let (mut room, [a, b, _]) = three_workspaces();
    let before = room.outer(a);
    let slides = room.slides_after("take-to 2");
    assert!(room.is_on_screen(a) && room.is_on_screen(b));
    let (slide, way) = (slides[0].2, way_of(&slides, a));
    // At first the view is where it was, and so is the window.
    assert_eq!(way.seen[0].translated(slide.to - slide.from), before);
    assert_eq!((way.seen[1], way.to), (room.outer(a), room.outer(a)));
    // It is in neither of the two on the way.
    assert_eq!(way.within, None);
    assert_eq!(way_of(&slides, b).within, Some(SCREEN));
}

/// What has left is still to be seen on the way back.
#[test]
fn whoever_turns_back_goes_the_same_way() {
    for actions in [
        &["workspace 2", "workspace 1"][..],
        &["workspace 2", "workspace 3", "workspace 1"],
        &["workspace 2", "look right", "workspace 1"],
    ] {
        let (mut room, [a, b, c]) = three_workspaces();
        room.act("workspace 2");
        room.act("look right");
        room.open("d");
        room.act("look left");
        room.act("workspace 1");
        room.wait(ALL);
        let ways = room.go_through(actions, 0.02);
        for (last, next) in ways.iter().zip(&ways[1..]) {
            assert_eq!(last[1], next[0], "{ways:?}");
        }
        assert_eq!(ways[actions.len() - 1][1], ways[0][0], "{ways:?}");
        assert_eq!(room.desktop().ended, 0);
        room.wait(ALL);
        assert!(room.is_on_screen(a) && !room.is_on_screen(b) && !room.is_on_screen(c));
        assert!(room.requests_in(5.0).is_empty());
    }
}

/// The first one has not left yet, and is where the second one would have to go.
#[test]
fn nothing_slides_through_something_else() {
    let (mut room, [a, b, c]) = three_workspaces();
    let ways = room.go_through(&["workspace 3", "workspace 2"], 0.02);
    assert_eq!(ways[1][1] - ways[1][0], ways[0][0] - ways[0][1]);
    // So one sees no more of that, and what comes now begins at rest.
    assert_eq!(room.desktop().ended, 1);
    room.wait(ALL);
    assert!(room.is_on_screen(b) && !room.is_on_screen(a) && !room.is_on_screen(c));
    // Whoever takes their time sees one after the other.
    let ways = room.go_through(
        &["workspace 1", "workspace 3", "workspace 2", "workspace 1"],
        ALL,
    );
    let far = |way: &[Vec2; 2]| (way[1] - way[0]).x;
    let one = far(&ways[1]);
    assert_eq!(
        ways.iter().map(far).collect::<Vec<_>>(),
        [-one, one, -one, -one]
    );
    assert_eq!(room.desktop().ended, 1);
}

#[test]
fn a_window_in_another_part_is_reached_like_that_as_well() {
    let (mut room, [a, _, c]) = three();
    room.slides();
    room.desktop().activate(c);
    room.wait(ALL);
    assert_eq!(room.slides().len(), 3);
    room.desktop().activate(a);
    room.wait(ALL);
    assert_eq!(room.slides().len(), 3);
    assert!(room.is_on_screen(a) && !room.is_on_screen(c));
}

#[test]
fn what_lies_in_between_passes_by() {
    let (mut room, [a, b, c]) = three();
    room.act("look left");
    let d = room.open("d");
    let parked = [a, b].map(|window| room.outer(window));
    room.wait(ALL);
    room.slides();
    room.desktop().activate(c);
    room.wait(ALL);
    let slides = room.slides();
    assert_eq!(slides.len(), 4);
    let far = slides[0].2.to - slides[0].2.from;
    assert!(far.x > 2.0 * 1920.0);
    for (window, parked) in [a, b].into_iter().zip(parked) {
        // They do not go anywhere themselves.
        let way = way_of(&slides, window);
        assert_eq!((way.to, room.outer(window)), (parked, parked));
        // At half of the way they would be on the screen.
        assert_eq!(way.seen[0], way.seen[1]);
        assert!(USABLE.contains(way.seen[0].translated(far * 0.5).center()));
        assert_eq!(way.within, Some(SCREEN.translated(far * -0.5)));
    }
    assert!(way_of(&slides, d).seen[0].x < -2.0 * 1920.0);
}

#[test]
fn a_window_that_somebody_takes_along_goes_straight_to_its_place() {
    let (mut room, [a, b, c]) = three();
    room.desktop().activate(b);
    room.wait(ALL);
    let before = room.outer(b);
    let is_right = before.x > room.outer(a).x;
    let slides = match is_right {
        true => room.slides_after("move right"),
        false => {
            room.act("move right");
            room.slides_after("move right")
        }
    };
    let before = if is_right {
        before
    } else {
        way_of(&slides, b).seen[0]
    };
    assert!(room.is_on_screen(b) && room.is_on_screen(c) && !room.is_on_screen(a));
    let (slide, way) = (slides[0].2, way_of(&slides, b));
    // At first the view is where it was, and so is the window.
    if is_right {
        assert_eq!(way.seen[0].translated(slide.to - slide.from), before);
    }
    assert_eq!((way.seen[1], way.to), (room.outer(b), room.outer(b)));
}

#[test]
fn a_window_that_fills_the_screen_is_not_cut_off() {
    let (mut room, [_, _, c]) = three();
    room.act("look right");
    room.desktop().activate(c);
    room.act("toggle-fullscreen real");
    room.wait(ALL);
    assert_eq!(room.frame(c), SCREEN);
    let slides = room.slides_after("look left");
    assert!(slides.iter().all(|it| it.2.part == SCREEN), "{slides:?}");
    let slides = room.slides_after("look right");
    assert!(slides.iter().all(|it| it.2.part == SCREEN), "{slides:?}");
}

/// One that Windows has maximised is below the bar, so that stays where it is.
#[test]
fn a_maximised_window_slides_below_the_bar() {
    let mut config = Config::parse("").unwrap();
    config.layout.glide_time = 150;
    let mut room = Room::with_config(config, |_| {});
    let a = room.open("a");
    room.wait(3.0);
    room.desktop().maximise(a);
    room.wait(1.0);
    let outer = room.outer(a);
    let below = room.manager.usable_area().unwrap();
    for action in ["workspace 2", "workspace 1"] {
        let slides = room.slides_after(action);
        assert_eq!(slides.len(), 1, "{action}");
        assert_eq!(slides[0].2.part, below, "{action}");
    }
    assert!(room.desktop().window(a).look.is_maximised && room.outer(a) == outer);
}

#[test]
fn nothing_slides_if_nobody_wants_or_expects_that() {
    let (mut room, [a, ..]) = three();
    assert_eq!(room.slides_after("toggle-split"), []);
    // The overview shows itself how one gets there.
    room.act("overview");
    let now = room.desktop().now;
    room.manager.touch(Touch::Look(Side::Right), now);
    room.wait(ALL);
    let now = room.desktop().now;
    room.manager.touch(Touch::Look(Side::Left), now);
    room.manager.touch(Touch::Look(Side::Right), now);
    room.manager.touch(Touch::Enter, now);
    room.wait(ALL);
    assert_eq!(room.slides(), []);
    room.act("look left");
    room.wait(ALL);
    room.slides();
    // Somebody holds a window, so it cannot go anywhere else.
    room.desktop().window(a).look.is_in_hand = true;
    room.wait(0.1);
    room.act("look right");
    assert_eq!(room.slides(), []);
    room.desktop().window(a).look.is_in_hand = false;
    room.act("look left");
    room.wait(ALL);
    room.manager
        .reconfigure(without_bar("[layout]\nglide-time = 0"));
    for action in ["look right", "workspace 2", "workspace 1"] {
        assert_eq!(room.slides_after(action), [], "{action}");
    }
}

/// What still slides past does not belong there.
#[test]
fn whoever_takes_a_window_puts_an_end_to_it() {
    let (mut room, [_, _, c]) = three();
    room.hurry(&["look right"]);
    room.desktop().window(c).look.is_in_hand = true;
    room.wait(0.02);
    assert_eq!(room.desktop().ended, 0);
    room.act("workspace 2");
    assert_eq!(room.desktop().ended, 1);
    room.act("toggle-split");
    assert_eq!(room.desktop().ended, 1);
}

#[test]
fn somebody_in_a_hurry_ends_up_in_the_right_place() {
    for pause in [0.0, 0.02, 0.05, 0.1] {
        let (mut room, [a, b, c]) = three();
        let before = [a, b, c].map(|window| room.outer(window));
        let actions = ["look right", "look left", "look left", "look right"];
        for action in actions.repeat(3) {
            let now = room.desktop().now;
            room.manager.perform(&action.parse().unwrap(), now).unwrap();
            room.wait(pause);
        }
        room.wait(2.0);
        assert_eq!(
            [a, b, c].map(|window| room.outer(window)),
            before,
            "{pause}"
        );
        assert!(room.requests_in(5.0).is_empty());
    }
}

/// A window that has not heard of it yet never goes anywhere if nobody wants that any more.
#[test]
fn whoever_turns_back_at_once_sees_no_window_in_the_wrong_part() {
    let (mut room, [a, b, c]) = three();
    room.act("look left");
    room.open("d");
    room.act("look right");
    room.wait(ALL);
    let before = [a, b, c].map(|window| room.outer(window));
    room.hurry(&["look right", "look left"]);
    for _ in 0..100 {
        assert_eq!([a, b, c].map(|window| room.outer(window)), before);
        room.wait(0.01);
    }
    // Two parts further, there is nothing to stop for in the middle.
    room.act("look left");
    room.wait(ALL);
    room.hurry(&["look right", "look right"]);
    for _ in 0..100 {
        assert!(![a, b].iter().any(|window| room.is_on_screen(*window)));
        room.wait(0.01);
    }
    assert!(room.is_on_screen(c));
}

#[test]
fn tabs_come_along() {
    let (mut room, [a, b, _]) = three();
    let side = match room.outer(b).x > room.outer(a).x {
        true => "join left",
        false => "join right",
    };
    room.desktop().activate(b);
    room.act(side);
    room.wait(ALL);
    let bar = |room: &Room| {
        let bars = room.desktop().bars.of_windows.clone();
        assert_eq!(bars.len(), 1);
        bars[0].clone()
    };
    let (shown, before) = (bar(&room), room.outer(b));
    assert_eq!(shown.window, b);
    room.act("look right");
    room.wait(ALL);
    // It waits where its window does, just as far above it.
    let away = bar(&room);
    let far = room.outer(b).min() - before.min();
    assert_eq!((away.place, away.window), (shown.place.translated(far), b));
    room.act("look left");
    room.wait(ALL);
    assert_eq!(bar(&room), shown);
    // The same goes for another workspace.
    room.act("workspace 2");
    room.wait(ALL);
    let away = bar(&room);
    let far = room.outer(b).min() - before.min();
    assert_eq!((away.place, away.window), (shown.place.translated(far), b));
    room.act("workspace 1");
    room.wait(ALL);
    assert_eq!(bar(&room), shown);
}

#[test]
fn a_workspace_can_turn_into_another_one_where_it_is() {
    let mut room = fading();
    let a = room.open("a");
    room.act("workspace 2");
    let b = room.open("b");
    room.wait(ALL);
    for (action, goes, comes) in [("workspace 1", b, a), ("workspace 2", a, b)] {
        let before = room.outer(goes);
        let slides = room.slides_after(action);
        assert_eq!(slides.len(), 2, "{action}");
        assert!(slides.iter().all(|(.., slide)| slide.dissolves));
        assert!(slides.iter().all(|(.., slide)| slide.from == slide.to));
        assert_eq!(way_of(&slides, goes).seen, [before; 2]);
        assert_eq!(way_of(&slides, comes).seen, [room.outer(comes); 2]);
        assert!(room.is_on_screen(comes) && !room.is_on_screen(goes));
    }
}

#[test]
fn the_parts_of_a_workspace_always_slide() {
    let mut room = fading();
    room.open("a");
    let slides = room.slides_after("look right");
    assert!(!slides.is_empty());
    assert!(slides.iter().all(|(.., slide)| !slide.dissolves));
    assert!(slides.iter().all(|(.., slide)| slide.from != slide.to));
}

#[test]
fn what_still_slides_is_over_before_a_workspace_turns_into_another_one() {
    let mut room = fading();
    let a = room.open("a");
    for actions in [
        &["look right", "workspace 2", "workspace 1", "look left"][..],
        &[
            "workspace 2",
            "look right",
            "workspace 1",
            "workspace 2",
            "workspace 1",
        ],
    ] {
        room.hurry(&actions[..1]);
        for action in &actions[1..] {
            let now = room.desktop().now;
            room.manager.perform(&action.parse().unwrap(), now).unwrap();
            room.wait(0.02);
        }
        room.wait(ALL);
        assert!(room.is_on_screen(a), "{actions:?}");
    }
}
