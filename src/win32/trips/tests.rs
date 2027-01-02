//! Where pictures are, and when windows hear of their place.

use super::*;
use crate::glide::Ease;

const WINDOW: Handle = Handle(1);
const BAR: Handle = Handle(3);
const STILL: Handle = Handle(4);
const FROM: Rect = Rect::new(0.0, 0.0, 500.0, 400.0);
const TO: Rect = Rect::new(1000.0, 200.0, 800.0, 300.0);
const SCREEN: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
const TIME: f64 = 0.2;
const PACE: Pace = Pace {
    time: TIME,
    ease: Ease::Spring,
};
const PICTURE: f64 = 1.0 / 60.0;

/// The place of a bar. The window has an invisible edge of 7 px on both sides.
fn above(outer: Rect) -> Rect {
    Rect::new(outer.x + 7.0, outer.y - 26.0, outer.w - 14.0, 26.0)
}

/// Where one sees a picture on the screen at a time, in whole pixels.
fn place(moved: &Moved, now: f64) -> Rect {
    let place = moved.glide.place(now);
    let corner = |(_, view): (Rect, Glide)| view.place(now).min();
    in_pixels(place.translated(-moved.view.map_or(Vec2::ZERO, corner)))
}

fn trip(from: Rect, to: Rect, last: Option<Trip>) -> Trip {
    Trip::new(from, to, 0.0, PACE, last).unwrap()
}

/// One window behind a curtain, which does what it is asked a while later.
struct Scene {
    trips: Trips,
    window: Rect,
    delay: f64,
    /// When it does what.
    queue: Vec<(f64, Rect)>,
    now: f64,
    count: u32,
    /// What there is if somebody needs one, and since which picture.
    still: Option<Handle>,
    still_since: u32,
}

impl Scene {
    fn new(delay: f64) -> Self {
        let all = [(WINDOW, trip(FROM, TO, None))].into();
        Self {
            trips: Trips {
                all,
                ..Trips::default()
            },
            window: FROM,
            delay,
            queue: Vec::new(),
            now: 0.0,
            count: 0,
            still: Some(STILL),
            still_since: 0,
        }
    }

    /// Where the pictures are next, and what the windows are asked then. `answer` says what
    /// a window makes of a place.
    fn step(&mut self, answer: impl Fn(Rect) -> Rect) -> (BTreeMap<Handle, Moved>, Vec<Order>) {
        self.now += PICTURE;
        let safe = (self.count >= 2).then_some(SCREEN);
        self.count += 1;
        let due = |(at, _): &(f64, Rect)| *at <= self.now;
        while self.queue.first().is_some_and(due) {
            self.window = answer(self.queue.remove(0).1);
        }
        for window in self.trips.without_still() {
            self.trips.take_still(window, self.still);
            self.still_since = self.count;
        }
        if self.count >= self.still_since + 2 {
            self.trips.freeze(STILL);
        }
        let places = self.trips.go_on(self.now, |_| Some(self.window));
        let orders = self.trips.ask(safe, |_| Some(self.window));
        let at = self.now + self.delay;
        self.queue.extend(orders.iter().map(|(_, to)| (at, *to)));
        (places, orders)
    }

    /// The same, with the window itself if there is no picture of it.
    fn picture(&mut self, answer: impl Fn(Rect) -> Rect) -> (Rect, Vec<Order>) {
        let (places, orders) = self.step(answer);
        let place = places.get(&WINDOW).map(|moved| place(moved, self.now));
        (place.unwrap_or(self.window), orders)
    }

    fn film(&mut self, count: usize, answer: impl Fn(Rect) -> Rect) -> Vec<Rect> {
        (0..count).map(|_| self.picture(&answer).0).collect()
    }

    /// How much there is to be seen of the still, picture by picture, and whether the window
    /// has got its new size meanwhile and for how long.
    fn stills(&mut self, count: usize) -> Vec<(f64, Option<f64>)> {
        let mut since = None;
        let mut picture = |_| {
            let moved = self.step(|to| to).0.get(&WINDOW).copied();
            if self.window == TO {
                since = since.or(Some(self.now));
            }
            let still = moved.and_then(|moved| moved.still);
            (
                still.map_or(0.0, |still| still.1.at(self.now)),
                since.map(|since| self.now - since),
            )
        };
        (0..count).map(&mut picture).collect()
    }
}

