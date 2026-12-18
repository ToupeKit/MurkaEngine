//! `.mscn` parsing, canonical writing and diagnostics (`docs/mscn.md`).

use murka_core::format::{NodeDesc, NodeSource, PropertyDesc, SceneDesc, parse_scene, write_scene};
use murka_core::{ClassRegistry, DataValue, ResPath};
use murka_lang::{SourceId, SourceMap, render_diagnostics};

fn parse(text: &str) -> SceneDesc {
    match parse_scene(SourceId(0), text) {
        Ok(desc) => desc,
        Err(d) => {
            let mut sources = SourceMap::new();
            sources.add("test.mscn", text);
            panic!("{}", render_diagnostics(&d, &sources));
        }
    }
}

/// The first error as `line:col: message`.
fn error(text: &str) -> String {
    let d = parse_scene(SourceId(0), text).expect_err("expected an error");
    format!("{}:{}: {}", d[0].loc.line, d[0].loc.col, d[0].message)
}

fn write(desc: &SceneDesc) -> String {
    write_scene(desc, &ClassRegistry::builtin())
}

/// Canonical text: parse → write gives the same text, and parse(write(x)) == x.
const CANONICAL: &str = r##"mscn 1

resource gold = "#ffd700"
resource frames = [
    "sprites/cat_0001.png",
    "sprites/cat_0002.png",
    "sprites/cat_0003.png",
    "sprites/cat_0004.png",
]

node Main: Node
    node Background: GameObject
        size = [1280.0, 720.0]
        texture = res("sprites/sky.png")
        fixed = true
    end
    node "Score Label": Text
        x = -500.0
        y = 300.0
        color = $gold
        text = "Score: \"0\"\n"
    end

    node Player: GameObject
        x = 160.0
        y = 400.0
        rotation = -45.5
        alpha = 50.0
        color = RGBA(255, 128, 0, 75)
        type = "dynamic"
        body.canRotate = false
        groundCheck.angle = 30.0
        script = res("scripts/player.murka")
        class = "Player"
        fields
            speed = 250.0
            lives = 3
            tags = {first: true, "two words": nil}
        end

        node Hat: GameObject
            y = 60.0
            shape = "Circle"
        end
    end

    instance Enemy1: res("scenes/enemy.mscn")
        x = 600
        override "Look"
            alpha = 10
            fields
                angry = true
            end
        end

        node Extra: GameObject
        end
    end

    instance Enemy2: res("scenes/enemy.mscn")
        x = 900
    end
    node Cam: Camera
        zoom = 2.0
        limit.left = 0.0
        futureProperty = "kept"
    end
end
"##;

#[test]
fn canonical_text_round_trips() {
    let desc = parse(CANONICAL);
    let written = write(&desc);
    assert_eq!(written, CANONICAL);
    assert_eq!(parse(&written), desc);
}

#[test]
fn structure_of_parsed_scene() {
    let desc = parse(CANONICAL);
    assert_eq!(desc.version, 1);
    assert_eq!(desc.resources.len(), 2);
    let root = &desc.root;
    assert_eq!(root.source, NodeSource::Type("Node".into()));
    let names: Vec<&str> = root.children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Background",
            "Score Label",
            "Player",
            "Enemy1",
            "Enemy2",
            "Cam"
        ]
    );
    let player = &root.children[2];
    assert_eq!(
        player.script,
        Some(ResPath::new("scripts/player.murka").unwrap())
    );
    assert_eq!(player.class.as_deref(), Some("Player"));
    assert_eq!(player.fields[1].value, DataValue::Int(3));
    assert_eq!(player.pos.line(), 24);
    let enemy = &root.children[3];
    assert_eq!(
        enemy.source,
        NodeSource::Instance(ResPath::new("scenes/enemy.mscn").unwrap())
    );
    assert_eq!(enemy.overrides[0].path, "Look");
    assert_eq!(enemy.overrides[0].fields[0].name, "angry");
    assert_eq!(
        root.children[1].properties[2].value,
        DataValue::LocalRes("gold".into())
    );
}

