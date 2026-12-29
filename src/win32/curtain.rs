//! A window in front of all usual ones that shows live pictures of them.
//!
//! The graphics card moves and stretches these pictures, and the programs do not notice. So a
//! window can already be where it belongs, with its program drawing it once at its new size, while
//! one still sees how it gets there. Whoever clicks meets the real windows.

use std::collections::BTreeMap;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TIMING_INFO, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION,
    DWM_TNP_VISIBLE, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush,
    DwmGetCompositionTimingInfo, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetLayeredWindowAttributes, GetWindowLongW,
    GetWindowRect, HWND_TOPMOST, IsIconic, LWA_ALPHA, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetPropW, SetWindowPos, WM_DPICHANGED, WM_ERASEBKGND,
    WS_EX_LAYERED, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

use super::desktop::{attribute, class_of, shown_windows};
use super::{panel, to_pixels, to_rect, wide};
use crate::geom::Rect;
use crate::manager::Handle;

/// What Windows calls this kind of window.
pub const CURTAIN: &str = "aura-win curtain";
/// Whatever covers a whole screen may be a game, and then the taskbar goes away. Windows has this
/// name for windows that are none.
const NO_GAME: &str = "NonRudeHWND";
pub const OPAQUE: u8 = 255;
/// While a still fades, the live picture behind it comes this many times as fast. So one hardly
/// sees through both, and a window that is meant to be seen through does not get darker.
const LEAD: f64 = 4.0;
/// If Windows says that the next picture comes later than this, in seconds, it is wrong.
const LONGEST_WAIT: f64 = 0.1;
/// While the screens are off, Windows may not wait for the next picture.
const LEAST_PAUSE: Duration = Duration::from_millis(4);

/// What there is to be seen of a window, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub window: Handle,
    pub place: Rect,
    pub opacity: u8,
}

/// Where there is to be a picture of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    /// With the edges that nobody sees.
    pub place: Rect,
    /// What is in front of the live picture there, and how opaque.
    pub still: Option<(Handle, f64)>,
}

impl From<Rect> for Moved {
    fn from(place: Rect) -> Self {
        Self { place, still: None }
    }
}

/// Everything in a part of the screen, back to front, as it would be without a curtain. But the
/// windows in `moving` are to be seen there instead.
pub fn scene(region: Rect, moving: &BTreeMap<Handle, Moved>) -> Vec<Piece> {
    let all = shown_windows().into_iter().rev();
    let all = all.flat_map(|window| {
        let moved = moving.get(&window.into());
        let live = piece(window, moved.map(|moved| moved.place));
        let still = moved.and_then(|moved| moved.still);
        live.into_iter().flat_map(move |live| layers(live, still))
    });
    all.filter(|piece| piece.place.overlaps(region)).collect()
}

/// The live picture, and the still in front of it.
fn layers(live: Piece, still: Option<(Handle, f64)>) -> impl Iterator<Item = Piece> {
    let part = |share: f64| (f64::from(live.opacity) * share.clamp(0.0, 1.0)).round() as u8;
    let behind = still.map_or(1.0, |(_, opacity)| (1.0 - opacity) * LEAD);
    let front = still.map(|(window, opacity)| Piece {
        window,
        opacity: part(opacity),
        ..live
    });
    let live = Piece {
        opacity: part(behind),
        ..live
    };
    [live].into_iter().chain(front)
}

