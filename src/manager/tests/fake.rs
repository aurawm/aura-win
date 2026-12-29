//! A desktop that only exists in memory, with programs that behave as badly as real ones.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;

use crate::config::Color;
use crate::geom::{Rect, Vec2, vec2};
use crate::manager::{Bars, Handle, Look, Monitor, Os};
use crate::rules::Names;

pub const DESKTOP: Handle = Handle(1);
pub const TASKBAR: Handle = Handle(2);
/// How long an obedient program takes to do as it is told, in seconds.
const REACTION: f64 = 0.012;
/// How much later a window hears of something that one is to see, in seconds.
const CURTAIN: f64 = 0.04;
/// Invisible edges at the left, the right and the bottom.
const EDGE: f64 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mood {
    Obedient,
    /// Does what it is told once it goes on.
    Hung,
    /// Does what it is told once it goes on, but Windows has not noticed yet.
    Busy,
    /// Needs so long for everything that it is told, in seconds, one after the other.
    Slow(f64),
    /// Only comes in multiples of this size, and rather a bit larger than too small.
    Terminal(f64),
    /// Never gets smaller than this.
    Stubborn(Vec2),
    /// Goes back to where it wants to be, all the time.
    Restless(Rect),
}

#[derive(Debug, Clone, Copy)]
enum Order {
    Place(Rect),
    Glide(Rect),
    MoveTo(Vec2),
    Minimise,
    Restore,
}

#[derive(Debug, Clone)]
pub struct FakeWindow {
    pub handle: Handle,
    pub look: Look,
    pub names: Names,
    pub mood: Mood,
    pub is_elevated: bool,
    pub has_border: bool,
    /// Where it was when aura-win has found it.
    pub home: Option<Rect>,
    queue: Vec<(f64, Order)>,
    /// When it hears of the last order.
    heard_at: f64,
}

impl FakeWindow {
    pub fn set_frame(&mut self, frame: Rect) {
        self.look.frame = frame;
        self.look.outer = match self.look.is_maximised {
            true => frame.inset(-EDGE),
            false => Rect::from_min_size(
                frame.min() - vec2(EDGE, 0.0),
                frame.size() + vec2(2.0 * EDGE, EDGE),
            ),
        };
    }

