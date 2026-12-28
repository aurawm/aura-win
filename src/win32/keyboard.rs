//! Hears when somebody presses one of our keys.
//!
//! Windows has two ways to do this. It can tell a program about a combination that it has
//! registered: that never slows down anybody else's keys, works while the window of an
//! administrator has the focus, and there is nothing that could get lost. But it does not
//! give away combinations that it needs itself, or that another program has. Only for
//! those there is a hook, which sees every key before anybody else does. Windows quietly
//! removes a hook that takes too long, so this one does next to nothing and is put in
//! place again and again.

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use anyhow::{Context, Result};
use tracing::{error, info, warn};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN, RegisterHotKey, SendInput, UnregisterHotKey, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, KillTimer,
    LLKHF_UP, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY, WM_TIMER,
};

use super::run::Message;
use crate::config::Binding;
use crate::keys::{Key, Modifiers};

/// There are new bindings to take over.
const REBIND: u32 = WM_APP + 1;
/// One of ours was pressed that only the hook can see.
const CAUGHT: u32 = WM_APP + 2;
/// How often the hook is put in place again, in milliseconds.
const RENEW_EVERY: u32 = 30_000;
/// A key that is held repeats sooner than this, in milliseconds. If it takes longer, nobody has
/// said that it came up, for example because the screen was locked meanwhile.
const LONGEST_REPEAT: u32 = 2_000;
/// A key that no keyboard has and no program knows.
pub(super) const NOBODYS_KEY: u16 = 0xE8;

/// Tells the thread with the keys about new ones.
pub struct Keyboard {
    thread: u32,
    bindings: Sender<Vec<Binding>>,
}

impl Keyboard {
    pub fn new(sender: Sender<Message>) -> Result<Self> {
        let (bindings, new_bindings) = channel();
        let (ready, is_ready) = channel();
        let thread = thread::Builder::new().name("keyboard".into());
        thread
            .spawn(move || {
                // SAFETY: looking for a message has Windows create a queue, so that nothing
                // that somebody posts from now on gets lost.
                unsafe {
                    let mut message: MSG = zeroed();
                    let nobody = std::ptr::null_mut();
                    PeekMessageW(&raw mut message, nobody, 0, 0, PM_NOREMOVE);
                    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                    let _ = ready.send(GetCurrentThreadId());
                }
                Desk::new(sender).work(&new_bindings);
            })
            .context("cannot listen to keys")?;
        let thread = is_ready.recv().context("cannot listen to keys")?;
        Ok(Self { thread, bindings })
    }

    pub fn bind(&self, bindings: Vec<Binding>) {
        let is_there = self.bindings.send(bindings).is_ok();
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        if !is_there || unsafe { PostThreadMessageW(self.thread, REBIND, 0, 0) } == 0 {
            error!("nobody listens to the keys any more");
        }
    }
}

/// What the hook needs. It runs on the thread that has put it in place.
#[derive(Default)]
struct Catch {
    bindings: Vec<Binding>,
    thread: u32,
    /// Keys that nobody else has heard of being pressed, so nobody may hear them come up, and
    /// when they were pressed or have repeated last.
    down: Vec<(Key, u32)>,
}

impl Catch {
    /// The binding that somebody has just pressed, and whether to keep the key from others.
    fn on_key(&mut self, press: Press, held: Modifiers) -> (Option<usize>, bool) {
        let Press { key, is_up, time } = press;
        let last = self.down.iter().position(|(other, _)| *other == key);
        let last = last.map(|index| self.down.swap_remove(index).1);
        if is_up {
            return (None, last.is_some());
        }
        let was_down = last.is_some_and(|last| time.wrapping_sub(last) < LONGEST_REPEAT);
        let is_it = |b: &Binding| (b.key, b.held) == (key, held);
        let index = self.bindings.iter().position(is_it);
        // Also if it only repeats, and somebody has let go of a modifier meanwhile.
        let is_ours = index.is_some() || was_down;
        if is_ours {
            self.down.push((key, time));
        }
        let counts = |index: &usize| !was_down || self.bindings[*index].action.repeats();
        (index.filter(counts), is_ours)
    }
}

/// What Windows tells the hook.
#[derive(Clone, Copy)]
struct Press {
    key: Key,
    is_up: bool,
    /// In milliseconds since some moment. Starts again at 0 after 49 days.
    time: u32,
}

