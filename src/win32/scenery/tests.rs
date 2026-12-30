use super::*;
use crate::config::Color;
use crate::geom::vec2;
use crate::shell::CELLS;

const A: Handle = Handle(1);
const B: Handle = Handle(2);
const NEAR: Rect = Rect::new(10.0, 10.0, 945.0, 1020.0);
const TIME: f64 = 0.2;
const CURSOR: Vec2 = vec2(700.0, 400.0);
/// Without the overview, and with it.
const CELL_SIZE: Vec2 = vec2(1920.0, 1040.0);
const STEP: Vec2 = vec2(1944.0, 1064.0);
/// Bars take up space above every part, so this is not quite the same across and down.
const ZOOM: Vec2 = vec2(0.3, 0.29);

fn cell(number: usize) -> What {
    What::Cell { screen: 0, number }
}

/// Where the overview shows what is there on the screen.
fn far(near: Rect) -> Rect {
    let corner = near.min() + STEP;
    let place = corner.scale(ZOOM) + vec2(60.0, 40.0);
    Rect::from_min_size(place, near.size().scale(ZOOM))
}

fn beside(rect: Rect) -> Rect {
    rect.translated(vec2(rect.w + 10.0, 0.0))
}

/// Two windows next to each other, the second one in front.
fn overview(is_open: bool) -> Overview {
    let cells = (0..CELLS).map(|number| {
        let at = vec2((number % 3) as f64 - 1.0, (number / 3) as f64 - 1.0);
        (cell(number), Rect::from_min_size(at.scale(STEP), CELL_SIZE))
    });
    let windows = [(What::Window(A), NEAR), (What::Window(B), beside(NEAR))];
    let thing = |(what, near)| Thing {
        what,
        near,
        within: Rect::from_min_size(Vec2::ZERO, CELL_SIZE),
        place: if is_open { far(near) } else { near },
        screen: 0,
    };
    Overview {
        is_open,
        area: Rect::new(0.0, 0.0, 1920.0, 1080.0),
        things: cells.chain(windows).map(thing).collect(),
        chosen: vec![cell(4)],
        marked: Some(What::Window(A)),
        carried: None,
        time: TIME,
        accent: Color::default(),
    }
}

fn open() -> Scenery {
    let mut scenery = Scenery::new(overview(true), 5.0);
    scenery.change(overview(true), 5.0, CURSOR);
    scenery
}

fn wait(scenery: &mut Scenery, from: f64) {
    (0..60).for_each(|step| scenery.go_on(from + f64::from(step) / 60.0));
    assert!(!scenery.is_moving());
}

fn at_rest() -> Scenery {
    let mut scenery = open();
    wait(&mut scenery, 5.0);
    scenery
}

/// Where one sees this, wherever the cursor is.
fn seen(scenery: &Scenery, is_it: impl Fn(Paint) -> bool, cursor: Vec2) -> Vec<Rect> {
    let strokes = scenery.strokes(cursor).into_iter();
    let shown = strokes.filter(|it| is_it(it.paint) && it.opacity > 0.0);
    shown.map(|it| it.place).collect()
}

fn place_with(scenery: &Scenery, window: Handle, cursor: Vec2) -> Rect {
    let all = seen(scenery, |paint| paint == Paint::Window(window), cursor);
    assert_eq!(all.len(), 1);
    all[0]
}

fn place(scenery: &Scenery, window: Handle) -> Rect {
    place_with(scenery, window, CURSOR)
}

fn sides(scenery: &Scenery) -> Vec<Rect> {
    let is_side = |paint| matches!(paint, Paint::Edge | Paint::Side);
    seen(scenery, is_side, CURSOR)
}

fn is_at(place: Rect, goal: Rect) -> bool {
    let off = [place.min() - goal.min(), place.max() - goal.max()];
    off.iter().all(|off| off.length() < 2.0)
}