    pub fn set_outer(&mut self, outer: Rect) {
        let frame = match self.look.is_maximised {
            true => outer.inset(EDGE),
            false => Rect::from_min_size(
                outer.min() + vec2(EDGE, 0.0),
                outer.size() - vec2(2.0 * EDGE, EDGE),
            ),
        };
        let size = match self.mood {
            Mood::Stubborn(least) => frame.size().max(least),
            Mood::Terminal(step) => vec2((frame.w / step).ceil(), (frame.h / step).ceil()) * step,
            _ => frame.size(),
        };
        self.set_frame(Rect::from_min_size(frame.min(), size));
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Place(outer) | Order::Glide(outer) => self.set_outer(outer),
            Order::MoveTo(corner) => {
                self.set_outer(Rect::from_min_size(corner, self.look.outer.size()));
            }
            Order::Minimise => self.look.is_minimised = true,
            // One that was maximised before it was minimised is maximised again.
            Order::Restore if self.look.is_minimised => self.look.is_minimised = false,
            Order::Restore => self.look.is_maximised = false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Desktop {
    pub now: f64,
    /// Front to back.
    pub windows: Vec<FakeWindow>,
    pub monitors: Vec<Monitor>,
    pub foreground: Option<Handle>,
    pub cursor: Vec2,
    /// Whether Windows says where that is.
    pub has_cursor: bool,
    /// Whether somebody holds a button of the mouse or has a menu open.
    pub is_mouse_busy: bool,
    /// Whether Windows lets anybody change the focus.
    pub is_focus_locked: bool,
    /// Everything that aura-win has asked for.
    pub requests: Vec<String>,
    pub commands: Vec<String>,
    pub bars: Bars,
    /// How much later than usual windows hear of something that one is to see, because something
    /// else keeps the screen busy, in seconds.
    pub load: f64,
    last: isize,
}

pub fn monitor(name: &str, x: f64) -> Monitor {
    Monitor {
        handle: 1,
        name: name.into(),
        area: Rect::new(x, 0.0, 1920.0, 1080.0),
        usable: Rect::new(x, 0.0, 1920.0, 1040.0),
    }
}

impl Desktop {
    pub fn window(&mut self, handle: Handle) -> &mut FakeWindow {
        let window = self.windows.iter_mut().find(|w| w.handle == handle);
        window.expect("the window exists")
    }

    pub fn has(&self, handle: Handle) -> bool {
        self.windows.iter().any(|w| w.handle == handle)
    }

    /// Opens a usual window in front of the others and gives it the focus.
    pub fn open(&mut self, name: &str) -> Handle {
        self.last += 2;
        let handle = Handle(100 + self.last);
        let mut window = FakeWindow {
            handle,
            look: Look {
                is_shown: true,
                has_caption: true,
                can_resize: true,
                has_buttons: true,
                ..Look::default()
            },
            names: Names {
                app_id: name.into(),
                class: format!("{name} window"),
                title: format!("{name} title"),
            },
            mood: Mood::Obedient,
            is_elevated: false,
            has_border: false,
            home: None,
            queue: Vec::new(),
            heard_at: 0.0,
        };
        let offset = (self.last % 10) as f64 * 20.0;
        window.set_frame(Rect::new(200.0 + offset, 150.0 + offset, 800.0, 600.0));
        self.windows.insert(0, window);
        self.foreground = Some(handle);
        handle
    }

    pub fn activate(&mut self, handle: Handle) {
        let index = self.windows.iter().position(|w| w.handle == handle);
        let window = self.windows.remove(index.expect("the window exists"));
        self.windows.insert(0, window);
        self.foreground = Some(handle);
    }

    /// Windows gives the focus to whatever comes next, wherever that is.
    fn pass_on_focus(&mut self, from: Handle) {
        if self.foreground == Some(from) {
            let next = self.windows.iter().find(|w| {
                let look = &w.look;
                w.handle != from && look.is_shown && !look.is_minimised && !look.is_cloaked
            });
            self.foreground = Some(next.map_or(DESKTOP, |window| window.handle));
        }
    }

    pub fn close(&mut self, handle: Handle) {
        self.pass_on_focus(handle);
        self.windows.retain(|window| window.handle != handle);
    }

    pub fn change(&mut self, handle: Handle, change: impl FnOnce(&mut Look)) {
        change(&mut self.window(handle).look);
        let look = &self.window(handle).look;
        if !look.is_shown || look.is_minimised || look.is_cloaked {
            self.pass_on_focus(handle);
        }
    }

    pub fn maximise(&mut self, handle: Handle) {
        let center = self.window(handle).look.frame.center();
        let on = (self.monitors.iter()).find(|m| m.area.contains(center));
        let usable = on.unwrap_or(&self.monitors[0]).usable;
        let window = self.window(handle);
        window.look.is_maximised = true;
        window.set_frame(usable);
    }

    pub fn frame(&mut self, handle: Handle) -> Rect {
        self.window(handle).look.frame
    }

    pub fn advance(&mut self, dt: f64) {
        self.now += dt;
        let mut minimised = Vec::new();
        for window in &mut self.windows {
            if matches!(window.mood, Mood::Hung | Mood::Busy) {
                continue;
            }
            let now = self.now;
            let due: Vec<_> = (window.queue)
                .extract_if(.., |(at, _)| *at <= now)
                .map(|(_, order)| order)
                .collect();
            for order in due {
                if matches!(order, Order::Minimise) {
                    minimised.push(window.handle);
                }
                window.obey(order);
            }
            if let Mood::Restless(home) = window.mood {
                window.set_frame(home);
            }
        }
        for window in minimised {
            self.pass_on_focus(window);
        }
    }

    fn enqueue(&mut self, handle: Handle, order: Order) {
        self.requests.push(format!("{order:?} for {handle:?}"));
        let now = self.now;
        if !self.has(handle) {
            return;
        }
        let heard = match order {
            Order::Glide(_) => now + CURTAIN + self.load,
            _ => now,
        };
        let window = self.window(handle);
        // Nobody asks for that any more if there is something new before it.
        if window.heard_at > now {
            window.queue.pop();
        }
        window.heard_at = heard;
        let free_at = window.queue.last().map_or(heard, |(at, _)| at.max(heard));
        let at = match window.mood {
            Mood::Slow(seconds) => free_at + seconds,
            _ => heard + REACTION,
        };
        window.queue.push((at, order));
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeOs(pub Rc<RefCell<Desktop>>);

impl Os for FakeOs {
    fn windows(&self) -> Vec<Handle> {
        let desktop = self.0.borrow();
        let shown = desktop.windows.iter().filter(|w| w.look.is_shown);
        shown.map(|window| window.handle).collect()
    }

    fn look(&self, window: Handle) -> Option<Look> {
        let desktop = self.0.borrow();
        if [DESKTOP, TASKBAR].contains(&window) {
            return Some(Look {
                is_shown: true,
                ..Look::default()
            });
        }
        let window = desktop.windows.iter().find(|w| w.handle == window);
        window.map(|window| window.look.clone())
    }

    fn names(&self, window: Handle) -> Names {
        let desktop = self.0.borrow();
        let window = desktop.windows.iter().find(|w| w.handle == window);
        window
            .map(|window| window.names.clone())
            .unwrap_or_default()
    }

    fn is_hung(&self, window: Handle) -> bool {
        let desktop = self.0.borrow();
        let window = desktop.windows.iter().find(|w| w.handle == window);
        window.is_some_and(|window| window.mood == Mood::Hung)
    }

    fn monitors(&self) -> Vec<Monitor> {
        self.0.borrow().monitors.clone()
    }

    fn foreground(&self) -> Option<Handle> {
        self.0.borrow().foreground
    }

    fn is_desktop(&self, window: Handle) -> bool {
        window == DESKTOP
    }

    fn is_bar(&self, window: Handle) -> bool {
        window == TASKBAR
    }

    fn cursor(&self) -> Option<Vec2> {
        let desktop = self.0.borrow();
        desktop.has_cursor.then_some(desktop.cursor)
    }

    fn pointed_at(&self) -> Option<Handle> {
        let desktop = self.0.borrow();
        if desktop.is_mouse_busy {
            return None;
        }
        let on = (desktop.monitors.iter()).find(|m| m.area.contains(desktop.cursor));
        if on.is_some_and(|monitor| !monitor.usable.contains(desktop.cursor)) {
            return Some(TASKBAR);
        }
        let window = desktop.windows.iter().find(|w| {
            let is_there = w.look.is_shown && !w.look.is_minimised && !w.look.is_cloaked;
            is_there && w.look.outer.contains(desktop.cursor)
        });
        let bar = desktop
            .bars
            .of_windows
            .iter()
            .find(|b| b.place.contains(desktop.cursor));
        let window = window.map(|window| window.handle);
        Some(window.or(bar.map(|bar| bar.window)).unwrap_or(DESKTOP))
    }

    fn claim(&mut self, window: Handle, look: &Look) -> bool {
        let mut desktop = self.0.borrow_mut();
        let window = desktop.window(window);
        if !window.is_elevated {
            window.home.get_or_insert(look.outer);
        }
        !window.is_elevated
    }

    fn place(&mut self, window: Handle, outer: Rect) {
        self.0.borrow_mut().enqueue(window, Order::Place(outer));
    }

    fn glide(&mut self, window: Handle, outer: Rect, _time: f64) {
        self.0.borrow_mut().enqueue(window, Order::Glide(outer));
    }

    fn has_heard(&self, window: Handle) -> bool {
        let desktop = self.0.borrow();
        let window = desktop.windows.iter().find(|w| w.handle == window);
        window.is_none_or(|window| window.heard_at <= desktop.now)
    }

    fn move_to(&mut self, window: Handle, corner: Vec2) {
        self.0.borrow_mut().enqueue(window, Order::MoveTo(corner));
    }

    fn minimise(&mut self, window: Handle) {
        self.0.borrow_mut().enqueue(window, Order::Minimise);
    }

    fn restore(&mut self, window: Handle) {
        self.0.borrow_mut().enqueue(window, Order::Restore);
    }

    fn put_below(&mut self, window: Handle, above: Handle) {
        let mut desktop = self.0.borrow_mut();
        (desktop.requests).push(format!("{window:?} below {above:?}"));
        if !desktop.has(window) || !desktop.has(above) {
            return;
        }
        let index = desktop.windows.iter().position(|w| w.handle == window);
        let moved = desktop.windows.remove(index.expect("it exists"));
        let index = desktop.windows.iter().position(|w| w.handle == above);
        (desktop.windows).insert(index.expect("it exists") + 1, moved);
    }

    fn give_focus(&mut self, window: Option<Handle>) {
        let mut desktop = self.0.borrow_mut();
        desktop.requests.push(format!("focus {window:?}"));
        if desktop.is_focus_locked {
            return;
        }
        match window {
            Some(window) if desktop.has(window) => desktop.activate(window),
            _ => desktop.foreground = Some(DESKTOP),
        }
    }

    fn set_border(&mut self, window: Handle, color: Option<Color>) {
        let mut desktop = self.0.borrow_mut();
        if desktop.has(window) {
            desktop.window(window).has_border = color.is_some();
        }
    }

    fn show_bars(&mut self, bars: Bars) {
        self.0.borrow_mut().bars = bars;
    }

    fn close(&mut self, window: Handle) {
        self.0.borrow_mut().close(window);
    }

    fn move_cursor(&mut self, to: Vec2) {
        self.0.borrow_mut().cursor = to;
    }

    fn run(&mut self, command: &str) {
        self.0.borrow_mut().commands.push(command.into());
    }

    fn lock(&mut self) -> Result<()> {
        self.0.borrow_mut().requests.push("lock".into());
        Ok(())
    }

    fn switch_screens_off(&mut self) -> Result<()> {
        self.0.borrow_mut().requests.push("screens off".into());
        Ok(())
    }
}
