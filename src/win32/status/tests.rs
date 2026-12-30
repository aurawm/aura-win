//! What is in a bar, where it is, and what a click there means.

use super::*;
use crate::config::ACCENT;
use crate::win32::color_ref;

const BLACK: Color = Color([0; 3]);
const BACKGROUND: Color = Color([0x14, 0x15, 0x1f]);
const TEXT: Color = Color([0xc0, 0xca, 0xf5]);

fn draw(dc: HDC, bar: &ScreenBar, look: &Bar) {
    Drawing::new(bar, look, "12:34").draw(dc, BLACK);
}

fn thing_at(bar: &ScreenBar, look: &Bar, x: f64) -> Option<Thing> {
    let mut thing = None;
    panel::picture(vec2(1.0, 1.0), |dc| {
        thing = Drawing::new(bar, look, "12:34").thing_at(dc, x);
    });
    thing
}

fn bar(width: f64, is_active: bool) -> ScreenBar {
    let mark = |number| WorkspaceMark {
        number,
        is_shown: number == 3,
    };
    ScreenBar {
        place: Rect::new(1920.0, 40.0, width, 26.0),
        workspaces: [1, 3, 10].map(mark).into(),
        windows: Vec::new(),
        window: None,
        title: "a title".into(),
        status: String::new(),
        is_active,
    }
}

#[test]
fn a_click_is_for_the_number_under_it() {
    let bar = bar(1920.0, true);
    let number = |x| match thing_at(&bar, &Bar::default(), x) {
        Some(Thing::Workspace(mark)) => Some(mark.number),
        _ => None,
    };
    let numbers = [0.0, 28.0, 29.0, 86.0, 87.0, 1900.0, -1.0].map(number);
    assert_eq!(
        numbers,
        [Some(1), Some(1), Some(3), Some(10), None, None, None]
    );
}

#[test]
fn one_can_see_where_one_is_and_what_time_it_is() {
    let look = Bar::default();
    let mark = blend(BACKGROUND, TEXT, FAINT);
    let dimmed = blend(BACKGROUND, TEXT, DIMMED);
    let count = |is_active: bool, from: usize, to: usize, color| {
        let size = vec2(900.0, 26.0);
        let pixels = panel::picture(size, |dc| draw(dc, &bar(900.0, is_active), &look));
        let columns = pixels.chunks(900).flat_map(|row| &row[from..to]);
        columns.filter(|pixel| **pixel == color_ref(color)).count()
    };
    // The number, the title in the middle, and the clock.
    assert!(count(true, 29, 58, ACCENT) > 200 && count(true, 0, 29, ACCENT) == 0);
    assert!(count(false, 29, 58, mark) > 200 && count(false, 0, 900, ACCENT) == 0);
    assert!(count(true, 400, 500, TEXT) > 10 && count(true, 100, 400, TEXT) == 0);
    assert!(count(false, 400, 500, TEXT) == 0 && count(false, 400, 500, dimmed) > 10);
    assert!(count(true, 840, 900, TEXT) > 10 && count(true, 500, 800, TEXT) == 0);
}

/// Which columns of a bar have any text in them that is not about workspaces.
fn columns(bar: &ScreenBar) -> Vec<usize> {
    let width = bar.place.w as usize;
    let pixels = panel::picture(bar.place.size(), |dc| draw(dc, bar, &Bar::default()));
    let is_text = |x: &usize| {
        let mut rows = pixels.chunks(width);
        rows.any(|row| row[*x] != color_ref(BACKGROUND))
    };
    (87..width).filter(is_text).collect()
}

#[test]
fn what_the_command_says_is_left_of_the_clock() {
    let without = bar(900.0, true);
    let with = ScreenBar {
        status: "CPU 5 %".into(),
        ..without.clone()
    };
    let (before, after) = (columns(&without), columns(&with));
    let new: Vec<_> = after.iter().filter(|x| !before.contains(x)).collect();
    assert!(new.len() > 20, "{new:?}");
    assert!(new.iter().all(|x| (700..850).contains(*x)), "{new:?}");
    // The title and the clock stay where they are.
    assert!(before.iter().all(|x| after.contains(x)));
}

