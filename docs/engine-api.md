# MurkaEngine Scripting API — Draft v0.1

Status: **draft v0.2 — the user answered all questions (2026-11); the decisions E1–E11 are in §22
and are reflected throughout the document.** Owned by the architect. Source: the user's own examples in `docs/примеры + ответы.txt` and the user's answers:

1. position is `self.x`, `self.y` and `self.xy`;
2. angles are in **degrees**;
3. `self.` is **optional** inside classes;
4. engine functions are **always available** (no `import`).

This document is the "engine API gate" of `docs/ARCHITECTURE.md` §19 (item D1). Engine bindings
(M5 and later) and the language milestones M4.5/M4.6 follow it. Where this document and the
illustrative API names in `ARCHITECTURE.md`, `murkapl.md` or `mscn.md` disagree, **this document
wins**.

How to read it: every feature shows **your example** (the user's code), the **proposed form**, what
it does, and the **milestone** that implements it (`[M5]` ... `[M15]`, see `ARCHITECTURE.md` §19).
"Works as written" means your code is accepted unchanged. Where the proposal differs, the reason is
given in plain words.

---

## 1. The model in one page

### 1.1 Two patterns

You described MurkaPL game code with two patterns. The whole API is built on them:

| Pattern | Shape | Examples |
|---------|-------|----------|
| **Action** | `action.what(parameters)` | `create.Square("InLeft", -300, -100, 100, 100)`, `destroy.object("Enemy1")`, `load.texture("hero.png")`, `audio.play("Jump")`, `camera.follow("Player")` |
| **Property** | `object.property = value`, `object.property.part = value` | `Player.x = 50`, `NameObj.alpha = 60`, `NameObj.texture.scale = 2`, `Text.color.r += 100`, `camera.limit.left = 0` |

Plus two small additions on top of properties: **smooth changes** (`InLeft.scale.smooth = 0.2, 1`,
§8) and **events** (`func pressed("PlayButton") ... end`, since M16 also without `func`:
`pressed("PlayButton") ... end`, §7). Since M16 an action that is a whole line may skip the
parentheses (`Player.jump 500`, `wait 2`, `murkapl.md` §6.2).

### 1.2 Objects, names, classes, scenes

- An **object** is anything you see or touch in the game: a square, a circle, a text, a picture,
  your `Player`. Objects are created by code (`create.*`) or placed in a scene in the editor.
- Every object has a **name** (a string). You refer to an object by its name, either directly
  (`Player.x`) or as a string (`find.object("Player")`, `destroy.object("Player")`). §2.
- A **class** (`class Player ... end`) is a kind of object with its own properties and code.
  `create.class.Player("Player", 300, 300)` makes one object of that class. §3.
- A **scene** is one screen of the game (menu, level 1, ...). It has a **scene script**: a normal
  `.murka`/`.mpl` file whose top-level code runs when the scene starts, and whose top-level event
  handlers (`func hold("InLeft")`) work while the scene is shown. §15.
- A **group** (M16) is a named set of objects: `create.Group("Menu", PlayButton, Title)`, then
  `Menu.visible = false` changes all of them. §5.5.
- **Engine modules** (`create`, `destroy`, `find`, `load`, `save`, `scene`, `camera`, `draw`,
  `audio`, `touch`, `screen`, `device`, `hardware`, `game`, `group`) are always available,
  without `import` (answer 4). §6.

### 1.3 How this maps onto the runtime (for the team)

The runtime model of `ARCHITECTURE.md` §6 stays: a Godot-style scene tree of nodes, `.mscn` scene
files, a class registry, callbacks driven by the frame loop. The user-facing API is a thin, simpler
layer on top of it:

| User concept | Runtime |
|--------------|---------|
| scene | a scene tree whose root is a plain `Node`; the scene script is the root's script (a module, not a class) |
| object (`create.Square`, `create.class.Player`, placed in the editor) | a node of kind **`GameObject`** (or **`Text`**), child of the scene root |
| object name | the node's name; the scene keeps a name → nodes index for fast lookup |
| class without `extends` | a script class whose native base is `GameObject` (§3.1) |
| `obj.texture`, `obj.body`, `obj.animation`, `obj.color`, ... | parts of the one `GameObject` node (no child nodes): a "fat" object, like a Scratch/Pocket Code sprite |
| `camera` | the scene's `Camera` node, created automatically if the scene has none |
| `draw.*` inside `func draw()` | per-frame draw commands in the `DrawList` (immediate mode) |
| named sounds (`load.audio("Jump", ...)`) | entries in the audio manager, not nodes |

`GameObject` replaces the planned `Node2D` + `Sprite` + `PhysicsBody` + `CollisionShape` +
`AnimatedSprite` composition **for the user API**: one node carries an optional look (shape or
texture or animation), an optional physics body and a transform. This is simpler for users and also
simpler to implement (no child-node bookkeeping for a body and its shape). The base `Node` still has
no transform, so 3D stays possible (`ARCHITECTURE.md` §1, principle 7). The class registry still
describes everything (properties, ranges, defaults), and `.mscn` stores `GameObject` nodes with the
property names of this document:

```
node Player: GameObject
    x = 300.0
    y = 300.0
    type = "dynamic"
    script = res("player.murka")
end
```

### 1.4 Coordinates and units (decided: E1, E10)

Decided (matches your negative coordinates `create.Square("InLeft", -300, -100, ...)` and the
Scratch / Pocket Code style):

- **(0, 0) is the center of the screen** when the camera has not moved. **x grows to the right, y
  grows up.**
- Units are **game pixels** of the project's design size (720×1280 portrait or 1280×720 landscape);
  the engine scales them to the real screen.
- An object's `x`, `y` is its **center**.
- Pairs of values are **always x first, then y**: `xy = 0.5, 0.10` (pixels), `size = 100, 500`
  (width 100, height 500), `camera.offset = 0, -100`.
- Angles are **degrees** (answer 2). Positive rotation turns **clockwise** (like a clock and like
  "turn right" in Scratch/Pocket Code).
- "How much" values are **percent, 0–100**: `alpha`, `volume`, and `gravity` (100 = normal).
  Color channels are 0–255.

The engine core uses the same y-up world coordinates internally (Box2D is y-up too; only meters
and radians are converted at the physics wrapper). The flip to screen pixels happens in the view
matrix of the renderer. `ARCHITECTURE.md` §8.3 is updated accordingly.

---

## 2. Names: how `Player` finds the object

Your code uses object names as if they were variables: `Player.jump(500)`, `NameObj.alpha = 50`,
`InLeft.scale.smooth = 0.2, 1`, `Music.stop`. Today the compiler rejects an unknown name
("undefined name 'Player'"), which protects against typos. The proposal keeps that protection.

### 2.1 Known names

A bare name may refer to an object (or a named sound) if the project **knows** that name when it is
compiled:

- names of objects placed in any scene of the project (`.mscn` node names), and
- names given as a **text in quotes** to a creating call anywhere in the project:
  `create.Square("InLeft", ...)`, `create.Circle(...)`, `create.Text(...)`,
  `create.class.Player("Player", ...)`, `create.shape.Square(...)`, `load.audio("Jump", ...)`;
  `create.Group("Menu", ...)` makes a known **group** name (M16, §5.5).

If the name is made at run time (`create.Square(f"Enemy{i}", ...)`), the compiler cannot know it;
use `find.object(f"Enemy{i}")` to reach such objects. A typo such as `Plyaer.x` stays a compile
error with a "did you mean 'Player'?" hint.

Names may use letters of any language (M16, answer 112a): after `create.Square("Кот", ...)` the bare
name `Кот.x = 100` works (`murkapl.md` §2.2). Names that are not identifiers (`"Score Label"` with
a space, `"Coin-1"`) work only through `find.object(...)`. A name typed with a look-alike letter
of another script (`Кот.х` with a Cyrillic `х`) gets a hint that says which letter differs.

### 2.2 What a name means at run time

`Player.x` looks up the object named `"Player"` **in the current scene** every time (through a name
index, so it is fast). If there is none (not created yet, or destroyed), it is a run-time error:
`there is no object named 'Player' in this scene`.

Several objects may share a name (decided, E2): the name means the **oldest** of them, and event
handlers with that name react to **each** of them (the name works like a tag). Objects placed in
the editor keep unique names among siblings (`docs/mscn.md` §3.1); repeated names can only come from
`create.*` at run time.

Objects with one name are not a **group** (M16, §5.5): the bare name of shared-name objects means
only the oldest (`Coin.visible = false` hides one coin), while a group's name changes **every**
member (`create.Group("Coins", "Coin")`, then `Coins.visible = false` hides all coins, also ones
made later).

### 2.3 Name order (precise rule)

A bare name `n` is resolved in this order (the first match wins):

1. a local variable, parameter or captured variable (as today, `murkapl.md` §4.1);
2. inside a class: a member of that class (§3.3);
3. a module-level name of this file (variables, functions, classes, imports);
4. a `global` variable (§15.4);
5. a built-in: language prelude (`print`, `len`, `type`, ...), engine modules (`create`, `camera`,
   ...; `Camera` is an alias of `camera`, §22.14), engine constants (`dynamic`, `static`,
   `kinematic`; the choice words `vertical`, `horizontal`, `both`, `fixed`, `following` of
   M15.1), `RGB`, `RGBA`, `wait`;
6. a known object name; if no object has that name, a known group name (§5.5); if neither, a
   known sound name (§2.4). When a name has several of these meanings the first one wins and the
   compiler warns, naming the prefix for the other: `group.Shop` (§5.5), `audio.Shop` (§2.4);
7. otherwise: when assigned (`n = 1`), a new local (local by default, as today); when read, the
   compile error "undefined name".

**A class and an object with the same name.** Your example does this on purpose:
`create.class.Player("Player", 300, 300)` and then `Player.jump(500)`. Rule: when a name is both a
class (step 3) and a known object name (step 6), the bare name means **the object**, except in the
places where only a class makes sense: after `create.class.`, after `extends`, after `is`, after `:`
in a typed declaration, and when called directly (`Player(...)`). Class constants still work through
the object (`Player.MAX_HP`). So your code works as written. The same holds for the engine classes
`GameObject`, `Text` and `Camera`: after `create.Text("Text", ...)` (or a `.mscn` node named
`Camera`), the bare name `Text` means that object; engine modules (`camera`, `game`, ...) and the
other built-ins of step 5 still win over object names.

### 2.4 Sound names (decided, E2)

`load.audio("Music", "music.mp3")` makes `Music` a known sound name.

- `audio.Music` **always** means the sound: `audio.Music.stop`, `audio.Music.volume = 80`.
- A bare `Music` means the sound **only when no object named `Music` is known**: then
  `Music.stop` and `Music.volume = 80` work as in your examples.
- A sound and an object may have the same name (your `"Jump"` sound and `"Jump"` button). Then a
  bare `Jump` means the **object**, and the compiler gives a **warning** at every such use of the
  bare name: `'Jump' is both an object and a sound; this means the object — write audio.Jump for
  the sound`.

(For the coder: `audio` has a dynamic member hook for sound names; the compiler decides object vs
sound from the project index, so the run-time lookup kind is fixed at compile time.)

**Milestones:** compiler side [M4.5], run-time lookup and name index [M5].

---

## 3. Classes are objects

### 3.1 A class without `extends` is an object class (decided, E3)

```
class Object
    self.texture = load.texture("path/to/file.png")
    self.size = 200, 200
end
```

In a game, `class X` without `extends` means `class X extends GameObject`. So every class can have
a texture, a size, a body, events, and so on. (In `murka script`, which has no engine, classes stay
plain classes as today.) `class Title extends Text` makes a text class.

The engine base class is named `GameObject` (not `Object`) so your example class name `Object`
still works.

If you want a class that is only data (no object on screen), use a map instead
(`stats = {hp: 100, level: 1}`).

### 3.2 Setting properties in the class body

Your class bodies set properties directly: `self.texture = ...`, `self.size = 200, 200`,
`self.type = dynamic`. Today a class body may only declare fields and methods. Proposal: in a class
body,

| Line in the class body | Meaning |
|------------------------|---------|
| `self.texture = load.texture("a.png")` | set the property for every new object of this class |
| `texture = load.texture("a.png")` | the same (`self.` is optional, answer 3), because `texture` is a property of `GameObject` |
| `taps = 0` | `taps` is not a property, so this declares a **new field** (as today) |
| `texture.flipX = true`, `body.shape = "box"`, `body.sensor = true` | sets a part of an inherited property (M14.1, §22.11; `body.sensor` 74a, §22.12) |
| `var taps = 0`, `var speed: float = 200` | declares a new field (as today) |
| `const MAX_HP = 100` | class constant (as today) |
| `func ...` | method or event handler |
| anything else (`if`, a call, ...) | error: "put this code into func ready()" |

These lines run for every new object, in order, together with the field defaults, **before**
`init()` (`murkapl.md` §9.2). In the class body a line `p = v` sets the property `p` even when `p` is
also a built-in name (`type = dynamic`), because class-body lines are settings, not code; inside
methods the rule of §3.3 applies. Works as written. [M4.5]

### 3.3 `self.` is optional (answer 3): the precise rule

Inside a method, a bare name that is a **member** of the class means `self.<name>`. Members are:
fields declared in the class or its parents (in any file), methods, class constants, and the
engine properties and methods of `GameObject` (`x`, `texture`, `jump`, ...).

```
class Object
    var taps = 0
    func pressed()
        taps += 1          # same as self.taps += 1
        alpha -= 10        # same as self.alpha -= 10
        jump(500)          # same as self.jump(500)
    end
end
```

Rules that keep this predictable:

- Locals and parameters come first. `func hit(x)`: inside, `x` is the parameter; `self.x` is the
  position.
- **Built-in names are never hidden.** Inside a method, `type(v)`, `print(...)`, `draw.rect(...)`,
  `camera.zoom` always mean the built-in, even if the object has a property with that name (for
  example the physics property `type`). Use `self.type` for the property. Assigning to a built-in
  name inside a method (`type = kinematic`) is a compile error that tells you to write
  `self.type = ...` (or `var type = ...` for a new variable).
- **A new local variable needs `var` if its name is also a member.** `x = 5` inside a method
  **moves the object**; `var x = 5` makes a temporary variable. This is the price of optional
  `self` (GDScript works the same way). Confirmed by the user (E3).
- The compiler knows all members at compile time: it reads all classes of the project first (a
  quick "project index" pass) and the engine's class registry. [M4.5]

### 3.4 Creating objects of a class

```
create.class.Player("Player", 300, 300)
create.class.Enemy("Boss", 600, 300, 5)      # extra values go to init(5)
```

Order: create the object → class body lines and field defaults → `init(extra values)` if it
exists → name, `x`, `y` from `create` (they win over the class body) → the object enters the scene
→ `ready()`.

Class names used by `create.class.X`, `find.class("X")`, `destroy.class("X")` and
`collision.class("X")` are looked up in the **whole project**, without `import`, so class names must
be unique in the project (a compile error otherwise). Calling the class directly, `Player()`, is still
possible (`murkapl.md` §9.2) and creates an object that is not in the scene yet; normal games use
`create.class`. [M5]

---

## 4. Properties

### 4.1 Several values at once

```
name.xy = 0.5, 0.10
NameObj.size = 100, 500
NameText.color = 255, 255, 255
camera.offset = 0, -100
```

Today `a = 1, 2` is an error (2 values, 1 target). Proposal: **one target and several values makes
a list**: `size = 100, 500` stores `[100, 500]`. The engine properties `xy`, `size`, `color` and
`camera.offset` accept such a list (and give a list back when read: `Player.xy` is `[x, y]`).
This also works for plain variables (`spawn = 0, 200` gives the list `[0, 200]`). Works as written.
[M4.5]

`size = 100, 500` means **width 100, height 500** (always x first, then y; E1).

### 4.2 Parts: properties that have their own properties

Some properties are **parts** of the object. You can assign to the part itself and to its own
properties:

| Part | Assign | Its own properties |
|------|--------|--------------------|
| `texture` | `obj.texture = load.texture("a.png")` | `obj.texture.scale`, `obj.texture.rounding`, `obj.texture.flipX` (M14.1) |
| `collision` (M14.1) | `obj.collision = load.collision("collisions/cat.mcol")` / another object's `collision` / `nil` | `obj.collision.flipX`, `obj.collision.path` (read only) |
| `color` | `obj.color = 255, 0, 0` / `"#32a836"` / `RGB(...)` / `RGBA(...)` | `obj.color.r`, `.g`, `.b`, `.a` |
| `body` | — (the body type is `obj.type`) | `obj.body.rounding`, `obj.body.shape`, `obj.body.canRotate`, `obj.body.sensor` (74a), `obj.body.friction`, `obj.body.bounce` |
| `animation` | — | `.play(...)`, `.stop`, `.pause`, `.resume`, `.speed`, `.loop`, `.name` |
| `groundCheck` | — | `.distance`, `.angle` |
| `camera.limit` | — | `.left`, `.right`, `.top`, `.bottom` |

A part always belongs to its object: `NameObj.texture.scale = 2` changes only `NameObj`, even if
another object uses the same picture.

`texture.flipX` and the `collision` part (M14.1, `docs/collision-editor.md` §3, §22.11) are per
object too: `Cat.collision.flipX = true` does not change `Dog` with the same file, and
`Dog.collision = Cat.collision` copies the file, not its `flipX`. Reading `obj.collision` gives
`nil` when the object has no collision file.

### 4.3 Allowed ranges

| Property | Range | Out of range |
|----------|-------|--------------|
| `alpha` | 0–100 (0 = invisible, 100 = solid) | see below |
| `color.r/g/b` | 0–255 | see below |
| `color.a`, the 4th value of `RGBA(...)` | 0–100 | see below |
| `volume` | 0–100 | see below |
| `rounding` | 0 or more pixels | |

Your rule: "error in the editor, in the game return 0 for negative values and 100 for 101 and
above". The **code editor** marks a value that is out of range when it is written as a number in
the code (`NameObj.alpha = 150` is a compile error). While the game **runs**, a value computed out
of range is a **run-time error in the editor and in desktop runs** (`murka run`, which stop at the
first error: "alpha must be 0 to 100, got 500", with the usage), and it is **clamped in an
exported game** (which goes on after errors): `alpha -= 10` at 5 gives 0, `alpha += 70` at 60
gives 100, so a shipped game never crashes on it. [compile check M5, clamping M6, errors in the
editor M8.5]

### 4.4 Colors

```
NameText.color = 255, 255, 255            # RGB
NameText.color = 255, 0, 0, 50            # RGBA, alpha 0-100
TextKrutoy.color = "#32a836"              # HEX, in quotes
draw.rect(100, 100, 200, 30, RGBA(0, 255, 0, 100))
Text.color.r += 100                       # error in the editor, clamped to 255 in a game
```

**Changed:** `#32a836` must be written in quotes, `"#32a836"`, because `#` starts a comment in
MurkaPL (`murkapl.md` §2.1, decision D6). `"#rgb"`, `"#rrggbb"` and `"#rrggbbaa"` are accepted.
`RGB(r, g, b)` and `RGBA(r, g, b, a)` make a color value. `.r/.g/.b/.a` work for every color, also
one set from HEX (inside, every color is RGBA). [M6]

---

## 5. Objects reference

### 5.1 `GameObject` (every object, every class without `extends`)

| Property / method | Your example | Notes | M |
|-------------------|--------------|-------|---|
| `name` | — | the object's name (string) | M5 |
| `x`, `y` | `name.x = 50` | center of the object | M5 |
| `xy` | `name.xy = 0.5, 0.10` | `[x, y]` | M5 |
| `rotation` | `rotate.name.x += 90` | degrees, positive = clockwise (E1, E6) | M6 |
| `scale` | `NameObj.scale += 5` | multiplies the size; 1 = normal | M6 |
| `size` | `NameObj.size = 100, 500` | `[width, height]`; default: the texture's size, or 100×100 | M6 |
| `alpha` | `NameObj.alpha = 50` | 0–100 | M6 |
| `color` | | fill color of shapes; tint of textures (white = no tint) | M6 |
| `texture` | `NameObj.texture = load.texture(...)` | part, §4.2 | M6 |
| `texture.scale` | `NameObj.texture.scale = 2` | picture size inside the object; the object's size and body do not change | M6 |
| `rounding` | `NameObj.rounding = 20` | rounds the corners of the shape, the texture and the body (pixels); large values give a circle | M6, M10 (done) |
| `texture.rounding` | `NameObj.texture.rounding = 20` | rounds only the picture | M6 |
| `shape` | `destroy.shape("Square")` | `"Square"`, `"Circle"` or `nil` (set by `create.Square`/`create.Circle`, can be changed) | M6 |
| `fixed` | — (new, E11) | `true`: the object stays on the screen and ignores the camera (for buttons, score) | M6 |
| `visible` | `NameObj.visible = false` | `false` hides the object **and its children**: not drawn (its `draw()` does not run), no taps; physics, collisions and scripts go on (§22.9) | M12.1 |
| `flipX` | `Cat.flipX = true` | `true` mirrors the object's own picture **and its collision** left to right (also animation frames); not its children; texts ignore it (§22.9, §22.11) | M12.1, M14.1 |
| `texture.flipX` | `Cat.texture.flipX = true` | mirrors only the picture (and the outline body that follows it); combines with `flipX` by exclusive or (§22.11) | M14.1 |
| `collision` | `Cat.collision = load.collision("collisions/cat.mcol")` | part, §4.2: the shapes of a `.mcol` file made in the Collision editor; setting it also sets `body.shape = "collision"`; `nil` goes back to `"auto"` (§10.2, §22.11) | M14.1 |
| `collision.flipX` | `Cat.collision.flipX = true` | mirrors only the collision file's shapes; combines with `flipX` by exclusive or | M14.1 |
| `type` | `self.type = dynamic` | physics: `dynamic`, `static`, `kinematic` or `nil` (no physics, the default) | M10 (done) |
| `gravity` | `NameObj.gravity += 50` | percent of the game's gravity; 100 = normal | M10 (done) |
| `body.rounding`, `body.shape`, `body.canRotate` | `Name.Obj.body.rounding = 20` | §10; the shape words may be written without quotes: `Cat.body.shape = box` (M16, §10.2) | M10 (done), M16 |
| `body.friction`, `body.bounce` | — (new) | material in percent: `Ice.body.friction = 0`, `Ball.body.bounce = 80` (§10.2) | M10 (done) |
| `body.sensor` | — (new, 74a) | `Fish.body.sensor = true`: the body touches (collision handlers, `isTouching`) but never pushes or is pushed; default `false` (§10.2, §22.12) | done |
| `jump(force)` | `self.jump(500)` | §10 | M10 (done) |
| `move(dx, dy)` | `move.Player.x -= 5` | move **with collisions**: `Player.move(-5, 0)`, inside a class `move(-5, 0)` (E6, §10.4) | M10 (done) |
| `isTouching(name)`, `isTouching.class(name)` | `Player.isTouching("platform")` | §10 | M10 (done) |
| `isGrounded` | `Player.isGrounded` | §10 | M10 (done) |
| `groundCheck.distance`, `.angle` | `Player.groundCheck.angle = 45` | §10 | M10 (done) |
| `animation` | `Player.animation.play(...)` | §12 | M12 (done) |
| `exists` | `if e.exists then` | read only; `false` after the object was destroyed (every other use of a destroyed object is an error); for loops over `find.objects(...)` (§22.13). On a bare known name (`Coin.exists`) it is `false` when no object of that name is in the scene, instead of the "no object named" error of other members (compiled as `find.object("Coin") != nil`, M16) | M15.1 |

Objects are drawn in creation order (newer on top), objects with `fixed = true` above all others.

### 5.2 `Text` (extends `GameObject`)

| Property | Your example | Notes | M |
|----------|--------------|-------|---|
| `text` | `MegaKrutoyTextExample.edit = "..."` | the shown text (renamed from `edit`, E11); `\n` starts a new line; any other value but `nil` shows as `str()` shows it (`Score.text = score`); see §22.5 | M9 |
| `font` | `nameText.font = load.font("path")` | default: Noto Sans | M9 |
| `color` | `NameText.color = 255, 255, 255` | text color (`textColor`, `fontColor` point here) | M9 |
| `scale` | 4th value of `create.Text` | text size; 1 = 32 game pixels (the font size); `fontSize`, `textSize`, ... point here | M9 |
| `size` | `Score.size` | the measured text box at scale 1 (read it to place things next to a text); see §22.5 | M9 |

### 5.3 `Scroll` (extends `GameObject`) [M15.1 part D]

A scrolling area: its member objects move together inside it and are cut off at its edges
(`docs/m15.1.md` §6, answers 80a–84a; details in §22.16).

| Property | Example | Notes | M |
|----------|---------|-------|---|
| `objects` | `Shop.objects = "Skin1", "Skin2", "Back"` | the members, by name (or objects); replaces the list; a name takes every object with it, also ones made later; `nil` empties it; reads back as a list | M15.1 |
| `deadzone` | `Shop.deadzone = 15` | pixels a finger moves before the scroll takes it (default 10) | M15.1 |
| `direction` | `Shop.direction = horizontal` | `vertical` (default), `horizontal`, `both`; bare words or in quotes | M15.1 |
| `momentum` | `Shop.momentum = false` | fling after a quick swipe (default `true`) | M15.1 |
| `scroll.x`, `scroll.y` | `Shop.scroll.y.smooth = 0, 0.3` | how far it is scrolled from the start (0 to the max); `.smooth` works | M15.1 |
| `scroll.maxX`, `scroll.maxY` | `print(Shop.scroll.maxY)` | read only: how far it can scroll | M15.1 |
| `color`, `texture` | `Shop.color = RGB(40, 40, 40)` | the background; a new scroll is see-through (color alpha 0) | M15.1 |
| `fixed` | `Shop.fixed = true` | not fixed by default (83b): it moves with the camera like any object | M15.1 |

### 5.4 `Joystick` (extends `GameObject`) [M15.1 part E]

An on-screen joystick (`docs/m15.1.md` §8, answers 83b–88a; details in §22.17). Its rectangle
(`x`, `y`, `size`) is the invisible touch area where a finger can start it; `radius` is how far
the knob moves.

| Property | Example | Notes | M |
|----------|---------|-------|---|
| `type` | `Move.type = dynamic` | `fixed` (default: always shown at the area's center), `dynamic` (hidden while untouched, appears where the finger lands), `following` (like `dynamic`, and the base follows a finger that goes further than `radius`); bare words or in quotes; inside a class write `type = "fixed"` (there `fixed` is the object's own property) | M15.1 |
| `radius` | `Move.radius = 120` | knob travel in pixels = the base circle's radius (6th value of `create.Joystick`) | M15.1 |
| `deadzone` | `Move.deadzone = 5` | pixels from the center before it counts (default 10) | M15.1 |
| `strength` | `if Move.strength == 100 then` | read only: whole number 0–100, percent of `radius` (100 at or past the edge; 0 inside `deadzone`) | M15.1 |
| `direction.x`, `direction.y` | `Cat.move(Move.direction.x * 300 * dt, 0)` | read only: −1..1, right/up positive, already times the strength (a half push right = 0.5, 0) | M15.1 |
| `angle` | `Arrow.rotation = Move.angle` | read only: degrees clockwise, 0 = up, 90 = right; `nil` inside `deadzone` | M15.1 |
| `active` | `if Move.active then` | read only: `true` while a finger holds it | M15.1 |
| `color`, `alpha`, `texture` | `Move.texture = load.texture("base.png")` | style the base (default: white circle, 30 % alpha) | M15.1 |
| `knob.color`, `knob.texture`, `knob.size` | `Move.knob.size = 80` | the knob (default: white circle, 70 % alpha, diameter = `radius`) | M15.1 |
| `fixed` | `Move.fixed = true` | not fixed by default (83b): it moves with the camera; `true` keeps it on the screen | M15.1 |
| `visible` | `Move.visible = false` | hides it and lets go of its finger | M15.1 |

`pressed`, `hold` and `released` run for a joystick like for any object (`func pressed("Move")`,
or `func pressed()` in a class that `extends Joystick`).

### 5.5 `Group` [M16 part 6]

A named set of objects that are changed together (`docs/m16.md` §6, answer 115a; details in
§22.18). A group is **not an object**: it is not drawn, has no place of its own and is not in the
scene tree; it belongs to the scene and ends with it.

```
create.Group("Menu", PlayButton, Title)   # create.group(...) works too
Menu.visible = false                      # every object of the group
Menu.alpha.smooth = 0, 0.5                # smooth changes too
Menu.x += 300                             # the whole group moves 300 px right
create.Group("Coins", "Coin")             # every Coin, also ones made later
group.Shop.visible = true                 # when an object "Shop" also exists
pressed("Menu")                           # any object of the group was tapped
    print(event.object.name)
end
```

| Property / method | Example | Notes |
|-------------------|---------|-------|
| `visible`, `alpha`, `color` | `Menu.visible = false` | write: set on every member; read: the first member's value |
| `x`, `y`, `xy` | `Menu.x += 300` | write: every member moves by the same amount, so the first member gets the value (`Menu.x = 0` puts the first member at 0, the others keep their distance); read: the first member's value |
| `.smooth` of `alpha`, `color`, `x`, `y`, `xy` | `Menu.x.smooth = 0, 1` | a smooth change of every member (one tween per member; for `x`/`y`/`xy` each moves by the same amount) |
| `objects` | `Menu.objects = "A", "B"` | read: a list of the current member objects (a snapshot); write: replace all members; `nil` empties the group (the objects stay) |
| `add(members...)`, `remove(members...)` | `Menu.add("Coin")` | change the members; `remove("Coin")` removes the name rule, `remove(obj)` that object; the objects stay in the scene |
| `count` | `print(Menu.count)` | read only: how many objects it has now |
| `name` | `Menu.name` | read only |
| `exists` | `if g.exists then` | read only: `false` after `destroy.group` or when its scene ended (for a stored value: `var g = find.group("Menu")`; on a bare name, `Menu.exists` is `false` instead of the "no group named" error, compiled as `find.group("Menu") != nil`) |

- **Members** are object names (in quotes or bare), objects (`self`, a variable,
  `find.object(...)`, `Enemy[2]`) or lists of those. A **name** member is live: every object with
  that name, also ones made or renamed later (like `Scroll.objects`). A bare known object name in
  `create.Group(...)`, `add(...)` and `remove(...)` is passed as its **name** (`PlayButton` →
  `"PlayButton"`), so a group can be made before its objects and `create.Group("Coins", Coin)`
  takes all coins. Members can be given later (`create.Group("Menu")`).
- Members are ordered: by the order they were given, a name member's objects oldest first; no
  object twice. The **first member** is the first of that order. An object may be in several
  groups; a destroyed object leaves its groups at once. A group cannot contain a group
  (`a group cannot contain another group ('Menu')`).
- A group changes its objects **when you set the property**; objects that join later keep their
  own values. Writing `=` to an **empty** group does nothing; reading (also `Menu.x += 5`, which
  reads first) is an error: `group 'Menu' has no objects, so it has no x to read`.
- Anything else (`rotation`, `scale`, `texture`, `jump(...)`, ...) is an error with a loop as the
  hint: `a group cannot set 'rotation' for its objects` / `note: for each object use a loop: for o
  in Menu.objects do o.rotation = ... end` / `note: a group sets visible, alpha, color, x, y and
  xy`. Rotation and scale are not forwarded (turning around a common center is a later feature).
- `create.Group` with the name of an existing group replaces that group (its objects are not
  touched). `Group` is an engine class in the prelude: `x is Group`, `type(Menu) == "Group"`.
- Names: a bare `Menu` that is only a group means `group.Menu`; when an object `Menu` also exists
  the bare name means the object and the compiler warns: `'Shop' is both an object and a group;
  this means the object — write group.Shop for the group` (§2.3, §6.12).

---

## 6. Engine modules (always available)

### 6.1 `create` [M5; shapes drawn in M6, text M9]

| Your example | Proposed | Notes |
|--------------|----------|-------|
| `create.Square(name, x, y, width, height)` | same | a rectangle object; returns the object; **every built-in kind may also be written in lowercase** (`create.square`, M15.1, §22.13) |
| `create.Circle(name, x, y, radius)` | same | |
| `create.Text(name, x, y, scale, color, "text")` | same | `color`: list, `"#hex"`, `RGB(...)` |
| — (new, M14, user decision 52a) | `create.Picture(name, x, y, path)`, `create.Picture(name, x, y, path, width, height)` | an object showing a picture: `create.Picture("Cat", 0, 0, "pictures/cat.png")`; size = the picture's size unless width, height are given; §22.10 |
| — (new, M15.1 part D) | `create.Scroll(name, x, y, width, height)` | a scrolling area (§5.3, §22.16); `create.scroll` too |
| — (new, M15.1 part E) | `create.Joystick(name, x, y, width, height, radius)` | an on-screen joystick: the rectangle is its touch area, `radius` the knob travel (§5.4, §22.17); `create.joystick` too |
| — (new, M16 part 6) | `create.Group(name, members...)` | a group of objects (§5.5): `create.Group("Menu", PlayButton, Title)`, `create.Group("Coins", "Coin")`; returns the group; `create.group` too |
| `create.class.Player("Player", 300, 300)` | same | §3.4 |
| `create.shape.Square(...)` | same | |
| `create.Animation("CatAnimation", cat1.png, ...)` | `create.Animation("CatAnimation", "cat1.png", "cat2.jpeg", ...)` | file names in quotes; §12 |
| `create.Scene("Menu")` | — (removed, E7: scenes are made in the editor) | |

Your rule for `shape` and `class` is kept: `create.Square` makes a shape, `create.Player` makes an
object of class `Player`; if a class has the name of a built-in kind (`class Square`), plain
`create.Square` is a compile error asking for `create.shape.Square` or `create.class.Square`.
The same holds for the lowercase spelling (§22.13): a class `square` **or** `Square` makes
`create.square` unclear. `create.Group` / `create.group` follow the same rule (a class named
`Group` or `group`).

Objects made by `create` are added to the current scene at once; `ready()` runs at once.

### 6.2 `destroy` [M5]

| Your example | Meaning |
|--------------|---------|
| `destroy.object("NameObj")` | destroy the object with this name (the same object `NameObj` means); also accepts an object: `destroy.object(self)` |
| `destroy.shape("Square")` | destroy all objects whose `shape` is `"Square"` |
| `destroy.class("Enemy")` | destroy all objects of class `Enemy` (and its subclasses) |
| `destroy.group("Menu")` (M16) | destroy **every object of the group, and the group** (like `destroy.class`); also accepts a group value. To end a group but keep its objects: `Menu.objects = nil` |
| `destroy.all()` | destroy all objects of the current scene |

Destroyed objects disappear at the end of the frame (so no event sees a half-destroyed object), but
their names stop working at once. Using a destroyed object is an error: `object 'X' was destroyed`.

### 6.3 `find` [M5]

| Your example | Returns |
|--------------|---------|
| `Score = find.object("Счёт")` | the object, or `nil` if there is none |
| `Enemies = find.class("Enemy")` | a list of all objects of that class (maybe empty) |
| `find.objects("Enemy")` (M15.1) | a list of **every object with that name**, oldest first (index 0 is what the bare `Enemy` means); empty if none; a snapshot (§22.13) |
| `Enemy[2]` (M15.1) | the short form of `find.objects("Enemy")[2]` (`find.objectAt("Enemy", 2)`); `Enemy[-1]` is the newest; out of range says how many objects exist |
| `find.group("Menu")` (M16) | the group, or `nil` if there is none (for group names made at run time) |

### 6.4 `load` [M6, M9, M11, M12]

| Your example | Proposed | Notes |
|--------------|----------|-------|
| `load.texture("path/to/picture.png")` | same | PNG, JPEG; paths in quotes, relative to the project folder; loaded once and cached |
| `load.font("path")` | same | TTF/OTF |
| `load.collision("collisions/cat.mcol")` | same (M14.1) | a `.mcol` file made in the Collision editor; read, checked and split into convex pieces once per run; returns a collision value for `obj.collision` (§22.11) |
| `load.audio("Jump", "jump.wav")` | same | WAV, OGG, MP3; makes the sound name `Jump` (§2.4) |
| `BestScore = load.data("Record")` | same; also `load.data("Record", 0)` | §14; `nil` (or the second value) if nothing was saved |
| `load.scene("Menu")` | — (removed, E7: use `scene.switch`) | |

Your examples write some paths without quotes (`load.texture(/path/to/file.png)`,
`cat1.png`): paths are texts and always need quotes.

### 6.5 `camera` [M6]

| Your example | Meaning |
|--------------|---------|
| `camera.follow("Player")` | the camera follows the object (name or object) |
| `camera.smooth = 0.2` | how softly it follows: 0 = instantly; bigger = slower (about the seconds it needs to catch up) |
| `camera.zoom = 1.5` | 1 = normal, 2 = everything twice as big |
| `camera.zoom.smooth = 3.2, 1` | smooth zoom, §8 |
| `camera.offset = 0, -100` | shift from the followed object |
| `camera.x = 500`, `camera.y = 300` | move the camera (this stops following) |
| `camera.stop` | stop following |
| `camera.reset` | back to (0, 0), zoom 1, offset 0, not following (and no shake) |
| `camera.shake(50, 5, 1)` | the whole view shakes (§22.14); `camera.shake(0, 0, 0)` stops it |
| `camera.limit.left = 0` (`right`, `top`, `bottom`) | the camera does not show anything beyond these lines; `nil` = no limit |

`Camera` (capital C) is another spelling of the whole `camera` module: `Camera.zoom = 2`,
`Camera.follow("Player")`, `Camera.limit.left = 0`, `Camera.zoom.smooth = 2, 1`, `Camera.shake(...)`
(§22.14). Docs and errors keep writing `camera`.

Note: `camera.smooth = 0.2` (a setting) and `camera.zoom.smooth = 3.2, 1` (a smooth change) do not
clash: a smooth change always has the form `object.property.smooth` (§8).

### 6.6 `draw` [M6]

| Your example | Meaning |
|--------------|---------|
| `draw.line(x1, y1, x2, y2, width, color)` | line |
| `draw.circle(x, y, radius, color)` | filled circle, `x, y` = center |
| `draw.rect(x, y, width, height, color)` | filled rectangle, `x, y` = top-left corner (it extends to the right and down, so a health bar grows to the right) |
| `draw.clear()` | **removed** (E8): drawings last one frame, so there is nothing to clear |

Decided (E8): drawing is **per frame**. Drawings are made inside `func draw()` and live for **one
frame**; `draw()` runs every frame, so the picture is always up to date. A health bar:

```
func draw()
    draw.fixed = true                                  # stays on the screen
    draw.rect(50, 50, 200, 20, RGB(100, 100, 100))
    draw.rect(50, 50, Player.health * 2, 20, RGB(0, 255, 0))
end
```

- `func draw()` may be written in a class (drawings of that object) or at the top level of a scene
  script (drawings of the scene).
- Calling `draw.*` anywhere else (for example in `update`) is an error:
  `draw.rect can only be used inside func draw()`.
- `draw()` must not change the game (it runs while the frame is being drawn); it may read anything.
  `wait` is not allowed in it.
- Inside `func draw()`, `draw.rect(...)` means the engine module, not the function itself (the
  name `draw` of a callback never hides the module, §20 L16), with no warning (murkapl.md §9.4).
- Order on the screen: each object's drawings right above that object; the scene's drawings above
  all world objects; then `fixed` objects; then `fixed` drawings.
- Drawings use the same coordinates as objects. `draw.fixed = true` (E11) makes the following
  drawings of the same `draw()` call stay on the screen and ignore the camera; every `draw()` call
  starts with `draw.fixed = false`.

### 6.7 `audio` [M11] — see §13

### 6.8 `touch` [M8]

| Your example | Proposed | Meaning |
|--------------|----------|---------|
| `touch.x`, `touch.y` | same | position of the first finger on the screen (in game coordinates) |
| `touch.pressed` | same | `true` while at least one finger is down |
| `touch.id` | same | id of the first finger |
| `Touch[0].x`, `Touch[1].y` | `touch[0].x`, `touch[1].y` | each finger; `touch[0]` is the finger that went down first (modules are lowercase, E5) |
| — | `touch.count` (new, E11) | how many fingers are down |

Fingers are numbered in the order they touched the screen; `touch[i].id` stays the same while that
finger is down. Multitouch is **on by default** (E11); `game.multitouch = false` makes the game see
only one finger.

[M8] Positions are **world** coordinates (through the camera, like objects); with the camera at
rest they are also the coordinates of `fixed` objects. With no finger down, `touch.pressed` is
`false`, `touch.count` is 0, `touch.id` is `nil`, and `touch.x`/`touch.y` keep the last position
of the first finger (0, 0 before the first touch). `touch[i]` is `nil` when fewer fingers are down;
`touch[i]` (and `event.touch`) is a snapshot: a stored `f = touch[0]` does not follow the finger.
Details in §22.3.

### 6.9 `screen` [M6; Android values M7]

`screen.width`, `screen.height` (visible game area in game pixels), `screen.orientation`
(`"portrait"` or `"landscape"`, read-only: how the game is shown **now**; set in the project
settings, or the phone's for **Auto** games), `screen.dpi` (physical dots per inch).

[M15.1] **Auto orientation** (`display.orientation = "auto"`, Project settings → Orientation →
Auto): the game turns with the phone (unless the phone's rotation lock is on), and its design size
turns too: 720×1280 in portrait, 1280×720 in landscape; objects keep their pixel size, the origin
stays at the center. `screen.width`, `screen.height` and `screen.orientation` change after a turn;
there is **no callback** (answer 90b) and nothing moves by itself, so a game that places things at
the edges reads `screen.*` when it needs them, e.g. in `update`:

```
func update(dt)
    PauseButton.x = screen.width / 2 - 60      # always 60 px from the right edge
    PauseButton.y = screen.height / 2 - 60
end
```

Details in §22.15.

### 6.10 `device` and `hardware` [M7]

| Your example | Value | Android source (no permission needed) |
|--------------|-------|---------------------------------------|
| `device.model` | `"Pixel 7"` | `Build.MODEL` |
| `device.manufacturer` | `"Google"` | `Build.MANUFACTURER` |
| `device.os` | `"Android"` (desktop: `"Linux"`) | — |
| `device.os.version` | **`device.osVersion`**: `"14"` | `Build.VERSION.RELEASE` |
| `hardware.cpu` | `"Tensor G2"` | `Build.SOC_MODEL` on Android 12+, otherwise `Build.HARDWARE` (often only a code name) |
| `hardware.gpu` | `"Mali-G710"` | OpenGL `GL_RENDERER` |
| `hardware.ram` | total RAM in MB | `ActivityManager.MemoryInfo.totalMem` |

**Changed:** `device.os.version` becomes `device.osVersion`, because `device.os` is a text
(`"Android"`), and a text cannot also have a `.version` part (`device.os == "Android"` must keep
working). None of these values needs an Android permission. They can identify a phone model, which
is normal for games (crash reports, quality settings); they never contain personal data.

### 6.11 `game` [M5; `fpsLimit` M6/M7]

| Your example | Proposed | Meaning |
|--------------|----------|---------|
| `Game.gravity = 100` | `game.gravity = 100` | world gravity in percent: 100 = normal, 0 = none |
| `Game.paused = true` | `game.paused = true` | pause: physics, `update`, animations, smooth changes, `wait` and sounds stop; touch events still work, so a "resume" button can set `game.paused = false` |
| `Game.timeScale = 0.5` | `game.timeScale = 0.5` | slow motion (2 = fast); effective range 0..100, NaN counts as 0 |
| `Game.fpsLimit = 60` | `game.fpsLimit = 60` | maximum frames per second (30, 60, 90, 120; 0 = no limit) |
| `Game.multitouch = true` | `game.multitouch = true` | §6.8 |
| `Game.restart()` | `game.restart` (or `game.restart()`) | start the game again from the main scene; globals are reset |
| `Game.exit()` | `game.exit` (or `game.exit()`) | close the game (editor runs: back to the editor) |

**Changed:** `Game` → `game` (E5: modules are lowercase). Your examples use both `Game.multitouch`
and `game.multitouch`; MurkaPL is case-sensitive, so one spelling had to be chosen. The project settings in the editor have the same values (gravity, time scale, fps limit,
multitouch) as defaults. [settings UI M13]

### 6.12 `group` [M16 part 6]

`group.Menu` is the group named `Menu` (a dynamic member, like `audio.Jump` for sounds). Needed
only when an object has the same name (`group.Shop.visible = true`); otherwise the bare `Menu`
works. With no such group in the scene now it is a run-time error with usage (`there is no group
named 'Menu' in this scene`); when the project index is complete and nothing creates the group,
it is a compile error, like an unknown object name. §5.5.

---

## 7. Events

### 7.1 Event handlers

```
func pressed("PlayButton")        # the object "PlayButton" was tapped
    scene.switch("Level1")
end

func hold("InLeft")               # while a finger is on "InLeft"
    Player.move(-5, 0)
end

func released("Jump")             # the finger left "Jump"
    Player.jump(500)
end

func collision("Player", "Enemy")         # an object named Player touched one named Enemy
func collision.class("Player", "Enemy")   # an object of class Player touched one of class Enemy
```

**Without `func`** (M16, answer 113a; `murkapl.md` §8.1). Every handler may also be written
without the word `func`; the meaning is the same, and the `func` form keeps working:

```
pressed("Jump")
    Player.jump(500)
end
hold("InRight") Player.move(5, 0) end     # one-line form
collision.class("Player", "Coin")
    destroy.object(event.other)
end
back()
    game.exit
end
class Button
    pressed()                             # this object was tapped (= func pressed())
        alpha = 50
    end
end
```

A file that has its own function, variable or class named like an event (`func pressed(a)`)
keeps calling it (`pressed("A")` is then a call, with a warning).

| Event | When |
|-------|------|
| `pressed` | a finger goes down on the object |
| `hold` | **once per physics step (60 times a second on every phone)** while a finger is on the object; so `x -= 5` in `hold` moves 300 pixels per second on any screen |
| `released` | the finger that was on the object lifts or slides off it |
| `collision` | two objects start touching (physics objects only, §10) |
| `back` | the Android Back button (desktop: Backspace). **No name and no `event`:** `func back()`, top level of the scene script or of an imported file only (not in classes). Back never closes the game by itself: write `func back() game.exit end` to quit (§22.3). **Editor runs only:** without a top-level `func back()` Back leaves the game and returns to the editor (checked at each press; reading key "back" in `input(event)` does not count) |

Where handlers can be written and what they mean:

| Written | Meaning |
|---------|---------|
| at the top level of a file: `func pressed("A")` | object `A` was tapped |
| at the top level: `func collision("A")` | anything touched `A` |
| at the top level: `func collision("A", "B")` | `A` touched `B` |
| at the top level: `func collision.class("A", "B")` | an object of class `A` touched an object of class `B` (also `collision.class("A")`) |
| in a class: `func pressed()`, `func hold()`, `func released()` | **this** object was tapped / held / released |
| in a class: `func collision("Enemy")`, `func collision.class("Enemy")` | **this** object touched `Enemy` / an object of class `Enemy` |
| in a class: `func collision(other)` (a parameter name, no quotes) | this object touched anything; `other` is that object |
| in a class: `func pressed("A")` | object `A` was tapped (runs for every object of this class) |
| any of the above without `func` (M16): `pressed("A") ... end`, `pressed() ... end` in a class | the same; a parameter (`collision(other)`) still needs `func` |

Details:

- Inside every handler, the hidden parameter **`event`** (E11) tells what happened:
  `event.object` (the object of the first name, or `self` in a class), `event.other` (the other
  object in a collision), `event.touch` (the finger: `x`, `y`, `id`), `event.scrolled` (in
  `released`: `true` when a `Scroll` took the finger, §22.16). With repeated names
  (`"Enemy"` used by many objects), `event.other` is the one that really touched; the bare name
  `Enemy` is just the oldest one.
- A handler is not a normal function: it has no name you can call, and you may write several
  handlers for the same event (they run in the order written).
- Only the topmost object under the finger receives `pressed`/`hold`/`released` (objects with
  `fixed = true` are above all others). Objects without any press handler do not block touches.
- Handlers in a scene script work while that scene is shown. Handlers in other files work while
  that file is loaded.
- A finger never presses two objects at once; with multitouch each finger works independently, so
  `hold("Left")` and `pressed("Right")` work at the same time (your question 7 example).
- [M8] How "on the object" is decided (shapes, rotation, `alpha`, sliding off, several fingers on
  one object) is in §22.3.
- [M16] **Groups in filters:** a name in `pressed`, `hold`, `released` and `collision` (not
  `collision.class`) matches an object whose name it is **or** that is a member of the group with
  that name: `pressed("Menu")` runs when any member is pressed, `event.object` is that member;
  `collision("Cat", "Walls")` runs when `Cat` touches any member of `Walls`. When an object and a
  group share the name, both match. A handler for a name that is only a group gets no "no object
  named ... is known" warning.

### 7.2 Callbacks (from the project brief)

Inside a class (and at the top level of a scene script, for the whole scene):
`ready()`, `update(dt)`, `physicsUpdate(dt)` (camelCase, E5), `draw()` (§6.6), `input(event)` — all
optional. `input(event)` receives raw events (`event.type` is `"down"`, `"move"`, `"up"`, `"key"`;
`event.x`, `event.y`, `event.id`, `event.key`; the Android Back button is `event.key == "back"`, for information only: reading it changes
nothing, see `func back()` in §7.1 and §22.3).
A callback named like a built-in (`draw`, `input`) never hides that built-in (§20 L16): inside
`func draw()`, `draw.rect` is the module; inside `func input(event)`, nothing changes for the
prelude `input()`. [M5, draw M6, input M8]

[M8] `input(event)` also has `event.touch` (the finger) and `event.object` is `nil`. It may not
`wait`. Keys are only key presses (no key-up events, no repeats). **Back:** the game
never closes on Back by itself; it runs `func back()` if the game defines one (see §22.3). Exception: a game started from the editor's Run and having no `func back()` returns to the editor on Back; exported games never do.

### 7.3 Grammar (for the coder)

```
func_decl    = "func" NAME "(" [ params ] ")" block "end"                       (* as today *)
handler_decl = [ "func" ] NAME [ "." "class" ] "(" STRING { "," STRING } ")" block "end" ;
                                   (* without func: M16, rules in murkapl.md §8.1 *)
```

- A handler is recognized by the string literal right after `(`, or by `.class`. Normal functions
  are unchanged.
- Handler event names come from the host (`pressed`, `hold`, `released`, `collision`, `back`); an
  unknown name is a compile error. The number of strings is checked per event (1 for `pressed`, 1–2 for
  `collision`).
- A handler compiles to an anonymous function `func(event)` registered in the module's (or class's)
  handler table: `(event name, filter kind: name | class, filter strings, function)`. The VM only
  stores the table; the engine dispatches. Visual scripts produce the same AST node.
- Inside a class, `func collision(other)` and `func pressed()` are normal methods with engine
  callback names (like `update`), recorded in the class's `callback_mask`.

[syntax M4.5; pressed/hold/released M8; collision M10]

---

## 8. Smooth changes (tweens)

```
InLeft.scale.smooth = 0.2, 1        # to 0.2 in 1 second
InLeft.alpha.smooth = 0, 0.5
InLeft.x.smooth = 300, 1
InLeft.rotation.smooth = 90, 2      # your example: InLeft.rotate.smooth (property is rotation, E6)
camera.zoom.smooth = 3.2, 1
FonMuzika.volume.smooth = 0, 2
Player.size.smooth = 200, 100, 0.5  # several values: the last one is the time
```

Rule: an assignment whose target is **`object.property.smooth`** starts a smooth change of
`object.property` from its current value to the new value. The **last** value is the time in
seconds; the values before it are the target (one value for `x`, two for `size`, three or four for
`color`). Works as written.

- The change runs in the background; the next line runs at once. To wait until it ends, use
  `wait(1)` (§9).
- Starting a new smooth change of the same property replaces the old one. Setting the property
  directly (`InLeft.x = 0`) stops it.
- Speed curve: soft start and soft end (ease in-out).
- It follows `game.timeScale` and stops while `game.paused`. It stops when the object is destroyed.
- Works on number properties of objects, the camera and sounds, and on number fields of your
  classes (`self.hp.smooth = 0, 1`). Inside a class, `alpha.smooth = 0, 1` works too (optional
  `self`).
- `camera.smooth = 0.2` is a normal property: `.smooth` right after a module or variable name
  (not after a property) is not a smooth change.

For the coder: the resolver turns `Assign(Field(Field(obj, p), "smooth"), values)` (or
`Field(<implicit self member p>, "smooth")`) into an AST `Tween { object, property, values }`
statement, compiled as a call of a host built-in `tween(obj, "p", [targets], seconds)`. The VM knows
nothing about tweens. A `.smooth` target whose base is not a property access is a compile error
(`smooth works on object properties only`). [syntax M4.5, tween system M5–M11, checked for every
property and `animation.speed` added in M12, §22.8]

---

## 9. Waiting: `wait(seconds)`, and `every`

Your example:

```
while true do
    wait 2 then
        print("2 seconds passed!")
end
    end
```

Decided:

```
while true do
    wait(2)
    print("2 seconds passed!")
end
```

`wait(seconds)` pauses **this piece of code** and lets the game go on; after the time it continues
on the next line. This is how Scratch and Pocket Code work, and it is the simplest way for "every 2
seconds" or "after 3 seconds". (`wait 2 then ... end` would need a new kind of block; `wait(2)` is a
normal call. `wait` alone on a line waits until the next frame.)

**Since M16** (answers 110b, 117a) a call on a line of its own may skip the parentheses, and
`wait` written that way takes a time unit:

```
while true do
    wait 2                       # = wait(2): seconds
    print("2 seconds passed!")
end
wait 500 ms                      # half a second (units: ms, s, m, h)
wait 1 m                         # one minute
```

Units work only in this form (`wait(500 ms)` is an error that shows `wait 500 ms`). Your original
`wait 2 then` is an error that explains the fix: `wait 2 then: a call does not start a block; write
the lines that come after it below it`.

Rules:

- `wait` works in: the top-level code of a scene script, `ready()`, event handlers (`pressed`,
  `collision`, ...), and functions called from them. While one handler waits, the same event can
  start the handler again (each run waits on its own).
- `wait` does **not** work in `update(dt)`, `physicsUpdate(dt)`, `draw()`, `input(event)` and while a file
  is being imported (an error says so), because these run every frame and must finish in that
  frame.
- Waiting code stops when its object is destroyed or its scene ends. It follows `game.timeScale` and
  `game.paused`. `wait`, `wait()` or `wait(0)` waits until the next frame.
- A `while true do ... end` loop **with** `wait` inside is fine. Without `wait` it freezes the game;
  in editor runs the 5-second script timeout stops it with an error (decision D10).
- Code after an endless `while true do wait(2) ... end` at the top level never runs; put such loops
  at the end, or in `ready()` of an object.
- `murka script` supports `wait` too (it really sleeps), so it can be tried on the desktop.

**`every`** (M16, answers 114a, 118b, 119a; `murkapl.md` §7.7): a block that repeats itself.

```
every 1 s do
    timer += 1
    Timer.text = timer
end
every 30 ms do create.square("Enemy", 0, 0, 100, 100) end
every 1 s do
    if gameOver then break end   # break stops this timer
    spawn()
end
```

- Units `ms`, `s`, `m`, `h`; no unit means seconds. The time is read once, when the `every` line
  runs; it must be more than 0. The first run comes **after** one interval.
- Game time: follows `game.timeScale`, stops while `game.paused`. At most 10 runs per frame
  (tiny intervals cannot freeze the game). A run may `wait`; while it waits, the next due run is
  skipped (runs never overlap).
- `break` stops the timer, `continue` ends this run; `return` is an error.
- Where: the top level of a scene script or of an imported file (also inside `if` / `try` there),
  `ready()`, and a class body (one timer per object, started when the object is created). Not in
  loops, functions, event handlers, `update(dt)`, `physicsUpdate(dt)`, `draw()` or `input(event)`
  (compile errors that say where to put it).
- A timer stops when its scene ends; a timer of an object (class body, the object's `ready()`)
  also stops when the object is destroyed.
- `every` is not a reserved word: `var every = 1.2` still works.

For the team (`murkapl.md` §21.4): every engine entry (scene-script top level, `ready`, each handler
call) runs on its own VM **fiber**. `wait` is a native that asks the VM to suspend the current fiber
(not possible inside a nested native call such as a `sort` key function: error). The engine keeps
suspended fibers with a wake-up time and an owner (object or scene), resumes them in the ANIMATE
step of the frame (`ARCHITECTURE.md` §6.3), and drops them when the owner goes away (their
`finally` blocks do not run). The script timeout counts per resume. [VM M4.6, engine M5]

---

## 10. Physics

### 10.1 Body types

```
self.type = dynamic        # falls, rotates, collides
self.type = static         # never moves (floors, walls)
self.type = kinematic      # moves only by code
```

| Type | Your description | Box2D | Collision shape |
|------|------------------|-------|-----------------|
| `dynamic` | gravity, rotates, automatic collision "exactly like the texture" | `b2_dynamicBody` | automatic (§10.2) |
| `static` | no gravity, automatic collision | `b2_staticBody` | automatic |
| `kinematic` | code moves and rotates it, no automatic collision | `b2_kinematicBody` | none until `body.shape` is set |
| `nil` (default) | no physics | no body | — |

`dynamic`, `static` and `kinematic` are built-in constants (lowercase, E5; your `Kinematic` is a
slip). **Language change:** `static` is a reserved word in MurkaPL today; it becomes a normal name.

### 10.2 Collision shape

> **Updated for M14.1 (user decisions 62b, 63a, 68a, 2026-12-04; design
> `docs/collision-editor.md` §3):** `"auto"` now follows the **outline of the object's picture**
> for every object with a picture (not `create.Circle`); objects without a picture keep the
> rectangle / circle below. `"box"` is the rectangle of the object's size (rounded by `rounding`),
> `"texture"` is "always the picture's outline" (also for circles and kinematic objects), and the
> new `"collision"` uses a `.mcol` file: `Cat.collision = load.collision("collisions/cat.mcol")`
> (which also sets `body.shape = "collision"`). Concave outlines and outlines of more than 8
> points are split into convex pieces automatically. `flipX` mirrors the collision with the
> picture; `texture.flipX` mirrors only the picture and `collision.flipX` only the collision (each
> switch mirrors once, two cancel). An animated object keeps the outline of the picture its body
> was made from. Where the bullets below say otherwise, this note wins until §22.11 is written.

- `body.shape`: `"auto"` (default for dynamic and static), `"box"`, `"circle"`, `"texture"`,
  `"collision"` (M14.1), or `nil` (no collision; default for kinematic). (E11.)
- **[M16] Without quotes** (answer 111a): `Cat.body.shape = box`, `body.shape = texture` in a
  class, `if Cat.body.shape == circle then`. The five words are bare only as the whole value
  after `body.shape =` (also class-body lines) and on either side of `==` / `!=` with
  `body.shape`; there they mean the shape even when the object has a property of that name
  (`texture`, `collision`) or an object is named `box`. A variable of yours named like the word
  wins, with a warning (`here 'box' is your variable 'box', not the shape; for the shape write
  "box" in quotes`). Elsewhere `x = box` is an undefined name with the note `auto, box, circle,
  texture and collision without quotes work only after body.shape =; elsewhere write "box"`. A
  wrong word (`Box`, `rect`) gets "did you mean 'box'". The scene editor writes new `body.shape`
  lines with the bare word (with quotes when the script has its own name equal to the word).
  Why not prelude constants like `dynamic`: a constant `box`/`circle` would hide objects named
  `box`, and `texture`/`collision` are properties (`docs/m16.md` §2.2).
- `"auto"` in v1 (E10): a **rectangle** with the object's width and height. A textured object's
  size is the texture's width and height unless you change `size`, so the rectangle matches the
  picture. If there is no texture, the size of the object is used, as you wrote. Objects made with
  `create.Circle` are circles already, so their automatic shape is a circle. There is no automatic
  detection of round pictures; write `body.shape = "circle"` for a round picture.
- `texture.scale` changes only the picture, not the body. If the picture is scaled inside its
  object, set `size` (or `body.shape`) to match.
- `rounding` / `body.rounding` round the box corners (Box2D v3 rounded polygons:
  `b2MakeRoundedBox`). Rounding of half the smaller side or more gives a capsule or a circle.
- **"Exactly like the texture"** (`"texture"`) needs extra work: trace the outline of the
  non-transparent pixels, simplify it, and split it into convex pieces of at most 8 corners each
  (Box2D's limit), cached per texture. It is feasible without new libraries, but it is a separate
  piece of work. Decided (E10): rectangle/circle/rounded in v1 (M10), `"texture"` right after v1
  (until then `"texture"` gives an error "not available yet"). **M14.1** does it, and makes it
  the `"auto"` shape of pictured objects (note above; `docs/collision-editor.md` §3, §4.3–4.4).
- `body.canRotate = false` (E11) keeps a dynamic object upright (for players in platformers;
  Box2D `fixedRotation`).
- Changing `size`, `scale` or `rounding` of a physics object rebuilds its shape.
- **Material** (in percent, like gravity, alpha and volume):
  - `body.friction` (0–200, default 60 = Box2D's 0.6): how much the body grips what it slides
    on. `Ice.body.friction = 0` is slippery ice, 100 is very grippy. Two touching bodies grip by
    both (Box2D mixes them as `sqrt(a * b)`), so an ice floor is slippery for everyone on it.
  - `body.bounce` (0–100, default 0 = no bounce): the percent of the speed kept in a bounce
    (Box2D restitution `bounce / 100`). `Ball.body.bounce = 80` comes back to about 64% of the
    height it fell from; 100 bounces forever. Of two touching bodies the bouncier one counts.
  - Changing either one at run time updates the body's shapes at the next step (contacts go
    on; no new collision events). Scene files store them as `body.friction` / `body.bounce`.
- **Sensor** (decision 74a): `Fish.body.sensor = true` (default `false`) makes a body that
  **touches but never pushes**: collision handlers (`func collision("Cat", "Fish")`,
  `collision.class(...)`, a class's `func collision(other)`) run exactly as for a normal body,
  once per start of touching, and `isTouching` sees it, but nothing bumps into it. For things to
  pick up (fish, coins) and zones to enter. Details in §22.12.

### 10.3 Gravity

`game.gravity` (default 100) is the gravity of the world in percent; 100 = normal Earth-like gravity
(980 game pixels/s² downward). `obj.gravity` (default 100) is the percent of the world gravity this
object feels: `NameObj.gravity = 300` falls three times as hard, `0` floats. Box2D: world gravity
times `game.gravity / 100`, body gravity scale `obj.gravity / 100`. Decided (E10): gravity, alpha and
volume are percentages.

### 10.4 Moving, jumping, touching

| Your example | Proposed | Meaning |
|--------------|----------|---------|
| `Cat.shake(10, 8, 0.5)` | same | shakes the picture of the object (§22.14) |
| `self.jump(500)` | same | sets the upward speed to 500 game pixels per second (the same jump for heavy and light objects); error if the object is not `dynamic` |
| `Player.x = 50` | same | puts the object there at once (teleport; may go through walls) |
| `move.Player.x -= 5` | `Player.move(-5, 0)`; inside a class `move(-5, 0)` (E6) | moves by `dx`, `dy` and **stops at walls**. Dynamic and kinematic bodies: the engine casts the body's shape along the move and shortens it at the first solid surface in the way (it never presses into it, §22.6); for one physics step the speed along that axis is set so the body travels that far, and after the step the previous speed (falling, jumping) is restored, so the object does not keep sliding. A dynamic body slides along walls and pushes loose dynamic objects; a kinematic one stops at the first obstacle. Objects without a body: the same as `x += dx; y += dy` |
| `Player.isTouching("platform")` | same | `true` if it touches an object with this name now, or a member of the group with this name (M16, §5.5) |
| `Player.isTouching.class("Platform")` | same | `true` if it touches an object of this class now |
| `Player.isGrounded` | same | `true` if it stands on something |
| `Player.groundCheck.distance = 5` | same | how far below the object to look for ground (pixels; default 2) |
| `Player.groundCheck.angle = 45` | same | the ground may be tilted at most this much (degrees; default 45), so walls do not count as ground |

Your example `if Player.isTouching.class("Platform")` needs `then` at the end (decision D7).

`isTouching` uses Box2D's contact list of the body (plus the overlaps of sensors, §22.12); `isGrounded` casts the body's shape downward by
`groundCheck.distance` and checks the hit surface's normal against `groundCheck.angle`. Both are
cheap. Collision handlers (§7) use Box2D contact begin events after each step. [all M10, done;
details and the gaps filled in §22.6]

---

## 11. Text

```
create.Text("Score", 0, 500, 1, RGB(255, 255, 255), "Score: 0")
Score.font = load.font("fonts/pixel.ttf")
Score.color = "#32a836"
Score.text = f"Score: {points}"           # your example: .edit (renamed, E11)
```

[M9]

---

## 12. Animation

```
create.Animation("CatRun", "cat1.png", "cat2.png", "cat3.png", "cat4.png")
Player.animation.play("CatRun", 12, true)      # name, frames per second, loop
Player.animation.speed = 12
Player.animation.loop = true
Player.animation.stop                          # stop and show the first frame
Player.animation.pause                         # freeze on the current frame
Player.animation.resume
CatAnimation.texture = load.texture("cat_idle.png")   # a still picture: as you wrote
```

- `create.Animation(name, frames...)` makes a named list of pictures for the whole game. Animation
  names are used only as texts (`"CatRun"`), so they never clash with object names.
- While an animation plays, it changes the object's `texture` every frame. Setting `texture`
  stops the animation.
- `Player.animation.stop` works as written: an action without arguments needs no `()` (E4, §20
  L12). Your `animtion` is a typo.

Switching run / idle / jump:

```
func update(dt)
    if not Player.isGrounded then
        Player.texture = load.texture("cat_jump.png")
    elif touch.pressed then
        if Player.animation.name != "CatRun" then
            Player.animation.play("CatRun", 12, true)
        end
    else
        Player.texture = load.texture("cat_idle.png")
    end
end
```

(`animation.name`: the playing animation, `nil` if none.) [M12: built, device checks pending;
details in §22.8]

---

## 13. Audio

```
load.audio("Jump", "jump.wav")
load.audio("Background", "music.mp3")

audio.play("Jump")
audio.play("sounds/hit.ogg")              # a file path also works (loaded on first use)
audio.play("Background", true)            # true: repeat forever

Background.volume = 80                    # 0-100
audio.Jump.pause                          # audio.Jump: there is also a button named "Jump"
Background.stop
audio.Jump.resume
Background.volume.smooth = 0, 2           # fade out in 2 seconds
audio.volume = load.data("Volume")        # volume of all sounds
```

- A loaded sound is a named object (§2.4): `audio.Name` always, a bare `Name` when no object has
  that name. `pause/stop/resume/play/volume` act on every playing copy of that sound.
- `KrutoyZvuk.pause` and `Music.stop` work as written (E4).
- `game.paused = true` pauses every sound too, and `game.paused = false` lets them go on;
  sounds the script paused stay paused, sounds played during the pause start when it ends
  (§22.7).
- Long files (music) are streamed, short ones (effects) are decoded into memory; the engine picks
  automatically by length (`ARCHITECTURE.md` §9). [M11: built, device checks pending; details
  in §22.7]

---

## 14. Saves

```
save.data("Record", Player.score)          # save a value under a name
BestScore = load.data("Record")            # nil if nothing is saved yet
BestScore = load.data("Record", 0)         # 0 if nothing is saved yet
save.data("Volume", Background.volume)
save.delete("Record")
save.all()                                 # every global variable (E9)
```

- Values that can be saved: numbers, texts, `true/false`, `nil`, lists and maps of these. Saving an
  object, a function or a texture is an error (`docs/mscn.md` §8.2).
- `save.data` keeps the value in memory at once and writes the file safely at the end of the frame
  (and when the game is paused or closed) (`ARCHITECTURE.md` §12).
- `save.all()` (E9) saves every `global` variable (§15.4) under its own name;
  `load.data("score")` then reads one back. Globals whose value cannot be saved (an object, a
  function) are skipped with a warning in the log. [M5; checked in M12: the file is read back
  after the game was closed, §22.8]

---

## 15. Scenes and globals

### 15.1 What a scene is (decided, E7)

A scene has a **name**, an optional `.mscn` file (objects placed in the editor) and an
optional **scene script** (`.murka`/`.mpl`). The project settings list the scenes and the main
scene; a new project has one scene, `Main`, with the script `main.murka` (so a game that is only
code, like your two-button example, is just `main.murka`).

When a scene starts: its `.mscn` objects are created (their `ready()` runs), then the scene script's
top-level code runs (it may `create` more objects and `wait`), then its top-level `func ready()` if
there is one. A scene script runs **fresh every time** its scene starts (its file-level variables
start again); it cannot be imported by other files (put shared code into a normal file).

### 15.2 Switching

| Your example | Proposed | Meaning |
|--------------|----------|---------|
| `scene.switch("Menu")` | same | go to the scene (at the end of this frame) |
| `scene.load("Menu")` | `scene.preload("Menu")` | prepare the scene in memory (pictures, sounds, objects) without starting it; the next `switch` to it is faster |
| `load.scene("Menu")` | — (use `scene.switch`) | |
| `scene.reload()` | same (also `scene.reload`) | start the current scene again |
| `scene.unload()` | `scene.unload("Menu")` | forget a preloaded scene |
| `create.Scene("Menu")` | — (removed: scenes are made in the editor, "New scene" creates the scene file and its script) | |

Why rename `scene.load`: `scene.load("Menu")` and `load.scene("Menu")` look almost the same but did
different things. One clear name per action: `preload` (prepare) and `switch` (go).

Decided (E7): leaving a scene **ends** it (objects destroyed, waiting code stopped); coming back
starts it fresh. `scene.preload` only prepares. Data that must survive goes into globals (§15.4) or
saves.

### 15.3 Example

```
func pressed("PlayButton")
    scene.preload("Level1")     # optional
    scene.switch("Level1")
end
```

### 15.4 Global variables

```
global score = 0
global const MAX_LEVEL = 10
global lives: int = 3

if score == 0 then ...            # bare name: the global (if no local has that name)
if global.score == 0 then ...     # always the global, even if a local "score" exists
global.score += 10
```

Semantics (this is a language change, §20 L10):

- `global` declarations are allowed at the top level of any file. The global is visible in **every
  file** of the project without `import`.
- A global lives for the whole game run: it **survives scene switches** (that is its purpose:
  passing data between scenes). `game.restart()` resets all globals.
- The value after `=` is used **only the first time** the declaration runs. A scene script that
  declares `global score = 0` and is started again does not reset `score`. Assign normally to reset
  it (`score = 0`).
- The same global may be declared in several files if the declarations agree (same `const` and the
  same lock type); otherwise it is a compile error.
- `global.x` reads or writes the global `x` explicitly; it is a compile error if no file declares
  `x`.
- Name order: a local, a class member or a file-level variable with the same name hides the global
  (§2.3); `global.x` always reaches it.
- Type locks and `const` work as for normal variables (`murkapl.md` §4.3, §5).

[syntax and VM M4.5, survival across scenes M5]

---

## 16. Complete examples

Your two-button game (`main.murka`), with the decided `move` (E6):

```
class Player
    self.texture = load.texture("sprites/player.jpg")
    self.type = dynamic
end

create.class.Player("Player", 300, 300)
create.shape.Square("InLeft", -300, -100, 100, 100)
create.Square("InRight", -150, -100, 100, 100)

func hold("InLeft")
    Player.move(-5, 0)             # your: move.Player.x -= 5 (stops at walls)
end

func hold("InRight")
    Player.move(5, 0)
end
```

A tapping cube that fades and jumps:

```
class Cube
    var taps = 0
    texture = load.texture("cube.png")
    size = 200, 200
    self.type = dynamic

    func pressed()
        taps += 1
        alpha.smooth = 50, 0.3
        if isGrounded then
            jump(500)
        end
    end

    func collision("Spikes")
        destroy.object(self)
    end
end

create.class.Cube("Cube", 0, 0)
create.Square("Floor", 0, -500, 720, 40).type = static

func draw()
    draw.fixed = true
    draw.rect(-340, 620, Cube.taps * 10, 20, RGB(0, 255, 0))
end

while true do
    wait(2)
    print(f"taps: {Cube.taps}")
end
```

---

## 17. Frame loop with the new events (update of `ARCHITECTURE.md` §6.3)

```
1. INPUT    touch events → pressed / released handlers, input(event)
2. PHYSICS  per fixed step: hold handlers, physicsUpdate(dt), Box2D step,
            collision handlers
3. ANIMATE  animations, smooth changes, wake up waiting code (wait)
4. UPDATE   update(dt): scene script first, then objects in tree order
5. FLUSH    destroy objects, switch scene, write saves
6. GC
7. DRAW     objects (each followed by its draw() output), the scene's draw() output,
            fixed objects, fixed drawings
```

`game.paused` skips steps 2–4 except `hold`; `game.timeScale` scales the `dt` of steps 2–4.

Objects with a physics body are **drawn** between their positions of the last two physics
steps (render interpolation, `ARCHITECTURE.md` §8.3), so they move evenly even when a frame
has no step or two. Scripts always read the real values (`Ball.x` is where physics put it,
up to one step ahead of the picture); setting `x`, `y` or `rotation` puts the object there at
once (no sliding). `camera.follow` follows where the object is drawn, so `camera.x`/`y`
can differ from the object's real position by up to one step.

---

## 18. Mapping summary for the class registry [M5]

| Registry class | Parent | Created by |
|----------------|--------|-----------|
| `Node` | — | scene roots (not visible to users in v1) |
| `GameObject` | `Node` | `create.Square`, `create.Circle`, `create.class.X`, editor |
| `Text` | `GameObject` | `create.Text`, editor |
| `Camera` | `Node` | automatic, `camera` module |
| value types: `Texture`, `Font`, `Color`, `Sound`, `Animation` | — | `load.*`, `RGB`, `RGBA`, `create.Animation` |
| engine modules: `create`, `destroy`, `find`, `load`, `save`, `scene`, `camera`, `draw`, `audio`, `touch`, `screen`, `device`, `hardware`, `game` | — | singleton native objects in the prelude |

Each property in the registry has: name, value type, default, range (for compile-time checks and
clamping), "can be smooth" flag, "saved in `.mscn`" flag (`xy` is not saved; `x` and `y` are). The
`.mscn` loader, the editor inspector and the compiler (optional `self`, range checks) all use it.

---

## 19. Requirements for the native interface (M4)

The API needs these mechanisms in `murka-lang`'s native interface (`murkapl.md` §24). They are
generic (no engine names in the VM):

1. **Engine modules as singleton native objects** with properties (getter and setter), methods and
   constants, so `game.paused = true` and `camera.zoom = 2` work like object properties.
2. **Dynamic member hook**: a native object can answer member names that are not in its descriptor
   (`create.Player` → a constructor for the user class `Player`; `create.class` → an object whose
   members are class names; `audio.Jump` → the sound named `Jump`).
3. **Call hook**: a native object can be callable and still have members
   (`Player.isTouching("a")` and `Player.isTouching.class("A")`).
4. **Index hook**: `touch[0]`.
5. **Parts**: a native object that refers to (owner handle, part id), for `obj.texture`,
   `obj.color`, `obj.animation`, `camera.limit`.
6. **Host name hook**: `GetHostName(symbol)` asks the host for the value of a known object or sound
   name at run time (§2).
7. **Ownership of objects outside the scene**: `Player()` creates a node that is not in the scene;
   when its VM object is collected, the engine must free the node (a finalizer callback from the
   GC sweep to the host).
8. **Compile-time host information** (`CompileEnv`): native class descriptors (members for optional
   `self`, ranges), the host's default base class for classes without `extends`, the event names
   for handlers, the "name-defining calls" (`create.*` first argument, `load.audio` first argument)
   from which the project index collects known names, and the extra known names from `.mscn` files.

---

## 20. Language changes required by this API

None of these changes the implemented language for code that compiles today, except where marked
**(behavior change)**.

| # | Change | Needed for | Milestone |
|---|--------|-----------|-----------|
| L1 | **Project index**: before compiling, read all files of the project (parse only) to know every class (name, file, parent, fields, methods), every `global`, and every known object/sound name. `murka check`, the editor and the game use it. | §2, §3, §15.4 | M4.5 |
| L2 | **Known host names**: an unresolved bare name that is a known object/sound name compiles to a run-time host lookup; class-vs-object rule (§2.3); object-vs-sound rule with a warning (§2.4). | `Player.jump(500)`, `Music.stop` | M4.5 |
| L3 | **Optional `self`** in methods: members (fields, methods, constants, engine properties/methods) resolve to `self.<name>`; built-in names are never hidden; assigning to a built-in name in a method is an error. **(behavior change: inside a method, `hp = 5` where `hp` is a field now sets the field instead of making a local.)** | answer 3 | M4.5 |
| L4 | **Default base class**: the host may give a default parent for classes without `extends` (`GameObject` in games; none in `murka script`). | §3.1 | M4.5 |
| L5 | **Class-body property lines**: `self.p = v` and `p = v` (when `p` is an inherited or engine member) set per-instance defaults; other statements in a class body are an error. | §3.2 | M4.5 |
| L6 | **One target, several values makes a list**: `size = 100, 500` → `[100, 500]` (was a compile error). | §4.1 | M4.5 |
| L7 | **Smooth changes**: `obj.p.smooth = values..., seconds` → AST `Tween` → call of a host built-in. | §8 | M4.5 (engine side M12) |
| L8 | **Event handlers**: `func name("A", ...)`, `func name.class("A", ...)`, hidden `event` parameter, handler tables in module and class protos; engine callback names extended (`pressed`, `hold`, `released`, `collision`). | §7 | M4.5 (engine side M5/M8/M10) |
| L9 | **Keywords as member names after `.`**: `create.class`, `find.class`, `destroy.class`, `isTouching.class` (today `expect_ident` rejects `class` after `.`). | §6 | M4.5 |
| L10 | **`global`**: declarations (`global x = 0`, `global const`, `global x: int`), `global.x` access, a VM-wide globals table that the host can keep across scenes and reset. `global` is already reserved. | §15.4 | M4.5 |
| L11 | **`static` is no longer reserved** (it is a physics body type). Static methods, if ever needed, get another syntax. | §10.1 | M4.5 |
| L12 | **Actions without arguments need no `()`** (E4): an expression statement that is only a member access (`Music.pause`, `camera.reset`, `Player.animation.stop`, `self.reset`, `super.ready`) is a call with no arguments. A statement that is only a bare name is a call too when the name is a function or method (`jump` inside a class ≡ `self.jump()`; a local or file-level function `restart` ≡ `restart()`; `wait` ≡ `wait()`). Anywhere else (`f = Music.pause`, an argument) the expression is the method itself, unchanged. Errors: a statement whose value is not callable (`Player.isGrounded`, a known object name alone) says "this line does nothing: 'Player.isGrounded' is a value, not an action" (at compile time when the compiler knows it is a property or field, otherwise at run time); a class name alone is a compile error ("write create.class.Player(...)"). Applies to all methods, engine and user. The parser emits an ordinary `Call` with no arguments (flagged `implicit` for diagnostics), so the compiler, the VM and visual scripts are unaffected. Also a hint for `wait 2 then`: "write wait(2)". Former compile errors only. | §6, §12, §13 | M4.5 |
| L13 | **camelCase everywhere** (E5), including the language core. Renames (complete list of core names with an underscore): callback `physics_update` → `physicsUpdate` (`vm::CALLBACK_NAMES`); `to_string` → `toString` (used by `str()`, `print`, f-strings); list `remove_at` → `removeAt`, `index_of` → `indexOf`; string `starts_with` → `startsWith`, `ends_with` → `endsWith`. All other core names are single words and stay. No aliases: the old names give "no method 'starts_with' (did you mean 'startsWith'?)". Future core and engine names are camelCase; modules and body-type constants are lowercase. User identifiers may still use any style; examples and tests switch to camelCase. **(behavior change)** | E5 | M4.5 |
| L14 | **Fibers and `wait`**: one fiber per engine entry, suspending natives, host API to start/resume/cancel fibers, per-resume timeout, `wait` in `murka script`. | §9 | M4.6 |
| L15 | **Range diagnostics**: a literal out of a registry property's range is a compile error (`alpha = 150`). | §4.3 | M5 (needs the registry) |
| L16 | **Callbacks never hide built-ins**: a `func` whose name is both a host callback and a built-in (`draw`, `input`) is registered as a callback and does not hide the built-in, at file top level as well as in classes (in classes L3 already ensures this). So `draw.rect(...)` inside `func draw()` is the module. Without a host (`murka script`) nothing changes. | §6.6, §7.2 | M4.5 |

Not needed (decided against): `#` color literals, a `wait ... then ... end` block, a `$Name` syntax
for objects, Vec2 types in the user API (pairs are lists), `draw.clear()`.

---

## 21. Small fixes to your examples (no decision needed)

- Paths and file names are texts: `load.texture("path/file.png")`, `"cat1.png"`.
- `if ... then` always needs `then` (`if Player.isTouching.class("Platform") then`).
- Case matters: `NameText` and `nameText` are different names; `Kinematic` → `kinematic`.
- `#32a836` → `"#32a836"` (`#` starts a comment). If you prefer, `0x32a836` could also be accepted;
  quotes are recommended because `.mscn` files already write colors that way.
- `Name.Obj.body.rounding` → `NameObj.body.rounding`; `animtion` → `animation`; `humber` → `number`.
- Alpha "more than 100 or more than 0" is read as "more than 100 or less than 0".
- `name.xy = 0.5, 0.10` is pixels (E1).
- The comment "`size = 100, 500` — 100 by y and 500 by x" was a slip: pairs are always x, then y
  (E1).

---

## 22. Decisions by the user (2026-11)

The user answered the questions of draft v0.1. These decisions are final for v1; the sections above
follow them.

| Id | Topic | Decision | Where |
|----|-------|----------|-------|
| E1 | Coordinates | (0, 0) is the **center** of the screen, **y grows up**, units are game pixels (`xy = 0.5, 0.10` are pixels). Pairs are **always x, then y** (`size = 100, 500` is width 100, height 500). Angles in degrees, **positive = clockwise**. | §1.4, §4.1 |
| E2 | Names | Several objects **may share a name** (tag-like: the bare name means the oldest, handlers react to each). A sound and an object **may** have the same name: `audio.Jump` always means the sound; a bare `Jump` means the sound only when no object of that name is known; when both exist, the bare name means the object and the compiler warns, suggesting `audio.Jump`. | §2.2, §2.4 |
| E3 | Classes | **Every class is a game object** (default base `GameObject`). Confirmed: inside a class, `x = 5` sets the field / moves the object; `var x = 5` makes a local. | §3 |
| E4 | Parentheses | Actions **without arguments need no `()`**: `Music.pause`, `camera.reset`, `camera.stop`, `Player.animation.stop`; `()` still works. `()` is required only with arguments (`wait(2)`, `create.Square(...)`). A member access (or a function/method name) that stands alone as a statement is a call; elsewhere `Music.pause` is the method as a value. Applies to all methods. | §20 L12 |
| E5 | Naming style | **camelCase everywhere**, including the language core (`physicsUpdate`, `toString`, `startsWith`, ...). Modules lowercase (`game.paused`, `touch[0].x`), body types lowercase (`kinematic`). | §20 L13 |
| E6 | Moving and rotating | `Player.move(-5, 0)` (inside a class `move(-5, 0)`) moves **with collisions**; assigning `x`/`y` teleports. No `move.`/`rotate.` prefixes. Rotation property: **`rotation`**. | §5.1, §10.4 |
| E7 | Scenes | Scenes are created **in the editor**. Leaving a scene ends it; coming back restarts it. `scene.preload` only prepares. No `create.Scene`, no `load.scene`. | §15 |
| E8 | Drawing | **Per frame**: drawings live one frame and are made in `func draw()`. `draw.clear()` is removed (nothing to clear). `draw.fixed` for screen-space drawing. | §6.6 |
| E9 | `save.all()` | Saves every `global` variable under its own name. | §14 |
| E10 | Physics | v1 automatic collision shape: a **rectangle** with the object's (= by default the texture's) width and height; circles for `create.Circle` objects; explicit `body.shape` options as proposed. Exact texture outline right after v1. Gravity, alpha and volume are **percentages** (gravity 100 = normal, 300 = 3×, 0 = none). | §10 |
| E11 | New names | All accepted: `.text` (instead of `.edit`), `device.osVersion`, `obj.fixed`, `draw.fixed`, `touch.count`, `body.shape`, `body.canRotate`, `event` / `event.other`, `load.data(name, default)`, `RGB()` / `RGBA()`, `animation.name`, multitouch **on** by default. | throughout |

**Decisions of M16** (user answers 2026-12-17/18, `docs/m16.md` §9; the numbers are the question
numbers):

| Id | Topic | Decision | Where |
|----|-------|----------|-------|
| 110b, 116a | Calls without parentheses | Any call that is a whole line may skip the parentheses, also with several values: `wait 2`, `jump 500`, `Player.jump 500`, `move 5, 0`, `create.Square "Кот", 0, 0, 100, 100`. Inside an expression parentheses stay required. Extends E4. | §9, `murkapl.md` §6.2 |
| 117a | Units in `wait` | `wait 500 ms`, `wait 2 s`, `wait 1 m` (only without parentheses); `wait 2` = seconds. | §9 |
| 111a | Shape words | `body.shape = box` without quotes; quotes keep working. | §10.2 |
| 112a | Unicode names | Letters of any language in every name: objects, variables, functions, classes (`Кот.x = 100`). | §2.1, `murkapl.md` §2.2 |
| 113a | Events without `func` | `pressed("Jump") ... end` etc.; the `func` form keeps working. | §7.1 |
| 114a, 118b, 119a | `every` | `every N unit do ... end` with `ms`, `s`, `m`, `h` (no unit = seconds); only at the top level, in a class body and in `ready()`; `break` stops it; it stops with the scene or its object. | §9 |
| 115a | Groups | `create.Group("Menu", ...)`, `Menu.visible = false`; on a name clash the bare name means the object and `group.Shop` the group (warning). | §5.5, §6 |
| 120a, 121a | Cyrillic scene and file names | Allowed (`scene.switch("Уровень1")`, `"картинки/миска.png"`); old CP866 zips without the UTF-8 flag get a clear message, no guessing. | §22.18 |

---

## 22.1 Implementation notes (M5 part B)

Choices made while connecting MurkaPL to the headless engine, where this document left a gap
(the simplest option consistent with the sections above):

- **Objects placed in the editor and class bodies.** A `.mscn` node with a script gets the
  class body lines and `init()` first, then the values placed in the scene win again: every
  property the scene sets to something other than the registry default is restored (a value
  equal to the default counts as not set), then the `fields` block is applied, then `ready()`.
- **`ready()` of objects made by `create.class.X`** (decided by the user) runs on its own fiber,
  owned by the object, **inside the `create` call** until it ends or first waits: the line after
  `create` sees everything `ready()` did before its first `wait`, and the rest continues later on
  the game clock. Destroying the object stops it. An error before the first `wait` is an error
  of the `create` call. Objects placed in a scene run `ready()` on their own fibers the same way.
- **Scene script `ready()`** runs once: right after the top-level code finishes, or at its first
  `wait` when `func ready()` is defined by then; if the top-level code waits before the `func
  ready()` line has run, `ready()` runs when the top-level code finishes.
- **`create.Square` with a project class `Square`** (also `Circle`, `Text`) is a compile error:
  `'Square' is both a shape and your class: write create.shape.Square(...) or
  create.class.Square(...)`. The same check runs at run time for cases the compiler cannot see.
  `create.Player(...)` (a project class name after `create.`) works like
  `create.class.Player(...)`.
- **Range checks (L15)** also cover number literals in `RGB(...)`/`RGBA(...)` (channels 0–255,
  the 4th value of `RGBA` 0–100, also inside other calls: `draw.rect(..., RGB(300, 0, 0))` is an
  error) and the targets of a smooth change (`A.alpha.smooth = 200, 1`; not the seconds).
- **Beginner hints.** `round(x)` without `math.` (any member of `math`) is "undefined name
  'round' (did you mean math.round?)". A handler for an object name nothing in the project
  defines (no `.mscn` node, no creating call with that name in quotes) is a compile **warning**
  "no object named 'PlayButon' is known; check the name (names are case-sensitive)", with the
  closest known name (at most 2 edits) as "did you mean"; names made at run time
  (`f"Enemy{i}"`) are not known, so their handlers get the warning too. `A.texture.scale = 2`
  on an object without a texture says "object 'A' has no texture: set A.texture =
  load.texture(...) first".
- **`print(obj)`** shows `<GameObject "A">`, `<Text "Score">` or `<Player "Hero">` (the class and
  the name; `(destroyed)` after destroy); `print(color)` shows `RGB(255, 0, 0)`, or
  `RGBA(255, 0, 0, 50)` when the alpha is not 100. f-strings and `str()` use the same text;
  inside lists and maps objects keep the short form (`[<GameObject>]`).
- **A missing scene script** stops the game when the scene starts with the message of
  `murka check`: `project.mproj: the script 'main.murka' of scene 'Main' does not exist`.
- **`destroy.object("Name")`** with no such object is the same error as a bare unknown name;
  destroying an already destroyed object (by value) does nothing.
- **`obj.texture`** is `nil` when the object has no texture, otherwise a part with `scale` and
  `rounding`. Colors read as parts (`obj.color.r`); `RGB()`/`RGBA()` make color values whose
  channels can be read and set.
- **`draw()` must not change the game**: engine setters, `create`, `destroy`, `scene.switch`,
  `save.*` and smooth changes raise an error inside `draw()`; script fields are not checked.
- **Smooth changes** use smoothstep easing; a field holding a whole number changes in whole
  steps; `color.smooth = r, g, b, seconds` keeps the alpha; a time of 0 sets the value at once.
- **Saves** are kept in `<save_dir>/save.msav`; `murka run --headless` keeps them in memory
  unless `--save-dir` is given.
- **Tests inject presses by object name** (`Game::press`, `release`, `tap`; kept after M8,
  which added real touches): `pressed`/`released` run in the input phase, `hold` once per
  physics step while pressed; `event.touch` is `nil`; no hit testing. Handlers run for the
  oldest object of the name.
- **Stubs**: `jump`, `isTouching`, `isGrounded` (M10), `load.audio`/`audio` (M11, in since
  M11, §22.7), `device`/`hardware` (M7) and `create.Animation`/`obj.animation` (in since M12,
  §22.8) raise "... not
  available yet (Mx)" (`camera.follow` works since M6); `move(dx, dy)` moves without
  collisions until M10; the `camera` module works on the scene's first `Camera` node (one is
  added when a script sets something). (Physics is in since M10, §22.6.)

## 22.2 Implementation notes (M6)

Choices made for drawing, the camera and the screen, where this document left a gap:

- **Default size of a textured object** is the picture's size in pixels (`obj.size` reads it
  as long as no size is set; `obj.size = nil` goes back to it); without a texture 100×100.
  `create.Square(...)` sets an explicit size, so a square that gets a texture keeps its size.
- **Pictures are decoded by `load.texture`**: a file that is not a PNG/JPEG, is broken, or is
  larger than 16384 px on a side or 50 million pixels in all is an error of that line
  (`cannot read the picture 'x.png': ...`). Bigger than 2048 px is fine: a picture keeps its own size
  in the game; if the device's GPU cannot hold it, it is shrunk automatically when it goes to the GPU
  (the object keeps the same size on screen, only less sharp). A
  broken picture of an object placed in a scene stops the scene like a missing file.
- **Rounding** (`rounding`, `texture.rounding`) is in the object's own pixels, so it grows with
  `scale`; a value of half the smaller side or more gives a circle (or an oval).
- **`texture.scale`** draws the picture that many times larger around the object's center; it
  is not cut at the object's edges (the object's size and body stay the same).
