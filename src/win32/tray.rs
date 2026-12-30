//! The icon of aura-win on the taskbar, and its menu.
//!
//! Both have a thread of their own. Whoever says something about an icon waits for the taskbar,
//! which may be busy, and a menu keeps its thread until somebody closes it. Explorer forgets all
//! icons when it ends, and says when there is a taskbar again.

use std::cell::{Cell, OnceCell};
use std::iter::successors;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use anyhow::Result;
use tracing::{debug, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowExW, FindWindowW, GetForegroundWindow, GetMessageW,
    GetSystemMetrics, HICON, HMENU, IsWindow, KillTimer, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG,
    PostMessageW, PostThreadMessageW, RegisterWindowMessageW, SM_CXSMICON, SM_MENUDROPALIGNMENT,
    SetForegroundWindow, SetTimer, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_NULL, WM_QUIT, WM_TIMER,
};
use windows_sys::core::w;

use super::autostart::{Autostart, Status};
use super::desktop::owner_of;
use super::panel::{self, BACKGROUND};
use super::run::Message;
use super::wide;
use crate::config::{ACCENT, Color};
use crate::geom::{Rect, Vec2, vec2};

const CLASS: &str = "aura-win tray";
const NAME: &str = "aura-win";
/// Somebody has done something with the icon.
const TOUCHED: u32 = WM_APP + 1;
/// A window can have several icons, and this is the only one of ours.
const NUMBER: u32 = 1;
/// Somebody has chosen the icon with the keyboard. The bindings do not have it.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// How long to wait before asking a busy taskbar again, in milliseconds.
const PAUSE: u32 = 5000;
/// How long to wait for the icon to go away in the end.
const FAREWELL: Duration = Duration::from_millis(500);

/// What one can choose in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Overview,
    Keys,
    Configuration,
    Reload,
    Log,
    Autostart,
    Quit,
}

/// From the top to the bottom, with lines in between. One can press the letter after a "&".
const MENU: [Option<(Choice, &str)>; 10] = [
    Some((Choice::Overview, "&Overview")),
    Some((Choice::Keys, "Show &keys")),
    None,
    Some((Choice::Configuration, "Open &configuration")),
    Some((Choice::Reload, "&Reload configuration")),
    Some((Choice::Log, "Open &log")),
    None,
    Some((Choice::Autostart, "&Start at sign-in")),
    None,
    Some((Choice::Quit, "&Quit aura-win")),
];

/// The icon, for as long as this is there.
pub struct Tray {
    thread: u32,
    has_ended: Receiver<()>,
}

impl Tray {
    /// `chosen` hears when somebody has closed the menu. There is only a log to open if `has_log`.
    pub fn new(chosen: Sender<Message>, has_log: bool) -> Result<Self> {
        let (ended, has_ended) = channel();
        let work = move || {
            work(chosen, has_log);
            // Nobody waits for that if it is not about to end.
            let _ = ended.send(());
        };
        let thread = panel::start("tray", &[CLASS], Some(procedure), work)?;
        Ok(Self { thread, has_ended })
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
        // If aura-win was gone first, its icon would stay until somebody points at it.
        if self.has_ended.recv_timeout(FAREWELL).is_err() {
            warn!("the taskbar is busy, and may keep the icon for a while");
        }
    }
}

/// The icon of another aura-win. If that ends in the middle of something, nobody takes it away.
pub struct Leftover(HWND);

impl Leftover {
    /// The one of this process, as long as that is there.
    pub fn of(process: u32) -> Option<Self> {
        let class = wide(CLASS);
        // SAFETY: the text ends with a zero, and Windows checks the handles.
        let next = |last: HWND| unsafe { FindWindowExW(null_mut(), last, class.as_ptr(), null()) };
        let all = successors(Some(next(null_mut())), |last| Some(next(*last)));
        let mut all = all.take_while(|window| !window.is_null());
        all.find(|window| owner_of(*window).1 == process).map(Self)
    }

    /// Does nothing if there is still somebody who can do that.
    pub fn remove(self) {
        // SAFETY: Windows checks the handle.
        if unsafe { IsWindow(self.0) } == 0 {
            say(NIM_DELETE, self.0, null_mut());
        }
    }
}

