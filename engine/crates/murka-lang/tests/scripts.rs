//! Data-driven MurkaPL script tests (`docs/ARCHITECTURE.md` §16).
//!
//! Every `.murka` and `.mpl` file under `tests/scripts/` (recursively) is one test. It runs
//! twice: with the normal collector settings and in GC stress mode (a collection at every
//! safe point after any allocation). Expectations are written as comments in the script:
//!
//! - `# expect: <text>`: the next line printed by the script. All `expect` lines, in file
//!   order, must match the printed output exactly (trailing spaces ignored). A script with
//!   no `expect` lines must print nothing.
//! - `# expect-error: [<line>:] <message>`: a compile error (lexer, parser or compiler) with
//!   exactly this message on this line. Without `<line>:` the line of the comment itself is
//!   meant. When a file has `expect-error` lines, compilation must fail with exactly that set
//!   of errors and nothing runs.
//! - `# expect-runtime-error: [<line>:] <message>`: the script must stop with this runtime
//!   error, raised at this line (the innermost frame of the trace). Output printed before the
//!   error is still checked against the `expect` lines.
//! - `# input: <text>`: one line of scripted input for `input()`. All `input` lines, in file
//!   order, form the input; after the last one `input()` returns `nil` (end of input). The
//!   text after `# input:` and one space is taken as is (including trailing spaces). The
//!   prompt that `input()` prints has no newline, so it starts the next output line
//!   (`# expect: name? hello`).
//!
//! **Multi-file projects**: a directory whose name ends in `.project` is one test. Every
//! `.murka`/`.mpl` file inside it (recursively) is put into an in-memory loader under its
//! path relative to that directory (the project root), and the entry file `main.murka` (or
//! `main.mpl`) is loaded. Expectations are read from the entry file only; `expect-error` and
//! `expect-runtime-error` may name another file of the project before the line:
//! `# expect-error: enemy.murka:3: message`. Without a file name they mean the entry file.
//!
//! **Fibers and `wait`** (`docs/murkapl.md` §21.4): the entry file's top-level code runs on a
//! fiber with a virtual clock of 60 frames per second, so `wait(seconds)` resolves at once.
//! `wait(s)` wakes the fiber after `max(1, ceil(s * 60))` frames; fibers that wake in the
//! same frame run in the order they were scheduled. The test host adds these natives:
//! `spawn(f, args...)` and `spawnOwned(owner, f, args...)` start `f` on a new fiber in the
//! current frame (after the running one) and return a handle (an int); `cancel(handle)` and
//! `cancelOwner(owner)` cancel fibers; `frame()` is the current frame number, `now()` the
//! time in seconds, `fiberCount()` the number of live fibers. The test runs until no fiber
//! is left; an uncaught error in any fiber ends it like an error of the entry file.
//!
//! Run one test only with `MURKA_SCRIPT=<substring> cargo test -p murka-lang --test scripts`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use murka_lang::{
    BufferSink, FiberId, FiberOwner, FiberResult, GcConfig, LineInput, MemoryLoader, MurkaError,
    RuntimeError, Value, Vm, VmConfig,
};

/// Virtual frames per second of the test scheduler.
const FPS: f64 = 60.0;
/// A test that is still running after this many virtual frames (about 4.6 hours) fails.
const MAX_FRAMES: u64 = 1_000_000;

/// The test host: a scheduler with a virtual clock.
#[derive(Default)]
struct Sched {
    frame: u64,
    /// (wake-up frame, order, fiber).
    queue: Vec<(u64, u64, FiberId)>,
    order: u64,
    /// Fibers by script handle.
    handles: Vec<FiberId>,
}

impl Sched {
    fn schedule(&mut self, fiber: FiberId, frame: u64) {
        self.order += 1;
        self.queue.push((frame, self.order, fiber));
    }

    fn next(&mut self) -> Option<(u64, FiberId)> {
        let i = (0..self.queue.len()).min_by_key(|&i| (self.queue[i].0, self.queue[i].1))?;
        let (frame, _, fiber) = self.queue.swap_remove(i);
        Some((frame, fiber))
    }
}

/// Frames until a fiber that waits `seconds` wakes up (at least the next frame).
fn wait_frames(seconds: f64) -> u64 {
    // The small bias keeps `0.1 * 60` (6.000000000000001) at 6 frames.
    ((seconds * FPS - 1e-9).ceil() as u64).max(1)
}