#[test]
fn it_begins_with_what_was_there_before_and_everything_glides_from_there() {
    let mut scenery = Scenery::new(overview(true), 5.0);
    assert_eq!(place(&scenery, A), NEAR);
    assert_eq!(scenery.floor().1, 0.0);
    scenery.change(overview(true), 5.0, CURSOR);
    scenery.go_on(5.0);
    assert_eq!(place(&scenery, A), NEAR);
    assert!(scenery.is_moving());
    let mut last = NEAR;
    for step in 1..=20 {
        scenery.go_on(5.0 + f64::from(step) / 60.0);
        let now = place(&scenery, A);
        assert!(now.w <= last.w && now.x >= last.x - 0.5);
        last = now;
    }
    assert!(is_at(last, far(NEAR)) && is_at(place(&scenery, B), far(beside(NEAR))));
    assert!(!scenery.is_moving() && scenery.floor().1 == 1.0);
}

#[test]
fn the_parts_of_a_workspace_appear_where_they_belong() {
    let mut scenery = open();
    let before = scenery.floor().0.to_vec();
    assert_eq!(before.len(), CELLS + 1);
    for (number, stroke) in before[..CELLS].iter().enumerate() {
        assert!(is_at(stroke.place, overview(true).things[number].place));
    }
    assert_eq!(before[CELLS].place, before[4].place);
    let mut last = 0.0;
    for step in 1..=20 {
        scenery.go_on(5.0 + f64::from(step) / 60.0);
        let (strokes, presence) = scenery.floor();
        assert!(strokes == before && presence >= last);
        last = presence;
    }
    assert_eq!(last, 1.0);
    // They do not go anywhere when it closes either.
    scenery.change(overview(false), 9.0, CURSOR);
    scenery.go_on(9.1);
    let (strokes, presence) = scenery.floor();
    assert!(strokes == before && presence < 1.0);
}

#[test]
fn nobody_can_hold_it_up_by_changing_something_all_the_time() {
    let mut scenery = open();
    for step in 1..=30 {
        let now = 5.0 + f64::from(step) / 60.0;
        let marked = [A, B][step as usize % 2];
        let next = Overview {
            marked: Some(What::Window(marked)),
            ..overview(true)
        };
        scenery.change(next, now, CURSOR);
        scenery.go_on(now);
    }
    assert!(!scenery.is_moving());
    assert!(is_at(place(&scenery, A), far(NEAR)));
}

#[test]
fn it_ends_with_what_is_there_afterwards() {
    let mut scenery = at_rest();
    // Somebody has gone to the part on the right.
    let mut gone = overview(false);
    for thing in &mut gone.things {
        thing.near = thing.near.translated(vec2(-STEP.x, 0.0));
        thing.place = thing.near;
    }
    scenery.change(gone, 9.0, CURSOR);
    scenery.go_on(9.0);
    assert!(scenery.is_moving() && !scenery.is_open());
    assert!(is_at(place(&scenery, A), far(NEAR)), "it does not jump");
    wait(&mut scenery, 9.0);
    assert_eq!(place(&scenery, A), NEAR.translated(vec2(-STEP.x, 0.0)));
    assert_eq!(scenery.floor().1, 0.0);
}

#[test]
fn whoever_changes_their_mind_sees_it_turn() {
    let mut scenery = open();
    scenery.go_on(5.06);
    let half = place(&scenery, A);
    assert!(half.w < NEAR.w - 100.0 && half.w > far(NEAR).w + 20.0);
    scenery.change(overview(false), 5.06, CURSOR);
    scenery.go_on(5.06);
    assert_eq!(place(&scenery, A), half);
}

#[test]
fn a_window_in_the_hand_is_where_the_cursor_is() {
    let mut scenery = at_rest();
    let mut held = overview(true);
    let (hold, size) = (vec2(30.0, 18.0), vec2(180.0, 198.0));
    held.carried = Some((A, hold));
    held.things.swap(CELLS, CELLS + 1);
    held.things[CELLS + 1].place = Rect::from_min_size(CURSOR - hold, size);
    scenery.change(held.clone(), 9.0, CURSOR);
    scenery.go_on(9.0);
    assert!(is_at(place(&scenery, A), far(NEAR)), "it does not jump");
    assert!(scenery.is_carrying());
    let front = scenery.strokes(CURSOR).pop().unwrap();
    assert_eq!((front.paint, front.opacity), (Paint::Window(A), CARRIED));
    let away = CURSOR + vec2(300.0, -200.0);
    let moved = far(NEAR).translated(away - CURSOR);
    assert!(is_at(place_with(&scenery, A, away), moved));
    scenery.go_on(9.5);
    let there = Rect::from_min_size(away - hold, size);
    assert_eq!(place_with(&scenery, A, away), there);
    // The mouse may have gone on since somebody has said where the window is.
    scenery.change(held, 9.6, away);
    assert_eq!(place_with(&scenery, A, away), there);
    // Once it is dropped it glides from there, and does not follow the mouse any more.
    scenery.change(overview(true), 9.7, away);
    scenery.go_on(9.7);
    assert!(is_at(place(&scenery, A), there), "it does not jump");
    scenery.go_on(10.2);
    assert!(is_at(place(&scenery, A), far(NEAR)));
}

