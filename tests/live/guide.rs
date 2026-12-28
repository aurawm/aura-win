//! The page that says what the keys do.

use std::collections::HashSet;
use std::ptr::null_mut;

use aura_win::geom::{Rect, Vec2};
use aura_win::manager::{Handle, Os};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, HDC,
    ReleaseDC, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN};

use crate::stage::{Stage, until, wait};

#[link(name = "user32")]
unsafe extern "system" {
    /// Has a window draw itself somewhere else. The other bindings only have it with those for
    /// printers.
    fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> i32;
}

/// All the colours that a window has.
fn colors(window: Handle, size: Vec2) -> HashSet<u32> {
    let (w, h) = (size.x as i32, size.y as i32);
    // SAFETY: everything that this makes is ours, and goes away in the right order.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(dc, bitmap);
        assert_ne!(PrintWindow(window.0 as HWND, dc, 0), 0);
        let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
        let colors = all.map(|(x, y)| GetPixel(dc, x, y)).collect();
        SelectObject(dc, before);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        colors
    }
}

fn open(stage: &Stage) -> (Handle, Rect) {
    stage.act("show-keys");
    until("the page is there", || stage.page().is_some());
    let page = stage.page().unwrap();
    (page, stage.os.look(page).unwrap().outer)
}

#[test]
fn the_page_about_the_keys_comes_and_goes() {
    let stage = Stage::with("border-focused = \"#ff0080\"", 1);
    until("it is a tile", || stage.is_settled(&["app 0"]));
    let before = stage.frame("app 0");
    let (page, place) = open(&stage);
    let usable = stage.os.monitors()[0].usable;
    assert!(
        (place.center() - usable.center()).length() < 2.0,
        "{place:?}"
    );
    assert!(usable.contains(place.min()) && usable.contains(place.max()));
    // The background, what the keys do, and the keys.
    let colors = colors(page, place.size());
    for color in [0x001f_1514, 0x00f5_cac0, 0x0080_00ff] {
        assert!(colors.contains(&color), "{color:#x} is missing");
    }

    // It is none of the windows, and stays until somebody wants it to go.
    wait(1.2);
    assert_eq!(stage.page(), Some(page));
    assert_eq!(stage.state()["windows"].as_array().unwrap().len(), 1);
    assert_eq!(stage.frame("app 0"), before);
    stage.act("show-keys");
    until("it is gone", || stage.page().is_none());

    let (page, _) = open(&stage);
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { PostMessageW(page.0 as HWND, WM_LBUTTONDOWN, 0, 0) };
    until("a click closes it", || stage.page().is_none());
}

#[test]
fn nothing_is_left_of_a_page_that_was_closed() {
    let stage = Stage::with("", 1);
    let round = || {
        open(&stage);
        stage.act("show-keys");
        until("it is gone", || stage.page().is_none());
    };
    (0..5).for_each(|_| round());
    let before = stage.usage();
    (0..40).for_each(|_| round());
    let after = stage.usage();
    assert!(
        after.gdi_objects <= before.gdi_objects + 2,
        "{before:?} {after:?}"
    );
    assert!(
        after.user_objects <= before.user_objects + 2,
        "{before:?} {after:?}"
    );
}
