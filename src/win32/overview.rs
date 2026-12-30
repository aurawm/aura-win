//! The window of the overview, on a thread of its own.
//!
//! It covers everything but the taskbar, and shows live pictures of the windows. The graphics card
//! makes them smaller and moves them, so the programs do not notice, and nothing has to be drawn
//! while everything glides: even plain colours are pictures of small windows that nobody sees.
//! While it is open it has the focus. So it hears of keys and clicks like every other window, and
//! nobody types into a window that is behind it.

use std::cell::{Cell, RefCell};
use std::mem::zeroed;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};

use anyhow::Result;
use tracing::{debug, error};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, UpdateWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, HWND_BOTTOM, MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    PostThreadMessageW, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowLongPtrW, SetWindowPos, WINDOWPOS, WM_APP, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_WINDOWPOSCHANGING, WS_EX_LAYERED,
};

use super::canvas::{Canvas, OPAQUE, Piece};
use super::clock::{clock, next_picture, wait_for_beat, wait_until_seen};
use super::curtain::{backdrop, outer_of};
use super::glider::are_animations_on;
use super::hands::Hands;
use super::keyboard::held_modifiers;
use super::run::Message;
use super::scenery::{Paint, Scenery, Stroke};
use super::{bars, compositor, panel, to_pixels};
use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::keys::{Key, Modifiers};
use crate::layout::Side;
use crate::manager::{Handle, Overview, Touch};

/// What Windows calls these kinds of windows.
pub const OVERVIEW: &str = "aura-win overview";
const SWATCH: &str = "aura-win colour";
const FLOOR: &str = "aura-win floor";
/// There is something new to see.
const SHOW: u32 = WM_APP + 1;
/// How long the overview takes to vanish once everything is back in its place, in seconds. Shadows
/// come back during that, and windows whose programs are slow get there.
const FADE: f64 = 0.08;
/// Behind everything, if there is no picture of the desktop.
const BACKDROP: Color = Color([0x0b, 0x0c, 0x12]);
/// More than the height of any bar above a window, in px.
const BREADTH: f64 = 200.0;

/// Tells the thread with the overview what there is to see.
pub struct OverviewWindow {
    thread: u32,
    news: Sender<Overview>,
}

impl OverviewWindow {
    pub fn new(touches: Sender<Message>, hands: Hands) -> Result<Self> {
        let (news, all_news) = channel();
        let work = move || {
            TOUCHES.set(Some(touches));
            let stage = Stage {
                hands,
                kit: None,
                view: None,
            };
            { stage }.work(&all_news);
        };
        let thread = panel::start(
            "overview",
            &[OVERVIEW, SWATCH, FLOOR],
            Some(procedure),
            work,
        )?;
        Ok(Self { thread, news })
    }

    pub fn show(&self, overview: Overview) {
        let time = if are_animations_on() {
            overview.time
        } else {
            0.0
        };
        let overview = Overview { time, ..overview };
        let is_there = self.news.send(overview).is_ok();
        if !is_there || !self.post(SHOW) {
            error!("nobody shows the overview any more");
        }
    }

    fn post(&self, message: u32) -> bool {
        // SAFETY: this only takes numbers. The thread has a queue since it is ready.
        unsafe { PostThreadMessageW(self.thread, message, 0, 0) != 0 }
    }
}

impl Drop for OverviewWindow {
    fn drop(&mut self) {
        self.post(WM_QUIT);
    }
}

/// Where the mouse has gone since somebody has asked last.
static MOVED: Mutex<Option<Vec2>> = Mutex::new(None);

/// Whoever hears that the mouse has moved over the overview has to ask for this. Only then they
/// hear of it again, so a fast mouse does not keep them busy.
pub fn last_move() -> Option<Vec2> {
    MOVED.lock().unwrap_or_else(PoisonError::into_inner).take()
}

thread_local! {
    static TOUCHES: RefCell<Option<Sender<Message>>> = const { RefCell::new(None) };
    static CURSOR: Cell<Vec2> = const { Cell::new(Vec2::ZERO) };
    /// Whether the overview is behind the taskbar and the like, and has to stay there. Otherwise
    /// it would come to the front with the focus.
    static HAS_PLACE: Cell<bool> = const { Cell::new(false) };
}

fn tell(message: Message) {
    // If nobody listens any more, aura-win is about to end.
    TOUCHES.with_borrow(|touches| {
        let _ = touches.as_ref().map(|touches| touches.send(message));
    });
}

