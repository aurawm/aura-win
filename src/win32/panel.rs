//! What the windows of aura-win itself have in common. None of them ever has the focus, except the
//! one behind all others.

use std::mem::zeroed;
use std::ptr::{null, null_mut};

use anyhow::{Result, ensure};
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FW_NORMAL,
    FillRect, GetDC, GetTextExtentPoint32W, HDC, HFONT, ReleaseDC, SRCCOPY, SelectObject,
    SetBkMode, SetPixel, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IDC_ARROW, LWA_ALPHA, LoadCursorW,
    RegisterClassW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos,
    WINDOW_EX_STYLE, WM_CLOSE, WM_ENDSESSION, WNDCLASSW, WNDPROC, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::queue::Queue;
use super::run::{quit, quit_for_good};
use super::{color_ref, from_rect, to_pixels, wide};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};

pub const BACKGROUND: Color = Color([0x14, 0x15, 0x1f]);
pub const TEXT: Color = Color([0xc0, 0xca, 0xf5]);
/// Behind what is there but empty.
pub const MARK: Color = Color([0x2f, 0x33, 0x48]);
const FONT: &str = "Segoe UI";

/// In a bar: space around a mark, and how large the letters are, both as parts of its height.
pub const MARGIN: f64 = 0.12;
pub const LETTERS: f64 = 0.54;
/// How much of its colour the text has of what is not shown, and what is behind that of what is.
pub const DIMMED: f64 = 0.6;
pub const FAINT: f64 = 0.17;
/// How round a mark is, as a part of its own height.
const RADIUS: f64 = 0.25;

/// So much of one colour on top of another one.
pub fn blend(on: Color, color: Color, share: f64) -> Color {
    let part = |i: usize| {
        let (on, color) = (f64::from(on.0[i]), f64::from(color.0[i]));
        (on + (color - on) * share.clamp(0.0, 1.0)).round() as u8
    };
    Color([part(0), part(1), part(2)])
}

/// Starts a thread for windows of new classes.
pub fn start(
    name: &str,
    classes: &[&str],
    procedure: WNDPROC,
    work: impl FnOnce() + Send + 'static,
) -> Result<Queue> {
    let classes: Vec<_> = classes.iter().map(wide).collect();
    let prepare = move || {
        let is_known = classes.iter().all(|class| register_class(class, procedure));
        ensure!(is_known, "Windows does not know this kind of window");
        Ok(())
    };
    Queue::start(name, prepare, |()| work())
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
        RegisterClassW(&raw const class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
    }
}

/// What a window does about everything that it does not know itself. Nobody closes a window of
/// aura-win for its own sake: that is how Windows and others ask a program to end. If its user signs
/// out, a program with windows only hears of that here.
pub fn answer(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_CLOSE => quit(),
        WM_ENDSESSION if wparam != 0 => quit_for_good(),
        // SAFETY: this passes on what Windows has said.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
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

/// Shows a window at this place, right behind another one. Says whether Windows allows that.
pub fn show(window: HWND, after: HWND, place: Rect) -> bool {
    let ([x, y, w, h], flags) = (to_pixels(place), SWP_NOACTIVATE | SWP_SHOWWINDOW);
    // SAFETY: Windows checks both handles.
    unsafe { SetWindowPos(window, after, x, y, w, h, flags) != 0 }
}

/// For one that has layers.
pub fn set_opacity(window: HWND, opacity: u8) {
    // SAFETY: Windows checks the handle.
    unsafe { SetLayeredWindowAttributes(window, 0, opacity, LWA_ALPHA) };
}

/// For a window of this thread that nobody uses any more.
pub fn destroy(window: HWND) {
    // SAFETY: Windows checks the handle, and that it belongs to this thread.
    unsafe { DestroyWindow(window) };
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
        Self::named(FONT, size, true)
    }

    /// `is_opaque` says whether everything behind it is.
    pub fn named(name: &str, size: f64, is_opaque: bool) -> Self {
        let (name, height) = (wide(name), -size.round() as i32);
        let quality = if is_opaque {
            CLEARTYPE_QUALITY
        } else {
            ANTIALIASED_QUALITY
        };
        let (weight, quality) = (FW_NORMAL as i32, quality.into());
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

pub fn fill(dc: HDC, place: Rect, color: Color) {
    let place = from_rect(place);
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
    let (mut place, length) = (from_rect(place), letters.len() as i32);
    // SAFETY: Windows gets the length of the text, and does not change it.
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color_ref(color));
        DrawTextW(dc, letters.as_ptr(), length, &raw mut place, how);
    }
}