- **Camera**: `camera.offset` applies while following; `camera.smooth = s` makes the camera
  cover 95% of the way to the target in `s` seconds (independent of the frame rate);
  `camera.x`/`camera.y` (also `.smooth`), `camera.stop` and `camera.reset` end following; a
  destroyed target ends it too (the camera stays where it was). `camera.limit.*` holds for the
  drawn view in every case; while following, the camera itself stops at the limit; when the
  limits are closer together than the screen, the view is centered between them. Limits use
  the visible area, so they depend on `zoom` and the screen's shape.
- **`screen.width` / `screen.height`** are the visible game area: the design size with `keep`
  and `stretch`, and larger along the longer axis with `expand` when the window or phone has
  another shape. `screen.dpi` is 160 on desktop; on Android it is the device's physical
  density (M7).
- **`device` / `hardware`** (M7): read-only texts, `hardware.ram` an integer (MB). On desktop
  `device.os` is `"Linux"`, `osVersion` the kernel release, `model`/`manufacturer` from DMI,
  `hardware.cpu` the first `model name` of `/proc/cpuinfo`; unknown values are `""` (`ram` 0).
  `hardware.gpu` is `GL_RENDERER` once the GL context exists (empty in headless runs).
- **Order and spaces** are as in §5.1 and §6.6; `fixed` objects and `draw.fixed` drawings use
  the coordinates of an unmoved camera at zoom 1.

