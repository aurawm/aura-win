//! These pin down the physical properties the feel of the window manager rests
//! on, not the exact trajectories, so that the defaults can be tuned freely.

mod landing;
mod tilting;

use super::*;
use crate::geom::vec2;

const SLOT: Rect = Rect::new(100.0, 80.0, 700.0, 420.0);
const FRAME: f64 = 1.0 / 60.0;

/// Soft windows, as in the example that comes with aura.
fn soft() -> Params {
    toml::from_str(
        "jelly.max-stretch = 0.3\nhold.rotate = true\ntile.damping = 0.7\n\
         impact.transfer = 0.55\nthrow.bounce = 0.6\nswing.max-angle = 0",
    )
    .unwrap()
}

fn world_with(slots: &[Rect]) -> World<u32> {
    world_of(Params::default(), slots)
}

fn world_of(params: Params, slots: &[Rect]) -> World<u32> {
    let mut world = World::new(params);
    for (id, slot) in slots.iter().enumerate() {
        world.insert(id as u32, Body::new(*slot, 1.0));
    }
    world.advance(FRAME);
    assert!(!world.is_awake(), "bodies created in place must be at rest");
    world
}

fn run(world: &mut World<u32>, seconds: f64) -> Vec<(u32, Event)> {
    (0..(seconds / FRAME) as u32)
        .flat_map(|_| world.advance(FRAME))
        .collect()
}

fn held_point(body: &Body, uv: Vec2) -> Vec2 {
    surface::eval(body.nodes(), uv)
}

fn tilt(body: &Body) -> f64 {
    let top = body.nodes()[3] - body.nodes()[0];
    top.y.atan2(top.x)
}

fn assert_flat_and_upright(body: &Body) {
    let nodes = body.nodes();
    let flat = surface::flat(Rect::from_min_size(nodes[0], nodes[15] - nodes[0]));
    for (node, flat) in nodes.iter().zip(&flat) {
        let error = (*node - *flat).length();
        assert!(error < 1e-6, "off by {error}px");
    }
}

/// Largest distance of any node from an undeformed window with the same centre.
fn deformation(body: &Body) -> f64 {
    let rect = Rect::from_center_size(body.center(), body.extent());
    let flat = surface::flat(rect);
    (body.nodes().iter().zip(&flat))
        .map(|(a, b)| (*a - *b).length())
        .fold(0.0, f64::max)
}

#[test]
fn a_window_settles_exactly_into_its_slot() {
    for params in [Params::default(), soft()] {
        let mut world = world_of(params, &[SLOT]);
        let target = Rect::new(900.0, 40.0, 300.0, 800.0);
        world.body_mut(0).unwrap().send_to(target);
        assert!(world.is_awake());
        run(&mut world, 3.0);
        assert!(!world.is_awake(), "it must not simulate forever");
        assert_eq!(*world.body(0).unwrap().nodes(), surface::flat(target));
        assert_eq!(world.body(0).unwrap().extent(), target.size());
    }
}

#[test]
fn a_hard_window_never_bends_or_turns() {
    let neighbour = Rect::new(810.0, 80.0, 500.0, 420.0);
    let mut world = world_with(&[SLOT, neighbour]);
    let run = |world: &mut World<u32>, frames: u32, cursor: &dyn Fn(f64) -> Vec2| {
        let mut impacts = 0;
        for frame in 0..frames {
            let body = world.body_mut(0).unwrap();
            body.drag_to(cursor(f64::from(frame) * FRAME));
            impacts += world.advance(FRAME).len();
            for id in [0, 1] {
                assert_flat_and_upright(world.body(id).unwrap());
            }
        }
        impacts
    };
    // Held by a corner, which is where it would swing the most.
    let uv = vec2(0.02, 0.05);
    let start = SLOT.at(uv);
    let shake = |t: f64| start + vec2((t * 9.0).sin() * 600.0, (t * 13.0).sin() * 300.0);
    world.grab(0, uv, start, Some(SLOT), 0.6);
    run(&mut world, 20, &|t| start + vec2(t * 100.0, t * 60.0));
    world.body_mut(0).unwrap().tear();
    run(&mut world, 100, &shake);

    // Diagonally into its slot, past a neighbour that feels it.
    world.body_mut(0).unwrap().send_to(SLOT);
    assert_eq!(run(&mut world, 120, &shake), 1);
    assert!(!world.is_awake());

    let body = world.body_mut(0).unwrap();
    body.set_velocity(vec2(4000.0, -2600.0));
    body.glide(Rect::new(0.0, 0.0, 1600.0, 900.0));
    assert!(run(&mut world, 200, &shake) >= 2, "it hits two edges");
    assert!(!world.is_awake());
}

