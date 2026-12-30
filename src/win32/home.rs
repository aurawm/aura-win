//! Where windows were before aura-win has moved them, and getting them back there.
//!
//! Each window carries a note about that itself, as a property. Windows keeps it for as
//! long as the window exists, whatever happens to aura-win, and nobody can mistake it for
//! that of another window. So there is no file that could be out of date after a crash.

use std::mem::{size_of, zeroed};
use std::time::{Duration, Instant};

use tracing::{info, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetPropW, GetWindowPlacement, GetWindowRect, IsHungAppWindow, IsIconic, IsWindow,
    IsZoomed, RemovePropW, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, SetPropW,
    SetWindowPlacement, WINDOWPLACEMENT, WPF_ASYNCWINDOWPLACEMENT,
};
use windows_sys::core::{BOOL, PCWSTR, w};

use super::desktop::{place, put_on_top};
use super::monitors::Monitors;
use super::{stubs, title_bar, to_pixels, to_rect};
use crate::geom::{Rect, vec2};
use crate::manager::{Handle, Look, Monitor};

const NOTE: PCWSTR = w!("aura-win.home");
/// Whether a window was always on top, for which there is no more room on the other note.
const LEVEL: PCWSTR = w!("aura-win.on-top");
const WAS_ON_TOP: usize = 1;
const WAS_USUAL: usize = 2;
/// Whether aura-win has moved a window while that was maximised. Windows remembers where it was
/// then, and has it begin there whenever somebody maximises it.
const IS_MOVED: PCWSTR = w!("aura-win.moved-maximised");
/// Has Windows draw the border of a window as it usually does.
const USUAL_BORDER: u32 = 0xFFFF_FFFF;
/// How long to wait before looking whether a window has arrived.
const PAUSE: Duration = Duration::from_millis(50);
/// Asks a window again every so many looks.
const AGAIN: u32 = 10;

/// Where a window was, in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Home {
    outer: Rect,
    is_maximised: bool,
}

/// A note is a number of 64 bits. This one says that there is a note at all.
const IS_NOTE: u64 = 1 << 63;
const IS_MAXIMISED: u64 = 1 << 62;
const SIZE_BITS: u32 = 15;
const LARGEST: f64 = ((1 << SIZE_BITS) - 1) as f64;

impl Home {
    fn to_note(self) -> u64 {
        let place = |value: f64| {
            let value = value.clamp(i16::MIN.into(), i16::MAX.into()).round();
            u64::from(value as i16 as u16)
        };
        let size = |value: f64| value.clamp(0.0, LARGEST).round() as u64;
        let Rect { x, y, w, h } = self.outer;
        let maximised = if self.is_maximised { IS_MAXIMISED } else { 0 };
        IS_NOTE
            | maximised
            | size(w) << (32 + SIZE_BITS)
            | size(h) << 32
            | place(x) << 16
            | place(y)
    }

    fn from_note(note: u64) -> Option<Self> {
        let place = |shift: u32| f64::from((note >> shift) as u16 as i16);
        let size = |shift: u32| ((note >> shift) & ((1 << SIZE_BITS) - 1)) as f64;
        (note & IS_NOTE != 0).then(|| Self {
            outer: Rect::new(place(16), place(0), size(32 + SIZE_BITS), size(32)),
            is_maximised: note & IS_MAXIMISED != 0,
        })
    }
}

/// Notes down where a window is and whether it is always on top, unless there is a note already.
/// Says whether Windows lets us do that. It does not for the windows of an administrator, and those
/// cannot be moved either.
pub fn claim(window: Handle, look: &Look) -> bool {
    let hwnd = window.hwnd();
    if note_of(hwnd).is_some() {
        return true;
    }
    let outer = match look.is_maximised {
        true => normal_place(hwnd).unwrap_or(look.outer),
        false => look.outer,
    };
    let home = Home {
        outer,
        is_maximised: look.is_maximised,
    };
    let level = match look.is_on_top {
        true => WAS_ON_TOP,
        false => WAS_USUAL,
    };
    // SAFETY: Windows checks the handle, and the properties are only numbers to it.
    unsafe {
        SetPropW(hwnd, LEVEL, level as _);
        SetPropW(hwnd, NOTE, home.to_note() as usize as _) != 0
    }
}

