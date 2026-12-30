//! Which monitors there are.

use std::cell::RefCell;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
use windows_sys::core::BOOL;

use super::{narrow, to_rect};
use crate::geom::Rect;
use crate::manager::Monitor;

/// Finds monitors, and remembers what they are called.
#[derive(Debug, Default)]
pub struct Monitors {
    /// Devices, where they are, and the names they had when that was last different.
    names: RefCell<Vec<(Device, String)>>,
}

/// What Windows calls a monitor for now, and where that is.
type Device = ([u16; 32], Rect);

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the vector that `all_infos` passes on, and nobody else uses it
    // while the monitors are counted. The size tells Windows which structure this is.
    unsafe {
        let found = &mut *(found as *mut Vec<(HMONITOR, MONITORINFOEXW)>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0 {
            found.push((monitor, info));
        }
    }
    1
}

fn all_infos() -> Vec<(HMONITOR, MONITORINFOEXW)> {
    let mut found: Vec<(HMONITOR, MONITORINFOEXW)> = Vec::new();
    // SAFETY: `collect` only runs during this call, for which the vector lives.
    unsafe {
        let to = (&raw mut found) as LPARAM;
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(collect), to);
    }
    found
}

/// Where they are.
pub fn areas() -> Vec<Rect> {
    let all = all_infos().into_iter();
    all.map(|(_, info)| to_rect(info.monitorInfo.rcMonitor))
        .collect()
}

/// Where a monitor is, and which part of it windows can use.
fn both_areas(info: &MONITORINFO) -> (Rect, Rect) {
    (to_rect(info.rcMonitor), to_rect(info.rcWork))
}

/// The same for the one that most of a window is on, or the closest one.
pub fn around(window: HWND) -> Option<(Rect, Rect)> {
    // SAFETY: Windows checks the handle, and the size tells it which structure this is.
    unsafe {
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, &raw mut info) != 0).then(|| both_areas(&info))
    }
}

/// Those where windows cannot use everything.
pub fn partly_reserved() -> Vec<Rect> {
    let all = all_infos().into_iter();
    let all = all.map(|(_, info)| both_areas(&info.monitorInfo));
    all.filter(|(area, usable)| area != usable)
        .map(|(area, _)| area)
        .collect()
}

impl Monitors {
    pub fn all(&self) -> Vec<Monitor> {
        let mut infos = all_infos();
        infos.sort_by_key(|(_, info)| {
            let area = info.monitorInfo.rcMonitor;
            (area.left, area.top)
        });
        let devices: Vec<Device> = (infos.iter())
            .map(|(_, info)| (info.szDevice, to_rect(info.monitorInfo.rcMonitor)))
            .collect();
        let mut names = self.names.borrow_mut();
        let is_known = names.iter().map(|(device, _)| device).eq(&devices);
        // Right after a change, Windows may not know yet what a monitor is called.
        if !is_known
            || names
                .iter()
                .any(|(device, name)| is_makeshift(device, name))
        {
            *names = named(devices);
        }
        let all = infos.iter().zip(names.iter());
        let all = all.map(|((handle, info), ((_, area), name))| Monitor {
            handle: *handle as isize,
            name: name.clone(),
            area: *area,
            usable: to_rect(info.monitorInfo.rcWork),
        });
        all.collect()
    }
}

/// Gives each device a name of its own, even if Windows cannot tell some of them apart.
fn named(devices: Vec<Device>) -> Vec<(Device, String)> {
    let mut all: Vec<(Device, String)> = Vec::new();
    for device in devices {
        let name = lasting_name(&device.0).unwrap_or_else(|| narrow(&device.0));
        let same = all
            .iter()
            .filter(|(_, other)| other.starts_with(&name))
            .count();
        let name = match same {
            0 => name,
            _ => format!("{name} ({})", same + 1),
        };
        all.push((device, name));
    }
    all
}

/// Whether this is only what the device is called.
fn is_makeshift(device: &Device, name: &str) -> bool {
    name.starts_with(&narrow(&device.0))
}

/// "DISPLAY1" may be another monitor tomorrow. This name says which kind of monitor it is
/// and where it is plugged in.
fn lasting_name(device: &[u16; 32]) -> Option<String> {
    // SAFETY: the size tells Windows which structure this is, and the name of the device
    // ends with a zero because Windows has written it.
    let id = unsafe {
        let mut display: DISPLAY_DEVICEW = zeroed();
        display.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        let flags = EDD_GET_DEVICE_INTERFACE_NAME;
        (EnumDisplayDevicesW(device.as_ptr(), 0, &raw mut display, flags) != 0)
            .then(|| narrow(&display.DeviceID))?
    };
    shortened(&id)
}

/// Turns `\\?\DISPLAY#GSM5B09#5&2c0e9c7&0&UID4352#{...}` into what is between the first "#"
/// and the last one.
fn shortened(id: &str) -> Option<String> {
    let (_, rest) = id.split_once('#')?;
    let (name, _) = rest.rsplit_once('#')?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_which_monitor_it_is() {
        let id = r"\\?\DISPLAY#GSM5B09#5&2c0e9c7&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(shortened(id).unwrap(), "GSM5B09#5&2c0e9c7&0&UID4352");
        assert_eq!(shortened(""), None);
        assert_eq!(shortened("a#b"), None);
    }

    #[test]
    fn a_name_that_is_only_that_of_the_device_does_not_last() {
        let mut device: Device = ([0; 32], Rect::default());
        for (to, from) in device.0.iter_mut().zip(r"\\.\DISPLAY1".encode_utf16()) {
            *to = from;
        }
        assert!(is_makeshift(&device, r"\\.\DISPLAY1"));
        assert!(!is_makeshift(&device, "GSM5B09#5&2c0e9c7&0&UID4352"));
    }

    #[test]
    fn there_are_monitors_and_their_names_stay_the_same() {
        let monitors = Monitors::default();
        let all = monitors.all();
        assert!(
            all.iter()
                .all(|m| m.area.area() > 0.0 && !m.name.is_empty())
        );
        assert_eq!(monitors.all(), all);
        assert_eq!(Monitors::default().all(), all);
    }
}
