//! The command whose last line the bars show next to the time.
//!
//! It runs without a window, and a thread of its own listens to it. It ends together with
//! aura-win, even if that crashes, and so does everything that it has started.
//!
//! Tabs divide a line into parts. The command reads what somebody does with the mouse on one of
//! them, such as "2 left", one line each. Whatever comes of that is up to the command.

use std::fmt;
use std::io::{Read, Write};
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::ptr::null;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use tracing::warn;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

use super::lettering::ESCAPE;

/// How long to wait before a command that has ended runs again.
const PAUSE: Duration = Duration::from_secs(10);
/// The least time between two times of listening. Whoever has more to say has to wait.
const LEAST_PAUSE: Duration = Duration::from_millis(50);
/// How much to listen to at once, in bytes. That is as much as waits there for somebody.
const CHUNK: usize = 64 * 1024;
/// No bar has room for a part with more letters, or for more parts.
const LONGEST: usize = 500;
const MOST_PARTS: usize = 50;

/// What somebody does with the mouse on a part of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    /// The wheel turns away from the user.
    Up,
    Down,
}

impl fmt::Display for Click {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
        })
    }
}

/// Where clicks go as long as the command runs.
type Clicks = Arc<Mutex<Option<Sender<String>>>>;

/// Goes on until this is gone.
pub struct Feed {
    text: Arc<Mutex<String>>,
    clicks: Clicks,
    job: Arc<Job>,
    /// The thread hears when this is gone.
    goes_on: Option<Sender<()>>,
}

impl Feed {
    /// `ring` is called whenever there is something new to show.
    pub fn new(command: &str, ring: impl Fn() + Send + 'static) -> Result<Self> {
        Self::with_pause(command, PAUSE, ring)
    }

    fn with_pause(
        command: &str,
        pause: Duration,
        ring: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        let (goes_on, is_over) = channel();
        let (text, clicks, job) = (Arc::default(), Clicks::default(), Arc::new(Job::new()?));
        let listener = Listener {
            command: command.into(),
            pause,
            text: Arc::clone(&text),
            clicks: Arc::clone(&clicks),
            job: Arc::clone(&job),
            is_over,
            ring,
        };
        let thread = thread::Builder::new().name("status".into());
        thread.spawn(move || listener.work())?;
        Ok(Self {
            text,
            clicks,
            job,
            goes_on: Some(goes_on),
        })
    }

    /// Tells the command about it, if it runs. Parts are counted from 1.
    pub fn click(&self, part: usize, click: Click) {
        let clicks = self.clicks.lock();
        if let Some(clicks) = clicks.ok().as_ref().and_then(|clicks| clicks.as_ref()) {
            // It may just have ended.
            let _ = clicks.send(format!("{part} {click}\n"));
        }
    }

    /// What the bars are to show now.
    pub fn text(&self) -> String {
        let text = self.text.lock();
        text.map(|text| text.clone()).unwrap_or_default()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        // In this order. Whatever the thread is just starting would go on otherwise.
        self.goes_on = None;
        self.job.end_all();
    }
}

struct Listener<R> {
    command: String,
    pause: Duration,
    text: Arc<Mutex<String>>,
    clicks: Clicks,
    job: Arc<Job>,
    is_over: Receiver<()>,
    ring: R,
}

impl<R: Fn()> Listener<R> {
    fn work(&self) {
        let mut was_fine = true;
        loop {
            let result = self.listen();
            self.pass_clicks_to(None);
            // Nothing that it has left behind may pile up.
            self.job.end_all();
            if self.is_over_after(Duration::ZERO) {
                return;
            }
            // What it has said before is not true any more by now.
            if let Err(err) = &result {
                self.say(String::new());
                if was_fine {
                    let pause = self.pause.as_secs();
                    warn!("the status-command runs again every {pause} s, because {err:#}");
                }
            }
            was_fine = result.is_ok();
            if self.is_over_after(self.pause) {
                return;
            }
        }
    }

    fn is_over_after(&self, pause: Duration) -> bool {
        self.is_over.recv_timeout(pause) != Err(RecvTimeoutError::Timeout)
    }