## 22.3 Implementation notes (M8)

Choices made for touches and keys, where this document left a gap (open questions for the user
are marked **open**):

- **Coordinates.** `touch.x`/`touch.y`, `touch[i].x`/`.y`, `event.touch.x`/`.y` and `event.x`/
  `.y` are world coordinates (through the camera and `camera.zoom`), so `Player.x = touch.x`
  works with a moving camera. The engine maps the finger with the camera of the frame the
  player saw. `fixed` objects are hit in screen coordinates (an unmoved camera at zoom 1).
  **Open:** a way to read the screen position (`touch.screenX`?) for `fixed` interfaces under a
  moving camera.
- **No finger down.** `touch.pressed` `false`, `touch.count` 0, `touch.id` `nil`, `touch.x`/
  `touch.y` the last position of the first finger (0, 0 before any touch), `touch[i]` `nil`.
  `touch[i]` needs a whole number (`touch["a"]` is an error); a negative or too large index
  is `nil`. `touch[i]` and `event.touch` are snapshots with `x`, `y`, `id`.
- **Ids.** `id` is the platform's pointer id (Android's, 0 for the desktop mouse); it stays the
  same while the finger is down and may be reused by a later finger.
- **What a finger presses.** On touch down, the topmost object under the finger that has a
  press handler (`pressed`, `hold` or `released`, for its name or in its class) is pressed;
  objects without one let the touch through. Topmost = the drawing order reversed: `fixed`
  objects first, newer above older, children above their parent. An object is under the
  finger when the finger is inside its shape as drawn: its size times `scale`, turned by
  `rotation` (also of its parents), rounded corners (`rounding`; for pictures the larger of
  `rounding` and `texture.rounding`), a circle for `create.Circle` objects without a
  texture. `texture.scale` does not grow the area (it does not grow the object either).
  `alpha` does not matter: an invisible object still takes touches (a hidden touch zone).
  Objects that draw nothing (a class object without texture or shape) use their size
  (100×100 by default). `Text` objects use their measured text box (§22.5).
