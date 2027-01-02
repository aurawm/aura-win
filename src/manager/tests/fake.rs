//! A desktop that only exists in memory, with programs that behave as badly as real ones.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;

use crate::config::{Color, Config};
use crate::geom::{Rect, Vec2, vec2};
use crate::glide::Pace;
use crate::manager::{Arrows, Bars, Handle, Look, Monitor, Os, Overview, Slide, TitleBar, Way};
use crate::rules::Names;

pub const DESKTOP: Handle = Handle(1);
pub const TASKBAR: Handle = Handle(2);
pub const OVERVIEW: Handle = Handle(3);
/// How long an obedient program takes to do as it is told, in seconds.
const REACTION: f64 = 0.012;
/// How much later a window hears of something that one is to see, in seconds.
const CURTAIN: f64 = 0.04;
/// Invisible edges at the left, the right and the bottom. They go together with the title bar.
pub const EDGE: f64 = 7.0;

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
    /// Puts itself on top of all others, all the time.
    Vain,
    /// Does not let anybody take off its title bar.
    Formal,
}

#[derive(Debug, Clone, Copy)]
enum Order {
    Place(Rect),
    PlaceMaximised(Rect),
    Glide(Rect),
    Slide(Rect),
    MoveTo(Vec2),
    Minimise,
    Restore,
    Level(bool),
    TitleBar(bool),
}

#[derive(Debug, Clone)]
pub struct FakeWindow {
    pub handle: Handle,
    pub look: Look,
    pub names: Names,
    pub mood: Mood,
    pub is_elevated: bool,
    /// That of the window with the focus.
    pub has_border: bool,
    pub border: Option<Color>,
    pub opacity: Option<f64>,
    /// Where it was when aura-win has found it.
    pub home: Option<Rect>,
    /// Where it was moved while it was maximised. Windows has it begin there the next time.
    maximised_at: Option<Vec2>,
    queue: Vec<(f64, Order)>,
    /// When it hears of the last order.
    heard_at: f64,
    /// When its picture is there.
    arrives_at: f64,
}

impl FakeWindow {
    /// How wide its edges are.
    fn edge(&self) -> f64 {
        match self.look.title_bar {
            TitleBar::TakenOff => 0.0,
            TitleBar::None | TitleBar::Shown => EDGE,
        }
    }

    pub fn set_frame(&mut self, frame: Rect) {
        let edge = self.edge();
        self.look.frame = frame;
        self.look.outer = match self.look.is_maximised {
            true => frame.inset(-edge),
            false => Rect::from_min_size(
                frame.min() - vec2(edge, 0.0),
                frame.size() + vec2(2.0 * edge, edge),
            ),
        };
    }

