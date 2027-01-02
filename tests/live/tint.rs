//! How opaque windows are without the focus, as Windows itself says it, and that nothing of it stays.

use std::ptr::null_mut;
use std::time::Instant;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetLayeredWindowAttributes, GetPropW, GetWindowLongW, LWA_ALPHA, WS_EX_LAYERED,
};
use windows_sys::core::w;

use crate::program;
use crate::stage::{Stage, until, wait};

const SHEER: &str = "opacity-unfocused = 0.8\n[animation]\nopacity-time = 500";
const LEAST: u8 = 204;
const BOTH: [&str; 2] = ["app 0", "app 1"];

impl Stage {
    /// Nothing if nobody has said that.
    fn opacity(&self, title: &str) -> Option<u8> {
        let hwnd = self.window(title).0 as HWND;
        let (mut opacity, mut flags) = (0, 0);
        // SAFETY: Windows checks the handle, and writes only to what is ours.
        let is_known = unsafe {
            GetLayeredWindowAttributes(hwnd, null_mut(), &raw mut opacity, &raw mut flags)
        };
        (is_known != 0 && flags & LWA_ALPHA != 0).then_some(opacity)
    }

    fn is_as_before(&self, title: &str) -> bool {
        let hwnd = self.window(title).0 as HWND;
        // SAFETY: Windows checks the handle.
        unsafe {
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED == 0
                && GetPropW(hwnd, w!("aura-win.opacity")).is_null()
        }
    }

    fn opacities(&self) -> [Option<u8>; 2] {
        BOTH.map(|title| self.opacity(title))
    }

    fn is_dressed(&self) -> bool {
        let mut all = self.opacities();
        all.sort_unstable();
        all == [Some(LEAST), Some(u8::MAX)]
    }
}

#[test]
fn windows_get_less_opaque_bit_by_bit_when_they_lose_the_focus() {
    let stage = Stage::with(SHEER, 2);
    until("one of them is less opaque", || stage.is_dressed());
    let is_left = stage.opacities()[0] == Some(LEAST);
    let other = usize::from(is_left);
    let start = Instant::now();
    stage.act("focus left");
    if stage.opacities()[other] == Some(u8::MAX) {
        wait(0.1);
    }
    if stage.opacities()[other] == Some(u8::MAX) {
        stage.act("focus right");
    }
    let mut seen = Vec::new();
    while start.elapsed().as_secs_f64() < 1.5 {
        seen.extend(stage.opacities()[other]);
        wait(0.002);
    }
    seen.dedup();
    println!("{seen:?}");
    assert!(
        seen.len() >= 8 && seen.is_sorted_by(|a, b| a >= b),
        "{seen:?}"
    );
    assert!(stage.is_dressed());
}

#[test]
fn windows_are_as_before_once_nobody_wants_that_any_more() {
    let stage = Stage::with(SHEER, 2);
    let are_as_before = |stage: &Stage| BOTH.iter().all(|title| stage.is_as_before(title));
    until("one of them is less opaque", || stage.is_dressed());
    stage.rewrite_config("");
    stage.act("reload");
    until("they are as before", || are_as_before(&stage));
    stage.rewrite_config(SHEER);
    stage.act("reload");
    until("one of them is less opaque again", || stage.is_dressed());
    stage.act("quit");
    until("they are as before", || are_as_before(&stage));
}

#[test]
fn windows_are_as_before_after_a_crash() {
    let mut stage = Stage::with(SHEER, 2);
    until("one of them is less opaque", || stage.is_dressed());
    stage.kill();
    until("they are as before", || {
        BOTH.iter().all(|title| stage.is_as_before(title))
    });
}

/// Nobody else waits for a program that hangs.
#[test]
fn a_program_that_hangs_holds_up_nobody() {
    let mut stage = Stage::new("");
    // Two programs, because one that hangs does so with all its windows.
    stage.open("a", 1);
    stage.open("b", 2);
    stage.start();
    until("they are tiles", || {
        stage.is_settled(&["a 0", "b 0", "b 1"])
    });
    wait(1.0);
    stage.tell("a 0", program::FREEZE, 4000);
    wait(0.1);
    let start = Instant::now();
    stage.rewrite_config(SHEER);
    stage.act("reload");
    until("the others have changed", || {
        ["b 0", "b 1"]
            .iter()
            .all(|title| stage.opacity(title).is_some())
    });
    let time = start.elapsed().as_secs_f64();
    assert!(time < 2.0, "{time}");
    until("it has as well", || stage.opacity("a 0").is_some());
}
