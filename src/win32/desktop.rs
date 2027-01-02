//! The desktop that people see.

use std::cell::RefCell;
use std::collections::HashMap;
use std::iter::successors;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::mpsc::Sender;

use anyhow::Result;
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, IsWindowEnabled, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE,
    GUITHREADINFO, GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetShellWindow, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST,
    IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, SW_MINIMIZE,
    SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, SetCursorPos, SetWindowPos, ShowWindowAsync,
    WM_CLOSE, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME, WindowFromPoint,
};
use windows_sys::core::BOOL;

use super::arrows::ArrowPane;
use super::background::{self, BACKGROUND};
use super::bars::{self, BarWindows};
use super::glider::Glider;
use super::hands::Hands;
use super::monitors::Monitors;
use super::overview::{self, OverviewWindow};
use super::run::Message;
use super::tint::Tinter;
use super::{home, narrow, process, screens, title_bar, to_pixels, to_rect};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::glide::Pace;
use crate::manager::{Arrows, Bars, Handle, Look, Monitor, Os, Overview, Slide, TitleBar, Way};
use crate::rules::Names;

/// Longer titles are cut off. Nobody writes a rule for them.
const LONGEST: usize = 512;
/// How many windows to go through at most. Their order may change meanwhile.
const MOST_WINDOWS: usize = 5000;
/// How many programs to remember the names of.
const MOST_NAMES: usize = 512;
/// The windows behind all others: the desktop, what is behind its icons, and what takes the place of
/// both without Explorer.
const DESKTOP_CLASSES: [&str; 3] = ["Progman", "WorkerW", BACKGROUND];
/// The taskbar, and those of the other screens.
const BAR_CLASSES: [&str; 2] = ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"];
/// What the program with the focus says while one of its menus is open.
const IN_MENU: u32 = GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE;

pub struct Win32 {
    hands: Hands,
    glider: Glider,
    tinter: Tinter,
    monitors: Monitors,
    /// Finding out which program a window belongs to takes longer than all the rest.
    programs: RefCell<HashMap<(Handle, u32), String>>,
    /// Nobody draws them if there is nobody to hear of the clicks.
    bars: Option<BarWindows>,
    /// The same.
    overview: Option<OverviewWindow>,
    /// Nobody holds a window with a key either then.
    arrows: Option<ArrowPane>,
    /// Who hears that the title bar of a window is gone or back, for which Windows has no event.
    news: Option<Sender<Message>>,
}

impl Win32 {
    pub fn new() -> Self {
        Self {
            hands: Hands::new(),
            glider: Glider::new(),
            tinter: Tinter::new(),
            monitors: Monitors::default(),
            programs: RefCell::new(HashMap::new()),
            bars: None,
            overview: None,
            arrows: None,
            news: None,
        }
    }

    /// With bars and an overview, for a manager that hears when somebody clicks them.
    pub(super) fn with_bars(clicks: Sender<Message>) -> Self {
        let own = Self::new();
        let bars = BarWindows::new(clicks.clone(), own.glider.escort())
            .inspect_err(|err| error!("nobody can show bars: {err:#}"))
            .ok();
        let overview = OverviewWindow::new(clicks.clone(), own.hands.clone())
            .inspect_err(|err| error!("nobody can show the overview: {err:#}"))
            .ok();
        let arrows = ArrowPane::new()
            .inspect_err(|err| error!("the pointer stays as it is: {err:#}"))
            .ok();
        Self {
            bars,
            overview,
            arrows,
            news: Some(clicks),
            ..own
        }
    }
}

impl Default for Win32 {
    fn default() -> Self {
        Self::new()
    }
}

/// Asks a window to go somewhere. Neither the focus nor the order changes.
pub fn place(hwnd: HWND, outer: Rect) {
    let flags = SWP_NOZORDER;
    set_position(hwnd, std::ptr::null_mut(), to_pixels(outer), flags);
}

/// The same for one that Windows has maximised. Browsers and all programs that are made like them
/// put it back where it was if Windows asks them before it moves the window.
pub fn place_maximised(hwnd: HWND, outer: Rect) {
    let flags = SWP_NOZORDER | SWP_NOSENDCHANGING;
    home::note_moved_maximised(hwnd);
    set_position(hwnd, std::ptr::null_mut(), to_pixels(outer), flags);
}

