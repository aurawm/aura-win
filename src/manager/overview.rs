//! All parts of a workspace at once, with pictures of the windows.
//!
//! The windows themselves stay where they are, behind it. Only what will be seen of them later
//! may change meanwhile: a tile that gets another size because somebody has dragged one waits with
//! that size on the screen, behind the overview. Programs do not draw what is on no screen, and
//! their pictures would be black there. Clicks and keys only go to the overview, so it does not
//! matter to the programs that it is there.

use std::collections::BTreeSet;

use anyhow::{Result, ensure};

use super::hand::Large;
use super::os::Handle;
use super::{Manager, Os};
use crate::config::{ACCENT, Color};
use crate::geom::{Rect, Vec2};
use crate::layout::Side;
use crate::shell::{CellId, GRID, Window, WindowId};

/// How far the mouse may move for a click to still be one, in px.
const CLICK: f64 = 8.0;
/// How large the picture of a window is while it is in the hand, compared to before. One is to
/// see where it would go.
const SHRUNK: f64 = 0.6;

/// Something that one can see in the overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// One part of the workspace on a screen, both counted from zero.
    Cell {
        screen: usize,
        number: usize,
    },
    /// The bar above a window.
    Tabs(Handle),
    Window(Handle),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thing {
    pub what: What,
    /// Where one is to see it now.
    pub place: Rect,
    /// Where it is without the overview, seen from the part of the workspace that is shown.
    pub near: Rect,
    /// The screen while it shows the part that this is in, seen the same way. Nothing of it is to
    /// be seen outside of that: its program has not drawn what is on no screen.
    pub within: Rect,
    /// The screen that shows its workspace.
    pub screen: usize,
}

/// Everything there is to see.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Overview {
    /// If not, everything goes to where it is without the overview, and then that is gone.
    pub is_open: bool,
    /// All screens together.
    pub area: Rect,
    /// Back to front.
    pub things: Vec<Thing>,
    /// The part of each screen that one would come back to, or where the window in the hand would
    /// go.
    pub chosen: Vec<What>,
    /// Where a click or the enter key goes.
    pub marked: Option<What>,
    /// The window in the hand, and how far the cursor is from its corner.
    pub carried: Option<(Handle, Vec2)>,
    /// How long things take to get to their place, in seconds.
    pub time: f64,
    /// What the frame around what is marked looks like.
    pub accent: Color,
}

/// What somebody does with the overview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touch {
    /// The mouse is there now.
    Move(Vec2),
    /// The left button goes down or comes up.
    Press(Vec2),
    Release(Vec2),
    /// Goes to the next part on that side.
    Look(Side),
    /// Goes to what is marked.
    Enter,
    /// Goes back.
    Leave,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    at: Vec2,
    window: Option<WindowId>,
    /// If the window is in the hand: from its corner to the cursor, and how large it is.
    grip: Option<(Vec2, Vec2)>,
}

/// How far somebody is with the overview.
#[derive(Debug, Default)]
pub(super) struct Viewing {
    /// Where the mouse is, if nobody has used a key since it has moved.
    pointed: Option<Vec2>,
    press: Option<Press>,
    /// What had the focus before the overview gets it, or was about to.
    before: [Option<Handle>; 2],
    /// What the overview shows.
    shown: Overview,
    /// Tiles in other parts that have got another size meanwhile.
    awake: BTreeSet<WindowId>,
}

impl Viewing {
    /// Whether one sees the overview, as far as anybody has said.
    pub(super) fn is_shown(&self) -> bool {
        self.shown.is_open
    }
}

impl<O: Os> Manager<O> {
    /// Opens it, or goes back. Says whether the cursor should come along.
    pub(super) fn toggle_overview(&mut self) -> Result<bool> {
        if self.shell.is_overview() {
            self.put_back();
            self.shell.toggle_overview();
            return Ok(self.is_cursor_elsewhere());
        }
        ensure!(!self.is_in_hand(), "a window is in the hand");
        ensure!(!self.is_unsettled, "monitors come and go");
        let focused = self.shell.focused().and_then(|id| self.apps.get(&id));
        self.viewing = Viewing {
            before: [self.os.foreground(), focused.map(|app| app.handle)],
            ..Viewing::default()
        };
        self.focus.forget_wish();
        self.shell.toggle_overview();
        Ok(false)
    }

