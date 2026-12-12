//! `murka`, the desktop runner: runs games in a window (`run`), checks projects (`check`),
//! runs standalone MurkaPL files (`script`) and builds and checks game APKs (`export`,
//! `keygen`, `apk-check`: [`export`]). See `docs/ARCHITECTURE.md` §14.
//!
//! `script` works (with imports, relative to a project root), `check` checks a project,
//! `run` opens a window ([`window`]), `run --headless` runs a game without a window or GL,
//! and `run --screenshot` renders offscreen ([`gpu`]) and writes a PNG; `--input FILE`
//! plays scripted touches and keys ([`input_file`]).

mod audio;
mod collision;
mod export;
mod gpu;
mod host;
mod input_file;
mod scene;
mod window;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use murka_core::{DirVfs, Game, GameConfig, check_project};
use murka_i18n::t;
use murka_lang::{
    FiberId, FiberOwner, FiberResult, MurkaError, SourceLoader, StdinInput, StdoutSink, Vm,
    VmConfig, render_diagnostics,
};

// Keeps the dependency edge of ARCHITECTURE.md §4.2 in place until real code uses it.
use murka_render as _;
use murka_runtime::Player;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Script timeout of desktop runs (docs/ARCHITECTURE.md §6.4, docs/murkapl.md §21.6).
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(5);

/// The shortest `wait` of `murka script`: one frame at 60 Hz, as in a game, where waiting
/// code wakes up at the next frame at the earliest (so `while true do wait() end` does not
/// spin).
const FRAME: Duration = Duration::from_nanos(16_666_667);

/// Exit code of `--screenshot` when no OpenGL context can be made (tests skip on it).
pub(crate) const EXIT_NO_GL: u8 = 3;

