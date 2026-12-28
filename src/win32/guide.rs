//! Shows the page that says what all the keys do.
//!
//! It never has the focus, so nobody has to give that back to anybody afterwards. Any key closes
//! it all the same, and that takes no hook: only while the page is open, this asks Windows again
//! and again which keys are down.

use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::{Context, Result};
use tracing::{error, info};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, DT_LEFT, EndPaint, GetDC, GetTextExtentPoint32W, HDC, ReleaseDC,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW,
    HWND_TOPMOST, MA_NOACTIVATE, MSG, PostMessageW, PostThreadMessageW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetTimer, SetWindowPos, WM_APP, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_HOTKEY,
    WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WS_EX_TOPMOST,
};

use super::keyboard::{NOBODYS_KEY, held_modifiers, keys_down};
use super::panel::{self, BACKGROUND, Font, TEXT};
use super::{color_ref, to_pixels};
use crate::config::Color;
use crate::geom::{Rect, Vec2};
use crate::guide::{Entry, Page, arrange};
use crate::keys::{Key, Modifiers};

/// What Windows calls this kind of window.
const CLASS: &str = "aura-win keys";
/// Opens the page, or closes it.
const TOGGLE: u32 = WM_APP + 1;
const CLOSE: u32 = WM_APP + 2;
/// How often to ask which keys are down, in milliseconds. Nobody is faster than this.
const LOOK_EVERY: u32 = 15;
const ESCAPE: i32 = 1;

/// In px, on a screen with the usual scale.
const FONT_SIZE: f64 = 14.0;
/// How many pixels per inch such a screen has, as far as Windows is concerned.
const USUAL_DPI: f64 = 96.0;

/// What to show, and where.
pub struct Contents {
    pub entries: Vec<Entry>,
    /// What bars leave of the screen.
    pub area: Rect,
    /// The colour of the keys and of the border.
    pub accent: Color,
    /// The keys that open and close the page.
    pub own: Vec<(Modifiers, Key)>,
}

/// Tells the thread with the page to open or close it.
pub struct Guide {
    thread: u32,
    contents: Sender<Contents>,
}

impl Guide {
    pub fn new() -> Result<Self> {
        let (contents, new_contents) = channel();
        let work = move || Board::default().work(&new_contents);
        let thread = panel::start("guide", CLASS, Some(procedure), work);
        let thread = thread.context("cannot show the keys")?;
        Ok(Self { thread, contents })
    }

    /// Opens the page, or closes it if it is open.
    pub fn toggle(&self, contents: Contents) {
        let is_there = self.contents.send(contents).is_ok();
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        if !is_there || unsafe { PostThreadMessageW(self.thread, TOGGLE, 0, 0) } == 0 {
            error!("nobody shows the keys any more");
        }
    }
}

/// Everything that it takes to draw the page.
struct Sheet {
    page: Page,
    font: Font,
    accent: Color,
}

thread_local! {
    /// What the window on this thread shows.
    static SHOWN: RefCell<Option<Sheet>> = const { RefCell::new(None) };
}

/// The page, if it is open.
#[derive(Default)]
struct Board {
    window: Option<HWND>,
    /// The keys that were down when somebody looked last.
    down: Vec<Key>,
    own: Vec<(Modifiers, Key)>,
}

