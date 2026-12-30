//! Who has the focus: what Windows says, what aura-win has asked for, and how to tell a
//! choice of the user from a side effect.
//!
//! The focus changes in two directions, and both take time. When aura-win asks for it, the
//! old window still has it for a moment, and that must not count as if the user had gone
//! back there. When a window closes, Windows gives the focus to whatever is behind it,
//! possibly on another workspace, and nobody has asked for that either.

use super::os::Handle;

/// What to do about the focus now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Nothing,
    /// Somebody else has given it to this window.
    Came(Handle),
    /// Ask for it, for a window or for the desktop.
    Ask(Option<Handle>),
}

/// How long to wait before asking again, in seconds. This doubles each time.
const PATIENCE: f64 = 0.06;
const TRIES: u32 = 4;
/// How long a window that is out of sight has to keep the focus before that counts as
/// somebody's choice, in seconds. If it only has it because another one is closing, that
/// one is gone by then.
const DOUBT: f64 = 0.05;

/// The window that has the focus.
#[derive(Debug, Clone, Copy)]
pub struct Front {
    pub window: Handle,
    pub is_desktop: bool,
    /// Whether it belongs somewhere that the user is not looking.
    pub is_out_of_sight: bool,
}

#[derive(Debug, Clone, Copy)]
struct Wish {
    window: Option<Handle>,
    /// What had the focus when it was made.
    from: Option<Handle>,
    /// Whether the window that had the focus is gone, so that Windows gives it to another
    /// one by itself.
    after_loss: bool,
    tries: u32,
    again_at: f64,
}

#[derive(Debug, Default)]
pub struct Focus {
    /// The last window that is known to have had it.
    seen: Option<Handle>,
    wish: Option<Wish>,
    /// The window that may have been picked, and since when it has had the focus.
    doubted: Option<(Handle, f64)>,
}

impl Focus {
    pub fn seen(&self) -> Option<Handle> {
        self.seen
    }

    /// Whether it is not clear yet who is to have it.
    pub fn is_open(&self) -> bool {
        self.wish.is_some() || self.doubted.is_some()
    }

    /// Whoever calls this asks for it right away.
    pub fn wish(&mut self, window: Option<Handle>, from: Option<Handle>, lost: bool, now: f64) {
        self.wish = Some(Wish {
            window,
            from,
            after_loss: lost,
            tries: 1,
            again_at: now + PATIENCE,
        });
    }

    /// Nobody waits for anything any more.
    pub fn forget_wish(&mut self) {
        (self.wish, self.doubted) = (None, None);
    }

    /// This window has it, and that is right, whatever somebody has asked for before.
    pub fn accept(&mut self, window: Handle) {
        *self = Self {
            seen: Some(window),
            ..Self::default()
        };
    }

    /// Goes by what has the focus now.
    pub fn look(&mut self, front: Option<Front>, now: f64) -> Turn {
        let foreground = front.map(|front| front.window);
        if let Some(wish) = &mut self.wish {
            let is_met = match wish.window {
                Some(window) => foreground == Some(window),
                None => front.is_some_and(|front| front.is_desktop),
            };
            // Somebody else may have picked another window meanwhile, and is right.
            let is_overruled = !wish.after_loss && foreground.is_some() && foreground != wish.from;
            if is_met {
                self.wish = None;
                self.seen = foreground;
                return Turn::Nothing;
            }
            if !is_overruled && now < wish.again_at {
                return Turn::Nothing;
            }
            if !is_overruled && wish.tries < TRIES {
                wish.tries += 1;
                wish.again_at = now + PATIENCE * f64::from(1 << (wish.tries - 1));
                return Turn::Ask(wish.window);
            }
            self.wish = None;
        }
        // For a moment nobody has it, while it goes from one to the other.
        let Some(front) = front.filter(|_| foreground != self.seen) else {
            self.doubted = None;
            return Turn::Nothing;
        };
        if front.is_out_of_sight {
            let doubted = self.doubted.filter(|(window, _)| *window == front.window);
            let (_, since) = *self.doubted.insert(doubted.unwrap_or((front.window, now)));
            if now - since < DOUBT {
                return Turn::Nothing;
            }
        }
        self.doubted = None;
        self.seen = foreground;
        Turn::Came(front.window)
    }

