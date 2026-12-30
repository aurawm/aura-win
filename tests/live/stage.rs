//! A desktop that nobody sees, with aura-win and other programs on it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs::File;
use std::mem::{size_of, zeroed};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use aura_win::geom::{Rect, Vec2, vec2};
use aura_win::manager::{Handle, Look, Os};
use aura_win::win32::{self, Win32};
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HANDLE_FLAG_INHERIT, HWND, SetHandleInformation,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE, DwmRegisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, GetPixel, HDC,
    ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, HDESK, SetThreadDesktop};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DETACHED_PROCESS, GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
    GetPriorityClass, GetProcessAffinityMask, GetProcessHandleCount, GetProcessTimes, OpenProcess,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOW, SetProcessAffinityMask, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GW_HWNDNEXT,
    GWL_EXSTYLE, GetPropW, GetWindow, GetWindowLongW, GetWindowThreadProcessId, LWA_ALPHA,
    PostMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow,
    WHEEL_DELTA, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_sys::core::{PCWSTR, w};

use crate::program;

#[link(name = "user32")]
unsafe extern "system" {
    /// Has a window draw itself somewhere else. The other bindings only have it with those for
    /// printers.
    fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
    fn NtResumeProcess(process: HANDLE) -> i32;
}

const GENERIC_ALL: u32 = 0x1000_0000;
/// How high the bar at the top of a screen is.
pub const BAR: f64 = 26.0;
static COUNT: AtomicU32 = AtomicU32::new(0);

pub struct Stage {
    name: String,
    desktop: HDESK,
    job: HANDLE,
    pub os: Win32,
    aura: Option<HANDLE>,
    config: PathBuf,
}

/// What a program uses, to see whether that grows.
#[derive(Debug, Clone, Copy)]
pub struct Usage {
    pub user_objects: u32,
    pub gdi_objects: u32,
    pub handles: u32,
    pub kilobytes: usize,
    /// How long it has been busy, in seconds.
    pub busy: f64,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Leaves the wallpaper out unless a test is about it. It is that of whoever runs the tests, and
/// photos go by colours.
fn with_plain_ground(config: &str) -> String {
    match config.contains("wallpaper") {
        true => config.into(),
        false => format!("wallpaper = false\n{config}"),
    }
}

impl Stage {
    /// Has this thread look at a new desktop. Everything on it ends together with this.
    pub fn new(config: &str) -> Self {
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("aura-win-test-{}-{number}", std::process::id());
        // SAFETY: the name ends with a zero. The thread has no windows yet, so it can go to
        // another desktop, and the job is only used here.
        let (desktop, job) = unsafe {
            let path = wide(&name);
            let desktop = CreateDesktopW(
                path.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                GENERIC_ALL,
                std::ptr::null(),
            );
            assert!(!desktop.is_null(), "there is no other desktop");
            assert_ne!(SetThreadDesktop(desktop), 0, "cannot go there");
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            let kind = JobObjectExtendedLimitInformation;
            SetInformationJobObject(job, kind, (&raw const limits).cast(), size);
            (desktop, job)
        };
        win32::use_real_pixels();
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let path = folder.join(format!("{name}.toml"));
        std::fs::write(&path, with_plain_ground(config)).unwrap();
        Self {
            name,
            desktop,
            job,
            os: Win32::new(),
            aura: None,
            config: path,
        }
    }

    /// With aura-win and this many windows of another program.
    pub fn with(config: &str, windows: usize) -> Self {
        let mut stage = Self::new(config);
        stage.open("app", windows);
        stage.start();
        stage
    }

    /// With one window for each of these shares of the screen, which is how wide it is at least.
    pub fn new_with_least(shares: &[f64]) -> Self {
        let mut stage = Self::new("");
        stage.open("app", shares.len());
        let whole = stage.os.monitors()[0].usable.w;
        for (number, share) in shares.iter().enumerate() {
            let least = (whole * share) as usize;
            stage.tell(&format!("app {number}"), program::LEAST, least);
        }
        stage.start();
        stage
    }

    fn spawn(&self, command: &str, env: &[(&str, &str)], log: Option<&File>) -> HANDLE {
        self.spawn_with(CREATE_NO_WINDOW, None, command, env, log)
    }

