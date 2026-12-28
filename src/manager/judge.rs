//! Which windows are to be managed. Most of what a program opens is not a window in the
//! eyes of its user: menus, tooltips, shadows and helpers that nobody ever sees.

use super::os::Look;
use crate::rules::Rule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Tile,
    Float,
    /// And why.
    LeaveAlone(&'static str),
}

/// `is_dialog` says whether it belongs to another window that is managed.
pub fn judge(look: &Look, rule: &Rule, is_dialog: bool) -> Verdict {
    let reasons = [
        (rule.ignore == Some(true), "a rule says so"),
        (!look.is_shown, "it is hidden"),
        (look.is_cloaked, "Windows does not show it"),
        (look.is_minimised, "it is minimised"),
        (look.is_child, "it is part of another window"),
        (look.is_tool, "it is a tool window"),
        (look.is_inert, "it cannot have the focus"),
        (look.is_bare(), "it has neither a title bar nor edges"),
    ];
    if let Some((_, reason)) = reasons.into_iter().find(|(applies, _)| *applies) {
        return Verdict::LeaveAlone(reason);
    }
    match rule.floating.unwrap_or(is_dialog || !look.can_resize) {
        true => Verdict::Float,
        false => Verdict::Tile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usual() -> Look {
        Look {
            is_shown: true,
            has_caption: true,
            can_resize: true,
            has_buttons: true,
            ..Look::default()
        }
    }

    #[test]
    fn a_usual_window_is_a_tile() {
        assert_eq!(judge(&usual(), &Rule::default(), false), Verdict::Tile);
    }

    #[test]
    fn programs_that_draw_their_own_title_bar_have_tiles_too() {
        let look = Look {
            has_caption: false,
            ..usual()
        };
        assert_eq!(judge(&look, &Rule::default(), false), Verdict::Tile);
    }

    #[test]
    fn dialogs_and_windows_of_a_fixed_size_float() {
        assert_eq!(judge(&usual(), &Rule::default(), true), Verdict::Float);
        let fixed = Look {
            can_resize: false,
            ..usual()
        };
        assert_eq!(judge(&fixed, &Rule::default(), false), Verdict::Float);
        let mut tile = Rule::default();
        tile.floating = Some(false);
        assert_eq!(judge(&fixed, &tile, true), Verdict::Tile);
    }

    #[test]
    fn what_is_not_a_window_to_its_user_is_left_alone() {
        let changes: [fn(&mut Look); 8] = [
            |look| look.is_shown = false,
            |look| look.is_cloaked = true,
            |look| look.is_minimised = true,
            |look| look.is_child = true,
            |look| look.is_tool = true,
            |look| look.is_inert = true,
            |look| (look.has_caption, look.can_resize) = (false, false),
            // A list that opens below a text, for example.
            |look| (look.has_caption, look.has_buttons) = (false, false),
        ];
        for change in changes {
            let mut look = usual();
            change(&mut look);
            let verdict = judge(&look, &Rule::default(), false);
            assert!(matches!(verdict, Verdict::LeaveAlone(_)), "{look:?}");
        }
    }

    #[test]
    fn a_rule_can_leave_any_window_alone() {
        let mut rule = Rule::default();
        (rule.ignore, rule.floating) = (Some(true), Some(true));
        assert_eq!(
            judge(&usual(), &rule, false),
            Verdict::LeaveAlone("a rule says so")
        );
    }
}
