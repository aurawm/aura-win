//! Copies of what the mouse and the keyboard send ("raw input"). Nobody has to wait for whoever
//! asks Windows for them.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use anyhow::{Result, ensure};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, RI_KEY_BREAK};

use super::wide;
use crate::keys::Key;

/// What Windows calls a device: a kind for a desktop, and which one.
pub type Device = (u16, u16);
pub const MOUSE: Device = (1, 2);
pub const KEYBOARD: Device = (1, 6);

/// Windows only sends this to a window. Nobody can see this one or find it.
pub fn invisible_window() -> Result<HWND> {
    let class = wide("Static");
    // SAFETY: the name of the class ends with a zero, and Windows itself has made that class.
    let window = unsafe {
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
    };
    ensure!(!window.is_null(), "there is no window to listen with");
    Ok(window)
}

/// Has Windows send copies to a window of this thread, or stop that. Says whether it does.
pub fn listen(window: HWND, (page, usage): Device, is_wanted: bool) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: page,
        usUsage: usage,
        // Also while other programs have the focus, which is always.
        dwFlags: if is_wanted {
            RIDEV_INPUTSINK
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: if is_wanted { window } else { null_mut() },
    };
    // SAFETY: there is one structure of this size, and the window belongs to this thread.
    unsafe {
        RegisterRawInputDevices(&raw const device, 1, size_of::<RAWINPUTDEVICE>() as u32) != 0
    }
}

/// The key that a `WM_INPUT` is about, and whether it came up.
pub fn key_of(input: LPARAM) -> Option<(Key, bool)> {
    // SAFETY: Windows checks the handle, and writes at most as much as there is room for. If it
    // is from a keyboard, that part of the structure is filled in.
    unsafe {
        let mut raw: RAWINPUT = zeroed();
        let mut size = size_of::<RAWINPUT>() as u32;
        let header = size_of::<RAWINPUTHEADER>() as u32;
        let to = (&raw mut raw).cast();
        let written = GetRawInputData(input as HRAWINPUT, RID_INPUT, to, &raw mut size, header);
        if written == u32::MAX || written == 0 || raw.header.dwType != RIM_TYPEKEYBOARD {
            return None;
        }
        let keyboard = raw.data.keyboard;
        let is_up = u32::from(keyboard.Flags) & RI_KEY_BREAK != 0;
        Some((keyboard.VKey, is_up))
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::UI::Input::GetRegisteredRawInputDevices;

    use super::*;

    /// Whether this process gets copies from such a device.
    fn is_heard(device: Device) -> bool {
        // SAFETY: Windows writes at most as many structures as there is room for.
        let devices = unsafe {
            let mut devices: [RAWINPUTDEVICE; 8] = zeroed();
            let mut count = devices.len() as u32;
            let size = size_of::<RAWINPUTDEVICE>() as u32;
            let written = GetRegisteredRawInputDevices(devices.as_mut_ptr(), &raw mut count, size);
            assert_ne!(written, u32::MAX);
            devices[..written as usize].to_vec()
        };
        let mut devices = devices.iter().map(|it| (it.usUsagePage, it.usUsage));
        devices.any(|it| it == device)
    }

    pub fn until_heard(device: Device, is_wanted: bool) {
        let start = Instant::now();
        while is_heard(device) != is_wanted {
            assert!(start.elapsed().as_secs() < 10, "{device:?}: {is_wanted}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
