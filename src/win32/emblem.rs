//! The icon of a window, as pixels.
//!
//! Most windows say which one they have. Others have one for their whole class. For the rest the
//! shell knows a picture: that of an app from the store, or of the file of the program.

use std::mem::zeroed;
use std::ptr::null_mut;

use anyhow::{Context, Result, ensure};
use windows::Win32::Foundation::{HWND as Window, SIZE};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    BITMAP, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG, ICON_SMALL,
    ICON_SMALL2, ICONINFO, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_GETICON,
};

use super::desktop::{class_of, path_of_program, process_of};
use super::sheet::info;

/// How long a window may take to answer, in ms. One that hangs has the last icon that it had.
const PATIENCE: u32 = 200;
/// How large a picture from the shell is to be, in px. It gets smaller afterwards.
const SHELL_SIZE: i32 = 48;
/// No icon is larger, in px.
const LARGEST: i32 = 1024;
/// What windows of apps from the store have around them. It belongs to a program of Windows.
const FRAME: &str = "ApplicationFrameWindow";

/// Pixels with blue first, and how opaque they are last. The colours are only as bright as that.
pub struct Emblem {
    pixels: Vec<u32>,
    size: [usize; 2],
}

impl Emblem {
    /// The one that a window or its class has. This asks the window, so that can take a moment.
    pub fn of_window(window: HWND) -> Option<Result<Self>> {
        let icon = icon_of_window(window).or_else(|| icon_of_class(window))?;
        Some(Self::from_icon(icon))
    }

    fn from_icon(icon: HICON) -> Result<Self> {
        // SAFETY: Windows checks the icon, and fills in the structure. Both bitmaps are ours then.
        let mut parts: ICONINFO = unsafe { zeroed() };
        ensure!(
            unsafe { GetIconInfo(icon, &raw mut parts) } != 0,
            "it is gone"
        );
        let (color, mask) = (Bitmap(parts.hbmColor), Bitmap(parts.hbmMask));
        ensure!(!color.0.is_null(), "it has no colours");
        let (pixels, size) = color.pixels()?;
        if pixels.iter().any(|pixel| pixel >> 24 != 0) {
            let pixels = pixels.into_iter().map(dimmed_by_opacity).collect();
            return Ok(Self { pixels, size });
        }
        // An old one, where the mask says what is to be seen.
        let (mask, mask_size) = mask.pixels()?;
        ensure!(mask_size == size, "its mask does not fit");
        let both = pixels.into_iter().zip(mask);
        let is_there = |hidden: u32| hidden & 0xff_ff_ff == 0;
        let pixels = both.map(|(pixel, hidden)| match is_there(hidden) {
            true => pixel | 0xff << 24,
            false => 0,
        });
        Ok(Self {
            pixels: pixels.collect(),
            size,
        })
    }

    /// What the shell shows for the program of a window. That always stays the same, and takes some
    /// milliseconds.
    pub fn of_program(window: HWND) -> Result<Self> {
        let name = match class_of(window) == FRAME {
            true => format!("shell:AppsFolder\\{}", app_of(window)?),
            false => path_of_program(process_of(window)),
        };
        Self::of_item(&name)
    }

    /// Of something that the shell knows by this name.
    fn of_item(name: &str) -> Result<Self> {
        // To the shell, that would be the desktop.
        ensure!(!name.is_empty(), "nobody knows its program");
        let size = SIZE {
            cx: SHELL_SIZE,
            cy: SHELL_SIZE,
        };
        // SAFETY: the name ends with a zero, and nobody else has the bitmap.
        let bitmap = unsafe {
            let item: IShellItemImageFactory =
                SHCreateItemFromParsingName(&HSTRING::from(name), None)
                    .with_context(|| format!("the shell does not know \"{name}\""))?;
            item.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?
        };
        let (pixels, size) = Bitmap(bitmap.0).pixels()?;
        // Some are only as bright as they are opaque already, and the shell does not say which.
        let pixels = match pixels.iter().all(is_dimmed) {
            true => pixels,
            false => pixels.into_iter().map(dimmed_by_opacity).collect(),
        };
        Ok(Self { pixels, size })
    }

