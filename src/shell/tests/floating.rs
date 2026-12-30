//! Windows that float, in the hand and in the air.

use super::*;
use crate::shell::rearrange::REACHABLE;

#[test]
fn a_thrown_tile_lands_where_it_was_headed() {
    let mut desk = Desk::new(3);
    // 1 on the left; 2 above 3 on the right. Flick 1 to the right, letting go
    // long before the cursor gets there.
    desk.grab(1, vec2(0.5, 0.2));
    desk.move_to(vec2(720.0, 300.0), 0.12);
    assert!(desk.cursor.x < LEFT.max().x);
    desk.shell.end_drag(desk.now);
    let headed = vec2(1250.0, 490.0);
    assert!(
        desk.slot(1).contains(headed),
        "landed at {:?}",
        desk.slot(1)
    );
    let body = desk.shell.body(WindowId(1)).unwrap();
    assert!(
        body.velocity().x > 900.0,
        "and flies there under its own momentum"
    );
    desk.wait(2.5);
    desk.assert_at_rest();
}

#[test]
fn a_hard_throw_ends_at_the_edge_of_the_screen() {
    for (to, x) in [(vec2(780.0, 300.0), RIGHT.x), (vec2(20.0, 300.0), LEFT.x)] {
        let mut desk = Desk::new(3);
        desk.grab(1, vec2(0.5, 0.33));
        desk.move_to(to, 0.05);
        desk.shell.end_drag(desk.now);
        assert_eq!(desk.slot(1), Rect::new(x, 10.0, 785.0, 435.0));
        desk.wait(2.5);
        desk.assert_at_rest();
    }
}

#[test]
fn a_floating_window_glides_when_thrown_and_can_be_caught() {
    let mut desk = Desk::new(1);
    let id = desk.open(Some(vec2(400.0, 300.0)));
    desk.wait(2.0);
    desk.grab(id.0, vec2(0.5, 0.1));
    let start = desk.slot(id.0);
    desk.move_to(desk.cursor + vec2(-300.0, 0.0), 0.15);
    desk.shell.end_drag(desk.now);
    desk.wait(0.1);
    let flying = desk.slot(id.0);
    assert!(flying.x < start.x - 320.0, "keeps going after release");
    assert_eq!(desk.shell.window_at(flying.center()), Some(id));

    desk.grab(id.0, vec2(0.5, 0.5));
    assert!(desk.shell.is_dragging(id));
    desk.wait(0.2);
    desk.shell.end_drag(desk.now);
    desk.wait(3.0);
    desk.assert_at_rest();
    assert_eq!(desk.slot(1), SCREEN.inset(10.0), "the tile never noticed");
}

#[test]
fn a_floating_window_keeps_its_size_in_the_hand() {
    let mut desk = Desk::new(1);
    let id = desk.open(Some(vec2(400.0, 300.0)));
    desk.wait(2.0);
    let start = desk.slot(id.0);
    let way = vec2(-200.0, 100.0);
    let assert_seen_at = |desk: &Desk, rect: Rect| {
        let seen = desk.shell.seen(id).unwrap();
        for (node, home) in seen.iter().zip(&surface::flat(rect)) {
            assert!(
                (*node - *home).length() < 0.5,
                "{node:?} is not at {home:?}"
            );
        }
    };

    desk.grab(id.0, vec2(0.2, 0.1));
    desk.wait(1.0);
    assert_seen_at(&desk, start);

    desk.move_to(desk.cursor + way, 0.2);
    let tilt = desk.shell.body(id).unwrap().swung();
    assert!(tilt.length() > 0.1, "it still tilts on the way: {tilt:?}");

    desk.wait(1.0);
    assert_seen_at(&desk, start.translated(way));
    desk.shell.end_drag(desk.now);
    desk.wait(1.0);
    assert_eq!(desk.slot(id.0), start.translated(way));
    desk.assert_at_rest();
}

#[test]
fn a_thrown_window_goes_where_it_is_told_to_in_mid_flight() {
    let thrown = || {
        let mut desk = Desk::new(1);
        desk.open(Some(vec2(300.0, 200.0)));
        desk.wait(2.0);
        desk.grab(2, vec2(0.5, 0.5));
        desk.move_to(desk.cursor + vec2(-250.0, 0.0), 0.1);
        desk.shell.end_drag(desk.now);
        desk.wait(0.1);
        assert!(desk.shell.body(WindowId(2)).unwrap().is_gliding());
        desk
    };
    let id = WindowId(2);

    let mut desk = thrown();
    desk.shell.toggle_floating(id);
    desk.wait(3.0);
    assert!(!desk.shell.window(id).unwrap().is_floating());
    assert_eq!(desk.slots().iter().filter(|slot| **slot == LEFT).count(), 1);
    desk.assert_at_rest();

    let mut desk = thrown();
    desk.shell.set_fullscreen(id, Some(Real));
    desk.wait(3.0);
    assert_eq!(desk.slot(2), SCREEN);
    desk.assert_at_rest();

    let mut desk = thrown();
    let caught = desk.slot(2);
    desk.shell.begin_resize(id, caught.max(), CORNER);
    desk.shell.resize_to(caught.max() + vec2(50.0, 30.0));
    desk.shell.end_resize();
    desk.wait(3.0);
    assert!((desk.slot(2).min() - caught.min()).length() < 2.0);
    assert_eq!(desk.slot(2).size(), vec2(350.0, 230.0));
    desk.assert_at_rest();
}

