//! What is in the bar of a screen, where, and what all bars look like.

use std::str::FromStr;

use anyhow::{Error, Result, bail, ensure};
use serde::{Deserialize, Deserializer, de};

use super::{ACCENT, Color, color_or_nothing};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Bar {
    pub position: Position,
    pub left: Vec<Block>,
    pub middle: Vec<Block>,
    pub right: Vec<Block>,
    #[serde(deserialize_with = "from_text")]
    pub clock: Clock,
    /// How many letters of a title to show at most. Zero for as many as there is room for.
    pub longest_title: u16,
    pub font: String,
    /// In px. Zero has the letters grow with the bar.
    pub font_size: u16,
    /// The same for icons that the font has. Zero has them be as large as letters.
    pub icon_size: u16,
    pub text: Color,
    /// What tells the workspace that is shown from the others.
    pub accent: Color,
    pub mark: Mark,
    pub background: Color,
    /// How much of the background there is: 0 is for none, and 1 hides what is behind it.
    #[serde(deserialize_with = "share")]
    pub opacity: f64,
    /// Behind each block, if anything.
    #[serde(deserialize_with = "color_or_nothing")]
    pub block: Option<Color>,
    /// Around each block, and in it beside each text, in px.
    pub margin: u16,
    pub padding: u16,
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            position: Position::Top,
            left: vec![Block(vec![Item::Workspaces])],
            middle: vec![Block(vec![Item::Title])],
            right: vec![Block(vec![Item::Status(None)]), Block(vec![Item::Clock])],
            clock: Clock::default(),
            longest_title: 0,
            font: "Segoe UI".into(),
            font_size: 0,
            icon_size: 0,
            text: Color([0xc0, 0xca, 0xf5]),
            accent: ACCENT,
            mark: Mark::Box,
            background: Color([0x14, 0x15, 0x1f]),
            opacity: 1.0,
            block: None,
            margin: 0,
            padding: 10,
        }
    }
}

impl Bar {
    /// All that is in it, from the left to the right.
    pub fn items(&self) -> impl Iterator<Item = Item> {
        let blocks = self.left.iter().chain(&self.middle).chain(&self.right);
        blocks.flat_map(|block| block.0.iter().copied())
    }
}

/// The edge of the screen that a bar is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Position {
    Top,
    Bottom,
}

/// How to see which workspace is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// There is a box behind its number.
    Box,
    /// There is a line below it.
    Line,
}

/// Something that a bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Workspaces,
    /// The icons of all windows.
    Windows,
    /// That of the window with the focus.
    Icon,
    Title,
    /// This part of what the command says, counted from 1, or all that are nowhere else.
    Status(Option<usize>),
    Clock,
}

impl FromStr for Item {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Ok(match s.trim() {
            "workspaces" => Self::Workspaces,
            "windows" => Self::Windows,
            "icon" => Self::Icon,
            "title" => Self::Title,
            "status" => Self::Status(None),
            "clock" => Self::Clock,
            other => match other
                .strip_prefix("status ")
                .map(|part| part.trim().parse())
            {
                Some(Ok(part @ 1..)) => Self::Status(Some(part)),
                Some(_) => bail!("\"{other}\" needs the number of a part, counted from 1"),
                None => bail!(
                    "\"{other}\" is not one of workspaces, windows, icon, title, status, clock"
                ),
            },
        })
    }
}

/// Items that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block(pub Vec<Item>);

impl FromStr for Block {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        s.split('+')
            .map(str::parse)
            .collect::<Result<_>>()
            .map(Self)
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        from_text(deserializer)
    }
}

/// How to write the time. Without any signs that is up to Windows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Clock(pub Vec<Sign>);

/// A piece of the time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sign {
    /// Just as it is.
    Text(String),
    /// What Windows calls that part of a date, or of a time.
    Date(&'static str),
    Time(&'static str),
}

/// What there is of a second.
const SECONDS: Sign = Sign::Time("ss");

impl Clock {
    /// Whether it says something else every second.
    pub fn has_seconds(&self) -> bool {
        self.0.contains(&SECONDS)
    }
}

impl FromStr for Clock {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let (mut signs, mut text) = (Vec::new(), String::new());
        let mut letters = s.chars();
        while let Some(letter) = letters.next() {
            if letter != '%' {
                text.push(letter);
                continue;
            }
            let sign = match letters.next() {
                Some('%') => {
                    text.push('%');
                    continue;
                }
                Some(letter) => sign(letter)?,
                None => bail!("there is nothing after the last \"%\", and \"%%\" writes one"),
            };
            if !text.is_empty() {
                signs.push(Sign::Text(std::mem::take(&mut text)));
            }
            signs.push(sign);
        }
        if !text.is_empty() {
            signs.push(Sign::Text(text));
        }
        Ok(Self(signs))
    }
}