fn int_arg(vm: &Vm<Sched>, func: &str, v: Value) -> Result<i64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(i),
        _ => Err(RuntimeError::new(format!(
            "{func}() expects an int, got {}",
            vm.type_name(v)
        ))),
    }
}

fn spawn_fiber(
    vm: &mut Vm<Sched>,
    host: &mut Sched,
    owner: u64,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let fiber = vm.spawn_call(args[0], &args[1..], FiberOwner(owner));
    host.schedule(fiber, host.frame);
    host.handles.push(fiber);
    Ok(Value::Int(host.handles.len() as i64 - 1))
}

fn native_spawn(
    vm: &mut Vm<Sched>,
    host: &mut Sched,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    spawn_fiber(vm, host, 0, args)
}

fn native_spawn_owned(
    vm: &mut Vm<Sched>,
    host: &mut Sched,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let owner = int_arg(vm, "spawnOwned", args[0])?;
    spawn_fiber(vm, host, owner as u64, &args[1..])
}

fn native_cancel(
    vm: &mut Vm<Sched>,
    host: &mut Sched,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let handle = int_arg(vm, "cancel", args[0])?;
    let fiber = usize::try_from(handle)
        .ok()
        .and_then(|h| host.handles.get(h).copied())
        .ok_or_else(|| RuntimeError::new("cancel(): unknown fiber handle"))?;
    Ok(Value::Bool(vm.cancel_fiber(fiber)))
}

fn native_cancel_owner(
    vm: &mut Vm<Sched>,
    _: &mut Sched,
    args: &[Value],
) -> Result<Value, RuntimeError> {
    let owner = int_arg(vm, "cancelOwner", args[0])?;
    Ok(Value::Int(
        vm.cancel_fibers_of(FiberOwner(owner as u64)) as i64
    ))
}

fn native_frame(_: &mut Vm<Sched>, host: &mut Sched, _: &[Value]) -> Result<Value, RuntimeError> {
    Ok(Value::Int(host.frame as i64))
}

fn native_now(_: &mut Vm<Sched>, host: &mut Sched, _: &[Value]) -> Result<Value, RuntimeError> {
    Ok(Value::Float(host.frame as f64 / FPS))
}

fn native_fiber_count(
    vm: &mut Vm<Sched>,
    _: &mut Sched,
    _: &[Value],
) -> Result<Value, RuntimeError> {
    Ok(Value::Int(vm.fiber_count() as i64))
}

/// Runs the entry module on a fiber, and every fiber it spawns, until none is left.
fn run_fibers(vm: &mut Vm<Sched>, host: &mut Sched, entry: &str) -> Result<(), MurkaError> {
    let (_, main) = vm.spawn_module(entry, FiberOwner(0))?;
    host.schedule(main, 0);
    while let Some((frame, fiber)) = host.next() {
        host.frame = host.frame.max(frame);
        if host.frame > MAX_FRAMES {
            return Err(MurkaError::Load {
                path: entry.to_owned(),
                message: format!("still running after {MAX_FRAMES} virtual frames"),
            });
        }
        // A fiber cancelled while it waited is skipped.
        if !vm.fiber_exists(fiber) {
            continue;
        }
        match vm.resume(host, fiber) {
            FiberResult::Finished(_) | FiberResult::Cancelled => {}
            FiberResult::Suspended(request) => {
                host.schedule(fiber, host.frame + wait_frames(request.seconds));
            }
            FiberResult::Failed(error) => return Err(MurkaError::Runtime(error)),
        }
        vm.collect_garbage_if_needed();
    }
    Ok(())
}

/// Where an expected error is: a file of the project (`None`: the entry file) and a line.
type Place = (Option<String>, u32);

#[derive(Debug, Default)]
struct Expectations {
    output: Vec<String>,
    /// (place, message).
    compile_errors: Vec<(Place, String)>,
    runtime_error: Option<(Place, String)>,
    input: Vec<String>,
}

/// Splits `"12: message"` or `"file.murka:12: message"` into an explicit place and the
/// message; otherwise the place is `default_line` of the entry file.
fn line_and_message(rest: &str, default_line: u32) -> (Place, String) {
    let rest = rest.trim_start();
    let line_prefix = |text: &str| -> Option<(u32, String)> {
        let (head, tail) = text.split_once(':')?;
        if head.is_empty() || !head.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        Some((head.parse().ok()?, tail.trim().to_owned()))
    };
    if let Some((line, message)) = line_prefix(rest) {
        return ((None, line), message);
    }
    if let Some((file, tail)) = rest.split_once(':') {
        let is_file = (file.ends_with(".murka") || file.ends_with(".mpl")) && !file.contains(' ');
        if is_file {
            if let Some((line, message)) = line_prefix(tail) {
                return ((Some(file.to_owned()), line), message);
            }
        }
    }
    ((None, default_line), rest.trim().to_owned())
}

