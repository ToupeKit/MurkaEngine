# MurkaEngine visual scene editor (M14): design

Status: **design approved in its decisions, 2026-12-03**, owned by the architect. Not implemented
yet. Implements the "Visual scene editor (M14)" part of `docs/editor-ui.md` (decision **31б**:
the editor writes its changes **into the code**, not into `.mscn`).

**User decisions (2026-12-03):** 50a, 51a (with the "objects made in code aren't shown" chip),
52a, 53a, 54a, 55a **plus a Layers panel**, 56a, 57a, 58b, 59b, 60a. Summary in §14; the
options not chosen are in Appendix A.

Related documents: `docs/editor-ui.md` (UI decisions, how M13.2 is built), `docs/engine-api.md`
(§1.4 coordinates, §2 names, §3.4 classes, §4 properties, §5 objects, §6.1 `create` incl.
`create.Picture`, §6.5 `camera`, §15 scenes, §22.10), `docs/ARCHITECTURE.md` (§4 crates, §5
threads, §7 rendering, §13.2 JNI).

---

## 1. Summary

- The scene editor shows one scene: the objects that the **scene script's top-level `create.*`
  lines** make, drawn by **our own Rust renderer** (`murka-render`) in a `GLSurfaceView` inside
  the editor, so pictures, rounding, tints and texts look exactly as in the game. Selection,
  handles, the grid and the camera frame are drawn by Compose on top of it.
- Every change (move, resize, rotate, a field in the properties panel, add, delete, copy/paste,
  draw order in the Layers panel, camera, rename) is a **small text edit**, computed in Rust from
  the parsed syntax tree (murka-lang spans) and **verified** by parsing (and, for renames,
  resolving) the result again before it is applied. Everything the editor does not touch
  (comments, blank lines, tabs, CRLF, the rest of the code) stays byte-for-byte the same.
- Edited texts go into the same `OpenDoc`s the code editor uses (M13.2 `WorkspaceSession`), so
  unsaved changes, autosave, the error checks, Save and Run work unchanged, and the code editor
  shows the change at once.
- A file that does not parse is never edited: the scene editor shows the first syntax error and a
  button to open it in the code editor.
- New engine API (52a): `create.Picture(name, x, y, path [, width, height])`
  (`docs/engine-api.md` §6.1, §22.10).

```
 Kotlin (editor)                                   Rust (libmurka.so)
 ┌───────────────────────────────────┐
 │ SceneEditorScreen (landscape)     │
 │  ├ SceneOverlay (Compose Canvas): │  gestures → view math, hit tests, snapping (Kotlin)
 │  │  grid, frame, selection,       │
 │  │  handles                       │
 │  ├ ScenePreviewView (GLSurfaceView)── GL thread ──► ScenePreview (murka-runtime)
 │  │                                │   previewLoad(texts…) → SceneDoc JSON + boxes
 │  │                                │   previewOverride / previewDraw(view)
 │  ├ LayersPanel, PropertiesPanel,  │
 │  │ Add menu                       │
 │ SceneEditorState (selection, undo)│
 │   │ edit op (data syntax)         │
 │   ▼  background thread            │
 │ EngineBridge.sceneEdit ───────────────────────────► scenecode::edit (murka-core)
 │   ◄── new texts per file (or error) ───────────────  parse → spans → edits → verify
 │   │                               │
 │   ▼ main thread                   │
 │ WorkspaceSession.applyEdits({path: newText}): one minimal replace per file in the OpenDocs'
 │   Sora Content, onEdited → modified, autosave, checkProject (unchanged M13.2 machinery)
 └───────────────────────────────────┘
```

---

## 2. What the editor edits (50a, 51a)

The editor works on the **scene script** of one scene (`scenes.<Name>.script` in
`project.mproj`). It never runs code: everything it shows comes from reading the syntax tree.

### 2.1 Object blocks

An **object** is a top-level statement of the scene script (directly in the file, not inside
`func`, `class`, `if`, `for`, `while`, `try`) that is one of these calls, used as a statement:

| Call | Kind |
|------|------|
| `create.Square(name, x, y, width, height)`, `create.shape.Square(...)` | Square |
| `create.Circle(name, x, y, radius)`, `create.shape.Circle(...)` | Circle |
| `create.Text(name, x, y, scale, color, text)` | Text |
| `create.Picture(name, x, y, path [, width, height])` | Picture |
| `create.class.X(name, x, y, extra...)`, `create.X(...)` when `X` is a project class | Class object |

and where **`name` is a plain string literal and `x`, `y` are number literals** (`120`, `-300`,
`12.5`, also in parentheses). Other arguments may be code: they are shown **locked** (§2.3).

The object's **block** is:

1. its **leading comments**: comment-only lines directly above the create line (no blank line
   in between);
2. the **create statement** (it may span several lines);
3. its **attached lines**: the statements that directly follow it whose leftmost name is the
   object's name: `Cat.rotation = 30`, `Cat.alpha = 50`, `Cat.texture = load.texture("cat.png")`,
   `Cat.type = dynamic`, `Cat.texture.scale = 2`, `Cat.alpha.smooth = 0, 1`, `Cat.x += 5`,
   `Cat.animation.play("Run", 12, true)`. Blank lines and comments between attached lines are
   allowed; the block ends at the first statement that is not an attached line.