fn piece(window: HWND, moved_to: Option<Rect>) -> Option<Piece> {
    // SAFETY: Windows checks the handle.
    let (kind, is_minimised) = unsafe {
        (
            GetWindowLongW(window, GWL_EXSTYLE) as u32,
            IsIconic(window) != 0,
        )
    };
    let is_hidden = is_minimised || attribute(window, DWMWA_CLOAKED, 0_u32) != 0;
    // The curtain does not cover those that are always on top.
    if is_hidden || kind & WS_EX_TOPMOST != 0 {
        return None;
    }
    let opacity = opacity_of(window, kind).filter(|opacity| *opacity > 0)?;
    let outer = outer_of(window)?;
    let frame = frame_of(window).filter(|frame| frame.area() > 0.0)?;
    let place = moved_to.map_or(frame, |to| {
        let (min, max) = (frame.min() - outer.min(), frame.max() - outer.max());
        Rect::from_min_size(to.min() + min, to.size() + max - min)
    });
    Some(Piece {
        window: window.into(),
        place,
        opacity,
    })
}

/// Its picture does not know how opaque a window is. Nothing if there may be nothing to see.
fn opacity_of(window: HWND, kind: u32) -> Option<u8> {
    if kind & WS_EX_LAYERED == 0 {
        return Some(OPAQUE);
    }
    let (mut opacity, mut flags) = (OPAQUE, 0);
    // SAFETY: Windows checks the handle, and writes to numbers that are ours.
    let is_known =
        unsafe { GetLayeredWindowAttributes(window, null_mut(), &raw mut opacity, &raw mut flags) };
    match is_known != 0 {
        true if flags & LWA_ALPHA != 0 => Some(opacity),
        true => Some(OPAQUE),
        // It has either drawn itself with its own transparency, or never drawn anything. Programs
        // have such windows to get messages, and clicks go through them.
        false => (kind & WS_EX_TRANSPARENT == 0).then_some(OPAQUE),
    }
}

/// With the edges that nobody sees.
pub fn outer_of(window: HWND) -> Option<Rect> {
    // SAFETY: Windows checks the handle and only writes to a rectangle that is ours.
    unsafe {
        let mut outer: RECT = zeroed();
        (GetWindowRect(window, &raw mut outer) != 0).then(|| to_rect(outer))
    }
}

pub fn frame_of(window: HWND) -> Option<Rect> {
    let nowhere = RECT::default();
    let frame = to_rect(attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, nowhere));
    (frame.area() > 0.0).then_some(frame)
}

fn is_curtain(window: HWND) -> bool {
    class_of(window) == CURTAIN
}