    /// Nothing for the folder that this runs in itself.
    fn spawn_with(
        &self,
        console: PROCESS_CREATION_FLAGS,
        folder: Option<&Path>,
        command: &str,
        env: &[(&str, &str)],
        log: Option<&File>,
    ) -> HANDLE {
        let folder = folder.map(|folder| wide(&folder.display().to_string()));
        let is_new = |name: &str| {
            env.iter()
                .any(|(other, _)| other.eq_ignore_ascii_case(name))
        };
        let own = std::env::vars();
        let own = own.filter(|(name, _)| !name.starts_with("AURA_WIN_TEST") && !is_new(name));
        let block: String = own
            .chain(env.iter().map(|(a, b)| ((*a).into(), (*b).into())))
            .map(|(name, value)| format!("{name}={value}\0"))
            .collect();
        let (block, mut command, mut desktop) = (wide(&block), wide(command), wide(&self.name));
        // SAFETY: all texts end with a zero and live until the process is there. The size
        // tells Windows which structure this is.
        unsafe {
            let mut startup: STARTUPINFOW = zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            startup.lpDesktop = desktop.as_mut_ptr();
            if let Some(log) = log {
                let handle = log.as_raw_handle().cast();
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
                startup.dwFlags = STARTF_USESTDHANDLES;
                startup.hStdError = handle;
            }
            let mut info: PROCESS_INFORMATION = zeroed();
            let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | console;
            let is_there = CreateProcessW(
                std::ptr::null(),
                command.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                i32::from(log.is_some()),
                flags,
                block.as_ptr().cast(),
                folder.as_ref().map_or(std::ptr::null(), Vec::as_ptr).cast(),
                &raw const startup,
                &raw mut info,
            );
            assert_ne!(is_there, 0, "{}", std::io::Error::last_os_error());
            assert_ne!(AssignProcessToJobObject(self.job, info.hProcess), 0);
            ResumeThread(info.hThread);
            CloseHandle(info.hThread);
            info.hProcess
        }
    }

    /// Starts a program with so many windows, and waits until they are there.
    pub fn open(&self, name: &str, windows: usize) {
        let own = std::env::current_exe().unwrap();
        let command = format!("\"{}\" --exact another_program --ignored", own.display());
        let count = windows.to_string();
        let env = [(program::WINDOWS, count.as_str()), (program::NAME, name)];
        self.spawn(&command, &env, None);
        for number in 0..windows {
            until("the window is there", || {
                self.find(&format!("{name} {number}")).is_some()
            });
        }
    }

    /// Has a program without a console run this, as Explorer does after signing in.
    pub fn sign_in(&self, command: &str) {
        let own = std::env::current_exe().unwrap();
        let explorer = format!("\"{}\" --exact another_program --ignored", own.display());
        let folder = self.folder().display().to_string();
        let env = [(program::COMMAND, command), ("LOCALAPPDATA", &folder)];
        self.spawn_with(DETACHED_PROCESS, None, &explorer, &env, None);
    }

    pub fn has_console_window(&self) -> bool {
        let class = wide("ConsoleWindowClass");
        // SAFETY: the text ends with a zero.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        !hwnd.is_null()
    }

    pub fn start(&mut self) {
        self.aura = Some(self.launch());
        until("aura-win answers", || win32::ask("state").is_ok());
    }

    /// Runs a command of aura-win as somebody at a terminal would. What it writes to disk ends
    /// up in a folder of this test.
    pub fn command(&self, args: &str) -> HANDLE {
        self.command_with(args, None)
    }

    /// With somebody who reads what it says.
    pub fn command_with(&self, args: &str, output: Option<&File>) -> HANDLE {
        let command = format!("\"{}\" {args}", env!("CARGO_BIN_EXE_aura"));
        let folder = self.folder().display().to_string();
        self.spawn(&command, &[("LOCALAPPDATA", &folder)], output)
    }

    /// The same in another folder.
    pub fn command_in(&self, folder: &Path, args: &str) -> HANDLE {
        let command = format!("\"{}\" {args}", env!("CARGO_BIN_EXE_aura"));
        let own = self.folder().display().to_string();
        let env = [("LOCALAPPDATA", own.as_str())];
        self.spawn_with(CREATE_NO_WINDOW, Some(folder), &command, &env, None)
    }