/// One of both, depending on whether it is maximised now.
pub fn place_as_it_is(hwnd: HWND, outer: Rect) {
    match is_maximised(hwnd) {
        true => place_maximised(hwnd, outer),
        false => place(hwnd, outer),
    }
}

pub fn is_maximised(hwnd: HWND) -> bool {
    // SAFETY: Windows checks the handle.
    unsafe { IsZoomed(hwnd) != 0 }
}

pub fn is_minimised(hwnd: HWND) -> bool {
    // SAFETY: as above.
    unsafe { IsIconic(hwnd) != 0 }
}

/// Whether its program wants it to be seen.
pub fn is_shown(hwnd: HWND) -> bool {
    // SAFETY: as above.
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// Asks a window to go somewhere as large as it is.
pub fn move_to(hwnd: HWND, corner: Vec2) {
    let [x, y, ..] = to_pixels(Rect::from_min_size(corner, Vec2::ZERO));
    let mut flags = SWP_NOZORDER | SWP_NOSIZE;
    if is_maximised(hwnd) {
        home::note_moved_maximised(hwnd);
        flags |= SWP_NOSENDCHANGING;
    }
    set_position(hwnd, std::ptr::null_mut(), [x, y, 0, 0], flags);
}

/// Has a window be in front of all usual ones from now on, or be one of them.
pub fn put_on_top(hwnd: HWND, is_on_top: bool) {
    let after = if is_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    set_position(hwnd, after, [0; 4], SWP_NOMOVE | SWP_NOSIZE);
}

fn set_position(hwnd: HWND, after: HWND, [x, y, w, h]: [i32; 4], flags: u32) {
    // With this one, Windows does not wait until the program has moved its window.
    let flags = flags | SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: Windows checks both handles. The windows may be gone by now, which is fine.
    unsafe { SetWindowPos(hwnd, after, x, y, w, h, flags) };
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the vector that `shown_windows` passes on, and nobody else uses it
    // while the windows are counted.
    let found = unsafe { &mut *(found as *mut Vec<HWND>) };
    found.extend(is_shown(hwnd).then_some(hwnd));
    1
}

/// Front to back.
pub fn shown_windows() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only runs during this call, for which the vector lives.
    unsafe { EnumWindows(Some(collect), (&raw mut found) as LPARAM) };
    found
}

/// All windows behind this one, front to back, also those that are not shown.
pub fn behind(hwnd: HWND) -> impl Iterator<Item = HWND> {
    // SAFETY: Windows checks the handle, and does not ask the programs.
    let next = |hwnd: &HWND| Some(unsafe { GetWindow(*hwnd, GW_HWNDNEXT) });
    successors(next(&hwnd), next)
        .take(MOST_WINDOWS)
        .take_while(|hwnd| !hwnd.is_null())
}

/// The thread and the process of a window. 0 if it is gone.
pub fn owner_of(hwnd: HWND) -> (u32, u32) {
    let mut process = 0;
    // SAFETY: Windows checks the handle and writes to a number that is ours.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &raw mut process) };
    (thread, process)
}

/// Whether a window belongs to this program.
fn is_own(hwnd: HWND) -> bool {
    // SAFETY: this only asks for a number.
    owner_of(hwnd).1 == unsafe { GetCurrentProcessId() }
}

/// Whether this is what one sees behind all windows.
pub fn is_desktop(hwnd: HWND) -> bool {
    // SAFETY: this only asks for a handle.
    let is_shell = unsafe { GetShellWindow() } == hwnd;
    is_shell || DESKTOP_CLASSES.contains(&class_of(hwnd).as_str())
}

/// What has the focus if no other window is to have it. Null if there is no such thing.
pub fn desktop() -> HWND {
    // SAFETY: this only asks for a handle.
    let shell = unsafe { GetShellWindow() };
    match shell.is_null() {
        true => background::window(),
        false => shell,
    }
}

/// Asks the compositor, which knows without asking the program.
pub fn attribute<T: Copy>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, otherwise: T) -> T {
    let mut value = otherwise;
    // SAFETY: Windows writes at most as many bytes as the value has.
    let result = unsafe {
        let (to, size) = ((&raw mut value).cast(), size_of::<T>() as u32);
        DwmGetWindowAttribute(hwnd, attribute as u32, to, size)
    };
    if result == 0 { value } else { otherwise }
}

