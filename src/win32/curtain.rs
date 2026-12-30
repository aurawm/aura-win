//! A window that shows live pictures of all those behind it.
//!
//! The compositor moves and stretches these pictures, and the programs do not notice. So a window
//! can already be where it belongs, with its program drawing it once at its new size, while one
//! still sees how it gets there. Whoever clicks meets the real windows.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::zeroed;
use std::ptr::null_mut;

use anyhow::{Error, Result, ensure};
use tracing::debug;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWL_EXSTYLE, GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongW,
    GetWindowRect, IsIconic, LWA_ALPHA, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_HIDE, SetLayeredWindowAttributes, ShowWindow, WM_DPICHANGED,
    WM_ERASEBKGND, WM_PAINT, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT,
};

use super::bars::status_bars;
use super::canvas::{OPAQUE, Piece, put_behind, put_in_front};
use super::compositor::{Compositor, Picture, Root, Visual};
use super::desktop::{attribute, is_desktop, shown_windows};
use super::fade::Fade;
use super::swatch::{self, BACKDROP, Swatch, bare_color, main_screen};
use super::{panel, to_rect};
use crate::curve::Curve;
use crate::geom::{Rect, Vec2};
use crate::glide::Glide;
use crate::manager::Handle;

/// What Windows calls this kind of window.
pub const CURTAIN: &str = "aura-win curtain";
/// And what is behind everything on it if there is no desktop.
pub const GROUND: &str = "aura-win ground";
/// How long the curtain takes to vanish, in seconds. What pictures do not show comes back during
/// that: shadows, and what is blurred behind a window.
pub const FADE: f64 = 0.08;
/// So much wider than needed is a curtain on each side, in px. Bars above windows only say later
/// that they come along, and then it is large enough for them.
const MARGIN: f64 = 40.0;

/// How a picture of a window moves, until somebody says something else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub glide: Glide,
    /// The part of the screen outside of which there is nothing to be seen of it, and where the
    /// corner of that is in the workspace. Then the window glides in there, and not on the screen.
    pub view: Option<(Rect, Glide)>,
    /// The same, but in the workspace, so it moves along with the view.
    pub within: Option<Rect>,
    /// What is in front of the live picture.
    pub still: Option<(Handle, Fade)>,
}

impl Moved {
    fn resting(place: Rect) -> Self {
        Self {
            glide: Glide::ended(place, 0.0, 0.0),
            view: None,
            within: None,
            still: None,
        }
    }
}

/// What there is to be seen of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sight {
    window: Handle,
    /// Without the edges that nobody sees.
    moved: Moved,
    /// How large the window itself is, and the still.
    size: Vec2,
    still_size: Vec2,
    opacity: u8,
}

/// Everything in a part of the screen, back to front, as it would be without a curtain. But the
/// windows in `moving` are to be seen there instead. These places are with the edges that nobody
/// sees.
fn scene(curtain: HWND, region: Rect, moving: &BTreeMap<Handle, Moved>) -> Vec<Sight> {
    let all: Vec<_> = behind(curtain).collect();
    let all = all.into_iter().rev().filter_map(|window| {
        let (piece, edges) = piece(window)?;
        let moved = match moving.get(&piece.window) {
            Some(moved) => Moved {
                glide: moved.glide.reshaped(edges[0], edges[1]),
                ..*moved
            },
            None => Moved::resting(Some(piece.place).filter(|place| place.overlaps(region))?),
        };
        let still = moved.still.and_then(|(still, _)| frame_of(still.hwnd()));
        Some(Sight {
            window: piece.window,
            moved,
            size: piece.place.size(),
            still_size: still.unwrap_or(piece.place).size(),
            opacity: piece.opacity,
        })
    });
    all.collect()
}

/// Whether there is a picture of what is behind all windows. Explorer makes that window, and it may
/// not run.
fn has_desktop(curtain: HWND, region: Rect) -> bool {
    let mut desktops = behind(curtain).filter(|window| is_desktop(*window));
    desktops.any(|it| piece(it).is_some_and(|(piece, _)| piece.place.overlaps(region)))
}

/// Front to back.
fn behind(curtain: HWND) -> impl Iterator<Item = HWND> {
    let all = shown_windows().into_iter();
    all.skip_while(move |window| *window != curtain).skip(1)
}