The block moves, is copied and is deleted as a whole. Property lines of the object **elsewhere**
(after other code, inside functions) are ordinary code: the editor does not read them (the help
text says "the editor shows the scene as its create lines make it; code that runs later can
change it").

Note: the rotation property is **`rotation`** (E6), not `angle`.

### 2.2 Literals the editor understands

| Value | Accepted forms |
|-------|----------------|
| number | `12`, `-300`, `12.5`, `(100)`; a unary minus on a number |
| text | `"..."`, `'...'`, `"""..."""` (no f-strings) |
| bool | `true`, `false` |
| color | `RGB(r, g, b)`, `RGBA(r, g, b, a)`, `"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"`, `[r, g, b]`, and in property lines also `Cat.color = r, g, b[, a]` — numbers only |
| picture | `load.texture("path")` with a text literal (in property lines) |
| body type | `dynamic`, `static`, `kinematic`, `nil` |
| pairs | `Cat.size = 64, 64`, `Cat.xy = 10, 20` (two numbers) |
| fixed | `Cat.fixed = true/false` (not in the panel, but it decides the Layers section, §4.6) |

An attached line `Obj.<property> = <literal>` for a property of the object's class is an
**applied line**: the preview applies it, and the panel edits it. Any other attached line is an
**opaque line**: kept as it is, moved/copied/deleted with the block, not applied in the preview.

### 2.3 Where each value lives, and locked values

Every panel value has one **source**: the **last** applied line of the block that sets it
(`Cat.xy = ...` sets x and y, `Cat.size = ...` sets width and height), otherwise the create
argument, otherwise "not set" (the default; a change adds a line, §4.3). **Create-line values**
(name, x, y, width/height, radius, Text scale/color/text, Picture path and size) are the ones
written in the create call; **line values** (rotation, alpha, visible, flipX, physics, color of
non-texts, picture of non-pictures, size of class objects) live in property lines.

A value is **locked** (shown with a lock and "set in code, line N"; a tap offers "Open code")
when its source is code instead of a literal (`f"Score: {points}"`, `screen.width / 2`), or when
an opaque line of the block assigns or smoothly changes it (`Cat.x += 5`, `Cat.alpha.smooth = ...`).
Locked x or y disables moving, a locked size hides the resize handles, a locked rotation hides
the rotation handle. A Text whose text is code is drawn with the code's literal parts and the
expressions in braces (`Score: {points}`).

**Names that are not identifiers** (`"Score Label"`) cannot have property lines (`find.object`
only): their line values are locked with the hint "rename it to a name without spaces to set this
here".

### 2.4 Several objects with one name (58b)

The engine allows several objects with one name (E2): the bare name means the **oldest** of them,
and handlers react to **each** (`func collision("Coin")`). Paste keeps the name (58b), so objects
with one name are normal in the scene editor.

> **Wording (M16, `docs/m16.md` §6.8):** since M16 the engine has real **groups**
> (`create.Group("Menu", PlayButton, Title)`, `engine-api.md` §5.5). The editor's texts therefore
> say "objects with one name", never "group", for objects that share a name (en/ru/uk strings
> only). Code identifiers, the JSON field `group` / `groupFirst` and the lock reason `group` keep
> their names. In this document "group" below still means "objects with one name". The scene
> editor has no UI for real groups in M16. At run time a line `Coin.alpha = 50` changes the oldest `Coin`
that exists when the line runs — for a block written after the second `create.Square("Coin", …)`
that is the **first** coin, not the one above the line. So:

- The **first object of the name** in the scene script (no other `create` with this literal name
  earlier in the file, shown or hidden) is edited normally; its line values apply to it, because
  when its lines run it is the only `Coin`.
- **Every later object of the name** keeps all **create-line values editable** (position, size,
  radius, Text scale/color/text, Picture path and size, and moving/resizing on the canvas), but
  its **line values are locked**. Its panel shows one banner instead of a lock per field:

  > Several objects are named **Coin**. A line like `Coin.alpha = 50` changes the first Coin
  > only, so rotation, alpha, color, visibility and physics of this one can't be set here.
  > Position, size and the values in its create line work for each Coin. Tip: for objects with one
  > name, make a class (its body sets these values for every object) or use a Picture.

  The rotation handle is hidden for these objects. Its existing attached lines (written by hand)
  are still shown as opaque lines of its block and move with it.
- **Paste** of a `Coin` whose copy has no non-default line values stays in the group; if it has some, it gets a new name (`Coin2`) and keeps them (a copy must not lose values). Otherwise it writes only the create line (with the copied create-line values) and no
  property lines (they would change the first Coin). If the copied object had line values that
  are not the defaults, the snackbar says "Pasted as another Coin; rotation and alpha are not
  copied (they would change the first Coin)". Class objects keep everything that their class body
  sets.
- **Rename** of one member of a group: §4.7.

### 2.5 Objects that are not shown (51a)

Every other `create.*` call (inside functions, loops, `if`; a name that is not a plain text;
`f"Enemy{i}"`; code for x or y; a statement that shares its line with other code through `;`;
`a = create.Square(...)`) is **not shown**. The reader lists them, so the scene editor shows a
small chip **"3 objects made in code aren't shown"**; a tap lists them with the reason and line,
and a tap on one opens the code there.

Objects of the scene's `.mscn` file (old projects; the editor never creates one) are drawn but
cannot be selected or moved; the same chip mentions them.

### 2.6 The camera (53a)

The **camera lines** are top-level statements `camera.x = <number>`, `camera.y = <number>`,
`camera.zoom = <number>`. If any exists, the scene **has a camera**: its frame is selectable,
movable (x, y) and resizable (zoom: a bigger frame = a smaller zoom). Without camera lines the
frame is still drawn (it is what the player sees at the start) at (0, 0), zoom 1, but it is not
selectable. "+ Add → Camera" writes `camera.x = <x>` and `camera.y = <y>` (zoom only when not 1)
and is disabled ("This scene already has a camera") when the scene has one. Deleting the camera
removes its lines. A camera line written twice, or with code as the value, makes the camera
locked. Other camera code (`camera.follow`, limits) is ignored.

### 2.7 Files that cannot be edited

- **Syntax errors** (the parser fails): nothing is edited, the canvas shows a banner with the
  first error ("main.murka, line 12: expected 'end' …", hints) and "Open in code editor". Other
  problems (`murka check` errors such as an unknown name) do not block the scene editor; the top
  bar shows the same "Errors: n" count as the code editor. A rename (§4.7) also needs every other
  script it changes to parse.
- The scene has no script: "This scene has no script" with "Create script" (makes
  `<Scene>.murka` with the project extension and registers it, §9).
- The script file is not UTF-8 text: an error message, nothing is edited.

---

## 3. Engine API: `create.Picture` (52a, decided)

Specified in **`docs/engine-api.md` §6.1** (the `create` table) and **§22.10** (behavior and
error hints). In short: `create.Picture(name, x, y, path [, width, height])` makes a
`GameObject` with the picture as its texture and no shape; without width/height it has the
picture's size; every mistake shows the usage, an example and the variants (4 or 6 arguments).

---

## 4. Text edits (the round trip)

### 4.1 Principles

1. **Rust owns all reading and writing** of scene code (`murka-core::scenecode`), built on the
   real parser (`murka_lang::parse`, spans in 1-based lines and code-point columns). Kotlin never
   parses MurkaPL for the scene editor and never computes positions in a file.
2. **Texts in, texts out.** An edit takes the current texts of the project's scripts (files on
   disk with the unsaved texts laid over them, as `checkProject` does) and an operation, and
   returns the **whole new text of every file it changes** (usually one: the scene script; a
   rename may change several). Kotlin turns old/new text into **one minimal replace per file**
   (common prefix and suffix, in UTF-16, never splitting a surrogate pair) for Sora's `Content`.
   So no line/column units ever cross the JNI boundary (Rust counts code points, Sora UTF-16).
3. **Minimal edits.** Changing a value replaces only the span of that literal. Adding a value adds
   one line. Moving a block moves its whole lines. Nothing else is reformatted.
4. **Verify before returning.** After applying its edits, Rust parses every changed file and
   reads the scene again; it checks that the files still parse, the edited object has the new
   values, every other object has the same values (and, for `order`, the expected order), and for
   a rename that every renamed use resolves to the new name (§4.7). If anything fails, the whole
   edit is refused ("The change could not be written safely; nothing was changed") and the details
   go to logcat. A wrong edit can never reach the user's files.
5. **Stale guard.** Every operation on an object carries its index **and** its name; Rust
   re-reads the text and refuses if the object at that index has another name ("The code changed;
   try again").
6. **All or nothing.** Kotlin applies the returned texts only if **every** affected doc still has
   the version the edit was computed from, all in one main-thread step (§7).

### 4.2 Positions

Spans → byte offsets with a line-start table of the text. The lexer drops a leading BOM, so
offsets are computed on the text without it and shifted by the BOM's 3 bytes. Tabs count as one
column, `\r` before `\n` is part of the line (spans never include it). Code-point columns are
mapped to byte offsets per line (non-ASCII text, emoji).

### 4.3 Formatting rules for written text

- **Numbers:** positions, sizes, radius, rotation, alpha, colors: whole numbers (the editor rounds;
  snapping gives whole numbers anyway). `scale` and `camera.zoom`: at most 2 decimals, trailing
  zeros dropped (`1.5`, `2`). Negative numbers as `-300`.
- **Texts:** double quotes; `\` `"` newline tab and other control characters escaped (`\\`, `\"`,
  `\n`, `\t`, `\u{..}`); everything else (Cyrillic, emoji) is written as it is. A replaced text
  literal is always written in this form, whatever form it had.
- **Colors keep their form:** `RGB(...)` stays `RGB(...)`, `"#rrggbb"` stays hex, a list stays a
  list, `Cat.color = r, g, b` stays a multi-value line. The color picker has no alpha; an
  existing color alpha (`RGBA`, `#rrggbbaa`, a 4th value) is kept. New colors are `RGB(r, g, b)`.
