//! The icon of aura-win, on a taskbar that is one only for these tests. The real one never hears of
//! an icon on another desktop.

use std::cell::OnceCell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};
use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, IsWindow,
    IsWindowVisible, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    WM_CLOSE, WM_CONTEXTMENU, WM_COPYDATA, WM_DESTROY, WM_KEYDOWN, WNDCLASSW, WS_POPUP,
};
use windows_sys::core::w;

use crate::stage::{Stage, is_close, until, wait};

/// An icon as the taskbar knows it.
#[derive(Debug, Clone, PartialEq)]
struct Icon {
    window: isize,
    number: u32,
    message: u32,
    has_picture: bool,
    text: String,
    version: u32,
}

type Icons = Arc<Mutex<Vec<Icon>>>;

thread_local! {
    static ICONS: OnceCell<Icons> = const { OnceCell::new() };
}

/// How Windows passes something on from one program to another.
#[repr(C)]
struct CopyData {
    kind: usize,
    size: u32,
    data: *const c_void,
}

/// What it says about an icon. This is not documented, but has been the same for decades.
#[repr(C)]
#[derive(Clone, Copy)]
struct Note {
    signature: u32,
    what: u32,
    size: u32,
    window: u32,
    number: u32,
    flags: u32,
    message: u32,
    picture: u32,
    text: [u16; 128],
    state: [u32; 2],
    info: [u16; 256],
    version: u32,
}

