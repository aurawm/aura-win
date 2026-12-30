//! What happens when a window lands, or hits the edge of a screen.

use super::*;

const NEIGHBOUR: Rect = Rect::new(810.0, 80.0, 500.0, 420.0);

/// Lets a window that hangs still 200px off its slot fall into it, next to a
/// neighbour, and reports each frame.
fn drop_into_slot(params: Params, mut each: impl FnMut(&World<u32>, &[(u32, Event)])) {
    let mut world = world_of(params, &[SLOT, NEIGHBOUR]);
    let uv = vec2(0.5, 0.1);
    let start = SLOT.at(uv);
    world.grab(0, uv, start, None, 0.7);
    world.body_mut(0).unwrap().drag_to(start - vec2(200.0, 0.0));
    run(&mut world, 4.0);
    world.body_mut(0).unwrap().send_to(SLOT);
    for _ in 0..180 {
        let events = world.advance(FRAME);
        each(&world, &events);
    }
    assert!(!world.is_awake());
    assert_eq!(*world.body(0).unwrap().nodes(), surface::flat(SLOT));
}

#[test]
fn a_dropped_window_slams_into_its_slot_instead_of_braking() {
    for params in [Params::default(), soft()] {
        let mut before = 0.0;
        let mut hit = None;
        drop_into_slot(params, |world, events| {
            let body = world.body(0).unwrap();
            let speed = body.velocity().length();
            if let Some((_, Event::Impact(impact))) = events.first() {
                let error = (body.center() - SLOT.center()).length();
                assert!(error < 40.0, "it hit {error}px beside its slot");
                assert!(impact.direction.x > 0.9);
                hit = Some(before);
            } else if hit.is_none() {
                assert!(speed > before, "braked from {before} to {speed}px/s");
            }
            before = speed;
        });
        let speed = hit.expect("it must hit");
        assert!(speed > 1500.0, "only {speed}px/s fast");
    }
}

#[test]
fn a_hard_window_stops_dead_where_it_lands_and_nothing_swings_back() {
    let mut landed = false;
    let mut furthest = [f64::MIN; 2];
    let mut jolt = 0.0_f64;
    drop_into_slot(Params::default(), |world, events| {
        landed |= !events.is_empty();
        let moved = |id, slot: Rect| world.body(id).unwrap().center().x - slot.center().x;
        furthest[0] = furthest[0].max(moved(0, SLOT));
        furthest[1] = furthest[1].max(-moved(1, NEIGHBOUR));
        jolt = jolt.max(moved(1, NEIGHBOUR));
    });
    assert!(landed);
    assert!(furthest[0] < 1.0, "went {}px too far", furthest[0]);
    assert!(furthest[1] < 0.1, "swung back by {}px", furthest[1]);
    assert!((5.0..40.0).contains(&jolt), "neighbour moved by {jolt}px");
}

#[test]
fn an_impact_squashes_a_soft_window_and_jolts_its_neighbour() {
    let mut shape = Vec2::ZERO;
    let mut wobbles = 0;
    let mut was_wide = false;
    let mut jolt = 0.0_f64;
    let mut glow = [0.0_f64; 2];
    let mut hit = false;
    drop_into_slot(soft(), |world, events| {
        hit |= !events.is_empty();
        if !hit {
            assert_eq!(world.body(0).unwrap().glow(), 0.0);
            return;
        }
        for (id, glow) in (0..).zip(&mut glow) {
            *glow = glow.max(world.body(id).unwrap().glow());
        }
        let nodes = world.body(0).unwrap().nodes();
        let width = nodes[3].x - nodes[0].x - SLOT.w;
        let height = nodes[12].y - nodes[0].y - SLOT.h;
        shape = vec2(shape.x.min(width), shape.y.max(height));
        if (width > 0.0) != was_wide {
            was_wide = !was_wide;
            wobbles += 1;
        }
        let neighbour = world.body(1).unwrap();
        let moved = neighbour.center() - NEIGHBOUR.center();
        jolt = jolt.max(moved.x);
    });
    assert!(shape.x < -15.0, "squashed by {}px only", shape.x);
    assert!(shape.y > 3.0, "it should bulge, but by {}px", shape.y);
    assert!(wobbles >= 4, "wobbled {wobbles} times");
    assert!((5.0..60.0).contains(&jolt), "neighbour moved by {jolt}px");
    assert!(glow[0] > glow[1] && glow[1] > 0.2, "glowed {glow:?}");
}