fn longest_step(film: &[Rect]) -> f64 {
    let step = |two: &[Rect]| {
        let (min, max) = (two[1].min() - two[0].min(), two[1].max() - two[0].max());
        min.length().max(max.length())
    };
    film.windows(2).map(step).fold(0.0, f64::max)
}

#[test]
fn a_window_only_hears_of_it_once_the_curtain_hides_it() {
    let mut scene = Scene::new(0.0);
    assert_eq!(scene.picture(|to| to), (FROM, vec![]));
    // The picture moves from the start.
    let (second, orders) = scene.picture(|to| to);
    assert!(second.x > FROM.x && orders.is_empty());
    assert_eq!(scene.picture(|to| to).1, [(WINDOW, TO)]);
    // Once is enough.
    for _ in 0..60 {
        assert!(scene.picture(|to| to).1.is_empty());
    }
    assert!(scene.trips.all.is_empty());
}

#[test]
fn one_does_not_see_how_long_the_program_takes() {
    let films = [0.0, 0.03, 0.1, 0.24].map(|delay| Scene::new(delay).film(30, |to| to));
    assert!(films.iter().all(|film| *film == films[0]), "{films:?}");
    let film = &films[0];
    assert!(film.windows(2).all(|two| two[1].x >= two[0].x), "{film:?}");
    assert!(longest_step(film) < 300.0, "{film:?}");
    assert_eq!(film[29], TO);
    // If it takes even longer, the picture waits for it, but not forever.
    assert_eq!(Scene::new(0.4).film(60, |to| to)[..30], film[..]);
    let hung = Scene::new(9.0).film(60, |to| to);
    assert_eq!((hung[25], hung[59]), (TO, FROM));
}

#[test]
fn a_picture_ends_where_its_window_really_is() {
    // This one is never narrower than that, and only comes in whole characters.
    let least = |to: Rect| Rect::new(to.x, to.y, to.w.max(1000.0), to.h - 13.0);
    for delay in [0.0, 0.05, 0.1] {
        let mut scene = Scene::new(delay);
        let film = scene.film(60, least);
        assert_eq!(film[59], least(TO));
        assert!(longest_step(&film) < 300.0, "{film:?}");
        // It does not get there with a jump.
        assert!(longest_step(&film[10..]) < 60.0, "{film:?}");
    }
}

#[test]
fn a_picture_does_not_go_where_its_window_was_to_go_before() {
    let middle = Rect::new(300.0, 0.0, 500.0, 400.0);
    let mut scene = Scene::new(0.08);
    let last = Trip {
        has_started: true,
        asked_at: Some(0.0),
        ..trip(FROM, middle, None)
    };
    scene.trips.all = [(WINDOW, trip(FROM, TO, Some(last)))].into();
    // It has not even begun with that.
    scene.queue = vec![(0.07, middle)];
    let film = scene.film(60, |to| to);
    assert!(film.windows(2).all(|two| two[1].x >= two[0].x), "{film:?}");
    assert_eq!(film[59], TO);
}

#[test]
fn one_does_not_see_a_program_draw() {
    for delay in [0.0, 0.05, 0.2] {
        let stills = Scene::new(delay).stills(60);
        for (still, since) in &stills {
            // Nothing of the live picture until the program has had time to draw.
            let is_hidden = since.is_none_or(|since| since < EFFORT);
            assert!(!is_hidden || since.is_none() || *still == 1.0, "{stills:?}");
        }
        // Then it fades, without a jump and without coming back.
        let fading = &stills[stills
            .iter()
            .position(|(_, since)| since.is_some())
            .unwrap()..];
        let steps = fading.windows(2).map(|two| two[0].0 - two[1].0);
        let is_even = |step: f64| (-1e-9..=PICTURE / BLEND + 1e-9).contains(&step);
        assert!({ steps }.all(is_even), "{stills:?}");
        assert_eq!(stills[59].0, 0.0);
    }
}

#[test]
fn a_window_has_to_wait_for_its_still() {
    let mut scene = Scene::new(0.0);
    assert_eq!(scene.trips.without_still(), [WINDOW]);
    // One that is only about to become one hides nothing.
    scene.trips.take_still(WINDOW, Some(STILL));
    for _ in 0..3 {
        scene.trips.go_on(0.1, |_| Some(FROM));
        assert!(scene.trips.ask(Some(SCREEN), |_| Some(FROM)).is_empty());
    }
    assert!(scene.trips.stills().contains(&STILL) && scene.trips.without_still().is_empty());
    scene.trips.freeze(STILL);
    let orders = scene.trips.ask(Some(SCREEN), |_| Some(FROM));
    assert_eq!(orders, [(WINDOW, TO)]);
}

