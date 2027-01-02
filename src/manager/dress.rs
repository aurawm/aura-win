//! What tells the window with the focus from all others: its border, and how opaque it is.

use super::{App, Manager, Os};
use crate::config::Color;
use crate::shell::WindowId;

/// What a window looks like because of aura-win.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Dress {
    /// Nothing if it is up to Windows.
    border: Option<Color>,
    /// Nothing if it is up to its program.
    opacity: Option<f64>,
}

fn seconds(milliseconds: u16) -> f64 {
    f64::from(milliseconds) / 1000.0
}

impl<O: Os> Manager<O> {
    /// Has all windows look as they should. Only what is new costs anything.
    pub(super) fn dress(&mut self) {
        let focused = self.shell.focused().and_then(|id| self.apps.get(&id));
        let focused = focused.map(|app| app.handle);
        self.marked = focused.filter(|window| !self.has_all_keys(*window));
        let animation = &self.config.animation;
        let (border_time, opacity_time) = (
            seconds(animation.border_time),
            seconds(animation.opacity_time),
        );
        for id in self.apps.keys().copied().collect::<Vec<_>>() {
            let wanted = self.dress_of(id);
            let Some(app) = self.apps.get_mut(&id) else {
                continue;
            };
            let (handle, last) = (app.handle, std::mem::replace(&mut app.dress, wanted));
            if last.border != wanted.border {
                self.os.set_border(handle, wanted.border, border_time);
            }
            if last.opacity != wanted.opacity {
                self.os.set_opacity(handle, wanted.opacity, opacity_time);
            }
        }
    }

    fn dress_of(&self, id: WindowId) -> Dress {
        let handle = self.apps[&id].handle;
        let has_focus = self.shell.focused() == Some(id);
        // The border says where the keys of aura-win go, so a window that gets all keys has none.
        let border = match has_focus {
            true if self.marked == Some(handle) => self.config.border_focused,
            true => None,
            false => self.config.border_unfocused,
        };
        let least = self.config.opacity_unfocused;
        let is_whole = has_focus || self.shell.is_fullscreen(id);
        let opacity = if is_whole { 1.0 } else { least };
        Dress {
            border,
            opacity: (least < 1.0).then_some(opacity),
        }
    }

    /// For a window that is not managed any more.
    pub(super) fn undress(&mut self, app: &App) {
        if app.dress.border.is_some() {
            self.os.set_border(app.handle, None, 0.0);
        }
        if app.dress.opacity.is_some() {
            self.os.set_opacity(app.handle, None, 0.0);
        }
        self.marked = self.marked.filter(|window| *window != app.handle);
    }
}