- **Hold and release (as §7.1 says).** `hold` runs once per physics step while the finger is on
  the object; `released` runs when the finger lifts **or is no longer on the object** (it slid
  off, or the object moved away from under it, checked every frame), and then the finger
  presses nothing more until it lifts and goes down again. So a drag that is faster than the
  object follows releases it. **Open:** keep the object until the finger lifts instead (most
  engines do this for drags)?
- **Several fingers.** Each finger presses on its own (`pressed` once per finger). Two
  fingers on one object run its `hold` once per step, not twice. `game.multitouch = false`:
  a finger that goes down while another is down is ignored until it lifts (also its lift);
  switching multitouch off while fingers are down lifts all but the first.
- **Shared names.** The pressed object is `event.object`; handlers for its name run for it
  alone, so each object of a shared name reacts for itself.
- **Pause and scenes.** Touch handlers and `input(event)` run while `game.paused` (§6.11), and
  `hold` keeps running every step. A scene switch lets go of every object; a finger still
  down presses nothing in the new scene until it lifts.
- **Quick taps.** All events of a frame are processed before any handler runs, so inside
  `pressed` for a quick tap `touch.*` reflects the **end** of the frame (the finger may
  already be lifted: `touch.pressed` is `false`). Use `event.touch` (or `event.x`/`event.y`)
  for the press point.
