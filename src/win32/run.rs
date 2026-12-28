//! aura-win while it runs: waits for something to happen, and has the manager look at it.

use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::process::Child;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW,
};
use windows_sys::core::BOOL;

use super::keyboard::Keyboard;
use super::listener::{Bell, listen};
use super::pipe::{self, ERROR, OK};
use super::{Win32, home, process, wide};
use crate::config::{Action, Config, explain};
use crate::manager::{Manager, Request};

/// Something that the manager should know.
pub enum Message {
    /// Something has happened to a window.
    Look,
    Act(Action),
    Ask {
        request: String,
        answer: Sender<String>,
    },
    Quit,
}

/// How often to look even if nothing seems to happen, in seconds. This is what makes up for
/// every event that got lost, and finds windows that have moved by themselves.
const RESYNC: f64 = 1.0;
/// The least time between two looks, in seconds.
const LEAST_PAUSE: f64 = 0.008;
/// Looking may take one part in so many of the time, however much happens.
const SHARE: f64 = 10.0;
/// A look that takes longer than this is worth a line in the log, in seconds.
const SLOW: f64 = 0.1;
/// How long to wait for windows to go back when aura-win ends.
const FAREWELL: Duration = Duration::from_millis(1500);
/// A log that is larger than this makes way for a new one, in bytes.
const LARGEST_LOG: u64 = 1024 * 1024;
/// What to log unless $AURA_WIN_LOG says otherwise.
const LOG: &str = "info";
/// What Windows says about a session that is locked.
const IS_LOCKED: i32 = 0;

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
        std::fs::rename(&path, path.with_extension("old.log"))?;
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
    std::panic::set_hook(Box::new(|panic| error!("{panic}")));
    Ok(())
}

/// Whether the screen is locked. Windows moves neither windows nor the focus for us then.
fn is_locked() -> bool {
    let (mut info, mut size) = (std::ptr::null_mut::<u16>(), 0);
    // SAFETY: Windows allocates a structure of this kind, which is freed after it was read.
    unsafe {
        let server = std::ptr::null_mut();
        let (to, kind) = (&raw mut info, WTSSessionInfoEx);
        if WTSQuerySessionInformationW(server, WTS_CURRENT_SESSION, kind, to, &raw mut size) == 0 {
            return false;
        }
        let is_whole = size as usize >= size_of::<WTSINFOEXW>();
        let is_locked = is_whole && {
            let info = &*info.cast::<WTSINFOEXW>();
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == IS_LOCKED
        };
        WTSFreeMemory(info.cast());
        is_locked
    }
}

/// Shows a message, and does not wait for anybody to read it.
fn tell(message: String) {
    error!("{message}");
    let show = move || {
        let (text, title) = (wide(message), wide("aura-win"));
        let style = MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        // SAFETY: both texts end with a zero and live until somebody has read them.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
    };
    if let Err(err) = thread::Builder::new().name("message".into()).spawn(show) {
        warn!("cannot show a message: {err}");
    }
}

static QUIT: OnceLock<Mutex<Sender<Message>>> = OnceLock::new();

/// Somebody has pressed ctrl+c or closed the console. Windows ends the program as soon as
/// this returns.
unsafe extern "system" fn on_console(_: u32) -> BOOL {
    if let Some(Ok(sender)) = QUIT.get().map(Mutex::lock) {
        let _ = sender.send(Message::Quit);
    }
    thread::sleep(FAREWELL * 2);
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
}