#[test]
fn a_window_that_makes_room_glides() {
    let mut scenery = at_rest();
    let mut other = overview(true);
    let (from, to) = (NEAR, Rect::new(10.0, 10.0, 1900.0, 1020.0));
    other.things[CELLS].near = to;
    scenery.change(other, 9.0, CURSOR);
    scenery.go_on(9.0);
    assert!(is_at(place(&scenery, A), far(from)));
    scenery.go_on(9.06);
    let half = place(&scenery, A).w;
    assert!(far(from).w + 10.0 < half && half < far(to).w - 10.0);
    scenery.go_on(9.5);
    assert!(is_at(place(&scenery, A), far(to)));
}

#[test]
fn what_there_is_to_be_drawn_with_stays_the_same_while_somebody_only_looks() {
    let paints = |scenery: &Scenery| {
        let (floor, front) = (scenery.floor().0.to_vec(), scenery.strokes(CURSOR));
        [floor, front].map(|all| all.iter().map(|it| it.paint).collect::<Vec<_>>())
    };
    let before = paints(&at_rest());
    assert_eq!(before.each_ref().map(Vec::len), [CELLS + 1, 2 + 4]);
    for (chosen, marked) in [
        (vec![cell(0)], Some(What::Window(B))),
        (vec![], None),
        (vec![cell(8)], Some(cell(8))),
    ] {
        let mut scenery = at_rest();
        let now = Overview {
            chosen,
            marked,
            ..overview(true)
        };
        scenery.change(now, 9.0, CURSOR);
        assert!(!scenery.is_moving());
        assert_eq!(paints(&scenery), before);
    }
}

#[test]
fn the_frame_is_around_what_is_marked() {
    let scenery = at_rest();
    let sides = sides(&scenery);
    assert_eq!(sides.len(), 4);
    let window = place(&scenery, A);
    assert!(sides.iter().all(|side| !side.overlaps(window)));
    let around = sides.into_iter().reduce(Rect::around).unwrap();
    assert!(is_at(around, window.inset(-FRAME)));
}

/// The second window floats over the right edge of the part that is shown. This is what one sees.
const FLOAT: Rect = Rect::new(1720.0, 300.0, 400.0, 300.0);
const REST: Rect = Rect::new(1720.0, 300.0, 200.0, 300.0);

fn over_the_edge() -> Overview {
    let mut overview = overview(true);
    let window = &mut overview.things[CELLS + 1];
    (window.near, window.place) = (FLOAT, far(FLOAT));
    overview
}

/// Where a window is, and what one sees of it.
fn both(scenery: &Scenery, window: Handle, cursor: Vec2) -> [Rect; 2] {
    let strokes = scenery.strokes(cursor);
    let own = strokes.iter().find(|it| it.paint == Paint::Window(window));
    own.map(|it| [it.place, it.seen]).unwrap()
}

