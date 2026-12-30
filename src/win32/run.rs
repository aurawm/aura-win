//! aura-win while it runs: waits for something to happen, and has the manager look at it.

use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::core::BOOL;

use super::away::{Away, Presence};
use super::background::Background;
use super::buttons::Buttons;
use super::crash::{self, Watchdog};
use super::feed::{Click, Feed};
use super::guide::{Contents, Guide};
use super::keyboard::Keyboard;
use super::leftover::Leftover;
use super::listener::{Bell, listen};
use super::mouse::Mouse;
use super::pipe::{self, ERROR, OK};
use super::tray::{Choice, Tray};
use super::{Autostart, Status, Win32, home, overview, process, show_message, stubs};
use crate::config::{ACCENT, Action, Config, explain};
use crate::geom::Vec2;
use crate::guide::entries;
use crate::keys::Modifiers;
use crate::manager::{Handle, Manager, Purpose, Request, Touch};

/// Something that the manager should know.
pub enum Message {
    /// Something has happened to a window.
    Look,
    /// Something has happened to the mouse.
    Point,
    /// Somebody has taken hold of a window, with the cursor at this place.
    Grasp {
        window: Handle,
        at: Vec2,
        purpose: Purpose,
    },
    /// The mouse has moved since, and has let go of it.
    Pull,
    Release,
    /// Somebody has clicked the tab of this window.
    Tab(Handle),
    /// Somebody has clicked the number of this workspace.
    Workspace(usize),
    /// Somebody has clicked the icon of this window.
    Icon(Handle),
    /// The command for the bars has said something new.
    Said,
    /// Somebody has done something with the overview.
    Touch(Touch),
    /// The mouse has moved over it. Somebody else knows where it is now.
    Moved,
    /// Somebody has used the mouse on this part of what the command for the bars says.
    Status(usize, Click),
    /// Somebody has closed the menu of the icon, with this choice if there was one.
    Menu(Option<Choice>),
    Act(Action),
    Ask {
        request: String,
        answer: Sender<String>,
    },
    Quit,
}

impl Message {
    /// Whether it comes from somebody who points at something or clicks it.
    fn is_from_mouse(&self) -> bool {
        matches!(
            self,
            Self::Point
                | Self::Grasp { .. }
                | Self::Tab(_)
                | Self::Workspace(_)
                | Self::Icon(_)
                | Self::Touch(_)
                | Self::Status(..)
        )
    }
}

/// How often to look even if nothing seems to happen, in seconds. This is what makes up for
/// every event that got lost, and finds windows that have moved by themselves.
const RESYNC: f64 = 1.0;
/// The least time between two looks, in seconds.
const LEAST_PAUSE: f64 = 0.008;
/// Looking may take one part in so many of the time, however much happens. Only if a single look
/// takes very long, this gives way to looking every second.
const SHARE: f64 = 10.0;
/// A look that takes longer than this is worth a line in the log, in seconds.
const SLOW: f64 = 0.1;
/// How long to wait for windows to go back when aura-win ends.
const FAREWELL: Duration = Duration::from_millis(1500);
/// A log that is larger than this makes way for a new one, in bytes.
const LARGEST_LOG: u64 = 1024 * 1024;
/// What to log unless $AURA_WIN_LOG says otherwise.
const LOG: &str = "info";

pub fn log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let base = base.unwrap_or_else(std::env::temp_dir);
    base.join("aura-win").join("aura-win.log")
}

fn open_log() -> Result<File> {
    let path = log_path();
    let folder = path.parent().context("there is no folder for the log")?;
    std::fs::create_dir_all(folder)?;
    if std::fs::metadata(&path).is_ok_and(|file| file.len() > LARGEST_LOG) {
        // Somebody may be reading the last one. Then this one gets larger until the next time.
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path);
    file.with_context(|| format!("cannot write to {}", path.display()))
}

