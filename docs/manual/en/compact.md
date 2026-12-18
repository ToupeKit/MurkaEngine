# MurkaEngine User Manual (Compact)

This is the short version of the MurkaEngine manual: a quick guide and a cheat sheet. The **Full
manual** ([`full.md`](full.md)) explains every topic step by step and has more examples. The sections here
have the same numbers as in the full manual.

---

## 0. How to read this manual

- Code boxes marked `murka` are real code. You can paste them into `main.murka` and tap **Run**.
- Code boxes marked `text` show how to write something: replace words like `obj` or `percent`
  with your own names and values.
- `#` starts a comment. In examples, comments often show what a line prints.
- Editor buttons and screens are written in **bold**.

---

## 1. What MurkaEngine is

MurkaEngine is a **2D game engine and editor for Android**. You write games in the language
**MurkaPL**, place objects in a visual scene editor, try the game with **Run**, and export an APK
or AAB on the phone. A desktop program `murka` runs the same games on Linux.

Key rules:

- (0, 0) is the **center** of the screen. **x grows right, y grows up.**
- Units are game pixels: 720 × 1280 (portrait) or 1280 × 720 (landscape).
- Angles are **degrees, clockwise**. `alpha`, volume and gravity are **percent** (gravity 100 =
  normal).
- Pairs are always **x first, then y**: `size = 300, 50` is width 300, height 50.
- Every object has a **name**: `Player.x = 50`.

```text
                 y
                 ^   (0, 640)
                 |
   (-360, 0) ----+---- (360, 0)  --> x
                 |
                 |   (0, -640)
```

The picture shows a portrait game. Phones with another screen shape show a little more on the
longer side; `screen.width` and `screen.height` tell how much.

Words used in this manual:

| Word | Meaning |
|------|---------|
| project | one game: a folder with code, pictures and sounds |
| script | a code file (`.murka` or `.mpl`) |
| scene | one screen of the game (menu, level); each scene has a scene script |
| object | anything you see or touch: a square, a picture, a text, a button |
| property | a value of an object: `x`, `alpha`, `color`, ... |
| picture / texture | an image file (PNG, JPEG); a loaded picture is a texture |

Games made with MurkaEngine are yours: any license, also commercial.

---

## 2. Installing the editor

1. You need Android 8.0 or newer.
2. Download the MurkaEngine APK from an official source (Telegram channel or GitHub).
3. Open it and allow **Install unknown apps** if Android asks. Tap **Install**.
4. Open **MurkaEngine**. On the first start it uses your phone's language if it is Russian or
   Ukrainian, else English (change it in **Settings** → **Language**).

To update, install a newer APK over the old one. Your projects stay.

Projects stored **In the app** are deleted when you uninstall MurkaEngine. Export them as `.zip`
first.

---

## 3. Your first game

1. Home screen → **Create project** (or **Projects** → **Create project**).
2. Type a **Project name**, choose **Portrait**, tap **Create**.
3. Project menu (☰) → **Import resource** → choose a picture → folder `pictures/`, name `cat.png`
   → **Import**.
4. Replace the code of `main.murka`:

```murka
create.Text("Title", 0, 400, 1.5, "#ffffff", "Tap the cat!")
create.Picture("Cat", 0, 0, "pictures/cat.png")
var taps = 0

func pressed("Cat")
    taps += 1
    Title.text = f"Taps: {taps}"
    Cat.scale.smooth = 1.3, 0.1
    wait(0.1)
    Cat.scale.smooth = 1, 0.1
end

func update(dt)
    Cat.rotation += 30 * dt
end
```

5. Tap **Run**. Tap the cat. Press **Back** to return to the editor.

- `create.Text` and `create.Picture` make objects with the names `Title` and `Cat`.
- `func pressed("Cat")` runs when a finger touches `Cat`.
- `func update(dt)` runs every frame; `dt` is the time since the last frame in seconds.
- `var taps = 0` makes a variable. `taps += 1` adds 1 to it.
- `f"Taps: {taps}"` is a text with a value inside `{ }`.
- `Cat.scale.smooth = 1.3, 0.1` grows the cat to 1.3 times its size in 0.1 seconds.
- `wait(0.1)` pauses this code for 0.1 seconds; the game goes on.

If the code has a mistake, the editor underlines it and the bar under the editor shows
**Errors: 1**. Tap it to read the message. Section 10 lists common errors.

---

## 4. The editor

### 4.1 Screens

| Screen | Contents |
|--------|----------|
| Home | **Create project** / **Projects**, **Settings**, **Telegram channel**, **GitHub**, **About** |
| Project list | project cards (menu: **Rename**, **Export as .zip**, **Delete**), **Import project (.zip)**, **Create project** |
| Workspace | code editor; top bar: ☰, file name, **AI assistant** (not available yet), **Save**, **Run**; under the editor: **Undo**, **Redo**, problems bar, **Console** |
| Project menu (☰) | **Scenes**, **Files**, **Import resource**, **Visual scene editor**, **Collision editor**, **Project settings**, **App settings**, **Leave project** |

### 4.2 Create project

| Field | Meaning |
|-------|---------|
| **Project name** | the game's name |
| **Package name** | the game's id, like `com.yourname.game` (2+ parts, Latin letters, digits, `_`; not `com.example` for Google Play) |
| **Storage** | **In the app** (private, deleted on uninstall) or **In a folder…** (visible to other apps, kept) |
| **Orientation** | **Portrait** (720 × 1280), **Landscape** (1280 × 720), **Auto** (turns with the phone) |
| **Max FPS** | 10 to 144, or **Unlimited** |
| **Coding mode** | **Text** (Visual is coming soon) |
| **Script file extension** | `.murka` or `.mpl` (both always work) |