    pub fn set_outer(&mut self, outer: Rect) {
        let edge = self.edge();
        let frame = match self.look.is_maximised {
            true => outer.inset(edge),
            false => Rect::from_min_size(
                outer.min() + vec2(edge, 0.0),
                outer.size() - vec2(2.0 * edge, edge),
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
        self.follow(order);
        let is_moved = matches!(
            order,
            Order::PlaceMaximised(_) | Order::Slide(_) | Order::MoveTo(_)
        );
        if is_moved && self.look.is_maximised {
            self.maximised_at = Some(self.look.outer.min());
        }
    }

    fn follow(&mut self, order: Order) {
        match order {
            // Browsers do not let anybody move them then who asks as usual.
            Order::Place(_) if self.look.is_maximised => {}
            Order::Place(to) | Order::PlaceMaximised(to) | Order::Glide(to) | Order::Slide(to) => {
                self.set_outer(to)
            }
            Order::MoveTo(corner) => {
                self.set_outer(Rect::from_min_size(corner, self.look.outer.size()));
            }
            Order::Minimise => self.look.is_minimised = true,
            // One that was maximised before it was minimised is maximised again.
            Order::Restore if self.look.is_minimised => self.look.is_minimised = false,
            Order::Restore => self.look.is_maximised = false,
            Order::Level(is_on_top) => self.look.is_on_top = is_on_top,
            Order::TitleBar(is_shown) => {
                if self.mood != Mood::Formal {
                    self.set_title_bar(is_shown);
                }
            }
        }
    }

    /// Windows leaves a window as large as it is, but one sees more of it without the edges.
    pub fn set_title_bar(&mut self, is_shown: bool) {
        let outer = self.look.outer;
        self.look.title_bar = match is_shown {
            true => TitleBar::Shown,
            false => TitleBar::TakenOff,
        };
        self.set_outer(outer);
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
    /// What one is to see when the view goes to another part of a workspace, or to another one.
    pub slides: Vec<(Handle, Way, Slide)>,
    /// Which screens still show that, and until when.
    sliding: Vec<(Rect, f64)>,
    /// How many times somebody has said that one is not to see that any more.
    pub ended: usize,
    /// The window that somebody carries, as far as aura-win says.
    pub held: Option<Handle>,
    /// What the pointer looks like because of aura-win.
    pub arrows: Option<Arrows>,
    pub commands: Vec<String>,
    pub bars: Bars,
    pub overview: Overview,
    /// Until when one sees it go away.
    pub overview_leaves: f64,
    /// How many times somebody has said what the overview shows.
    pub shown: usize,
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
                title_bar: TitleBar::Shown,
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
            border: None,
            opacity: None,
            home: None,
            maximised_at: None,
            queue: Vec::new(),
            heard_at: 0.0,
            arrives_at: 0.0,
        };
        let offset = (self.last % 10) as f64 * 20.0;
        window.set_frame(Rect::new(200.0 + offset, 150.0 + offset, 800.0, 600.0));
        self.windows.insert(0, window);
        self.sort();
        self.foreground = Some(handle);
        handle
    }

    pub fn activate(&mut self, handle: Handle) {
        let index = self.windows.iter().position(|w| w.handle == handle);
        let window = self.windows.remove(index.expect("the window exists"));
        self.windows.insert(0, window);
        self.sort();
        self.foreground = Some(handle);
    }

    /// Nothing gets in front of those that are always on top.
    fn sort(&mut self) {
        self.windows.sort_by_key(|window| !window.look.is_on_top);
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
        let Monitor { area, usable, .. } = on.unwrap_or(&self.monitors[0]).clone();
        let window = self.window(handle);
        window.look.is_maximised = true;
        // Windows has those without a title bar cover the taskbar as well.
        window.set_frame(match window.look.title_bar {
            TitleBar::TakenOff => area,
            TitleBar::None | TitleBar::Shown => usable,
        });
        if let Some(corner) = window.maximised_at {
            // It gets larger by as much as it was moved, whyever.
            let outer = window.look.outer;
            let more = (corner - outer.min()).max(Vec2::ZERO);
            window.set_outer(Rect::from_min_size(corner, outer.size() + more));
        }
    }

    pub fn frame(&mut self, handle: Handle) -> Rect {
        self.window(handle).look.frame
    }

    pub fn advance(&mut self, dt: f64) {
        self.now += dt;
        let (mut minimised, mut raised) = (Vec::new(), Vec::new());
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
                match order {
                    Order::Minimise => minimised.push(window.handle),
                    Order::Level(true) => raised.push(window.handle),
                    _ => {}
                }
                window.obey(order);
            }
            if let Mood::Restless(home) = window.mood {
                window.set_frame(home);
            }
            window.look.is_on_top |= window.mood == Mood::Vain;
        }
        for window in minimised {
            self.pass_on_focus(window);
        }
        self.windows.sort_by_key(|w| !raised.contains(&w.handle));
        self.sort();
    }

    fn enqueue(&mut self, handle: Handle, order: Order) {
        self.enqueue_for(handle, order, 0.0);
    }

    /// The same for what does not replace an earlier order. What the window was asked otherwise has
    /// to stay last.
    fn slip_in(&mut self, handle: Handle, order: Order, after: f64) {
        self.requests.push(format!("{order:?} for {handle:?}"));
        let at = self.now + after;
        if self.has(handle) {
            let queue = &mut self.window(handle).queue;
            let is_one =
                |(_, order): &(f64, Order)| matches!(order, Order::Level(_) | Order::TitleBar(_));
            let index = queue.partition_point(is_one);
            queue.insert(index, (at, order));
        }
    }

    /// One is to see that for so long.
    fn enqueue_for(&mut self, handle: Handle, order: Order, time: f64) {
        self.requests.push(format!("{order:?} for {handle:?}"));
        let now = self.now;
        if !self.has(handle) {
            return;
        }
        let heard = match order {
            Order::Glide(_) | Order::Slide(_) => now + CURTAIN + self.load,
            _ => now,
        };
        let window = self.window(handle);
        // Nobody asks for that any more if there is something new before it.
        if window.heard_at > now {
            window.queue.pop();
        }
        window.heard_at = heard;
        window.arrives_at = now;
        if matches!(order, Order::Glide(_) | Order::Slide(_)) {
            window.arrives_at = heard + time;
        }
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
        if [DESKTOP, TASKBAR, OVERVIEW].contains(&window) {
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

    fn is_overview(&self, window: Handle) -> bool {
        window == OVERVIEW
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

    fn place_maximised(&mut self, window: Handle, outer: Rect) {
        (self.0.borrow_mut()).enqueue(window, Order::PlaceMaximised(outer));
    }

    fn glide(&mut self, window: Handle, outer: Rect, pace: Pace) {
        let mut desktop = self.0.borrow_mut();
        desktop.enqueue_for(window, Order::Glide(outer), pace.time);
    }

    fn slide(&mut self, window: Handle, way: Way, slide: Slide) {
        let mut desktop = self.0.borrow_mut();
        desktop.slides.push((window, way, slide));
        let until = desktop.now + 1.25 * slide.pace.time;
        desktop
            .sliding
            .retain(|(screen, _)| *screen != slide.screen);
        desktop.sliding.push((slide.screen, until));
        desktop.enqueue_for(window, Order::Slide(way.to), slide.pace.time);
    }

    fn is_sliding(&self, screen: Rect) -> bool {
        let desktop = self.0.borrow();
        let mut sliding = desktop.sliding.iter();
        sliding.any(|(other, until)| *other == screen && desktop.now < *until)
    }

    fn end_slide(&mut self, screen: Rect) {
        let mut desktop = self.0.borrow_mut();
        desktop.ended += 1;
        desktop.sliding.retain(|(other, _)| *other != screen);
    }

    fn hold(&mut self, window: Option<Handle>) {
        self.0.borrow_mut().held = window;
    }

    fn show_arrows(&mut self, arrows: Option<Arrows>) {
        self.0.borrow_mut().arrows = arrows;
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
        let mut moved = desktop.windows.remove(index.expect("it exists"));
        let index = desktop.windows.iter().position(|w| w.handle == above);
        let index = index.expect("it exists");
        moved.look.is_on_top &= desktop.windows[index].look.is_on_top;
        desktop.windows.insert(index + 1, moved);
        desktop.sort();
    }

    fn is_on_its_way(&self, window: Handle) -> bool {
        let desktop = self.0.borrow();
        let window = desktop.windows.iter().find(|w| w.handle == window);
        window.is_some_and(|window| window.arrives_at > desktop.now)
    }

    fn set_on_top(&mut self, window: Handle, is_on_top: bool) {
        let order = Order::Level(is_on_top);
        self.0.borrow_mut().slip_in(window, order, REACTION);
    }

    fn set_title_bar(&mut self, window: Handle, is_shown: bool) {
        let mut desktop = self.0.borrow_mut();
        // Windows asks the program first.
        let mood = desktop.has(window).then(|| desktop.window(window).mood);
        let after = match mood {
            Some(Mood::Slow(seconds)) => seconds,
            _ => REACTION,
        };
        desktop.slip_in(window, Order::TitleBar(is_shown), after);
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

    fn set_border(&mut self, window: Handle, color: Option<Color>, _: f64) {
        let mut desktop = self.0.borrow_mut();
        if desktop.has(window) {
            desktop.window(window).has_border = color == Config::default().border_focused;
            desktop.window(window).border = color;
        }
    }

    fn set_opacity(&mut self, window: Handle, share: Option<f64>, _: f64) {
        let mut desktop = self.0.borrow_mut();
        if desktop.has(window) {
            desktop.window(window).opacity = share;
        }
    }

    fn show_bars(&mut self, bars: Bars) {
        self.0.borrow_mut().bars = bars;
    }

    fn show_overview(&mut self, overview: Overview) {
        let mut desktop = self.0.borrow_mut();
        let opens = overview.is_open && !desktop.overview.is_open;
        if opens && !desktop.is_focus_locked {
            desktop.foreground = Some(OVERVIEW);
        }
        if desktop.overview.is_open && !overview.is_open {
            desktop.overview_leaves = desktop.now + overview.time;
        }
        desktop.overview = overview;
        desktop.shown += 1;
    }

    fn is_overview_there(&self) -> bool {
        let desktop = self.0.borrow();
        desktop.overview.is_open || desktop.now < desktop.overview_leaves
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
