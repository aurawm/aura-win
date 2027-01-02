//! The manager on a desktop that only exists in memory.

mod away;
mod bars;
mod crowd;
mod fake;
mod following;
mod gliding;
mod grasp;
mod keys;
mod known;
mod layers;
mod maximising;
mod minimise;
mod mouse;
mod overview;
mod pointing;
mod random;
mod returning;
mod sizes;
mod sliding;
mod tabs;
mod taking;
mod title_bar;

use std::cell::RefMut;

use super::*;
use crate::config::Action;
use crate::geom::vec2;
use fake::{DESKTOP, Desktop, FakeOs, Mood, monitor};

const FRAME: f64 = 0.01;
/// How often aura-win looks even if it hears nothing.
const RESYNC: f64 = 1.0;

fn without_bar(config: &str) -> Config {
    let mut config = Config::parse(config).unwrap();
    config.layout.bar_height = 0;
    config.layout.glide_time = 0;
    config
}

/// A desktop with aura-win on it.
struct Room {
    os: FakeOs,
    manager: Manager<FakeOs>,
    /// Whether aura-win hears when something happens.
    has_events: bool,
    /// Whether the screen is locked, so that nobody looks.
    is_locked: bool,
    looked_at: f64,
}

impl Room {
    /// Without a bar, and windows jump to their place. So everything is easy to calculate.
    fn with(config: &str, prepare: impl FnOnce(&mut Desktop)) -> Self {
        Self::with_config(without_bar(config), prepare)
    }

    fn with_bar(config: &str, prepare: impl FnOnce(&mut Desktop)) -> Self {
        let mut config = Config::parse(config).unwrap();
        config.layout.glide_time = 0;
        Self::with_config(config, prepare)
    }

    fn with_config(config: Config, prepare: impl FnOnce(&mut Desktop)) -> Self {
        let os = FakeOs::default();
        {
            let mut desktop = os.0.borrow_mut();
            desktop.now = 100.0;
            desktop.cursor = vec2(10.0, 10.0);
            desktop.has_cursor = true;
            desktop.monitors = vec![monitor("A", 0.0)];
            desktop.foreground = Some(DESKTOP);
            prepare(&mut desktop);
        }
        let mut room = Self {
            manager: Manager::new(os.clone(), config),
            os,
            has_events: true,
            is_locked: false,
            looked_at: f64::NEG_INFINITY,
        };
        room.wait(0.5);
        room
    }

    fn new() -> Self {
        Self::with("", |_| {})
    }

    fn desktop(&self) -> RefMut<'_, Desktop> {
        self.os.0.borrow_mut()
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            self.desktop().advance(FRAME);
            let now = self.desktop().now;
            let is_due = self.manager.due().is_some_and(|due| due <= now);
            if self.is_locked {
                continue;
            }
            if self.has_events || is_due || now - self.looked_at >= RESYNC {
                self.looked_at = now;
                self.manager.reconcile(now);
            }
        }
    }

    fn open(&mut self, name: &str) -> Handle {
        let handle = self.desktop().open(name);
        self.wait(0.2);
        handle
    }

    fn act(&mut self, action: &str) {
        let now = self.desktop().now;
        let action: Action = action.parse().unwrap();
        self.manager.perform(&action, now).unwrap();
        self.wait(0.3);
    }

    /// Somebody moves the mouse, and aura-win hears of that.
    fn point(&mut self, to: Vec2) {
        self.desktop().cursor = to;
        let now = self.desktop().now;
        self.manager.point(now);
        self.wait(0.2);
    }

    fn frame(&self, handle: Handle) -> Rect {
        self.desktop().frame(handle)
    }

    fn is_on_screen(&self, handle: Handle) -> bool {
        let frame = self.frame(handle);
        let desktop = self.desktop();
        desktop.monitors.iter().any(|m| m.area.overlaps(frame))
    }

    fn workspace(&self) -> usize {
        self.manager.shell.active_workspace() + 1
    }

    fn window(&self, handle: Handle) -> &crate::shell::Window {
        self.manager
            .shell
            .window(self.manager.ids[&handle])
            .unwrap()
    }

    /// How much aura-win asks for while somebody waits.
    fn requests_in(&mut self, seconds: f64) -> Vec<String> {
        self.desktop().requests.clear();
        self.wait(seconds);
        std::mem::take(&mut self.desktop().requests)
    }
}