- **`game.timeScale = 0`** gives no `hold` (the physics steps have no time), unlike
  `game.paused`, where `hold` keeps running.
- **Letterbox bars.** With `stretch: "keep"` a new touch that lands in a bar (outside the game
  screen) is ignored entirely: it presses nothing and reaches no `touch.*` or `input(event)`.
  A finger that went down on the screen keeps tracking when it slides onto a bar.
- **Input flood.** A host that queues more than 4096 events without a frame never loses a
  down, up or cancel; moves of one finger are merged (the latest wins).
- **Cancel.** When the system takes the gesture (Android `ACTION_CANCEL`) every finger lifts:
  `released` and `input(event)` with `event.type == "up"`.
- **`input(event)`** runs for every event, the scene script first, then objects in tree order,
  after the `pressed`/`released` handlers of the same event. `event.type` is `"down"`,
  `"move"`, `"up"` or `"key"`; `event.x`, `event.y`, `event.id`, `event.touch` for touches;
  `event.key` for keys; `event.object` is `nil`. `wait` is an error there.
- **Keys.** Key presses only (no key-up, no repeats): `"back"`, `"left"`, `"right"`, `"up"`,
  `"down"`, `"space"`, `"enter"`, `"a"`–`"z"`, `"0"`–`"9"`. Desktop: Backspace is Back, Esc
  still closes the window. Android: hardware keyboards and gamepads (D-pad, letters, digits,
  space, enter); volume and the system keys stay with the system.
