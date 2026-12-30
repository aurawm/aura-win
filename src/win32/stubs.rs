//! What Windows leaves of minimised windows while Explorer does not run.
//!
//! It puts them in rows at the bottom of the screen, as small as a title bar, unless a program says
//! that it has a list of all windows. The taskbar of Explorer does so. But only one can, and if
//! aura-win did, Explorer would not get that part back when it starts again. So aura-win only moves
//! them to where Windows has them otherwise. They come back to where they were before all the same.
//! Once aura-win ends there may be nothing else to click, so they are back in their rows then.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ArrangeIconicWindows, GetDesktopWindow, GetShellWindow, IsIconic,
};

use super::curtain::{all_screens, outer_of};
use super::desktop::{move_to, shown_windows};
use crate::geom::{Rect, Vec2, vec2};

/// Where Windows has minimised windows if somebody has a list of them.
const NOWHERE: Vec2 = vec2(-32000.0, -32000.0);

fn has_explorer() -> bool {
    // SAFETY: this only asks for a handle.
    !unsafe { GetShellWindow() }.is_null()
}

/// Goes by what there is now, so somebody has to call this again and again.
pub fn put_away() {
    if has_explorer() {
        return;
    }
    let screens = all_screens();
    let stubs = shown_windows()
        .into_iter()
        .filter(|window| is_stub(*window, screens));
    stubs.for_each(|window| move_to(window, NOWHERE));
}

/// Has Windows put all of them where one sees them, as it does without aura-win.
pub fn put_back() {
    if !has_explorer() {
        // SAFETY: Windows knows this window, and does not wait for those that it moves.
        unsafe { ArrangeIconicWindows(GetDesktopWindow()) };
    }
}

/// Whether it is minimised, and one can see it all the same.
fn is_stub(window: HWND, screens: Rect) -> bool {
    // SAFETY: Windows checks the handle.
    let is_minimised = unsafe { IsIconic(window) != 0 };
    is_minimised && outer_of(window).is_some_and(|outer| outer.overlaps(screens))
}