#[test]
fn a_faster_throw_arrives_sooner_and_hits_harder() {
    let throw = |speed: f64| {
        let mut world = world_with(&[Rect::new(0.0, 0.0, 400.0, 400.0)]);
        world.grab(0, vec2(0.5, 0.5), vec2(200.0, 200.0), None, 1.0);
        world.advance(FRAME);
        let body = world.body_mut(0).unwrap();
        body.set_velocity(vec2(speed, 0.0));
        body.send_to(Rect::new(700.0, 0.0, 400.0, 400.0));
        for frame in 0..60 {
            if let Some((_, Event::Impact(impact))) = world.advance(FRAME).first() {
                return (frame, impact.speed);
            }
        }
        panic!("never arrived");
    };
    let (slow, fast) = (throw(1000.0), throw(6000.0));
    assert!(fast.0 < slow.0 && fast.1 > slow.1, "{slow:?} {fast:?}");
}

#[test]
fn a_thrown_window_hits_its_slot_and_shakes_the_others_from_near_to_far() {
    let near = Rect::new(820.0, 0.0, 380.0, 400.0);
    let far = Rect::new(1210.0, 0.0, 380.0, 400.0);
    let slot = Rect::new(400.0, 0.0, 400.0, 400.0);
    let mut world = world_with(&[Rect::new(0.0, 0.0, 400.0, 400.0), near, far]);

    world.grab(0, vec2(0.5, 0.5), vec2(200.0, 200.0), None, 1.0);
    world.advance(FRAME);
    let body = world.body_mut(0).unwrap();
    body.set_velocity(vec2(2500.0, 0.0));
    body.send_to(slot);

    let mut first_moved = [None::<u32>; 3];
    let mut impacts = 0;
    for frame in 0..180 {
        let events = world.advance(FRAME);
        impacts += events
            .iter()
            .filter(|(id, e)| *id == 0 && matches!(e, Event::Impact(_)))
            .count();
        for id in [1, 2] {
            let body = world.body(id).unwrap();
            if first_moved[id as usize].is_none() && body.velocity().length() > 1.0 {
                assert!(body.velocity().x > 0.0, "pushed away from the impact");
                first_moved[id as usize] = Some(frame);
            }
        }
    }
    assert_eq!(impacts, 1);
    let (near_at, far_at) = (first_moved[1].unwrap(), first_moved[2].unwrap());
    assert!(near_at < far_at, "near {near_at}, far {far_at}");
    assert!(!world.is_awake(), "everything returns to rest");
    assert_eq!(*world.body(2).unwrap().nodes(), surface::flat(far));
}

#[test]
fn putting_a_window_down_gently_shakes_nothing() {
    let other = Rect::new(820.0, 80.0, 300.0, 420.0);
    let mut world = world_with(&[SLOT, other]);
    world.grab(0, vec2(0.5, 0.1), SLOT.at(vec2(0.5, 0.1)), None, 1.0);
    run(&mut world, 1.0);
    world.body_mut(0).unwrap().send_to(SLOT);
    for _ in 0..180 {
        let events = world.advance(FRAME);
        assert!(events.is_empty(), "{events:?}");
        assert_eq!(*world.body(1).unwrap().nodes(), surface::flat(other));
    }
}

#[test]
fn hidden_windows_ignore_shocks() {
    let mut world = world_with(&[SLOT, Rect::new(820.0, 80.0, 300.0, 420.0)]);
    world.body_mut(1).unwrap().tangible = false;
    world.shock(
        0,
        Impact {
            slot: SLOT,
            direction: vec2(1.0, 0.0),
            speed: 5000.0,
        },
    );
    run(&mut world, 0.2);
    assert!(!world.body(1).unwrap().is_awake());
}