### 4.3 Code editor, saving, running

- Errors are checked while you type: wavy underline, a mark next to the line, and **Errors: n ·
  Warnings: m** under the editor. Tap to read the messages.
- **Auto-indent** is off by default (App settings → **Code editor**).
- **Save** writes all changed files. **Autosave** keeps a separate copy every 2 minutes. If an
  autosave is newer than your last save, the editor asks **Last manual save** or **Last autosave**.
- **Run** saves, then starts the game from the **main scene**. **Long press on Run** →
  **Run with collision outlines** shows the physics bodies.
- During a run, **Back** returns to the editor if the game has no `func back()`.
- A script error stops the run with an error screen. **Back to editor** opens the line.
- A loop without `wait` stops after 5 seconds with "script timeout".
- **Console**: the output of `print` and the engine's messages of the last run (**Clear**,
  **Copy**; tap `file:line` to jump).

### 4.4 Files and resources

- **Files** in the project menu: tap to open; menu ⋮ → **Rename**, **Delete**, (folders) **New
  file**, **New folder**.
- **Import resource** copies a file into the project. Suggested folders: `pictures/`, `sounds/`,
  `fonts/`. If the name exists: **Keep both** or **Replace**.
- Formats: pictures PNG, JPEG; sounds WAV, OGG, MP3; fonts TTF, OTF.
- Paths in code start at the project folder: `"pictures/cat.png"`. Names are case-sensitive.
- File, folder and scene names may use any language (`"картинки/кот.png"`, `"Уровень1"`). Not
  allowed in new names: `/ \ : * ? " < > |`, a space or dot at the start or end.
- A very old zip with DOS-encoded names cannot be imported: pack it again with 7-Zip or **Export
  project (.zip)**.

### 4.5 Scenes

- Project menu → **Scenes**: tap to open in the scene editor; menu → **Set as main scene**,
  **Open script**; **New scene** makes a scene and its script.
- In code: `scene.switch("Level1")`. The switch happens at the end of the frame.
- If `project.mproj` has unsaved changes in the code editor, save it first.

### 4.6 Visual scene editor

- It **writes code**: each object is a `create...` line in the scene script (plus property lines
  under it). It shows top-level `create` lines with a name in quotes and number `x`, `y`.
- Top bar: scene picker, **Layers**, **Undo**, **Redo**, **Snap to grid**, **Grid**, **Errors**,
  code, **Save**, **Run**.
- Tap to select, drag to move, handles to resize and rotate, two fingers to zoom.
- **+ Add**: **Square**, **Circle**, **Text**, **Picture…**, **Camera**, **Your classes**,
  **Scroll**, **Joystick**.
- Selection toolbar: **Copy**, **Paste**, **Delete**, **More actions** (**Bring forward**,
  **Send backward**, **Open in code**).
- Properties panel: **Name**, **X**, **Y**, **Width**, **Height**, **Radius**, **Size**, **Text**,
  **Color**, **Picture**, **Rotation**, **Alpha**, **Visible**, **Flip X**, **Physics**,
  **Collision**, **Sensor**, and scroll/joystick settings. A lock means "set in code".
- **Layers** panel: drawing order; long-press and drag to reorder.

### 4.7 Collision editor

- Project menu → **Collision editor**, or tap a `.mcol` file. **New collision…**: choose a picture,
  **Trace the outline now**, **Create**. Files go to `collisions/`.
- **+ Add**: **Polygon** (tap points, **Done**), **Rectangle**, **Circle**, **Capsule**, **Auto…**
  (traces the picture; **Detail** slider, **Apply**).
- Drag points, drag the "+" on an edge to add a point, drag a shape to move it.
- Concave shapes are split into convex pieces automatically (**Show the convex pieces**). A polygon
  must not cross itself.
- Use it in code: `Cat.collision = load.collision("collisions/cat.mcol")`.

### 4.8 Project settings

**App name**, **Package name**, **Version name**, **Version code** (raise it with every published
update), **Max FPS**, **Orientation**, **Background color** (default `#1d1d26`), **Game icon**
(**Choose from gallery**, 512 × 512), and **Export**: **Build APK**, **Build AAB**, **Export project
(.zip)**.

### 4.9 App settings

**Language** (English, Русский, Українська), **Color**, **Theme** (System, Light, Dark, Black),
**App icon** (Saturn with stars, Saturn, Kitten, Volumetric), **Code editor** → **Auto-indent**.

### 4.10 Export and keys

- **Export project (.zip)**: a backup of all project files (no signing keys). **Import project
  (.zip)** in the project list.
- **Build APK**: choose **Processor type (ABI)** (**Both** is safest), **Build type** **Bytecode
  VM**, **Signing**, then **Export APK**. Result: **Save to…**,
  **Share**. To install the game, save the APK and open it in the **Files** app.
- **Build AAB**: the file for Google Play (cannot be installed directly). The key of your first
  upload becomes the game's upload key.
- Install problems: a game with the same package and another key must be uninstalled first; a newer
  installed version needs a higher **Version code**.
- **Signing keys** sheet: **Import key file…** (`.p12`, `.pfx`, `.jks`, `.keystore`), **Save a
  copy…**, **Delete**. **Create key** asks for a name, a key name and a password (6+ characters).
- **Default key (for testing)** is made on this phone. For published games, **Create key** or
  **Choose key**.
- **Keep a copy of your key file and its password.** Without them the game can never be updated.
  The editor never saves passwords.
