//! What the manager can see of a desktop, and what it can do there.
//!
//! Nothing here may wait for another program. A program that hangs must not be able to
//! hold up the manager, so every change is only a request, and whoever makes one has to
//! look later whether it has come true.

use anyhow::Result;

use super::bars::Bars;
use super::grasp::Arrows;
use super::overview::Overview;
use super::slide::{Slide, Way};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::glide::Pace;
use crate::rules::Names;

/// How Windows calls a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Handle(pub isize);

/// The title bar that Windows draws for a window, together with the edges to take hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleBar {
    /// There is none. Its program may draw one, but that is a part of what is in the window.
    #[default]
    None,
    Shown,
    /// There would be one if aura-win had not taken it off.
    TakenOff,
}

/// A window at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    /// Whether the program wants it to be seen.
    pub is_shown: bool,
    /// Whether Windows hides it all the same, for example on another virtual desktop.
    pub is_cloaked: bool,
    pub is_minimised: bool,
    pub is_maximised: bool,
    /// Whether it is in front of all usual windows, whatever has the focus.
    pub is_on_top: bool,
    /// Whether somebody moves or resizes it with the mouse right now.
    pub is_in_hand: bool,
    pub is_child: bool,
    pub is_tool: bool,
    /// Whether it cannot have the focus.
    pub is_inert: bool,
    /// What its program wants it to have, even if aura-win has taken that off.
    pub has_caption: bool,
    pub can_resize: bool,
    /// Whether its user can minimise or maximise it.
    pub has_buttons: bool,
    pub title_bar: TitleBar,
    /// The window it belongs to, such as that of a dialog.
    pub owner: Option<Handle>,
    /// What Windows calls its rectangle. Most windows have invisible edges to take hold of.
    pub outer: Rect,
    /// What one can see of it.
    pub frame: Rect,
}

impl Look {
    /// Whether it has nothing by which its user could move or resize it. Many programs draw
    /// a title bar themselves and tell Windows that they have none, but keep the rest.
    /// Menus never had any of it, and videos and games take all of it off to fill a screen.
    pub fn is_bare(&self) -> bool {
        !self.has_caption && !(self.can_resize && self.has_buttons)
    }

    /// The outer rectangle for which one would see `frame`.
    pub fn outer_for(&self, frame: Rect) -> Rect {
        // While it is maximised or minimised, the edges are not what they usually are.
        if self.is_maximised || self.is_minimised {
            return frame;
        }
        let min = self.outer.min() - self.frame.min();
        let max = self.outer.max() - self.frame.max();
        Rect::from_min_size(frame.min() + min, frame.size() + max - min)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// What Windows calls it as long as it is there. One that was gone in between has another
    /// one.
    pub handle: isize,
    /// The same whenever the monitor comes back.
    pub name: String,
    pub area: Rect,
    /// The part that the taskbar and other bars leave.
    pub usable: Rect,
}

pub trait Os {
    /// Windows that are not part of another one and that their programs want to be seen,
    /// front to back.
    fn windows(&self) -> Vec<Handle>;
    /// Nothing if the window does not exist any more.
    fn look(&self, window: Handle) -> Option<Look>;
    fn names(&self, window: Handle) -> Names;
    fn is_hung(&self, window: Handle) -> bool;
    fn monitors(&self) -> Vec<Monitor>;
    fn foreground(&self) -> Option<Handle>;
    /// Whether this is what one sees behind all windows.
    fn is_desktop(&self, window: Handle) -> bool;
    /// Whether this is a taskbar.
    fn is_bar(&self, window: Handle) -> bool;
    /// Whether this is the one that shows the overview.
    fn is_overview(&self, window: Handle) -> bool;
    fn cursor(&self) -> Option<Vec2>;
    /// The window that the mouse points at, whoever it belongs to. For a bar with tabs, that is
    /// the one below it. Nothing if that is not meant to change anything: somebody holds a button
    /// or has a menu open, or a dialog has to be answered first.
    fn pointed_at(&self) -> Option<Handle>;

