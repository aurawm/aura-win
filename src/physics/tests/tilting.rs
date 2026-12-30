//! How a window tilts, stretches and bends on its way.

use super::*;

/// Lengths of the edges of a window as it is seen: left, right, top, bottom.
fn edges(world: &World<u32>) -> [f64; 4] {
    let nodes = world.seen(0).unwrap();
    [(0, 12), (3, 15), (0, 3), (12, 15)].map(|(a, b)| (nodes[b] - nodes[a]).length())
}

/// Carries a window that is held by its title to the right at `speed` px/s for a
/// while, stops, and reports each frame with the time and where the cursor is.
fn carry(params: Params, speed: f64, hz: f64, mut each: impl FnMut(f64, Vec2, &World<u32>)) {
    let mut world = world_of(params, &[SLOT]);
    let uv = vec2(0.3, 0.03);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 1.0);
    for frame in 1..=(hz * 1.5) as u32 {
        let t = f64::from(frame) / hz;
        let cursor = start + vec2(t.min(0.5) * speed, 0.0);
        world.body_mut(0).unwrap().drag_to(cursor);
        world.advance(1.0 / hz);
        each(t, cursor, &world);
    }
}

#[test]
fn a_carried_window_tilts_in_depth_as_the_hand_speeds_up_and_brakes() {
    let mut lean = Vec::new();
    carry(Params::default(), 1500.0, 60.0, |t, cursor, world| {
        let [left, right, top, bottom] = edges(world);
        lean.push((t, left / right - 1.0));
        assert!((top - bottom).abs() < 1e-6, "it moves neither up nor down");
        assert_flat_and_upright(world.body(0).unwrap());
        let held = surface::eval(&world.seen(0).unwrap(), vec2(0.3, 0.03));
        assert!((held - cursor).length() < 1e-6, "it slips to {held:?}");
    });
    let between = |from: f64, to: f64| {
        let part = lean.iter().filter(|(t, _)| (from..to).contains(t));
        part.fold((f64::MAX, f64::MIN), |(min, max), (_, lean)| {
            (min.min(*lean), max.max(*lean))
        })
    };
    let (start, steady, brake) = (between(0.0, 0.3), between(0.45, 0.5), between(0.5, 0.8));
    assert!(start.0 >= 0.0 && start.1 > 0.3, "the right edge goes away");
    assert!(
        steady.0 > 0.3 && steady.1 < start.1,
        "the air holds it back"
    );
    assert!(brake.0 < -0.02, "it swings the other way");
    let rest = between(1.4, 1.6);
    assert!(rest.0.abs().max(rest.1.abs()) < 1e-3, "it hangs flat again");
}

/// How far a window is tilted to the right, in degrees.
fn tilt_in_depth(world: &World<u32>) -> f64 {
    world.body(0).unwrap().swung().x.to_degrees()
}

/// Carries a window to the right along `path`, which says where the cursor is after
/// some seconds, and returns the time and its tilt in degrees after each frame.
fn tilts(path: impl Fn(f64) -> f64, seconds: f64) -> Vec<(f64, f64)> {
    let mut world = world_with(&[SLOT]);
    let uv = vec2(0.3, 0.03);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 1.0);
    let frames = 1..=(seconds / FRAME) as u32;
    frames
        .map(|frame| {
            let t = f64::from(frame) * FRAME;
            let cursor = start + vec2(path(t), 0.0);
            world.body_mut(0).unwrap().drag_to(cursor);
            world.advance(FRAME);
            (t, tilt_in_depth(&world))
        })
        .collect()
}

#[test]
fn the_tilt_keeps_up_with_a_quick_hand() {
    // The way a hand moves something: 500 px in 0.3 s, gently at both ends.
    let duration = 0.3;
    let hand = |t: f64| {
        let s = (t / duration).min(1.0);
        500.0 * s.powi(3) * (10.0 - 15.0 * s + 6.0 * s * s)
    };
    let tilts = tilts(hand, 0.8);
    let most = tilts.iter().map(|(_, tilt)| *tilt).fold(0.0, f64::max);
    let begin = tilts.iter().find(|(_, tilt)| *tilt > 5.0).unwrap().0;
    let peak = tilts.iter().find(|(_, tilt)| *tilt == most).unwrap().0;
    let end = tilts.iter().rfind(|(_, tilt)| tilt.abs() > 1.0).unwrap().0;
    let limit = Params::default().swing.max_angle;
    assert!(begin < 0.08, "it only starts to tilt after {begin} s");
    assert!(most > 25.0 && most < limit, "it tilts by {most} degrees");
    assert!(
        peak < 0.21,
        "it tilts most after {peak} s, when the hand is done"
    );
    assert!(end < duration + 0.15, "it is still tilted after {end} s");
}

