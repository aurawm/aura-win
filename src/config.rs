//! The configuration file.
//!
//! `resources/config.toml` documents every option and is the only place the default key
//! bindings are written down. All other defaults live next to the fields they belong to; a
//! test keeps the file and the code in agreement.

mod bar;

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Error, Result, bail, ensure};
use serde::{Deserialize, Deserializer, de};

use crate::glide::{Ease, Pace};
use crate::keys::{self, Key, Modifiers};
use crate::layout::Side;
use crate::rules::{self, Rule};
use crate::shell::Settings;

pub use bar::{Bar, Block, Clock, Item, Mark, Position, Sign};

pub const DEFAULT_CONFIG: &str = include_str!("../resources/config.toml");

pub const WORKSPACES: usize = 10;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    pub modifier: Modifier,
    pub terminal: String,
    /// What the bars show next to the time is the last line that this says. Empty for nothing.
    pub status_command: String,
    pub focus_follows_mouse: bool,
    pub cursor_follows_focus: bool,
    /// Whether a button takes hold of a window while the modifier is held.
    pub drag_with_modifier: bool,
    /// Whether the wheel goes to another screen of the workspace while the modifier is held.
    pub scroll_with_modifier: bool,
    #[serde(deserialize_with = "color_or_nothing")]
    pub border_focused: Option<Color>,
    /// That of all other windows. Nothing if it is up to Windows.
    #[serde(deserialize_with = "color_or_nothing")]
    pub border_unfocused: Option<Color>,
    /// How opaque the windows are that do not have the focus.
    #[serde(deserialize_with = "opacity")]
    pub opacity_unfocused: f64,
    /// Whether windows keep the title bar that Windows draws for them.
    pub title_bars: bool,
    /// Whether to show the wallpaper of Windows while Explorer does not.
    pub wallpaper: bool,
    pub layout: Layout,
    pub animation: Animation,
    pub bar: Bar,
    #[serde(deserialize_with = "rules::deserialize")]
    pub rule: Vec<Rule>,
    pub binds: Binds,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            modifier: Modifier::Alt,
            terminal: "wt".into(),
            status_command: String::new(),
            focus_follows_mouse: true,
            cursor_follows_focus: true,
            drag_with_modifier: true,
            scroll_with_modifier: true,
            border_focused: Some(ACCENT),
            border_unfocused: Some(QUIET),
            opacity_unfocused: 1.0,
            title_bars: false,
            wallpaper: true,
            layout: Layout::default(),
            animation: Animation::default(),
            bar: Bar::default(),
            rule: rules::built_in(),
            binds: Binds::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Layout {
    pub gap: u16,
    pub margin: u16,
    /// Zero for no bar.
    pub bar_height: u16,
    /// Zero for no tabs.
    pub tab_height: u16,
    pub fullscreen: FullscreenKind,
    /// How long a window takes to its place, in milliseconds.
    #[serde(deserialize_with = "at_most_a_second")]
    pub glide_time: u16,
}

/// What one sees while something changes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Animation {
    /// How windows and views glide.
    pub curve: Ease,
    pub workspaces: Passage,
    /// How long a border takes to get another colour, in milliseconds.
    #[serde(deserialize_with = "at_most_a_second")]
    pub border_time: u16,
    /// How long a window takes to get as opaque as it is to be, in milliseconds.
    #[serde(deserialize_with = "at_most_a_second")]
    pub opacity_time: u16,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            curve: Ease::default(),
            workspaces: Passage::Fade,
            border_time: 250,
            opacity_time: 200,
        }
    }
}

/// How one gets from one workspace to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Passage {
    /// One turns into the other where it is.
    Fade,
    /// Both slide past.
    Slide,
}

/// Longer than that, everybody would only wait.
fn at_most_a_second<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    let time = u16::deserialize(deserializer)?;
    match time {
        0..=1000 => Ok(time),
        _ => Err(de::Error::custom(format!(
            "{time} ms is too long, 1000 is the most"
        ))),
    }
}

/// With less than that, nobody would find the window again.
const LEAST_OPACITY: f64 = 0.1;