/// Whether it is in front of all usual windows, and so in front of a curtain.
pub fn is_topmost(window: HWND) -> bool {
    // SAFETY: Windows checks the handle.
    unsafe { GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

/// A live picture, for as long as this is there.
pub struct Picture {
    window: Handle,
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
            window,
            id: (result == 0).then_some(id),
            shown: None,
        }
    }

    /// Whether Windows has made one, and the window is still there.
    pub fn is_alive(&self) -> bool {
        // SAFETY: Windows checks the number, and writes to a size that is ours.
        let has_size = |id| unsafe { DwmQueryThumbnailSourceSize(id, &mut SIZE::default()) == 0 };
        self.id.is_some_and(has_size)
    }

    /// Says whether that is anything new.
    pub fn show(&mut self, piece: Piece) -> bool {
        let Some(id) = self.id.filter(|_| self.shown != Some(piece)) else {
            return false;
        };
        let [left, top, w, h] = to_pixels(piece.place);
        let how = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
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

/// How many of the windows in the old order can stay as they are if this is the new one. Windows
/// puts every new picture in front of all others, so those after them have to be new.
fn count_of_same(old: &[Handle], new: &[Handle]) -> usize {
    let both = old.iter().zip(new);
    both.take_while(|(old, new)| old == new).count()
}

pub struct Curtain {
    window: HWND,
    region: Rect,
    /// Back to front.
    pictures: Vec<Picture>,
    opacity: u8,
}

impl Curtain {
    /// For this part of the screen. Nobody can see it yet, so that there is time to put pictures
    /// on it. Belongs to the thread that asks for it.
    pub fn new(region: Rect) -> Option<Self> {
        let kind = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let window = panel::new_window(CURTAIN, kind, region.min());
        if window.is_null() {
            return None;
        }
        let ([x, y, w, h], no_game) = (to_pixels(region), wide(NO_GAME));
        // Behind all others that are always on top: menus, the taskbar and the like.
        let all = shown_windows().into_iter().rev();
        let after = { all }.find(|window| is_topmost(*window) && !is_curtain(*window));
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: the window is ours, the name ends with a zero, and Windows checks the handle.
        unsafe {
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            SetPropW(window, no_game.as_ptr(), 1 as _);
            SetWindowPos(window, after.unwrap_or(HWND_TOPMOST), x, y, w, h, flags);
        }
        Some(Self {
            window,
            region,
            pictures: Vec::new(),
            opacity: 0,
        })
    }

    pub fn region(&self) -> Rect {
        self.region
    }

    /// Back to front.
    pub fn show(&mut self, scene: &[Piece]) {
        let is_wanted = |picture: &Picture| scene.iter().any(|p| p.window == picture.window);
        self.pictures.retain(is_wanted);
        let old: Vec<_> = self.pictures.iter().map(|picture| picture.window).collect();
        let new: Vec<_> = scene.iter().map(|piece| piece.window).collect();
        // These only go once the new ones are there.
        let _obsolete = self.pictures.split_off(count_of_same(&old, &new));
        for (index, piece) in scene.iter().enumerate() {
            if index == self.pictures.len() {
                self.pictures.push(Picture::new(self.window, piece.window));
            }
            let place = piece.place.translated(-self.region.min());
            self.pictures[index].show(Piece { place, ..*piece });
        }
    }

    pub fn set_opacity(&mut self, opacity: f64) {
        let opacity = (opacity.clamp(0.0, 1.0) * f64::from(OPAQUE)).round() as u8;
        if opacity != self.opacity {
            // SAFETY: the window is ours.
            unsafe { SetLayeredWindowAttributes(self.window, 0, opacity, LWA_ALPHA) };
            self.opacity = opacity;
        }
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        self.pictures.clear();
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.window) };
    }
}

/// In seconds, for something that Windows counts in its own way.
fn seconds(ticks: f64) -> f64 {
    let mut second = 1;
    // SAFETY: Windows writes to a number that is ours, and always knows it.
    unsafe { QueryPerformanceFrequency(&raw mut second) };
    ticks / second as f64
}

/// Since the computer has started, in seconds.
pub fn clock() -> f64 {
    let mut now = 0;
    // SAFETY: Windows writes to a number that is ours, and always knows it.
    unsafe { QueryPerformanceCounter(&raw mut now) };
    seconds(now as f64)
}

/// Waits until Windows has put a picture of the screen together. After that there is the most
/// time to change something for the next one.
pub fn wait_for_picture() {
    let start = Instant::now();
    // SAFETY: this only waits.
    unsafe { DwmFlush() };
    thread::sleep(LEAST_PAUSE.saturating_sub(start.elapsed()));
}

/// When the screen shows its next picture. These times have the same distance from each other
/// even if this thread gets to work a bit earlier or later, so everything moves evenly.
pub fn next_picture() -> f64 {
    // SAFETY: the size tells Windows which structure this is.
    let ticks = unsafe {
        let mut timing: DWM_TIMING_INFO = zeroed();
        timing.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
        match DwmGetCompositionTimingInfo(null_mut(), &raw mut timing) {
            0 => timing.qpcVBlank,
            _ => 0,
        }
    };
    let (next, now) = (seconds(ticks as f64), clock());
    match (next - now).abs() < LONGEST_WAIT {
        true => next,
        false => now,
    }
}

