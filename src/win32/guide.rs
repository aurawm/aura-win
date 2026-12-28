//! Shows the page that says what all the keys do.
//!
//! It never has the focus, so nobody has to give that back to anybody afterwards. Any key closes
//! it all the same, and that takes no hook: only while the page is open, this asks Windows again
//! and again which keys are down.

use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use anyhow::{Context, Result, bail};
use tracing::{error, info};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DT_END_ELLIPSIS, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FillRect, GetDC,
    GetTextExtentPoint32W, HDC, HFONT, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    GetMessageW, HWND_TOPMOST, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, MSG, PM_NOREMOVE,
    PeekMessageW, PostMessageW, PostThreadMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetTimer, SetWindowPos, WM_APP, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use super::keyboard::{NOBODYS_KEY, held_modifiers};
use super::{color_ref, to_pixels, wide};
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

const FONT: &str = "Segoe UI";
/// In px, on a screen with the usual scale.
const FONT_SIZE: f64 = 14.0;
/// How many pixels per inch such a screen has, as far as Windows is concerned.
const USUAL_DPI: f64 = 96.0;
const BACKGROUND: Color = Color([0x14, 0x15, 0x1f]);
const TEXT: Color = Color([0xc0, 0xca, 0xf5]);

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
        let (ready, is_ready) = channel();
        let work = move || {
            // SAFETY: looking for a message has Windows create a queue, so that nothing that
            // somebody posts from now on gets lost.
            unsafe {
                let mut message: MSG = zeroed();
                PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_NOREMOVE);
                let _ = ready.send(register_class().then(|| GetCurrentThreadId()));
            }
            Board::default().work(&new_contents);
        };
        let thread = thread::Builder::new().name("guide".into());
        thread.spawn(work).context("cannot show the keys")?;
        match is_ready.recv().context("cannot show the keys")? {
            Some(thread) => Ok(Self { thread, contents }),
            None => bail!("Windows does not know this kind of window"),
        }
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

fn register_class() -> bool {
    let name = wide(CLASS);
    // SAFETY: the class is complete, and its name ends with a zero. The callback lives as long as
    // the program.
    unsafe {
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = GetModuleHandleW(null());
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.lpszClassName = name.as_ptr();
        RegisterClassW(&raw const class) != 0
    }
}

/// A font that goes away with this.
struct Font(HFONT);

impl Font {
    fn new(scale: f64) -> Self {
        let (name, height) = (wide(FONT), -(FONT_SIZE * scale).round() as i32);
        let (weight, quality) = (FW_NORMAL as i32, CLEARTYPE_QUALITY.into());
        // SAFETY: the name ends with a zero. If there is no such font, Windows takes another.
        Self(unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                0,
                0,
                0,
                quality,
                0,
                name.as_ptr(),
            )
        })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nothing draws with it any more.
        unsafe { DeleteObject(self.0) };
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
        let window = new_window(area.center());
        if window.is_null() {
            return error!("Windows does not open a window for the keys");
        }
        // SAFETY: this only asks for a number.
        let scale = f64::from(unsafe { GetDpiForWindow(window) }) / USUAL_DPI;
        let font = Font::new(scale);
        let page = measure(window, &font, |width_of| {
            arrange(&contents.entries, area.size(), scale, width_of)
        });
        let place = Rect::from_min_size(area.center() - page.size * 0.5, page.size);
        let accent = contents.accent;
        SHOWN.set(Some(Sheet { page, font, accent }));
        set(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32);
        set(window, DWMWA_BORDER_COLOR, color_ref(accent));
        let [x, y, w, h] = to_pixels(place);
        // SAFETY: this is a window of this thread. The timer goes away with it.
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(window, HWND_TOPMOST, x, y, w, h, flags);
            SetTimer(window, 1, LOOK_EVERY, None);
            // Whoever has the focus would hear this one, and might close something as well.
            // Nobody has it on the desktops of tests, and there this would take the key from everybody.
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