/// Has something measure texts as they are in this window.
pub fn with_dc_of<T>(window: HWND, work: impl FnOnce(HDC) -> T) -> T {
    // SAFETY: Windows checks the window. The device context is given back below.
    let dc = unsafe { GetDC(window) };
    let result = work(dc);
    // SAFETY: as above.
    unsafe { ReleaseDC(window, dc) };
    result
}

/// The answer to a `WM_PAINT`.
pub fn repaint(window: HWND, draw: impl FnOnce(HDC)) {
    // SAFETY: Windows fills in the structure, and hears when this is done.
    unsafe {
        let mut change = zeroed();
        draw(BeginPaint(window, &raw mut change));
        EndPaint(window, &raw const change);
    }
}

/// In px, in the font that `dc` writes in.
pub fn width_of(dc: HDC, text: &str) -> f64 {
    let text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() {
        return 0.0;
    }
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

/// Something with round corners in front of this ground. Windows would only draw those with steps.
pub fn draw_mark(dc: HDC, place: Rect, color: Color, ground: Color) {
    let radius = (place.h * RADIUS).round();
    if place.w < 2.0 * radius || place.h < 2.0 * radius {
        return;
    }
    fill(dc, place, color);
    let steps = radius as i32;
    for (x, y) in (0..steps).flat_map(|y| (0..steps).map(move |x| (x, y))) {
        let at = vec2(f64::from(x) + 0.5, f64::from(y) + 0.5);
        let covered = radius - (vec2(radius, radius) - at).length() + 0.5;
        let color = color_ref(blend(ground, color, covered));
        let [left, top] = [place.x as i32 + x, place.y as i32 + y];
        let [right, bottom] = [place.max().x as i32 - 1 - x, place.max().y as i32 - 1 - y];
        for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
            // SAFETY: this only takes numbers, and Windows checks them.
            unsafe { SetPixel(dc, x, y, color) };
        }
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

/// Draws something where nobody sees it, and shows it once it is complete. Says whether that has
/// worked.
pub fn at_once(dc: HDC, size: Vec2, draw: impl FnOnce(HDC)) -> bool {
    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    in_memory(dc, size, |memory| {
        draw(memory);
        // SAFETY: both are there unless the window is gone, and Windows checks that.
        unsafe { BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY) != 0 }
    })
}

/// All pixels of what somebody draws, from the left to the right and from the top to the bottom.
#[cfg(test)]
pub fn picture(size: Vec2, draw: impl FnOnce(HDC)) -> Vec<u32> {
    use windows_sys::Win32::Graphics::Gdi::{
        DIB_RGB_COLORS, GetCurrentObject, GetDIBits, OBJ_BITMAP,
    };

    let [.., w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
    let mut pixels = vec![0_u32; (w * h) as usize];
    // SAFETY: the device context of the screen is given back. The buffer has room for as many
    // pixels as the structure says, and a negative height puts the first line at the top.
    unsafe {
        let mut info = super::sheet::info(w, h);
        let screen = GetDC(null_mut());
        in_memory(screen, size, |dc| {
            draw(dc);
            let (bitmap, to) = (
                GetCurrentObject(dc, OBJ_BITMAP as u32),
                pixels.as_mut_ptr().cast(),
            );
            let lines = GetDIBits(dc, bitmap, 0, h as u32, to, &raw mut info, DIB_RGB_COLORS);
            assert_eq!(lines, h);
        });
        ReleaseDC(null_mut(), screen);
    }
    // Here it has red first.
    let turned = |pixel: u32| (pixel & 0xFF) << 16 | pixel & 0xFF00 | (pixel >> 16) & 0xFF;
    pixels.into_iter().map(turned).collect()
}