    /// What aura-win writes down if it runs in the background.
    pub fn log(&self) -> PathBuf {
        self.folder().join("aura-win").join("aura-win.log")
    }

    pub fn folder(&self) -> PathBuf {
        self.config.with_extension("files")
    }

    pub fn config(&self) -> std::path::Display<'_> {
        self.config.display()
    }

    pub fn config_path(&self) -> &Path {
        &self.config
    }

    /// Another aura-win.
    pub fn launch(&self) -> HANDLE {
        let log = self.config.with_extension("log");
        let log = File::options().create(true).append(true).open(log).unwrap();
        let (exe, config) = (env!("CARGO_BIN_EXE_aura"), self.config.display());
        let command = format!("\"{exe}\" run --no-keys --config \"{config}\"");
        // The last two are for the programs that it runs itself.
        let env = [
            ("AURA_WIN_LOG", "debug"),
            (program::WINDOWS, "1"),
            (program::NAME, "spawned"),
        ];
        self.spawn(&command, &env, Some(&log))
    }

    pub fn rewrite_config(&self, config: &str) {
        std::fs::write(&self.config, with_plain_ground(config)).unwrap();
    }

    /// Has aura-win do nothing at all while something else happens.
    pub fn without_aura<T>(&self, act: impl FnOnce() -> T) -> T {
        let aura = self.aura.unwrap();
        // SAFETY: this has started the process, and it goes on in any case: if something panics
        // meanwhile, everything ends together with this.
        unsafe {
            assert_eq!(NtSuspendProcess(aura), 0);
            let result = act();
            assert_eq!(NtResumeProcess(aura), 0);
            result
        }
    }

    /// Ends aura-win as a crash would.
    pub fn kill(&mut self) {
        // SAFETY: this is a process that this has started.
        unsafe { TerminateProcess(self.aura.take().unwrap(), 9) };
    }

    /// How many programs this has started that still run, together with all that they have started.
    pub fn processes(&self) -> u32 {
        let kind = JobObjectBasicAccountingInformation;
        // SAFETY: the job is ours, and the size tells Windows how much it may write.
        unsafe {
            let mut facts: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            let size = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
            let place = (&raw mut facts).cast();
            assert_ne!(
                QueryInformationJobObject(self.job, kind, place, size, null_mut()),
                0
            );
            facts.ActiveProcesses
        }
    }

    pub fn has_ended(&self, process: HANDLE) -> bool {
        // SAFETY: this is a process that this has started.
        unsafe { WaitForSingleObject(process, 5000) == 0 }
    }

    pub fn find(&self, title: &str) -> Option<Handle> {
        let title = wide(title);
        // SAFETY: both texts end with a zero.
        let hwnd = unsafe { FindWindowW(program::CLASS, title.as_ptr()) };
        (!hwnd.is_null()).then_some(Handle(hwnd as isize))
    }

    /// The page that says what the keys do.
    pub fn page(&self) -> Option<Handle> {
        let class = wide("aura-win keys");
        // SAFETY: the text ends with a zero.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        let page = (!hwnd.is_null()).then_some(Handle(hwnd as isize));
        page.filter(|page| self.os.look(*page).is_some_and(|look| look.is_shown))
    }

    /// The bars with tabs that can be seen.
    pub fn bars(&self) -> Vec<Handle> {
        self.shown("aura-win tabs")
    }

    /// The bars at the top of screens.
    pub fn screen_bars(&self) -> Vec<Handle> {
        self.shown("aura-win bar")
    }

    /// What is behind all windows if Explorer does not run.
    pub fn backgrounds(&self) -> Vec<Handle> {
        self.shown("aura-win background")
    }

    /// What hides the windows while one sees them glide.
    pub fn curtains(&self) -> Vec<Handle> {
        self.shown("aura-win curtain")
    }

    /// What hears of clicks on the icon. Nobody ever sees it.
    pub fn icon_window(&self) -> Option<HWND> {
        let class = wide("aura-win tray");
        // SAFETY: the text ends with a zero.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    pub fn desktop(&self) -> HDESK {
        self.desktop
    }