- **New property line:** inserted after the block's last statement (end of its physical line),
  indented like the create line (its leading whitespace is copied, tabs included), with the line
  ending of the file (CRLF when the first line break of the file is CRLF, else LF). Order of new
  lines: `size`, `rotation`, `color`, `texture`, `alpha`, `visible`, `flipX`, `type` (appended;
  existing lines are never reordered).
- **Back to the default** (rotation 0, alpha 100, visible true, flipX false, body type "None",
  no picture, Picture size = the picture's size): the property line is **deleted** (its whole
  line), unless it has a trailing comment: then the default value is written instead. For
  Picture, "picture's size" removes `, width, height` from the call.
- **Optional arguments** (Picture width/height): inserted after the 4th argument's span (works
  with trailing commas and multi-line calls).
- **New block** (`add`, paste): one canonical create line plus the needed property lines, at the
  insertion point (54a): **after the last line of the last object block** (or the last camera
  line); if there is none, **before the first top-level `func`/`class`** (handlers count as
  `func`), followed by one blank line if the next line is not blank; if there is none either, at
  the **end of the file** (a missing final line break is added first). No marker comments.
- An empty file gets just the new line(s).

### 4.4 Operations

Sent from Kotlin as one value in the data syntax of `docs/mscn.md` (written by Kotlin's
`DataSyntax.inline`, read by `murka-core::format`), so no JSON parser is needed in Rust:

```
{op: "set", index: 2, name: "Cat", props: {x: 120, y: -40}}
{op: "set", index: 2, name: "Cat", props: {rotation: 0}}              # default → line removed
{op: "set", index: 4, name: "Cat", props: {width: nil, height: nil}}  # Picture: own size
{op: "add", kind: "Picture", name: "Cat", props: {x: 0, y: 0, picture: "pictures/cat.png"}}
{op: "add", kind: "Class", class: "Player", name: "Player", props: {x: 0, y: 0}}
{op: "paste", object: {kind: "Square", name: "Coin", props: {...}}, x: 40, y: 0}
{op: "delete", index: 2, name: "Cat"}
{op: "order", index: 2, name: "Cat", to: 5}                           # §4.6
{op: "rename", index: 2, name: "Cat", newName: "Hero", scope: "object", check: true}   # §4.7
{op: "camera", props: {x: 0, y: 0}}                                   # adds the lines if missing
{op: "cameraDelete"}
```

Result (JSON, `murka-core/src/json.rs` writer, Kotlin `MiniJson`):

```
{"ok":true,"files":{"main.murka":"<new text>"},"focus":3,"note":"..."}
{"ok":false,"message":"...","hints":["..."],"line":14}
```

`focus` is the index of the object to select afterwards; `note` is an optional snackbar text
(paste without line values, §2.4).

| Op | Text change |
|----|-------------|
| `set` | per prop: replace the source literal's span; add a property line; or delete a line (§4.3). Several props = one edit = one undo step. Size of a Text = its `scale`. A class object's width/height = a `size` line. Line values of a later group member are refused (§2.4). |
| `add` | a new block at the insertion point. Defaults: Square `create.Square("Square1", x, y, 100, 100)`; Circle `create.Circle("Circle1", x, y, 50)`; Text `create.Text("Text1", x, y, 1, RGB(255, 255, 255), "Text")`; Picture `create.Picture("Cat", x, y, "pictures/cat.png")` (name from the file name); class `create.class.Player("Player", x, y)` plus `nil` for each `init` parameter without a default (the panel then says "Player needs init values: set them in code"). New names are unique (§4.5). |
| `paste` | like `add`, with the copied object's **same name** (58b) and its literal values; when that name already exists and the copy has line values (flipX, rotation, alpha, ...), the copy gets a free name (`Cat2`) and all its lines (decision 69a, 2026-12-04); a copy without line values keeps the name and joins the group (§2.4). Locked/code values are never copied (the note says so). Works across scenes; in another scene without that name it is a normal object with its line values. |
| `delete` | removes the block's lines (leading comments, create, attached lines) and one blank line if the block was surrounded by blank lines. If the object is the first of a group, its line values would move to the next member: the delete dialog says "Coin's other lines will then change the next Coin". |
| `order` | moves the block in the file (§4.6). |
| `rename` | §4.7. |
| `camera` / `cameraDelete` | edits, adds or removes the camera lines (§2.6). |

`sceneUses(name)`: a read-only call that lists the places in the project (file, line) that use a
name outside its blocks (the same exact uses as rename, §4.7). Delete asks "The code still uses
'Cat' in 3 places; they will show errors. Delete?" only when the list is not empty and no other
object keeps the name (otherwise it deletes at once, with Undo in the snackbar).

### 4.5 Names

The editor never writes a name that breaks the code:

- must be an identifier (`[A-Za-z_][A-Za-z0-9_]*`, D8: ASCII), not a keyword, not a built-in of
  §2.3 step 5 (`print`, `camera`, `create`, `dynamic`, `RGB`, `wait`, ...), not a module-level
  name of the scene script (a top-level variable, function, class or import would hide the
  object, §2.3); a project class name is allowed (`create.class.Player("Player", …)` is normal);
- `add` makes unique names: `Square1`, `Circle1`, `Text1` (lowest free number), a Picture's file
  name in CamelCase (`cat_idle.png` → `CatIdle`, `2.png` → `Picture1`), a class object the class
  name if free, else `Player2`;
- `paste` keeps the name (58b, a group); a rename **to** a name another object has is allowed
  and joins that group, after the confirmation "There is already an object named Coin; both will
  be called Coin" (then §2.4 applies);
- each error says why and suggests a free name (`Cat2`).

### 4.6 Draw order and the Layers panel (55a + Layers)

**How the engine orders drawing** (`murka-core/src/draw.rs` `build_draw_list_with`, checked
2026-12-03):

1. The scene tree is walked **depth-first, parent before children, children in the order they
   were added**. Objects of a `.mscn` file are added when the scene starts; every `create.*`
   object is added as the **last child of the scene root** at the moment the `create` call runs.
   So among the scene script's objects, **draw order = the order the create calls run**; for the
   top-level create lines of §2.1 that is **the order of the lines in the file** (later line =
   drawn on top).
2. An object's own `func draw()` drawings come right after it (above it, below later objects);
   children come after their parent.
3. Then the scene script's `func draw()` drawings (above all non-fixed objects).
4. Then all **`fixed = true`** objects, in the same tree order, and last the `draw.fixed`
   drawings. So a `fixed` object is always above every non-fixed one, whatever its line.
5. There is no z-index property; `visible = false` hides an object without changing its place.
   Taps use the reverse of this order (`engine-api.md` §22.3).

**Layers panel** (a side sheet on the left, toggled from the top bar): the shown objects
(§2.1) **in draw order, top of the list = drawn on top**, in three sections:

| Section | Content | Reorder |
|---------|---------|---------|
| **Fixed (always on top)** | objects with a literal `fixed = true` (attached line or class body), latest line first | within the section |
| **Objects** | all other shown objects, latest line first | within the section |
| **Scene file** | `.mscn` objects (below all code objects), greyed | no |

Each row: kind icon (or picture thumbnail), name, a group badge ("Coin ×3"), a lock when the row
cannot move, an eye icon (taps toggle `visible` through `set`; disabled for later group
members). A tap selects the object on the canvas (and scrolls the canvas to it if it is out of
view); long-press + drag reorders. "Bring forward" / "Send backward" in the floating toolbar are
the same as moving the row one place up / down. Objects whose `fixed` is code (`Cat.fixed =
isUi`) cannot move ("fixed is set in code"). Under the list: the hidden-objects chip and the
note "Objects made in code are drawn in the order the code creates them".