fn start_log(is_in_background: bool) -> Result<()> {
    let filter = EnvFilter::try_from_env("AURA_WIN_LOG").unwrap_or_else(|_| EnvFilter::new(LOG));
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    match is_in_background {
        true => log
            .with_ansi(false)
            .with_writer(Mutex::new(open_log()?))
            .init(),
        false => log.with_writer(std::io::stderr).init(),
    }
    crash::end_after_mistakes();
    Ok(())
}

/// Shows a message, and does not wait for anybody to read it.
fn tell(message: String) {
    error!("{message}");
    let show = move || show_message(&message);
    if let Err(err) = thread::Builder::new().name("message".into()).spawn(show) {
        warn!("cannot show a message: {err}");
    }
}

static QUIT: OnceLock<Mutex<Sender<Message>>> = OnceLock::new();

/// Has aura-win end as usual, wherever somebody asks for that.
pub fn quit() {
    if let Some(Ok(sender)) = QUIT.get().map(Mutex::lock) {
        // If nobody listens any more, it is about to end anyway.
        let _ = sender.send(Message::Quit);
    }
}

/// The same for whoever has to be the last one to do anything: Windows ends the program as soon as
/// this returns, or it ends by itself before that. All windows are back by then.
pub fn quit_for_good() {
    quit();
    thread::sleep(FAREWELL * 2);
}

/// Somebody has pressed ctrl+c or closed the console.
unsafe extern "system" fn on_console(_: u32) -> BOOL {
    quit_for_good();
    1
}

/// How to run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Nothing for the usual place.
    pub config: Option<PathBuf>,
    /// Without a console, so that everything there is to say goes to a file.
    pub is_in_background: bool,
    /// Leaves all keys alone, for people who bind them with another program.
    pub without_keys: bool,
    /// Instead of another one that has ended because of a mistake.
    pub is_after_crash: bool,
}

/// Manages windows until somebody ends it.
pub fn run(options: Options) -> Result<()> {
    start_log(options.is_in_background)?;
    let is_in_background = options.is_in_background;
    // Whoever has started it without a console hears nothing else.
    manage(options).inspect_err(|err| {
        if is_in_background {
            error!("aura-win cannot start: {err:#}");
        }
    })
}

fn manage(options: Options) -> Result<()> {
    process::go_first();
    process::leave_first();
    let watchdog = Watchdog::new(options.clone());
    let config_path = options.config.clone();
    let config_path = config_path.unwrap_or_else(Config::default_path);
    super::use_real_pixels();
    process::keep_output();
    let (sender, messages) = channel();
    pipe::listen(sender.clone())?;
    info!("aura-win {} starts", env!("CARGO_PKG_VERSION"));
    if options.is_after_crash {
        warn!("this one is there after a crash of the last one");
    }
    let config = Config::load(&config_path).unwrap_or_else(|err| {
        tell(explain(&err, &config_path));
        Config::default()
    });
    if QUIT.set(Mutex::new(sender.clone())).is_ok() {
        // SAFETY: the callback lives as long as the program.
        unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
    }
    let mut state = State::new(sender, config, config_path, watchdog, options)?;
    state.bind_keys();
    state.feed_bars();
    state.work(&messages);
    drop(state);
    info!("aura-win ends");
    home::restore_all(FAREWELL, || true);
    Ok(())
}

struct State {
    manager: Manager<Win32>,
    options: Options,
    config_path: PathBuf,
    keyboard: Option<Keyboard>,
    buttons: Option<Buttons>,
    mouse: Mouse,
    bell: Bell,
    /// Whoever has something to say gets a copy of this.
    sender: Sender<Message>,
    watchdog: Watchdog,
    start: Instant,
    /// When the manager has looked last, in seconds since the start.
    looked_at: f64,
    /// The same, but at everything.
    saw_all_at: f64,
    /// How long to wait at least before the next look.
    pause: f64,
    /// Whether something has happened since then.
    is_due: bool,
    away: Away,
    is_locked: bool,
    /// Whether the window with the focus gets the keys that something is bound to.
    gives_all_keys: bool,
    /// What has to be held for a button to take hold of a window.
    modifier: Option<Modifiers>,
    /// Only there once somebody has asked for it.
    guide: Option<Guide>,
    background: Background,
    leftover: Leftover,
    /// Only there if the user has a command for the bars.
    feed: Option<Feed>,
    _tray: Option<Tray>,
}