fn opacity<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let opacity = f64::deserialize(deserializer)?;
    match (LEAST_OPACITY..=1.0).contains(&opacity) {
        true => Ok(opacity),
        false => Err(de::Error::custom(format!(
            "an opacity of {opacity} is not from {LEAST_OPACITY} to 1"
        ))),
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            gap: 10,
            margin: 10,
            bar_height: 26,
            tab_height: 26,
            fullscreen: FullscreenKind::Pseudo,
            glide_time: 200,
        }
    }
}

/// What fullscreen means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FullscreenKind {
    /// A window is as large as if it was the only tile. The margin and the taskbar stay.
    Pseudo,
    /// A window has the whole screen to itself.
    Real,
}

/// The colour of what aura-win itself has to say, unless somebody has chosen another one.
pub const ACCENT: Color = Color([0x7d, 0xcf, 0xff]);

/// The colour of the borders of windows that do not have the focus.
const QUIET: Color = Color([0x3b, 0x42, 0x61]);

/// Red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color(pub [u8; 3]);

impl FromStr for Color {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let digits = s.strip_prefix('#').unwrap_or(s);
        let is_hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        match u32::from_str_radix(digits, 16) {
            Ok(value) if is_hex => {
                let [_, r, g, b] = value.to_be_bytes();
                Ok(Self([r, g, b]))
            }
            _ => bail!("\"{s}\" is not a colour like \"#7dcfff\""),
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

fn color_or_nothing<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Color>, D::Error> {
    let text = String::deserialize(deserializer)?;
    let color = (!text.is_empty()).then(|| text.parse());
    color.transpose().map_err(de::Error::custom)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Super,
    Alt,
    Ctrl,
}

impl Modifier {
    /// What is held if this comes on top.
    pub fn with(self, held: Modifiers) -> Modifiers {
        let mut held = held;
        match self {
            Self::Super => held.logo = true,
            Self::Alt => held.alt = true,
            Self::Ctrl => held.ctrl = true,
        }
        held
    }
}

impl FromStr for Modifier {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "super" => Self::Super,
            "alt" => Self::Alt,
            "ctrl" => Self::Ctrl,
            "shift" => bail!("with \"shift\" nobody could write capital letters any more"),
            _ => bail!("\"{s}\" is not one of super, alt, ctrl"),
        })
    }
}

impl<'de> Deserialize<'de> for Modifier {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Terminal,
    Spawn(String),
    Close,
    /// Takes the window away until somebody brings it back.
    Minimise,
    /// Brings back the one that was minimised last.
    Restore,
    ToggleFloating,
    /// As configured, unless it says which kind.
    ToggleFullscreen(Option<FullscreenKind>),
    ToggleSplit,
    NextTab,
    PreviousTab,
    Focus(Side),
    /// Goes to the windows that float, or back to the tiles.
    FocusFloating,
    Move(Side),
    Join(Side),
    Resize(Side),
    /// Workspaces are counted from zero internally.
    Workspace(usize),
    /// The next one that is in use, or the previous one.
    WorkspaceBeside {
        back: bool,
    },
    /// The one that was used before this one.
    LastWorkspace,
    SendTo(usize),
    /// The same, but the user goes along.
    TakeTo(usize),
    /// Brings the windows of the scratchpad, or puts them away.
    Scratchpad,
    /// Sends the focused window there.
    Stow,
    /// Shows the next cell of the workspace on that side.
    Look(Side),
    /// Shows all cells of the workspace at once, or goes back to one.
    Overview,
    /// By the number that programs hear.
    ShowWindow(u32),
    /// Gives all keys to the window with the focus, or takes them back.
    TakeKeys,
    /// Shows what all the keys do.
    ShowKeys,
    Lock,
    ScreensOff,
    Reload,
    Quit,
    None,
}

impl Action {
    /// Whether it goes on for as long as somebody holds the key.
    pub fn repeats(&self) -> bool {
        matches!(self, Self::Resize(_) | Self::Move(_) | Self::Focus(_))
    }
}

fn side(name: &str, argument: Option<&str>) -> Result<Side> {
    Ok(match argument {
        Some("left") => Side::Left,
        Some("right") => Side::Right,
        Some("up") => Side::Top,
        Some("down") => Side::Bottom,
        _ => bail!("\"{name}\" needs a side: left, right, up or down"),
    })
}