fn hear(note: &Note, icons: &mut Vec<Icon>) -> bool {
    let is_it = |icon: &Icon| (icon.window, icon.number) == (note.window as isize, note.number);
    let place = icons.iter().position(is_it);
    let end = note.text.iter().position(|letter| *letter == 0);
    let new = Icon {
        window: note.window as isize,
        number: note.number,
        message: note.message,
        has_picture: note.picture != 0,
        text: String::from_utf16_lossy(&note.text[..end.unwrap_or(0)]),
        version: 0,
    };
    match (note.what, place) {
        (NIM_ADD, None) => icons.push(new),
        (NIM_MODIFY, Some(place)) => icons[place] = new,
        (NIM_DELETE, Some(place)) => drop(icons.remove(place)),
        (NIM_SETVERSION, Some(place)) => icons[place].version = note.version,
        _ => return false,
    }
    true
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Windows passes on such a structure with this message, and it is there until this
    // returns. The size says whether a note fits in there.
    unsafe {
        match message {
            WM_COPYDATA => {
                let copy = &*(lparam as *const CopyData);
                if copy.kind != 1 || (copy.size as usize) < size_of::<Note>() {
                    return 0;
                }
                let note = copy.data.cast::<Note>().read_unaligned();
                let hear = |icons: &Icons| hear(&note, &mut icons.lock().unwrap());
                ICONS.with(|icons| icons.get().is_some_and(hear)).into()
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

/// A taskbar that nobody sees. It forgets all icons when it goes away.
struct Taskbar {
    icons: Icons,
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Taskbar {
    fn new(stage: &Stage) -> Self {
        let (icons, desktop) = (Icons::default(), stage.desktop() as isize);
        let (own, (ready, window)) = (icons.clone(), channel());
        let thread = thread::spawn(move || {
            ICONS.with(|icons| icons.set(own).unwrap());
            Stage::go_to(desktop as *mut c_void);
            ready.send(new_window() as isize).unwrap();
            // SAFETY: Windows only writes to a message that is ours.
            unsafe {
                let mut message = zeroed();
                while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&raw const message);
                }
            }
        });
        let window = window.recv().unwrap();
        assert_ne!(window, 0, "there is no taskbar");
        Self {
            icons,
            window,
            thread: Some(thread),
        }
    }

    fn icons(&self) -> Vec<Icon> {
        self.icons.lock().unwrap().clone()
    }

    /// The only one, once it is complete.
    fn icon(&self) -> Icon {
        until("there is an icon", || {
            self.icons().iter().any(|icon| icon.version == 4)
        });
        let icons = self.icons();
        assert_eq!(icons.len(), 1, "{icons:?}");
        icons[0].clone()
    }

    /// Does something to the icon as somebody with a mouse would, at this point.
    fn touch(&self, event: u32, [x, y]: [u16; 2]) {
        let icon = self.icon();
        let what = event | icon.number << 16;
        let at = u32::from(x) | u32::from(y) << 16;
        // SAFETY: this only takes numbers, and Windows checks the window.
        unsafe {
            PostMessageW(
                icon.window as HWND,
                icon.message,
                at as usize,
                what as isize,
            )
        };
    }

    /// Opens the menu, and presses these keys there.
    fn choose(&self, event: u32, keys: &[u16]) {
        self.touch(event, [300, 200]);
        until("there is a menu", || menu().is_some());
        for key in keys {
            // SAFETY: as above. While a menu is open it gets the keys of its thread.
            unsafe {
                let icon = self.icon().window as HWND;
                PostMessageW(icon, WM_KEYDOWN, usize::from(*key), 0)
            };
        }
        until("the menu is gone", || menu().is_none());
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        // SAFETY: this is our own window, and Windows checks it.
        unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
        self.thread.take().map(JoinHandle::join);
    }
}

fn new_window() -> HWND {
    let class = w!("Shell_TrayWnd");
    // SAFETY: the texts end with a zero, and the callback lives as long as this program. If the
    // class is there already, it is the same one.
    unsafe {
        let mut kind: WNDCLASSW = zeroed();
        kind.lpfnWndProc = Some(procedure);
        kind.lpszClassName = class;
        RegisterClassW(&raw const kind);
        let (nobody, program) = (null_mut(), null_mut());
        CreateWindowExW(
            0,
            class,
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            nobody,
            null_mut(),
            program,
            null(),
        )
    }
}

/// The menu that is open on this desktop.
fn menu() -> Option<HWND> {
    // SAFETY: the text ends with a zero, and Windows checks the handle.
    unsafe {
        let menu = FindWindowW(w!("#32768"), null());
        (!menu.is_null() && IsWindowVisible(menu) != 0).then_some(menu)
    }
}

#[test]
fn it_has_an_icon_that_goes_away_with_it() {
    let mut stage = Stage::new("");
    let taskbar = Taskbar::new(&stage);
    stage.open("app", 2);
    let before = ["app 0", "app 1"].map(|title| stage.look(title).outer);
    stage.start();
    let icon = taskbar.icon();
    assert!(icon.has_picture && icon.text == "aura-win", "{icon:?}");
    // "Quit" is the last one.
    taskbar.choose(WM_CONTEXTMENU, &[VK_UP, VK_RETURN]);
    until("the icon is gone", || taskbar.icons().is_empty());
    until("both are where they were", || {
        let now = ["app 0", "app 1"].map(|title| stage.look(title).outer);
        let mut pairs = now.iter().zip(&before);
        pairs.all(|(now, before)| is_close(*now, *before))
    });
    // The icon goes a moment before its window.
    until("its window is gone as well", || {
        // SAFETY: Windows checks the handle.
        unsafe { IsWindow(icon.window as HWND) == 0 }
    });
}

#[test]
fn a_click_opens_the_same_menu_as_often_as_one_likes() {
    let stage = Stage::with("", 1);
    let taskbar = Taskbar::new(&stage);
    let icon = {
        // It has started before there was a taskbar, as it can happen when somebody signs in.
        wait(0.3);
        assert!(taskbar.icons().is_empty());
        say_that_there_is_a_taskbar(&stage);
        taskbar.icon()
    };
    for event in [NIN_SELECT, NIN_SELECT | 1, WM_CONTEXTMENU] {
        taskbar.choose(event, &[VK_ESCAPE]);
    }
    // While it is open, another click changes nothing.
    taskbar.touch(NIN_SELECT, [300, 200]);
    until("there is a menu", || menu().is_some());
    taskbar.touch(WM_CONTEXTMENU, [300, 200]);
    wait(0.2);
    taskbar.choose(NIN_SELECT, &[VK_ESCAPE]);
    // "Overview" is the first one.
    taskbar.choose(NIN_SELECT, &[VK_DOWN, VK_RETURN]);
    until("one sees all workspaces", || !stage.overviews().is_empty());
    stage.act("overview");
    assert_eq!(taskbar.icon(), icon);
}

/// Whoever is gone cannot do that any more.
#[test]
fn no_icon_stays_if_somebody_ends_it_by_force() {
    let mut stage = Stage::new("");
    let taskbar = Taskbar::new(&stage);
    stage.start();
    let window = taskbar.icon().window as HWND;
    // The second process has to be there, and to know which icon there is.
    until("somebody watches over it", || stage.processes() >= 2);
    wait(0.5);
    stage.kill();
    // SAFETY: Windows checks the handle.
    until("it is gone", || unsafe { IsWindow(window) } == 0);
    until("its icon is gone", || taskbar.icons().is_empty());
}

/// As Explorer does it for all programs.
fn say_that_there_is_a_taskbar(stage: &Stage) {
    // SAFETY: the text ends with a zero, and the rest are numbers. Only windows on our own desktop
    // hear of it.
    unsafe {
        let message = RegisterWindowMessageW(w!("TaskbarCreated"));
        let window = stage.icon_window().expect("it has a window for its icon");
        PostMessageW(window, message, 0, 0);
    }
}

#[test]
fn it_comes_back_when_explorer_has_started_again() {
    let mut stage = Stage::new("");
    let first = Taskbar::new(&stage);
    stage.start();
    let icon = first.icon();
    drop(first);
    let second = Taskbar::new(&stage);
    wait(0.3);
    assert!(second.icons().is_empty());
    say_that_there_is_a_taskbar(&stage);
    assert_eq!(second.icon(), icon);
}