#[test]
fn a_long_title_makes_way_for_what_the_command_says() {
    let words = |count| "word ".repeat(count);
    let bar = |title: String, status: String| ScreenBar {
        title,
        status,
        ..bar(900.0, true)
    };
    // A gap of so many columns tells one text from the next.
    let texts = |bar: &ScreenBar| {
        let columns = columns(bar);
        1 + columns.windows(2).filter(|x| x[1] - x[0] > 12).count()
    };
    assert_eq!(texts(&bar(words(100), String::new())), 2);
    assert_eq!(texts(&bar(words(100), words(4))), 3);
    // However much both of them have to say, the clock is still there.
    assert_eq!(texts(&bar(words(100), words(1000))), 3);
    let clock = |bar: &ScreenBar| columns(bar).iter().filter(|x| **x >= 860).count();
    let alone = clock(&bar(String::new(), String::new()));
    assert_eq!(clock(&bar(words(100), words(1000))), alone);
}

/// Where each part begins and ends for clicks.
fn areas(bar: &ScreenBar) -> Vec<(usize, usize, usize)> {
    let mut areas: Vec<(usize, usize, usize)> = Vec::new();
    let look = Bar::default();
    panel::picture(bar.place.size(), |dc| {
        let drawing = Drawing::new(bar, &look, "12:34");
        for x in 0..bar.place.w as usize {
            let Some(Thing::Status(part, _)) = drawing.thing_at(dc, x as f64) else {
                continue;
            };
            match areas.last_mut() {
                Some(last) if last.0 == part && last.2 == x => last.2 = x + 1,
                _ => areas.push((part, x, x + 1)),
            }
        }
    });
    areas
}

#[test]
fn a_click_is_for_the_part_under_it() {
    let with = |status: &str| ScreenBar {
        status: status.into(),
        ..bar(900.0, true)
    };
    assert_eq!(areas(&with("")), []);
    assert_eq!(areas(&with("one")).len(), 1);
    let bar = with("a song\tvol 5\t\tmic");
    let areas = areas(&bar);
    // An empty part takes no room, but it counts.
    assert_eq!(
        areas.iter().map(|area| area.0).collect::<Vec<_>>(),
        [1, 2, 4]
    );
    for pair in areas.windows(2) {
        assert_eq!(pair[0].2, pair[1].1, "{areas:?}");
    }
    // Every text is inside of its own part, with some room on both sides.
    let columns = columns(&bar);
    for (_, begin, end) in &areas {
        let inside: Vec<_> = columns
            .iter()
            .filter(|x| (begin..end).contains(x))
            .collect();
        assert!(inside.len() > 10 && *inside[0] >= begin + 9, "{inside:?}");
        assert!(**inside.last().unwrap() < end - 8, "{inside:?}");
    }
    // The clock and the title belong to nobody.
    assert!(areas[0].1 > 600 && areas[2].2 < 860, "{areas:?}");
}

#[test]
fn the_first_part_makes_way_for_the_others() {
    let with = |status: String| ScreenBar {
        status,
        ..bar(900.0, true)
    };
    let width = |area: &(usize, usize, usize)| area.2 - area.1;
    let short = areas(&with("a song\tvol 5\tmic".into()));
    let long = areas(&with(format!("{}\tvol 5\tmic", "a song ".repeat(50))));
    assert_eq!(long.len(), 3);
    assert_eq!(long[1..], short[1..]);
    assert!(width(&long[0]) > width(&short[0]));
    assert!(long[0].1 >= 900 * 4 / 10, "{long:?}");
    // One that has no room at all is not there.
    let crowded = areas(&with(format!("first\t{}", "word ".repeat(100))));
    assert_eq!(crowded.iter().map(|area| area.0).collect::<Vec<_>>(), [2]);
}

