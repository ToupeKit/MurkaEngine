# MurkaEngine collision editor (M14.1): design

Status: **design approved in its decisions, 2026-12-04**, owned by the architect. Not implemented
yet. Implements the "Collision editor (M14.1)" part of `docs/editor-ui.md` and the "exact texture
outline" that `docs/engine-api.md` §10.2 / E10 promised for right after v1.

**User decisions (2026-12-04):** 62b, 63a **plus separate `texture.flipX` / `collision.flipX`**,
64b, 65a, 66a, 67a **as a long press on Run**, 68a. Summary in §16; the sections below follow them.

Related documents: `docs/editor-ui.md` (UI decisions, M13.2/M14 implementation notes),
`docs/scene-editor.md` (M14: view math §6, handles §6.4, grid §6.5 and §15.14, `WorkspaceSession`
round trip §7, landscape lock §15.12), `docs/engine-api.md` (§1.4 coordinates, §4.2 parts, §6.4
`load`, §10 physics, §22.4 error hints, §22.6 physics notes, §22.9 `flipX`), `docs/mscn.md` (§4
value syntax, `format::flat`), `docs/ARCHITECTURE.md` (§4 crates, §8.3 physics, §13.2 JNI).

---

## 1. Summary

- A new text file type **`.mcol`** holds the collision shapes of one picture: **polygons**,
  **rectangles**, **circles** and **capsules**, in **picture pixels, (0, 0) = the picture's
  center, y up** (the engine's own convention, E1). It is a flat data document (`mcol 1` header,
  the shared value syntax of `docs/mscn.md` §4), so the existing reader is reused; a dedicated
  writer gives a canonical, diff-friendly text (one polygon point per line).
- Scripts attach it with **`Cat.collision = load.collision("collisions/cat.mcol")`**. The shapes
  follow the object: they are stretched from the file's reference `size` to the object's size ×
  `scale`, turn with `rotation`, and are mirrored by `flipX` (63a). `Cat.texture.flipX` mirrors
  only the picture, `Cat.collision.flipX` only the collision (§3.2).
- **`body.shape = "auto"` (the default) now follows the picture's outline** for every object with
  a picture (62b; changes existing games, accepted): the picture's opaque part is traced at run
  time with the same code as the editor's **Auto**. Objects without a picture and `create.Circle`
  objects keep the box / circle of E10. `"box"` gives the old rectangle; `"texture"` stays as a
  name for "always the picture's outline" (§3.1).
- Box2D takes only convex polygons of at most 8 corners, so every outline (concave, any number of
  points) is **split into convex pieces in Rust** (ear clipping + Hertel–Mehlhorn merge + split of
  pieces above 8 corners; written by us, no new dependency). Pieces are computed once per file and
  cached; a body gets one Box2D shape per piece.
- Tracing: alpha mask (alpha ≥ 50 %) → **contour walk on pixel edges** (marching squares,
  4-connected) → outer outlines only → **Douglas–Peucker** simplification with a "Detail" value,
  kept simple (no self-crossing) → the same convex split.
- The **collision editor** (always landscape, opened from the drawer or by tapping a `.mcol`
  file) shows the picture with the grid over it, the shapes with draggable points and handles,
  the convex split on demand, an **Auto** sheet with a Detail slider, undo/redo and Save. Every
  committed edit is written through Rust's canonical writer into the file's `OpenDoc` of the
  M13.2 `WorkspaceSession`, so unsaved markers, autosave, error checks, Save and Run work
  unchanged (same pattern as the scene editor, `scene-editor.md` §7).
- Everything geometric (format, validation, tracing, convex split) lives in **`murka-core`**
  (pure Rust, desktop-tested); `murka-physics` only learns convex polygons, capsules and offset
  circles. Kotlin never computes pieces or traces.

```
 Kotlin (editor)                                   Rust (libmurka.so)
 ┌───────────────────────────────────┐
 │ CollisionEditorScreen (landscape) │
 │  ├ CollisionCanvas (Compose):     │  picture (Bitmap), grid, shapes, points, handles,
 │  │  view math, hit tests, snapping│  pieces, problems (all drawn by Compose)
 │  ├ Add menu, toolbar, Auto sheet  │
 │ CollisionEditorState              │
 │  (McolModel snapshots = undo)     │
 │   │ model as data syntax          │
 │   ▼ background thread             │
 │ EngineBridge.collisionWrite ──────────────────────► collision::{parse, validate, write,
 │   ◄── canonical text + pieces + problems ──────────  build}  (murka-core)
 │ EngineBridge.collisionTrace ──────────────────────► collision::trace (mask cached in a
 │   ◄── polygons (mcol units) + pieces ──────────────  TraceHandle per Auto sheet)
 │   ▼ main thread                   │
 │ WorkspaceSession.applyEdits({path: newText})  (unchanged M13.2/M14 machinery)
 └───────────────────────────────────┘

 Game (murka-core):  load.collision → CollisionStore (parse + validate + pieces, cached, shared)
                     ObjectData: collision path + collision.flipX (per object)
                     obj.collision / body.shape → ScenePhysics::sync → one Box2D shape per piece
```

---

## 2. The `.mcol` file

### 2.1 Example (canonical form)

```
# Collision shapes, made with the MurkaEngine collision editor.
# Units: pixels of the picture, (0, 0) = its center, y up. Angles: degrees, clockwise.
mcol 1

picture = res("pictures/cat.png")
size = [128, 96]
shapes = [
    {polygon: [
        [-40, -48],
        [40, -48],
        [52, 10],
        [0, 48],
        [-52, 10],
    ]},
    {rect: [0, 30, 40, 16]},
    {rect: [20, -10, 30, 10], rotation: 15},
    {circle: [0, 30, 12]},
    {capsule: [-20, 0, 60, 20], rotation: 90},
]
```

### 2.2 Keys

| Key | Required | Value |
|-----|:-:|-------|
| header `mcol 1` | yes | format version (integer). Newer → error "this file was made by a newer MurkaEngine (mcol 2)"; older versions are upgraded on read. |
| `picture` | no | `res("path")` of the picture the shapes were made for. **Only the editor uses it** (to show it and for Auto). The game never opens it, so a missing picture is not a run-time error. |
| `size` | yes | `[width, height]`, both > 0: the **reference box** the coordinates are relative to; the picture's pixel size when the file was made. |
| `shapes` | yes (may be `[]`) | list of shape maps, §2.3. |
| other keys | — | warning "unknown setting 'x' (ignored)"; kept unchanged when the editor writes the file (like `mscn.md` §5 rule 8). |

### 2.3 Shapes

| Shape | Form | Meaning |
|-------|------|---------|
| polygon | `{polygon: [[x, y], [x, y], [x, y], ...]}` | any simple outline (concave allowed), 3–1000 points, either winding. Must not cross itself. |
| rectangle | `{rect: [x, y, width, height]}` + optional `rotation: deg` | center `x, y` (same order as `create.Square`) |
| circle | `{circle: [x, y, radius]}` | same order as `create.Circle` |
| capsule | `{capsule: [x, y, width, height]}` + optional `rotation: deg` | a rectangle whose two shorter sides are half circles (a "pill"); `width == height` is a circle. Same handles as a rectangle in the editor. |

- Numbers may be ints or floats; all must be finite, |v| ≤ 100000; sizes and radius > 0.
- Unknown keys inside a shape map: warning, kept (room for later `sensor: true`, `friction: 20`).
- Limits (guards against broken files): at most 256 shapes, 1000 points per polygon, 512 convex
  pieces per file. Beyond: error with the numbers.
- Holes are not a thing: a polygon is always solid inside.

### 2.4 Why these units (decision of this document)

**Picture pixels, origin at the picture center, y up, scaled by `size`:**

- It is the engine's own convention (E1): an object's `x, y` is its center, y grows up, angles
  are clockwise degrees. The point `[0, 0]` is the object's position, mirroring (`flipX`) is
  "negate x", scaling is "multiply". Nothing has to be explained twice.
- Picture pixels are what the user sees in the editor (grid in pixels; a 32×32 sprite has
  numbers up to 16), so hand-reading the file makes sense.
- `size` makes the file independent of the picture's resolution and of the object's size: a cat
  drawn with `size = 64, 48` gets half-size shapes; a picture re-exported at double resolution
  keeps working as long as its aspect ratio is the same.

Rejected: **0…1 fractions of the picture** (unreadable, non-integer everywhere); **top-left origin,
y down** like image editors (every runtime use would flip and shift; mirroring and rotation would
need the size); **game pixels independent of the object size** (breaks when the object is resized,
which the scene editor does all the time).

The editor snaps points to the grid, or rounds them to **0.5 picture pixels** without snapping
(pixel corners of odd-sized pictures are at .5). The writer writes ints as ints and other numbers
with at most 2 decimals (`12.5`, never `12.500000001`). The game uses the numbers as they are.

### 2.5 Canonical writer (`write_mcol`)

1. The fixed two-line comment, `mcol 1`, a blank line, `picture` (if any), `size`, unknown keys
   (in read order), `shapes`.