const LEFT: Rect = Rect::new(10.0, 10.0, 945.0, 1020.0);
const RIGHT: Rect = Rect::new(965.0, 10.0, 945.0, 1020.0);
const WHOLE: Rect = Rect::new(10.0, 10.0, 1900.0, 1020.0);

#[test]
fn windows_become_tiles_and_make_room_for_each_other() {
    let mut room = Room::new();
    let a = room.open("a");
    assert_eq!(room.frame(a), WHOLE);
    let b = room.open("b");
    let mut frames = [room.frame(a), room.frame(b)];
    frames.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(frames, [LEFT, RIGHT]);
    room.desktop().close(b);
    room.wait(0.3);
    assert_eq!(room.frame(a), WHOLE);
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn once_everything_is_in_place_nothing_happens_any_more() {
    let mut room = Room::new();
    for name in ["a", "b", "c", "d"] {
        room.open(name);
    }
    room.act("workspace 2");
    room.open("e");
    room.wait(1.0);
    assert_eq!(room.requests_in(60.0), [""; 0]);
}

#[test]
fn it_works_without_any_events() {
    let mut room = Room::new();
    room.has_events = false;
    let a = room.open("a");
    let b = room.open("b");
    room.wait(2.0);
    assert_eq!(room.frame(a).w, LEFT.w);
    room.desktop().close(b);
    room.wait(2.0);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_program_that_hangs_holds_up_nobody() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().window(a).mood = Mood::Hung;
    let b = room.open("b");
    assert_eq!(room.frame(b).w, LEFT.w);
    assert_eq!(room.frame(a), WHOLE);
    // It has been told once, and that has to do.
    assert!(room.requests_in(30.0).is_empty());
    room.desktop().window(a).mood = Mood::Obedient;
    room.wait(1.1);
    assert_eq!(room.frame(a).w, LEFT.w);
}

#[test]
fn a_program_with_a_mind_of_its_own_gets_its_will_in_the_end() {
    let mut room = Room::new();
    let a = room.open("a");
    let least = vec2(1200.0, 700.0);
    room.desktop().window(a).mood = Mood::Stubborn(least);
    let b = room.open("b");
    room.wait(5.0);
    assert_eq!(room.frame(a).w, 1200.0);
    assert_eq!(room.frame(b).w, 690.0);
    assert!(room.requests_in(60.0).is_empty());

    let home = Rect::new(300.0, 300.0, 500.0, 400.0);
    room.desktop().window(b).mood = Mood::Restless(home);
    let requests = room.requests_in(60.0).len();
    assert!(requests < 100, "{requests}");
}

#[test]
fn windows_of_other_workspaces_are_out_of_sight_and_come_back() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("workspace 2");
    assert!(!room.is_on_screen(a));
    // Keys must not go to a window that nobody sees.
    assert_eq!(room.desktop().foreground, Some(DESKTOP));
    let b = room.open("b");
    assert!(room.is_on_screen(b));
    room.act("workspace 1");
    assert_eq!(room.frame(a), WHOLE);
    assert!(!room.is_on_screen(b));
    assert_eq!(room.desktop().foreground, Some(a));
}

#[test]
fn picking_a_window_on_another_workspace_goes_there() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("workspace 2");
    room.open("b");
    room.desktop().activate(a);
    room.wait(0.3);
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn closing_the_last_window_of_a_workspace_stays_there() {
    for close in ["close", "hide", "minimise"] {
        let mut room = Room::new();
        room.open("a");
        room.act("workspace 2");
        let b = room.open("b");
        // Windows gives the focus to the one on the other workspace.
        match close {
            "close" => room.desktop().close(b),
            "hide" => room.desktop().change(b, |look| look.is_shown = false),
            _ => room.desktop().change(b, |look| look.is_minimised = true),
        }
        room.wait(3.0);
        assert_eq!(room.workspace(), 2, "{close}");
        assert_eq!(room.desktop().foreground, Some(DESKTOP), "{close}");
    }
}

