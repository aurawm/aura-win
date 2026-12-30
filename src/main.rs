//! aura-win: a tiling window manager for Windows with the core of aura.

use std::process::ExitCode;

use anyhow::{Context, Result, bail, ensure};

use aura_win::config::DEFAULT_CONFIG;
use aura_win::manager::{Os, Verdict, judge};
use aura_win::rules::Rule;
use aura_win::win32::{self, Autostart, Options, Status, Win32};

const HELP: &str = "\
A tiling window manager for Windows with the core of aura.

Usage: aura start [--config <file>] [--no-keys]
       aura run [--config <file>] [--no-keys]
       aura stop
       aura autostart [on [--config <file>] [--no-keys] | off]
       aura do <action>
       aura state
       aura windows
       aura rescue

  start             manage windows in the background, until somebody stops it
  run               do that in this console, and say what happens
  stop              end it. All windows go back to where they were before
  autostart         say whether aura-win starts when you sign in. \"on\" has it do that
                    from the next time on, with the same options, and \"off\" ends that
  do <action>       have it do what a key can do, for example \"workspace 3\". The
                    configuration lists all actions
  state             print what there is as JSON: screens, workspaces and windows
  windows           list all windows with the names that rules go by, and whether
                    aura-win manages them. This changes nothing
  rescue            bring back windows that are still out of sight although aura-win
                    does not run any more. If it crashes, that happens by itself, or
                    aura-win starts again if it was in the background

Options:
  --config <file>   use this instead of %USERPROFILE%\\.config\\aura-win\\config.toml
  --no-keys         leave all keys alone. Another program can bind them to
                    \"aura do\" instead
  --default-config  print the default configuration and exit
  --version         print the version and exit
  --help            print this and exit
";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}: {err:#}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &[&str]) -> Result<()> {
    match args {
        ["start", options @ ..] => win32::start(&options_in(options)?),
        ["run", options @ ..] => win32::run(options_in(options)?),
        ["stop"] => win32::ask("do quit").map(drop),
        ["autostart", args @ ..] => autostart(args),
        ["do", action @ ..] => {
            ensure!(!action.is_empty(), "\"aura do\" needs an action");
            win32::ask(&format!("do {}", action.join(" "))).map(drop)
        }
        ["state"] => {
            println!("{}", win32::ask("state")?);
            Ok(())
        }
        ["windows"] => {
            list_windows();
            Ok(())
        }
        ["rescue"] => rescue(None, None),
        ["rescue", "--after", process] => rescue(Some(process.parse()?), None),
        ["rescue", "--after", process, "--then-start", options @ ..] => {
            rescue(Some(process.parse()?), Some(&options_in(options)?))
        }
        ["--default-config"] => {
            print!("{DEFAULT_CONFIG}");
            Ok(())
        }
        ["--version"] => {
            println!("aura-win {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["--help" | "-h"] => {
            print!("{HELP}");
            Ok(())
        }
        [other, ..] => bail!("unknown command {other}\n\n{HELP}"),
    }
}

fn options_in(args: &[&str]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--config" => {
                let path = args.next().context("--config needs a file")?;
                let path = std::path::absolute(path).context("--config needs a file")?;
                ensure!(path.is_file(), "there is no file {}", path.display());
                options.config = Some(path);
            }
            "--no-keys" => options.without_keys = true,
            "--in-background" => options.is_in_background = true,
            "--after-crash" => options.is_after_crash = true,
            other => bail!("unknown option {other}"),
        }
    }
    Ok(options)
}

fn autostart(args: &[&str]) -> Result<()> {
    let list = Autostart::default();
    let status = match args {
        [] => list.status()?,
        ["on", options @ ..] => match list.turn_on(&options_in(options)?)? {
            status @ Status::TurnedOff(_) => bail!("{}", in_words(&status)),
            status => status,
        },
        ["off"] => {
            list.turn_off()?;
            Status::Off
        }
        [other, ..] => bail!("\"aura autostart\" takes on or off, not {other}"),
    };
    println!("{}", in_words(&status));
    Ok(())
}