#[test]
fn a_hard_window_can_swing_without_bending() {
    let mut params = Params::default();
    params.hold.rotate = true;
    let mut world = world_of(params, &[SLOT]);
    let uv = vec2(0.1, 0.05);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 1.0);
    let mut most = 0.0_f64;
    for frame in 1..=60 {
        let cursor = start + vec2(f64::from(frame) * 15.0, 0.0);
        world.body_mut(0).unwrap().drag_to(cursor);
        world.advance(FRAME);
        let body = world.body(0).unwrap();
        most = most.max(tilt(body).abs());
        let [a, b, c] = [0, 3, 12].map(|i| body.nodes()[i]);
        let error = ((b - a).length() - SLOT.w).abs() + ((c - a).length() - SLOT.h).abs();
        assert!(error < 1e-6, "bent by {error}px");
    }
    assert!(most > 0.02, "it only tilted by {most}");
    world.body_mut(0).unwrap().send_to(SLOT);
    run(&mut world, 3.0);
    assert!(!world.is_awake());
    assert_eq!(*world.body(0).unwrap().nodes(), surface::flat(SLOT));
}

/// Somebody may change the configuration with a window in the hand.
#[test]
fn a_window_that_hangs_askew_straightens_up_once_it_must_not_turn() {
    let mut world = world_of(soft(), &[SLOT]);
    let uv = vec2(0.1, 0.05);
    world.grab(0, uv, SLOT.at(uv), None, 0.8);
    run(&mut world, 5.0);
    assert!(tilt(world.body(0).unwrap()) > 0.005);
    world.set_params(Params::default());
    run(&mut world, 0.1);
    assert_flat_and_upright(world.body(0).unwrap());
}

#[test]
fn a_window_from_a_larger_place_shrinks_in_the_hand() {
    let mut world = world_with(&[Rect::new(0.0, 0.0, 1600.0, 900.0)]);
    let cursor = vec2(400.0, 100.0);
    world.body_mut(0).unwrap().send_to(SLOT);
    world.grab(0, vec2(0.25, 0.1), cursor, Some(SLOT), 0.7);
    world.advance(FRAME);
    world.body_mut(0).unwrap().tear();
    run(&mut world, 1.0);
    let size = world.body(0).unwrap().extent();
    assert!((size - SLOT.size()).length() < 1.0, "it is {size:?}");
}

#[test]
fn resizing_a_slot_does_not_put_the_window_under_tension() {
    let mut world = world_of(soft(), &[SLOT]);
    let target = Rect::new(SLOT.x, SLOT.y, SLOT.w * 0.5, SLOT.h);
    world.body_mut(0).unwrap().send_to(target);
    for _ in 0..60 {
        world.advance(FRAME);
        let bent = deformation(world.body(0).unwrap());
        assert!(bent < 0.5, "contents would be squeezed by {bent}px");
    }
}

#[test]
fn the_held_point_never_leaves_the_cursor() {
    let points = [vec2(0.0, 0.0), vec2(0.5, 0.05), vec2(0.8, 0.6)];
    let hard_and_soft = |uv| [(uv, Params::default()), (uv, soft())];
    for (uv, params) in points.into_iter().flat_map(hard_and_soft) {
        let mut world = world_of(params, &[SLOT]);
        let start = SLOT.at(uv);
        world.grab(0, uv, start, None, 0.7);
        for frame in 0..240 {
            let t = f64::from(frame) * FRAME;
            // Fast enough to run into the stretch limit.
            let cursor = start + vec2((t * 9.0).sin() * 600.0, (t * 13.0).cos() * 300.0 - 300.0);
            world.body_mut(0).unwrap().drag_to(cursor);
            world.advance(FRAME);
            let error = (held_point(world.body(0).unwrap(), uv) - cursor).length();
            assert!(error < 1e-6, "off by {error}px holding {uv:?}");
        }
    }
}

