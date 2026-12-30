//! Hears when somebody takes hold of a window with a button of the mouse, while they hold the
//! key for that.
//!
//! The program below the cursor must not hear of such a click, and only a hook can see to that.
//! But a hook holds up every movement of the mouse until it is done with it. So there only is
//! one while the key is held. To know when that is, this asks Windows for a copy of what the
//! keyboard sends, and looks for nothing but that key. The hook is a new one each time, so it
//! does not matter if Windows has quietly removed the last one.

use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;

use anyhow::{Context, Result, bail};
use tracing::error;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_READOBJECTS, OpenInputDesktop,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GA_ROOT, GetAncestor, GetMessageW, HC_ACTION, KillTimer, MSG,
    MSLLHOOKSTRUCT, PostThreadMessageW, SetTimer, WH_MOUSE_LL, WM_APP, WM_INPUT, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP, WindowFromPoint,
};

use super::home;
use super::hook::Hook;
use super::keyboard::{held_modifiers, press_nobodys_key};
use super::raw::{self, KEYBOARD};
use super::run::Message;
use crate::geom::vec2;
use crate::keys::{Key, Modifiers};
use crate::manager::{Handle, Purpose};

/// What has to be held is in `wparam`.
const LISTEN: u32 = WM_APP + 1;
/// Somebody has taken hold of a window.
const GRASPED: u32 = WM_APP + 2;
/// Nobody holds a button any more that programs have not heard of.
const FREE: u32 = WM_APP + 3;
/// How often the hook is put in place again while there is one, in milliseconds.
const RENEW_EVERY: u32 = 1_000;

/// Tells the thread with the buttons what has to be held.
pub struct Buttons {
    thread: u32,
    has_moved: Arc<AtomicBool>,
}

impl Buttons {
    pub fn new(sender: Sender<Message>) -> Result<Self> {
        let has_moved = Arc::<AtomicBool>::default();
        let (ready, is_ready) = channel();
        let work = {
            let has_moved = has_moved.clone();
            move || {
                let window = raw::invisible_window();
                // SAFETY: this only asks for a number.
                let _ = ready.send((!window.is_null()).then(|| unsafe { GetCurrentThreadId() }));
                if !window.is_null() {
                    LINE.set(Some(Line { sender, has_moved }));
                    Desk::new(window).work();
                }
            }
        };
        let thread = thread::Builder::new().name("buttons".into());
        (thread.spawn(work)).context("cannot listen to the buttons of the mouse")?;
        match is_ready.recv().context("cannot listen to the buttons")? {
            Some(thread) => Ok(Self { thread, has_moved }),
            None => bail!("there is no window to listen to the buttons with"),
        }
    }

    /// Without a modifier, programs hear of all clicks.
    pub fn listen(&self, modifier: Option<Modifiers>) {
        let number = modifier.map_or(0, to_number);
        // SAFETY: this only takes numbers. The thread has a queue, because it has a window.
        if unsafe { PostThreadMessageW(self.thread, LISTEN, number, 0) } == 0 {
            error!("nobody listens to the buttons of the mouse any more");
        }
    }

    /// Whoever is about to look where the cursor is has to call this before, or it would miss
    /// where that goes meanwhile.
    pub fn silence(&self) {
        self.has_moved.store(false, Ordering::Release);
    }
}

fn to_number(modifiers: Modifiers) -> usize {
    let Modifiers {
        ctrl,
        alt,
        shift,
        logo,
    } = modifiers;
    let all = [ctrl, alt, shift, logo].map(usize::from);
    all.iter().rev().fold(0, |number, bit| number << 1 | bit)
}

fn from_number(number: usize) -> Option<Modifiers> {
    let has = |bit: usize| number >> bit & 1 != 0;
    (number != 0).then(|| Modifiers {
        ctrl: has(0),
        alt: has(1),
        shift: has(2),
        logo: has(3),
    })
}