thread_local! {
    static CATCH: RefCell<Catch> = RefCell::default();
}

struct Desk {
    sender: Sender<Message>,
    registered: Vec<Binding>,
    hook: Option<HHOOK>,
    /// Says when to put the hook in place again. 0 if there is none.
    timer: usize,
}

impl Desk {
    fn new(sender: Sender<Message>) -> Self {
        Self {
            sender,
            registered: Vec::new(),
            hook: None,
            timer: 0,
        }
    }

    fn work(&mut self, new_bindings: &Receiver<Vec<Binding>>) {
        // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
        unsafe {
            let mut message: MSG = zeroed();
            while GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) > 0 {
                let index = message.wParam;
                match message.message {
                    REBIND => {
                        if let Some(bindings) = new_bindings.try_iter().last() {
                            self.bind(bindings);
                        }
                    }
                    WM_HOTKEY => self.press(self.registered.get(index)),
                    CAUGHT => {
                        let caught = CATCH.with_borrow(|c| c.bindings.get(index).cloned());
                        self.press(caught.as_ref());
                    }
                    WM_TIMER if self.hook.is_some() => self.put_hook_in_place(),
                    _ => {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        }
    }

    fn press(&self, binding: Option<&Binding>) {
        let Some(binding) = binding else { return };
        if binding.held.alt || binding.held.logo {
            press_nobodys_key();
        }
        // If nobody listens any more, aura-win is about to end.
        let _ = self.sender.send(Message::Act(binding.action.clone()));
    }

    fn bind(&mut self, bindings: Vec<Binding>) {
        for index in 0..self.registered.len() {
            // SAFETY: this only takes numbers.
            unsafe { UnregisterHotKey(std::ptr::null_mut(), index as i32) };
        }
        let mut refused = Vec::new();
        self.registered.clear();
        for binding in bindings {
            match register(self.registered.len(), &binding) {
                true => self.registered.push(binding),
                false => refused.push(binding),
            }
        }
        info!("{} keys are ours", self.registered.len());
        self.catch(refused);
    }

    /// Has the hook look out for these keys, if there are any.
    fn catch(&mut self, bindings: Vec<Binding>) {
        let names: Vec<_> = bindings.iter().map(ToString::to_string).collect();
        let is_needed = !bindings.is_empty();
        CATCH.with_borrow_mut(|catch| {
            catch.bindings = bindings;
            // SAFETY: this only asks for a number.
            catch.thread = unsafe { GetCurrentThreadId() };
        });
        if is_needed {
            warn!(
                "somebody else has these keys, so they need a hook: {}",
                names.join(", ")
            );
            self.put_hook_in_place();
            if self.timer == 0 {
                // SAFETY: this only takes numbers. The timer sends messages to this thread.
                self.timer = unsafe { SetTimer(std::ptr::null_mut(), 0, RENEW_EVERY, None) };
            }
            return;
        }
        if let Some(hook) = self.hook.take() {
            // SAFETY: this is a hook that this thread has put in place.
            unsafe { UnhookWindowsHookEx(hook) };
        }
        if self.timer != 0 {
            // SAFETY: this is a timer that this thread has started.
            unsafe { KillTimer(std::ptr::null_mut(), self.timer) };
            self.timer = 0;
        }
    }

    /// Windows does not say when it has removed a hook. A new one is always there.
    fn put_hook_in_place(&mut self) {
        // SAFETY: the callback lives as long as the program, whose own handle this is. The
        // old hook goes last, so that there always is one.
        unsafe {
            let program = GetModuleHandleW(std::ptr::null());
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), program, 0);
            if hook.is_null() {
                return error!("Windows does not allow a hook for the keyboard");
            }
            if let Some(old) = self.hook.replace(hook) {
                UnhookWindowsHookEx(old);
            }
        }
    }
}

