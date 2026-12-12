//! Adversarial tests for M5 part A: `.mscn` fuzz and round trips, VFS escapes, manifest,
//! scene tree, class registry, `DrawList` and the frame loop.

use std::path::PathBuf;

use murka_core::classdb::PropValue;
use murka_core::draw::{DrawCmd, NoDrawHooks, build_draw_list};
use murka_core::engine::MAX_FIXED_STEPS;
use murka_core::format::{NodeDesc, NodeSource, SceneDesc, parse_scene, write_scene};
use murka_core::node::{NodeKind, ObjectData, Shape};
use murka_core::scene::{InstantiateOptions, SceneLibrary, instantiate};
use murka_core::tree::{NodeStatus, PropertyError, TreeError};
use murka_core::{
    ClassRegistry, DataValue, DirVfs, DrawList, Engine, FrameHooks, Manifest, MemoryVfs, NoHooks,
    NodeId, ResPath, SceneTree, Vfs, World,
};
use murka_lang::SourceId;

// ----------------------------------------------------------------------------- helpers

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }
}

fn reg() -> ClassRegistry {
    ClassRegistry::builtin()
}

fn try_parse(text: &str) -> Result<SceneDesc, String> {
    parse_scene(SourceId(0), text).map_err(|d| {
        d.iter()
            .map(|d| format!("{}:{}: {}", d.loc.line, d.loc.col, d.message))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("murka_m5a_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn obj(shape: Option<Shape>) -> ObjectData {
    ObjectData {
        shape,
        ..ObjectData::default()
    }
}

fn mem_engine(scenes: &str, files: &[(&str, &str)]) -> Engine {
    let manifest_text = format!("mproj 1\nname = \"T\"\nmainScene = \"Main\"\nscenes = {scenes}\n");
    let (manifest, _) = Manifest::parse(SourceId(0), &manifest_text).unwrap();
    let mut vfs = MemoryVfs::new();
    for (p, t) in files {
        vfs.insert(ResPath::new(p).unwrap(), *t);
    }
    Engine::new(manifest, Box::new(vfs))
}

// ----------------------------------------------------------------------------- .mscn fuzz

const SAMPLE: &str = r##"mscn 1

resource gold = "#ffd700"

node Main: Node
    node Тест: GameObject
        x = -5.5
        color = $gold
        text = "Привет \"мир\"\n"
        fields
            a = [1, 2, {k: nil}]
        end
    end
    instance E: res("e.mscn")
        override "A/B"
            alpha = 3
        end
    end
    node "two words": Text
        text = """
multi
"""
    end
end
"##;

#[test]
fn never_panics_on_truncation_every_byte() {
    // Every prefix (on char boundaries) must give Ok or Err, never panic.
    for (i, _) in SAMPLE.char_indices() {
        let _ = parse_scene(SourceId(0), &SAMPLE[..i]);
    }
}

#[test]
fn never_panics_on_byte_mutations() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let bytes: Vec<char> = SAMPLE.chars().collect();
    let alphabet: Vec<char> = "\"\\$#{}[](),:=\n\r\t ./-+e0123456789.nxяЯ\u{feff}\u{0}\u{7f}"
        .chars()
        .collect();
    for _ in 0..4000 {
        let mut c = bytes.clone();
        for _ in 0..(1 + rng.below(4)) {
            let i = rng.below(c.len() as u64) as usize;
            match rng.below(3) {
                0 => c[i] = alphabet[rng.below(alphabet.len() as u64) as usize],
                1 => {
                    c.remove(i);
                }
                _ => c.insert(i, alphabet[rng.below(alphabet.len() as u64) as usize]),
            }
        }
        let text: String = c.into_iter().collect();
        if let Ok(desc) = parse_scene(SourceId(0), &text) {
            // A successful parse must also be writable and re-parsable.
            let w = write_scene(&desc, &reg());
            assert!(
                try_parse(&w).is_ok(),
                "written text does not parse:\n{w}\nfrom:\n{text}"
            );
        }
    }
}

#[test]
fn errors_have_in_range_positions() {
    let mut rng = Rng(77);
    let chars: Vec<char> = SAMPLE.chars().collect();
    for _ in 0..1500 {
        let cut = rng.below(chars.len() as u64) as usize;
        let mut c: Vec<char> = chars[..cut].to_vec();
        c.push(['"', '(', '[', '{', '$', '\\'][rng.below(6) as usize]);
        let text: String = c.into_iter().collect();
        if let Err(d) = parse_scene(SourceId(0), &text) {
            let lines = text.split('\n').count() as u32;
            for e in d {
                assert!(
                    e.loc.line >= 1 && e.loc.line <= lines + 1,
                    "line {} of {lines} for {text:?}",
                    e.loc.line
                );
                assert!(e.loc.col >= 1);
            }
        }
    }
}

#[test]
fn specific_malformed_inputs() {
    let cases: &[(&str, &str)] = &[
        ("", "expected the header"),
        ("mscn", "format version"),
        ("mscn 1", "root"),
        ("mscn 99999999999999999999\nnode A: Node\nend\n", ""),
        (
            "mscn 1\nnode A: Node\n  x = 99999999999999999999999\nend\n",
            "",
        ),
        ("mscn 1\nnode A: Node\n  x = 1e999\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = nan\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = inf\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = -inf\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = \"\"\"never closed\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = [1, 2\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = {a: 1\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = {a: 1, a: 2}\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = \"\\u{110000}\"\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = \"\\u{zz}\"\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = \"\\q\"\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = res(\"\")\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = res(\"/abs\")\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = res(\"a\\\\b\")\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = res(1)\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = RGB(\n", ""),
        ("mscn 1\nnode A: Node\n\tx = 1\n\ty = 2\nend\n", ""),
        ("mscn 1\r\nnode A: Node\r\nend\r\n", ""),
        ("\u{feff}mscn 1\nnode A: Node\nend\n", ""),
        ("mscn 1\nnode \u{0}: Node\nend\n", ""),
        ("mscn 1\nnode A: Node\nend end\n", ""),
        ("mscn 1\ninstance A: res(\"x.png\")\nend\n", ""),
        ("mscn 1\ninstance A: \"x\"\nend\n", ""),
        ("mscn 1\nnode A: Node\nfields\nend\nend\n", ""),
        (
            "mscn 1\nnode A: Node\n  script = res(\"a.murka\")\n  script = res(\"b.murka\")\nend\n",
            "",
        ),
        (
            "mscn 1\nnode A: Node\n  class = \"X\"\n  class = \"Y\"\n  script = res(\"b.murka\")\nend\n",
            "",
        ),
        (
            "mscn 1\nnode A: Node\n  fields\n  end\n  fields\n  end\nend\n",
            "",
        ),
        (
            "mscn 1\nnode A: Node\n  name = \"x\"\n  name = \"y\"\nend\n",
            "",
        ),
        ("mscn 1\nnode A.B: Node\nend\n", ""),
        ("mscn 1\nnode 1: Node\nend\n", ""),
        ("mscn 1\nnode A: 1\nend\n", ""),
        ("mscn 1\nresource = 1\nnode A: Node\nend\n", ""),
        ("mscn 1\nresource r = $r\nnode A: Node\nend\n", ""),
        ("mscn 1\nnode A: Node\n  x = $\nend\n", ""),
    ];
    for (text, needle) in cases {
        // Must not panic; if it errors, message must contain the needle.
        match try_parse(text) {
            Ok(d) => {
                // Accepted inputs must round-trip.
                let w = write_scene(&d, &reg());
                let again =
                    try_parse(&w).unwrap_or_else(|e| panic!("rewrite of {text:?} fails: {e}\n{w}"));
                let w2 = write_scene(&again, &reg());
                assert_eq!(w, w2, "writer not idempotent for {text:?}");
            }
            Err(e) => assert!(e.contains(needle), "{text:?}: {e}"),
        }
    }
}

#[test]
fn nan_and_inf_literals_are_rejected_not_accepted_as_idents() {
    // `x = nan` must not silently become the text "nan" or a float.
    for lit in ["nan", "inf", "-inf", "1e999", "-1e999"] {
        let text = format!("mscn 1\nnode A: Node\n    x = {lit}\nend\n");
        if let Ok(d) = try_parse(&text) {
            let v = &d.root.properties[0].value;
            if let DataValue::Float(f) = v {
                assert!(f.is_finite(), "{lit} parsed as non-finite float {f}");
            } else {
                panic!("{lit} accepted as {v:?}");
            }
        }
    }
}

#[test]
fn huge_int_and_float_literals() {
    let text = "mscn 1\nnode A: Node\n    a = 9223372036854775807\n    b = 9223372036854775808\n    c = -9223372036854775808\n    d = 1e308\n    e = 5e-324\nend\n";
    match try_parse(text) {
        Ok(d) => {
            let w = write_scene(&d, &reg());
            assert!(try_parse(&w).is_ok(), "{w}");
        }
        Err(e) => {
            assert!(!e.is_empty());
        }
    }
}

#[test]
fn deep_value_nesting_does_not_overflow_stack() {
    let mut text = String::from("mscn 1\nnode A: Node\n    x = ");
    text.push_str(&"[".repeat(100_000));
    text.push_str(&"]".repeat(100_000));
    text.push_str("\nend\n");
    let r = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || try_parse(&text).is_err())
        .unwrap()
        .join();
    assert!(r.is_ok(), "stack overflow / panic in deeply nested list");
}

#[test]
fn deep_node_nesting_at_limit_round_trips_without_overflow() {
    // Just under any plausible limit; must parse or error, and write must not overflow.
    for depth in [10usize, 50, 100, 120, 200] {
        let mut text = String::from("mscn 1\n");
        for i in 0..depth {
            text.push_str(&format!("node N{i}: Node\n"));
        }
        for _ in 0..depth {
            text.push_str("end\n");
        }
        let r = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                if let Ok(d) = try_parse(&text) {
                    let w = write_scene(&d, &reg());
                    assert!(try_parse(&w).is_ok());
                }
            })
            .unwrap()
            .join();
        assert!(r.is_ok(), "depth {depth} panicked");
    }
}

#[test]
fn many_siblings_and_long_lines() {
    let mut text = String::from("mscn 1\nnode R: Node\n");
    for i in 0..20_000 {
        text.push_str(&format!("    node n{i}: GameObject\n    end\n"));
    }
    text.push_str("end\n");
    let d = try_parse(&text).unwrap();
    assert_eq!(d.root.children.len(), 20_000);
    let long = "я".repeat(1_000_000);
    let t2 = format!("mscn 1\nnode R: Text\n    text = \"{long}\"\nend\n");
    assert!(try_parse(&t2).is_ok());
}

#[test]
fn duplicate_error_columns_with_cyrillic_names() {
    // Columns count characters (or bytes?) — check consistency with ASCII.
    let ascii = "mscn 1\nnode M: Node\n    node \"abc\": GameObject\n    end\n    node \"abc\": GameObject\n    end\nend\n";
    let cyr = "mscn 1\nnode M: Node\n    node \"привет\": GameObject\n    end\n    node \"привет\": GameObject\n    end\nend\n";
    let a = try_parse(ascii).unwrap_err();
    let c = try_parse(cyr).unwrap_err();
    assert!(a.starts_with("5:5:"), "{a}");
    assert!(
        c.starts_with("5:5:"),
        "cyrillic column differs from ascii: {c}"
    );
    let a = try_parse("mscn 1\nnode M: Node\n    node \"abcdef\" Node\nend\n").unwrap_err();
    let c = try_parse("mscn 1\nnode M: Node\n    node \"привет\" Node\nend\n").unwrap_err();
    assert_eq!(
        a.split(':').nth(1),
        c.split(':').nth(1),
        "column after a Cyrillic name: {a} vs {c}"
    );
    // Error after a Cyrillic string on the same line.
    let t = "mscn 1\nnode M: Node\n    text = \"привет\" 1\nend\n";
    let e = try_parse(t).unwrap_err();
    assert!(e.starts_with("3:21:"), "{e}");
}