/// What is behind all windows: the desktop, and the bars at the top of the screens.
pub fn backdrop(region: Rect) -> Vec<Piece> {
    let bars = status_bars();
    let is_behind = |window: &HWND| is_desktop(*window) || bars.contains(window);
    let all = shown_windows().into_iter().rev().filter(is_behind);
    all.filter_map(|window| Some(piece(window)?.0))
        .filter(|piece| piece.place.overlaps(region))
        .collect()
}

/// A window where it is, and how far its corners are from those with the edges that nobody sees.
/// Nothing if there is nothing to be seen of it.
fn piece(window: HWND) -> Option<(Piece, [Vec2; 2])> {
    // SAFETY: Windows checks the handle.
    let (kind, is_minimised) = unsafe {
        (
            GetWindowLongW(window, GWL_EXSTYLE) as u32,
            IsIconic(window) != 0,
        )
    };
    let is_hidden = is_minimised || attribute(window, DWMWA_CLOAKED, 0_u32) != 0;
    if is_hidden {
        return None;
    }
    let opacity = opacity_of(window, kind).filter(|opacity| *opacity > 0)?;
    let (outer, place) = (outer_of(window)?, frame_of(window)?);
    let window = window.into();
    let piece = Piece {
        window,
        place,
        seen: place,
        opacity,
    };
    Some((
        piece,
        [place.min() - outer.min(), place.max() - outer.max()],
    ))
}

/// Its picture does not know how opaque a window is. Nothing if there may be nothing to see.
fn opacity_of(window: HWND, kind: u32) -> Option<u8> {
    if kind & WS_EX_LAYERED == 0 {
        return Some(OPAQUE);
    }
    let (mut opacity, mut flags) = (OPAQUE, 0);
    // SAFETY: Windows checks the handle, and writes to numbers that are ours.
    let is_known =
        unsafe { GetLayeredWindowAttributes(window, null_mut(), &raw mut opacity, &raw mut flags) };
    match is_known != 0 {
        true if flags & LWA_ALPHA != 0 => Some(opacity),
        true => Some(OPAQUE),
        // It has either drawn itself with its own transparency, or never drawn anything. Programs
        // have such windows to get messages, and clicks go through them.
        false => (kind & WS_EX_TRANSPARENT == 0).then_some(OPAQUE),
    }
}

/// With the edges that nobody sees.
pub fn outer_of(window: HWND) -> Option<Rect> {
    // SAFETY: Windows checks the handle and only writes to a rectangle that is ours.
    unsafe {
        let mut outer: RECT = zeroed();
        (GetWindowRect(window, &raw mut outer) != 0).then(|| to_rect(outer))
    }
}

pub fn frame_of(window: HWND) -> Option<Rect> {
    let nowhere = RECT::default();
    let frame = to_rect(attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, nowhere));
    (frame.area() > 0.0).then_some(frame)
}

/// What it takes to put pictures on a curtain.
struct Workshop {
    compositor: Compositor,
    curtain: HWND,
    /// Stills that nobody needs any more. They go away at once, and the compositor only hears of it
    /// with its next picture, so these stay until then.
    old: Vec<Shown>,
}

/// A picture that can be seen through.
struct Shown {
    of: Handle,
    /// As large as what it shows. Only then it is just as sharp when it has that size, which is so
    /// at the beginning of the way for a still, and at the end for a live picture.
    size: Vec2,
    visual: Visual,
    _picture: Picture,
}

impl Shown {
    fn new(by: &Workshop, of: Handle, size: Vec2) -> Result<Self> {
        let picture = by.compositor.picture(by.curtain, of.hwnd(), size)?;
        let visual = by.compositor.visual()?;
        visual.add_picture(&picture)?;
        Ok(Self {
            of,
            size,
            visual,
            _picture: picture,
        })
    }

    fn is_of(&self, of: Handle, size: Vec2) -> bool {
        self.of == of && self.size == size
    }

    fn stretch(&mut self, by: &Compositor, glide: &Glide) -> Result<()> {
        let [_, _, w, h] = glide.curves();
        let share = |size: f64| 1.0 / size.max(1.0);
        let (w, h) = (w.times(share(self.size.x)), h.times(share(self.size.y)));
        self.visual.stretch(by, &w, &h)
    }
}