const USAGE: &str = "\
Usage:
  murka run [--gles] [--size WxH] [--no-vsync] [--frames N] [--no-timeout]
            [--continue-on-error] [--save-dir DIR] [--input FILE]
            [--simulate-context-loss FRAME] [--debug-physics] <game_dir>
                               run a game in a window (OpenGL 3.3 core, or OpenGL ES
                               3.0 with --gles); the window has the design size
                               fitted to the monitor unless --size; Esc or closing
                               the window quits; --frames N quits after N frames;
                               the left mouse button is a finger (Ctrl adds a second
                               one mirrored around the center), Backspace is Back,
                               arrows/space/enter/letters/digits are keys, F9
                               simulates a lost GL context, F2 shows or hides the
                               physics outlines
  murka run --screenshot OUT.png [--frames N] [--dt S] [--gles] [--size WxH] ...
            <game_dir>
                               run N frames (default 60) of S seconds offscreen (no
                               window or display needed) and write the last frame
                               as a PNG of the design size (or --size); exit code 3
                               when no OpenGL is available
  murka run --headless [--frames N] [--dt S] [--snapshot] [--no-timeout]
            [--continue-on-error] [--save-dir DIR] <game_dir>
                               run a game without a window or GL for N frames
                               (default 60) of S seconds (default 1/60;
                               S must be more than 0, and a frame
                               longer than 0.1 s counts as 0.1 s, as in the
                               engine's frame loop); print shows on stdout, errors
                               on stderr; --snapshot prints the last frame's
                               DrawList; saves stay in memory unless --save-dir
  --save-dir DIR               where save.data keeps the save file; a window run
                               uses $XDG_DATA_HOME/murkaengine/saves/<package>/
                               (~/.local/share/...) without it
  --input FILE                 (any run) scripted touches and keys, one per line:
                               '<frame> down|move|up|tap X Y [FINGER]',
                               '<frame> cancel', '<frame> key NAME'; frames count
                               from 1, X Y are screen game coordinates (origin at the
                               center, y up)
  --debug-physics              (any run) draw the outline of every physics body over
                               the game (also in --snapshot and --screenshot)
  --simulate-context-loss FRAME
                               (window or --screenshot) after frame FRAME is drawn,
                               act as if the GL context was lost: the renderer is
                               rebuilt and every texture (glyph atlas too) is uploaded
                               again, as on Android; F9 does the same in the window
  murka check <game_dir>       compile all scripts and parse all scenes
  murka script [--no-timeout] [--root <dir>] <file.murka>
                               run a MurkaPL file with only the core library (5 s
                               script timeout unless --no-timeout); imports are
                               found next to the importing file, then in the project
                               root (--root, default: the file's folder); with --root,
                               every script in the root is indexed (globals and classes
                               of files that are not imported); wait(seconds)
                               really sleeps
  murka export [--aab] [--package ID] [--keystore FILE [--alias NAME]]
               [--abi arm64-v8a|armeabi-v7a|both] [--template APK|KIT] [--libs APK|DIR]
               [--out FILE] <game_dir>
                               check the game, then build a signed Android APK of it
                               (no JDK or Android SDK tools needed) into
                               <game_dir>/export/<name>-<version>[-debug].apk (or
                               --out); the package name is `package` of
                               project.mproj unless --package (like
                               com.yourname.catgame); --abi: the engine builds to
                               ship (default both); --template: the player template
                               (default: android/player's template build, made once
                               with Gradle when missing); --libs: an APK holding
                               lib/<abi>/libmurka.so (like the editor's) or a folder
                               with <abi>/libmurka.so (default: player-core's
                               cargo-ndk output); without --keystore the APK is
                               signed with the default test key
                               (~/.android/debug.keystore, or one MurkaEngine makes),
                               with it by your key (passwords are asked, or read
                               from MURKA_KEYSTORE_PASSWORD / MURKA_KEY_PASSWORD;
                               --alias: the key's name if the keystore has several);
                               --aab: an Android App Bundle for Google Play instead
                               (<name>-<version>[-debug].aab, JAR-signed with your
                               upload key; --template is then the AAB kit, default
                               android/player's aabKit build, made once with Gradle)
  murka keygen [--alias NAME] [--name TEXT] <file.p12>
                               make a PKCS#12 keystore with one RSA 2048 signing key
                               (alias 'game', valid 10000 days, password asked twice
                               or MURKA_KEYSTORE_PASSWORD); back it up and never
                               share it
  murka apk-check [--template] <file.apk>
                               show an APK's package, version, label, ABIs, check the
                               alignment of every entry and its v2/v3 signature; with
                               --template check a player template instead (unsigned,
                               no libraries, no game, icon layers present); exit code
                               1 on any problem
  murka aab-check [--kit] <file.aab>
                               show an app bundle's package, version, label, ABIs,
                               check its entries, game index and JAR signature; with
                               --kit check an AAB kit instead (unsigned, no
                               libraries, no game); exit code 1 on any problem
  murka scene [--op OP [--write]] [--uses NAME] <game_dir> <Scene>
                               print the scene editor's reading of a scene (its
                               script's create lines) as JSON; --op runs an edit
                               written in the data syntax ({op: \"set\", index: 0,
                               name: \"Cat\", props: {x: 10}}) and prints the new
                               texts (--write also writes them); --uses lists
                               where the scripts use an object name
  murka scene --screenshot OUT.png [--view CX,CY,S] [--size WxH] <game_dir> <Scene>
                               draw the scene editor's preview offscreen (view
                               center CX,CY in game pixels, S screen pixels per
                               game pixel; default: the start camera)
  murka collision <game_dir> <file.mcol>
                               print the collision editor's reading of a collision
                               file as JSON (shapes, convex pieces, problems); exit
                               code 1 when a game could not use it
  murka collision --trace <picture> [--detail N] [--write <file.mcol>] <game_dir>
                               trace the outline of a picture's opaque pixels (detail
                               0..100, default 50) and print the .mcol text, or write
                               it to a project path
  murka --version              print the version
  murka --help                 print this help
  --lang en|ru|uk              (any command) the language of the engine's messages
                               (errors, hints); default English, or the MURKA_LANG
                               setting; an exported game keeps it";

/// A parsed command line. Paths stay `PathBuf` because they come from the OS and may not be
/// valid UTF-8.
#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Run(RunOptions),
    Check(PathBuf),
    Script {
        path: PathBuf,
        timeout: bool,
        root: Option<PathBuf>,
    },
    Export(export::ExportOptions),
    Keygen(export::KeygenOptions),
    ApkCheck(export::ApkCheckOptions),
    AabCheck(export::AabCheckOptions),
    Scene(scene::SceneOptions),
    Collision(collision::CollisionOptions),
}

/// `murka run` options.
#[derive(Debug, PartialEq)]
struct RunOptions {
    dir: PathBuf,
    headless: bool,
    /// `None`: 60 for `--headless` and `--screenshot`, until closed for a window.
    frames: Option<u64>,
    /// `--screenshot OUT.png`.
    screenshot: Option<PathBuf>,
    gles: bool,
    /// `--size WxH` in real pixels.
    size: Option<(u32, u32)>,
    vsync: bool,
    dt: f64,
    snapshot: bool,
    timeout: bool,
    continue_on_error: bool,
    save_dir: Option<PathBuf>,
    /// `--input FILE`: scripted touches and keys.
    input: Option<PathBuf>,
    /// `--simulate-context-loss FRAME`: after that frame is drawn, the GL context counts as
    /// lost and the renderer is rebuilt (`docs/ARCHITECTURE.md` §7.5).
    context_loss: Option<u64>,
    /// `--debug-physics`: outlines of the physics bodies.
    debug_physics: bool,
}

/// `run [options] <game_dir>` (options may come in any order).
fn parse_run_args(args: &[OsString]) -> Result<Command, String> {
    let mut o = RunOptions {
        dir: PathBuf::new(),
        headless: false,
        frames: None,
        screenshot: None,
        gles: false,
        size: None,
        vsync: true,
        dt: 1.0 / 60.0,
        snapshot: false,
        timeout: true,
        continue_on_error: false,
        save_dir: None,
        input: None,
        context_loss: None,
        debug_physics: false,
    };
    let mut dir = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| {
            args.next()
                .and_then(|v| v.to_str())
                .map(str::to_owned)
                .ok_or_else(|| t!(CliArgNeedsValue, name = name))
        };
        match arg.to_str() {
            Some("--headless") => o.headless = true,
            Some("--gles") => o.gles = true,
            Some("--no-vsync") => o.vsync = false,
            Some("--screenshot") => {
                let path = args.next().ok_or_else(|| t!(CliArgScreenshotNeedsFile))?;
                o.screenshot = Some(PathBuf::from(path));
            }
            Some("--size") => {
                let v = value("--size")?;
                o.size = Some(parse_size(&v).ok_or_else(|| t!(CliArgBadSize, got = &v))?);
            }
            Some("--snapshot") => o.snapshot = true,
            Some("--debug-physics") => o.debug_physics = true,
            Some("--no-timeout") => o.timeout = false,
            Some("--continue-on-error") => o.continue_on_error = true,
            Some("--frames") => {
                let v = value("--frames")?;
                o.frames = Some(v.parse().map_err(|_| t!(CliArgBadFrames, got = &v))?);
            }
            Some("-h" | "--help") => return Ok(Command::Help),
            Some(flag @ ("--dt" | "--fixed-dt")) => {
                let v = value(flag)?;
                let dt = v
                    .parse::<f64>()
                    .ok()
                    .filter(|d| d.is_finite())
                    .ok_or_else(|| t!(CliArgBadSeconds, flag = flag, got = &v))?;
                if dt <= 0.0 {
                    return Err(t!(CliArgSecondsPositive, flag = flag, got = &v));
                }
                o.dt = dt;
            }
            Some("--input") => {
                let file = args.next().ok_or_else(|| t!(CliArgInputNeedsFile))?;
                o.input = Some(PathBuf::from(file));
            }
            Some("--simulate-context-loss") => {
                let v = value("--simulate-context-loss")?;
                o.context_loss = Some(
                    v.parse()
                        .ok()
                        .filter(|&n: &u64| n >= 1)
                        .ok_or_else(|| t!(CliArgBadFrameNumber, got = &v))?,
                );
            }
            Some("--save-dir") => {
                let dir = args.next().ok_or_else(|| t!(CliArgSaveDirNeedsDir))?;
                o.save_dir = Some(PathBuf::from(dir));
            }
            Some(a) if a.starts_with("--") => {
                return Err(t!(CliArgUnknownOption, arg = format!("{arg:?}")));
            }
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => return Err(t!(CliArgUnexpected, arg = format!("{arg:?}"))),
        }
    }
    o.dir = dir.ok_or_else(|| t!(CliArgRunNeedsDir))?;
    if o.headless && o.screenshot.is_some() {
        return Err(t!(CliArgHeadlessScreenshot));
    }
    if o.headless && o.context_loss.is_some() {
        return Err(t!(CliArgHeadlessContextLoss));
    }
    Ok(Command::Run(o))
}

/// `720x1280` → (720, 1280); both at least 1 and at most 16384.
pub(crate) fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?);
    let ok = |v: u32| (1..=16_384).contains(&v);
    (ok(w) && ok(h)).then_some((w, h))
}

/// Parses the arguments after the program name. Hand-written on purpose (no `clap`, §14).
fn parse_args(args: &[OsString]) -> Result<Command, String> {
    let Some(first) = args.first() else {
        return Err(t!(CliArgMissingCommand));
    };
    let Some(first) = first.to_str() else {
        return Err(t!(CliArgUnknownCommand, command = format!("{first:?}")));
    };
    let (make, what): (fn(PathBuf) -> Command, &str) = match first {
        "-h" | "--help" | "help" => return expect_no_more(args, Command::Help),
        "-V" | "--version" | "version" => return expect_no_more(args, Command::Version),
        "run" => return parse_run_args(&args[1..]),
        "check" => (Command::Check, "<game_dir>"),
        "script" => return parse_script_args(&args[1..]),
        "export" => return export::parse_export_args(&args[1..]).map(Command::Export),
        "keygen" => return export::parse_keygen_args(&args[1..]).map(Command::Keygen),
        "apk-check" => return export::parse_apk_check_args(&args[1..]).map(Command::ApkCheck),
        "aab-check" => return export::parse_aab_check_args(&args[1..]).map(Command::AabCheck),
        "scene" => return scene::parse_scene_args(&args[1..]).map(Command::Scene),
        "collision" => {
            return collision::parse_collision_args(&args[1..]).map(Command::Collision);
        }
        other => return Err(t!(CliArgUnknownCommand, command = format!("'{other}'"))),
    };
    match &args[1..] {
        [path] => Ok(make(PathBuf::from(path))),
        [] => Err(t!(CliArgCommandNeeds, command = first, what = what)),
        [_, extra, ..] => Err(t!(CliArgUnexpected, arg = format!("{extra:?}"))),
    }
}

/// `script [--no-timeout] [--root <dir>] <file>` (the flags may also come after the file).
fn parse_script_args(args: &[OsString]) -> Result<Command, String> {
    let mut path = None;
    let mut timeout = true;
    let mut root = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg.to_str() == Some("--no-timeout") {
            timeout = false;
        } else if arg.to_str() == Some("--root") {
            let dir = args.next().ok_or_else(|| t!(CliArgRootNeedsDir))?;
            if root.replace(PathBuf::from(dir)).is_some() {
                return Err(t!(CliArgRootTwice));
            }
        } else if arg.to_str().is_some_and(|a| a.starts_with("--")) {
            return Err(t!(CliArgUnknownOption, arg = format!("{arg:?}")));
        } else if path.is_none() {
            path = Some(PathBuf::from(arg));
        } else {
            return Err(t!(CliArgUnexpected, arg = format!("{arg:?}")));
        }
    }
    match path {
        Some(path) => Ok(Command::Script {
            path,
            timeout,
            root,
        }),
        None => Err(t!(CliArgScriptNeedsFile)),
    }
}