/// Notes down that somebody has to have Windows forget where this window is while it is maximised.
pub fn note_moved_maximised(hwnd: HWND) {
    // SAFETY: Windows checks the handle, and the property is only a number to it.
    unsafe { SetPropW(hwnd, IS_MOVED, 1 as _) };
}

/// Whether aura-win has noted down where this window is, as it does with all that it manages.
pub fn is_claimed(hwnd: HWND) -> bool {
    note_of(hwnd).is_some()
}

fn note_of(hwnd: HWND) -> Option<Home> {
    // SAFETY: Windows checks the handle, and the property is only a number.
    Home::from_note(unsafe { GetPropW(hwnd, NOTE) } as usize as u64)
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    // SAFETY: the size tells Windows which structure this is.
    unsafe {
        let mut placement: WINDOWPLACEMENT = zeroed();
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        (GetWindowPlacement(hwnd, &raw mut placement) != 0).then_some(placement)
    }
}

/// Placements do not count what a bar at the left or at the top takes up.
fn beside_bars(hwnd: HWND) -> Option<crate::geom::Vec2> {
    // SAFETY: the size tells Windows which structure this is.
    let info = unsafe {
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, &raw mut info) != 0).then_some(info)?
    };
    Some(to_rect(info.rcWork).min() - to_rect(info.rcMonitor).min())
}

/// What Windows calls a place that it chooses itself.
const ANYWHERE: POINT = POINT { x: -1, y: -1 };

/// Where a window is once it is neither maximised nor minimised.
fn normal_place(hwnd: HWND) -> Option<Rect> {
    let placement = placement(hwnd)?;
    Some(to_rect(placement.rcNormalPosition).translated(beside_bars(hwnd)?))
}

/// Changes where a window is once it is neither maximised nor minimised, and has Windows forget
/// where it was while it was maximised. `how` says whether it is shown then.
fn settle(hwnd: HWND, home: Home, how: i32) {
    let (Some(mut placement), Some(bars)) = (placement(hwnd), beside_bars(hwnd)) else {
        return;
    };
    let [x, y, w, h] = to_pixels(home.outer.translated(-bars));
    placement.rcNormalPosition = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    placement.flags = WPF_ASYNCWINDOWPLACEMENT;
    placement.showCmd = how as u32;
    placement.ptMinPosition = ANYWHERE;
    placement.ptMaxPosition = ANYWHERE;
    // SAFETY: the placement is complete, because Windows has filled it in above.
    unsafe { SetWindowPlacement(hwnd, &raw const placement) };
}

pub fn set_border(window: Handle, color: Option<u32>) {
    let color = color.unwrap_or(USUAL_BORDER);
    // SAFETY: the attribute is a number of four bytes, and Windows checks the handle.
    unsafe {
        DwmSetWindowAttribute(
            window.hwnd(),
            DWMWA_BORDER_COLOR as u32,
            (&raw const color).cast(),
            size_of::<u32>() as u32,
        )
    };
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the vector that `all_with_notes` passes on, and nobody else uses
    // it while the windows are counted.
    let found = unsafe { &mut *(found as *mut Vec<(HWND, Home)>) };
    found.extend(note_of(hwnd).map(|home| (hwnd, home)));
    1
}

/// Hidden and minimised ones as well.
fn all_with_notes() -> Vec<(HWND, Home)> {
    let mut found: Vec<(HWND, Home)> = Vec::new();
    // SAFETY: `collect` only runs during this call, for which the vector lives.
    unsafe { EnumWindows(Some(collect), (&raw mut found) as LPARAM) };
    found
}