- Exported games do not stop on run-time errors: errors go to the log and the game goes on.
- Your scripts are packed into the game as text.

---

## 5. MurkaPL cheat sheet

### 5.1 Basics

```murka
# a comment
var lives = 3                 # a variable
var speed: float = 200        # a typed variable (the type is locked)
const MAX = 10                # a constant
score = 0                     # assignment also makes a variable
global coins = 0              # a global: every file sees it; it survives scene changes
a, b = 1, 2                   # several at once
pos = 100, 200                # one name, several values: the list [100, 200]
print(lives, speed, MAX, score, coins, a, b, pos)
var скорость = 5              # names may use letters of any language
```

- Names: letters of any language, digits, `_`; not starting with a digit. Keywords and engine
  names stay English. Look-alike letters (Cyrillic `х` vs Latin `x`) give an error that names the
  letter: type it again on the right keyboard.

- Case matters. Blocks end with `end`. `if ... then`, `while ... do`, `for ... do`.
- Variables are local by default (to the function, or to the file at the top level). `var` always
  makes a new variable.
- Only `nil` and `false` are "no" in conditions. `0`, `""` and `[]` are "yes".
- `global x = 0`: the value is used only the first time. `global.x` always means the global.
  `game.restart` resets globals.
- Lockable types: `int`, `float`, `bool`, `string`, `list`, `map`, `func`, `any`, class names.

Text, lists and maps in short:

```murka
var s = "Hello, World"
print(len(s), s[0], s.upper(), s.find("World"), s.sub(0, 5))   # 12 H HELLO, WORLD 7 Hello
print(f"{s}! 2 + 2 = {2 + 2}")

var items = ["apple", "pear"]
items.push("plum")                 # add at the end
print(items[0], items[-1], len(items))      # apple plum 3

var cat = {name: "Murka", lives: 9}
cat["lives"] = 8
print(cat["name"], cat.get("age", 0), "lives" in cat)   # Murka 0 true
```

### 5.2 Types and operators

| Type | Examples |
|------|----------|
| `nil`, `bool` | `nil`, `true`, `false` |
| `int`, `float` | `42`, `1_000`, `0xFF`, `3.14`, `1e3` |
| `string` | `"hi"`, `'hi'`, `"""lines"""`, `f"hp: {hp}"` |
| `list`, `map` | `[1, 2]`, `{name: "Murka", "two words": 2}` |
| `range`, `func` | `range(10)`, `func(x) return x end` |

| Operators | |
|-----------|---|
| arithmetic | `+ - * / // % **` (`/` always gives a float; `//` rounds down) |
| change | `+= -= *= /= //= %= **=` |
| compare | `== != < <= > >=` (no chains: `a < b and b < c`) |
| logic | `and or not` (`x or default`) |
| other | `in`, `not in`, `is`, `is not`, `+` joins texts and lists, `"ab" * 3` |

`"Score: " + 5` is an error: write `f"Score: {5}"` or `"Score: " + str(5)`.

### 5.3 Control flow

```murka
var hp = 15
if hp <= 0 then
    print("dead")
elif hp < 20 then
    print("low")
else
    print("ok")
end

var n = 3
while n > 0 do
    n -= 1
end

for i in range(5) do            # 0..4; range(a, b), range(a, b, step)
    if i == 1 then continue end
    if i == 3 then break end
    print(i)
end

for i, item in ["a", "b"] do print(i, item) end
for key, value in {x: 1} do print(key, value) end
for ch in "cat" do print(ch) end

every 1 s do                    # repeats every second (ms, s, m, h; no unit = seconds)
    hp += 1
    if hp >= 20 then break end  # break stops the timer
end
```

- `every`: first run after the time; the lines after the block run at once. Only at the top level
  (also inside `if`), in `ready()` and in a class body (a timer per object). Stops with the scene
  or its object. `wait` works inside; `return` does not. At most 10 000 timers at once: a class-body
  `every` that creates objects of its own class is an error (put it at the top level).

### 5.4 Functions

```murka
func add(a, b = 1)              # b has a default value
    return a + b
end

function twice(x)               # function = func
    return x * 2
end

var triple = func(x) return x * 3 end      # an anonymous function

func reset()
    print("reset")
end

reset                           # a call without arguments needs no ()
print(add(2), add(2, 3), twice(4), triple(5))
print "hi"                      # alone on a line: no () needed, also with values
```

- A call that is a whole line may skip `()`: `wait 2`, `jump 500`, `move 5, 0`,
  `Player.jump 500`. Inside an expression `()` is needed: `var n = random.int(1, 6)`.
  `jump -5` = `jump(-5)`. `Кот.x 5` is an error: write `Кот.x = 5`. `wait 2 then` is an error:
  write the next lines below `wait 2`.

- Typed parameters: `func hurt(amount: int)`.
- Functions can use and change variables of outer functions (closures).

### 5.5 Classes

```murka
class Animal
    var sound = "..."
    func speak()
        print(f"{name} says {sound}")
    end
end

class Cat extends Animal
    var lives: int = 9
    sound = "meow"                         # sets the parent's field
    texture = load.texture("pictures/cat.png")   # an engine property for every Cat

    func init(startLives)                  # extra create values go here
        lives = startLives
    end

    func speak()
        super.speak()
        print(f"lives: {lives}")
    end
end

create.class.Cat("Murka", 0, 0, 7)
Murka.speak()
```

- In a game every class is a game object (`GameObject`). `class Title extends Text` makes a text
  class.
- Class body: `var` fields, `const`, `func`, and property lines (`size = 64, 64`, `type = dynamic`,
  `body.shape = "box"`). Other code goes into `func ready()`.
