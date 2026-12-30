//! A window of aura-win itself that shows pictures of other windows.
//!
//! The graphics card moves and stretches them, and the programs do not notice.

use tracing::warn;
use windows_sys::Win32::Foundation::{HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetPropW,
    SetWindowPos, WS_EX_TOPMOST,
};

use super::desktop::{class_of, shown_windows};
use super::{to_pixels, wide};
use crate::geom::Rect;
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
    pub opacity: u8,
}

/// A live picture, for as long as this is there.
pub struct Picture {
    /// Nothing if Windows does not make one.
    id: Option<isize>,
    /// What Windows has been told last, seen from the corner of the curtain.
    shown: Option<Piece>,
}

impl Picture {
    /// It comes in front of all others on the same curtain.
    pub fn new(curtain: HWND, window: Handle) -> Self {
        let mut id = 0;
        // SAFETY: the curtain is ours, and Windows checks the other handle.
        let result = unsafe { DwmRegisterThumbnail(curtain, window.hwnd(), &raw mut id) };
        Self {
            id: (result == 0).then_some(id),
            shown: None,
        }
    }

    /// Whether Windows has made one, and the window is still there.
    pub fn is_alive(&self) -> bool {
        let mut size = SIZE::default();
        // SAFETY: Windows checks the number, and writes to a size that is ours.
        self.id
            .is_some_and(|id| unsafe { DwmQueryThumbnailSourceSize(id, &raw mut size) == 0 })
    }

    /// Says whether that is anything new.
    pub fn show(&mut self, piece: Piece) -> bool {
        let Some(id) = self.id.filter(|_| self.shown != Some(piece)) else {
            return false;
        };
        let how = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
            rcDestination: edges(piece.place),
            opacity: piece.opacity,
            fVisible: 1,
            ..Default::default()
        };
        // SAFETY: the picture is there as long as this, and Windows only reads.
        unsafe { DwmUpdateThumbnailProperties(id, &raw const how) };
        self.shown = Some(piece);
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

#[cfg(test)]
mod tests {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
        WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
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
}