    /// Whether somebody carries the picture of a window.
    pub(super) fn is_picture_carried(&self) -> bool {
        let has_grip = self.viewing.press.is_some_and(|press| press.grip.is_some());
        has_grip && self.shell.is_overview() && self.shell.carried().is_some()
    }

    /// Somebody does something with the overview.
    pub fn touch(&mut self, touch: Touch, now: f64) {
        self.now = now;
        if !self.shell.is_overview() {
            return;
        }
        if let Touch::Move(at) = touch {
            return self.point_in_overview(at);
        }
        match touch {
            Touch::Press(at) => self.press(at),
            Touch::Release(at) => self.let_go_of_picture(at),
            // It is still in the hand, so that is all this can mean.
            _ if self.is_picture_carried() => self.put_back(),
            Touch::Look(side) => {
                self.viewing.pointed = None;
                self.shell.look_side(side);
            }
            Touch::Enter => match self.viewing.pointed {
                Some(at) => self.go_to(at),
                None => self.shell.toggle_overview(),
            },
            Touch::Leave => self.shell.toggle_overview(),
            Touch::Move(_) => {}
        }
        self.settle();
        self.wish_for_focus(false);
        self.apply();
        let is_mouse = matches!(touch, Touch::Release(_));
        let is_gone = !self.shell.is_overview();
        // Otherwise the next movement of the mouse would take the focus somewhere else.
        if is_gone && self.is_cursor_elsewhere() && (!is_mouse || self.config.focus_follows_mouse) {
            self.bring_cursor();
        }
    }

    /// This happens all the time, so it does no more than it has to.
    fn point_in_overview(&mut self, at: Vec2) {
        let marked = self.marked();
        self.viewing.pointed = Some(at);
        self.take_hold(at);
        if self.is_picture_carried() {
            self.shell.drag_to(at, self.clock);
            self.settle();
        } else if self.marked() == marked {
            return;
        }
        self.show_overview();
    }

    fn press(&mut self, at: Vec2) {
        self.put_back();
        self.viewing.pointed = Some(at);
        self.viewing.press = Some(Press {
            at,
            window: self.shell.window_at(at),
            grip: None,
        });
    }

    /// Takes the window along on which the button went down, once it is clear that this is no
    /// click.
    fn take_hold(&mut self, at: Vec2) {
        let Some(press) = self.viewing.press else {
            return;
        };
        let Some(id) = press.window.filter(|_| press.grip.is_none()) else {
            return;
        };
        if (at - press.at).length() <= CLICK {
            return;
        }
        let Some(place) = self.place_in_overview(id) else {
            return;
        };
        let size = place.size() * SHRUNK;
        let hold = size.scale(place.uv_of(press.at));
        self.shell.begin_drag(id, press.at, self.clock);
        self.viewing.press = Some(Press {
            grip: Some((hold, size)),
            ..press
        });
    }

    fn let_go_of_picture(&mut self, at: Vec2) {
        self.viewing.pointed = Some(at);
        self.take_hold(at);
        let is_carried = self.is_picture_carried();
        let press = self.viewing.press.take();
        if is_carried {
            self.shell.drag_to(at, self.clock);
            return self.drop_picture();
        }
        // Not if the button went down before the overview was there, or if the window in the hand
        // is gone.
        if let Some(press) = press.filter(|press| press.grip.is_none()) {
            self.go_to(press.at);
        }
    }

    fn drop_picture(&mut self) {
        // Late enough that it is not a throw.
        self.clock += 1.0;
        self.shell.end_drag(self.clock);
    }

    /// The button may be up by now, and nobody has heard of that.
    pub(super) fn forget_press(&mut self) {
        self.viewing.press = None;
    }

    /// Has the window in the hand go back to where it was.
    pub(super) fn put_back(&mut self) {
        let is_carried = self.is_picture_carried();
        let press = self.viewing.press.take();
        if let Some(press) = press.filter(|_| is_carried) {
            self.shell.drag_to(press.at, self.clock);
            self.drop_picture();
        }
    }

    /// Leaves the overview for whatever is there.
    fn go_to(&mut self, at: Vec2) {
        self.pick(at);
        self.shell.toggle_overview();
    }