/// Windows shows a live picture with the old size for a moment, so a bar would be half as wide.
#[test]
fn a_bar_that_gets_wider_has_a_still_as_well() {
    const OTHER: Handle = Handle(5);
    // The bar is above the screen at first.
    let larger = SCREEN.around(above(FROM));
    let mut scene = Scene::new(0.0);
    scene.trips.attach(BAR, WINDOW, above(TO));
    assert_eq!(scene.trips.without_still(), [WINDOW, BAR]);
    scene.trips.take_still(WINDOW, Some(STILL));
    scene.trips.take_still(BAR, Some(OTHER));
    scene.trips.freeze(STILL);
    // That of the bar still changes.
    scene.trips.go_on(0.1, |_| Some(FROM));
    assert!(scene.trips.ask(Some(larger), |_| Some(FROM)).is_empty());
    scene.trips.freeze(OTHER);
    assert!(scene.trips.stills().contains(&OTHER) && scene.trips.without_still().is_empty());
    let orders = scene.trips.ask(Some(larger), |_| Some(FROM));
    assert_eq!(orders, [(WINDOW, TO), (BAR, above(TO))]);
    let mut of_bar = |now| {
        let places = scene.trips.go_on(now, |_| Some(TO));
        let still = places.get(&BAR).and_then(|bar| bar.still);
        still.map(|(picture, fade)| (picture, fade.at(now)))
    };
    assert_eq!(of_bar(0.1 + PICTURE), Some((OTHER, 1.0)));
    assert_eq!(of_bar(1.0), Some((OTHER, 1.0)));
    assert_eq!(of_bar(1.0 + BLEND), None);
    assert!(scene.trips.all.is_empty());
}

#[test]
fn a_bar_that_stays_as_wide_needs_no_still() {
    let mut scene = Scene::new(0.0);
    let lower = FROM.translated(vec2(0.0, 300.0));
    scene.trips.all = [(WINDOW, trip(FROM, lower, None))].into();
    scene.trips.attach(BAR, WINDOW, above(lower));
    assert!(scene.trips.without_still().is_empty());
}

#[test]
fn windows_also_glide_without_stills() {
    // Windows does not make any, or a window only moves and there is nothing to draw.
    let mut scene = Scene::new(0.0);
    scene.still = None;
    let mut only_moves = Scene::new(0.0);
    let beside = FROM.translated(vec2(700.0, 0.0));
    only_moves.trips.all = [(WINDOW, trip(FROM, beside, None))].into();
    assert!(only_moves.trips.without_still().is_empty());
    for (mut scene, goal) in [(scene, TO), (only_moves, beside)] {
        scene.film(2, |to| to);
        assert_eq!(scene.picture(|to| to).1, [(WINDOW, goal)]);
        assert_eq!(scene.film(40, |to| to)[39], goal);
        assert!(scene.trips.all.is_empty());
    }
}

#[test]
fn a_still_comes_back_before_a_window_changes_again() {
    let mut scene = Scene::new(0.0);
    // It has begun to fade.
    let half = (0..60).find(|_| {
        let still = scene.step(|to| to).0[&WINDOW].still;
        still.is_some_and(|(_, fade)| (0.2..0.8).contains(&fade.at(scene.now)))
    });
    assert!(half.is_some());
    let last = scene.trips.all.get(&WINDOW).copied();
    let next = Trip::new(scene.window, FROM, scene.now, PACE, last).unwrap();
    scene.trips.all.insert(WINDOW, next);
    assert!(scene.trips.without_still().is_empty());
    let mut last = 0.0;
    loop {
        let (places, orders) = scene.step(|to| to);
        let opacity = places[&WINDOW].still.unwrap().1.at(scene.now);
        assert!(opacity > last || opacity == 1.0);
        last = opacity;
        if !orders.is_empty() {
            break;
        }
    }
    assert_eq!(last, 1.0);
    scene.film(60, |to| to);
    assert!(scene.trips.all.is_empty() && scene.window == FROM);
}

#[test]
fn a_window_that_somebody_takes_is_where_it_is() {
    let mut scene = Scene::new(0.0);
    scene.film(5, |to| to);
    let places = scene.trips.go_on(0.1, |_| None);
    assert!(places.is_empty());
    assert!(scene.trips.all.is_empty());
}