    /// Notes down where a window is, so that it can go back there whatever happens. Says
    /// whether aura-win may move it at all.
    fn claim(&mut self, window: Handle, look: &Look) -> bool;
    fn place(&mut self, window: Handle, outer: Rect);
    /// The same for one that Windows has maximised, and that stays so. Its program would insist on
    /// the place that Windows has chosen, so nobody asks it.
    fn place_maximised(&mut self, window: Handle, outer: Rect);
    /// The same as `place`, but one can see how it gets there. The window itself is there before
    /// that, but only hears of it once nobody sees what it does.
    fn glide(&mut self, window: Handle, outer: Rect, pace: Pace);
    /// The same while the view goes to another part of a workspace, or to another workspace. All
    /// windows of a `slide` are to be seen where they are there meanwhile.
    fn slide(&mut self, window: Handle, way: Way, slide: Slide);
    /// Whether the view of a screen is still on its way.
    fn is_sliding(&self, screen: Rect) -> bool;
    /// A screen shows something else than what slides there.
    fn end_slide(&mut self, screen: Rect);
    /// Somebody carries this window now, or none any more. One sees the window itself then, in
    /// front of everything that glides.
    fn hold(&mut self, window: Option<Handle>);
    /// Has the pointer look like this wherever it is, or as programs want it again. Meanwhile no
    /// program hears of the mouse.
    fn show_arrows(&mut self, arrows: Option<Arrows>);
    /// Whether a window has heard of where it was last asked to go.
    fn has_heard(&self, window: Handle) -> bool;
    /// Moves a window as it is, even if it is maximised.
    fn move_to(&mut self, window: Handle, corner: Vec2);
    fn minimise(&mut self, window: Handle);
    /// Has a window that is minimised be as it was before, and one that is maximised be neither.
    fn restore(&mut self, window: Handle);
    fn put_below(&mut self, window: Handle, above: Handle);
    /// Has a window always be on top, or be like any other. It is as before once aura-win ends.
    fn set_on_top(&mut self, window: Handle, is_on_top: bool);
    /// Takes off the title bar and the edges that Windows draws for a window, or puts them back. The
    /// window stays as large as it is. It gets them back in any case once aura-win ends.
    fn set_title_bar(&mut self, window: Handle, is_shown: bool);
    /// Whether one sees the picture of a window on its way. Nobody may put it on top meanwhile,
    /// because one would see the window itself in front of that.
    fn is_on_its_way(&self, window: Handle) -> bool;
    /// Gives the focus to a window, or to the desktop.
    fn give_focus(&mut self, window: Option<Handle>);
    /// Nothing for the usual one. Another colour takes `time` to get there, in seconds.
    fn set_border(&mut self, window: Handle, color: Option<Color>, time: f64);
    /// How opaque a window is, from 0 to 1. Nothing to leave that to its program, as it was before.
    fn set_opacity(&mut self, window: Handle, share: Option<f64>, time: f64);
    /// These are all there are to be. It costs next to nothing to say the same again.
    fn show_bars(&mut self, bars: Bars);
    /// It takes the focus when it opens. What is new since the last time glides to its place.
    fn show_overview(&mut self, overview: Overview);
    /// Whether one sees the overview, also while it goes away. Nobody may put a window on top
    /// meanwhile, because one would see the window itself in front of its picture.
    fn is_overview_there(&self) -> bool;
    fn close(&mut self, window: Handle);
    fn move_cursor(&mut self, to: Vec2);
    fn run(&mut self, command: &str);
    fn lock(&mut self) -> Result<()>;
    /// Until somebody touches a key or the mouse.
    fn switch_screens_off(&mut self) -> Result<()>;
}

/// Whether two rectangles are the same, up to rounding.
pub fn is_same(a: Rect, b: Rect) -> bool {
    const TOLERANCE: f64 = 1.5;
    let is_close = |by: Vec2| by.x.abs() <= TOLERANCE && by.y.abs() <= TOLERANCE;
    is_close(a.min() - b.min()) && is_close(a.max() - b.max())
}

/// Whether nothing is left to see of `area` behind `frame`.
pub fn covers(frame: Rect, area: Rect) -> bool {
    let grown = Rect::from_min_size(frame.min() - vec2(1.5, 1.5), frame.size() + vec2(3.0, 3.0));
    let (min, max) = (grown.min(), grown.max());
    min.x <= area.x && min.y <= area.y && max.x >= area.max().x && max.y >= area.max().y
}