fn register(index: usize, binding: &Binding) -> bool {
    let Modifiers {
        ctrl,
        alt,
        shift,
        logo,
    } = binding.held;
    let modifiers = [
        (ctrl, MOD_CONTROL),
        (alt, MOD_ALT),
        (shift, MOD_SHIFT),
        (logo, MOD_WIN),
        (!binding.action.repeats(), MOD_NOREPEAT),
    ];
    let modifiers = modifiers.into_iter().filter(|(is_held, _)| *is_held);
    let modifiers = modifiers.fold(0, |all, (_, modifier)| all | modifier);
    // SAFETY: this only takes numbers. Without a window the thread gets the messages.
    unsafe {
        let thread = std::ptr::null_mut();
        RegisterHotKey(thread, index as i32, modifiers, binding.key.into()) != 0
    }
}

/// Programs and Windows open a menu if somebody presses alt or the Windows key and nothing
/// else. They have not heard of our key, so they get to hear another one.
fn press_nobodys_key() {
    // SAFETY: both inputs are complete, and Windows gets their number and size.
    unsafe {
        let mut inputs: [INPUT; 2] = zeroed();
        for (input, flags) in inputs.iter_mut().zip([0, KEYEVENTF_KEYUP]) {
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = NOBODYS_KEY;
            input.Anonymous.ki.dwFlags = flags;
        }
        SendInput(2, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// Asks Windows each time instead of counting along. So no modifier can get stuck, not even
/// if it comes up while the screen is locked.
pub(super) fn held_modifiers() -> Modifiers {
    let is_held = |key: u16| {
        // SAFETY: this only takes a number.
        unsafe { GetAsyncKeyState(key.into()) < 0 }
    };
    Modifiers {
        ctrl: is_held(VK_CONTROL),
        alt: is_held(VK_MENU),
        shift: is_held(VK_SHIFT),
        logo: is_held(VK_LWIN) || is_held(VK_RWIN),
    }
}

/// Everything that is held down now, also the buttons of the mouse.
pub(super) fn keys_down() -> Vec<Key> {
    // SAFETY: this only takes a number.
    let is_down = |key: &Key| unsafe { GetAsyncKeyState((*key).into()) < 0 };
    (1..=0xFE).filter(is_down).collect()
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for this code Windows passes on such a structure.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let press = Press {
            key: info.vkCode as Key,
            is_up: info.flags & LLKHF_UP != 0,
            time: info.time,
        };
        let is_ours = CATCH.with_borrow_mut(|catch| {
            let (pressed, is_ours) = catch.on_key(press, held_modifiers());
            if let Some(index) = pressed {
                // SAFETY: this only takes numbers, and does not wait.
                unsafe { PostThreadMessageW(catch.thread, CAUGHT, index, 0) };
            }
            is_ours
        });
        if is_ours {
            return 1;
        }
    }
    // SAFETY: this passes on what Windows has said.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Action;
    use crate::layout::Side;

    const LOGO: Modifiers = Modifiers {
        ctrl: false,
        alt: false,
        shift: false,
        logo: true,
    };
    const NOTHING: Modifiers = Modifiers {
        logo: false,
        ..LOGO
    };
    const ONE: Key = 0x31;
    const H: Key = 0x48;

    fn catch() -> Catch {
        let binding = |key, action| Binding {
            held: LOGO,
            key,
            action,
        };
        Catch {
            bindings: vec![
                binding(ONE, Action::Workspace(0)),
                binding(H, Action::Focus(Side::Left)),
            ],
            ..Catch::default()
        }
    }

    fn down(key: Key, time: u32) -> Press {
        Press {
            key,
            is_up: false,
            time,
        }
    }

    fn up(key: Key, time: u32) -> Press {
        Press {
            is_up: true,
            ..down(key, time)
        }
    }

    #[test]
    fn nobody_else_hears_of_our_keys() {
        let mut catch = catch();
        assert_eq!(catch.on_key(down(ONE, 0), LOGO), (Some(0), true));
        // It repeats, and comes up after the modifier.
        assert_eq!(catch.on_key(down(ONE, 500), LOGO), (None, true));
        assert_eq!(catch.on_key(down(ONE, 530), NOTHING), (None, true));
        assert_eq!(catch.on_key(up(ONE, 560), NOTHING), (None, true));
        assert_eq!(catch.on_key(up(ONE, 590), NOTHING), (None, false));
    }

    #[test]
    fn everybody_hears_of_all_other_keys() {
        let mut catch = catch();
        assert_eq!(catch.on_key(down(ONE, 0), NOTHING), (None, false));
        assert_eq!(catch.on_key(up(ONE, 50), NOTHING), (None, false));
        let more = Modifiers { ctrl: true, ..LOGO };
        assert_eq!(catch.on_key(down(ONE, 100), more), (None, false));
    }

    #[test]
    fn some_keys_go_on_while_they_are_held() {
        let mut catch = catch();
        for time in [0, 500, 530] {
            assert_eq!(catch.on_key(down(H, time), LOGO), (Some(1), true));
        }
    }

    #[test]
    fn a_key_that_never_came_up_is_not_stuck() {
        let mut catch = catch();
        // The time starts again in between.
        assert_eq!(catch.on_key(down(ONE, u32::MAX - 9), LOGO), (Some(0), true));
        assert_eq!(catch.on_key(down(ONE, 5_000), NOTHING), (None, false));
        assert_eq!(catch.on_key(up(ONE, 5_050), NOTHING), (None, false));
        assert_eq!(catch.on_key(down(ONE, 6_000), LOGO), (Some(0), true));
        assert_eq!(catch.on_key(down(ONE, 9_000), LOGO), (Some(0), true));
        assert_eq!(catch.on_key(up(ONE, 19_000), LOGO), (None, true));
    }

    const F24: Key = 0x87;

    /// Whether another program could have F24 now.
    fn is_f24_free() -> bool {
        let work = || {
            let nobody = std::ptr::null_mut();
            // SAFETY: this only takes numbers, and gives the key back at once.
            unsafe {
                RegisterHotKey(nobody, 1, 0, F24.into()) != 0 && UnregisterHotKey(nobody, 1) != 0
            }
        };
        thread::spawn(work).join().unwrap()
    }

    #[test]
    fn keys_that_are_given_away_are_free_for_others() {
        let mut desk = Desk::new(channel().0);
        let binding = Binding {
            held: NOTHING,
            key: F24,
            action: Action::Workspace(6),
        };
        assert!(is_f24_free());
        for _ in 0..3 {
            desk.bind(vec![binding.clone()]);
            assert!(desk.hook.is_none() && !is_f24_free());
            desk.bind(Vec::new());
            assert!(is_f24_free());
        }
    }

    fn press_f24() {
        // SAFETY: both inputs are complete, and Windows gets their number and size.
        unsafe {
            let mut inputs: [INPUT; 2] = zeroed();
            for (input, flags) in inputs.iter_mut().zip([0, KEYEVENTF_KEYUP]) {
                input.r#type = INPUT_KEYBOARD;
                input.Anonymous.ki.wVk = F24;
                input.Anonymous.ki.dwFlags = flags;
            }
            SendInput(2, inputs.as_ptr(), size_of::<INPUT>() as i32);
        }
    }

    /// How often F24 has reached us after it was pressed three times.
    fn presses_that_arrive(keyboard: &Keyboard, messages: &Receiver<Message>) -> usize {
        let binding = Binding {
            held: NOTHING,
            key: F24,
            action: Action::Workspace(6),
        };
        // Twice, because a reload must not get in the way.
        keyboard.bind(vec![binding.clone()]);
        keyboard.bind(vec![binding]);
        thread::sleep(std::time::Duration::from_millis(300));
        for _ in 0..3 {
            press_f24();
            thread::sleep(std::time::Duration::from_millis(100));
        }
        let is_it = |m: &Message| matches!(m, Message::Act(Action::Workspace(6)));
        messages.try_iter().filter(is_it).count()
    }

    #[test]
    #[ignore = "presses F24 on the desktop of whoever runs this"]
    fn keys_arrive_with_and_without_the_hook() {
        let (sender, messages) = channel();
        let keyboard = Keyboard::new(sender).unwrap();
        assert_eq!(presses_that_arrive(&keyboard, &messages), 3);
        keyboard.bind(Vec::new());
        thread::sleep(std::time::Duration::from_millis(100));
        // Now somebody else has it, so only the hook can see it.
        let nobody = std::ptr::null_mut();
        // SAFETY: this only takes numbers, and the key is given back below.
        assert_ne!(unsafe { RegisterHotKey(nobody, 1, 0, F24.into()) }, 0);
        let count = presses_that_arrive(&keyboard, &messages);
        keyboard.bind(Vec::new());
        // SAFETY: as above.
        unsafe { UnregisterHotKey(nobody, 1) };
        assert_eq!(count, 3);
    }
}