#[test]
fn a_window_stays_where_there_is_no_curtain() {
    let mut trips = Trips {
        all: [(WINDOW, trip(FROM, TO, None))].into(),
        ..Trips::default()
    };
    let small = Some(Rect::new(0.0, 0.0, 1000.0, 1000.0));
    for picture in 1..60 {
        trips.go_on(f64::from(picture) * PICTURE, |_| Some(FROM));
        assert!(trips.ask(small, |_| Some(FROM)).is_empty());
    }
    assert_eq!(trips.region(), Some(FROM.around(TO)));
    assert_eq!(trips.jump(), [(WINDOW, TO)]);
}

/// Whatever the reason, the window has to get to its place, and the curtain has to go.
#[test]
fn nobody_waits_long_for_a_curtain_that_does_not_come() {
    let mut scene = Scene::new(0.0);
    let mut asked = None;
    for _ in 0..240 {
        scene.now += PICTURE;
        let places = scene.trips.go_on(scene.now, |_| Some(scene.window));
        for (_, to) in scene.trips.ask(None, |_| Some(scene.window)) {
            (scene.window, asked) = (to, Some(scene.now));
        }
        if places.is_empty() {
            break;
        }
    }
    assert!(asked.is_some_and(|at| at < 1.5), "{asked:?}");
    assert_eq!((scene.window, scene.trips.all.len()), (TO, 0));
}

/// Many programs want a slightly different size, and then all others get one as well.
#[test]
fn a_still_stays_if_the_goal_changes_a_little() {
    let mut scene = Scene::new(0.0);
    let is_near = |scene: &mut Scene| scene.picture(|to| to).0.x > TO.x - 5.0;
    assert!((0..30).any(|_| is_near(&mut scene)) && scene.window == TO);
    let goal = Rect::from_min_size(TO.min(), TO.size() - vec2(4.0, 6.0));
    assert!(
        scene
            .trips
            .send(WINDOW, scene.window, goal, scene.now, PACE)
    );
    let mut amounts = Vec::new();
    for _ in 0..30 {
        let (places, _) = scene.step(|to| to);
        let still = places.get(&WINDOW).and_then(|moved| moved.still);
        amounts.push(still.map_or(0.0, |(_, fade)| fade.at(scene.now)));
    }
    // It has begun to fade, so it comes back first. The program draws behind it.
    let mut steps = amounts.windows(2).map(|pair| (pair[0] - pair[1]).abs());
    assert!(steps.all(|step| step < 0.2), "{amounts:?}");
    assert!(amounts[0] > 0.0 && amounts.contains(&1.0), "{amounts:?}");
    assert_eq!((scene.window, amounts[29]), (goal, 0.0));
}

/// Somebody may press key after key.
#[test]
fn a_window_that_is_sent_again_and_again_does_not_wait_longer() {
    let mut scene = Scene::new(0.0);
    let is_asked = (0..120).any(|count| {
        scene.now += PICTURE;
        let to = TO.translated(vec2(f64::from(count % 5), 0.0));
        scene.trips.send(WINDOW, FROM, to, scene.now, PACE);
        scene.trips.go_on(scene.now, |_| Some(FROM));
        !scene.trips.ask(None, |_| Some(FROM)).is_empty()
    });
    assert!(is_asked && scene.now < 1.5, "{:.1} s", scene.now);
}

/// Whoever makes the pictures waits for the compositor, and that may take a minute if it has much to
/// do.
#[test]
fn a_window_hears_of_its_place_in_time_even_if_no_picture_comes() {
    let mut scene = Scene::new(0.0);
    let real = |_| Some(FROM);
    scene.trips.go_on(0.1, real);
    assert!(scene.trips.ask_overdue(0.9, real).is_empty());
    assert_eq!(scene.trips.ask_overdue(1.1, real), [(WINDOW, TO)]);
    assert!(scene.trips.ask_overdue(1.2, real).is_empty());
    // Its program draws by now. A still would keep that in front of what it has drawn in the end,
    // also if somebody has begun with one before.
    assert!(scene.trips.without_still().is_empty());
    scene.trips.take_still(WINDOW, Some(STILL));
    assert!(scene.trips.stills().is_empty());
    // Once pictures come again it has been there for long, and there is nothing left to see.
    assert!(scene.trips.go_on(20.0, |_| Some(TO)).is_empty());
}

