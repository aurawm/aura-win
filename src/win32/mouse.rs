//! Hears that somebody moves the mouse.
//!
//! A hook would hold up every movement until it is done with it. So this asks Windows for a copy
//! of what the mouse sends ("raw input"), and nobody waits for that. As with windows, it only
//! says that somebody should look: where the cursor is then is all that counts.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::{
    RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PM_REMOVE, PeekMessageW,
    PostThreadMessageW, WM_APP, WM_INPUT,
};

use super::run::Message;
use super::wide;

/// Whether to listen is in `wparam`.
const LISTEN: u32 = WM_APP + 1;
/// A mouse sends up to some thousand movements a second. Somebody looks once for all that arrive
/// in this time.
const PAUSE: Duration = Duration::from_millis(15);
/// What Windows calls a mouse: a kind of device for a desktop, and which one.
const MOUSE: (u16, u16) = (1, 2);

/// Tells the thread with the mouse whether anybody wants to know.
pub struct Mouse {
    thread: u32,
}

impl Mouse {
    pub fn new(sender: Sender<Message>) -> Result<Self> {
        let (ready, is_ready) = channel();
        let work = move || {
            let window = invisible_window();
            // SAFETY: this only asks for a number.
            let _ = ready.send((!window.is_null()).then(|| unsafe { GetCurrentThreadId() }));
            if !window.is_null() {
                pump(window, &sender);
            }
        };
        let thread = thread::Builder::new().name("mouse".into());
        thread.spawn(work).context("cannot listen to the mouse")?;
        match is_ready.recv().context("cannot listen to the mouse")? {
            Some(thread) => Ok(Self { thread }),
            None => bail!("there is no window to listen to the mouse with"),
        }
    }

    pub fn listen(&self, is_wanted: bool) {
        // SAFETY: this only takes numbers. The thread has a queue, because it has a window.
        if unsafe { PostThreadMessageW(self.thread, LISTEN, is_wanted.into(), 0) } == 0 {
            error!("nobody listens to the mouse any more");
        }
    }
}

/// Windows only sends this to a window. Nobody can see this one or find it.
fn invisible_window() -> HWND {
    let class = wide("Static");
    // SAFETY: the name of the class ends with a zero, and Windows itself has made that class.
    unsafe {
        let (parent, nothing) = (HWND_MESSAGE, null_mut());
        let name = class.as_ptr();
        CreateWindowExW(
            0,
            name,
            null(),
            0,
            0,
            0,
            0,
            0,
            parent,
            nothing,
            nothing,
            null(),
        )
    }
}

fn pump(window: HWND, sender: &Sender<Message>) {
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            match message.message {
                LISTEN => register(window, message.wParam != 0),
                WM_INPUT => {
                    DispatchMessageW(&raw const message);
                    thread::sleep(PAUSE);
                    // First these, so that whatever comes later is heard as well.
                    while PeekMessageW(&raw mut message, window, WM_INPUT, WM_INPUT, PM_REMOVE) != 0
                    {
                        DispatchMessageW(&raw const message);
                    }
                    // If nobody listens any more, aura-win is about to end.
                    let _ = sender.send(Message::Point);
                }
                _ => {
                    DispatchMessageW(&raw const message);
                }
            }
        }
    }
}

fn register(window: HWND, is_wanted: bool) {
    let device = RAWINPUTDEVICE {
        usUsagePage: MOUSE.0,
        usUsage: MOUSE.1,
        // Also while other programs have the focus, which is always.
        dwFlags: if is_wanted {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: if is_wanted { window } else { null_mut() },
    };
    // SAFETY: there is one structure of this size, and the window belongs to this thread.
    let is_done = unsafe {
        RegisterRawInputDevices(&raw const device, 1, size_of::<RAWINPUTDEVICE>() as u32)
    };
    if is_done == 0 && is_wanted {
        error!("Windows does not say when the mouse moves, so the focus does not follow it");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows_sys::Win32::UI::Input::GetRegisteredRawInputDevices;

    use super::*;

    /// How many kinds of devices this process listens to.
    fn devices() -> u32 {
        let mut count = 0;
        // SAFETY: without a list, Windows only writes to a number that is ours.
        unsafe {
            let size = size_of::<RAWINPUTDEVICE>() as u32;
            GetRegisteredRawInputDevices(null_mut(), &raw mut count, size);
        }
        count
    }

    fn until_there_are(expected: u32) {
        let start = Instant::now();
        while devices() != expected {
            assert!(start.elapsed().as_secs() < 10, "there are {}", devices());
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn it_only_listens_if_somebody_wants_to_know() {
        let (sender, _messages) = channel();
        let mouse = Mouse::new(sender).unwrap();
        assert_eq!(devices(), 0);
        for _ in 0..2 {
            mouse.listen(true);
            until_there_are(1);
            mouse.listen(false);
            until_there_are(0);
        }
    }
}
