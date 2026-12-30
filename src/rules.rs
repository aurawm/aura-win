//! What the configuration says about the windows of certain programs.

use std::fmt;

use std::num::NonZeroU16;

use serde::{Deserialize, Deserializer, de};

use crate::config::{DEFAULT_CONFIG, WORKSPACES};

/// How some windows open. Whatever a rule does not mention is up to aura-win.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Rule {
    app_id: Option<Pattern>,
    class: Option<Pattern>,
    title: Option<Pattern>,
    /// Whether aura-win leaves the window alone.
    pub ignore: Option<bool>,
    /// Counted from zero.
    #[serde(deserialize_with = "workspace")]
    pub workspace: Option<usize>,
    /// Whether the user goes there as well, if the window has the focus.
    pub follow: Option<bool>,
    pub floating: Option<bool>,
    pub fullscreen: Option<bool>,
    /// Whether it gets all keys while it has the focus, also those that something is bound to.
    pub all_keys: Option<bool>,
    /// Whether it keeps the title bar that Windows draws for it.
    pub title_bar: Option<bool>,
    /// In px.
    pub size: Option<[NonZeroU16; 2]>,
    /// How much of the space that a floating window leaves is to the left of it
    /// and above it, from 0 to 1.
    pub position: Option<[f64; 2]>,
}

/// What rules know a window by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Names {
    /// The file name of the program, without ".exe".
    pub app_id: String,
    /// What the program calls this kind of window.
    pub class: String,
    pub title: String,
}

/// For the log. Titles say what people read and write, so they are nobody's business there.
impl fmt::Display for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.app_id, self.class)
    }
}

impl Rule {
    fn is_for(&self, names: &Names) -> bool {
        let fits = |pattern: &Option<Pattern>, text: &str| {
            (pattern.as_ref()).is_none_or(|pattern| pattern.matches(text))
        };
        fits(&self.app_id, &names.app_id)
            && fits(&self.class, &names.class)
            && fits(&self.title, &names.title)
    }

    /// What all rules together say about a window. If they disagree the last one
    /// is right.
    pub fn combined(rules: &[Self], names: &Names) -> Self {
        let rules = rules.iter().filter(|rule| rule.is_for(names));
        rules.fold(Self::default(), |all, rule| Self {
            app_id: None,
            class: None,
            title: None,
            ignore: rule.ignore.or(all.ignore),
            workspace: rule.workspace.or(all.workspace),
            follow: rule.follow.or(all.follow),
            floating: rule.floating.or(all.floating),
            fullscreen: rule.fullscreen.or(all.fullscreen),
            all_keys: rule.all_keys.or(all.all_keys),
            title_bar: rule.title_bar.or(all.title_bar),
            size: rule.size.or(all.size),
            position: rule.position.or(all.position),
        })
    }

    fn mistake(&self) -> Option<&'static str> {
        let is_share = |share: &f64| (0.0..=1.0).contains(share);
        if self.app_id.is_none() && self.class.is_none() && self.title.is_none() {
            Some("needs an app-id, a class or a title to say which windows it is for")
        } else if self.floating != Some(true) && (self.size.is_some() || self.position.is_some()) {
            Some("needs floating = true, because tiles have no size or position of their own")
        } else if !self.position.iter().flatten().all(is_share) {
            Some("has a position that is not from 0 to 1")
        } else {
            None
        }
    }
}

/// For programs that nobody should have to write a rule for.
pub fn built_in() -> Vec<Rule> {
    #[derive(Deserialize)]
    struct OnlyRules {
        rule: Vec<Rule>,
    }
    let file: OnlyRules = toml::from_str(DEFAULT_CONFIG).expect("built-in config is valid");
    file.rule
}

/// Those of the user, after the built-in ones.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Rule>, D::Error> {
    let rules = Vec::<Rule>::deserialize(deserializer)?;
    for (index, rule) in rules.iter().enumerate() {
        if let Some(mistake) = rule.mistake() {
            let number = index + 1;
            return Err(de::Error::custom(format!("rule {number} {mistake}")));
        }
    }
    let built_in = built_in();
    // Whoever has copied the whole file has them already.
    let own = rules.strip_prefix(built_in.as_slice()).unwrap_or(&rules);
    Ok([&built_in, own].concat())
}

