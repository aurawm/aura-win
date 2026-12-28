//! The desktop that people see.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GUI_INMOVESIZE, GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetShellWindow, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, PostMessageW, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetCursorPos, SetWindowPos,
    ShowWindowAsync, WM_CLOSE, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};
use windows_sys::core::BOOL;

use super::hands::Hands;
use super::monitors::Monitors;
use super::{home, narrow, process, to_pixels, to_rect};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::manager::{Handle, Look, Monitor, Os};
use crate::rules::Names;

/// Longer titles are cut off. Nobody writes a rule for them.
const LONGEST: usize = 512;
/// How many programs to remember the names of.
const MOST_NAMES: usize = 512;
/// The windows behind all others: the desktop, and what is behind its icons.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

pub struct Win32 {
    hands: Hands,
    monitors: Monitors,
    /// Finding out which program a window belongs to takes longer than all the rest.
    programs: RefCell<HashMap<(Handle, u32), String>>,
}

impl Win32 {
    pub fn new() -> Self {
        Self {
            hands: Hands::new(),
            monitors: Monitors::default(),
            programs: RefCell::new(HashMap::new()),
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
    let [x, y, w, h] = to_pixels(outer);
    set_position(hwnd, std::ptr::null_mut(), [x, y, w, h], SWP_NOZORDER);
}

fn set_position(hwnd: HWND, after: HWND, [x, y, w, h]: [i32; 4], flags: u32) {
    // With this one, Windows does not wait until the program has moved its window.
    let flags = flags | SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    // SAFETY: Windows checks both handles. The windows may be gone by now, which is fine.
    unsafe { SetWindowPos(hwnd, after, x, y, w, h, flags) };
}

unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the vector that `shown_windows` passes on, and nobody else uses it
    // while the windows are counted. Windows checks the handle.
    unsafe {
        if IsWindowVisible(hwnd) != 0 {
            (*(found as *mut Vec<HWND>)).push(hwnd);
        }
    }
    1
}

/// Front to back.
fn shown_windows() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only runs during this call, for which the vector lives.
    unsafe { EnumWindows(Some(collect), (&raw mut found) as LPARAM) };
    found
}

/// The thread and the process of a window.
fn owner_of(hwnd: HWND) -> (u32, u32) {
    let mut process = 0;
    // SAFETY: Windows checks the handle and writes to a number that is ours.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &raw mut process) };
    (thread, process)
}

/// Asks the compositor, which knows without asking the program.
fn attribute<T: Copy>(hwnd: HWND, attribute: DWMWINDOWATTRIBUTE, otherwise: T) -> T {
    let mut value = otherwise;
    // SAFETY: Windows writes at most as many bytes as the value has.
    let result = unsafe {
        let (to, size) = ((&raw mut value).cast(), size_of::<T>() as u32);
        DwmGetWindowAttribute(hwnd, attribute as u32, to, size)
    };
    if result == 0 { value } else { otherwise }
}

/// Whether somebody moves or resizes the window. Windows itself knows, so nothing depends on
/// having heard of the beginning and the end.
fn is_in_hand(hwnd: HWND) -> bool {
    let (thread, _) = owner_of(hwnd);
    // SAFETY: the size tells Windows which structure this is.
    let info = unsafe {
        let mut info: GUITHREADINFO = zeroed();
        info.cbSize = size_of::<GUITHREADINFO>() as u32;
        (thread != 0 && GetGUIThreadInfo(thread, &raw mut info) != 0).then_some(info)
    };
    info.is_some_and(|info| info.flags & GUI_INMOVESIZE != 0 && info.hwndMoveSize == hwnd)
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
    Some(Look {
        is_shown,
        is_cloaked: attribute(hwnd, DWMWA_CLOAKED, 0_u32) != 0,
        is_minimised,
        is_maximised,
        is_in_hand: is_in_hand(hwnd),
        is_child: style & WS_CHILD != 0,
        is_tool: extended & WS_EX_TOOLWINDOW != 0 && !is_app,
        is_inert: extended & WS_EX_NOACTIVATE != 0 && !is_app,
        has_caption: style & WS_CAPTION == WS_CAPTION,
        can_resize: style & WS_THICKFRAME != 0,
        has_buttons: style & (WS_MINIMIZEBOX | WS_MAXIMIZEBOX) != 0,
        owner: (!owner.is_null()).then(|| owner.into()),
        outer,
        frame: if frame.area() > 0.0 { frame } else { outer },
    })
}

fn class_of(hwnd: HWND) -> String {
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

/// The file name of a program, without ".exe". Empty if Windows does not say.
fn program_of(process: u32) -> String {
    let mut buffer = [0; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the process is closed again, and Windows gets the length of the buffer.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return String::new();
        }
        let to = buffer.as_mut_ptr();
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, to, &raw mut length);
        CloseHandle(handle);
    }
    let path = narrow(&buffer);
    let file = path.rsplit('\\').next().unwrap_or_default();
    let is_exe = file.to_ascii_lowercase().ends_with(".exe");
    file[..file.len() - if is_exe { 4 } else { 0 }].to_owned()
}

impl Os for Win32 {
    fn windows(&self) -> Vec<Handle> {
        // SAFETY: this only asks for a number.
        let own = unsafe { GetCurrentProcessId() };
        let all = shown_windows().into_iter();
        // Those of aura-win itself are messages.
        let others = all.filter(|hwnd| owner_of(*hwnd).1 != own);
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
        // SAFETY: this only asks for a handle.
        let is_shell = unsafe { GetShellWindow() } == window.hwnd();
        is_shell || DESKTOP_CLASSES.contains(&class_of(window.hwnd()).as_str())
    }

    fn cursor(&self) -> Option<Vec2> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY: Windows writes to a point that is ours.
        let is_known = unsafe { GetCursorPos(&raw mut point) } != 0;
        is_known.then(|| vec2(point.x.into(), point.y.into()))
    }

    fn claim(&mut self, window: Handle, look: &Look) -> bool {
        home::claim(window, look)
    }

    fn place(&mut self, window: Handle, outer: Rect) {
        place(window.hwnd(), outer);
    }

    fn move_to(&mut self, window: Handle, corner: Vec2) {
        let [x, y, ..] = to_pixels(Rect::from_min_size(corner, Vec2::ZERO));
        let flags = SWP_NOZORDER | SWP_NOSIZE;
        set_position(window.hwnd(), std::ptr::null_mut(), [x, y, 0, 0], flags);
    }

    fn unmaximise(&mut self, window: Handle, outer: Rect) {
        // SAFETY: Windows checks the handle, and does not wait for the program.
        unsafe { ShowWindowAsync(window.hwnd(), SW_SHOWNOACTIVATE) };
        place(window.hwnd(), outer);
    }

    fn put_below(&mut self, window: Handle, above: Handle) {
        let flags = SWP_NOMOVE | SWP_NOSIZE;
        set_position(window.hwnd(), above.hwnd(), [0; 4], flags);
    }

    fn give_focus(&mut self, window: Option<Handle>) {
        self.hands.give_focus(window);
    }

    fn set_border(&mut self, window: Handle, color: Option<Color>) {
        // Windows has blue first.
        let color = color.map(|Color([r, g, b])| u32::from_be_bytes([0, b, g, r]));
        home::set_border(window, color);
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
}