/// Whether Windows hides it, although its program does not.
pub fn is_cloaked(hwnd: HWND) -> bool {
    attribute(hwnd, DWMWA_CLOAKED, 0_u32) != 0
}

/// Where a window is, with the edges that nobody sees.
pub fn outer_of(hwnd: HWND) -> Option<Rect> {
    // SAFETY: Windows checks the handle and only writes to a rectangle that is ours.
    unsafe {
        let mut outer: RECT = zeroed();
        (GetWindowRect(hwnd, &raw mut outer) != 0).then(|| to_rect(outer))
    }
}

/// The part of that where there is something to be seen.
pub fn frame_of(hwnd: HWND) -> Option<Rect> {
    let nowhere = RECT::default();
    let frame = to_rect(attribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, nowhere));
    (frame.area() > 0.0).then_some(frame)
}

/// What a thread does with its windows. 0 is the one with the focus.
fn thread_info(thread: u32) -> Option<GUITHREADINFO> {
    // SAFETY: the size tells Windows which structure this is.
    unsafe {
        let mut info: GUITHREADINFO = zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        (GetGUIThreadInfo(thread, &raw mut info) != 0).then_some(info)
    }
}

/// Whether somebody moves or resizes the window. Windows itself knows, so nothing depends on
/// having heard of the beginning and the end.
pub fn is_in_hand(hwnd: HWND) -> bool {
    let (thread, _) = owner_of(hwnd);
    let info = (thread != 0).then(|| thread_info(thread)).flatten();
    info.is_some_and(|info| info.flags & GUI_INMOVESIZE != 0 && info.hwndMoveSize == hwnd)
}

/// Whether somebody holds a button, or the program with the focus wants to hear of the mouse
/// wherever it is. That is so while a menu or a list is open that closes as soon as something
/// else gets the focus.
fn is_mouse_busy() -> bool {
    let buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON];
    // SAFETY: this only takes a number.
    let is_held = |button: &u16| unsafe { GetAsyncKeyState((*button).into()) < 0 };
    let has_menu = |info: GUITHREADINFO| info.flags & IN_MENU != 0 || !info.hwndCapture.is_null();
    buttons.iter().any(is_held) || thread_info(0).is_some_and(has_menu)
}

/// Windows does not say where it is while the screen is locked.
fn cursor() -> Option<POINT> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: Windows writes to a point that is ours.
    (unsafe { GetCursorPos(&raw mut point) } != 0).then_some(point)
}

fn look_at(hwnd: HWND) -> Option<Look> {
    // SAFETY: Windows checks the handle, which may stop being valid at any time, and only
    // writes to a rectangle that is ours. None of this asks the program that the window
    // belongs to.
    let (outer, style, extended, states, owner) = unsafe {
        let mut outer: RECT = zeroed();
        if IsWindow(hwnd) == 0 || GetWindowRect(hwnd, &raw mut outer) == 0 {
            return None;
        }
        (
            outer,
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            [IsWindowVisible(hwnd), IsIconic(hwnd), IsZoomed(hwnd)],
            GetWindow(hwnd, GW_OWNER),
        )
    };
    let [is_shown, is_minimised, is_maximised] = states.map(|state| state != 0);
    let frame = to_rect(attribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, outer));
    let outer = to_rect(outer);
    let is_app = extended & WS_EX_APPWINDOW != 0;
    let taken_off = title_bar::taken_off(hwnd, style);
    let title_bar = match taken_off {
        Some(_) => TitleBar::TakenOff,
        None if title_bar::is_drawn(hwnd, style, outer.y) => TitleBar::Shown,
        None => TitleBar::None,
    };
    let style = style | taken_off.unwrap_or_default();
    Some(Look {
        is_shown,
        is_cloaked: is_cloaked(hwnd),
        is_minimised,
        is_maximised,
        is_on_top: extended & WS_EX_TOPMOST != 0,
        is_in_hand: is_in_hand(hwnd),
        is_child: style & WS_CHILD != 0,
        is_tool: extended & WS_EX_TOOLWINDOW != 0 && !is_app,
        is_inert: extended & WS_EX_NOACTIVATE != 0 && !is_app,
        has_caption: style & WS_CAPTION == WS_CAPTION,
        can_resize: style & WS_THICKFRAME != 0,
        has_buttons: style & (WS_MINIMIZEBOX | WS_MAXIMIZEBOX) != 0,
        title_bar,
        owner: (!owner.is_null()).then(|| owner.into()),
        outer,
        frame: if frame.area() > 0.0 { frame } else { outer },
    })
}

