//! What the bar of a screen looks like: which blocks it has, where they are, and what is in them.

use std::ptr::null;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, HDC};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use super::lettering::{Pen, Run, plain, size_of_icons, size_of_letters, styled};
use super::panel::{self, DIMMED, FAINT, MARGIN, blend};
use super::{icons, narrow, wide};
use crate::config::{Bar, Block, Clock, Color, Item, Mark, Sign};
use crate::geom::{Rect, Vec2, vec2};
use crate::manager::{Handle, ScreenBar, WorkspaceMark};

/// How wide the place for a number is: as a part of the height if there is a box behind it, or else
/// of the size of the letters.
const NUMBER: f64 = 1.1;
const NARROW_NUMBER: f64 = 1.5;
/// How much of the bar the command may fill, as a part of its width. The title needs some as well.
const STATUS: f64 = 0.4;
/// How high the line below a number is, and how far it is from both sides of its place, in px.
const LINE: f64 = 2.0;
/// No date and no time is that long.
const LONGEST: usize = 80;

fn now() -> SYSTEMTIME {
    // SAFETY: Windows fills in the structure, which only has numbers.
    unsafe {
        let mut now: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&raw mut now);
        now
    }
}

/// The time, as somebody wants it, or else the date and the time as Windows writes them.
pub fn clock(how: &Clock) -> String {
    let now = now();
    if how.0.is_empty() {
        return format!("{}  {}", date(&now, None), time(&now, None));
    }
    let signs = how.0.iter().map(|sign| match sign {
        Sign::Text(text) => text.clone(),
        Sign::Date(part) => date(&now, Some(part)),
        Sign::Time(part) => time(&now, Some(part)),
    });
    signs.collect()
}

/// In the language of the user.
fn date(now: &SYSTEMTIME, part: Option<&str>) -> String {
    let (part, mut text) = (part.map(wide), [0; LONGEST]);
    let format = part.as_ref().map_or(null(), |part| part.as_ptr());
    let how = if part.is_some() { 0 } else { DATE_SHORTDATE };
    let (to, length) = (text.as_mut_ptr(), LONGEST as i32);
    // SAFETY: Windows gets the length of the buffer, and the format ends with a zero.
    unsafe { GetDateFormatEx(null(), how, now, format, to, length, null()) };
    narrow(&text)
}

fn time(now: &SYSTEMTIME, part: Option<&str>) -> String {
    let (part, mut text) = (part.map(wide), [0; LONGEST]);
    let format = part.as_ref().map_or(null(), |part| part.as_ptr());
    let how = if part.is_some() { 0 } else { TIME_NOSECONDS };
    let (to, length) = (text.as_mut_ptr(), LONGEST as i32);
    // SAFETY: as above.
    unsafe { GetTimeFormatEx(null(), how, now, format, to, length) };
    narrow(&text)
}

/// In ms, and a moment more, so that it is not too early.
pub fn until_next_second() -> u32 {
    let now = now();
    1005 - u32::from(now.wMilliseconds).min(999)
}

/// What there is at one place of a bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Thing {
    Workspace(WorkspaceMark),
    /// The icon of one of all windows.
    Window(Handle),
    /// That of the window with the focus.
    Icon(Handle),
    Title(Vec<Run>),
    /// A part of what the command says, counted from 1.
    Status(usize, Vec<Run>),
    Clock(Vec<Run>),
}

struct Part {
    thing: Thing,
    /// Of the place that it gets.
    width: f64,
}

/// Things that belong together, from the left to the right.
struct Group {
    parts: Vec<Part>,
    /// What is on both sides of that, and around everything.
    edge: f64,
    margin: f64,
}

impl Group {
    /// With what is around it.
    fn width(&self) -> f64 {
        let parts: f64 = self.parts.iter().map(|part| part.width).sum();
        match self.parts.is_empty() {
            true => 0.0,
            false => parts + 2.0 * (self.edge + self.margin),
        }
    }
}