#[test]
fn a_window_that_loses_the_focus_before_it_disappears_does_not_take_anybody_along() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("workspace 2");
    let b = room.open("b");
    room.desktop().activate(a);
    room.wait(0.02);
    room.desktop().close(b);
    room.wait(1.0);
    assert_eq!(room.workspace(), 2);
}

#[test]
fn a_window_that_is_hidden_for_a_moment_stays_where_it_is() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    let frames = [room.frame(a), room.frame(b)];
    room.desktop().window(a).look.is_shown = false;
    room.wait(0.1);
    room.desktop().window(a).look.is_shown = true;
    assert!(room.requests_in(1.0).is_empty());
    assert_eq!([room.frame(a), room.frame(b)], frames);
}

#[test]
fn a_minimised_window_makes_room_and_comes_back_to_the_user() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    room.desktop().change(b, |look| look.is_minimised = true);
    room.wait(0.3);
    assert_eq!(room.frame(a), WHOLE);
    room.act("workspace 3");
    room.desktop().window(b).look.is_minimised = false;
    room.desktop().activate(b);
    room.wait(0.3);
    assert_eq!(room.workspace(), 3);
    assert_eq!(room.frame(b), WHOLE);
}

#[test]
fn windows_that_went_to_another_virtual_desktop_come_back_to_their_workspace() {
    let mut room = Room::new();
    let a = room.open("a");
    room.act("workspace 2");
    let b = room.open("b");
    for handle in [a, b] {
        room.desktop().change(handle, |look| look.is_cloaked = true);
    }
    room.wait(1.0);
    assert!(room.manager.apps.is_empty());
    for handle in [a, b] {
        room.desktop().window(handle).look.is_cloaked = false;
    }
    room.wait(0.5);
    assert_eq!(room.window(a).cell().workspace, 0);
    assert_eq!(room.window(b).cell().workspace, 1);
}

#[test]
fn a_margin_that_is_much_too_large_leaves_room_for_windows() {
    let mut room = Room::with("[layout]\nmargin = 60000\ngap = 60000", |_| {});
    let (a, b) = (room.open("a"), room.open("b"));
    room.wait(1.0);
    for window in [a, b] {
        let size = room.frame(window).size();
        assert!(size.x > 200.0 && size.y > 200.0, "{size:?}");
    }
}

/// Windows would show the old one again to give the focus to a window there.
#[test]
fn nobody_is_taken_back_from_another_virtual_desktop() {
    let mut room = Room::new();
    let windows = [room.open("a"), room.open("b"), room.open("c")];
    {
        let mut desktop = room.desktop();
        for window in windows {
            desktop.window(window).look.is_cloaked = true;
        }
        desktop.foreground = Some(DESKTOP);
    }
    let requests = room.requests_in(2.0);
    let is_for_window = |request: &String| request.starts_with("focus Some");
    assert!(!requests.iter().any(is_for_window), "{requests:?}");
}

#[test]
fn nobody_is_taken_back_by_a_wish_from_before_they_left() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    // Windows may need to be asked more than once, as after the end of a program.
    room.desktop().is_focus_locked = true;
    room.desktop().close(b);
    room.desktop().foreground = Some(DESKTOP);
    let requests = room.requests_in(0.02);
    assert!(requests.contains(&format!("focus {:?}", Some(a))));
    room.desktop().window(a).look.is_cloaked = true;
    let requests = room.requests_in(2.0);
    let is_for_window = |request: &String| request.starts_with("focus Some");
    assert!(!requests.iter().any(is_for_window), "{requests:?}");
}

#[test]
fn dialogs_float_where_they_open_and_go_with_their_window() {
    let mut room = Room::new();
    let a = room.open("a");
    let dialog = {
        let mut desktop = room.desktop();
        let dialog = desktop.open("a");
        let window = desktop.window(dialog);
        window.look.owner = Some(a);
        window.set_frame(Rect::new(400.0, 300.0, 500.0, 200.0));
        dialog
    };
    room.wait(0.3);
    let place = Rect::new(400.0, 300.0, 500.0, 200.0);
    assert_eq!(room.frame(dialog), place);
    assert_eq!(room.frame(a), WHOLE);
    room.act("workspace 2");
    assert!(!room.is_on_screen(dialog) && !room.is_on_screen(a));
    room.act("workspace 1");
    assert_eq!(room.frame(dialog), place);
}

