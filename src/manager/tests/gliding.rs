//! When one sees how a window gets to its place, and when it is just there.

use super::away::Habit;
use super::*;

const TIME: f64 = 0.15;
/// Until a window has arrived, and somebody has seen that.
const ALL: f64 = 0.5;

fn gliding(more: &str) -> Room {
    let mut config = without_bar(more);
    config.layout.glide_time = 150;
    Room::with_config(config, |_| {})
}

impl Room {
    fn act_at_once(&mut self, action: &str) {
        let now = self.desktop().now;
        let action: Action = action.parse().unwrap();
        self.manager.perform(&action, now).unwrap();
    }

    /// How often a window has been asked to glide and to jump since the last time.
    fn asked(&mut self, windows: &[Handle]) -> Vec<[usize; 2]> {
        let requests = std::mem::take(&mut self.desktop().requests);
        let count = |window: &Handle, how: &str| {
            let name = format!("for {window:?}");
            let own = requests.iter().filter(|r| r.ends_with(&name));
            own.filter(|request| request.starts_with(how)).count()
        };
        let both = |window: &Handle| [count(window, "Glide"), count(window, "Place")];
        windows.iter().map(both).collect()
    }

    /// Two tiles, from the left to the right. The right one has the focus.
    fn side_by_side(&mut self) -> [Handle; 2] {
        let mut both = [self.open("a"), self.open("b")];
        self.wait(ALL);
        both.sort_by(|a, b| self.frame(*a).x.total_cmp(&self.frame(*b).x));
        assert_eq!(both.map(|window| self.frame(window)), [LEFT, RIGHT]);
        self.desktop().activate(both[1]);
        self.wait(0.1);
        self.desktop().requests.clear();
        both
    }
}

const ONLY_GLIDES: [usize; 2] = [1, 0];
const ONLY_JUMPS: [usize; 2] = [0, 1];

#[test]
fn tiles_glide_when_a_key_moves_or_resizes_them() {
    let mut room = gliding("");
    let both = room.side_by_side();
    for action in ["move left", "toggle-split", "resize up", "toggle-split"] {
        let before = both.map(|window| room.frame(window));
        room.act_at_once(action);
        room.wait(ALL);
        assert_eq!(room.asked(&both), [ONLY_GLIDES; 2], "{action}");
        let after = both.map(|window| room.frame(window));
        assert!(before[0] != after[0] && before[1] != after[1], "{action}");
    }
    // Nobody has to ask for it a second time.
    let requests = room.requests_in(5.0);
    assert!(requests.is_empty(), "{requests:?}");
}

/// Windows itself shows how it opens, and that is in front of everything.
#[test]
fn a_new_window_is_at_its_tile_at_once_and_the_others_glide() {
    let mut room = gliding("");
    let a = room.open("a");
    room.wait(ALL);
    room.asked(&[]);
    let b = room.desktop().open("b");
    room.wait(ALL);
    assert_eq!(room.asked(&[a, b]), [ONLY_GLIDES, ONLY_JUMPS]);
    assert!([LEFT, RIGHT].contains(&room.frame(b)));
    room.act_at_once("toggle-split");
    room.wait(ALL);
    assert_eq!(room.asked(&[a, b]), [ONLY_GLIDES; 2]);
}

#[test]
fn a_window_that_comes_back_is_at_its_tile_at_once() {
    let mut room = gliding("");
    let [a, b] = room.side_by_side();
    room.act_at_once("minimise");
    room.wait(1.0);
    assert_eq!(room.asked(&[a]), [ONLY_GLIDES]);
    room.act_at_once("restore");
    room.wait(1.0);
    assert_eq!(room.asked(&[a, b]), [ONLY_GLIDES, ONLY_JUMPS]);
    // Nobody misses it as long as it is only away for a moment, but it opens all the same.
    room.desktop().window(b).look.is_shown = false;
    room.wait(0.1);
    room.desktop().window(b).look.is_shown = true;
    let elsewhere = LEFT.translated(vec2(60.0, 40.0));
    room.desktop().window(b).look.frame = elsewhere;
    room.desktop().window(b).look.outer = elsewhere;
    room.wait(1.0);
    let [[glides, jumps]] = room.asked(&[b])[..] else {
        panic!("there is one window");
    };
    assert!(glides == 0 && jumps > 0);
    assert!([LEFT, RIGHT].contains(&room.frame(b)));
}