**The `order` op** (`to` = the new index among the shown objects in file order): the block of
the moved object `A` is cut (whole lines, §2.1 block incl. leading comments) and pasted
**directly after the block of the object that ends up just below it** in the list, or **directly
before the block of the object just above it** when `A` becomes the lowest. The lines between
the old and the new place are the **crossed lines**. The move is refused, with the reason and the
line (the row springs back, snackbar "Can't move Cat: line 12 `spawnEnemies()` is code the editor
can't move objects across; move it in the code"), when:

1. a crossed statement is **not one of**: another shown object block, a camera line, a blank or
   comment line, a declaration (`func`, handler, `class`, `import`, `from … import`), or a
   `var`/`const`/`global`/plain assignment whose value contains **no call** — so `wait(2)`,
   `if`/`for`/`while`, hidden creates, function calls and computed values are barriers (they
   could create objects, wait, or depend on `A`, and the editor cannot see what they do);
2. a crossed statement **uses `A`'s name** (bare `A`, or `"A"` in an object-name argument,
   §4.7), or binds a name that `A`'s block uses (`A.x = speed` crossing `speed = 5`);
3. `A`'s block uses the name of an object created by a crossed block (an opaque line
   `A.x = B.x + 10` cannot move above `B`'s create line);
4. a crossed block has **`A`'s name** (a group) and the project uses the name outside the blocks
   in a way that means "the oldest" (bare `A.x`, `find.object("A")`, `destroy.object("A")`,
   `camera.follow("A")`): reordering would change which object those mean. Handler filters
   (`func pressed("A")`) react to each member and do not block. Moving a group member also
   changes which member is "first" (§2.4); the verify step accepts that only if neither member
   has line values (otherwise refused: "the first Coin has lines that would then change another
   Coin").
5. the move would cross from one Layers section to another, or `A` is locked (fixed in code).

These rules guarantee that a move changes **only the drawing order** of the shown objects, never
what the code does. The verify step checks the new order and that every object's values are
unchanged.

### 4.7 Rename across scripts (59b)

Rename asks first, with the list of what will change: **"Rename Cat to Hero? 5 places in 3
files will change: …; 2 places are not changed: …"** (each row: file, line, the line's text;
tap = open there). Confirm applies everything as **one edit, one undo step** (all files or none).

`rename` with `check: true` returns only the two lists; with `check: false` it returns the new
texts. **Scope:**

- `object` (a name nobody else has, or a member of a group renamed alone): the object's create
  name literal and the leading name of its attached lines. For a name nobody else has, also
  **all exact uses** below in all scripts. For a group member renamed alone, uses are **not**
  changed (they still mean the group); the dialog says "The other 2 objects named Coin keep the
  name, and the code that uses Coin is not changed".
- `group` (offered as a second button for a group: "Rename all 3 Coins"): every create with that
  literal name in the scene script (shown and hidden ones), their attached lines, and all exact
  uses.

**Exact uses** (changed):

| Use | Example | How it is found |
|-----|---------|-----------------|
| bare name the compiler resolves to the object (§2.3 step 6) | `Cat.x = 5`, `Cat.jump(500)` in any function of any script | the resolver records the span of every bare name it resolves to a known object name (new, editor-only collector in `murka-lang`); locals, parameters, members, module names and globals with that name are therefore never touched |
| string literal in an object-name argument | `find.object("Cat")`, `destroy.object("Cat")`, `camera.follow("Cat")`, `Player.isTouching("Cat")` | exact text equal to the old name, in the first argument of these calls (list kept in `scenecode`, cross-checked against the API docs by a test) |
| handler filters | `func pressed("Cat")`, `hold`, `released`, `collision("Cat")` (not `.class(...)`) | AST handler filters |
| `.mscn` node names | — | not changed (other objects) |

