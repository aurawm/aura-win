//! Hears that something has happened to some window.
//!
//! This is the part that makes other window managers unreliable, so it does as little as
//! possible. It has a thread of its own that never does anything else, because Windows
//! silently throws events away once 10,000 of them wait. An event only says that somebody
//! should look, and never what there is to see. If one gets lost all the same, the next
//! look finds what it was about.
//!
//! It does not listen to windows that move. Windows says the same about the cursor, up to
//! some thousand times a second, and the regular look finds a window that has moved by
//! itself.

use std::cell::RefCell;
use std::mem::zeroed;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::{Context, Result};
use tracing::error;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, GWL_STYLE,
    GetMessageW, GetWindowLongW, MSG, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WS_CHILD,
};

use super::run::Message;

/// What to listen to: from the first event up to the second one.
const EVENTS: [(u32, u32); 5] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    // Destroyed, shown and hidden.
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

/// Tells the manager once that it should look, however often something happens until then.
#[derive(Clone)]
pub struct Bell {
    has_rung: Arc<AtomicBool>,
    sender: Sender<Message>,
}

impl Bell {
    pub fn new(sender: Sender<Message>) -> Self {
        Self {
            has_rung: Arc::default(),
            sender,
        }
    }

    pub fn ring(&self) {
        if !self.has_rung.swap(true, Ordering::AcqRel) {
            // If nobody listens any more, aura-win is about to end.
            let _ = self.sender.send(Message::Look);
        }
    }

    /// Whoever is about to look has to call this before, or it would miss what happens
    /// meanwhile.
    pub fn silence(&self) {
        self.has_rung.store(false, Ordering::Release);
    }
}

thread_local! {
    /// Windows calls back on the thread that has asked for it.
    static BELL: RefCell<Option<Bell>> = const { RefCell::new(None) };
}

pub fn listen(bell: Bell) -> Result<()> {
    let thread = thread::Builder::new().name("listener".into());
    let work = move || {
        BELL.set(Some(bell));
        for (from, to) in EVENTS {
            hook(from, to);
        }
        pump();
    };
    thread.spawn(work).context("cannot listen to windows")?;
    Ok(())
}

fn hook(from: u32, to: u32) {
    // SAFETY: the callback does not need a library, because it runs in our own process. It
    // lives as long as the program.
    let hook = unsafe {
        let nothing = std::ptr::null_mut();
        SetWinEventHook(
            from,
            to,
            nothing,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_null() {
        // It will still notice when it looks, only later.
        error!("Windows does not say when event {from:#x} happens");
    }
}

fn pump() {
    // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW || child != CHILDID_SELF as i32 {
        return;
    }
    // SAFETY: Windows checks the handle. If the window is gone already this is 0.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    // Buttons and the like come and go all the time.
    if style & WS_CHILD == 0 {
        BELL.with_borrow(|bell| bell.iter().for_each(Bell::ring));
    }
}
