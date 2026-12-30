//! What the user sees of all that: a desk with windows and a cursor, as time passes.

mod floating;
mod fullscreen;
mod keys;
mod opening;
mod random;
mod resizing;
mod room;
mod scratchpad;
mod screens;
mod tabs;
mod tiles;
mod view;
mod workspaces;

use super::view::{GRID, SWIPE};
use super::*;
use crate::config::FullscreenKind::{Pseudo, Real};
use crate::layout::Side;
use crate::physics::surface;

const SCREEN: Rect = Rect::new(0.0, 0.0, 1600.0, 900.0);

const FRAME: f64 = 1.0 / 60.0;

/// Whatever corner is closest.
const CORNER: Edges = [None, None];

/// A shell with a hand to move the mouse and a clock.
struct Desk {
    shell: Shell,
    cursor: Vec2,
    now: f64,
}

impl Desk {
    fn new(windows: usize) -> Self {
        Self::configured(&Settings::default(), windows)
    }

    /// Whether the others show where a carried tile would land is up to the user.
    fn with_preview(preview: bool, windows: usize) -> Self {
        let config = Settings {
            drop_preview: preview,
            ..Settings::default()
        };
        Self::configured(&config, windows)
    }

    fn configured(config: &Settings, windows: usize) -> Self {
        let mut shell = Shell::new(config);
        shell.add_screen("A".into(), SCREEN);
        for _ in 0..windows {
            shell.open(shell.active_cell(), None);
        }
        let mut desk = Self {
            shell,
            cursor: Vec2::ZERO,
            now: 100.0,
        };
        desk.wait(2.0);
        desk
    }

    /// The same in the last cell on that side, from which there is no going on.
    fn at_the_end(side: Side, windows: usize) -> Self {
        let mut desk = Self::new(0);
        while desk.shell.look_side(side) {}
        for _ in 0..windows {
            desk.open(None);
        }
        desk.wait(2.0);
        desk
    }

    fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds / FRAME).ceil() as u32 {
            self.now += FRAME;
            self.shell.tick(FRAME, self.now);
        }
    }

    /// Opens a window in front of the user, floating if it comes with a size.
    fn open(&mut self, size: Option<Vec2>) -> WindowId {
        let position = vec2(0.5, 0.5);
        let floating = size.map(|size| Floating {
            size,
            spot: Spot::Share(position),
        });
        self.shell.open(self.shell.active_cell(), floating)
    }

    fn grab(&mut self, id: u32, uv: Vec2) {
        self.cursor = self.slot(id).at(uv);
        self.shell.begin_drag(WindowId(id), self.cursor, self.now);
    }

    fn move_to(&mut self, point: Vec2, seconds: f64) {
        let start = self.cursor;
        let frames = (seconds / FRAME).ceil();
        for frame in 1..=frames as u32 {
            self.cursor = start.lerp(point, f64::from(frame) / frames);
            self.shell.pointer_moved(self.cursor);
            self.shell.drag_to(self.cursor, self.now);
            self.wait(FRAME);
        }
    }

    fn slot(&self, id: u32) -> Rect {
        self.shell.window(WindowId(id)).unwrap().slot()
    }

    fn slots(&self) -> Vec<Rect> {
        self.shell.windows.values().map(|w| w.slot).collect()
    }

    fn tabs(&self, id: u32) -> Vec<u32> {
        let window = self.shell.window(WindowId(id)).unwrap();
        window.tabs().iter().map(|id| id.0).collect()
    }

    /// The windows on screen, tabs behind others left out.
    fn shown(&self) -> Vec<u32> {
        let windows = self.shell.windows.iter();
        let shown = windows.filter(|(_, w)| w.is_visible() && w.closing.is_none());
        shown.map(|(id, _)| id.0).collect()
    }

    /// Where a window can actually be seen.
    fn seen(&self, id: u32) -> Rect {
        self.shell.body(WindowId(id)).unwrap().upright_rect()
    }

    fn assert_at_rest(&self) {
        assert!(!self.shell.is_animating());
        for (id, window) in &self.shell.windows {
            let nodes = self.shell.body(*id).unwrap().nodes();
            assert_eq!(*nodes, surface::flat(window.slot), "{id:?}");
            assert_eq!(self.shell.seen(*id).unwrap(), *nodes, "{id:?}");
            assert_eq!(window.opacity(), 1.0, "{id:?}");
        }
    }
}

const LEFT: Rect = Rect::new(10.0, 10.0, 785.0, 880.0);

const RIGHT: Rect = Rect::new(805.0, 10.0, 785.0, 880.0);

/// Two windows in one slot that fills the screen. The second one is shown.
fn desk_with_tabs() -> Desk {
    let mut desk = Desk::with_preview(true, 2);
    desk.shell.join_side(Side::Left);
    desk.wait(2.0);
    assert_eq!(desk.tabs(1), [1, 2]);
    assert_eq!(desk.shown(), [2]);
    desk
}

const WHOLE: Rect = Rect::new(10.0, 10.0, 1580.0, 880.0);

/// From one cell to the next.
const PITCH: f64 = 1624.0;

/// How far fingers scroll for a px on the screen.
const PULL: f64 = SWIPE / PITCH;

/// Where a window can be seen, however its workspace is looked at.
fn on_screen(desk: &Desk, id: u32) -> Rect {
    let nodes = desk.shell.seen(WindowId(id)).unwrap();
    let (min, max) = (nodes[0], nodes[nodes.len() - 1]);
    Rect::from_min_size(min, max - min)
}