/// They are all there already, and nothing opens.
#[test]
fn windows_glide_when_aura_starts() {
    let mut config = without_bar("");
    config.layout.glide_time = 150;
    let mut windows = Vec::new();
    let mut room = Room::with_config(config, |desktop| {
        windows = ["a", "b"].map(|name| desktop.open(name)).into();
    });
    room.wait(ALL);
    assert_eq!(room.asked(&windows), [ONLY_GLIDES; 2]);
}

/// Some terminals can be told to be on top of everything. Nobody could see them glide there.
#[test]
fn a_window_that_is_always_on_top_glides_as_well() {
    let mut room = gliding("");
    let a = room.open("a");
    room.wait(ALL);
    room.asked(&[]);
    let b = room.desktop().open("b");
    room.desktop().window(b).look.is_on_top = true;
    room.wait(ALL);
    assert_eq!(room.asked(&[a, b]), [ONLY_GLIDES, ONLY_JUMPS]);
    assert!(!room.desktop().window(b).look.is_on_top);
    room.act_at_once("toggle-split");
    room.wait(ALL);
    assert_eq!(room.asked(&[a, b]), [ONLY_GLIDES; 2]);
}

/// It would be in front of its own picture otherwise.
#[test]
fn a_floating_window_is_only_put_on_top_once_it_has_arrived() {
    let mut room = gliding("");
    room.open("a");
    let b = room.open("b");
    room.wait(ALL);
    let is_on_top = |room: &Room| room.desktop().window(b).look.is_on_top;
    for action in [
        "toggle-floating",
        "move left",
        "resize up",
        "toggle-floating",
    ] {
        let before = is_on_top(&room);
        room.act_at_once(action);
        let is_floating = room.window(b).is_floating();
        for _ in 0..3 {
            room.wait(0.05);
            assert_eq!(is_on_top(&room), before, "{action}");
        }
        room.wait(0.2);
        assert_eq!(is_on_top(&room), is_floating, "{action}");
    }
    assert!(room.requests_in(5.0).is_empty());
}

/// The new one belongs in front of it, but is not on top yet.
#[test]
fn a_floating_window_stays_on_top_while_another_one_begins_to_float() {
    let mut room = gliding("[[rule]]\napp-id = \"video\"\nfloating = true");
    let video = room.open("video");
    let b = room.open("b");
    room.wait(ALL);
    room.desktop().requests.clear();
    room.act_at_once("toggle-floating");
    for _ in 0..20 {
        room.wait(0.05);
        assert!(room.desktop().window(video).look.is_on_top);
    }
    assert!(room.window(b).is_floating() && room.frame(b).overlaps(room.frame(video)));
    assert_eq!(room.desktop().windows[0].handle, b);
    let name = format!("{video:?}");
    let requests = room.desktop().requests.clone();
    assert!(
        !requests.iter().any(|it| it.contains(&name)),
        "{requests:?}"
    );
}

/// Its program may be busy, or not want to.
#[test]
fn nobody_waits_long_for_a_window_that_stays_on_top() {
    let mut room = gliding("");
    let a = room.open("a");
    let b = room.desktop().open("b");
    room.desktop().window(b).mood = Mood::Vain;
    room.wait(ALL);
    let both = [a, b].map(|window| room.frame(window));
    assert!(both == [LEFT, RIGHT] || both == [RIGHT, LEFT], "{both:?}");
    // It gets its will after some time.
    room.wait(20.0);
    let requests = room.requests_in(5.0);
    assert!(requests.is_empty(), "{requests:?}");
    room.act("toggle-split");
    room.wait(ALL);
    assert_eq!(room.frame(a).w, room.frame(b).w);
}

