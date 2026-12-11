//! M15.1 L1: compile and run-time errors in the process language (docs/m15.1.md §10.2).
//!
//! The language is process-wide, so this file holds one test (a test binary is its own
//! process; the other test files stay English).

use murka_i18n::{Lang, set_lang};
use murka_lang::{BufferSink, Vm, VmConfig};

fn message(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => panic!("expected an error for {src:?}"),
        Err(e) => e
            .render(vm.sources())
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    }
}

#[test]
fn errors_follow_the_process_language() {
    let cases = [
        ("end\n", "unexpected 'end' (nothing to close here)"),
        ("print(spead)\n", "undefined name 'spead'"),
        ("print(1 + \"a\")\n", "cannot add int and string"),
        (
            "func f(a, b)\nend\nf(1, 2, 3)\n",
            "f() takes 2 arguments but 3 were given",
        ),
    ];
    for (src, english) in cases {
        assert!(message(src).ends_with(english), "{src:?}: {}", message(src));
    }

    set_lang(Lang::Ru);
    assert!(message("end\n").ends_with("не ожидалось: 'end' (здесь нечего закрывать)"));
    assert!(message("print(spead)\n").ends_with("имя 'spead' не определено"));
    assert!(message("print(1 + \"a\")\n").ends_with("нельзя сложить int и string"));
    let arity = message("func f(a, b)\nend\nf(1, 2, 3)\n");
    assert!(
        arity.ends_with("f() принимает 2 аргумента, а передано 3"),
        "{arity}"
    );
    let one = message("func f(a, b)\nend\nf(1)\n");
    assert!(
        one.ends_with("f() принимает 2 аргумента, а передан 1"),
        "{one}"
    );

    set_lang(Lang::Uk);
    assert!(message("print(spead)\n").ends_with("ім'я 'spead' не визначено"));
    let arity = message("func f(a)\nend\nf(1, 2, 3, 4, 5)\n");
    assert!(
        arity.ends_with("f() приймає 1 аргумент, а передано 5"),
        "{arity}"
    );

    set_lang(Lang::En);
    assert!(message("print(spead)\n").ends_with("undefined name 'spead'"));
}