impl State {
    /// Listens to all that `sender` is to hear of.
    fn new(
        sender: Sender<Message>,
        config: Config,
        config_path: PathBuf,
        watchdog: Watchdog,
        options: Options,
    ) -> Result<Self> {
        let bell = Bell::new(sender.clone());
        listen(bell.clone())?;
        let keyboard = match options.without_keys {
            true => None,
            false => Some(Keyboard::new(sender.clone())?),
        };
        let buttons = match options.without_keys {
            true => None,
            false => Some(Buttons::new(sender.clone())?),
        };
        super::screens::watch();
        let mouse = Mouse::new(sender.clone())?;
        mouse.listen(config.focus_follows_mouse);
        let tray = Tray::new(sender.clone(), options.is_in_background)
            .inspect_err(|err| warn!("there is no icon on the taskbar: {err:#}"));
        Ok(Self {
            manager: Manager::new(Win32::with_bars(sender.clone()), config),
            options,
            config_path,
            keyboard,
            buttons,
            mouse,
            bell,
            sender,
            watchdog,
            start: Instant::now(),
            looked_at: f64::NEG_INFINITY,
            saw_all_at: f64::NEG_INFINITY,
            pause: LEAST_PAUSE,
            is_due: true,
            away: Away::new(),
            is_locked: false,
            gives_all_keys: false,
            modifier: None,
            guide: None,
            background: Background::default(),
            leftover: Leftover::default(),
            feed: None,
            _tray: tray.ok(),
        })
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// When to look next.
    fn next_look(&self) -> f64 {
        let soon = self.looked_at + self.pause;
        if self.is_due {
            return soon;
        }
        let due = self.manager.due().filter(|_| !self.is_locked);
        let due = due.unwrap_or(f64::INFINITY);
        due.min(self.looked_at + RESYNC).max(soon)
    }

    fn work(&mut self, messages: &Receiver<Message>) {
        loop {
            let wait = (self.next_look() - self.now()).clamp(0.0, RESYNC);
            match messages.recv_timeout(Duration::from_secs_f64(wait)) {
                Ok(message) => {
                    if !self.receive(message) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if self.now() >= self.next_look() {
                self.look();
            }
        }
    }

    fn look(&mut self) {
        let (start, worked) = (self.now(), process::time_at_work());
        let presence = self.away.look();
        self.is_locked = presence == Presence::Locked;
        if presence == Presence::Back {
            self.is_due = true;
            self.manager.wake(start);
        }
        let is_recent = !self.is_due && start - self.saw_all_at < RESYNC;
        self.is_due = false;
        // Before it looks, so that it hears of what happens meanwhile.
        self.bell.silence();
        let status = self.feed.as_ref().map(Feed::text);
        self.manager.set_status(status.unwrap_or_default());
        if self.is_locked {
            // Nobody hears that a button comes up.
            self.manager.release(start);
        } else {
            match is_recent && self.manager.is_in_hand() {
                true => self.manager.follow(start),
                false => {
                    self.manager.reconcile(start);
                    self.saw_all_at = start;
                }
            }
        }
        self.share_keys();
        self.background.see_to(self.manager.config().wallpaper);
        self.leftover.see_to();
        stubs::put_away();
        self.watchdog.look(start);
        self.looked_at = self.now();
        let took = self.looked_at - start;
        self.pause = pause_after(took);
        if took > SLOW {
            let work = process::time_at_work() - worked;
            warn!("it took {took:.3} s to look at all windows, {work:.3} s of that at work");
        }
    }

    /// Says whether to go on.
    fn receive(&mut self, message: Message) -> bool {
        if self.is_locked && message.is_from_mouse() {
            return true;
        }
        match message {
            Message::Look => self.is_due = true,
            Message::Point => self.manager.point(self.now()),
            Message::Grasp {
                window,
                at,
                purpose,
            } => {
                self.manager.grasp(window, at, purpose, self.now());
                self.follow_up();
            }
            Message::Pull => {
                self.buttons.iter().for_each(Buttons::silence);
                self.manager.pull(self.now());
            }
            Message::Release => {
                self.manager.release(self.now());
                self.follow_up();
            }
            Message::Tab(window) => self.click(|manager, now| manager.show_tab(window, now)),
            Message::Workspace(number) => {
                self.click(|manager, now| manager.show_workspace(number, now));
            }
            Message::Icon(window) => self.click(|manager, now| manager.click_icon(window, now)),
            Message::Said => self.show_status(),
            Message::Touch(touch) => {
                self.manager.touch(touch, self.now());
                self.follow_up();
            }
            Message::Moved => {
                if let Some(at) = overview::last_move().filter(|_| !self.is_locked) {
                    self.manager.touch(Touch::Move(at), self.now());
                }
            }
            Message::Status(part, click) => {
                self.feed.iter().for_each(|feed| feed.click(part, click));
            }
            Message::Quit => return false,
            Message::Menu(choice) => return self.choose(choice),
            Message::Act(action) => return self.act(&action),
            Message::Ask { request, answer } => return self.reply(&request, &answer),
        }
        true
    }

    /// What comes of a click on a bar.
    fn click(&mut self, work: impl FnOnce(&mut Manager<Win32>, f64)) {
        let now = self.now();
        work(&mut self.manager, now);
        self.follow_up();
    }

    /// Has the bars show what the command has just said. Before the first look there are none.
    fn show_status(&mut self) {
        if !self.is_locked && self.looked_at > 0.0 {
            let status = self.feed.as_ref().map(Feed::text);
            self.manager.show_status(status.unwrap_or_default());
        }
    }

    /// Does what a key is for, and says whether to go on.
    fn act(&mut self, action: &Action) -> bool {
        match self.perform(action) {
            Ok(goes_on) => return goes_on,
            Err(err) if *action == Action::Reload => tell(format!("{err:#}")),
            Err(err) => info!("{action:?}: {err:#}"),
        }
        true
    }

    /// Does what somebody has chosen in the menu of the icon, and says whether to go on.
    fn choose(&mut self, choice: Option<Choice>) -> bool {
        let action = match choice {
            Some(Choice::Quit) => return false,
            // Whatever these open has the focus.
            Some(Choice::Overview) => return self.act(&Action::Overview),
            Some(Choice::Configuration) => {
                self.open_config();
                return true;
            }
            Some(Choice::Log) => {
                process::open(&log_path());
                return true;
            }
            Some(Choice::Keys) => Action::ShowKeys,
            Some(Choice::Reload) => Action::Reload,
            Some(Choice::Autostart) => {
                self.toggle_autostart();
                Action::None
            }
            None => Action::None,
        };
        // The menu had it, and would keep it.
        self.manager.take_focus_back(self.now());
        self.act(&action)
    }

    fn open_config(&self) {
        match Config::write_down(&self.config_path) {
            Ok(()) => process::open(&self.config_path),
            Err(err) => tell(format!("{err:#}")),
        }
    }

    fn toggle_autostart(&self) {
        match Autostart::default().toggle(&self.options) {
            Ok(status @ Status::TurnedOff(_)) => tell(status.to_string()),
            Ok(status) => info!("{status}"),
            Err(err) => tell(format!("{err:#}")),
        }
    }

    /// Answers another program, and says whether to go on.
    fn reply(&mut self, request: &str, answer: &Sender<String>) -> bool {
        let result = self.answer(request);
        let goes_on = !matches!(result, Ok(None));
        let text = match result {
            Ok(text) => text.unwrap_or_else(|| OK.into()),
            Err(err) => format!("{ERROR}{err:#}"),
        };
        // Nobody may be there any more.
        let _ = answer.send(text);
        goes_on
    }

    /// After a click, somebody has to see that something comes of it.
    fn follow_up(&mut self) {
        self.is_due = true;
        self.share_keys();
    }

    /// Nothing if this is the end.
    fn answer(&mut self, request: &str) -> Result<Option<String>> {
        if request == "state" {
            return self.manager.report().map(Some);
        }
        let Some(action) = request.strip_prefix("do ") else {
            bail!("\"{request}\" is neither \"do\" with an action nor \"state\"");
        };
        let goes_on = self.perform(&action.parse()?)?;
        Ok(goes_on.then(|| OK.into()))
    }

    /// Says whether to go on.
    fn perform(&mut self, action: &Action) -> Result<bool> {
        let has_keys = self.keyboard.is_some();
        ensure!(*action != Action::TakeKeys || has_keys, "it has no keys");
        // It has to see that something comes of it.
        self.is_due = true;
        let now = self.now();
        match self.manager.perform(action, now)? {
            Request::Nothing => self.share_keys(),
            Request::ShowKeys => self.show_keys()?,
            Request::Quit => return Ok(false),
            Request::Reload => self.reload()?,
        }
        Ok(true)
    }

    fn reload(&mut self) -> Result<()> {
        let path = &self.config_path;
        let config = Config::load(path).map_err(|err| anyhow::anyhow!(explain(&err, path)))?;
        self.mouse.listen(config.focus_follows_mouse);
        self.manager.reconfigure(config);
        self.bind_keys();
        self.feed_bars();
        info!("the configuration is in use");
        Ok(())
    }

    /// Runs the command for the bars from the beginning, because it may say something else now.
    fn feed_bars(&mut self) {
        // The last one ends first.
        self.feed = None;
        let config = self.manager.config();
        let command = config.status_command.trim();
        if command.is_empty() || config.layout.bar_height == 0 {
            return;
        }
        let sender = self.sender.clone();
        let ring = move || {
            // If nobody listens any more, aura-win is about to end.
            let _ = sender.send(Message::Said);
        };
        self.feed = Feed::new(command, ring)
            .inspect_err(|err| warn!("the status-command does not run: {err:#}"))
            .ok();
    }

    /// Shows what the keys do, or stops doing so.
    fn show_keys(&mut self) -> Result<()> {
        let config = self.manager.config();
        let bound = (self.keyboard.iter()).flat_map(|_| self.manager.bindings(self.gives_all_keys));
        let own = bound.filter(|binding| binding.action == Action::ShowKeys);
        let contents = Contents {
            entries: entries(config),
            area: self.manager.usable_area().context("there is no screen")?,
            accent: config.border_focused.unwrap_or(ACCENT),
            own: own.map(|binding| (binding.held, binding.key)).collect(),
        };
        let guide = match self.guide.take() {
            Some(guide) => guide,
            None => Guide::new()?,
        };
        self.guide.insert(guide).toggle(contents);
        Ok(())
    }

    /// Leaves the keys, and clicks with one, to the window with the focus, if that is to get
    /// all of them.
    fn share_keys(&mut self) {
        let gives_all_keys = self.manager.gives_all_keys();
        if self.gives_all_keys != gives_all_keys {
            self.gives_all_keys = gives_all_keys;
            self.bind_keys();
        }
        let modifier = self.manager.modifier_for_mouse(gives_all_keys);
        if self.modifier != modifier {
            self.modifier = modifier;
            self.buttons.iter().for_each(|it| it.listen(modifier));
        }
    }

    fn bind_keys(&self) {
        if let Some(keyboard) = &self.keyboard {
            keyboard.bind(self.manager.bindings(self.gives_all_keys));
        }
    }
}

/// How long to wait at least after a look that took so long, in seconds.
fn pause_after(took: f64) -> f64 {
    (took * (SHARE - 1.0)).clamp(LEAST_PAUSE, RESYNC)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_every_second_however_long_that_takes() {
        assert_eq!(pause_after(0.0), LEAST_PAUSE);
        assert!((pause_after(0.01) - 0.09).abs() < 1e-9);
        assert_eq!(pause_after(0.25), RESYNC);
        assert_eq!(pause_after(30.0), RESYNC);
    }
}
