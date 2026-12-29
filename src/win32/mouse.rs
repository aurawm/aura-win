//! Hears that somebody moves the mouse.
//!
//! A hook would hold up every movement until it is done with it. So this asks Windows for a copy
//! of what the mouse sends ("raw input"), and nobody waits for that. As with windows, it only
//! says that somebody should look: where the cursor is then is all that counts.

use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW, WM_APP,
    WM_INPUT,
};

use super::raw::{self, MOUSE};
use super::run::Message;

/// Whether to listen is in `wparam`.
const LISTEN: u32 = WM_APP + 1;
/// A mouse sends up to some thousand movements a second. Somebody looks once for all that arrive
/// in this time.
const PAUSE: Duration = Duration::from_millis(15);
/// Tells the thread with the mouse whether anybody wants to know.
pub struct Mouse {
    thread: u32,
}

impl Mouse {
    pub fn new(sender: Sender<Message>) -> Result<Self> {
        let (ready, is_ready) = channel();
        let work = move || {
            let window = raw::invisible_window();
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

fn pump(window: HWND, sender: &Sender<Message>) {
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
            match message.message {
                LISTEN => listen(window, message.wParam != 0),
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

fn listen(window: HWND, is_wanted: bool) {
    if !raw::listen(window, MOUSE, is_wanted) && is_wanted {
        error!("Windows does not say when the mouse moves, so the focus does not follow it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_only_listens_if_somebody_wants_to_know() {
        let (sender, _messages) = channel();
        let mouse = Mouse::new(sender).unwrap();
        for _ in 0..2 {
            mouse.listen(true);
            raw::tests::until_heard(MOUSE, true);
            mouse.listen(false);
            raw::tests::until_heard(MOUSE, false);
        }
    }
}
