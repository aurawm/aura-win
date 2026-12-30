//! The icons of windows for the bars.
//!
//! Whoever asks a window for its icon waits for its program, which may hang. So a thread of its own
//! does that, and the bars leave a place empty until they have one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use tracing::{debug, error};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use super::emblem::Emblem;
use super::sheet::Sheet;
use crate::geom::{Rect, vec2};
use crate::manager::Handle;

/// Programs may change their icon at any time, and nobody hears of that.
const REFRESH: Duration = Duration::from_secs(2);

/// Which icons there are to be, and how large they are, in px.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wanted {
    pub windows: Vec<Handle>,
    pub size: usize,
}

/// An icon that is there now.
type Found = (Handle, Vec<u32>);

/// What the thread of the bars has.
pub struct Icons {
    wanted: Sender<Wanted>,
    found: Receiver<Found>,
}

thread_local! {
    /// What this thread can draw.
    static KNOWN: RefCell<HashMap<Handle, Vec<u32>>> = RefCell::new(HashMap::new());
}

impl Icons {
    /// `ring` is called whenever there is a new one.
    pub fn new(ring: impl Fn() + Send + 'static) -> Option<Self> {
        let (wanted, all_wanted) = channel();
        let (sender, found) = channel();
        let work = move || {
            // SAFETY: the shell needs this, and it ends on the same thread.
            let is_ready = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
            look_for_icons(&all_wanted, |icon| {
                let is_heard = sender.send(icon).is_ok();
                ring();
                is_heard
            });
            if is_ready {
                // SAFETY: as above. Nothing of the shell is left.
                unsafe { CoUninitialize() };
            }
        };
        let thread = thread::Builder::new().name("icons".into()).spawn(work);
        match thread {
            Ok(_) => Some(Self { wanted, found }),
            Err(err) => {
                error!("the bars have no icons: {err}");
                None
            }
        }
    }

    /// Has to hear that again from time to time, because they change.
    pub fn want(&self, wanted: Wanted) {
        KNOWN.with_borrow_mut(|known| known.retain(|window, _| wanted.windows.contains(window)));
        // The thread only ends together with this.
        let _ = self.wanted.send(wanted);
    }

    /// Takes in what is there by now, and says whether there is anything new.
    pub fn take(&self) -> bool {
        let count = self.found.try_iter().map(|(window, pixels)| {
            KNOWN.with_borrow_mut(|known| known.insert(window, pixels));
        });
        count.count() > 0
    }
}

/// Draws the icon of a window as large as it is, in the middle of this place. Nothing if nobody
/// knows it yet.
pub fn draw(dc: HDC, window: Handle, place: Rect) {
    KNOWN.with_borrow(|known| {
        let Some(pixels) = known.get(&window) else {
            return;
        };
        let size = (pixels.len() as f64).sqrt().round();
        let size = vec2(size, size);
        if let Some(mut sheet) = Sheet::new(dc, size) {
            sheet.pixels().copy_from_slice(pixels);
            sheet.lay_on(dc, (place.center() - size / 2.0).round());
        }
    });
}

/// `found` says whether anybody still wants to hear of icons.
fn look_for_icons(wanted: &Receiver<Wanted>, found: impl Fn(Found) -> bool) {
    let mut known: HashMap<Handle, (Instant, Vec<u32>)> = HashMap::new();
    let mut size = 0;
    while let Ok(next) = wanted.recv() {
        // Only the last ones still matter. But whoever draws them has forgotten all that were not
        // wanted at any time in between.
        let lists = std::iter::once(next).chain(wanted.try_iter());
        let last = lists.inspect(|next| {
            if next.size != size {
                size = next.size;
                known.clear();
            }
            known.retain(|window, _| next.windows.contains(window));
        });
        for window in last.last().unwrap_or_default().windows {
            let last = known.get(&window);
            if last.is_some_and(|(since, _)| since.elapsed() < REFRESH) {
                continue;
            }
            let before = last.map(|(_, pixels)| pixels.clone()).unwrap_or_default();
            let pixels = icon_of(window, size, &before);
            let is_new = pixels != before;
            known.insert(window, (Instant::now(), pixels.clone()));
            if is_new && !found((window, pixels)) {
                return;
            }
        }
    }
}