fn parse_expectations(text: &str) -> Expectations {
    let mut exp = Expectations::default();
    for (i, line) in text.lines().enumerate() {
        let line_no = (i + 1) as u32;
        if let Some(pos) = line.find("# input:") {
            let rest = &line[pos + "# input:".len()..];
            exp.input
                .push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
        } else if let Some(pos) = line.find("# expect-runtime-error:") {
            let rest = &line[pos + "# expect-runtime-error:".len()..];
            exp.runtime_error = Some(line_and_message(rest, line_no));
        } else if let Some(pos) = line.find("# expect-error:") {
            let rest = &line[pos + "# expect-error:".len()..];
            exp.compile_errors.push(line_and_message(rest, line_no));
        } else if let Some(pos) = line.find("# expect:") {
            let rest = &line[pos + "# expect:".len()..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            exp.output.push(rest.trim_end().to_owned());
        }
    }
    exp
}

fn is_source(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("murka" | "mpl")
    )
}

/// Collects single-file tests and `.project` directories.
fn collect_scripts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_project = path.extension().and_then(|e| e.to_str()) == Some("project");
        if path.is_dir() && is_project {
            out.push(path);
        } else if path.is_dir() {
            collect_scripts(&path, out);
        } else if is_source(&path) {
            out.push(path);
        }
    }
}

/// The source files of a project directory, by path relative to it.
fn project_files(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            project_files(root, &path, out);
        } else if is_source(&path) {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            out.push((name, text));
        }
    }
}

/// One test: the files for the loader and the entry file's path among them.
struct TestCase {
    files: Vec<(String, String)>,
    entry: String,
}

impl TestCase {
    fn entry_text(&self) -> &str {
        self.files
            .iter()
            .find(|(n, _)| *n == self.entry)
            .map_or("", |(_, t)| t.as_str())
    }
}

/// Runs one test and returns a description of every mismatch.
fn run_script(case: &TestCase, exp: &Expectations, stress: bool) -> Vec<String> {
    let name = case.entry.as_str();
    let mut problems = Vec::new();
    let mut vm: Vm<Sched> = Vm::new(VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    });
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    vm.set_input(Box::new(LineInput::new(exp.input.iter().cloned())));
    let mut loader = MemoryLoader::new();
    for (path, text) in &case.files {
        loader.insert(path.as_str(), text.as_str());
    }
    vm.set_loader(Box::new(loader));
    vm.register_native("spawn", 1, None, native_spawn);
    vm.register_native("spawnOwned", 2, None, native_spawn_owned);
    vm.register_native("cancel", 1, Some(1), native_cancel);
    vm.register_native("cancelOwner", 1, Some(1), native_cancel_owner);
    vm.register_native("frame", 0, Some(0), native_frame);
    vm.register_native("now", 0, Some(0), native_now);
    vm.register_native("fiberCount", 0, Some(0), native_fiber_count);

    let mut host = Sched::default();
    let result = run_fibers(&mut vm, &mut host, name);
    // Any script that started running allocated its module, so stress mode must have
    // collected at least once; otherwise the stress run tested nothing.
    let started = !matches!(
        result,
        Err(MurkaError::Compile(_)) | Err(MurkaError::Load { .. })
    );
    if stress && started && vm.heap_stats().collections == 0 {
        problems.push("GC stress mode ran no collection".to_owned());
    }
    let printed: Vec<String> = out
        .contents()
        .lines()
        .map(|l| l.trim_end().to_owned())
        .collect();
    // Rendering must work for every error (and is shown on failure).
    let rendered = match &result {
        Ok(_) => String::new(),
        Err(e) => e.render(vm.sources()),
    };

    // Places name the entry file as `None`.
    let place = |source, line: u32| -> Place {
        let file = vm.sources().name(source);
        ((file != name).then(|| file.to_owned()), line)
    };
    if !exp.compile_errors.is_empty() {
        match &result {
            Err(MurkaError::Compile(diags)) => {
                let mut got: Vec<(Place, String)> = diags
                    .iter()
                    .map(|d| (place(d.loc.source, d.loc.line), d.message.clone()))
                    .collect();
                got.sort();
                let mut expected = exp.compile_errors.clone();
                expected.sort();
                if got != expected {
                    problems.push(format!(
                        "compile errors differ\n  expected: {:?}\n  got:      {got:?}",
                        exp.compile_errors
                    ));
                }
            }
            other => problems.push(format!("expected compile errors, got {other:?}")),
        }
        if !printed.is_empty() {
            problems.push(format!(
                "printed output although compilation failed: {printed:?}"
            ));
        }
        return problems;
    }

    match (&exp.runtime_error, &result) {
        (None, Ok(_)) => {}
        (None, Err(_)) => problems.push(format!("unexpected error:\n{rendered}")),
        (Some((at, message)), Err(MurkaError::Runtime(e))) => {
            let got_at = e
                .trace
                .first()
                .map_or((None, 0), |t| place(t.loc.source, t.loc.line));
            if &e.message != message || got_at != *at {
                problems.push(format!(
                    "runtime error differs\n  expected: {at:?}: {message}\n  got:      \
                     {got_at:?}: {}\n{rendered}",
                    e.message
                ));
            }
        }
        (Some((at, message)), other) => problems.push(format!(
            "expected runtime error at {at:?}: {message}\n  got: {other:?}\n{rendered}"
        )),
    }
    if printed != exp.output {
        let mut diff = String::new();
        for i in 0..printed.len().max(exp.output.len()) {
            let e = exp.output.get(i).map_or("<none>", String::as_str);
            let g = printed.get(i).map_or("<none>", String::as_str);
            let mark = if e == g { " " } else { "!" };
            let _ = writeln!(diff, "  {mark} {:3}  expected {e:?}  got {g:?}", i + 1);
        }
        problems.push(format!("output differs:\n{diff}"));
    }
    problems
}