/// Manages windows until somebody ends it.
pub fn run(options: Options) -> Result<()> {
    start_log(options.is_in_background)?;
    let config_path = options.config.unwrap_or_else(Config::default_path);
    super::use_real_pixels();
    process::keep_output();
    let (sender, messages) = channel();
    pipe::listen(sender.clone())?;
    info!("aura-win {} starts", env!("CARGO_PKG_VERSION"));
    let config = Config::load(&config_path).unwrap_or_else(|err| {
        tell(explain(&err, &config_path));
        Config::default()
    });
    if QUIT.set(Mutex::new(sender.clone())).is_ok() {
        // SAFETY: the callback lives as long as the program.
        unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
    }
    let bell = Bell::new(sender.clone());
    listen(bell.clone())?;
    let keyboard = match options.without_keys {
        true => None,
        false => Some(Keyboard::new(sender)?),
    };
    if let Some(keyboard) = &keyboard {
        keyboard.bind(config.bindings());
    }
    let mut state = State {
        manager: Manager::new(Win32::new(), config),
        config_path,
        keyboard,
        bell,
        watchdog: Watchdog::default(),
        start: Instant::now(),
        looked_at: f64::NEG_INFINITY,
        saw_all_at: f64::NEG_INFINITY,
        pause: LEAST_PAUSE,
        is_due: true,
        is_locked: false,
    };
    state.work(&messages);
    drop(state);
    info!("aura-win ends");
    home::restore_all(FAREWELL, || true);
    Ok(())
}

struct State {
    manager: Manager<Win32>,
    config_path: PathBuf,
    keyboard: Option<Keyboard>,
    bell: Bell,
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
    is_locked: bool,
}

impl State {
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
        let start = self.now();
        self.is_locked = is_locked();
        let is_recent = !self.is_due && start - self.saw_all_at < RESYNC;
        self.is_due = false;
        // Before it looks, so that it hears of what happens meanwhile.
        self.bell.silence();
        if !self.is_locked {
            match is_recent && self.manager.is_in_hand() {
                true => self.manager.follow(start),
                false => {
                    self.manager.reconcile(start);
                    self.saw_all_at = start;
                }
            }
        }
        self.watchdog.look(start);
        self.looked_at = self.now();
        let took = self.looked_at - start;
        self.pause = (took * (SHARE - 1.0)).max(LEAST_PAUSE);
        if took > SLOW {
            warn!("it took {took:.3} s to look at all windows");
        }
    }

    /// Says whether to go on.
    fn receive(&mut self, message: Message) -> bool {
        match message {
            Message::Look => self.is_due = true,
            Message::Quit => return false,
            Message::Act(action) => match self.perform(&action) {
                Ok(goes_on) => return goes_on,
                Err(err) if action == Action::Reload => tell(format!("{err:#}")),
                Err(err) => info!("{action:?}: {err:#}"),
            },
            Message::Ask { request, answer } => {
                let result = self.answer(&request);
                let goes_on = !matches!(result, Ok(None));
                let text = match result {
                    Ok(text) => text.unwrap_or_else(|| OK.into()),
                    Err(err) => format!("{ERROR}{err:#}"),
                };
                // Nobody may be there any more.
                let _ = answer.send(text);
                return goes_on;
            }
        }
        true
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
        // It has to see that something comes of it.
        self.is_due = true;
        let now = self.now();
        match self.manager.perform(action, now)? {
            Request::Nothing => {}
            Request::Quit => return Ok(false),
            Request::Reload => self.reload()?,
        }
        Ok(true)
    }

    fn reload(&mut self) -> Result<()> {
        let path = &self.config_path;
        let config = Config::load(path).map_err(|err| anyhow::anyhow!(explain(&err, path)))?;
        if let Some(keyboard) = &self.keyboard {
            keyboard.bind(config.bindings());
        }
        self.manager.reconfigure(config);
        info!("the configuration is in use");
        Ok(())
    }
}

/// Sees to it that somebody would bring the windows back if this program was gone.
#[derive(Default)]
struct Watchdog {
    child: Option<Child>,
    started_at: Option<f64>,
}

impl Watchdog {
    /// How often to start another one at most, in seconds.
    const PAUSE: f64 = 60.0;

    fn look(&mut self, now: f64) {
        let is_there = |child: &mut Child| matches!(child.try_wait(), Ok(None));
        if self.child.as_mut().is_some_and(is_there) {
            return;
        }
        if self.started_at.is_some_and(|at| now - at < Self::PAUSE) {
            return;
        }
        self.started_at = Some(now);
        self.child = process::start_watchdog()
            .inspect_err(|err| warn!("nobody would bring windows back after a crash: {err}"))
            .ok();
    }
}