    /// Each pixel is the average of all those that end up there, so that nothing gets lost.
    pub fn shrunk_to(&self, size: usize) -> Vec<u32> {
        let [w, h] = self.size;
        let places = (0..size).flat_map(|y| (0..size).map(move |x| (x, y)));
        places
            .map(|(x, y)| {
                let (columns, rows) = (part(x, size, w), part(y, size, h));
                let mut sums = [0.0; 4];
                let mut all = 0.0;
                for (row, down) in &rows {
                    for (column, across) in &columns {
                        let share = across * down;
                        let pixel = self.pixels[row * w + column].to_le_bytes();
                        all += share;
                        for (sum, value) in sums.iter_mut().zip(pixel) {
                            *sum += share * f64::from(value);
                        }
                    }
                }
                u32::from_le_bytes(sums.map(|sum| (sum / all).round() as u8))
            })
            .collect()
    }
}

/// Which of `count` pixels one of `size` pixels covers, and how much of each.
fn part(index: usize, size: usize, count: usize) -> Vec<(usize, f64)> {
    let step = count as f64 / size as f64;
    let (from, to) = (index as f64 * step, (index + 1) as f64 * step);
    let all = from as usize..(to.ceil() as usize).min(count);
    all.map(|at| (at, (to.min(at as f64 + 1.0) - from.max(at as f64)).max(0.0)))
        .filter(|(_, share)| *share > 0.0)
        .collect()
}

fn is_dimmed(pixel: &u32) -> bool {
    let [b, g, r, opacity] = pixel.to_le_bytes();
    b.max(g).max(r) <= opacity
}

fn dimmed_by_opacity(pixel: u32) -> u32 {
    let [b, g, r, opacity] = pixel.to_le_bytes();
    let dimmed = |value: u8| ((u32::from(value) * u32::from(opacity) + 127) / 255) as u8;
    u32::from_le_bytes([dimmed(b), dimmed(g), dimmed(r), opacity])
}

fn icon_of_window(window: HWND) -> Option<HICON> {
    [ICON_BIG, ICON_SMALL2, ICON_SMALL]
        .into_iter()
        .find_map(|kind| {
            let mut icon = 0;
            // SAFETY: Windows checks the window, and writes to a number that is ours. It does not wait
            // for longer than this.
            let has_answered = unsafe {
                let how = SMTO_ABORTIFHUNG | SMTO_BLOCK;
                SendMessageTimeoutW(
                    window,
                    WM_GETICON,
                    kind as usize,
                    0,
                    how,
                    PATIENCE,
                    &raw mut icon,
                )
            };
            (has_answered != 0 && icon != 0).then_some(icon as HICON)
        })
}

fn icon_of_class(window: HWND) -> Option<HICON> {
    // SAFETY: Windows checks the window, and does not ask the program.
    let icon = |which| unsafe { GetClassLongPtrW(window, which) };
    let icons = [GCLP_HICON, GCLP_HICONSM].into_iter().map(icon);
    { icons }.find(|icon| *icon != 0).map(|icon| icon as HICON)
}

/// What the shell calls the app that a window belongs to.
fn app_of(window: HWND) -> Result<String> {
    // SAFETY: Windows checks the window, and everything that it makes goes away with its owner.
    let value = unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(Window(window))?;
        store.GetValue(&PKEY_AppUserModel_ID)?
    };
    let name = value.to_string();
    ensure!(!name.is_empty(), "the window does not say which app it is");
    Ok(name)
}

/// Goes away with this.
struct Bitmap(HBITMAP);