- `self.` is optional in methods. `x = 5` moves the object; `var x = 5` makes a local.
  Built-in names are never hidden: use `self.type` for the property `type` inside methods.
- Fields cannot have engine property names (`x`, `y`, `name`, `size`, `alpha`, `type`, ...).
- `toString()` changes how `print` shows the object.
- `create.class.Cat(name, x, y, ...)` makes an object of the class in the scene. Order: class body
  lines, then `init(...)`, then name/`x`/`y`, then the object enters the scene, then `ready()`.
- `x is Cat` is true for objects of `Cat` and its child classes. `super.method()` calls the
  parent's version.
- Class names must be unique in the project; in one file, write the parent before the child.

### 5.6 Import, wait, errors

```murka
# File: utils.murka
func double(x)
    return x * 2
end
```

```murka
# File: main.murka
import "utils"                 # utils.double(...)
from "utils" import double     # double(...)
print(utils.double(2), double(3))

print("wait...")
wait(1)                        # pauses this code; the game goes on
wait 500 ms                    # without (): units ms, s, m, h
print("done")

try
    throw "oops"
catch err
    print(err.message)
finally
    print("always")
end
```

- Import paths: no extension, `/` between folders, relative to the file or the project folder.
  `import "lib/x" as y`. Names starting with `_` are private. Scene scripts cannot be imported.
- Classes and globals need no import.
- `wait` works in top-level code, `ready()`, handlers and `back()`; not in `update`,
  `physicsUpdate`, `draw`, `input`. `wait` alone waits one frame. Units work only without `()`:
  `wait 500 ms`, not `wait(500 ms)`.
- `Error` has `message`, `value`, `trace`. `class MyError extends Error`.

### 5.7 Built-ins

| Function | |
|----------|---|
| `print(...)`, `str(v)`, `int(v)`, `float(v)`, `type(v)`, `len(v)` | basic functions |
| `range(stop)`, `range(start, stop, step)` | number rows (end not included) |
| `assert(cond, msg)`, `wait(s)` / `wait 2` / `wait 500 ms`, `Error(msg)` | checks, waiting, errors |
| `RGB(r, g, b)`, `RGBA(r, g, b, a)` | colors |
| `math.sqrt abs floor ceil round min max clamp lerp sin cos tan atan2`, `math.pi inf nan` | math (angles in radians) |
| `random.int(a, b)`, `random.float()`, `random.choice(list)`, `random.seed(n)` | random |

| Methods | |
|---------|---|
| list | `push pop insert removeAt remove clear contains indexOf slice sort sort(key) reverse copy join` |
| map | `get(key, default) set remove contains keys values clear copy`; `m["key"]` |
| string | `sub find split replace trim upper lower startsWith endsWith`; `s[0]`, `len(s)` |

Indexes start at 0; `-1` is the last item. `s.find` gives `nil` when not found.

### 5.8 Keywords

`and as break catch class const continue do elif else end extends false finally for from func
function global if import in is nil not or return self super then throw true try var while`
(reserved: `await enum export match signal yield`). Not keywords (special only in their place):
`every`, `ms s m h`, event names, shape words.

---

## 6. Engine cheat sheet

### 6.1 Scenes and callbacks

When a scene starts: its objects are made, the scene script's top-level code runs, then its
`func ready()`. Leaving a scene ends it (objects destroyed). Globals, sounds and animations stay.

| Callback (scene script or class) | Runs |
|----------------------------------|------|
| `ready()` | once at the start |
| `update(dt)` | every frame (`dt` = seconds since the last frame) |
| `physicsUpdate(dt)` | 60 times a second, before each physics step |
| `draw()` | every frame, for `draw.*` |
| `input(event)` | for every raw touch or key event |

Multiply speeds by `dt` in `update`: `Box.x += 100 * dt`.

Order in each frame: touches and keys (`pressed`, `released`, `input`) → physics steps (`hold`,
`physicsUpdate`, collisions) → animations, smooth changes, waking `wait` → `update` → destroying
objects, scene switch, writing save data → drawing (`draw()`).

```murka
create.Square("Box", -300, 0, 50, 50)

func update(dt)
    Box.x += 100 * dt              # 100 pixels per second on every phone
    if Box.x > 300 then
        Box.x = -300
    end
end
```

### 6.2 Objects and names

- `Player.x` finds the object named `Player` in the current scene each time it runs.
- `var w = create.Square(...)` keeps the object.
- Names made at run time: `find.object(f"Enemy{i}")`. Names may be in any language:
  `create.Square("Кот", ...)`, then `Кот.x = 100`.
- Several objects may share a name: `Enemy` = the oldest, `Enemy[1]` = the second,
  `Enemy[-1]` = the newest, `find.objects("Enemy")` = all; handlers react to each.
- `obj.exists` is `false` after `destroy`; a bare `Coin.exists` or `Menu.exists` is `false`
  (no error) when nothing of that name is in the scene.
- Newer objects are drawn on top; `fixed = true` objects are above all.
- The name `"Camera"` is reserved for the camera.
- To change all objects of one name at once, use a group (section 6.13).

```murka
for i in range(3) do
    create.Circle("Enemy", -200 + i * 200, 0, 30)
end
Enemy[1].color = 255, 0, 0               # the second enemy
print(len(find.objects("Enemy")))        # 3
var boss = find.object("Boss")
if boss == nil then
    print("no boss yet")
end
```

### 6.3 Object properties