pub fn class_of(hwnd: HWND) -> String {
    let mut buffer = [0; LONGEST];
    // SAFETY: Windows gets the length of the buffer.
    unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), LONGEST as i32) };
    narrow(&buffer)
}

fn title_of(hwnd: HWND) -> String {
    let mut buffer = [0; LONGEST];
    // SAFETY: Windows gets the length of the buffer. For windows of other programs this
    // reads what Windows has stored, and does not ask the program.
    unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), LONGEST as i32) };
    narrow(&buffer)
}

/// A process, for as long as this is there. Nothing if it is gone, or if nobody may do that.
pub fn open(process: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<OwnedHandle> {
    // SAFETY: nobody else has the handle that Windows gives us, if there is one.
    unsafe {
        let handle = OpenProcess(rights, 0, process);
        (!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle))
    }
}

/// The file of a program. Empty if Windows does not say.
pub fn path_of_program(process: u32) -> String {
    let mut buffer = [0; 1024];
    let mut length = buffer.len() as u32;
    let Some(process) = open(process, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return String::new();
    };
    // SAFETY: the process is open, and Windows gets the length of the buffer.
    unsafe {
        let (process, to) = (process.as_raw_handle(), buffer.as_mut_ptr());
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, to, &raw mut length);
    }
    narrow(&buffer)
}

/// The same, but only its name without ".exe".
fn program_of(process: u32) -> String {
    let path = path_of_program(process);
    let file = path.rsplit('\\').next().unwrap_or_default();
    let is_exe = file.to_ascii_lowercase().ends_with(".exe");
    file[..file.len() - if is_exe { 4 } else { 0 }].to_owned()
}

impl Os for Win32 {
    fn windows(&self) -> Vec<Handle> {
        let all = shown_windows().into_iter();
        // Those of aura-win itself are messages, bars and what is behind all others.
        let others = all.filter(|hwnd| !is_own(*hwnd));
        others.map(Handle::from).collect()
    }

    fn look(&self, window: Handle) -> Option<Look> {
        look_at(window.hwnd())
    }

    fn names(&self, window: Handle) -> Names {
        let (_, process) = owner_of(window.hwnd());
        let mut programs = self.programs.borrow_mut();
        if programs.len() > MOST_NAMES {
            programs.clear();
        }
        let program = programs.entry((window, process));
        Names {
            app_id: program.or_insert_with(|| program_of(process)).clone(),
            class: class_of(window.hwnd()),
            title: title_of(window.hwnd()),
        }
    }

    fn is_hung(&self, window: Handle) -> bool {
        // SAFETY: Windows checks the handle.
        unsafe { IsHungAppWindow(window.hwnd()) != 0 }
    }

    fn monitors(&self) -> Vec<Monitor> {
        self.monitors.all()
    }

    fn foreground(&self) -> Option<Handle> {
        // SAFETY: this only asks for a handle.
        let hwnd = unsafe { GetForegroundWindow() };
        (!hwnd.is_null()).then(|| hwnd.into())
    }

    fn is_desktop(&self, window: Handle) -> bool {
        is_desktop(window.hwnd())
    }

    fn is_bar(&self, window: Handle) -> bool {
        BAR_CLASSES.contains(&class_of(window.hwnd()).as_str())
    }

    fn is_overview(&self, window: Handle) -> bool {
        is_own(window.hwnd()) && class_of(window.hwnd()) == overview::OVERVIEW
    }

    fn cursor(&self) -> Option<Vec2> {
        cursor().map(|at| vec2(at.x.into(), at.y.into()))
    }

    fn pointed_at(&self) -> Option<Handle> {
        if is_mouse_busy() {
            return None;
        }
        let at = cursor()?;
        // SAFETY: this only takes numbers and asks for handles, and Windows does not ask other
        // programs for that.
        let (hwnd, is_enabled) = unsafe {
            let hwnd = GetAncestor(WindowFromPoint(at), GA_ROOT);
            (hwnd, IsWindowEnabled(hwnd) != 0)
        };
        if is_own(hwnd) && !is_desktop(hwnd) {
            let has_tabs = class_of(hwnd) == bars::TABS;
            return has_tabs.then(|| bars::window_below(hwnd)).flatten();
        }
        (!hwnd.is_null() && is_enabled).then(|| hwnd.into())
    }