/// The pictures of one window. Everything but those is there so that each of them only has to do
/// one thing: the first one cuts off what is outside of a view, the second one goes with that view
/// and cuts off what is outside of one part of the workspace, and the third one goes with the window.
struct Layer {
    part: Visual,
    view: Visual,
    window: Visual,
    live: Shown,
    /// The live picture that this one has replaced. It is behind that one for as long as it may
    /// take until there is something to be seen of a new one.
    before: Option<Shown>,
    still: Option<Shown>,
    /// What the compositor has been told last.
    seen: Option<Sight>,
}

impl Layer {
    fn new(by: &Workshop, of: Handle, size: Vec2) -> Result<Self> {
        let visual = || by.compositor.visual();
        let (part, view, window) = (visual()?, visual()?, visual()?);
        let live = Shown::new(by, of, size)?;
        part.add(&view)?;
        view.add(&window)?;
        window.add(&live.visual)?;
        Ok(Self {
            part,
            view,
            window,
            live,
            before: None,
            still: None,
            seen: None,
        })
    }

    /// Says whether that is anything new.
    fn show(&mut self, by: &mut Workshop, sight: Sight) -> Result<bool> {
        if self.seen == Some(sight) {
            return Ok(false);
        }
        let last = self.seen.replace(sight).map(|last| last.moved);
        let moved = sight.moved;
        let has_new_pictures = self.take(by, &sight)?;
        let by = &by.compositor;
        if last.is_none_or(|last| last.view != moved.view) {
            self.go_with(by, moved.view)?;
        }
        if last.is_none_or(|last| last.within != moved.within) {
            self.view.cut(moved.within)?;
        }
        let has_turned = last.is_none_or(|last| last.glide != moved.glide);
        if has_turned {
            let [x, y, ..] = moved.glide.curves();
            self.window.place(by, &x, &y)?;
        }
        if has_new_pictures || has_turned {
            let others = [self.before.as_mut(), self.still.as_mut()];
            for shown in [Some(&mut self.live)].into_iter().chain(others).flatten() {
                shown.stretch(by, &moved.glide)?;
            }
        }
        self.fade(by, &sight)?;
        Ok(true)
    }

    fn go_with(&self, by: &Compositor, view: Option<(Rect, Glide)>) -> Result<()> {
        self.part.cut(view.map(|(part, _)| part))?;
        let rest = || Curve::resting(0.0);
        let [x, y] = view.map_or([rest(), rest()], |(_, glide)| {
            let [x, y, ..] = glide.curves();
            // If the view goes to the right, everything goes to the left.
            [x.times(-1.0), y.times(-1.0)]
        });
        self.view.place(by, &x, &y)
    }

    /// Gets the right pictures. Says whether there is a new one.
    fn take(&mut self, by: &mut Workshop, sight: &Sight) -> Result<bool> {
        let is_live = self.live.is_of(sight.window, sight.size);
        let wanted = sight.moved.still.map(|(still, _)| still);
        let is_still = match (&self.still, wanted) {
            (Some(still), Some(wanted)) => still.is_of(wanted, sight.still_size),
            (None, None) => true,
            _ => false,
        };
        if is_live && is_still {
            return Ok(false);
        }
        if !is_live {
            let live = Shown::new(by, sight.window, sight.size)?;
            self.before = Some(std::mem::replace(&mut self.live, live));
        }
        if !is_still {
            let still = wanted.map(|still| Shown::new(by, still, sight.still_size));
            by.old
                .extend(std::mem::replace(&mut self.still, still.transpose()?));
        }
        self.window.clear()?;
        let all = [self.before.as_ref(), Some(&self.live), self.still.as_ref()];
        for shown in all.into_iter().flatten() {
            self.window.add(&shown.visual)?;
        }
        Ok(true)
    }

    fn fade(&self, by: &Compositor, sight: &Sight) -> Result<()> {
        let opacity = f64::from(sight.opacity) / f64::from(OPAQUE);
        let fade = sight.moved.still.map_or(Fade::GONE, |(_, fade)| fade);
        let [front, behind] = fade.curves().map(|curve| curve.times(opacity));
        for live in [Some(&self.live), self.before.as_ref()]
            .into_iter()
            .flatten()
        {
            live.visual.fade(by, &behind)?;
        }
        let still = self.still.as_ref();
        still.map_or(Ok(()), |still| still.visual.fade(by, &front))
    }
}