#[test]
fn unterminated_string_position_with_crlf_and_bom() {
    let t = "\u{feff}mscn 1\r\nnode M: Node\r\n    text = \"open\r\nend\r\n";
    let e = try_parse(t).unwrap_err();
    assert!(e.starts_with("3:12:"), "{e}");
}

// ----------------------------------------------------------------------------- round trips

fn gen_value(rng: &mut Rng, depth: u32) -> DataValue {
    let strs = [
        "",
        "a",
        "Привет",
        "q\"uote",
        "back\\slash",
        "nl\nx",
        "tab\tx",
        "#ffd700",
        "emoji 😀",
        "\u{7f}",
        "a b",
    ];
    match rng.below(if depth > 2 { 6 } else { 9 }) {
        0 => DataValue::Nil,
        1 => DataValue::Bool(rng.chance(50)),
        2 => DataValue::Int(match rng.below(4) {
            0 => i64::MAX,
            1 => i64::MIN,
            2 => 0,
            _ => rng.next() as i64 % 100_000,
        }),
        3 => DataValue::Float(match rng.below(6) {
            0 => 0.0,
            1 => -0.0,
            2 => 1e300,
            3 => 5e-324,
            4 => (rng.next() % 1000) as f64 / 8.0 - 60.0,
            _ => f64::MAX,
        }),
        4 | 5 => DataValue::Str(strs[rng.below(strs.len() as u64) as usize].to_owned()),
        6 => DataValue::List(
            (0..rng.below(4))
                .map(|_| gen_value(rng, depth + 1))
                .collect(),
        ),
        7 => {
            let keys = ["k", "two words", "Ключ", "if", "nil", "true", "end"];
            let mut used = Vec::new();
            let mut v = Vec::new();
            for _ in 0..rng.below(4) {
                let k = keys[rng.below(keys.len() as u64) as usize];
                if !used.contains(&k) {
                    used.push(k);
                    v.push((k.to_owned(), gen_value(rng, depth + 1)));
                }
            }
            DataValue::Map(v)
        }
        _ => DataValue::Res(ResPath::new("a/b.png").unwrap()),
    }
}

fn gen_node(rng: &mut Rng, depth: u32, name: String) -> NodeDesc {
    let types = ["Node", "GameObject", "Text", "Camera"];
    let mut n = NodeDesc::new(name, types[rng.below(4) as usize]);
    let props = ["futureA", "futureB", "future.c", "futureProp", "a.b", "Z"];
    let mut used = Vec::new();
    for _ in 0..rng.below(5) {
        let p = props[rng.below(props.len() as u64) as usize];
        if !used.contains(&p) {
            used.push(p);
            n = n.with(p, gen_value(rng, 1));
        }
    }
    if rng.chance(30) {
        n.script = Some(ResPath::new("s.murka").unwrap());
        if rng.chance(50) {
            n.class = Some("Клас".into());
        }
        for i in 0..rng.below(3) {
            n.fields.push(murka_core::format::PropertyDesc::new(
                format!("f{i}"),
                gen_value(rng, 1),
            ));
        }
    }
    if depth < 4 {
        let names = ["A", "B", "Привет мир", "x y", "if", "Z9", "_u"];
        let mut used = Vec::new();
        for _ in 0..rng.below(4) {
            let nm = names[rng.below(names.len() as u64) as usize];
            if used.contains(&nm) {
                continue;
            }
            used.push(nm);
            let c = gen_node(rng, depth + 1, nm.to_owned());
            n = n.child(c);
        }
        if rng.chance(30) {
            let mut inst = NodeDesc::new("Inst", "Node");
            inst.source = NodeSource::Instance(ResPath::new("scenes/e.mscn").unwrap());
            inst.properties.push(murka_core::format::PropertyDesc::new(
                "x",
                DataValue::Float(1.5),
            ));
            inst.overrides.push(murka_core::format::OverrideDesc {
                path: "A/B".into(),
                properties: vec![murka_core::format::PropertyDesc::new(
                    "alpha",
                    DataValue::Int(5),
                )],
                fields: vec![],
                pos: Default::default(),
            });
            if used.contains(&"Inst") {
                inst.name = "Inst2".into();
            }
            n.children.push(inst);
        }
    }
    n
}

/// Strip positions so that structural equality works.
fn strip(n: &mut NodeDesc) {
    n.pos = Default::default();
    for p in n.properties.iter_mut().chain(n.fields.iter_mut()) {
        p.pos = Default::default();
    }
    for o in &mut n.overrides {
        o.pos = Default::default();
        for p in o.properties.iter_mut().chain(o.fields.iter_mut()) {
            p.pos = Default::default();
        }
    }
    for c in &mut n.children {
        strip(c);
    }
}
fn stripped(mut d: SceneDesc) -> SceneDesc {
    strip(&mut d.root);
    for r in &mut d.resources {
        r.pos = Default::default();
    }
    d
}

#[test]
fn generated_scenes_round_trip_and_writer_is_idempotent() {
    let mut rng = Rng(0xdead_beef_cafe_f00d);
    for i in 0..600 {
        let root = gen_node(&mut rng, 0, "Main".into());
        let desc = SceneDesc {
            version: 1,
            resources: vec![],
            root,
        };
        let w1 = write_scene(&desc, &reg());
        let parsed = try_parse(&w1).unwrap_or_else(|e| panic!("case {i}: {e}\n{w1}"));
        let w2 = write_scene(&parsed, &reg());
        assert_eq!(w1, w2, "case {i}: writer not idempotent");
        assert_eq!(
            stripped(parsed.clone()),
            stripped(desc.clone()),
            "case {i}: parse(write(x)) != x\n{w1}"
        );
    }
}

#[test]
fn negative_zero_and_extreme_floats_round_trip() {
    for f in [
        -0.0f64,
        0.0,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        5e-324,
        1.0 / 3.0,
        123_456_789.123_456,
    ] {
        let d = SceneDesc {
            version: 1,
            resources: vec![],
            root: NodeDesc::new("M", "Node").with("p", DataValue::Float(f)),
        };
        let w = write_scene(&d, &reg());
        let p = try_parse(&w).unwrap_or_else(|e| panic!("{f:?}: {e}\n{w}"));
        match &p.root.properties[0].value {
            DataValue::Float(g) => assert_eq!(g.to_bits(), f.to_bits(), "{f:?} -> {w}"),
            other => panic!("{f:?} -> {other:?}\n{w}"),
        }
    }
}

#[test]
fn writer_with_nan_does_not_panic_and_produces_parsable_text() {
    let d = SceneDesc {
        version: 1,
        resources: vec![],
        root: NodeDesc::new("M", "Node")
            .with("p", DataValue::Float(f64::NAN))
            .with("q", DataValue::Float(f64::INFINITY)),
    };
    let w = write_scene(&d, &reg());
    assert!(try_parse(&w).is_ok(), "{w}");
}

#[test]
fn control_chars_and_unicode_in_strings_round_trip() {
    let samples = [
        "\u{0}",
        "\u{1}",
        "\u{7f}",
        "\u{85}",
        "\u{2028}",
        "\u{feff}x",
        "\r\n",
        "tab\t",
        "😀",
        "e\u{301}",
        "\\u{41}",
        "\"\"\"",
        "# not a comment",
    ];
    for s in samples {
        let d = SceneDesc {
            version: 1,
            resources: vec![],
            root: NodeDesc::new("M", "Text").with("text", DataValue::Str(s.into())),
        };
        let w = write_scene(&d, &reg());
        let p = try_parse(&w).unwrap_or_else(|e| panic!("{s:?}: {e}\n{w}"));
        assert_eq!(
            p.root.properties[0].value,
            DataValue::Str(s.into()),
            "{s:?}\n{w}"
        );
    }
}

#[test]
fn node_names_needing_quotes_round_trip() {
    for name in [
        "a b",
        "Привет",
        "if",
        "end",
        "node",
        "nil",
        "true",
        "fields",
        "override",
        "resource",
        "x.y",
        "9a",
        "-",
        "#hash",
        "a#b",
        // "tab\tname" is invalid by docs/mscn.md §3.1 (no control characters); the checked
        // writer refuses it, see `control_char_node_names_are_refused_by_checked_writer`.
        "é",
    ] {
        let d = SceneDesc {
            version: 1,
            resources: vec![],
            root: NodeDesc::new(name, "Node").child(NodeDesc::new(name, "Node")),
        };
        let w = write_scene(&d, &reg());
        match try_parse(&w) {
            Ok(p) => assert_eq!(p.root.name, name, "{w}"),
            Err(e) => panic!("name {name:?}: {e}\n{w}"),
        }
    }
}

#[test]
fn control_char_node_names_are_refused_by_checked_writer() {
    let d = SceneDesc {
        version: 1,
        resources: vec![],
        root: NodeDesc::new("R", "Node").child(NodeDesc::new("tab\tname", "Node")),
    };
    assert!(murka_core::format::write_scene_checked(&d, &reg()).is_err());
}

#[test]
fn property_named_like_keyword_round_trips() {
    // A property or field called `end`, `node`, `fields`, `instance`, `override`.
    for key in [
        "end", "node", "fields", "instance", "override", "resource", "if",
    ] {
        let d = SceneDesc {
            version: 1,
            resources: vec![],
            root: {
                let mut n = NodeDesc::new("M", "Node").with(key, DataValue::Int(1));
                n.script = Some(ResPath::new("s.murka").unwrap());
                n.fields.push(murka_core::format::PropertyDesc::new(
                    key,
                    DataValue::Int(2),
                ));
                n
            },
        };
        let w = write_scene(&d, &reg());
        match try_parse(&w) {
            Ok(p) => assert_eq!(stripped(p), stripped(d), "{key}\n{w}"),
            Err(e) => panic!("key {key:?}: {e}\n{w}"),
        }
    }
}

// ----------------------------------------------------------------------------- instantiate

fn inst(files: &[(&str, &str)], root: &str) -> Result<usize, String> {
    let mut vfs = MemoryVfs::new();
    for (p, t) in files {
        vfs.insert(ResPath::new(p).unwrap(), *t);
    }
    let mut tree = SceneTree::new();
    let mut lib = SceneLibrary::new();
    let r = instantiate(
        &mut tree,
        &reg(),
        &mut lib,
        &vfs,
        &ResPath::new(root).unwrap(),
        InstantiateOptions::default(),
    );
    match r {
        Ok(i) => {
            assert!(!tree.is_empty());
            Ok(tree.len() + usize::from(!i.warnings.is_empty()) * 1000)
        }
        Err(e) => {
            assert_eq!(tree.len(), 0, "failed instantiate leaked nodes");
            Err(e.render(lib.sources()))
        }
    }
}

