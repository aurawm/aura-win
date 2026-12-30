//! The bars above windows that share a slot. Each has a tab for every one of them, and only one
//! of these windows can be seen.

use super::os::Handle;
use super::{App, Manager, Os};
use crate::geom::Rect;
use crate::shell::{LANDING_SPOT, WindowId};

#[derive(Debug, Clone, PartialEq)]
pub struct TabBar {
    /// In whole pixels.
    pub place: Rect,
    /// The one of them that can be seen. The bar belongs right behind it.
    pub window: Handle,
    pub tabs: Vec<Tab>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub window: Handle,
    pub title: String,
    pub look: TabLook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLook {
    Shown,
    Hidden,
    /// The window in the hand would go here.
    Landing,
}

impl<O: Os> Manager<O> {
    /// Somebody has clicked the tab of a window.
    pub fn show_tab(&mut self, window: Handle, now: f64) {
        self.now = now;
        // It may have closed since then, and nobody has looked.
        let is_there = self.os.look(window).is_some();
        let Some(id) = self.ids.get(&window).copied().filter(|_| is_there) else {
            return;
        };
        self.shell.show(id);
        self.settle();
        self.wish_for_focus(false);
        self.apply();
    }

    pub(super) fn tab_bars(&self) -> Vec<TabBar> {
        let bars = self.apps.keys().filter_map(|id| self.tab_bar(*id));
        bars.collect()
    }

    /// Windows that nobody sees have one as well, so that it is there when they come into sight or
    /// leave.
    fn place_of_bar(&self, id: WindowId, app: &App) -> Option<Rect> {
        if self.is_seen(id) {
            return Some(self.shell.tab_bar(id)?.round());
        }
        let bar = self.shell.tab_bar_beside_screen(id)?.round();
        let offset = bar.min() - self.shell.contents(id)?.round().min();
        let edge = app.look.frame.min() - app.look.outer.min();
        let corner = self.parking_spot(id) + edge + offset;
        Some(Rect::from_min_size(corner, bar.size()))
    }

    fn tab_bar(&self, id: WindowId) -> Option<TabBar> {
        let app = self.apps.get(&id)?;
        let place = self.place_of_bar(id, app)?;
        if app.missing.is_some() || app.retreat.is_some() {
            return None;
        }
        let window = app.handle;
        let tabs = self.shell.window(id)?.tabs().iter();
        let tabs = tabs.filter_map(|tab| self.tab(*tab, id)).collect();
        Some(TabBar {
            place,
            window,
            tabs,
        })
    }

    fn tab(&self, id: WindowId, shown: WindowId) -> Option<Tab> {
        let (id, look) = match id {
            LANDING_SPOT => (self.shell.carried()?, TabLook::Landing),
            _ if id == shown => (id, TabLook::Shown),
            _ => (id, TabLook::Hidden),
        };
        let window = self.apps.get(&id)?.handle;
        Some(Tab {
            window,
            title: self.title(window),
            look,
        })
    }
}