    /// Has this thread look at one, as long as it has no windows.
    pub fn go_to(desktop: HDESK) {
        // SAFETY: Windows checks the handle.
        assert_ne!(unsafe { SetThreadDesktop(desktop) }, 0, "cannot go there");
    }

    /// What shows all parts of a workspace at once.
    pub fn overviews(&self) -> Vec<Handle> {
        self.shown("aura-win overview")
    }

    fn shown(&self, class: &str) -> Vec<Handle> {
        let class = wide(class);
        // SAFETY: the text ends with a zero.
        let next = |last: HWND| unsafe {
            FindWindowExW(null_mut(), last, class.as_ptr(), std::ptr::null())
        };
        std::iter::successors(Some(next(null_mut())), |last| Some(next(*last)))
            .take_while(|hwnd| !hwnd.is_null())
            .map(|hwnd| Handle(hwnd as isize))
            .filter(|bar| self.os.look(*bar).is_some_and(|look| look.is_shown))
            .collect()
    }

    pub fn window(&self, title: &str) -> Handle {
        self.find(title)
            .unwrap_or_else(|| panic!("there is no window {title}"))
    }

    pub fn tell(&self, title: &str, message: u32, wparam: usize) {
        let hwnd = self.window(title).0 as HWND;
        // SAFETY: Windows checks the handle, and does not wait for the program.
        unsafe { PostMessageW(hwnd, message, wparam, 0) };
    }

    /// Whether Windows has taken it out of the hand by itself.
    pub fn is_lost(&self, title: &str) -> bool {
        let window = self.find(title);
        // SAFETY: Windows checks the handle, and the text ends with a zero.
        window.is_some_and(|w| unsafe { !GetPropW(w.0 as HWND, program::LOST).is_null() })
    }

    /// Puts a window that is in the hand somewhere else.
    pub fn pull(&self, title: &str, outer: Rect) {
        let hwnd = self.window(title).0 as HWND;
        let (size, corner) = (
            program::pack(outer.w, outer.h),
            program::pack(outer.x, outer.y),
        );
        // SAFETY: as above.
        unsafe { PostMessageW(hwnd, program::PULL, size, corner as isize) };
    }

    pub fn look(&self, title: &str) -> Look {
        self.os.look(self.window(title)).unwrap()
    }

    pub fn frame(&self, title: &str) -> Rect {
        self.look(title).frame
    }

    /// What the taskbar and the bar of aura-win leave of the screen.
    pub fn usable(&self) -> Rect {
        let Rect { x, y, w, h } = self.os.monitors()[0].usable;
        Rect::new(x, y + BAR, w, h - BAR)
    }

    pub fn is_on_screen(&self, title: &str) -> bool {
        let frame = self.frame(title);
        self.os.monitors().iter().any(|m| m.area.overlaps(frame))
    }

    /// Has aura-win do something, and says how long it took to answer, in seconds.
    pub fn act(&self, action: &str) -> f64 {
        let start = Instant::now();
        win32::ask(&format!("do {action}")).unwrap();
        start.elapsed().as_secs_f64()
    }

    /// Whether each of these windows is where aura-win says that it belongs.
    pub fn is_settled(&self, titles: &[&str]) -> bool {
        let state = self.state();
        let windows = state["windows"].as_array().unwrap();
        titles.iter().all(|title| {
            let is_it = |w: &&serde_json::Value| w["title"].as_str() == Some(title);
            let Some(window) = windows.iter().find(is_it) else {
                return false;
            };
            if window["is_visible"] == false {
                return !self.is_on_screen(title);
            }
            let value = |name: &str| window[name].as_f64().unwrap();
            let [x, y, w, h] = ["x", "y", "width", "height"].map(value);
            is_close(self.frame(title), Rect::new(x, y, w, h))
        })
    }

    pub fn state(&self) -> serde_json::Value {
        serde_json::from_str(&win32::ask("state").unwrap()).unwrap()
    }

    /// Leaves only one processor core to aura-win, and says which one.
    pub fn leave_one_core(&self) -> usize {
        // SAFETY: Windows only writes to numbers that are ours, and the other process is one
        // that this has started.
        unsafe {
            let (mut own, mut all) = (0, 0);
            GetProcessAffinityMask(GetCurrentProcess(), &raw mut own, &raw mut all);
            let last = 1 << own.checked_ilog2().expect("there is a processor");
            assert_ne!(SetProcessAffinityMask(self.aura.unwrap(), last), 0);
            last
        }
    }