/// `before` is what the window had last, or empty.
fn icon_of(window: Handle, size: usize, before: &[u32]) -> Vec<u32> {
    let icon = match Emblem::of_window(window.hwnd()) {
        Some(icon) => icon,
        None if before.is_empty() => Emblem::of_program(window.hwnd()),
        None => return before.to_vec(),
    };
    let icon = icon.inspect_err(|err| debug!("there is no icon for {window:?}: {err:#}"));
    icon.map_or_else(|_| before.to_vec(), |icon| icon.shrunk_to(size))
}

#[cfg(test)]
mod tests {
    use std::ptr::null_mut;

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE,
    };
    use windows_sys::core::w;

    use super::super::panel;
    use super::*;
    use crate::config::Color;
    use crate::geom::Vec2;
    use crate::win32::color_ref;

    #[test]
    fn an_icon_is_drawn_in_the_middle_once_somebody_knows_it() {
        let size = vec2(4.0, 4.0);
        let window = Handle(7);
        let draw = || {
            panel::picture(size, |dc| {
                draw(dc, window, Rect::from_min_size(Vec2::ZERO, size))
            })
        };
        assert_eq!(draw(), [0; 16]);
        KNOWN.with_borrow_mut(|known| known.insert(window, vec![0xff_ff_00_00; 4]));
        let red = color_ref(Color([255, 0, 0]));
        let seen: Vec<_> = (0..16).filter(|index| draw()[*index] == red).collect();
        assert_eq!(seen, [5, 6, 9, 10]);
    }

    #[test]
    fn a_window_without_an_icon_holds_up_nobody() {
        // As on the real thread. Only then the shell has an answer.
        // SAFETY: nobody else uses this thread, and it ends together with the test.
        unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        let (sender, wanted) = channel();
        let nobody = Wanted {
            windows: vec![Handle(1), Handle(0)],
            size: 16,
        };
        sender.send(nobody).unwrap();
        drop(sender);
        look_for_icons(&wanted, |icon| panic!("{icon:?}"));
    }

    /// A window that nobody ever sees, once the shell knows its icon.
    fn with_window(check: impl FnOnce(Handle)) {
        // SAFETY: nobody else uses this thread. The window belongs to it, and it answers for it.
        let window = unsafe {
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            let (parent, none) = (HWND_MESSAGE, null_mut());
            let class = w!("STATIC");
            CreateWindowExW(0, class, null(), 0, 0, 0, 0, 0, parent, none, none, null())
        };
        assert!(!window.is_null());
        let handle = Handle(window as isize);
        // The shell is not ready while another test asks it. The real thread comes back as well.
        let is_there = (0..100).any(|_| {
            thread::sleep(Duration::from_millis(20));
            icon_of(handle, 2, &[]).len() == 4
        });
        assert!(is_there);
        check(handle);
        // SAFETY: it is ours.
        unsafe { DestroyWindow(window) };
    }

    /// The shell takes longer for that than everything else here together.
    #[test]
    fn the_picture_of_a_program_is_only_looked_up_once() {
        with_window(|handle| {
            assert_eq!(icon_of(handle, 2, &[1, 2, 3, 4]), [1, 2, 3, 4]);
        });
    }

    /// Whoever draws it has forgotten it as well.
    #[test]
    fn a_window_that_was_gone_for_a_moment_gets_its_icon_again() {
        with_window(|handle| {
            let wanted = |windows: Vec<Handle>| Wanted { windows, size: 2 };
            let (sender, all_wanted) = channel();
            sender.send(wanted(vec![handle])).unwrap();
            let sender = RefCell::new(Some(sender));
            let count = std::cell::Cell::new(0);
            look_for_icons(&all_wanted, |_| {
                count.set(count.get() + 1);
                // This thread is busy with one icon while two more lists arrive.
                if let Some(sender) = sender.take() {
                    sender.send(wanted(Vec::new())).unwrap();
                    sender.send(wanted(vec![handle])).unwrap();
                }
                true
            });
            assert_eq!(count.get(), 2);
        });
    }
}