#[test]
fn it_can_draw_bars_that_are_far_too_small() {
    for width in [1.0, 30.0, 100.0, 170.0] {
        let bar = ScreenBar {
            status: "a song\tCPU 5 %".into(),
            ..bar(width, true)
        };
        for look in [Bar::default(), like_boxes()] {
            let picture = panel::picture(bar.place.size(), |dc| draw(dc, &bar, &look));
            assert!(!picture.is_empty());
        }
    }
}

const BOX: Color = Color([0x23, 0x28, 0x31]);

/// Everything that a bar can show, in boxes with a gap around them.
fn like_boxes() -> Bar {
    let blocks = |items: &[&str]| items.iter().map(|it| it.parse().unwrap()).collect();
    Bar {
        left: blocks(&["workspaces", "status 2", "windows"]),
        middle: blocks(&["icon + title"]),
        right: blocks(&["status", "clock"]),
        font_size: 14,
        icon_size: 16,
        mark: Mark::Line,
        block: Some(BOX),
        opacity: 0.0,
        margin: 4,
        padding: 8,
        ..Bar::default()
    }
}

fn full(width: f64) -> ScreenBar {
    ScreenBar {
        windows: vec![Handle(1), Handle(2)],
        window: Some(Handle(2)),
        status: "one\ttwo\tthree".into(),
        ..bar(width, true)
    }
}

#[test]
fn everything_is_where_somebody_wants_it() {
    let (bar, look) = (full(900.0), like_boxes());
    let all = (0..900).filter_map(|x| thing_at(&bar, &look, x.into()));
    let mut all: Vec<_> = all
        .map(|thing| match thing {
            Thing::Workspace(mark) => format!("workspace {}", mark.number),
            Thing::Window(window) => format!("window {}", window.0),
            Thing::Icon(window) => format!("icon {}", window.0),
            Thing::Title(_) => "title".into(),
            Thing::Status(part, _) => format!("status {part}"),
            Thing::Clock(_) => "clock".into(),
        })
        .collect();
    all.dedup();
    let expected = "workspace 1, workspace 3, workspace 10, status 2, window 1, window 2, \
        icon 2, title, status 1, status 3, clock";
    assert_eq!(all.join(", "), expected);
}

#[test]
fn a_block_can_have_what_the_command_says_next_to_something_else() {
    let blocks = |text: &str| vec![text.parse().unwrap()];
    let look = Bar {
        left: blocks("status 2"),
        middle: Vec::new(),
        right: blocks("status + clock"),
        ..Bar::default()
    };
    let bar = full(900.0);
    let all = (450..900).filter_map(|x| thing_at(&bar, &look, x.into()));
    let mut parts: Vec<_> = all
        .map(|thing| match thing {
            Thing::Status(part, _) => part,
            Thing::Clock(_) => 0,
            other => panic!("{other:?}"),
        })
        .collect();
    parts.dedup();
    assert_eq!(parts, [1, 3, 0]);
}

#[test]
fn many_windows_do_not_cover_the_clock() {
    for (count, most) in [(3, 3), (200, 40)] {
        let bar = ScreenBar {
            windows: (1..=count).map(Handle).collect(),
            ..full(900.0)
        };
        let look = like_boxes();
        let ends = panel_areas(&bar, &look);
        assert!(
            ends.windows(2).all(|pair| pair[0].1 <= pair[1].0),
            "{ends:?}"
        );
        assert!(ends.last().unwrap().1 <= 900.0, "{ends:?}");
        let icons = |thing: &Thing| matches!(thing, Thing::Window(_));
        let shown: Vec<_> = (0..900)
            .filter_map(|x| thing_at(&bar, &look, x.into()))
            .filter(icons)
            .collect();
        assert!(shown.first() == Some(&Thing::Window(Handle(1))));
        let mut shown = shown;
        shown.dedup();
        assert!(shown.len() <= most && shown.len() >= 3, "{}", shown.len());
    }
}

/// Where each block begins and ends.
fn panel_areas(bar: &ScreenBar, look: &Bar) -> Vec<(f64, f64)> {
    let mut areas = Vec::new();
    panel::picture(vec2(1.0, 1.0), |dc| {
        let blocks = Drawing::new(bar, look, "12:34").arrange(dc);
        areas = blocks
            .iter()
            .map(|block| (block.place.x, block.place.max().x))
            .collect();
    });
    areas
}

