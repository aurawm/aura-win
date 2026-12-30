//! A hook that sees what somebody does with the keyboard or the mouse before any program does.
//!
//! Windows quietly removes a hook that takes too long, and does not say so. A new one is always
//! there, so whoever has one puts it in place again and again.

use std::ptr::{null, null_mut};

use tracing::error;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HHOOK, HOOKPROC, KillTimer, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WINDOWS_HOOK_ID,
};

/// It belongs to the thread that puts it in place, and runs there.
pub struct Hook {
    kind: WINDOWS_HOOK_ID,
    callback: HOOKPROC,
    handle: Option<HHOOK>,
    /// How often its thread hears that it is time for a new one, in milliseconds.
    renew_every: u32,
    /// Says so with a `WM_TIMER` without a window. 0 if there is none.
    timer: usize,
}

/// For a thread with a hook. Everything that somebody does with the keyboard or the mouse waits for
/// it.
pub fn hurry() {
    // SAFETY: this is about the thread itself.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

impl Hook {
    /// The callback has to live as long as the program.
    pub fn new(kind: WINDOWS_HOOK_ID, callback: HOOKPROC, renew_every: u32) -> Self {
        Self {
            kind,
            callback,
            handle: None,
            renew_every,
            timer: 0,
        }
    }

    pub fn is_there(&self) -> bool {
        self.handle.is_some()
    }

    pub fn put_in_place(&mut self) {
        if self.timer == 0 {
            // SAFETY: this only takes numbers. The timer sends messages to this thread.
            self.timer = unsafe { SetTimer(null_mut(), 0, self.renew_every, None) };
        }
        // SAFETY: the callback lives as long as the program, whose own handle this is. The
        // old hook goes last, so that there always is one.
        unsafe {
            let program = GetModuleHandleW(null());
            let hook = SetWindowsHookExW(self.kind, self.callback, program, 0);
            if hook.is_null() {
                return error!("Windows does not allow a hook");
            }
            if let Some(old) = self.handle.replace(hook) {
                UnhookWindowsHookEx(old);
            }
        }
    }

    pub fn remove(&mut self) {
        if let Some(hook) = self.handle.take() {
            // SAFETY: this is a hook that this thread has put in place.
            unsafe { UnhookWindowsHookEx(hook) };
        }
        if self.timer != 0 {
            // SAFETY: this is a timer that this thread has started.
            unsafe { KillTimer(null_mut(), self.timer) };
            self.timer = 0;
        }
    }
}