/// The monitor may be gone on which the window was.
fn within_reach(outer: Rect, monitors: &[Monitor]) -> Rect {
    let is_there = |m: &Monitor| m.area.overlaps(outer.inset(outer.w.min(outer.h) * 0.2));
    if monitors.iter().any(is_there) {
        return outer;
    }
    let distance = |m: &&Monitor| m.area.distance_sq(outer.center());
    let closest = monitors
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)));
    closest.map_or(outer, |monitor| {
        let most = monitor.usable.size();
        let size = vec2(outer.w.min(most.x), outer.h.min(most.y));
        Rect::from_min_size(outer.min(), size).moved_inside(monitor.usable)
    })
}

/// Whether Windows still has to forget where a window was while it was maximised.
fn is_moved_maximised(hwnd: HWND) -> bool {
    // SAFETY: Windows checks the handle, and the property is only a number.
    !unsafe { GetPropW(hwnd, IS_MOVED) }.is_null()
}

/// Has Windows forget that. This counts at once, and Windows notes it down once more when the
/// program restores its window. So that has to be over.
fn forget_maximised(hwnd: HWND, home: Home) {
    settle(hwnd, home, SW_SHOWNOACTIVATE);
    // SAFETY: as above.
    unsafe { RemovePropW(hwnd, IS_MOVED) };
    if home.is_maximised {
        show(hwnd, SW_SHOWMAXIMIZED);
    }
}

/// Asks a window to go back to where it was, and puts back its title bar. For that somebody has to
/// wait for its program, and may not have the time. So it is asked at once, and once more if it has
/// other edges after that.
fn send_home(hwnd: HWND, home: Home) {
    ask_to_go(hwnd, home);
    if !title_bar::is_as_before(hwnd) {
        let window = Handle::from(hwnd);
        title_bar::put_back(window, move || ask_to_go(window.hwnd(), home));
    }
}

fn ask_to_go(hwnd: HWND, home: Home) {
    // SAFETY: Windows checks the handle.
    let (is_minimised, is_maximised, before) = unsafe {
        let before = GetPropW(hwnd, LEVEL) as usize;
        (IsIconic(hwnd) != 0, IsZoomed(hwnd) != 0, before)
    };
    // Even if it is right now: the last request to change that may still be on its way.
    if before != 0 {
        put_on_top(hwnd, before == WAS_ON_TOP);
    }
    if is_minimised {
        return settle(hwnd, home, SW_SHOWMINNOACTIVE);
    }
    if is_maximised {
        show(hwnd, SW_SHOWNOACTIVATE);
    }
    place(hwnd, home.outer);
    if home.is_maximised && !is_moved_maximised(hwnd) {
        show(hwnd, SW_SHOWMAXIMIZED);
    }
}

fn show(hwnd: HWND, how: i32) {
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ShowWindowAsync(hwnd, how) };
}

fn is_home(hwnd: HWND, home: Home) -> bool {
    // SAFETY: Windows checks the handle and writes to a rectangle that is ours.
    let (outer, is_minimised, is_maximised) = unsafe {
        let mut outer: RECT = zeroed();
        GetWindowRect(hwnd, &raw mut outer);
        (outer, IsIconic(hwnd) != 0, IsZoomed(hwnd) != 0)
    };
    if is_maximised && is_moved_maximised(hwnd) || !title_bar::is_as_before(hwnd) {
        return false;
    }
    let is_close = |place: Rect| (place.min() - home.outer.min()).length() < 3.0;
    match (is_minimised, home.is_maximised) {
        (true, _) => normal_place(hwnd).is_some_and(is_close),
        (false, true) => is_maximised,
        (false, false) => !is_maximised && is_close(to_rect(outer)),
    }
}

/// Sends every window back to where it was before aura-win has moved it, and takes the
/// notes off those that have arrived. Goes on for as long as `goes_on` says so and one of
/// them is not there yet. Says how many are left.
pub fn restore_all(patience: Duration, goes_on: impl Fn() -> bool) -> usize {
    if !goes_on() {
        return 0;
    }
    let left = send_all_home(patience, goes_on);
    // Whoever clicks one of these has the window where it was, so they come last.
    stubs::put_back();
    left
}

