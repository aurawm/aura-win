//! What is behind all windows. Explorer never runs on these desktops.

use std::ptr::{null, null_mut};

use aura_win::geom::vec2;
use aura_win::manager::{Handle, Os};
use aura_win::win32;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWL_EXSTYLE, GetWindowLongW, HWND_BOTTOM, HWND_TOPMOST,
    PostMessageW, SC_CLOSE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowPos, WM_SYSCOMMAND, WS_EX_NOACTIVATE, WS_POPUP,
};
use windows_sys::core::w;

use crate::photo::{HOLE, Photo};
use crate::stage::{Stage, is_behind, until, wait};

const WITH: &str = "wallpaper = true";
const WITHOUT: &str = "wallpaper = false";

#[link(name = "user32")]
unsafe extern "system" {
    /// What Explorer does when it starts. It is not in the list of what programs can count on.
    fn SetShellWindow(window: HWND) -> i32;
}

/// Stands in for Explorer, as far as Windows can tell. Belongs to the thread that makes it.
struct Shell(HWND);

impl Shell {
    fn new() -> Self {
        // SAFETY: the class is one of Windows, and both texts end with a zero.
        unsafe {
            let (class, title, nobody) = (w!("Static"), w!("shell"), null_mut());
            let window = CreateWindowExW(
                0,
                class,
                title,
                WS_POPUP,
                0,
                0,
                9,
                9,
                nobody,
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!window.is_null());
            assert_ne!(SetShellWindow(window), 0, "there is another one");
            Self(window)
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        unsafe { DestroyWindow(self.0) };
    }
}

/// The only one there is.
fn background(stage: &Stage) -> Handle {
    until("there is a background", || stage.backgrounds().len() == 1);
    stage.backgrounds()[0]
}

#[test]
fn without_explorer_there_is_a_background_behind_everything() {
    let stage = Stage::with(WITH, 2);
    let background = background(&stage);
    until("they are tiles", || stage.is_settled(&["app 0", "app 1"]));
    until("there is a bar", || stage.screen_bars().len() == 1);
    let place = stage.os.look(background).unwrap().outer;
    let screens = stage.os.monitors();
    let whole = screens
        .iter()
        .map(|it| it.area)
        .reduce(|a, b| a.around(b))
        .unwrap();
    assert_eq!(place, whole);
    let others = [stage.window("app 0"), stage.window("app 1")];
    for front in others.into_iter().chain(stage.screen_bars()) {
        until("it is behind", || is_behind(front, background));
    }
    // For the manager it is the desktop, and nothing that it would have to find a place for.
    assert!(stage.os.is_desktop(background));
    assert_eq!(stage.state()["windows"].as_array().unwrap().len(), 2);
    // An empty workspace has to be able to have the focus, or a window out of sight would keep it.
    // SAFETY: Windows checks the handle.
    let kind = unsafe { GetWindowLongW(background.0 as HWND, GWL_EXSTYLE) } as u32;
    assert_eq!(kind & WS_EX_NOACTIVATE, 0);
}

#[test]
fn a_background_makes_way_for_explorer_and_comes_back() {
    let stage = Stage::with(WITH, 1);
    background(&stage);
    let shell = Shell::new();
    until("it is gone", || stage.backgrounds().is_empty());
    drop(shell);
    background(&stage);
}

#[test]
fn a_background_goes_when_nobody_wants_it_and_after_a_crash() {
    let mut stage = Stage::with(WITHOUT, 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    wait(1.5);
    assert!(stage.backgrounds().is_empty());
    stage.rewrite_config(WITH);
    stage.act("reload");
    background(&stage);
    stage.rewrite_config(WITHOUT);
    stage.act("reload");
    until("it is gone", || stage.backgrounds().is_empty());
    stage.rewrite_config(WITH);
    stage.act("reload");
    background(&stage);
    stage.kill();
    until("a crash leaves none behind", || {
        stage.backgrounds().is_empty()
    });
}

/// Small tools that belong on the desktop go behind everything themselves. With Explorer they stay
/// in front of the wallpaper all the same.
#[test]
fn no_window_gets_lost_behind_the_background() {
    let stage = Stage::with(WITH, 1);
    let background = background(&stage);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let window = stage.window("app 0");
    let flags = SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { SetWindowPos(window.0 as HWND, HWND_BOTTOM, 0, 0, 0, 0, flags) };
    wait(0.1);
    until("one can see it", || is_behind(window, background));
}

/// Windows puts whatever gets the focus in front of everything.
#[test]
fn the_background_cannot_come_to_the_front() {
    let stage = Stage::with(WITH, 1);
    let background = background(&stage);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let window = stage.window("app 0");
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // Windows does nothing at all if another program only asks for `HWND_TOP`.
    // SAFETY: Windows checks the handle.
    let is_done = unsafe { SetWindowPos(background.0 as HWND, HWND_TOPMOST, 0, 0, 0, 0, flags) };
    assert_ne!(is_done, 0);
    assert!(is_behind(window, background));
}

/// Alt+f4 is for the window with the focus. On an empty workspace that is this one.
#[test]
fn alt_f4_on_the_background_does_not_end_aura_win() {
    let stage = Stage::with(WITH, 1);
    let background = background(&stage);
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { PostMessageW(background.0 as HWND, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
    wait(0.5);
    assert!(win32::ask("state").is_ok());
    assert_eq!(stage.backgrounds(), [background]);
}

/// What one sees next to the pictures of windows that glide is the same as before and after.
#[test]
fn windows_glide_in_front_of_the_background() {
    let stage = Stage::with(&format!("{WITH}\n[layout]\nglide-time = 1000"), 2);
    let background = background(&stage);
    until("they are tiles", || stage.is_settled(&["app 0", "app 1"]));
    // Between the windows and the edge of the screen, where none of them ever is.
    let beside = stage.usable().min() + vec2(3.0, 300.0);
    let seen = || Photo::of(&stage, background).unwrap().at(beside);
    until("it is drawn", || {
        let before = seen();
        wait(0.1);
        before != HOLE && before == seen()
    });
    stage.act("toggle-split");
    until("there is a curtain", || !stage.curtains().is_empty());
    wait(0.3);
    let curtain = stage.curtains()[0];
    let photo = Photo::of(&stage, curtain).unwrap();
    assert_eq!(photo.at(beside), seen(), "{:06x}", photo.at(beside));
}

/// Whoever runs the tests sees the same screens, and may have a taskbar there.
#[test]
fn a_desktop_that_nobody_sees_does_not_change_the_screens() {
    let stage = Stage::with(WITH, 1);
    let before = stage.os.monitors();
    println!("{before:?}");
    // It would have done so by then.
    wait(6.5);
    assert_eq!(stage.os.monitors(), before);
}