/// The thread with the overview, whether that is open or not.
struct Stage {
    hands: Hands,
    /// It stays, because it takes longer to make than everything else.
    kit: Option<Kit>,
    view: Option<View>,
}

impl Stage {
    fn work(&mut self, news: &Receiver<Overview>) {
        // SAFETY: the message is ours, and Windows fills it in before anybody uses it.
        let mut message: MSG = unsafe { zeroed() };
        loop {
            let is_busy = self.view.as_mut().is_some_and(View::is_busy);
            if !next(&mut message, is_busy) {
                self.go_on();
                continue;
            }
            match message.message {
                WM_QUIT => return,
                SHOW => {
                    // Only the last ones still matter.
                    if let Some(overview) = news.try_iter().last() {
                        self.change(overview);
                    }
                }
                // SAFETY: Windows has filled in the message.
                _ => _ = unsafe { DispatchMessageW(&raw const message) },
            }
        }
    }

    fn change(&mut self, overview: Overview) {
        if let Some(view) = &mut self.view {
            let opens = overview.is_open && !view.scenery.is_open();
            view.change(overview);
            if opens {
                self.hands.give_focus(Some(view.canvas.window().into()));
            }
            return;
        }
        if !overview.is_open {
            return;
        }
        let kit = self.kit.take().filter(|kit| kit.fits(&overview));
        self.kit = kit.or_else(|| Kit::new(&overview));
        self.view = (self.kit.as_mut()).and_then(|kit| View::new(overview, kit));
        match &self.view {
            Some(view) => self.hands.give_focus(Some(view.canvas.window().into())),
            None => {
                error!("Windows does not open a window for the overview");
                tell(Message::Touch(Touch::Leave));
            }
        }
    }

    fn go_on(&mut self) {
        let (Some(view), Some(kit)) = (&mut self.view, &mut self.kit) else {
            return;
        };
        if view.go_on(kit) {
            wait_for_beat();
        } else {
            self.view = None;
        }
    }
}

/// The next message, if there is one. If nobody is busy this waits for it.
fn next(message: &mut MSG, is_busy: bool) -> bool {
    // SAFETY: the message is ours, and Windows only writes to it.
    unsafe {
        if is_busy {
            return PeekMessageW(message, null_mut(), 0, 0, PM_REMOVE) != 0;
        }
        // It says 0 if this is the end, and -1 for a mistake that cannot happen here.
        GetMessageW(message, null_mut(), 0, 0);
        true
    }
}

struct View {
    canvas: Canvas,
    scenery: Scenery,
    /// What is behind everything.
    backdrop: Vec<Piece>,
    /// Whether there is something new to see that is not there yet.
    is_stale: bool,
    /// Where the cursor was in the last picture.
    cursor: Vec2,
    fades_since: Option<f64>,
    /// How many times it has been drawn since it was at rest last.
    pictures: u32,
    /// How long there was the same picture in that time, in seconds.
    longest: f64,
    drawn_at: f64,
}

impl View {
    /// It looks just as the screen did before, and everything starts from there.
    fn new(overview: Overview, kit: &mut Kit) -> Option<Self> {
        let start = clock();
        HAS_PLACE.set(false);
        let canvas = Canvas::new(OVERVIEW, WS_EX_LAYERED, overview.area)?;
        HAS_PLACE.set(true);
        let mut view = Self {
            canvas,
            scenery: Scenery::new(overview.clone(), next_picture()),
            backdrop: backdrop(overview.area),
            is_stale: true,
            cursor: CURSOR.get(),
            fades_since: None,
            pictures: 0,
            longest: 0.0,
            drawn_at: 0.0,
        };
        view.draw(kit);
        // All pictures have to be there before anybody sees it.
        wait_until_seen();
        view.canvas.set_opacity(OPAQUE);
        // All of that has taken a while, which does not count.
        view.scenery = Scenery::new(overview.clone(), next_picture());
        view.change(overview);
        let took = (clock() - start) * 1000.0;
        debug!("the overview is there after {took:.0} ms");
        Some(view)
    }

    fn change(&mut self, overview: Overview) {
        let now = next_picture();
        self.scenery.change(overview, now, CURSOR.get());
        self.is_stale = true;
        if self.scenery.is_open() && self.fades_since.take().is_some() {
            self.canvas.set_opacity(OPAQUE);
        }
    }