    /// Runs the command once, until it ends.
    fn listen(&self) -> Result<()> {
        let mut child = self.start()?;
        let mut output = child.stdout.take().context("nobody can hear it")?;
        let input = child.stdin.take().context("it cannot hear anybody")?;
        let (clicks, all_clicks) = channel();
        let thread = thread::Builder::new().name("clicks".into());
        thread.spawn(move || pass_on(&all_clicks, input))?;
        self.pass_clicks_to(Some(clicks));
        let mut lines = Lines::default();
        let mut piece = vec![0; CHUNK];
        loop {
            let length = output.read(&mut piece)?;
            if length == 0 {
                break;
            }
            if let Some(line) = lines.add(&piece[..length]) {
                self.say(line);
            }
            if self.is_over_after(LEAST_PAUSE) {
                return Ok(());
            }
        }
        if let Some(line) = lines.rest() {
            self.say(line);
        }
        let status = child.wait()?;
        ensure!(status.success(), "it has ended with {status}");
        Ok(())
    }

    fn pass_clicks_to(&self, now: Option<Sender<String>>) {
        if let Ok(mut clicks) = self.clicks.lock() {
            *clicks = now;
        }
    }

    fn start(&self) -> Result<Child> {
        // Most programs speak UTF-8 if their console does.
        let line = format!("/D /S /C \"chcp 65001 >nul & {}\"", self.command);
        let mut command = Command::new("cmd.exe");
        command
            .raw_arg(line)
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().context("Windows does not start it")?;
        // It may only begin once it is certain that it is going to end.
        let begins = self.job.take_in(&child).and_then(|()| {
            let is_over = self.is_over_after(Duration::ZERO);
            ensure!(!is_over, "nobody wants it any more");
            resume(child.id())
        });
        if let Err(err) = begins {
            child.kill()?;
            return Err(err);
        }
        Ok(child)
    }

    fn say(&self, line: String) {
        let Ok(mut text) = self.text.lock() else {
            return;
        };
        if *text != line {
            *text = line;
            drop(text);
            (self.ring)();
        }
    }
}

/// Has the command read them. One that does not only holds up this thread, until it ends.
fn pass_on(clicks: &Receiver<String>, mut input: ChildStdin) {
    for click in clicks {
        if input.write_all(click.as_bytes()).is_err() {
            return;
        }
    }
}

/// A command and all that it starts. Windows ends them once nobody has this any more.
struct Job(OwnedHandle);

impl Job {
    fn new() -> Result<Self> {
        // SAFETY: the job has no name, and nobody else has its handle. The size tells Windows
        // which structure this is.
        let (job, is_limited) = unsafe {
            let job = CreateJobObjectW(null(), null());
            ensure!(!job.is_null(), std::io::Error::last_os_error());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            let kind = JobObjectExtendedLimitInformation;
            let is_limited = SetInformationJobObject(job, kind, (&raw const limits).cast(), size);
            (OwnedHandle::from_raw_handle(job), is_limited != 0)
        };
        ensure!(is_limited, std::io::Error::last_os_error());
        Ok(Self(job))
    }

    fn take_in(&self, child: &Child) -> Result<()> {
        // SAFETY: both handles are ours and still open.
        let is_in =
            unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) };
        ensure!(is_in != 0, std::io::Error::last_os_error());
        Ok(())
    }

    /// It can take in others after that.
    fn end_all(&self) {
        // SAFETY: the handle is ours and still open. Only what this has started is in there.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

/// Has a program begin that was started suspended. All of its threads are to run.
fn resume(process: u32) -> Result<()> {
    // SAFETY: Windows gets the size of the structure that it writes to. Every handle is ours, and
    // is closed again.
    let count = unsafe {
        let threads = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        ensure!(
            threads != INVALID_HANDLE_VALUE,
            std::io::Error::last_os_error()
        );
        let threads = OwnedHandle::from_raw_handle(threads);
        let mut entry: THREADENTRY32 = zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut count = 0;
        let mut is_there = Thread32First(threads.as_raw_handle(), &raw mut entry) != 0;
        while is_there {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    let thread = OwnedHandle::from_raw_handle(thread);
                    ResumeThread(thread.as_raw_handle());
                    count += 1;
                }
            }
            is_there = Thread32Next(threads.as_raw_handle(), &raw mut entry) != 0;
        }
        count
    };
    ensure!(count > 0, "it does not begin");
    Ok(())
}

/// Puts together what comes in pieces.
#[derive(Default)]
struct Lines {
    rest: Vec<u8>,
}

