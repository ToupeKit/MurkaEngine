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
//! Run one file only with `MURKA_SCRIPT=<substring> cargo test -p murka-lang --test scripts`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use murka_lang::{BufferSink, GcConfig, LineInput, MemoryLoader, MurkaError, Vm, VmConfig};

#[derive(Debug, Default)]
struct Expectations {
    output: Vec<String>,
    /// (line, message), sorted by line.
    compile_errors: Vec<(u32, String)>,
    runtime_error: Option<(u32, String)>,
    input: Vec<String>,
}

/// Splits `"12: message"` into an explicit line and the message; otherwise uses `default_line`.
fn line_and_message(rest: &str, default_line: u32) -> (u32, String) {
    let rest = rest.trim_start();
    if let Some((head, tail)) = rest.split_once(':') {
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(line) = head.parse() {
                return (line, tail.trim().to_owned());
            }
        }
    }
    (default_line, rest.trim().to_owned())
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
    exp.compile_errors.sort_by_key(|e| e.0);
    exp
}

fn collect_scripts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_scripts(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("murka" | "mpl")
        ) {
            out.push(path);
        }
    }
}

/// Runs one script and returns a description of every mismatch.
fn run_script(name: &str, text: &str, exp: &Expectations, stress: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let mut vm: Vm<()> = Vm::new(VmConfig {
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
    loader.insert(name, text);
    vm.set_loader(Box::new(loader));

    let result = vm.load_module(&mut (), name);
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

    if !exp.compile_errors.is_empty() {
        match &result {
            Err(MurkaError::Compile(diags)) => {
                let got: Vec<(u32, String)> = diags
                    .iter()
                    .map(|d| (d.loc.line, d.message.clone()))
                    .collect();
                if got != exp.compile_errors {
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
        (Some((line, message)), Err(MurkaError::Runtime(e))) => {
            let got_line = e.trace.first().map_or(0, |t| t.loc.line);
            if &e.message != message || got_line != *line {
                problems.push(format!(
                    "runtime error differs\n  expected: line {line}: {message}\n  got:      line \
                     {got_line}: {}\n{rendered}",
                    e.message
                ));
            }
        }
        (Some((line, message)), other) => problems.push(format!(
            "expected runtime error at line {line}: {message}\n  got: {other:?}\n{rendered}"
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
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let exp = parse_expectations(&text);
        for stress in [false, true] {
            ran += 1;
            let problems = run_script(&name, &text, &exp, stress);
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
            (2, "undefined name 'y'".to_owned()),
            (7, "boom: with colon".to_owned())
        ]
    );
    assert_eq!(exp.runtime_error, Some((3, "bad".to_owned())));
}