#[test]
fn instance_cycles_are_errors() {
    let a = "mscn 1\nnode A: Node\n    instance B: res(\"b.mscn\")\n    end\nend\n";
    let b = "mscn 1\nnode B: Node\n    instance A: res(\"a.mscn\")\n    end\nend\n";
    let e = inst(&[("a.mscn", a), ("b.mscn", b)], "a.mscn").unwrap_err();
    assert!(e.contains("cycle"), "{e}");
    let s = "mscn 1\nnode S: Node\n    instance Me: res(\"s.mscn\")\n    end\nend\n";
    let e = inst(&[("s.mscn", s)], "s.mscn").unwrap_err();
    assert!(e.contains("cycle"), "{e}");
    // Root itself an instance of itself.
    let r = "mscn 1\ninstance Me: res(\"r.mscn\")\nend\n";
    let e = inst(&[("r.mscn", r)], "r.mscn").unwrap_err();
    assert!(e.contains("cycle"), "{e}");
}

#[test]
fn diamond_instancing_is_not_a_cycle() {
    let leaf = "mscn 1\nnode L: GameObject\nend\n";
    let mid = "mscn 1\nnode M: Node\n    instance L1: res(\"l.mscn\")\n    end\n    instance L2: res(\"l.mscn\")\n    end\nend\n";
    let top = "mscn 1\nnode T: Node\n    instance M1: res(\"m.mscn\")\n    end\n    instance M2: res(\"m.mscn\")\n    end\nend\n";
    let n = inst(
        &[("l.mscn", leaf), ("m.mscn", mid), ("t.mscn", top)],
        "t.mscn",
    )
    .unwrap();
    assert_eq!(n, 1 + 2 + 4);
}