#[test]
fn a_window_ends_where_its_part_of_the_workspace_does() {
    let mut scenery = Scenery::new(over_the_edge(), 5.0);
    assert_eq!(both(&scenery, B, CURSOR), [FLOAT, REST]);
    scenery.change(over_the_edge(), 5.0, CURSOR);
    // Also on the way there.
    for step in 0..=20 {
        scenery.go_on(5.0 + f64::from(step) / 60.0);
        let [place, seen] = both(&scenery, B, CURSOR);
        assert!((seen.w - place.w / 2.0).abs() < 1.5 && seen.h == place.h);
        assert!(seen.min() == place.min());
        let [place, seen] = both(&scenery, A, CURSOR);
        assert_eq!(place, seen);
    }
    assert!(!scenery.is_moving() && is_at(both(&scenery, B, CURSOR)[1], far(REST)));
    // The frame is around what one sees.
    let mut marked = over_the_edge();
    marked.marked = Some(What::Window(B));
    scenery.change(marked, 9.0, CURSOR);
    let around = sides(&scenery).into_iter().reduce(Rect::around).unwrap();
    assert!(is_at(around, far(REST).inset(-FRAME)));
}

#[test]
fn a_window_in_the_hand_is_all_there() {
    let mut scenery = Scenery::new(over_the_edge(), 5.0);
    scenery.change(over_the_edge(), 5.0, CURSOR);
    wait(&mut scenery, 5.0);
    let mut held = over_the_edge();
    let (hold, size) = (vec2(30.0, 18.0), vec2(72.0, 52.0));
    held.carried = Some((B, hold));
    held.things[CELLS + 1].place = Rect::from_min_size(CURSOR - hold, size);
    let mut widths = Vec::new();
    let mut film = |scenery: &mut Scenery, from: f64| {
        for step in 0..=20 {
            scenery.go_on(from + f64::from(step) / 60.0);
            let [place, seen] = both(scenery, B, CURSOR);
            assert_eq!(seen.within(place), Some(seen));
            widths.push(seen.w / place.w);
        }
    };
    scenery.change(held, 9.0, CURSOR);
    film(&mut scenery, 9.0);
    let there = Rect::from_min_size(CURSOR - hold, size);
    assert_eq!(both(&scenery, B, CURSOR), [there; 2]);
    // Nothing of it appears or vanishes all at once.
    scenery.change(over_the_edge(), 10.0, CURSOR);
    film(&mut scenery, 10.0);
    assert!(is_at(both(&scenery, B, CURSOR)[1], far(REST)));
    let is_even = |two: &[f64]| (two[1] - two[0]).abs() < 0.2;
    assert!(widths.windows(2).all(is_even), "{widths:?}");
}

#[test]
fn every_screen_has_a_map_of_its_own() {
    let mut both = overview(true);
    let aside = vec2(1920.0, 0.0);
    let more = both.things.clone().into_iter().map(|thing| Thing {
        what: match thing.what {
            What::Cell { number, .. } => What::Cell { screen: 1, number },
            _ => What::Window(Handle(thing.near.x as isize + 100)),
        },
        near: thing.near.translated(aside),
        within: thing.within.translated(aside),
        place: thing.place.translated(aside),
        screen: 1,
    });
    both.things.extend(more.collect::<Vec<_>>());
    let mut scenery = Scenery::new(both.clone(), 5.0);
    scenery.change(both.clone(), 5.0, CURSOR);
    wait(&mut scenery, 5.0);
    assert_eq!(scenery.floor().0.len(), 2 * (CELLS + 1));
    let other = Handle(NEAR.x as isize + 100);
    assert!(is_at(place(&scenery, other), far(NEAR).translated(aside)));
    // A window goes from one to the other.
    let there = far(NEAR).translated(aside);
    let window = &mut both.things[CELLS];
    (window.screen, window.place) = (1, there);
    window.near = NEAR.translated(aside);
    window.within = window.within.translated(aside);
    scenery.change(both, 9.0, CURSOR);
    scenery.go_on(9.0);
    assert!(is_at(place(&scenery, A), far(NEAR)), "it does not jump");
    scenery.go_on(9.5);
    assert!(is_at(place(&scenery, A), there));
}

#[test]
fn without_a_time_everything_jumps() {
    let jumps = |is_open| Overview {
        time: 0.0,
        ..overview(is_open)
    };
    let mut scenery = Scenery::new(jumps(true), 5.0);
    scenery.change(jumps(true), 5.0, CURSOR);
    scenery.go_on(5.0);
    assert!(!scenery.is_moving());
    assert!(is_at(place(&scenery, A), far(NEAR)));
}