fn expect_no_more(args: &[OsString], command: Command) -> Result<Command, String> {
    match args.get(1) {
        None => Ok(command),
        Some(extra) => Err(t!(CliArgUnexpected, arg = format!("{extra:?}"))),
    }
}

/// Reads module sources from a project folder. The VM asks for project-relative paths
/// (`scripts/enemy.murka`, already normalized); diagnostics show them joined to the root as
/// the user typed it. A file whose real path (after following symbolic links) is outside the
/// project folder is refused.
struct DirLoader {
    root: PathBuf,
    max_bytes: u64,
    /// The root is a project (given with `--root`): `list` returns its source files for the
    /// project index. A single file without `--root` is not a project, so other files of its
    /// folder do not change what it means.
    project: bool,
}

/// Limits of the project listing, so a mistaken root (a home folder) stays cheap.
const MAX_LISTED_FILES: usize = 10_000;
const MAX_LIST_DEPTH: usize = 32;

impl DirLoader {
    fn file(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// Adds the `.murka`/`.mpl` files under `dir` (project-relative `prefix`) to `out`.
    /// Hidden entries and symbolic links to folders are skipped; names that are not UTF-8
    /// cannot be module paths and are skipped too.
    fn list_dir(&self, dir: &Path, prefix: &str, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if out.len() >= MAX_LISTED_FILES {
                return;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if kind.is_dir() {
                if depth < MAX_LIST_DEPTH {
                    self.list_dir(&entry.path(), &path, depth + 1, out);
                }
            } else if (kind.is_file() || kind.is_symlink())
                && (name.ends_with(".murka") || name.ends_with(".mpl"))
            {
                // Not FIFOs, sockets or devices: listed files are read when the project is
                // compiled.
                out.push(path);
            }
        }
    }
}

impl SourceLoader for DirLoader {
    fn load(&mut self, path: &str) -> Result<String, String> {
        let file = self.file(path);
        let real = file.canonicalize().map_err(|e| e.to_string())?;
        // The root is empty for a file in the working directory.
        let root = if self.root.as_os_str().is_empty() {
            Path::new(".")
        } else {
            self.root.as_path()
        };
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        if !real.starts_with(&root) {
            return Err(t!(
                CliScriptOutsideProject,
                path = real.display().to_string()
            ));
        }
        // Check the size first so a huge file is never read into memory.
        let meta = std::fs::metadata(&file).map_err(|e| e.to_string())?;
        // Only regular files: a FIFO or device named `x.murka` reports size 0 and would block
        // the read (or never end) instead of failing.
        if !meta.is_file() {
            return Err(t!(CliScriptNotAFile, path = real.display().to_string()));
        }
        let size = meta.len();
        if size > self.max_bytes {
            return Err(t!(CliScriptTooLarge, size = size, limit = self.max_bytes));
        }
        std::fs::read_to_string(&file).map_err(|e| e.to_string())
    }

    fn exists(&mut self, path: &str) -> bool {
        self.file(path).is_file()
    }

    fn display_name(&self, path: &str) -> String {
        self.file(path).to_string_lossy().into_owned()
    }