#[test]
fn writer_canonicalizes() {
    // Order as typed, ints for floats, defaults, a hand comment, no blank-line rules.
    let text = r##"
# my scene
mscn 1
node Main: Node
    node B: GameObject
        shape = "Square"
        alpha = 100
        x = 3
        name = "ignored but kept"
        color = [255, 0, 0]
        scale = 1
    end
    node A: GameObject
        node A1: GameObject
        end
    end
    node C: GameObject
    end
end
"##;
    let expected = r##"mscn 1

node Main: Node
    node B: GameObject
        x = 3.0
        color = "#ff0000"
        shape = "Square"
        name = "ignored but kept"
    end

    node A: GameObject
        node A1: GameObject
        end
    end

    node C: GameObject
    end
end
"##;
    let written = write(&parse(text));
    assert_eq!(written, expected);
    assert_eq!(write(&parse(&written)), expected);
}

#[test]
fn built_scenes_round_trip() {
    let root = NodeDesc::new("Main", "Node")
        .child(
            NodeDesc::new("Floor", "GameObject")
                .with("y", DataValue::Float(-300.0))
                .with("shape", DataValue::Str("Square".into())),
        )
        .child(NodeDesc::new("Long", "Text").with("text", DataValue::Str("x".repeat(120))));
    let desc = SceneDesc {
        version: 1,
        resources: Vec::new(),
        root,
    };
    let text = write(&desc);
    assert_eq!(parse(&text), desc);
    // A long string cannot be split; it stays on one line.
    assert!(text.contains(&format!("text = \"{}\"\n", "x".repeat(120))));
}

