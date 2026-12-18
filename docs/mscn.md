# `.mscn` Scene File Format — Draft v1

Status: **draft**, owned by the architect. Implemented in `murka-core` (`scene/format` module:
parser, writer, and the scene description types). See `docs/ARCHITECTURE.md` for how scenes are
loaded into the scene tree.

> Node type names, property names and value type names in the examples (`Sprite`, `position`,
> `Vec2`, `SpriteFrames`, ...) are **illustrative**. The engine API draft (`docs/engine-api.md`
> §1.3, §18) replaces them with `GameObject`/`Text`/`Camera` nodes and properties such as `x`, `y`,
> `size`, `type`, and adds a scene list to the manifest (§15.1 there). The file structure, value
> syntax and loading rules are the design.

## 1. Goals

- **Human-readable**: a person can read and hand-edit a scene in a text editor on the phone.
- **Diff-friendly**: one property per line, deterministic order, only non-default values are
  written, so a change in the editor produces a small diff.
- **Nested**: the file structure mirrors the node tree.
- **Data only**: loading a scene never runs code. Scripts run only after the nodes are created.
- **One value syntax** shared by scenes, the project manifest (`project.mproj`) and save files, with
  one parser and one writer in `murka-core`.
- The text editor and the future visual editor read and write the same files.

## 2. Example

```
# Main game scene
mscn 1

resource hero_frames = SpriteFrames(
    sheet = res("sprites/hero_sheet.png"),
    frame_size = Vec2(32, 32),
    animations = {
        idle: {frames: [0, 1, 2, 3], fps: 6, loop: true},
        run: {frames: [4, 5, 6, 7, 8, 9], fps: 12, loop: true},
    },
)

node Main: Node2D
    node Background: Sprite
        texture = res("sprites/sky.png")
        centered = false
        z_index = -10
    end

    node Player: PhysicsBody
        position = Vec2(160, 400)
        body_type = "dynamic"
        script = res("scripts/player.murka")
        fields
            speed = 250.0
            lives = 3
        end

        node Shape: CollisionShape
            shape = CapsuleShape(radius = 12, height = 40)
        end

        node Look: AnimatedSprite
            frames = $hero_frames
            animation = "idle"
        end
    end

    instance Enemy1: res("scenes/enemy.mscn")
        position = Vec2(600, 380)
        override "Look"
            modulate = Color("#ff8080")
        end
    end

    instance Enemy2: res("scenes/enemy.mscn")
        position = Vec2(900, 380)
    end

    node "Score Label": Label
        text = "Score: 0"
        font = res("fonts/NotoSans-Regular.ttf")
        font_size = 32
    end

    node Cam: Camera
        current = true
    end
end
```

## 3. File structure

```
<comments / blank lines>
mscn <format-version>
{ resource <name> = <value> }
<exactly one root node or instance block>
```

- The first non-comment line is the header `mscn 1`. The number is the **format version** (an
  integer). A loader refuses files with a newer major version than it knows and upgrades older ones.
- `resource` declarations come before the root node.
- A scene has **exactly one root**: a `node` block or an `instance` block.

### 3.1 Node blocks

```
node <Name>: <NodeType>
    <property> = <value>        # zero or more
    script = res("path")        # optional
    class = "ClassName"         # optional, only with script (see MurkaPL spec 13.5)
    fields ... end              # optional, values for the script's locked fields
    <child node / instance blocks>
end
```

- `<Name>` is an identifier, or a double-quoted string if it contains other characters
  (`node "Score Label": Label`). Names must be non-empty and must not contain `/`, `:`, `"`, `$`
  or control characters. Sibling names must be unique (the editor makes them unique; the loader
  reports duplicates as errors), so that node paths like `Main/Player/Look` are unambiguous.
- `<NodeType>` is an engine node class from the class registry. A script never changes the node
  type; the script's class must extend that type.
- **Order is meaningful**: children appear in tree order, which is also the default draw order and
  callback order.

### 3.2 Properties

`name = value`, one per line. `name` must be a property of the node type (including inherited
properties). Values are written in the value syntax (section 4) and converted to the property's type
on load (for example int to float). A property set to its default value is not written by the
editor.

