//! What there is, for programs. Everything is counted from 1.

use anyhow::Result;
use serde::Serialize;

use super::{Manager, Os};
use crate::config::{FullscreenKind, WORKSPACES};
use crate::geom::Rect;

#[derive(Serialize)]
struct Report<'a> {
    screens: Vec<ScreenReport<'a>>,
    workspaces: Vec<WorkspaceReport<'a>>,
    windows: Vec<WindowReport<'a>>,
    is_overview: bool,
    /// What the command for the bars says.
    status: &'a str,
}

#[derive(Serialize)]
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Serialize)]
struct ScreenReport<'a> {
    name: &'a str,
    #[serde(flatten)]
    place: Place,
    workspace: usize,
    is_active: bool,
}

#[derive(Serialize)]
struct WorkspaceReport<'a> {
    number: usize,
    screen: Option<&'a str>,
    /// Column and row of the cell that one sees there, or would.
    cell: [usize; 2],
    is_shown: bool,
    windows: usize,
}

#[derive(Serialize)]
struct WindowReport<'a> {
    id: u32,
    /// What Windows calls it.
    handle: isize,
    app_id: &'a str,
    class: &'a str,
    title: String,
    /// `None` in the scratchpad.
    workspace: Option<usize>,
    cell: [usize; 2],
    /// Where it belongs while its cell is shown.
    #[serde(flatten)]
    place: Place,
    is_visible: bool,
    is_focused: bool,
    is_floating: bool,
    /// Whether it gets all keys while it has the focus.
    has_all_keys: bool,
    /// Whether it only floats because there is not enough room for it as a tile.
    is_out_of_room: bool,
    fullscreen: Option<&'static str>,
}

impl From<Rect> for Place {
    fn from(rect: Rect) -> Self {
        let [x, y, width, height] = [rect.x, rect.y, rect.w, rect.h].map(f64::round);
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl<O: Os> Manager<O> {
    /// As one line of JSON.
    pub fn report(&self) -> Result<String> {
        let report = Report {
            screens: self.report_screens(),
            workspaces: (0..WORKSPACES).map(|i| self.report_workspace(i)).collect(),
            windows: self.report_windows(),
            is_overview: self.shell.is_overview(),
            status: &self.status,
        };
        Ok(serde_json::to_string(&report)?)
    }

    fn report_screens(&self) -> Vec<ScreenReport<'_>> {
        let screens = self.shell.screens().iter().enumerate();
        let screens = screens.map(|(index, screen)| ScreenReport {
            name: &screen.name,
            place: screen.area.into(),
            workspace: screen.workspace + 1,
            is_active: index == self.shell.active_screen(),
        });
        screens.collect()
    }

    fn report_workspace(&self, index: usize) -> WorkspaceReport<'_> {
        let summary = self.shell.workspace(index);
        let screen = self.shell.screens().get(summary.screen);
        let cells = (self.apps.keys()).filter_map(|id| Some(self.shell.window(*id)?.cell()));
        WorkspaceReport {
            number: index + 1,
            screen: screen.map(|screen| screen.name.as_str()),
            cell: self.shell.view(index).position(),
            is_shown: summary.is_shown,
            windows: cells.filter(|cell| cell.workspace == index).count(),
        }
    }

    fn report_windows(&self) -> Vec<WindowReport<'_>> {
        let shell = &self.shell;
        let windows = self.apps.iter().filter_map(|(id, app)| {
            let window = shell.window(*id)?;
            let cell = window.cell();
            Some(WindowReport {
                id: id.number(),
                handle: app.handle.0,
                app_id: &app.names.app_id,
                class: &app.names.class,
                title: self.os.names(app.handle).title,
                workspace: (!shell.is_stowed(*id)).then_some(cell.workspace + 1),
                cell: cell.position(),
                place: shell.contents_in_cell(*id)?.into(),
                is_visible: self.is_seen(*id),
                is_focused: shell.focused() == Some(*id),
                is_floating: window.is_floating(),
                has_all_keys: self.has_all_keys(app.handle),
                is_out_of_room: shell.is_out_of_room(*id),
                fullscreen: shell.fullscreen_kind(*id).map(|kind| match kind {
                    FullscreenKind::Pseudo => "pseudo",
                    FullscreenKind::Real => "real",
                }),
            })
        });
        windows.collect()
    }
}