fn in_words(status: &Status) -> String {
    match status {
        Status::Off => "aura-win does not start when you sign in".into(),
        Status::On(command) => format!("aura-win starts when you sign in, with {command}"),
        Status::TurnedOff(_) => "aura-win does not start when you sign in, because it is turned \
             off in the settings of Windows. You can turn it on there, under Apps > Startup"
            .into(),
    }
}

fn rescue(after: Option<u32>, options: Option<&Options>) -> Result<()> {
    win32::use_real_pixels();
    let left = win32::watch_over(after, options);
    ensure!(left == 0, "{left} windows do not react");
    Ok(())
}

fn list_windows() {
    win32::use_real_pixels();
    let desktop = Win32::new();
    let windows = desktop.windows();
    for window in &windows {
        let Some(look) = desktop.look(*window) else {
            continue;
        };
        let names = desktop.names(*window);
        let is_dialog = look.owner.is_some_and(|owner| windows.contains(&owner));
        let verdict = match judge(&look, &Rule::default(), is_dialog) {
            Verdict::Tile => "tile".to_owned(),
            Verdict::Float => "floats".to_owned(),
            Verdict::LeaveAlone(reason) => format!("not managed, {reason}"),
        };
        println!(
            "app-id = {:?}, class = {:?}, title = {:?}: {verdict}",
            names.app_id, names.class, names.title
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_calls_itself_by_the_name_of_the_program() {
        let own = env!("CARGO_BIN_NAME");
        assert_eq!(own, "aura");
        let usage = HELP.lines().skip_while(|line| !line.starts_with("Usage: "));
        let usage: Vec<_> = usage.take_while(|line| !line.is_empty()).collect();
        assert_eq!(usage.len(), 8);
        for line in usage {
            let command = line.trim_start_matches("Usage:").trim_start();
            assert!(command.starts_with(&format!("{own} ")), "{line}");
        }
        assert!(HELP.contains(&format!("\"{own} do\"")));
        for command in ["do reload", "windows", "state"] {
            let command = format!("\"{own} {command}\"");
            assert!(DEFAULT_CONFIG.contains(&command), "{command}");
        }
        let err = execute(&["do"]).unwrap_err().to_string();
        assert!(err.starts_with(&format!("\"{own} do\"")), "{err}");
    }

    #[test]
    fn autostart_changes_nothing_if_it_does_not_understand() {
        for (args, mistake) in [
            (&["autostart", "yes"][..], "takes on or off, not yes"),
            (&["autostart", "on", "--quickly"][..], "unknown option"),
            (&["autostart", "on", "--config", "none"][..], "no file"),
        ] {
            let err = execute(args).unwrap_err().to_string();
            assert!(err.contains(mistake), "{err}");
        }
    }

    #[test]
    fn whoever_turned_it_off_in_the_settings_hears_where() {
        assert!(in_words(&Status::On("this".into())).ends_with("with this"));
        assert!(in_words(&Status::Off).contains("does not"));
        assert!(in_words(&Status::TurnedOff("this".into())).contains("Apps > Startup"));
    }

    #[test]
    fn options_can_come_in_any_order() {
        assert_eq!(options_in(&[]).unwrap(), Options::default());
        let options = options_in(&["--no-keys", "--config", "Cargo.toml"]).unwrap();
        assert!(options.without_keys && !options.is_in_background);
        assert!(options.config.unwrap().is_absolute());
        for (args, mistake) in [
            (&["--config"][..], "needs a file"),
            (&["--config", "there/is/none"][..], "there is no file"),
            (&["--quickly"][..], "unknown option --quickly"),
        ] {
            let err = options_in(args).unwrap_err().to_string();
            assert!(err.contains(mistake), "{err}");
        }
    }
}
