//! A window of aura-win itself that shows pictures of other windows.
//!
//! The graphics card moves and stretches them, and the programs do not notice.

use tracing::warn;
use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_VISIBLE, DWMWA_CLOAK, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GWL_EXSTYLE, GetWindowLongW, HWND_BOTTOM, HWND_TOPMOST, LWA_ALPHA,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetPropW, SetWindowPos,
    WINDOW_EX_STYLE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOPMOST,
};

use super::desktop::{class_of, shown_windows};
use super::{panel, to_pixels, wide};
use crate::geom::{Rect, Vec2, vec2};
use crate::manager::Handle;

/// Whatever covers a whole screen may be a game, and then the taskbar goes away. Windows has this
/// name for windows that are none.
const NO_GAME: &str = "NonRudeHWND";
pub const OPAQUE: u8 = 255;

/// Whether it is in front of all usual windows.
pub fn is_topmost(window: HWND) -> bool {
    // SAFETY: Windows checks the handle.
    unsafe { GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

/// What there is to be seen of a window, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub window: Handle,
    pub place: Rect,
    /// The part of that place where there is something to be seen of it.
    pub seen: Rect,
    pub opacity: u8,
}

impl Piece {
    fn is_cut(&self) -> bool {
        self.seen != self.place
    }

    /// Which part of the window that is, if the window is so large.
    fn part_of(&self, size: Vec2) -> Rect {
        let corner = |at: Vec2| self.place.uv_of(at).scale(size).round();
        let (min, max) = (corner(self.seen.min()), corner(self.seen.max()));
        Rect::from_min_size(min, max - min)
    }
}

/// A live picture, for as long as this is there.
pub struct Picture {
    window: Handle,
    /// Nothing if Windows does not make one.
    id: Option<isize>,
    /// What Windows has been told last, seen from the corner of the curtain, and which part of the
    /// window that is if it is not all of it.
    shown: Option<(Piece, Option<Rect>)>,
}

impl Picture {
    /// It comes in front of all others on the same curtain.
    pub fn new(curtain: HWND, window: Handle) -> Self {
        let mut id = 0;
        // SAFETY: the curtain is ours, and Windows checks the other handle.
        let result = unsafe { DwmRegisterThumbnail(curtain, window.hwnd(), &raw mut id) };
        Self {
            window,
            id: (result == 0).then_some(id),
            shown: None,
        }
    }

    /// Whether Windows has made one, and the window is still there.
    pub fn is_alive(&self) -> bool {
        self.size().is_some()
    }

    /// How large the window is.
    fn size(&self) -> Option<Vec2> {
        let mut size = SIZE::default();
        // SAFETY: Windows checks the number, and writes to a size that is ours.
        let is_there = |id| unsafe { DwmQueryThumbnailSourceSize(id, &raw mut size) == 0 };
        (self.id.is_some_and(is_there)).then(|| vec2(size.cx.into(), size.cy.into()))
    }

    /// Whether it can show that. Once Windows has been told to show a part of a window, it goes on
    /// with that part, whatever size the window gets.
    fn fits(&self, piece: &Piece) -> bool {
        let is_cut = self.shown.is_some_and(|(_, part)| part.is_some());
        self.window == piece.window && is_cut == piece.is_cut()
    }

    /// Says whether that is anything new.
    pub fn show(&mut self, piece: Piece) -> bool {
        let part = match piece.is_cut() {
            true => self.size().map(|size| piece.part_of(size)),
            false => None,
        };
        let next = Some((piece, part));
        let Some(id) = self.id.filter(|_| self.shown != next) else {
            return false;
        };
        let source = if part.is_some() {
            DWM_TNP_RECTSOURCE
        } else {
            0
        };
        let is_there = piece.seen.area() > 0.0;
        let how = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | source,
            rcDestination: edges(piece.seen),
            rcSource: edges(part.unwrap_or_default()),
            opacity: piece.opacity,
            fVisible: is_there.into(),
            ..Default::default()
        };
        // SAFETY: the picture is there as long as this, and Windows only reads.
        unsafe { DwmUpdateThumbnailProperties(id, &raw const how) };
        self.shown = next;
        true
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: nobody uses it after this.
        self.id.map(|id| unsafe { DwmUnregisterThumbnail(id) });
    }
}