    /// From now on this is what somebody works with.
    fn pick(&mut self, at: Vec2) {
        let window = self.shell.window_at(at);
        self.shell.pointer_moved(at);
        self.shell.point_out(at);
        if let Some(id) = window {
            self.shell.focus(id);
        }
    }

    /// Keys are about the window with the focus, and that has to be the one that is marked. The
    /// mouse may have marked another one.
    pub(super) fn pick_marked(&mut self) {
        if !self.shell.is_overview() || self.is_picture_carried() {
            return;
        }
        if let Some(at) = self.viewing.pointed.take() {
            self.pick(at);
            self.settle();
            self.apply();
        }
    }

    /// Leaves it because nobody could use it any more, or because somebody holds a real window.
    pub(super) fn abandon_overview(&mut self) {
        if self.shell.is_overview() {
            self.put_back();
            self.shell.toggle_overview();
            self.settle();
        }
        self.show_overview();
    }

    /// Whoever goes to a window in another way, with the taskbar for example, wants to see it.
    /// One that has just opened may have the focus as well.
    pub(super) fn leave_with_focus(&mut self) {
        let Some(front) = self.os.foreground() else {
            return;
        };
        if self.os.is_overview(front) {
            self.viewing.before = [None; 2];
            return;
        }
        if self.viewing.before.contains(&Some(front)) {
            return;
        }
        self.put_back();
        if let Some(id) = self.ids.get(&front).copied() {
            self.shell.show(id);
        }
        self.focus.accept(front);
        self.shell.toggle_overview();
    }

    // --- what there is to see ----------------------------------------------

    /// Shows what is new, also that it is over.
    pub(super) fn show_overview(&mut self) {
        if !self.shell.is_overview() && !self.viewing.shown.is_open {
            return;
        }
        let overview = self.overview();
        if overview != self.viewing.shown {
            self.viewing.shown = overview.clone();
            self.os.show_overview(overview);
        }
    }

    fn overview(&self) -> Overview {
        let areas = self.shell.screens().iter().map(|screen| screen.area);
        let mut things = self.cells();
        // The one in the hand is in front of all others.
        let mut windows = self.shell.stacking();
        windows.sort_by_key(|id| !self.shell.is_dragging(*id));
        things.extend(windows.into_iter().rev().flat_map(|id| self.pictures(id)));
        Overview {
            is_open: self.shell.is_overview(),
            area: areas.reduce(Rect::around).unwrap_or_default(),
            things,
            chosen: self.chosen(),
            marked: self.marked(),
            carried: self.carried_picture(),
            time: f64::from(self.config.layout.glide_time) / 1000.0,
            accent: self.config.border_focused.unwrap_or(ACCENT),
        }
    }

    fn cells(&self) -> Vec<Thing> {
        let screens = self.shell.screens().iter().enumerate();
        let cells = screens.flat_map(|(screen, shown)| {
            let camera = self.shell.lies_at(shown.workspace);
            let cells = CellId::of(shown.workspace).enumerate();
            cells.map(move |(number, cell)| {
                let near = self.shell.place_of_cell(cell);
                Thing {
                    what: What::Cell { screen, number },
                    place: camera.show_rect(near),
                    near,
                    within: near,
                    screen,
                }
            })
        });
        cells.collect()
    }

    /// A window, and the bar above it.
    fn pictures(&self, id: WindowId) -> impl Iterator<Item = Thing> + use<O> {
        let shown = self.handle_in_overview(id);
        let cell = self.shell.window(id).map(Window::cell);
        let within = cell.map_or(Rect::default(), |cell| self.shell.screen_of_cell(cell));
        let window = shown.and_then(|(handle, screen)| {
            let near = self.shell.contents(id)?;
            let place = self.place_in_overview(id)?;
            Some(Thing {
                what: What::Window(handle),
                place,
                near,
                within,
                screen,
            })
        });
        let tabs = shown.and_then(|(handle, screen)| {
            let is_carried = self.shell.is_dragging(id);
            let near = self.shell.tab_bar(id).filter(|_| !is_carried)?;
            let camera = self.shell.lies_at(cell?.workspace);
            Some(Thing {
                what: What::Tabs(handle),
                place: camera.show_rect(near),
                near,
                within,
                screen,
            })
        });
        tabs.into_iter().chain(window)
    }

