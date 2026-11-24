//! `murka`, the desktop runner: runs games in a window (`run`), checks projects (`check`) and
//! runs standalone MurkaPL files (`script`). See `docs/ARCHITECTURE.md` §14.
//!
//! Skeleton (milestone M0): only argument parsing, `--version` and `--help` work.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

// Keeps the dependency edges of ARCHITECTURE.md §4.2 in place until real code uses them.
use murka_audio as _;
use murka_core as _;
use murka_runtime as _;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Usage:
  murka run <game_dir>         run a game in a window
  murka check <game_dir>       compile all scripts and parse all scenes
  murka script <file.murka>    run a standalone MurkaPL file
  murka --version              print the version
  murka --help                 print this help";

/// A parsed command line. Paths stay `PathBuf` because they come from the OS and may not be
/// valid UTF-8.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Run(PathBuf),
    Check(PathBuf),
    Script(PathBuf),
}

/// Parses the arguments after the program name. Hand-written on purpose (no `clap`, §14).
fn parse_args(args: &[OsString]) -> Result<Command, String> {
    let Some(first) = args.first() else {
        return Err("missing command".to_owned());
    };
    let Some(first) = first.to_str() else {
        return Err(format!("unknown command {first:?}"));
    };
    let (make, what): (fn(PathBuf) -> Command, &str) = match first {
        "-h" | "--help" | "help" => return expect_no_more(args, Command::Help),
        "-V" | "--version" | "version" => return expect_no_more(args, Command::Version),
        "run" => (Command::Run, "<game_dir>"),
        "check" => (Command::Check, "<game_dir>"),
        "script" => (Command::Script, "<file.murka>"),
        other => return Err(format!("unknown command '{other}'")),
    };
    match &args[1..] {
        [path] => Ok(make(PathBuf::from(path))),
        [] => Err(format!("'{first}' needs {what}")),
        [_, extra, ..] => Err(format!("unexpected argument {extra:?}")),
    }
}

fn expect_no_more(args: &[OsString], command: Command) -> Result<Command, String> {
    match args.get(1) {
        None => Ok(command),
        Some(extra) => Err(format!("unexpected argument {extra:?}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_args(&args) {
        Ok(Command::Help) => {
            println!("murka {VERSION}\n\n{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("murka {VERSION}");
            ExitCode::SUCCESS
        }
        Ok(Command::Run(_) | Command::Check(_) | Command::Script(_)) => {
            eprintln!("murka: not implemented yet");
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("murka: {message}\n\n{USAGE}");
            // 2 is the conventional exit code for command-line usage errors.
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse_args(&args)
    }

    #[test]
    fn parses_subcommands_with_paths() {
        assert_eq!(parse(&["run", "game"]), Ok(Command::Run("game".into())));
        assert_eq!(parse(&["check", "g"]), Ok(Command::Check("g".into())));
        assert_eq!(
            parse(&["script", "a.murka"]),
            Ok(Command::Script("a.murka".into()))
        );
    }

    #[test]
    fn parses_help_and_version() {
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
        assert_eq!(parse(&["-h"]), Ok(Command::Help));
        assert_eq!(parse(&["--version"]), Ok(Command::Version));
        assert_eq!(parse(&["-V"]), Ok(Command::Version));
    }

    #[test]
    fn rejects_bad_command_lines() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["fly"]).is_err());
        assert!(parse(&["run"]).is_err());
        assert!(parse(&["run", "a", "b"]).is_err());
        assert!(parse(&["--version", "x"]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_non_utf8_paths() {
        use std::os::unix::ffi::OsStringExt;
        let dir = OsString::from_vec(vec![b'g', 0xff]);
        let args = vec![OsString::from("run"), dir.clone()];
        assert_eq!(parse_args(&args), Ok(Command::Run(PathBuf::from(dir))));
    }

    #[test]
    fn platform_crates_share_workspace_version() {
        assert_eq!(murka_runtime::VERSION, VERSION);
        assert_eq!(murka_core::VERSION, VERSION);
        assert_eq!(murka_audio::VERSION, VERSION);
    }
}