**Implemented (M5):** properties of *parts* (`docs/engine-api.md` §4.2) use the dotted name of the
scripting API: `texture.scale = 2.0`, `body.canRotate = false`, `body.friction = 0.0`,
`body.bounce = 80.0` (M10), `body.sensor = true` (decision 74a, `engine-api.md` §22.12),
`groundCheck.angle = 30.0`, `visible = false` and `flipX = true`
(M12.1, `engine-api.md` §22.9),
`limit.left = 0.0`. Registry properties that are not stored in scenes (`name`, which is the block
name, and `xy`) are reported as unknown-property warnings. The names, types, defaults and ranges are
the class registry's (`murka-core::classdb`); out-of-range values are clamped on load, like in a
running game. Colors are written as `"#rrggbb"` when opaque with whole channels, otherwise as
`RGBA(r, g, b, a)` (alpha 0–100); `"#rgb"`, `"#rrggbbaa"`, `[r, g, b(, a)]` and `RGB(...)` are
also read. Pairs (`size`, `offset`) are lists `[x, y]`.

**Implemented (M9):** a `Text` node has `text` (a string; `\n` starts a new line) and `font`
(`res("fonts/x.ttf")`, a TTF/OTF file; left out = Noto Sans) on top of the `GameObject`
properties; its size is `scale` (1 = a font size of 32 pixels), there is no `font_size`. The
font is loaded and the text measured when the scene starts: a font file that is missing or
cannot be read stops the scene like a missing picture (a warning in the editor, which then uses
Noto Sans). A `size` written for a `Text` sets only its touch box (`docs/engine-api.md` §22.5).

**Implemented (M14.1, `docs/collision-editor.md` §3):** `collision = res("collisions/cat.mcol")`
(a `.mcol` file; it also sets `body.shape` to `"collision"`), `collision.flipX = true` and
`texture.flipX = true` (defaults are not written). A `body.shape` line wins over `collision`
wherever it stands in the block (the loader applies `body.shape` last). A missing or broken
collision file stops the scene like a missing picture; the collision file is read and split
into pieces once per run.

**Implemented (M15.1 part D, `engine-api.md` §22.16):** a `Scroll` node (a `GameObject` with a
see-through default `color`) has `objects = ["Skin1", "Skin2"]` (member names; objects that
have these names when the scene starts, or get them later, are inside the scroll),
`deadzone = 15.0`, `direction = "horizontal"` (`vertical` is the default), `momentum = false`,
`scroll.x`, `scroll.y` (the start position); `scroll.maxX`/`maxY` are read only and never
written. Nodes written as children of a `Scroll` block are members too (members keep the
coordinates they would have with the scroll at its start). Another `Scroll` or a node with a
physics `type` cannot be a member: it stays outside and the scene loads with a warning; so
does a `Joystick`.

