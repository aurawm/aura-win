//! Makes windows of other programs able to be seen through, and undoes that.
//!
//! Windows only does that for a window with a certain style. It asks the program before it changes a
//! style, and waits for the answer, so every such change has a thread of its own. After that nobody
//! has to wait: how opaque the window is concerns only the compositor.
//!
//! As with its title bar, the window itself carries a note that it did not have that style before. One
//! whose program has chosen the style itself is left alone.

use std::collections::BTreeSet;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetPropW, GetWindowLongPtrW, IsWindow, RemovePropW, SetPropW, SetWindowLongPtrW,
    WS_EX_LAYERED,
};
use windows_sys::core::{PCWSTR, w};

use super::canvas::OPAQUE;
use super::panel::set_opacity;
use crate::manager::Handle;

const NOTE: PCWSTR = w!("aura-win.opacity");

/// The windows that somebody is busy with.
static BUSY: Mutex<BTreeSet<Handle>> = Mutex::new(BTreeSet::new());
/// Whether windows are to go back to how they were.
static IS_OVER: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Nobody can see through it.
    Usual,
    /// Somebody is about to change that.
    Busy,
    /// aura-win says how opaque it is.
    Ready,
    /// Its program does.
    Foreign,
    Gone,
}

pub fn state_of(window: Handle) -> State {
    let hwnd = window.hwnd();
    if busy().contains(&window) {
        return State::Busy;
    }
    // SAFETY: Windows checks the handle.
    if unsafe { IsWindow(hwnd) } == 0 {
        return State::Gone;
    }
    match (has_note(hwnd), style_of(hwnd) & WS_EX_LAYERED != 0) {
        (true, true) => State::Ready,
        (false, true) => State::Foreign,
        // With a note, its program has taken the style away since.
        (_, false) => State::Usual,
    }
}

/// Has a window be one that can be seen through. It is as opaque as before at first.
pub fn prepare(window: Handle) {
    change(window, loosen);
}

/// Has a window be as it was before, if aura-win has changed that.
pub fn put_back(window: Handle) {
    if !is_as_before(window.hwnd()) {
        change(window, restore);
    }
}

/// Whether there is nothing to put back, and nobody is about to change that.
pub fn is_as_before(hwnd: HWND) -> bool {
    !busy().contains(&hwnd.into()) && !has_note(hwnd)
}

/// From now on everything is only put back.
pub fn stop() {
    IS_OVER.store(true, Ordering::SeqCst);
}

fn busy() -> MutexGuard<'static, BTreeSet<Handle>> {
    BUSY.lock().unwrap_or_else(PoisonError::into_inner)
}

fn change(window: Handle, act: fn(HWND)) {
    if !busy().insert(window) {
        return;
    }
    let work = move || {
        act(window.hwnd());
        busy().remove(&window);
    };
    if let Err(err) = thread::Builder::new().name("opacity".into()).spawn(work) {
        busy().remove(&window);
        error!("nobody can change how opaque a window is: {err}");
    }
}

fn has_note(hwnd: HWND) -> bool {
    // SAFETY: Windows checks the handle, and the property is only a number.
    !unsafe { GetPropW(hwnd, NOTE) }.is_null()
}

fn style_of(hwnd: HWND) -> u32 {
    // SAFETY: Windows checks the handle.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

fn set_style(hwnd: HWND, style: u32) {
    // SAFETY: Windows checks the handle, and a style is only a number.
    unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize) };
}

fn forget(hwnd: HWND) {
    // SAFETY: Windows checks the handle. The property is only a number, so there is nothing to free.
    unsafe { RemovePropW(hwnd, NOTE) };
}

fn loosen(hwnd: HWND) {
    let style = style_of(hwnd);
    if IS_OVER.load(Ordering::SeqCst) || style & WS_EX_LAYERED != 0 {
        return;
    }
    // First of all, so that there is no moment at which nobody could undo this.
    // SAFETY: Windows checks the handle, and the property is only a number to it.
    if unsafe { SetPropW(hwnd, NOTE, 1 as _) } == 0 {
        return;
    }
    set_style(hwnd, style | WS_EX_LAYERED);
    if style_of(hwnd) & WS_EX_LAYERED == 0 {
        return forget(hwnd);
    }
    // Until then one does not see it at all.
    set_opacity(hwnd, OPAQUE);
}

fn restore(hwnd: HWND) {
    if !has_note(hwnd) {
        return;
    }
    set_opacity(hwnd, OPAQUE);
    set_style(hwnd, style_of(hwnd) & !WS_EX_LAYERED);
    let all = RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN;
    // SAFETY: Windows checks the handle, and nothing for the other two stands for all of the window.
    unsafe { RedrawWindow(hwnd, null(), null_mut(), all) };
    // Last of all, for the same reason as above.
    forget(hwnd);
}