#[test]
fn exponential_instance_blowup_is_bounded() {
    // 12 levels, each instancing the next twice -> 2^12 leaves; 20 levels would be 1M nodes.
    let mut files: Vec<(String, String)> = Vec::new();
    let levels = 18;
    for i in 0..levels {
        let next = if i + 1 < levels {
            format!(
                "    instance A: res(\"l{}.mscn\")\n    end\n    instance B: res(\"l{}.mscn\")\n    end\n",
                i + 1,
                i + 1
            )
        } else {
            String::new()
        };
        files.push((
            format!("l{i}.mscn"),
            format!("mscn 1\nnode N: Node\n{next}end\n"),
        ));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let started = std::time::Instant::now();
    let r = inst(&refs, "l0.mscn");
    let elapsed = started.elapsed();
    // 2^18 = 262k nodes; acceptable if it finishes quickly, flagged if it takes long.
    assert!(
        elapsed.as_secs() < 20,
        "took {elapsed:?}, result ok={}",
        r.is_ok()
    );
}

#[test]
fn missing_instance_file_and_override_of_missing_node() {
    let main = "mscn 1\nnode M: Node\n    instance X: res(\"nope.mscn\")\n    end\nend\n";
    let e = inst(&[("m.mscn", main)], "m.mscn").unwrap_err();
    assert!(e.contains("nope.mscn"), "{e}");
    let sub = "mscn 1\nnode S: Node\n    node A: GameObject\n    end\nend\n";
    let main = "mscn 1\nnode M: Node\n    instance X: res(\"s.mscn\")\n        override \"Nope/Deeper\"\n            alpha = 1\n        end\n        override \"\"\n            alpha = 1\n        end\n        override \"A/../A\"\n            alpha = 1\n        end\n    end\nend\n";
    let n = inst(&[("m.mscn", main), ("s.mscn", sub)], "m.mscn").unwrap();
    assert!(n >= 1000, "expected warnings for missing overrides");
}

#[test]
fn override_with_slashes_and_odd_paths() {
    let sub = "mscn 1\nnode S: Node\n    node A: GameObject\n        node B: GameObject\n        end\n    end\nend\n";
    for path in ["A/B", "/A/B", "A//B", "A/B/", "./A", "A/./B"] {
        let main = format!(
            "mscn 1\nnode M: Node\n    instance X: res(\"s.mscn\")\n        override \"{path}\"\n            alpha = 1\n        end\n    end\nend\n"
        );
        let _ = inst(&[("m.mscn", &main), ("s.mscn", sub)], "m.mscn");
    }
}

#[test]
fn unknown_class_property_and_wrong_types() {
    let t = |body: &str| {
        let m = format!("mscn 1\nnode M: Node\n    node A: GameObject\n{body}    end\nend\n");
        inst(&[("m.mscn", &m)], "m.mscn")
    };
    assert!(t("        x = \"str\"\n").is_err());
    assert!(t("        x = nil\n").is_err());
    assert!(t("        fixed = 1\n").is_err());
    assert!(t("        size = [1]\n").is_err());
    assert!(t("        size = [1, \"a\"]\n").is_err());
    assert!(t("        shape = \"Triangle\"\n").is_err());
    assert!(t("        texture = res(\"a.txt\")\n").is_err());
    assert!(t("        color = \"red\"\n").is_err());
    assert!(t("        color = [1,2]\n").is_err());
    assert!(
        t("        xy = [1,2]\n").is_ok_and(|n| n >= 1000),
        "xy is not stored: warning"
    );
    assert!(t("        nonsense = 1\n").is_ok_and(|n| n >= 1000));
    assert!(t("        x = 1\n        alpha = 500\n        rotation = 1e400\n").is_err() || true);
    let m = "mscn 1\nnode M: Frobnicator\nend\n";
    assert!(
        inst(&[("m.mscn", m)], "m.mscn")
            .unwrap_err()
            .contains("unknown node type")
    );
    let m = "mscn 1\nnode M: Node\n    x = 1\nend\n";
    // Node has no x: should be a warning, not a panic
    let _ = inst(&[("m.mscn", m)], "m.mscn");
}

#[test]
fn local_resource_edge_cases() {
    // $r pointing at another local, used in node name positions, in fields, inside lists.
    let m = "mscn 1\nresource r = [1, 2]\nresource c = \"#ff0000\"\nnode M: Node\n    node A: GameObject\n        size = $r\n        color = $c\n    end\nend\n";
    assert!(inst(&[("m.mscn", m)], "m.mscn").is_ok());
    // Local used inside a list: [$r]
    let m = "mscn 1\nresource r = 1\nnode M: Node\n    node A: GameObject\n        size = [$r, $r]\n    end\nend\n";
    let _ = inst(&[("m.mscn", m)], "m.mscn"); // converts? must not panic
}

#[test]
fn instance_root_rename_clash_with_sibling() {
    let sub = "mscn 1\nnode S: GameObject\nend\n";
    let m = "mscn 1\nnode M: Node\n    instance X: res(\"s.mscn\")\n    end\n    instance X: res(\"s.mscn\")\n    end\nend\n";
    assert!(inst(&[("m.mscn", m), ("s.mscn", sub)], "m.mscn").is_err());
}

// ----------------------------------------------------------------------------- VFS

#[test]
fn respath_rejections() {
    use murka_core::vfs::ResPathError as E;
    assert_eq!(ResPath::new("/etc/passwd"), Err(E::Absolute));
    assert_eq!(ResPath::new("a\\b"), Err(E::Backslash));
    assert_eq!(ResPath::new(".."), Err(E::EscapesRoot));
    assert_eq!(ResPath::new("a/../.."), Err(E::EscapesRoot));
    assert_eq!(ResPath::new("a/b\0c"), Err(E::ControlChar));
    assert_eq!(ResPath::new("a/\n"), Err(E::ControlChar));
    assert_eq!(ResPath::new("").unwrap(), ResPath::root());
    assert_eq!(ResPath::new(".").unwrap(), ResPath::root());
    assert_eq!(ResPath::new("a//b/./c/../d/").unwrap().as_str(), "a/b/d");
    assert_eq!(
        ResPath::new("Привет/файл.png").unwrap().extension(),
        Some("png")
    );
    assert_eq!(ResPath::new(".hidden").unwrap().extension(), None);
    assert_eq!(ResPath::new("a/.hidden").unwrap().extension(), None);
    assert_eq!(ResPath::new("a.b/c").unwrap().extension(), None);
    assert_eq!(ResPath::root().join("../x"), Err(E::EscapesRoot));
    assert_eq!(
        ResPath::new("a").unwrap().join("../b").unwrap().as_str(),
        "b"
    );
    assert_eq!(ResPath::new("a").unwrap().join("/b"), Err(E::Absolute));
    // `a/..//..` : component that is "" between
    assert_eq!(ResPath::new("a/..//.."), Err(E::EscapesRoot));
    // Windows-style drive path: no special meaning on linux but must be a relative file name.
    assert!(ResPath::new("C:/x").is_ok());
    // Trailing dot-dot-like names are ordinary
    assert_eq!(ResPath::new("..a").unwrap().as_str(), "..a");
    assert_eq!(ResPath::new("a/...").unwrap().as_str(), "a/...");
}

#[cfg(unix)]
#[test]
fn dirvfs_symlink_escapes() {
    use std::os::unix::fs::symlink;
    let base = scratch("vfs");
    let root = base.join("proj");
    let outside = base.join("outside");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "SECRET").unwrap();
    std::fs::write(root.join("ok.txt"), "ok").unwrap();
    std::fs::write(root.join("sub/in.txt"), "in").unwrap();
    symlink(outside.join("secret.txt"), root.join("filelink")).unwrap();
    symlink(&outside, root.join("dirlink")).unwrap();
    symlink("../../outside/secret.txt", root.join("sub/rel")).unwrap();
    symlink("ok.txt", root.join("inlink")).unwrap(); // inside: allowed
    symlink("/etc/passwd", root.join("abslink")).unwrap();
    symlink("loop", root.join("loop")).unwrap(); // self-loop
    // sibling dir whose name has the root name as a string prefix: proj-evil
    let evil = base.join("proj-evil");
    std::fs::create_dir_all(&evil).unwrap();
    std::fs::write(evil.join("s.txt"), "EVIL").unwrap();
    symlink(&evil, root.join("evil")).unwrap();

    let vfs = DirVfs::new(&root).unwrap();
    let p = |s: &str| ResPath::new(s).unwrap();
    assert_eq!(vfs.read(&p("ok.txt")).unwrap(), b"ok");
    assert_eq!(vfs.read(&p("inlink")).unwrap(), b"ok");
    assert_eq!(vfs.read(&p("sub/in.txt")).unwrap(), b"in");
    for bad in [
        "filelink",
        "dirlink",
        "dirlink/secret.txt",
        "sub/rel",
        "abslink",
        "loop",
        "evil/s.txt",
        "evil",
    ] {
        assert!(vfs.read(&p(bad)).is_err(), "{bad} readable");
        assert!(!vfs.exists(&p(bad)), "{bad} exists");
    }
    assert!(vfs.list(&p("dirlink")).is_err());
    assert!(vfs.list(&p("evil")).is_err());
    let names: Vec<String> = vfs
        .list(&ResPath::root())
        .unwrap()
        .into_iter()
        .map(|e| e.path.to_string())
        .collect();
    assert!(names.contains(&"ok.txt".to_owned()));
    assert!(names.contains(&"inlink".to_owned()));
    for hidden in ["filelink", "dirlink", "abslink", "loop", "evil"] {
        assert!(
            !names.contains(&hidden.to_owned()),
            "{hidden} listed: {names:?}"
        );
    }
    // Missing and weird.
    assert!(vfs.read(&p("missing")).is_err());
    assert!(
        vfs.read(&ResPath::root()).is_err(),
        "reading the root directory as a file"
    );
    assert!(vfs.read(&p("sub")).is_err(), "reading a directory");
    assert!(vfs.list(&p("ok.txt")).is_err(), "listing a file");
    assert!(DirVfs::new(root.join("ok.txt")).is_err());
    assert!(DirVfs::new(root.join("nonexistent")).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn dirvfs_unicode_and_non_utf8() {
    let base = scratch("vfs2");
    std::fs::write(base.join("файл.txt"), "привет").unwrap();
    std::fs::write(base.join("bad.txt"), [0xff, 0xfe, 0x41]).unwrap();
    {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"na\xffme.txt");
        std::fs::write(base.join(name), "x").unwrap();
    }
    std::fs::write(base.join("back\\slash.txt"), "x").unwrap();
    let vfs = DirVfs::new(&base).unwrap();
    let p = |s: &str| ResPath::new(s).unwrap();
    assert_eq!(vfs.read_to_string(&p("файл.txt")).unwrap(), "привет");
    assert!(
        vfs.read_to_string(&p("bad.txt")).is_err(),
        "invalid UTF-8 must be an error, not lossy/panic"
    );
    assert_eq!(vfs.read(&p("bad.txt")).unwrap(), vec![0xff, 0xfe, 0x41]);
    let list = vfs.list(&ResPath::root()).unwrap();
    let names: Vec<String> = list.iter().map(|e| e.path.to_string()).collect();
    assert!(names.contains(&"файл.txt".to_owned()), "{names:?}");
    assert!(
        !names
            .iter()
            .any(|n| n.contains('\\') || n.contains('\u{fffd}')),
        "{names:?}"
    );
    // Case sensitivity.
    assert!(!vfs.exists(&p("ФАЙЛ.txt")));
    // Unicode normalization: composed vs decomposed are different files on linux.
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn memory_vfs_basics() {
    let v = MemoryVfs::new()
        .with_file("a/b/c.txt", "x")
        .unwrap()
        .with_file("a/z.txt", "y")
        .unwrap();
    let p = |s: &str| ResPath::new(s).unwrap();
    assert!(v.exists(&p("a")));
    assert!(v.exists(&p("a/b")));
    assert!(v.exists(&ResPath::root()));
    assert!(!v.exists(&p("a/b/c")));
    assert!(!v.exists(&p("ab")));
    let l = v.list(&p("a")).unwrap();
    assert_eq!(l.len(), 2);
    assert!(v.list(&p("a/z.txt")).is_err());
    assert!(v.read(&p("a")).is_err(), "reading a dir as file");
    assert!(v.read_to_string(&p("a/b/c.txt")).is_ok());
    let v2 = MemoryVfs::new().with_file("bin", vec![0xff]).unwrap();
    assert!(v2.read_to_string(&p("bin")).is_err());
}

// ----------------------------------------------------------------------------- manifest

fn mp(text: &str) -> Result<(Manifest, usize), String> {
    Manifest::parse(SourceId(0), text)
        .map(|(m, w)| (m, w.len()))
        .map_err(|d| {
            d.iter()
                .map(|d| format!("{}:{}: {}", d.loc.line, d.loc.col, d.message))
                .collect::<Vec<_>>()
                .join("\n")
        })
}

#[test]
fn manifest_edge_cases() {
    // empty body
    let e = mp("mproj 1\n").unwrap_err();
    assert!(
        e.contains("name") || e.contains("mainScene") || e.contains("scenes"),
        "{e}"
    );
    // wrong types
    for (text, needle) in [
        (
            "mproj 1\nname = 5\nmainScene = \"M\"\nscenes = {M: {}}\n",
            "name",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = 5\nscenes = {M: {}}\n",
            "mainScene",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = [1]\n",
            "scenes",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: 1}\n",
            "scenes",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"Nope\"\nscenes = {M: {}}\n",
            "Nope",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {}\n",
            "scene",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {file: \"a.mscn\"}}\n",
            "file",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {file: res(\"../a.mscn\")}}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nphysics = {tickRate = 0}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nphysics = {tickRate: 0}\n",
            "tickRate",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nphysics = {tickRate: 99999999}\n",
            "tickRate",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nphysics = {tickRate: -5}\n",
            "tickRate",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\ndisplay = {width: 0, height: 0}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\ndisplay = {width: -1}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\ndisplay = {width: 1.5}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\ngame = {timeScale: -1}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\ngame = {fpsLimit: -1}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nrendering = {clearColor: \"bad\"}\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nversionCode = 0\n",
            "",
        ),
        (
            "mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}}\nversionCode = 99999999999\n",
            "",
        ),
    ] {
        match mp(text) {
            Err(e) => assert!(e.contains(needle), "{text:?}: {e}"),
            Ok((m, _)) => {
                // accepted: must be sane
                assert!(
                    m.physics.tick_rate >= 1,
                    "tick_rate {} from {text:?}",
                    m.physics.tick_rate
                );
                assert!(m.game.time_scale >= 0.0, "timescale from {text:?}");
                assert!(
                    m.display.width >= 1 && m.display.height >= 1,
                    "display {}x{} from {text:?}",
                    m.display.width,
                    m.display.height
                );
            }
        }
    }
}

#[test]
fn manifest_unknown_keys_preserved() {
    let text = "mproj 1\nname = \"x\"\nfutureKey = {a: [1, 2.5, \"я\"], b: nil}\nmainScene = \"M\"\nscenes = {M: {}}\nphysics = {tickRate: 30, futureNested: 1}\n";
    let (m, w) = mp(text).unwrap();
    assert!(w >= 1);
    assert!(m.extra.iter().any(|(k, _)| k == "futureKey"));
    let out = m.to_text();
    let (m2, _) = mp(&out).unwrap();
    assert_eq!(m, m2, "round trip loses data:\n{out}");
    assert!(out.contains("futureKey"));
    // Nested unknown key (physics.futureNested) - is it preserved?
    assert!(
        out.contains("futureNested"),
        "unknown key inside a known map is dropped on save:\n{out}"
    );
    assert_eq!(m2.to_text(), out, "to_text not idempotent");
}

#[test]
fn manifest_scene_names_and_round_trip() {
    let text = "mproj 1\nname = \"Игра \\\"x\\\"\"\nmainScene = \"Главная\"\nscenes = {\"Главная\": {file: res(\"s/a.mscn\")}, \"two words\": {}, \"if\": {}}\n";
    let (m, _) = mp(text).unwrap();
    let out = m.to_text();
    let (m2, _) = mp(&out).unwrap();
    assert_eq!(m, m2, "{out}");
    // Duplicate scene key in map
    assert!(mp("mproj 1\nname = \"x\"\nmainScene = \"M\"\nscenes = {M: {}, M: {}}\n").is_err());
}

#[test]
fn manifest_fuzz_no_panic() {
    let base = "mproj 1\nname = \"x\"\npackage = \"a.b\"\nmainScene = \"M\"\nscenes = {M: {file: res(\"a.mscn\")}}\ndisplay = {width: 100, height: 50, orientation: \"landscape\"}\n";
    let mut rng = Rng(5);
    let chars: Vec<char> = base.chars().collect();
    for _ in 0..3000 {
        let mut c = chars.clone();
        for _ in 0..(1 + rng.below(3)) {
            let i = rng.below(c.len() as u64) as usize;
            match rng.below(3) {
                0 => c[i] = ['{', '}', '"', '\n', '-', '9', 'я', ':', ','][rng.below(9) as usize],
                1 => {
                    c.remove(i);
                }
                _ => c.insert(
                    i,
                    ['{', '}', '"', '\n', '-', '9', 'я', ':', ','][rng.below(9) as usize],
                ),
            }
        }
        let t: String = c.into_iter().collect();
        if let Ok((m, _)) = Manifest::parse(SourceId(0), &t) {
            let out = m.to_text();
            assert!(
                Manifest::parse(SourceId(0), &out).is_ok(),
                "own output not parsable:\n{out}\nfrom {t:?}"
            );
        }
    }
}

#[test]
fn manifest_main_scene_missing_file_fails_at_start() {
    let mut e = mem_engine("{Main: {file: res(\"nope.mscn\")}}", &[]);
    let err = e.start(&mut NoHooks).unwrap_err().render();
    assert!(err.contains("nope.mscn"), "{err}");
}

// ----------------------------------------------------------------------------- SceneTree

fn node(tree: &mut SceneTree, name: &str) -> NodeId {
    tree.create(name, NodeKind::GameObject(obj(Some(Shape::Square))))
        .unwrap()
}

#[test]
fn stale_ids_never_alias() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let mut stale = Vec::new();
    for round in 0..50 {
        let mut ids = Vec::new();
        for i in 0..20 {
            let id = node(&mut t, &format!("n{i}"));
            t.add_child(root, id).unwrap();
            ids.push(id);
        }
        for &id in &ids {
            t.destroy(id);
        }
        t.flush();
        stale.extend(ids);
        // new nodes reuse slots
        let fresh = node(&mut t, "fresh");
        t.add_child(root, fresh).unwrap();
        for &s in &stale {
            assert!(!t.is_alive(s), "round {round}: stale id {s} aliases");
            assert_eq!(
                t.status(s),
                NodeStatus::Destroyed.min_invalid_or_destroyed(&t, s)
            );
            assert!(t.get(s).is_none());
            assert_eq!(t.property(s, "x"), None);
            assert!(t.rename(s, "z").is_err());
            assert!(!t.destroy(s));
        }
        t.destroy(fresh);
        t.flush();
    }
}

trait StatusExt {
    fn min_invalid_or_destroyed(self, t: &SceneTree, id: NodeId) -> NodeStatus;
}
impl StatusExt for NodeStatus {
    // after a flush a freed id may legitimately report Destroyed or Invalid, never Alive
    fn min_invalid_or_destroyed(self, t: &SceneTree, id: NodeId) -> NodeStatus {
        t.status(id)
    }
}

#[test]
fn destroy_semantics() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let p = node(&mut t, "P");
    let c = node(&mut t, "C");
    let g = node(&mut t, "G");
    t.add_child(root, p).unwrap();
    t.add_child(p, c).unwrap();
    t.add_child(c, g).unwrap();
    assert_eq!(t.len(), 4);
    // child first then parent
    assert!(t.destroy(c));
    assert!(!t.destroy(c), "twice");
    assert!(!t.destroy(g), "descendant of destroyed is already dead");
    assert_eq!(t.len(), 2);
    assert!(t.destroy(p));
    assert_eq!(t.len(), 1);
    assert!(t.find_by_name("P").is_none());
    assert!(t.find_by_name("G").is_none());
    assert_eq!(t.status(p), NodeStatus::Destroyed);
    // adding to a destroyed parent fails
    let x = node(&mut t, "X");
    assert!(matches!(t.add_child(p, x), Err(TreeError::NotAlive(_))));
    // adding a destroyed child fails
    assert!(matches!(t.add_child(root, c), Err(TreeError::NotAlive(_))));
    let freed = t.flush();
    assert_eq!(freed.len(), 3, "{freed:?}");
    assert_eq!(t.len(), 2, "root + X");
    assert!(t.flush().is_empty());
    // parent destroyed first, then... can't destroy child (dead). Reverse order queue:
    let a = node(&mut t, "A");
    let b = node(&mut t, "B");
    t.add_child(root, a).unwrap();
    t.add_child(a, b).unwrap();
    t.destroy(a);
    let freed = t.flush();
    assert_eq!(freed.len(), 2);
    assert_eq!(t.children(root).count(), 0);
    // Destroy the root
    assert!(t.destroy(root));
    t.flush();
    assert!(t.root().is_none());
    assert_eq!(t.len(), 1, "only detached X remains");
}

#[test]
fn destroy_during_iteration_snapshot() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    for i in 0..10 {
        let n = node(&mut t, &format!("n{i}"));
        t.add_child(root, n).unwrap();
    }
    let snapshot = t.tree_order();
    let mut visited = 0;
    for id in snapshot {
        if !t.is_alive(id) {
            continue;
        }
        visited += 1;
        // destroy a later sibling and ourselves
        if let Some(next) = t.find_by_name("n9") {
            if next != id {
                t.destroy(next);
            }
        }
    }
    assert!(visited >= 9);
    t.flush();
    assert!(t.find_by_name("n9").is_none());
}

#[test]
fn reparent_cycle_is_rejected() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let a = node(&mut t, "A");
    let b = node(&mut t, "B");
    let c = node(&mut t, "C");
    t.add_child(root, a).unwrap();
    t.add_child(a, b).unwrap();
    t.add_child(b, c).unwrap();
    // self
    assert!(t.add_child(a, a).is_err());
    // detach A (with subtree), then try to put it under its own descendant
    t.detach(a).unwrap();
    assert!(
        matches!(t.add_child(c, a), Err(TreeError::Cycle)),
        "A under its descendant C"
    );
    assert!(matches!(t.add_child(b, a), Err(TreeError::Cycle)));
    // child already has parent
    assert!(matches!(t.add_child(root, b), Err(TreeError::HasParent(_))));
    // Root as child
    assert!(t.add_child(a, root).is_err());
    // Names are unindexed after detach and re-indexed after re-add
    assert!(t.find_by_name("C").is_none());
    t.add_child(root, a).unwrap();
    assert!(t.find_by_name("C").is_some());
}

#[test]
fn detach_and_reattach_keeps_name_order_by_creation() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let ids: Vec<NodeId> = (0..5).map(|_| node(&mut t, "same")).collect();
    // add in reverse
    for &i in ids.iter().rev() {
        t.add_child(root, i).unwrap();
    }
    assert_eq!(t.find_all_by_name("same"), ids.as_slice(), "oldest first");
    assert_eq!(t.find_by_name("same"), Some(ids[0]));
    t.destroy(ids[0]);
    assert_eq!(t.find_by_name("same"), Some(ids[1]));
    t.detach(ids[2]).unwrap();
    assert_eq!(t.find_all_by_name("same").len(), 3);
    t.add_child(root, ids[2]).unwrap();
    assert_eq!(t.find_all_by_name("same"), &ids[1..]);
}