2. 4-space indentation, LF, final newline, no trailing spaces.
3. `shapes = [` then one shape per line with a trailing comma; a polygon is written as
   `{polygon: [` + **one point per line** (8 spaces) + `]},`, so moving one point changes one line.
   `rotation` is written only when not 0; unknown shape keys after the known ones.
4. `write(parse(text)) == text` for canonical text, `parse(write(doc)) == doc` (tested).
5. Comments written by hand are **not kept** when the editor saves (as `.mscn`, `mscn.md` §3.6);
   the help text says so. The file is data the editor owns; hand edits of values are kept.

Reading uses `format::flat::parse_flat(source, text, "mcol", 1)` plus a typed conversion
(`collision::mcol::from_flat`) with `file:line:col` diagnostics per bad value.

### 2.6 How the shapes follow the object (runtime placement)

For an object with effective size `W × H` (`ObjectData::effective_size`, so the picture's size by
default) and world scale `s` (`global_xform(...).scale`, `abs`):

```
sx = W * s / size.w        sy = H * s / size.h        f = mirrored ? -1 : 1   (§3.2)
point  (x, y)          →  (f * x * sx, y * sy)                      in the body's frame
circle (x, y, r)       →  center as a point, radius r * min(sx, sy)
capsule                →  its two end centers as points, radius (short side / 2) * min(sx, sy)
rect / rotated shapes  →  their corners are computed in file units first (pieces), then placed
```

- **rotation** is the body's own rotation (the object's `rotation`), so nothing is done here.
- **Mirroring** (63a): `flipX` mirrors the shapes with the picture; `collision.flipX` /
  `texture.flipX` give separate control (§3.2). Mirroring reverses the winding; Box2D's
  `b2ComputeHull` re-sorts the corners, so pieces stay valid.
- **Non-uniform stretch** (object aspect ≠ `size` aspect): polygons and rectangles stretch exactly
  (an affine map keeps convex pieces convex); circles and capsules cannot become ellipses and use
  the smaller factor, so they stay inside the drawn picture.
- **`texture.scale`** does not change the collision (as today: it changes only the picture,
  §10.2). **`rounding` / `body.rounding`** do not change a collision file or a traced outline (the
  outline is already exact); they still round the drawn picture and still round `"box"` bodies.
  Because `"auto"` is now the outline for pictured objects (62b), a **physics** object that has a
  picture, `body.shape` `"auto"` and `rounding` or `body.rounding` above 0 gets a one-time console
  warning: `Cat's body follows its picture's outline, so rounding does not round the body; write
  Cat.body.shape = "box" for a rounded rectangle`. Both facts go into the docs entries of
  `collision`, `body.rounding` and `body.shape`.
- A piece that becomes degenerate at a tiny scale (Box2D welds corners closer than its linear slop,
  0.5 px at 100 px/m; `b2ComputeHull` returns 0 corners) is skipped. If **no** piece is left, the
  body gets the automatic rectangle (consistent with "objects smaller than 2×2 collide as 2×2",
  §22.6), so a body never has zero shapes by accident.
- Mass: every piece has density 1 kg/m², so the mass is the area of the pieces (overlapping hand
  drawn shapes count twice; harmless, documented). Box2D computes the center of mass from the
  pieces; the object's `x, y` stays the body origin (the picture center).

---

## 3. Engine API

### 3.1 New names

```
Cat.collision = load.collision("collisions/cat.mcol")  # the shapes of the file
Cat.collision.flipX = true                             # mirror only the collision
Cat.texture.flipX = true                               # mirror only the picture
Cat.collision = nil                                    # back to body.shape "auto"
Cat.body.shape = "box"                                 # the old rectangle (rounded by rounding)
```

| Name | Meaning |
|------|---------|
| `load.collision(path)` | reads a `.mcol` file of the project (path in quotes, from the project folder, like `load.texture`); parsed, checked and split into pieces **once** per path and run (`CollisionStore`), so calling it in a class body for 100 objects is cheap. Returns a **collision value** (the shared file). |
| collision value | a native object like a texture value: `str()` / `print` show `collision("collisions/cat.mcol")`; `.path` gives the path text; two values of the same file are equal. |
| `obj.collision` | `GameObject` property (every class, `Text` too), default `nil`. **Assign** a collision value, another object's `collision` (copies the file, not its `flipX`, like `texture`) or `nil`. **Reading** it gives the object's own **collision part** (like `obj.texture`, `engine-api.md` §4.2: "a part always belongs to its object"), or `nil` when there is none; the part prints like the value and has `.path` and `.flipX`. Settable in a class body, in `.mscn` (`collision = res("collisions/cat.mcol")`) and inside methods without `self.`. Cannot change smoothly. |
| `obj.collision.flipX` | `true`/`false` (default `false`), stored **per object** (`ObjectData::collision_flip_x`), not in the shared file: mirrors only this object's collision (§3.2). Kept when another file is assigned; `Cat.collision.flipX` while `collision` is `nil` is the error "Cat has no collision file" (as `texture.scale` without a texture). |
| `obj.texture.flipX` | **new** (does not exist today; parts of `texture` are `scale` and `rounding`): `true`/`false`, default `false`, per object (`ObjectData::texture_flip_x`): mirrors only the drawn picture (and animation frames). Kept when `texture` changes, like `texture.scale`. |
| `body.shape = "auto"` | (62b) **the default**: for an object **with a picture** (`texture`, `create.Picture`, an animation) and a `shape` that is not `"Circle"`: the traced outline of its picture (§4.3, Detail 50, cached per picture). Otherwise as before (E10): circle for `create.Circle` objects, rectangle of the size (rounded by `rounding`/`body.rounding`) for the rest. Kinematic objects: still no shape. |
| `body.shape = "box"` | the rectangle of the object's size, rounded by `rounding`/`body.rounding` (the old `"auto"` for pictured objects). |
| `body.shape = "circle"` | unchanged. |
| `body.shape = "texture"` | kept for compatibility and as the explicit choice: **always** the picture's outline, also for a `create.Circle` with a picture and for kinematic objects. Without a picture: the rectangle plus a one-time console warning `Cat has no picture to trace; it uses a rectangle`. |
| `body.shape = "collision"` | new value: "use `collision`". Setting `collision` to a value **also sets `body.shape = "collision"`** (one line does it all). Setting `body.shape` to anything else afterwards wins (last write wins) and keeps the `collision` value for later; `body.shape = "collision"` switches back. `collision = nil` while `body.shape` is `"collision"` sets it back to `"auto"`. |

Body types: a `collision`, `"texture"`, `"box"` or `"circle"` is used by **dynamic, static and
kinematic** bodies alike (an explicit choice); only `"auto"` leaves kinematic bodies without a
shape (§10.1). An object without `type` has no body; the collision is kept for when it gets one.

**Existing games (62b, accepted):** every physics object with a picture changes from its picture's
rectangle to its picture's outline. Fully opaque rectangular pictures trace to the same rectangle,
so they do not change. The examples are checked in C5 (`examples/catgame`: the cat, fish and
rocks now collide by their outlines; `examples/platformer` uses shapes without pictures and does
not change).

**Animations and the outline** (68a): the traced picture is the one the body was built from;
frames of a playing animation do **not** rebuild the body (rebuilding shapes ends and restarts
Box2D contacts, so collision handlers would run again on every frame and the object would
jitter). The picture traced is: the first frame of the animation when the body is built while an
animation plays, else `texture`. A script assigning `texture` rebuilds it (the catgame cat
switching from sitting to jumping gets the jumping outline). Implementation: `ObjectData` gets
`body_picture: Option<ResPath>` filled by `World::resolve_texture` when a script/scene sets
`texture` or an animation starts; animation frame changes do not touch it. The docs recommend a
`.mcol` file for animated characters with very different frames.

### 3.2 Mirroring: `flipX`, `texture.flipX`, `collision.flipX` (63a + user addition)

**Rule: each switch mirrors once; two mirrors cancel each other** (exclusive or):

```
picture drawn mirrored      = flipX  xor  texture.flipX
collision file mirrored     = flipX  xor  collision.flipX
outline ("auto"/"texture")  = the picture as drawn  =  flipX  xor  texture.flipX
```

