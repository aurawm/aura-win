//! Brings the shell and the desktop together.
//!
//! The shell knows where windows belong, and Windows knows where they are. The manager
//! looks at the desktop, tells the shell what has changed there, and asks for whatever is
//! not yet as the shell wants it. It never goes by what an event says, only by what it
//! finds when it looks. So nothing gets lost if an event does, and it is always safe to
//! look once more.

mod actions;
mod apply;
mod bars;
mod errand;
mod focus;
mod grasp;
mod hand;
mod judge;
mod keys;
mod memory;
mod minimise;
mod os;
mod overview;
mod pointing;
mod report;
mod screens;
mod sizes;
mod slide;
mod tabs;
#[cfg(test)]
mod tests;
mod title_bar;
mod top;
mod upheaval;

use std::collections::{BTreeMap, HashMap, HashSet};

use tracing::{debug, info, warn};

use crate::config::Config;
use crate::geom::{Rect, Vec2};
use crate::rules::{Names, Rule};
use crate::shell::{CellId, Floating, Shell, Spot, Window, WindowId};
use errand::{Errand, Goal};
use focus::{Focus, Front, Turn};
use grasp::Grasp;
use hand::{Hand, Large};
use memory::Memory;
use minimise::Minimised;
use overview::Viewing;
use screens::{Change, Screens};
use sizes::Sizing;
use slide::Sliding;
use title_bar::Refit;
use top::Level;
use upheaval::Retreat;

pub use actions::Request;
pub use bars::{Bars, ScreenBar, WorkspaceMark};
pub use grasp::{Arrows, MouseUse, Purpose};
pub use judge::{Verdict, judge};
pub use os::{Handle, Look, Monitor, Os, TitleBar, covers, is_same};
pub use overview::{Overview, Thing, Touch, What};
pub use slide::{Slide, Way};
pub use tabs::{Tab, TabBar, TabLook};

/// How long a window may be hidden before it counts as closed, in seconds. Some programs
/// hide theirs for a moment while they draw.
const GRACE: f64 = 0.3;
/// How long the focus goes by what the shell wants after a window has disappeared or has
/// opened somewhere else, in seconds. Windows picks another one by itself then.
const AFTERMATH: f64 = 1.5;
/// The simulation goes on in steps of this many seconds until everything has arrived.
/// Nobody sees that yet, so it takes no time.
const STEP: f64 = 0.05;
const MAX_STEPS: u32 = 400;
/// If more time than this passes between two looks, the rest does not count. In seconds.
const LONGEST_PAUSE: f64 = 1.0;
/// How often to look while somebody moves or resizes a window, in seconds.
const IN_HAND: f64 = 0.016;

/// A window that is managed.
#[derive(Debug)]
struct App {
    handle: Handle,
    names: Names,
    look: Look,
    since: f64,
    /// When it has opened or come back, as far as anybody has seen that.
    appeared: f64,
    /// Since when it has been hidden.
    missing: Option<f64>,
    /// If Windows has minimised it, and not its user.
    retreat: Option<Retreat>,
    /// Whether its user has asked for it to be minimised.
    is_dismissed: bool,
    errand: Errand,
    /// Having it always be on top, or not.
    level: Option<Level>,
    /// Having it lose its title bar, or get it back.
    refit: Option<Refit>,
    /// Whether it is to have one, if a rule says so.
    title_bar: Option<bool>,
    hand: Option<Hand>,
    large: Large,
    sizing: Sizing,
    /// Whether it opened where the user is not looking.
    is_elsewhere: bool,
    /// Whether the user goes there as soon as it has the focus.
    leads: bool,
}

impl App {
    fn new(handle: Handle, look: Look, names: Names, now: f64) -> Self {
        Self {
            handle,
            names,
            look,
            since: now,
            appeared: now,
            missing: None,
            retreat: None,
            is_dismissed: false,
            errand: Errand::new(Goal::Parked),
            level: None,
            refit: None,
            title_bar: None,
            hand: None,
            large: Large::No,
            sizing: Sizing::default(),
            is_elsewhere: false,
            leads: false,
        }
    }

    /// Whether Windows can be asked to do something with it now, and nobody holds it.
    fn is_at_hand(&self) -> bool {
        self.hand.is_none() && self.missing.is_none() && self.retreat.is_none()
    }
}

