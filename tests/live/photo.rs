//! What there is to be seen on a window, also where only the graphics card has put it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::Once;

use aura_win::geom::{Rect, Vec2, vec2};
use aura_win::manager::{Handle, Os};
use aura_win::win32;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE, DwmRegisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, GetPixel, HDC,
    ReleaseDC, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetWindowLongW, LWA_ALPHA,
    RegisterClassW, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_sys::core::{PCWSTR, w};

use crate::stage::Stage;

#[link(name = "user32")]
unsafe extern "system" {
    /// Has a window draw itself somewhere else. The other bindings only have it with those for
    /// printers.
    fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> i32;
}

/// All the colours that a window has.
pub fn colors(window: Handle, size: Vec2) -> HashSet<u32> {
    let (w, h) = (size.x as i32, size.y as i32);
    // SAFETY: everything that this makes is ours, and goes away in the right order.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(dc, bitmap);
        assert_ne!(PrintWindow(window.0 as HWND, dc, 0), 0);
        let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
        let colors = all.map(|(x, y)| GetPixel(dc, x, y)).collect();
        SelectObject(dc, before);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        colors
    }
}

/// A window that nobody sees, with a picture of another one. The only way to take a photo of
/// something that only the compositor has: Windows says that there is nothing on such a window.
struct Mirror {
    of: Handle,
    window: HWND,
}

thread_local! {
    static MIRROR: RefCell<Option<Mirror>> = const { RefCell::new(None) };
}

/// A thread with a window cannot go to another desktop.
pub fn put_mirror_away() {
    MIRROR.with_borrow_mut(Option::take);
}

impl Mirror {
    /// Windows with nothing on them but [`HOLE`].
    fn class() -> PCWSTR {
        static KNOWN: Once = Once::new();
        let name = w!("aura-win test mirror");
        // SAFETY: the class is complete, and its name ends with a zero. The brush stays for as long
        // as the program.
        KNOWN.call_once(|| unsafe {
            let mut class: WNDCLASSW = zeroed();
            class.lpfnWndProc = Some(DefWindowProcW);
            class.hbrBackground = CreateSolidBrush(HOLE.swap_bytes() >> 8);
            class.lpszClassName = name;
            assert_ne!(
                RegisterClassW(&raw const class),
                0,
                "there is no such class"
            );
        });
        name
    }

    fn new(of: Handle, size: Vec2) -> Self {
        let kind = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
        let kind = kind | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let ([w, h], nobody) = ([size.x as i32, size.y as i32], null_mut());
        let (class, title) = (Self::class(), w!("mirror"));
        // SAFETY: both texts end with a zero, Windows checks the other handle, and only writes to
        // a number that is ours.
        unsafe {
            let window = CreateWindowExW(
                kind,
                class,
                title,
                WS_POPUP,
                0,
                0,
                w,
                h,
                nobody,
                nobody,
                nobody,
                nobody.cast_const(),
            );
            assert!(!window.is_null(), "there is no mirror");
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            let mut how: DWM_THUMBNAIL_PROPERTIES = zeroed();
            how.dwFlags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE;
            (how.rcDestination.right, how.rcDestination.bottom) = (w, h);
            how.fVisible = 1;
            let mut id = 0;
            DwmRegisterThumbnail(window, of.0 as HWND, &raw mut id);
            DwmUpdateThumbnailProperties(id, &raw const how);
            ShowWindow(window, SW_SHOWNOACTIVATE);
            Self { of, window }
        }
    }

    /// What to take a photo of instead of this window.
    fn of(window: Handle, size: Vec2) -> HWND {
        // SAFETY: Windows checks the handle.
        let kind = unsafe { GetWindowLongW(window.0 as HWND, GWL_EXSTYLE) } as u32;
        if kind & WS_EX_NOREDIRECTIONBITMAP == 0 {
            return window.0 as HWND;
        }
        MIRROR.with_borrow_mut(|mirror| {
            let known = mirror.take().filter(|mirror| mirror.of == window);
            mirror
                .insert(known.unwrap_or_else(|| Self::new(window, size)))
                .window
        })
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread. Its picture goes away with it.
        unsafe { DestroyWindow(self.window) };
    }
}