    fn claim(&mut self, window: Handle, look: &Look) -> bool {
        home::claim(window, look)
    }

    fn place(&mut self, window: Handle, outer: Rect) {
        self.glider.place(window, outer, place);
    }

    fn place_maximised(&mut self, window: Handle, outer: Rect) {
        self.glider.place(window, outer, place_maximised);
    }

    fn glide(&mut self, window: Handle, outer: Rect, pace: Pace) {
        self.glider.send(window, outer, pace);
    }

    fn slide(&mut self, window: Handle, way: Way, slide: Slide) {
        self.glider.slide(window, way, &slide);
    }

    fn is_sliding(&self, screen: Rect) -> bool {
        self.glider.is_sliding(screen)
    }

    fn end_slide(&mut self, screen: Rect) {
        self.glider.end_slide(screen);
    }

    fn hold(&mut self, window: Option<Handle>) {
        self.glider.hold(window);
    }

    fn show_arrows(&mut self, arrows: Option<Arrows>) {
        self.arrows.iter().for_each(|pane| pane.show(arrows));
    }

    fn has_heard(&self, window: Handle) -> bool {
        self.glider.has_asked(window)
    }

    fn move_to(&mut self, window: Handle, corner: Vec2) {
        self.glider.move_to(window, corner);
    }

    fn minimise(&mut self, window: Handle) {
        // SAFETY: Windows checks the handle, and does not wait for the program.
        let minimise = || unsafe { ShowWindowAsync(window.hwnd(), SW_MINIMIZE) };
        self.glider.instead(window, || _ = minimise());
    }

    fn restore(&mut self, window: Handle) {
        // SAFETY: Windows checks the handle, and does not wait for the program.
        let restore = || unsafe { ShowWindowAsync(window.hwnd(), SW_SHOWNOACTIVATE) };
        self.glider.instead(window, || _ = restore());
    }

    fn put_below(&mut self, window: Handle, above: Handle) {
        let flags = SWP_NOMOVE | SWP_NOSIZE;
        set_position(window.hwnd(), above.hwnd(), [0; 4], flags);
    }

    fn set_on_top(&mut self, window: Handle, is_on_top: bool) {
        put_on_top(window.hwnd(), is_on_top);
    }

    fn set_title_bar(&mut self, window: Handle, is_shown: bool) {
        let news = self.news.clone();
        let tell = move || {
            // If nobody listens any more, aura-win is about to end.
            let _ = news.map(|news| news.send(Message::Look));
        };
        match is_shown {
            true => title_bar::put_back(window, tell),
            false => title_bar::take_off(window, tell),
        }
    }

    fn is_on_its_way(&self, window: Handle) -> bool {
        self.glider.is_on_its_way(window)
    }

    fn give_focus(&mut self, window: Option<Handle>) {
        self.hands.give_focus(window);
    }

    fn set_border(&mut self, window: Handle, color: Option<Color>, time: f64) {
        self.tinter.set_border(window, color, time);
    }

    fn set_opacity(&mut self, window: Handle, share: Option<f64>, time: f64) {
        self.tinter.set_opacity(window, share, time);
    }

    fn show_bars(&mut self, bars: Bars) {
        if let Some(windows) = &mut self.bars {
            windows.show(bars);
        }
    }

    fn is_overview_there(&self) -> bool {
        self.overview.as_ref().is_some_and(OverviewWindow::is_there)
    }

    fn show_overview(&mut self, overview: Overview) {
        if overview.is_open {
            // Otherwise one would see them glide in front of it.
            self.glider.finish();
        }
        if let Some(window) = &self.overview {
            window.show(overview);
        }
    }

    fn close(&mut self, window: Handle) {
        // SAFETY: Windows checks the handle, and does not wait for the program.
        unsafe { PostMessageW(window.hwnd(), WM_CLOSE, 0, 0) };
    }

    fn move_cursor(&mut self, to: Vec2) {
        // SAFETY: this only takes numbers.
        unsafe { SetCursorPos(to.x.round() as i32, to.y.round() as i32) };
    }

    fn run(&mut self, command: &str) {
        process::run(command);
    }

    fn lock(&mut self) -> Result<()> {
        screens::lock()
    }

    fn switch_screens_off(&mut self) -> Result<()> {
        screens::switch_off()
    }
}