impl Lines {
    /// The last line that has ended by now, if there is a new one.
    fn add(&mut self, piece: &[u8]) -> Option<String> {
        self.rest.extend_from_slice(piece);
        let Some(end) = self.rest.iter().rposition(|byte| *byte == b'\n') else {
            // Nobody could read a line that long.
            if self.rest.len() > CHUNK {
                self.rest.clear();
            }
            return None;
        };
        let after = self.rest.split_off(end + 1);
        let before = std::mem::replace(&mut self.rest, after);
        let last = before[..end].rsplit(|byte| *byte == b'\n').next();
        last.map(readable)
    }

    /// What comes after the last line, if anything. Some commands do not end theirs.
    fn rest(&mut self) -> Option<String> {
        let rest = std::mem::take(&mut self.rest);
        (!rest.is_empty()).then(|| readable(&rest))
    }
}

/// The text of a line, without anything that no bar can show. Its colours stay.
fn readable(line: &[u8]) -> String {
    let text = match std::str::from_utf8(line) {
        Ok(text) => text.into(),
        Err(_) => in_code_page(line),
    };
    let text = text
        .trim_start_matches('\u{feff}')
        .trim_matches(['\r', ' ']);
    let parts = text.split('\t').map(|part| {
        let is_readable = |letter: &char| !letter.is_control() || *letter == ESCAPE;
        let letters = part.trim().chars().filter(is_readable);
        letters
            .take(LONGEST)
            .collect::<String>()
            .trim_end()
            .to_owned()
    });
    parts.take(MOST_PARTS).collect::<Vec<_>>().join("\t")
}

