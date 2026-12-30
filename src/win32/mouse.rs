//! Hears that somebody moves the mouse.
//!
//! A hook would hold up every movement until it is done with it. So this asks Windows for a copy
//! of what the mouse sends ("raw input"), and nobody waits for that. As with windows, it only
//! says that somebody should look: where the cursor is then is all that counts.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_APP, WM_INPUT};

use super::queue::{self, Queue};
use super::raw::{self, MOUSE};
use super::run::Message;

/// Whether to listen is in `wparam`.
const LISTEN: u32 = WM_APP + 1;
/// A mouse sends up to some thousand movements a second. Somebody looks once for all that arrive
/// in this time.
const PAUSE: Duration = Duration::from_millis(15);
/// Tells the thread with the mouse whether anybody wants to know.
pub struct Mouse {
    thread: Queue,
}

impl Mouse {
    pub fn new(sender: Sender<Message>) -> Result<Self> {
        let work = move |window| pump(window, &sender);
        let thread = Queue::start("mouse", raw::invisible_window, work);
        let thread = thread.context("cannot listen to the mouse")?;
        Ok(Self { thread })
    }

    pub fn listen(&self, is_wanted: bool) {
        if !self.thread.post(LISTEN, is_wanted.into()) {
            error!("nobody listens to the mouse any more");
        }
    }
}

fn pump(window: HWND, sender: &Sender<Message>) {
    while let Some(message) = queue::next() {
        match message.message {
            LISTEN => listen(window, message.wParam != 0),
            WM_INPUT => {
                queue::deliver(&message);
                thread::sleep(PAUSE);
                // First these, so that whatever comes later is heard as well.
                while let Some(message) = queue::at_hand_of(WM_INPUT) {
                    queue::deliver(&message);
                }
                // If nobody listens any more, aura-win is about to end.
                let _ = sender.send(Message::Point);
            }
            _ => queue::deliver(&message),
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
    use std::sync::mpsc::channel;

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
