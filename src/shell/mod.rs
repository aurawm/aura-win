//! Window management: which windows exist, in which cell of which workspace and on which
//! screen, where each one belongs, and which has focus.
//!
//! The shell decides and the simulation moves. Whenever something changes, the
//! shell works out the slot of every window and tells its body to go there;
//! nothing here animates anything. There is no Win32 in here either: windows are just
//! ids, so all of it can be tested without touching a desktop.

use std::collections::BTreeMap;

use crate::config::FullscreenKind;
use crate::geom::{Rect, Vec2, gently, vec2};
use crate::layout::{self, Tree};
use crate::physics::surface::Nodes;
use crate::physics::{Body, Impact, Params, Travel, World};

mod arrange;
mod drag;
mod focus;
mod frame;
mod layers;
mod open;
mod rearrange;
mod resize;
mod room;
mod scratchpad;
mod screens;
#[cfg(test)]
mod tests;
mod trail;
mod view;
mod workspaces;

use drag::Drag;
pub use resize::Edges;
use resize::Resize;
use room::Need;
use trail::Trail;
pub use view::{CELLS, Camera, CellId, GRID};
use view::{Cells, SCRATCHPAD, Scroll};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u32);

impl WindowId {
    /// What programs call it.
    pub fn number(self) -> u32 {
        self.0
    }
}

/// The outline that marks where a carried window will land. It is a body like
/// any window, so it moves like one.
pub const LANDING_SPOT: WindowId = WindowId(0);

/// Size a window opens from and closes to, relative to its slot.
const POP_SCALE: f64 = 0.82;
/// How long a new window takes to appear, and a closed one to disappear, in seconds.
const OPENING_TIME: f64 = 0.12;
const CLOSING_TIME: f64 = 0.16;
/// A window that is lifted higher than this is in the air. By the second one, there is all
/// to see of the tab behind it.
const AIRBORNE: f64 = 0.02;
const IN_SIGHT: f64 = 0.2;
/// How far a key moves a floating window or an edge, in px, when it is pressed, and each
/// time it repeats because it is held.
pub const KEY_STEP: f64 = 48.0;
pub const HELD_STEP: f64 = 16.0;

/// What the user can change about the arrangement. In px.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub gap: f64,
    pub margin: f64,
    /// Around each window, inside its slot.
    pub border: f64,
    /// Above windows that share a slot.
    pub tab_height: f64,
    /// Whether the other tiles show where a carried one would land.
    pub drop_preview: bool,
    /// Whether a tile that rests over the middle of another one is to share its slot.
    pub rest_shares: bool,
    pub physics: Params,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            gap: 10.0,
            margin: 10.0,
            border: 2.0,
            tab_height: 26.0,
            drop_preview: false,
            rest_shares: true,
            physics: Params::default(),
        }
    }
}

/// How a window that is not a tile opens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floating {
    /// Border included.
    pub size: Vec2,
    pub spot: Spot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// How much of the space it leaves is to the left of it and above it, from 0 to 1.
    Share(Vec2),
    /// In front of the middle of the window it belongs to.
    Over(WindowId),
}

impl Spot {
    pub const MIDDLE: Self = Self::Share(vec2(0.5, 0.5));
}

#[derive(Debug)]
pub struct Window {
    cell: CellId,
    /// Outer rectangle, border included, as if its cell had the screen to itself. `None`
    /// while tiled.
    floating: Option<Rect>,
    /// Where it was floating before it became a tile, relative to the screen.
    floated: Option<Rect>,
    /// Whether it goes back to the scratchpad with the others from there.
    from_scratchpad: bool,
    /// Where it was floating before it had to fit on a screen of another size.
    before: Option<Before>,
    need: Need,
    slot: Rect,
    /// Everything in its slot in the order of the tabs, including the window
    /// itself and [`LANDING_SPOT`]. Empty if it has the slot to itself.
    tabs: Vec<WindowId>,
    /// Whether another tab is shown in its place.
    covered: bool,
    /// Whether it is about to cover the tab that was shown before.
    arriving: bool,
    visible: bool,
    /// Whether it can still be seen on its way to a workspace that is not on screen.
    leaving: bool,
    /// Seconds since the window was opened, for as long as it is still appearing.
    opening: Option<f64>,
    /// Seconds since the window was closed.
    closing: Option<f64>,
}