| Property | Meaning |
|----------|---------|
| `name`, `x`, `y`, `xy` | name; center position |
| `rotation` | degrees, clockwise |
| `scale`, `size` | size factor; `[width, height]` |
| `alpha` | 0–100 |
| `color` | `255, 0, 0` / `255, 0, 0, 50` / `"#ff0000"` / `RGB(...)` / `RGBA(...)`; `.r .g .b .a` |
| `texture` | `load.texture(path)`; `.scale`, `.rounding`, `.flipX` |
| `rounding` | rounded corners (pixels) |
| `shape` | `"Square"`, `"Circle"`, `nil` |
| `fixed` | ignores the camera (UI) |
| `visible` | `false`: not drawn, no taps (scripts and physics go on) |
| `flipX` | mirror the picture and collision |
| `exists` | read only |
| `type`, `gravity`, `body.*`, `collision`, `isGrounded`, `groundCheck.*` | physics (6.8) |
| `animation` | frame animations (6.10) |

Methods: `move(dx, dy)`, `jump(speed)`, `isTouching(name)`, `isTouching.class(name)`,
`shake(magnitude, frequency, seconds)`.

```murka
create.Picture("Cat", 0, 0, "pictures/cat.png")
Cat.xy = 100, 200
Cat.rotation = 45                 # clockwise
Cat.alpha = 80
Cat.color = "#ffcc88"             # a tint for pictures, the fill for shapes
Cat.texture.scale = 2             # the picture is drawn bigger; the object keeps its size
Cat.flipX = true
print(Cat.size, Cat.xy, Cat.color)
```

Defaults: `alpha` 100, `scale` 1, `rotation` 0, `color` white, `visible` true, `gravity` 100,
`type` nil. Without a size, an object has its picture's size, or 100 × 100 without a picture.
Colors have no names (`"red"` is an error); `"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"` work in quotes.

Ranges: `alpha`, volume, `color.a` 0–100; color channels 0–255. A literal out of range is a compile
error; at run time it is an error in editor runs and clamped in exported games.

### 6.4 Smooth changes

```murka
create.Square("Box", 0, 0, 100, 100)
Box.x.smooth = 300, 1               # target, seconds
Box.alpha.smooth = 0, 0.5
Box.size.smooth = 200, 50, 0.5      # several targets, then seconds
Box.color.smooth = RGB(255, 0, 0), 0.5
camera.zoom.smooth = 1.5, 1
```

The next line runs at once. A new `.smooth` replaces the old one; setting the property stops it.
Works on number properties, sound volume, `animation.speed` and number fields of your classes.

### 6.5 Events

```murka
create.Square("Button", 0, 0, 200, 100)
create.Square("Left", -250, -500, 150, 150)
create.Square("Hero", 0, -300, 80, 80)

pressed("Button")                   # finger down on Button
    print("pressed at", event.touch.x, event.touch.y)
end

hold("Left")                        # 60 times a second while held
    Hero.move(-5, 0)
end

released("Button") print("released") end    # finger lifted or slid off; one line

back()                              # the Android Back button
    game.exit
end
```

`func` in front is optional: `func pressed("Button") ... end` is the same. A handler with a
parameter needs it: `func collision(other)`. A group name works as the name: `pressed("Menu")`.

| Handler | Meaning |
|---------|---------|
| `func collision("A")` / `("A", "B")` | anything touched `A` / `A` touched `B` |
| `func collision.class("A", "B")` | by class names |
| in a class: `func pressed()`, `hold()`, `released()` | this object |
| in a class: `func collision(other)`, `collision("Enemy")`, `collision.class("Enemy")` | this object touched ... |

`event.object`, `event.other` (collisions), `event.touch` (`x`, `y`, `id`), `event.scrolled`
(scrolls). Only the topmost object with a press handler gets the touch. Games never close on Back
by themselves.

### 6.6 Modules

| Module | Members |
|--------|---------|
| `create` | `Square(name, x, y, w, h)`, `Circle(name, x, y, r)`, `Text(name, x, y, scale, color, text)`, `Picture(name, x, y, path [, w, h])`, `Scroll(name, x, y, w, h)`, `Joystick(name, x, y, w, h, radius)`, `Animation(name, pictures...)`, `class.Name(name, x, y, ...)`, `shape.Square/Circle(...)`, `Group(name, objects...)`; lowercase kinds work too (`create.square`, `create.group`) |
| `destroy` | `object(nameOrObject)`, `shape("Square")`, `class("Enemy")`, `group("Menu")` (its objects too), `all()` |
| `find` | `object(name)` (or `nil`), `objects(name)`, `objectAt(name, i)`, `class(name)`, `group(name)` (or `nil`) |
| `group` | `group.Menu`: the group, when an object has the same name |
| `load` | `texture(path)`, `font(path)`, `audio(name, path)`, `collision(path)`, `data(key [, default])` |
| `save` | `data(key, value)`, `delete(key)`, `all()` (saves all globals) |
| `scene` | `switch(name)`, `reload()`, `preload(name)`, `unload(name)` |
| `camera` (also `Camera`) | `follow(name)`, `smooth`, `offset`, `x`, `y`, `zoom`, `stop`, `reset`, `limit.left/right/top/bottom`, `shake(m, f, s)` |
| `draw` (only in `func draw()`) | `rect(x, y, w, h, color)` (x, y = top-left), `circle(x, y, r, color)`, `line(x1, y1, x2, y2, width, color)`, `fixed` |
| `audio` | `play(nameOrPath [, repeat])`, `volume`, `audio.Name`; sounds: `play()`, `pause`, `resume`, `stop`, `volume` |
| `touch` | `pressed`, `x`, `y`, `id`, `count`, `touch[i].x/.y/.id` |
| `screen` | `width`, `height`, `orientation`, `dpi` |
| `device` | `model`, `manufacturer`, `os`, `osVersion` |
| `hardware` | `cpu`, `gpu`, `ram` |
| `game` | `gravity`, `paused`, `timeScale`, `fpsLimit`, `multitouch`, `restart`, `exit` |

