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
mod tests;
