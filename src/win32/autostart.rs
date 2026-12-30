//! Starting aura-win when the user signs in.
//!
//! Windows runs whatever is in a list that every user has in the registry. That takes no
//! administrator rights, and the settings of Windows show it among the startup apps, where
//! one can turn it off as well. They keep that in another place, which is not documented. So
//! it is only read here: what somebody has turned off there stays off.

use std::ffi::c_void;
use std::fmt::{Display, Formatter};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};

use super::run::Options;
use super::{narrow, wide};

const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const SWITCHES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "aura-win";
/// Windows takes no longer commands than this.
const LONGEST: usize = 260;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Off,
    /// With the command that Windows runs.
    On(String),
    /// It is in the list, but the settings of Windows have it turned off.
    TurnedOff(String),
}

impl Display for Status {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("aura-win does not start when you sign in"),
            Self::On(command) => write!(f, "aura-win starts when you sign in, with {command}"),
            Self::TurnedOff(_) => f.write_str(
                "aura-win does not start when you sign in, because it is turned off in the \
                 settings of Windows. You can turn it on there, under Apps > Startup",
            ),
        }
    }
}

/// The list of what starts when the user signs in.
#[derive(Debug)]
pub struct Autostart {
    list: String,
    switches: String,
}

impl Default for Autostart {
    fn default() -> Self {
        Self {
            list: LIST.into(),
            switches: SWITCHES.into(),
        }
    }
}

/// What Windows is to run: this very program, with the same options.
pub fn command(options: &Options) -> Result<String> {
    let exe = std::env::current_exe().context("cannot tell where aura-win is")?;
    let mut command = format!("{} start", quoted(&exe)?);
    if let Some(config) = &options.config {
        command = format!("{command} --config {}", quoted(config)?);
    }
    if options.without_keys {
        command.push_str(" --no-keys");
    }
    Ok(command)
}

/// No path on Windows can have quotes in it.
fn quoted(path: &Path) -> Result<String> {
    let text = path.to_str();
    let text = text.with_context(|| format!("cannot write down {}", path.display()))?;
    Ok(format!("\"{text}\""))
}

impl Autostart {
    /// From the next time on that the user signs in. Says whether that is really so, because
    /// the settings of Windows have the last word.
    pub fn turn_on(&self, options: &Options) -> Result<Status> {
        let command = command(options)?;
        let length = command.encode_utf16().count();
        ensure!(
            length <= LONGEST,
            "Windows takes at most {LONGEST} characters, and this has {length}: {command}"
        );
        let (list, name, text) = (wide(&self.list), wide(NAME), wide(&command));
        let size = size_of_val(text.as_slice()) as u32;
        // SAFETY: all texts end with a zero, and the size is that of the last one in bytes.
        let result = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                list.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                text.as_ptr().cast(),
                size,
            )
        };
        check(result).context("cannot change what starts at sign-in")?;
        self.status()
    }

    /// It is fine if it was not on.
    pub fn turn_off(&self) -> Result<()> {
        let (list, name) = (wide(&self.list), wide(NAME));
        // SAFETY: both texts end with a zero.
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, list.as_ptr(), name.as_ptr()) };
        match result {
            ERROR_FILE_NOT_FOUND => Ok(()),
            _ => check(result).context("cannot change what starts at sign-in"),
        }
    }

    /// Turns it off if it is on, and the other way round.
    pub fn toggle(&self, options: &Options) -> Result<Status> {
        match self.status()? {
            Status::On(_) => self.turn_off().map(|()| Status::Off),
            Status::Off | Status::TurnedOff(_) => self.turn_on(options),
        }
    }

    pub fn status(&self) -> Result<Status> {
        let Some(command) = read(&self.list, RRF_RT_REG_SZ)? else {
            return Ok(Status::Off);
        };
        let command = narrow(&command);
        let switch = read(&self.switches, RRF_RT_REG_BINARY)?;
        // All that is known about it is that the first byte is odd for what is turned off.
        let is_off = switch.is_some_and(|data| data.first().is_some_and(|first| first & 1 == 1));
        Ok(match is_off {
            true => Status::TurnedOff(command),
            false => Status::On(command),
        })
    }
}

fn check(result: WIN32_ERROR) -> std::io::Result<()> {
    match result {
        ERROR_SUCCESS => Ok(()),
        code => Err(std::io::Error::from_raw_os_error(code as i32)),
    }
}