**Not changed, listed** ("not changed"): f-strings that contain the name (`f"Cat{i}"`), the name
as text anywhere else (`print("Cat")`, `target = "Cat"` later passed to `find.object(target)`),
uses in files that do not parse (then the whole rename is refused: "player.murka has a syntax
error at line 4; fix it first"). Comments are neither changed nor listed. Class names
(`collision.class("Cat")`, `find.class`) are never touched.

**Checks before applying:** the new name passes §4.5 in the scene script, and **after** the
edit every file is parsed and resolved again: every renamed bare use must now resolve to the new
object name, and no other bare name may change its meaning (a local `Hero` in a function that
used `Cat.x` would capture `Hero.x`; refused: "In player.murka line 12 'Hero' is a local
variable; choose another name"). All or nothing.

---

## 5. Preview rendering

### 5.1 Decision: the Rust renderer in a `GLSurfaceView` in the editor process

`ScenePreviewView` (editor module) is a `GLSurfaceView` (ES 3.0, `RENDERMODE_WHEN_DIRTY`,
`setPreserveEGLContextOnPause(true)`) embedded with `AndroidView`. Its renderer calls a Rust
`ScenePreview` handle on the GL thread. The scene is drawn by the same code as the game:

1. `previewLoad` reads the scene code (§2) and builds a `SceneDesc` from it: the `.mscn` nodes
   first, then one `GameObject`/`Text` node per object in file order (§4.6), with the properties
   from the class body's literal property lines (classes, any file, parent classes first), then
   the create arguments, then the applied attached lines of the **first** object of a name only
   (§2.4) — the same order as at run time (§3.4). `murka-core::scene::instantiate` makes the
   `SceneTree`; **no script runs**, no physics, no audio.
2. `build_draw_list` (with no-op draw hooks) makes the `DrawList`; the renderer draws it with the
   **editor view** (§6) instead of the game camera.

Why: textures (premultiplied alpha, `rounding`, `texture.scale`, tint, flipX), circles and
rounded boxes (SDF shader) and texts (fontdue glyphs, Noto Sans or the project font, kerning,
measured size) look exactly as in the game, and the sizes the handles need (a picture's pixel
size, a text's measured box) come from the same code that the game uses. Nothing is implemented
twice and nothing drifts when the renderer changes.

Rejected: **Compose Canvas drawing** (own image decoding, own SDF rounding, Android text metrics
that differ from fontdue → wrong text boxes and handles, every look feature twice); running the
preview in the `:game` process (live IPC for every drag frame).

Cost and risk: one GL context in the editor process (a GPU driver crash would take the editor
down; the autosave keeps the texts). The preview runs no game code, so script errors, endless
loops and Box2D asserts cannot happen in it.

Missing or broken pictures are drawn as a placeholder (a grey checker box of the object's size,
100×100 by default) and the object gets a warning mark; the panel says "picture not found".
Class objects without a texture and without a shape get a dashed placeholder box with the class
name, so they can be selected. `fixed` objects are drawn relative to the start camera (the
frame), on top, like in the game.

### 5.2 Rust pieces

| Piece | Crate | Notes |
|-------|-------|-------|
| `scenecode` (read, edit, order, rename, uses, JSON) | `murka-core` | pure, no GL, desktop-tested; knows `create.*`, properties and their defaults from the class registry |
| object-name use collector | `murka-lang` resolver | optional: records `(source, span, name)` of bare names resolved to known objects (§4.7); off for normal compiles |
| `Renderer::render_with_fit(list, surface, fit: ViewFit)` | `murka-render` | `render` becomes `render_with_fit(list, surface, fit(design, surface, stretch))`; the editor passes `ViewFit { viewport: full, visible: [w / s, h / s] }` and camera `(cx, cy, zoom 1)` |
| `ScenePreview` | `murka-runtime` | texture store, text system, tree from the scene code, draw override, boxes; reuses `Player`'s texture/glyph upload path. Desktop tests: DrawList snapshots of fixture scenes |
| JNI wrappers | `murka-android/src/editor.rs` | thin |
| `murka scene <dir> <Scene>` | `murka-cli` | prints the scene-code JSON (debugging, tester); optional `--screenshot out.png --view cx,cy,s` draws the preview offscreen |

No new dependencies. The core stays free of GL/JNI; `scenecode` depends only on `murka-lang` and
murka-core itself. The VM is untouched (principle 2: this is an editor feature of text scripts;
a future visual mode edits its own graph and compiles to the same bytecode).

### 5.3 JNI functions (in `NativeBridge`, like `checkProject`)

| Function | Thread | Does |
|----------|--------|------|
| `sceneEdit(projectDir, paths[], texts[], scenePath, op): String` | any (background) | §4.4. `paths/texts` = unsaved texts (overlay, as `checkProject`) |
| `sceneUses(projectDir, paths[], texts[], name): String` | any | §4.4 |
| `previewCreate(assets, projectDir): Long` | GL | handle; assets give the default font |
| `previewSurfaceCreated(h)`, `previewSurfaceChanged(h, w, h)` | GL | a second `surfaceCreated` = lost context (as the player) |
| `previewLoad(h, paths[], texts[], scenePath): String` | GL | reads the scene, rebuilds the tree, returns the **scene document JSON** (§5.4) |
| `previewOverride(h, index, x, y, w, h, rotation)` / `previewClearOverride(h)` | GL | live drag: draws one object at a temporary box (text: `scale` from the height) without touching text |
| `previewReloadFiles(h)` | GL | forget decoded pictures/fonts (after an import or a change on disk) |
| `previewDraw(h, cx, cy, s)` | GL | draws with the editor view |
| `previewDestroy(h)` | GL | |

Kotlin posts GL-thread calls with `queueEvent` and awaits results with a `CompletableDeferred`.
For folder projects the run mirror is synced (if stale) before `previewLoad`, because Rust reads
pictures from it.

### 5.4 Scene document JSON (from `previewLoad`)

```
{"status":"ok",                       // or "parseError" (+ "error":{file,line,col,message,hints}), "noScript"
 "script":"main.murka",
 "design":{"w":1280,"h":720,"stretch":"expand"},
 "camera":{"present":true,"locked":false,"x":0,"y":0,"zoom":1,"line":3},
 "objects":[                                                         // file order = draw order
   {"i":0,"kind":"Picture","class":null,"base":"GameObject","name":"Cat","line":5,
    "x":-300,"y":-100,"w":128,"h":96,"rotation":0,"circle":false,      // box for hit tests/handles
    "fixed":false,"fixedLocked":false,"group":1,"groupFirst":true,     // group = objects with this name
    "props":{"x":-300,"y":-100,"picture":"pictures/cat.png","alpha":100,"visible":true, ...},
    "locked":{"alpha":{"line":7}},
    "warnings":["picture not found"]}],
 "hidden":[{"line":30,"reason":"inside func ready()"}],
 "mscnObjects":[{"name":"Floor","x":0,"y":-300,"w":1280,"h":40}],
 "classes":[{"name":"Player","base":"GameObject","file":"player.murka","initParams":["hp"]}],
 "pictures":["pictures/cat.png", ...]}   // project image files, for the picture field
```

The box (`x, y, w, h, rotation`) is the drawn box: size × `scale`, in game pixels, y up,
rotation in degrees clockwise.

---

## 6. View, coordinates, gestures

### 6.1 Coordinates

World = game pixels, origin at the screen center, y up, rotation clockwise (E1). The editor view
is `(cx, cy, s)`: the world point at the view's center and the screen pixels per game pixel.
For a view of `W × H` pixels:

```
screen → world:  wx = cx + (sx - W/2) / s        wy = cy - (sy - H/2) / s
world → screen:  sx = W/2 + (wx - cx) * s        sy = H/2 - (wy - cy) * s
```

A clockwise rotation `r` in the world is `rotate(r)` in Compose (screen y points down, positive
degrees turn clockwise there too). Rust gets the same `(cx, cy, s)` in `previewDraw`, so the GL
picture and the Compose overlay always match. `s = zoom × density`: the zoom label "100%" means
one game pixel per **dp**, so it means the same on every phone; zoom is limited to 5%…1000%.

### 6.2 The frame

The camera frame is the **design size** of `project.mproj` (`display.width × display.height`,
1280×720 or 720×1280 by orientation) divided by the camera zoom, centered on the camera. With
`stretch = "expand"` (the default) this is the part that **every** phone shows (wider phones show
more on the sides), so the frame label is "Visible on every screen". The frame is drawn as a
dashed outline; outside it the canvas is dimmed slightly. On opening, the view fits the frame
with a margin.

### 6.3 Gestures

| Gesture | Where | Effect |
|---------|-------|--------|
| tap | object | select it; a second tap at the same spot selects the object below (cycling) |
| tap | empty | deselect |
| drag (one finger) | object | select and move it (after touch slop); with snap, the center snaps to the grid |
| drag | handle of the selected object | resize / rotate |
| drag | empty | pan |
| two fingers | anywhere | pinch zoom around the fingers' center + pan; cancels a one-finger drag (its override is dropped) |
| buttons | bottom-left | zoom out, zoom % (tap = fit frame), zoom in |

Hit test (Kotlin, from the boxes of §5.4): the topmost object in the order of §4.6 (`fixed`
above the rest, later lines above earlier ones) whose rotated box contains the point (circles:
distance to the center). Locked x/y: selecting works, moving does not (snackbar "x is set in
code").

During a drag Kotlin calls `previewOverride` each frame and redraws; the text is edited **once,
on finger up** (one undo step). The override stays until the reloaded document arrives, so the
object does not jump back.

### 6.4 Handles

Handles are 20 dp circles with a 48 dp touch area, the same size at every zoom, in the theme's
primary color; the selection outline is the rotated box.

| Kind | Corner handles | Edge handles | Rotation |
|------|----------------|--------------|----------|
| Square, class object | free resize, opposite corner stays | one axis | yes |
| Picture | keep the aspect ratio | one axis | yes |
| Text | change `scale` (aspect kept) | — | yes |
| Circle | radius (one handle on the right) | — | yes |
| Camera frame | zoom (aspect kept) | — | — |

The rotation handle sits 32 dp above the top edge (in the object's rotated frame), joined by a
line; dragging turns the object around its center. It is hidden when the rotation is locked
(code, or a later group member). Class objects' size is a line value, so later group members of
a class have no resize handles. Sizes have a minimum of 1 game pixel and are written as whole
numbers.

### 6.5 Grid and snapping

- Grid size 8 / 16 / **32** / 64 / 128 game pixels (menu in the top bar); every 4th line is
  stronger; the axes x = 0 and y = 0 are marked. Lines closer than 8 dp on screen are skipped
  (only every k-th line is drawn).
- **Snap** toggle (on by default): moving snaps the center to the grid; resizing snaps the moved
  edge to grid lines; rotating snaps to 15°; the camera zoom snaps to 0.25 steps. Without snap,
  values are rounded to whole pixels/degrees.
- Grid visible, snap and grid size are app settings (`AppSettings`), the same for all projects.

---

## 7. Consistency with the code editor (WorkspaceSession)

- The scene editor is a new route `Route.SceneEditor(projectId, scene)` that uses the project's
  existing `WorkspaceSession` (from `EditorApplication.sessions`). It opens the scene script into
  `session.docs` with `openFile(path, show = false)` (the code editor's current file does not
  change). A rename opens the other changed files the same way.
- **Every edit** goes through `session.applyEdits(versions, {path: newText})`: on the main
  thread, if **every** doc still has the version the edit was computed from, it applies one
  minimal `Content.replace` (prefix/suffix diff) per file and calls `onEdited(doc)` for each →
  modified, autosave, `checkProject` debounce. Otherwise the result is dropped and the scene is
  re-read. Edits are serialized (one at a time).
- Because the change goes into Sora's `Content`, the code editor shows it at once and its own
  Undo can undo it too (per file).
- **Scene undo/redo:** `SceneEditorState` keeps its own stack (max 100). An entry is a list of
  minimal replaces `(path, offset, removed, inserted, versionBefore, versionAfter)` plus the
  selection before/after. Undo applies the inverse replaces through `applyEdits` **only if every
  doc's version is still the entry's `versionAfter`**; otherwise (a text was changed in the code
  editor) both stacks are cleared with the snackbar "The code changed; scene undo starts again".
- When the scene editor comes back to the front (from the code editor, settings, a run) it
  re-runs `previewLoad` if any doc version changed, and `previewReloadFiles` after imports or
  when a folder project's files may have changed.
- Save, autosave, the leave-project question, Run (saves first, starts from the main scene: 60a)
  are the session's existing functions; the scene editor's top bar has Save and Run like the
  code editor.
- Rotation lock: on entering, `requestedOrientation = SCREEN_ORIENTATION_SENSOR_LANDSCAPE`; on
  leaving, restore the previous value (`DisposableEffect`). `MainActivity` already handles
  orientation changes itself (`configChanges`), so nothing is recreated.

---

## 8. Screen layout (Material 3 Expressive, landscape)

- **Top app bar:** back, scene name with a drop-down (the project's scenes; "Main" marked),
  Layers toggle, Undo, Redo, Snap toggle, Grid menu (show grid, size), Errors badge (tap: the code
  editor's problem list), Code (opens the scene script in the code editor), Save, Run.
- **Canvas** fills the rest: GL preview + Compose overlay.
- **Layers panel** (left side sheet, about 280 dp, §4.6), open by default on wide screens.
- **"+ Add"** extended FAB (bottom-left above the zoom buttons) opens an FAB menu: Square, Circle,
  Text, Picture (picks a project picture, or "Import…" with the M13.2 import flow, then adds it),
  Camera (disabled when present), your classes (a sub-list; none: "No classes yet"), Scroll
  ("not available yet" snackbar). A new object is placed at the view center (snapped) and selected.
- **Floating toolbar** (M3 Expressive `HorizontalFloatingToolbar`) at the bottom center: Copy,
  Paste (also shown without a selection when the clipboard has an object; pastes at the view
  center), Delete, Bring forward, Send backward, Open in code (jumps to the create line).
- **Properties panel:** a side sheet on the right (about 320 dp, can be collapsed to a tab) while
  an object or the camera is selected. Each field commits on IME "Done" / focus loss (one undo
  step per commit); sliders commit when released. One object at a time (57a).

### 8.1 Properties panel (55a)

| Field | Control | Square | Circle | Text | Picture | Class object | Written as |
|-------|---------|:-:|:-:|:-:|:-:|:-:|-----------|
| Name | text (rename dialog, §4.7) | ✓ | ✓ | ✓ | ✓ | ✓ | create arg 1 (+ attached lines, uses) |
| X, Y | numbers | ✓ | ✓ | ✓ | ✓ | ✓ | args 2, 3 (or an `xy`/`x`/`y` line that is the source) |
| Width, Height | numbers | ✓ | | | ✓ (+ "Picture size" reset) | ✓ (line) | args 4, 5 / Picture args 5, 6 / class `size` line |
| Radius | number | | ✓ | | | | arg 4 |
| Size (scale) | number | | | ✓ | | | arg 4 |
| Text | multi-line text | | | ✓ | | Text classes: line | arg 6 |
| Color | swatch → dialog (presets, R/G/B sliders, hex) | ✓ (line) | ✓ (line) | ✓ | ✓ (tint, line) | ✓ (line) | `color` line / Text arg 5 |
| Picture | picture menu + Import… + None | ✓ (line) | ✓ (line) | | ✓ (no None) | ✓ (line) | `texture = load.texture(...)` line / Picture arg 4 |
| Rotation | number + 15° buttons | line | line | line | line | line | `rotation` line |
| Alpha | slider 0–100 | line | line | line | line | line | `alpha` line |
| Visible | switch | line | line | line | line | line | `visible` line |
| Flip X | switch | line | line | | line | line | `flipX` line (texts ignore flipX, §22.9) |
| Physics | segmented: None / Dynamic / Static / Kinematic | line | line | line | line | line | `type` line |
| Sensor (74a) | switch "touches but never pushes", shown with a body type, under Collision | line | line | line | line | line | `body.sensor = true` line (after the Collision lines; `false` = default, the line is deleted) |

"line" = a line value: locked for later members of a group, with the banner of §2.4 at the top of
the panel instead of a lock per field. Values of a class object start from its class body (shown
as the value, written as a property line when changed). Everything else (rounding, gravity, body
material, font, fixed, …) is set in code. Draw order: Layers panel / Bring forward / Send
backward (§4.6). The camera's panel: X, Y, Zoom.

Strings: all texts in `strings.xml` (English), prefix `scene_`.

---

## 9. Scenes (56a)

- The workspace drawer gets a **Scenes** section above the files: one row per scene of
  `project.mproj` (`scenes` map), the main scene marked with a star. Tap: open it in the scene
  editor. Row menu: "Set as main scene", "Open script". The drawer item "Visual scene editor"
  opens the last edited scene (else the main scene).
- **New scene** (button in the section): a dialog asks for the name (letters, digits, `_`; not an
  existing scene, case-insensitive). It creates `<Name><ext>` in the project folder (ext = the
  project's script extension; refused if that file exists: "a file named Level1.murka already
  exists") with an empty text, adds `Name: {script: res("<file>")}` to `scenes`, and opens it in
  the scene editor.
- Writing `project.mproj` uses `MprojDocument` like the project settings screen. If
  `project.mproj` is open in the code editor with unsaved changes, scene management refuses with
  "Save or undo the changes of project.mproj first".
- Rename and delete of scenes: not in M14 (code editor / later).

---

## 10. Steps for the coder

Each step ends with `tools/check.sh` green (desktop + both Android targets) and the step's tests.

| Step | Content | Tests |
|------|---------|-------|
| **S1** Engine: `create.Picture` | runtime (`script/modules.rs`), compile checks (arity, literal path, aliases), project index known name, docs entry, error hints (`engine-api.md` §22.10) | fixture project; snapshot tests of every message; `murka check` on a missing path |
| **S2** Scene code reader | `murka-core::scenecode::read`: object blocks, literal/locked values, sources, groups (first member, locked line values), fixed, camera, hidden list, `.mscn` objects, classes (class-body literal properties, parents across files), pictures list; JSON; `murka scene <dir> <Scene>` | round-trip fixtures (below), JSON snapshots |
| **S3** Scene code edits | ops `set`/`add`/`paste`/`delete`/`camera*` (§4.4), names (§4.5), formatting (§4.3), insertion point, verify-after-edit, stale guard, multi-file result | for every fixture × every op: result parses, re-read gives the expected values, **bytes outside the changed ranges are identical**, applying the inverse replaces gives the original texts; `set` to the current value changes nothing |
| **S3b** Order and rename | `order` with the rules of §4.6; resolver use collector in `murka-lang`; `rename` (`check`/apply, scopes, exact uses, verify by re-resolving), `sceneUses` | fixtures for every refusal rule of §4.6 (each barrier kind, name use both ways, groups, sections) and for rename (locals/params/members with the old or new name untouched, handler filters, object-name arguments, f-strings and other strings listed as not changed, a file with a syntax error → refused, a new name that a local would capture → refused, group vs object scope) |
| **S4** Preview | `render_with_fit`; `murka-runtime::ScenePreview` (SceneDesc from the scene code, instantiate, boxes, override, placeholders, reload); optional `murka scene --screenshot` | DrawList snapshots (shapes, picture, text box sizes, class body values, `.mscn` + code order, fixed on top, group members, missing picture); boxes JSON |
| **S5** JNI + bridge | §5.3 functions in `editor.rs`/`android/jni.rs`, `NativeBridge` externals, `EngineBridge` suspend wrappers, `ScenePreviewView` (GLSurfaceView, queueEvent, CompletableDeferred, lifecycle, context loss); android-expert reviews | Rust tests of the JSON/data-syntax adapters; on device: view survives pause/resume |
| **S6a** Scene editor: view and moving | route, landscape lock, top bar, overlay (grid, frame, selection), view math, gestures, hit test, move with snapping, `applyEdits` (multi-file, all-or-nothing), undo/redo stack, parse-error state, hidden chip | JVM unit tests: view math, hit test (rotated boxes, circles, order of §4.6), snapping, prefix/suffix diff (surrogates), undo invalidation with several files |
| **S6b** Handles, Add, panel, actions | resize/rotate handles, Add menu (incl. Picture import, classes, Camera, Scroll stub), properties panel (group banner, locks), color dialog, copy/paste (same name, note) / delete (with `sceneUses`), rename dialog with both lists and the group choice, camera frame editing | JVM tests of handle math (aspect, opposite corner, text scale, circle radius, camera zoom) |
| **S6c** Layers panel | sections, rows (thumbnail, group badge, lock, eye), tap-to-select, long-press drag reorder with spring-back and reason, Bring forward / Send backward through the same `order` op | JVM test: list index ↔ file index ↔ `to` mapping per section |
| **S7** Scenes | drawer Scenes section, New scene, Set main, scene picker in the top bar, "no script" state | `MprojDocument` write tests (scenes map kept, other keys and comments kept) |

**Round-trip fixtures (S2/S3/S3b)**, each a `.murka` text in `murka-core` tests:

1. comments: above a create (leading comments), at the end of a create line, between attached
   lines, inside a multi-line call between arguments;
2. CRLF file (edits keep CRLF, new lines use CRLF), mixed endings, no final line break, BOM;
3. tab indentation and an indented top-level create (new lines copy the indentation);
4. trailing commas (`create.Square("A", 0, 0, 10, 10,)`), Picture with trailing comma + adding
   width/height;
5. multi-line calls (`create.Text(\n  "Score", 0, 500, 1,\n  RGB(255, 255, 255),\n  "Score: 0")`);
6. f-strings: Text with `f"Score: {points}"` (text locked, object shown), name `f"Enemy{i}"`
   (hidden);
7. Unicode: Cyrillic and emoji before an edited argument on the same line (`"Счёт 🐱"` then `x`
   edited), Cyrillic comments, `"\u{1F431}"` escapes;
8. parentheses and signs: `(100)`, `-300`, `- 300`, `12.50`;
9. attached lines: `Cat.xy = 1, 2` / `Cat.x = 5` as sources, `Cat.size = 64, 64` on a Square,
   computed `Cat.x = screen.width / 2` (x locked), `Cat.alpha.smooth = 0, 1` (alpha locked),
   method calls (opaque), a property line of `Cat` after other code (not attached);
10. groups: three `Coin`s (first editable, later ones line values locked, create args editable),
    a hidden `create.Square("Coin", …)` before the first shown one, paste into a group (no lines
    written), paste into another scene (lines written), a non-identifier name;
11. hidden objects: inside `func ready()`, `if`, `for`, `a = create.Square(...)`, `;` on one line;
12. classes: `create.class.Player`, `create.Player`, class in another file, parent class body
    values, required `init` parameters, a class named `Square` (hidden: compile error);
13. camera lines: none, one, all three, twice (locked), computed (locked);
14. insertion point: empty file, only imports/globals, only funcs/classes, objects after a
    `wait(2)`, objects after the first `func`;
15. order: across blocks, comments, camera lines and declarations (allowed); across `wait`, `if`,
    a call, a hidden create, a computed assignment (refused); a crossed line uses the name, the
    block uses a crossed name, a crossed object's name used by an opaque line (refused); group
    members with and without "oldest" uses; across sections (refused); fixed in code (refused);
    first/last position;
16. delete: block with leading comments, last block in the file, block between blank lines, the
    first member of a group;
17. default values: rotation 0 removes the line, but a line with a trailing comment gets `0`;
18. parse errors: unterminated string, missing `end` (refused, error JSON); a rename touching a
    second file that does not parse (refused);
19. stale guard: index/name mismatch refused;
20. rename: uses in three files, a function parameter named like the object (untouched), a
    member `self.Cat` / class field `Cat` (untouched), `find.object("Cat")`, `camera.follow`,
    `isTouching`, `func collision("Cat")`, `collision.class("Cat")` (untouched), `print("Cat")`
    and `f"Cat{i}"` (listed), new name captured by a local (refused), group rename (all creates
    incl. hidden ones).

**Device checklist (S6/S7):** both ABIs; pinch/pan smooth at 60 fps with 200 objects and 20
pictures; drag shows no jump on finger up; texts and pictures match a Run of the same scene
pixel for pixel (screenshots at the same view); Layers drag reorders and the canvas updates;
undo/redo across the code editor, also for a multi-file rename; autosave after scene edits
survives killing the app; folder project: imported picture appears in the preview; pause/resume
and GL context loss keep the preview; landscape lock is undone when leaving.

---

## 11. Risks

| Risk | Mitigation |
|------|-----------|
| The reader misreads an unusual code pattern and an edit damages the user's code | edits touch only literal spans and whole lines of recognized blocks; verify-after-edit (§4.1.4); undo; the fixture set of §10 |
| A block move changes what the code does | conservative crossing rules (§4.6): only blocks, camera lines, declarations and call-free assignments may be crossed; name checks both ways |
| A rename changes the meaning of other code | only resolver-confirmed bare uses and exact name arguments; re-resolve after the edit; everything else listed, not changed; all or nothing |
| Groups surprise users (line values change the first member) | the editor never writes such lines for later members; the panel banner explains why; Layers shows group badges |
| The preview differs from the game (code after the create lines; `init`/`ready` not run) | locked values for everything visible in the block; the help text; the hidden-objects chip |
| `GLSurfaceView` inside Compose: z-order, flicker on navigation, black frames on resume | `RENDERMODE_WHEN_DIRTY`, overlay is a normal Compose layer above the SurfaceView; android-expert reviews S5 |
| GL driver crash takes the editor down | no game code runs in the preview; autosave every 2 min and on background |
| Re-reading the whole project (classes, rename resolution) on every edit is slow on big projects | files are small; if measured slow, cache per-file summaries by text hash in the preview handle |
| Two-way edits (scene + code editor) confuse the undo history | version checks per file; scene undo clears itself when the code changed |
| `create.Picture` changes the engine API near v1 | small, additive, follows the existing `create` patterns and the error-hint rules |

---

## 12. Rejected technical alternatives

- **Writing `.mscn`** — rejected by the user (31б).
- **Editing via regular expressions in Kotlin** — breaks on multi-line calls, comments, strings
  with commas or parentheses; duplicates the grammar. The parser already exists.
- **Re-printing the whole file from the AST** — loses comments and the user's formatting.
- **Rust returning line/column edits to Kotlin** — mixes code points and UTF-16; whole texts in,
  whole texts out plus a Kotlin prefix/suffix diff is simpler and exact.
- **JSON parser in Rust for ops** — the data-value syntax reader already exists on both sides.
- **Using Sora's undo for the scene editor** — Sora merges edits by timing and cursor and keeps
  one history per file; an explicit stack with version checks is predictable and covers
  multi-file renames.
- **Text search for rename** — would rename locals, parameters, fields and unrelated strings;
  the resolver knows what a bare name means.
- **A z-index property for layers** — the engine has none (draw order = creation order, §4.6);
  reordering the lines keeps the code the single source of truth.
- **Compose Canvas preview** — §5.1.

---

## 13. Open points

None that need the user. (Grid default 32, snap on, zoom label in dp, new-name patterns and the
Layers sections are design choices of this document and can be changed without other effects.)

---

## 14. User decisions (2026-12-03)

| Q | Decision |
|---|----------|
| 50 | (a) top-level `create.*` lines with literal arguments plus their directly following property lines (§2.1) |
| 51 | (a) objects made by code are not shown; a chip says how many and lists them (§2.5) |
| 52 | (a) new engine API `create.Picture(name, x, y, path [, width, height])` (§3) |
| 53 | (a) one camera per scene, frame + `camera.x/y/zoom` lines (§2.6) |
| 54 | (a) new objects after the last object block, else before the first `func`/`class`, no markers (§4.3) |
| 55 | (a) the panel fields of §8.1; draw order by reordering the create lines, **plus a Layers panel** with drag reorder (§4.6) |
| 56 | (a) scene management in M14 (§9) |
| 57 | (a) one object at a time; multi-select later |
| 58 | (b) paste keeps the name (a group); later group members' line values are locked with an explanation (§2.4) |
| 59 | (b) rename also renames the exact uses in all scripts after showing the list; ambiguous ones are listed as not changed; verified, all or nothing (§4.7) |
| 60 | (a) Run in the scene editor runs the game from the main scene |

- **69a (2026-12-04):** paste of a copy whose name is taken and which has line values (`Cat.flipX = true`, rotation, alpha, visible, type, fixed, ...) gives it a free name (`Cat2`) with all its lines, because a `Cat.flipX` line would change the first `Cat`. A copy without line values still keeps the name (58b).

## 15. Implementation notes (M14)

Where the code differs from (or adds to) the sections above:

**Phase 1 (Rust, S1–S4)**

1. Op keys that are MurkaPL keywords are quoted in the data syntax: `{op: "add", kind: "Class",
   "class": "Player", props: {...}}`. The Kotlin writer (`SceneOps`, through `inline()`) does this
   for every key that is not a plain name.
2. `order`: Kotlin maps the Layers section position to the file index (`to` = the object's index
   among all shown objects after the move, `Layers.orderTarget`); Rust only refuses moves of
   objects whose `fixed` is set in code ("fixed-in-code").
3. Preview: a missing picture is drawn as a grey box; a class object with neither shape nor
   picture is a faint dashed box, and the overlay may show its class name.
4. `add` with a taken name picks a free variant (`Square2`); an invalid name is refused with a
   suggestion. `paste` of an object whose name is a keyword or a built-in name renames it and
   says so in the answer's `note` (shown as a snackbar).
5. `paste` takes an optional `locked: [...]` in its object: keys whose values came from code
   (not literals), so the pasted object says where its values are missing.
6. Rename also refuses when a use of the new name was undefined before and would mean the
   object after the rename.
7. Fixes after phase 1: `set` (and `camera`) without `props`, with empty `props`, or with an
   unknown top-level key is an error (`unknown key 'values' in the 'set' operation (it takes op,
   index, name, props)`; every op checks its keys, `paste` also the keys of its object). `order`
   no longer leaves a leading blank line or two blank lines in a row when it moves a block that
   was separated by blank lines.

**Phase 2 (Android, S5–S7)**

8. JNI (§5.3): `sceneEdit(projectDir, paths[], texts[], scene, op)`,
   `sceneUses(projectDir, paths[], texts[], scene, name)` (a scene parameter was added) and
   `previewLoad(h, paths[], texts[], scene)` take the **scene name** (Rust finds the script
   through project.mproj), not a script path. `previewCreate` reads the default font from the
   APK assets once (`ScenePreview::set_default_font`); `previewReloadFiles` rebuilds the
   renderer, so JNI recreates it on the GL thread.
9. Scene undo (§7) keeps, per document, the version its last step left it at. An entry is
   applied only while its documents still have those versions; a change in the code editor
   between two scene edits drops the older entries (their offsets would not fit), and an undo
   that finds a changed document clears both stacks with "Scene undo was reset". `applyEdits`
   is all or nothing: every document the edit read must still be at the version it was read at
   (`EditVersions`).
10. "+ Add" is an extended FAB with a dropdown menu (a FAB menu is too tall in landscape);
    Camera is disabled when the scene has one; Scroll shows "not available yet".
11. Layers rows show a kind icon, not a picture thumbnail (gap). Long-press and drag reorders
    inside a section; the move is one `order` op, and a refused move springs back.
12. The landscape lock is counted, so switching scenes in the picker (the old screen leaves
    while the new one enters) does not rotate the screen in between.
13. The drawer's "Visual scene editor" opens the last edited scene, else the main one; with no
    scenes it opens "New scene".
14. The grid (and the axes) is drawn by GL **under** the scene, so objects cover it: a new native
    `previewSetGrid(h, step, base, weak, strong, axis, linePx, axisPx)` (step 0 = off; colors
    ARGB) sets it before each `previewDraw`. Kotlin thins it out so drawn lines stay at least
    14 dp apart (snapping keeps the set grid size).
15. Handles: 12 dp dots with 48 dp touch targets (nearest wins; inside a box, away from a dot,
    the touch moves the object). On a box smaller than 72 dp on screen the handles sit 14 dp
    outside its corners; edge handles only on sides of at least 112 dp. A grabbed handle keeps
    its offset to the finger. The frame label sits inside the frame's top-left corner.
16. The canvas is clipped, and the view re-fits the frame when the canvas changes size (a panel
    opens or closes, the screen turns) until the user pans or zooms; then it keeps its center.
    "+ Add" and the zoom pill share the bottom row (the pill wraps under the button on a
    narrow canvas; "+ Add" is icon-only there).
17. The selection toolbar is a compact 48 dp bar (Copy, Paste, Delete, and a menu with Bring
    forward, Send backward, Open in code) that floats above the selection, or below it when
    there is no room, clamped to the canvas (`ToolbarPlacement`), so it never covers the
    selection or its handles; it is hidden while dragging.
18. Both side panels are open together only on windows of at least 1200 dp (the canvas keeps
    about half the width); on narrower ones opening Layers closes Properties and vice versa.

---

## Appendix A. Options not chosen (for reference)

- 50b (only create lines): no attached lines; the panel would keep only create-argument fields.
- 51b (code-made objects shown grey): would need running the scene script in the editor process.
- 52b (Square + texture line): no engine change, two lines per picture.
- 53b (hide Camera for now).
- 54b (`# --- scene ---` marker block): only objects inside the markers would be editable.
- 56b (scenes later): the scene editor would edit only the main scene.
- 57b (multi-select now): selection sets, multi-object ops.
- 58a (paste makes a unique name `Coin2`): no groups from the editor; line values always editable.
- 59a (rename only the object's own lines, list other uses).
- 60b (Run starts the edited scene): needs a start-scene extra for the player.
