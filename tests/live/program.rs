//! A program with windows that can be told to misbehave. It is this same test binary,
//! started again on another desktop.

use std::cell::Cell;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, GdiFlush, HDC};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTUPINFOW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetKeyboardState, VK_ESCAPE, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_STYLE,
    GWLP_USERDATA, GetClientRect, GetMessageW, GetPropW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowLongW, GetWindowRect, HTCAPTION, HWND_TOPMOST, IsZoomed, MINMAXINFO, MSG,
    PostMessageW, RegisterClassW, SC_MOVE, SC_SIZE, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetPropW, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateMessage, WINDOWPOS, WM_APP, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_KEYDOWN, WM_LBUTTONUP, WM_NCCALCSIZE, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING, WNDCLASSW,
    WS_DLGFRAME, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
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

/// Has Windows itself move or resize the window, as if somebody had taken hold of the title
/// bar (`wparam` 0) or an edge (one of the `WMSZ_` numbers). Windows takes half a second to
/// be sure of the title bar. It only listens to the real mouse, which nobody here touches,
/// so [`PULL`] says where the window goes meanwhile.
pub const TAKE: u32 = WM_APP + 9;
/// Puts the window somewhere: the size in `wparam` and the corner in `lparam`.
pub const PULL: u32 = WM_APP + 10;
/// Lets go of the window where it is.
pub const RELEASE: u32 = WM_APP + 11;
/// Presses the escape key, and Windows puts the window back.
pub const CANCEL: u32 = WM_APP + 12;
/// Windows keeps the cursor away from bars meanwhile, and that is the real cursor although
/// the desktop is another one. This ends that.
const FREE: u32 = WM_APP + 13;
/// From now on it takes `wparam` milliseconds to draw what is new on a window that gets larger, and
/// one sees [`UNFINISHED`] there meanwhile.
pub const DAWDLE: u32 = WM_APP + 14;
pub const UNFINISHED: u32 = 0x00ff_00ff;
/// Puts the window in front of all usual ones for good.
pub const ON_TOP: u32 = WM_APP + 15;
/// From now on nobody who asks as usual can move the window as long as it is maximised. Browsers do
/// that.
pub const PROUD: u32 = WM_APP + 16;
/// From now on the program itself draws all of the window, and also where the title bar was.
/// Windows still says that there is one.
pub const OWN_TITLE_BAR: u32 = WM_APP + 17;
/// Has the window fill the screen (`wparam` 1) as games and video players do, or go back (0).
pub const FILL: u32 = WM_APP + 18;
/// Has Windows draw a title bar and edges, whatever was there before.
pub const NEW_FRAME: u32 = WM_APP + 19;
/// Has the window lose the button that maximises it, or all of its buttons (`wparam` 1).
pub const NO_BUTTON: u32 = WM_APP + 20;
/// Windows says with this that a window gets maximised or restored, but only to programs.
const STATE_CHANGES: u32 = 0x8000;
/// What a window has once Windows has taken it out of the hand, although nobody has let go.
pub const LOST: PCWSTR = w!("AuraWinTestLost");
const COLOR: PCWSTR = w!("AuraWinTestColor");