/// Its program does everything at once then, and nobody knows from where.
#[test]
fn a_maximised_window_jumps_to_its_tile() {
    let mut room = gliding("");
    let a = room.desktop().open("a");
    room.desktop().maximise(a);
    room.open("b");
    room.wait(ALL);
    let own = format!("{a:?}");
    let requests = std::mem::take(&mut room.desktop().requests);
    let own: Vec<_> = requests.iter().filter(|r| r.contains(&own)).collect();
    assert!(own[0].starts_with("Restore") && own[1].starts_with("Place"));
    assert!([LEFT, RIGHT].contains(&room.frame(a)));
}

/// It is the view that moves, with everything in it.
#[test]
fn windows_of_another_workspace_do_not_glide_themselves() {
    let mut room = gliding("");
    let [left, right] = room.side_by_side();
    room.act_at_once("workspace 2");
    room.wait(ALL);
    assert!(!room.is_on_screen(left) && !room.is_on_screen(right));
    room.act_at_once("workspace 1");
    room.wait(ALL);
    assert_eq!([room.frame(left), room.frame(right)], [LEFT, RIGHT]);
    let requests = std::mem::take(&mut room.desktop().requests);
    assert!(
        !requests.iter().any(|r| r.starts_with("Glide")),
        "{requests:?}"
    );
}

#[test]
fn an_edge_that_somebody_takes_while_the_window_glides_can_be_pulled() {
    for [there, back] in [["resize left", "resize right"], ["toggle-split"; 2]] {
        for wait in (6..30).map(|step| f64::from(step) * 0.01) {
            let mut room = gliding("");
            let [left, right] = room.side_by_side();
            room.act_at_once(there);
            room.wait(ALL);
            room.act_at_once(back);
            room.wait(wait);
            let size = room.frame(left).size();
            room.take(left, vec2(size.x - 2.0, size.y * 0.5));
            room.pull_corner(left, vec2(-150.0, 0.0));
            room.release(left);
            room.wait(ALL);
            let [l, r] = [left, right].map(|window| room.frame(window));
            assert!((r.x - l.max().x - 10.0).abs() <= 2.0, "{l:?} {r:?}");
            let narrower = LEFT.w - l.w;
            assert!(
                (100.0..=200.0).contains(&narrower),
                "{back} after {wait}: {l:?}"
            );
        }
    }
}

/// The two on the right share what the left one leaves, so the one in the middle moves as a whole.
#[test]
fn a_tile_that_an_edge_pushes_away_does_not_lag_behind() {
    let mut room = gliding("");
    let left = room.open("a");
    room.wait(ALL);
    let mut others = ["b", "c"].map(|name| {
        room.desktop().cursor = vec2(1900.0, 500.0);
        let window = room.open(name);
        room.wait(ALL);
        window
    });
    room.act("toggle-split");
    room.wait(ALL);
    others.sort_by(|a, b| room.frame(*a).x.total_cmp(&room.frame(*b).x));
    let [middle, _] = others;
    let before = room.frame(middle);
    room.take(left, vec2(940.0, 500.0));
    room.desktop().requests.clear();
    room.pull_corner(left, vec2(-300.0, 0.0));
    room.wait(0.03);
    let (edge, after) = (room.frame(left).max().x, room.frame(middle));
    assert!(
        (after.x - edge - 10.0).abs() <= 1.0,
        "{after:?} is not at {edge}"
    );
    assert!(
        after.max().x < before.max().x - 100.0,
        "{before:?} {after:?}"
    );
    let requests = std::mem::take(&mut room.desktop().requests);
    assert!(
        !requests.iter().any(|r| r.starts_with("Glide")),
        "{requests:?}"
    );
}