pub unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // There is nothing but pictures on it, and its size is right already.
        WM_ERASEBKGND => 1,
        WM_DPICHANGED => 0,
        // SAFETY: this passes on what Windows has said.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Graphics::Gdi::{
        BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GdiFlush, GetDC, HDC, ReleaseDC, SRCCOPY, SelectObject,
    };

    use super::*;

    #[test]
    fn pictures_stay_as_long_as_nothing_comes_in_between() {
        let [a, b, c, d] = [1, 2, 3, 4].map(Handle);
        assert_eq!(count_of_same(&[a, b, c], &[a, b, c]), 3);
        assert_eq!(count_of_same(&[a, b], &[a, b, c]), 2);
        assert_eq!(count_of_same(&[a, b, c], &[a, d, b, c]), 1);
        assert_eq!(count_of_same(&[a, b, c], &[a, c, b]), 1);
        assert_eq!(count_of_same(&[], &[a]), 0);
    }

    #[test]
    fn the_times_of_pictures_never_go_back_and_are_close() {
        let mut last = 0.0;
        for _ in 0..200 {
            let next = next_picture();
            assert!((next - clock()).abs() < LONGEST_WAIT + 0.05);
            assert!(next >= last - 0.02, "{next} after {last}");
            last = next;
        }
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(window: HWND, dc: HDC, how: u32) -> i32;
    }

    /// Row by row from the top.
    fn pixels(size: [i32; 2], draw: impl FnOnce(HDC)) -> Vec<[u8; 4]> {
        let [w, h] = size;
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
            let before = SelectObject(dc, bitmap);
            draw(dc);
            GdiFlush();
            let all = std::slice::from_raw_parts(to.cast::<[u8; 4]>(), (w * h) as usize).to_vec();
            SelectObject(dc, before);
            DeleteObject(bitmap);
            DeleteDC(dc);
            all
        }
    }

    /// Nobody sees the curtain. Only says how much is different, and where.
    #[test]
    #[ignore = "looks at the desktop of whoever runs this"]
    fn a_curtain_looks_like_what_is_behind_it() {
        const EVERYTHING: u32 = 2;
        super::super::use_real_pixels();
        let (done, is_done) = std::sync::mpsc::channel();
        let work = move || {
            let region = frame_of(shown_windows()[shown_windows().len() - 1]).unwrap();
            let scene = scene(region, &BTreeMap::new());
            let mut curtain = Curtain::new(region).unwrap();
            curtain.show(&scene);
            (0..3).for_each(|_| wait_for_picture());
            let size = [region.w as i32, region.h as i32];
            // SAFETY: both windows are there, and the bitmaps are as large as the region.
            let ours = pixels(size, |dc| unsafe {
                PrintWindow(curtain.window, dc, EVERYTHING);
            });
            // SAFETY: as above.
            let theirs = pixels(size, |dc| unsafe {
                let screen = GetDC(null_mut());
                BitBlt(dc, 0, 0, size[0], size[1], screen, 0, 0, SRCCOPY);
                ReleaseDC(null_mut(), screen);
            });
            let _ = done.send((size, scene.len(), ours, theirs));
        };
        panel::start("test", &[CURTAIN], Some(procedure), work).unwrap();
        let ([w, h], count, ours, theirs) = is_done.recv().unwrap();
        println!("{count} windows on {w} by {h} px, share that is different in each part:");
        let differs = |x: usize, y: usize| {
            let at = y * w as usize + x;
            (0..3).any(|part| ours[at][part].abs_diff(theirs[at][part]) > 24)
        };
        for row in 0..9 {
            let share = |column: usize| {
                let (left, top) = (column * w as usize / 16, row * h as usize / 9);
                let all =
                    (0..h as usize / 9).flat_map(|y| (0..w as usize / 16).map(move |x| (x, y)));
                let count = all.filter(|(x, y)| differs(left + x, top + y)).count();
                count * 100 / (w as usize / 16 * (h as usize / 9))
            };
            println!("{:?}", (0..16).map(share).collect::<Vec<_>>());
        }
        let black = ours.iter().filter(|pixel| pixel[..3] == [0; 3]).count();
        println!("{} % of ours is black", black * 100 / ours.len());
    }
}