    /// When somebody has to look again.
    pub fn due(&self) -> Option<f64> {
        let doubt = self.doubted.map(|(_, since)| since + DOUBT);
        self.wish.map(|wish| wish.again_at).or(doubt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Option<Handle> = Some(Handle(1));
    const B: Option<Handle> = Some(Handle(2));
    const C: Option<Handle> = Some(Handle(3));

    fn front(window: Option<Handle>, is_desktop: bool) -> Option<Front> {
        window.map(|window| Front {
            window,
            is_desktop,
            is_out_of_sight: false,
        })
    }

    fn hidden(window: Option<Handle>) -> Option<Front> {
        front(window, false).map(|front| Front {
            is_out_of_sight: true,
            ..front
        })
    }

    fn on_a() -> Focus {
        let mut focus = Focus::default();
        assert_eq!(focus.look(front(A, false), 0.0), Turn::Came(Handle(1)));
        assert_eq!(focus.look(front(A, false), 0.1), Turn::Nothing);
        focus
    }

    #[test]
    fn the_window_that_loses_it_is_not_a_choice() {
        let mut focus = on_a();
        focus.wish(B, A, false, 1.0);
        assert_eq!(focus.look(front(A, false), 1.01), Turn::Nothing);
        assert_eq!(focus.look(front(None, false), 1.02), Turn::Nothing);
        assert_eq!(focus.look(front(B, false), 1.03), Turn::Nothing);
        assert!(!focus.is_open());
        assert_eq!(focus.look(front(A, false), 2.0), Turn::Came(Handle(1)));
    }

    #[test]
    fn it_asks_again_but_not_forever() {
        let mut focus = on_a();
        focus.wish(B, A, false, 1.0);
        let turns = (0..1000).map(|i| focus.look(front(A, false), 1.0 + f64::from(i) * 0.01));
        let asked = turns.filter(|turn| *turn != Turn::Nothing);
        assert_eq!(asked.collect::<Vec<_>>(), [Turn::Ask(B); 3]);
        assert_eq!(focus.due(), None);
    }

    #[test]
    fn the_user_is_right_even_while_it_is_asking() {
        let mut focus = on_a();
        focus.wish(B, A, false, 1.0);
        assert_eq!(focus.look(front(C, false), 1.01), Turn::Came(Handle(3)));
        assert!(!focus.is_open());
    }

    #[test]
    fn what_windows_picks_after_a_window_has_closed_does_not_count() {
        let mut focus = on_a();
        focus.wish(B, A, true, 1.0);
        assert_eq!(focus.look(front(C, false), 1.01), Turn::Nothing);
        assert_eq!(focus.look(front(C, false), 1.1), Turn::Ask(B));
        assert_eq!(focus.look(front(B, false), 1.2), Turn::Nothing);
        assert_eq!(focus.seen(), B);
    }

    #[test]
    fn the_desktop_can_have_it_as_well() {
        let mut focus = on_a();
        focus.wish(None, A, false, 1.0);
        assert_eq!(focus.look(front(A, false), 1.1), Turn::Ask(None));
        assert_eq!(focus.look(front(C, true), 1.2), Turn::Nothing);
        assert_eq!(focus.seen(), C);
    }

    #[test]
    fn a_window_out_of_sight_has_to_keep_it_for_a_moment() {
        let mut focus = on_a();
        assert_eq!(focus.look(hidden(B), 1.0), Turn::Nothing);
        assert!(focus.due().is_some_and(|due| due > 1.0 && due < 1.1));
        // Until then the last one still counts, in case it turns out to be closed.
        assert_eq!(focus.seen(), A);
        assert_eq!(focus.look(hidden(B), 1.06), Turn::Came(Handle(2)));
        assert_eq!(focus.due(), None);

        assert_eq!(focus.look(hidden(C), 2.0), Turn::Nothing);
        assert_eq!(focus.look(hidden(A), 2.04), Turn::Nothing);
        assert_eq!(focus.look(hidden(A), 2.06), Turn::Nothing);
        assert_eq!(focus.look(hidden(A), 2.1), Turn::Came(Handle(1)));
    }
}
