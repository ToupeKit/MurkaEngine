//! `murka`, the desktop runner: runs games in a window (`run`), checks projects (`check`) and
//! runs standalone MurkaPL files (`script`). See `docs/ARCHITECTURE.md` §14.
//!
//! `script` works; `run` and `check` are not implemented yet.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use murka_lang::{SourceLoader, StdinInput, Vm, VmConfig, render_diagnostics};

// Keeps the dependency edges of ARCHITECTURE.md §4.2 in place until real code uses them.
use murka_audio as _;
use murka_core as _;
use murka_runtime as _;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Script timeout of desktop runs (docs/ARCHITECTURE.md §6.4, docs/murkapl.md §21.6).
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(5);

const USAGE: &str = "\
Usage:
  murka run <game_dir>         run a game in a window
  murka check <game_dir>       compile all scripts and parse all scenes
  murka script [--no-timeout] <file.murka>
                               run a standalone MurkaPL file (5 s script timeout
                               unless --no-timeout)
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
    Script { path: PathBuf, timeout: bool },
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
        "script" => return parse_script_args(&args[1..]),
        other => return Err(format!("unknown command '{other}'")),
    };
    match &args[1..] {
        [path] => Ok(make(PathBuf::from(path))),
        [] => Err(format!("'{first}' needs {what}")),
        [_, extra, ..] => Err(format!("unexpected argument {extra:?}")),
    }
}

/// `script [--no-timeout] <file>` (the flag may also come after the file).
fn parse_script_args(args: &[OsString]) -> Result<Command, String> {
    let mut path = None;
    let mut timeout = true;
    for arg in args {
        if arg.to_str() == Some("--no-timeout") {
            timeout = false;
        } else if arg.to_str().is_some_and(|a| a.starts_with("--")) {
            return Err(format!("unknown option {arg:?}"));
        } else if path.is_none() {
            path = Some(PathBuf::from(arg));
        } else {
            return Err(format!("unexpected argument {arg:?}"));
        }
    }
    match path {
        Some(path) => Ok(Command::Script { path, timeout }),
        None => Err("'script' needs <file.murka>".to_owned()),
    }
}

fn expect_no_more(args: &[OsString], command: Command) -> Result<Command, String> {
    match args.get(1) {
        None => Ok(command),
        Some(extra) => Err(format!("unexpected argument {extra:?}")),
    }
}

/// Reads module sources from the file system. Paths are used as given (relative to the
/// current directory), so diagnostics show the path the user typed.
struct FileLoader {
    max_bytes: u64,
}

impl SourceLoader for FileLoader {
    fn load(&mut self, path: &str) -> Result<String, String> {
        // Check the size first so a huge file is never read into memory.
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        if size > self.max_bytes {
            return Err(format!(
                "source file is too large ({size} bytes; the limit is {})",
                self.max_bytes
            ));
        }
        std::fs::read_to_string(path).map_err(|e| e.to_string())
    }
}

/// `murka script <file>`: runs a standalone MurkaPL file with only the core library. Output of
/// `print` goes to stdout, `input()` reads stdin, warnings, diagnostics and runtime errors go
/// to stderr (exit code 1 on errors). The top-level code may run for at most
/// [`SCRIPT_TIMEOUT`] unless `timeout` is false.
fn run_script(path: &Path, timeout: bool) -> ExitCode {
    let Some(path) = path.to_str() else {
        eprintln!("murka: script path is not valid UTF-8: {path:?}");
        return ExitCode::FAILURE;
    };
    let config = VmConfig {
        script_timeout: timeout.then_some(SCRIPT_TIMEOUT),
        ..VmConfig::default()
    };
    let mut vm: Vm<()> = Vm::new(config);
    vm.set_loader(Box::new(FileLoader {
        max_bytes: u64::try_from(config.max_source_bytes).unwrap_or(u64::MAX),
    }));
    vm.set_input(Box::new(StdinInput));
    let result = vm.load_module(&mut (), path);
    // Warnings come from compilation, so they are shown before any runtime error.
    eprint!("{}", render_diagnostics(&vm.take_warnings(), vm.sources()));
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprint!("{}", error.render(vm.sources()));
            ExitCode::FAILURE
        }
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
        Ok(Command::Script { path, timeout }) => run_script(&path, timeout),
        Ok(Command::Run(_) | Command::Check(_)) => {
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
            Ok(Command::Script {
                path: "a.murka".into(),
                timeout: true
            })
        );
    }

    #[test]
    fn script_timeout_flag() {
        let off = Ok(Command::Script {
            path: "a.murka".into(),
            timeout: false,
        });
        assert_eq!(parse(&["script", "--no-timeout", "a.murka"]), off);
        assert_eq!(parse(&["script", "a.murka", "--no-timeout"]), off);
        assert!(parse(&["script", "--no-timeout"]).is_err());
        assert!(parse(&["script", "--fast", "a.murka"]).is_err());
        assert!(parse(&["script", "a.murka", "b.murka"]).is_err());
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