fn width_of(groups: &[Group]) -> f64 {
    groups.iter().map(Group::width).sum()
}

/// Where the parts of a block are.
struct Placed {
    place: Rect,
    parts: Vec<(Thing, Rect)>,
}

/// Everything that it takes to draw a bar.
pub struct Drawing<'a> {
    bar: &'a ScreenBar,
    look: &'a Bar,
    clock: &'a str,
    pen: Pen,
}

impl<'a> Drawing<'a> {
    pub fn new(bar: &'a ScreenBar, look: &'a Bar, clock: &'a str) -> Self {
        Self {
            bar,
            look,
            clock,
            pen: Pen::new(look, bar.place.h),
        }
    }

    fn padding(&self) -> f64 {
        self.look.padding.into()
    }

    /// The things of an item, each with how much room it needs.
    fn parts_of(&self, dc: HDC, item: Item) -> Vec<Part> {
        let text = |thing: fn(Vec<Run>) -> Thing, runs: Vec<Run>| {
            let width = self.pen.width_of(dc, &runs) + 2.0 * self.padding();
            let is_there = !runs.is_empty();
            is_there.then(|| Part {
                thing: thing(runs),
                width,
            })
        };
        let icon = |thing: Thing, padding: f64| Part {
            thing,
            width: size_of_icons(self.look, self.bar.place.h) + padding,
        };
        match item {
            Item::Workspaces => {
                let width = self.width_of_number();
                let all = self.bar.workspaces.iter().cloned().map(Thing::Workspace);
                all.map(|thing| Part { thing, width }).collect()
            }
            Item::Windows => {
                let all = self.bar.windows.iter().copied().map(Thing::Window);
                all.map(|thing| icon(thing, self.padding())).collect()
            }
            Item::Icon => {
                let window = self.bar.window.map(Thing::Icon);
                let part = window.map(|thing| icon(thing, 2.0 * self.padding()));
                part.into_iter().collect()
            }
            Item::Title => {
                let title = shortened(&self.bar.title, self.look.longest_title.into());
                text(Thing::Title, plain(title)).into_iter().collect()
            }
            Item::Clock => text(Thing::Clock, styled(self.clock)).into_iter().collect(),
            Item::Status(Some(number)) => {
                let part = self.bar.status.split('\t').nth(number - 1);
                let part = part.and_then(|part| text(|runs| Thing::Status(0, runs), styled(part)));
                let numbered = part.map(|part| Part {
                    thing: match part.thing {
                        Thing::Status(_, runs) => Thing::Status(number, runs),
                        other => other,
                    },
                    ..part
                });
                numbered.into_iter().collect()
            }
            Item::Status(None) => {
                let rest = self.rest_of_status().into_iter();
                rest.flat_map(|item| self.parts_of(dc, item)).collect()
            }
        }
    }

    fn width_of_number(&self) -> f64 {
        let height = self.bar.place.h - 2.0 * f64::from(self.look.margin);
        match self.look.mark {
            Mark::Box => (height * NUMBER).round(),
            Mark::Line => (size_of_letters(self.look, self.bar.place.h) * NARROW_NUMBER).round(),
        }
    }

    /// The parts of what the command says that are not at a place of their own.
    fn rest_of_status(&self) -> Vec<Item> {
        let has_place = |number: &usize| {
            let mut items = self.look.items();
            items.any(|item| item == Item::Status(Some(*number)))
        };
        let numbers = 1..=self.bar.status.split('\t').count();
        let rest = numbers.filter(|number| !has_place(number));
        rest.map(|number| Item::Status(Some(number))).collect()
    }

