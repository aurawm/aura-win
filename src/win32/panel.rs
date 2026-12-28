//! What the windows of aura-win itself have in common. None of them ever has the focus.

use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::channel;
use std::thread;

use anyhow::{Context, Result, bail};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DRAW_TEXT_FORMAT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FW_NORMAL, FillRect, HDC, HFONT, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, IDC_ARROW, LoadCursorW, MSG, PM_NOREMOVE, PeekMessageW, RegisterClassW,
    WINDOW_EX_STYLE, WNDCLASSW, WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::{color_ref, to_pixels, wide};
use crate::config::Color;
use crate::geom::{Rect, Vec2};

pub const BACKGROUND: Color = Color([0x14, 0x15, 0x1f]);
pub const TEXT: Color = Color([0xc0, 0xca, 0xf5]);
const FONT: &str = "Segoe UI";

/// Starts a thread for windows of a new class. Everybody can post messages to it from now on.
pub fn start(
    name: &str,
    class: &str,
    procedure: WNDPROC,
    work: impl FnOnce() + Send + 'static,
) -> Result<u32> {
    let (ready, is_ready) = channel();
    let class = wide(class);
    let work = move || {
        // SAFETY: looking for a message has Windows create a queue, so that nothing that
        // somebody posts from now on gets lost.
        let thread = unsafe {
            let mut message: MSG = zeroed();
            PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_NOREMOVE);
            GetCurrentThreadId()
        };
        let is_known = register_class(&class, procedure);
        let _ = ready.send(is_known.then_some(thread));
        if is_known {
            work();
        }
    };
    let thread = thread::Builder::new().name(name.into());
    thread.spawn(work).context("there is no thread for it")?;
    match is_ready.recv().context("its thread has ended")? {
        Some(thread) => Ok(thread),
        None => bail!("Windows does not know this kind of window"),
    }
}

fn register_class(name: &[u16], procedure: WNDPROC) -> bool {
    // SAFETY: the class is complete, and its name ends with a zero. The callback lives as long as
    // the program.
    unsafe {
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = procedure;
        class.hInstance = GetModuleHandleW(null());
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.lpszClassName = name.as_ptr();
        RegisterClassW(&raw const class) != 0
    }
}

/// An empty window that nobody can see yet, on the screen at `point`. Null if there is none.
pub fn new_window(class: &str, kind: WINDOW_EX_STYLE, point: Vec2) -> HWND {
    let (class, title) = (wide(class), wide("aura-win"));
    let kind = kind | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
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

pub fn set(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: u32) {
    // SAFETY: Windows reads as many bytes as the value has. Older versions do not know these.
    unsafe {
        let size = size_of::<u32>() as u32;
        DwmSetWindowAttribute(window, attribute as u32, (&raw const value).cast(), size);
    }
}

/// A font that goes away with this.
pub struct Font(HFONT);

impl Font {
    /// With letters of this size, in px.
    pub fn new(size: f64) -> Self {
        let (name, height) = (wide(FONT), -size.round() as i32);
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

    /// Does something with a device context that writes in this font.
    pub fn using<T>(&self, dc: HDC, work: impl FnOnce() -> T) -> T {
        // SAFETY: the font outlives this, and is not in use any more at the end.
        let before = unsafe { SelectObject(dc, self.0) };
        let result = work();
        // SAFETY: as above.
        unsafe { SelectObject(dc, before) };
        result
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nothing draws with it any more.
        unsafe { DeleteObject(self.0) };
    }
}

fn corners(rect: Rect) -> RECT {
    let [left, top, w, h] = to_pixels(rect);
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

pub fn fill(dc: HDC, place: Rect, color: Color) {
    let place = corners(place);
    // SAFETY: the brush goes away after its only use.
    unsafe {
        let brush = CreateSolidBrush(color_ref(color));
        FillRect(dc, &raw const place, brush);
        DeleteObject(brush);
    }
}

/// Writes one line, halfway between the top and the bottom. What does not fit is cut off.
pub fn write(dc: HDC, text: &str, place: Rect, color: Color, how: DRAW_TEXT_FORMAT) {
    let how = how | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
    let letters: Vec<u16> = text.encode_utf16().collect();
    // Windows reads from a text that has no letters, and that ends the whole program.
    if letters.is_empty() {
        return;
    }
    let (mut place, length) = (corners(place), letters.len() as i32);
    // SAFETY: Windows gets the length of the text, and does not change it.
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color_ref(color));
        DrawTextW(dc, letters.as_ptr(), length, &raw mut place, how);
    }
}

/// Does something with a picture that nobody sees, of the same kind as those of `dc`.
pub fn in_memory<T>(dc: HDC, size: Vec2, work: impl FnOnce(HDC) -> T) -> T {
    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    // SAFETY: everything is ours, and goes away in the right order.
    unsafe {
        let (memory, bitmap) = (CreateCompatibleDC(dc), CreateCompatibleBitmap(dc, w, h));
        let before = SelectObject(memory, bitmap);
        let result = work(memory);
        SelectObject(memory, before);
        DeleteObject(bitmap);
        DeleteDC(memory);
        result
    }
}

/// All pixels of what somebody draws, from the left to the right and from the top to the bottom.
#[cfg(test)]
pub fn picture(size: Vec2, draw: impl FnOnce(HDC)) -> Vec<u32> {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};

    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    // SAFETY: the device context of the screen is given back.
    unsafe {
        let screen = GetDC(null_mut());
        let pixels = in_memory(screen, size, |dc| {
            draw(dc);
            let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
            all.map(|(x, y)| GetPixel(dc, x, y)).collect()
        });
        ReleaseDC(null_mut(), screen);
        pixels
    }
}