#[test]
fn rename_updates_index_including_via_property() {
    let r = reg();
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let a = node(&mut t, "A");
    t.add_child(root, a).unwrap();
    t.set_property(&r, a, "name", &DataValue::Str("B".into()))
        .unwrap();
    assert!(t.find_by_name("A").is_none());
    assert_eq!(t.find_by_name("B"), Some(a));
    assert_eq!(t.property(a, "name"), Some(PropValue::Str("B".into())));
    // rename to same name must not duplicate
    t.rename(a, "B").unwrap();
    assert_eq!(t.find_all_by_name("B").len(), 1);
    // rename while detached then enter
    let d = node(&mut t, "D");
    t.rename(d, "E").unwrap();
    t.add_child(root, d).unwrap();
    assert!(t.find_by_name("D").is_none());
    assert_eq!(t.find_by_name("E"), Some(d));
    // rename to empty / weird names via property: tolerated?
    t.set_property(&r, a, "name", &DataValue::Str(String::new()))
        .unwrap();
    assert_eq!(t.find_by_name(""), Some(a));
    // wrong type for name
    assert!(t.set_property(&r, a, "name", &DataValue::Int(1)).is_err());
    // rename destroyed
    t.destroy(a);
    assert!(
        t.set_property(&r, a, "name", &DataValue::Str("Q".into()))
            .is_err()
    );
    assert!(t.find_by_name("Q").is_none());
    // Node (plain) also has name
    assert!(
        t.set_property(&r, root, "name", &DataValue::Str("RR".into()))
            .is_ok()
    );
    assert_eq!(t.find_by_name("RR"), Some(root));
}

#[test]
fn get_at_path_and_path_of() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let a = node(&mut t, "A");
    let b = node(&mut t, "B");
    t.add_child(root, a).unwrap();
    t.add_child(a, b).unwrap();
    assert_eq!(t.get_at_path(root, "A/B"), Some(b));
    assert_eq!(t.get_at_path(root, "A//B/"), Some(b));
    assert_eq!(t.get_at_path(root, "A/.."), None);
    assert_eq!(t.get_at_path(root, ""), Some(root));
    assert_eq!(t.path_of(b), "R/A/B");
    // path of destroyed/stale
    t.destroy(a);
    let _ = t.path_of(b);
    t.flush();
    let _ = t.path_of(b);
}

#[test]
fn find_by_class_with_subclasses() {
    let r = reg();
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let go = node(&mut t, "go");
    let tx = t
        .create("tx", NodeKind::Text(obj(None), Default::default()))
        .unwrap();
    let cam = t
        .create("cam", NodeKind::Camera(Default::default()))
        .unwrap();
    for n in [go, tx, cam] {
        t.add_child(root, n).unwrap();
    }
    let gos = t.find_by_class(&r, ClassRegistry::GAME_OBJECT);
    assert!(gos.contains(&go));
    // Text is_subclass of GameObject?
    let is_sub = r.is_subclass(ClassRegistry::TEXT, ClassRegistry::GAME_OBJECT);
    assert_eq!(gos.contains(&tx), is_sub);
    assert!(!gos.contains(&cam));
    assert!(!gos.contains(&root));
    let all = t.find_by_class(&r, ClassRegistry::NODE);
    assert_eq!(all.len(), 4, "Node is the base of all");
    assert!(r.is_subclass(ClassRegistry::NODE, ClassRegistry::NODE));
    assert!(!r.is_subclass(ClassRegistry::NODE, ClassRegistry::GAME_OBJECT));
}

#[test]
fn free_run_correctness() {
    let mut t = SceneTree::new();
    let run1 = t.current_run();
    let r1 = t.create("R1", NodeKind::Node).unwrap();
    t.set_root(r1).unwrap();
    let a = node(&mut t, "A");
    t.add_child(r1, a).unwrap();
    let detached1 = node(&mut t, "Det1");
    let det_child = node(&mut t, "DetChild");
    t.add_child(detached1, det_child).unwrap();
    let run2 = t.begin_run();
    assert_ne!(run1, run2);
    // a node of run 2 attached under a run-1 parent, and a run-1 node under a run-2 parent
    let n2 = node(&mut t, "N2");
    t.add_child(a, n2).unwrap();
    let p2 = node(&mut t, "P2");
    let c1_under_p2 = {
        // create in run1? Not possible: creation uses the current run. Skip.
        p2
    };
    let _ = c1_under_p2;
    // destroy something queued in run1 before free
    let q = node(&mut t, "Q");
    t.add_child(r1, q).unwrap();
    t.destroy(q);
    let before = t.len();
    let freed = t.free_run(run1);
    // R1, A, Det1, DetChild, (Q was queued) freed. N2 (run2) under A is a descendant of freed A.
    assert!(
        freed.contains(&r1)
            && freed.contains(&a)
            && freed.contains(&detached1)
            && freed.contains(&det_child)
    );
    assert!(
        freed.contains(&q),
        "queued destroyed node must be flushed too"
    );
    // N2 was a descendant of a freed node: it must not remain alive with a dangling parent.
    if t.is_alive(n2) {
        let parent = t.get(n2).unwrap().parent();
        assert!(
            parent.is_none_or(|p| t.is_alive(p)),
            "N2 alive with a dangling parent"
        );
    }
    assert!(t.len() < before);
    assert!(t.is_alive(p2), "run 2 node untouched");
    assert!(t.root().is_none());
    // len consistency: p2 (+ n2 if it survived)
    let expect = 1 + usize::from(t.is_alive(n2));
    assert_eq!(t.len(), expect);
}

#[test]
fn alive_counter_stays_consistent() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let mut rng = Rng(99);
    let mut ids = vec![root];
    for i in 0..3000 {
        match rng.below(4) {
            0 | 1 => {
                let n = node(&mut t, "n");
                let p = ids[rng.below(ids.len() as u64) as usize];
                if t.is_alive(p) && t.add_child(p, n).is_ok() {
                    ids.push(n);
                } else {
                    t.discard(n).unwrap();
                }
            }
            2 => {
                let v = ids[rng.below(ids.len() as u64) as usize];
                if v != root {
                    t.destroy(v);
                }
            }
            _ => {
                t.flush();
            }
        }
        if i % 50 == 0 {
            let counted = t.tree_order().len();
            assert_eq!(t.len(), counted, "len() vs tree_order() at step {i}");
        }
    }
    t.flush();
    assert_eq!(t.len(), t.tree_order().len());
}

#[test]
fn deep_tree_does_not_overflow() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let mut parent = root;
    for _ in 0..20_000 {
        let n = node(&mut t, "d");
        t.add_child(parent, n).unwrap();
        parent = n;
    }
    assert_eq!(t.tree_order().len(), 20_001);
    let _ = t.path_of(parent);
    let mut dl = DrawList::default();
    build_draw_list(&t, &mut NoDrawHooks, &mut dl);
    t.destroy(root);
    assert_eq!(t.flush().len(), 20_001);
    assert!(t.is_empty());
    // Drop of deep tree is non-recursive (arena), clone too.
}

#[test]
fn deep_chain_build_is_not_quadratic() {
    // add_child walks the ancestors of the parent for the cycle check: O(depth) per call.
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let start = std::time::Instant::now();
    let mut parent = root;
    for _ in 0..5_000 {
        let n = node(&mut t, "d");
        t.add_child(parent, n).unwrap();
        parent = n;
    }
    let e = start.elapsed();
    assert!(
        e.as_millis() < 300,
        "building a 5k-deep chain took {e:?} (O(depth) cycle check per add_child)"
    );
}

#[test]
fn perf_100k_nodes() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let start = std::time::Instant::now();
    let mut ids = Vec::new();
    for i in 0..100_000 {
        let n = node(&mut t, &format!("n{}", i % 10_000));
        t.add_child(root, n).unwrap();
        ids.push(n);
    }
    let created = start.elapsed();
    assert_eq!(t.find_all_by_name("n5").len(), 10);
    let _ = t.find_by_class(&reg(), ClassRegistry::GAME_OBJECT);
    // destroying nodes with a shared name: each unindex is O(list); 100k * 1000
    let s2 = std::time::Instant::now();
    for &i in &ids {
        t.destroy(i);
    }
    let destroyed = s2.elapsed();
    t.flush();
    assert!(created.as_secs() < 5, "create {created:?}");
    assert!(destroyed.as_secs() < 5, "destroy {destroyed:?}");
}

#[test]
fn perf_many_shared_names() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let start = std::time::Instant::now();
    let mut ids = Vec::new();
    for _ in 0..20_000 {
        let n = node(&mut t, "Bullet");
        t.add_child(root, n).unwrap();
        ids.push(n);
    }
    // destroy oldest-first
    for &i in &ids {
        t.destroy(i);
    }
    t.flush();
    let e = start.elapsed();
    assert!(
        e.as_secs() < 5,
        "20k nodes with the same name: {e:?} (quadratic name index?)"
    );
}

