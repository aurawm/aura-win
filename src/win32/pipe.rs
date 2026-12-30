//! What scripts, bars and people at a terminal can ask of aura-win: `aura do` and
//! `aura state`.
//!
//! These connect to a named pipe. A request is one line. The answer to "do" is "ok" or what
//! is wrong, and that to "state" is a line of JSON. Only one program can have the pipe, so
//! this is also how a second aura-win notices the first.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::null_mut;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use tracing::warn;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::StationsAndDesktops::{
    GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

use super::run::Message;
use super::{narrow, wide};

/// No request is longer than this, in bytes.
const MAX_REQUEST: u64 = 64 * 1024;
const BUFFER: u32 = 64 * 1024;
/// How many programs can ask at the same time.
const MOST_CLIENTS: u32 = 16;
/// How long an answer may take.
const PATIENCE: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(50);
/// Windows itself, administrators and whoever has made it may do anything with the pipe, and nobody
/// else may do anything.
const RIGHTS: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";
pub const OK: &str = "ok";
pub const ERROR: &str = "error: ";

/// Everybody who is logged in has their own, and so has every desktop.
fn path() -> String {
    let (mut session, mut desktop, mut length) = (0, [0_u16; 128], 0);
    // SAFETY: Windows gets the size of the buffer in bytes, and the desktop of a thread must
    // not be closed.
    unsafe {
        ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session);
        GetUserObjectInformationW(
            GetThreadDesktop(GetCurrentThreadId()),
            UOI_NAME,
            desktop.as_mut_ptr().cast(),
            size_of_val(&desktop) as u32,
            &raw mut length,
        );
    }
    let desktop = narrow(&desktop).to_lowercase();
    format!(r"\\.\pipe\aura-win-{session}-{desktop}")
}

// --- whoever asks ----------------------------------------------------------

/// Whether an aura-win runs on this desktop.
pub fn is_running() -> bool {
    match connect(&path()) {
        Ok(_) => true,
        Err(err) => is_busy(&err),
    }
}

fn is_busy(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
}

fn connect(path: &str) -> std::io::Result<File> {
    // Whoever has the pipe can find out who we are, but not act in our name.
    let mut options = OpenOptions::new();
    let options = options.read(true).write(true);
    options
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(path)
}

/// Sends a request to the aura-win on this desktop, and says what it has answered.
pub fn ask(request: &str) -> Result<String> {
    ensure!(!request.contains('\n'), "a request is only one line");
    let path = path();
    let mut tries = PATIENCE.as_millis() / PAUSE.as_millis();
    let mut pipe = loop {
        match connect(&path) {
            Ok(pipe) => break pipe,
            Err(err) if is_busy(&err) && tries > 0 => {
                tries -= 1;
                thread::sleep(PAUSE);
            }
            Err(err) if err.kind() == ErrorKind::NotFound => bail!("aura-win is not running"),
            Err(err) => return Err(err).context("aura-win does not answer"),
        }
    };
    writeln!(pipe, "{request}")?;
    let mut answer = String::new();
    BufReader::new(pipe).read_line(&mut answer)?;
    let answer = answer.trim_end();
    ensure!(!answer.is_empty(), "aura-win has gone away");
    match answer.strip_prefix(ERROR) {
        Some(mistake) => bail!("{mistake}"),
        None => Ok(answer.to_owned()),
    }
}

// --- aura-win --------------------------------------------------------------

/// Lets programs ask from now on. Fails if another aura-win does that already.
pub fn listen(sender: Sender<Message>) -> Result<()> {
    listen_at(path(), sender)
}

fn listen_at(path: String, sender: Sender<Message>) -> Result<()> {
    let first = match create(&path, FILE_FLAG_FIRST_PIPE_INSTANCE) {
        Ok(pipe) => pipe,
        Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            bail!("aura-win is running already")
        }
        Err(err) => return Err(err).context("cannot listen to other programs"),
    };
    let accept = move || {
        let mut pipe = first;
        loop {
            let has_come = wait_for_somebody(&pipe);
            // The next one is there before this one goes. Otherwise the name would belong to nobody
            // for a moment, and whoever took it could say who may send commands to aura-win.
            let last = std::mem::replace(&mut pipe, another(&path));
            if has_come {
                welcome(last, &sender);
            }
        }
    };
    let thread = thread::Builder::new().name("pipe".into());
    thread
        .spawn(accept)
        .context("cannot listen to other programs")?;
    Ok(())
}

/// Who may do what with something. Windows has made it, and this gives it back.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(rights: &str) -> std::io::Result<Self> {
        let (rights, mut made) = (wide(rights), null_mut());
        // SAFETY: the text ends with a zero, and Windows writes to a pointer that is ours.
        let is_made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rights.as_ptr(),
                SDDL_REVISION_1,
                &raw mut made,
                null_mut(),
            )
        };
        match is_made {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(Self(made)),
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows has made it for us, and nobody uses it any more.
        unsafe { LocalFree(self.0) };
    }
}

