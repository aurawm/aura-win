//! A program with windows that can be told to misbehave. It is this same test binary,
//! started again on another desktop.

use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_STYLE, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, GetWindowLongW, MINMAXINFO, MSG, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowLongW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WM_APP, WM_GETMINMAXINFO, WNDCLASSW, WS_DLGFRAME, WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows_sys::core::{PCWSTR, w};

/// What to run instead of opening windows.
pub const COMMAND: &str = "AURA_WIN_TEST_COMMAND";
/// Says how many windows the program opens.
pub const WINDOWS: &str = "AURA_WIN_TEST_WINDOWS";
/// The titles of these are "<name> <number>".
pub const NAME: &str = "AURA_WIN_TEST_NAME";
pub const CLASS: PCWSTR = w!("AuraWinTest");

/// Does nothing at all for `wparam` milliseconds.
pub const FREEZE: u32 = WM_APP + 1;
/// Opens and closes `wparam` windows as fast as possible, and changes its title to
/// [`FLOODED`] afterwards.
pub const FLOOD: u32 = WM_APP + 2;
/// Opens another window with the number `wparam`.
pub const OPEN: u32 = WM_APP + 3;
pub const CLOSE: u32 = WM_APP + 4;
/// Calls `ShowWindow` with `wparam`.
pub const SHOW: u32 = WM_APP + 5;
/// Opens a dialog that belongs to the window, with the number `wparam`.
pub const DIALOG: u32 = WM_APP + 6;

pub const FLOODED: &str = "the flood is over";

/// Takes off the title bar, as many programs do to draw their own.
pub const BARE: u32 = WM_APP + 7;
/// From now on the window is at least `wparam` px wide.
pub const LEAST: u32 = WM_APP + 8;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn open(number: usize, owner: HWND) -> HWND {
    let name = std::env::var(NAME).unwrap_or_default();
    let title = wide(&format!("{name} {number}"));
    let place = 100 + (number % 10) as i32 * 20;
    // SAFETY: the class is registered, and the title ends with a zero.
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            place,
            place,
            600,
            400,
            owner,
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        hwnd
    }
}

fn flood(count: usize) {
    for index in 0..count {
        // Every other one looks like a usual window for as long as it exists.
        let style = [WS_POPUP, WS_OVERLAPPEDWINDOW][index % 2];
        // SAFETY: the class is registered, and the window is destroyed again right here.
        unsafe {
            let (module, nothing) = (GetModuleHandleW(std::ptr::null()), std::ptr::null_mut());
            let title = w!("flood");
            let (x, y, w, h) = (10, 10, 50, 50);
            let data = std::ptr::null();
            let hwnd = CreateWindowExW(
                0, CLASS, title, style, x, y, w, h, nothing, nothing, module, data,
            );
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            DestroyWindow(hwnd);
        }
    }
}

fn take_off_title_bar(hwnd: HWND) {
    let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: this is the thread that the window belongs to.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32 & !WS_DLGFRAME;
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, flags);
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        FREEZE => std::thread::sleep(std::time::Duration::from_millis(wparam as u64)),
        FLOOD => {
            flood(wparam);
            let title = wide(FLOODED);
            // SAFETY: the title ends with a zero.
            unsafe { SetWindowTextW(hwnd, title.as_ptr()) };
        }
        OPEN => drop(open(wparam, std::ptr::null_mut())),
        DIALOG => drop(open(wparam, hwnd)),
        // SAFETY: this is the thread that the window belongs to.
        CLOSE => drop(unsafe { DestroyWindow(hwnd) }),
        BARE => take_off_title_bar(hwnd),
        // SAFETY: this is the thread that the window belongs to.
        LEAST => drop(unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, wparam as isize) }),
        // SAFETY: as above. For this message Windows passes on such a structure.
        WM_GETMINMAXINFO => unsafe {
            let info = &mut *(lparam as *mut MINMAXINFO);
            let least = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as i32;
            info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(least);
        },
        // SAFETY: as above.
        SHOW => drop(unsafe { ShowWindow(hwnd, wparam as i32) }),
        // SAFETY: this passes on what Windows has said.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    0
}

pub fn run(count: usize) {
    // SAFETY: the class and the message are complete before Windows gets to see them.
    unsafe {
        let mut class: WNDCLASSW = zeroed();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = GetModuleHandleW(std::ptr::null());
        class.lpszClassName = CLASS;
        RegisterClassW(&raw const class);
        for number in 0..count {
            open(number, std::ptr::null_mut());
        }
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

/// Runs a command like a program that knows nothing about consoles. If Windows opens one, it
/// is hidden: Windows would hand any other over to the terminal of the user, and that shows
/// it on the desktop that everybody sees.
pub fn start(command: &str) {
    let mut command = wide(command);
    // SAFETY: the text ends with a zero, and the size tells Windows which structure this is.
    // Nobody needs the handles any more.
    unsafe {
        let mut startup: STARTUPINFOW = zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESHOWWINDOW;
        startup.wShowWindow = SW_HIDE as u16;
        let mut info: PROCESS_INFORMATION = zeroed();
        let is_there = CreateProcessW(
            std::ptr::null(),
            command.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            0,
            std::ptr::null(),
            std::ptr::null(),
            &raw const startup,
            &raw mut info,
        );
        assert_ne!(is_there, 0, "{}", std::io::Error::last_os_error());
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
    }
}