/// Whether this is one of the keys that have to be held.
fn is_part_of(key: Key, modifiers: Modifiers) -> bool {
    match key {
        0x10 | 0xA0 | 0xA1 => modifiers.shift,
        0x11 | 0xA2 | 0xA3 => modifiers.ctrl,
        0x12 | 0xA4 | 0xA5 => modifiers.alt,
        0x5B | 0x5C => modifiers.logo,
        _ => false,
    }
}

// --- what a click means ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Left,
    Right,
    Other,
}

#[derive(Debug, Clone, Copy)]
enum Event {
    Down(Button),
    Up(Button),
    Moved,
}

/// What the manager should know.
#[derive(Debug, Clone, Copy, PartialEq)]
enum News {
    Grasped(Handle, Purpose),
    Moved,
    Released,
}

/// What the hook needs. It runs on the thread that has put it in place.
#[derive(Debug, Default)]
struct Catch {
    /// The button that holds a window.
    holding: Option<Button>,
    /// Buttons that nobody else has heard of going down, so nobody may hear them come up.
    kept: Vec<Button>,
}

impl Catch {
    /// What this means, and whether to keep it from others. `target` is the window that somebody
    /// means by pressing a button now, if any.
    fn on_event(
        &mut self,
        event: Event,
        target: impl FnOnce() -> Option<Handle>,
    ) -> (Option<News>, bool) {
        match event {
            Event::Moved => (self.holding.map(|_| News::Moved), false),
            Event::Up(button) => {
                let was_kept = self.forget(button);
                let was_holding = self.holding.take_if(|other| *other == button).is_some();
                (was_holding.then_some(News::Released), was_kept)
            }
            Event::Down(button) => self.press(button, target),
        }
    }

    fn press(
        &mut self,
        button: Button,
        target: impl FnOnce() -> Option<Handle>,
    ) -> (Option<News>, bool) {
        // If it is down already it has come up while nobody could see that, for example because
        // the screen was locked.
        self.forget(button);
        let was_holding = self.holding.take_if(|other| *other == button).is_some();
        if self.holding.is_some() {
            self.kept.push(button);
            return (None, true);
        }
        let purpose = match button {
            Button::Left => Some(Purpose::Carry),
            Button::Right => Some(Purpose::Resize),
            Button::Other => None,
        };
        let grasped = purpose.and_then(|purpose| Some(News::Grasped(target()?, purpose)));
        if grasped.is_none() {
            return (was_holding.then_some(News::Released), false);
        }
        self.holding = Some(button);
        self.kept.push(button);
        (grasped, true)
    }

    fn forget(&mut self, button: Button) -> bool {
        let before = self.kept.len();
        self.kept.retain(|other| *other != button);
        self.kept.len() < before
    }

    fn is_busy(&self) -> bool {
        !self.kept.is_empty()
    }

    /// Nobody will say when the buttons come up that are down now.
    fn give_up(&mut self) -> Option<News> {
        self.kept.clear();
        self.holding.take().map(|_| News::Released)
    }
}

// --- the hook --------------------------------------------------------------

/// To the manager.
struct Line {
    sender: Sender<Message>,
    has_moved: Arc<AtomicBool>,
}

impl Line {
    fn tell(&self, news: News, at: POINT) {
        let message = match news {
            News::Grasped(window, purpose) => Message::Grasp {
                window,
                at: vec2(at.x.into(), at.y.into()),
                purpose,
            },
            // Once is enough until somebody has looked.
            News::Moved if self.has_moved.swap(true, Ordering::AcqRel) => return,
            News::Moved => Message::Pull,
            News::Released => Message::Release,
        };
        // If nobody listens any more, aura-win is about to end.
        let _ = self.sender.send(message);
    }
}

thread_local! {
    static CATCH: RefCell<Catch> = RefCell::default();
    static LINE: RefCell<Option<Line>> = const { RefCell::new(None) };
    /// What has to be held.
    static MODIFIER: RefCell<Option<Modifiers>> = const { RefCell::new(None) };
}