fn workspace(name: &str, argument: Option<&str>) -> Result<usize> {
    match argument.and_then(|a| a.parse::<usize>().ok()) {
        Some(number @ 1..=WORKSPACES) => Ok(number - 1),
        _ => bail!("\"{name}\" needs a workspace number from 1 to {WORKSPACES}"),
    }
}

fn fullscreen(name: &str, argument: Option<&str>) -> Result<Option<FullscreenKind>> {
    Ok(match argument {
        None => None,
        Some("pseudo") => Some(FullscreenKind::Pseudo),
        Some("real") => Some(FullscreenKind::Real),
        Some(other) => bail!("\"{name}\" is either pseudo or real, not \"{other}\""),
    })
}

/// An action that takes an argument. Nothing if none of them has this name.
fn with_argument(name: &str, argument: Option<&str>) -> Result<Option<Action>> {
    Ok(Some(match (name, argument) {
        ("spawn", Some(command)) => Action::Spawn(command.to_owned()),
        ("spawn", None) => bail!("\"spawn\" needs a command"),
        ("focus", Some("floating")) => Action::FocusFloating,
        ("focus", _) => Action::Focus(side(name, argument).context("floating works as well")?),
        ("move", _) => Action::Move(side(name, argument)?),
        ("join", _) => Action::Join(side(name, argument)?),
        ("resize", _) => Action::Resize(side(name, argument)?),
        ("look", _) => Action::Look(side(name, argument)?),
        ("workspace", Some("next")) => Action::WorkspaceBeside { back: false },
        ("workspace", Some("previous")) => Action::WorkspaceBeside { back: true },
        ("workspace", Some("last")) => Action::LastWorkspace,
        ("workspace", _) => {
            let index = workspace(name, argument);
            Action::Workspace(index.context("next, previous and last work as well")?)
        }
        ("send-to", Some("scratchpad")) => Action::Stow,
        ("send-to", _) => Action::SendTo(workspace(name, argument)?),
        ("take-to", _) => Action::TakeTo(workspace(name, argument)?),
        ("toggle-fullscreen", _) => Action::ToggleFullscreen(fullscreen(name, argument)?),
        ("show-window", _) => match argument.and_then(|a| a.parse().ok()) {
            Some(number) => Action::ShowWindow(number),
            None => bail!("\"show-window\" needs the number of a window"),
        },
        _ => return Ok(None),
    }))
}

impl FromStr for Action {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let (name, argument) = match s.trim().split_once(char::is_whitespace) {
            Some((name, argument)) => (name, Some(argument.trim())),
            None => (s.trim(), None),
        };
        if let Some(action) = with_argument(name, argument)? {
            return Ok(action);
        }
        let action = match name {
            "terminal" => Self::Terminal,
            "close" => Self::Close,
            "minimise" => Self::Minimise,
            "restore" => Self::Restore,
            "toggle-floating" => Self::ToggleFloating,
            "toggle-split" => Self::ToggleSplit,
            "next-tab" => Self::NextTab,
            "previous-tab" => Self::PreviousTab,
            "scratchpad" => Self::Scratchpad,
            "overview" => Self::Overview,
            "take-keys" => Self::TakeKeys,
            "show-keys" => Self::ShowKeys,
            "lock" => Self::Lock,
            "screens-off" => Self::ScreensOff,
            "reload" => Self::Reload,
            "quit" => Self::Quit,
            "none" => Self::None,
            _ => bail!("\"{name}\" is not an action"),
        };
        match argument {
            Some(argument) => bail!("\"{name}\" takes no argument, but got \"{argument}\""),
            None => Ok(action),
        }
    }
}

/// A key combination. `main` is the configured modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Keys {
    main: bool,
    held: Modifiers,
    key: Key,
}

impl FromStr for Keys {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let (modifiers, name) = match s.rsplit_once('+') {
            Some((modifiers, name)) => (modifiers.split('+').collect(), name.trim()),
            None => (Vec::new(), s.trim()),
        };
        let (mut main, mut held) = (false, Modifiers::default());
        for modifier in modifiers {
            match modifier.trim().to_ascii_lowercase().as_str() {
                "mod" => main = true,
                "super" => held.logo = true,
                "ctrl" => held.ctrl = true,
                "alt" => held.alt = true,
                "shift" => held.shift = true,
                other => bail!("\"{other}\" is not one of mod, super, ctrl, alt, shift"),
            }
        }
        let key = keys::from_name(name).with_context(|| format!("\"{name}\" is not a key name"))?;
        Ok(Self { main, held, key })
    }
}