/// Everything that is held down now, also the buttons of the mouse.
fn keys_down() -> Vec<Key> {
    // SAFETY: this only takes a number.
    let is_down = |key: &Key| unsafe { GetAsyncKeyState((*key).into()) < 0 };
    (1..=0xFE).filter(is_down).collect()
}

/// An empty window that nobody can see yet, on the screen at `point`.
fn new_window(point: Vec2) -> HWND {
    let (class, title) = (wide(CLASS), wide("aura-win"));
    let kind = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let [x, y, w, h] = to_pixels(Rect::new(point.x, point.y, 1.0, 1.0));
    let nobody = null_mut();
    // SAFETY: both texts end with a zero, and this program has registered the class.
    unsafe {
        let program = GetModuleHandleW(null());
        let (class, title) = (class.as_ptr(), title.as_ptr());
        CreateWindowExW(
            kind,
            class,
            title,
            WS_POPUP,
            x,
            y,
            w,
            h,
            nobody,
            null_mut(),
            program,
            null(),
        )
    }
}

fn set(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: u32) {
    // SAFETY: Windows reads as many bytes as the value has. Older versions do not know these.
    unsafe {
        let size = size_of::<u32>() as u32;
        DwmSetWindowAttribute(window, attribute as u32, (&raw const value).cast(), size);
    }
}

/// Calls something with a function that says how wide a text is in this font.
fn measure<T>(window: HWND, font: &Font, then: impl FnOnce(&dyn Fn(&str) -> f64) -> T) -> T {
    // SAFETY: the device context is given back below, and the font outlives that.
    let (dc, before) = unsafe {
        let dc = GetDC(window);
        (dc, SelectObject(dc, font.0))
    };
    let result = then(&|text| width_of(dc, text));
    // SAFETY: as above.
    unsafe {
        SelectObject(dc, before);
        ReleaseDC(window, dc);
    }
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
    let corners = |rect: Rect| {
        let [left, top, w, h] = to_pixels(rect);
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    let whole = corners(Rect::from_min_size(Vec2::ZERO, sheet.page.size));
    let how = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
    // SAFETY: the brush goes away after its only use, and the font is not in use any more at the
    // end. Windows gets the length of every text.
    unsafe {
        let brush = CreateSolidBrush(color_ref(BACKGROUND));
        FillRect(dc, &raw const whole, brush);
        DeleteObject(brush);
        let before = SelectObject(dc, sheet.font.0);
        SetBkMode(dc, TRANSPARENT as i32);
        for text in &sheet.page.texts {
            let color = if text.is_keys { sheet.accent } else { TEXT };
            SetTextColor(dc, color_ref(color));
            let (mut place, letters) = (corners(text.place), text.text.encode_utf16());
            let letters: Vec<u16> = letters.collect();
            let length = letters.len() as i32;
            DrawTextW(dc, letters.as_ptr(), length, &raw mut place, how);
        }
        SelectObject(dc, before);
    }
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
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, GetPixel,
    };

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
        let font = Font::new(scale);
        let entries = entries(&Config::default());
        let room = vec2(1920.0, 1040.0) * scale;
        let page = measure(null_mut(), &font, |width_of| {
            arrange(&entries, room, scale, width_of)
        });
        let size = page.size;
        let sheet = Sheet { page, font, accent };
        let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
        // SAFETY: everything is ours, and goes away in the right order.
        unsafe {
            let screen = GetDC(null_mut());
            let (dc, bitmap) = (
                CreateCompatibleDC(screen),
                CreateCompatibleBitmap(screen, w, h),
            );
            let before = SelectObject(dc, bitmap);
            draw(dc, &sheet);
            let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
            let pixels = all.map(|(x, y)| GetPixel(dc, x, y)).collect();
            SelectObject(dc, before);
            DeleteObject(bitmap);
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            (size, pixels)
        }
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