/// Its program may move it all the time.
#[test]
fn a_window_that_never_rests_does_not_keep_the_curtain() {
    let mut scene = Scene::new(0.0);
    let mut count = 0;
    while !scene.step(|to| to).0.is_empty() {
        count += 1;
        let off = f64::from(count % 7) * 30.0;
        if count > 10 {
            scene.window = TO.translated(vec2(off, off));
        }
        assert!(count < 180, "it is still there after {:.1} s", scene.now);
    }
}

#[test]
fn a_bar_is_always_right_above_its_window() {
    let mut scene = Scene::new(0.0);
    assert_eq!(scene.trips.attach(BAR, Handle(2), above(TO)), above(TO));
    // It stays where it is until the curtain hides it as well.
    assert_eq!(scene.trips.attach(BAR, WINDOW, above(TO)), above(FROM));
    let mut orders = Vec::new();
    for _ in 0..10 {
        let (places, new) = scene.step(|to| to);
        let [bar, window] = [BAR, WINDOW].map(|it| places[&it].glide.place(scene.now));
        assert_eq!(in_pixels(bar), in_pixels(above(window)));
        orders.extend(new);
    }
    // That is above the screen at first, so the curtain has to be larger.
    assert_eq!(orders, []);
    assert_eq!(scene.trips.jump(), [(WINDOW, TO), (BAR, above(TO))]);
}

#[test]
fn a_bar_goes_with_the_window_that_can_be_seen() {
    let bar = Rect::new(1000.0, 174.0, 800.0, 26.0);
    let mut trips = Trips::default();
    let (one, other) = (Handle(1), Handle(2));
    trips.all = [one, other].map(|w| (w, trip(FROM, TO, None))).into();
    trips.attach(BAR, one, bar);
    trips.attach(BAR, other, bar);
    assert_eq!(trips.all[&one].bar, None);
    assert_eq!(trips.all[&other].bar.map(|tabs| tabs.bar), Some(BAR));
    if let Some(trip) = trips.all.get_mut(&other) {
        trip.asked_at = Some(0.0);
    }
    // Its own window is there already, and only the picture is not.
    assert_eq!(trips.attach(BAR, other, bar), bar);
}

// --- views that go to another part of a workspace ---------------------------

const COMES: Handle = Handle(5);
const PART: Rect = Rect::new(0.0, 30.0, 1920.0, 1010.0);
const LEFT: Rect = Rect::new(10.0, 40.0, 1900.0, 990.0);
const PARKED: Rect = Rect::new(0.0, 1200.0, 1900.0, 990.0);
const FAR: Vec2 = vec2(1960.0, 0.0);

/// Goes `far` from where the view was at `from`.
fn slide(from: Vec2, to: Vec2) -> Slide {
    Slide {
        screen: SCREEN,
        part: PART,
        from,
        to,
        pace: PACE,
        dissolves: false,
    }
}

/// One window that leaves with a view, and one that comes.
struct Views {
    trips: Trips,
    /// Where they are themselves.
    real: BTreeMap<Handle, Rect>,
    now: f64,
    count: u32,
    /// Where in the workspace the view was at first.
    start: Vec2,
    /// Whether somebody says which part a window comes to. If it is on the screen, it may come from
    /// another one.
    knows_parts: bool,
}

impl Views {
    fn new() -> Self {
        Self::from(Vec2::ZERO)
    }

    fn from(start: Vec2) -> Self {
        let real = [(WINDOW, LEFT), (COMES, PARKED)].into();
        let mut views = Self {
            trips: Trips::default(),
            start,
            real,
            now: 0.0,
            count: 0,
            knows_parts: true,
        };
        views.look(true);
        views
    }

    /// Goes to the right, or back.
    fn look(&mut self, is_right: bool) {
        let (from, to) = if is_right {
            (self.start, self.start + FAR)
        } else {
            (self.start + FAR, self.start)
        };
        let (goes, comes) = if is_right {
            (WINDOW, COMES)
        } else {
            (COMES, WINDOW)
        };
        let away = LEFT.translated(from - to);
        let ways = [(goes, PARKED, away), (comes, LEFT, LEFT)];
        for (window, to_place, seen) in ways {
            // The part that each of them is in, as large as the screen.
            let part = SCREEN.translated(seen.min() - LEFT.min());
            let way = Way {
                to: to_place,
                seen: [seen; 2],
                within: (self.knows_parts || window != comes).then_some(part),
            };
            let real = self.real[&window];
            (self.trips).slide(window, real, way, &slide(from, to), self.now);
        }
    }

    fn place(&self, moved: &Moved) -> Rect {
        place(moved, self.now)
    }