#[test]
fn a_floating_window_may_move_and_resize_itself() {
    let mut room = Room::with("[[rule]]\napp-id = \"f\"\nfloating = true", |_| {});
    let f = room.open("f");
    let place = Rect::new(700.0, 200.0, 333.0, 222.0);
    room.desktop().window(f).set_frame(place);
    assert!(room.requests_in(2.0).is_empty());
    assert_eq!(room.window(f).slot(), place);
}

#[test]
fn floating_windows_stay_in_front_of_tiles() {
    let mut room = Room::with("[[rule]]\napp-id = \"f\"\nfloating = true", |_| {});
    let a = room.open("a");
    let f = room.open("f");
    room.desktop().activate(a);
    room.wait(0.2);
    assert_eq!(room.desktop().windows[0].handle, f);
    assert_eq!(room.desktop().foreground, Some(a));
    assert!(room.requests_in(10.0).is_empty());
}

#[test]
fn a_tile_can_be_dragged_onto_another_one() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    let (left, right) = match room.frame(a).x < room.frame(b).x {
        true => (a, b),
        false => (b, a),
    };
    room.desktop().cursor = vec2(400.0, 20.0);
    room.desktop().window(left).look.is_in_hand = true;
    room.wait(0.1);
    room.desktop().cursor = vec2(1880.0, 500.0);
    room.desktop()
        .window(left)
        .set_frame(LEFT.translated(vec2(1480.0, 480.0)));
    // Nobody pulls it out of the hand.
    let name = format!("{left:?}");
    let requests = room.requests_in(3.0);
    assert!(!requests.iter().any(|request| request.contains(&name)));
    room.desktop().window(left).look.is_in_hand = false;
    room.wait(0.5);
    assert_eq!(room.frame(right).w, LEFT.w);
    assert!(room.frame(left).x > room.frame(right).x);
}

#[test]
fn dragging_an_edge_resizes_what_is_next_to_it() {
    let mut room = Room::new();
    room.open("a");
    let b = room.open("b");
    let a = room.manager.apps.values().find(|app| app.handle != b);
    let a = a.unwrap().handle;
    let (left, right) = match room.frame(a).x < room.frame(b).x {
        true => (a, b),
        false => (b, a),
    };
    room.desktop().window(left).look.is_in_hand = true;
    room.wait(0.1);
    let wider = Rect::new(10.0, 10.0, 1145.0, 1020.0);
    room.desktop().window(left).set_frame(wider);
    room.wait(0.1);
    room.desktop().window(left).look.is_in_hand = false;
    room.wait(0.5);
    assert!((room.frame(left).w - 1145.0).abs() <= 1.0);
    assert!((room.frame(right).w - 745.0).abs() <= 1.0);
}

#[test]
fn a_video_can_fill_the_screen() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    room.desktop().activate(a);
    room.wait(0.2);
    let before = room.frame(a);
    let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    room.desktop().window(a).look.has_caption = false;
    room.desktop().window(a).look.can_resize = false;
    room.desktop().window(a).set_frame(screen);
    room.wait(1.0);
    assert_eq!(room.frame(a), screen);
    room.desktop().window(a).look.has_caption = true;
    room.desktop().window(a).look.can_resize = true;
    room.desktop().window(a).set_frame(before);
    room.wait(1.0);
    assert_eq!(room.frame(a), before);
    assert_eq!(room.frame(b).w, before.w);
}