impl Bitmap {
    /// From the left to the right and from the top to the bottom, and how many there are.
    fn pixels(&self) -> Result<(Vec<u32>, [usize; 2])> {
        // SAFETY: Windows gets the size of the structure. The buffer has room for as many pixels as
        // it says there. The device context of the screen is given back.
        unsafe {
            let mut about: BITMAP = zeroed();
            let to = (&raw mut about).cast();
            ensure!(
                GetObjectW(self.0, size_of::<BITMAP>() as i32, to) != 0,
                "it is no picture"
            );
            let (w, h) = (about.bmWidth, about.bmHeight);
            let all = 1..=LARGEST;
            ensure!(
                all.contains(&w) && all.contains(&h),
                "it is {w} x {h} px large"
            );
            let mut pixels = vec![0_u32; (w * h) as usize];
            let mut info = info(w, h);
            let screen = GetDC(null_mut());
            let to = pixels.as_mut_ptr().cast();
            let lines = GetDIBits(
                screen,
                self.0,
                0,
                h as u32,
                to,
                &raw mut info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(null_mut(), screen);
            ensure!(lines == h, "nobody can read its pixels");
            Ok((pixels, [w as usize, h as usize]))
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: this is ours, and nobody uses it any more. Windows does nothing if it is null.
        unsafe { DeleteObject(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::null;
    use std::thread;
    use std::time::Duration;

    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_WARNING, LoadIconW};

    use super::*;

    #[test]
    fn a_small_icon_is_the_average_of_a_large_one() {
        let (red, none) = (0xff_ff_00_00, 0);
        let emblem = Emblem {
            pixels: vec![red, none, red, red, none, none, red, red, red],
            size: [3, 3],
        };
        assert_eq!(emblem.shrunk_to(3), emblem.pixels);
        // Five of nine.
        let all: Vec<_> = emblem
            .pixels
            .iter()
            .filter(|pixel| **pixel == red)
            .collect();
        let part = (255.0 * all.len() as f64 / 9.0).round() as u32;
        assert_eq!(emblem.shrunk_to(1), [part << 24 | part << 16]);
        // It can become larger as well.
        assert_eq!(emblem.shrunk_to(6)[..6], [red, red, none, none, red, red]);
        assert_eq!(emblem.shrunk_to(2).len(), 4);
    }

    #[test]
    fn a_colour_is_only_as_bright_as_it_is_opaque() {
        assert_eq!(dimmed_by_opacity(0x00_ff_ff_ff), 0);
        assert_eq!(dimmed_by_opacity(0xff_12_34_56), 0xff_12_34_56);
        assert_eq!(dimmed_by_opacity(0x80_ff_00_10), 0x80_80_00_08);
    }

    fn is_right(emblem: &Emblem) -> bool {
        let pixels = emblem.shrunk_to(16);
        let is_seen = pixels.iter().filter(|pixel| **pixel >> 24 > 200).count();
        // One sees something, but it does not fill everything.
        (40..250).contains(&is_seen) && emblem.pixels.iter().all(is_dimmed)
    }

    #[test]
    fn windows_has_icons_that_one_can_read() {
        // SAFETY: this is an icon of Windows itself, which never goes away.
        let icon = unsafe { LoadIconW(null_mut(), IDI_WARNING) };
        assert!(is_right(&Emblem::from_icon(icon).unwrap()));
        assert!(Emblem::from_icon(null_mut()).is_err());
    }

    #[test]
    fn the_shell_knows_a_picture_of_a_program_and_of_an_app() {
        // SAFETY: this only concerns the thread of this test, which ends soon.
        unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        // The shell is not ready while another test asks it.
        let is_known = |name: &str| {
            (0..100).any(|_| {
                thread::sleep(Duration::from_millis(20));
                Emblem::of_item(name).is_ok_and(|icon| is_right(&icon))
            })
        };
        let folder = std::env::var("SystemRoot").unwrap();
        assert!(is_known(&format!("{folder}\\regedit.exe")));
        let settings = "windows.immersivecontrolpanel_cw5n1h2txyewy";
        let app = format!("shell:AppsFolder\\{settings}!microsoft.windows.immersivecontrolpanel");
        assert!(is_known(&app));
        assert!(Emblem::of_item("C:\\there\\is\\none.exe").is_err());
        assert!(Emblem::of_item("").is_err());
    }
}