#[test]
fn an_uneven_mouse_does_not_shake_a_window() {
    // 125 reports a second do not fit into 60 frames, so some frames get more.
    for speed in [800.0, 2000.0] {
        let mouse = |t: f64| ((t * 125.0 + 0.37).floor() / 125.0 * speed).round();
        let steady = tilts(mouse, 2.0).split_off(60);
        let min = steady
            .iter()
            .map(|(_, tilt)| *tilt)
            .fold(f64::MAX, f64::min);
        let max = steady
            .iter()
            .map(|(_, tilt)| *tilt)
            .fold(f64::MIN, f64::max);
        assert!(min > 0.0 && max - min < 0.3 * max, "from {min} to {max}");
    }
}

#[test]
fn a_window_stretches_along_the_way_it_is_pulled() {
    let widest = |stretch: f64| {
        let mut params = Params::default();
        params.swing.stretch = stretch;
        let mut most = [0.0_f64; 2];
        carry(params, 2500.0, 60.0, |_, _, world| {
            let nodes = world.seen(0).unwrap();
            most[0] = most[0].max((nodes[3] - nodes[0]).length() / SLOT.w);
            most[1] = most[1].max((nodes[12] - nodes[0]).length() / SLOT.h);
        });
        most
    };
    let (rigid, elastic) = (widest(0.0), widest(Params::default().swing.stretch));
    assert!(elastic[0] > rigid[0] + 0.1, "{rigid:?} {elastic:?}");
    assert!(elastic[0] > 1.1, "it is wider than at rest: {elastic:?}");
    assert!(
        elastic[1] > 1.2,
        "its near edge is much longer: {elastic:?}"
    );
}

/// How far the middle of an edge is from the straight line between its corners.
/// Positive is outwards.
fn bows(world: &World<u32>) -> [f64; 4] {
    let nodes = world.seen(0).unwrap();
    let middle = surface::eval(&nodes, vec2(0.5, 0.5));
    let edges = [
        (0, 12, vec2(0.0, 0.5)),
        (3, 15, vec2(1.0, 0.5)),
        (0, 3, vec2(0.5, 0.0)),
        (12, 15, vec2(0.5, 1.0)),
    ];
    edges.map(|(a, b, uv)| {
        let across = (nodes[b] - nodes[a]).normalized().perp();
        let out = |point: Vec2| (point - nodes[a]).dot(across);
        out(surface::eval(&nodes, uv)) * -out(middle).signum()
    })
}

#[test]
fn a_window_bends_a_little_while_it_is_tilted() {
    for bend in [Params::default().swing.bend, 0.0] {
        let mut params = Params::default();
        params.swing.bend = bend;
        let mut most = [0.0_f64; 4];
        carry(params, 1500.0, 60.0, |t, _, world| {
            for (most, bow) in most.iter_mut().zip(bows(world)) {
                assert!(bow > -1e-6, "it curves inwards at {t}: {bow}");
                *most = most.max(bow);
            }
            if t > 1.4 {
                assert!(bows(world).iter().all(|bow| *bow < 0.1), "it is flat again");
            }
        });
        let expected = if bend > 0.0 { 3.0..30.0 } else { -1e-6..1e-6 };
        assert!(most.iter().all(|bow| expected.contains(bow)), "{most:?}");
    }
}

/// Sends a window to another slot, and returns how far it leans on the way, in degrees.
fn lean(params: Params, to: Rect) -> f64 {
    let mut world = world_of(params, &[SLOT]);
    world.body_mut(0).unwrap().send_to(to);
    let mut most: f64 = 0.0;
    for _ in 0..120 {
        world.advance(FRAME);
        most = most.max(world.body(0).unwrap().swung().length().to_degrees());
    }
    assert!(!world.is_awake());
    assert_eq!(world.seen(0).unwrap(), surface::flat(to), "it lies flat");
    most
}

#[test]
fn a_tile_leans_a_little_on_its_way_to_another_slot() {
    let away = SLOT.translated(vec2(800.0, 0.0));
    let most = lean(Params::default(), away);
    let in_the_hand = Params::default().swing.max_angle;
    assert!((1.0..in_the_hand * 0.5).contains(&most), "{most}");

    let mut params = Params::default();
    params.swing.tiles = 0.0;
    assert_eq!(lean(params, away), 0.0);
}

/// How much of its way a tile covers in each frame when it goes to another slot.
fn strides(send: fn(&mut Body, Rect)) -> Vec<f64> {
    let to = SLOT.translated(vec2(400.0, 0.0));
    let mut world = world_with(&[SLOT]);
    send(world.body_mut(0).unwrap(), to);
    let mut before = 0.0;
    let stride = |_| {
        world.advance(FRAME);
        let way = (world.body(0).unwrap().center().x - SLOT.center().x) / 400.0;
        way - std::mem::replace(&mut before, way)
    };
    (0..60).map(stride).collect()
}

#[test]
fn a_tile_sets_off_gently_and_never_jumps() {
    let strides = strides(Body::send_to);
    assert!(strides[0] < 0.03, "it starts with a jerk: {strides:?}");
    let most = strides.iter().copied().fold(0.0, f64::max);
    assert!(most < 0.15, "it goes too far in one frame: {strides:?}");
    let mut changes = strides.windows(2).map(|two| (two[1] - two[0]).abs());
    assert!(changes.all(|change| change < 0.07), "{strides:?}");
    assert!(strides.iter().all(|stride| *stride > -1e-9), "{strides:?}");
}