thread_local! {
    /// Where the window that was let go belongs. Windows would have it follow the cursor.
    static LET_GO: Cell<Option<RECT>> = const { Cell::new(None) };
    /// Whether a window is meant to be in the hand. Windows sometimes ends the loop before
    /// anybody has let go, and then the window is taken again.
    static IS_HELD: Cell<bool> = const { Cell::new(false) };
    /// How long it takes to draw something, in milliseconds.
    static EFFORT: Cell<u64> = const { Cell::new(0) };
    static IS_PROUD: Cell<bool> = const { Cell::new(false) };
    /// The window with a title bar of its own, as a number.
    static HAS_OWN: Cell<isize> = const { Cell::new(0) };
    /// What the window was like before it has filled the screen.
    static BEFORE: Cell<Option<(u32, RECT)>> = const { Cell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The colour that fills the window with this number, as Windows writes it.
pub fn color(number: usize) -> u32 {
    let part = |shift: usize| (((number + 1) >> shift) as u32 & 3) * 60 + 50;
    part(0) | part(2) << 8 | part(4) << 16
}

fn fill(hwnd: HWND, dc: HDC, color: u32) {
    // SAFETY: this is the thread that the window belongs to, and the brush goes away after its
    // only use.
    unsafe {
        let mut inside: RECT = zeroed();
        GetClientRect(hwnd, &raw mut inside);
        let brush = CreateSolidBrush(color);
        FillRect(dc, &raw const inside, brush);
        DeleteObject(brush);
        GdiFlush();
    }
}

fn draw(hwnd: HWND, dc: HDC) {
    if EFFORT.get() > 0 {
        fill(hwnd, dc, UNFINISHED);
        std::thread::sleep(std::time::Duration::from_millis(EFFORT.get()));
    }
    // SAFETY: Windows checks the handle, and the name ends with a zero.
    fill(hwnd, dc, unsafe { GetPropW(hwnd, COLOR) } as usize as u32);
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
        SetPropW(hwnd, COLOR, color(number) as usize as HWND);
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

fn put_on_top(hwnd: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: this is the thread that the window belongs to.
    unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
}

fn style_of(hwnd: HWND) -> u32 {
    // SAFETY: Windows checks the handle.
    unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 }
}

/// Nothing for a window that stays where it is.
fn set_style(hwnd: HWND, style: u32, place: Option<RECT>) {
    let stays = match place {
        Some(_) => 0,
        None => SWP_NOMOVE | SWP_NOSIZE,
    };
    let flags = SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE | stays;
    let RECT {
        left: x,
        top: y,
        right,
        bottom,
    } = place.unwrap_or_default();
    // SAFETY: this is the thread that the window belongs to.
    unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            right - x,
            bottom - y,
            flags,
        );
    }
}

fn fill_screen(hwnd: HWND) {
    // SAFETY: this is the thread that the window belongs to, and Windows only writes to a
    // rectangle that is ours. The others are only numbers.
    let (place, screen) = unsafe {
        let mut place: RECT = zeroed();
        GetWindowRect(hwnd, &raw mut place);
        let [right, bottom] = [SM_CXSCREEN, SM_CYSCREEN].map(|side| GetSystemMetrics(side));
        let screen = RECT {
            left: 0,
            top: 0,
            right,
            bottom,
        };
        (place, screen)
    };
    let style = style_of(hwnd);
    BEFORE.set(Some((style, place)));
    set_style(hwnd, style & !WS_OVERLAPPEDWINDOW | WS_POPUP, Some(screen));
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        FREEZE => std::thread::sleep(std::time::Duration::from_millis(wparam as u64)),
        DAWDLE => EFFORT.set(wparam as u64),
        WM_ERASEBKGND => {
            draw(hwnd, wparam as HDC);
            return 1;
        }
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
        BARE => set_style(hwnd, style_of(hwnd) & !WS_DLGFRAME, None),
        OWN_TITLE_BAR => {
            HAS_OWN.set(hwnd as isize);
            set_style(hwnd, style_of(hwnd), None);
        }
        // What is inside is all of it.
        WM_NCCALCSIZE if wparam != 0 && HAS_OWN.get() == hwnd as isize => {}
        FILL if wparam != 0 => fill_screen(hwnd),
        FILL => {
            if let Some((style, place)) = BEFORE.take() {
                set_style(hwnd, style, Some(place));
            }
        }
        NO_BUTTON => {
            let buttons = match wparam {
                0 => WS_MAXIMIZEBOX,
                _ => WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU,
            };
            set_style(hwnd, style_of(hwnd) & !buttons, None);
        }
        NEW_FRAME => set_style(hwnd, style_of(hwnd) | WS_OVERLAPPEDWINDOW, None),
        ON_TOP => put_on_top(hwnd),
        PROUD => IS_PROUD.set(true),
        // SAFETY: this is the thread that the window belongs to.
        LEAST => drop(unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, wparam as isize) }),
        TAKE => take(hwnd, wparam),
        PULL => pull(hwnd, wparam, lparam),
        RELEASE => release(hwnd),
        CANCEL => {
            IS_HELD.set(false);
            // SAFETY: as above.
            unsafe { PostMessageW(hwnd, WM_KEYDOWN, VK_ESCAPE.into(), 0) };
        }
        // It does what it wants to do about the cursor only after this.
        // SAFETY: as above.
        WM_ENTERSIZEMOVE => drop(unsafe { PostMessageW(hwnd, FREE, 0, 0) }),
        // SAFETY: this takes no rectangle.
        FREE => drop(unsafe { ClipCursor(std::ptr::null()) }),
        // SAFETY: as above. For this message Windows passes on such a structure.
        WM_WINDOWPOSCHANGING => unsafe {
            let change = &mut *(lparam as *mut WINDOWPOS);
            stay(change);
            if IS_PROUD.get() && IsZoomed(hwnd) != 0 && change.flags & STATE_CHANGES == 0 {
                change.flags |= SWP_NOMOVE | SWP_NOSIZE;
            }
            // This is what makes sure of the least size.
            return DefWindowProcW(hwnd, message, wparam, lparam);
        },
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

