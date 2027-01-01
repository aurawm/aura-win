//! Taking hold of a window anywhere on it, with the key for that and a button of the mouse. One
//! button moves it, and the other one resizes it at the closest corner.
//!
//! The program never hears of that click, and neither does the part of Windows that moves
//! windows. So unlike with a title bar it is aura-win that has the window follow the cursor. The
//! shell does with it what it always does with one that is in the hand.

use tracing::info;

use super::errand::{Errand, Goal};
use super::hand::Large;
use super::{Handle, Manager, Os};
use crate::geom::{Rect, Vec2};
use crate::keys::Modifiers;
use crate::layout::Side;
use crate::shell::{Edges, WindowId};

/// A mouse can say a thousand times a second that it has moved. That is how often windows follow
/// at most, in seconds.
const LEAST_PAUSE: f64 = 0.007;

/// What somebody has taken hold of a window for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Carry,
    Resize,
}

/// The arrows that the mouse pointer has while it holds a window, for the ways that this can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrows {
    All,
    Across,
    UpAndDown,
    /// From the top left to the bottom right.
    Falling,
    /// From the bottom left to the top right.
    Rising,
}

impl Arrows {
    /// Nothing if none of the edges can move.
    fn of(edges: Edges) -> Option<Self> {
        match edges {
            [None, None] => None,
            [Some(_), None] => Some(Self::Across),
            [None, Some(_)] => Some(Self::UpAndDown),
            [Some(across), Some(down)] => {
                let is_falling = (across == Side::Left) == (down == Side::Top);
                Some(if is_falling {
                    Self::Falling
                } else {
                    Self::Rising
                })
            }
        }
    }
}

/// What the mouse does for aura-win, and not for programs, while this is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MouseUse {
    pub modifier: Modifiers,
    /// A button takes hold of a window.
    pub drags: bool,
    /// The wheel goes to another screen of the workspace.
    pub scrolls: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Grasp {
    id: WindowId,
    purpose: Purpose,
    /// Where the window was at first, and the cursor.
    frame: Rect,
    start: Vec2,
    /// Where the cursor was when somebody looked last, and when that was.
    at: Vec2,
    looked_at: f64,
}

impl<O: Os> Manager<O> {
    /// What the mouse does with a key. Nothing if programs are to hear of all that, as does a
    /// window that gets all keys.
    pub fn use_of_mouse(&self, gives_all_keys: bool) -> Option<MouseUse> {
        let fills_screen = |window: Handle| {
            let app = self.ids.get(&window).and_then(|id| self.apps.get(id));
            app.is_some_and(|app| app.large == Large::Covering)
        };
        let is_busy = gives_all_keys || self.os.foreground().is_some_and(fills_screen);
        // The overview shows all screens, and there windows can be dragged without a key.
        let is_busy = is_busy || self.shell.is_overview();
        let mouse = MouseUse {
            modifier: self.config.modifier.with(Modifiers::default()),
            drags: self.config.drag_with_modifier,
            scrolls: self.config.scroll_with_modifier,
        };
        ((mouse.drags || mouse.scrolls) && !is_busy).then_some(mouse)
    }

    /// Somebody has taken hold of a window with the cursor at `at`.
    pub fn grasp(&mut self, window: Handle, at: Vec2, purpose: Purpose, now: f64) {
        // Nobody can hold two.
        self.release(now);
        self.now = now;
        let Some(id) = self.ids.get(&window).copied() else {
            return;
        };
        if let Some(look) = self.os.look(window).filter(|look| !look.is_minimised) {
            self.look_at_app(id, look);
        }
        let is_own = self.apps[&id].large == Large::Covering;
        // The overview may have opened since the button went down.
        let is_behind = !self.is_seen(id) || self.shell.is_overview();
        if is_own || self.is_unsettled || is_behind || self.is_in_hand() {
            return;
        }
        let frame = match purpose {
            Purpose::Carry => self.frame_to_carry(id, at),
            Purpose::Resize => self.apps[&id].look.frame,
        };
        match purpose {
            Purpose::Carry => self.shell.begin_drag(id, at, self.clock),
            Purpose::Resize => self.shell.begin_resize(id, at, [None, None]),
        }
        if !self.is_held(id, purpose) {
            return;
        }
        self.grasp = Some(Grasp {
            id,
            purpose,
            frame,
            start: at,
            at,
            looked_at: now,
        });
        self.settle();
        self.wish_for_focus(false);
        self.apply();
    }