/// The parts of the screen that a curtain has covered so far, the last one with all others in it,
/// and how many pictures of the screen there have been since then.
#[derive(Debug, Default)]
struct Cover(Vec<(Rect, u32)>);

impl Cover {
    /// Makes sure that this part is covered as well.
    fn grow(&mut self, region: Rect) {
        let whole = self.whole();
        if whole.is_none_or(|whole| whole.around(region) != whole) {
            let region = region.inset(-MARGIN).round();
            let region = whole.map_or(region, |whole| whole.around(region));
            self.0.push((region, 0));
        }
    }

    fn whole(&self) -> Option<Rect> {
        self.0.last().map(|(region, _)| *region)
    }

    /// One more picture has been on the screen.
    fn count(&mut self) {
        self.0.iter_mut().for_each(|(_, age)| *age += 1);
    }

    /// What has been covered for at least so many pictures.
    fn since(&self, least: u32) -> Option<Rect> {
        let mut all = self.0.iter().rev().filter(|(_, age)| *age >= least);
        all.next().map(|(region, _)| *region)
    }
}

/// What is behind all pictures if there is none of the desktop.
struct Ground {
    swatch: Swatch,
    /// Whether the screen really has this colour. There may have been no place to look at.
    is_known: bool,
}

/// It is there all the time, and hidden as long as nothing moves: a window in front of all others
/// costs a game its shortest way to the screen. Where it has no pictures one sees the windows
/// themselves, which are not where their pictures are.
pub struct Curtain {
    // The compositor goes last, once nobody needs it any more.
    layers: BTreeMap<Handle, Layer>,
    /// Counts from the corner of the main screen, as Windows does.
    screens: Visual,
    /// Nobody sees what is on this.
    waiting: Visual,
    /// Counts from the corner of the curtain.
    root: Root,
    workshop: Workshop,
    ground: Option<Ground>,
    /// Back to front.
    order: Vec<Handle>,
    corner: Vec2,
    cover: Cover,
    /// What of that the compositor knows.
    cut: Option<Rect>,
    vanishes_since: Option<f64>,
}

impl Curtain {
    /// Belongs to the thread that asks for it.
    pub fn new() -> Result<Self> {
        let compositor = Compositor::new()?;
        let kind = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        let window = panel::new_window(CURTAIN, kind, Vec2::ZERO);
        ensure!(!window.is_null(), "Windows does not open a window for it");
        // SAFETY: the window is ours.
        unsafe { SetLayeredWindowAttributes(window, 0, OPAQUE, LWA_ALPHA) };
        let make = || {
            let (root, screens) = (compositor.root(window)?, compositor.visual()?);
            let waiting = compositor.visual()?;
            waiting.fade(&compositor, &Curve::resting(0.0))?;
            root.visual.add(&waiting)?;
            root.visual.add(&screens)?;
            Ok((root, screens, waiting))
        };
        let (root, screens, waiting) = make().inspect_err(|_: &Error| destroy(window))?;
        Ok(Self {
            layers: BTreeMap::new(),
            screens,
            waiting,
            root,
            workshop: Workshop {
                compositor,
                curtain: window,
                old: Vec::new(),
            },
            ground: None,
            order: Vec::new(),
            corner: Vec2::ZERO,
            cover: Cover::default(),
            cut: None,
            vanishes_since: None,
        })
    }

    /// Whether anybody could see it.
    pub fn works(&self) -> bool {
        self.workshop.compositor.is_current()
    }

    /// Makes sure that nobody sees the windows themselves in this part of the screen, from the
    /// next [`Self::show`] on. It comes right behind the window that somebody has in their hand:
    /// a picture of that would always be a bit late.
    pub fn cover(&mut self, region: Rect, held: Option<Handle>) {
        if !self.is_open() {
            let screens = all_screens();
            self.corner = screens.min();
            put_in_front(self.workshop.curtain, held, screens);
        }
        self.cover.grow(region);
    }

