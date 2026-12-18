//! M16 part 3: names in the letters of any script and look-alike letters (`docs/m16.md` §3).

use murka_lang::{BufferSink, Vm, VmConfig};

/// The rendered error of running `src` as `main.murka` (compile or runtime).
fn rendered(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    vm.set_output(Box::new(BufferSink::new()));
    match vm.run_source(&mut (), "main.murka", src) {
        Ok(_) => panic!("expected an error for {src:?}"),
        Err(e) => e.render(vm.sources()),
    }
}

/// What `src` prints.
fn output(src: &str) -> String {
    let mut vm: Vm<()> = Vm::new(VmConfig::default());
    let sink = BufferSink::new();
    vm.set_output(Box::new(sink.clone()));
    if let Err(e) = vm.run_source(&mut (), "main.murka", src) {
        panic!("unexpected error:\n{}", e.render(vm.sources()));
    }
    sink.contents()
}

#[test]
fn every_kind_of_name_may_be_cyrillic_or_ukrainian() {
    let src = "\
global рахунок = 10
var швидкість = 2
const МАКС = 5
func подвоїти(ґ)
    return ґ * 2
end
class Їжак
    var єнот = 1
    func крок(і)
        return єнот + і
    end
end
var їжак = Їжак()
print(подвоїти(швидкість) + рахунок + МАКС + їжак.крок(3))
";
    assert_eq!(output(src), "23\n");
}

#[test]
fn a_cyrillic_look_alike_of_a_name_gets_a_specific_hint() {
    // `сount` with a Cyrillic `с`.
    let got = rendered("var count = 1\nprint(\u{0441}ount)");
    assert!(
        got.contains(
            "undefined name 'сount': it looks like 'count', but the letter 'с' is Cyrillic in \
             one of them"
        ),
        "{got}"
    );
    assert!(got.contains("example: count"), "{got}");
    // The other way round: a Latin `x` for a Cyrillic name.
    let got = rendered("var х = 1\nprint(x)");
    assert!(
        got.contains("undefined name 'x': it looks like 'х', but the letter 'x' is Latin"),
        "{got}"
    );
    // Without a look-alike, the plain "did you mean" stays.
    let got = rendered("var count = 1\nprint(cout)");
    assert!(got.contains("did you mean 'count'?"), "{got}");
}

#[test]
fn case_only_differences_in_cyrillic_are_suggested() {
    let got = rendered("var Кот = 1\nprint(кот)");
    assert!(got.contains("did you mean 'Кот'?"), "{got}");
}

#[test]
fn a_look_alike_member_gets_a_note() {
    // `math.р\u{0456}`: Cyrillic р and і.
    let got = rendered("print(math.\u{0440}\u{0456})");
    assert!(got.contains("did you mean 'pi'?"), "{got}");
    assert!(
        got.contains("note: 'рі' and 'pi' look the same, but the letter 'р' in 'рі' is Cyrillic"),
        "{got}"
    );
    // At run time: a method of a list.
    let got = rendered("var a = [1]\na.\u{0440}ush(2)");
    assert!(got.contains("did you mean 'push'?"), "{got}");
    assert!(
        got.contains("note: 'рush' and 'push' look the same, but the letter 'р' in 'рush' is"),
        "{got}"
    );
}

#[test]
fn keyword_look_alikes_do_not_cause_follow_up_errors() {
    let got = rendered("if true then\n    print(1)\n\u{0435}nd\nprint(2)");
    assert!(
        got.contains("'еnd' looks like the keyword 'end', but its letter 'е' is Cyrillic"),
        "{got}"
    );
    assert_eq!(got.matches("error").count(), 1, "{got}");
}