#[test]
fn syntax_errors_have_positions() {
    let cases: &[(&str, &str)] = &[
        (
            "node Main: Node\nend\n",
            "1:1: expected the header 'mscn 1' at the start of the file",
        ),
        (
            "mscn 2\nnode Main: Node\nend\n",
            "1:6: this file was made by a newer engine (format version 2; this engine reads up to 1)",
        ),
        (
            "mscn 1\n",
            "2:1: a scene needs a root 'node' or 'instance' block",
        ),
        (
            "mscn 1\nnode Main: Node\n    node A: GameObject\n    end\n",
            "5:1: missing 'end' for 'Main' (opened at line 2)",
        ),
        (
            "mscn 1\nnode Main: Node\nend\nnode Other: Node\nend\n",
            "4:1: a scene has exactly one root node; put other nodes inside it",
        ),
        (
            "mscn 1\nnode Main: Node\n    x = \n    y = 1\nend\n",
            "4:5: 'y' is not a value (texts need quotes: \"y\")",
        ),
        (
            "mscn 1\nnode Main: Node\n    x = 1 2\nend\n",
            "3:11: expected end of line, found integer",
        ),
        (
            "mscn 1\nnode Main: Node\n    text = \"open\nend\n",
            "3:12: unterminated string (use \"\"\" for strings that span lines)",
        ),
        (
            "mscn 1\nnode Main: Node\n    color = $nope\nend\n",
            "3:13: unknown local resource '$nope' (declare it with 'resource nope = ...' before the root node)",
        ),
        (
            "mscn 1\nnode Main: Node\n    color = Vec2(1, 2)\nend\n",
            "3:13: unknown value type 'Vec2' (known: res, RGB, RGBA)",
        ),
        (
            "mscn 1\nnode Main: Node\n    texture = res(\"../up.png\")\nend\n",
            "3:19: the path leaves the project folder",
        ),
        (
            "mscn 1\nnode Main: Node\n    color = RGB(r = 1, 2)\nend\n",
            "3:24: positional arguments must come before named ones",
        ),
        (
            "mscn 1\nnode Main: Node\n    jump\nend\n",
            "3:5: expected a property ('jump = ...'), 'node', 'instance', 'fields' or 'end'",
        ),
        (
            "mscn 1\nnode Main Node\nend\n",
            "2:11: expected ':', found name 'Node'",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(&error(text), expected, "for:\n{text}");
    }
}

#[test]
fn semantic_errors_have_positions() {
    let cases: &[(&str, &str)] = &[
        (
            "mscn 1\nnode Main: Node\n    node A: GameObject\n    end\n    node A: GameObject\n    end\nend\n",
            "5:5: duplicate node name 'A' under 'Main' (sibling names must be unique)",
        ),
        (
            "mscn 1\nnode Main: Node\n    x = 1\n    x = 2\nend\n",
            "4:5: duplicate property 'x'",
        ),
        (
            "mscn 1\nnode \"a/b\": Node\nend\n",
            "2:6: a node name must not contain '/', ':', '\"' or '$'",
        ),
        (
            "mscn 1\nnode \"\": Node\nend\n",
            "2:6: a node name must not be empty",
        ),
        (
            "mscn 1\nnode Main: Node\n    override \"A\"\n    end\nend\n",
            "3:5: 'override' is only allowed inside an 'instance' block",
        ),
        (
            "mscn 1\ninstance E: res(\"e.mscn\")\n    script = res(\"x.murka\")\nend\n",
            "3:5: an instance uses the script of its scene; 'script' is not allowed here",
        ),
        (
            "mscn 1\nnode Main: Node\n    class = \"Player\"\nend\n",
            "3:5: 'class' needs a 'script' line",
        ),
        (
            "mscn 1\nresource a = 1\nresource a = 2\nnode Main: Node\nend\n",
            "3:10: duplicate resource 'a'",
        ),
        (
            "mscn 1\nnode Main: Node\n    fields\n        a = 1\n        a = 2\n    end\nend\n",
            "5:9: duplicate field 'a'",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(&error(text), expected, "for:\n{text}");
    }
}

#[test]
fn all_errors_are_reported_with_file_names() {
    let text = "mscn 1\nnode Main: Node\n    node A: GameObject\n    end\n    node A: GameObject\n    end\n    x = 1\n    x = 2\nend\n";
    let mut sources = SourceMap::new();
    let id = sources.add("scenes/level.mscn", text);
    let d = parse_scene(id, text).unwrap_err();
    assert_eq!(d.len(), 2);
    let rendered = render_diagnostics(&d, &sources);
    assert!(
        rendered.starts_with("scenes/level.mscn:5:5: error: duplicate node name 'A'"),
        "{rendered}"
    );
    assert!(
        rendered.contains("scenes/level.mscn:8:5: error: duplicate property 'x'"),
        "{rendered}"
    );
    assert!(
        rendered.contains("    5 |     node A: GameObject\n"),
        "{rendered}"
    );
}

#[test]
fn comments_bom_crlf_and_multiline_values() {
    let text = "\u{feff}# head\r\nmscn 1 # version\r\n\r\nnode Main: Node # root\r\n    size = [\r\n        1, # w\r\n        2,\r\n    ]\r\n    text = \"\"\"\r\nline\r\n\"\"\"\r\nend\r\n";
    let desc = parse(text);
    assert_eq!(
        desc.root.properties[0].value,
        DataValue::List(vec![DataValue::Int(1), DataValue::Int(2)])
    );
    assert_eq!(
        desc.root.properties[1].value,
        DataValue::Str("line\n".into())
    );
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    let mut text = String::from("mscn 1\n");
    for i in 0..300 {
        text.push_str(&format!("node N{i}: Node\n"));
    }
    for _ in 0..300 {
        text.push_str("end\n");
    }
    assert!(error(&text).contains("nested too deeply"));
}

#[test]
fn cyrillic_node_names_and_keys_are_written_quoted_and_read_back() {
    // docs/m16.md §3.5: writers keep ASCII bare names (1.0 players and the editor's data
    // reader read the file); readers take bare names in any script.
    let mut cat = NodeDesc::new("Кот", "GameObject").with("x", DataValue::Float(100.0));
    cat.fields.push(PropertyDesc::new(
        "їжак",
        DataValue::Map(vec![("ґанок".into(), DataValue::Int(1))]),
    ));
    let desc = SceneDesc {
        version: 1,
        resources: Vec::new(),
        root: NodeDesc::new("Main", "Node").child(cat),
    };
    let text = write(&desc);
    assert!(text.contains("node \"Кот\": GameObject\n"), "{text}");
    assert!(text.contains("\"їжак\" = {\"ґанок\": 1}"), "{text}");
    assert_eq!(parse(&text), desc);
    // The same file with bare names reads the same.
    let bare = text
        .replace("\"Кот\"", "Кот")
        .replace("\"їжак\"", "їжак")
        .replace("\"ґанок\"", "ґанок");
    assert!(bare.contains("node Кот: GameObject\n"), "{bare}");
    assert_eq!(parse(&bare), desc);
}