/// If nobody says who may use a pipe, everybody on this computer may connect to it and read. They
/// would not get to hear anything, but could take all the room there is for those who ask.
fn create(path: &str, flags: u32) -> std::io::Result<File> {
    let (path, descriptor) = (wide(path), Descriptor::new(RIGHTS)?);
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: the path ends with a zero, and Windows copies what is said about security. The file
    // takes over a handle that nobody else has.
    unsafe {
        let handle = CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_DUPLEX | flags,
            mode,
            MOST_CLIENTS,
            BUFFER,
            BUFFER,
            0,
            &raw const security,
        );
        match handle == INVALID_HANDLE_VALUE {
            true => Err(std::io::Error::last_os_error()),
            false => Ok(File::from_raw_handle(handle.cast())),
        }
    }
}

/// If too many ask at once, somebody has to finish first.
fn another(path: &str) -> File {
    let mut has_failed = false;
    loop {
        match create(path, 0) {
            Ok(pipe) => return pipe,
            Err(err) if !has_failed => warn!("cannot listen to another program: {err}"),
            Err(_) => {}
        }
        has_failed = true;
        thread::sleep(PAUSE);
    }
}

/// Says whether they are still there.
fn wait_for_somebody(pipe: &File) -> bool {
    // SAFETY: the pipe is open, and without a structure Windows waits right here.
    unsafe {
        ConnectNamedPipe(pipe.as_raw_handle().cast(), null_mut()) != 0
            || GetLastError() == ERROR_PIPE_CONNECTED
    }
}

/// Lets somebody ask on a thread of their own. They may take their time.
fn welcome(pipe: File, sender: &Sender<Message>) {
    let sender = sender.clone();
    let serve = move || {
        // Whoever has asked may be gone by now.
        let _ = serve(&pipe, &sender);
    };
    let thread = thread::Builder::new().name("client".into());
    if let Err(err) = thread.spawn(serve) {
        warn!("cannot listen to a program: {err}");
    }
}

fn serve(mut pipe: &File, sender: &Sender<Message>) -> Result<()> {
    let mut request = String::new();
    BufReader::new(pipe.take(MAX_REQUEST)).read_line(&mut request)?;
    if request.trim().is_empty() {
        return Ok(());
    }
    let (answer, answers) = channel();
    let request = request.trim().to_owned();
    sender.send(Message::Ask { request, answer })?;
    let answer = answers.recv_timeout(PATIENCE);
    let answer = answer.unwrap_or_else(|_| format!("{ERROR}aura-win is busy"));
    writeln!(pipe, "{}", answer.replace('\n', " "))?;
    // SAFETY: the pipe is open. Closing it would throw away what has not been read yet.
    unsafe { FlushFileBuffers(pipe.as_raw_handle().cast()) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

    use super::*;

    /// Who may do what with it, as Windows writes that down.
    fn rights_of(pipe: &File) -> String {
        let (mut descriptor, mut text, mut length) = (null_mut(), null_mut(), 0);
        // SAFETY: the pipe is open, and Windows makes both of these for us. The text is as long as
        // it says.
        unsafe {
            let mistake = GetSecurityInfo(
                pipe.as_raw_handle().cast(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &raw mut descriptor,
            );
            assert_eq!(mistake, 0);
            let descriptor = Descriptor(descriptor);
            let is_known = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut text,
                &raw mut length,
            );
            assert_ne!(is_known, 0);
            let rights = narrow(std::slice::from_raw_parts(text, length as usize));
            LocalFree(text.cast());
            rights
        }
    }

    #[test]
    fn nobody_else_on_this_computer_can_take_the_room_of_those_who_ask() {
        let path = format!(r"\\.\pipe\aura-win-test-{}", std::process::id());
        let pipe = create(&path, FILE_FLAG_FIRST_PIPE_INSTANCE).unwrap();
        let rights = rights_of(&pipe);
        let mut who: Vec<_> = (rights.split(')'))
            .filter_map(|part| part.rsplit_once(';').map(|(_, who)| who))
            .collect();
        who.sort_unstable();
        assert_eq!(who, ["BA", "OW", "SY"], "{rights}");
        // Whoever has made it can ask, and more of them can listen.
        assert!(connect(&path).is_ok());
        assert!(create(&path, 0).is_ok());
    }
    /// Whoever had it for a moment could say who may use it, and send aura-win commands.
    #[test]
    fn the_name_belongs_to_aura_win_all_the_time() {
        let path = format!(r"\\.\pipe\aura-win-test-name-{}", std::process::id());
        let (sender, _messages) = channel();
        listen_at(path.clone(), sender).unwrap();
        let is_over = std::sync::atomic::AtomicBool::new(false);
        let was_free = thread::scope(|scope| {
            // They go away before anybody has welcomed them.
            scope.spawn(|| {
                for _ in 0..3000 {
                    drop(connect(&path));
                }
                is_over.store(true, std::sync::atomic::Ordering::Release);
            });
            let mut was_free = false;
            while !was_free && !is_over.load(std::sync::atomic::Ordering::Acquire) {
                was_free = create(&path, FILE_FLAG_FIRST_PIPE_INSTANCE).is_ok();
            }
            was_free
        });
        assert!(!was_free);
    }
}