#[test]
fn blocks_have_boxes_with_gaps_in_which_one_sees_what_is_behind() {
    let (bar, look) = (full(900.0), like_boxes());
    let pixels = panel::picture(bar.place.size(), |dc| draw(dc, &bar, &look));
    let row = |y: usize| &pixels[y * 900..(y + 1) * 900];
    assert!(
        row(0)
            .iter()
            .chain(row(25))
            .all(|pixel| *pixel == color_ref(BLACK))
    );
    // Right below the upper edge of the boxes there are no letters.
    let mut boxes: Vec<_> = row(4).chunk_by(|a, b| a == b).collect();
    assert_eq!(boxes.remove(0).len(), 4);
    assert_eq!(boxes.pop().unwrap().len(), 4);
    for (index, piece) in boxes.iter().enumerate() {
        let is_box = index % 2 == 0;
        let color = if is_box { BOX } else { BLACK };
        assert_eq!(piece[0], color_ref(color));
    }
    // There are four, and then as much of a gap as it takes on both sides of the middle.
    assert_eq!(boxes.len(), 7 * 2 - 1);
    let gaps: Vec<_> = boxes
        .iter()
        .skip(1)
        .step_by(2)
        .map(|gap| gap.len())
        .collect();
    assert_eq!((gaps[0], gaps[1], gaps[4], gaps[5]), (8, 8, 8, 8));
    // The line below the workspace that is shown.
    let line = row(20).iter().filter(|pixel| **pixel == color_ref(ACCENT));
    assert_eq!(line.count(), 17);
}

#[test]
fn what_has_nothing_to_show_has_no_box() {
    let empty = ScreenBar {
        title: String::new(),
        workspaces: Vec::new(),
        ..bar(900.0, true)
    };
    let boxes = |bar: &ScreenBar| {
        let pixels = panel::picture(bar.place.size(), |dc| draw(dc, bar, &like_boxes()));
        let row = &pixels[4 * 900..5 * 900];
        row.chunk_by(|a, b| a == b)
            .filter(|it| it[0] == color_ref(BOX))
            .count()
    };
    // Only the clock is always there.
    assert_eq!(boxes(&empty), 1);
    assert_eq!(boxes(&full(900.0)), 7);
}

#[test]
fn a_long_title_ends_where_somebody_wants_that() {
    assert_eq!(shortened("a title", 0), "a title");
    assert_eq!(shortened("a title", 7), "a title");
    assert_eq!(shortened("a title", 3), "a t…");
    assert_eq!(shortened("a title", 2), "a…");
    assert_eq!(shortened("音楽 ♪", 2), "音楽…");
    assert_eq!(shortened("a\ntitle", 0), "a title");
}

#[test]
fn a_clock_writes_what_somebody_wants() {
    let clock = |how: &str| clock(&how.parse().unwrap());
    let year = clock("%Y");
    assert!(year.len() == 4 && year.starts_with("20"), "{year}");
    assert!(year.ends_with(&clock("%y")));
    let time = clock("at %H:%M:%S o'clock");
    let digits = time
        .strip_prefix("at ")
        .unwrap()
        .strip_suffix(" o'clock")
        .unwrap();
    let numbers: Vec<u8> = digits
        .split(':')
        .map(|part| part.parse().unwrap())
        .collect();
    assert!(
        numbers.len() == 3 && numbers[0] < 24 && numbers[2] < 60,
        "{time}"
    );
    assert!(!clock("%a").is_empty() && clock("%A").len() > clock("%a").len());
    assert!((5..=1005).contains(&until_next_second()));
}

#[test]
fn the_clock_has_a_date_and_a_time() {
    let clock = clock(&Clock::default());
    let (date, time) = clock.split_once("  ").unwrap();
    let digits = |text: &str| text.chars().filter(|c| c.is_numeric()).count();
    assert!(digits(date) >= 3 && digits(time) >= 3, "{clock}");
}