#[test]
fn a_soft_window_held_by_its_top_trails_behind_the_cursor() {
    let mut world = world_of(soft(), &[SLOT]);
    let uv = vec2(0.5, 0.0);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 1.0);
    for frame in 1..=12 {
        let cursor = start + vec2(f64::from(frame) * 25.0, 0.0);
        world.body_mut(0).unwrap().drag_to(cursor);
        world.advance(FRAME);
    }
    let body = world.body(0).unwrap();
    let hang = body.center() - held_point(body, uv);
    assert!(hang.x < -10.0, "the window should lag, hangs at {hang:?}");
    assert!(tilt(body) > 0.02, "and tilt, but is at {}", tilt(body));
}

#[test]
fn a_soft_window_held_still_swings_and_then_hangs_quietly() {
    let mut world = world_of(soft(), &[SLOT]);
    let uv = vec2(0.1, 0.05);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 0.8);
    world.body_mut(0).unwrap().drag_to(start + vec2(400.0, 0.0));
    world.advance(FRAME);
    run(&mut world, 5.0);
    let body = world.body(0).unwrap();
    assert!(body.velocity().length() < 1.0);
    let sag = tilt(body);
    assert!(
        (0.005..0.25).contains(&sag),
        "held by its left side it should sag slightly to the right, but is at {sag}"
    );
}

#[test]
fn a_soft_tile_clings_to_its_slot_until_it_is_torn_out() {
    let mut world = world_of(soft(), &[SLOT]);
    let uv = vec2(0.5, 0.05);
    let start = SLOT.at(uv);
    let cursor = start + vec2(0.0, -50.0);
    world.grab(0, uv, start, Some(SLOT), 0.6);
    world.body_mut(0).unwrap().drag_to(cursor);
    run(&mut world, 1.5);
    let clinging = (world.body(0).unwrap().center() - SLOT.center()).length();
    assert!(clinging < 30.0, "moved {clinging}px without being torn out");
    let far_edge = held_point(world.body(0).unwrap(), vec2(0.5, 1.0));
    assert!((far_edge - SLOT.at(vec2(0.5, 1.0))).length() < 20.0);

    world.body_mut(0).unwrap().tear();
    run(&mut world, 1.5);
    let free = (world.body(0).unwrap().center() - SLOT.center()).length();
    assert!(
        free > clinging + 20.0,
        "still clinging, moved only {free}px"
    );
}

#[test]
fn motion_does_not_depend_on_the_refresh_rate() {
    let trajectory = |hz: f64| {
        let mut world = world_of(soft(), &[SLOT]);
        let uv = vec2(0.2, 0.1);
        let start = SLOT.at(uv);
        world.grab(0, uv, start, None, 0.7);
        let mut samples = Vec::new();
        for frame in 1..=(hz as u32) {
            let t = f64::from(frame) / hz;
            let cursor = start + vec2((t * 6.0).sin() * 350.0, 0.0);
            world.body_mut(0).unwrap().drag_to(cursor);
            world.advance(1.0 / hz);
            if frame % (hz as u32 / 12) == 0 {
                samples.push(world.body(0).unwrap().center());
            }
        }
        samples
    };
    let reference = trajectory(60.0);
    for hz in [120.0, 144.0, 240.0] {
        for (a, b) in reference.iter().zip(trajectory(hz)) {
            let error = (*a - b).length();
            assert!(error < 8.0, "{error}px apart at {hz} Hz");
        }
    }
}

