//! Texts in a bar: with colours as in a terminal, icons larger than the letters, and columns.

use windows_sys::Win32::Graphics::Gdi::{DT_LEFT, HDC};

use super::panel::{self, Font, LETTERS};
use crate::config::{Bar, Color};
use crate::geom::Rect;

/// What begins a change of the colour.
pub const ESCAPE: char = '\u{1b}';
/// How wide a column is, how far it is to the next one, and how high the highest one is, all of that
/// as parts of the size of the letters.
const COLUMN: f64 = 0.3;
const COLUMN_STEP: f64 = 0.43;
const HIGHEST: f64 = 1.2;
/// The letters for columns, from the lowest to the highest one.
const COLUMNS: std::ops::RangeInclusive<char> = '\u{2581}'..='\u{2588}';
const LEVELS: f64 = 8.0;
/// How large the icon of a window is, as a part of the size of the letters. It has more details.
const ICON: f64 = 1.15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Letters,
    Icon,
    Columns,
}

impl Kind {
    fn of(letter: char) -> Self {
        match letter {
            letter if COLUMNS.contains(&letter) => Self::Columns,
            // Unicode leaves these to fonts, and those have icons there.
            '\u{e000}'..='\u{f8ff}' | '\u{f0000}'.. => Self::Icon,
            _ => Self::Letters,
        }
    }
}

/// A piece of a text that looks the same everywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    text: String,
    /// Nothing if it has that of all the others.
    color: Option<Color>,
    kind: Kind,
}

/// Takes apart what a command or the user has written.
pub fn styled(text: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut color = None;
    for (index, piece) in text.split(ESCAPE).enumerate() {
        let (change, piece) = match index {
            0 => (None, piece),
            _ => change_of_color(piece),
        };
        color = change.unwrap_or(color);
        for letter in piece.chars() {
            let kind = Kind::of(letter);
            match runs.last_mut() {
                Some(last) if (last.color, last.kind) == (color, kind) => last.text.push(letter),
                _ => runs.push(Run {
                    text: letter.into(),
                    color,
                    kind,
                }),
            }
        }
    }
    runs
}

/// The same for what may say anything, such as a title.
pub fn plain(text: String) -> Vec<Run> {
    let run = Run {
        text,
        color: None,
        kind: Kind::Letters,
    };
    [run]
        .into_iter()
        .filter(|run| !run.text.is_empty())
        .collect()
}

/// What comes after the sign for a change: the new colour if it is one, and the text after that.
fn change_of_color(piece: &str) -> (Option<Option<Color>>, &str) {
    let Some((numbers, rest)) = piece.strip_prefix('[').and_then(|it| it.split_once('m')) else {
        return (None, piece);
    };
    let parts: Option<Vec<u8>> = numbers.split(';').map(|part| part.parse().ok()).collect();
    match parts.as_deref() {
        Some([38, 2, r, g, b]) => (Some(Some(Color([*r, *g, *b]))), rest),
        Some([0 | 39]) => (Some(None), rest),
        // There are signs for a lot more than that, and bars know nothing of it.
        Some(_) => (None, rest),
        None if numbers.is_empty() => (Some(None), rest),
        None => (None, piece),
    }
}

/// What a bar writes with.
pub struct Pen {
    letters: Font,
    icons: Font,
    size: f64,
}

impl Pen {
    /// For a bar of this height.
    pub fn new(look: &Bar, height: f64) -> Self {
        let size = size_of_letters(look, height);
        let icon = size_of_signs(look, height);
        // Letters that go by the order of red, green and blue on the screen need to know what is
        // behind them.
        let is_opaque = look.block.is_some() || look.opacity == 1.0;
        Self {
            letters: Font::named(&look.font, size, is_opaque),
            icons: Font::named(&look.font, icon, is_opaque),
            size,
        }
    }

    fn font(&self, kind: Kind) -> &Font {
        match kind {
            Kind::Icon => &self.icons,
            _ => &self.letters,
        }
    }

    pub fn with_letters<T>(&self, dc: HDC, work: impl FnOnce() -> T) -> T {
        self.letters.using(dc, work)
    }

    pub fn width_of(&self, dc: HDC, runs: &[Run]) -> f64 {
        runs.iter().map(|run| self.width_of_run(dc, run)).sum()
    }

    fn width_of_run(&self, dc: HDC, run: &Run) -> f64 {
        match run.kind {
            Kind::Columns => {
                let count = run.text.chars().count() as f64;
                self.column_step() * (count - 1.0) + self.column()
            }
            kind => (self.font(kind)).using(dc, || panel::width_of(dc, &run.text)),
        }
    }

    fn column(&self) -> f64 {
        (self.size * COLUMN).round().max(1.0)
    }

    fn column_step(&self) -> f64 {
        (self.size * COLUMN_STEP).round().max(2.0)
    }

    /// Halfway between the top and the bottom. What does not fit is cut off.
    pub fn write(&self, dc: HDC, runs: &[Run], place: Rect, color: Color) {
        let mut x = place.x;
        for run in runs {
            let room = place.max().x - x;
            if room < 1.0 {
                return;
            }
            let color = run.color.unwrap_or(color);
            let width = self.width_of_run(dc, run);
            let place = Rect::new(x, place.y, width.min(room), place.h);
            match run.kind {
                Kind::Columns => self.draw_columns(dc, &run.text, place, color),
                kind => (self.font(kind))
                    .using(dc, || panel::write(dc, &run.text, place, color, DT_LEFT)),
            }
            x += width;
        }
    }