#[test]
fn a_tile_without_a_title_bar_that_has_all_the_room_is_no_video() {
    let config = "[layout]\nmargin = 0";
    let mut room = Room::with(config, |desktop| {
        desktop.monitors[0].usable = desktop.monitors[0].area;
    });
    let a = room.desktop().open("a");
    room.desktop().window(a).look.has_caption = false;
    room.wait(2.0);
    assert_eq!(room.frame(a), Rect::new(0.0, 0.0, 1920.0, 1080.0));
    let state = room.manager.report().unwrap();
    assert!(!state.contains("\"fullscreen\":\"real\""), "{state}");
    room.open("b");
    assert!(room.frame(a).w < 1000.0);
}

#[test]
fn what_is_not_ours_to_move_is_left_alone() {
    let rule = "[[rule]]\nclass = \"game window\"\nignore = true";
    let mut room = Room::with(rule, |_| {});
    let game = room.open("game");
    let admin = room.desktop().open("admin");
    room.desktop().window(admin).is_elevated = true;
    let frames = [room.frame(game), room.frame(admin)];
    assert!(room.requests_in(5.0).is_empty());
    assert_eq!([room.frame(game), room.frame(admin)], frames);
    // The key does not close another window instead.
    let now = room.desktop().now;
    room.open("a");
    room.desktop().activate(game);
    room.wait(0.2);
    assert!(room.manager.perform(&Action::Close, now + 9.0).is_err());
}

#[test]
fn a_rule_opens_windows_elsewhere_without_taking_the_user_there() {
    let rule = "[[rule]]\napp-id = \"mail\"\nworkspace = 4";
    let mut room = Room::with(rule, |_| {});
    let a = room.open("a");
    let mail = room.open("mail");
    room.wait(1.0);
    assert_eq!(room.workspace(), 1);
    assert_eq!(room.window(mail).cell().workspace, 3);
    assert_eq!(room.desktop().foreground, Some(a));
    assert!(!room.is_on_screen(mail));
    room.desktop().activate(mail);
    room.wait(2.0);
    room.desktop().activate(mail);
    room.wait(1.0);
    assert_eq!(room.workspace(), 4);
}

#[test]
fn windows_that_were_there_before_stay_on_their_screen() {
    let mut handles = Vec::new();
    let room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
        let (a, b) = (desktop.open("a"), desktop.open("b"));
        let place = Rect::new(2500.0, 100.0, 400.0, 300.0);
        desktop.window(b).set_frame(place);
        handles = vec![a, b];
    });
    assert_eq!(room.frame(handles[0]), WHOLE);
    let there = WHOLE.translated(vec2(1920.0, 0.0));
    assert_eq!(room.frame(handles[1]), there);
    assert_eq!(room.manager.shell.active_screen(), 1);
}

#[test]
fn a_screen_that_comes_back_gets_its_windows_back() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    room.act("workspace 2");
    let b = room.open("b");
    let there = WHOLE.translated(vec2(1920.0, 0.0));
    assert_eq!([room.frame(a), room.frame(b)], [WHOLE, there]);

    room.desktop().monitors.pop();
    // Windows moves them by itself when that happens.
    room.desktop()
        .window(b)
        .set_frame(Rect::new(500.0, 100.0, 900.0, 700.0));
    room.wait(3.0);
    assert_eq!(room.frame(a), WHOLE);
    assert!(!room.is_on_screen(b));

    room.desktop().monitors.push(monitor("B", 1920.0));
    room.wait(3.0);
    assert_eq!([room.frame(a), room.frame(b)], [WHOLE, there]);
}

#[test]
fn monitors_that_only_flicker_change_nothing() {
    let mut room = Room::with("", |desktop| {
        desktop.monitors.push(monitor("B", 1920.0));
    });
    let a = room.open("a");
    let monitors = room.desktop().monitors.clone();
    room.desktop().monitors.clear();
    room.wait(5.0);
    room.desktop().monitors = monitors[..1].to_vec();
    room.wait(0.6);
    room.desktop().monitors = monitors;
    assert!(room.requests_in(5.0).is_empty());
    assert_eq!(room.frame(a), WHOLE);
}

#[test]
fn a_bar_makes_tiles_smaller_at_once() {
    let mut room = Room::new();
    let a = room.open("a");
    room.desktop().monitors[0].usable = Rect::new(0.0, 30.0, 1920.0, 1010.0);
    room.wait(0.1);
    assert_eq!(room.frame(a), Rect::new(10.0, 40.0, 1900.0, 990.0));
}