#[test]
fn a_window_that_somebody_takes_meanwhile_is_theirs() {
    use crate::manager::Purpose;
    let mut room = gliding("[[rule]]\napp-id = \"f\"\nfloating = true");
    let f = room.open("f");
    room.wait(ALL);
    let start = room.frame(f);
    room.act_at_once("move right");
    room.wait(0.03);
    let now = room.desktop().now;
    let at = room.frame(f).center();
    room.desktop().cursor = at;
    room.manager.grasp(f, at, Purpose::Carry, now);
    let to = vec2(400.0, 700.0);
    room.desktop().cursor = to;
    room.wait(0.1);
    let held = room.frame(f);
    assert!(
        (held.center() - to).length() < 60.0,
        "{held:?} from {start:?}"
    );
    room.wait(TIME * 2.0);
    assert_eq!(room.frame(f), held);
}

#[test]
fn a_program_that_hangs_is_there_as_soon_as_it_goes_on() {
    let mut room = gliding("");
    let [left, right] = room.side_by_side();
    room.desktop().window(left).mood = Mood::Hung;
    room.act_at_once("move left");
    room.wait(2.0);
    assert_eq!([room.frame(left), room.frame(right)], [LEFT, LEFT]);
    room.desktop().window(left).mood = Mood::Obedient;
    room.wait(0.1);
    assert_eq!(room.frame(left), RIGHT);
}

#[test]
fn it_can_be_turned_off() {
    let mut room = gliding("");
    let [left, right] = room.side_by_side();
    room.manager
        .reconfigure(without_bar("[layout]\nglide-time = 0"));
    room.act_at_once("move left");
    room.wait(0.05);
    assert_eq!([room.frame(left), room.frame(right)], [RIGHT, LEFT]);
}

/// One sees it glide only once, however long it takes.
#[test]
fn a_slow_program_is_asked_again_without_a_show() {
    let mut room = gliding("");
    let [left, right] = room.side_by_side();
    room.desktop().window(left).mood = Mood::Slow(0.3);
    room.act_at_once("move left");
    room.wait(2.0);
    assert_eq!([room.frame(left), room.frame(right)], [RIGHT, LEFT]);
    let asked = room.asked(&[left, right]);
    assert_eq!((asked[0][0], asked[1]), (1, ONLY_GLIDES));
    assert!((1..=3).contains(&asked[0][1]), "{asked:?}");
}

/// A game may leave so little of the graphics card that it takes a while until nobody sees what a
/// window does. It cannot be to blame for anything before that.
#[test]
fn nobody_gets_impatient_with_a_window_that_has_not_heard_of_it() {
    for load in [0.1, 0.3, 1.0] {
        let mut room = gliding("");
        let both = room.side_by_side();
        room.desktop().load = load;
        for action in ["move left", "toggle-split", "resize up", "toggle-split"] {
            room.act_at_once(action);
            room.wait(ALL + load);
            assert_eq!(room.asked(&both), [ONLY_GLIDES; 2], "{action} {load}");
        }
        // Once it has heard of it, it has as much time as always, and is asked again after that.
        room.desktop().window(both[0]).mood = Mood::Slow(0.3);
        room.act_at_once("toggle-split");
        room.wait(load);
        assert_eq!(room.asked(&both[..1]), [ONLY_GLIDES]);
        room.wait(0.3);
        assert!(room.asked(&both[..1])[0][1] > 0);
        room.wait(3.0);
        assert!(room.requests_in(1.0).is_empty());
    }
}

/// Windows still moves them around itself then, which would only get in the way.
#[test]
fn windows_jump_while_monitors_change() {
    let mut room = gliding("");
    let [left, right] = room.side_by_side();
    let mut monitor = room.desktop().monitors[0].clone();
    for area in [&mut monitor.area, &mut monitor.usable] {
        area.w *= 2.0;
    }
    room.desktop().change_monitors(vec![monitor], Habit::Moves);
    room.wait(2.0);
    assert_eq!(room.frame(left), Rect::new(10.0, 10.0, 1905.0, 1020.0));
    assert_eq!(room.frame(right), Rect::new(1925.0, 10.0, 1905.0, 1020.0));
    let requests = std::mem::take(&mut room.desktop().requests);
    assert!(
        !requests.iter().any(|r| r.starts_with("Glide")),
        "{requests:?}"
    );
}