/// No input and no configuration may produce a runaway or a tangled mesh.
#[test]
fn abuse_does_not_break_the_simulation() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1_u64 << 53) as f64
    };
    let extreme = |s: &str| toml::from_str::<Params>(s).unwrap();
    let configs = [
        Params::default(),
        soft(),
        extreme("[hold]\nrotate = true\n[throw]\nbounce = 1"),
        extreme(
            "[swing]\nweight = 0\nair-drag = 1e9\nstretch = 1e9\nfrequency = 1e9\ndamping = 0\nmax-angle = 1e9\ndistance = 0",
        ),
        extreme(
            "[jelly]\nfrequency = 1e9\ndamping = 0\nmax-stretch = 9\n[tile]\nfrequency = 1e9\ntravel = 1e9",
        ),
        extreme(
            "[jelly]\nfrequency = -4\ndamping = 1e9\nmax-stretch = 0.3\n[hold]\nrotate = true\ngravity = 1e12\ngrip = 0\nupright = 1e9",
        ),
        extreme(
            "[impact]\nstrength = 1e9\ntransfer = 50\n[throw]\nbounce = 90\nfriction = 0\n[hold]\nzoom = 0",
        ),
    ];
    for params in configs {
        let mut world = World::new(params);
        for id in 0..4 {
            world.insert(id, Body::new(SLOT, 0.8));
        }
        for frame in 0..4000 {
            let id = (random() * 4.0) as u32;
            let point = vec2(random() * 3200.0 - 800.0, random() * 1800.0 - 400.0);
            let size = vec2(1.0 + random() * 1600.0, 1.0 + random() * 900.0);
            let body = world.body_mut(id).unwrap();
            match (random() * 9.0) as u32 {
                0 => body.send_to(Rect::from_min_size(point, size)),
                1 => body.glide(Rect::new(0.0, 0.0, 1600.0, 900.0)),
                2 => body.set_velocity(point * 100.0),
                3 => body.tear(),
                4 => {
                    let slot = (random() < 0.5).then_some(SLOT);
                    world.grab(id, vec2(random(), random()), point, slot, 0.5);
                }
                _ => body.drag_to(point),
            }
            world.advance(random() * 0.08);
            for id in 0..4 {
                let body = world.body(id).unwrap();
                for node in body.nodes().iter().chain(&world.seen(id).unwrap()) {
                    assert!(node.is_finite(), "frame {frame}: {node:?}");
                    assert!(node.length() < 1e5, "frame {frame}: {node:?}");
                }
            }
        }
    }
}

#[test]
fn a_body_that_is_shifted_goes_on_with_what_it_was_doing() {
    let slot = Rect::new(100.0, 100.0, 400.0, 300.0);
    let way = vec2(1680.0, -980.0);
    let params = Params::default();
    for doing in ["travel", "hold", "cling", "fall", "glide"] {
        let mut bodies = [Body::new(slot, 1.0), Body::new(slot, 1.0)];
        for body in &mut bodies {
            body.teleport(slot);
            match doing {
                "travel" => body.send_to(slot.translated(vec2(300.0, 0.0))),
                "hold" | "fall" => body.grab(vec2(0.2, 0.3), slot.center(), None, 0.9, &params),
                "cling" => body.grab(vec2(0.2, 0.3), slot.center(), Some(slot), 0.9, &params),
                _ => {
                    body.set_velocity(vec2(2000.0, 300.0));
                    body.glide(Rect::new(0.0, 0.0, 1600.0, 900.0));
                }
            }
        }
        let mut worlds = bodies.map(|body| {
            let mut world = World::new(params.clone());
            world.insert(1, body);
            for _ in 0..4 {
                world.advance(FRAME);
            }
            world
        });
        if doing == "fall" {
            for world in &mut worlds {
                world.body_mut(1).unwrap().send_to(slot);
                world.advance(FRAME);
            }
        }
        worlds[1].body_mut(1).unwrap().shift(way);
        for frame in 0..90 {
            let [there, shifted] = [0, 1].map(|i| worlds[i].seen(1).unwrap());
            for (a, b) in there.iter().zip(&shifted) {
                let off = (*a + way - *b).length();
                assert!(off < 1e-6, "{doing}: off by {off} in frame {frame}");
            }
            for world in &mut worlds {
                world.advance(FRAME);
            }
        }
    }
}
