//! What aura-win itself shows all the time: the bar at the top of each screen, and those above
//! windows that share a slot. In the first one are the workspaces and the title of the window
//! that has the focus there.

use super::os::Handle;
use super::tabs::TabBar;
use super::{Manager, Os};
use crate::config::WORKSPACES;
use crate::geom::Rect;
use crate::shell::Screen;

/// How much of a screen a bar may take at most. Something has to be left for the windows.
const SHARE: f64 = 0.4;

/// All the bars there are to be.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bars {
    pub of_screens: Vec<ScreenBar>,
    pub of_windows: Vec<TabBar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenBar {
    /// In whole pixels.
    pub place: Rect,
    /// Those of this screen that it shows or that have windows.
    pub workspaces: Vec<WorkspaceMark>,
    /// What the window is called that has the focus there, or would. Empty if there is none.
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

    /// What bars show next to the time from the next look on.
    pub fn set_status(&mut self, status: String) {
        self.status = status;
    }

    pub(super) fn show_bars(&mut self) {
        let screens = self.shell.screens().iter().enumerate();
        let of_screens = screens.filter_map(|(index, screen)| self.screen_bar(index, screen));
        let bars = Bars {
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
        // Whatever takes room from the windows does so at the top.
        let usable = screen.usable;
        let place = Rect::new(usable.x, usable.y - height, usable.w, height);
        let workspaces = (0..WORKSPACES).filter_map(|number| {
            let summary = self.shell.workspace(number);
            let is_here = summary.screen == index && (summary.is_shown || !summary.is_empty);
            is_here.then_some(WorkspaceMark {
                number: number + 1,
                is_shown: summary.is_shown,
            })
        });
        Some(ScreenBar {
            place: place.round(),
            workspaces: workspaces.collect(),
            title: self.title_on(index).unwrap_or_default(),
            status: self.status.clone(),
            is_active: index == self.shell.active_screen(),
        })
    }

    fn title_on(&self, screen: usize) -> Option<String> {
        let app = self.apps.get(&self.shell.focused_on(screen)?)?;
        Some(self.title(app.handle))
    }

    /// Programs change it all the time, so nobody remembers it.
    pub(super) fn title(&self, window: Handle) -> String {
        self.os.names(window).title
    }

    /// What the bar leaves of what Windows calls the usable part of a screen.
    pub(super) fn below_bar(&self, usable: Rect) -> Rect {
        let height = self.bar_height(usable);
        Rect::new(usable.x, usable.y + height, usable.w, usable.h - height)
    }

    fn bar_height(&self, usable: Rect) -> f64 {
        f64::from(self.config.layout.bar_height).min((usable.h * SHARE).floor())
    }
}