/// For programs that write as Windows did before there was UTF-8.
fn in_code_page(line: &[u8]) -> String {
    let mut text = vec![0; line.len()];
    let length = i32::try_from(line.len()).unwrap_or(i32::MAX);
    // SAFETY: Windows gets the length of both. No text has more letters than bytes.
    let written =
        unsafe { MultiByteToWideChar(CP_ACP, 0, line.as_ptr(), length, text.as_mut_ptr(), length) };
    String::from_utf16_lossy(&text[..usize::try_from(written).unwrap_or(0)])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use super::*;

    const LONG: Duration = Duration::from_secs(600);
    const SHORT: Duration = Duration::from_millis(100);

    fn until(what: &str, mut is_so: impl FnMut() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed().as_secs() < 30, "waited until {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn feed(command: &str, pause: Duration) -> Feed {
        Feed::with_pause(command, pause, || {}).unwrap()
    }

    /// A file of this test that is not there yet.
    fn new_file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("aura-win-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn only_the_last_whole_line_counts() {
        let mut lines = Lines::default();
        assert_eq!(lines.add(b"one"), None);
        assert_eq!(lines.add(b" two\r\nthree\nfo").as_deref(), Some("three"));
        assert_eq!(lines.add(b"ur\n").as_deref(), Some("four"));
        // This is how a command says that there is nothing to show.
        assert_eq!(lines.add(b"five\n\n").as_deref(), Some(""));
        assert_eq!(lines.rest(), None);
        assert_eq!(lines.add(b"six"), None);
        assert_eq!(lines.rest().as_deref(), Some("six"));
        assert_eq!(lines.rest(), None);
    }

    #[test]
    fn whoever_never_ends_a_line_takes_no_room() {
        let mut lines = Lines::default();
        for _ in 0..100 {
            assert_eq!(lines.add(&[b'x'; CHUNK]), None);
        }
        assert!(lines.rest.len() <= 2 * CHUNK);
        let line = lines
            .add(&[[b'y'; CHUNK].as_slice(), b"\n"].concat())
            .unwrap();
        assert_eq!(line.len(), LONGEST);
    }

    #[test]
    fn a_line_is_only_text() {
        assert_eq!(readable(b"  CPU 5 %\x07 \r"), "CPU 5 %");
        // Tabs are between parts, and one may be empty.
        assert_eq!(readable(b"\ta song \t vol\x07 5\t\r"), "\ta song\tvol 5\t");
        let red = "\u{1b}[38;2;255;0;0mred";
        assert_eq!(readable(red.as_bytes()), red);
        assert_eq!(readable("\u{feff}音楽 ♪".as_bytes()), "音楽 ♪");
        // Not every program knows UTF-8.
        assert!(readable(b"caf\xe9 5").ends_with('5'));
        assert_eq!(readable(b""), "");
    }

    #[test]
    fn it_hears_what_a_command_says() {
        let count = Arc::new(AtomicUsize::new(0));
        let bell = Arc::clone(&count);
        let ring = move || {
            bell.fetch_add(1, Ordering::Relaxed);
        };
        let command = "echo \"first\" & echo %OS%& ping -n 60 127.0.0.1 >nul";
        let feed = Feed::with_pause(command, LONG, ring).unwrap();
        until("it has said that", || feed.text() == "Windows_NT");
        // It says so while it still runs, and only when there is something new.
        assert!((1..=2).contains(&count.load(Ordering::Relaxed)));
    }

    #[test]
    fn it_understands_every_letter() {
        let feed = feed("powershell -NoProfile -Command \"'♪ 音楽 é'\"", LONG);
        until("it has said that", || feed.text() == "♪ 音楽 é");
    }

    #[test]
    fn a_command_hears_of_clicks_while_it_runs() {
        let command = "powershell -NoProfile -Command \"$line = 'on'; \
            while ($line) { $line; $line = [Console]::In.ReadLine() }\"";
        let feed = feed(command, LONG);
        until("it has begun", || feed.text() == "on");
        for (part, click, expected) in [
            (2, Click::Left, "2 left"),
            (1, Click::Right, "1 right"),
            (10, Click::Up, "10 up"),
            (3, Click::Down, "3 down"),
        ] {
            feed.click(part, click);
            until("it has heard that", || feed.text() == expected);
        }
    }

    #[test]
    fn nobody_waits_for_a_command_that_does_not_listen() {
        let feed = feed("echo deaf& ping -n 60 127.0.0.1 >nul", LONG);
        feed.click(1, Click::Left);
        until("it has begun", || feed.text() == "deaf");
        let start = Instant::now();
        // Far more than Windows keeps for it.
        for _ in 0..50_000 {
            feed.click(1, Click::Left);
        }
        drop(feed);
        assert!(start.elapsed().as_secs_f64() < 1.0, "{:?}", start.elapsed());
    }

    #[test]
    fn a_command_that_has_ended_runs_again() {
        let file = new_file("again");
        let path = file.display();
        // Other programs are called "find" as well.
        let find = r"%SystemRoot%\System32\find.exe";
        let command = format!("echo x>>\"{path}\"& type \"{path}\" | {find} /c \"x\"");
        let feed = feed(&command, SHORT);
        for number in ["1", "2", "3"] {
            until("it has run once more", || feed.text() == number);
        }
        drop(feed);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn nothing_stays_of_a_command_that_fails() {
        let command = "echo fine& ping -n 2 127.0.0.1 >nul & exit 3";
        let feed = feed(command, LONG);
        until("it has said something", || feed.text() == "fine");
        until("that is gone", || feed.text().is_empty());
    }

    #[test]
    fn all_that_it_has_started_ends_with_it() {
        let file = new_file("ends");
        // The one that writes is not the one that aura-win has started.
        let inner = format!("for /l %i in (1,0,2) do @echo x>\"{}\"", file.display());
        let feed = feed(&format!("echo on& cmd /D /C {inner}"), SHORT);
        until("it writes", || file.exists());
        let start = Instant::now();
        drop(feed);
        assert!(start.elapsed().as_secs_f64() < 1.0);
        // Windows takes a moment to let go of the file.
        until("nobody has it open", || std::fs::remove_file(&file).is_ok());
        thread::sleep(Duration::from_millis(500));
        assert!(!file.exists(), "somebody still writes");
    }

    #[test]
    fn a_command_that_never_stops_talking_is_no_trouble() {
        let count = Arc::new(AtomicUsize::new(0));
        let bell = Arc::clone(&count);
        let ring = move || {
            bell.fetch_add(1, Ordering::Relaxed);
        };
        let command = "for /l %i in (1,1,100000000) do @echo %i";
        let feed = Feed::with_pause(command, LONG, ring).unwrap();
        until("it talks", || !feed.text().is_empty());
        let before = count.load(Ordering::Relaxed);
        thread::sleep(Duration::from_secs(1));
        let rings = count.load(Ordering::Relaxed) - before;
        assert!((2..=21).contains(&rings), "{rings}");
    }
}
