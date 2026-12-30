//! Hears that something has happened to some window.
//!
//! This is the part that makes other window managers unreliable, so it does as little as
//! possible. It has a thread of its own that never does anything else, because Windows
//! silently throws events away once 10,000 of them wait. An event only says that somebody
//! should look, and never what there is to see. If one gets lost all the same, the next
//! look finds what it was about.
//!
//! Windows also says when something moves, and says the same about the cursor, up to some thousand
//! times a second. Of all that it only passes on what is about windows that are maximised or fill
//! their screen, or have done so until then: one would see them cover the bar until the next regular
//! look. That finds all others that have moved by themselves.

use std::cell::RefCell;
use std::collections::HashSet;
use std::mem::zeroed;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::{Context, Result};
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND,
    EVENT_SYSTEM_MOVESIZESTART, GWL_STYLE, GetMessageW, GetWindowLongW, GetWindowRect, IsZoomed,
    MSG, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WS_CHILD,
};

use super::run::Message;
use super::to_rect;
use crate::manager::covers;

/// What to listen to: from the first event up to the second one.
const EVENTS: [(u32, u32); 6] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    // Destroyed, shown and hidden.
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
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
    /// The windows that were large when they have moved last.
    static LARGE: RefCell<HashSet<isize>> = RefCell::default();
}

/// Whether a window is maximised or fills its screen.
fn is_large(hwnd: HWND) -> bool {
    // SAFETY: Windows checks the handle and only writes to structures that are ours, and the size
    // tells it which one the second one is.
    let (is_maximised, window, screen) = unsafe {
        let mut window: RECT = zeroed();
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetWindowRect(hwnd, &raw mut window);
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &raw mut info,
        );
        (IsZoomed(hwnd) != 0, window, info.rcMonitor)
    };
    is_maximised || covers(to_rect(window), to_rect(screen))
}

/// Whether a window that has moved is large now, or was so before. If it was, somebody may have
/// restored it and maximised it again since then.
fn is_or_was_large(hwnd: HWND) -> bool {
    let is_large = is_large(hwnd);
    let was_large = LARGE.with_borrow_mut(|large| match is_large {
        true => !large.insert(hwnd as isize),
        false => large.remove(&(hwnd as isize)),
    });
    is_large || was_large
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
    event: u32,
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
    if style & WS_CHILD != 0 {
        return;
    }
    if event == EVENT_OBJECT_DESTROY {
        LARGE.with_borrow_mut(|large| large.remove(&(hwnd as isize)));
    }
    if event != EVENT_OBJECT_LOCATIONCHANGE || is_or_was_large(hwnd) {
        BELL.with_borrow(|bell| bell.iter().for_each(Bell::ring));
    }
}