impl Keys {
    fn with(self, main: Modifier) -> Modifiers {
        match self.main {
            true => main.with(self.held),
            false => self.held,
        }
    }
}

/// What happens when a key is pressed while exactly these modifiers are held.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub held: Modifiers,
    pub key: Key,
    pub action: Action,
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.held, keys::name_of(self.key))
    }
}

/// Key bindings: the defaults with the user's own on top.
#[derive(Debug, Clone, PartialEq)]
pub struct Binds(BTreeMap<Keys, Action>);

impl Binds {
    /// Everything that a key does. If two of them are the same key after all, such as "mod+x"
    /// and "alt+x", only one counts: the one that does not say "mod", which comes first.
    pub fn all(&self, modifier: Modifier) -> Vec<Binding> {
        let mut all: Vec<Binding> = Vec::new();
        for (keys, action) in &self.0 {
            let (held, key) = (keys.with(modifier), keys.key);
            if !all
                .iter()
                .any(|other| (other.held, other.key) == (held, key))
            {
                let action = action.clone();
                all.push(Binding { held, key, action });
            }
        }
        all.retain(|binding| binding.action != Action::None);
        all
    }

    fn parse(table: &BTreeMap<String, String>) -> Result<BTreeMap<Keys, Action>> {
        let mut binds = BTreeMap::new();
        for (name, action) in table {
            let context = || format!("in the binding \"{name}\"");
            let action = action.parse().with_context(context)?;
            let last = binds.insert(name.parse().with_context(context)?, action);
            ensure!(
                last.is_none(),
                "\"{name}\" is there already, spelled differently"
            );
        }
        Ok(binds)
    }
}

impl Default for Binds {
    fn default() -> Self {
        #[derive(Deserialize)]
        struct OnlyBinds {
            binds: BTreeMap<String, String>,
        }
        let file: OnlyBinds = toml::from_str(DEFAULT_CONFIG).expect("built-in config is valid");
        Self(Self::parse(&file.binds).expect("built-in bindings are valid"))
    }
}

impl<'de> Deserialize<'de> for Binds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let table = BTreeMap::deserialize(deserializer)?;
        let own = Self::parse(&table).map_err(|err| de::Error::custom(format!("{err:#}")))?;
        let defaults = Self::default().0.into_iter();
        Ok(Self(defaults.chain(own).collect()))
    }
}

