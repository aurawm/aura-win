//! All parts of a workspace at once.

use super::fake::OVERVIEW;
use super::*;
use crate::layout::Side;
use crate::manager::{Overview, Purpose, Thing, Touch, What};

/// In px. A hand is never quite still.
const TREMBLE: Vec2 = vec2(3.0, -2.0);

impl Room {
    fn touch(&mut self, touch: Touch) {
        let now = self.desktop().now;
        self.manager.touch(touch, now);
        self.wait(FRAME);
    }

    fn click(&mut self, at: Vec2) {
        self.touch(Touch::Move(at));
        self.touch(Touch::Press(at));
        self.touch(Touch::Move(at + TREMBLE));
        self.touch(Touch::Release(at + TREMBLE));
        self.wait(0.3);
    }

    /// Takes something along bit by bit, without letting go of it.
    fn carry_picture(&mut self, from: Vec2, to: Vec2) {
        self.touch(Touch::Move(from));
        self.touch(Touch::Press(from));
        for step in 1..=20 {
            self.touch(Touch::Move(from + (to - from) * (f64::from(step) / 20.0)));
        }
        self.wait(0.5);
    }

    fn overview(&self) -> Overview {
        self.desktop().overview.clone()
    }

    fn is_open(&self) -> bool {
        let is_open = self.overview().is_open;
        assert_eq!(is_open, self.manager.shell.is_overview());
        is_open
    }

    fn thing(&self, what: What) -> Thing {
        let things = self.overview().things;
        let mut found = things.into_iter().filter(|thing| thing.what == what);
        let thing = found.next().unwrap_or_else(|| panic!("no {what:?}"));
        assert_eq!(found.next(), None);
        thing
    }

    fn shown_at(&self, window: Handle) -> Rect {
        self.thing(What::Window(window)).place
    }

    fn cell(&self, number: usize) -> Rect {
        self.thing(What::Cell { screen: 0, number }).place
    }

    fn cell_of(&self, window: Handle) -> usize {
        let place = self.shown_at(window);
        let is_in = |number: &usize| self.cell(*number).inset(-1.0).contains(place.min());
        let number = (0..9).find(is_in).expect("it is in one of them");
        assert!(self.cell(number).inset(-1.0).contains(place.max()));
        number
    }
}

/// Two windows next to each other in the middle, and one on its own on the right of them. The
/// overview is open.
fn open() -> (Room, [Handle; 3]) {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("look right");
    let c = room.open("c");
    room.act("look left");
    room.act("overview");
    assert!(room.is_open());
    (room, [a, b, c])
}

#[test]
fn one_sees_all_parts_of_a_workspace_with_their_windows() {
    let (mut room, [a, b, c]) = open();
    assert_eq!([a, b, c].map(|window| room.cell_of(window)), [4, 4, 5]);
    let area = room.overview().area;
    assert_eq!(area, Rect::new(0.0, 0.0, 1920.0, 1080.0));
    for number in 0..9 {
        let cell = room.cell(number);
        assert!(area.contains(cell.min()) && area.contains(cell.max()));
        assert!((600.0..640.0).contains(&cell.w), "{cell:?}");
    }
    // Before, each of them was where one sees it now.
    for window in [a, b] {
        assert_eq!(
            room.thing(What::Window(window)).near.round(),
            room.frame(window)
        );
    }
    let beside = room.thing(What::Window(c)).near;
    assert!(beside.x > 1920.0 && beside.size() == WHOLE.size());
    // The windows themselves stay where they are.
    assert!(room.is_on_screen(a) && room.is_on_screen(b) && !room.is_on_screen(c));
    assert_eq!(room.desktop().foreground, Some(OVERVIEW));
    assert!(room.requests_in(5.0).is_empty());
}