    /// The next picture. The windows do as they are told if `is_quick`.
    fn step(&mut self, is_quick: bool) -> BTreeMap<Handle, Moved> {
        self.now += PICTURE;
        let safe = (self.count >= 2).then_some(SCREEN);
        self.count += 1;
        let real = self.real.clone();
        let real = |window: Handle| real.get(&window).copied();
        let places = self.trips.go_on(self.now, real);
        let orders = self.trips.ask(safe, real);
        if is_quick {
            self.real.extend(orders);
        }
        places
    }
}

#[test]
fn everything_moves_with_the_view() {
    let mut views = Views::new();
    let mut film = Vec::new();
    while let places @ [_, ..] = &views.step(true).into_iter().collect::<Vec<_>>()[..] {
        let [(_, goes), (_, comes)] = places else {
            panic!("{places:?}");
        };
        let parts = [goes, comes].map(|moved| moved.view.map(|(part, _)| part));
        assert_eq!(parts, [Some(PART); 2]);
        // Always as far from each other as the parts of the workspace are.
        assert_eq!(views.place(comes), views.place(goes).translated(FAR));
        film.push(views.place(goes));
        assert!(film.len() < 60);
    }
    assert_eq!(film[0], LEFT);
    assert!(film.windows(2).all(|two| two[1].x <= two[0].x), "{film:?}");
    assert!(film.len() > 10 && longest_step(&film) < 500.0, "{film:?}");
    let last = film[film.len() - 1];
    assert!((last.x - (LEFT.x - FAR.x)).abs() < 40.0, "{film:?}");
    // The windows themselves have been there for a while, and nobody needs the view any more.
    assert_eq!(views.real, [(WINDOW, PARKED), (COMES, LEFT)].into());
    assert!(views.trips.all.is_empty() && views.trips.region().is_none());
    assert_eq!(views.trips.views.of(Some(SCREEN)), None);
}

/// Somebody may go from workspace to workspace all day. The compositor calculates with numbers that
/// are not precise if they are large.
#[test]
fn a_view_counts_from_where_it_has_begun() {
    const FURTHER: f64 = 1e9;
    let [near, far] = [0.0, FURTHER].map(|start| {
        let mut views = Views::from(vec2(start, 0.0));
        assert!(views.trips.is_sliding(SCREEN, 0.0));
        let places: Vec<_> = (0..5).map(|_| views.step(true)).collect();
        views.look(false);
        let back: Vec<_> = (0..60).map(|_| views.step(true)).collect();
        assert!(!views.trips.is_sliding(SCREEN, views.now));
        [places, back].concat()
    });
    assert_eq!(near, far);
}

/// Such a window would cover what is in the next part, and its program has not drawn all of it.
#[test]
fn nothing_is_to_be_seen_of_a_window_outside_of_its_own_part() {
    let mut views = Views::new();
    let parts = |places: &BTreeMap<Handle, Moved>| [WINDOW, COMES].map(|it| places[&it].within);
    let expected = [Some(SCREEN), Some(SCREEN.translated(FAR))];
    for _ in 0..5 {
        assert_eq!(parts(&views.step(true)), expected);
    }
    // It has not left yet, so it does not come from anywhere else.
    views.knows_parts = false;
    views.look(false);
    assert_eq!(parts(&views.step(true)), expected);
    // That goes for a new place in there as well.
    let (real, half) = (views.real[&WINDOW], Rect::new(10.0, 40.0, 945.0, 990.0));
    (views.trips).send(WINDOW, real, half, views.now, PACE);
    assert_eq!(parts(&views.step(true)), expected);
    // This one is on its way from one part to another.
    let way = Way {
        to: LEFT,
        seen: [LEFT.translated(-FAR), LEFT],
        within: None,
    };
    let slide = slide(views.start, views.start + FAR);
    (views.trips).slide(WINDOW, LEFT, way, &slide, views.now);
    assert_eq!(views.step(true)[&WINDOW].within, None);
}

/// Nobody is to see the windows themselves go, and the curtain only has to hide where they slide.
#[test]
fn windows_of_a_view_wait_for_its_curtain() {
    let mut views = Views::new();
    assert_eq!(views.trips.region(), Some(PART));
    let real = views.real.clone();
    let real = |window: Handle| real.get(&window).copied();
    for picture in 1..30 {
        let now = f64::from(picture) * PICTURE;
        views.trips.go_on(now, real);
        assert!(!views.trips.all[&WINDOW].has_been_asked());
        assert!(views.trips.ask(None, real).is_empty());
    }
    let orders = views.trips.ask(Some(PART), real);
    assert_eq!(orders, [(WINDOW, PARKED), (COMES, LEFT)]);
}