#[test]
fn a_thrown_hard_window_stops_at_the_edge_unless_it_may_bounce() {
    let bounds = Rect::new(0.0, 0.0, 1600.0, 900.0);
    for bounce in [0.0, 0.6] {
        let mut params = Params::default();
        params.throw.bounce = bounce;
        let mut world = world_of(params, &[Rect::new(1000.0, 300.0, 400.0, 300.0)]);
        let body = world.body_mut(0).unwrap();
        body.set_velocity(vec2(4000.0, 0.0));
        body.glide(bounds);
        let mut hits = 0;
        let mut back = 0.0_f64;
        for _ in 0..300 {
            for (_, event) in world.advance(FRAME) {
                hits += i32::from(matches!(event, Event::Bounce(_)));
            }
            let body = world.body(0).unwrap();
            assert_flat_and_upright(body);
            assert!(body.nodes()[15].x < 1600.001, "it is over the edge");
            back = back.min(body.velocity().x);
        }
        assert!(!world.is_awake());
        let right = world.body(0).unwrap().nodes()[15].x;
        if bounce == 0.0 {
            assert_eq!((hits, back, right), (1, 0.0, 1600.0));
        } else {
            assert!(back < -1500.0 && right < 1400.0, "{back}px/s, {right}px");
        }
    }
}

#[test]
fn a_hard_window_thrown_from_beyond_the_edge_comes_back_without_a_jump() {
    let mut world = world_with(&[Rect::new(1400.0, 300.0, 400.0, 300.0)]);
    let body = world.body_mut(0).unwrap();
    body.set_velocity(vec2(3000.0, 1500.0));
    body.glide(Rect::new(0.0, 0.0, 1600.0, 900.0));
    let mut before = world.body(0).unwrap().center();
    for _ in 0..180 {
        world.advance(FRAME);
        let center = world.body(0).unwrap().center();
        let step = (center.x - before.x).abs();
        assert!(step < 80.0, "jumped by {step}px");
        before = center;
    }
    assert!(!world.is_awake());
    assert_eq!(world.body(0).unwrap().nodes()[15].x, 1600.0);
}

#[test]
fn a_thrown_soft_window_bounces_and_stays_on_screen() {
    let bounds = Rect::new(0.0, 0.0, 1600.0, 900.0);
    let mut world = world_of(soft(), &[Rect::new(1000.0, 300.0, 400.0, 300.0)]);
    let body = world.body_mut(0).unwrap();
    body.set_velocity(vec2(4000.0, -2600.0));
    body.glide(bounds);

    let mut turned_back = false;
    let mut squashed = 0.0_f64;
    let mut rest = None;
    let mut bounces = Vec::new();
    for frame in 0..600 {
        for (_, event) in world.advance(FRAME) {
            match event {
                Event::CameToRest(slot) => rest = Some(slot),
                Event::Bounce(impact) => bounces.push((frame, impact)),
                Event::Impact(_) => panic!("it is nowhere near a slot"),
            }
        }
        let body = world.body(0).unwrap();
        turned_back |= body.velocity().x < -50.0;
        squashed = squashed.max(deformation(body));
        for node in body.nodes() {
            assert!(node.x > -1.0 && node.x < 1601.0 && node.y > -1.0 && node.y < 901.0);
        }
    }
    assert!(turned_back, "it should bounce off the right edge");
    assert!(squashed > 10.0, "and flatten against it, but {squashed}px");
    assert!((2..8).contains(&bounces.len()), "{bounces:?}");
    let again = |pair: &[(i32, Impact)]| pair[0].1.direction == pair[1].1.direction;
    assert!(!bounces.windows(2).any(again), "one hit is one bounce");
    let (first, last) = (bounces[0].1, bounces[bounces.len() - 1].1);
    assert!(first.speed > last.speed, "it gets slower");
    let rest = rest.expect("it should come to rest");
    assert!(!world.is_awake());
    assert_eq!(*world.body(0).unwrap().nodes(), surface::flat(rest));
    assert_eq!(rest, rest.moved_inside(bounds));
}