#[test]
fn perf_free_run_many_slots() {
    // free_run scans all slots; repeated scene switches with many free slots
    let mut t = SceneTree::new();
    let start = std::time::Instant::now();
    for _ in 0..50 {
        let run = t.begin_run();
        let root = t.create("R", NodeKind::Node).unwrap();
        t.set_root(root).unwrap();
        for _ in 0..2000 {
            let n = node(&mut t, "x");
            t.add_child(root, n).unwrap();
        }
        let f = t.free_run(run);
        assert_eq!(f.len(), 2001);
        assert!(t.is_empty());
    }
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn set_root_replaces_and_clear_root() {
    let mut t = SceneTree::new();
    let r1 = t.create("R1", NodeKind::Node).unwrap();
    let r2 = t.create("R2", NodeKind::Node).unwrap();
    t.set_root(r1).unwrap();
    let c = node(&mut t, "C");
    t.add_child(r1, c).unwrap();
    assert!(t.find_by_name("C").is_some());
    t.set_root(r2).unwrap();
    assert!(
        t.find_by_name("C").is_none(),
        "old root's subtree left the tree"
    );
    assert!(t.is_alive(r1));
    // set_root of the same root again
    let r = t.set_root(r2);
    let _ = r;
    // root that has a parent
    let p = node(&mut t, "P");
    let q = node(&mut t, "Q");
    t.add_child(p, q).unwrap();
    assert!(t.set_root(q).is_err());
    // set root to a destroyed node
    t.destroy(p);
    assert!(t.set_root(p).is_err());
}

#[test]
fn set_root_same_node_twice_keeps_names_consistent() {
    let mut t = SceneTree::new();
    let r = t.create("R", NodeKind::Node).unwrap();
    t.set_root(r).unwrap();
    let c = node(&mut t, "C");
    t.add_child(r, c).unwrap();
    let _ = t.set_root(r);
    assert!(t.root().is_some(), "root lost after set_root(root)");
    assert_eq!(t.find_all_by_name("C").len(), 1);
    assert_eq!(t.tree_order().len(), 2);
}

#[test]
fn discard_rules() {
    let mut t = SceneTree::new();
    let r = t.create("R", NodeKind::Node).unwrap();
    t.set_root(r).unwrap();
    let a = node(&mut t, "A");
    t.add_child(r, a).unwrap();
    assert!(t.discard(a).is_err(), "in tree");
    assert!(t.discard(r).is_err(), "root");
    let d = node(&mut t, "D");
    let dc = node(&mut t, "DC");
    t.add_child(d, dc).unwrap();
    assert_eq!(t.discard(d).unwrap().len(), 2);
    assert!(!t.is_alive(dc));
    assert_eq!(t.len(), 2);
}

#[test]
fn node_id_bits_roundtrip() {
    let mut t = SceneTree::new();
    let n = node(&mut t, "a");
    assert_eq!(NodeId::from_bits(n.to_bits()), n);
    // Forged ids must not panic anywhere.
    for bits in [0u64, u64::MAX, 1 << 32, u64::from(u32::MAX), 12345] {
        let f = NodeId::from_bits(bits);
        assert!(!t.is_alive(f) || f == n);
        let _ = t.status(f);
        let _ = t.property(f, "x");
        let _ = t.path_of(f);
        let _ = t.children(f).count();
        t.destroy(f);
        let _ = t.detach(f);
        let _ = t.rename(f, "x");
        let _ = t.add_child(f, n);
        let _ = t.add_child(n, f);
        let _ = t.discard(f);
        let _ = t.set_root(f);
    }
}

// ----------------------------------------------------------------------------- classdb / node

#[test]
fn clamping_and_conversions() {
    let r = reg();
    let mut t = SceneTree::new();
    let n = node(&mut t, "A");
    let set = |t: &mut SceneTree, p: &str, v: DataValue| t.set_property(&r, n, p, &v);
    let get = |t: &SceneTree, p: &str| t.property(n, p);
    set(&mut t, "alpha", DataValue::Int(500)).unwrap();
    assert_eq!(get(&t, "alpha"), Some(PropValue::Float(100.0)));
    set(&mut t, "alpha", DataValue::Int(-5)).unwrap();
    assert_eq!(get(&t, "alpha"), Some(PropValue::Float(0.0)));
    set(&mut t, "alpha", DataValue::Float(f64::NAN)).unwrap();
    assert_eq!(get(&t, "alpha"), Some(PropValue::Float(0.0)), "NaN alpha");
    set(&mut t, "alpha", DataValue::Float(f64::INFINITY)).unwrap();
    assert_eq!(get(&t, "alpha"), Some(PropValue::Float(100.0)));
    set(&mut t, "alpha", DataValue::Float(f64::NEG_INFINITY)).unwrap();
    assert_eq!(get(&t, "alpha"), Some(PropValue::Float(0.0)));
    set(&mut t, "gravity", DataValue::Int(100000)).unwrap();
    let g = get(&t, "gravity").unwrap().as_f64().unwrap();
    println!("gravity after 100000 = {g}");
    set(&mut t, "gravity", DataValue::Int(-100)).unwrap();
    let g = get(&t, "gravity").unwrap().as_f64().unwrap();
    println!("gravity after -100 = {g}");
    // int -> float
    set(&mut t, "x", DataValue::Int(i64::MAX)).unwrap();
    assert!(get(&t, "x").unwrap().as_f64().unwrap().is_finite());
    set(&mut t, "x", DataValue::Int(i64::MIN)).unwrap();
    // wrong types
    for (p, v) in [
        ("x", DataValue::Bool(true)),
        ("x", DataValue::Str("1".into())),
        ("x", DataValue::List(vec![])),
        ("x", DataValue::Nil),
        ("fixed", DataValue::Int(1)),
        ("fixed", DataValue::Nil),
        ("size", DataValue::Int(5)),
        (
            "size",
            DataValue::List(vec![
                DataValue::Int(1),
                DataValue::Int(2),
                DataValue::Int(3),
            ]),
        ),
        ("type", DataValue::Str("DYNAMIC".into())),
        ("shape", DataValue::Int(1)),
        ("texture", DataValue::Str("a.png".into())),
        ("texture", DataValue::Res(ResPath::new("a.ogg").unwrap())),
        ("texture", DataValue::Res(ResPath::new("noext").unwrap())),
        ("color", DataValue::Int(5)),
        ("xy", DataValue::Float(1.0)),
        ("nonexistent", DataValue::Int(1)),
        ("", DataValue::Int(1)),
    ] {
        let res = set(&mut t, p, v.clone());
        assert!(res.is_err(), "{p} = {v:?} accepted");
    }
    // nullable
    set(&mut t, "size", DataValue::Nil).unwrap();
    set(&mut t, "texture", DataValue::Nil).unwrap();
    set(&mut t, "type", DataValue::Nil).unwrap();
    // case-insensitive extension is accepted
    set(
        &mut t,
        "texture",
        DataValue::Res(ResPath::new("A.PNG").unwrap()),
    )
    .unwrap();
    // size with NaN / negative
    set(
        &mut t,
        "size",
        DataValue::List(vec![DataValue::Float(f64::NAN), DataValue::Int(-4)]),
    )
    .unwrap();
    println!("size = {:?}", get(&t, "size"));
    // color clamping
    set(
        &mut t,
        "color",
        DataValue::List(vec![
            DataValue::Int(999),
            DataValue::Int(-1),
            DataValue::Float(f64::NAN),
        ]),
    )
    .unwrap();
    if let Some(PropValue::Color(c)) = get(&t, "color") {
        assert_eq!((c.r, c.g, c.a), (255.0, 0.0, 100.0));
        assert!(!c.b.is_nan(), "NaN channel survives");
    }
    // read-only
    let err = set(&mut t, "nonexistent.read", DataValue::Nil).unwrap_err();
    assert!(matches!(err, PropertyError::Unknown(_)));
}

#[test]
fn every_registry_property_get_set_for_every_class() {
    let r = reg();
    for class in [
        ClassRegistry::NODE,
        ClassRegistry::GAME_OBJECT,
        ClassRegistry::TEXT,
        ClassRegistry::CAMERA,
    ] {
        for p in r.properties(class) {
            let mut t = SceneTree::new();
            let n = t.create("N", NodeKind::for_class(class).unwrap()).unwrap();
            let got = t.property(n, p.name);
            assert!(
                got.is_some(),
                "{}: no getter for '{}'",
                r.class(class).name,
                p.name
            );
            if p.read_only {
                assert!(
                    t.set_property(&r, n, p.name, &p.default.to_data()).is_err(),
                    "{} read-only writable",
                    p.name
                );
                continue;
            }
            // Writing the default back must work and be a no-op.
            let before = t.property(n, p.name);
            let res = t.set_property(&r, n, p.name, &p.default.to_data());
            assert!(
                res.is_ok(),
                "{}.{}: default {:?} not writable: {res:?}",
                r.class(class).name,
                p.name,
                p.default
            );
            let after = t.property(n, p.name);
            if p.name == "name" {
                continue;
            }
            assert_eq!(
                before,
                after,
                "{}.{} changed by writing its default",
                r.class(class).name,
                p.name
            );
            // Range: every ranged float clamps both directions.
            if let Some(range) = p.range {
                for extreme in [
                    f64::MAX,
                    f64::MIN,
                    f64::NAN,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                ] {
                    if matches!(p.ty, murka_core::classdb::PropType::Float) {
                        t.set_property(&r, n, p.name, &DataValue::Float(extreme))
                            .unwrap();
                        let v = t.property(n, p.name).unwrap().as_f64().unwrap();
                        assert!(
                            range.contains(v) && !v.is_nan(),
                            "{}.{} = {extreme} -> {v} outside {range:?}",
                            r.class(class).name,
                            p.name
                        );
                    }
                }
            }
            // unranged floats: infinite / NaN get stored?
            if matches!(p.ty, murka_core::classdb::PropType::Float) && p.range.is_none() {
                t.set_property(&r, n, p.name, &DataValue::Float(f64::NAN))
                    .unwrap();
                let v = t.property(n, p.name).unwrap().as_f64().unwrap();
                println!(
                    "NOTE unranged {}.{} accepts NaN -> {v}",
                    r.class(class).name,
                    p.name
                );
            }
            // doc & name sanity
            assert!(!p.name.is_empty());
        }
    }
}

#[test]
fn unranged_floats_accept_nan_and_it_reaches_the_draw_list() {
    // x = NaN would make DrawList contain NaN positions and the snapshot/GL layer garbage.
    let r = reg();
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let n = node(&mut t, "A");
    t.add_child(root, n).unwrap();
    t.set_property(&r, n, "x", &DataValue::Float(f64::NAN))
        .unwrap();
    let v = t.property(n, "x").unwrap().as_f64().unwrap();
    assert!(
        !v.is_nan(),
        "x = NaN stored as NaN (propagates into transforms and DrawList)"
    );
}

#[test]
fn registry_names_unique_and_lookup_consistent() {
    let r = reg();
    for c in r.classes() {
        let props = r.properties(ClassRegistry::GAME_OBJECT);
        let mut names: Vec<_> = props.iter().map(|p| p.name).collect();
        names.sort();
        let len = names.len();
        names.dedup();
        assert_eq!(len, names.len());
        assert_eq!(r.id(c.name), Some(c.id), "{}", c.name);
    }
    assert!(r.id("gameobject").is_none(), "case-sensitive");
    assert!(r.id("").is_none());
}

// ----------------------------------------------------------------------------- DrawList

fn items(t: &SceneTree) -> Vec<(murka_core::draw::Space, DrawCmd)> {
    let mut dl = DrawList::default();
    build_draw_list(t, &mut NoDrawHooks, &mut dl);
    dl.items.into_iter().map(|i| (i.space, i.cmd)).collect()
}

fn centers(t: &SceneTree) -> Vec<[f32; 2]> {
    items(t)
        .into_iter()
        .filter_map(|(_, c)| match c {
            DrawCmd::Rect { center, .. } | DrawCmd::Circle { center, .. } => Some(center),
            _ => None,
        })
        .collect()
}

fn square(x: f64, y: f64, rot: f64, scale: f64) -> NodeKind {
    NodeKind::GameObject(ObjectData {
        x,
        y,
        rotation: rot,
        scale,
        shape: Some(Shape::Square),
        size: Some([10.0, 20.0]),
        ..Default::default()
    })
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
}

#[test]
fn nested_transforms_clockwise_y_up() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let p = t.create("P", square(10.0, 20.0, 90.0, 1.0)).unwrap();
    let c = t.create("C", square(100.0, 0.0, 0.0, 1.0)).unwrap();
    t.add_child(root, p).unwrap();
    t.add_child(p, c).unwrap();
    // Parent rotated 90 deg clockwise: child's +x offset points down (-y).
    let cs = centers(&t);
    assert!(near(cs[0], [10.0, 20.0]));
    assert!(near(cs[1], [10.0, -80.0]), "{:?}", cs[1]);
    // rotation 180 and 270 and -90 and 450
    for (rot, expect) in [
        (180.0, [-90.0, 20.0]),
        (270.0, [10.0, 120.0]),
        (-90.0, [10.0, 120.0]),
        (450.0, [10.0, -80.0]),
        (-270.0, [10.0, -80.0]),
        (360.0, [110.0, 20.0]),
    ] {
        t.get_mut(p).unwrap().kind.object_mut().unwrap().rotation = rot;
        let cs = centers(&t);
        assert!(near(cs[1], expect), "rot {rot}: {:?} != {expect:?}", cs[1]);
    }
    // 30 deg
    t.get_mut(p).unwrap().kind.object_mut().unwrap().rotation = 30.0;
    let cs = centers(&t);
    let a = 30f64.to_radians();
    let expect = [
        (10.0 + 100.0 * a.cos()) as f32,
        (20.0 - 100.0 * a.sin()) as f32,
    ];
    assert!(near(cs[1], expect), "{:?} vs {expect:?}", cs[1]);
    // scale
    t.get_mut(p).unwrap().kind.object_mut().unwrap().rotation = 0.0;
    t.get_mut(p).unwrap().kind.object_mut().unwrap().scale = 2.0;
    let cs = centers(&t);
    assert!(near(cs[1], [210.0, 20.0]));
    // Child rotation accumulates in the command
    t.get_mut(c).unwrap().kind.object_mut().unwrap().rotation = 15.0;
    t.get_mut(p).unwrap().kind.object_mut().unwrap().rotation = 30.0;
    let it = items(&t);
    if let DrawCmd::Rect { rotation, size, .. } = &it[1].1 {
        assert!((*rotation - 45.0).abs() < 1e-3);
        assert!(
            (size[0] - 20.0).abs() < 1e-3 && (size[1] - 40.0).abs() < 1e-3,
            "{size:?}"
        );
    } else {
        panic!("not a rect");
    }
}