    fn groups(&self, dc: HDC, blocks: &[Block]) -> Vec<Group> {
        let blocks = blocks.iter().flat_map(|block| match block.0[..] {
            // Each of them has a block of its own.
            [Item::Status(None)] => {
                let rest = self.rest_of_status().into_iter();
                rest.map(|item| Block(vec![item])).collect()
            }
            _ => vec![block.clone()],
        });
        let groups = blocks.map(|block| {
            let parts = block.0.iter().flat_map(|item| self.parts_of(dc, *item));
            let parts: Vec<_> = parts.collect();
            // These have no padding of their own, and would touch the edge of the box.
            let is_small =
                |part: &Part| matches!(part.thing, Thing::Workspace(_) | Thing::Window(_));
            let has_edge = self.look.block.is_some() && parts.iter().any(is_small);
            Group {
                parts,
                edge: if has_edge {
                    (self.padding() / 2.0).round()
                } else {
                    0.0
                },
                margin: self.look.margin.into(),
            }
        });
        groups.filter(|group| !group.parts.is_empty()).collect()
    }

    /// Makes room if there is not enough: the title gives way first, then what the command says,
    /// beginning with its first part. The icons of the last windows only go if that is not enough.
    fn fit(&self, groups: &mut [Group]) {
        let all = |groups: &[Group], is_it: fn(&Thing) -> bool| -> f64 {
            let parts = groups.iter().flat_map(|group| &group.parts);
            let parts = parts.filter(|part| is_it(&part.thing));
            parts.map(|part| part.width).sum()
        };
        let is_status = |thing: &Thing| matches!(thing, Thing::Status(..));
        let is_title = |thing: &Thing| matches!(thing, Thing::Title(_));
        let size = self.bar.place.w;
        let (status, title) = (all(groups, is_status), all(groups, is_title));
        let others = width_of(groups) - status - title;
        let most = (size * STATUS).floor() + 2.0 * self.padding();
        let mut missing = status - most.min(size - others).max(0.0);
        for part in groups.iter_mut().flat_map(|group| &mut group.parts) {
            if missing > 0.0 && is_status(&part.thing) {
                missing -= self.cut(part, missing);
            }
        }
        let mut missing = width_of(groups) - size;
        for part in groups.iter_mut().flat_map(|group| &mut group.parts) {
            if missing > 0.0 && is_title(&part.thing) {
                missing -= self.cut(part, missing);
            }
        }
        for group in groups.iter_mut() {
            group.parts.retain(|part| part.width > 0.0);
        }
        let mut missing = width_of(groups) - size;
        for parts in groups.iter_mut().map(|group| &mut group.parts).rev() {
            while missing > 0.0
                && let Some(last) = parts.pop_if(|part| matches!(part.thing, Thing::Window(_)))
            {
                missing -= last.width;
            }
        }
    }

    /// Says how much of it is gone. One that has no room at all does not leave its padding behind.
    fn cut(&self, part: &mut Part, missing: f64) -> f64 {
        let before = part.width;
        let left = before - missing;
        part.width = if left < 2.0 * self.padding() + 1.0 {
            0.0
        } else {
            left
        };
        before - part.width
    }

    fn arrange(&self, dc: HDC) -> Vec<Placed> {
        let look = self.look;
        let sections = [&look.left, &look.middle, &look.right].map(|it| self.groups(dc, it));
        let counts = sections.each_ref().map(Vec::len);
        let mut left: Vec<_> = sections.into_iter().flatten().collect();
        self.fit(&mut left);
        let mut middle = left.split_off(counts[0]);
        let right = middle.split_off(counts[1]);
        let size = self.bar.place.w;
        let [begin, width, end] = [&left, &middle, &right].map(|groups| width_of(groups));
        // In the middle of the bar if there is room, or else as close to it as possible.
        let centred = ((size - width) / 2.0).round();
        let middle_start = centred.min(size - end - width).max(begin);
        let starts = [0.0, middle_start, size - end];
        let sections = starts.into_iter().zip([left, middle, right]);
        sections
            .flat_map(|(x, groups)| self.place(x, groups))
            .collect()
    }