impl Window {
    /// Where the window belongs, border included, relative to a screen that shows the cell
    /// its workspace looks at. Input goes by this and not by the current position of the
    /// body.
    pub fn slot(&self) -> Rect {
        self.slot
    }

    pub fn cell(&self) -> CellId {
        self.cell
    }

    pub fn is_floating(&self) -> bool {
        self.floating.is_some()
    }

    /// Where it floats while its cell is shown.
    pub fn floating(&self) -> Option<Rect> {
        self.floating
    }

    /// Whether the window belongs on a screen as it is now, and is not a tab behind
    /// another one.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Everything that shares its slot, in order. Empty if nothing does.
    pub fn tabs(&self) -> &[WindowId] {
        &self.tabs
    }

    /// Whether another tab is shown in its place.
    pub fn is_covered(&self) -> bool {
        self.covered
    }

    pub fn opacity(&self) -> f64 {
        presence(self.opening, self.closing)
    }

    /// Takes a floating window from a screen that covered `from` to the same spot on
    /// `screen`, and all of it into view if the sizes differ. On a screen of the size it
    /// came from it is back where it was, unless somebody has moved it since.
    fn take_over(&mut self, screen: &Screen, from: Rect) {
        let Some(rect) = &mut self.floating else {
            return;
        };
        let (corner, size) = (screen.area.min(), screen.area.size());
        let position = rect.min() - from.min();
        if from.size() == size {
            *rect = Rect::from_min_size(corner + position, rect.size());
            return;
        }
        let is_there = |before: &Before| (before.moved_to - position).length() < 1.0;
        let before = self.before.take().filter(is_there).unwrap_or(Before {
            position,
            screen: from.size(),
            moved_to: position,
        });
        *rect = Rect::from_min_size(corner + before.position, rect.size());
        if before.screen != size {
            *rect = rect.moved_inside(screen.usable);
            self.before = Some(Before {
                moved_to: rect.min() - corner,
                ..before
            });
        }
    }
}

/// Opacity of something that was opened or closed so many seconds ago.
pub fn presence(opening: Option<f64>, closing: Option<f64>) -> f64 {
    let shown = opening.map_or(1.0, |age| gently(age / OPENING_TIME));
    shown * closing.map_or(1.0, |age| gently(1.0 - age / CLOSING_TIME))
}

/// Lets `dt` seconds pass for something that is opening or closing. Returns whether it is
/// gone now.
pub fn grow_older(opening: &mut Option<f64>, closing: &mut Option<f64>, dt: f64) -> bool {
    for age in [&mut *opening, &mut *closing] {
        *age = age.map(|age| age + dt);
    }
    opening.take_if(|age| *age >= OPENING_TIME);
    closing.is_some_and(|age| age >= CLOSING_TIME)
}

/// Positions are relative to the top left corner of the screen.
#[derive(Debug)]
struct Before {
    position: Vec2,
    /// The size of the screen it was on.
    screen: Vec2,
    /// Where it was put instead. If it is not there any more, somebody has moved it.
    moved_to: Vec2,
}

/// A part of a workspace that is as large as the screen.
#[derive(Debug, Default)]
struct Cell {
    tree: Tree<WindowId>,
    /// Least to most recently focused.
    focus: Vec<WindowId>,
    fullscreen: Option<Fullscreen>,
}

#[derive(Debug)]
struct Workspace {
    /// The cell it shows.
    view: CellId,
    /// What it looks at on the way there, in cells to the right and down.
    look: [Travel; 2],
    /// The screen it is on, or was on last.
    screen: usize,
    /// The screen it had to leave, for when that one comes back.
    home: Option<Home>,
}