#[test]
fn the_focused_window_has_the_border() {
    let mut room = Room::new();
    let a = room.open("a");
    let b = room.open("b");
    let marked = |room: &Room| [a, b].map(|h| room.desktop().window(h).has_border);
    assert_eq!(marked(&room), [false, true]);
    room.desktop().activate(a);
    room.wait(0.2);
    assert_eq!(marked(&room), [true, false]);
}

#[test]
fn all_other_windows_have_a_border_of_their_own() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    let config = room.manager.config().clone();
    let colors = |room: &Room| [a, b].map(|window| room.desktop().window(window).border);
    let wanted = [config.border_unfocused, config.border_focused];
    assert_eq!(colors(&room), wanted);
    room.manager.reconfigure(Config {
        border_unfocused: None,
        ..config.clone()
    });
    assert_eq!(colors(&room), [None, config.border_focused]);
    // One that is not managed any more looks as before.
    room.manager.reconfigure(config);
    room.desktop().change(a, |look| look.is_minimised = true);
    room.wait(1.0);
    assert_eq!(colors(&room)[0], None);
}

#[test]
fn windows_without_the_focus_can_be_less_opaque() {
    let mut room = Room::new();
    let (a, b) = (room.open("a"), room.open("b"));
    let shares = |room: &Room| [a, b].map(|window| room.desktop().window(window).opacity);
    assert_eq!(shares(&room), [None; 2]);
    let config = room.manager.config().clone();
    room.manager.reconfigure(Config {
        opacity_unfocused: 0.9,
        ..config.clone()
    });
    assert_eq!(shares(&room), [Some(0.9), Some(1.0)]);
    room.desktop().activate(a);
    room.wait(0.2);
    assert_eq!(shares(&room), [Some(1.0), Some(0.9)]);
    // A film is not to get darker because somebody looks at something else.
    room.act("toggle-fullscreen");
    room.act("workspace 2");
    assert_eq!(shares(&room), [Some(1.0), Some(0.9)]);
    room.manager.reconfigure(config);
    assert_eq!(shares(&room), [None; 2]);
}

/// Also without any window or monitor, because one may have to get away from the computer then.
#[test]
fn the_screen_can_be_locked_and_switched_off() {
    let mut room = Room::new();
    let a = room.open("a");
    room.wait(1.0);
    let before = room.frame(a);
    for _ in 0..2 {
        room.desktop().requests.clear();
        room.act("lock");
        room.act("screens-off");
        assert_eq!(room.desktop().requests, ["lock", "screens off"]);
        assert_eq!(room.frame(a), before);
        room.desktop().monitors.clear();
        room.wait(1.0);
    }
}

#[test]
fn it_gives_up_if_windows_does_not_hand_over_the_focus() {
    let mut room = Room::new();
    room.open("a");
    room.open("b");
    room.wait(2.0);
    room.desktop().is_focus_locked = true;
    room.act("focus left");
    room.act("focus right");
    room.wait(5.0);
    assert!(room.requests_in(60.0).is_empty());
}

#[test]
fn a_window_keeps_the_note_where_it_came_from() {
    let mut room = Room::new();
    let a = room.desktop().open("a");
    let home = room.desktop().window(a).look.outer;
    room.wait(0.3);
    room.desktop().change(a, |look| look.is_minimised = true);
    room.wait(0.3);
    room.desktop().window(a).look.is_minimised = false;
    room.wait(0.3);
    assert_eq!(room.desktop().window(a).home, Some(home));
}

#[test]
fn programs_can_ask_what_there_is() {
    let mut room = Room::new();
    room.open("a");
    room.act("send-to 3");
    room.open("b");
    let report: serde_json::Value = serde_json::from_str(&room.manager.report().unwrap()).unwrap();
    let windows = report["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0]["app_id"], "a");
    assert_eq!(windows[0]["workspace"], 3);
    assert_eq!(windows[0]["is_visible"], false);
    assert_eq!(windows[1]["is_focused"], true);
    assert_eq!(report["workspaces"][2]["windows"], 1);
}
