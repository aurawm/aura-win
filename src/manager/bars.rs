//! What aura-win itself shows all the time: the bar of each screen, and those above windows that
//! share a slot. In the first one are the workspaces, all windows, and the title of the one that has
//! the focus there.

use tracing::debug;

use super::os::Handle;
use super::tabs::TabBar;
use super::{Manager, Os};
use crate::config::{Bar, Position, WORKSPACES};
use crate::geom::Rect;
use crate::shell::{Screen, WindowId};

/// How much of a screen a bar may take at most. Something has to be left for the windows.
const SHARE: f64 = 0.4;

/// All the bars there are to be.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bars {
    pub look: Bar,
    pub of_screens: Vec<ScreenBar>,
    pub of_windows: Vec<TabBar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenBar {
    /// In whole pixels.
    pub place: Rect,
    /// Those of this screen that it shows or that have windows.
    pub workspaces: Vec<WorkspaceMark>,
    /// All windows on its workspaces, and those that somebody has minimised there.
    pub windows: Vec<Handle>,
    /// The one that has the focus there, or would, and what it is called. Empty if there is none.
    pub window: Option<Handle>,
    pub title: String,
    /// What the command of the user says, the same on every screen. Tabs are between its parts.
    pub status: String,
    /// Whether the user is on this screen.
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMark {
    /// Counted from 1.
    pub number: usize,
    pub is_shown: bool,
}

impl<O: Os> Manager<O> {
    /// Somebody has clicked the number of a workspace.
    pub fn show_workspace(&mut self, number: usize, now: f64) {
        self.now = now;
        if !(1..=WORKSPACES).contains(&number) {
            return;
        }
        self.shell.show_workspace(number - 1);
        self.settle();
        self.wish_for_focus(false);
        self.apply();
    }

    /// Somebody has clicked the icon of a window. As on a taskbar, that brings it, or puts it away.
    pub fn click_icon(&mut self, window: Handle, now: f64) {
        self.now = now;
        if self.is_minimised(window) {
            self.restore(window);
            return;
        }
        // Something that aura-win leaves alone may have it instead of the one that belongs here.
        let focused = self
            .shell
            .focused()
            .filter(|_| self.os.foreground() == Some(window));
        let has_focus = focused.is_some() && focused == self.ids.get(&window).copied();
        if !has_focus {
            self.show_tab(window, now);
        } else if let Err(err) = self.minimise_focused() {
            debug!("{err:#}");
        }
    }

    /// What bars show of what the command says from the next look on.
    pub fn set_status(&mut self, status: String) {
        self.status = status;
    }

    /// The same, but at once.
    pub fn show_status(&mut self, status: String) {
        self.set_status(status);
        if !self.is_unsettled {
            self.show_bars();
        }
    }

    pub(super) fn show_bars(&mut self) {
        let screens = self.shell.screens().iter().enumerate();
        let of_screens = screens.filter_map(|(index, screen)| self.screen_bar(index, screen));
        let bars = Bars {
            look: self.config.bar.clone(),
            of_screens: of_screens.collect(),
            of_windows: self.tab_bars(),
        };
        self.os.show_bars(bars);
    }

    fn screen_bar(&self, index: usize, screen: &Screen) -> Option<ScreenBar> {
        let height = self.bar_height(self.screens.usable(&screen.name)?);
        if height == 0.0 {
            return None;
        }
        let usable = screen.usable;
        let top = match self.config.bar.position {
            Position::Top => usable.y - height,
            Position::Bottom => usable.max().y,
        };
        let place = Rect::new(usable.x, top, usable.w, height);
        let workspaces = (0..WORKSPACES).filter_map(|number| {
            let summary = self.shell.workspace(number);
            let is_here = summary.screen == index && (summary.is_shown || !summary.is_empty);
            is_here.then_some(WorkspaceMark {
                number: number + 1,
                is_shown: summary.is_shown,
            })
        });
        let window = (self.shell.focused_on(index)).and_then(|id| self.apps.get(&id));
        Some(ScreenBar {
            place: place.round(),
            workspaces: workspaces.collect(),
            windows: self.windows_on(index),
            window: window.map(|app| app.handle),
            title: window.map(|app| self.title(app.handle)).unwrap_or_default(),
            status: self.status.clone(),
            is_active: index == self.shell.active_screen(),
        })
    }

    /// In the order in which they have opened or come back, so that icons keep their place.
    fn windows_on(&self, screen: usize) -> Vec<Handle> {
        let is_here =
            |id: &WindowId| self.shell.screen_of(*id) == Some(screen) && !self.shell.is_stowed(*id);
        let apps = self.apps.iter().filter(|(id, _)| is_here(id));
        let windows = apps.map(|(_, app)| app.handle);
        windows.chain(self.minimised_on(screen)).collect()
    }

    /// Programs change it all the time, so nobody remembers it.
    pub(super) fn title(&self, window: Handle) -> String {
        self.os.names(window).title
    }

    /// What the bar leaves of what Windows calls the usable part of a screen.
    pub(super) fn beside_bar(&self, usable: Rect) -> Rect {
        let height = self.bar_height(usable);
        let above = match self.config.bar.position {
            Position::Top => height,
            Position::Bottom => 0.0,
        };
        Rect::new(usable.x, usable.y + above, usable.w, usable.h - height)
    }

    fn bar_height(&self, usable: Rect) -> f64 {
        f64::from(self.config.layout.bar_height).min((usable.h * SHARE).floor())
    }
}