    /// Goes in front of all windows in `moving`, even if they are always on top. Nobody has to wait
    /// for their programs then. Menus and the like stay in front, if they are in front of those.
    pub fn climb(&mut self, moving: &BTreeSet<Handle>) {
        let Some(region) = self.cover.whole() else {
            return;
        };
        let curtain = self.workshop.curtain;
        // Those in front of the first one that is on its way, if that is in front of the curtain.
        let those_above = || {
            let mut all = shown_windows();
            all.truncate(all.iter().position(|window| *window == curtain)?);
            all.truncate(all.iter().position(|it| moving.contains(&(*it).into()))?);
            Some(all)
        };
        let Some(above) = those_above() else { return };
        put_behind(curtain, &above, all_screens());
        // One has seen the windows themselves there until now. If Windows does not let the curtain
        // in front of them, one sees them jump, and nobody tries forever.
        if those_above().is_none() {
            self.cover = Cover(vec![(region, 0)]);
        }
    }

    /// Gets pictures of all windows in the covered part, and of those in `moving`. Says whether
    /// there is a new one. It may take until the next picture of the screen until there is
    /// something to be seen of that, and each of them may take a different time.
    pub fn prepare(&mut self, moving: &BTreeSet<Handle>) -> Result<bool> {
        let Some(region) = self.cover.whole() else {
            return Ok(false);
        };
        self.lay_ground(region);
        let ground = self
            .ground
            .as_ref()
            .map(|it| (it.swatch.handle(), it.swatch.size));
        let windows = behind(self.workshop.curtain).filter_map(piece);
        let needed = windows.filter_map(|(piece, _)| {
            let is_needed = piece.place.overlaps(region) || moving.contains(&piece.window);
            is_needed.then(|| (piece.window, piece.place.size()))
        });
        let mut is_new = false;
        for (window, size) in ground.into_iter().chain(needed) {
            if self.layers.contains_key(&window) {
                continue;
            }
            // If it has gone this moment, nobody needs it.
            if let Ok(layer) = Layer::new(&self.workshop, window, size) {
                self.waiting.add(&layer.part)?;
                self.layers.insert(window, layer);
                is_new = true;
            }
        }
        if is_new {
            self.workshop.compositor.commit()?;
        }
        Ok(is_new)
    }

    /// Makes sure that nobody can look through it, also where there is no window at all, or only one
    /// of glass.
    fn lay_ground(&mut self, region: Rect) {
        if has_desktop(self.workshop.curtain, region) {
            self.ground = None;
        } else if self.ground.is_none() {
            let color = bare_color();
            debug!("there is no desktop, only {color:?}");
            let swatch = Swatch::new(GROUND, color.unwrap_or(BACKDROP), main_screen());
            let is_known = color.is_some();
            self.ground = swatch.map(|swatch| Ground { swatch, is_known });
        }
    }

    /// Whether there is something that it covers.
    pub fn is_open(&self) -> bool {
        self.cover.whole().is_some()
    }

    /// One more picture has been on the screen.
    pub fn count(&mut self) {
        self.cover.count();
        self.workshop.old.clear();
        self.layers
            .values_mut()
            .for_each(|layer| layer.before = None);
    }

    /// Where nobody sees the windows themselves any more.
    pub fn hides(&self) -> Option<Rect> {
        self.cover.since(2)
    }

    /// Shows everything in the covered part, but the windows in `moving` as they say. All of it can
    /// be seen from the same picture of the screen on. It may vanish since a time.
    pub fn show(
        &mut self,
        moving: &BTreeMap<Handle, Moved>,
        vanishes_since: Option<f64>,
    ) -> Result<()> {
        let Some(region) = self.cover.whole() else {
            return Ok(());
        };
        let ground = self.ground.as_ref().map(|Ground { swatch, .. }| Sight {
            window: swatch.handle(),
            moved: Moved::resting(region),
            size: swatch.size,
            still_size: swatch.size,
            opacity: OPAQUE,
        });
        let windows = scene(self.workshop.curtain, region, moving);
        let mut is_new = self.show_all(ground.into_iter().chain(windows).collect())?;
        if self.cut != Some(region) {
            self.root
                .visual
                .cut(Some(region.translated(-self.corner)))?;
            let [x, y] = [self.corner.x, self.corner.y].map(|at| Curve::resting(-at));
            self.screens.place(&self.workshop.compositor, &x, &y)?;
            (self.cut, is_new) = (Some(region), true);
        }
        if self.vanishes_since != vanishes_since {
            let vanishing = |since| Curve::straight(since, &[(0.0, 1.0), (FADE, 0.0)]);
            let opacity = vanishes_since.map_or(Curve::resting(1.0), vanishing);
            self.root.visual.fade(&self.workshop.compositor, &opacity)?;
            if vanishes_since.is_none() {
                // One could see through it until now.
                self.cover = Cover(vec![(region, 0)]);
            }
            (self.vanishes_since, is_new) = (vanishes_since, true);
        }
        if is_new {
            self.workshop.compositor.commit()?;
        }
        Ok(())
    }