    /// What Windows calls the priority class of the program that a window belongs to.
    pub fn urgency(&self, title: &str) -> PROCESS_CREATION_FLAGS {
        let hwnd = self.window(title).0 as HWND;
        // SAFETY: Windows checks the window and writes to a number that is ours. The process is
        // closed again.
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(hwnd, &raw mut process);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
            assert!(!process.is_null(), "{}", std::io::Error::last_os_error());
            let class = GetPriorityClass(process);
            CloseHandle(process);
            class
        }
    }

    /// Whether aura-win has about as many windows, fonts and the like as before. That may take a
    /// moment: a window is out of sight before it is gone.
    pub fn has_no_more_than(&self, before: &Usage) -> bool {
        let now = self.usage();
        now.gdi_objects <= before.gdi_objects + 2 && now.user_objects <= before.user_objects + 2
    }

    /// Looks at aura-win from the outside.
    pub fn usage(&self) -> Usage {
        let process = self.aura.unwrap();
        // SAFETY: this is a process that this has started, and Windows only writes to
        // structures that are ours.
        unsafe {
            let mut memory: PROCESS_MEMORY_COUNTERS = zeroed();
            let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            K32GetProcessMemoryInfo(process, &raw mut memory, size);
            let mut handles = 0;
            GetProcessHandleCount(process, &raw mut handles);
            let mut times: [FILETIME; 4] = zeroed();
            let [created, ended, kernel, user] = times.each_mut().map(|time| &raw mut *time);
            GetProcessTimes(process, created, ended, kernel, user);
            let seconds = |time: FILETIME| {
                let high = u64::from(time.dwHighDateTime) << 32;
                (high | u64::from(time.dwLowDateTime)) as f64 * 1e-7
            };
            Usage {
                user_objects: GetGuiResources(process, GR_USEROBJECTS),
                gdi_objects: GetGuiResources(process, GR_GDIOBJECTS),
                handles,
                kilobytes: memory.PagefileUsage / 1024,
                busy: seconds(times[2]) + seconds(times[3]),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // A thread with a window cannot go to another desktop.
        MIRROR.with_borrow_mut(Option::take);
        // SAFETY: this ends every process that this has started, and nothing else.
        unsafe { CloseHandle(self.job) };
        let _ = std::fs::remove_file(&self.config);
        if !std::thread::panicking() && std::env::var_os("AURA_WIN_KEEP_LOGS").is_none() {
            let _ = std::fs::remove_file(self.config.with_extension("log"));
            let _ = std::fs::remove_dir_all(self.folder());
        }
    }
}

pub fn is_close(a: Rect, b: Rect) -> bool {
    (a.min() - b.min()).length() < 3.0 && (a.max() - b.max()).length() < 3.0
}

/// While one test opens thousands of windows, Windows can take half a minute to minimise the
/// window of another one, also without aura-win.
const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// Waits until something is the case, but not forever.
pub fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < LONGEST_WAIT, "waited until {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn wait(seconds: f64) {
    std::thread::sleep(Duration::from_secs_f64(seconds));
}

/// All the colours that a window has.
pub fn colors(window: Handle, size: Vec2) -> HashSet<u32> {
    let (w, h) = (size.x as i32, size.y as i32);
    // SAFETY: everything that this makes is ours, and goes away in the right order.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(dc, bitmap);
        assert_ne!(PrintWindow(window.0 as HWND, dc, 0), 0);
        let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
        let colors = all.map(|(x, y)| GetPixel(dc, x, y)).collect();
        SelectObject(dc, before);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        colors
    }
}

/// A window that nobody sees, with a picture of another one. The only way to take a photo of
/// something that only the compositor has: Windows says that there is nothing on such a window.
struct Mirror {
    of: Handle,
    window: HWND,
}

thread_local! {
    static MIRROR: RefCell<Option<Mirror>> = const { RefCell::new(None) };
}