Touch and keys:

```murka
create.Circle("Dot", 0, 0, 30)

func update(dt)
    if touch.pressed then
        Dot.xy = touch.x, touch.y        # follow the first finger
    end
end

func input(event)                        # raw events: "down", "move", "up", "key"
    if event.type == "key" then
        print("key:", event.key)         # "space", "enter", "a"..."z", "back", ...
    end
end
```

- `touch.x`/`touch.y` are world coordinates. `touch[i]` is `nil` when fewer fingers are down.
- Multitouch is on by default; `game.multitouch = false` turns it off.
- `game.paused = true` stops physics, `update`, animations, smooth changes, `wait` and sounds;
  touch handlers still run, so a button can resume the game.

### 6.7 Save data, sounds, camera, drawing

```murka
var best = load.data("best", 0)        # 0 if nothing is saved
save.data("best", best + 1)            # numbers, texts, bools, nil, lists, maps

load.audio("Music", "sounds/music.ogg")
audio.play("Music", true)              # repeat
Music.volume.smooth = 30, 2            # 0-100

create.Square("Hero", 0, 0, 80, 80)
camera.follow("Hero")
camera.smooth = 0.3
camera.limit.left = -1000

func draw()
    draw.fixed = true
    draw.rect(-300, 600, 200, 20, RGB(0, 255, 0))
end
```

- If an object and a sound share a name, the bare name is the object: write `audio.Name`.
- `Music.pause` pauses every copy; `Music.resume` goes on; `play` after `pause` starts a new copy.
- Sounds go on across scene changes. `game.paused` pauses them too.
- `camera.x`/`camera.y` stop following; `camera.zoom` 2 = twice as big; `camera.reset` returns to
  (0, 0), zoom 1. `camera.smooth = 0.3` is a setting, not a smooth change.
- `draw.rect` uses the top-left corner and goes right and **down**. Colors and line width may be
  left out (white, 1).
- Saved values are written at the end of the frame. Objects, functions and pictures cannot be
  saved.
- Short sounds overlap; music restarts. At most 32 sounds at once.
- `draw()` must not change the game. Drawings last one frame.

Scenes and globals:

```murka
global level = 1                    # survives scene changes
create.Square("Next", 0, 0, 300, 100)

func pressed("Next")
    level += 1
    scene.switch("Level2")          # scenes are made in the editor (New scene)
end
```

- `scene.reload()` starts the current scene again; `scene.preload(name)` prepares a scene.
- `save.all()` saves every global under its own name; `load.data("level")` reads it back.

### 6.8 Physics

```murka
create.Square("Ground", 0, -500, 720, 40).type = static
create.Square("Player", 0, 0, 80, 80)
Player.type = dynamic
Player.body.canRotate = false
create.Circle("Coin", 0, -300, 25)
Coin.type = static
Coin.body.sensor = true

func collision("Player", "Coin")
    destroy.object(event.other)
end

func update(dt)
    if Player.isGrounded and touch.pressed then
        Player.jump(600)
    end
end
```

| Item | Meaning |
|------|---------|
| `type` | `dynamic` (falls), `static` (never moves), `kinematic` (moved by code; set `body.shape`), `nil` |
| `move(dx, dy)` | move and stop at walls; `x = ...` teleports |
| `jump(speed)` | upward speed, pixels per second (dynamic only) |
| `isGrounded`, `isTouching(...)` | touching checks |
| `gravity`, `game.gravity` | percent |
| `body.canRotate`, `body.friction` (0–200, 60), `body.bounce` (0–100, 0), `body.sensor`, `body.rounding` | body settings |
| `body.shape` | `auto` (picture outline / box / circle), `box`, `circle`, `texture`, `collision` (with or without quotes: `body.shape = box`), `nil` |
| `collision` | `load.collision("collisions/x.mcol")`; `collision.flipX` |
| `groundCheck.distance` (2), `groundCheck.angle` (45) | how `isGrounded` looks for ground |

Collisions need at least one dynamic object. A collision event runs once when touching starts.

- `move` stops at walls and slides along them; a kinematic object carries what stands on it.
  `move` of a physics object happens in the next physics step.
- `jump` does not check the ground: write `if isGrounded then jump(500) end`.
- A sensor touches (events, `isTouching`) but never pushes. A dynamic sensor falls through the
  floor, so pickups are usually `static` sensors.
- 100 pixels are one physics meter; gravity 100 is 980 pixels per second², down.
- **Run with collision outlines** (long press on **Run**) shows every body.

### 6.9 Text, shake

```murka
create.Text("Score", 0, 500, 1, RGB(255, 255, 255), "Score: 0")
Score.fixed = true
Score.text = 42                    # any value is shown like print shows it
Score.font = load.font("fonts/pixel.ttf")
Score.shake(10, 8, 0.5)            # magnitude px, shakes per second, seconds
camera.shake(30, 6, 1)
```

Text `scale` 1 = 32-pixel letters; `\n` = new line; no wrapping; `size` = measured box. Shakes are
only visual.

### 6.10 Animations

```murka
create.Animation("Run", "pictures/cat_run1.png", "pictures/cat_run2.png")
create.Picture("Cat", 0, 0, "pictures/cat_sit.png", 128, 96)
Cat.animation.play("Run", 12, true)     # name, frames per second, loop
```

