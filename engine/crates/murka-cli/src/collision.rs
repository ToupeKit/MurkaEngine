//! `murka collision`: the collision editor's reading of a `.mcol` file and the tracing of a
//! picture from the command line (`docs/collision-editor.md` §8), for debugging and tests.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use murka_core::DirVfs;
use murka_core::collision::json::{TraceHandle, doc_json};
use murka_core::collision::mcol::write_mcol;
use murka_core::collision::trace::DEFAULT_DETAIL;
use murka_core::vfs::{ResPath, Vfs};

/// `murka collision` options.
#[derive(Debug, PartialEq)]
pub(crate) struct CollisionOptions {
    pub dir: PathBuf,
    /// The `.mcol` file to read, or with `--trace` the picture to trace (project paths).
    pub file: String,
    /// `--trace`: `file` is a picture; print (or write) the traced `.mcol`.
    pub trace: bool,
    /// `--detail N` (0..100) of the trace.
    pub detail: u8,
    /// `--write PATH`: write the traced `.mcol` to this project path.
    pub write: Option<String>,
}

fn utf8(arg: &OsString, what: &str) -> Result<String, String> {
    arg.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{what} must be UTF-8 text"))
}

/// `collision <dir> <file.mcol>` or `collision <dir> --trace <picture> [--detail N]
/// [--write <file.mcol>]` (flags in any order).
pub(crate) fn parse_collision_args(args: &[OsString]) -> Result<CollisionOptions, String> {
    let mut dir = None;
    let mut file = None;
    let mut trace = None;
    let mut detail = None;
    let mut write = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--trace") => {
                let v = args.next().ok_or("'--trace' needs a picture path")?;
                if trace.replace(utf8(v, "the picture path")?).is_some() {
                    return Err("'--trace' is given twice".to_owned());
                }
            }
            Some("--detail") => {
                let v = args
                    .next()
                    .ok_or("'--detail' needs a number from 0 to 100")?;
                let n = v
                    .to_str()
                    .and_then(|t| t.parse::<u8>().ok())
                    .filter(|n| *n <= 100)
                    .ok_or_else(|| format!("'--detail' needs a number from 0 to 100, got {v:?}"))?;
                detail = Some(n);
            }
            Some("--write") => {
                let v = args.next().ok_or("'--write' needs a .mcol path")?;
                write = Some(utf8(v, "the --write path")?);
            }
            Some(a) if a.starts_with("--") => return Err(format!("unknown option {arg:?}")),
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ if file.is_none() && trace.is_none() => file = Some(utf8(arg, "the file path")?),
            _ => return Err(format!("unexpected argument {arg:?}")),
        }
    }
    let dir = dir.ok_or("'collision' needs <game_dir> and <file.mcol> (or --trace <picture>)")?;
    let (file, is_trace) = match (file, trace) {
        (Some(_), Some(_)) => {
            return Err("give either a .mcol file or --trace <picture>, not both".to_owned());
        }
        (Some(f), None) => (f, false),
        (None, Some(p)) => (p, true),
        (None, None) => return Err("'collision' needs <file.mcol> or --trace <picture>".to_owned()),
    };
    if !is_trace && (detail.is_some() || write.is_some()) {
        return Err("'--detail' and '--write' go with --trace".to_owned());
    }
    Ok(CollisionOptions {
        dir,
        file,
        trace: is_trace,
        detail: detail.unwrap_or(DEFAULT_DETAIL),
        write,
    })
}

pub(crate) fn run_collision(o: &CollisionOptions) -> ExitCode {
    match collision(o) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("murka: {message}");
            ExitCode::FAILURE
        }
    }
}

fn collision(o: &CollisionOptions) -> Result<ExitCode, String> {
    let vfs = DirVfs::new(&o.dir).map_err(|e| format!("cannot open {}: {e}", o.dir.display()))?;
    let path = ResPath::new(&o.file).map_err(|e| format!("'{}': {e}", o.file))?;
    if !o.trace {
        let text = vfs
            .read_to_string(&path)
            .map_err(|e| format!("cannot read '{path}': {e}"))?;
        let json = doc_json(&vfs, &text);
        println!("{json}");
        // Exit code 1 when the file cannot be used by a game.
        let broken =
            json.starts_with("{\"status\":\"parseError\"") || json.contains("\"error\":true");
        return Ok(if broken {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        });
    }
    let handle = TraceHandle::open(&vfs, &path)?;
    let text = write_mcol(&handle.to_doc(Some(path.clone()), o.detail));
    match &o.write {
        None => print!("{text}"),
        Some(target) => {
            let target_path = ResPath::new(target).map_err(|e| format!("'{target}': {e}"))?;
            if !target.to_ascii_lowercase().ends_with(".mcol") {
                return Err(format!("'--write' needs a .mcol path, got '{target}'"));
            }
            let file = crate::project_file_for_write(&o.dir, target_path.as_str())?;
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            std::fs::write(&file, text)
                .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
            println!("wrote {target}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<CollisionOptions, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse_collision_args(&args)
    }

    #[test]
    fn arguments() {
        let o = parse(&["g", "collisions/cat.mcol"]).unwrap();
        assert_eq!(
            (o.file.as_str(), o.trace, o.detail),
            ("collisions/cat.mcol", false, 50)
        );
        let o = parse(&[
            "--trace", "cat.png", "g", "--detail", "80", "--write", "c.mcol",
        ])
        .unwrap();
        assert_eq!(o.dir, PathBuf::from("g"));
        assert_eq!((o.file.as_str(), o.trace, o.detail), ("cat.png", true, 80));
        assert_eq!(o.write.as_deref(), Some("c.mcol"));
        assert!(parse(&["g"]).is_err());
        assert!(parse(&["g", "a.mcol", "--detail", "5"]).is_err());
        assert!(parse(&["g", "--trace", "a.png", "--detail", "101"]).is_err());
        assert!(parse(&["g", "a.mcol", "--trace", "a.png"]).is_err());
        assert!(parse(&["g", "a.mcol", "b.mcol"]).is_err());
    }
}