impl Mirror {
    /// Windows with nothing on them but [`HOLE`].
    fn class() -> PCWSTR {
        static KNOWN: Once = Once::new();
        let name = w!("aura-win test mirror");
        // SAFETY: the class is complete, and its name ends with a zero. The brush stays for as long
        // as the program.
        KNOWN.call_once(|| unsafe {
            let mut class: WNDCLASSW = zeroed();
            class.lpfnWndProc = Some(DefWindowProcW);
            class.hbrBackground = CreateSolidBrush(HOLE.swap_bytes() >> 8);
            class.lpszClassName = name;
            assert_ne!(
                RegisterClassW(&raw const class),
                0,
                "there is no such class"
            );
        });
        name
    }

    fn new(of: Handle, size: Vec2) -> Self {
        let kind = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
        let kind = kind | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let ([w, h], nobody) = ([size.x as i32, size.y as i32], null_mut());
        let (class, title) = (Self::class(), w!("mirror"));
        // SAFETY: both texts end with a zero, Windows checks the other handle, and only writes to
        // a number that is ours.
        unsafe {
            let window = CreateWindowExW(
                kind,
                class,
                title,
                WS_POPUP,
                0,
                0,
                w,
                h,
                nobody,
                nobody,
                nobody,
                nobody.cast_const(),
            );
            assert!(!window.is_null(), "there is no mirror");
            SetLayeredWindowAttributes(window, 0, 0, LWA_ALPHA);
            let mut how: DWM_THUMBNAIL_PROPERTIES = zeroed();
            how.dwFlags = DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE;
            (how.rcDestination.right, how.rcDestination.bottom) = (w, h);
            how.fVisible = 1;
            let mut id = 0;
            DwmRegisterThumbnail(window, of.0 as HWND, &raw mut id);
            DwmUpdateThumbnailProperties(id, &raw const how);
            ShowWindow(window, SW_SHOWNOACTIVATE);
            Self { of, window }
        }
    }

    /// What to take a photo of instead of this window.
    fn of(window: Handle, size: Vec2) -> HWND {
        // SAFETY: Windows checks the handle.
        let kind = unsafe { GetWindowLongW(window.0 as HWND, GWL_EXSTYLE) } as u32;
        if kind & WS_EX_NOREDIRECTIONBITMAP == 0 {
            return window.0 as HWND;
        }
        MIRROR.with_borrow_mut(|mirror| {
            let known = mirror.take().filter(|mirror| mirror.of == window);
            mirror
                .insert(known.unwrap_or_else(|| Self::new(window, size)))
                .window
        })
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread. Its picture goes away with it.
        unsafe { DestroyWindow(self.window) };
    }
}

/// What one sees on a photo where there is nothing on a window, not even black. In front of the
/// real ones one would see those there.
pub const HOLE: u32 = 0x0000_ff00;
/// Red, green and blue of what is behind all windows on a desktop that nobody sees.
const BACKDROP: [u8; 3] = [0x0b, 0x0c, 0x12];

/// What there is to be seen on a window.
pub struct Photo {
    place: Rect,
    /// Row by row from the top, with red first.
    pixels: Vec<u32>,
    /// Whether it is of a curtain. Only there a picture fades in front of another one.
    has_fades: bool,
}