    /// One after the other, from here on.
    fn place(&self, mut x: f64, groups: Vec<Group>) -> Vec<Placed> {
        let there = groups.into_iter().filter(|group| !group.parts.is_empty());
        let placed = there.map(|group| {
            let (margin, edge) = (group.margin, group.edge);
            let size = vec2(
                group.width() - 2.0 * margin,
                self.bar.place.h - 2.0 * margin,
            );
            let place = Rect::from_min_size(vec2(x + margin, margin), size);
            x += group.width();
            let mut at = place.x + edge;
            let parts = group.parts.into_iter().map(|part| {
                let place = Rect::new(at, place.y, part.width, place.h);
                at += part.width;
                (part.thing, place)
            });
            let parts = parts.collect();
            Placed { place, parts }
        });
        placed.collect()
    }

    /// What is at `x`, from the left edge of the bar.
    pub fn thing_at(&self, dc: HDC, x: f64) -> Option<Thing> {
        let parts = self.arrange(dc).into_iter().flat_map(|group| group.parts);
        let is_there = |place: &Rect| (place.x..place.max().x).contains(&x);
        { parts }
            .find(|(_, place)| is_there(place))
            .map(|(thing, _)| thing)
    }

    /// `behind` is the colour behind the bar, as far as one can see through it.
    pub fn draw(&self, dc: HDC, behind: Color) {
        let ground = blend(behind, self.look.background, self.look.opacity);
        let whole = Rect::from_min_size(Vec2::ZERO, self.bar.place.size());
        panel::fill(dc, whole, ground);
        for Placed { place, parts } in self.arrange(dc) {
            if let Some(color) = self.look.block {
                panel::fill(dc, place, color);
            }
            let ground = self.look.block.unwrap_or(ground);
            for (thing, place) in parts {
                self.draw_thing(dc, &thing, place, ground);
            }
        }
    }

    fn draw_thing(&self, dc: HDC, thing: &Thing, place: Rect, ground: Color) {
        let padding = self.padding();
        let inner = Rect::new(place.x + padding, place.y, place.w - 2.0 * padding, place.h);
        let text = self.look.text;
        match thing {
            Thing::Workspace(mark) => self.draw_number(dc, mark, place, ground),
            Thing::Window(window) | Thing::Icon(window) => icons::draw(dc, *window, place),
            Thing::Title(title) => {
                let dimmed = blend(ground, text, DIMMED);
                let color = if self.bar.is_active { text } else { dimmed };
                self.pen.write(dc, title, inner, color);
            }
            Thing::Status(_, runs) | Thing::Clock(runs) => self.pen.write(dc, runs, inner, text),
        }
    }

    fn draw_number(&self, dc: HDC, mark: &WorkspaceMark, place: Rect, ground: Color) {
        let Bar { text, accent, .. } = *self.look;
        let dimmed = blend(ground, text, DIMMED);
        let is_active = self.bar.is_active;
        let color = match (mark.is_shown, self.look.mark) {
            (true, Mark::Box) => {
                let (behind, color) = match is_active {
                    true => (accent, ground),
                    false => (blend(ground, text, FAINT), text),
                };
                let place = place.inset((place.h * MARGIN).round());
                panel::draw_mark(dc, place, behind, ground);
                color
            }
            (true, Mark::Line) => {
                let line = Rect::new(
                    place.x + LINE,
                    place.max().y - LINE,
                    place.w - 2.0 * LINE,
                    LINE,
                );
                panel::fill(dc, line, if is_active { accent } else { dimmed });
                text
            }
            (false, _) => dimmed,
        };
        let number = mark.number.to_string();
        let write = || panel::write(dc, &number, place, color, DT_CENTER);
        self.pen.with_letters(dc, write);
    }
}

/// With no more letters than that. Zero is for as many as there are.
fn shortened(title: &str, most: usize) -> String {
    // Programs may have anything in there.
    let title = title.replace(char::is_control, " ");
    match title.char_indices().nth(most) {
        Some((end, _)) if most > 0 => format!("{}…", title[..end].trim_end()),
        _ => title,
    }
}

#[cfg(test)]
mod tests {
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
}