#[test]
fn script_suite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripts");
    let mut files = Vec::new();
    collect_scripts(&root, &mut files);
    files.sort();
    let filter = std::env::var("MURKA_SCRIPT").ok();
    assert!(
        !files.is_empty(),
        "no scripts found under {}",
        root.display()
    );

    let mut failures = Vec::new();
    let mut ran = 0;
    for path in &files {
        let name = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let case = if path.is_dir() {
            let mut files = Vec::new();
            project_files(path, path, &mut files);
            let entry = ["main.murka", "main.mpl"]
                .into_iter()
                .find(|e| files.iter().any(|(n, _)| n == e))
                .unwrap_or_else(|| panic!("{name}: no main.murka or main.mpl"));
            TestCase {
                files,
                entry: entry.to_owned(),
            }
        } else {
            let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{name}: {e}"));
            TestCase {
                files: vec![(name.clone(), text)],
                entry: name.clone(),
            }
        };
        let exp = parse_expectations(case.entry_text());
        for stress in [false, true] {
            ran += 1;
            let problems = run_script(&case, &exp, stress);
            let mode = if stress { "gc-stress" } else { "normal" };
            for p in problems {
                failures.push(format!("{name} [{mode}]: {p}"));
            }
        }
    }
    eprintln!("script suite: {} files, {ran} runs", ran / 2);
    assert!(
        failures.is_empty(),
        "{} script failure(s):\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn expectation_parsing() {
    let exp = parse_expectations(
        "print(1)  # expect: 1\nx = y  # expect-error: undefined name 'y'\n\
         # expect-error: 7: boom: with colon\n# expect-runtime-error: 3: bad\n# expect:\n\
         # input: first\n# input:  two spaces \n# input:\n",
    );
    assert_eq!(exp.input, vec!["first", " two spaces ", ""]);
    assert_eq!(exp.output, vec!["1", ""]);
    assert_eq!(
        exp.compile_errors,
        vec![
            ((None, 2), "undefined name 'y'".to_owned()),
            ((None, 7), "boom: with colon".to_owned())
        ]
    );
    assert_eq!(exp.runtime_error, Some(((None, 3), "bad".to_owned())));
    let exp = parse_expectations(
        "# expect-error: enemy.murka:4: no: really\n\
         # expect-runtime-error: sub/a.mpl:9: boom\n# expect-error: x y.murka:1: m\n",
    );
    assert_eq!(
        exp.compile_errors,
        vec![
            ((Some("enemy.murka".to_owned()), 4), "no: really".to_owned()),
            ((None, 3), "x y.murka:1: m".to_owned())
        ]
    );
    assert_eq!(
        exp.runtime_error,
        Some(((Some("sub/a.mpl".to_owned()), 9), "boom".to_owned()))
    );
}