impl Workspace {
    fn new(index: usize) -> Self {
        let view = CellId::middle_of(index);
        let place = view.place();
        Self {
            view,
            look: [place.x, place.y].map(Travel::at),
            screen: 0,
            home: None,
        }
    }
}

/// The window that covers the others of its cell.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fullscreen {
    id: WindowId,
    kind: FullscreenKind,
    /// Whether the user wants it to be that large.
    by_user: bool,
    /// Whether the program has asked for it, and shows something else than usual
    /// for as long as it lasts.
    by_program: bool,
}

impl Cell {
    /// Which window of a slot is shown: the one that had focus last.
    fn shown(&self, tabs: &[WindowId]) -> WindowId {
        let last = self.focus.iter().rev().find(|id| tabs.contains(id));
        *last.unwrap_or(&tabs[0])
    }

    /// Makes `id` the focused window, and with it the shown one of its slot.
    fn promote(&mut self, id: WindowId) {
        self.focus.retain(|other| *other != id);
        self.focus.push(id);
        if let Some(fullscreen) = &mut self.fullscreen
            && fullscreen.id != id
            && self.tree.tabs(id).contains(&fullscreen.id)
        {
            *fullscreen = Fullscreen {
                id,
                kind: fullscreen.kind,
                by_user: true,
                by_program: false,
            };
        }
    }
}

#[derive(Debug)]
struct Home {
    screen: String,
    /// Whether that screen was showing the workspace.
    shown: bool,
}

/// What a workspace looks like from the outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// The screen it is on, or was on last.
    pub screen: usize,
    pub is_shown: bool,
    pub is_empty: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    /// The whole screen in the global coordinate space.
    pub area: Rect,
    /// The part that is not reserved by bars.
    pub usable: Rect,
    /// The workspace it shows.
    pub workspace: usize,
}

impl Screen {
    /// Where the cursor is if it cannot get to `point` because the screen ends before.
    pub fn closest(&self, point: Vec2) -> Vec2 {
        let (min, max) = (self.area.min(), self.area.max());
        vec2(
            point.x.clamp(min.x, max.x - 1.0),
            point.y.clamp(min.y, max.y - 1.0),
        )
    }
}

/// What has happened in a step of time.
#[derive(Debug)]
pub struct Outcome {
    /// Windows whose closing animation is over. They no longer exist.
    pub closed: Vec<WindowId>,
    /// What has hit its slot or the edge of the screen where it can be seen.
    pub impacts: Vec<Impact>,
}

#[derive(Debug)]
pub struct Shell {
    windows: BTreeMap<WindowId, Window>,
    /// Back to front.
    stack: Vec<WindowId>,
    cells: Cells,
    /// The last one is the scratchpad.
    workspaces: Vec<Workspace>,
    screens: Vec<Screen>,
    active_screen: usize,
    /// The workspace the user was on before this one.
    last_workspace: Option<usize>,
    /// Where the pointer is, once somebody has moved it.
    pointer: Option<Vec2>,
    /// What the last screen covered, for as long as there is none.
    dark: Rect,
    /// What the last screen that went away was showing.
    last_shown: usize,
    world: World<WindowId>,
    drag: Option<Drag>,
    resize: Option<Resize>,
    scroll: Option<Scroll>,
    /// Whether all cells of the workspaces on screen are to be seen at once.
    is_overview: bool,
    /// How far that is, from 0 to 1.
    zoom: Travel,
    gap: f64,
    margin: f64,
    border: f64,
    tab_height: f64,
    drop_preview: bool,
    rest_shares: bool,
    last_id: u32,
}

impl Shell {
    pub fn new(settings: &Settings) -> Self {
        let mut shell = Self {
            windows: BTreeMap::new(),
            stack: Vec::new(),
            cells: Cells::new(),
            workspaces: (0..=SCRATCHPAD).map(Workspace::new).collect(),
            screens: Vec::new(),
            active_screen: 0,
            last_workspace: None,
            pointer: None,
            dark: Rect::new(0.0, 0.0, 1280.0, 720.0),
            last_shown: 0,
            world: World::new(settings.physics.clone()),
            drag: None,
            resize: None,
            scroll: None,
            is_overview: false,
            zoom: Travel::at(0.0),
            gap: settings.gap,
            margin: settings.margin,
            border: settings.border,
            tab_height: settings.tab_height,
            drop_preview: settings.drop_preview,
            rest_shares: settings.rest_shares,
            last_id: LANDING_SPOT.0,
        };
        shell.tell_tab_height();
        shell
    }