`stop`, `pause`, `resume`, `speed`, `loop`, `name` (`nil` when nothing plays). `play` of the playing
animation does not restart it. Setting `texture` stops it.

### 6.11 Scroll and Joystick

```murka
create.Scroll("Shop", 0, 0, 600, 800)
Shop.fixed = true
for i in range(10) do
    create.Square("Item", 0, 300 - i * 150, 500, 120)
end
Shop.objects = "Item"                  # live: also items made later

func released("Item")
    if not event.scrolled then
        print("tapped", event.object.y)
    end
end

create.Square("Cat", 0, 0, 80, 80)
create.Joystick("Move", -200, -450, 300, 300, 100)
Move.fixed = true
Move.type = dynamic                    # fixed, dynamic, following

func update(dt)
    Cat.move(Move.direction.x * 300 * dt, Move.direction.y * 300 * dt)
end
```

- Scroll: `objects`, `direction` (`vertical`, `horizontal`, `both`), `deadzone` (10), `momentum`,
  `scroll.x`, `scroll.y`, `scroll.maxX`, `scroll.maxY`, `color`, `texture`, `fixed`.
- Joystick: `type`, `radius`, `deadzone` (10), `strength` (0–100), `direction.x/.y` (−1..1),
  `angle` (0 = up, clockwise), `active`, `color`, `alpha`, `texture`, `knob.color`,
  `knob.texture`, `knob.size`, `fixed`, `visible`.
- Neither is `fixed` by default. Inside a class write `type = "fixed"` for a joystick.
- Scroll members keep their normal coordinates (where they are when the scroll is at its start).
  A finger on a member presses it at once; when the finger moves farther than `deadzone`, the
  scroll takes it and the member gets `released` with `event.scrolled == true`.
- Scroll members cannot be scrolls, joysticks or physics objects.
- A joystick keeps its finger until it lifts. Two joysticks work at the same time.
- The scene editor's **+ Add → Joystick** writes `fixed = true` for you.

### 6.12 Screen and orientation

```murka
create.Square("PauseButton", 0, 0, 80, 80)
PauseButton.fixed = true

func update(dt)
    PauseButton.x = screen.width / 2 - 60
    PauseButton.y = screen.height / 2 - 60
end
```

With **Auto** orientation, `screen.width`, `screen.height` and `screen.orientation` change when
the phone turns. There is no callback.

### 6.13 Groups

```murka
create.Square("PlayButton", 0, 0, 300, 100)
create.Text("Title", 0, 300, 2, RGB(255, 255, 255), "My Game")
create.Group("Menu", PlayButton, Title)    # names (bare or in quotes) or objects
Menu.x += 300                              # every object moves 300 px right
Menu.alpha.smooth = 0, 0.5                 # every object fades out
create.Group("Coins", "Coin")              # every Coin, also ones made later

pressed("Menu")                            # any object of the group
    print(event.object.name)
end
```

