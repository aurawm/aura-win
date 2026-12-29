//! A hook that sees what somebody does with the keyboard or the mouse before any program does.
//!
//! Windows quietly removes a hook that takes too long, and does not say so. A new one is always
//! there, so whoever has one puts it in place again and again.

use tracing::error;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HHOOK, HOOKPROC, SetWindowsHookExW, UnhookWindowsHookEx, WINDOWS_HOOK_ID,
};

/// It belongs to the thread that puts it in place, and runs there.
pub struct Hook {
    kind: WINDOWS_HOOK_ID,
    callback: HOOKPROC,
    handle: Option<HHOOK>,
}

impl Hook {
    /// The callback has to live as long as the program.
    pub fn new(kind: WINDOWS_HOOK_ID, callback: HOOKPROC) -> Self {
        Self {
            kind,
            callback,
            handle: None,
        }
    }

    pub fn is_there(&self) -> bool {
        self.handle.is_some()
    }

    pub fn put_in_place(&mut self) {
        // SAFETY: the callback lives as long as the program, whose own handle this is. The
        // old hook goes last, so that there always is one.
        unsafe {
            let program = GetModuleHandleW(std::ptr::null());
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
    }
}
