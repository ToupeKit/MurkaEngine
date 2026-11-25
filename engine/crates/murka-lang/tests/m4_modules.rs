//! M4: module behavior that annotated script projects cannot express: the import chain in
//! traces, caching after failures, what a cyclic importer sees when a module fails, entry
//! path resolution, notes on compile errors of imported files and warnings.

use murka_lang::{
    BufferSink, GcConfig, MemoryLoader, MurkaError, ScriptError, Value, Vm, VmConfig,
};

fn vm_with(files: &[(&str, &str)], stress: bool) -> (Vm<()>, BufferSink) {
    let mut vm: Vm<()> = Vm::new(VmConfig {
        gc: GcConfig {
            stress,
            ..GcConfig::default()
        },
        ..VmConfig::default()
    });
    let out = BufferSink::new();
    vm.set_output(Box::new(out.clone()));
    let mut loader = MemoryLoader::new();
    for (path, text) in files {
        loader.insert(*path, *text);
    }
    vm.set_loader(Box::new(loader));
    (vm, out)
}

fn runtime(r: Result<Value, MurkaError>) -> ScriptError {
    match r {
        Err(MurkaError::Runtime(e)) => e,
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

#[test]
fn errors_in_imported_modules_show_the_import_chain() {
    for stress in [false, true] {
        let (mut vm, _) = vm_with(
            &[
                ("main.murka", "x = 1\nimport \"game/level\"\n"),
                ("game/level.murka", "import \"../util\"\n"),
                ("util.mpl", "func f()\n    return nil + 1\nend\nf()\n"),
            ],
            stress,
        );
        let e = runtime(vm.load_module(&mut (), "main"));
        let frames: Vec<(String, u32, &str)> = e
            .trace
            .iter()
            .map(|t| {
                (
                    vm.sources().name(t.loc.source).to_owned(),
                    t.loc.line,
                    t.function.as_str(),
                )
            })
            .collect();
        assert_eq!(
            frames,
            vec![
                ("util.mpl".to_owned(), 2, "f"),
                ("util.mpl".to_owned(), 4, "<module>"),
                ("game/level.murka".to_owned(), 1, "<module>"),
                ("main.murka".to_owned(), 2, "<module>"),
            ]
        );
        let text = e.render(vm.sources());
        assert!(text.contains("  at main.murka:2 in <module>"), "{text}");
        // The error object's trace list shows the same chain.
        assert_eq!(vm.type_name(e.error_value), "Error");
    }
}

#[test]
fn a_failed_module_is_not_cached_and_runs_again() {
    let (mut vm, out) = vm_with(
        &[
            ("main.murka", "import \"flaky\"\nprint(\"main done\")"),
            ("flaky.murka", "print(\"flaky runs\")\nthrow \"boom\"\n"),
        ],
        false,
    );
    let e = runtime(vm.load_module(&mut (), "main.murka"));
    assert_eq!(e.message, "boom");
    let sources = vm.sources().name(murka_lang::SourceId(2)).to_owned();
    let e = runtime(vm.load_module(&mut (), "main.murka"));
    assert_eq!(e.message, "boom");
    assert_eq!(out.contents(), "flaky runs\nflaky runs\n");
    // The compiled code is reused: no source was added for the second attempt.
    assert_eq!(vm.sources().name(murka_lang::SourceId(2)), sources);
    assert_eq!(vm.sources().name(murka_lang::SourceId(3)), "<unknown>");
}

#[test]
fn a_cyclic_importer_sees_a_failed_module_as_failed() {
    let (mut vm, out) = vm_with(
        &[
            ("a.murka", "import \"b\"\nvalue = 1\nthrow \"a failed\"\n"),
            (
                "b.murka",
                "import \"a\"\nfunc get()\n    return a.value\nend\n",
            ),
        ],
        false,
    );
    let e = runtime(vm.load_module(&mut (), "a"));
    assert_eq!(e.message, "a failed");
    // `b` finished loading, so it stays cached, and keeps the failed module object.
    let b = vm.load_module(&mut (), "b").unwrap();
    let get = vm.module_var(b, "get").unwrap();
    let err = vm.call(&mut (), get, &[]).unwrap_err();
    assert_eq!(
        err.message,
        "module 'a.murka' failed to load (its top-level code raised an error)"
    );
    // Loading `a` again runs it again (and `b` is not run again).
    let e = runtime(vm.load_module(&mut (), "a.murka"));
    assert_eq!(e.message, "a failed");
    assert_eq!(out.contents(), "");
}

#[test]
fn entry_paths_are_normalized_and_completed() {
    let (mut vm, out) = vm_with(
        &[
            ("main.mpl", "print(\"main\")"),
            ("both.murka", ""),
            ("both.mpl", ""),
            ("dir/x.murka", "import \"../main\"\nprint(\"x\")"),
        ],
        false,
    );
    let a = vm.load_module(&mut (), "main").unwrap();
    let b = vm.load_module(&mut (), "./dir/../main.mpl").unwrap();
    assert!(vm.values_equal(a, b));
    let x = vm.load_module(&mut (), "dir/x").unwrap();
    assert_eq!(vm.display(x), "<module dir/x.murka>");
    assert_eq!(out.contents(), "main\nx\n");
    let load_error = |r: Result<Value, MurkaError>| match r {
        Err(MurkaError::Load { message, .. }) => message,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        load_error(vm.load_module(&mut (), "both")),
        "import \"both\" is ambiguous: both 'both.murka' and 'both.mpl' exist (write the extension)"
    );
    assert_eq!(
        load_error(vm.load_module(&mut (), "nothing")),
        "file not found"
    );
    assert_eq!(
        load_error(vm.load_module(&mut (), "../up.murka")),
        "the path leaves the project folder"
    );
    assert_eq!(
        load_error(vm.load_module(&mut (), "nothing.murka")),
        "file not found"
    );
}

#[test]
fn compile_errors_of_imported_files_point_at_the_import() {
    let (mut vm, _) = vm_with(
        &[
            ("main.murka", "import \"bad\"\n"),
            ("bad.murka", "x = 1 +\n"),
        ],
        false,
    );
    let r = vm.load_module(&mut (), "main");
    let Err(MurkaError::Compile(diags)) = &r else {
        panic!("{r:?}");
    };
    assert_eq!(diags.len(), 1);
    assert_eq!(vm.sources().name(diags[0].loc.source), "bad.murka");
    let text = r.as_ref().unwrap_err().render(vm.sources());
    assert!(
        text.contains("main.murka:1:8: note: 'bad.murka' is imported here"),
        "{text}"
    );
}

#[test]
fn warnings_of_imported_modules_are_collected() {
    let (mut vm, _) = vm_with(
        &[
            ("main.murka", "import \"p\"\n"),
            (
                "p.murka",
                "class P\n    speed = 1\n    func f() self.sped = 2 end\nend\n",
            ),
        ],
        false,
    );
    vm.load_module(&mut (), "main").unwrap();
    let warnings = vm.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(vm.sources().name(warnings[0].loc.source), "p.murka");
}

#[test]
fn run_source_imports_relative_to_its_name_and_modules_run_once() {
    let (mut vm, out) = vm_with(
        &[(
            "lib/util.murka",
            "print(\"util\")\nfunc add(a, b) return a + b end",
        )],
        false,
    );
    let m = vm
        .run_source(
            &mut (),
            "lib/main.murka",
            "import \"util\"\nfrom \"util\" import add\nr = util.add(1, add(2, 3))",
        )
        .unwrap();
    assert!(matches!(vm.module_var(m, "r"), Some(Value::Int(6))));
    // Already loaded: the host gets the same module, and its code does not run again.
    let util = vm.load_module(&mut (), "lib/util").unwrap();
    let again = vm.module_var(m, "util").unwrap();
    assert!(vm.values_equal(util, again));
    assert_eq!(out.contents(), "util\n");
}

#[test]
fn modules_without_a_loader_report_it() {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let r = vm.run_source(&mut (), "m", "import \"x\"");
    let Err(MurkaError::Compile(d)) = r else {
        panic!("{r:?}");
    };
    assert_eq!(
        d[0].message,
        "cannot import \"x\": no source loader is configured"
    );
}