/// What one sees on a photo where there is nothing on a window, not even black. In front of the
/// real ones one would see those there.
pub const HOLE: u32 = 0x0000_ff00;
/// Red, green and blue of what is behind all windows on a desktop that nobody sees.
const BACKDROP: [u8; 3] = [0x0b, 0x0c, 0x12];

/// What there is to be seen on a window.
pub struct Photo {
    place: Rect,
    /// Row by row from the top, with red first.
    pixels: Vec<u32>,
    /// Whether it is of a curtain. Only there a picture fades in front of another one.
    has_fades: bool,
}

impl Photo {
    /// Also of what the graphics card alone has put there. Nothing if the window is gone.
    pub fn of(stage: &Stage, window: Handle) -> Option<Self> {
        const EVERYTHING: u32 = 2;
        static WATCHING: Once = Once::new();
        WATCHING.call_once(win32::watch_screens);
        // Windows hardly draws anything then.
        assert!(!win32::are_screens_dark(), "the screens are off");
        let place = stage.os.look(window)?.outer;
        let (w, h) = (place.w as i32, place.h as i32);
        // SAFETY: everything that this makes is ours, and goes away in the right order. Windows
        // has as many pixels as it was asked for.
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let (dc, mut to) = (CreateCompatibleDC(null_mut()), null_mut());
            let bitmap = CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut to,
                null_mut(),
                0,
            );
            assert!(!bitmap.is_null(), "there is no room for {place:?}");
            let before = SelectObject(dc, bitmap);
            let source = Mirror::of(window, place.size());
            let is_there = PrintWindow(source, dc, EVERYTHING) != 0;
            GdiFlush();
            let pixels = std::slice::from_raw_parts(to.cast::<u32>(), (w * h) as usize).to_vec();
            SelectObject(dc, before);
            DeleteObject(bitmap);
            DeleteDC(dc);
            is_there.then_some(Self {
                place,
                pixels,
                has_fades: source != window.0 as HWND,
            })
        }
    }

    /// The colour at this point of the screen, written as in the settings.
    pub fn at(&self, point: Vec2) -> u32 {
        let point = point - self.place.min();
        self.pixels[point.y as usize * self.place.w as usize + point.x as usize] & 0x00ff_ffff
    }

    /// The smallest part of `area` with everything in there that has this colour, as Windows
    /// writes it. Where a picture fades in front of the same one, that is rounded, and a little of
    /// what is behind all windows comes through.
    pub fn find(&self, color: u32, area: Rect) -> Option<Rect> {
        const ROUNDED: f64 = 2.0;
        // As much as the test of `win32::fade` allows.
        const THROUGH: f64 = 0.07;
        let through = if self.has_fades { THROUGH } else { 0.0 };
        let [r, g, b, _] = color.to_le_bytes();
        let is_same = |pixel: u32| {
            let [_, red, green, blue] = pixel.to_be_bytes();
            let parts = [(red, r), (green, g), (blue, b)];
            parts.iter().zip(BACKDROP).all(|((seen, own), behind)| {
                let (seen, own) = (f64::from(*seen), f64::from(*own));
                let most = (f64::from(behind) - own) * through;
                let (least, most) = (most.min(0.0) - ROUNDED, most.max(0.0) + ROUNDED);
                (least..=most).contains(&(seen - own))
            })
        };
        let width = self.place.w as usize;
        let corner = self.place.min();
        let is_in = |x: usize, y: usize| area.contains(corner + vec2(x as f64, y as f64));
        let rows = self.pixels.chunks(width).enumerate();
        let ends = rows.filter_map(|(y, row)| {
            let is_it = |(x, pixel): (usize, &u32)| is_same(*pixel) && is_in(x, y);
            let mut all = row.iter().enumerate().filter(|it| is_it(*it));
            let ((left, _), (right, _)) = (all.next()?, all.next_back()?);
            // The edge of another window that is between two pixels is a mixture, and its two ends
            // may look like this one.
            all.next()?;
            Some((y, left, right))
        });
        let around = ends.map(|(y, left, right)| [left, y, right + 1, y + 1]);
        let [left, top, right, bottom] =
            around.reduce(|a, b| [a[0].min(b[0]), a[1], a[2].max(b[2]), b[3]])?;
        let size = vec2((right - left) as f64, (bottom - top) as f64);
        Some(Rect::from_min_size(
            corner + vec2(left as f64, top as f64),
            size,
        ))
    }
}