#[derive(Debug)]
pub struct Manager<O> {
    os: O,
    config: Config,
    shell: Shell,
    apps: BTreeMap<WindowId, App>,
    ids: HashMap<Handle, WindowId>,
    /// How windows were that somebody has put away.
    remembered: HashMap<Handle, Memory>,
    minimised: Minimised,
    /// The window that somebody has taken hold of with a key and a button.
    grasp: Option<Grasp>,
    /// Those that aura-win is not allowed to move.
    forbidden: HashSet<Handle>,
    /// Those that aura-win has put on top of all others, for as long as it has not undone that.
    raised: HashSet<Handle>,
    focus: Focus,
    /// What Windows and the shell did not agree about last: who has the focus.
    disagreed: Option<(Handle, Option<WindowId>)>,
    screens: Screens,
    /// When a window that had the focus has disappeared.
    lost_at: f64,
    /// Whether windows are where they were before aura-win has started.
    is_new: bool,
    is_unsettled: bool,
    /// The order in which windows are to be on top of each other, and getting there.
    stacking: (Vec<WindowId>, Errand),
    /// A window that somebody uses and that fills this screen, although it is left alone.
    game: Option<(Handle, Rect)>,
    /// The window with the border of the focused one.
    marked: Option<Handle>,
    /// The window that somebody carries.
    held: Option<Handle>,
    /// What the pointer looks like because of aura-win.
    arrows: Option<Arrows>,
    /// The time in the simulation, in seconds.
    clock: f64,
    /// Up to when time has passed there as well.
    ticked_at: f64,
    now: f64,
    /// When somebody has looked at all managed windows last. The mouse sets the clock as well, but
    /// then nobody does that.
    looked_at: f64,
    /// When windows only change because somebody wants that, as far as anybody knows.
    calm_at: f64,
    /// Where the cursor was when the mouse has said something last, or aura-win has moved it.
    pointed_to: Option<Vec2>,
    /// Whether windows get all keys while they have the focus, if their user has said so.
    chosen_keys: HashMap<Handle, bool>,
    /// What the command of the user says for the bars.
    status: String,
    viewing: Viewing,
    sliding: Sliding,
}