    fn tell_tab_height(&mut self) {
        for cell in self.cells.iter_mut() {
            cell.tree.set_tab_height(self.tab_height);
        }
    }

    pub fn reconfigure(&mut self, settings: &Settings) {
        self.gap = settings.gap;
        self.margin = settings.margin;
        self.border = settings.border;
        self.tab_height = settings.tab_height;
        self.drop_preview = settings.drop_preview;
        self.rest_shares = settings.rest_shares;
        self.tell_tab_height();
        self.world.set_params(settings.physics.clone());
        self.arrange();
    }

    // --- what is on screen -------------------------------------------------

    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id)
    }

    /// A window that is known to exist, because it was just looked at or has the focus.
    fn known(&mut self, id: WindowId) -> &mut Window {
        self.windows.get_mut(&id).expect("the window exists")
    }

    pub fn body(&self, id: WindowId) -> Option<&Body> {
        self.world.body(id)
    }

    /// The shape in which a window can be seen right now, and where on the screens.
    pub fn seen(&self, id: WindowId) -> Option<Nodes> {
        let (nodes, camera) = (self.world.seen(id)?, self.camera_of(id));
        Some(match camera.is_plain() {
            true => nodes,
            false => nodes.map(|node| camera.show(node)),
        })
    }

    pub fn is_animating(&self) -> bool {
        self.world.is_awake()
            || self.drag.is_some()
            || self.zoom.is_moving()
            || (self.workspaces.iter()).any(|w| w.look.iter().any(Travel::is_moving))
            || (self.windows.values()).any(|w| w.opening.is_some() || w.closing.is_some())
    }

    /// Whether a hand can take hold of a window. A program that asks for it may be late,
    /// and nobody would know what became of a window that has left the screen.
    fn is_at_hand(&self, id: WindowId) -> bool {
        (self.windows.get(&id)).is_some_and(|w| w.closing.is_none() && self.is_in_reach(w.cell))
    }

    /// Whether there is one window that moves, and only one.
    pub fn is_one_moving(&self) -> bool {
        let bodies = self.windows.keys().filter_map(|id| self.world.body(*id));
        bodies.filter(|body| body.is_awake()).count() == 1
    }

    fn fullscreen(&self, id: WindowId) -> Option<Fullscreen> {
        let window = self.windows.get(&id)?;
        let fullscreen = self.cells[window.cell].fullscreen;
        fullscreen.filter(|fullscreen| fullscreen.id == id)
    }

    pub fn fullscreen_kind(&self, id: WindowId) -> Option<FullscreenKind> {
        self.fullscreen(id).map(|fullscreen| fullscreen.kind)
    }

    /// Whether it is fullscreen in one way or another.
    pub fn is_fullscreen(&self, id: WindowId) -> bool {
        self.fullscreen(id).is_some()
    }

    /// Whether a window has a whole screen to itself, without a border or tabs.
    pub fn covers_screen(&self, id: WindowId) -> bool {
        self.fullscreen_kind(id) == Some(FullscreenKind::Real)
    }

    /// Whether the program should know that its window is fullscreen. If only the
    /// user has made it larger it goes on as usual, with all of its controls.
    pub fn is_fullscreen_to_program(&self, id: WindowId) -> bool {
        self.covers_screen(id) || self.fullscreen(id).is_some_and(|f| f.by_program)
    }

    /// The window that covers a whole screen, if any.
    pub fn covering(&self, screen: usize) -> Option<WindowId> {
        let screen = self.screens.get(screen).filter(|_| !self.is_overview)?;
        let fullscreen = self.cells[self.view(screen.workspace)].fullscreen?;
        (fullscreen.kind == FullscreenKind::Real).then_some(fullscreen.id)
    }

    /// The screen whose workspace a window is on.
    pub fn screen_of(&self, id: WindowId) -> Option<usize> {
        let window = self.windows.get(&id)?;
        Some(self.workspaces[window.cell.workspace].screen)
    }

    /// Whether a window is in the hand, or still on its way down from there.
    pub fn is_airborne(&self, id: WindowId) -> bool {
        self.world
            .body(id)
            .is_some_and(|body| body.lift() > AIRBORNE)
    }

    /// Whether any window is, so that it may hit something soon.
    pub fn is_any_airborne(&self) -> bool {
        self.windows.keys().any(|id| self.is_airborne(*id))
    }

    /// Whether a window belongs in front of the tiles.
    pub fn is_raised(&self, id: WindowId) -> bool {
        let floats = |w: &Window| w.is_floating() || w.closing.is_some();
        self.windows.get(&id).is_some_and(floats) || self.is_fullscreen(id)
    }

    /// Windows from front to back: first whatever is up in the air, then
    /// floating and fullscreen windows, then tiles.
    pub fn stacking(&self) -> Vec<WindowId> {
        let layer = |id: WindowId| match () {
            _ if self.is_airborne(id) => 0,
            _ if self.is_raised(id) => 1,
            _ => 2,
        };
        let mut order: Vec<_> = self.stack.iter().rev().copied().collect();
        order.sort_by_key(|id| layer(*id));
        order
    }

    /// The tab to draw behind a window that does not cover its slot at the
    /// moment: the one that was shown before, or will be once it is gone.
    pub fn tab_behind(&self, id: WindowId) -> Option<WindowId> {
        let window = self.windows.get(&id)?;
        if window.covered || !(window.arriving || self.is_dragging(id)) {
            return None;
        }
        let focus = &self.cells[window.cell].focus;
        (focus.iter().rev())
            .find(|other| **other != id && window.tabs.contains(other))
            .copied()
    }

    /// How much there is to see of the tab behind a window, from 0 to 1. One can look through
    /// a window in the air at what else is in its slot, but not through a tile. If that tab
    /// did not fade meanwhile, the window would get brighter all at once when it lands.
    pub fn opacity_behind(&self, id: WindowId) -> f64 {
        match self.world.body(id) {
            Some(body) if self.is_dragging(id) || self.is_airborne(id) => {
                gently((body.lift() - AIRBORNE) / (IN_SIGHT - AIRBORNE))
            }
            _ => 1.0,
        }
    }

    /// Whether the layout shows that the window in the hand would become a tab.
    pub fn is_landing_among_tabs(&self) -> bool {
        self.offered().is_some()
    }

    /// The window in the hand.
    pub fn carried(&self) -> Option<WindowId> {
        self.drag.as_ref().map(|drag| drag.id)
    }

    /// The window whose tab is at `point`. In the overview tabs are too small for that.
    pub fn tab_at(&self, point: Vec2) -> Option<WindowId> {
        let id = self.window_at(point).filter(|_| !self.is_overview)?;
        let window = &self.windows[&id];
        let height = self.tab_height(id);
        let is_above = point.y < window.slot.y + self.border + height;
        if height == 0.0 || !is_above || self.covers_screen(id) {
            return None;
        }
        let index = layout::tab_index(window.slot, window.tabs.len(), point.x);
        Some(window.tabs[index]).filter(|id| *id != LANDING_SPOT)
    }

    /// The topmost window at `point`, going by where windows belong.
    pub fn window_at(&self, point: Vec2) -> Option<WindowId> {
        let screen = self.screen_at(point)?;
        let point = (self.lies_at(self.screens[screen].workspace)).find(point);
        self.stacking().into_iter().find(|id| {
            let window = &self.windows[id];
            window.visible
                && window.closing.is_none()
                && window.slot.contains(point)
                && self.workspaces[window.cell.workspace].screen == screen
        })
    }
}