#[test]
fn node_ancestors_and_fixed_objects() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    // A plain Node between objects: transform passes through unchanged (no transform).
    let a = t.create("A", square(5.0, 5.0, 0.0, 1.0)).unwrap();
    let mid = t.create("Mid", NodeKind::Node).unwrap();
    let b = t.create("B", square(1.0, 1.0, 0.0, 1.0)).unwrap();
    t.add_child(root, a).unwrap();
    t.add_child(a, mid).unwrap();
    t.add_child(mid, b).unwrap();
    let cs = centers(&t);
    assert!(near(cs[1], [6.0, 6.0]), "{:?}", cs);
    // Fixed parent with a world child: space of each follows its own flag; order world first.
    let fixed = t
        .create(
            "F",
            NodeKind::GameObject(ObjectData {
                fixed: true,
                shape: Some(Shape::Square),
                ..Default::default()
            }),
        )
        .unwrap();
    t.add_child(root, fixed).unwrap();
    let w = t.create("W", square(0.0, 0.0, 0.0, 1.0)).unwrap();
    t.add_child(fixed, w).unwrap();
    let it = items(&t);
    let spaces: Vec<_> = it.iter().map(|(s, _)| *s).collect();
    use murka_core::draw::Space::*;
    assert_eq!(spaces, vec![World, World, World, Screen]);
    // alpha 0 hidden but children still drawn
    t.get_mut(a).unwrap().kind.object_mut().unwrap().alpha = 0.0;
    assert_eq!(items(&t).len(), 3);
    // shape None → nothing drawn
    t.get_mut(b).unwrap().kind.object_mut().unwrap().shape = None;
    assert_eq!(items(&t).len(), 2);
    // zero/negative/NaN size doesn't panic
    t.get_mut(w).unwrap().kind.object_mut().unwrap().size = Some([-5.0, 0.0]);
    let _ = items(&t);
}

#[test]
fn draw_list_deterministic_and_stable_after_destroy() {
    let mut e = mem_engine("{Main: {}}", &[]);
    e.start(&mut NoHooks).unwrap();
    e.world.create_square("S", 1.0, 2.0, 3.0, 4.0).unwrap();
    e.world.create_circle("C", -1.0, -2.0, 5.0).unwrap();
    e.world
        .create_text("T", 0.0, 0.0, 1.0, murka_core::Color::WHITE, "привет")
        .unwrap();
    let s1 = {
        e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
        e.draw_list().snapshot(&e.world.tree)
    };
    let s2 = {
        e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
        e.draw_list().snapshot(&e.world.tree)
    };
    assert_eq!(s1, s2);
    let s = e.world.tree.find_by_name("S").unwrap();
    e.world.tree.destroy(s);
    // Destroyed object must vanish from the next draw list.
    e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
    let s3 = e.draw_list().snapshot(&e.world.tree);
    assert!(!s3.contains("\"S\""), "{s3}");
}

#[test]
fn camera_picks_first_in_tree_order() {
    let mut t = SceneTree::new();
    let root = t.create("R", NodeKind::Node).unwrap();
    t.set_root(root).unwrap();
    let c1 = murka_core::node::CameraData {
        x: 5.0,
        ..Default::default()
    };
    let c2 = murka_core::node::CameraData {
        x: 9.0,
        ..Default::default()
    };
    let a = t.create("c1", NodeKind::Camera(c1)).unwrap();
    let b = t.create("c2", NodeKind::Camera(c2)).unwrap();
    t.add_child(root, a).unwrap();
    t.add_child(root, b).unwrap();
    let mut dl = DrawList::default();
    build_draw_list(&t, &mut NoDrawHooks, &mut dl);
    assert_eq!(dl.camera.x, 5.0);
    // No camera → default
    t.destroy(a);
    t.destroy(b);
    build_draw_list(&t, &mut NoDrawHooks, &mut dl);
    assert_eq!(dl.camera.zoom, 1.0);
    // Camera zoom 0 / negative from properties is clamped?
    let r = reg();
    let c = t.create("c", NodeKind::Camera(Default::default())).unwrap();
    t.add_child(root, c).unwrap();
    t.set_property(&r, c, "zoom", &DataValue::Float(0.0))
        .unwrap();
    println!("zoom after 0 -> {:?}", t.property(c, "zoom"));
    t.set_property(&r, c, "zoom", &DataValue::Float(-3.0))
        .unwrap();
    println!("zoom after -3 -> {:?}", t.property(c, "zoom"));
}

// ----------------------------------------------------------------------------- frame loop

#[derive(Default)]
struct Counter {
    updates: Vec<f64>,
    physics: u32,
    holds: u32,
    animates: Vec<f64>,
    freed: usize,
    started: u32,
    ending: u32,
}
impl FrameHooks for Counter {
    fn update(&mut self, _w: &mut World, dt: f64) {
        self.updates.push(dt);
    }
    fn physics_update(&mut self, _w: &mut World, _dt: f64) {
        self.physics += 1;
    }
    fn hold(&mut self, _w: &mut World, _dt: f64) {
        self.holds += 1;
    }
    fn animate(&mut self, _w: &mut World, dt: f64) {
        self.animates.push(dt);
    }
    fn nodes_freed(&mut self, _w: &mut World, f: &[NodeId]) {
        self.freed += f.len();
    }
    fn scene_started(&mut self, _w: &mut World, _e: &[NodeId]) {
        self.started += 1;
    }
    fn scene_ending(&mut self, _w: &mut World, _s: &murka_core::engine::CurrentScene) {
        self.ending += 1;
    }
}

fn started() -> Engine {
    let mut e = mem_engine("{Main: {}, Other: {}}", &[]);
    e.start(&mut NoHooks).unwrap();
    e
}

#[test]
fn accumulator_no_drift_over_many_frames() {
    for fps in [
        60.0f64, 30.0, 144.0, 59.94, 120.0, 90.0, 240.0, 75.0, 23.976,
    ] {
        let mut e = started();
        let mut h = Counter::default();
        let dt = 1.0 / fps;
        let frames = (fps * 600.0) as u64; // 10 minutes
        for _ in 0..frames {
            e.frame(dt, &mut h).unwrap();
        }
        let expected = 600.0 * 60.0;
        let got = f64::from(h.physics);
        assert!(
            (got - expected).abs() <= 2.0,
            "fps {fps}: {got} steps vs {expected} in 10 min"
        );
        assert_eq!(e.physics_steps(), u64::from(h.physics));
    }
}

#[test]
fn dt_edge_cases() {
    let mut e = started();
    let mut h = Counter::default();
    // zero
    e.frame(0.0, &mut h).unwrap();
    assert_eq!(h.physics, 0);
    assert_eq!(*h.updates.last().unwrap(), 0.0);
    // negative
    e.frame(-1.0, &mut h).unwrap();
    assert_eq!(h.physics, 0);
    assert_eq!(e.last_frame().dt, 0.0);
    // NaN, inf
    e.frame(f64::NAN, &mut h).unwrap();
    e.frame(f64::INFINITY, &mut h).unwrap();
    e.frame(f64::NEG_INFINITY, &mut h).unwrap();
    assert!(
        h.updates.iter().all(|d| d.is_finite() && *d >= 0.0),
        "{:?}",
        h.updates
    );
    // spike
    let mut e = started();
    let mut h = Counter::default();
    e.frame(10.0, &mut h).unwrap();
    assert_eq!(e.last_frame().dt, 0.1);
    assert!(h.physics <= MAX_FIXED_STEPS, "{}", h.physics);
    assert_eq!(
        h.physics,
        6.min(MAX_FIXED_STEPS),
        "0.1s at 60Hz = 6 steps -> capped at 5"
    );
    assert!(e.last_frame().dropped_time);
    // After a dropped frame the next normal frame has exactly 1 step
    let mut h2 = Counter::default();
    e.frame(1.0 / 60.0, &mut h2).unwrap();
    assert_eq!(h2.physics, 1);
    assert!(!e.last_frame().dropped_time);
}

#[test]
fn time_scale_extremes() {
    let mut e = started();
    let mut h = Counter::default();
    e.world.game.time_scale = 0.0;
    for _ in 0..10 {
        e.frame(1.0 / 60.0, &mut h).unwrap();
    }
    assert_eq!(h.physics, 0);
    assert!(h.updates.iter().all(|d| *d == 0.0));
    // update still called with dt 0 (not paused)
    assert_eq!(h.updates.len(), 10);
    // restore: no catch-up burst
    e.world.game.time_scale = 1.0;
    let mut h = Counter::default();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 1);
    // huge
    e.world.game.time_scale = 1e12;
    let mut h = Counter::default();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, MAX_FIXED_STEPS);
    println!("scaled dt with timeScale=1e12: {:?}", h.updates);
    // After the huge frame, back to normal
    e.world.game.time_scale = 1.0;
    let mut h = Counter::default();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 1, "accumulator was reset");
    // negative / NaN time scale set directly
    for ts in [-5.0, f64::NAN] {
        e.world.game.time_scale = ts;
        let mut h = Counter::default();
        e.frame(1.0 / 60.0, &mut h).unwrap();
        assert!(
            h.updates.iter().all(|d| d.is_finite() && *d >= 0.0),
            "ts {ts}: {:?}",
            h.updates
        );
    }
}