/// Says something about the icon of this window to the taskbar, and whether that has agreed.
fn say(what: NOTIFY_ICON_MESSAGE, window: HWND, picture: HICON) -> bool {
    // SAFETY: a structure of only zeros is valid, and means nothing. In the end it is complete, and
    // Windows only reads it.
    unsafe {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        (data.hWnd, data.uID) = (window, NUMBER);
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        (data.uCallbackMessage, data.hIcon) = (TOUCHED, picture);
        for (to, letter) in data.szTip.iter_mut().zip(wide(NAME)) {
            *to = letter;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        Shell_NotifyIconW(what, &raw const data) != 0
    }
}

/// What the window behind the icon has to know.
struct Icon {
    window: HWND,
    picture: HICON,
    /// What Explorer says when there is a new taskbar.
    is_new_taskbar: u32,
    chosen: Sender<Message>,
    has_log: bool,
    is_open: Cell<bool>,
}

thread_local! {
    static ICON: OnceCell<Icon> = const { OnceCell::new() };
}

fn work(chosen: Sender<Message>, has_log: bool) {
    let window = panel::new_window(CLASS, 0, Vec2::ZERO);
    if window.is_null() {
        return warn!("nobody would hear of clicks on an icon, so there is none");
    }
    // SAFETY: this only asks for a number.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let icon = Icon {
        window,
        picture: new_picture(usize::try_from(size).unwrap_or(0).max(1)),
        // SAFETY: the text ends with a zero.
        is_new_taskbar: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        chosen,
        has_log,
        is_open: Cell::new(false),
    };
    // From now on it hears of a new taskbar, also while it is talking to the last one.
    ICON.with(|own| own.get_or_init(|| icon).show());
    // SAFETY: Windows only writes to a message that is ours.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
    }
    ICON.with(|own| own.get().into_iter().for_each(Icon::remove));
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    ICON.with(|own| {
        let Some(icon) = own.get() else {
            // Windows has something to say already while it makes the window.
            return panel::answer(window, message, wparam, lparam);
        };
        match message {
            TOUCHED if opens_menu(lparam) => icon.offer(place_in(wparam)),
            TOUCHED => {}
            WM_TIMER => icon.show(),
            _ if message == icon.is_new_taskbar => icon.show(),
            _ => return panel::answer(window, message, wparam, lparam),
        }
        0
    })
}

/// Whether somebody wants to see the menu. The left button does the same as the right one.
fn opens_menu(event: LPARAM) -> bool {
    let event = event as u32 & 0xFFFF;
    [NIN_SELECT, NIN_KEYSELECT, WM_CONTEXTMENU].contains(&event)
}

/// Where on the screen that was. Both may be negative on a screen beside the first one.
fn place_in(both: WPARAM) -> [i32; 2] {
    [both as u16, (both >> 16) as u16].map(|part| i32::from(part.cast_signed()))
}

impl Icon {
    fn say(&self, what: NOTIFY_ICON_MESSAGE) -> bool {
        say(what, self.window, self.picture)
    }

    /// Has the icon be on the taskbar. It may be there already, because a busy one may only have
    /// been late with its answer.
    fn show(&self) {
        let is_there = self.say(NIM_MODIFY) || self.say(NIM_ADD);
        if is_there {
            self.say(NIM_SETVERSION);
        }
        debug!("there is an icon on the taskbar: {is_there}");
        // SAFETY: the text ends with a zero, and Windows checks the window.
        unsafe {
            // If there is no taskbar, a new one will say so.
            let is_busy = !is_there && !FindWindowW(w!("Shell_TrayWnd"), null()).is_null();
            match is_busy {
                true => SetTimer(self.window, NUMBER as usize, PAUSE, None),
                false => KillTimer(self.window, NUMBER as usize) as usize,
            };
        }
    }

    fn remove(&self) {
        self.say(NIM_DELETE);
        // SAFETY: both are ours, and nobody uses them any more.
        unsafe {
            DestroyWindow(self.window);
            DestroyIcon(self.picture);
        }
    }

    /// Shows the menu, and passes on what somebody has chosen there.
    fn offer(&self, at: [i32; 2]) {
        // The icon can be clicked again meanwhile.
        if self.is_open.replace(true) {
            return;
        }
        let choice = self.ask(at);
        self.is_open.set(false);
        // SAFETY: this only asks for a handle.
        let has_focus = unsafe { GetForegroundWindow() } == self.window;
        // Whoever has clicked another window instead has given the focus to that.
        if choice.is_some() || has_focus {
            // If nobody listens any more, aura-win is about to end.
            let _ = self.chosen.send(Message::Menu(choice));
        }
    }

    fn ask(&self, [x, y]: [i32; 2]) -> Option<Choice> {
        let menu = new_menu(self.has_log, is_on())?;
        // SAFETY: the menu is ours, and goes away after its only use. Windows checks the window.
        let number = unsafe {
            // Otherwise the menu would stay when somebody clicks something else.
            SetForegroundWindow(self.window);
            let side = match GetSystemMetrics(SM_MENUDROPALIGNMENT) {
                0 => TPM_LEFTALIGN,
                _ => TPM_RIGHTALIGN,
            };
            let how = side | TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let number = TrackPopupMenuEx(menu, how, x, y, self.window, null());
            // Windows wants another message after a menu, or the next one may close right away.
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            number
        };
        choice_of(usize::try_from(number).ok()?)
    }
}