    fn list(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if self.project {
            let root = if self.root.as_os_str().is_empty() {
                Path::new(".")
            } else {
                self.root.as_path()
            };
            self.list_dir(root, "", 0, &mut out);
        }
        out
    }
}

/// The project root and the entry file's project-relative path (`/`-separated, UTF-8).
/// Without `root`, the root is the file's folder.
fn project_entry(path: &Path, root: Option<&Path>) -> Result<(PathBuf, String), String> {
    let (root, relative) = match root {
        None => {
            let name = path
                .file_name()
                .ok_or_else(|| t!(CliScriptNotAFile, path = path.display().to_string()))?;
            let parent = path.parent().unwrap_or(Path::new("")).to_path_buf();
            (parent, PathBuf::from(name))
        }
        Some(root) => {
            let canonical = |p: &Path| {
                p.canonicalize()
                    .map_err(|e| format!("{}: {e}", p.display()))
            };
            let file = canonical(path)?;
            let relative = file
                .strip_prefix(canonical(root)?)
                .map_err(|_| {
                    t!(
                        CliScriptNotInside,
                        path = path.display().to_string(),
                        root = root.display().to_string()
                    )
                })?
                .to_path_buf();
            (root.to_path_buf(), relative)
        }
    };
    let mut parts = Vec::new();
    for part in relative.components() {
        let part = part
            .as_os_str()
            .to_str()
            .ok_or_else(|| t!(CliScriptNotUtf8, path = relative.display().to_string()))?;
        parts.push(part);
    }
    Ok((root, parts.join("/")))
}

/// `murka script <file>`: runs a MurkaPL file (and the modules it imports) with only the core
/// library. Output of `print` goes to stdout, `input()` reads stdin, warnings, diagnostics
/// and runtime errors go to stderr (exit code 1 on errors). The top-level code runs on a
/// fiber, so `wait(seconds)` works (it sleeps); it may run for at most [`SCRIPT_TIMEOUT`]
/// between two waits unless `timeout` is false.
fn run_script(path: &Path, timeout: bool, root: Option<&Path>) -> ExitCode {
    let (root_dir, entry) = match project_entry(path, root) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("murka: {message}");
            return ExitCode::FAILURE;
        }
    };
    let config = VmConfig {
        script_timeout: timeout.then_some(SCRIPT_TIMEOUT),
        ..VmConfig::default()
    };
    let mut vm: Vm<()> = Vm::new(config);
    let loader = DirLoader {
        root: root_dir,
        max_bytes: u64::try_from(config.max_source_bytes).unwrap_or(u64::MAX),
        project: root.is_some(),
    };
    let entry_name = loader.display_name(&entry);
    vm.set_loader(Box::new(loader));
    vm.set_input(Box::new(StdinInput));
    let result = vm.spawn_module(&entry, FiberOwner::default());
    // Warnings come from compilation, so they are shown before the script runs.
    eprint!("{}", render_diagnostics(&vm.take_warnings(), vm.sources()));
    let result = result.and_then(|(_, fiber)| run_fiber(&mut vm, fiber, &mut std::thread::sleep));
    match result {
        Ok(_) => ExitCode::SUCCESS,
        // A load error of the entry file names it as the user typed it.
        Err(MurkaError::Load { message, .. }) => {
            eprintln!("{entry_name}: error: {message}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprint!("{}", error.render(vm.sources()));
            ExitCode::FAILURE
        }
    }
}

/// Resumes the script's fiber until it ends, calling `sleep` for every `wait` (at least one
/// [`FRAME`]).
fn run_fiber(
    vm: &mut Vm<()>,
    fiber: FiberId,
    sleep: &mut impl FnMut(Duration),
) -> Result<(), MurkaError> {
    loop {
        match vm.resume(&mut (), fiber) {
            FiberResult::Finished(_) | FiberResult::Cancelled => return Ok(()),
            FiberResult::Failed(error) => return Err(MurkaError::Runtime(error)),
            FiberResult::Suspended(request) => {
                // What the script printed shows before it sleeps.
                vm.flush_output();
                vm.collect_garbage_if_needed();
                // A wait too long for a `Duration` sleeps "forever".
                let time = Duration::try_from_secs_f64(request.seconds).unwrap_or(Duration::MAX);
                sleep(time.max(FRAME));
            }
        }
    }
}

/// Reads `--input FILE` (an empty script without the option); prints why it cannot.
fn read_input_script(o: &RunOptions) -> Option<input_file::InputScript> {
    let Some(path) = &o.input else {
        return Some(input_file::InputScript::default());
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("murka: {}: {e}", path.display());
            return None;
        }
    };
    match input_file::InputScript::parse(&text) {
        Ok(script) => Some(script),
        Err(e) => {
            eprintln!("murka: {}: {e}", path.display());
            None
        }
    }
}

/// Prints the game's log lines (errors and warnings) to stderr.
fn print_log(game: &mut Game) {
    for line in game.take_log() {
        eprint!("{line}");
    }
}

fn game_config(o: &RunOptions) -> GameConfig {
    GameConfig {
        stop_on_error: !o.continue_on_error,
        script_timeout: o.timeout.then_some(SCRIPT_TIMEOUT),
        save_dir: o.save_dir.clone(),
        physics_debug: o.debug_physics,
        ..GameConfig::default()
    }
}

/// `$XDG_DATA_HOME/murkaengine/saves/<package>/` (`~/.local/share/...` without it), where
/// window runs keep their saves. `None` (saves in memory) without a home directory. The
/// folder name is [`save_folder_name`], so the path never leaves the saves folder.
fn default_save_dir(package: &str, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let base = match var("XDG_DATA_HOME").filter(|v| Path::new(v).is_absolute()) {
        Some(data) => PathBuf::from(data),
        None => PathBuf::from(var("HOME").filter(|h| !h.is_empty())?)
            .join(".local")
            .join("share"),
    };
    Some(
        base.join("murkaengine")
            .join("saves")
            .join(save_folder_name(package)),
    )
}

/// The save folder of a package: a plain package (`com.example.cat`: ASCII letters, digits,
/// `.`, `_`, `-`, not starting with `.`) is used as is; any other (`игра`, `a/b`, `..`) keeps its safe characters
/// and gets a hash of the whole name (`a_b-1f2e...`), so different packages never share
/// saves and the name is the same in every run. An empty package is `default`.
fn save_folder_name(package: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if package.is_empty() {
        return "default".to_owned();
    }
    if !package.starts_with('.') && package.chars().all(safe) {
        return package.to_owned();
    }
    let kept: String = package
        .chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect();
    // No leading dots (no hidden folder, never `..`); a short readable part.
    let kept: String = kept.trim_start_matches('.').chars().take(40).collect();
    let kept = if kept.is_empty() { "package" } else { &kept };
    format!("{kept}-{:016x}", fnv1a64(package.as_bytes()))
}

/// 64-bit FNV-1a: a hash that never changes between runs, platforms or Rust versions.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn open_vfs(dir: &Path) -> Option<DirVfs> {
    match DirVfs::new(dir) {
        Ok(vfs) => Some(vfs),
        Err(e) => {
            eprintln!("murka: {}: {e}", dir.display());
            None
        }
    }
}