/// Two numbers in one, as Windows does it.
pub fn pack(a: f64, b: f64) -> usize {
    let low = |value: f64| value.round() as i32 as u16 as usize;
    low(a) | low(b) << 16
}

/// Has this thread, and nobody else, believe that the left mouse button is down. Windows ends
/// the loop at once if it is not.
fn press(is_down: bool) {
    let mut keys = [0_u8; 256];
    keys[VK_LBUTTON as usize] = if is_down { 0x80 } else { 0 };
    // SAFETY: Windows reads as many bytes as there are.
    unsafe { SetKeyboardState(keys.as_ptr()) };
}

fn take(hwnd: HWND, edge: usize) {
    let what = match edge {
        0 => SC_MOVE as usize | HTCAPTION as usize,
        edge => SC_SIZE as usize | edge,
    };
    IS_HELD.set(true);
    press(true);
    // SAFETY: this is the thread that the window belongs to. This only returns once nobody holds
    // it any more, and all other messages arrive meanwhile.
    unsafe { DefWindowProcW(hwnd, WM_SYSCOMMAND, what, 0) };
    if IS_HELD.replace(false) {
        // SAFETY: as above. The window itself is only a handle that is not empty.
        unsafe { SetPropW(hwnd, LOST, hwnd) };
    }
    LET_GO.set(None);
}

fn release(hwnd: HWND) {
    // SAFETY: this is the thread that the window belongs to, and Windows only writes to a
    // rectangle that is ours.
    unsafe {
        let mut place: RECT = zeroed();
        GetWindowRect(hwnd, &raw mut place);
        // Otherwise the loop is over, and nobody would let it move again.
        LET_GO.set(IS_HELD.replace(false).then_some(place));
        press(false);
        PostMessageW(hwnd, WM_LBUTTONUP, 0, 0);
    }
}

fn stay(change: &mut WINDOWPOS) {
    if let Some(place) = LET_GO.get() {
        (change.x, change.y) = (place.left, place.top);
        change.cx = place.right - place.left;
        change.cy = place.bottom - place.top;
    }
}

fn pull(hwnd: HWND, size: usize, corner: isize) {
    let unpack = |both: usize| [both as u16 as i16, (both >> 16) as u16 as i16].map(i32::from);
    let ([w, h], [x, y]) = (unpack(size), unpack(corner as usize));
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: this is the thread that the window belongs to.
    unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, flags) };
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