    fn is_busy(&mut self) -> bool {
        let has_moved = self.scenery.is_carrying() && self.cursor != CURSOR.get();
        let is_busy =
            self.is_stale || has_moved || self.scenery.is_moving() || !self.scenery.is_open();
        if !is_busy && self.pictures > 0 {
            let longest = self.longest * 1000.0;
            debug!(
                "the overview is at rest after {} pictures, the longest one took {longest:.0} ms",
                self.pictures
            );
            (self.pictures, self.longest) = (0, 0.0);
        }
        is_busy
    }

    /// Draws the next picture. Says whether there will be another one.
    fn go_on(&mut self, kit: &mut Kit) -> bool {
        let now = next_picture();
        self.scenery.go_on(now);
        self.draw(kit);
        if self.scenery.is_open() || self.scenery.is_moving() {
            return true;
        }
        let since = *self.fades_since.get_or_insert(now);
        let rest = 1.0 - (now - since) / FADE;
        self.canvas
            .set_opacity((rest.max(0.0) * f64::from(OPAQUE)) as u8);
        rest > 0.0
    }

    fn draw(&mut self, kit: &mut Kit) {
        self.cursor = CURSOR.get();
        self.is_stale = false;
        let last = std::mem::replace(&mut self.drawn_at, clock());
        if self.pictures > 0 {
            self.longest = self.longest.max(self.drawn_at - last);
        }
        self.pictures += 1;
        let mut scene = self.backdrop.clone();
        scene.push(kit.floor(&self.scenery));
        let strokes = self.scenery.strokes(self.cursor).into_iter();
        scene.extend(strokes.map(|stroke| kit.palette.piece(stroke)));
        self.canvas.show(&scene);
    }
}

/// What there is to draw with, and the parts of the workspaces, which are always the same.
struct Kit {
    accent: Color,
    area: Rect,
    /// All its pictures are gone together with that.
    compositor: u32,
    palette: Palette,
    floor: Canvas,
}

impl Kit {
    fn new(overview: &Overview) -> Option<Self> {
        let (accent, area) = (overview.accent, overview.area);
        Some(Self {
            accent,
            area,
            compositor: compositor::current_process(),
            palette: Palette::new(accent, area.size())?,
            floor: Canvas::hidden(FLOOR, area)?,
        })
    }

    fn fits(&self, overview: &Overview) -> bool {
        let is_there = self.compositor == compositor::current_process();
        is_there && self.accent == overview.accent && self.area == overview.area
    }

    fn floor(&mut self, scenery: &Scenery) -> Piece {
        let (strokes, opacity) = scenery.floor();
        let pieces: Vec<_> = strokes.iter().map(|it| self.palette.piece(*it)).collect();
        self.floor.show(&pieces);
        Piece {
            window: self.floor.window().into(),
            place: self.area,
            opacity: in_steps(opacity),
        }
    }
}

/// From 0 to 255.
fn in_steps(opacity: f64) -> u8 {
    (opacity * f64::from(OPAQUE)).round() as u8
}

/// All colours that there are.
struct Palette {
    cell: Swatch,
    light: Swatch,
    tabs: Swatch,
    edge: Swatch,
    side: Swatch,
}

impl Palette {
    /// For an overview of this size. A part of a workspace is a third of that at the most.
    fn new(accent: Color, size: Vec2) -> Option<Self> {
        let part = size * 0.5;
        Some(Self {
            cell: Swatch::new(panel::MARK, part)?,
            light: Swatch::new(panel::TEXT, part)?,
            tabs: Swatch::new(panel::BACKGROUND, vec2(size.x, BREADTH))?,
            edge: Swatch::new(accent, vec2(size.x, BREADTH))?,
            side: Swatch::new(accent, vec2(BREADTH, size.y))?,
        })
    }

    fn piece(&self, stroke: Stroke) -> Piece {
        Piece {
            window: self.window(stroke.paint),
            place: stroke.place,
            opacity: in_steps(stroke.opacity),
        }
    }

    fn window(&self, paint: Paint) -> Handle {
        let swatch = match paint {
            Paint::Window(window) => return window,
            Paint::Cell => &self.cell,
            Paint::Light => &self.light,
            Paint::Tabs => &self.tabs,
            Paint::Edge => &self.edge,
            Paint::Side => &self.side,
        };
        swatch.0.into()
    }
}