fn event_of(message: u32) -> Option<Event> {
    Some(match message {
        WM_MOUSEMOVE => Event::Moved,
        WM_LBUTTONDOWN => Event::Down(Button::Left),
        WM_LBUTTONUP => Event::Up(Button::Left),
        WM_RBUTTONDOWN => Event::Down(Button::Right),
        WM_RBUTTONUP => Event::Up(Button::Right),
        WM_MBUTTONDOWN | WM_XBUTTONDOWN => Event::Down(Button::Other),
        WM_MBUTTONUP | WM_XBUTTONUP => Event::Up(Button::Other),
        _ => return None,
    })
}

/// The window at a point if aura-win manages it and exactly the right keys are held.
fn target_at(point: POINT) -> Option<Handle> {
    let modifier = MODIFIER.with_borrow(|modifier| *modifier)?;
    if held_modifiers() != modifier {
        return None;
    }
    // SAFETY: this only takes numbers and asks for handles. Windows only asks windows of this
    // very thread what is at a point, and there is none that anybody can see.
    let window = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    home::is_claimed(window).then(|| window.into())
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let event = event_of(wparam as u32).filter(|_| code == HC_ACTION as i32);
    if let Some(event) = event {
        // SAFETY: for this code Windows passes on such a structure.
        let at = unsafe { (*(lparam as *const MSLLHOOKSTRUCT)).pt };
        if on_event(event, at) {
            return 1;
        }
    }
    // SAFETY: this passes on what Windows has said.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Says whether to keep it from others.
fn on_event(event: Event, at: POINT) -> bool {
    let (news, is_kept, is_free) = CATCH.with_borrow_mut(|catch| {
        let was_busy = catch.is_busy();
        let (news, is_kept) = catch.on_event(event, || target_at(at));
        (news, is_kept, was_busy && !catch.is_busy())
    });
    if let Some(news) = news {
        LINE.with_borrow(|line| line.iter().for_each(|line| line.tell(news, at)));
    }
    let is_grasped = matches!(news, Some(News::Grasped(..)));
    for (message, is_meant) in [(GRASPED, is_grasped), (FREE, is_free)] {
        if is_meant {
            // SAFETY: this only takes numbers, and does not wait.
            unsafe { PostThreadMessageW(GetCurrentThreadId(), message, 0, 0) };
        }
    }
    is_kept
}

struct Desk {
    window: HWND,
    hook: Hook,
    /// Says when to put the hook in place again. 0 if there is none.
    timer: usize,
}

impl Desk {
    fn new(window: HWND) -> Self {
        Self {
            window,
            hook: Hook::new(WH_MOUSE_LL, Some(on_mouse)),
            timer: 0,
        }
    }

    fn work(&mut self) {
        // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
        unsafe {
            // Everything that the mouse does waits for this thread while there is a hook.
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut message: MSG = zeroed();
            while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                match message.message {
                    LISTEN => self.listen(from_number(message.wParam)),
                    WM_INPUT => {
                        self.on_key(message.lParam);
                        DispatchMessageW(&raw const message);
                    }
                    GRASPED => hide_modifier(),
                    FREE | WM_TIMER => self.look(),
                    _ => {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        }
    }

    fn listen(&mut self, modifier: Option<Modifiers>) {
        MODIFIER.set(modifier);
        if !raw::listen(self.window, KEYBOARD, modifier.is_some()) && modifier.is_some() {
            error!("Windows does not say when a key is held, so windows only move by their edges");
        }
        self.look();
    }

    fn on_key(&mut self, input: LPARAM) {
        let modifier = MODIFIER.with_borrow(|modifier| *modifier);
        let key = raw::key_of(input).zip(modifier);
        let Some(((_, is_up), _)) = key.filter(|((key, _), held)| is_part_of(*key, *held)) else {
            return;
        };
        // Windows sends this before it says itself that the key is held or not.
        match is_up {
            true if CATCH.with_borrow(Catch::is_busy) => {}
            true => self.remove_hook(),
            // It repeats.
            false if self.hook.is_there() => {}
            false => self.put_hook_in_place(),
        }
    }

    /// Has a hook, always a new one, for as long as somebody may need it.
    fn look(&mut self) {
        if !hears_the_mouse()
            && let Some(news) = CATCH.with_borrow_mut(Catch::give_up)
        {
            // It does not matter where the mouse is for that.
            LINE.with_borrow(|line| {
                line.iter()
                    .for_each(|line| line.tell(news, POINT::default()))
            });
        }
        let is_held = MODIFIER.with_borrow(|modifier| *modifier == Some(held_modifiers()));
        match is_held || CATCH.with_borrow(Catch::is_busy) {
            true => self.put_hook_in_place(),
            false => self.remove_hook(),
        }
    }

    fn put_hook_in_place(&mut self) {
        self.hook.put_in_place();
        if self.timer == 0 {
            // SAFETY: this only takes numbers. The timer sends messages to this thread.
            self.timer = unsafe { SetTimer(null_mut(), 0, RENEW_EVERY, None) };
        }
    }

    fn remove_hook(&mut self) {
        self.hook.remove();
        if self.timer != 0 {
            // SAFETY: this is a timer that this thread has started.
            unsafe { KillTimer(null_mut(), self.timer) };
            self.timer = 0;
        }
    }
}

/// Whether any program does. While the screen is locked, or Windows asks whether a program may
/// change something, the mouse belongs to a desktop that nobody else can open.
fn hears_the_mouse() -> bool {
    // SAFETY: this only takes numbers, and the desktop is closed again.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        !desktop.is_null() && CloseDesktop(desktop) != 0
    }
}

/// Programs have not heard of the click, so they would open a menu when the key comes up.
fn hide_modifier() {
    let modifier = MODIFIER.with_borrow(|modifier| *modifier);
    if modifier.is_some_and(|modifier| modifier.alt || modifier.logo) {
        press_nobodys_key();
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;
    use std::ptr::null;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::SystemServices::SS_NOTIFY;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        SendInput, VK_MENU,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetCursorPos, GetSystemMetrics, PM_REMOVE, PeekMessageW,
        SM_CXSCREEN, SM_CYSCREEN, SetCursorPos, WS_BORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    };

    use super::Button::{Left, Other, Right};
    use super::Event::{Down, Moved, Up};
    use super::*;
    use crate::geom::Rect;
    use crate::manager::Look;

    const WINDOW: Handle = Handle(7);
    const CARRIED: News = News::Grasped(WINDOW, Purpose::Carry);
    const RESIZED: News = News::Grasped(WINDOW, Purpose::Resize);

    /// While the key is held, or not.
    fn events(catch: &mut Catch, is_meant: bool, events: &[Event]) -> Vec<(Option<News>, bool)> {
        let target = || is_meant.then_some(WINDOW);
        let events = events.iter();
        events.map(|it| catch.on_event(*it, target)).collect()
    }

    #[test]
    fn nobody_else_hears_of_a_click_that_takes_hold_of_a_window() {
        for (button, news) in [(Left, CARRIED), (Right, RESIZED)] {
            let mut catch = Catch::default();
            // It does not matter when the key comes up.
            assert_eq!(
                events(&mut catch, true, &[Down(button)]),
                [(Some(news), true)]
            );
            assert!(catch.is_busy());
            let heard = events(&mut catch, false, &[Moved, Moved, Up(button), Moved]);
            let moved = (Some(News::Moved), false);
            let over = (Some(News::Released), true);
            assert_eq!(heard, [moved, moved, over, (None, false)]);
            assert!(!catch.is_busy());
        }
    }

    /// It may come up while the screen is locked, and nobody hears of that.
    #[test]
    fn a_button_that_never_comes_up_takes_no_other_clicks_away() {
        let mut catch = Catch::default();
        events(&mut catch, true, &[Down(Left), Down(Right), Moved]);
        assert_eq!(catch.give_up(), Some(News::Released));
        assert_eq!(catch.give_up(), None);
        assert!(!catch.is_busy());
        let all = [Moved, Down(Right), Up(Right), Up(Left)];
        assert_eq!(events(&mut catch, false, &all), [(None, false); 4]);
    }

    #[test]
    fn everybody_hears_of_all_other_clicks() {
        let mut catch = Catch::default();
        let all = [Down(Left), Moved, Up(Left), Down(Right), Up(Right)];
        assert_eq!(events(&mut catch, false, &all), [(None, false); 5]);
        let other = [Down(Other), Up(Other)];
        assert_eq!(events(&mut catch, true, &other), [(None, false); 2]);
    }

    #[test]
    fn other_buttons_do_nothing_while_one_holds_a_window() {
        let mut catch = Catch::default();
        events(&mut catch, true, &[Down(Left)]);
        for button in [Right, Other] {
            let heard = events(&mut catch, true, &[Down(button), Up(button)]);
            assert_eq!(heard, [(None, true); 2]);
        }
        // This one comes up last.
        events(&mut catch, true, &[Down(Right)]);
        let over = (Some(News::Released), true);
        assert_eq!(events(&mut catch, true, &[Up(Left)]), [over]);
        assert!(catch.is_busy());
        assert_eq!(events(&mut catch, true, &[Up(Right)]), [(None, true)]);
        assert!(!catch.is_busy());
    }

    #[test]
    fn a_button_that_never_came_up_is_not_stuck() {
        let mut catch = Catch::default();
        events(&mut catch, true, &[Down(Left)]);
        let heard = events(&mut catch, false, &[Down(Left), Moved, Up(Left)]);
        let over = (Some(News::Released), false);
        assert_eq!(heard, [over, (None, false), (None, false)]);
        assert!(!catch.is_busy());
        // Or it takes hold of the next window right away.
        for _ in 0..2 {
            let heard = events(&mut catch, true, &[Down(Left)]);
            assert_eq!(heard, [(Some(CARRIED), true)]);
        }
    }

    #[test]
    fn what_has_to_be_held_arrives_at_the_thread() {
        let nothing = Modifiers::default();
        assert_eq!(from_number(0), None);
        for number in 1..16 {
            let held = from_number(number).unwrap();
            assert_ne!(held, nothing);
            assert_eq!(to_number(held), number);
        }
        let alt = Modifiers {
            alt: true,
            ..nothing
        };
        assert_eq!(from_number(to_number(alt)), Some(alt));
        assert!(is_part_of(0x12, alt) && is_part_of(0xA5, alt));
        assert!(!is_part_of(0x11, alt) && !is_part_of(0x41, alt));
    }

    #[test]
    fn it_only_listens_to_the_keyboard_if_somebody_wants_to_know() {
        let (sender, _messages) = channel();
        let buttons = Buttons::new(sender).unwrap();
        let alt = from_number(2);
        for _ in 0..2 {
            buttons.listen(alt);
            raw::tests::until_heard(KEYBOARD, true);
            buttons.listen(None);
            raw::tests::until_heard(KEYBOARD, false);
        }
    }

    /// A window in the middle of the screen that never has the focus, and what it hears.
    struct Target(HWND);

    impl Target {
        const SIZE: i32 = 300;

        fn new() -> Self {
            let class = super::super::wide("Static");
            let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|it| {
                // SAFETY: this only takes a number.
                unsafe { GetSystemMetrics(it) }
            });
            let [x, y] = [w, h].map(|size| (size - Self::SIZE) / 2);
            let extended = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            // It only hears of clicks with this.
            let style = WS_POPUP | WS_VISIBLE | WS_BORDER | SS_NOTIFY;
            let (size, none) = (Self::SIZE, null_mut());
            // SAFETY: the name of the class ends with a zero, and Windows has made it.
            let hwnd = unsafe {
                let class = class.as_ptr();
                let text = class;
                CreateWindowExW(
                    extended,
                    class,
                    text,
                    style,
                    x,
                    y,
                    size,
                    size,
                    none,
                    none,
                    none,
                    null(),
                )
            };
            assert!(!hwnd.is_null());
            let look = Look {
                outer: Rect::new(x.into(), y.into(), size.into(), size.into()),
                ..Look::default()
            };
            assert!(home::claim(hwnd.into(), &look));
            Self(hwnd)
        }

        /// How many buttons it hears going down in this time.
        fn clicks_in(&self, milliseconds: u64) -> usize {
            let start = Instant::now();
            let mut count = 0;
            while start.elapsed() < Duration::from_millis(milliseconds) {
                // SAFETY: the message is ours, and the window belongs to this thread.
                unsafe {
                    let mut message: MSG = zeroed();
                    while PeekMessageW(&raw mut message, self.0, 0, 0, PM_REMOVE) != 0 {
                        let is_click = [WM_LBUTTONDOWN, WM_RBUTTONDOWN].contains(&message.message);
                        count += usize::from(is_click);
                        DispatchMessageW(&raw const message);
                    }
                }
                thread::sleep(Duration::from_millis(2));
            }
            count
        }
    }

    impl Drop for Target {
        fn drop(&mut self) {
            // SAFETY: this thread has made the window.
            unsafe { DestroyWindow(self.0) };
        }
    }

    fn press_alt(is_up: bool) {
        // SAFETY: the input is complete, and Windows gets its size.
        unsafe {
            let mut input: INPUT = zeroed();
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = VK_MENU;
            input.Anonymous.ki.dwFlags = if is_up { KEYEVENTF_KEYUP } else { 0 };
            SendInput(1, &raw const input, size_of::<INPUT>() as i32);
        }
    }

    fn use_mouse(flags: u32, by: i32) {
        // SAFETY: as above.
        unsafe {
            let mut input: INPUT = zeroed();
            input.r#type = INPUT_MOUSE;
            (input.Anonymous.mi.dx, input.Anonymous.mi.dwFlags) = (by, flags);
            SendInput(1, &raw const input, size_of::<INPUT>() as i32);
        }
    }

    const LEFT: [u32; 2] = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP];
    const RIGHT: [u32; 2] = [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP];

    /// Puts the cursor on the window, and drags it a bit. Says how many clicks that hears.
    fn drag(target: &Target, [down, up]: [u32; 2]) -> usize {
        // SAFETY: this only takes numbers.
        unsafe {
            let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|it| GetSystemMetrics(it));
            SetCursorPos(w / 2, h / 2);
        }
        let mut count = target.clicks_in(30);
        use_mouse(down, 0);
        for _ in 0..5 {
            count += target.clicks_in(10);
            use_mouse(MOUSEEVENTF_MOVE, 5);
        }
        count += target.clicks_in(10);
        use_mouse(up, 0);
        count + target.clicks_in(50)
    }

    #[test]
    #[ignore = "moves the mouse and presses alt on the desktop of whoever runs this"]
    fn only_a_click_with_the_key_takes_hold_of_a_window() {
        let (sender, messages) = channel();
        let buttons = Buttons::new(sender).unwrap();
        buttons.listen(from_number(2));
        raw::tests::until_heard(KEYBOARD, true);
        let mut before = POINT { x: 0, y: 0 };
        // SAFETY: Windows writes to a point that is ours.
        unsafe { GetCursorPos(&raw mut before) };
        let target = Target::new();
        let without = [drag(&target, LEFT), drag(&target, RIGHT)];
        let is_quiet = messages.try_iter().next().is_none();
        press_alt(false);
        let with = [drag(&target, LEFT), drag(&target, RIGHT)];
        press_alt(true);
        target.clicks_in(100);
        let news: Vec<_> = messages.try_iter().collect();
        let after = drag(&target, LEFT);
        // SAFETY: this only takes numbers.
        unsafe { SetCursorPos(before.x, before.y) };

        assert_eq!((without, is_quiet), ([1, 1], true));
        assert_eq!((with, after), ([0, 0], 1));
        let grasped = news.iter().filter_map(|message| match message {
            Message::Grasp { purpose, .. } => Some(*purpose),
            _ => None,
        });
        let grasped: Vec<_> = grasped.collect();
        assert_eq!(grasped, [Purpose::Carry, Purpose::Resize]);
        let count = |is_it: fn(&Message) -> bool| news.iter().filter(|it| is_it(it)).count();
        assert_eq!(count(|it| matches!(it, Message::Release)), 2);
        // Nobody has looked, so once has to do.
        assert_eq!(count(|it| matches!(it, Message::Pull)), 1);
        assert!(messages.try_iter().next().is_none());
    }
}