#[test]
fn a_floating_window_stays_within_reach() {
    let changes: [fn(&mut Desk, WindowId); 3] = [
        |desk, _| {
            for _ in 0..20 {
                desk.shell.resize_side(Side::Left, KEY_STEP);
                desk.shell.resize_side(Side::Top, KEY_STEP);
            }
        },
        |desk, id| {
            // All that one can see of it is pushed back to the edge of the screen.
            let slot = desk.slot(id.0);
            desk.shell
                .begin_resize(id, slot.nearest(SCREEN.center()), CORNER);
            desk.shell.resize_to(SCREEN.nearest(slot.center()));
            desk.shell.end_resize();
        },
        |desk, id| desk.shell.resize_floating(id, vec2(90.0, 90.0)),
    ];
    for side in [Side::Left, Side::Right, Side::Top, Side::Bottom] {
        for change in changes {
            let mut desk = Desk::new(1);
            let id = desk.open(Some(vec2(400.0, 300.0)));
            for _ in 0..60 {
                desk.shell.move_side(side, KEY_STEP);
            }
            assert!(!SCREEN.contains(desk.slot(id.0).center()), "{side:?}");
            for _ in 0..2 {
                let slot = desk.slot(id.0);
                let (min, max) = (slot.min(), slot.max());
                let w = max.x.min(SCREEN.max().x) - min.x.max(SCREEN.x);
                let h = max.y.min(SCREEN.max().y) - min.y.max(SCREEN.y);
                assert!(w.min(h) >= REACHABLE, "{side:?}: {slot:?}");
                change(&mut desk, id);
            }
        }
    }
}

#[test]
fn a_window_floats_again_where_it_did() {
    let mut desk = Desk::new(2);
    let id = WindowId(2);
    desk.shell.toggle_floating(id);
    desk.shell.resize_side(Side::Left, KEY_STEP);
    desk.shell.move_side(Side::Top, KEY_STEP);
    let before = desk.slot(2);
    desk.shell.toggle_floating(id);
    assert_eq!(desk.slots(), [LEFT, RIGHT]);
    desk.shell.toggle_floating(id);
    assert_eq!(desk.slot(2), before);

    // Also on another screen, as far as that is large enough.
    desk.shell.toggle_floating(id);
    let right = Rect::new(1600.0, 0.0, 640.0, 480.0);
    desk.shell.add_screen("B".into(), right);
    desk.shell.move_side(Side::Right, KEY_STEP);
    assert_eq!(desk.shell.screen_of(id), Some(1));
    desk.shell.toggle_floating(id);
    let there = desk.slot(2);
    assert_eq!(there, there.moved_inside(right));
    assert!(there.w <= right.w && there.h <= right.h);
}

#[test]
fn a_floating_window_can_go_somewhere_by_itself() {
    let mut desk = Desk::new(1);
    desk.shell
        .add_screen("B".into(), SCREEN.translated(vec2(1600.0, 0.0)));
    let id = desk.open(Some(vec2(300.0, 200.0)));
    desk.wait(1.0);
    let here = Rect::new(200.0, 100.0, 400.0, 250.0);
    desk.shell.float_at(id, here);
    assert_eq!(desk.shell.window(id).unwrap().slot(), here);

    let there = here.translated(vec2(1600.0, 0.0));
    desk.shell.float_at(id, there);
    desk.wait(1.0);
    assert_eq!(desk.shell.window(id).unwrap().slot(), there);
    assert_eq!(desk.shell.screen_of(id), Some(1));
    assert_eq!(desk.shell.focused(), Some(id));

    // A tile only goes where the layout has it.
    let tile = WindowId(1);
    let slot = desk.shell.window(tile).unwrap().slot();
    desk.shell.float_at(tile, there);
    assert_eq!(desk.shell.window(tile).unwrap().slot(), slot);
}

#[test]
fn it_becomes_a_tile_where_it_is_if_the_mouse_is_over_another_part() {
    let mut desk = Desk::new(2);
    let id = desk.open(Some(vec2(300.0, 200.0)));
    let left = Rect::new(60.0, 300.0, 300.0, 200.0);
    desk.shell.float_at(id, left);
    let is_left = |desk: &Desk| {
        let place = desk.slot(id.0);
        place.center().x < SCREEN.center().x
    };
    desk.shell.toggle_overview();
    // On the right of the last part, which says nothing about this one.
    desk.shell.pointer_moved(SCREEN.max() - vec2(20.0, 20.0));
    desk.shell.toggle_floating(id);
    desk.shell.toggle_overview();
    desk.wait(2.0);
    assert!(is_left(&desk), "{:?}", desk.slots());
}