- `Cat.flipX` keeps mirroring **both** (the usual "turn left / right"); its meaning for children
  and texts is unchanged (§22.9: only the object's own picture and now its own collision).
- `texture.flipX` and `collision.flipX` are **fixed corrections** for one side: a picture drawn
  facing left gets `texture.flipX = true` once, and the game still turns the cat with `flipX`.
- Why exclusive or, not "any of them is true" or "the part's value wins": with "any", a cat whose
  picture needed `texture.flipX = true` could never turn back with `flipX`; with "part wins", `flipX`
  would stop working on that object. Exclusive or is how mirrors behave (mirror a mirror image and
  it is the original again) and keeps `flipX` working everywhere. Reading a switch gives its own
  value, never the combined one.
- A traced outline always matches the **drawn** picture, so it follows `texture.flipX` too (it has
  no collision part of its own). A `.mcol` file does **not** follow `texture.flipX` (that is the
  separate control the user asked for): if you mirror only the picture, mirror the file with
  `collision.flipX` as well, or draw the file for the mirrored picture. The docs entry of
  `texture.flipX` says this.
- All three are true/false, cannot change smoothly, are settable in a class body
  (`texture.flipX = true`, `collision.flipX = true`), stored in `.mscn` as `texture.flipX = true` /
  `collision.flipX = true` (defaults not written), and changing one rebuilds the body at the next
  step (the pieces are cached in file units; only `place` runs again).
- Wrong names: `texture.flipY`, `collision.flipY`, `texture.flip`, `texture.mirror`,
  `collision.mirror` → `did you mean 'flipX'?` (docs aliases).
- `murka-render`: the drawn mirror becomes `o.flip_x ^ o.texture_flip_x` (`draw.rs`, one line);
  the scene editor's preview gets it for free.

### 3.3 Collision events with several pieces

A body of 5 pieces can start touching the floor with piece 1 and then with piece 2 while piece 1
still touches. The user's `func collision(...)` must still run **once** per start of touching
(engine-api §22.6). `ScenePhysics` therefore keeps `touching: HashMap<(NodeId, NodeId), u32>`
(shape pairs per object pair): a begin event adds 1 and reports the pair only on 0 → 1; an end
event subtracts 1 and removes the entry at 0. When a body is removed or its shapes are rebuilt,
its entries are dropped (as today, a rebuilt shape that touches again starts a new collision).
Coder: check what Box2D v3 sends for shapes destroyed by `b2DestroyShape` (end events with ids
that are no longer valid must be ignored: `b2Shape_IsValid` before `b2Shape_GetBody`).

`isTouching`, `isGrounded` and `move` already work on every shape of a body (`contacts`,
`cast_body` iterate all shapes); tests cover them with pieces (§11).

### 3.4 Errors with hints (every error shows usage and variants, `engine-api.md` §22.4)

Docs entries in `murka-core/src/script/docs.rs` (covered by the doc coverage test) for
`load.collision`, `collision`, `collision.flipX`, `texture.flipX` and the new `body.shape` values:

```
usage: obj.collision = load.collision(path)
       obj.collision.flipX = true / false
example: Cat.collision = load.collision("collisions/cat.mcol")
note: make .mcol files in the Collision editor (menu → Collision editor)
note: without a collision file, an object with a picture already collides by its picture's outline
```

| Mistake | Message (+ usage/example lines) | `murka check` |
|---------|--------------------------------|:-:|
| file missing | `there is no collision file 'cat.mcol' in the project` + `did you mean 'collisions/cat.mcol'?` + note `paths start at the project folder` | literal path |
| not `.mcol` (`load.collision("cat.png")`) | `load.collision reads .mcol files made in the collision editor, not 'cat.png'` + note `an object with this picture already collides by its outline (body.shape "auto")` | literal path |
| file has a syntax error / bad shape | `the collision file 'collisions/cat.mcol' has an error: line 9: polygon 2 crosses itself near (12, -30)` + note `open it in the Collision editor to fix it` | literal path (the file is parsed and checked); `checkProject` also reports it **in the .mcol file** |
| newer format | `'collisions/cat.mcol' was made by a newer MurkaEngine (mcol 2)` | literal path |
| `Cat.collision = "cat.mcol"` | `collision needs a value from load.collision: write Cat.collision = load.collision("cat.mcol")` | literal string assigned |
| `Cat.collision = load.texture(...)` | `a picture is not a collision; an object with a picture already collides by its outline (body.shape "auto")` | — |
| `body.shape = "collision"` without `collision` | `Cat has no collision file; set it first: Cat.collision = load.collision("cat.mcol")` | — |
| `Cat.collision.flipX` / `.path` without a collision | `Cat has no collision file, so Cat.collision is nil` + usage | — |
| `Cat.texture.flipX` without a picture | the existing "Cat has no texture" message of `texture.scale`, with `texture.flipX` in its usage | — |
| `collision.flipX = 1` | `collision.flipX needs true or false` + usage (like `flipX`, §22.9) | literal |
| `body.shape = "polygon"` / unknown | existing message, its note now lists `"auto"` (picture outline, or box/circle), `"box"`, `"circle"`, `"texture"`, `"collision"` | literal |
| wrong names | `load.collider`, `load.hitbox`, `load.shape`, `load.physics` → `did you mean load.collision?`; `obj.collider`, `obj.hitbox`, `obj.collisionShape`, `obj.body.collision` → `did you mean 'collision'?`; the flip aliases of §3.2 (docs aliases) | yes |
| outline of a picture with no opaque pixel / too big to trace (> 4096 px a side) | not an error: console warning once per picture `pictures/x.png has no opaque pixels; Cat uses a rectangle` / `... is too big to trace (max 4096×4096); Cat uses a rectangle; draw its shapes in the Collision editor` | — |
| rounding ignored by an outline | console warning once per object (§2.6) | — |

As usual (§4.3 of engine-api): with `stop_on_error` these stop the run; an exported game keeps
going with the automatic rectangle.

### 3.5 `murka check` and `checkProject`

- `load.collision` joins `literal_path_checks` (`ResKind::Collision`): existence, extension, and
  the file is **parsed and validated** (cached per check run), with the messages above.
- `checkProject` (and `murka check`) parses **every `.mcol` of the project** and reports its
  diagnostics in that file, so a broken file shows "Errors: n" in the editor and markers when it is
  opened as text.
- `.mscn` `collision = res("...")` is checked like `texture` (missing file: error in a game,
  warning plus "no collision" in the editor).

---

## 4. Rust pieces

### 4.1 Where things go

| Piece | Crate / module | Notes |
|-------|----------------|-------|
| `CollisionDoc`, `ShapeDesc`, parse (`from_flat`), `write_mcol`, `validate` | `murka-core::collision::mcol` | pure; diagnostics with lines |
| convex split | `murka-core::collision::decompose` | pure f64 geometry, deterministic |
| tracing | `murka-core::collision::trace` | `AlphaMask` from `texture::Image`; contours; simplification |
| `ConvexSet` (pieces in file units) + `place(sx, sy, flip) -> Vec<Geometry>` | `murka-core::collision` | used by physics and by the editor JSON |
| `CollisionStore` (cache: path → `Rc<ConvexSet>` or error; picture → traced `Rc<ConvexSet>`) | `murka-core::collision::store`, field of `World` | survives scene switches, like `TextureStore` |
| `Geometry::Polygon`, `Geometry::Capsule`, `Circle { center, radius }`, `add_shape -> bool` | `murka-physics` | stays a thin Box2D wrapper; no decomposition here |
| `ShapePlan`, flipX, collision-pair counting | `murka-core::physics` | §4.6 |
| script API | `murka-core::script::{modules, objects, docs}`, `classdb` | §3 |
| JSON for the editor | `murka-core::collision::json` (uses `crate::json`) | shared by JNI and CLI |
| JNI | `murka-android/src/editor.rs` | thin wrappers, §7 |
| `murka collision` | `murka-cli` | prints the JSON, traces a picture to a file (tester/debug) |

**No new dependencies.** The geometry module has no engine dependencies besides `texture::Image`
and `vfs` paths, so it could move to its own crate later if the visual-scripting or a 3D mode ever
needs it; not worth a crate now. The VM is untouched (principle 2): `load.collision` and
`collision` are ordinary natives/properties that a visual script reaches through the same
bytecode.

### 4.2 Interface sketch

```rust
// murka-core/src/collision/mod.rs
pub struct CollisionDoc {
    pub version: u32,
    pub picture: Option<ResPath>,
    pub size: [f64; 2],
    pub shapes: Vec<ShapeDesc>,
    pub extra: Vec<PropertyDesc>,          // unknown top-level keys, written back
}
pub enum ShapeKind {
    Polygon { points: Vec<[f64; 2]> },
    Rect { center: [f64; 2], size: [f64; 2], rotation: f64 },
    Circle { center: [f64; 2], radius: f64 },
    Capsule { center: [f64; 2], size: [f64; 2], rotation: f64 },
}
pub struct ShapeDesc { pub kind: ShapeKind, pub extra: Vec<(String, DataValue)>, pub line: u32 }

pub enum Piece {                           // file units, convex
    Polygon(Vec<[f64; 2]>),                // 3..=8 corners, CCW
    Circle { center: [f64; 2], radius: f64 },
    Capsule { a: [f64; 2], b: [f64; 2], radius: f64 },
}
pub struct ConvexSet { pub size: [f64; 2], pub pieces: Vec<Piece>, pub shape_of_piece: Vec<usize> }

pub struct Problem { pub shape: usize, pub point: Option<usize>, pub at: Option<[f64; 2]>,
                     pub error: bool, pub message: String, pub hints: Vec<String> }

pub fn parse_mcol(source: SourceId, text: &str) -> Result<CollisionDoc, Vec<Diagnostic>>;
pub fn write_mcol(doc: &CollisionDoc) -> String;
pub fn build(doc: &CollisionDoc) -> (ConvexSet, Vec<Problem>);   // bad shapes are left out + Problem
impl ConvexSet { pub fn place(&self, scale: [f64; 2], flip_x: bool) -> Vec<murka_physics::Geometry>; }

// decompose.rs
pub fn convex_pieces(outline: &[[f64; 2]]) -> Result<Vec<Vec<[f64; 2]>>, OutlineError>;
pub enum OutlineError { TooFewPoints, ZeroArea, Crosses { at: [f64; 2], edges: (usize, usize) } }

// trace.rs
pub struct AlphaMask { width: u32, height: u32, bits: Vec<u64> }        // bit-packed (6 MB at 4096²)
impl AlphaMask { pub fn from_image(img: &Image, threshold: u8) -> AlphaMask; }
pub struct Contours { outlines: Vec<Vec<[i32; 2]>> }                    // pixel corners, cached per mask
pub fn contours(mask: &AlphaMask) -> Contours;
pub fn simplify(contours: &Contours, mask_size: [u32; 2], detail: u8) -> Vec<Vec<[f64; 2]>>; // file units
pub fn trace_picture(img: &Image, detail: u8) -> Result<Vec<Vec<[f64; 2]>>, TraceError>;
```

### 4.3 Tracing (Auto in the editor, `body.shape` `"auto"` / `"texture"` in the game)

1. **Mask**: pixel is solid when alpha ≥ **128** (50 %; premultiplication does not change alpha;
   JPEG pictures are fully solid and trace to their rectangle). Fixed in v1: beginners get one
   slider, not two (an "edge" threshold can be added later without a format change, since the file
   stores points, not settings).
2. **Contours**: walk the boundary between solid and empty pixels along **pixel edges** (marching
   squares on the pixel grid, corners at integer coordinates, the image padded by one empty pixel).
   Saddle cells (two solid pixels touching only at a corner) are **separate** (4-connected solid),
   so every outline is a simple polygon that never touches itself. Collinear runs are merged while
   walking (a 100-px straight edge is 2 points).
3. **Outer outlines only** (66a): holes are filled (a ring becomes a disc). Islands with an area
   below max(16 px², 0.2 % of the picture) are dropped (stray pixels); at most the 16 largest
   islands are kept.
4. **Coordinates**: pixel corner `(px, py)` (top-left origin, y down) → `(px - w/2, h/2 - py)` in
   file units; `size = [w, h]`.
5. **Simplify**: closed-ring Douglas–Peucker (split the ring at its two farthest points, simplify
   both halves). `epsilon = max(0.75, D * 0.05 * (1 - detail/100)²)` picture pixels, `D` = the
   larger picture side (Detail 50 → 1.25 % of `D`: 1.6 px on a 128-px sprite). If an outline has
   more than **100 points**, epsilon grows ×1.25 until it fits. If the result crosses itself, the
   outline is simplified again with epsilon ×0.7 (up to 5 times), finally its convex hull (always
   valid). Different islands may overlap after simplification; that is fine in one body.
6. Result: polygons (file units) → `decompose` like hand-drawn ones.

Limits: pictures larger than **4096 px on a side** are not traced (decoding 16384² RGBA would need
1 GB; armv7 devices cannot). Tracing decodes the picture again with `texture::decode_image`
(the `TextureStore` drops its CPU copy after upload); cached per picture, so it happens once per
picture per run. Cost on a phone: about 10–40 ms for a 512–1024 px picture, at the first body
built from it. Because `"auto"` now traces every physics picture (62b), the trace is also
**warmed when a scene starts and by `scene.preload`**: the pictures of the scene's `.mscn` objects
with a `type` are traced then (cheap pictures are a few ms; the cache is per run, so a picture is
never traced twice).

### 4.4 Convex split (our own code)

For each polygon (hand-drawn or traced), in f64:

1. **Clean**: drop repeated points (closer than 0.01 px) and collinear points (|cross| tiny
   relative to the edge lengths); fewer than 3 points or area < 0.5 px² → `TooFewPoints` /
   `ZeroArea`.
2. **Orient** counter-clockwise (y up) by the signed area.
3. **Simple check**: no two non-adjacent edges intersect or touch (O(n²), n ≤ 1000 → fine once per
   load and per edit) → `Crosses { at }`, which the editor draws as a red mark.
4. **Ear clipping** into triangles (O(n²)); ears chosen in a fixed order (smallest index with the
   best-shaped ear: largest minimum angle), so the result is **deterministic** and avoids slivers.
5. **Hertel–Mehlhorn merge**: remove internal diagonals, longest first, whenever the two pieces it
   separates merge into a convex polygon (check the angles at the diagonal's two ends). Result: at
   most 4× the optimal number of convex pieces; in practice close to optimal on sprite outlines.
6. **Split pieces with more than 8 corners** (Box2D's `B2_MAX_POLYGON_VERTICES`) by the diagonal
   that halves the corner count, recursively.
7. Rectangles become one 4-corner piece (rotated corners computed here), circles and capsules
   their own piece kinds (Box2D circle/capsule shapes, no polygon approximation).

Rejected: **Bayazit's decomposition** (popular in physics editors, fewer pieces, but its reflex
vertex heuristics are fragile with floats and hard to test exhaustively); **Keil's optimal
decomposition** (O(n r²) dynamic programming, much more code for little gain at ≤ 100 points);
**crates** (`geo` is MIT/Apache but large; `earcutr` (ISC) only triangulates, so the merge and the
8-corner split would still be ours) — ear clipping is ~150 lines; **Box2D chain shapes** (no vertex
limit, but one-sided, massless, chains do not collide with each other: fine for static terrain
later, wrong for dynamic sprites).

### 4.5 `murka-physics` changes

```rust
pub enum Geometry {
    Box { half: [f64; 2], radius: f64 },                 // unchanged
    Circle { center: [f64; 2], radius: f64 },             // + center (callers pass [0, 0])
    Capsule { a: [f64; 2], b: [f64; 2], radius: f64 },    // new
    Polygon { points: [[f64; 2]; 8], count: u8 },         // new: convex, 3..=8, body frame, pixels
}
pub fn add_shape(&mut self, body: Body, settings: &ShapeSettings) -> bool;   // false: degenerate
```

`Geometry` stays `Copy`. `Polygon` goes through `b2ComputeHull` (count 0 → return `false`, nothing
reaches Box2D's asserts) and `b2MakePolygon(&hull, 0)`. Capsules shorter than the slop become
circles; radii below `MIN_HALF_EXTENT` are clamped, as boxes are now.

### 4.6 `murka-core::physics` changes

- `BodyConfig.geometry: Option<Geometry>` becomes `shapes: ShapePlan` (and `BodyConfig` loses
  `Copy`, keeps `Clone + PartialEq`):

  ```rust
  enum ShapePlan {
      None,
      One(Geometry),                                             // box / circle (and auto without a picture)
      Set { set: Rc<ConvexSet>, scale: [f64; 2], flip_x: bool }, // collision file / picture outline
  }
  // PartialEq: Set compares Rc::ptr_eq(set) && scale && flip_x, so a body is rebuilt only when
  // the file, the traced picture, the object's size/scale or the effective mirror change.
  ```
- `geometry_of` gets `&CollisionStore` and decides (§3.1):

  | `body.shape` | object | plan |
  |--------------|--------|------|
  | `"collision"` | has `collision` | `Set` of the file, `flip = flipX ^ collision.flipX` |
  | `"auto"` | kinematic | `None` (unchanged) |
  | `"auto"` | has `body_picture`, `shape` ≠ Circle | `Set` of the trace, `flip = flipX ^ texture.flipX` |
  | `"auto"` | otherwise | `One` circle (Circle) or rounded box, as before |
  | `"texture"` | has `body_picture` | `Set` of the trace, `flip = flipX ^ texture.flipX` |
  | `"box"` / `"circle"` | any | `One`, as before |

  A trace that failed (no opaque pixel, too big, unreadable) falls back to the rounded box.
  `ScenePhysics::sync(tree, gravity, &collisions)` takes the store read-only; `World` resolves
  collision values and traces before the sync (like `resolve_texture`), so physics never touches
  the VFS.
- Building a `Set`: `set.place(scale, flip)` → `add_shape` per piece; if none was added, add the
  box.
- Collision pair counting (§3.3).
- `node.rs`: `BodyShape` gains `Collision`; `ObjectData` gains `collision: Option<ResPath>` (+ a
  resolved id like `texture_id`), `collision_flip_x: bool`, `texture_flip_x: bool` and
  `body_picture`. `classdb`: `collision` (resource kind collision, not smoothable, registry order
  before `body.shape`), `collision.flipX` and `texture.flipX` (bool, default false), `BODY_SHAPES`
  adds `"collision"`. Script side: `obj.collision` read returns a native **part** of a new
  `Collision` class (`PART_COLLISION`, like `PART_TEXTURE` in `script/objects.rs`), `nil` without a
  file; `collision_arg` accepts a `load.collision` value or another object's part (path only), like
  `texture_arg`. `.mscn`: `collision = res(...)`, `collision.flipX`, `texture.flipX`; reading
  `collision` implies `body.shape = "collision"` unless the file sets `body.shape` too.
- `draw.rs`: the picture is mirrored by `flip_x ^ texture_flip_x`.

---

## 5. Editor: what the user does

### 5.1 Opening

- Drawer item **"Collision editor"** (today `comingLater`): if the project has `.mcol` files, a
  sheet lists them (picture thumbnail, path) with **"New collision…"** at the top; tap opens. With
  none, it opens "New collision" directly. The last edited file is remembered per project.
- Tapping a **`.mcol` file in the file tree** opens the collision editor; its menu has
  "Open as text" (the code editor shows it with the data-syntax highlighting it already has).
- **New collision**: pick a picture of the project (thumbnail grid, like the scene editor's
  picture field, plus "Import…" with the M13.2 import flow) or "No picture" (then width and
  height fields). The file goes to the **`collisions/` folder** with the picture's name (64b:
  `pictures/cat.png` → `collisions/cat.mcol`; the folder is made when missing; "No picture" →
  `collisions/collision1.mcol`, lowest free number). If that file exists and its `picture` is the
  same picture, it is opened instead; if it belongs to another picture (`pictures/a/cat.png` and
  `pictures/b/cat.png`), the name gets a number (`collisions/cat_2.mcol`, like import's "Keep
  both"). The name can be edited in the dialog. The checkbox **"Trace the outline now"** (on by
  default with a picture) runs Auto at Detail 50 before the editor opens. The file is created on
  disk at once (like "New file"), then edited through its `OpenDoc`.

### 5.2 Screen (landscape, Material 3 Expressive)

- **Top app bar:** back, file name with a drop-down (the project's `.mcol` files, "New
  collision…"), Undo, Redo, Snap toggle, Grid menu (show grid; size 1 / 2 / 4 / **8** / 16 / 32
  picture px), **Pieces** toggle (show the convex split), Problems badge (count; tap lists them,
  tap one selects it), Text (opens the file in the code editor), Save, Run (saves first, as
  everywhere; a long press offers "Run with collision outlines", §9).
- **Canvas:** checkerboard (transparency), the **picture** (pixel-crisp when zoomed in), the
  dashed **`size` box**, the **grid over the picture** (as the requirement says; lines at ~30 %
  alpha so the picture stays visible, thinned to ≥ 14 dp like scene-editor §15.14, axes x = 0 and
  y = 0 marked), then the shapes: filled at ~25 % in the theme's primary color, outlines 2 dp,
  points as 10 dp dots. With **Pieces** on, each convex piece gets its own tint and a thin outline,
  and the bar shows "12 pieces". Shapes with errors are red with a mark at the problem point.
- **"+ Add"** extended FAB (bottom-left, with the zoom pill as in the scene editor): Polygon,
  Rectangle, Circle, Capsule, **Auto…**.
- **Selection toolbar** (the scene editor's compact 48 dp bar placed by `ToolbarPlacement`):
  Duplicate, Delete, and for a selected point "Delete point"; menu: "Convert to polygon"
  (rectangle/capsule → polygon; capsules become 16 points), "Bring to front"/"Send to back" (only
  the order in the file and the drawing; no physics meaning).
- **Info bar** (bottom-right, small): the selected point's or shape's numbers (x, y; w, h,
  rotation; radius). A tap makes them editable (one commit = one undo step).
- **Banners:** "The picture was not found: pictures/cat.png" (shapes still editable; "Choose
  picture"); "The picture is now 256×192 (the shapes were made for 128×96)" with **Scale shapes**
  / **Keep** (Keep just updates nothing; Scale multiplies all coordinates and writes the new
  `size`); a parse error banner with the line and "Open as text" (nothing is edited, as
  scene-editor §2.7).
- Strings in `strings.xml` (English), prefix `collision_`.

### 5.3 Gestures and tools (no modes except polygon drawing)

| Gesture | Where | Effect |
|---------|-------|--------|
| tap | point | select the point (and its shape) |
| tap | inside a shape | select the shape (a second tap cycles through overlapping shapes) |
| tap | empty | deselect |
| drag | point | move it (snap to the grid, or 0.5 px); one undo step on finger up |
| drag | **"+" ghost** at the middle of an edge of the selected polygon | inserts a point there and drags it (the standard touch pattern of vector editors) |
| drag | inside the selected shape (away from points/handles) | move the whole shape |
| drag | handles of a rectangle/capsule | resize (corners, edges) and rotate (handle above, 15° snap) — the scene editor's handle math; circle: one radius handle |
| drag | empty | pan |
| two fingers | anywhere | pinch zoom + pan (cancels a one-finger drag) |
| buttons | zoom pill | zoom out / fit / zoom in (zoom 10 %…6400 %: "100 %" = one picture pixel per dp) |

- **Polygon** from "+ Add": a drawing mode with a floating bar "Tap to add points · Done ·
  Cancel": every tap adds a point (snapped), tapping the first point or **Done** (≥ 3 points)
  closes it. Undo inside the mode removes the last point.
- Rectangle, Circle, Capsule are added at the view center with a size of a quarter of the
  picture (snapped), selected.
- Delete point refuses below 3 points ("A polygon needs at least 3 points; delete the shape
  instead").
- Hit test priority: points of the selected shape, its handles and ghosts, then other points,
  then shape interiors (topmost first). Touch targets 48 dp, nearest wins (scene-editor §15.15).
- While a finger drags, only the outline follows (Compose); pieces and problems refresh on finger
  up from Rust's answer (and at most every 100 ms during a drag through `collisionAnalyze`, if
  measured smooth enough; otherwise only on release).

### 5.4 Auto

**Auto…** opens a bottom sheet over the canvas:

- **Detail** slider (Less … More, 0–100, default 50) with a live preview of the traced outline on
  the canvas, and the numbers "3 outlines · 48 points · 14 pieces".
- "Replace all shapes" (default when the file has shapes; otherwise "Add") / "Add to the shapes".
- **Apply** = one undo step. "No opaque pixels in this picture" / "too big to trace" are shown in
  the sheet instead of a preview.
- The sheet holds a **trace handle** (decoded mask + raw contours cached in Rust), so moving the
  slider only re-runs the simplification (a few ms).

### 5.5 Undo, saving, consistency (reuse of scene-editor §7)

- `CollisionEditorState` keeps an immutable `McolModel` (picture, size, shapes, extra keys as
  opaque data-syntax text) and an undo/redo stack of **model snapshots** (max 100, with the
  selection). Snapshots are simpler than text replaces here because the text is always the
  canonical output of the model.
- **Every commit** (finger up, Add, Delete, Auto apply, a number in the info bar, Scale shapes):
  Kotlin sends the model (data syntax, `DataSyntax.inline`) to `collisionWrite`; Rust validates,
  writes the canonical text and returns it with pieces and problems; Kotlin applies it with
  `session.applyEdits(versions, {path: text})` (one minimal replace; modified marker, autosave,
  `checkProject`). Undo/redo do the same with the older snapshot.
- If the `.mcol` doc's version changed outside the collision editor (edited as text), the editor
  re-reads it (`collisionRead`), clears both stacks and says "The file changed; undo starts again".
- The first write of a file that was hand-formatted reformats it to the canonical form (comments
  are lost, §2.5); the editor says so once in a snackbar when the old text was not canonical and had
  comments.
- Save / autosave / Run / leaving the project are the session's existing functions.
- Landscape lock: the counted lock of scene-editor §15.12.

### 5.6 Drawing the picture: Compose, not the GL preview (decision)

The picture is decoded in Kotlin (`BitmapFactory`, `inSampleSize` above 4096 px for display only)
and drawn with `drawImage` (`FilterQuality.None` when one picture pixel is ≥ 4 dp, so pixel art
is crisp for exact point placement). Reasons: the editor shows one untinted picture, no text, no
rounding, no objects, so the M14 fidelity argument for the Rust renderer does not apply; no GL
context, no `queueEvent`, no context loss handling; nearest-pixel zoom is trivial. **Reused from
M14:** the view math (`SceneGeometry`: screen ↔ world with picture pixels as world units), handle
math, grid thinning, `ToolbarPlacement`, the landscape lock, the `applyEdits` round trip and the
undo-invalidation rule. Rejected: the GL `ScenePreview` (a second picture-only mode in Rust for no
visual gain); a Compose-side tracer (would duplicate the Rust tracer that the game uses).

Picture rows are top-down; the conversion picture pixel → file units (§4.3 step 4) is implemented
once in Kotlin (`McolGeometry`) and tested against Rust's JSON for odd and even sizes.

---

## 6. Scene editor integration (65a)

- Properties panel, Physics section: a **Collision** field (shown when Physics is not None), a
  menu:

  | Choice | Written as | Shown for |
  |--------|-----------|-----------|
  | Automatic (picture outline / rectangle / circle, as §3.1) | no line (default) | all |
  | Rectangle | `Cat.body.shape = "box"` | all |
  | Circle | `Cat.body.shape = "circle"` | all |
  | each project `.mcol` file | `Cat.collision = load.collision("collisions/cat.mcol")` | all |
  | New collision… | the New collision dialog of §5.1 with the object's picture preselected; on return the new file is chosen | all |
  | Edit collision… | opens the collision editor for the chosen file (back returns to the scene) | when a file is chosen |

  `scenecode` learns two applied line kinds: `collision = load.collision("<literal>")` and
  `body.shape = "<literal>"` (a `collision` line and a `body.shape` line in the same block: the
  last one is the source, as last-write-wins at run time; a `body.shape = "collision"` line is
  shown as the file choice). Choosing Automatic removes both lines (scene-editor §4.3 defaults);
  new lines go after `type` (order: `type`, `body.shape`, `collision`). Choosing a file over an
  existing `body.shape` line replaces that line. Code values (`load.collision(path)` with a
  computed path) are locked like other values. Later group members: line values locked (§2.4 of
  scene-editor). `texture.flipX` / `collision.flipX` are not panel fields (code only, like
  `rounding`).
- The selected physics object shows its collision outline as a thin dashed overlay: the scene
  document JSON (scene-editor §5.4) gets `"collision": {"kind": "outline"|"file"|"box"|"circle",
  "pieces": [[[x, y], ...]], "circles": [[x, y, r]]}` in game pixels, placed with
  `ConvexSet::place` and the object's mirror, computed by `ScenePreview` from the same
  `CollisionStore` code as the game. A missing or broken file: no outline, a warning on the
  object ("collision file not found").

---

## 7. JNI functions (`NativeBridge`, `murka-android/src/editor.rs`)

| Function | Thread | Does |
|----------|--------|------|
| `collisionRead(projectDir, text): String` | background | parse + validate + pieces; picture found / its size (PNG/JPEG header only). JSON §7.1 |
| `collisionWrite(projectDir, model): String` | background | model in data syntax → `CollisionDoc` → `{"ok":true,"text":"…", …analysis}` or `{"ok":false,"message","hints"}` |
| `collisionAnalyze(model): String` | background | pieces + problems only (during drags, optional) |
| `collisionTraceOpen(projectDir, picture): Long` | background | decodes the picture, builds mask + contours; 0 on error (`collisionTraceError()` text, or the handle JSON carries it) |
| `collisionTrace(h, detail): String` | background | `{"outlines":[[[x,y],…]],"points":48,"pieces":[…]}` in file units |
| `collisionTraceClose(h)` | any | frees it |

Kotlin serializes them with a `collisionLock` in `EngineBridge` (suspend wrappers, like
`sceneEdit`). For folder projects the run mirror is synced (if stale) before `collisionRead` and
`collisionTraceOpen`, because Rust reads pictures from it (scene-editor §5.3). Handles are freed
when the sheet closes and in `onCleared` of the screen's state holder.

### 7.1 Collision document JSON

```
{"status":"ok",                                  // or "parseError" + "error":{line,col,message,hints}
 "picture":"pictures/cat.png","pictureFound":true,"pictureSize":[128,96],
 "size":[128,96],
 "shapes":[{"kind":"polygon","points":[[-40,-48],[40,-48],[52,10]]},
           {"kind":"rect","x":0,"y":30,"w":40,"h":16,"rotation":0},
           {"kind":"circle","x":0,"y":30,"r":12},
           {"kind":"capsule","x":-20,"y":0,"w":60,"h":20,"rotation":90}],
 "extra":"note = 1\n",                            // unknown keys, written back unchanged
 "pieces":[{"shape":0,"polygon":[[...]]},{"shape":2,"circle":[0,30,12]},
           {"shape":3,"capsule":[[-20,-20],[-20,20],10]}],
 "problems":[{"shape":0,"point":5,"at":[12,-30],"error":true,
              "message":"the outline crosses itself here","hints":["drag the point so the lines don't cross"]}],
 "warnings":["unknown setting 'note' (kept)"]}
```

---

## 8. Desktop CLI

- `murka collision <dir> <file.mcol>` prints the JSON of §7.1 (exit code 1 on errors).
- `murka collision <dir> --trace pictures/cat.png [--detail 50] [--write collisions/cat.mcol]`
  traces a picture and prints or writes a canonical `.mcol`.
- `murka run --debug-physics` already draws every piece's outline.

---

## 9. Run with collision outlines (67a)

A **normal tap on Run runs the game as always**; nothing new is shown on a normal run. A **long
press on Run** (in the code editor, the scene editor and the collision editor alike) opens a small
menu: **Run** / **Run with collision outlines**. The second starts the same run with an intent
extra that sets `GameConfig::physics_debug` (the M10 debug overlay, now also on Android: every
piece's outline in Box2D's colors). The choice is not remembered; the next tap is a normal run.
Editor runs only; exported games never show it. The Run button's tooltip/content description says
"Run (long press: more options)", since a long press is not discoverable by itself.

---

## 10. Documentation updates (part of the steps)

- `engine-api.md`: §10.2 is updated with this design (done at design time, 2026-12-04); at
  implementation: §6.4 `load.collision`; §5.1 `collision`, `texture.flipX`, `collision.flipX`;
  §4.2 parts table; a new §22.11 "Implementation notes (M14.1)" with §3 of this document.
- `ARCHITECTURE.md` §8.3 (pieces, `ShapePlan`, pair counting), §13.2 (JNI list), §19 (M14.1 row),
  "Later" list (remove "exact collision outlines").
- `editor-ui.md` M14.1: what was built and differences (like scene-editor §15).
- `mscn.md` §3.2: `collision = res(...)`, `collision.flipX`, `texture.flipX`.
- `examples/catgame`: check that it still plays with outlines (62b); adjust only if a pose's
  outline makes the cat snag (then `body.shape = "box"` or a `.mcol`, decided with the tester).

---

## 11. Testing plan

**Rust (desktop, `tools/check.sh`):**

1. `.mcol` format: golden canonical text; `write(parse(t)) == t`, `parse(write(d)) == d`; every
   error (no header, newer version, missing `size`, bad shape forms, wrong arity, non-finite, too
   many points/shapes) with its line; unknown keys kept; ints/floats; CRLF and BOM input; number
   formatting (0.5 steps, 2 decimals).
2. Validation: crossing polygon (the reported point), touching edges, 2 points, zero area,
   collinear points, duplicate points, radius 0, size 0.
3. Decomposition (seeded generator in the tests, no new dependency): random star-shaped, random
   orthogonal ("pixel staircase") and comb/spiral polygons up to 1000 points, both windings.
   Properties: every piece convex and CCW, 3–8 corners; **sum of piece areas = polygon area**
   (relative 1e-9); pieces do not overlap (pairwise SAT); every piece inside the polygon;
   **deterministic** (same input → same pieces); a convex 8-gon → 1 piece, a 9-gon → 2, an L → 2.
   Time: 1000 points < 50 ms in release on desktop.
4. Tracing on synthetic images: opaque square → 4 points; disc → points within epsilon of the
   circle; L shape; two islands; a ring (hole filled, 66a); diagonal saddle (two islands); 1×1
   picture; fully transparent → nothing; JPEG → rectangle; odd and even sizes (center at .5);
   y flip (top row → +y); stray pixels dropped; > 100 points capped; Detail monotonic (more detail
   never fewer points on the fixture set); every traced polygon simple; Hausdorff distance to the
   staircase ≤ epsilon + 1 px. One real fixture picture (`examples/catgame` cat).
5. Physics (`murka-physics` + `murka-core`): `Geometry::Polygon` degenerate → `false`; capsule;
   offset circle. A body from a `.mcol` (concave cup) falls and rests; a ball rests **inside** the
   cup (proves concave pieces); size/scale change rebuilds; kinematic with `collision` collides;
   **collision handler once** when two pieces touch the same floor, again after separating;
   `isTouching`, `isGrounded`, `move` against and with pieces; tiny scale → fallback box; the
   outline traces once per picture (counter in the store); animation frames do not rebuild (68a);
   same input → same positions (determinism test).
   **Shape choice table of §4.6**, one test per row: `"auto"` with a picture → outline; `"auto"`
   on `create.Circle` with a picture → circle; `"auto"` without a picture → rounded box; `"auto"`
   kinematic → none; `"texture"` kinematic → outline; `"box"` with a picture → rounded box;
   an opaque rectangular picture → the same rectangle as before (no change for such games);
   failed trace → box. **Mirroring**, all 8 combinations of `flipX`, `texture.flipX`,
   `collision.flipX` for a file and for an outline (a contact on the expected side), and the
   drawn picture (`flip_x ^ texture_flip_x` in the DrawList).
6. Script/API: `load.collision` errors (snapshot of every message of §3.4), `murka check` literal
   paths and broken files, `checkProject` reports `.mcol` errors in the file, wrong-name hints,
   docs coverage, `.mscn` `collision = res(...)` / `collision.flipX` / `texture.flipX` round trip,
   `collision = nil` → `"auto"`, `body.shape` last-write-wins, `Cat.collision` is a per-object part
   (`Cat.collision.flipX = true` does not change `Dog` with the same file; `Dog.collision =
   Cat.collision` copies the file, not `flipX`), the rounding warning (once).
7. JSON adapters (§7.1) and the model reader for `collisionWrite`; `murka collision` CLI output.
8. Fixture project `engine/tests/projects/collision/`: a cat with a `.mcol` falls into a concave
   cup, a pictured object with the default `"auto"` (outline), a mirrored one, headless N frames
   with a positions snapshot. Existing physics fixtures and examples re-run; changed snapshots are
   reviewed (62b changes pictured objects on purpose).

**Kotlin (JVM unit tests):** picture px ↔ file units ↔ screen (odd/even sizes, zoom, pan); hit
test priority (points, ghosts, handles, interiors, cycling); ghost insert index; polygon drawing
mode (close on first point, Done needs 3, undo last point); rect/capsule/circle handle math (reuse
of the scene editor's tests); snapping to grid sizes and 0.5; undo snapshots and invalidation
after a text edit; model → data syntax.

**Device checklist:** both ABIs; pinch/pan smooth with a 2048-px picture and 300 points; Auto
slider live preview responsive; points easy to grab at 48 dp; a run shows the object resting on
its outline; a tap on Run runs normally, a long press offers "Run with collision outlines" and that
run shows them (in all three editors); autosave after edits survives killing the app; folder
project picture found; landscape lock undone on leaving; editing as text and coming back resets
undo with the message; scene editor: the Collision field writes/removes the right lines and the
outline overlay matches the run with outlines.

---

## 12. Steps for the coder

Each step ends with `tools/check.sh` green (desktop + both Android targets) and its tests.
Rust part first (C1–C5), then Android (C6–C8), like M14.

| Step | Content | Tests (§11) |
|------|---------|-------------|
| **C1** `.mcol` format | `murka-core::collision::mcol`: types, `from_flat`, `write_mcol`, `validate` (shape forms, limits, crossing check), `murka collision <dir> <file>` (read part) | 1, 2 |
| **C2** Convex split | `decompose` (clean, orient, simple check, ear clipping, Hertel–Mehlhorn, ≤ 8 split), `build` → `ConvexSet`, `place` | 3 |
| **C3** Tracing | `trace` (mask, contours, islands, Douglas–Peucker with validity loop, point cap), `--trace` in the CLI | 4 |
| **C4** Physics | `murka-physics` `Geometry` changes + `add_shape -> bool`; `murka-core::physics` `ShapePlan` with the choice table of §4.6 (**`"auto"` = outline for pictured objects**, 62b), `CollisionStore` in `World` (traces warmed at scene start / `scene.preload`), placement with size/scale and the mirror rule of §3.2, fallback box, collision pair counting, `body_picture` (68a); `ObjectData` `collision`, `collision_flip_x`, `texture_flip_x`; `draw.rs` mirror `flip_x ^ texture_flip_x` | 5 |
| **C5** Script API + checks | `load.collision`, collision value (`str`, `.path`, equality), `obj.collision` as a per-object part (`PART_COLLISION`, `.path`, `.flipX`), `texture.flipX`, `body.shape` `"collision"`/`"texture"` (remove the "not available yet" error), rounding warning, `classdb`/`.mscn`, docs entries and wrong-name aliases, `literal_path_checks`, `.mcol` files in `check_project`, docs updates (§10), fixture project, examples re-checked (catgame) | 6, 8 |
| **C6** JNI + bridge | §7 functions in `editor.rs`/`NativeBridge`, `EngineBridge` suspend wrappers with `collisionLock`, run-mirror sync; the `physics_debug` intent extra in player-core (`PlayerActivity` → `GameConfig`); android-expert reviews | 7 |
| **C7a** Collision editor: canvas | route `Route.CollisionEditor(projectId, path)`, landscape lock, open sheet / New collision dialog (`collisions/` folder, name rules of §5.1) / file-tree tap, picture drawing, grid, view gestures, shapes and pieces drawing, problems, banners, top bar, Save/Run, write-through + undo | Kotlin tests: geometry, undo, new-file naming |
| **C7b** Tools | selection, point move/insert/delete, shape move, rect/capsule/circle handles, Add menu incl. polygon drawing mode, toolbar actions, info bar, Auto sheet with the trace handle | Kotlin tests: hit tests, handles, drawing mode |
| **C8a** Run with outlines | long press on Run in the code editor, scene editor and collision editor → menu Run / Run with collision outlines (§9); normal tap unchanged | device check |
| **C8b** Scene editor integration | Collision field (§6) in the properties panel, two new applied line kinds in `scenecode`, outline in the scene document JSON (`ScenePreview` + `CollisionStore`), Edit/New round trip to the collision editor; drawer item wired; `editor-ui.md` notes. **Start only after the current scene-editor paste fix is merged** (it touches `scenecode/` and `editor/scene/`) | scenecode fixtures for the two new line kinds (source = last line, Automatic removes both, replace over an existing `body.shape` line, locked computed path, group members) |

---

## 13. Risks

| Risk | Mitigation |
|------|-----------|
| Convex split fails or makes slivers on odd outlines (floating point) | f64, cleaning step, best-ear choice, simple-check first; property tests with 1000s of random polygons; Box2D hull check per piece at run time with a fallback box |
| Many pieces make physics slow (a detailed outline → 40 pieces per object × 100 objects) | point cap 100 per traced outline, Detail default 50, piece count shown in the editor, warning above 32 pieces per file ("this collision has 48 pieces; fewer points make the game faster") |
| Ghost collisions at seams between pieces (a box sliding over a flat top made of two pieces can catch on the seam corner) | Hertel–Mehlhorn removes most seams; long diagonals are removed first; documented; chain shapes for static terrain are a later option |
| Collision handlers run several times per touch (one per piece) | object-pair counting (§3.3), tested |
| `"auto"` = outline changes existing games (62b, accepted): characters with uneven outlines may snag on platform edges or roll differently | opaque rectangular pictures are unchanged; `"box"` gives the old behavior and the docs of `body.shape` say so; the rounding warning points to it; examples re-checked in C5 |
| Animated objects jitter / re-fire collisions | 68a: frames never rebuild the body; a script changing `texture` does (one rebuild per pose change) |
| First body with a picture hitches (decode + trace), now for every pictured physics object | cached per picture; warmed at scene start and by `scene.preload`; 4096-px limit |
| Hand comments in `.mcol` are lost when the editor writes | documented, snackbar once; the file is editor data like `.mscn` |
| Picture replaced by one of another size | `size` keeps the file valid; the editor offers "Scale shapes" |
| armv7 memory when tracing big pictures | 4096-px trace limit, bit-packed mask, the RGBA buffer freed right after the mask is built |
| `BodyConfig` loses `Copy` (physics code churn) | small, mechanical; `Geometry` itself stays `Copy` |

---

## 14. Rejected alternatives (summary)

- **`.mcol` as its own block syntax** (`polygon ... end` like `.mscn` nodes): a new parser for
  nothing; the flat value syntax already has lists and maps, and a dedicated writer makes it
  diff-friendly.
- **Shapes inside `.mscn` or inside the script** (`collision = [[...]]` in code): long point lists
  in code are unreadable; one file per picture can be shared by many objects and classes.
- **`"auto"` stays a rectangle, outline only with `"texture"`** (62a): not chosen by the user.
- **Mirror rules "any switch mirrors" or "the part's switch wins"** for `texture.flipX` /
  `collision.flipX`: §3.2 (both break turning with `flipX` on corrected objects).
- **Per-frame outlines for animations** (68b): Box2D contacts restart on every rebuild.
- **Decomposition or tracing in Kotlin**: two implementations that drift from the game.
- **GL preview for the picture**: §5.6.
- **A new dependency for geometry**: §4.4.

---

## 15. Decisions made in this document (no user question needed)

Units and format (§2), `body.shape = "collision"` with last-write-wins (§3.1), `"texture"` kept as
"always the outline" and `"box"` as the old rectangle (§3.1), the exclusive-or mirror rule (§3.2),
`obj.collision` as a per-object part (§3.1), collision handlers once per object pair (§3.3),
`texture.scale` and `rounding` not applied to outlines and files, with a warning (§2.6), alpha
threshold 50 % and 4-connected tracing (§4.3), our own ear clipping + Hertel–Mehlhorn (§4.4), the
Compose picture view (§5.6), the 4096-px trace limit, model-snapshot undo (§5.5), new-file naming
in `collisions/` (§5.1), the scene-editor Collision menu entries (§6).

---

## 16. User decisions (2026-12-04)

| Q | Decision |
|---|----------|
| 62 | (b) `body.shape = "auto"` (the default) follows the picture's outline for every object with a picture; this changes existing games (accepted). Objects without a picture and `create.Circle` objects keep box / circle. `"box"` gives the rectangle, `"texture"` means "always the outline" (§3.1) |
| 63 | (a) `flipX` mirrors the collision together with the picture, **plus** separate control: `Cat.texture.flipX` mirrors only the picture, `Cat.collision.flipX` only the collision; `Cat.flipX` keeps mirroring both. Rule: each switch mirrors once, two cancel (exclusive or, §3.2); the collision's switch is per object (`obj.collision` is a part) |
| 64 | (b) new `.mcol` files go to `collisions/<picture name>.mcol` (§5.1) |
| 65 | (a) the scene editor's properties panel gets a Collision choice, and the selected object shows its collision outline (§6) |
| 66 | (a) Auto fills holes; only outside edges are traced (§4.3) |
| 67 | (a) **as a long press**: a normal tap on Run runs normally; a long press on Run opens Run / Run with collision outlines (§9) |
| 68 | (a) an animated object keeps the outline of the picture its body was made from; frames do not rebuild it (§3.1) |

## Appendix A. Options not chosen (for reference)

- 62a ("auto" stays a rectangle, outline only with `"texture"`); 62c (`"texture"` not available,
  `.mcol` only).
- 63b (the collision never mirrors).
- 64a (next to the picture, `pictures/cat.mcol`); 64c (project folder).
- 65b (no scene-editor integration; code only).
- 66b (keep holes: more pieces, bridging holes in the ear clipping).
- 67 as an option offered on every run (replaced by the long press); 67b (no outlines in runs).
- 68b (a new outline for every animation frame).

## Implementation notes (C1–C6, 2026-12-04)

Where the code differs from or adds to this design (coder, phase 1: Rust, JNI and bridge; the
editor UI C7/C8 is not started):

- **Event method vs. property `collision`** (not covered by the design): a class's own collision
  event is the method `func collision(other)`, and `GameObject` now has the property
  `collision`, which the compiler and the VM reported as a clash (every existing game with that
  handler stopped compiling). Language rule added in `murka-lang` (compiler
  `check_native_clashes`/`check_property_lines`, VM class creation, `member`/`store_member`): a
  class method whose name is a host event (`HostInfo::handler_events`) never clashes with an
  engine property; `obj.collision` and `collision = ...` (class body or methods) mean the
  property, and the engine still calls the method as the handler. **Needs the architect's
  review** (`engine-api.md` §22.11 states it).
- **Part properties in a class body:** accepted since phase 2 (see the C7–C8 notes below).
- **Editor model = `.mcol` text:** `collisionWrite` / `collisionAnalyze` take the editor's model
  as `.mcol` text (the canonical writer then normalizes it), not a separate data-syntax schema;
  the Kotlin side builds that text. The document JSON carries each shape's unknown keys as an
  `"extra"` text (written back after the shape's own keys) next to the file-level `"extra"`.
- **Messages** name shapes as `shape 2 (polygon)` (1-based, with the kind), e.g. `line 9: shape 2
  (polygon) crosses itself near (12, -30)`; problems in the JSON use the same text.
- **Parsing:** unknown keys (top level and in shapes, also `rotation` on a circle) are warnings
  and are kept; a polygon with fewer than 3 points or zero area is a problem of the shape
  (shown on the shape in the editor), not a parse error.
- **Tracing:** the island filter always keeps the largest island (even below the minimum area),
  and islands lying inside a kept outline are dropped (they cannot collide anyway).
- **`collisionTraceOpen`** throws a `RuntimeException` with the reason instead of returning 0
  plus a separate `collisionTraceError()`; `EngineBridge.collisionTraceOpen` returns
  `TraceOpen(handle, error)`.
- **Run mirror:** `EngineBridge` takes the project folder; callers pass
  `WorkspaceSession.rustProjectDir()`, which syncs a stale run mirror first.
- **`physicsDebug`** is a new last parameter of `create`/`createFromDir`; `HostConfig` ignores it
  unless the run is an editor run.
- **Bodies:** `World::prepare_body` (load the file / trace the picture, warnings once) runs for
  every physics object before each sync and before `move`, `jump`, `isTouching` and
  `isGrounded`; it is a cache lookup after the first time. `body_picture` is set by `texture`
  assignments (scripts and scenes), `create.Picture` and an animation's start
  (`World::show_first_frame`); frame changes and `animation.stop` do not touch it.
- **`murka check`:** `Cat.collision = "cat.mcol"` is a run-time error only (as for `texture`);
  literal `load.collision` paths are checked (exists, extension, parsed and validated, not
  cached between calls). Unknown keys of `.mcol` files are reported as warnings in the file.
- **`murka collision`** exits with 1 when the file has a parse error or an error problem; `--trace`
  with a picture that cannot be traced exits with 1 too.
- **Open for C8b (scene editor):** resolved in phase 2, see below.
- **Existing games (62b):** no physics test snapshot changed (the test fixtures use opaque
  rectangular pictures or shapes). `examples/catgame` runs headless 600 frames without errors;
  the cat, fish and rocks collide by their outlines (checked with a `--debug-physics`
  screenshot); the cat's body changes between the sit, jump and run outlines when the script
  assigns `texture` (68a), which the tester should check for snagging on landing.

## Implementation notes (C7–C8, 2026-12-05)

Phase 2 (coder): the editor screens and the scene-editor integration. Where the code differs
from or adds to the design:

- **Class-body part lines** (§3.2 asked for them): the parser accepts `a.b = v` and
  `self.a.b = v` in a class body when the head `a` is a property of the class (`texture.flipX`,
  `texture.scale`, `collision.flipX`, `body.shape`); other dotted lines are compile errors naming
  the head. They run in order with the other lines, so the owner must be set above
  (`engine-api.md` §22.11).
- **Automatic in the Collision field** removes both kinds of lines (`collision = ...` and
  `body.shape = ...`) of the object's block instead of writing `body.shape = "auto"`. Only when
  the object's **class** sets a collision or a shape is `Name.body.shape = "auto"` written (the
  object must override the class). A line with a trailing comment is kept and gets `nil` /
  `"auto"` instead of being deleted (the comment is not lost).
- **Collision values** in scene edits: `nil` / `"auto"` = Automatic; a string ending in `.mcol`
  = the file; `"box"`, `"circle"`, `"texture"` = `body.shape`. A file choice rewrites the last
  `collision` / `body.shape` line of the block and deletes the earlier ones. The scene document
  JSON has `"collisions"` (the project's `.mcol` files, for the menu); `body.shape =
  "collision"` without a file shows as "collision (no file chosen)".
- **Outline JSON** of a selected physics object: `"collision": {"kind", "pieces", "circles",
  "capsules": [[ax, ay, bx, by, r]]}` in the **object's frame** (scale and mirror applied,
  rotation not), so the overlay follows a live move/rotate; fixed objects are scaled by
  1/zoom like their boxes. A missing file gives the warning on the object and no outline.
- **Run with outlines** is one shared `RunButton` (tap = Run, long press = menu) used by all
  three editors; `WorkspaceSession.prepareRun(physicsDebug)` adds the extra.
- **New collision:** the dialog lists the pictures as thumbnails plus "No picture", "Import…"
  (the M13.2 import dialog, the imported picture is chosen), the editable file name (an existing
  file made for the same picture shows "will be opened" until the name is edited), width/height
  without a picture, and "Trace the outline now" (Auto at Detail 50 before the file is written).
  The picture's size comes from Rust (`collisionRead` of a probe text), so Kotlin never decodes
  the picture to make the file. Which picture an existing file belongs to is read from its
  `picture = res("...")` line (open text or disk) without Rust.
- **Drawer item:** opens the last edited file of this project session directly when it still
  exists; otherwise the file sheet (or New collision with no files). "Remembered per project"
  is per open session (`WorkspaceSession.lastCollision`), like `lastScene`.
- **Grid / snap / pieces** of the collision editor are per-editor state (grid 8 by default), not
  app settings: they are picture pixels, not the scene editor's game pixels.
- **Drags** show only the outline (pieces and problems hide until the write answers); no
  `collisionAnalyze` during drags (§5.3 allowed leaving it out).
- **Moving a shape** snaps the move (not the shape's points) to the grid, so an off-grid shape
  keeps its offset. Resizing a rotated rectangle/capsule does not snap to the grid (as in the
  scene editor); sizes and positions are rounded to 0.5 px.
- **Info bar:** a tap opens a small numbers dialog (x, y; w, h, rotation; radius; a polygon's
  center moves the whole polygon); Apply = one undo step.
- **Auto** shows "n outlines · n points · n pieces" from `collisionTrace`; the preview is drawn on
  the canvas dashed in the tertiary color. The trace handle is closed when the sheet closes and
  when the screen leaves (`CollisionEditorState.releaseTrace`).
- **Capsule → polygon** uses 8 points per half circle (16 in all), so the tips lie between two
  points (about 2.5 % inside the true tip).
- **Open as text** opens the file in the code editor and goes back to the workspace screen
  (`Navigator.backToWorkspace`), also when the collision editor was opened from the scene editor.