#[test]
fn a_click_goes_to_a_window() {
    let (mut room, [a, b, c]) = open();
    room.click(room.shown_at(c).center());
    assert!(!room.is_open());
    assert_eq!(room.frame(c), WHOLE);
    assert!(!room.is_on_screen(a) && !room.is_on_screen(b));
    assert_eq!(room.desktop().foreground, Some(c));
    // One sees how the others leave.
    let gone = room.overview();
    assert!(gone.things.iter().all(|thing| thing.place == thing.near));
    assert!(room.shown_at(a).max().x <= 0.0 && room.shown_at(c).round() == WHOLE);
    assert!(room.requests_in(5.0).is_empty());

    room.act("overview");
    room.click(room.shown_at(b).center());
    assert!(room.is_on_screen(a) && room.is_on_screen(b) && !room.is_on_screen(c));
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn a_click_goes_to_a_part_without_windows() {
    let (mut room, [a, _, c]) = open();
    room.click(room.cell(0).center());
    assert!(!room.is_open() && !room.is_on_screen(a) && !room.is_on_screen(c));
    assert_eq!(room.desktop().foreground, Some(DESKTOP));
    let d = room.open("d");
    assert_eq!(room.frame(d), WHOLE);
    room.act("overview");
    assert_eq!(room.cell_of(d), 0);
}

#[test]
fn a_window_is_dragged_to_another_part() {
    let (mut room, [a, b, c]) = open();
    let from = room.shown_at(b).center();
    room.desktop().requests.clear();
    room.carry_picture(from, room.cell(5).center() + vec2(150.0, 0.0));
    // The one that is there makes room, and the one that stays gets all of it.
    let overview = room.overview();
    let (carried, hold) = overview.carried.expect("it is in the hand");
    assert_eq!((carried, overview.marked), (b, None));
    let picture = room.shown_at(b);
    assert!(picture.contains(picture.min() + hold) && picture.w < room.shown_at(a).w);
    assert_eq!(overview.things.last().unwrap().what, What::Window(b));
    assert_eq!(
        overview.chosen,
        [What::Cell {
            screen: 0,
            number: 5
        }]
    );
    assert!((room.shown_at(a).w / room.cell(4).w) > 0.95);
    assert!((room.shown_at(c).w / room.cell(5).w) < 0.55);
    // Nobody sees the windows themselves, so they do not have to follow.
    assert_eq!(room.desktop().requests, [""; 0]);

    room.touch(Touch::Release(room.cell(5).center() + vec2(150.0, 0.0)));
    room.wait(0.3);
    assert!(room.is_open() && room.overview().carried.is_none());
    assert_eq!([a, b, c].map(|window| room.cell_of(window)), [4, 5, 5]);
    // They are as large as they will be, so nobody sees them stretched.
    assert_eq!(room.frame(b).size(), LEFT.size());
    assert_eq!(room.frame(c).size(), LEFT.size());
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert!(!room.is_open());
    let mut frames = [room.frame(b), room.frame(c)];
    frames.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(frames, [LEFT, RIGHT]);
    assert!(!room.is_on_screen(a));
    assert_eq!(room.desktop().foreground, Some(b));
    room.act("look left");
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_window_that_floats_is_dragged_as_well() {
    let mut room = Room::with("[[rule]]\napp-id = \"f\"\nfloating = true", |_| {});
    let f = room.open("f");
    let size = room.frame(f).size();
    room.act("overview");
    let to = room.cell(1).center();
    room.carry_picture(room.shown_at(f).center(), to);
    room.touch(Touch::Release(to));
    room.wait(0.3);
    assert_eq!(room.cell_of(f), 1);
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert!(room.is_on_screen(f) && room.frame(f).size() == size);
}

#[test]
fn the_escape_key_puts_a_window_back_that_is_in_the_hand() {
    let (mut room, [a, b, c]) = open();
    let before = [a, b, c].map(|window| room.shown_at(window));
    room.carry_picture(room.shown_at(b).center(), room.cell(0).center());
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert!(room.is_open() && room.overview().carried.is_none());
    assert_eq!([a, b, c].map(|window| room.shown_at(window)), before);
    // The button only comes up now, and that is not a click.
    room.touch(Touch::Release(room.cell(0).center()));
    assert!(room.is_open());
    room.touch(Touch::Leave);
    assert!(!room.is_open());
}

#[test]
fn keys_go_from_one_part_to_the_next() {
    let (mut room, [a, _, c]) = open();
    let chosen = |room: &Room| room.overview().chosen;
    let cell = |number| What::Cell { screen: 0, number };
    assert_eq!(chosen(&room), [cell(4)]);
    room.touch(Touch::Look(Side::Right));
    assert_eq!(chosen(&room), [cell(5)]);
    assert_eq!(room.overview().marked, Some(What::Window(c)));
    room.touch(Touch::Look(Side::Bottom));
    assert_eq!(chosen(&room), [cell(8)]);
    assert_eq!(room.overview().marked, Some(cell(8)));
    // There is nothing further down.
    room.touch(Touch::Look(Side::Bottom));
    assert_eq!(chosen(&room), [cell(8)]);
    room.touch(Touch::Look(Side::Top));
    room.touch(Touch::Enter);
    room.wait(0.3);
    assert!(!room.is_open() && !room.is_on_screen(a));
    assert_eq!((room.frame(c), room.desktop().foreground), (WHOLE, Some(c)));
}

#[test]
fn whoever_only_has_a_look_is_back_where_they_were() {
    for how in ["key", "escape"] {
        let (mut room, [a, b, c]) = open();
        let before = [room.frame(a), room.frame(b)];
        let marked = room.overview().marked;
        assert_eq!(marked, Some(What::Window(b)));
        // The mouse points at something else, which is not a click.
        room.touch(Touch::Move(room.shown_at(c).center()));
        assert_eq!(room.overview().marked, Some(What::Window(c)));
        room.touch(Touch::Move(room.cell(8).center()));
        let empty = What::Cell {
            screen: 0,
            number: 8,
        };
        assert_eq!(room.overview().marked, Some(empty));
        match how {
            "key" => room.act("overview"),
            _ => room.touch(Touch::Leave),
        }
        room.wait(0.3);
        assert!(!room.is_open());
        assert_eq!([room.frame(a), room.frame(b)], before);
        assert_eq!(room.desktop().foreground, Some(b), "{how}");
    }
}

#[test]
fn the_enter_key_goes_to_what_the_mouse_points_at() {
    let (mut room, [_, _, c]) = open();
    room.touch(Touch::Move(room.shown_at(c).center()));
    room.touch(Touch::Enter);
    room.wait(0.3);
    assert!(!room.is_open());
    assert_eq!((room.frame(c), room.desktop().foreground), (WHOLE, Some(c)));
}

#[test]
fn whoever_goes_to_another_window_leaves_the_overview() {
    // With the taskbar, or because a program opens one.
    let (mut room, [a, b, c]) = open();
    room.desktop().activate(c);
    room.wait(0.3);
    assert!(!room.is_open() && room.is_on_screen(c));
    assert_eq!(room.desktop().foreground, Some(c));

    room.act("overview");
    let d = room.open("d");
    room.wait(0.3);
    assert!(!room.is_open() && room.is_on_screen(d) && room.is_on_screen(c));
    assert_eq!(room.desktop().foreground, Some(d));

    // Aura-win leaves this one alone, and it has the focus. Nobody would see it.
    room.act("overview");
    let other = room.desktop().open("other");
    room.desktop().window(other).is_elevated = true;
    room.wait(0.3);
    assert!(!room.is_open());
    assert_eq!(room.desktop().foreground, Some(other));
    assert!(!room.is_on_screen(a) && !room.is_on_screen(b));
}

#[test]
fn it_works_if_windows_does_not_let_it_have_the_focus() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("look right");
    let b = room.open("b");
    room.desktop().is_focus_locked = true;
    room.act("overview");
    room.wait(3.0);
    assert!(room.is_open());
    assert_eq!(room.desktop().foreground, Some(b));
    room.desktop().is_focus_locked = false;
    room.desktop().activate(a);
    room.wait(0.3);
    assert!(!room.is_open());
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn windows_come_and_go_meanwhile() {
    let (mut room, [a, b, c]) = open();
    room.carry_picture(room.shown_at(b).center(), room.cell(5).center());
    room.desktop().close(b);
    room.wait(0.5);
    assert!(room.is_open() && room.overview().carried.is_none());
    assert_eq!(room.overview().things.len(), 9 + 2);
    room.touch(Touch::Release(room.cell(5).center()));
    assert!(room.is_open(), "that was no click");
    room.desktop().close(c);
    room.wait(0.5);
    room.click(room.shown_at(a).center());
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn it_goes_when_monitors_change() {
    let (mut room, [a, b, _]) = open();
    room.carry_picture(room.shown_at(b).center(), room.cell(5).center());
    room.desktop().monitors.push(monitor("B", 1920.0));
    room.wait(0.05);
    assert!(!room.is_open());
    room.wait(10.0);
    assert!(room.is_on_screen(a) && room.is_on_screen(b));
    let mut frames = [room.frame(a), room.frame(b)];
    frames.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(frames, [LEFT, RIGHT]);
}

#[test]
fn it_does_not_open_while_monitors_come_and_go() {
    let mut room = Room::new();
    room.open("a");
    room.desktop().monitors.push(monitor("B", 1920.0));
    room.wait(0.1);
    let now = room.desktop().now;
    for _ in 0..3 {
        assert!(room.manager.perform(&Action::Overview, now).is_err());
        room.manager.touch(Touch::Move(WHOLE.center()), now);
        assert!(!room.is_open());
    }
    room.wait(2.0);
    assert!(!room.is_open());
    room.act("overview");
    assert!(room.is_open());
}

#[test]
fn a_window_goes_to_another_screen() {
    let mut room = Room::with("", |desktop| desktop.monitors.push(monitor("B", 1920.0)));
    let a = room.open("a");
    room.act("overview");
    assert_eq!(room.overview().area, Rect::new(0.0, 0.0, 3840.0, 1080.0));
    assert_eq!(room.overview().chosen.len(), 2);
    let there = room
        .thing(What::Cell {
            screen: 1,
            number: 3,
        })
        .place;
    room.carry_picture(room.shown_at(a).center(), there.center());
    room.touch(Touch::Release(there.center()));
    room.click(room.shown_at(a).center());
    assert!(!room.is_open());
    let place = room.frame(a);
    assert_eq!(place, WHOLE.translated(vec2(1920.0, 0.0)));
    // An empty part of the other one.
    room.act("overview");
    room.click(room.cell(4).center());
    assert_eq!(room.manager.shell.active_screen(), 0);
}

#[test]
fn windows_that_fill_the_screen_or_share_a_slot_have_a_picture_as_well() {
    let mut room = Room::with("", |_| {});
    let (a, b) = (room.open("a"), room.open("b"));
    room.act("join left");
    room.act("join right");
    room.act("overview");
    let is_there = |room: &Room, window| {
        let things = room.overview().things;
        things
            .iter()
            .any(|thing| thing.what == What::Window(window))
    };
    let shown = if is_there(&room, a) { a } else { b };
    assert!(
        is_there(&room, a) != is_there(&room, b),
        "only one can be seen"
    );
    let tabs = room.thing(What::Tabs(shown)).place;
    assert!(tabs.max().y <= room.shown_at(shown).y + 1.0 && tabs.h > 5.0);
    room.touch(Touch::Leave);
    room.act("toggle-fullscreen real");
    room.act("overview");
    let place = room.shown_at(shown);
    assert!(place.h >= room.cell(4).h - 1.0, "{place:?}");
    room.click(place.center());
    assert_eq!(room.frame(shown), Rect::new(0.0, 0.0, 1920.0, 1080.0));
}

#[test]
fn a_window_that_cannot_get_small_gets_room_before_anybody_goes_there() {
    let (mut room, [a, b, c]) = open();
    let least = vec2(1200.0, 500.0);
    room.desktop().window(c).mood = Mood::Stubborn(least);
    let to = room.cell(5).center() + vec2(150.0, 0.0);
    room.carry_picture(room.shown_at(b).center(), to);
    room.touch(Touch::Release(to));
    // One would be where the window is now, so this goes back.
    room.touch(Touch::Look(Side::Left));
    room.wait(5.0);
    assert!(room.is_open());
    assert_eq!((room.frame(c).w, room.frame(b).w), (1200.0, 690.0));
    assert!(room.is_on_screen(a));
    assert!(room.requests_in(20.0).is_empty());
}

#[test]
fn other_actions_work_there_as_well() {
    let (mut room, [a, b, c]) = open();
    // The keys are for windows, and not for the overview itself.
    let now = room.desktop().now;
    assert!(room.manager.perform(&Action::TakeKeys, now).is_err());
    assert!(!room.manager.gives_all_keys());
    assert_eq!(room.manager.modifier_for_mouse(false), None);
    room.act("send-to 2");
    assert_eq!(room.cell_of(a), 4);
    assert!(
        !room
            .overview()
            .things
            .iter()
            .any(|t| t.what == What::Window(b))
    );
    room.act("workspace 2");
    assert!(room.is_open());
    assert_eq!(room.cell_of(b), 4);
    room.act("workspace 1");
    room.touch(Touch::Look(Side::Right));
    room.act("close");
    assert!(room.is_open() && !room.desktop().has(c));
}

#[test]
fn nothing_can_be_in_the_hand_when_it_opens() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().window(a).look.is_in_hand = true;
    room.wait(0.1);
    let now = room.desktop().now;
    assert!(room.manager.perform(&Action::Overview, now).is_err());
    assert!(!room.is_open());
    // And nobody listens to a mouse that points at nothing any more.
    room.touch(Touch::Press(vec2(500.0, 500.0)));
    room.touch(Touch::Enter);
    assert_eq!(room.overview(), Overview::default());
}

#[test]
fn a_click_from_before_it_opened_takes_hold_of_nothing() {
    for purpose in [Purpose::Carry, Purpose::Resize] {
        let (mut room, [a, ..]) = open();
        let (now, at) = (room.desktop().now, vec2(500.0, 500.0));
        room.manager.grasp(a, at, purpose, now);
        assert!(!room.manager.is_in_hand() && room.is_open());
        room.manager.release(now);
        room.touch(Touch::Leave);
        assert!(!room.is_open());
    }
}

/// Nobody hears that the button comes up while the screen is locked.
#[test]
fn a_click_that_the_lock_has_interrupted_takes_nothing_along() {
    let (mut room, windows) = open();
    let at = room.shown_at(windows[0]).center();
    room.touch(Touch::Move(at));
    room.touch(Touch::Press(at));
    let now = room.desktop().now;
    room.manager.release(now);
    room.touch(Touch::Move(at + vec2(300.0, 0.0)));
    assert!(!room.manager.is_in_hand());
    assert_eq!(room.overview().carried, None);
    assert!(room.is_open());
}

#[test]
fn whoever_holds_a_window_itself_leaves_the_overview() {
    let (mut room, [a, b, _]) = open();
    let before = room.desktop().window(a).look.frame;
    room.desktop().window(a).look.is_in_hand = true;
    room.wait(0.1);
    assert!(!room.is_open() && room.manager.is_in_hand());
    room.desktop().window(a).look.is_in_hand = false;
    room.wait(1.0);
    assert!(!room.manager.is_in_hand());
    assert_eq!(room.desktop().window(a).look.frame, before);
    assert!(room.is_on_screen(b));

    // The same if somebody has the picture of another one in the hand.
    room.act("overview");
    let from = room.shown_at(b).center();
    room.carry_picture(from, room.cell(0).center());
    assert!(room.manager.is_in_hand());
    room.desktop().window(a).look.is_in_hand = true;
    room.wait(0.1);
    assert!(!room.is_open());
    room.desktop().window(a).look.is_in_hand = false;
    room.wait(1.0);
    assert!(!room.manager.is_in_hand() && room.is_on_screen(b));
}

#[test]
fn programs_hear_whether_it_is_open() {
    let (mut room, _) = open();
    let says = |room: &Room, what| room.manager.report().unwrap().contains(what);
    assert!(says(&room, "\"is_overview\":true"));
    room.act("overview");
    assert!(says(&room, "\"is_overview\":false"));
}

#[test]
fn an_overview_that_gets_the_focus_too_late_gives_it_back() {
    let (mut room, [_, b, _]) = open();
    room.act("overview");
    room.wait(0.3);
    assert_eq!(room.desktop().foreground, Some(b));
    // Somebody has pressed the keys twice before Windows was done with the first time.
    room.desktop().foreground = Some(OVERVIEW);
    room.wait(0.3);
    assert!(!room.is_open());
    assert_eq!(room.desktop().foreground, Some(b));
}

#[test]
fn a_window_that_only_gets_the_focus_now_does_not_close_it() {
    let mut room = Room::new();
    let both = [room.open("a"), room.open("b")];
    let before = room.desktop().foreground.unwrap();
    let other = both.into_iter().find(|window| *window != before).unwrap();
    let side = if room.frame(other).x < room.frame(before).x {
        "left"
    } else {
        "right"
    };
    // Windows is slow, and somebody is quick.
    room.desktop().is_focus_locked = true;
    let now = room.desktop().now;
    room.manager
        .perform(&format!("focus {side}").parse().unwrap(), now)
        .unwrap();
    room.manager.perform(&Action::Overview, now).unwrap();
    assert_eq!(room.desktop().foreground, Some(before));
    room.desktop().foreground = Some(other);
    room.wait(0.3);
    assert!(room.is_open());
    // Nobody waits for it any more.
    assert_eq!(room.manager.due(), None);
    room.desktop().is_focus_locked = false;
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert_eq!(room.desktop().foreground, Some(other));
}

#[test]
fn it_is_only_shown_again_if_there_is_something_new() {
    let (mut room, [_, b, c]) = open();
    room.wait(1.0);
    let before = room.desktop().shown;
    room.wait(10.0);
    let at = room.shown_at(b).center();
    room.touch(Touch::Move(at));
    room.touch(Touch::Move(at + TREMBLE));
    assert_eq!(room.desktop().shown, before);
    room.touch(Touch::Move(room.shown_at(c).center()));
    assert_eq!(room.desktop().shown, before + 1);
}

#[test]
fn the_mouse_does_not_choose_a_window_behind_it() {
    let mut room = Room::with("focus-follows-mouse = true", |_| {});
    let both = [room.open("a"), room.open("b")];
    let focused = room.desktop().foreground;
    let other = both
        .into_iter()
        .find(|window| Some(*window) != focused)
        .unwrap();
    room.point(room.frame(focused.unwrap()).center());
    // It takes Windows a moment to have it there, with the focus.
    room.desktop().is_focus_locked = true;
    room.act("overview");
    room.point(room.frame(other).center());
    assert_eq!(room.overview().marked, focused.map(What::Window));
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert_eq!(room.desktop().foreground, focused);
}

#[test]
fn the_cursor_comes_along_with_keys() {
    for follows in [true, false] {
        let config = format!("cursor-follows-focus = {follows}");
        let mut room = Room::with(&config, |_| {});
        room.open("a");
        room.act("look right");
        let b = room.open("b");
        let c = room.open("c");
        room.act("look left");
        room.act("overview");
        let corner = vec2(5.0, 1000.0);
        room.desktop().cursor = corner;
        room.touch(Touch::Look(Side::Right));
        assert_eq!(room.desktop().cursor, corner, "it is still open");
        room.touch(Touch::Enter);
        room.wait(0.3);
        let focused = room.desktop().foreground.unwrap();
        assert!([b, c].contains(&focused));
        let is_there = room.frame(focused).contains(room.desktop().cursor);
        assert_eq!(is_there, follows);
    }
}

#[test]
fn a_tile_that_gets_another_size_is_where_its_program_can_draw_it() {
    let (mut room, [a, b, c]) = open();
    let parked = room.frame(c);
    let to = room.cell(0).center();
    room.carry_picture(room.shown_at(b).center(), to);
    room.touch(Touch::Release(to));
    room.wait(0.3);
    // Now one would come back to where the other one is. This one has got all of the room, and
    // Windows does not have programs draw what is not on a screen.
    assert_eq!(
        room.overview().chosen,
        [What::Cell {
            screen: 0,
            number: 0
        }]
    );
    assert_eq!([room.frame(a), room.frame(b)], [WHOLE, WHOLE]);
    // Nothing has changed about that one, so nobody has to know.
    assert_eq!(room.frame(c), parked);
    assert!(room.requests_in(5.0).is_empty());
    room.touch(Touch::Leave);
    room.wait(0.3);
    assert!(room.is_on_screen(b) && !room.is_on_screen(a) && !room.is_on_screen(c));
}

#[test]
fn keys_are_about_the_window_that_the_mouse_points_at() {
    let (mut room, [a, b, c]) = open();
    let marks = |room: &Room| room.overview().marked;
    let floats = |room: &Room| [a, b, c].map(|it| room.window(it).is_floating());
    room.touch(Touch::Move(room.shown_at(c).center()));
    room.act("toggle-floating");
    assert_eq!(floats(&room), [false, false, true]);
    // The next key is about the same one, wherever that is now.
    assert_eq!(marks(&room), Some(What::Window(c)));
    room.act("toggle-floating");
    assert_eq!(floats(&room), [false; 3]);
    // There is nothing that could be closed.
    let empty = What::Cell {
        screen: 0,
        number: 0,
    };
    room.touch(Touch::Move(room.cell(0).center()));
    room.act("close");
    room.wait(0.3);
    assert!([a, b, c].iter().all(|it| room.desktop().has(*it)));
    assert_eq!(marks(&room), Some(empty));
    room.touch(Touch::Move(room.shown_at(a).center()));
    room.act("close");
    room.wait(0.5);
    assert_eq!(
        [a, b, c].map(|it| room.desktop().has(it)),
        [false, true, true]
    );
    assert!(room.is_open());
}

#[test]
fn whatever_a_key_does_it_does_it_to_the_window_that_is_marked() {
    // The part of the workspace that it is in, or none if it is minimised.
    let place = |room: &Room, window: Handle| {
        let is_minimised = room.desktop().window(window).look.is_minimised;
        (!is_minimised).then(|| room.window(window).cell())
    };
    for action in ["minimise", "send-to 2", "take-to 2", "move left"] {
        let (mut room, windows @ [_, _, c]) = open();
        let before = windows.map(|window| place(&room, window));
        room.touch(Touch::Move(room.shown_at(c).center()));
        room.act(action);
        room.wait(1.0);
        let after = windows.map(|window| place(&room, window));
        assert_eq!(after[..2], before[..2], "{action}");
        assert_ne!(after[2], before[2], "{action}");
    }
}

/// With a window that floats over the right edge of the middle, and one on the right of that.
fn over_the_edge() -> (Room, [Handle; 2]) {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("look right");
    let b = room.open("b");
    room.act("look left");
    room.act("toggle-floating");
    (0..12).for_each(|_| room.act("move right"));
    room.wait(0.3);
    assert!(room.frame(a).max().x > 2100.0 && room.frame(a).center().x < 1920.0);
    room.act("overview");
    (room, [a, b])
}

#[test]
fn one_points_past_a_window_that_only_its_own_part_shows() {
    let (mut room, [a, b]) = over_the_edge();
    let own = room.shown_at(a);
    let beyond = vec2(own.max().x - 10.0, own.center().y);
    assert!(own.contains(beyond) && room.shown_at(b).contains(beyond));
    room.touch(Touch::Move(beyond));
    assert_eq!(room.overview().marked, Some(What::Window(b)));
    let still_in = vec2(room.cell(4).max().x - 10.0, own.center().y);
    room.touch(Touch::Move(still_in));
    assert_eq!(room.overview().marked, Some(What::Window(a)));
    room.click(beyond);
    assert!(!room.is_open() && room.is_on_screen(b) && !room.is_on_screen(a));
}