fn edges(place: Rect) -> RECT {
    let [left, top, w, h] = to_pixels(place);
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

/// How many of the old ones can stay as they are if these are the new ones. Windows puts every new
/// picture in front of all others, so those after them have to be new.
fn count_of_same<A, B>(old: &[A], new: &[B], fits: impl Fn(&A, &B) -> bool) -> usize {
    let both = old.iter().zip(new);
    both.take_while(|(old, new)| fits(old, new)).count()
}

/// Shows a window at this place, in front of all usual ones but the one in the hand, and behind all
/// others that are always on top: menus, the taskbar and the like.
pub fn put_in_front(window: HWND, held: Option<Handle>, place: Rect) {
    let no_game = wide(NO_GAME);
    // SAFETY: Windows checks the handle, and the name ends with a zero.
    unsafe { SetPropW(window, no_game.as_ptr(), 1 as _) };
    let class = class_of(window);
    let is_other = |other: &HWND| {
        let is_in_front = is_topmost(*other) || held == Some((*other).into());
        is_in_front && class_of(*other) != class
    };
    let others: Vec<_> = shown_windows().into_iter().filter(is_other).collect();
    put_behind(window, &others, place);
}

/// Shows a window at this place, right behind the last one of these, front to back. Windows does
/// not allow that if that one belongs to a program with more rights, and does nothing at all then.
/// So it comes behind the one before that, or in front of all.
pub fn put_behind(window: HWND, others: &[HWND], place: Rect) {
    let [x, y, w, h] = to_pixels(place);
    let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: Windows checks both handles.
    let put = |after: HWND| unsafe { SetWindowPos(window, after, x, y, w, h, flags) != 0 };
    let is_there = others.iter().rev().any(|other| put(*other)) || put(HWND_TOPMOST);
    if !is_there {
        warn!("Windows does not show a window of aura-win");
    }
}

/// A window with pictures of others, for as long as this is there.
pub struct Canvas {
    window: HWND,
    region: Rect,
    /// Back to front.
    pictures: Vec<Picture>,
}

impl Canvas {
    /// In front of all usual windows, for this part of the screen. Nobody can see it before it gets
    /// an opacity. `kind` has to say that it has layers. Belongs to the thread that asks for it,
    /// which knows this class.
    pub fn new(class: &str, kind: WINDOW_EX_STYLE, region: Rect) -> Option<Self> {
        let window = panel::new_window(class, kind | WS_EX_TOPMOST, region.min());
        if window.is_null() {
            return None;
        }
        // SAFETY: the window is ours.
        unsafe { SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA) };
        put_in_front(window, None, region);
        Some(Self {
            window,
            region,
            pictures: Vec::new(),
        })
    }

    /// For pictures of this part of the screen, but nobody ever sees it, only pictures of it. These
    /// have holes where it has no pictures. Nothing can be drawn on it, so it takes no memory. Its
    /// own picture must not get another size: until the next one, Windows cuts a part of it off.
    pub fn hidden(class: &str, region: Rect) -> Option<Self> {
        let window = panel::new_window(class, WS_EX_NOREDIRECTIONBITMAP, region.min());
        if window.is_null() {
            return None;
        }
        panel::set(window, DWMWA_CLOAK, 1);
        let ([x, y, w, h], flags) = (to_pixels(region), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        // SAFETY: the window is ours.
        unsafe { SetWindowPos(window, HWND_BOTTOM, x, y, w, h, flags) };
        Some(Self {
            window,
            region,
            pictures: Vec::new(),
        })
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Back to front.
    pub fn show(&mut self, scene: &[Piece]) {
        let is_wanted = |picture: &Picture| scene.iter().any(|p| p.window == picture.window);
        self.pictures.retain(is_wanted);
        let count = count_of_same(&self.pictures, scene, Picture::fits);
        // These only go once the new ones are there.
        let _obsolete = self.pictures.split_off(count);
        for (index, piece) in scene.iter().enumerate() {
            if index == self.pictures.len() {
                self.pictures.push(Picture::new(self.window, piece.window));
            }
            let here = |rect: Rect| rect.translated(-self.region.min());
            let (place, seen) = (here(piece.place), here(piece.seen));
            self.pictures[index].show(Piece {
                place,
                seen,
                ..*piece
            });
        }
    }

    pub fn set_opacity(&self, opacity: u8) {
        // SAFETY: the window is ours.
        unsafe { SetLayeredWindowAttributes(self.window, 0, opacity, LWA_ALPHA) };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.pictures.clear();
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WS_EX_NOACTIVATE,
        WS_POPUP,
    };
    use windows_sys::core::w;

    use super::*;

    /// Windows refuses that if the other one belongs to a program with more rights, and then it
    /// does not do anything else either.
    #[test]
    fn a_window_is_shown_even_if_it_must_not_be_behind_another_one() {
        // SAFETY: the windows belong to this thread, and Windows copies the name.
        let new = || unsafe {
            let kind = WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE;
            let (class, name, own) = (w!("Static"), null(), null_mut());
            CreateWindowExW(
                kind,
                class,
                name,
                WS_POPUP,
                0,
                0,
                1,
                1,
                own,
                own,
                own,
                null(),
            )
        };
        let [gone, other, window] = [new(), new(), new()];
        assert!(!window.is_null());
        let place = Rect::new(-50.0, -50.0, 7.0, 9.0);
        // SAFETY: as above.
        unsafe {
            DestroyWindow(gone);
            ShowWindow(other, SW_SHOWNOACTIVATE);
        }
        for behind in [vec![gone], vec![gone, other], vec![]] {
            // SAFETY: as above.
            unsafe { ShowWindow(window, SW_HIDE) };
            put_behind(window, &behind, place);
            // SAFETY: as above.
            let is_visible = unsafe { IsWindowVisible(window) != 0 };
            assert!(is_visible && is_topmost(window), "{behind:?}");
            let all = shown_windows();
            let at = |of: HWND| all.iter().position(|it| *it == of).unwrap();
            assert_eq!(at(window) > at(other), behind.contains(&other));
        }
        // SAFETY: as above.
        unsafe {
            DestroyWindow(other);
            DestroyWindow(window);
        }
    }

    #[test]
    fn pictures_stay_as_long_as_nothing_comes_in_between() {
        let [a, b, c, d] = [1, 2, 3, 4].map(Handle);
        let count = |old: &[Handle], new: &[Handle]| count_of_same(old, new, |a, b| a == b);
        assert_eq!(count(&[a, b, c], &[a, b, c]), 3);
        assert_eq!(count(&[a, b], &[a, b, c]), 2);
        assert_eq!(count(&[a, b, c], &[a, d, b, c]), 1);
        assert_eq!(count(&[a, b, c], &[a, c, b]), 1);
        assert_eq!(count(&[], &[a]), 0);
    }

    #[test]
    fn a_picture_shows_the_part_of_the_window_that_is_seen() {
        let whole = Rect::new(100.0, 50.0, 400.0, 200.0);
        let piece = |seen| Piece {
            window: Handle(1),
            place: whole,
            seen,
            opacity: OPAQUE,
        };
        // A third as large as the window.
        let size = vec2(1200.0, 600.0);
        assert!(!piece(whole).is_cut());
        let right = piece(Rect::new(200.0, 50.0, 300.0, 200.0));
        assert!(right.is_cut());
        assert_eq!(right.part_of(size), Rect::new(300.0, 0.0, 900.0, 600.0));
        let corner = piece(Rect::new(100.0, 50.0, 100.0, 50.0));
        assert_eq!(corner.part_of(size), Rect::new(0.0, 0.0, 300.0, 150.0));
    }

    /// From then on Windows would show the same part of a window of any size.
    #[test]
    fn a_whole_window_gets_another_picture_than_a_part_of_it() {
        let whole = Rect::new(0.0, 0.0, 40.0, 20.0);
        let piece = |seen| Piece {
            window: Handle(1),
            place: whole,
            seen,
            opacity: OPAQUE,
        };
        let part = Rect::new(0.0, 0.0, 10.0, 20.0);
        let picture = |shown| Picture {
            window: Handle(1),
            id: None,
            shown,
        };
        assert!(picture(None).fits(&piece(whole)) && !picture(None).fits(&piece(part)));
        let cut = picture(Some((piece(part), Some(part))));
        assert!(cut.fits(&piece(part)) && !cut.fits(&piece(whole)));
    }
}