impl<O: Os> Manager<O> {
    pub fn new(os: O, config: Config) -> Self {
        Self {
            shell: Shell::new(&config.settings()),
            os,
            config,
            apps: BTreeMap::new(),
            ids: HashMap::new(),
            remembered: HashMap::new(),
            minimised: Minimised::default(),
            grasp: None,
            forbidden: HashSet::new(),
            raised: HashSet::new(),
            focus: Focus::default(),
            disagreed: None,
            screens: Screens::default(),
            lost_at: f64::NEG_INFINITY,
            is_new: true,
            is_unsettled: false,
            stacking: (Vec::new(), Errand::new(Goal::Parked)),
            game: None,
            marked: None,
            held: None,
            arrows: None,
            clock: 0.0,
            ticked_at: 0.0,
            calm_at: f64::NEG_INFINITY,
            pointed_to: None,
            chosen_keys: HashMap::new(),
            status: String::new(),
            viewing: Viewing::default(),
            sliding: Sliding::default(),
            now: 0.0,
            looked_at: 0.0,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// What bars leave of the screen that the user is looking at.
    pub fn usable_area(&self) -> Option<Rect> {
        let screen = self.shell.screens().get(self.shell.active_screen());
        screen.map(|screen| screen.usable)
    }

    pub fn reconfigure(&mut self, config: Config) {
        self.shell.reconfigure(&config.settings());
        self.config = config;
        for app in self.apps.values_mut() {
            app.go_by(&self.config.rule);
        }
        for Monitor {
            name, area, usable, ..
        } in self.screens.known()
        {
            let usable = self.beside_bar(*usable);
            self.shell.update_screen(name, *area, usable);
        }
        if let Some(handle) = self.marked.take() {
            self.os.set_border(handle, None);
        }
        self.settle();
        self.apply();
    }

    /// Looks at the desktop and does something about what is not as it should be. `now` is
    /// in seconds and never goes back.
    pub fn reconcile(&mut self, now: f64) {
        (self.now, self.looked_at) = (now, now);
        self.look_at_screens();
        if self.shell.screens().is_empty() {
            return;
        }
        let windows = self.os.windows();
        self.forget_keys();
        self.look_at_apps();
        self.follow_cursor();
        self.learn_sizes();
        self.adopt(&windows);
        self.follow_focus();
        self.agree_on_focus();
        self.look_for_game();
        self.restack(&windows);
        self.settle();
        self.apply();
    }

    /// Looks only at what is managed already, which takes much less time. That is for as long
    /// as somebody moves or resizes a window.
    pub fn follow(&mut self, now: f64) {
        (self.now, self.looked_at) = (now, now);
        self.look_at_apps();
        self.follow_cursor();
        self.learn_sizes();
        self.settle();
        self.apply();
    }

    /// When to look again at the latest, even if nothing seems to happen.
    pub fn due(&self) -> Option<f64> {
        // Nothing is moved while monitors come and go.
        let apps = self.apps.values().filter(|_| !self.is_unsettled);
        let is_away = |app: &&App| app.missing.is_some() || app.retreat.is_some();
        let errands = (apps.clone().filter(|app| !is_away(app)))
            .flat_map(|app| {
                [
                    (!app.is_refitted()).then_some(&app.errand),
                    app.level.as_ref().map(|level| &level.errand),
                    app.refit.as_ref().map(|refit| &refit.errand),
                ]
            })
            .filter_map(|errand| errand?.due());
        let retreats = apps.filter_map(|app| Some(app.retreat?.due()));
        let missing = self.apps.values().filter_map(|app| app.missing);
        // Until then, nobody counts how long they have been missing.
        let calm_at = self.is_upheaval().then_some(self.calm_at);
        errands
            .chain(retreats)
            .chain(missing.map(|since| calm_at.unwrap_or(since + GRACE)))
            .chain(self.focus.due())
            .chain(self.screens.due())
            .chain(self.stacking.1.due())
            .chain(self.level_due().filter(|_| !self.is_unsettled))
            .chain(self.is_in_hand().then_some(self.looked_at + IN_HAND))
            .min_by(f64::total_cmp)
    }

    /// Has every window find its place, and lets the simulation come to rest.
    fn settle(&mut self) {
        self.shell.make_room();
        let passed = self.now - std::mem::replace(&mut self.ticked_at, self.now);
        if self.shell.carried().is_some() {
            return self.let_time_pass(passed);
        }
        for _ in 0..MAX_STEPS {
            if !self.shell.is_animating() {
                return;
            }
            self.clock += STEP;
            self.shell.tick(STEP, self.clock);
        }
        warn!("the simulation does not come to rest");
    }

    /// While a tile is carried it matters how long it has been over the same spot.
    fn let_time_pass(&mut self, seconds: f64) {
        let mut left = seconds.clamp(0.0, LONGEST_PAUSE);
        while left > 0.0 {
            let step = left.min(STEP);
            self.clock += step;
            self.shell.tick(step, self.clock);
            left -= step;
        }
    }

    // --- screens -----------------------------------------------------------

    fn look_at_screens(&mut self) {
        let change = self.screens.look(self.os.monitors(), self.now);
        self.is_unsettled = change == Change::Unsettled;
        if self.is_unsettled {
            self.feel_monitors_change();
            self.abandon_overview();
        }
        let Change::Settled(monitors) = change else {
            return;
        };
        let is_there = |name: &str| monitors.iter().any(|m| m.name == name);
        let gone: Vec<_> = (self.shell.screens().iter())
            .map(|screen| screen.name.clone())
            .filter(|name| !is_there(name))
            .collect();
        for name in gone {
            info!("screen {name} is gone");
            self.shell.remove_screen(&name);
        }
        for monitor in monitors {
            let Monitor {
                name, area, usable, ..
            } = monitor;
            if self.shell.screen_named(&name).is_none() {
                info!("screen {name} at {area:?}");
                self.shell.add_screen(name.clone(), area);
            }
            self.shell
                .update_screen(&name, area, self.beside_bar(usable));
        }
        // Windows moves windows around by itself when that happens.
        for app in self.apps.values_mut() {
            app.errand = Errand::new(app.errand.goal());
        }
    }

    // --- windows that are managed ------------------------------------------

    fn look_at_apps(&mut self) {
        let ids: Vec<_> = self.apps.keys().copied().collect();
        for id in ids {
            let handle = self.apps[&id].handle;
            let Some(look) = self.os.look(handle) else {
                self.drop(id, "closed");
                continue;
            };
            // Others are put in order with it, even while it is only about to come back.
            if let Some(app) = self.apps.get_mut(&id) {
                app.look.is_on_top = look.is_on_top;
            }
            if look.is_minimised {
                if !self.bring_back(id) {
                    self.remember_minimised(id, handle);
                    self.drop(id, "minimised");
                }
                continue;
            }
            self.welcome_back(id);
            if look.is_shown && !look.is_cloaked {
                self.look_at_app(id, look);
            } else {
                self.miss(id, &look);
            }
        }
        // Handles are used again, and nobody would tell.
        let os = &self.os;
        self.remembered
            .retain(|handle, _| os.look(*handle).is_some());
        for windows in [&mut self.forbidden, &mut self.raised] {
            windows.retain(|handle| os.look(*handle).is_some());
        }
        self.forget_restored();
    }

    /// A window that cannot be seen may be back in a moment.
    fn miss(&mut self, id: WindowId, look: &Look) {
        let (now, foreground) = (self.now, self.os.foreground());
        let is_upheaval = self.is_upheaval();
        let Some(app) = self.apps.get_mut(&id) else {
            return;
        };
        let handle = app.handle;
        let since = *app.missing.get_or_insert(now);
        if is_upheaval {
            return;
        }
        // If it was only for a moment the window would keep the focus.
        let has_lost_focus = self.focus.seen() == Some(handle) && foreground != Some(handle);
        if now - since < GRACE && !has_lost_focus {
            return;
        }
        if look.is_cloaked {
            self.remember(id, true);
        }
        self.drop(id, "hidden");
    }

    /// Forgets about a window. If it still exists it keeps the note where it came from,
    /// so that it does not stay out of sight for good.
    fn drop(&mut self, id: WindowId, why: &str) {
        let Some(app) = self.apps.remove(&id) else {
            return;
        };
        info!("window {} ({}) is {why}", id.number(), app.names.app_id);
        self.ids.remove(&app.handle);
        if self.marked == Some(app.handle) {
            self.os.set_border(app.handle, None);
            self.marked = None;
        }
        self.shell.close(id);
        self.settle();
        if self.focus.seen() == Some(app.handle) {
            self.lost_at = self.now;
            self.wish_for_focus(true);
        }
    }

    // --- new windows -------------------------------------------------------

    fn adopt(&mut self, windows: &[Handle]) {
        // From back to front, so that the front one is the last to get the focus.
        for handle in windows.iter().rev().copied() {
            if self.ids.contains_key(&handle) || self.forbidden.contains(&handle) {
                continue;
            }
            if let Some(look) = self.os.look(handle) {
                self.consider(handle, look);
            }
        }
        self.is_new = false;
    }

    fn consider(&mut self, handle: Handle, look: Look) {
        // Most windows are not worth asking for their names. No rule can change that.
        if let Verdict::LeaveAlone(_) = judge(&look, &Rule::default(), false) {
            return;
        }
        let names = self.os.names(handle);
        let rule = Rule::combined(&self.config.rule, &names);
        let owner = look.owner.and_then(|owner| self.ids.get(&owner)).copied();
        let floats = match judge(&look, &rule, owner.is_some()) {
            Verdict::Tile => false,
            Verdict::Float => true,
            Verdict::LeaveAlone(reason) => return debug!("not {names}: {reason}"),
        };
        // What its user has made of it before counts more than any rule.
        let memory = self.remembered.get(&handle);
        let floats = memory.map_or(floats, |memory| memory.floating.is_some());
        if !self.os.claim(handle, &look) {
            if self.os.look(handle).is_none() {
                return;
            }
            warn!("Windows does not let aura-win move {names}");
            self.forbidden.insert(handle);
            return;
        }
        self.open(handle, look, names, &rule, floats.then_some(owner));
    }

    /// `floating` is there for windows that float, with the one they belong to, if any.
    fn open(
        &mut self,
        handle: Handle,
        look: Look,
        names: Names,
        rule: &Rule,
        floating: Option<Option<WindowId>>,
    ) {
        let last_focus = self.shell.focused().filter(|_| !self.is_new);
        let owner = floating.flatten().and_then(|id| self.shell.window(id));
        let owner = owner.map(Window::cell);
        let memory = self.remembered.remove(&handle);
        let (cell, leads) = match (owner, memory.and_then(|m| m.cell), rule.workspace) {
            (Some(cell), ..) | (_, Some(cell), _) => (cell, false),
            (.., Some(workspace)) => (self.shell.view(workspace), rule.follow == Some(true)),
            _ => (self.cell_for(look.frame), false),
        };
        self.tell_pointer();
        let id = match memory.and_then(|memory| memory.floating) {
            Some(place) => self.open_by_rule(cell, place, floating.is_some(), (None, None)),
            None => self.open_by_rule(cell, look.frame, floating.is_some(), ruled_place(rule)),
        };
        if rule.floating == Some(false) {
            self.shell.keep_as_tile(id);
        }
        if rule.fullscreen == Some(true) {
            let kind = self.config.layout.fullscreen;
            self.shell.set_fullscreen(id, Some(kind));
        }
        info!("window {} is {names}", id.number());
        let has_focus = self.os.foreground() == Some(handle);
        if let Some(last) = last_focus.filter(|_| cell == self.shell.active_cell() && !has_focus) {
            self.shell.hover(last);
        }
        let is_elsewhere = cell != self.shell.active_cell() && !self.is_new;
        let app = App {
            appeared: match self.is_new {
                true => f64::NEG_INFINITY,
                false => self.now,
            },
            is_elsewhere,
            leads: leads && is_elsewhere,
            title_bar: rule.title_bar,
            ..App::new(handle, look, names, self.now)
        };
        self.apps.insert(id, app);
        self.ids.insert(handle, id);
        self.go_to_restored(id, handle);
    }

    /// Opens a window in the shell. One that floats is where it was, in `frame`, unless a rule has
    /// a size or a spot for it.
    fn open_by_rule(
        &mut self,
        cell: CellId,
        frame: Rect,
        floats: bool,
        (size, spot): (Option<Vec2>, Option<Spot>),
    ) -> WindowId {
        let floating = floats.then(|| Floating {
            size: size.unwrap_or(frame.size()),
            spot: spot.unwrap_or(Spot::MIDDLE),
        });
        let id = self.shell.open(cell, floating);
        let is_free = floats && spot.is_none() && size.is_none();
        self.stay_put(id, cell, frame, is_free);
        id
    }

    /// The cell for a new window, which is where the user is. Those that have been there before
    /// aura-win stay on their screen.
    fn cell_for(&self, frame: Rect) -> CellId {
        let screen = self.shell.screen_at(frame.center());
        match screen.filter(|_| self.is_new) {
            Some(screen) => self.shell.view(self.shell.screens()[screen].workspace),
            None => self.shell.active_cell(),
        }
    }

    /// A new tile divides the one it is next to on the side of the mouse.
    fn tell_pointer(&mut self) {
        if let Some(cursor) = self.os.cursor()
            && self.shell.screen_at(cursor) == Some(self.shell.active_screen())
        {
            self.shell.pointer_moved(cursor);
        }
    }

    /// A window that floats opens where its program has put it, if that can be seen there.
    fn stay_put(&mut self, id: WindowId, cell: CellId, frame: Rect, is_free: bool) {
        let screen = self.shell.screen_of(id);
        let is_here = self
            .shell
            .screens()
            .iter()
            .any(|s| s.area.contains(frame.center()));
        if is_free && is_here && self.shell.screen_at(frame.center()) == screen {
            debug_assert_eq!(self.shell.window(id).map(|w| w.cell()), Some(cell));
            self.shell.float_at(id, frame);
        }
    }

    // --- focus -------------------------------------------------------------

    /// Asks Windows to give the focus to what has it in the shell.
    fn wish_for_focus(&mut self, lost: bool) {
        // The overview has it, and gives it to whatever somebody chooses there.
        if self.shell.is_overview() {
            return;
        }
        let focused = self.shell.focused().and_then(|id| self.apps.get(&id));
        let window = focused.map(|app| app.handle);
        let foreground = self.os.foreground();
        let has_it = match window {
            Some(_) => window == foreground,
            None => foreground.is_some_and(|window| self.os.is_desktop(window)),
        };
        if has_it || self.is_left_behind(window) {
            return;
        }
        self.focus.wish(window, foreground, lost, self.now);
        // Whatever comes after this is something else.
        self.disagreed = None;
        self.os.give_focus(window);
    }

    /// Whether a window is on a virtual desktop that the user has just left. Windows would take them
    /// back there to give it the focus.
    fn is_left_behind(&self, window: Option<Handle>) -> bool {
        let look = window.and_then(|window| self.os.look(window));
        look.is_some_and(|look| look.is_cloaked)
    }

    /// Gives the focus back to the window that should have it, after something of aura-win itself
    /// had it.
    pub fn take_focus_back(&mut self, now: f64) {
        self.now = now;
        self.wish_for_focus(false);
    }

    fn follow_focus(&mut self) {
        if self.shell.is_overview() {
            return self.leave_with_focus();
        }
        if self.is_focused_away() {
            return;
        }
        let foreground = self.os.foreground();
        if foreground.is_some_and(|window| self.go_along(window)) {
            return;
        }
        let front = foreground.map(|window| Front {
            window,
            is_desktop: self.os.is_desktop(window),
            is_out_of_sight: (self.ids.get(&window)).is_some_and(|id| !self.is_seen(*id)),
        });
        let window = match self.focus.look(front, self.now) {
            Turn::Nothing => return,
            Turn::Ask(window) if self.is_left_behind(window) => return self.focus.forget_wish(),
            Turn::Ask(window) => return self.os.give_focus(window),
            // It has got it after somebody has gone back already.
            Turn::Came(window) if self.os.is_overview(window) => {
                return self.wish_for_focus(false);
            }
            Turn::Came(window) => window,
        };
        if let Some(id) = self.ids.get(&window).copied() {
            let (now, is_seen) = (self.now, self.is_seen(id));
            let app = &self.apps[&id];
            // Windows also passes it on when it minimises a window by itself.
            let has_lost = now - self.lost_at < AFTERMATH || self.is_upheaval();
            let is_unasked = app.is_elsewhere && now - app.since < AFTERMATH;
            if !is_seen && (has_lost || is_unasked) {
                return self.wish_for_focus(true);
            }
            self.shell.show(id);
        } else if front.is_some_and(|front| front.is_desktop)
            && let Some(cursor) = self.os.cursor()
        {
            // This is how one goes to a screen without windows.
            self.shell.pointer_moved(cursor);
        }
    }

    /// Takes the user to a window that has just opened somewhere else, if a rule says so. Windows
    /// gives the focus to a program that somebody has started, but not to one that has started by
    /// itself. So nobody is taken away from their work.
    fn go_along(&mut self, window: Handle) -> bool {
        let Some(id) = self.ids.get(&window).copied() else {
            return false;
        };
        let now = self.now;
        let leads = self.apps.get_mut(&id).is_some_and(|app| {
            // Only once, or nobody could leave again right away.
            std::mem::take(&mut app.leads) && now - app.since < AFTERMATH
        });
        if !leads || self.is_seen(id) {
            return false;
        }
        self.focus.accept(window);
        if self.shell.show(id) {
            self.settle();
            self.bring_cursor();
        }
        true
    }

    /// Not only the user changes who has the focus. When a screen goes away, for example, the
    /// shell has the user look at another one, but Windows knows nothing about that.
    fn agree_on_focus(&mut self) {
        if self.is_focused_away() || self.shell.is_overview() {
            return;
        }
        let Some(handle) = self.os.foreground().filter(|_| !self.focus.is_open()) else {
            return;
        };
        let focused = self.shell.focused();
        let Some(id) = self.ids.get(&handle).copied() else {
            return;
        };
        if focused == Some(id) {
            self.disagreed = None;
        } else if self.is_seen(id) {
            self.shell.focus(id);
        } else if self.disagreed != Some((handle, focused)) {
            self.wish_for_focus(false);
            // Once has to do, or this would go on forever if Windows did not let it have it.
            self.disagreed = Some((handle, focused));
        }
    }

    /// Whether a window is where the user sees it, not only its picture in the overview.
    fn is_seen(&self, id: WindowId) -> bool {
        let is_here = |cell: CellId| cell == self.shell.view(cell.workspace);
        let window = self.shell.window(id);
        window.is_some_and(|window| window.is_visible() && is_here(window.cell()))
    }
}

/// How large a rule wants a new window that floats, and where.
fn ruled_place(rule: &Rule) -> (Option<Vec2>, Option<Spot>) {
    let size = rule.size.map(|[w, h]| Vec2 {
        x: w.get().into(),
        y: h.get().into(),
    });
    let spot = rule.position.map(|[x, y]| Spot::Share(Vec2 { x, y }));
    (size, spot)
}
