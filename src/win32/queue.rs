//! What all threads have in common that wait for messages: those with windows, with hooks, and with
//! keys.

use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::mpsc::channel;
use std::thread;

use anyhow::{Context, Result};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PEEK_MESSAGE_REMOVE_TYPE, PM_NOREMOVE, PM_REMOVE,
    PeekMessageW, PostThreadMessageW, WM_QUIT,
};

/// The queue of a thread. Everybody can post messages to it.
#[derive(Debug, Clone, Copy)]
pub struct Queue(u32);

impl Queue {
    /// That of the thread that asks for it.
    pub fn own() -> Self {
        // SAFETY: this only asks for a number.
        Self(unsafe { GetCurrentThreadId() })
    }

    /// Starts a thread, and waits until one can post messages to it and it has what it needs for
    /// its work. If it does not get that, this says why, and the thread ends.
    pub fn start<T>(
        name: &str,
        prepare: impl FnOnce() -> Result<T> + Send + 'static,
        work: impl FnOnce(T) + Send + 'static,
    ) -> Result<Self> {
        let (ready, is_ready) = channel();
        let all = move || {
            // Looking for a message has Windows create the queue, so nothing gets lost that
            // somebody posts from now on.
            look(0, PM_NOREMOVE);
            match prepare() {
                Ok(needed) => {
                    let _ = ready.send(Ok(Self::own()));
                    work(needed);
                }
                Err(err) => _ = ready.send(Err(err)),
            }
        };
        let thread = thread::Builder::new().name(name.into());
        thread.spawn(all).context("there is no thread for it")?;
        is_ready.recv().context("its thread has ended")?
    }

    /// Says whether it will get there, and does not wait for that. The number is in `wParam`.
    pub fn post(self, message: u32, number: usize) -> bool {
        // SAFETY: this only takes numbers.
        unsafe { PostThreadMessageW(self.0, message, number, 0) != 0 }
    }

    /// Has the thread end as soon as it asks for its next message. If it has ended already, nobody
    /// has to do anything.
    pub fn end(self) {
        self.post(WM_QUIT, 0);
    }
}

fn look(kind: u32, how: PEEK_MESSAGE_REMOVE_TYPE) -> Option<MSG> {
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        (PeekMessageW(&raw mut message, null_mut(), kind, kind, how) != 0).then_some(message)
    }
}

/// The next message for this thread. Waits until there is one. Nothing if the thread is to end.
pub fn next() -> Option<MSG> {
    // SAFETY: as above.
    unsafe {
        let mut message: MSG = zeroed();
        (GetMessageW(&raw mut message, null_mut(), 0, 0) > 0).then_some(message)
    }
}

/// The next message if there is one already, also the one that says that the thread is to end.
pub fn at_hand() -> Option<MSG> {
    look(0, PM_REMOVE)
}

/// The same, but leaves all other kinds where they are. Only for a thread that nobody ends: Windows
/// may give it that message here as well.
pub fn at_hand_of(kind: u32) -> Option<MSG> {
    look(kind, PM_REMOVE)
}

/// Has the window hear of a message that it is for.
pub fn deliver(message: &MSG) {
    // SAFETY: Windows has filled in the message, and checks whether the window is still there.
    unsafe { DispatchMessageW(message) };
}

/// For threads that hear of everything through their windows and hooks. Goes on until the thread is
/// to end.
pub fn deliver_all() {
    while let Some(message) = next() {
        deliver(&message);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use anyhow::bail;
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn a_thread_hears_of_everything_in_order_until_it_is_to_end() {
        let (heard, all_heard) = channel();
        let work = move |first: usize| {
            heard.send((0, first)).unwrap();
            while let Some(message) = next() {
                heard.send((message.message, message.wParam)).unwrap();
            }
        };
        let queue = Queue::start("queue", || Ok(7), work).unwrap();
        // At once, because it says that one can.
        assert!(queue.post(WM_APP, 1) && queue.post(WM_APP + 1, 2));
        queue.end();
        let all: Vec<_> = std::iter::from_fn(|| all_heard.recv_timeout(LONG).ok()).collect();
        assert_eq!(all, [(0, 7), (WM_APP, 1), (WM_APP + 1, 2)]);
    }

    #[test]
    fn a_thread_that_does_not_get_what_it_needs_says_why() {
        let nothing = || -> Result<()> { bail!("there is none") };
        let err = Queue::start("queue", nothing, |()| panic!("it works all the same")).unwrap_err();
        assert_eq!(err.to_string(), "there is none");
    }

    #[test]
    fn what_is_at_hand_does_not_have_to_be_waited_for() {
        // The tests share their threads with nobody, so there is nothing else in this queue.
        let work = || {
            look(0, PM_NOREMOVE);
            assert!(at_hand().is_none());
            let own = Queue::own();
            assert!(own.post(WM_APP, 1) && own.post(WM_APP + 1, 2) && own.post(WM_APP, 3));
            let numbers = |message: Option<MSG>| message.map(|it| (it.message, it.wParam));
            assert_eq!(numbers(at_hand_of(WM_APP + 1)), Some((WM_APP + 1, 2)));
            assert_eq!(numbers(at_hand_of(WM_APP + 1)), None);
            assert_eq!(numbers(at_hand()), Some((WM_APP, 1)));
            own.end();
            assert_eq!(numbers(at_hand()), Some((WM_APP, 3)));
            assert_eq!(at_hand().map(|it| it.message), Some(WM_QUIT));
            assert!(at_hand().is_none());
        };
        thread::spawn(work).join().unwrap();
    }
}