/// What is stored for aura-win in a key of the user, if there is anything.
fn read(key: &str, kind: REG_ROUTINE_FLAGS) -> Result<Option<Vec<u16>>> {
    let (path, name) = (wide(key), wide(NAME));
    let get = |data: *mut c_void, size: &mut u32| {
        // SAFETY: both texts end with a zero. Windows writes no more than `size` bytes, which
        // is how many there are, and only says how many it takes if there are none.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                kind,
                std::ptr::null_mut(),
                data,
                size,
            )
        }
    };
    let mut size = 0;
    match get(std::ptr::null_mut(), &mut size) {
        ERROR_FILE_NOT_FOUND => return Ok(None),
        result => check(result).with_context(|| format!("cannot read {key}"))?,
    }
    let mut data = vec![0_u16; (size as usize).div_ceil(size_of::<u16>())];
    check(get(data.as_mut_ptr().cast(), &mut size))
        .with_context(|| format!("cannot read {key}"))?;
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use windows_sys::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    use super::*;

    /// A list of its own, so that nothing here changes what starts for whoever runs this.
    struct Fake(Autostart, String);

    impl Fake {
        fn new(name: &str) -> Self {
            let root = format!(r"Software\aura-win-test-{}-{name}", std::process::id());
            let list = Autostart {
                list: format!(r"{root}\Run"),
                switches: format!(r"{root}\Approved"),
            };
            Self(list, root)
        }

        /// As the settings of Windows do it.
        fn switch(&self, first: u8) {
            let mut data = [0_u8; 12];
            data[0] = first;
            let (key, name) = (wide(&self.0.switches), wide(NAME));
            let (data, size) = (data.as_ptr().cast(), data.len() as u32);
            // SAFETY: the texts end with a zero, and the size is that of the data.
            let result = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_BINARY,
                    data,
                    size,
                )
            };
            assert_eq!(result, ERROR_SUCCESS);
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            assert!(self.1.starts_with(r"Software\aura-win-test-"));
            // SAFETY: the text ends with a zero, and the key is one that this has made.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.1).as_ptr()) };
        }
    }

    #[test]
    fn it_can_be_turned_on_and_off() {
        let fake = Fake::new("on-off");
        let list = &fake.0;
        assert_eq!(list.status().unwrap(), Status::Off);
        list.turn_off().unwrap();
        let on = Status::On(command(&Options::default()).unwrap());
        assert_eq!(list.turn_on(&Options::default()).unwrap(), on);
        assert_eq!(list.turn_on(&Options::default()).unwrap(), on);
        assert_eq!(list.status().unwrap(), on);
        list.turn_off().unwrap();
        assert_eq!(list.status().unwrap(), Status::Off);
    }

    #[test]
    fn one_choice_turns_it_on_and_off() {
        let fake = Fake::new("toggle");
        let (list, options) = (&fake.0, Options::default());
        let line = command(&options).unwrap();
        assert_eq!(list.toggle(&options).unwrap(), Status::On(line.clone()));
        assert_eq!(list.toggle(&options).unwrap(), Status::Off);
        // Only the settings of Windows can turn it on again then.
        fake.switch(3);
        assert_eq!(list.toggle(&options).unwrap(), Status::TurnedOff(line));
    }

    #[test]
    fn whoever_turned_it_off_in_the_settings_hears_where() {
        let text = |status: Status| status.to_string();
        assert!(text(Status::On("this".into())).ends_with("with this"));
        assert!(text(Status::Off).contains("does not"));
        assert!(text(Status::TurnedOff("this".into())).contains("Apps > Startup"));
    }

    #[test]
    fn what_the_settings_of_windows_have_turned_off_stays_off() {
        let fake = Fake::new("settings");
        let list = &fake.0;
        let line = command(&Options::default()).unwrap();
        for (first, is_on) in [(2, true), (3, false), (6, true), (7, false)] {
            fake.switch(first);
            let expected = match is_on {
                true => Status::On(line.clone()),
                false => Status::TurnedOff(line.clone()),
            };
            assert_eq!(
                list.turn_on(&Options::default()).unwrap(),
                expected,
                "{first}"
            );
            assert_eq!(list.status().unwrap(), expected, "{first}");
        }
        // A switch without anything to switch.
        list.turn_off().unwrap();
        assert_eq!(list.status().unwrap(), Status::Off);
    }

    #[test]
    fn the_command_is_this_program_with_the_same_options() {
        let exe = std::env::current_exe().unwrap();
        let start = format!("\"{}\" start", exe.display());
        assert_eq!(command(&Options::default()).unwrap(), start);
        let options = Options {
            config: Some(PathBuf::from(r"C:\my files\größe.toml")),
            without_keys: true,
            ..Options::default()
        };
        let line = format!(r#"{start} --config "C:\my files\größe.toml" --no-keys"#);
        assert_eq!(command(&options).unwrap(), line);

        let fake = Fake::new("options");
        assert_eq!(fake.0.turn_on(&options).unwrap(), Status::On(line));
    }

    #[test]
    fn a_command_that_windows_would_not_take_is_an_error() {
        let fake = Fake::new("long");
        let options = Options {
            config: Some(PathBuf::from("x".repeat(LONGEST))),
            ..Options::default()
        };
        let err = fake.0.turn_on(&options).unwrap_err().to_string();
        assert!(err.contains("260"), "{err}");
        assert_eq!(fake.0.status().unwrap(), Status::Off);
    }
}
