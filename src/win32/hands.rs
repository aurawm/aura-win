//! Gives the focus to windows, on a thread of its own.
//!
//! There is no call for this that does not wait: with a program that hangs, Windows takes a
//! tenth of a second or longer to come back. Nobody else has to wait for that here.

use std::mem::{size_of, zeroed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_MOUSE, IsWindowEnabled, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetLastActivePopup, GetShellWindow, SetForegroundWindow,
};

use super::screens;
use crate::manager::Handle;

pub struct Hands(Sender<Option<Handle>>);

impl Hands {
    pub fn new() -> Self {
        let (sender, receiver) = channel();
        let thread = thread::Builder::new().name("hands".into());
        if let Err(err) = thread.spawn(move || work(&receiver)) {
            error!("nobody can give the focus to a window: {err}");
        }
        Self(sender)
    }

    /// To a window, or to the desktop.
    pub fn give_focus(&self, window: Option<Handle>) {
        if self.0.send(window).is_err() {
            error!("nobody gives the focus to a window any more");
        }
    }
}

fn work(requests: &Receiver<Option<Handle>>) {
    while let Ok(first) = requests.recv() {
        // Only the last one still matters.
        let window = requests.try_iter().last().unwrap_or(first);
        // SAFETY: this only asks for a handle.
        let hwnd = window.map_or_else(|| unsafe { GetShellWindow() }, Handle::hwnd);
        if !hwnd.is_null() {
            activate(hwnd);
        }
    }
}

fn activate(hwnd: HWND) {
    // SAFETY: the input is a complete movement of the mouse by nothing. Windows checks the
    // handles, which may belong to windows that are gone by now.
    unsafe {
        // While a window shows a dialog it cannot have the focus itself.
        let target = match IsWindowEnabled(hwnd) {
            0 => GetLastActivePopup(hwnd),
            _ => hwnd,
        };
        // Windows only listens to the program that had the last input. But that would also
        // switch the screens on.
        if !screens::are_dark() {
            let mut input: INPUT = zeroed();
            input.r#type = INPUT_MOUSE;
            SendInput(1, &raw const input, size_of::<INPUT>() as i32);
        }
        SetForegroundWindow(target);
    }
}