/// A window with nothing but a colour. Nobody sees it, only pictures of it. Those must not be
/// a lot larger than the window: far from the corner of the overview Windows does not show pictures
/// that it has to enlarge that much, and does not say so either.
struct Swatch(HWND);

impl Swatch {
    /// It is no larger than the main screen, because Windows only paints what is on a screen.
    fn new(color: Color, size: Vec2) -> Option<Self> {
        let screen = main_screen();
        let size = vec2(size.x.min(screen.x), size.y.min(screen.y));
        let window = panel::new_window(SWATCH, 0, Vec2::ZERO);
        if window.is_null() {
            return None;
        }
        // From here on it goes away with this, whatever happens.
        let swatch = Self(window);
        panel::set(window, DWMWA_CLOAK, 1);
        panel::set(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND as u32,
        );
        let Color([r, g, b]) = color;
        let color = u32::from_be_bytes([0, r, g, b]) as isize;
        let [_, _, w, h] = to_pixels(Rect::from_min_size(Vec2::ZERO, size));
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: the window is ours, and the number as well.
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, color);
            SetWindowPos(window, HWND_BOTTOM, 0, 0, w, h, flags);
            UpdateWindow(window);
        }
        Some(swatch)
    }
}

impl Drop for Swatch {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread, and nobody uses it any more.
        unsafe { DestroyWindow(self.0) };
    }
}

fn main_screen() -> Vec2 {
    // SAFETY: this only takes a number.
    let [w, h] = [SM_CXSCREEN, SM_CYSCREEN].map(|what| unsafe { GetSystemMetrics(what) });
    vec2(w.into(), h.into())
}

/// What a window of this thread has behind all pictures.
fn color_of(window: HWND) -> Color {
    // SAFETY: Windows checks the handle, and this is only a number.
    match unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } {
        0 => BACKDROP,
        color => {
            let [_, r, g, b] = (color as u32).to_be_bytes();
            Color([r, g, b])
        }
    }
}

/// What a key does there. Those that aura-win has everywhere work as well, but they do not come
/// here.
fn touch_of(key: Key, held: Modifiers) -> Option<Touch> {
    if held != Modifiers::default() {
        return None;
    }
    let letter = u8::try_from(key).unwrap_or_default();
    Some(match key {
        VK_LEFT => Touch::Look(Side::Left),
        VK_DOWN => Touch::Look(Side::Bottom),
        VK_UP => Touch::Look(Side::Top),
        VK_RIGHT => Touch::Look(Side::Right),
        VK_RETURN => Touch::Enter,
        VK_ESCAPE => Touch::Leave,
        _ => match letter {
            b'H' => Touch::Look(Side::Left),
            b'J' => Touch::Look(Side::Bottom),
            b'K' => Touch::Look(Side::Top),
            b'L' => Touch::Look(Side::Right),
            _ => return None,
        },
    })
}

fn point_at(lparam: LPARAM) -> Vec2 {
    let (x, y) = (lparam as i16, (lparam >> 16) as i16);
    vec2(x.into(), y.into())
}

/// Where on the screens something is that a message says of the mouse.
fn point_of(window: HWND, lparam: LPARAM) -> Vec2 {
    outer_of(window).map_or(Vec2::ZERO, Rect::min) + point_at(lparam)
}

fn move_to(at: Vec2) {
    CURSOR.set(at);
    let mut moved = MOVED.lock().unwrap_or_else(PoisonError::into_inner);
    if moved.replace(at).is_none() {
        tell(Message::Moved);
    }
}

/// The bar at the top of a screen is only a picture as well, but it hears of clicks all the same.
/// Says whether there is one.
fn pass_on(click: u32, at: Vec2) -> bool {
    let Some((bar, place)) = bars::status_at(at) else {
        return false;
    };
    let within = at - place.min();
    let at = (within.y as isize) << 16 | within.x as isize;
    // SAFETY: Windows checks the handle, and does not wait.
    unsafe { PostMessageW(bar, click, 0, at) };
    true
}

/// The same for the wheel. Its message says where on the screens that was, not where on a window.
fn pass_on_wheel(wparam: WPARAM, lparam: LPARAM) {
    if let Some((bar, _)) = bars::status_at(point_at(lparam)) {
        // SAFETY: Windows checks the handle, and does not wait.
        unsafe { PostMessageW(bar, WM_MOUSEWHEEL, wparam, lparam) };
    }
}

