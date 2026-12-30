//! A picture of a window that does not change any more.
//!
//! It is a live picture on a window of its own that nobody sees, and Windows freezes that one. The
//! compositor does all of it on the graphics card, and neither the program nor this one has to
//! copy anything. Windows only does so for windows that are cloaked, and documents none of it. If
//! a version of Windows does not do it, there are just no stills.

use std::ffi::c_void;
use std::mem::transmute;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::DWMWA_CLOAK;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
    WS_EX_NOREDIRECTIONBITMAP,
};
use windows_sys::core::{BOOL, s, w};

use super::canvas::{OPAQUE, Picture, Piece};
use super::curtain::frame_of;
use super::{panel, to_pixels};
use crate::geom::{Rect, Vec2};
use crate::manager::Handle;

/// What Windows calls this kind of window.
pub const STILL: &str = "aura-win still";
/// The number of what freezes a window for all who show a picture of it.
const FREEZE: u32 = 20;

/// What Windows takes with such a number.
#[repr(C)]
struct Attribute {
    number: u32,
    value: *const c_void,
    size: usize,
}

type Compose = unsafe extern "system" fn(HWND, *const Attribute) -> BOOL;

/// It is not in the list of what programs can count on, so Windows has to be asked for it.
fn compose() -> Option<Compose> {
    static COMPOSE: OnceLock<Option<Compose>> = OnceLock::new();
    // SAFETY: both names end with a zero, this part of Windows never goes away, and the function
    // has had this form since Windows 7.
    let find = || unsafe {
        let library = GetModuleHandleW(w!("user32.dll"));
        let function = GetProcAddress(library, s!("SetWindowCompositionAttribute"))?;
        Some(transmute::<unsafe extern "system" fn() -> isize, Compose>(
            function,
        ))
    };
    *COMPOSE.get_or_init(find)
}

fn set_frozen(window: HWND, is_frozen: bool) -> bool {
    let value = BOOL::from(is_frozen);
    let attribute = Attribute {
        number: FREEZE,
        value: (&raw const value).cast(),
        size: size_of::<BOOL>(),
    };
    // SAFETY: Windows reads as many bytes as the value has.
    compose().is_some_and(|compose| unsafe { compose(window, &raw const attribute) } != 0)
}

/// It takes some milliseconds to make one, and next to nothing to freeze and thaw it. So it is
/// worth keeping.
pub struct Still {
    window: HWND,
    of: Handle,
    /// The live one that can be frozen.
    picture: Option<Picture>,
}

impl Still {
    /// It still changes together with the window. Belongs to the thread that asks for it.
    pub fn new(of: Handle) -> Option<Self> {
        compose()?;
        // Without anything of its own, so that what one can see through stays so.
        let window = panel::new_window(STILL, WS_EX_NOREDIRECTIONBITMAP, Vec2::ZERO);
        if window.is_null() {
            return None;
        }
        panel::set(window, DWMWA_CLOAK, 1);
        let picture = Some(Picture::new(window, of));
        // From here on it goes away with this, whatever happens.
        let mut still = Self {
            window,
            of,
            picture,
        };
        still.fit().then_some(still)
    }

    /// Makes it as large as the window. Says whether that is still there.
    pub fn fit(&mut self) -> bool {
        let picture = self.picture.as_mut().filter(|picture| picture.is_alive());
        let Some((picture, frame)) = picture.zip(frame_of(self.of.hwnd())) else {
            return false;
        };
        let place = Rect::from_min_size(Vec2::ZERO, frame.size());
        let has_changed = picture.show(Piece {
            window: self.of,
            place,
            seen: place,
            opacity: OPAQUE,
        });
        if has_changed {
            let ([x, y, w, h], behind) = (to_pixels(place), std::ptr::null_mut());
            let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW;
            // SAFETY: the window is ours.
            unsafe { SetWindowPos(self.window, behind, x, y, w, h, flags) };
        }
        true
    }

    /// Keeps what the window looks like now. Nobody can rely on that before the picture of the
    /// screen after the next one. Says whether that works.
    pub fn freeze(&mut self) -> bool {
        self.fit() && set_frozen(self.window, true)
    }

    pub fn thaw(&mut self) {
        set_frozen(self.window, false);
    }

    pub fn handle(&self) -> Handle {
        self.window.into()
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        self.picture = None;
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
    }
}