    /// With the screen where it is. Nothing for a window on a workspace that no screen shows, or
    /// behind another tab.
    fn handle_in_overview(&self, id: WindowId) -> Option<(Handle, usize)> {
        let app = self.apps.get(&id)?;
        let window = self.shell.window(id).filter(|w| !w.is_covered())?;
        let workspace = window.cell().workspace;
        let mut screens = self.shell.screens().iter();
        let is_there = app.missing.is_none() && app.retreat.is_none();
        let screen = screens.position(|screen| screen.workspace == workspace)?;
        is_there.then_some((app.handle, screen))
    }

    fn place_in_overview(&self, id: WindowId) -> Option<Rect> {
        let grip = self.viewing.press.and_then(|press| press.grip);
        if let Some((hold, size)) = grip.filter(|_| self.shell.is_dragging(id)) {
            return Some(Rect::from_min_size(self.viewing.pointed? - hold, size));
        }
        let camera = self.shell.lies_at(self.shell.window(id)?.cell().workspace);
        Some(camera.show_rect(self.shell.contents(id)?))
    }

    fn carried_picture(&self) -> Option<(Handle, Vec2)> {
        let (hold, _) = self.viewing.press?.grip?;
        let id = self.shell.carried().filter(|_| self.is_picture_carried())?;
        Some((self.apps.get(&id)?.handle, hold))
    }

    fn chosen(&self) -> Vec<What> {
        let at = self.viewing.pointed.filter(|_| self.is_picture_carried());
        if let Some(cell) = at.and_then(|at| self.shell.cell_at(at)) {
            return self.what_cell(cell).into_iter().collect();
        }
        let screens = self.shell.screens().iter();
        let cells = screens.map(|screen| self.shell.view(screen.workspace));
        cells.filter_map(|cell| self.what_cell(cell)).collect()
    }

    fn marked(&self) -> Option<What> {
        if !self.shell.is_overview() || self.is_picture_carried() {
            return None;
        }
        let (window, cell) = match self.viewing.pointed {
            Some(at) => (self.shell.window_at(at), self.shell.cell_at(at)?),
            None => (self.shell.focused(), self.shell.active_cell()),
        };
        let handle = window.and_then(|id| self.handle_in_overview(id));
        let window = handle.map(|(handle, _)| What::Window(handle));
        window.or_else(|| self.what_cell(cell))
    }

    fn what_cell(&self, cell: CellId) -> Option<What> {
        let mut screens = self.shell.screens().iter();
        let screen = screens.position(|screen| screen.workspace == cell.workspace)?;
        let [column, row] = cell.position();
        let number = (row - 1) * GRID + column - 1;
        Some(What::Cell { screen, number })
    }

    /// Finds the tiles whose size is not right for where one sees them.
    pub(super) fn wake_tiles(&mut self) {
        if !self.shell.is_overview() {
            return;
        }
        let is_wrong = |id: &WindowId| {
            let place = self.place_in_own_part(*id);
            place.is_some_and(|place| place.size() != self.apps[id].look.frame.size())
        };
        let others = self.apps.keys().copied().filter(|id| !self.is_seen(*id));
        let wrong: Vec<_> = others.filter(is_wrong).collect();
        self.viewing.awake.extend(wrong);
    }

    /// Where a tile waits while one can only see its picture. Windows only has a program draw what
    /// is on a screen, so one with another size is there, behind the overview.
    pub(super) fn waiting_place(&self, id: WindowId) -> Option<Rect> {
        let is_awake = self.shell.is_overview() && self.viewing.awake.contains(&id);
        self.place_in_own_part(id).filter(|_| is_awake)
    }

    /// Where a tile is once somebody goes to its part of the workspace. Other windows stay as
    /// large as they are.
    fn place_in_own_part(&self, id: WindowId) -> Option<Rect> {
        let (app, window) = (self.apps.get(&id)?, self.shell.window(id)?);
        let is_tile = !window.is_floating() && !self.shell.is_fullscreen(id);
        let is_usual = app.large == Large::No && !app.look.is_maximised;
        let place = self.shell.contents_in_cell(id)?.round();
        (window.is_visible() && is_tile && is_usual).then_some(place)
    }
}