- **Back** (user's decision): Back **never closes the game by default**. If the game defines a
  top-level `func back() ... end` (in the scene script or in any imported file; every such
  function runs, imported files in path order; classes cannot define it), Back calls it; to
  quit write `func back() game.exit end`. `back` takes no name and no parameters: `func
  back("A")` is the compile error "back() takes no name: write func back()", `func
  back(event)` is "back() takes no arguments: write func back()". `input(event)` still gets
  the key event (`event.key == "back"`) first, for information; reading `event.key` changes
  nothing. `back()` runs on a fiber, so `wait` works inside it. Exception: when no game runs
  (not started, or stopped by an error) Back closes the activity, so the user is never stuck;
  the app stays leavable through Home and recents. Desktop: Backspace is Back, Esc quits the
  window (developer convenience).
- **Safe area.** Not available to scripts yet (no API in this document); the game is drawn over
  the whole screen, cutouts included. **Open:** `screen.safeArea` or similar.
- **Tests and `murka run --input FILE`** (`ARCHITECTURE.md` §14) inject fingers in screen
  coordinates; `Game::press`/`tap` by name still work.

## 22.4 Implementation notes (M8.5: errors show usage)

- **Errors show how to write it.** Every engine module, module function, object property and
  method and handler event is documented in `murka-core` `script/docs.rs` (usage, a short
  description, one example, optional notes and aliases); errors print a `usage:` line (or the
  module's main members), an `example:` and notes (`murkapl.md` §22.1):

  ```
  main.murka:17:1: error: create.Text() takes 6 arguments but 8 were given
    usage: create.Text(name, x, y, scale, color, text)
    example: create.Text("Score", 0, 300, 1, RGB(255, 255, 255), "Score: 0")
    note: a color is one value: RGB(255, 255, 255), RGBA(255, 0, 0, 50) or "#ffffff"
  ```
- Wrong arguments name the argument: "argument 5 (color) of create.Text() must be a color, got
  int"; unknown properties suggest the right one also for common other words ("GameObject has no
  property 'opacity' (did you mean 'alpha'?)").
- Argument counts of engine module functions, unknown members of the modules whose members are
  all known (`camera`, `game`, `draw`, ...) and calls of a module (`create("A")`) are compile
  errors, so `murka check` finds them.
- **`xy.smooth = x, y, seconds`** works (§8): it runs as two smooth changes of `x` and `y`, so a
  later `x.smooth` replaces only the x part. `camera.offset.smooth = x, y, seconds` and
  `size.smooth = w, h, seconds` already worked; their number literals are range-checked (L15).
- **`color.smooth`** takes a color value as the target, like `color =` does:
  `A.color.smooth = RGB(255, 0, 0), 0.5`, `A.color.smooth = "#ff0000", 1`, or 3 or 4 numbers
  (`255, 0, 0, 0.5` keeps the alpha). A property that cannot change smoothly says so before
  its values are looked at ("'name' cannot change smoothly", with the list of those that
  can); a wrong new value or time names the property and shows the usage.
- **Out-of-range values at run time** (§4.3): with `GameConfig::stop_on_error` (the editor,
  `murka run`, `murka run --headless` without `--continue-on-error`) a script that sets a ranged
  property (`alpha`, `size`, `rounding`, `color` and its channels, `RGB()`/`RGBA()`, the
  targets of a smooth change, `game.timeScale`, `camera.zoom`, ...) out of its range gets a
  run-time error with the usage; an exported game (continue on error) clamps silently.
  Values written by the engine itself (smooth changes in progress, `.mscn` files) are
  always clamped.
- **More usage hints**: wrong values of `camera.*` and `game.*` properties ("camera.zoom needs
  a number, found string" + usage), `A.color = "red"` (the forms a color can have; colors
  have no names), pairs ("'xy' needs two numbers, got 3 values", never "found list" for
  `A.xy = 1, 2, 3`), `create.class("P", 0, 0)` ("create.class is not a function: the class
  name goes after the dot", example `create.class.P("P", 0, 0)`). The internal helper
  classes are named as scripts write them (`create.shape has no method 'Triangle'`, with
  its members); an unknown member of a class with up to 3 documented members lists them.
- **Engine callbacks with wrong parameters** are compile errors with the right header
  (`murkapl.md` §22.1); `back()` keeps its handler check.
- **Why something is nil**: `find.object("Nope").x = 5` → "find.object found no object named
  'Nope', so it gave nil ..."; `touch[0].x` without a finger → "touch[0] is nil: no finger is
  down; check touch.count first"; `event.touch.x` in a key event → "event.touch is nil: this
  event (a 'key' event) has no finger ...".
- **Docs**: `math.min`/`math.max` take several numbers or one list (`math.max(scores)`);
  `draw.*` examples are shown inside `func draw()`; the `Camera.*` examples use the `camera`
  module (a `Camera` object only exists in a scene file).

## 22.5 Implementation notes (M9: text)

Choices made for text, where this document left a gap (the minimal option):

- **Size.** `scale` 1 is a font size of 32 game pixels (pixels per em, as in CSS `font-size`).
  A text's `size` is its measured box at scale 1: the width of the longest line and the height
  from the first line's ascent to the last line's descent (Noto Sans: one line at scale 1 is
  about 44 pixels high). The drawn box is `size` times `scale`, like every object. Setting
  `size` explicitly (`Score.size = 300, 60`) changes only the box that touches use; the text
  is drawn as it is, centered on the object. `Score.size = nil` goes back to the measured box.
- **Lines.** `\n` in the text starts a new line (`"\r\n"` works too); there is no automatic
  wrapping and no alignment setting (nothing in this document defines them). Lines are
  **centered** in the box, because the object's `x`, `y` is the center of the box. A tab is
  as wide as 4 spaces. Characters the font does not have are drawn as the font's "missing"
  box. No shaping: Latin, Cyrillic and Greek work; Arabic or Indic scripts and color emoji do
  not (`ARCHITECTURE.md` §7.4).
- **Hit testing** uses the measured box (times `scale`, turned by `rotation`), without
  rounding. Touches do not look at the letters' shapes.
- **Fonts.** `load.font("fonts/pixel.ttf")` reads the file at once: a missing file, a file
  that is not a TTF/OTF font (a WOFF web font, a picture renamed to `.ttf`) or a broken font is
  an error of that line, with the usage. A `.mscn` font that cannot be loaded stops the scene
  like a missing picture (a warning in the editor, where the default font is used instead).
  `obj.font = nil` goes back to Noto Sans.
- **Values that are not texts** (user decision, M9). `Score.text = score` and the 6th argument
  of `create.Text` take any value but `nil` and show what `print` / `str()` show: `5`, `2.5`,
  `true`, `[1, "a"]`, `{"hp": 1}`, `<Text "Score">`, or what an object's `toString()` returns.
  `obj.text` then reads that text (a string). `nil` is an error ("write `""` for an empty
  text"). A `.mscn` file stays typed: there `text` is a string in quotes, as the editor
  writes it.
- **Wrong names.** `fontSize`, `font_size`, `textSize`, `textScale`, `letterSize`, ... on a
  text are errors that point to `scale` (1 = 32 px letters); `textColor` / `fontColor` point to
  `color`. `T.size = 20` explains that `size` is the touch box. An unknown property of a text
  lists `color`, `font`, `scale` and `text`.
- **Font values** compare by file, like textures: `load.font(p) == load.font(p)` is true
  (one font per path).
- **`murka check`** reports a string literal path of `load.font("...")` or
  `load.texture("...")` that is not a project file (or has the wrong extension) as an error
  at the call, with the run-time message and hints. Games still report it when the line runs.
- **Kerning** comes from the font (`GPOS` pair kerning, else the old `kern` table).
- **No `draw.text`.** §6.6 defines no text drawing call; texts are `Text` objects.

## 22.6 Implementation notes (M10: physics)

Choices made for physics, where this document left a gap (the simplest beginner-friendly
option):

- **When a body exists.** An object gets its body at the next physics step after `type` is
  set (also from a class body or a scene file), or at once when `move`, `jump`, `isTouching`
  or `isGrounded` is used. `type = nil` removes it. Leaving a scene ends its physics world
  (every scene starts with an empty one); a destroyed object stops colliding at once.
- **Automatic shape** (`body.shape = "auto"`, E10): a rectangle of the object's `size` times
  its `scale` (a `Text` uses its measured box); a circle (diameter: the smaller side) for an
  object whose `shape` is `"Circle"`, also when it has a texture. The corners are rounded by
  the larger of `rounding` and `body.rounding`; half the smaller side or more gives a capsule
  (or a circle for a square). Changing any of these rebuilds the shape at the next step.
  Objects smaller than 2×2 pixels collide as 2×2.
- **Kinematic objects** have no shape with `"auto"` (as §10.1 says): write
  `body.shape = "box"` (or `"circle"`) to make them collide. Box2D lets static and kinematic
  objects touch only dynamic ones, so collision handlers and `isTouching` always involve a
  dynamic object.
- **`body.shape = "texture"`** is a run-time error "... is not available yet (right after
  version 1)" with a note listing `"auto"`, `"box"`, `"circle"`; a scene file with it uses
  `"auto"`. (**Superseded by M14.1:** §10.2 note, `docs/collision-editor.md` §3.1.)
- **`body.shape = nil`** on a dynamic object: it has no collision but still falls (it gets
  a mass of 1 kg), through everything.
- **Material.** Density is Box2D's 1 kg/m² for every body (no API in v1). Friction and
  bounce are `body.friction` (percent, 0–200, default 60 = Box2D's 0.6) and `body.bounce`
  (percent, 0–100, default 0), §10.2. The range of `body.friction` goes to 200 (Box2D friction
  2) because two bodies grip by `sqrt(a * b)`: a grippy 200 on a normal 60 floor is about 110.
  Out of range: a compile error for literals (L15), a run-time error when the run stops on
  errors, the nearest allowed value in exported games and in scene files. `physicsMaterial`,
  `restitution`, `bounciness` (also as `body.restitution`) and `obj.friction`/`obj.bounce`
  are errors that show these properties.
- **Units.** 100 pixels are one Box2D meter (`physics.pixelsPerMeter` in `project.mproj`);
  gravity 100 is 980 pixels/s² down at any `pixelsPerMeter`; `game.gravity` changes wake
  sleeping objects. `obj.gravity` is the body's gravity scale (`obj.gravity / 100`).
- **Teleports.** Setting `x`, `y`, `xy` or `rotation` of a physics object (also through a
  smooth change) puts its body there before the next step; its speed stays (`jump(0)` stops
  a fall). A dynamic object's `rotation` keeps counting whole turns (720 after two), and
  `body.canRotate = false` leaves `rotation` alone.
- **`move(dx, dy)`.** Dynamic and kinematic objects move in the **next physics step**: moves
  add up until then, the speed of the moved axes is set so the body travels that far, and the
  previous speed of those axes comes back after the step (friction may shorten the way a
  little). So `x` read right after `move` is still the old position. Static objects and
  objects without physics move at once, like `x += dx`.
- **`move` never presses into things** (decision of the M10 fixes). Before the step the
  engine casts the body's shape along the whole move of that step and shortens it at the
  first solid surface in the way (half a pixel before it, Box2D's contact distance). Solid
  is a static or kinematic object, or a dynamic one that is itself stuck behind something
  solid along the move (checked through up to three objects in a row); a loose dynamic
  object in the way is pushed. An axis whose move a surface stopped keeps the body's own
  speed for that step instead of getting a speed, so Box2D can let the object slide down a
  wall, round a corner, or be pushed by a lift that comes toward it.
  - Why: setting a speed into a wall every step makes Box2D push back with an unlimited
    force. Friction then holds a player that walks into a wall in the air up (it sticks to
    the wall), and a crate squeezed between the player and a wall is pushed out upward and
    throws the player up. With the cast, `move` never builds up a force against anything,
    whatever `body.friction` is.
  - A dynamic object slides along the surface with the rest of the move, on the axes it was
    asked to move only: `move(5, 0)` into a wall stops sideways (and it falls as usual),
    `move(5, 5)` with `game.gravity = 0` slides along the wall (top-down games).
  - While a dynamic object moves only sideways (`dy` is 0), ground it could stand on (a
    surface no steeper than its `groundCheck.angle`) does not stop it: Box2D lifts it, so it
    still walks up ramps and steps lower than its rounded corners.
  - A kinematic object moves only up to the first solid surface (it does not slide): a shape
    it overlaps at the start does not stop it, so it can move away. While it moves, it pushes
    and carries dynamic objects (a lift), but it stops at one that is stuck (a lift never
    crushes an object against a wall or a ceiling).
  - Trade-off: pushing is all or nothing. A crate is pushed at full speed until it is stuck,
    then the pusher stops at it; a row of more than three loose objects against a wall is
    pushed with an unlimited force again (rare in beginner games). Zero friction at side
    contacts and capping the push force were the other options: the first breaks a user's
    own `body.friction` and lifts carrying the player, the second makes pushing feel heavy
    and still sticks at walls.
- **`jump(speed)`** sets the upward speed in pixels per second and keeps the sideways
  speed. On an object that is not dynamic it is the error "jump works only on dynamic
  objects, and 'X' is not: it is static" (or "it has no physics") with a note to write
  `X.type = dynamic`. It does not check the ground: write `if isGrounded then jump(500) end`.
- **`isTouching(name)`** also takes an object (`isTouching(Enemy)`); `isTouching.class(name)`
  counts subclasses and the engine classes (`"GameObject"`, `"Text"`), and an unknown class is
  the error of `find.class`. Both mean "the shapes touch now" (Box2D contact points); an
  object without a body touches nothing.
- **`isGrounded`** is true when the object touches something whose surface faces up within
  `groundCheck.angle` (a wall does not count), or when its shape cast `groundCheck.distance`
  pixels down hits such a surface. `false` without a body.
- **Collision handlers** run after the step in which two objects start touching (a bounce
  that separates and touches again runs them again). For each new contact, the older object
  first: the two objects' own class handlers (`func collision(other)` / `func collision()`,
  then `func collision("Name")` and `func collision.class("Name")` of their classes, "this
  object touched that one"), then the handlers at the top level of the loaded files in the
  order they are written, then two-name handlers written in classes (`func collision("A",
  "B")` in a class means the same as at the top level and runs once for every object of the
  class, like `func pressed("A")` in a class). A top-level `func collision("Coin")` runs once
  for each object of the pair named `Coin`; `func collision("A", "B")` runs once, with
  `event.object` the `A` and `event.other` the `B` (also when `A` and `B` are the same name).
  In a class, `func collision()` gets the hidden `event` (`event.object` is the object,
  `event.other` the other one); a method with a parameter, `func collision(other)`, gets the
  other object. Handlers run on fibers, so `wait` works in them. An object destroyed in a
  handler is skipped by the following handlers of the same step and collides no more.
- **Pause and slow motion.** `game.paused` stops physics steps (and so collisions);
  `game.timeScale` changes how many fixed steps of 1/60 s a frame has (§17).
- **Children of objects** (from scene files) have their body in world coordinates; what the
  body does is written back into the parent's space.
- **Debug outlines.** `murka run --debug-physics` (and F2 in the window) draws the outline of
  every body over the game in Box2D's colors (static green, kinematic blue, moving pink, sleeping
  bodies gray); there is no script API for it.
- **Habits from other engines.** `Player.velocity`, `addForce`, `applyImpulse`, `rigidbody`,
  `gravityScale`, `fixedRotation`, `isOnFloor`/`is_on_floor` and similar names are errors that
  show the MurkaPL way (`move`, `jump`, `type`, `gravity`, `body.canRotate`, `isGrounded`). A
  function or method named like another engine's callback (`onCollisionEnter`,
  `OnTriggerEnter2D`, `_physics_process`, `FixedUpdate`, `_process`, `Start`, ...) is a
  compile warning "the engine never calls 'onCollisionEnter': write func collision(other)
  ...", and `func onCollisionEnter("A")` is "unknown event 'onCollisionEnter' (this engine's
  event is collision)" with the usage.

## 22.7 Implementation notes (M11: audio)

Choices made for sound, where this document left a gap (the simplest option; to be confirmed
by the user):

- **Volume curve.** `volume` is percent (0–100, E10); the mixer gain is `(volume / 100)²`, so
  equal steps sound like equal steps of loudness (50 ≈ −12 dB, "about half as loud"). Out of
  range: a compile error for literals (L15), a run-time error when the run stops on errors, the
  nearest allowed value in exported games. `volume = 0.5` (a habit from engines where 1 is
  full) is allowed but logs a warning once per game: "volume = 0.5 is 0.5 percent, almost
  silent ... (write 50 for 0.5 of full)".
- **Short or long.** A file of up to 10 seconds is decoded into memory when `load.audio` runs;
  a longer one stays compressed and is streamed while it plays. A missing, wrong-extension or
  broken file is an error of the `load.audio` line (and `murka check` reports a literal path
  that is not a project file, also `audio.play("sounds/hit.ogg")`).
- **Copies.** `audio.play("Jump")` / `Jump.play` start a new copy every time, so quick effects
  overlap. A **streamed** sound (music) starts again from the beginning instead of playing
  twice over itself. `pause`, `resume`, `stop`, `volume` and `volume.smooth` act on every copy
  of the sound (§13); `play` after `pause` starts a new copy (use `resume`).
- **Values.** `load.audio` returns the sound (`var s = load.audio("Jump", "jump.wav")`,
  `s.play`); `print(Jump)` shows `<Sound "Jump">`. Loading a name again with another file
  replaces it; one file loaded under two names is decoded once. `audio.play("hit.ogg")` loads
  the file on first use; that sound has no name.
- **Scenes and pause.** Sounds go on across scene switches (music keeps playing); `game.restart`
  stops every sound and sets every volume back to 100 (loaded sounds stay loaded).
  `game.paused = true` pauses every sound (music and effects keep their positions) and stops
  `volume.smooth` like every other smooth change; `game.paused = false` lets them go on. A
  sound the script paused itself (`Music.pause`) stays paused after the game goes on. A sound
  played while the game is paused (a click in the pause menu) waits and starts when the game
  goes on. When the app goes to the background the sound output stops and goes on where it was
  when the app comes back.
- **Mixer.** At most 32 sounds play at once. A new one then takes the place of the oldest
  short sound that does not repeat (music is never cut off); if there is none, the new one
  does not start.
  Music (streamed sounds) and effects are on separate buses under the master volume
  (`audio.volume`); there is no script API for the two buses and no pan in v1.
- **Wrong names.** `audio.playSound`, `audio.playMusic`, `audio.stop`, `audio.mute`,
  `audio.setVolume`, `load.sound`, `load.music`, a bare `sound.play(...)`, `playSound(...)`,
  `Music.loop`, `Music.setVolume`, `Music.fadeOut`, ... are errors that show the MurkaPL way;
  `audio.X` for a sound that was not loaded says "there is no sound named 'X'" with "did you
  mean" and how to load it. A sound named like one of these words (`load.audio("mute", ...)`)
  is that sound.

## 22.8 Implementation notes (M12: animation, saves, scenes)

Choices made for frame animations, saves and scenes, where this document left a gap (the
simplest option; to be confirmed by the user):

- **`create.Animation(name, frames...)`** takes one or more picture paths (also a list:
  `create.Animation("Run", ["a.png", "b.png"])`). Every picture is decoded at once, so a
  missing or broken file is an error of that line, and `murka check` reports every literal
  frame path that is not a project file. Animations live for the whole game run: scene
  switches and `game.restart` keep them (like loaded sounds); making a name again replaces it.
  `create.Animation` returns `nil`.
- **`obj.animation.play(name, fps = 12, loop = true)`** starts at the first frame and shows
  it at once (the line after `play` sees the new `texture` and, for an object without a
  `size`, the picture's size). `fps` and `loop` are optional: left out, the object keeps its
  `animation.speed` (default 12) and `animation.loop` (default `true`), so
  `Player.animation.speed = 8` before `play("Run")` works. **Playing the animation that
  already plays (or is paused) does not go back to the first frame**: it only takes the new
  speed and loop and goes on, so calling `play` every frame from `update` is fine.
- **`stop`** shows the first frame and `name` becomes `nil`; **`pause`** freezes on the
  current frame (`name` stays); **`resume`** goes on after `pause` only (after `stop`, use
  `play`). A play-once animation (`loop = false`) stays on its last frame and its `name`
  becomes `nil`, so `if Player.animation.name == nil` tells that it ended.
- **`speed`** is frames per second, a finite number, 0 or more (0 freezes it); out of range
  (also NaN and infinity) it is a run-time error in the editor and desktop runs and the
  nearest allowed value in exported games (infinity: the largest speed; also for the `fps` of
  `play`). It can change smoothly (`Player.animation.speed.smooth = 0, 1`).
  Animations follow `game.timeScale` and stop while `game.paused`, like smooth changes.
- **Setting `texture`** stops the animation (`name` is `nil`); the object shows the new
  picture. An animation is not a property: `.mscn` files do not store it and
  `Player.animation = "CatRun"` is an error that shows `Player.animation.play(...)`.
- **Wrong names.** `animation.start`, `animation.fps`, `create.animation`, `load.animation`,
  `Player.play(...)`, `Player.anim`, `save.load`, `save.get`, `load.save`, `scene.next`,
  `scene.restart`, `game.reload`, ... are errors that show the MurkaPL way; a name that is no
  animation says "there is no animation named 'X'" with "did you mean" or how to make one;
  `play("Run", "12")` says to write the number without quotes. A scene name that does not
  exist (`scene.switch("Levle2")`, also `preload` and `unload`) says "did you mean" or lists
  the scenes. `.smooth` on a plain variable (`score.smooth = 5, 1`) or a typo of it
  (`Player.x.smoth`) shows how smooth changes are written.
- **Saves.** `murka run` in a window keeps saves in
  `$XDG_DATA_HOME/murkaengine/saves/<package>/save.msav` (`~/.local/share/...`), as
  `ARCHITECTURE.md` §12 says; `--save-dir` chooses another folder; `--headless` and
  `--screenshot` runs keep saves in memory unless `--save-dir` is given. On Android the
  player keeps them in the app's `filesDir/saves/`. The file is written at the end of every
  frame that changed a value (temporary file, `fsync`, rename), when the app is paused and
  when it closes. A damaged save file is kept: before the first new write it is renamed to
  `save.msav.broken-<n>`, and the warning in the log says so.
- **`scene.preload(name)`** reads the scene's `.mscn` and decodes the pictures and fonts of
  its objects; the objects themselves are made when the scene starts (a scene always starts
  fresh, E7). A scene without a file has nothing to prepare (its script is compiled when the
  game starts). Leaving a scene ends its objects, their animations, smooth changes, waits and
  physics bodies; sounds, globals, loaded animations and preloaded pictures stay.

## 22.9 Implementation notes (M12.1: flipX, visible)

Both are ordinary `GameObject` properties (also of `Text` and of every class), stored in `.mscn`
files like any other (`visible = false`, `flipX = true`; defaults are not written), settable in a
class body (`visible = false`) and inside methods without `self.`. Both are true/false, so they
**cannot change smoothly** (`Btn.visible.smooth = ...` is an error that says so). Choices (to be
confirmed by the user):

- **`flipX`** (default `false`) mirrors the picture left to right around the object's center:
  the drawn quad stays the same (size, rotation, rounding, `texture.scale`), only the picture
  inside is mirrored, so it works with `texture` and with frame animations (each new frame is
  mirrored too; setting `texture` keeps `flipX`). It mirrors **only the object's own picture**:
  children keep their pictures and their places (they are not moved to the other side). Shapes
  (`Square`, `Circle`) look the same mirrored, and **texts ignore it** (mirrored letters are not
  readable). The collision body is not changed (v1 bodies are symmetric boxes and circles).
  (**M14.1, decision 63a:** outlines and `.mcol` collisions are mirrored with the picture;
  `texture.flipX` / `collision.flipX` mirror only one of them, `docs/collision-editor.md` §3.2.)
  There is no `flipY`; `Player.flipY` is an error that shows `flipX`.
- **`visible`** (default `true`), Godot-like: a hidden object is **not drawn, and neither are its
  children** (a child's own `visible` stays `true`; it shows again with its parent). Its
  `draw()` callback does not run. It takes **no taps**: `pressed` / `hold` / `released` (named
  handlers and a class's `func pressed()`) go to what is below it, as if it were not there; a
  finger that holds an object when it is hidden releases it (`released` runs, as when the finger
  slides off). **Physics, collisions, `isTouching`, `isGrounded`, `update`, `physicsUpdate`,
  `wait`, smooth changes and animations go on.** A camera under a hidden object still works.
  `alpha = 0` is different: the object is see-through but still takes taps (a hidden touch zone,
  §22.3).
- **Wrong names.** `visible`/`visibility` no longer point to `alpha`. `obj.hide()` / `obj.show()`
  (also inside a class: `hide()`), `isVisible`, `setVisible`, `setVisibility`, `is_visible` show
  `obj.visible = true / false`; `visibility`, `shown`, `hidden`, ... give "did you mean
  'visible'"; `flip`, `flipped`, `mirror`, `flipH`, ... give "did you mean 'flipX'". A value that is
  not true/false (`visible = 0`) shows the usage `obj.visible = true / false`.
- `engine/examples/catgame` now has one picture per pose (looking right) and turns the cat with
  `flipX`.

## 22.10 Decisions for M14: `create.Picture` (user decision 52a, 2026-12-03)

Added for the visual scene editor (`docs/scene-editor.md`), so a picture is one line of code:

```
create.Picture("Cat", 0, 0, "pictures/cat.png")            # size = the picture's size
create.Picture("Cat", 0, 0, "pictures/cat.png", 128, 96)   # width, height
```

- Makes a `GameObject` with the picture as its `texture` and **no shape** (`shape` is `nil`, so
  `destroy.shape("Square")` does not touch it). Without width/height, `size` is unset, so the
  object has the picture's size (§22.2); with them `size = width, height`. Returns the object,
  like the other `create` calls. Physics `"auto"` shape: the rectangle of its size (E10).
- The 4th argument is a path in quotes (decoded at once, like `load.texture`); a texture value
  (`load.texture("cat.png")`) is accepted too.
- The name is a known name for the compiler (§2.1, project index).
- A project class named `Picture`: the same rule and message as for `Square`/`Circle`/`Text`
  (§22.1; `create.class.Picture(...)` for the class).

**Error hints** (every error shows the usage and its variants; docs entry in
`murka-core/src/script/docs.rs`, covered by the doc coverage test):

```
usage: create.Picture(name, x, y, path)
       create.Picture(name, x, y, path, width, height)
example: create.Picture("Cat", 0, 0, "pictures/cat.png")
```

| Mistake | Message (+ usage/example lines) | Compile time (`murka check`) |
|---------|--------------------------------|------------------------------|
| 3, 5 or 7+ arguments | `create.Picture() takes 4 or 6 arguments but 5 were given` + note `give both width and height, or neither (then the picture's own size is used)` | yes (arity) |
| path not a text | `argument 4 (path) of create.Picture() must be the picture's file in quotes, got int` | literal only |
| file missing | `there is no picture 'cat.png' in the project` + `did you mean 'pictures/cat.png'?` (same file name in another folder, or another case) + note `paths start at the project folder` | yes for a literal path (as `load.texture`, §22.5) |
| not PNG/JPEG, broken, larger than 16384 px on a side or 50 Mpx | the `load.texture` messages (`cannot read the picture 'x.gif': ...`, the formats) | extension only |
| width/height not numbers, or 0 or less | `argument 5 (width) of create.Picture() must be a number above 0, got -10` | literal only |
| `create.Image`, `create.Sprite`, `create.Texture`, `create.picture` | `create has no method 'Image' (did you mean create.Picture?)` (docs aliases) | yes |

Editor-side behaviour around `create.Picture` (a missing picture is drawn as a grey box in the
scene editor's preview; the game itself reports the error above) is in `docs/scene-editor.md`
§15.

## 22.11 Implementation notes (M14.1: collision shapes)

Design: `docs/collision-editor.md` (§3 API, §4 Rust, §16 user decisions 62–68); implementation
deviations are in its "Implementation notes".

- **`body.shape` values:** `"auto"` (default) = the traced outline of the object's picture for
  objects with a picture whose `shape` is not `"Circle"` (62b; fully opaque rectangular pictures
  trace to the same rectangle as before), else a circle (`create.Circle`) or the rounded
  rectangle; kinematic objects get no automatic shape. `"box"` = the rounded rectangle,
  `"circle"`, `"texture"` = always the outline (also kinematic; without a picture a rectangle and
  the warning `Cat has no picture to trace; it uses a rectangle`), `"collision"` = the shapes of
  `obj.collision` (an error without a file). Setting `collision` sets `body.shape =
  "collision"`; a later `body.shape` wins and keeps the file; `collision = nil` while the shape is
  `"collision"` goes back to `"auto"`. In `.mscn`, a `body.shape` line wins over `collision`
  wherever it stands.
- **Mirroring:** picture drawn mirrored = `flipX xor texture.flipX`; a collision file =
  `flipX xor collision.flipX`; an outline follows the drawn picture. Reading a switch gives its
  own value.
- **Outlines** are traced at Detail 50 once per picture and run (warmed at scene start and by
  `scene.preload`). An animated object keeps the outline of the picture its body was built from
  (`texture` set by a script/scene, or an animation's first frame); frames do not rebuild it
  (68a). A picture without opaque pixels, or larger than 4096 px a side, gives the rectangle and
  a console warning once. `rounding` / `body.rounding` do not round an outline or a file (a
  warning once per object; `body.shape = "box"` for a rounded rectangle).
- **Pieces and events:** a file or an outline becomes convex Box2D polygons, circles and
  capsules stretched to the object's size; `func collision(...)` runs once per start of touching
  between two objects, however many pieces touch (touching pairs are counted).
- **Event methods and properties:** `func collision(other)` inside a class (the object's own
  collision event) and the property `collision` share the name. The class method is the event
  handler, called by the engine; `obj.collision`, `collision = ...` in the class body and
  `collision.path` inside methods mean the property. (Language rule: a class method named after
  a host event never clashes with an engine property of the same name.)
- **Errors** (with usage and examples, `murka check` for literal paths): `there is no collision
  file 'cat.mcol' in the project` + did you mean; `load.collision reads .mcol files made in the
  collision editor, not 'cat.png'`; `the collision file 'collisions/cat.mcol' has an error: line
  9: shape 2 (polygon) crosses itself near (12, -30)` + note `open it in the Collision editor to
  fix it`; `'collisions/cat.mcol' was made by a newer MurkaEngine (mcol 2)`; `collision needs a
  value from load.collision: write Cat.collision = load.collision("cat.mcol")`; `a picture is not a
  collision; ...`; `Cat has no collision file; set it first: ...`; `Cat has no collision file, so
  Cat.collision is nil: ...`. Wrong names (`load.collider`, `load.hitbox`, `obj.collider`,
  `obj.hitbox`, `obj.body.collision`, `texture.flipY`, `collision.mirror`, ...) point to the right
  one. `murka check` (and the editor's check) also reports every problem of every `.mcol` file in
  that file.
- **Part properties in a class body** (M14.1 phase 2): a class-body line may set a part of an
  inherited property: `texture.flipX = true`, `texture.scale = 2`, `collision.flipX = true`,
  `body.shape = "box"` (also with `self.`). The head (`texture`, `collision`, `body`) must be a
  property of the class (else: "cannot set 'look.flipX' in the class body: 'look' is not a
  property of class Cat"); the line runs in order with the other class-body lines, so the part's
  owner must be set on a line above (`texture.flipX` with no texture yet: "this object has no
  texture yet: set texture = load.texture(...) on a line above").

## 22.12 Decision 74a: `body.sensor` (2026-12-05)

The user approved a body property for things that are touched but never bumped into (the cat
game's fish knocked the cat aside when it was caught).

- **`body.sensor`** (bool, default `false`), a part property like `body.canRotate`: set it in
  `ready()`, as a class-body line (`body.sensor = true`), from a scene file (`body.sensor = true`
  in a `.mscn` node), in the scene editor (the **Sensor** switch under Collision, written as an
  `Obj.body.sensor = true` line), or at any time; it reads back. Changing it rebuilds the body's
  shapes at the next step (Box2D cannot switch a shape), so an overlap that goes on reports a new
  collision once. It works with every `body.shape` (`"auto"`, `"box"`, `"circle"`, `"texture"`
  outlines, `.mcol` files) and with `flipX`; `body.shape = nil` has nothing to sense.
- **Touches:** every shape of the body is a Box2D sensor. Its overlap events report collisions
  exactly like contacts: once per start of touching between two objects (however many pieces
  overlap), the older object first, `event.other` as usual, for name, class and class-method
  handlers in either order. `isTouching` / `isTouching.class` are true while they overlap, from
  both sides.
- **Never pushes:** no contact response at all, both ways. A **dynamic sensor still falls** (it
  keeps its mass and gravity) and goes through the ground and walls, so remove it there
  (`func collision("Ground", "Fish") destroy.object(event.other) end`). Static and kinematic
  sensors are zones that stay where they are put or are moved.
- **Which pairs report** (the same rule as contacts, §22.6): one of the two bodies must be
  dynamic. A static sensor on the static ground, or a static sensor around a kinematic lift, is
  silent; a static zone reports every dynamic object entering it.
- **Sensors sense sensors:** two overlapping sensors (one of them dynamic) report one collision
  and touch each other. (Box2D v3.2 lets sensors see sensors; both see the other, the engine counts
  the pair once.)
- **`isGrounded` ignores sensors:** standing on, or inside, a sensor is not grounded (a cat is not
  grounded on a fish), and a sensor object is never grounded itself.
- **`move` ignores sensors:** a sensor never stops or slows a walking object, and is never pushed
  by one; a sensor that moves goes through everything.
- **Touch input** (`pressed`, `hold`, `released`) is unchanged: it uses the object's box, not
  its body.
- **Visitors:** every shape the engine makes has Box2D's `enableSensorEvents` on, so every other
  body is seen by sensors without any setting.
- **Errors:** a wrong value (`Fish.body.sensor = 5`) says `'body.sensor' needs true or false,
  found int` with `usage: obj.body.sensor = true / false` and an example; `obj.sensor`,
  `obj.isSensor`, `obj.isTrigger`, `obj.trigger` point to `obj.body.sensor = true`, and
  `body.isSensor` / `body.isTrigger` / `body.trigger` say "did you mean 'sensor'".

## 22.13 Implementation notes (M15.1 part A: `function`, many objects of one name, lowercase kinds)

User answers 75b and 76a (`docs/m15.1.md` §15); `function` = `func` needs no decision.

- **`function`** lexes as `func` (the same token): declarations, methods, handlers, function
  literals and the type name. Messages and docs keep `func` (`murkapl.md` §2.3).
- **Many objects with one name** (E2: names are tag-like). `find.objects("Enemy")` is a list of
  every object with that name in the current scene, **oldest first**; empty if there is none.
  It is a **snapshot**: objects made later are not added; destroyed ones stay in the list, and
  `obj.exists` (read only) is `false` for them, so `for e in find.objects("Enemy") do if e.exists
  then ... end end` skips the dead. Other ways to reach one object: keep the result of `create`,
  `self`, `event.object` / `event.other`.
- **`Enemy[i]`** on a bare known object name (a name from a scene or a `create.X("Enemy")`
  call, not shadowed by a local, a parameter or a member) means `find.objects("Enemy")[i]`:
  the compiler emits the call `find.objectAt("Enemy", i)`. `Enemy[0]` is the same object as the
  bare `Enemy`; negative indexes count from the end. An index out of range is a run-time error
  with the usage: "Enemy[9] is out of range: there are 3 objects named 'Enemy', so the index is
  from 0 to 2 (0 is the oldest)" (also "there is 1 object ... only Enemy[0] exists" and "there
  is no object named 'Enemy'"). A local variable or parameter named `Enemy` still indexes
  itself. `Enemy[0] = x` and `Enemy[0] += x` are compile errors (an object is not a list slot; change a property: `Enemy[0].x = 5`).
- **Lowercase kinds.** After `create.` and `create.shape.` the built-in kinds may be written
  `Square`/`square`, `Circle`/`circle`, `Text`/`text`, `Picture`/`picture`,
  `Animation`/`animation` (and `Scene`/`scene`, removed). Only these two spellings (`create.SQUARE`
  says "did you mean create.Square"). **Class names stay exact** (`create.player` and
  `create.Player` are two different classes). Errors and docs show the capitalized form
  (`usage: create.Square(...)`). Clash rule: a class named `Square` makes both `create.Square` and
  `create.square` a compile error; a class named `square` makes `create.square` one (and
  `create.Square` still means the shape); the message names `create.shape.<kind>` and
  `create.class.<ClassName>`. The scene editor's code reader (`scenecode`) recognises the
  lowercase forms and never changes the spelling of an existing call (it edits arguments only;
  new objects it writes use the capitalized form).
- **Physics landing** (97a, `murka-physics`): dynamic bodies get Box2D `safetyFactor` 0.1
  (default 0.5), also after `type = dynamic` changes a body's kind. Contacts start only within
  the 2 px speculative distance and continuous collision runs only when a body moves more than
  `safetyFactor` times its smallest extent per step, so a circle of radius 40 px (100 px/m)
  landing from a jump sank up to 13 px; with 0.1 no landing (jumps 300 to 1200 px/s) went deeper
  than 0.5 px. Regression test: `a_landing_circle_does_not_sink_into_the_floor`.

## 22.14 Implementation notes (M15.1 part C: shake, `Camera` alias)

User answers 77b, 78b, 79a (`docs/m15.1.md` §15).

- **`obj.shake(magnitude, frequency, seconds)`** and **`camera.shake(magnitude, frequency,
  seconds)`**; all three arguments are required (two arguments is the usual "takes 3 arguments"
  error with usage and example). `magnitude`: pixels, at most 10000; `frequency`: shakes per
  second, 0.1 to 60; `seconds`: how long, the strength fades linearly to 0. `magnitude` 0 or
  `seconds` 0 stops the shake (then `frequency` may be 0); a new shake replaces the running one.
- **Visual only.** The offset is added to what is drawn, after the physics pose (render
  interpolation): `x`, `y`, bodies, `isTouching` and touch hit tests use the unshaken place.
  Children are drawn with their parent, so they shake too. The `draw()` drawings of an object are
  made in world coordinates and do not shake. The offset is smooth value noise (a separate curve
  per axis, seeded per shake) sampled at `time * frequency`, so it looks the same at any frame
  rate; each axis stays within the current strength.
- **Time.** It runs on game time: it follows `game.timeScale`, stands still while `game.paused`,
  and ends with the object (`destroy`) or the scene. `camera.reset` stops a camera shake.
- **Camera.** The offset moves the view after `camera.limit` is applied (it still shakes at an
  edge), in screen pixels (divided by `zoom`). `camera.x` and `camera.y` read the unshaken values,
  following ignores the shake, and touches map through the view that was drawn. `fixed` objects and
  `draw.fixed` drawings do not shake with the camera (79a); an object's own `shake` also works for
  a `fixed` object. `camera.shake(0, 0, 0)` in a scene without a camera node does nothing.
- **`Camera` = `camera`** (78b). The parser reads a bare `Camera` in an expression as `camera`
  (`HostInfo::module_aliases`, `murka_lang::parse_with_aliases`), so every member works, tweens
  included. Types keep the class meaning (`x is Camera`, `extends Camera`, `var c: Camera`). A
  file that declares `class Camera`, `var Camera`, `global Camera` or `func Camera` keeps its own
  meaning in that file. The scene node of kind `Camera` named `Camera` is still the scene's
  camera: `Camera.zoom` controls it.
- **`Camera` is a reserved object name.** `create.*("Camera", ...)` with a literal name is a
  compile error, a name made at run time (also `obj.name = ...`) is a run-time error: "the name
  'Camera' is the camera (camera.x, Camera.zoom, ...); choose another name, e.g. 'CameraTarget'".
  A `.mscn` node named `Camera` of another kind than `Camera` is a scene load error with the same
  text. The scene editor already refuses the name (it is a built-in name), and its code reader
  reads `Camera.x = ...` lines like `camera.x = ...`, keeps the spelling of existing lines and
  writes new camera lines in the same spelling.

## 22.15 Implementation notes (M15.1 part F: orientation "auto")

- `Orientation::Auto` in `manifest.rs`; a new auto project stores portrait numbers (720×1280).
  `DisplaySettings::current_orientation(surface)` is landscape when the surface is wider than
  tall, else portrait (a square counts as portrait); `DisplaySettings::design_size(surface)` is the
  stored size with the shorter side across in portrait and the longer side across in landscape
  (landscape numbers in an auto manifest turn the same way). Portrait and landscape games never
  turn: on a desktop window made wider than tall a portrait game stays portrait and `expand`
  shows more world, as before.
- `World::design_size()` / `World::orientation()` use the current surface. Everything that fits
  the design to the screen goes through them: `screen.width`/`height`, touch mapping
  (`view_mapping`), text rasterizing (`pixels_per_unit`) and the frame's `DrawList.design_size`
  (set before each frame is built and at once by `Engine::set_surface_size`, so a stopped game
  drawn again after a turn still fits). Before the host reports a surface the stored size counts.
- `screen.orientation` is the current one, never `"auto"`.
- Android: the activity uses `fullUser` for auto (all four sides, the rotation lock respected,
  answer 91a); rotation is in `configChanges`, so the activity is not recreated and the GL context
  stays: `onSurfaceChanged` gives the new size and the next frame uses the turned design. JNI
  `orientation(h)` returns 2 for auto. Export writes `android:screenOrientation = fullUser` (13).
- Desktop: the `murka run` window is resizable; with auto, wider than tall = landscape. `murka run
  --size 1280x720` / `--size 720x1280` start in either orientation (also for `--screenshot`).
- The scene editor keeps showing the stored (portrait) frame; a portrait/landscape toggle for the
  preview (§7 of `docs/m15.1.md`) is not built yet.

## 22.16 Implementation notes (M15.1 part D: `Scroll`)

User answers 80a–84a (`docs/m15.1.md` §6, §15).

- **Kind.** `Scroll` extends `GameObject` (`ClassRegistry::SCROLL`, `NodeKind::Scroll`,
  `murka-core::scroll`). `create.Scroll(name, x, y, width, height)` / `create.scroll(...)`;
  a wrong argument count is a compile error with usage and example. A new scroll draws nothing
  of itself: its `color` defaults to alpha 0 (the registry's per-class default,
  `ClassRegistry::default_of`); a color with alpha or a `texture` draws a background (a
  rectangle; `shape`, `rotation`, `scale` do not change the area). `type` on a scroll is an
  error ("a scroll has no physics body").
- **Members** are tree children of the scroll. `objects` is a list of rules: a name (live:
  objects that get the name later join, by `create`, `create.class`, renaming or scene start)
  or an object. The list is applied at once on assignment and again every frame (silently);
  members that no longer match go back to the scene root at the place they were drawn. Members
  keep their tree order (by creation). Not allowed as members: another `Scroll` ("scrolls do not
  nest") and objects with a physics `type` (a body would fight the scroll); such an object stays
  outside and the line that caused it (`objects = ...`, `create`, rename, `type = ...`) is a
  run-time error with hints; at scene start it is a warning. Destroying the scroll destroys its
  members (they are its children).
- **Coordinates (81a).** A member's `x`, `y` are the same coordinates as everywhere and read the
  place the member has when the scroll is at its start (`scroll` 0, 0); scrolling changes only
  where it is drawn and touched. Moving the scroll moves its members. Members ignore the scroll's
  `rotation` and `scale` (it is a translation only), and their own `fixed` (they are drawn in the
  scroll's space).
- **Range.** From the members' boxes (rotated, scaled): `scroll.maxY` = how far the lowest
  member edge reaches below the area's bottom, `scroll.maxX` = how far the rightmost reaches past
  the right edge; 0 for an axis the `direction` does not scroll. `scroll.x`/`y` are kept inside
  0..max (setting a larger value stops at the end).
- **Drawing.** After the scroll's own look and its `draw()` drawings, `DrawCmd::PushClip { rect }`
  (the area in the scroll's space: world, or screen when `fixed`), then the members, then
  `DrawCmd::PopClip`. The renderer makes the clip a GL scissor (framebuffer pixels, inside the
  game area, nested clips intersected). Members' `draw.fixed` drawings are not clipped.
- **Touches (82b).** Hit tests of members are limited to the area; the scroll itself counts as an
  object under the finger, so it covers what is below it. A finger down inside a scroll presses
  the member under it at once (`pressed`, then `hold`). When the finger moves farther than
  `deadzone` from where it went down (along the scroll's axes), the scroll takes it: the pressed
  member gets `released` with `event.scrolled == true`, `hold` stops, and from then on the
  content follows the finger (movement counted from where it was taken; for a world scroll
  divided by the camera zoom). One finger scrolls one scroll at a time. `event.scrolled` is
  `false` in every other handler.
- **Fling.** On lift, with `momentum`, the speed of the last 0.1 s continues and slows down
  (e^(−t/0.35), stops under 8 px/s, at most 8000 px/s), stopping at the ends. A finger down on
  the scroll stops it. It runs on real time (also while `game.paused`).
- **Scenes.** In `.mscn` (`docs/mscn.md` §3.2) a `Scroll` node has `objects = ["A", "B"]`,
  `deadzone`, `direction`, `momentum`, `scroll.x`, `scroll.y`; child nodes written inside a
  `Scroll` block are members too. The scene code reader (`scenecode`) reads `create.Scroll` /
  `create.scroll` and the `objects`, `direction` (bare word or quotes, spelling kept),
  `deadzone`, `momentum`, `fixed` lines; the editor UI for them is part S.

## 22.17 Implementation notes (M15.1 part E: `Joystick`)

User answers 83b–88a (`docs/m15.1.md` §8, §15).

- **Kind.** `Joystick` extends `GameObject` (`ClassRegistry::JOYSTICK`, `NodeKind::Joystick`,
  `murka-core::joystick`). `create.Joystick(name, x, y, width, height, radius)` /
  `create.joystick(...)`; a wrong argument count is a compile error with usage and example. The
  registry gives the class its own `type` (choice `fixed` / `dynamic` / `following`, default
  `fixed`), which replaces the inherited body type in place (`ClassInfo::overrides`,
  `ClassRegistry::properties`): a joystick never has a physics body. `type = static` /
  `kinematic` / `nil` / a bool, `body.*` and `collision` on a joystick are run-time errors with
  hints. Its `color` defaults to white with alpha 30 (the base); `knob.color` to white with
  alpha 70.
- **Choice words.** `fixed` and `following` are new prelude constants (the text itself), like
  `dynamic`. `fixed` is also the `fixed` property: the host lists it in
  `HostInfo::member_words`, so inside a class (methods and class-body lines) a bare `fixed` is the
  object's own property (engine-api §2.3: members before built-ins; other built-ins such as
  `type` stay never hidden, `murkapl.md` §9.4). There `type = fixed` gives a bool, and the error
  says to write `type = "fixed"`.
- **Area and space.** The rectangle is upright (rotation ignored, like a scroll's area) and
  invisible; `scale` makes the whole joystick bigger (area, radius, knob, deadzone). A `fixed`
  joystick lives in screen coordinates, the others in the world (83b): they move with the
  camera, and a finger held on a world joystick reads a new value when the camera moves under
  it (the values are computed again after the frame's touch events).
- **Fingers.** A finger that goes down with a free joystick as the topmost object under it is
  taken by that joystick until it lifts (sliding out of the area keeps it; no `released` on
  slide-off). The finger presses nothing else; a joystick that already holds a finger lets a
  second finger through to what is below it. Each joystick holds one finger, so several work at
  once; other fingers still press buttons. `pressed` / `hold` / `released` run for the joystick
  when it has handlers; `released` sees the values already back at 0. Hiding (`visible = false`),
  destroying or leaving the scene lets go (with `released` for a hidden one). `input(event)` sees
  the raw events. Not allowed inside a `Scroll` (`objects` error: "a joystick keeps its finger").
- **Values.** Base center `b` (the area's center for `fixed`; where the finger landed for
  `dynamic`/`following`, dragged along when the finger is farther than `radius` for
  `following`), finger `p`, `d = p − b`: inside `deadzone` (`|d| ≤ deadzone`) `strength` 0,
  `direction` 0, 0, `angle` `nil`; else `strength = round(min(|d|, radius) / radius × 100)`, at
  least 1, `direction = d / |d| × min(|d|, radius) / radius` (unrounded), `angle =
  atan2(dx, dy)` in degrees 0..360 (clockwise from up). The knob is drawn at `b + d` cut to
  `radius`. On lift everything goes back to 0, `active` to `false`, and a `dynamic`/`following`
  joystick is hidden again.
- **Drawing.** Base: a `Circle` of `radius` in `color` × `alpha` (a `Sprite` 2·radius wide with
  `texture`); knob: a `Circle` of `knob.size / 2` (default `radius / 2`) in `knob.color`, or a
  `Sprite` with `knob.texture`. Both are the joystick's own items, in its place in the drawing
  order. Nothing is drawn for an untouched `dynamic`/`following` joystick.
- **Scenes.** In `.mscn` (`docs/mscn.md` §3.2) a `Joystick` node has `size` (the area), `type`,
  `radius`, `deadzone`, `knob.color`, `knob.texture`, `knob.size`. The scene code reader reads
  `create.Joystick` / `create.joystick` (6 values) and the `type` (bare or quoted, spelling
  kept), `deadzone`, `fixed`, `color`, `texture`, `knob.*` lines; panel keys `width`, `height`,
  `radius`, `type`, `deadzone`, `knob.color`, `knob.picture`, `knob.size` (no Collision choice).
  The `add` op writes `create.Joystick("Joystick1", x, y, 400, 400, 100)`; part S adds
  `fixed = true` (answer 98a) and the editor UI.

## 22.18 Implementation notes (M16: language, groups, Cyrillic names)

Design: `docs/m16.md` (answers 109–121). Language parts are in `murkapl.md` §2.2, §2.3, §6.2,
§7.7, §8.1, §9.5, §21.4, §24.12.

- **Calls without parentheses** (§9): command-call detection in the parser; `CallStyle::Command`.
  `Кот.x 5` compiles (the compiler cannot always know a value is not callable) and fails at run
  time with `'Кот.x' is a value, not an action: to change it write Кот.x = 5` (the command's
  site is kept as metadata; no new instruction).
- **Shape words** (§10.2): `HostInfo::property_words` from `classdb::BODY_SHAPES`; docs entries
  `docs.shape_word.*` with aliases (`Box`, `rect`, `rectangle`, `square` → `box`; `Circle`,
  `round`, `ball` → `circle`). `scenecode` reads a bare word too and keeps the spelling.
- **Events without `func`** (§7.1): all host events, including `back()`; `ParseOptions::events`.
- **`every`** (§9): the hidden native `<every>` and the VM's timer hook; `murka-core`
  `script/hooks.rs` keeps the scene's timers (owner, interval, due, body, running fiber) and runs
  them in the ANIMATE step after waking `wait` fibers, at most 10 runs per timer per frame
  (`MAX_TIMER_RUNS`). Placement is checked by the compiler: top level (also inside `if` / `try`
  there, not in loops), `ready()`, class body.
- **Groups** (§5.5, §6.12): `murka-core` `group.rs` (a per-scene table of groups by name; rules
  `Name(String) | Object(NodeId)`, members resolved through the scene's name index) and
  `script/group.rs` (the native class `Group`, the `group` module, `create.Group`/`create.group`,
  `find.group`, `destroy.group`). `NameKind::Group` makes a known group name from a literal
  `create.Group("Menu", ...)`. Property forwarding reuses the objects' setters and the tween
  system (one tween per member). The handler dispatcher and `isTouching` match a filter name
  against object names and group names with one helper. `.mscn` has no group syntax in M16; the
  scene code reader skips `create.Group` lines (they are not objects) and renaming an object in
  the scene editor updates its name in `create.Group(...)`, `add` and `remove` texts.
- **Unicode names** (§2.1): `create.Square("Кот", ...)` gives a known name `Кот`; core name checks
  (`murka-core` class hints, `scenecode` edit/rename, picture names `кот.png` → `Кот`) use the
  shared `murka_lang::lexer::is_identifier`. Writers of `.mscn`, `.mcol`, save data and the
  manifest quote non-ASCII keys (`is_ascii_plain_name`), so 1.0 players can read files written by
  M16.
- **Cyrillic scene and file names** (120a, `docs/m16.md` §3S). The engine already took any letters
  (`ResPath` is a UTF-8 string compared byte for byte; `scene.switch`, `mainScene`, `import`,
  `load.*`, `res(...)`, `.mscn`); export sets the ZIP UTF-8 flag on non-ASCII names and the APK
  reads assets by UTF-8 name. Paths are compared **exactly** (no Unicode normalization). The editor
  writes every name it makes in NFC (typed names, picked files, imported zips). Scene names:
  letters of any language, ASCII digits and `_`, starting with a letter or `_`. New file and folder
  names: none of `/ \ : * ? " < > |` or control characters, no space or dot at the start or end,
  not a Windows device name (`CON`, `NUL`, `COM1`, ...), at most 255 bytes in UTF-8; names of
  picked files get `_` for forbidden characters; old files with such names are still listed and
  read. `murka check` warns about a project file whose name has a separate accent mark (`the name
  'ёжик.png' has a separate accent mark (U+0308): a path typed in a script will not find it`).
  Package names and key aliases stay Latin.
- **Old zips** (121a): a project zip whose names use an old DOS encoding (CP866) without the UTF-8
  flag is refused with "The file names in this zip use an old encoding. Pack the project again
  with 7-Zip or with "Export project (.zip)" in the editor." (no guessing).

## 23. Rejected alternatives

- **Pure dynamic lookup of every unknown name** (no compile-time check): any typo becomes a run-time
  "no object" error. The project index keeps "undefined name" errors.
- **A special syntax for objects** (`$Player`, Godot style): not your style; known names work
  without it.
- **Godot-style composition for users** (a `Sprite` child plus a `PhysicsBody` plus a
  `CollisionShape`): more concepts; your examples treat an object as one thing with a texture, a body
  and an animation.
- **`#32a836` as a color literal**: would break `#` comments (decision D6).
- **Requiring `()` for every call** (draft v0.1): one rule, but the user prefers `Music.pause` for
  actions without arguments (E4). The statement-level rule keeps `Music.pause` usable as a value
  elsewhere.
- **A persistent drawing canvas with `draw.clear()`** (draft v0.1): rejected by the user in favor of
  per-frame drawing in `func draw()` (E8).
- **`move.Player.x -= 5` / `rotate.Player.x += 90`**: replaced by `Player.move(dx, dy)` and the
  `rotation` property (E6); `move.self` would have needed special syntax inside classes.
- **Sounds and objects with the same name as a compile error** (draft v0.1): rejected by the user
  (E2); a warning and `audio.Name` replace it.
- **`every 2 do ... end` / `after 2 do ... end` blocks instead of `wait`**: easier to implement
  (timers, no fibers), but `wait` is more general and matches Scratch/Pocket Code, which the user's
  style follows. (M16 added `every` **next to** `wait`, answer 114a, §9; each run is a fiber.)
- **Vector value types (`Vec2`) in the user API**: lists cover your examples
  (`size = 100, 500`, `Player.xy`); fewer concepts.
- **Tweens as a function only** (`tween(obj, "x", 300, 1)`): kept as the internal form, but
  `.smooth` is your syntax and reads better.

**Numbers (non-finite).** The engine never stores NaN or infinity in an unranged number property
(`x`, `y`, `rotation`, `scale`, ...) or in the arguments of `create.*`: they become 0. Ranged
properties clamp as usual (NaN becomes the minimum).