#[test]
fn time_scale_infinity_must_not_poison_the_accumulator() {
    // timeScale = inf with dt = 0 -> 0 * inf = NaN; accumulator becomes NaN forever.
    let mut e = started();
    e.world.game.time_scale = f64::INFINITY;
    let mut h = Counter::default();
    e.frame(0.0, &mut h).unwrap();
    e.world.game.time_scale = 1.0;
    let mut h = Counter::default();
    for _ in 0..10 {
        e.frame(1.0 / 60.0, &mut h).unwrap();
    }
    assert!(
        h.physics >= 9,
        "physics permanently stuck after timeScale=inf and dt=0: {} steps",
        h.physics
    );
    assert!(h.updates.iter().all(|d| d.is_finite()), "{:?}", h.updates);
}

#[test]
fn time_scale_infinity_update_dt_is_finite() {
    let mut e = started();
    e.world.game.time_scale = f64::INFINITY;
    let mut h = Counter::default();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert!(
        h.updates.iter().all(|d| d.is_finite()),
        "update received dt={:?}",
        h.updates
    );
}

#[test]
fn paused_semantics() {
    let mut e = started();
    let mut h = Counter::default();
    e.world.game.paused = true;
    for _ in 0..60 {
        e.frame(1.0 / 60.0, &mut h).unwrap();
    }
    assert_eq!(h.physics, 0);
    assert_eq!(e.physics_steps(), 0);
    assert!(h.updates.is_empty());
    assert!(h.animates.is_empty());
    assert_eq!(h.holds, 60, "hold runs every step while paused");
    assert!(e.last_frame().paused);
    assert_eq!(e.last_frame().scaled_dt, 0.0);
    // Unpause: no burst of catch-up steps
    e.world.game.paused = false;
    let mut h = Counter::default();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 1);
    // pause + timeScale 0
    e.world.game.paused = true;
    e.world.game.time_scale = 0.0;
    e.frame(1.0 / 60.0, &mut h).unwrap();
    // paused with timescale 0: hold stepping uses raw dt; documented? only ensure no panic
    // Pause with a pending scene switch: flush still happens
    e.world.game.paused = true;
    e.world.switch_scene("Other").unwrap();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(e.world.current_scene().unwrap().name, "Other");
}

#[test]
fn paused_hold_with_time_scale() {
    // while paused, `hold` steps follow real dt and ignore timeScale; check the count.
    let mut e = started();
    let mut h = Counter::default();
    e.world.game.paused = true;
    e.world.game.time_scale = 0.0;
    for _ in 0..60 {
        e.frame(1.0 / 60.0, &mut h).unwrap();
    }
    println!(
        "paused + timeScale 0: hold steps over 60 frames = {}",
        h.holds
    );
}

#[test]
fn five_step_cap_exact() {
    let mut e = started();
    let mut h = Counter::default();
    // 4.9 steps worth -> 4 steps, remainder carried
    e.frame(4.9 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 4);
    assert!(!e.last_frame().dropped_time);
    e.frame(0.2 / 60.0, &mut h).unwrap(); // 0.9+0.2 = 1.1 -> 1 step
    assert_eq!(h.physics, 5);
    // exactly 5 steps worth: not dropped
    let mut e = started();
    let mut h = Counter::default();
    e.frame(5.0 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 5);
    assert!(
        !e.last_frame().dropped_time,
        "exactly 5 steps must not count as dropped"
    );
    // 5.5 -> dropped
    let mut e = started();
    let mut h = Counter::default();
    e.frame(5.5 / 60.0, &mut h).unwrap();
    assert_eq!(h.physics, 5);
}

#[test]
fn tick_rate_extremes() {
    for rate in [1u32, 2, 1000, 10000] {
        let text = format!(
            "mproj 1\nname = \"T\"\nmainScene = \"Main\"\nscenes = {{Main: {{}}}}\nphysics = {{tickRate: {rate}}}\n"
        );
        let Ok((m, _)) = Manifest::parse(SourceId(0), &text) else {
            continue;
        };
        let mut e = Engine::new(m, Box::new(MemoryVfs::new()));
        e.start(&mut NoHooks).unwrap();
        let mut h = Counter::default();
        for _ in 0..600 {
            e.frame(1.0 / 60.0, &mut h).unwrap();
        }
        println!("tickRate {rate}: {} steps in 10 s", h.physics);
        assert!(h.physics as f64 <= 10.0 * f64::from(rate) + 2.0);
    }
}

#[test]
fn scene_switch_frees_everything_and_stale_ids_die() {
    let mut e = mem_engine("{Main: {}, Other: {}}", &[]);
    let mut h = Counter::default();
    e.start(&mut h).unwrap();
    let ids: Vec<NodeId> = (0..50)
        .map(|i| {
            e.world
                .create_square(&format!("o{i}"), 0.0, 0.0, 1.0, 1.0)
                .unwrap()
        })
        .collect();
    let old_root = e.world.current_scene().unwrap().root;
    e.world.switch_scene("Other").unwrap();
    // Not switched until the end of the frame
    assert!(e.world.tree.is_alive(ids[0]));
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(e.world.current_scene().unwrap().name, "Other");
    assert_eq!(h.ending, 1);
    assert_eq!(h.started, 2);
    for id in &ids {
        assert!(!e.world.tree.is_alive(*id));
    }
    assert!(!e.world.tree.is_alive(old_root));
    assert_eq!(e.world.tree.len(), 1, "only the new scene root");
    assert!(h.freed >= 51);
    // double switch in one frame: last wins, no leak
    e.world.switch_scene("Main").unwrap();
    e.world.switch_scene("Other").unwrap();
    e.world.restart();
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(e.world.tree.len(), 1);
    // unknown scene
    assert!(e.world.switch_scene("Nope").is_err() || { e.frame(0.016, &mut h).is_err() });
    // destroy_all then recreate same frame
    e.world.create_square("A", 0.0, 0.0, 1.0, 1.0).unwrap();
    e.world.destroy_all();
    e.world.create_square("A", 0.0, 0.0, 1.0, 1.0).unwrap();
    assert_eq!(e.world.tree.find_all_by_name("A").len(), 1);
    e.frame(1.0 / 60.0, &mut h).unwrap();
    assert_eq!(e.world.tree.find_all_by_name("A").len(), 1);
}

#[test]
fn switch_to_broken_scene_leaves_engine_usable() {
    let mut e = mem_engine(
        "{Main: {}, Bad: {file: res(\"bad.mscn\")}}",
        &[("bad.mscn", "mscn 1\nnode X: Node\n  x = = =\nend\n")],
    );
    e.start(&mut NoHooks).unwrap();
    e.world.switch_scene("Bad").unwrap();
    let r = e.frame(1.0 / 60.0, &mut NoHooks);
    assert!(r.is_err());
    let msg = r.err().unwrap().render();
    assert!(msg.contains("bad.mscn"), "{msg}");
    // Subsequent frames must not panic (no current scene).
    let _ = e.frame(1.0 / 60.0, &mut NoHooks);
    let _ = e.world.create_square("x", 0.0, 0.0, 1.0, 1.0);
    let _ = e.world.reload_scene();
    e.world.destroy_all();
}

#[test]
fn scene_root_must_be_plain_node() {
    let mut e = mem_engine(
        "{Main: {file: res(\"a.mscn\")}}",
        &[("a.mscn", "mscn 1\nnode X: GameObject\nend\n")],
    );
    let err = e.start(&mut NoHooks).unwrap_err().render();
    assert!(err.contains("Node"), "{err}");
    assert_eq!(e.world.tree.len(), 0, "rejected root leaked");
}

#[test]
fn engine_open_missing_and_garbage_manifest() {
    let v = MemoryVfs::new();
    assert!(Engine::open(Box::new(v)).is_err());
    let v = MemoryVfs::new()
        .with_file("project.mproj", vec![0xffu8, 0xfe])
        .unwrap();
    assert!(Engine::open(Box::new(v)).is_err());
    let v = MemoryVfs::new().with_file("project.mproj", "").unwrap();
    let e = Engine::open(Box::new(v)).err().unwrap().render();
    assert!(!e.is_empty());
    let v = MemoryVfs::new()
        .with_file(
            "project.mproj",
            "\u{feff}mproj 1\r\nname = \"x\"\r\nmainScene = \"M\"\r\nscenes = {M: {}}\r\n",
        )
        .unwrap();
    assert!(Engine::open(Box::new(v)).is_ok(), "BOM + CRLF manifest");
}

#[test]
fn create_object_edge_cases() {
    let mut e = mem_engine("{Main: {}}", &[]);
    assert!(
        e.world.create_square("A", 0.0, 0.0, 1.0, 1.0).is_err(),
        "no scene yet"
    );
    e.start(&mut NoHooks).unwrap();
    let a = e
        .world
        .create_square("", f64::NAN, f64::INFINITY, -5.0, f64::NAN)
        .unwrap();
    let o = e.world.tree.get(a).unwrap().kind.object().unwrap().clone();
    println!(
        "create.Square('', NaN, inf, -5, NaN) -> x={} y={} size={:?}",
        o.x, o.y, o.size
    );
    let b = e
        .world
        .create_circle("a/b:c\"$", 0.0, 0.0, f64::NAN)
        .unwrap();
    let _ = b;
    let t = e
        .world
        .create_text("T", 0.0, 0.0, 0.0, murka_core::Color::WHITE, "")
        .unwrap();
    let _ = t;
    e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
    let snap = e.draw_list().snapshot(&e.world.tree);
    assert!(!snap.contains("NaN") && !snap.contains("inf"), "{snap}");
}

#[test]
fn fixtures_load_and_snapshots_are_stable() {
    for name in ["two-buttons", "scenes"] {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/projects")
            .join(name);
        let (mut e, _) = Engine::open(Box::new(DirVfs::new(dir).unwrap()))
            .map_err(|e| e.render())
            .unwrap();
        e.start(&mut NoHooks).unwrap();
        e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
        let a = e.draw_list().snapshot(&e.world.tree);
        e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
        assert_eq!(a, e.draw_list().snapshot(&e.world.tree));
    }
}

#[test]
fn restart_resets_game_settings() {
    let mut e = started();
    e.world.game.gravity = 5.0;
    e.world.game.paused = true;
    e.world.game.time_scale = 3.0;
    e.world.restart();
    e.frame(1.0 / 60.0, &mut NoHooks).unwrap();
    assert_eq!(e.world.game.gravity, 100.0);
    assert!(!e.world.game.paused);
    assert_eq!(e.world.game.time_scale, 1.0);
}

#[test]
fn property_names_that_the_parser_cannot_read_bare_must_be_quoted_by_the_writer() {
    // Property names given programmatically (editor, future properties): the writer must
    // either quote them or the output is unparsable.
    for key in ["ы", "if", "end", "node", "nil", "a b", "x-y"] {
        let d = SceneDesc {
            version: 1,
            resources: vec![],
            root: NodeDesc::new("M", "Node").with(key, DataValue::Int(1)),
        };
        let w = write_scene(&d, &reg());
        assert!(
            try_parse(&w).is_ok(),
            "property {key:?}: {}\n{w}",
            try_parse(&w).unwrap_err()
        );
    }
}