    /// Has to be called when somebody may have moved the mouse.
    pub fn pull(&mut self, now: f64) {
        let Some(grasp) = self.grasp else { return };
        if now - grasp.looked_at < LEAST_PAUSE {
            // Soon somebody looks anyway.
            return;
        }
        self.now = now;
        // Whatever else has happened to it, the next look at all windows finds that.
        if let Some(app) = self.apps.get_mut(&grasp.id)
            && let Some(look) = self.os.look(app.handle)
            && !look.is_minimised
        {
            app.look = look;
        }
        self.follow_cursor();
        self.settle();
        self.apply();
    }

    /// Nobody holds the button any more.
    pub fn release(&mut self, now: f64) {
        if self.is_picture_carried() {
            self.now = now;
            self.put_back();
            self.settle();
            return self.apply();
        }
        // Otherwise the next movement of the mouse would take a picture along.
        self.forget_press();
        if self.grasp.is_none() {
            return;
        }
        self.now = now;
        self.follow_cursor();
        self.let_go_of_grasp();
        self.settle();
        self.apply();
    }

    /// Has the shell know where the cursor is now.
    pub(super) fn follow_cursor(&mut self) {
        let Some(grasp) = self.grasp else { return };
        let Grasp { id, purpose, .. } = grasp;
        if !self.is_held(id, purpose) {
            // The window is gone, or a key has done something else with it.
            self.grasp = None;
            return;
        }
        let Some(at) = self.os.cursor() else {
            // The screen is locked. Nobody will hear that the button comes up.
            return self.let_go_of_grasp();
        };
        match purpose {
            Purpose::Carry => self.shell.drag_to(at, self.clock),
            Purpose::Resize => self.shell.resize_to(at),
        }
        let looked_at = self.now;
        self.grasp = Some(Grasp {
            at,
            looked_at,
            ..grasp
        });
    }

    fn let_go_of_grasp(&mut self) {
        let Some(Grasp { id, purpose, .. }) = self.grasp.take() else {
            return;
        };
        if !self.is_held(id, purpose) {
            return;
        }
        match purpose {
            Purpose::Carry => {
                // Late enough that it is not a throw.
                self.clock += 1.0;
                self.shell.end_drag(self.clock);
            }
            Purpose::Resize => self.shell.end_resize(),
        }
        if let Some(app) = self.apps.get_mut(&id) {
            app.errand = Errand::new(app.errand.goal());
            let Rect { x, y, w, h } = app.look.frame;
            let number = id.number();
            info!("window {number} was let go at {x}, {y} with {w} by {h} px");
        }
    }

    /// What the pointer is to look like. Windows sees to that itself unless aura-win holds a window.
    pub(super) fn arrows(&self) -> Option<Arrows> {
        let Grasp { id, purpose, .. } = self.grasp?;
        if !self.is_held(id, purpose) {
            return None;
        }
        match purpose {
            Purpose::Carry => Some(Arrows::All),
            Purpose::Resize => Arrows::of(self.shell.edges_in_hand()),
        }
    }

    fn is_held(&self, id: WindowId, purpose: Purpose) -> bool {
        match purpose {
            Purpose::Carry => self.shell.is_dragging(id),
            Purpose::Resize => self.shell.is_resizing(id),
        }
    }

    /// Where a window is that somebody carries like this.
    pub(super) fn carried_to(&self, id: WindowId) -> Option<Rect> {
        let grasp = (self.grasp).filter(|g| g.id == id && g.purpose == Purpose::Carry)?;
        Some(grasp.frame.translated(grasp.at - grasp.start).round())
    }

    /// Where a window is, or will be in a moment. One that fills the screen becomes as large as
    /// its slot, below the same part of it.
    fn frame_to_carry(&mut self, id: WindowId, at: Vec2) -> Rect {
        let app = &self.apps[&id];
        let frame = app.look.frame;
        if !self.shell.is_fullscreen(id) {
            return match app.errand.goal() {
                Goal::At(goal) if app.errand.is_open(frame) => goal,
                _ => frame,
            };
        }
        self.shell.set_fullscreen(id, None);
        self.settle();
        let size = self.shell.contents(id).unwrap_or(frame).size();
        Rect::from_min_size(at - size.scale(frame.uv_of(at)), size)
    }
}