/// Prints the player's log lines (errors and warnings) to stderr.
fn print_player_log(player: &mut Player) {
    for line in player.take_log() {
        eprint!("{line}");
    }
}

/// Opens a game for a window or a screenshot; prints why it could not. Nothing runs until
/// [`start_player`]: the surface size must be known first, so the scene script and
/// `ready()` see the real `screen.width`/`height`.
fn open_player(o: &RunOptions) -> Option<Player> {
    let vfs = open_vfs(&o.dir)?;
    let mut player = match Player::open(Box::new(vfs), game_config(o)) {
        Ok(player) => player,
        Err(e) => {
            eprint!("{}", e.render());
            return None;
        }
    };
    player.game_mut().set_output(Box::new(StdoutSink));
    player.set_device(host::desktop_device());
    Some(player)
}

/// Starts the main scene; prints why it could not.
pub(crate) fn start_player(player: &mut Player) -> bool {
    let started = player.start();
    print_player_log(player);
    match started {
        Ok(()) => true,
        // Script errors were printed with the log.
        Err(murka_core::GameError::Script(_)) => false,
        Err(e) => {
            eprint!("{}", e.render());
            false
        }
    }
}

/// `murka run`: a window, a screenshot, or a headless run.
fn run_game(o: &RunOptions) -> ExitCode {
    if o.headless {
        return run_headless(o);
    }
    if let Some(out) = &o.screenshot {
        return run_screenshot(o, out);
    }
    let Some(input) = read_input_script(o) else {
        return ExitCode::FAILURE;
    };
    // The window starts the game once its surface exists.
    let Some(mut player) = open_player(o) else {
        return ExitCode::FAILURE;
    };
    // A game played in a window keeps its saves between runs (`ARCHITECTURE.md` §12).
    if o.save_dir.is_none() {
        let package = player.game().world().manifest().package.clone();
        let dir = default_save_dir(&package, |k: &str| std::env::var_os(k));
        player.game_mut().set_save_dir(dir);
    }
    // Sound only in a window: `--headless` and `--screenshot` keep the null output.
    let _audio = audio::start(&mut player);
    window::run(
        player,
        window::WindowOptions {
            api: gl_api(o),
            size: o.size,
            vsync: o.vsync,
            frames: o.frames,
            input,
            context_loss: o.context_loss,
        },
    )
}

fn gl_api(o: &RunOptions) -> gpu::GlApi {
    if o.gles {
        gpu::GlApi::Gles30
    } else {
        gpu::GlApi::Gl33
    }
}