/// Windows says 0 if somebody has chosen nothing, so the first line has the number 1.
fn choice_of(number: usize) -> Option<Choice> {
    let line = MENU.get(number.checked_sub(1)?)?;
    line.map(|(choice, _)| choice)
}

/// The lines that there are now, with their numbers.
fn lines(has_log: bool) -> impl Iterator<Item = (usize, Option<(Choice, &'static str)>)> {
    let is_there = move |line: &Option<(Choice, &str)>| {
        has_log || !line.is_some_and(|(choice, _)| choice == Choice::Log)
    };
    let all = MENU.into_iter().enumerate();
    all.map(|(index, line)| (index + 1, line))
        .filter(move |(_, line)| is_there(line))
}

fn new_menu(has_log: bool, starts_at_sign_in: bool) -> Option<HMENU> {
    // SAFETY: all texts end with a zero, and Windows copies them.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (number, line) in lines(has_log) {
            let Some((choice, text)) = line else {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                continue;
            };
            let is_marked = choice == Choice::Autostart && starts_at_sign_in;
            let mark = if is_marked { MF_CHECKED } else { 0 };
            AppendMenuW(menu, MF_STRING | mark, number, wide(text).as_ptr());
        }
        Some(menu)
    }
}

/// Whether aura-win starts at sign-in.
fn is_on() -> bool {
    let status = Autostart::default().status();
    let status = status.inspect_err(|err| warn!("nobody knows what starts at sign-in: {err:#}"));
    matches!(status, Ok(Status::On(_)))
}

// --- the picture -----------------------------------------------------------

/// The space around the tiles and between them, and how round the plate behind them is, as parts of
/// the size of the picture.
const SPACE: f64 = 0.19;
const GAP: f64 = 0.1;
const ROUND: f64 = 0.2;
/// So many points in each direction decide how much of a pixel the plate covers.
const POINTS: usize = 4;

/// A high tile and two others beside it, all of them on whole pixels, or they would be blurred.
fn tiles(size: f64) -> [Rect; 3] {
    let (first, gap) = ((size * SPACE).round(), (size * GAP).round().max(1.0));
    let whole = size - 2.0 * first;
    let side = ((whole - gap) / 2.0).floor();
    let second = first + whole - side;
    [
        Rect::new(first, first, whole - gap - side, whole),
        Rect::new(second, first, side, whole - gap - side),
        Rect::new(second, second, side, side),
    ]
}

/// Each pixel with its opacity first, row by row from the top. The plate has the tiles stand out on
/// light taskbars as well as on dark ones.
fn pixels(size: usize) -> Vec<u32> {
    let plate = Rect::new(0.0, 0.0, size as f64, size as f64);
    let tiles = tiles(size as f64);
    let all = (0..size).flat_map(|y| (0..size).map(move |x| vec2(x as f64, y as f64)));
    all.map(|corner| {
        let points = (0..POINTS * POINTS).map(|n| {
            let part = |n: usize| (n as f64 + 0.5) / POINTS as f64;
            corner + vec2(part(n % POINTS), part(n / POINTS))
        });
        let covered = points.filter(|point| is_in_round(plate, size as f64 * ROUND, *point));
        let covered = covered.count() as f64 / (POINTS * POINTS) as f64;
        let is_tile = tiles.iter().any(|it| it.contains(corner + vec2(0.5, 0.5)));
        let Color([r, g, b]) = if is_tile { ACCENT } else { BACKGROUND };
        u32::from_be_bytes([(covered * 255.0).round() as u8, r, g, b])
    })
    .collect()
}

/// Whether a point is in a rectangle with round corners.
fn is_in_round(rect: Rect, radius: f64, point: Vec2) -> bool {
    let inner = rect.inset(radius);
    let nearest = vec2(
        point.x.clamp(inner.x, inner.max().x),
        point.y.clamp(inner.y, inner.max().y),
    );
    (point - nearest).length() <= radius
}