    fn draw_columns(&self, dc: HDC, text: &str, place: Rect, color: Color) {
        let highest = (self.size * HIGHEST).round().min(place.h);
        let bottom = (place.center().y + highest / 2.0).round();
        for (index, letter) in text.chars().enumerate() {
            let x = place.x + self.column_step() * index as f64;
            if x + self.column() > place.max().x {
                return;
            }
            let level = f64::from(letter as u32 - *COLUMNS.start() as u32 + 1);
            let height = (highest * level / LEVELS).round();
            let column = Rect::new(x, bottom - height, self.column(), height);
            panel::fill(dc, column, color);
        }
    }
}

/// In px, for a bar of this height.
pub fn size_of_letters(look: &Bar, height: f64) -> f64 {
    match look.font_size {
        0 => height * LETTERS,
        size => size.into(),
    }
}

/// Of those that a font has.
fn size_of_signs(look: &Bar, height: f64) -> f64 {
    match look.icon_size {
        0 => size_of_letters(look, height),
        size => size.into(),
    }
}

/// Of those that windows have.
pub fn size_of_icons(look: &Bar, height: f64) -> f64 {
    (size_of_letters(look, height) * ICON).round().max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::vec2;
    use crate::win32::color_ref;

    fn run(text: &str, color: Option<Color>, kind: Kind) -> Run {
        Run {
            text: text.into(),
            color,
            kind,
        }
    }

    const RED: Color = Color([255, 0, 0]);
    const WHITE: Color = Color([255; 3]);

    #[test]
    fn a_text_has_colours_as_in_a_terminal() {
        let letters = |text, color| run(text, color, Kind::Letters);
        assert_eq!(
            styled("a\u{1b}[38;2;255;0;0mb\u{1b}[39mc"),
            [
                letters("a", None),
                letters("b", Some(RED)),
                letters("c", None)
            ]
        );
        assert_eq!(styled("\u{1b}[38;2;255;0;0ma\u{1b}[mb")[1].color, None);
        // Whatever bars do not know does not show, and does not change anything.
        assert_eq!(styled("a\u{1b}[1mb"), [letters("ab", None)]);
        assert_eq!(styled("a\u{1b}[38;2;900;0;0mb").len(), 1);
        assert_eq!(styled("a\u{1b}"), [letters("a", None)]);
        assert_eq!(styled(""), []);
    }

    #[test]
    fn icons_and_columns_are_no_letters() {
        assert_eq!(
            styled("\u{f028} 4 %▁█"),
            [
                run("\u{f028}", None, Kind::Icon),
                run(" 4 %", None, Kind::Letters),
                run("▁█", None, Kind::Columns),
            ]
        );
        assert_eq!(styled("\u{f0e17}")[0].kind, Kind::Icon);
        // A title may have anything in it.
        assert_eq!(plain("▁\u{f028}".into()).len(), 1);
        assert_eq!(plain(String::new()), []);
    }

    /// Where there is something to be seen of a text, as columns and rows of pixels.
    fn drawn(text: &str, look: &Bar, color: Color) -> Vec<(usize, usize)> {
        let size = vec2(200.0, 32.0);
        let place = Rect::from_min_size(vec2(0.0, 0.0), size);
        let pen = Pen::new(look, size.y);
        let pixels = panel::picture(size, |dc| {
            panel::fill(dc, place, Color([0; 3]));
            pen.write(dc, &styled(text), place, WHITE);
        });
        let all = pixels.iter().enumerate();
        all.filter(|(_, pixel)| **pixel == color_ref(color))
            .map(|(index, _)| (index % 200, index / 200))
            .collect()
    }

    #[test]
    fn columns_show_how_high_something_is() {
        let look = Bar {
            font_size: 14,
            ..Bar::default()
        };
        let columns = drawn("▁▄█", &look, WHITE);
        let height = |from: usize| columns.iter().filter(|(x, _)| *x == from).count();
        assert_eq!([height(0), height(6), height(12)], [2, 9, 17]);
        // There is a gap between them, and all of them stand on the same line.
        assert_eq!([height(3), height(4), height(5)], [2, 0, 0]);
        let lowest = |from| {
            columns
                .iter()
                .filter(|(x, _)| *x == from)
                .map(|it| it.1)
                .max()
        };
        assert_eq!(lowest(0), lowest(12));
    }

    #[test]
    fn a_colour_only_counts_for_its_own_part() {
        let columns = drawn("█\u{1b}[38;2;255;0;0m█\u{1b}[39m█", &Bar::default(), RED);
        let (first, last) = (columns.iter().min(), columns.iter().max());
        assert!(
            first.unwrap().0 > 4 && last.unwrap().0 < 14,
            "{first:?} {last:?}"
        );
    }

    #[test]
    fn letters_grow_with_the_bar_unless_somebody_says_how_large_they_are() {
        let look = |font_size, icon_size| Bar {
            font_size,
            icon_size,
            ..Bar::default()
        };
        assert_eq!(size_of_letters(&look(0, 0), 26.0).round(), 14.0);
        assert_eq!(size_of_letters(&look(20, 0), 26.0), 20.0);
        assert_eq!(size_of_signs(&look(20, 0), 26.0), 20.0);
        assert_eq!(size_of_signs(&look(20, 30), 26.0), 30.0);
        assert_eq!(size_of_icons(&look(0, 30), 26.0), 16.0);
        assert_eq!(size_of_icons(&look(20, 30), 26.0), 23.0);
    }
}