fn send_all_home(patience: Duration, goes_on: impl Fn() -> bool) -> usize {
    let start = Instant::now();
    let monitors = Monitors::default().all();
    let mut left = all_with_notes();
    if left.is_empty() {
        return 0;
    }
    info!("{} windows go back to where they were", left.len());
    title_bar::stop();
    for (hwnd, home) in &mut left {
        home.outer = within_reach(home.outer, &monitors);
        set_border((*hwnd).into(), None);
        send_home(*hwnd, *home);
    }
    let mut looks = 0;
    while !left.is_empty() && start.elapsed() < patience && goes_on() {
        std::thread::sleep(PAUSE);
        looks += 1;
        left.retain(|(hwnd, home)| !has_arrived(*hwnd, *home));
        for (hwnd, home) in left.iter().filter(|_| looks % AGAIN == 0) {
            // SAFETY: Windows checks the handle.
            if unsafe { IsHungAppWindow(*hwnd) } == 0 {
                send_home(*hwnd, *home);
            }
        }
    }
    if !left.is_empty() {
        warn!("{} windows have not gone back yet", left.len());
    }
    left.len()
}

fn has_arrived(hwnd: HWND, home: Home) -> bool {
    // SAFETY: Windows checks the handle.
    if unsafe { IsWindow(hwnd) } == 0 {
        return true;
    }
    // SAFETY: as above.
    let is_restored = unsafe { IsZoomed(hwnd) == 0 && IsIconic(hwnd) == 0 };
    if is_moved_maximised(hwnd) && is_restored {
        forget_maximised(hwnd, home);
    }
    let is_there = is_home(hwnd, home);
    if is_there {
        // SAFETY: as above. The properties are only numbers, so there is nothing to free.
        unsafe {
            RemovePropW(hwnd, NOTE);
            RemovePropW(hwnd, LEVEL);
            RemovePropW(hwnd, IS_MOVED);
        }
    }
    is_there
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_where_a_window_was() {
        for (outer, is_maximised) in [
            (Rect::new(100.0, 200.0, 800.0, 600.0), false),
            (Rect::new(-1920.0, -8.0, 1936.0, 1056.0), true),
            (Rect::new(0.0, 0.0, 0.0, 0.0), false),
            (Rect::new(-32768.0, 32767.0, 32767.0, 32767.0), true),
        ] {
            let home = Home {
                outer,
                is_maximised,
            };
            assert_eq!(Home::from_note(home.to_note()), Some(home));
        }
        assert_eq!(Home::from_note(0), None);
    }

    #[test]
    fn what_does_not_fit_on_a_note_does_not_end_up_on_the_other_side() {
        let far = Home {
            outer: Rect::new(-90_000.0, 90_000.0, 90_000.0, -5.0),
            is_maximised: false,
        };
        let read = Home::from_note(far.to_note()).unwrap().outer;
        assert_eq!(read, Rect::new(-32768.0, 32767.0, 32767.0, 0.0));
    }

    #[test]
    fn a_window_from_a_monitor_that_is_gone_goes_to_another_one() {
        let monitor = Monitor {
            handle: 1,
            name: "a".into(),
            area: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            usable: Rect::new(0.0, 0.0, 1920.0, 1040.0),
        };
        let monitors = [monitor];
        let here = Rect::new(-50.0, 100.0, 800.0, 600.0);
        assert_eq!(within_reach(here, &monitors), here);
        let gone = Rect::new(3000.0, 1000.0, 2500.0, 600.0);
        let back = within_reach(gone, &monitors);
        assert_eq!(back, Rect::new(0.0, 440.0, 1920.0, 600.0));
        assert_eq!(within_reach(gone, &[]), gone);
    }
}