/// `murka run --screenshot OUT.png`: runs N frames of a fixed `dt` offscreen, renders the
/// last one and writes it as a PNG. Exit code 1 on script errors (the picture is still
/// written, showing the last frame), [`EXIT_NO_GL`] when there is no OpenGL.
fn run_screenshot(o: &RunOptions, out: &Path) -> ExitCode {
    let Some(input) = read_input_script(o) else {
        return ExitCode::FAILURE;
    };
    let Some(mut player) = open_player(o) else {
        return ExitCode::FAILURE;
    };
    let [dw, dh] = player.design_size();
    let (width, height) = o.size.unwrap_or((dw, dh));
    player.surface_changed(width, height);
    if !start_player(&mut player) {
        return ExitCode::FAILURE;
    }
    let api = gl_api(o);
    let offscreen = match gpu::Offscreen::new(api, width, height) {
        Ok(offscreen) => offscreen,
        Err(e) => {
            eprintln!(
                "murka: {}",
                t!(CliRunNoGl, api = api.name(), error = e.to_string())
            );
            return ExitCode::from(EXIT_NO_GL);
        }
    };
    if let Err(e) = player.surface_created(offscreen.gl()) {
        eprintln!("murka: {}", t!(CliRunRendererSetup, error = e.to_string()));
        return ExitCode::from(EXIT_NO_GL);
    }
    player.surface_changed(offscreen.width, offscreen.height);
    let mut failed = false;
    for frame in 1..=o.frames.unwrap_or(60) {
        if player.exit_requested() {
            break;
        }
        input.apply(frame, player.game_mut());
        let result = player.update(o.dt);
        print_player_log(&mut player);
        if let Err(e) = result {
            if !matches!(e, murka_core::GameError::Script(_)) {
                eprint!("{}", e.render());
            }
            failed = true;
            break;
        }
        if o.context_loss == Some(frame) {
            // Drawn first, so every texture is on the GPU when the context is "lost".
            player.render();
            if let Err(e) = player.simulate_context_loss(offscreen.gl()) {
                eprintln!(
                    "murka: {}",
                    t!(CliRunRendererSetupAgain, error = e.to_string())
                );
                return ExitCode::FAILURE;
            }
            eprintln!("murka: {}", t!(CliRunContextLoss, frame = frame));
            print_player_log(&mut player);
        }
    }
    failed |= player.game().error_count() > 0;
    player.render();
    print_player_log(&mut player);
    let pixels = player.read_pixels().unwrap_or_default();
    player.shutdown();
    drop(offscreen);
    if let Err(e) = write_png(out, width, height, &pixels) {
        eprintln!(
            "murka: {}",
            t!(
                CliRunCannotWrite,
                path = out.display().to_string(),
                error = e
            )
        );
        return ExitCode::FAILURE;
    }
    if let Err(message) = player.game_mut().flush_saves() {
        eprintln!("murka: {message}");
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The path of project file `rel` under `root` for writing (`murka scene --write`,
/// `murka collision --write`): the file, or for a new one its nearest existing folder, must
/// resolve inside the project, so a link in a project from someone else cannot redirect the
/// write to a file elsewhere (`scenes/main.mscn` → `~/.bashrc`).
pub(crate) fn project_file_for_write(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let outside = || t!(CoreVfsOutsideProject, path = rel);
    let real_root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let file = root.join(rel);
    let existing = file
        .ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .ok_or_else(outside)?;
    // A dangling link fails here too: its target is unknown.
    let real = existing.canonicalize().map_err(|_| outside())?;
    if !real.starts_with(&real_root) {
        return Err(outside());
    }
    Ok(file)
}

/// Writes RGBA8 rows (from the top) as a PNG file.
pub(crate) fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> Result<(), String> {
    if pixels.len() != (width as usize) * (height as usize) * 4 {
        return Err(t!(CliRunNoPicture));
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(pixels).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())
}

/// `murka run --headless`: runs the game for a number of frames without a window, GL or
/// audio. Exit code 1 when a script error happened (`ARCHITECTURE.md` §14).
fn run_headless(o: &RunOptions) -> ExitCode {
    let Some(input) = read_input_script(o) else {
        return ExitCode::FAILURE;
    };
    let Some(vfs) = open_vfs(&o.dir) else {
        return ExitCode::FAILURE;
    };
    let mut game = match Game::open(Box::new(vfs), game_config(o)) {
        Ok(game) => game,
        Err(e) => {
            eprint!("{}", e.render());
            return ExitCode::FAILURE;
        }
    };
    game.set_output(Box::new(StdoutSink));
    game.engine.world.device = host::desktop_device();
    let mut stopped = game.start().err();
    print_log(&mut game);
    let mut frames = 0;
    let limit = o.frames.unwrap_or(60);
    while stopped.is_none() && frames < limit && !game.exit_requested() {
        frames += 1;
        input.apply(frames, &mut game);
        stopped = game.frame(o.dt).err();
        print_log(&mut game);
    }
    if let Err(message) = game.flush_saves() {
        eprintln!("murka: {message}");
    }
    let failed = match &stopped {
        // Script errors were printed with the log.
        Some(murka_core::GameError::Script(_)) => true,
        Some(other) => {
            eprint!("{}", other.render());
            true
        }
        None => game.error_count() > 0,
    };
    if o.snapshot {
        println!("{}", t!(CliRunSnapshotTitle, frames = frames));
        print!("{}", game.snapshot());
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `murka check`: diagnostics on stderr, a summary on stdout, exit code 1 on errors.
fn check_game(dir: &Path) -> ExitCode {
    if check_game_ok(dir) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The checks of `murka check` (also run by `murka export`): `false` on errors.
pub(crate) fn check_game_ok(dir: &Path) -> bool {
    let vfs = match DirVfs::new(dir) {
        Ok(vfs) => vfs,
        Err(e) => {
            eprintln!("murka: {}: {e}", dir.display());
            return false;
        }
    };
    let report = check_project(Box::new(vfs));
    eprint!("{}", report.text);
    println!(
        "{}",
        t!(
            CliCheckSummary,
            dir = dir.display().to_string(),
            scripts = report.scripts,
            scenes = report.scenes,
            errors = report.errors,
            warnings = report.warnings
        )
    );
    report.errors == 0
}

/// Takes the global `--lang CODE` / `--lang=CODE` out of `args` (it may stand anywhere);
/// without it the `MURKA_LANG` setting decides, else English (docs/m15.1.md §10.2, answer
/// 100a).
fn take_lang(args: &mut Vec<OsString>, env: Option<OsString>) -> Result<murka_i18n::Lang, String> {
    let parse = |code: &OsString, from: &str| {
        code.to_str()
            .and_then(murka_i18n::Lang::from_code)
            .ok_or_else(|| {
                t!(
                    CliArgUnknownLanguage,
                    from = from,
                    code = format!("{code:?}")
                )
            })
    };
    let mut chosen = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].to_str().unwrap_or("");
        if arg == "--lang" {
            let Some(code) = args.get(i + 1).cloned() else {
                return Err(t!(CliArgLangNeedsCode));
            };
            chosen = Some(parse(&code, "--lang")?);
            args.drain(i..i + 2);
        } else if let Some(code) = arg.strip_prefix("--lang=") {
            chosen = Some(parse(&OsString::from(code), "--lang")?);
            args.remove(i);
        } else {
            i += 1;
        }
    }
    match (chosen, env) {
        (Some(lang), _) => Ok(lang),
        (None, Some(code)) if !code.is_empty() => parse(&code, "MURKA_LANG"),
        (None, _) => Ok(murka_i18n::Lang::En),
    }
}

fn main() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match take_lang(&mut args, std::env::var_os("MURKA_LANG")) {
        Ok(lang) => murka_i18n::set_lang(lang),
        Err(message) => {
            eprintln!("murka: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    match parse_args(&args) {
        Ok(Command::Help) => {
            println!("murka {VERSION}\n\n{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("murka {VERSION}");
            ExitCode::SUCCESS
        }
        Ok(Command::Script {
            path,
            timeout,
            root,
        }) => run_script(&path, timeout, root.as_deref()),
        Ok(Command::Run(options)) => run_game(&options),
        Ok(Command::Check(dir)) => check_game(&dir),
        Ok(Command::Export(options)) => export::export(&options),
        Ok(Command::Keygen(options)) => export::keygen(&options),
        Ok(Command::ApkCheck(options)) => export::apk_check(&options),
        Ok(Command::AabCheck(options)) => export::aab_check(&options),
        Ok(Command::Scene(options)) => scene::run_scene(&options),
        Ok(Command::Collision(options)) => collision::run_collision(&options),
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
    fn the_language_option_is_taken_out_anywhere() {
        use murka_i18n::Lang;
        let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        let mut args = os(&["run", "--lang", "ru", "--headless", "game"]);
        assert_eq!(take_lang(&mut args, None), Ok(Lang::Ru));
        assert_eq!(args, os(&["run", "--headless", "game"]));
        let mut args = os(&["check", "game", "--lang=uk"]);
        assert_eq!(take_lang(&mut args, Some("ru".into())), Ok(Lang::Uk));
        assert_eq!(args, os(&["check", "game"]));
        // MURKA_LANG without the option; English without both.
        let mut args = os(&["check", "game"]);
        assert_eq!(take_lang(&mut args, Some("uk_UA".into())), Ok(Lang::Uk));
        assert_eq!(take_lang(&mut args, Some("".into())), Ok(Lang::En));
        assert_eq!(take_lang(&mut args, None), Ok(Lang::En));
        assert!(take_lang(&mut os(&["check", "--lang", "de", "g"]), None).is_err());
        assert!(take_lang(&mut os(&["check", "g", "--lang"]), None).is_err());
        assert!(take_lang(&mut os(&["check", "g"]), Some("fr".into())).is_err());
    }

    #[test]
    fn parses_subcommands_with_paths() {
        let Ok(Command::Run(o)) = parse(&["run", "--headless", "game", "--frames", "3"]) else {
            panic!("run");
        };
        assert_eq!(
            (o.dir.as_path(), o.headless, o.frames),
            (Path::new("game"), true, Some(3))
        );
        let Ok(Command::Run(o)) = parse(&[
            "run",
            "--dt",
            "0.5",
            "--snapshot",
            "--no-timeout",
            "--continue-on-error",
            "--save-dir",
            "s",
            "g",
        ]) else {
            panic!("run");
        };
        assert!(!o.headless && o.snapshot && !o.timeout && o.continue_on_error);
        assert!(!o.debug_physics);
        assert_eq!((o.dt, o.save_dir), (0.5, Some(PathBuf::from("s"))));
        let Ok(Command::Run(o)) = parse(&["run", "--debug-physics", "--headless", "g"]) else {
            panic!("run --debug-physics");
        };
        assert!(o.debug_physics && o.headless);
        assert!(game_config(&o).physics_debug);
        assert!(parse(&["run", "g", "--frames", "x"]).is_err());
        assert!(parse(&["run", "g", "--dt", "-1"]).is_err());
        assert!(parse(&["run", "g", "--dt", "0"]).is_err());
        assert_eq!(parse(&["run", "--help"]), Ok(Command::Help));
        assert_eq!(parse(&["run", "--headless", "-h", "g"]), Ok(Command::Help));
        assert!(parse(&["run", "g", "--fast"]).is_err());
        assert_eq!(parse(&["check", "g"]), Ok(Command::Check("g".into())));
        assert_eq!(
            parse(&["script", "a.murka"]),
            Ok(Command::Script {
                path: "a.murka".into(),
                timeout: true,
                root: None,
            })
        );
    }

    #[test]
    fn parses_window_and_screenshot_options() {
        let Ok(Command::Run(o)) = parse(&[
            "run",
            "--gles",
            "--size",
            "320x200",
            "--no-vsync",
            "--screenshot",
            "out.png",
            "g",
        ]) else {
            panic!("run");
        };
        assert!(o.gles && !o.vsync && !o.headless);
        assert_eq!(o.size, Some((320, 200)));
        assert_eq!(o.screenshot, Some(PathBuf::from("out.png")));
        assert_eq!(o.frames, None);
        assert!(parse(&["run", "--size", "0x10", "g"]).is_err());
        assert!(parse(&["run", "--size", "big", "g"]).is_err());
        assert!(parse(&["run", "--screenshot"]).is_err());
        assert!(parse(&["run", "--headless", "--screenshot", "a.png", "g"]).is_err());
        let Ok(Command::Run(o)) = parse(&["run", "--headless", "--input", "taps.txt", "g"]) else {
            panic!("run");
        };
        assert_eq!(o.input, Some(PathBuf::from("taps.txt")));
        assert!(parse(&["run", "g", "--input"]).is_err());
        let Ok(Command::Run(o)) = parse(&[
            "run",
            "--simulate-context-loss",
            "5",
            "--screenshot",
            "a.png",
            "g",
        ]) else {
            panic!("run");
        };
        assert_eq!(o.context_loss, Some(5));
        assert!(parse(&["run", "--simulate-context-loss", "0", "g"]).is_err());
        assert!(parse(&["run", "--simulate-context-loss", "x", "g"]).is_err());
        assert!(parse(&["run", "--headless", "--simulate-context-loss", "1", "g"]).is_err());
        assert_eq!(parse_size("720X1280"), Some((720, 1280)));
        assert_eq!(parse_size("16385x1"), None);
    }

    #[test]
    fn writes_png_files() {
        let path = std::env::temp_dir().join(format!("murka-cli-png-{}.png", std::process::id()));
        write_png(&path, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(buf, vec![255, 0, 0, 255, 0, 0, 255, 128]);
        assert!(write_png(Path::new("x.png"), 2, 2, &[]).is_err());
    }

    #[test]
    fn script_timeout_flag() {
        let off = Ok(Command::Script {
            path: "a.murka".into(),
            timeout: false,
            root: None,
        });
        assert_eq!(parse(&["script", "--no-timeout", "a.murka"]), off);
        assert_eq!(parse(&["script", "a.murka", "--no-timeout"]), off);
        assert!(parse(&["script", "--no-timeout"]).is_err());
        assert!(parse(&["script", "--fast", "a.murka"]).is_err());
        assert!(parse(&["script", "a.murka", "b.murka"]).is_err());
        assert_eq!(
            parse(&["script", "--root", "proj", "proj/a.murka", "--no-timeout"]),
            Ok(Command::Script {
                path: "proj/a.murka".into(),
                timeout: false,
                root: Some("proj".into()),
            })
        );
        assert!(parse(&["script", "a.murka", "--root"]).is_err());
        assert!(parse(&["script", "--root", "a", "--root", "b", "x.murka"]).is_err());
    }

    #[test]
    fn project_entry_defaults_to_the_files_folder() {
        assert_eq!(
            project_entry(Path::new("games/demo/main.murka"), None),
            Ok((PathBuf::from("games/demo"), "main.murka".to_owned()))
        );
        assert_eq!(
            project_entry(Path::new("main.murka"), None),
            Ok((PathBuf::from(""), "main.murka".to_owned()))
        );
        let loader = DirLoader {
            root: PathBuf::from("games/demo"),
            max_bytes: 10,
            project: false,
        };
        assert_eq!(loader.display_name("a/b.murka"), "games/demo/a/b.murka");
    }

    #[cfg(unix)]
    #[test]
    fn fifos_named_like_scripts_are_neither_listed_nor_read() {
        let dir = std::env::temp_dir().join(format!("murka-cli-fifo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.murka"), "print(1)").unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(dir.join("pipe.murka"))
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            std::fs::remove_dir_all(&dir).unwrap();
            eprintln!("SKIPPED: mkfifo not available");
            return;
        }
        let mut loader = DirLoader {
            root: dir.clone(),
            max_bytes: 1 << 20,
            project: true,
        };
        let listed = loader.list();
        // Would block forever before the fix.
        let read = loader.load("pipe.murka");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(listed, vec!["main.murka"]);
        assert!(read.unwrap_err().contains("not a file"));
    }

    #[cfg(unix)]
    #[test]
    fn project_writes_do_not_follow_links_out_of_the_project() {
        let base =
            std::env::temp_dir().join(format!("murka-cli-write-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("game");
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let victim = base.join("victim.txt");
        std::fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, dir.join("scenes/main.mscn")).unwrap();
        std::os::unix::fs::symlink(&base, dir.join("out")).unwrap();
        std::os::unix::fs::symlink(base.join("nothing"), dir.join("dangling.mscn")).unwrap();
        std::fs::write(dir.join("scenes/ok.mscn"), "").unwrap();
        std::os::unix::fs::symlink("ok.mscn", dir.join("scenes/inner.mscn")).unwrap();

        let to_victim = project_file_for_write(&dir, "scenes/main.mscn");
        let through_folder = project_file_for_write(&dir, "out/new/x.mcol");
        let dangling = project_file_for_write(&dir, "dangling.mscn");
        let existing = project_file_for_write(&dir, "scenes/ok.mscn");
        let new_file = project_file_for_write(&dir, "collisions/new.mcol");
        let inner_link = project_file_for_write(&dir, "scenes/inner.mscn");
        std::fs::remove_dir_all(&base).unwrap();

        for e in [to_victim, through_folder, dangling] {
            assert!(e.unwrap_err().contains("outside the project"));
        }
        assert_eq!(existing, Ok(dir.join("scenes/ok.mscn")));
        assert_eq!(new_file, Ok(dir.join("collisions/new.mcol")));
        assert_eq!(inner_link, Ok(dir.join("scenes/inner.mscn")));
    }

    #[test]
    fn project_entry_with_a_root_folder() {
        let dir = std::env::temp_dir().join(format!("murka-cli-test-{}", std::process::id()));
        let sub = dir.join("scripts");
        std::fs::create_dir_all(&sub).unwrap();
        let file = sub.join("main.murka");
        std::fs::write(&file, "print(1)").unwrap();
        let found = project_entry(&file, Some(&dir));
        let outside = project_entry(&file, Some(&sub.join("nope")));
        std::fs::write(sub.join("b.mpl"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join(".hidden/x.murka"), "").unwrap();
        let mut loader = DirLoader {
            root: dir.clone(),
            max_bytes: 4,
            project: true,
        };
        let exists = loader.exists("scripts/main.murka");
        let too_large = loader.load("scripts/main.murka");
        let listed = loader.list();
        loader.project = false;
        let single = loader.list();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Ok((dir.clone(), "scripts/main.murka".to_owned())));
        assert!(outside.is_err());
        assert!(exists);
        assert_eq!(listed, vec!["scripts/b.mpl", "scripts/main.murka"]);
        assert!(single.is_empty());
        assert!(
            too_large
                .unwrap_err()
                .starts_with("source file is too large")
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
        assert!(parse(&["run", "--headless"]).is_err());
        assert!(parse(&["--version", "x"]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_non_utf8_paths() {
        use std::os::unix::ffi::OsStringExt;
        let dir = OsString::from_vec(vec![b'g', 0xff]);
        let args = vec![OsString::from("check"), dir.clone()];
        assert_eq!(parse_args(&args), Ok(Command::Check(PathBuf::from(dir))));
    }

    #[test]
    fn platform_crates_share_workspace_version() {
        assert_eq!(murka_runtime::VERSION, VERSION);
        assert_eq!(murka_core::VERSION, VERSION);
        assert_eq!(murka_audio::VERSION, VERSION);
    }

    #[test]
    fn script_waits_sleep() {
        let mut vm: Vm<()> = Vm::new(VmConfig::default());
        let out = murka_lang::BufferSink::new();
        vm.set_output(Box::new(out.clone()));
        let (_, fiber) = vm
            .spawn_source(
                "main.murka",
                "print(1)\nwait(0.5)\nprint(2)\nwait\nwait(1e300)\nprint(3)\n",
                FiberOwner::default(),
            )
            .unwrap();
        let mut slept = Vec::new();
        run_fiber(&mut vm, fiber, &mut |d| slept.push(d)).unwrap();
        assert_eq!(
            slept,
            vec![Duration::from_millis(500), FRAME, Duration::MAX]
        );
        assert_eq!(out.contents(), "1\n2\n3\n");

        let (_, fiber) = vm
            .spawn_source("bad.murka", "wait(1)\nx = nil + 1\n", FiberOwner::default())
            .unwrap();
        match run_fiber(&mut vm, fiber, &mut |_| {}) {
            Err(MurkaError::Runtime(e)) => assert_eq!(e.trace[0].loc.line, 2),
            other => panic!("expected a runtime error, got {other:?}"),
        }
    }

    #[test]
    fn window_saves_go_to_the_data_folder_of_the_package() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(name, _)| *name == k)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let home = env(&[("HOME", "/home/u")]);
        assert_eq!(
            default_save_dir("com.example.cat", home),
            Some(PathBuf::from(
                "/home/u/.local/share/murkaengine/saves/com.example.cat"
            ))
        );
        let xdg = env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(
            default_save_dir("a.b", xdg),
            Some(PathBuf::from("/data/murkaengine/saves/a.b"))
        );
        // A relative XDG_DATA_HOME is ignored (the XDG rule); odd packages stay inside.
        let relative = env(&[("HOME", "/h"), ("XDG_DATA_HOME", "rel")]);
        assert_eq!(
            default_save_dir("../../etc", relative),
            Some(PathBuf::from(format!(
                "/h/.local/share/murkaengine/saves/{}",
                save_folder_name("../../etc")
            )))
        );
        assert_eq!(default_save_dir("", env(&[])), None);
    }

    #[test]
    fn save_folders_are_safe_stable_and_distinct() {
        assert_eq!(save_folder_name("com.example.cat"), "com.example.cat");
        assert_eq!(save_folder_name(""), "default");
        // FNV-1a of the whole name: the same in every run and on every platform.
        assert_eq!(save_folder_name("a"), "a");
        assert_eq!(
            save_folder_name("ä"),
            format!("_-{:016x}", fnv1a64("ä".as_bytes()))
        );
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        let odd = [
            "игра",
            "игра2",
            "кот",
            "日本",
            "😀",
            "a b",
            "a/b",
            "a\\b",
            "a:b",
            "..",
            ".",
            "...",
            "../../etc",
            "/etc",
            "a/../..",
            "com.пример.кот",
            "com.example.кот",
            "\0",
            "\n",
            ".hidden",
            "-",
            "a_b",
        ];
        let mut seen = std::collections::HashSet::new();
        for package in odd {
            let name = save_folder_name(package);
            assert_eq!(name, save_folder_name(package), "{package:?}");
            assert!(seen.insert(name.clone()), "{package:?} shares {name}");
            assert!(
                !name.is_empty() && !name.starts_with('.'),
                "{package:?}: {name}"
            );
            assert!(name.len() <= 64, "{package:?}: {name}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
                "{package:?}: {name}"
            );
            // One plain path component inside the saves folder.
            let path = Path::new("/saves").join(&name);
            assert_eq!(path.parent(), Some(Path::new("/saves")), "{package:?}");
            assert_eq!(path.components().count(), 3, "{package:?}: {name}");
        }
        assert!(save_folder_name("игра").starts_with("_"));
        assert!(save_folder_name("com.example.кот").starts_with("com.example.___-"));
    }
}