fn press(window: HWND, at: Vec2) {
    if pass_on(WM_LBUTTONDOWN, at) {
        return;
    }
    // So that this hears of the end wherever that is.
    // SAFETY: the window belongs to this thread.
    unsafe { SetCapture(window) };
    CURSOR.set(at);
    tell(Message::Touch(Touch::Press(at)));
}

/// Hears of everything that somebody does with the overview. Nothing if this is about something
/// else.
fn hear(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match message {
        WM_MOUSEMOVE => move_to(point_of(window, lparam)),
        WM_LBUTTONDOWN => press(window, point_of(window, lparam)),
        WM_RBUTTONDOWN => _ = pass_on(message, point_of(window, lparam)),
        WM_MOUSEWHEEL => pass_on_wheel(wparam, lparam),
        WM_LBUTTONUP => {
            // SAFETY: this is about this thread only.
            unsafe { ReleaseCapture() };
            tell(Message::Touch(Touch::Release(point_of(window, lparam))));
        }
        WM_KEYDOWN => {
            let touch = touch_of(wparam as Key, held_modifiers());
            touch.into_iter().for_each(|it| tell(Message::Touch(it)));
        }
        WM_CLOSE => tell(Message::Touch(Touch::Leave)),
        // It has no menu, and Windows would beep.
        WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCOMMAND => {}
        WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as LRESULT),
        _ => return None,
    }
    Some(0)
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        // SAFETY: Windows fills in the structure, and hears when this is done.
        WM_PAINT => unsafe {
            let mut paint = zeroed();
            let dc = BeginPaint(window, &raw mut paint);
            let size = outer_of(window).unwrap_or_default().size();
            panel::fill(dc, Rect::from_min_size(Vec2::ZERO, size), color_of(window));
            EndPaint(window, &raw const paint);
            0
        },
        WM_ERASEBKGND => 1,
        // Its size is right already.
        WM_DPICHANGED => 0,
        WM_WINDOWPOSCHANGING if HAS_PLACE.get() => {
            // SAFETY: for this message Windows passes on such a structure, and reads it again.
            unsafe { (*(lparam as *mut WINDOWPOS)).flags |= SWP_NOZORDER };
            0
        }
        _ => hear(window, message, wparam, lparam)
            .unwrap_or_else(|| panel::answer(window, message, wparam, lparam)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_choose_a_part_of_the_workspace() {
        let free = Modifiers::default();
        assert_eq!(touch_of(VK_LEFT, free), Some(Touch::Look(Side::Left)));
        for (key, side) in [
            (b'H', Side::Left),
            (b'J', Side::Bottom),
            (b'K', Side::Top),
            (b'L', Side::Right),
        ] {
            assert_eq!(touch_of(key.into(), free), Some(Touch::Look(side)));
        }
        assert_eq!(touch_of(VK_RETURN, free), Some(Touch::Enter));
        assert_eq!(touch_of(VK_ESCAPE, free), Some(Touch::Leave));
        assert_eq!(touch_of(b'A'.into(), free), None);
        let held = Modifiers { ctrl: true, ..free };
        assert_eq!(touch_of(VK_LEFT, held), None);
    }

    #[test]
    fn another_compositor_gets_other_pictures() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let overview = Overview {
            is_open: true,
            area,
            things: Vec::new(),
            chosen: Vec::new(),
            marked: None,
            carried: None,
            time: 0.0,
            accent: BACKDROP,
        };
        let (answer, answers) = std::sync::mpsc::channel();
        let work = move || {
            let mut kit = Kit::new(&overview).unwrap();
            let before = kit.fits(&overview);
            kit.compositor += 1;
            answer.send([before, kit.fits(&overview)]).unwrap();
        };
        panel::start("kit", &[SWATCH, FLOOR], Some(procedure), work).unwrap();
        assert_eq!(answers.recv(), Ok([true, false]));
    }

    #[test]
    fn a_message_says_where_the_mouse_is() {
        // To the left of the main screen, where numbers are negative.
        let at = |x: i16, y: i16| (isize::from(y) << 16) | (isize::from(x) & 0xFFFF);
        assert_eq!(point_of(null_mut(), at(300, 200)), vec2(300.0, 200.0));
        assert_eq!(point_of(null_mut(), at(-5, 200)), vec2(-5.0, 200.0));
        assert_eq!(point_of(null_mut(), at(7, -9)), vec2(7.0, -9.0));
    }
}