/// Null if there is none, and then there is an empty place on the taskbar.
fn new_picture(size: usize) -> HICON {
    let pixels = pixels(size);
    // One bit for each pixel, in rows of whole words. The opacity counts instead.
    let mask = vec![0_u8; size.div_ceil(16) * 2 * size];
    // SAFETY: both have as many bytes as a picture of this size needs, and Windows copies them.
    unsafe {
        CreateIcon(
            null_mut(),
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            pixels.as_ptr().cast(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};

    use super::*;

    #[test]
    fn every_line_of_the_menu_leads_to_its_choice() {
        assert_eq!(choice_of(0), None);
        assert_eq!(choice_of(MENU.len() + 1), None);
        for has_log in [true, false] {
            let all: Vec<_> = lines(has_log).collect();
            for (number, line) in &all {
                assert_eq!(choice_of(*number), line.map(|(choice, _)| choice));
            }
            let is_log = |line: &Option<(Choice, &str)>| {
                line.is_some_and(|(choice, _)| choice == Choice::Log)
            };
            assert_eq!(all.iter().any(|(_, line)| is_log(line)), has_log);
            // No line is at an end or next to another one.
            let is_line: Vec<_> = all.iter().map(|(_, line)| line.is_none()).collect();
            assert!(!is_line[0] && !is_line[is_line.len() - 1]);
            assert!(is_line.windows(2).all(|pair| pair != [true, true]));
        }
    }

    #[test]
    fn each_letter_in_the_menu_is_there_only_once() {
        let texts = MENU.iter().flatten().map(|(_, text)| *text);
        let letters = texts.map(|text| text.split('&').nth(1).and_then(|it| it.chars().next()));
        let mut letters: Vec<_> = letters.map(|it| it.unwrap().to_ascii_lowercase()).collect();
        let count = letters.len();
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters.len(), count, "{letters:?}");
    }

    /// Where the taskbar shows the icon of this window.
    fn place_of(window: HWND) -> Option<RECT> {
        // SAFETY: the structure is complete, and Windows only writes to one that is ours.
        unsafe {
            let (mut icon, mut place): (NOTIFYICONIDENTIFIER, RECT) = (zeroed(), zeroed());
            icon.cbSize = size_of::<NOTIFYICONIDENTIFIER>() as u32;
            (icon.hWnd, icon.uID) = (window, NUMBER);
            (Shell_NotifyIconGetRect(&raw const icon, &raw mut place) >= 0).then_some(place)
        }
    }

    #[test]
    #[ignore = "shows an icon on your own taskbar for a moment"]
    fn the_real_taskbar_shows_it() {
        let wait_for = |is_so: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !is_so() {
                assert!(start.elapsed().as_secs() < 10, "the taskbar does not do it");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let tray = Tray::new(channel().0, true).unwrap();
        // SAFETY: the text ends with a zero.
        let window = || unsafe { FindWindowW(wide(CLASS).as_ptr(), null()) };
        wait_for(&|| !window().is_null());
        let window = window();
        wait_for(&|| place_of(window).is_some());
        drop(tray);
        wait_for(&|| place_of(window).is_none());
    }

    #[test]
    fn a_click_is_where_windows_says() {
        let both = |x: i16, y: i16| usize::from(x as u16) | usize::from(y as u16) << 16;
        assert_eq!(place_in(both(1900, 15)), [1900, 15]);
        assert_eq!(place_in(both(-1200, -40)), [-1200, -40]);
        for (event, opens) in [
            (NIN_SELECT, true),
            (NIN_KEYSELECT, true),
            (WM_CONTEXTMENU, true),
            (0x0200, false),
        ] {
            assert_eq!(opens_menu((event | NUMBER << 16) as isize), opens);
        }
    }

    #[test]
    fn one_sees_three_tiles_at_every_size() {
        for size in [16, 20, 24, 32, 48] {
            let pixels = pixels(size);
            assert_eq!(pixels.len(), size * size);
            let at = |x: f64, y: f64| pixels[y as usize * size + x as usize];
            let color = |Color([r, g, b])| u32::from_be_bytes([255, r, g, b]);
            let whole = Rect::new(0.0, 0.0, size as f64, size as f64);
            let tiles = tiles(whole.w);
            for tile in tiles {
                assert_eq!(tile, tile.round(), "{size}");
                assert!(tile.w >= 3.0 && tile.h >= 3.0, "{size}: {tile:?}");
                // The same space on all sides.
                let space = tiles[0].x;
                assert_eq!(
                    tile.around(whole.inset(space)),
                    whole.inset(space),
                    "{size}"
                );
                let middle = tile.center();
                assert_eq!(at(middle.x, middle.y), color(ACCENT), "{size}: {tile:?}");
            }
            let count = pixels.iter().filter(|it| **it == color(ACCENT)).count();
            let area: f64 = tiles.iter().map(|tile| tile.w * tile.h).sum();
            // None of them is on another one.
            assert_eq!(count as f64, area, "{size}");
            let last = whole.w - 1.0;
            // One sees the taskbar at the corners.
            for corner in [at(0.0, 0.0), at(last, 0.0), at(0.0, last), at(last, last)] {
                assert!(corner >> 24 < 128, "{size}: {corner:x}");
            }
            // SAFETY: the icon is ours, and nobody uses it.
            assert_ne!(unsafe { DestroyIcon(new_picture(size)) }, 0, "{size}");
        }
    }
}