fn workspace<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    match usize::deserialize(deserializer)? {
        number @ 1..=WORKSPACES => Ok(Some(number - 1)),
        number => Err(de::Error::custom(format!(
            "there is no workspace {number}, only 1 to {WORKSPACES}"
        ))),
    }
}

/// Text in which `*` stands for anything. Case does not matter.
#[derive(Debug, Clone, PartialEq)]
struct Pattern(String);

impl Pattern {
    fn matches(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let mut parts = self.0.split('*');
        let start = parts.next().unwrap_or_default();
        let Some(mut rest) = text.strip_prefix(start) else {
            return false;
        };
        let Some(end) = parts.next_back() else {
            return rest.is_empty();
        };
        for part in parts {
            let Some((_, after)) = rest.split_once(part) else {
                return false;
            };
            rest = after;
        }
        rest.ends_with(end)
    }
}

impl<'de> Deserialize<'de> for Pattern {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(String::deserialize(deserializer)?.to_lowercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_stay_out_of_the_log() {
        let names = Names {
            app_id: "firefox".into(),
            class: "Window".into(),
            title: "My bank".into(),
        };
        assert_eq!(names.to_string(), "firefox (Window)");
    }

    #[test]
    fn a_star_stands_for_anything() {
        let matches = |pattern: &str, text| Pattern(pattern.to_lowercase()).matches(text);
        for (pattern, text) in [
            ("kitty", "Kitty"),
            ("*", ""),
            ("*", "anything"),
            ("org.gnome.*", "org.gnome.Nautilus"),
            ("*picture*", "Picture-in-Picture"),
            ("a*b*c", "abbc"),
            ("a*b*c", "a-b-b-c"),
            ("*é*", "CAFÉ"),
        ] {
            assert!(matches(pattern, text), "{pattern:?} is for {text:?}");
        }
        for (pattern, text) in [
            ("kitty", "kitty-2"),
            ("", "kitty"),
            ("org.gnome.*", "gnome"),
            // Both ends need a letter of their own.
            ("ab*ba", "aba"),
            ("a*b*b", "ab"),
            ("a*b*c", "acb"),
        ] {
            assert!(!matches(pattern, text), "{pattern:?} is not for {text:?}");
        }
    }

    #[test]
    fn rules_add_up_and_the_last_one_wins() {
        #[derive(Deserialize)]
        struct File {
            #[serde(deserialize_with = "deserialize")]
            rule: Vec<Rule>,
        }
        let file: File = toml::from_str(
            r##"
            [[rule]]
            app-id = "firefox"
            workspace = 2
            follow = true
            all-keys = true
            title-bar = true
            [[rule]]
            app-id = "firefox"
            title = "picture-in-picture"
            floating = true
            size = [480, 270]
            position = [1, 0.5]
            all-keys = false
            [[rule]]
            class = "#32770"
            ignore = true
            [[rule]]
            title = "*private*"
            workspace = 9
            follow = false
            title-bar = false
            "##,
        )
        .unwrap();
        let names = |app_id: &str, class: &str, title: &str| Names {
            app_id: app_id.into(),
            class: class.into(),
            title: title.into(),
        };
        let combined = |app_id, title| Rule::combined(&file.rule, &names(app_id, "", title));
        assert_eq!(combined("kitty", "firefox"), Rule::default());
        assert_eq!(combined("firefox", "News").workspace, Some(1));
        assert_eq!(combined("firefox", "News").follow, Some(true));
        assert_eq!(combined("firefox", "News").floating, None);
        assert_eq!(combined("firefox", "News").ignore, None);
        let dialog = Rule::combined(&file.rule, &names("kitty", "#32770", "Open"));
        assert_eq!(dialog.ignore, Some(true));
        let private = combined("firefox", "A private page");
        assert_eq!((private.workspace, private.follow), (Some(8), Some(false)));
        assert_eq!(private.title_bar, Some(false));
        let small = combined("firefox", "Picture-in-Picture");
        assert_eq!((small.workspace, small.floating), (Some(1), Some(true)));
        assert_eq!(small.size.unwrap().map(NonZeroU16::get), [480, 270]);
        assert_eq!(small.position, Some([1.0, 0.5]));
        assert_eq!(small.title_bar, Some(true));
        let all_keys = [combined("firefox", "News").all_keys, small.all_keys];
        assert_eq!(all_keys, [Some(true), Some(false)]);
    }
}