impl Board {
    fn work(&mut self, new_contents: &Receiver<Contents>) {
        // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
        unsafe {
            let mut message: MSG = zeroed();
            while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                match message.message {
                    TOGGLE => {
                        let contents = new_contents.try_iter().last();
                        match contents.filter(|_| self.window.is_none()) {
                            Some(contents) => self.open(contents),
                            None => self.close(),
                        }
                    }
                    CLOSE | WM_HOTKEY => self.close(),
                    WM_TIMER => self.look_at_keys(),
                    _ => {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        }
    }

    fn open(&mut self, contents: Contents) {
        let area = contents.area;
        let window = panel::new_window(CLASS, WS_EX_TOPMOST, area.center());
        if window.is_null() {
            return error!("Windows does not open a window for the keys");
        }
        // SAFETY: this only asks for a number.
        let scale = f64::from(unsafe { GetDpiForWindow(window) }) / USUAL_DPI;
        let font = Font::new(FONT_SIZE * scale);
        let page = measure(window, &font, |width_of| {
            arrange(&contents.entries, area.size(), scale, width_of)
        });
        let place = Rect::from_min_size(area.center() - page.size * 0.5, page.size);
        let accent = contents.accent;
        SHOWN.set(Some(Sheet { page, font, accent }));
        panel::set(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
        panel::set(window, DWMWA_BORDER_COLOR, color_ref(accent));
        let [x, y, w, h] = to_pixels(place);
        // SAFETY: this is a window of this thread. The timer goes away with it.
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(window, HWND_TOPMOST, x, y, w, h, flags);
            SetTimer(window, 1, LOOK_EVERY, None);
            // Whoever has the focus would hear this one, and might close something as well.
            // Nobody has it on the desktops of tests, where this would take the key from everybody.
            if !GetForegroundWindow().is_null() {
                RegisterHotKey(null_mut(), ESCAPE, MOD_NOREPEAT, VK_ESCAPE.into());
            }
        }
        info!("the page about the keys is open");
        (self.window, self.down, self.own) = (Some(window), keys_down(), contents.own);
    }

    fn close(&mut self) {
        let Some(window) = self.window.take() else {
            return;
        };
        // SAFETY: both belong to this thread. It does no harm if the key was never registered.
        unsafe {
            UnregisterHotKey(null_mut(), ESCAPE);
            DestroyWindow(window);
        }
        SHOWN.set(None);
        info!("the page about the keys is closed");
    }

    fn look_at_keys(&mut self) {
        let down = keys_down();
        let before = std::mem::replace(&mut self.down, down.clone());
        let pressed: Vec<_> = down.into_iter().filter(|k| !before.contains(k)).collect();
        if is_meant(&pressed, held_modifiers(), &self.own) {
            self.close();
        }
    }
}

/// Whether somebody who presses this wants the page to go away.
fn is_meant(pressed: &[Key], held: Modifiers, own: &[(Modifiers, Key)]) -> bool {
    // These close it by themselves, and would open it again if it was closed by then.
    let is_own = |key: Key| own.contains(&(held, key));
    // Shift, ctrl and alt, also those on one side only, and the Windows keys.
    let is_modifier = |key: Key| matches!(key, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C);
    let counts = |key: Key| !is_modifier(key) && !is_own(key) && key != NOBODYS_KEY;
    pressed.iter().any(|key| counts(*key))
}

/// Calls something with a function that says how wide a text is in this font.
fn measure<T>(window: HWND, font: &Font, then: impl FnOnce(&dyn Fn(&str) -> f64) -> T) -> T {
    // SAFETY: the device context is given back below.
    let dc = unsafe { GetDC(window) };
    let result = font.using(dc, || then(&|text| width_of(dc, text)));
    // SAFETY: as above.
    unsafe { ReleaseDC(window, dc) };
    result
}

fn width_of(dc: HDC, text: &str) -> f64 {
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE { cx: 0, cy: 0 };
    // SAFETY: Windows gets the length of the text, and writes to a structure that is ours.
    let is_known =
        unsafe { GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &raw mut size) } != 0;
    // It does not measure very long ones.
    if is_known {
        size.cx.into()
    } else {
        f64::INFINITY
    }
}

fn draw(dc: HDC, sheet: &Sheet) {
    let whole = Rect::from_min_size(Vec2::ZERO, sheet.page.size);
    panel::fill(dc, whole, BACKGROUND);
    sheet.font.using(dc, || {
        for text in &sheet.page.texts {
            let color = if text.is_keys { sheet.accent } else { TEXT };
            panel::write(dc, &text.text, text.place, color, DT_LEFT);
        }
    });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // SAFETY: Windows fills in the structure, and hears when this is done.
        WM_PAINT => unsafe {
            let mut paint = zeroed();
            let dc = BeginPaint(window, &raw mut paint);
            SHOWN.with_borrow(|sheet| sheet.iter().for_each(|sheet| draw(dc, sheet)));
            EndPaint(window, &raw const paint);
            0
        },
        // The page covers all of it.
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN | WM_DISPLAYCHANGE => {
            // SAFETY: this only takes numbers.
            unsafe { PostMessageW(window, CLOSE, 0, 0) };
            0
        }
        // SAFETY: this passes on what Windows has said.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::geom::vec2;
    use crate::guide::entries;

    const ALT: Modifiers = Modifiers {
        ctrl: false,
        alt: true,
        shift: false,
        logo: false,
    };

    #[test]
    fn any_key_closes_it_but_a_modifier_does_not() {
        let own = [(ALT, 0xBF)];
        let nothing = Modifiers::default();
        assert!(!is_meant(&[], nothing, &own));
        for key in [0x01, 0x41, 0x1B, 0xBF] {
            assert!(is_meant(&[key], nothing, &own), "{key:#x}");
        }
        assert!(is_meant(&[0x12, 0x41], ALT, &own));
        for key in [0x10, 0x11, 0x12, 0xA4, 0x5B, NOBODYS_KEY] {
            assert!(!is_meant(&[key], nothing, &own), "{key:#x}");
        }
        // It would only open again.
        assert!(!is_meant(&[0xBF], ALT, &own));
    }

    /// What the page looks like, from the left to the right and from the top to the bottom.
    fn picture(scale: f64, accent: Color) -> (Vec2, Vec<u32>) {
        let font = Font::new(FONT_SIZE * scale);
        let entries = entries(&Config::default());
        let room = vec2(1920.0, 1040.0) * scale;
        let page = measure(null_mut(), &font, |width_of| {
            arrange(&entries, room, scale, width_of)
        });
        let size = page.size;
        let sheet = Sheet { page, font, accent };
        (size, panel::picture(size, |dc| draw(dc, &sheet)))
    }

    #[test]
    fn one_can_read_the_page() {
        let accent = Color([0x7d, 0xcf, 0xff]);
        let (size, pixels) = picture(1.0, accent);
        let count = |color| pixels.iter().filter(|p| **p == color_ref(color)).count();
        let all = pixels.len();
        assert!(count(BACKGROUND) > all * 3 / 4 && count(BACKGROUND) < all);
        assert!(count(accent) > 100 && count(TEXT) > 100);
        assert_eq!(pixels[0], color_ref(BACKGROUND));
        let (twice, _) = picture(2.0, accent);
        assert!((twice.x / size.x - 2.0).abs() < 0.1 && twice.y == size.y * 2.0);
    }
}