/// These letters mean the same in many programs.
fn sign(letter: char) -> Result<Sign> {
    Ok(match letter {
        'a' => Sign::Date("ddd"),
        'A' => Sign::Date("dddd"),
        'd' => Sign::Date("dd"),
        'b' => Sign::Date("MMM"),
        'B' => Sign::Date("MMMM"),
        'm' => Sign::Date("MM"),
        'y' => Sign::Date("yy"),
        'Y' => Sign::Date("yyyy"),
        'H' => Sign::Time("HH"),
        'I' => Sign::Time("hh"),
        'M' => Sign::Time("mm"),
        'S' => SECONDS,
        'p' => Sign::Time("tt"),
        _ => bail!(
            "the clock does not know \"%{letter}\", only one of %a %A %d %b %B %m %y %Y %H %I %M %S %p"
        ),
    })
}

fn from_text<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr<Err = Error>,
{
    let text = String::deserialize(deserializer)?;
    text.parse().map_err(de::Error::custom)
}

fn share<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let share = f64::deserialize(deserializer)?;
    let is_share = || {
        ensure!((0.0..=1.0).contains(&share), "{share} is not from 0 to 1");
        Ok(share)
    };
    is_share().map_err(de::Error::custom)
}

#[cfg(test)]
mod tests {
    use crate::config::Config;

    use super::*;

    fn parse(text: &str) -> Result<Bar> {
        Ok(Config::parse(&format!("[bar]\n{text}"))?.bar)
    }

    #[test]
    fn a_bar_shows_what_somebody_wants_where_they_want_it() {
        let bar = parse(
            r##"
            position = "bottom"
            left = ["workspaces", "status 2", "windows"]
            middle = ["icon + title"]
            right = []
            block = "#232831"
            opacity = 0
            "##,
        );
        let bar = bar.unwrap();
        let block = |item| Block(vec![item]);
        assert_eq!(bar.position, Position::Bottom);
        assert_eq!(
            bar.left,
            [Item::Workspaces, Item::Status(Some(2)), Item::Windows].map(block)
        );
        assert_eq!(bar.middle, [Block(vec![Item::Icon, Item::Title])]);
        assert_eq!(bar.right, []);
        assert_eq!(bar.items().count(), 5);
        assert_eq!(
            (bar.block, bar.opacity),
            (Some(Color([0x23, 0x28, 0x31])), 0.0)
        );
        // Whatever it does not mention stays.
        assert_eq!(bar.font, Bar::default().font);
    }

    #[test]
    fn a_clock_has_signs_and_everything_else_stays_as_it_is() {
        let clock: Clock = "at %a %H:%M, 100 %%".parse().unwrap();
        let text = |text: &str| Sign::Text(text.into());
        assert_eq!(
            clock.0,
            [
                text("at "),
                Sign::Date("ddd"),
                text(" "),
                Sign::Time("HH"),
                text(":"),
                Sign::Time("mm"),
                text(", 100 %"),
            ]
        );
        assert!(!clock.has_seconds());
        assert!("%S".parse::<Clock>().unwrap().has_seconds());
        assert_eq!("".parse::<Clock>().unwrap(), Clock::default());
    }

    #[test]
    fn mistakes_are_reported_and_not_ignored() {
        for (text, expected) in [
            ("left = [\"workspace\"]", "is not one of workspaces"),
            ("left = [\"icon + \"]", "is not one of workspaces"),
            ("left = [\"status 0\"]", "counted from 1"),
            ("left = [\"status one\"]", "counted from 1"),
            ("clock = \"%Q\"", "does not know \"%Q\""),
            ("clock = \"100 %\"", "nothing after the last"),
            ("opacity = 1.5", "from 0 to 1"),
            ("opacity = nan", "from 0 to 1"),
            ("text = \"\"", "not a colour"),
            ("position = \"left\"", "bottom"),
            ("mark = \"star\"", "line"),
        ] {
            let error = parse(text).unwrap_err().to_string();
            assert!(error.contains(expected), "{text:?} gave: {error}");
        }
    }
}