impl Config {
    /// Reads the file at `path`, or the defaults if there is none.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::parse(&text).with_context(|| format!("cannot use {}", path.display()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Writes down the defaults if there is no file at `path` yet, for somebody who wants to change
    /// them.
    pub fn write_down(path: &Path) -> Result<()> {
        let write = || {
            path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            match std::fs::File::create_new(path) {
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                file => file?.write_all(DEFAULT_CONFIG.as_bytes()),
            }
        };
        write().with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self> {
        // Some editors for Windows start a file with an invisible mark.
        Ok(toml::from_str(text.trim_start_matches('\u{feff}'))?)
    }

    pub fn default_path() -> PathBuf {
        let home = std::env::home_dir().unwrap_or_default();
        home.join(".config").join("aura-win").join("config.toml")
    }

    pub fn bindings(&self) -> Vec<Binding> {
        self.binds.all(self.modifier)
    }

    /// How windows and views get to their place.
    pub fn pace(&self) -> Pace {
        Pace {
            time: f64::from(self.layout.glide_time) / 1000.0,
            ease: self.animation.curve,
        }
    }

    /// Windows draws borders itself, so they take up no room.
    pub fn settings(&self) -> Settings {
        Settings {
            gap: self.layout.gap.into(),
            margin: self.layout.margin.into(),
            border: 0.0,
            tab_height: self.layout.tab_height.into(),
            drop_preview: true,
            // Otherwise nothing would show that there is another window behind it.
            rest_shares: self.layout.tab_height > 0,
            ..Settings::default()
        }
    }
}

/// Says what is wrong with a configuration in few words, for somebody who has to put it
/// right. The first line is a title.
pub fn explain(err: &Error, path: &Path) -> String {
    let file = path.file_name().unwrap_or(path.as_os_str()).display();
    let Some(err) = err.downcast_ref::<toml::de::Error>() else {
        return format!("There is a mistake in {file}\n{}", err.root_cause());
    };
    // It only gives away the line together with a picture of that.
    let whole = err.to_string();
    let place = (whole.lines().next())
        .and_then(|line| line.strip_prefix("TOML parse error"))
        .unwrap_or_default();
    format!("There is a mistake in {file}{place}\n{}", err.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Modifiers = Modifiers {
        ctrl: false,
        alt: true,
        shift: false,
        logo: false,
    };

    fn action(config: &Config, held: Modifiers, key: &str) -> Option<Action> {
        let key = keys::from_name(key).unwrap();
        let all = config.bindings();
        let found = all.into_iter().find(|b| (b.held, b.key) == (held, key));
        found.map(|binding| binding.action)
    }

    #[test]
    fn whoever_opens_the_configuration_finds_one() {
        let folder = std::env::temp_dir().join(format!("aura-win-test-{}", std::process::id()));
        let path = folder.join("new").join("config.toml");
        Config::write_down(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
        std::fs::write(&path, "[layout]\ngap = 3").unwrap();
        Config::write_down(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().layout.gap, 3);
        // A file is no folder.
        assert!(Config::write_down(&path.join("config.toml")).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_documented_defaults_are_the_real_defaults() {
        assert_eq!(Config::parse(DEFAULT_CONFIG).unwrap(), Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn the_example_in_the_documentation_works() {
        let lines = DEFAULT_CONFIG.lines().skip_while(|l| *l != "# [[rule]]");
        let lines = lines.map_while(|line| line.strip_prefix("# "));
        let text = lines.collect::<Vec<_>>().join("\n");
        let own = Config::parse(&text).unwrap().rule.len() - Config::default().rule.len();
        assert_eq!(own, 1);
    }

    #[test]
    fn rules_of_the_user_come_after_the_built_in_ones() {
        let known = Config::default().rule;
        assert!(!known.is_empty());
        let same = "[[rule]]\napp-id = \"PowerToys.*\"\nignore = true";
        let other = "[[rule]]\napp-id = \"PowerToys.*\"\nignore = false";
        let rules = Config::parse(&format!("{other}\n{same}")).unwrap().rule;
        assert_eq!(rules.len(), known.len() + 2);
        assert!(rules.starts_with(&known));
        assert!(known.contains(&rules[known.len() + 1]));
        let copy = format!("{DEFAULT_CONFIG}\n");
        let binds = copy.find("[binds]").unwrap();
        let copy = format!("{}{other}\n{}", &copy[..binds], &copy[binds..]);
        assert_eq!(Config::parse(&copy).unwrap().rule.len(), known.len() + 1);
    }

    #[test]
    fn a_partial_file_only_changes_what_it_mentions() {
        let config = Config::parse(
            r##"
            border-focused = ""
            [layout]
            gap = 4
            [binds]
            "mod+q" = "none"
            "Mod+Shift+Return" = "spawn wt -d C:\\src 'a b'"
            "##,
        )
        .unwrap();
        assert_eq!(config.border_focused, None);
        assert_eq!((config.layout.gap, config.layout.margin), (4, 10));
        assert_eq!(action(&config, ALT, "q"), None);
        let both = Modifiers { shift: true, ..ALT };
        let spawn = Action::Spawn("wt -d C:\\src 'a b'".into());
        assert_eq!(action(&config, both, "return"), Some(spawn));
        let full = Action::ToggleFullscreen(None);
        assert_eq!(action(&config, ALT, "f"), Some(full));
    }

    #[test]
    fn a_window_takes_at_most_a_second_to_its_place() {
        let parse = |time: &str| Config::parse(&format!("[layout]\nglide-time = {time}"));
        for time in [0, 1000] {
            let config = parse(&time.to_string()).unwrap();
            assert_eq!(config.layout.glide_time, time);
        }
        let err = parse("1001").unwrap_err().to_string();
        assert!(err.contains("1000 is the most"), "{err}");
        assert!(parse("-1").is_err());
    }

    #[test]
    fn the_main_modifier_can_be_another_one() {
        let config = Config::parse("modifier = \"super\"").unwrap();
        let logo = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        assert_eq!(action(&config, ALT, "3"), None);
        assert_eq!(action(&config, logo, "3"), Some(Action::Workspace(2)));
    }

    #[test]
    fn the_same_key_only_does_one_thing() {
        let own = "[binds]\n\"alt+h\" = \"close\"\n\"alt+j\" = \"none\"";
        let config = Config::parse(own).unwrap();
        assert_eq!(action(&config, ALT, "h"), Some(Action::Close));
        assert_eq!(action(&config, ALT, "j"), None);
    }

    /// The switcher of Windows and the system menu of a window are not ours to take.
    #[test]
    fn no_default_takes_a_key_that_everybody_uses() {
        let config = Config::default();
        for key in ["tab", "space", "f4", "escape"] {
            assert_eq!(action(&config, ALT, key), None, "alt+{key}");
        }
    }

    #[test]
    fn combinations_are_called_what_the_configuration_calls_them() {
        let all = Config::default().bindings();
        let of = |action| all.iter().find(|b| b.action == action).unwrap().to_string();
        assert_eq!(of(Action::Stow), "alt+shift+s");
        assert_eq!(of(Action::Join(Side::Left)), "ctrl+alt+shift+h");
    }

    #[test]
    fn a_mistake_is_explained_together_with_its_place() {
        let explain = |text| {
            let err = Config::parse(text)
                .with_context(|| "cannot use it")
                .unwrap_err();
            explain(&err, Path::new("C:/Users/somebody/config.toml"))
        };
        let typo = explain("[layout]\n\ngapp = 3");
        let (title, rest) = typo.split_once('\n').unwrap();
        assert_eq!(
            title,
            "There is a mistake in config.toml at line 3, column 1"
        );
        assert!(rest.starts_with("unknown field `gapp`"), "{rest}");
        let key = explain("[binds]\n\"mod+nonsense\" = \"close\"");
        assert!(key.contains("nonsense"), "{key}");
    }

    #[test]
    fn mistakes_are_reported_and_not_ignored() {
        let rule = |text: &str| format!("[[rule]]\napp-id = \"a\"\n{text}");
        let bind = |text: &str| format!("[binds]\n\"mod+x\" = \"{text}\"");
        for (text, expected) in [
            ("modifier = \"hyper\"".to_owned(), "hyper"),
            ("modifier = \"shift\"".into(), "capital letters"),
            (
                "[binds]\n\"mod+enter\" = \"close\"\n\"Mod+Return\" = \"none\"".into(),
                "there already",
            ),
            ("border-focused = \"blue\"".into(), "not a colour"),
            ("border-focused = \"#+12345\"".into(), "not a colour"),
            ("[layout]\nfullscreen = \"fake\"".into(), "pseudo"),
            ("[layout]\ngap = -1".into(), "-1"),
            ("[[rule]]\nworkspace = 2".into(), "needs an app-id, a class"),
            (rule("workspace = 0"), "no workspace 0"),
            (rule("workspce = 2"), "workspce"),
            (rule("size = [800, 600]"), "rule 1 needs floating"),
            (rule("floating = true\nposition = [2, 0]"), "from 0 to 1"),
            ("[binds]\n\"mod+nokey\" = \"close\"".into(), "nokey"),
            ("[animation]\nworkspaces = \"jump\"".into(), "slide"),
            ("[animation]\nborder-time = 1001".into(), "1000 is the most"),
            ("opacity-unfocused = 0.05".into(), "from 0.1 to 1"),
            ("opacity-unfocused = nan".into(), "from 0.1 to 1"),
            (bind("explode"), "explode"),
            (bind("workspace 12"), "from 1 to 10"),
            (bind("take-to scratchpad"), "from 1 to 10"),
            (bind("focus sideways"), "needs a side"),
            (bind("focus sideways"), "floating works as well"),
            (bind("close all"), "takes no argument"),
            (bind("minimise 2"), "takes no argument"),
            (bind("spawn"), "needs a command"),
            (bind("toggle-fullscreen half"), "either pseudo or real"),
        ] {
            let error = Config::parse(&text).unwrap_err().to_string();
            assert!(error.contains(expected), "{text:?} gave: {error}");
        }
    }

    #[test]
    fn a_file_that_starts_with_a_mark_is_read() {
        let config = Config::parse("\u{feff}terminal = \"cmd\"").unwrap();
        assert_eq!(config.terminal, "cmd");
    }
}