    /// Says whether there is anything new.
    fn show_all(&mut self, scene: Vec<Sight>) -> Result<bool> {
        let (mut order, mut is_new) = (Vec::new(), false);
        let by = &mut self.workshop;
        for sight in scene {
            let window = sight.window;
            let layer = self.layers.remove(&window);
            let shown = layer
                .map_or_else(|| Layer::new(by, window, sight.size), Ok)
                .and_then(|mut layer| Ok((layer.show(by, sight)?, layer)));
            match shown {
                Ok((has_changed, layer)) => {
                    self.layers.insert(window, layer);
                    order.push(window);
                    is_new |= has_changed;
                }
                // It may have gone this moment.
                Err(err) => debug!("there is no picture of window {window:?}: {err:#}"),
            }
        }
        if order != self.order {
            self.waiting.clear()?;
            self.screens.clear()?;
            let layers = order.iter().filter_map(|window| self.layers.get(window));
            for layer in layers {
                self.screens.add(&layer.part)?;
            }
            self.layers.retain(|window, _| order.contains(window));
            (self.order, is_new) = (order, true);
        }
        Ok(is_new)
    }

    /// Nothing moves any more.
    pub fn close(&mut self) -> Result<()> {
        // SAFETY: the window is ours.
        unsafe { ShowWindow(self.workshop.curtain, SW_HIDE) };
        self.waiting.clear()?;
        self.screens.clear()?;
        self.layers.clear();
        self.order.clear();
        // The next time there may be a place to look at.
        self.ground.take_if(|ground| !ground.is_known);
        (self.cover, self.cut, self.vanishes_since) = (Cover::default(), None, None);
        self.root
            .visual
            .fade(&self.workshop.compositor, &Curve::resting(1.0))?;
        self.workshop.compositor.commit()
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        self.layers.clear();
        self.workshop.old.clear();
        destroy(self.workshop.curtain);
    }
}

fn destroy(window: HWND) {
    // SAFETY: the window belongs to this thread, and nobody uses it any more.
    unsafe { DestroyWindow(window) };
}

/// The smallest rectangle with all screens in it.
pub fn all_screens() -> Rect {
    let sides = [
        SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
        SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN,
    ];
    // SAFETY: this only asks for numbers.
    let [x, y, w, h] = sides.map(|side| f64::from(unsafe { GetSystemMetrics(side) }));
    Rect::new(x, y, w, h)
}

pub unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match (message, swatch::color_of(window)) {
        // There is nothing but pictures on it, and its size is right already.
        (WM_ERASEBKGND, _) => 1,
        (WM_DPICHANGED, _) => 0,
        (WM_PAINT, Some(color)) => {
            swatch::paint(window, color);
            0
        }
        _ => panel::answer(window, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_only_hides_what_it_has_covered_for_a_while() {
        let (small, large) = (
            Rect::new(100.0, 100.0, 500.0, 400.0),
            Rect::new(100.0, 100.0, 900.0, 400.0),
        );
        let is_in = |part: Rect, whole: Option<Rect>| whole.is_some_and(|it| it.around(part) == it);
        let mut cover = Cover::default();
        assert_eq!((cover.whole(), cover.since(0)), (None, None));
        cover.grow(small);
        assert!(is_in(small, cover.whole()) && cover.since(1).is_none());
        (0..2).for_each(|_| cover.count());
        assert!(is_in(small, cover.since(2)));
        // The same again changes nothing, and a larger one only hides the old part at first.
        cover.grow(small);
        assert_eq!(cover.since(2), cover.whole());
        cover.grow(large);
        assert!(is_in(large, cover.whole()) && is_in(small, cover.since(2)));
        assert!(!is_in(large, cover.since(2)));
        (0..2).for_each(|_| cover.count());
        assert!(is_in(large, cover.since(2)));
    }
}