#[test]
fn somebody_can_turn_back_on_the_way() {
    // Before the windows have heard of it, and after that.
    for (pictures, is_quick) in [(1, true), (2, true), (4, true), (7, true), (4, false)] {
        let mut views = Views::new();
        let mut film = Vec::new();
        for _ in 0..pictures {
            let moved = views.step(is_quick)[&WINDOW];
            film.push(views.place(&moved));
        }
        views.look(false);
        for _ in 0..60 {
            let places = views.step(true);
            if let (Some(goes), Some(comes)) = (places.get(&WINDOW), places.get(&COMES)) {
                assert_eq!(views.place(comes), views.place(goes).translated(FAR));
            }
            film.extend(places.get(&WINDOW).map(|moved| views.place(moved)));
        }
        // Without a jump, and to where it was.
        assert!(longest_step(&film) < 500.0, "{film:?}");
        assert!(film[film.len() - 1].x > LEFT.x - 40.0, "{film:?}");
        assert_eq!(views.real, [(WINDOW, LEFT), (COMES, PARKED)].into());
        assert!(views.trips.all.is_empty());
    }
}

/// Its program is slow, and may still do what it was asked first.
#[test]
fn a_window_that_was_asked_to_leave_is_asked_to_stay() {
    let mut views = Views::new();
    let nobody_asked = views.trips.all[&WINDOW].has_been_asked();
    (0..3).for_each(|_| _ = views.step(false));
    assert!(!nobody_asked && views.trips.all[&WINDOW].has_been_asked());
    views.look(false);
    assert!(!views.trips.all[&WINDOW].has_been_asked());
    // One that nobody has asked for anything is there already.
    let mut views = Views::new();
    views.look(false);
    assert!(views.trips.all[&WINDOW].has_been_asked());
}

#[test]
fn one_does_not_see_that_a_program_is_slow_to_leave() {
    let mut views = Views::new();
    for _ in 0..20 {
        let places = views.step(false);
        let [comes, goes] = [COMES, WINDOW].map(|it| views.place(&places[&it]));
        assert_eq!(comes, goes.translated(FAR));
    }
    // It is beside the screen, and its window still is not.
    let place = views.step(false)[&WINDOW];
    assert_eq!(Rect::within(views.place(&place), PART), None);
    // But not forever.
    (0..60).for_each(|_| _ = views.step(false));
    assert!(views.trips.all.is_empty());
}

#[test]
fn a_window_that_gets_another_tile_does_so_on_the_way() {
    let mut views = Views::new();
    (0..5).for_each(|_| _ = views.step(true));
    let half = Rect::new(10.0, 40.0, 945.0, 990.0);
    let before = views.trips.all[&COMES];
    let real = views.real[&COMES];
    assert!((views.trips).send(COMES, real, half, views.now, PACE));
    views.trips.take_still(COMES, None);
    let after = views.trips.all[&COMES];
    let view = views.trips.views.of(Some(SCREEN));
    let [after, before] = [after, before].map(|trip| views.place(&trip.seen(view)));
    assert_eq!(after, before);
    (0..60).for_each(|_| _ = views.step(true));
    assert_eq!(views.real[&COMES], half);
    assert!(views.trips.all.is_empty());
}

/// Terminals only come in whole characters.
#[test]
fn a_picture_in_a_view_ends_where_its_window_really_is() {
    let mut views = Views::new();
    (0..4).for_each(|_| _ = views.step(true));
    let real = Rect::new(10.0, 40.0, 1890.0, 970.0);
    views.real.insert(COMES, real);
    let mut last = None;
    for _ in 0..60 {
        let moved = views.step(true).get(&COMES).copied();
        last = moved.map(|it| views.place(&it)).or(last);
    }
    assert_eq!(last.map(|last| last.size()), Some(real.size()));
    assert!(last.is_some_and(|last| (last.x - real.x).abs() < 40.0));
    assert!(views.trips.all.is_empty());
}

/// It may have got another size a moment ago, and whoever sent it away did not know yet.
#[test]
fn a_window_leaves_as_large_as_it_is() {
    let small = Rect::new(10.0, 40.0, 945.0, 990.0);
    let corner = PARKED.min();
    let mut views = Views::new();
    views.real.insert(WINDOW, small);
    (0..60).for_each(|_| _ = views.step(true));
    let place = views.real[&WINDOW];
    assert_eq!(place, Rect::from_min_size(corner, small.size()));
    assert!(views.trips.all.is_empty());
}