**Implemented (M15.1 part E, `engine-api.md` §22.17):** a `Joystick` node (a `GameObject`
whose default `color` is white with alpha 30, the base) has `size = [400.0, 400.0]` (the touch
area), `type = "dynamic"` (`"fixed"` is the default; here `type` is the joystick's mode, not a
body type: `"static"` is an error), `radius = 80.0` (default 100), `deadzone = 5.0` (default
10), `knob.color = "#ff0000b3"` (default white, alpha 70), `knob.texture = res("knob.png")`,
`knob.size = 60.0` (the knob's diameter; not written when it is the radius). `strength`,
`direction.x`, `direction.y`, `angle` and `active` are read only and never written. Like every
object it is not `fixed` unless `fixed = true` is written.

```
node Move: Joystick
    x = -400.0
    y = -250.0
    size = [500.0, 500.0]
    fixed = true
    type = "dynamic"
    radius = 80.0
end
```

### 3.3 Script and script fields

- `script = res("scripts/player.murka")` attaches a MurkaPL script (either extension).
- `class = "Player"` selects the class if the file contains several candidate classes.
- The `fields ... end` block sets values of the script's **locked fields** (`var speed: float`),
  which the editor inspector shows. They live in their own block, separate from engine properties,
  so a future engine property can never clash with an existing script field, and so the values
  survive even when the script currently fails to compile.
- Only locked fields are written, because only they have a known type. Dynamic fields keep their
  defaults from the class body.

### 3.4 Sub-scene instancing

```
instance <Name>: res("scenes/enemy.mscn")
    <property> = <value>          # overrides on the instanced scene's root
    fields ... end                # script field overrides on the root
    override "<relative/path>"    # overrides on a node inside the instance
        <property> = <value>
        fields ... end
    end
    <extra child node / instance blocks, added under the instance root>
end
```

- The instanced scene's root gets `<Name>` instead of its own root name.
- `override` paths are relative to the instance root and use the instanced scene's node names.
  An override whose path no longer exists is reported as a warning and kept in the file (it is not
  silently dropped).
- Instances may be nested (an enemy scene may instance a weapon scene). Cycles
  (a scene that instances itself, directly or indirectly) are a load error.
- Only overrides are stored: changing `enemy.mscn` updates every instance, except overridden values.
- Removing or reordering nodes inside an instance is not supported (same rule as Godot).

### 3.5 Resources

- `res("path")` is a reference to a file in the project: images, fonts, audio, scripts, scenes.
  The path is **project-root-relative**, uses `/`, has no leading `/`, and must not leave the project
  (`..` that escapes the root is an error). Paths are case-sensitive on every platform.
- The resource kind is inferred from the target property type and the file extension.
- `resource <name> = <value>` declares a **local resource** (for example animation frames or a
  collision shape) that several nodes in this file can share, referenced as `$name`. Local resource
  names are unique in the file.
- External, reusable resource files (for example a `.mres` file for frames used by many scenes) are
  a later extension; `res("x.mres")` already covers how they would be referenced.
- When the editor renames or moves a file, it rewrites every `res("...")` that points to it.
  Because references are always written as `res("...")`, they are easy to find with plain text
  search too.

### 3.6 Comments

`#` starts a comment that runs to the end of the line. Comments are allowed anywhere a newline is.
In v1 the editor does **not** preserve comments when it rewrites a file (documented behavior; hand
comments belong in scripts).

## 4. Value syntax (shared with `project.mproj` and save files)

| Kind | Syntax | Notes |
|------|--------|-------|
| nil | `nil` | |
| bool | `true`, `false` | |
| int | `42`, `-7`, `0xFF` | 64-bit, same lexer as MurkaPL. |
| float | `1.5`, `-0.25`, `2.0`, `1e-3` | Always written with `.` or exponent, so int and float stay distinct. `inf`/`nan` are not allowed. |
| string | `"text"` | MurkaPL string literal rules (escapes, `"""` multi-line). No f-strings. |
| list | `[1, 2, 3]` | Trailing comma allowed. |
| map | `{key: 1, "two words": 2}` | Identifier or string keys; insertion order kept. |
| resource ref | `res("path")` | Project file reference. |
| local resource ref | `$name` | Only in `.mscn`. |
| typed value | `Vec2(1, 2)`, `Color("#ff8800")`, `CapsuleShape(radius = 12, height = 40)` | A **registered value constructor** with positional or named arguments (not both mixed after a named one). |

- Typed value constructors are **data, not code**: the loader looks the name up in a registry of
  value types (in `murka-core`), checks arguments, and builds the value. Unknown constructor names
  are errors. The set of constructors is part of the engine API (pending).
- Newlines inside `( )`, `[ ]` and `{ }` are ignored, as in MurkaPL.
- The lexer is the MurkaPL lexer (shared code), so strings and numbers behave identically in scripts
  and data files. Its data mode (`murka_lang::lexer::tokenize_data`) additionally makes `$` a token.
- **Implemented (M5):** the registered value constructors are `RGB(r, g, b)` and `RGBA(r, g, b, a)`
  (`Vec2`, `CapsuleShape`, `SpriteFrames` in the examples above are illustrative only). Map keys and
  node names that are not plain identifiers (or are keywords such as `end`) are written in quotes.
- **M16 (Unicode names, `docs/m16.md` §3.5):** the reader accepts bare names and keys with letters
  of any language (`node Кот: GameObject`), because it is the MurkaPL lexer. The writer still
  writes a name or key bare only when it is an **ASCII** identifier (`is_ascii_plain_name`) and
  quotes the others (`node "Кот": GameObject`), so files written by M16 stay readable by 1.0
  players and by the editor's Kotlin data reader. The same holds for `.mcol` files, save data and
  `project.mproj` (scene names such as `"Уровень1"` are quoted keys of `scenes`).

## 5. Canonical form (what the writer produces)

The writer is deterministic, and `parse(write(scene)) == scene` and `write(parse(text)) == text` for
canonical text are tested properties.

1. Header `mscn 1`, a blank line, resources (in declaration order, blank line after), then the root.
2. Indentation: 4 spaces per level. LF line endings. A final newline. No trailing spaces.
3. Inside a block, in this order: properties, `script`, `class`, `fields` block, `override` blocks,
   then children.
4. Properties appear in **class registry order** (base class properties first), not alphabetical
   and not in the order the user happened to set them. Script fields appear in declaration order of
   the script class.
5. Only non-default values are written.
6. Floats use the shortest round-trip representation with a `.0` if needed. Strings use double
   quotes. Maps and lists that fit within 100 columns go on one line; otherwise one element per line
   with a trailing comma.
7. Blank lines inside a block (fixed by the writer's golden tests in `murka-core/tests`):
   a blank line before the first child block if the block has own lines (properties, `script`,
   `class`, `fields`, `override`); a blank line between two sibling blocks if either of them has
   nested blocks (children or `override` blocks); no blank line between other siblings.
   The canonical form converts known properties of `node` blocks to their type (`x = 3` becomes
   `x = 3.0`) and drops defaults. Properties of `instance` blocks and `override` blocks are
   written as they are (their node type is only known after loading the sub-scene, and an
   override back to the default value is meaningful).
8. Unknown properties and unresolved overrides read from the file are written back unchanged, so
   that opening and saving a scene never loses data (for example when an engine update removed a
   property, or a script is broken).

## 6. Loading semantics

Loading is split into **parse** (text → `SceneDesc`, pure data, cacheable) and **instantiate**
(`SceneDesc` → nodes in a scene tree). This split lets the editor read and write scenes through JNI
without running a game, and lets tests check parsing without the engine.

Instantiation order:

1. Create all nodes in pre-order (parent before children), set their engine properties.
   Instanced sub-scenes are instantiated recursively, then instance properties and overrides are
   applied.
2. For each node with a script: load the module, create the script instance (field defaults from the
   class body, then `init()` with no arguments if it is defined), then apply the `fields` values from
   the scene.
3. Attach the subtree to the scene tree. `ready()` is called in **post-order** (children before
   their parent), as in Godot, so a parent's `ready` can rely on its children being ready.

Errors and warnings use `file:line:col` diagnostics (the same `Diagnostic` type as MurkaPL).
Errors: syntax errors, unknown node type, wrong value type for a property, duplicate sibling names,
instance cycles, missing resource files (error in an exported game; warning plus placeholder in the
editor). Warnings: unknown properties, unresolved overrides.

**Implemented (M5):** also errors: `fields` on a node without a script (including instance/override
`fields` whose target has no script), `class` without `script`, `script`/`class` in an `instance`
block, `override` in a `node` block. A `.mscn` file started as a **scene** (manifest `scenes`) must
have a `Node` root; files used only as instances may have any node root. The parser reports the
first syntax error and all structural errors (duplicates, bad names) it finds before it.

## 7. Grammar (EBNF sketch)

```
scene        = header { resource_decl } root ;
header       = "mscn" INT NEWLINE ;
resource_decl= "resource" NAME "=" value NEWLINE ;
root         = node_block | instance_block ;
node_block   = "node" node_name ":" NAME NEWLINE { node_item } "end" NEWLINE ;
instance_block = "instance" node_name ":" res_ref NEWLINE { instance_item } "end" NEWLINE ;
node_item    = property | script_line | class_line | fields_block | node_block | instance_block ;
instance_item= property | fields_block | override_block | node_block | instance_block ;
override_block = "override" STRING NEWLINE { property | fields_block } "end" NEWLINE ;
fields_block = "fields" NEWLINE { property } "end" NEWLINE ;
property     = ( NAME { "." NAME } | STRING ) "=" value NEWLINE ;   (* fields: a single NAME or STRING; the writer quotes names that are keywords or not plain ASCII identifiers *)
script_line  = "script" "=" res_ref NEWLINE ;
class_line   = "class" "=" STRING NEWLINE ;
node_name    = NAME | STRING ;
value        = "nil" | "true" | "false" | INT | FLOAT | STRING | list | map
             | res_ref | "$" NAME | NAME "(" [ args ] ")" ;
res_ref      = "res" "(" STRING ")" ;
list         = "[" [ value { "," value } [ "," ] ] "]" ;
map          = "{" [ entry { "," entry } [ "," ] ] "}" ;
entry        = ( NAME | STRING ) ":" value ;
args         = value { "," value } [ "," named { "," named } ] [ "," ] | named { "," named } [ "," ] ;
named        = NAME "=" value ;
```

`NAME`, `INT`, `FLOAT`, `STRING` are MurkaPL tokens. `NEWLINE` follows the MurkaPL newline rules.

## 8. Related formats

### 8.1 Project manifest `project.mproj`

Same value syntax, flat `key = value` lines after the header `mproj 1`. **Implemented (M5)**; keys
are camelCase like the rest of the API (decision E5), and scenes follow `docs/engine-api.md` §15.1
(a scene = a name + an optional `.mscn` file + an optional scene script):

```
mproj 1

name = "Cat Runner"
package = "com.example.catrunner"
version = "1.0.0"
versionCode = 1
engineVersion = "0.1.0"
mainScene = "Main"
scenes = {Main: {script: res("main.murka")}, Level1: {file: res("level1.mscn"), script: res("level1.murka")}}
scriptExtension = ".murka"
icon = res("icon.png")
display = {width: 720, height: 1280, stretch: "expand", orientation: "portrait"}
physics = {tickRate: 60, pixelsPerMeter: 100.0}
game = {gravity: 100.0, timeScale: 1.0, fpsLimit: 60, multitouch: true}
rendering = {defaultFilter: "linear", clearColor: "#1d1d26"}
exportExclude = ["notes/*"]
```

Required: `name`, `mainScene` (a key of `scenes`) and at least one scene. Everything else has the
defaults shown (`display` defaults from `orientation`, portrait if missing). `game` holds the start
values of the `game` module (gravity in percent; the world gravity itself is 980 px/s² at 100).
`stretch` is `"keep"`, `"expand"` or `"stretch"`. Unknown keys are warnings and are written back.

The editor's **new-project dialog** writes this file. It asks for the name, the script extension
(`scriptExtension`), and the **orientation** (decided by the user, `docs/ARCHITECTURE.md` §20.2
D16), which sets the `display` defaults:

| Orientation chosen | `display` written |
|--------------------|-------------------|
| portrait | `{width: 720, height: 1280, stretch: "expand", orientation: "portrait"}` |
| landscape | `{width: 1280, height: 720, stretch: "expand", orientation: "landscape"}` |
| auto | `{width: 720, height: 1280, stretch: "expand", orientation: "auto"}` (the design size turns with the phone: 1280×720 in landscape) |

All values can be changed later in the project settings. `package` is the Android package name the
exported APK will use (it replaces the player template's placeholder `com.kbs.murkaengine.player`);
the dialog proposes one from the project name and the editor validates it before export.

Where the project folder lives on Android (internal storage or a user-visible shared folder) is
**not** stored in the manifest: it is a property of the editor's project registry, so the same
project folder works unchanged in either location and after zip export/import.

### 8.2 Save files

`save` data is stored with the same value syntax: header `msave 1`, then one `key = value` line per
saved key. Only `nil`, bools, numbers, strings, lists and maps can be saved (no objects, functions
or resources); this is checked when saving. Details in `docs/ARCHITECTURE.md`.

## 9. Rejected alternatives

- **Flat sections with parent paths** (Godot `.tscn` style): moving a subtree touches fewer lines,
  but the user asked for a nested, readable format, and canonical ordering already keeps diffs small
  for the common case (changing properties). Renaming a parent in the flat format also rewrites every
  descendant's `parent=` line, so neither form wins every diff.
- **JSON / YAML / TOML**: JSON is noisy to hand-edit and has no int/float distinction; YAML is
  error-prone (indentation, implicit typing); TOML handles deep nesting poorly. All would need a
  serde-style dependency. A small custom format reuses the MurkaPL lexer and matches the language's
  `... end` style.
- **Scenes as MurkaPL code**: would run code on load, make the editor unable to round-trip files,
  and couple scenes to the language syntax that visual scripting must not depend on.