- A group sets `visible`, `alpha`, `color`, `x`, `y`, `xy` (and their `.smooth`) on every object.
  `x`/`y` move all by the same amount; reading gives the first object's value. Other things: `for o
  in Menu.objects do o.rotation = 45 end`.
- `Menu.objects` (list; `= nil` empties it), `Menu.add(...)`, `Menu.remove(...)`, `Menu.count`,
  `find.group("Menu")`, `destroy.group("Menu")` (destroys its objects too).
- A group is not an object (not drawn) and ends with its scene. `=` on an empty group does
  nothing; reading from it (also `Menu.x += 5`) is an error.
- An object and a group with one name: the bare name is the object (warning); `group.Shop` is the
  group.

---

## 7. Project files

| File | Contents |
|------|----------|
| `project.mproj` | settings: `name`, `package`, `version`, `versionCode`, `mainScene`, `scenes`, `display` (`width`, `height`, `orientation`, `stretch`: `"expand"`/`"keep"`/`"stretch"`), `game`, `physics`, `rendering` (`clearColor`, `defaultFilter`: `"linear"`/`"nearest"`), `icon`, `exportExclude` |
| `*.murka`, `*.mpl` | scripts |
| `*.mscn` | optional scene files (lists of `node Name: Kind` blocks); the editor writes scenes as code instead |
| `collisions/*.mcol` | collision shapes |
| `icon.png` | the game icon |
| `export/` | files built on a computer; never packed into a game |

Example `project.mproj`:

```text
mproj 1

name = "Cat Tap"
package = "com.yourname.cattap"
version = "1.0.0"
versionCode = 1
mainScene = "Main"
scenes = {Main: {script: res("main.murka")}}
scriptExtension = ".murka"
display = {width: 720, height: 1280, stretch: "expand", orientation: "portrait"}
game = {gravity: 100.0, timeScale: 1.0, fpsLimit: 60, multitouch: true}
rendering = {defaultFilter: "linear", clearColor: "#1d1d26"}
```

- The editor writes this file; you rarely edit it by hand.
- `stretch`: `"expand"` (default; the longer side shows more), `"keep"` (black bars), `"stretch"`.
- `defaultFilter = "nearest"` keeps pixel art sharp.
- A `.mscn` scene file is used when a scene has `file: res("name.mscn")`. Its objects are made
  before the scene script runs.
- Save data lives in the game's private storage (`save.msav`); you do not open it.

Scenes in `project.mproj`:

```text
scenes = {Main: {script: res("main.murka")}, Level1: {script: res("Level1.murka")}}
```

---

## 8. Desktop runner: murka (Linux)

```sh
murka run path/to/game                     # in a window (mouse = finger, Backspace = Back, F2 = outlines, Esc = quit)
murka run --headless --frames 120 path/to/game
murka run --screenshot shot.png path/to/game
murka check path/to/game                   # compile and check without running
murka script file.murka                    # language only, no engine
murka keygen mykey.p12                     # make a signing key
murka export --keystore mykey.p12 path/to/game          # APK into path/to/game/export/
murka export --aab --keystore mykey.p12 path/to/game    # AAB
```

Options: `--size WxH`, `--debug-physics`, `--gles`, `--no-timeout`, `--continue-on-error`,
`--save-dir DIR`, `--input FILE`, `--lang en|ru|uk`. Export on a computer needs the player
template and engine libraries (see `murka --help`).

---

## 9. Limits

Android 8.0+, arm64-v8a and armeabi-v7a. 60 physics steps per second. 32 sounds at once. Pictures
PNG/JPEG up to 16384 px a side. Fonts TTF/OTF; no text wrapping; no Arabic, Indic scripts or color
emoji. Script timeout 5 s in editor runs. 1000 nested calls. Names: letters of any language, digits, `_`.
Collision files: 256 shapes, 1000 points per polygon. Signing keys: RSA 2048+. No 3D, no
`draw.text`.

---

## 10. Common errors

| Message (beginning) | Fix |
|---------------------|-----|
| `expected 'then' ...` / `expected 'do' ...` | add `then` after `if` conditions, `do` after `while`/`for` |
| `... has no matching 'end'` | add the missing `end` |
| `undefined name 'X' (did you mean ...)` | fix the typo (case matters); math needs `math.` |
| `missing parentheses: inside an expression write wait(2)` | inside an expression calls need `( )`; without them only on a line of its own |
| `wait 2 then: a call does not start a block` | write the next lines below `wait 2` |
| `'Кот.x' is a value, not an action` | `Кот.x = 5` |
| `... looks like the keyword 'then', but its letter 'е' is Cyrillic` / `... it looks like 'count'` | a look-alike letter: type it again on the English keyboard |
| `every needs a time and do` / `unknown time unit` | `every 1 s do ... end`; units `ms s m h` |
| `every can be written only at the top level ...` | move `every` to the top level or `ready()` |
| `group 'Menu' has no objects` / `a group cannot set 'rotation'` | add objects first / use a loop over `Menu.objects` |
| `this line does nothing` | use the value in an `if` or an assignment |
| `only fields, constants, methods and property settings are allowed in a class body` | move code into `func ready()` |
| `'type' is a built-in name ...` | write `self.type = ...` in methods |
| `field 'x' ... clashes with property 'x'` | rename the field |
| `... is out of range for 'alpha' (0 to 100)` | use a value in the range |
| `there is no object named 'X' in this scene` | create it first; check with `find.object("X") != nil` |
| `object 'X' was destroyed` | check `obj.exists` |
| `cannot add string and int` | `f"Score: {score}"` |
| `wait does not work in update(dt)` | wait in top-level code, `ready()` or handlers |
| `draw.rect can only be used inside func draw()` | move it into `func draw()` |
| `list index ... is out of range` / `map has no key` | check `len(...)`; use `m.get(key, default)` |
| `jump works only on dynamic objects` | `obj.type = dynamic` |
| `script timeout` | add `wait(...)` inside endless loops |
| `there is no picture '...' in the project` | use the full path: `"pictures/cat.png"` |

Two typical mistakes:

```murka
# Wrong: a text plus a number
var score = 3
print("Score: " + score)
```

```murka
# Right
var score = 3
print(f"Score: {score}")
```

```murka
# Wrong: then is missing
var hp = 5
if hp > 0
    print("alive")
end
```

```murka
# Right
var hp = 5
if hp > 0 then
    print("alive")
end
```

Not working as expected?

- Tap does nothing: check the name, covering `fixed` objects, `visible`.
- Object does not fall: `type = dynamic` and a `static` floor.
- Score moves with the camera: `fixed = true`.
- `volume = 0.5` is almost silent: volume is percent (`50`).
- Cannot update a published game: same key and password, higher **Version code**.

---

## 11. FAQ

- **Do I need a computer?** No.
- **Can I sell my game?** Yes, under any license.
- **Can people read my code in the APK?** Yes, scripts are packed as text.
- **How do I move a project?** **Export project (.zip)**, then **Import project (.zip)**.
- **How do I keep the score between scenes?** A `global` variable; between game starts:
  `save.data` / `load.data`.
- **Why does Back not close my game?** Add `func back() game.exit end`.
- **What if I lose my signing key?** You cannot update games signed with it. Keep copies.
- **Can I mix `.murka` and `.mpl`?** Yes.
- **How do I make a button?** A shape, picture or text with `fixed = true` and
  `func pressed("Name") ... end`.
- **Can names be in Russian or Ukrainian?** Yes: objects, variables, functions, classes, scenes
  and files (`Кот.x = 100`).
- **How do I change many objects at once?** `create.Group("Menu", A, B)`, then
  `Menu.visible = false`.
- **How do I make many enemies?** Create them in a loop with one name, then use
  `func collision("Player", "Enemy")`, `Enemy[i]` or `find.objects("Enemy")`.
- **Why is my game faster on one phone?** Multiply speeds by `dt`, or move things in `hold` /
  `physicsUpdate` (60 times a second everywhere).
- **Where do errors go in an exported game?** To the log; the game goes on.

---

## 12. Planned: visual programming

A visual programming mode (blocks or nodes instead of text) is planned. It is not available yet.