#[test]
fn tabs_slide_with_their_window() {
    let mut views = Views::new();
    assert!(views.trips.is_without_bar(WINDOW) && !views.trips.is_without_bar(Handle(9)));
    // It is still there, and belongs where the window waits.
    let now = views.trips.attach(BAR, WINDOW, above(PARKED));
    assert_eq!(now, above(LEFT));
    assert!(!views.trips.is_without_bar(WINDOW));
    for _ in 0..10 {
        let places = views.step(true);
        let [bar, window] = [BAR, WINDOW].map(|it| views.place(&places[&it]));
        assert_eq!(bar, above(window));
        assert_eq!(places[&BAR].view, places[&WINDOW].view);
    }
    assert_eq!(views.real[&BAR], above(PARKED));
}

#[test]
fn a_slide_can_end_at_once() {
    let mut views = Views::new();
    views.trips.all.insert(Handle(9), trip(FROM, TO, None));
    assert!(views.trips.end_slide(FROM).is_empty() && views.trips.all.len() == 3);
    let orders = views.trips.end_slide(SCREEN);
    assert_eq!(orders, [(WINDOW, PARKED), (COMES, LEFT)]);
    // Others go on.
    assert_eq!(views.trips.all.len(), 1);
    assert_eq!(views.trips.jump(), [(Handle(9), TO)]);
}

// --- workspaces that turn into each other -----------------------------------

/// One that leaves from where it is, and one that comes there.
fn dissolving(trips: &mut Trips, [goes, comes]: [(Handle, Rect); 2], now: f64) {
    let slide = Slide {
        dissolves: true,
        ..slide(Vec2::ZERO, Vec2::ZERO)
    };
    let within = Some(SCREEN);
    for ((window, real), to) in [(goes, PARKED), (comes, LEFT)] {
        let way = Way {
            to,
            seen: [LEFT; 2],
            within,
        };
        trips.slide(window, real, way, &slide, now);
    }
}

#[test]
fn one_workspace_turns_into_another_where_it_is() {
    let mut trips = Trips::default();
    dissolving(&mut trips, [(WINDOW, LEFT), (COMES, PARKED)], 0.0);
    // Everything begins with the first picture.
    let (start, mut real) = (1.0, [(WINDOW, LEFT), (COMES, PARKED)].into());
    let go_on = |trips: &mut Trips, real: &BTreeMap<Handle, Rect>, now| {
        trips.go_on(now, |window| real.get(&window).copied())
    };
    let seen = go_on(&mut trips, &real, start);
    let shares = |seen: &BTreeMap<Handle, Moved>, now| {
        [WINDOW, COMES].map(|window| (seen[&window].dissolve.at(now) * 100.0).round())
    };
    assert_eq!(shares(&seen, start), [100.0, 0.0]);
    assert_eq!(shares(&seen, start + TIME / 2.0), [50.0, 50.0]);
    assert_eq!(shares(&seen, start + TIME), [0.0, 100.0]);
    for window in [WINDOW, COMES] {
        for at in [start, start + TIME] {
            assert_eq!(place(&seen[&window], at), LEFT);
        }
    }
    // Both hear of their place at once, and one sees them until the end.
    for (window, to) in trips.ask(Some(SCREEN), |window| real.get(&window).copied()) {
        real.insert(window, to);
    }
    assert_eq!(real, [(WINDOW, PARKED), (COMES, LEFT)].into());
    assert_eq!(go_on(&mut trips, &real, start + TIME * 0.9).len(), 2);
    assert!(go_on(&mut trips, &real, start + TIME + 0.2).is_empty());
}

#[test]
fn whoever_turns_back_sees_the_first_workspace_get_clear_again() {
    let mut trips = Trips::default();
    let real = [(WINDOW, LEFT), (COMES, PARKED)];
    dissolving(&mut trips, real, 0.0);
    trips.go_on(0.0, |_| Some(LEFT));
    let half = TIME / 2.0;
    dissolving(&mut trips, [real[1], real[0]], half);
    let seen = trips.go_on(half, |_| Some(LEFT));
    for (window, end) in [(WINDOW, 1.0), (COMES, 0.0)] {
        let dissolve = seen[&window].dissolve;
        assert!((dissolve.at(half) - 0.5).abs() < 1e-9);
        assert_eq!(dissolve.at(half + TIME), end);
    }
}