#[test]
fn a_tile_that_changes_its_mind_on_the_way_does_not_jerk() {
    let mut world = world_with(&[SLOT]);
    let mut speeds = vec![0.0];
    for frame in 0..60 {
        let to = match frame {
            0 => SLOT.translated(vec2(400.0, 0.0)),
            6 => SLOT.translated(vec2(400.0, 300.0)),
            _ => SLOT,
        };
        if [0, 6, 12].contains(&frame) {
            world.body_mut(0).unwrap().send_to(to);
        }
        world.advance(FRAME);
        speeds.push(world.body(0).unwrap().velocity().y);
    }
    let first = speeds[7] - speeds[6];
    let most = speeds.windows(2).map(|two| (two[1] - two[0]).abs());
    assert!(first < most.fold(0.0, f64::max) * 0.7, "{speeds:?}");
}

#[test]
fn a_window_keeps_up_with_a_slot_that_a_hand_moves() {
    let covered = |strides: Vec<f64>| strides[..4].iter().sum::<f64>();
    let (by_hand, alone) = (
        covered(strides(Body::follow)),
        covered(strides(Body::send_to)),
    );
    assert!(by_hand > 0.6 && by_hand > alone * 1.5, "{by_hand} {alone}");
}

#[test]
fn a_tile_goes_to_another_slot_soon_and_is_level_when_it_is_there() {
    let to = SLOT.translated(vec2(400.0, 0.0));
    for travel in [3.4, Params::default().tile.travel, 12.0] {
        let mut params = Params::default();
        params.tile.travel = travel;
        let mut world = world_of(params, &[SLOT]);
        world.body_mut(0).unwrap().send_to(to);
        let left = |world: &World<u32>| (world.body(0).unwrap().center() - to.center()).length();
        let mut time = 0.0;
        while left(&world) > 4.0 {
            world.advance(FRAME);
            time += FRAME;
            assert!(time < 0.4, "still {}px away at {travel} Hz", left(&world));
        }
        let leans = world.body(0).unwrap().swung().length().to_degrees();
        assert!(leans < 2.0, "{leans} degrees at {travel} Hz");
        if travel == Params::default().tile.travel {
            assert!((0.2..0.33).contains(&time), "it took {time} s");
        }
    }
}

#[test]
fn a_tile_that_only_gets_another_size_does_not_lean() {
    let (at, size) = (SLOT.min(), SLOT.size());
    let wider = Rect::from_min_size(at, size + vec2(600.0, 0.0));
    let middle = Rect::from_center_size(SLOT.center(), size * 0.5);
    for to in [wider, middle] {
        let most = lean(Params::default(), to);
        assert!(most < 1e-6, "{most}");
    }
}

#[test]
fn a_window_that_must_not_tilt_stays_flat() {
    let mut params = Params::default();
    params.swing.max_angle = 0.0;
    carry(params, 4000.0, 60.0, |_, _, world| {
        assert_eq!(world.seen(0).unwrap(), *world.body(0).unwrap().nodes());
    });
}

#[test]
fn the_swing_does_not_depend_on_the_refresh_rate() {
    let swing = |hz: f64| {
        let mut samples = Vec::new();
        carry(Params::default(), 1500.0, hz, |t, _, world| {
            if (t * 10.0).fract() < 1e-6 || (t * 10.0).fract() > 1.0 - 1e-6 {
                samples.push(world.seen(0).unwrap());
            }
        });
        samples
    };
    let reference = swing(60.0);
    assert_eq!(reference.len(), 15);
    for hz in [120.0, 240.0] {
        for (a, b) in reference.iter().zip(swing(hz)) {
            for (a, b) in a.iter().zip(&b) {
                let error = (*a - *b).length();
                assert!(error < 3.0, "{error}px apart at {hz} Hz");
            }
        }
    }
}

#[test]
fn however_it_is_let_go_a_window_lands_flat() {
    let mut world = world_with(&[SLOT]);
    let uv = vec2(0.9, 0.05);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 0.7);
    for frame in 1..=20 {
        let cursor = start + vec2(f64::from(frame) * 40.0, f64::from(frame) * 15.0);
        world.body_mut(0).unwrap().drag_to(cursor);
        world.advance(FRAME);
    }
    let [left, right, ..] = edges(&world);
    assert!(left / right > 1.05, "it is still tilted in the hand");
    world.body_mut(0).unwrap().send_to(SLOT);
    let mut landed = false;
    for _ in 0..120 {
        landed |= !world.advance(FRAME).is_empty();
        if landed {
            let [left, right, ..] = edges(&world);
            assert!((left / right - 1.0).abs() < 0.01, "{left} {right}");
        }
    }
    assert!(landed && !world.is_awake());
    assert_eq!(world.seen(0).unwrap(), surface::flat(SLOT));
}