impl Photo {
    /// Also of what the graphics card alone has put there. Nothing if the window is gone.
    pub fn of(stage: &Stage, window: Handle) -> Option<Self> {
        const EVERYTHING: u32 = 2;
        static WATCHING: Once = Once::new();
        WATCHING.call_once(win32::watch_screens);
        // Windows hardly draws anything then.
        assert!(!win32::are_screens_dark(), "the screens are off");
        let place = stage.os.look(window)?.outer;
        let (w, h) = (place.w as i32, place.h as i32);
        // SAFETY: everything that this makes is ours, and goes away in the right order. Windows
        // has as many pixels as it was asked for.
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (w, -h);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let (dc, mut to) = (CreateCompatibleDC(null_mut()), null_mut());
            let bitmap = CreateDIBSection(
                dc,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut to,
                null_mut(),
                0,
            );
            assert!(!bitmap.is_null(), "there is no room for {place:?}");
            let before = SelectObject(dc, bitmap);
            let source = Mirror::of(window, place.size());
            let is_there = PrintWindow(source, dc, EVERYTHING) != 0;
            GdiFlush();
            let pixels = std::slice::from_raw_parts(to.cast::<u32>(), (w * h) as usize).to_vec();
            SelectObject(dc, before);
            DeleteObject(bitmap);
            DeleteDC(dc);
            is_there.then_some(Self {
                place,
                pixels,
                has_fades: source != window.0 as HWND,
            })
        }
    }

    /// The colour at this point of the screen, written as in the settings.
    pub fn at(&self, point: Vec2) -> u32 {
        let point = point - self.place.min();
        self.pixels[point.y as usize * self.place.w as usize + point.x as usize] & 0x00ff_ffff
    }

    /// The smallest part of `area` with everything in there that has this colour, as Windows
    /// writes it. Where a picture fades in front of the same one, that is rounded, and a little of
    /// what is behind all windows comes through.
    pub fn find(&self, color: u32, area: Rect) -> Option<Rect> {
        const ROUNDED: f64 = 2.0;
        // As much as the test of `win32::fade` allows.
        const THROUGH: f64 = 0.07;
        let through = if self.has_fades { THROUGH } else { 0.0 };
        let [r, g, b, _] = color.to_le_bytes();
        let is_same = |pixel: u32| {
            let [_, red, green, blue] = pixel.to_be_bytes();
            let parts = [(red, r), (green, g), (blue, b)];
            parts.iter().zip(BACKDROP).all(|((seen, own), behind)| {
                let (seen, own) = (f64::from(*seen), f64::from(*own));
                let most = (f64::from(behind) - own) * through;
                let (least, most) = (most.min(0.0) - ROUNDED, most.max(0.0) + ROUNDED);
                (least..=most).contains(&(seen - own))
            })
        };
        let width = self.place.w as usize;
        let corner = self.place.min();
        let is_in = |x: usize, y: usize| area.contains(corner + vec2(x as f64, y as f64));
        let rows = self.pixels.chunks(width).enumerate();
        let ends = rows.filter_map(|(y, row)| {
            let is_it = |(x, pixel): (usize, &u32)| is_same(*pixel) && is_in(x, y);
            let mut all = row.iter().enumerate().filter(|it| is_it(*it));
            let ((left, _), (right, _)) = (all.next()?, all.next_back()?);
            // The edge of another window that is between two pixels is a mixture, and its two ends
            // may look like this one.
            all.next()?;
            Some((y, left, right))
        });
        let around = ends.map(|(y, left, right)| [left, y, right + 1, y + 1]);
        let [left, top, right, bottom] =
            around.reduce(|a, b| [a[0].min(b[0]), a[1], a[2].max(b[2]), b[3]])?;
        let size = vec2((right - left) as f64, (bottom - top) as f64);
        Some(Rect::from_min_size(
            corner + vec2(left as f64, top as f64),
            size,
        ))
    }
}

/// Whether the second window comes somewhere behind the first one.
pub fn is_behind(front: Handle, back: Handle) -> bool {
    // SAFETY: Windows checks the handle, and does not ask the programs.
    let next = |window: &HWND| unsafe { GetWindow(*window, GW_HWNDNEXT) };
    let mut behind = std::iter::successors(Some(front.0 as HWND), |window| Some(next(window)))
        .take_while(|window| !window.is_null());
    behind.any(|window| window == back.0 as HWND)
}

/// Clicks a window so far from its left edge, in px.
pub fn click(window: Handle, x: f64) {
    post(window, WM_LBUTTONDOWN, 0, x);
}

pub fn right_click(window: Handle, x: f64) {
    post(window, WM_RBUTTONDOWN, 0, x);
}

/// Turns the wheel by so many notches while the cursor is there on the screen.
pub fn turn_wheel(window: Handle, x: f64, notches: i32) {
    let turned = notches * WHEEL_DELTA as i32;
    post(window, WM_MOUSEWHEEL, (turned << 16) as u32 as usize, x);
}

fn post(window: Handle, message: u32, wparam: usize, x: f64) {
    // SAFETY: Windows checks the handle, and does not wait for the program.
    unsafe { PostMessageW(window.0 as HWND, message, wparam, x as isize | (5 << 16)) };
}
