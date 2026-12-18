# MurkaEngine User Manual (Full)

This is the full manual of MurkaEngine. It explains everything step by step, for people who have
never written a program. It is also a complete reference: every command of the language and every
part of the engine is described here.

There is also a short version: the **Compact manual** ([`compact.md`](compact.md)). It has the same topics in
fewer words.

---

## 0. How to read this manual

### 0.1 Who this manual is for

You want to make games on your Android phone. You may have never written code before. That is
fine. Read sections 1 to 3 first. They show how to install the editor and how to make a first game.
Then read the other sections when you need them.

If you already know another programming language (Lua, Python, JavaScript, GDScript), you can read
section 5 (the language) quickly and look at the tables.

### 0.2 Words used in this manual

| Word | Meaning |
|------|---------|
| editor | The MurkaEngine app on your phone. You make games in it. |
| project | One game: a folder with all its files (code, pictures, sounds). |
| script | A text file with code. Its name ends with `.murka` or `.mpl`. |
| MurkaPL | The programming language of MurkaEngine. You write scripts in it. |
| scene | One screen of the game: a menu, a level, a "game over" screen. |
| scene script | The script that runs when its scene starts. |
| object | Anything you see or touch in the game: a square, a picture, a text, a button. |
| property | A value of an object, for example its position `x` or its transparency `alpha`. |
| picture | An image file (PNG or JPEG). In code a loaded picture is called a **texture**. |
| finger, tap | A touch on the screen. A tap is a short touch. |
| run | Start the game to try it. |
| export | Make an app file (APK or AAB) of your game for other people. |

### 0.3 How code is shown

Code is always shown in a box like this:

```murka
print("Hello!")
```

Some boxes show **how to write** something, with words in place of real values. For example
`obj.alpha = percent` means: write the name of an object instead of `obj` and a number instead of
`percent`. Other boxes show only a part of a program, or a file that is not a script. These boxes
are marked as text:

```text
obj.alpha = percent
```

A line that starts with `#` is a **comment**. Comments are notes for people. The game ignores them.
In this manual, comments often show what a line prints:

```murka
print(2 + 3)      # prints 5
```

Names of buttons and screens of the editor are written in **bold**, for example **Run**.

---

## 1. What MurkaEngine is

MurkaEngine is a **2D game engine and game editor that runs on Android**. You can make a whole game
on your phone: write the code, place objects, draw collision shapes, try the game, and build an app
file that other people can install.

What you get:

- **An editor app** with a code editor, a visual scene editor, a collision editor, a console and
  project settings.
- **MurkaPL**, a simple programming language. Blocks end with the word `end`. Keywords are English
  words. It looks a little like Lua and Python.
- **An engine** that runs the game: pictures, texts and fonts, sounds and music (WAV, OGG, MP3),
  touch and multitouch, physics (falling, jumping, collisions), animations, scenes, save data,
  a camera, on-screen joysticks and scrolling areas.
- **Export on the phone**: the editor builds an APK (to install) or an AAB (for Google Play). You
  do not need a computer.
- **A desktop program** `murka` for Linux computers. It runs the same games in a window. It is
  useful if you also work on a computer. You do not need it.

Games you make with MurkaEngine are yours. You may publish them under any license, also as
closed-source and commercial games. (MurkaEngine itself is free software under the GPLv3 license
with additional terms; see **About** in the editor.)

Important ideas in one place:

- The center of the screen is the point (0, 0). `x` grows to the right. `y` grows **up**.
- Sizes and positions are in **pixels** of the game's design size (720 × 1280 for a portrait game,
  1280 × 720 for a landscape game). The engine scales the game to every phone screen.
- Angles are in **degrees**. A positive angle turns **clockwise**.
- Transparency (`alpha`), volume and gravity are in **percent** (0 to 100; gravity 100 = normal).
- Every object has a **name**. You use the name in code: `Player.x = 50`.

---

## 2. Installing the editor

### 2.1 What you need

- An Android phone or tablet with **Android 8.0 or newer**.
- A 64-bit (arm64-v8a) or 32-bit (armeabi-v7a) ARM processor. Almost all phones have one of these.
- Some free space for the app and your projects.

### 2.2 Install the app

MurkaEngine is installed from an **APK file** (an Android app file).

1. Download the MurkaEngine APK from an official source of MurkaEngine (the Telegram channel or
   GitHub; the editor's home screen also has links to both).
2. Open the downloaded file on the phone.
3. Android may ask you to allow installing apps from this source (**Install unknown apps**). Allow
   it for the app you used to open the file (for example your browser or file manager).
4. Tap **Install**.
5. Open **MurkaEngine** from your app list.

On the first start the editor uses the language of your phone if it is Russian or Ukrainian.
Otherwise it uses English. You can change the language later in the app settings (section 4.14).

### 2.3 Updating

Install a newer APK over the old one. Your projects stay.

Note: projects stored **In the app** (section 4.3) are deleted when you **uninstall** MurkaEngine.
Before you uninstall, export your projects as `.zip` files (section 4.15).

---

## 3. Your first game, step by step

In this section you make a small game: a cat on the screen. When you tap the cat, it grows for a
moment, and a text counts your taps.

### 3.1 Create a project

1. Open MurkaEngine. On the home screen tap **Create project**. (If you already have projects,
   tap **Projects**, then **Create project**.)
2. In **Project name**, type `Cat Tap`.
3. **Package name** is filled in for you. Keep it for now. (Section 4.3 explains it.)
4. **Storage**: keep **In the app**.
5. **Orientation**: choose **Portrait** (the phone is held upright).
6. Keep the other settings.
7. Tap **Create**.

The project opens in the **code editor**. It already has one script, `main.murka`, with this code:

```murka
# The main scene. Code at the top level runs once when the scene starts;
# a `func update(dt)` here would run every frame.

create.Text("Title", 0, 0, 1.5, "#ffffff", "Hello, MurkaEngine!")
```

### 3.2 Run it

Tap **Run** (the play button at the top). The game starts. You see the text "Hello, MurkaEngine!" in
the middle of the screen. Press the phone's **Back** button (or use the Back gesture) to return to
the editor.

What the line means:

- `create.Text(...)` makes a text object.
- `"Title"` is the object's name.
- `0, 0` is the position: the center of the screen.
- `1.5` is the size of the letters (1 = normal).
- `"#ffffff"` is the color (white).
- `"Hello, MurkaEngine!"` is the text that is shown.

### 3.3 Add a picture

You need a picture of a cat (a PNG or JPEG file on your phone).

1. Tap the menu button (☰) at the top left. The **project menu** (drawer) opens.
2. Tap **Import resource**.
3. Choose the picture file.
4. The dialog suggests the folder `pictures/`. Change the **File name** to `cat.png` (keep the real
   extension of your file: `.png` or `.jpg`).
5. Tap **Import**.

The picture is now in your project as `pictures/cat.png`.

### 3.4 Write the game

Replace all the code in `main.murka` with this code:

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

Tap **Run**. Tap the cat. The cat grows and shrinks, and the text counts your taps. The cat also
turns slowly all the time.

### 3.5 What each part does

```murka
create.Text("Title", 0, 400, 1.5, "#ffffff", "Tap the cat!")
```

This makes a text named `Title`, 400 pixels above the center.

```murka
create.Picture("Cat", 0, 0, "pictures/cat.png")
```

This makes an object named `Cat` that shows the picture. It is at the center of the screen.

```murka
var taps = 0
```

This makes a **variable** named `taps`. A variable is a named box for a value. It starts at 0.

```text
func pressed("Cat")
    ...
end
```

This is an **event handler**. The code between `func pressed("Cat")` and `end` runs every time a
finger touches the object named `Cat`.

- `taps += 1` adds 1 to `taps`.
- `Title.text = f"Taps: {taps}"` changes the shown text. `f"..."` is a text with values inside
  `{ }`.
- `Cat.scale.smooth = 1.3, 0.1` makes the cat 1.3 times bigger, smoothly, in 0.1 seconds.
- `wait(0.1)` waits 0.1 seconds. The game goes on meanwhile.
- `Cat.scale.smooth = 1, 0.1` makes the cat normal size again.

```text
func update(dt)
    Cat.rotation += 30 * dt
end
```

`update` is a **callback**: the engine calls it again and again, once per frame (many times a
second). `dt` is the time since the last frame, in seconds. `30 * dt` per frame means 30 degrees
per second.

### 3.6 If something goes wrong

- If the code has a mistake, the code editor underlines it with a wavy line. The bar under the
  editor shows **Errors: 1**. Tap the bar or the mark next to the line to read the message.
- If the game stops with an error while it runs, you see an error screen with the message, the file
  and the line. Tap **Back to editor**. The editor opens the file at that line.
- Section 10 lists common errors and how to fix them.

### 3.7 Next steps

- Read section 4 to learn the editor.
- Read section 5 to learn the language step by step.
- Read section 6 to learn what the engine can do: physics, sounds, scenes, and more.
- Look at the complete examples in section 13.

---

## 4. The editor

### 4.1 Home screen

The home screen shows the MurkaEngine logo and these items:

| Item | What it does |
|------|--------------|
| **Create project** | Shown when you have no projects. Opens the "Create project" screen. |
| **Projects** | Shown when you have at least one project. Opens the project list. |
| **Settings** | The app settings (section 4.14). |
| **Telegram channel** | News and updates. Opens the link in another app. |
| **GitHub** | The source code of MurkaEngine. Opens the link in another app. |
| **About** | Version, license and the list of third-party software. |

### 4.2 Project list

The project list shows a card for every project: its name and when it was opened or created. Tap a
card to open the project.

Each card has a menu (⋮) with:

- **Rename**: change the name shown in the list.
- **Export as .zip**: save a copy of the whole project as one `.zip` file (section 4.15).
- **Delete**: for a project **In the app**, this deletes all files of the project. This cannot be
  undone. For a project **In a folder**, the project only leaves the list (**Remove from list**),
  and its folder stays on your phone. An extra check box, **Also delete the project folder and
  everything in it**, deletes the files too.

The top bar has **Import project (.zip)** (section 4.15). The **Create project** button makes a
new project.

If a project shows **No access to the folder** or **Folder not found**, MurkaEngine cannot reach its
folder (for example after reinstalling, or the memory card is not inserted). Tap the project and
use **Choose folder** to choose the project folder again. The folder must contain `project.mproj`.

### 4.3 Creating a project

The **Create project** screen has these fields:

| Field | Meaning |
|-------|---------|
| **Project name** | The name of your game. It cannot be empty. |
| **Package name** | The game's id on the phone and in Google Play, like `com.yourname.cattap`. Two or more parts with dots between them. Each part starts with a Latin letter. Only `a-z`, `A-Z`, `0-9` and `_`. The editor proposes one from the project name. |
| **Storage** | **In the app** (default) or **In a folder…**. |
| **Orientation** | **Portrait**, **Landscape** or **Auto**. |
| **Max FPS** | The most frames per second: a slider from 10 to 144, and **Unlimited** at the end. |
| **Coding mode** | **Text** (the only mode today; **Visual** is marked as coming soon). |
| **Script file extension** | `.murka` or `.mpl`, for new script files. Both always work. |

**Storage:**

- **In the app**: fast and private. The files are inside MurkaEngine. They are **deleted when you
  uninstall MurkaEngine**. Export the project as a `.zip` to keep a copy.
- **In a folder…**: you choose a folder on the phone. That folder becomes the project folder. Other
  apps and a computer can see the files. They stay after you uninstall MurkaEngine.
  - If the folder already has a project (`project.mproj`), the editor offers **Add project** (add
    it to your list without changes) or **Choose another folder**.
  - If the folder has other files, the editor asks first (**The folder is not empty**). Then it adds
    `project.mproj` and the main script next to them. Nothing that is already there is changed or
    deleted. Tap **Create here** to continue.

**Package name warnings.** `com.example...` works for testing, but Google Play does not accept it.
Choose your own name before you publish, for example `com.yourname.cattap`. Package names are
usually all lowercase.

**Orientation:**

- **Portrait**: the game is taller than wide. Design size 720 × 1280.
- **Landscape**: the game is wider than tall. Design size 1280 × 720.
- **Auto**: the game turns with the phone (unless the phone's rotation lock is on). The design size
  turns too: 720 × 1280 in portrait, 1280 × 720 in landscape. Your code reads `screen.width`,
  `screen.height` and `screen.orientation` to place things (section 6.21).

You can change all these settings later in **Project settings** (section 4.13).

A new project has one scene, `Main`, with the script `main.murka` (or `main.mpl`). The script shows
the text "Hello, MurkaEngine!".

### 4.4 The workspace and the code editor

When you open a project, you see the **workspace** with the code editor.

**Top bar:**

| Button | What it does |
|--------|--------------|
| ☰ | Opens the project menu (drawer). |
| (title) | The name of the open file. |
| **AI assistant** | Not available yet (a message says so). |
| **Save** | Saves all changed files. |
| **Run** | Saves the changed files and runs the game. A **long press** shows more options (section 4.8). |

**Under the editor:**

- **Undo** and **Redo**.
- The problems bar: **No problems**, or **Errors: n · Warnings: m**. Tap it to see the list of all
  problems in the project. Tap a problem to go to its line.
- **Console**: opens the console (section 4.9).

**Code editor features:**

- Colors for keywords, texts, numbers and comments (syntax highlighting).
- Line numbers.
- Errors and warnings are checked while you type (a short moment after you stop). They get a wavy
  underline and a mark next to the line number. Tap the mark to read the full message with hints.
- No automatic word wrap: long lines scroll sideways.
- **Auto-indent** is off by default. Turn it on in the app settings (section 4.14). When it is on,
  the next line after `if ... then`, `func ...`, `for ... do` and similar lines starts further to
  the right.
- Files of up to 4 MB open in the code editor. Files that are not text (pictures, sounds) do not
  open in it.

You can have several files open with unsaved changes at the same time. The project menu marks
files with unsaved changes with a dot (•).

### 4.5 The project menu (drawer)

Tap ☰ to open the project menu. It has these parts, from top to bottom:

| Part | What it does |
|------|--------------|
| **Scenes** | The scenes of the project. The main scene is marked with a star. Tap a scene to open it in the visual scene editor. The **New scene** button makes a new scene (section 4.10). |
| **Files** | The files and folders of the project. Tap a file to open it. **New file** and **New folder** buttons. |
| **Import resource** | Copies a file (picture, sound, font, anything) from the phone into the project (section 4.6). |
| **Visual scene editor** | Opens the scene editor (section 4.11). |
| **Collision editor** | Opens the collision editor (section 4.12). |
| **Project settings** | Settings of this game (section 4.13). |
| **App settings** | Settings of the editor (section 4.14). |
| **Leave project** | Closes the project and goes back. If files have unsaved changes, it asks **Save changes?** with **Save** and **Don't save**. |

**Files:**

- Folders open and close in place when you tap them.
- Every file and folder has a menu (⋮): **Rename** and **Delete**. Folders also have **New file**
  and **New folder**. Deleting asks first and cannot be undone.
- A new script name without an extension gets the project's extension (`.murka` or `.mpl`).
- Hidden files and the `export/` folder are not shown.
- Text files open in the code editor: `.murka`, `.mpl`, `.mscn`, `.mproj`, `.mcol` (menu
  **Open as text**), `.txt`, `.json` and others.
- A `.mcol` file opens in the collision editor when you tap it.

### 4.6 Importing resources

**Import resource** copies a file from your phone into the project.

1. Tap **Import resource** in the project menu.
2. Choose a file in the system file picker.
3. The **Import resource** dialog shows:
   - **File name**: the name in the project. You can change it.
   - **Folder in the project**: the editor suggests `pictures/` for pictures, `sounds/` for sounds
     and `fonts/` for fonts. Empty means the project folder itself.
4. Tap **Import**.

If a file with the same name already exists there, you can choose **Keep both** (the new file gets
a number, for example `cat_2.png`) or **Replace**.

In code you use the path from the project folder, with `/` between folders:
`load.texture("pictures/cat.png")`. Names are case-sensitive: `Cat.png` and `cat.png` are
different files.

File and folder names may use letters of any language: `load.texture("картинки/кот.png")` works.
These characters cannot be in a new name: `/ \ : * ? " < > |`. A name also cannot start or end
with a space or a dot, and names that Windows reserves (`CON`, `NUL`, `COM1`, ...) are refused.
When you import a file whose name has such a character, the editor puts `_` in its place.

Supported file types:

| Kind | Formats |
|------|---------|
| Pictures | PNG, JPEG |
| Sounds and music | WAV, OGG, MP3 |
| Fonts | TTF, OTF |

### 4.7 Saving and autosave

- **Save** writes every changed file into the project.
- **Autosave** runs every 2 minutes and when the app goes to the background. Autosave does **not**
  overwrite your files. It keeps a separate copy inside the editor.
- If you open a project and the autosave is newer than your last save (for example the phone turned
  off), the editor asks: **Unsaved work found**. Choose **Last manual save** or **Last autosave**.
  The other one is deleted.
- **Run** and export save the changed files first.

### 4.8 Running the game

Tap **Run** to try the game. **Run** first saves all changed files. Then the game starts from the
**main scene** (also when you are in another scene in the scene editor).

**Long press on Run** opens a small menu:

- **Run**: the normal run.
- **Run with collision outlines**: the same run, but the outline of every physics body is drawn
  over the game (static bodies green, kinematic blue, moving bodies pink, sleeping bodies gray).
  This helps to see collision shapes. The choice is not remembered.

The **Run** button exists in the code editor, the scene editor and the collision editor.

**During a run:**

- The phone's **Back** button returns to the editor, **if your game has no `func back()`**. If your
  game has one, Back calls it instead (section 6.9). Exported games never return to an editor.
- If a script error happens, the game stops and shows an error screen: **The game stopped because
  of an error**, with the message, the file and line, hints and **Called from** (the call trace).
  Tap **Back to editor**. The editor opens the file at the line of the error.
- A loop that never ends and never waits (for example `while true do end`) stops with a
  "script timeout" error after 5 seconds. This protects you from a frozen game.

### 4.9 Console, problems and errors

**Console.** Tap **Console** under the code editor. The console shows:

- the output of `print(...)` from the last run;
- the engine's messages (warnings, errors).

The console keeps the text after the game closes, and also after the app restarts, until the next
run. **Clear** empties it. **Copy** copies the text. Tap a message with a file and line (like
`main.murka:12`) to jump to that line.

If the last run stopped with an error, the console shows **The last run stopped with an error**.

**Problems.** The editor checks all scripts of the project while you type. The bar under the editor
shows the count. The list (tap the bar) shows each problem with the file and the line. Tap one to
jump there.

**How an error message looks.** Messages have the file, line and column, the message, the line of
code with a mark under the problem, and often hints:

```text
main.murka:2:1: error: undefined name 'Plyaer' (did you mean 'Player'?)
    2 | Plyaer.x = 5
      | ^^^^^^
```

Hints are lines that start with `usage:` (how to write it), `example:` (real code) and `note:`.
The language of the messages follows the editor's language (English, Russian or Ukrainian). The
words `error:` and `warning:` stay in English.

- An **error** must be fixed. The game does not start (compile error) or stops (run-time error).
- A **warning** is a hint that something may be wrong. The game still runs.

### 4.10 Scenes

A **scene** is one screen of the game: a menu, a level, a "game over" screen. Each scene has a
name and a **scene script**. The script's top-level code runs when the scene starts.

In the project menu, the **Scenes** part lists the scenes:

- Tap a scene to open it in the visual scene editor.
- The menu (⋮) of a scene has **Set as main scene** (the game starts with the main scene) and
  **Open script**.
- **New scene**: type a name (letters of any language, digits and `_`, starting with a letter or
  `_`: `Level1`, `Уровень1`). The editor makes a script file with that name (for example
  `Level1.murka`) and adds the scene to `project.mproj`.

If `project.mproj` is open in the code editor with unsaved changes, scene changes are refused:
**Save or undo the changes of project.mproj first**.

In code, `scene.switch("Level1")` goes to another scene (section 6.16); `scene.switch("Уровень1")`
works the same way.

### 4.11 The visual scene editor

The scene editor shows a scene and lets you place objects with your fingers. It is always shown in
landscape.

**Important:** the scene editor **writes code**. Every object you add is a `create...` line in the
scene script. Every change (move, resize, color, ...) changes that line or a property line under
it. You can see and edit the same code in the code editor. There is no separate scene file.

**What the scene editor shows.** It shows the objects made by `create` lines at the **top level**
of the scene script (not inside a `func`, `if`, `for`, ...), when the name is a text in quotes and
`x`, `y` are plain numbers. Objects made in other ways (in loops, in functions, with computed
names) are not shown. A chip says, for example, **3 objects made in code aren't shown**. Tap it to
see them, with the line numbers.

**Top bar:**

| Button | What it does |
|--------|--------------|
| Back | Leaves the scene editor. |
| Scene name | Choose another scene. The main scene is marked. |
| **Layers** | Shows or hides the Layers panel. |
| **Undo**, **Redo** | Undo or redo scene changes. |
| **Snap to grid** | On: moving snaps to the grid, rotating snaps to 15°. |
| **Grid** | **Show grid** and the grid size (8, 16, 32, 64, 128 px). |
| **Errors** | The number of errors. Tap to see the problem list. |
| Code | **Open the script in the code editor**. |
| **Save**, **Run** | As in the code editor. |

For projects with **Auto** orientation there is also a button to show the portrait or the landscape
frame.

**The canvas:**

- The dashed frame is what the player sees at the start (**Visible on every screen**). Phones with
  other screen shapes may show more on the sides.
- Tap an object to select it. Tap again at the same place to select the object below it.
- Drag an object to move it.
- Drag a handle of the selected object to resize it. Drag the handle above it to rotate it.
- Drag on empty space to move the view. Use two fingers to zoom.
- The zoom buttons are at the bottom left. Tap the zoom percent to fit the frame.

**"+ Add"** button (bottom left) adds a new object at the center of the view:

| Item | What it writes |
|------|----------------|
| **Square** | `create.Square(...)` |
| **Circle** | `create.Circle(...)` |
| **Text** | `create.Text(...)` |
| **Picture…** | Choose a picture of the project (or **Import…**). Writes `create.Picture(...)`. |
| **Camera** | `camera.x = ...` and `camera.y = ...` lines. Disabled when the scene already has a camera. |
| **Your classes** | An object of one of your classes: `create.class.Name(...)`. |
| **Scroll** | `create.Scroll(...)` (section 6.29). |
| **Joystick** | `create.Joystick(...)` with `fixed = true` (section 6.30). |

**Selection toolbar** (above the selected object): **Copy**, **Paste**, **Delete**, and
**More actions**: **Bring forward**, **Send backward**, **Open in code**.

**Properties panel** (right side). It shows the values of the selected object. Which fields are
shown depends on the kind of object:

| Field | Meaning |
|-------|---------|
| **Name** | The object's name. Changing it opens a rename dialog: it can also change the uses of the name in your code. |
| **X**, **Y** | Position of the center. |
| **Width**, **Height** | Size (squares, pictures, class objects, scrolls, joystick areas). **Picture size** resets a picture to its own size. |
| **Radius** | Circles; the knob travel of a joystick. |
| **Size** | The letter size of a text (its `scale`). |
| **Text** | The text of a text object. |
| **Color** | Opens a color dialog with presets, **Red**/**Green**/**Blue** sliders and **Hex**. |
| **Picture** | The picture of the object; **None**; **Import…**. |
| **Rotation** | Degrees, with buttons **Turn 15° left** and **Turn 15° right**. |
| **Alpha** | 0 (invisible) to 100 (solid). |
| **Visible** | Shown or hidden. |
| **Flip X** | Mirror the picture left to right. |
| **Physics** | **None**, **Dynamic**, **Static**, **Kinematic** (section 6.25). |
| **Collision** | (with physics) **Automatic**, **Rectangle**, **Circle**, **Picture outline (always)**, a collision file, **New collision…**, **Edit collision…** (section 6.26). |
| **Sensor** | (with physics) touches (collision events) but never pushes. |
| **Fixed on screen** | (scroll, joystick) stays in place on the screen when the camera moves. |
| **Direction**, **Deadzone (px)**, **Fling**, **Objects inside** | Scroll settings (section 6.29). |
| **Type**, **Base color**, **Base picture**, **Knob color**, **Knob picture**, **Knob size** | Joystick settings (section 6.30). |
| **Zoom** | The camera's zoom (when the camera is selected). |

A value with a lock (**Set in code, line N**) comes from code, not from a plain value. Tap it to
open the code at that line.

Other properties (rounding, gravity, fonts, `fixed` for normal objects, and so on) are set in code.

**Layers panel** (left side). It lists the objects in drawing order, in sections **Fixed (always on
top)**, **Objects** and **Scene file**. Long-press and drag a row to change the drawing order. The
eye button switches the object's **Visible** setting (it writes a `visible` line). Objects made in code are drawn in the order the
code creates them.

**Several objects with one name.** You may give several objects the same name (for example many
`Coin` objects, section 6.4). In the scene editor, only the first object of a name can have
property lines (rotation, alpha, color, visibility, physics). For the others, the panel shows a
banner and only their position, size and the values in their create line can be set. Tip: for
objects with one name, make a class (its body sets the values for every object) or use a Picture.
(This is not the same as a **group** made with `create.Group`, section 6.32. The scene editor
cannot make groups yet: write them in code.)

**Syntax errors.** If the scene script has a syntax error, the scene editor cannot change it. It
shows **The script has a syntax error** with the place, and a button to open the code.

**No script.** If the scene has no script, the editor shows **This scene has no script** and
**Create script**.

### 4.12 The collision editor

The collision editor draws **collision shapes** for a picture. The game uses them for physics
(section 6.26). Shapes are saved in a `.mcol` file in the `collisions/` folder. The collision editor
is always shown in landscape.

**Open it:**

- Project menu → **Collision editor**. It opens the last edited file, or a list of the collision
  files with **New collision…**.
- Or tap a `.mcol` file in the file list.
- Or, in the scene editor, select a physics object and choose **Collision** → **New collision…** or
  **Edit collision…**.

**New collision:**

1. Choose a **Picture** of the project (or **Import…**), or **No picture** (then type **Width** and
   **Height**).
2. **File name**: saved as `collisions/<name>.mcol`. By default it is the picture's name.
3. **Trace the outline now** (on by default with a picture): the editor traces the outline of the
   picture's non-transparent pixels at once.
4. Tap **Create**. (If a collision for this picture already exists, it is opened instead.)

**Top bar:** back, the file name (choose another file or **New collision…**), **Undo**, **Redo**,
**Snap to the grid**, **Grid** (show grid, size in picture pixels), **Show the convex pieces**,
**Problems** (the count; tap to see them), **Open as text**, **Save**, **Run**.

**The canvas** shows the picture on a checkerboard, a dashed box of the picture size, the grid and
the shapes.

**"+ Add"** adds a shape:

| Item | Shape |
|------|-------|
| **Polygon** | Any outline. Tap to add points. Tap the first point or **Done** to close it (at least 3 points). **Cancel** stops. **Remove the last point** removes one point. |
| **Rectangle** | A rectangle (can be rotated). |
| **Circle** | A circle. |
| **Capsule** | A rectangle with round ends (a "pill"). |
| **Auto…** | Traces the picture's outline (see below). |

**Editing:**

- Tap a point to select it. Drag it to move it.
- Drag the small "+" in the middle of an edge of the selected polygon to add a point there.
- Drag inside a shape to move the whole shape.
- Rectangles and capsules have handles to resize and rotate. Circles have one radius handle.
- The selection toolbar has **Duplicate**, **Delete shape**, **Delete point**, and **More**:
  **Convert to polygon**, **Bring to front**, **Send to back**.
- Tap the numbers at the bottom right to type exact values (**Edit numbers**: **X**, **Y**,
  **Width**, **Height**, **Radius**, **Rotation**), then **Apply**.
- A polygon needs at least 3 points.

**Auto…** opens a sheet with a **Detail** slider (**Less** … **More**) and a live preview. Choose
**Replace all shapes** or **Add to the shapes**, then **Apply**.

**Any shape is allowed.** Concave outlines and outlines with many points are split into convex
pieces automatically (the physics engine needs convex pieces). **Show the convex pieces** shows the
split. A polygon must not cross itself: such shapes are marked red and listed in **Problems**.

**Banners:**

- **The picture was not found**: the shapes can still be edited. **Choose picture** picks another.
- **The picture is now W×H (the shapes were made for ...)**: the picture changed size. **Scale
  shapes** scales all shapes to the new size. **Keep** changes nothing.

### 4.13 Project settings

Open **Project settings** from the project menu. Changes are saved to `project.mproj`
automatically.

| Setting | Meaning |
|---------|---------|
| **App name** | The game's name on the phone. |
| **Package name** | The game's id (see section 4.3). |
| **Version name** | The version shown to players, like `1.0.0`. |
| **Version code** | A whole number from 1 to 2100000000. **Raise it with every update you publish.** |
| **Max FPS** | The most frames per second (10 to 144, or **Unlimited**). |
| **Orientation** | **Landscape**, **Portrait** or **Auto** (see section 4.3). |
| **Background color** | The color behind the game. Default `#1d1d26`. **Reset** returns to it. The black bars on phones with another screen shape stay black. |
| **Game icon** | **Choose from gallery** or **Reset** (**Default icon**). Stored as `icon.png` (512 × 512) and used when the game is exported. |
| **Export** | **Build APK**, **Build AAB**, **Export project (.zip)** (sections 4.15 and 4.16). |

### 4.14 App settings

Open **Settings** from the home screen, or **App settings** from the project menu. Changes apply
immediately.

| Setting | Choices |
|---------|---------|
| **Language** | **English**, **Русский**, **Українська**. Changes the editor screens and the engine's error messages. |
| **Color** | **Wallpaper colors** (Android 12 or newer), **Purple**, **Blue**, **Green**, **Red**, **Orange**, **Yellow**, **Gray**. The color theme of the editor. |
| **Theme** | **System**, **Light**, **Dark**, **Black**. |
| **App icon** | **Saturn with stars**, **Saturn**, **Kitten**, **Volumetric**. The launcher may refresh, and the home screen shortcut may disappear (add it again from the app list). |
| **Code editor** → **Auto-indent** | Off by default. On: the line after `if`, `func`, `for` ... is indented. Off: Enter starts the new line at the left edge. |

### 4.15 Project zip: export and import

A project `.zip` is a copy of every project file in one file. Use it to keep a backup, or to move a
project to another phone or a computer.

**Export:** Project settings → **Export project (.zip)**, or the project card menu → **Export as
.zip**. Choose where to save the file. Signing keys are not included (section 4.17).

**Import:** Project list → **Import project (.zip)**. Choose the `.zip` file. The dialog shows
**Game name** (you can change it) and the storage choice (**In the app** or **In a folder…**).
The zip must contain `project.mproj` at its top or inside its only folder.

File names in Russian, Ukrainian and other languages are kept in both directions. A very old zip
whose names use an old DOS encoding cannot be read: the editor says **The file names in this zip use
an old encoding**. Pack the project again with 7-Zip on a computer, or with **Export project (.zip)**
in the editor.

### 4.16 Export: APK and AAB

**APK** is an app file. You can install it on your phone or send it to friends.
**AAB** (app bundle) is the file that Google Play needs to publish a game. An AAB cannot be
installed directly.

**Build an APK:**

1. Open **Project settings** and tap **Build APK**. The **Export APK** dialog opens.
2. **Processor type (ABI)**: **arm64-v8a**, **armeabi-v7a** or **Both**. Choose **Both** if you are
   not sure. (Google Play needs arm64-v8a. Many new phones run only 64-bit apps.)
3. **Build type**: **Bytecode VM**.
4. **Signing**: **Default key (for testing)**, or your own key. **Create key** makes a new key.
   **Choose key** picks a saved key. **Reset to default key** goes back to the default key.
5. Tap **Export APK**. If your key has a password, the editor asks for it (once per session).
6. The editor saves changed files, checks the scripts and builds the APK. If a script has an error,
   the export stops and lists the problems. Tap one to open its file. Fix it and try again.
7. When the APK is ready, you can choose **Save to…** or **Share**.

**Install the game on your phone:** tap **Save to…**, choose a folder (for example Downloads), then
open the saved file in the **Files** app of your phone and tap **Install**. Android may ask you to
allow the Files app to install apps (**Install unknown apps**). This is needed only once.

Possible install problems (Android describes them in its own words):

- **A game with this package is installed with a different key**: uninstall the old game first
  (its saves are lost), or export with the same key as before.
- **A newer version of this game is installed**: raise the **Version code** in Project settings, or
  uninstall the game first.
- **This phone cannot run this APK**: export for **arm64-v8a** or **Both**.

**Build an AAB:** Project settings → **Build AAB**. The **Export AAB** dialog is the same. The
result has **Save to…** and **Share**. Upload the file in the Google Play Console. Use your own key
for an AAB: the key of your first upload becomes the game's **upload key** on Google Play.

**What is inside an exported game.** All files of the project folder, except hidden files, the
`export/` folder and signing key files. Your scripts are included as text.

**Errors in an exported game.** An exported game does not stop on a run-time error. The error is
written to the log, and the game goes on. Values out of range (like `alpha = 150` computed at run
time) are set to the nearest allowed value. The messages use the editor's language at the time of
export.

### 4.17 Signing keys

Every Android app is **signed** with a key. The key proves that updates of a game come from you.

**Keep a copy of your key file and its password.** Without them **the game can never be updated**
(on phones and on Google Play). Save a copy somewhere safe, not only on this phone.

- **Default key (for testing)**: made on this phone. Fine for testing. Other phones and a
  reinstalled MurkaEngine have a different default key. Do not publish games with it.
- **Create key** (in the export dialog): type **Your name or studio**, **Key name**, **Password**
  and **Password again** (at least 6 characters). The key is RSA 2048, valid for about 27 years.
  After creating, the editor asks you to **Save a copy of the key**. Do it.
- **Signing keys** sheet (tap the key card in the export dialog): the default key and your saved
  keys. Each has a menu: **Save a copy…** and **Delete**. **Import key file…** adds a key made
  elsewhere (`.p12`, `.pfx`, `.jks`, `.keystore`; RSA keys of 2048 bits or more). If the file holds
  several keys, choose one (**Which key?**).
- MurkaEngine never saves your password. It keeps it in memory only until the app closes.
- The chosen key is remembered per project, on this phone.
- Never share your key file or its password with other people.

---

## 5. The MurkaPL language

This section teaches the language step by step. Every example is a complete script: you can put it
into `main.murka` and tap **Run**. The output of `print` appears in the **Console**.

### 5.1 Scripts, lines and comments

A script is a text file. Its name ends with `.murka` or `.mpl`. Both work the same, and you can mix
them in one project.

The engine runs a script **from top to bottom**, one line after another. One line is usually one
**statement** (one command).

```murka
print("first")
print("second")
```

- **Comments** start with `#` and go to the end of the line. The game ignores them.
- You may put two statements on one line with `;` between them: `a = 1; b = 2`.
- A long statement can continue on the next line after an operator, a comma, `(`, `[` or `{`.
- Spaces at the start of a line (indentation) do not matter to the engine. They help people read the
  code. Use 4 spaces per level.
- **Case matters.** `score`, `Score` and `SCORE` are three different names.
- Names (of variables, functions, classes, objects) use letters of **any language** (Latin,
  Cyrillic, ...), digits and `_`, and do not start with a digit: `score`, `счёт`, `рахунок2`.
  Words of the language and of the engine stay English: `if`, `create`, `x`. Texts and comments
  may use any letters too.
- MurkaEngine uses **camelCase** for names: `physicsUpdate`, `startsWith`, `isGrounded`. Use the
  same style for your names: `playerSpeed`, `bestScore`.

```murka
# This is a comment
var total = 10 +
    20 +
    30
print(total)    # prints 60
```

Names in Russian or Ukrainian work like any other names:

```murka
var скорость = 200
create.Square("Кот", 0, 0, 100, 100)
Кот.x = скорость
print(Кот.x)    # prints 200.0
```

**Careful with look-alike letters.** Some Cyrillic letters look exactly like Latin ones: `х` and
`x`, `с` and `c`, `а` and `a`, `е` and `e`, `о` and `o`, `р` and `p`. If you type `Кот.х = 5` with a
Cyrillic `х`, the error says which letter is Cyrillic. Switch the keyboard to English and type that
letter again.

### 5.2 Values and types

Every value has a **type**:

| Type | Values | Examples |
|------|--------|----------|
| `nil` | "nothing", no value | `nil` |
| `bool` | yes or no | `true`, `false` |
| `int` | whole numbers | `42`, `-7`, `1_000_000`, `0xFF`, `0b1010` |
| `float` | numbers with a decimal point | `3.14`, `0.5`, `1e3` |
| `string` | text | `"hello"`, `'hello'` |
| `list` | an ordered list of values | `[1, 2, 3]` |
| `map` | a table of keys and values | `{name: "Murka", lives: 9}` |
| `range` | a row of whole numbers | `range(10)` |
| `func` | a function | `print` |
| class name | an object of a class | `Player` objects |

`type(value)` gives the type name as a text:

```murka
print(type(5))          # int
print(type(2.5))        # float
print(type("cat"))      # string
print(type([1, 2]))     # list
print(type(nil))        # nil
```

Notes about numbers:

- A float needs a digit before the point: write `0.5`, not `.5`.
- `_` in numbers is only for reading: `1_000_000` is one million.
- `int` numbers are whole and exact. If a result is too big for an `int`, it is an error (no silent
  overflow).

**True and false.** In conditions (`if`, `while`), only `nil` and `false` count as "no".
**Everything else counts as "yes", also `0`, `""` and `[]`.**

### 5.3 Variables

A **variable** is a named box for a value.

**Make a variable with `var`:**

```murka
var lives = 3
var name = "Murka"
print(name, lives)      # prints Murka 3
lives = lives - 1       # change the value
print(lives)            # prints 2
```

**Without `var`.** A plain assignment `name = value` also works. If no variable with this name
exists yet, it makes a new one. If one exists, it changes it.

```murka
score = 0
score = score + 10
print(score)            # prints 10
```

Use `var` when you want to be sure that you make a **new** variable (and do not change another
variable with the same name by accident).

**Variables are local by default.** A variable made inside a function exists only inside that
function. A variable made at the top of a file can be used by all functions of that file.

```murka
var counter = 0          # a variable of this file

func addOne()
    counter += 1         # changes the file's variable
    var temp = 5         # a new variable, only inside addOne
end

addOne()
addOne()
print(counter)           # prints 2
```

Inside a function, a variable made by assignment can be used until the end of that function, also
after the `if` or loop where it was made:

```murka
func describe(n)
    if n > 0 then
        result = "positive"
    else
        result = "not positive"
    end
    return result
end

print(describe(5))       # prints positive
```

**Typed variables.** `var name: type = value` **locks** the type of the variable. Storing a value
of another type is an error. This helps to find mistakes.

```murka
var speed: float = 200       # an int is turned into a float: 200.0
var playerName: string = "Murka"
var hp: int                  # no value: it starts at 0
speed = 350                  # fine
print(speed, playerName, hp) # prints 350.0 Murka 0
```

The types you can lock:

| Type | Accepts | Start value without `=` |
|------|---------|-------------------------|
| `int` | whole numbers | `0` |
| `float` | numbers (an `int` becomes a float) | `0.0` |
| `bool` | `true`, `false` | `false` |
| `string` | texts | `""` |
| `list` | lists or `nil` | `nil` |
| `map` | maps or `nil` | `nil` |
| `func` | functions or `nil` | `nil` |
| `any` | anything | `nil` |
| a class name | objects of that class (or its child classes) or `nil` | `nil` |

`int`, `float`, `bool` and `string` never accept `nil`.

If you write `hp = "a lot"` for a variable locked to `int`, you get the error
`cannot assign string to 'hp' (locked to int)`.

**Constants.** `const NAME = value` makes a name that cannot be changed later:

```murka
const MAX_LIVES = 5
print(MAX_LIVES)
```

**Global variables.** A normal variable belongs to one file. A **global** variable belongs to the
whole game: every file can use it, and it **keeps its value when the scene changes**.

```murka
global score = 0
global const MAX_LEVEL = 10
global lives: int = 3

score += 10
print(score, global.score)    # prints 10 10
```

Rules for globals:

- Write `global` declarations at the top level of a file (not inside a function).
- The value after `=` is used **only the first time**. When a scene starts again, its
  `global score = 0` line does **not** reset `score`. To reset it, write `score = 0`.
- `global.score` always means the global, even if a local variable named `score` exists.
- `game.restart` resets all globals.
- `save.all()` saves all globals (section 6.15).

**Several values at once.**

```murka
var a = 1
var b = 2
a, b = b, a           # swap: now a is 2 and b is 1
print(a, b)

pos = 100, 200        # one name and several values make a list
print(pos)            # prints [100, 200]
```

### 5.4 Operators

**Arithmetic:**

| Operator | Meaning | Example | Result |
|----------|---------|---------|--------|
| `+` | add | `7 + 2` | `9` |
| `-` | subtract | `7 - 2` | `5` |
| `*` | multiply | `7 * 2` | `14` |
| `/` | divide (always a float) | `7 / 2` | `3.5` |
| `//` | divide and round down | `7 // 2` | `3` |
| `%` | remainder | `7 % 3` | `1` |
| `**` | power | `2 ** 10` | `1024` |
| `-x` | minus | `-5` | `-5` |

- An `int` with an `int` gives an `int` (except `/`). If one side is a `float`, the result is a
  `float`.
- `//` and `%` round down (toward minus infinity): `-7 % 3` is `2`. This is useful for wrapping
  angles and grid positions.
- Dividing an `int` by zero (`//`, `%`) is an error. Dividing by zero with `/` gives `inf`.

**Change a variable:**

| Operator | Same as |
|----------|---------|
| `x += 5` | `x = x + 5` |
| `x -= 5` | `x = x - 5` |
| `x *= 2` | `x = x * 2` |
| `x /= 2` | `x = x / 2` |
| `x //= 2` | `x = x // 2` |
| `x %= 2` | `x = x % 2` |
| `x **= 2` | `x = x ** 2` |

**Compare** (the result is `true` or `false`):

| Operator | Meaning |
|----------|---------|
| `==` | equal |
| `!=` | not equal |
| `<`, `<=` | less, less or equal |
| `>`, `>=` | greater, greater or equal |

- Numbers compare by value: `1 == 1.0` is `true`.
- Texts compare by value: `"cat" == "cat"` is `true`. `<` compares texts in alphabet (code) order.
- Lists, maps and objects compare by **identity**: `[1] == [1]` is `false` (two different lists).
- Values of different types are never equal: `1 == "1"` is `false`.
- You cannot chain comparisons: write `a < b and b < c`, not `a < b < c`.

**Logic:**

| Operator | Meaning |
|----------|---------|
| `a and b` | yes if both are yes |
| `a or b` | yes if at least one is yes |
| `not a` | the opposite |

`and` and `or` stop early and give one of their values. This gives a short way to write a default:

```murka
var name = nil
print(name or "Player")              # prints Player
var lives = 0
print(lives > 0 and "alive" or "game over")   # prints game over
```

**Other operators:**

| Operator | Meaning | Example |
|----------|---------|---------|
| `in` | is it inside? (list item, map key, part of a text, number in a range) | `3 in [1, 2, 3]` |
| `not in` | is it not inside? | `"x" not in "cat"` |
| `is` | is it of this type or class? | `5 is int`, `Boss is Enemy` |
| `is not` | the opposite of `is` | `x is not nil` |
| `+` on texts | joins texts | `"cat" + "dog"` |
| `*` text and number | repeats a text | `"ab" * 3` is `"ababab"` |
| `+` on lists | joins lists | `[1] + [2, 3]` |

There are also bit operators for whole numbers: `&`, `|`, `^`, `~`, `<<`, `>>`.

**Order.** `*` and `/` come before `+` and `-`, as in school. `**` comes before everything else.
Comparisons come after arithmetic, then `not`, `and`, `or`. Use parentheses `( )` when you are
not sure: `(a + b) * 2`.

**No automatic text conversion.** `"Score: " + 5` is an error. Write `"Score: " + str(5)` or use an
f-string: `f"Score: {5}"`.

### 5.5 Strings (texts) and f-strings

A **string** is a text in quotes. `"..."` and `'...'` are the same.

```murka
var a = "Hello"
var b = 'World'
print(a + ", " + b + "!")    # prints Hello, World!
```

**Special characters** start with `\`:

| Write | Meaning |
|-------|---------|
| `\n` | new line |
| `\t` | tab |
| `\"` | `"` inside `"..."` |
| `\'` | `'` inside `'...'` |
| `\\` | `\` |
| `\u{1F600}` | a character by its code |

**Text on several lines:** use three quotes.

```murka
var story = """Once upon a time
there was a cat."""
print(story)
```

**f-strings** put values into a text. Write `f` before the quotes and the values in `{ }`:

```murka
var name = "Murka"
var lives = 9
print(f"{name} has {lives} lives")          # prints Murka has 9 lives
print(f"Next year: {lives + 1}")           # any expression works
print(f"Braces: {{ and }}")                # {{ and }} give { and }
```

**Working with texts:**

```murka
var s = "Hello, World"
print(len(s))               # 12: the number of characters
print(s[0])                 # H: the first character (counting starts at 0)
print(s[-1])                # d: the last character
print(s.upper())            # HELLO, WORLD
print(s.lower())            # hello, world
print(s.find("World"))      # 7: where the text starts
print(s.find("cat"))        # nil: not found
print(s.sub(0, 5))          # Hello: characters 0 to 4
print(s.replace("l", "L"))  # HeLLo, WorLd
print(s.split(", "))        # ["Hello", "World"]
print("  hi  ".trim())      # hi
print(s.startsWith("He"))   # true
print(s.endsWith("ld"))     # true
print("ell" in s)           # true
```

Texts cannot be changed. Methods like `upper()` give a **new** text.

`len` counts characters, not bytes: `len("кот")` is 3. You can go through a text character by
character with `for` (section 5.11).

All string methods are listed in section 5.27.

### 5.6 Lists

A **list** keeps several values in order.

```murka
var fruits = ["apple", "pear", "plum"]
print(fruits[0])        # apple (the first item has index 0)
print(fruits[-1])       # plum (negative indexes count from the end)
print(len(fruits))      # 3
fruits[1] = "cherry"    # change an item
fruits.push("kiwi")     # add at the end
print(fruits)           # ["apple", "cherry", "plum", "kiwi"]
```

- Indexes start at **0**. The last item is `len(list) - 1`, or `-1`.
- An index outside the list is an error: `list index 5 is out of range (length 3)`.
- A list can hold values of different types: `[1, "two", 3.0, [4]]`.
- A list is shared, not copied: after `var b = a`, both names mean the same list. Use `a.copy()` to
  make a copy.

More list methods:

```murka
var nums = [5, 3, 8]
nums.insert(0, 1)        # put 1 at index 0: [1, 5, 3, 8]
var last = nums.pop()    # remove the last item (8) and give it back
nums.remove(5)           # remove the first item equal to 5: [1, 3]
nums.push(2)             # [1, 3, 2]
nums.sort()              # [1, 2, 3]
print(nums, last)
print(nums.contains(2), nums.indexOf(3))   # true 2
print(nums.join("-"))    # 1-2-3
print(nums.slice(1))     # [2, 3]
nums.reverse()           # [3, 2, 1]
print(nums)
```

All list methods are listed in section 5.25.

**Sort with a key.** `sort(keyFunc)` sorts by the value that the function gives for each item:

```murka
var words = ["banana", "fig", "apple"]
words.sort(func(w) return len(w) end)
print(words)              # ["fig", "apple", "banana"]
```

### 5.7 Maps

A **map** is a table: each **key** has a **value**.

```murka
var cat = {name: "Murka", lives: 9}
print(cat["name"])          # Murka
cat["lives"] = 8            # change a value
cat["color"] = "gray"       # add a new key
print(cat)                  # {"name": "Murka", "lives": 8, "color": "gray"}
print(len(cat))             # 3
print("name" in cat)        # true
```

- In `{name: "Murka"}`, a bare word before `:` is a text key (`"name"`). Write keys with spaces in
  quotes: `{"two words": 1}`. Write a computed key in brackets: `{[10]: "ten"}`.
- Keys are usually texts or numbers.
- Reading a key that does not exist is an error. Use `get` with a default value:

```murka
var stats = {hp: 100}
print(stats.get("hp", 0))       # 100
print(stats.get("armor", 0))    # 0: the key does not exist
```

- Maps keep the order in which keys were added.
- Use `m["key"]`, not `m.key`, to read a value.

More map methods:

```murka
var m = {a: 1, b: 2}
m.set("c", 3)
print(m.keys())             # ["a", "b", "c"]
print(m.values())           # [1, 2, 3]
print(m.contains("b"))      # true
print(m.remove("a"))        # 1: removes the key and gives its value
print(m)                    # {"b": 2, "c": 3}
```

All map methods are listed in section 5.26.

### 5.8 Ranges

`range` makes a row of whole numbers. It is mostly used with `for`.

| Write | Numbers |
|-------|---------|
| `range(5)` | 0, 1, 2, 3, 4 |
| `range(2, 5)` | 2, 3, 4 |
| `range(0, 10, 3)` | 0, 3, 6, 9 |
| `range(5, 0, -1)` | 5, 4, 3, 2, 1 |

The end number is **not** included.

```murka
for i in range(3) do
    print(i)       # prints 0, then 1, then 2
end
print(3 in range(5))    # true
```

### 5.9 if, elif, else

`if` runs code only when a condition is true. **`then` is required.** The block ends with `end`.

```murka
var hp = 15

if hp <= 0 then
    print("game over")
elif hp < 20 then
    print("low health")
else
    print("all good")
end
```

- `elif` means "else if". You can have many `elif` parts, or none.
- `else` is optional.
- A short `if` can be on one line: `if hp <= 0 then print("game over") end`.

### 5.10 while

`while` repeats code as long as a condition is true. **`do` is required.**

```murka
var n = 3
while n > 0 do
    print(n)
    n -= 1
end
print("Go!")
```

**Warning:** a `while true do ... end` loop never ends. In a game it must contain `wait(...)`
(section 5.20). Without `wait`, the game freezes, and editor runs stop it after 5 seconds with a
"script timeout" error.

```murka
var seconds = 0
while true do
    wait(1)
    seconds += 1
    print(f"{seconds} seconds passed")
end
```

### 5.11 for

`for ... in ... do` goes through the items of a list, a range, a map or a text.

```murka
var pets = ["cat", "dog"]

for pet in pets do              # each item
    print(pet)
end

for i, pet in pets do           # index and item
    print(i, pet)               # 0 cat, then 1 dog
end

var ages = {cat: 3, dog: 5}
for key in ages do              # map: each key
    print(key)
end
for key, value in ages do       # map: key and value
    print(key, value)
end

for i in range(1, 4) do         # 1, 2, 3
    print(i)
end

for ch in "abc" do              # each character
    print(ch)
end
```

- The loop variable (`pet`, `i`) exists only inside the loop.
- Do not add or remove keys of a map while you go through it (it is an error). Changing a list
  while you go through it is allowed.

### 5.12 break and continue

- `break` leaves the loop at once.
- `continue` skips the rest of this round and goes to the next round.

```murka
for i in range(10) do
    if i == 2 then
        continue        # skip 2
    end
    if i == 5 then
        break           # stop at 5
    end
    print(i)            # prints 0, 1, 3, 4
end
```

### 5.13 Functions

A **function** is a named piece of code that you can run many times. Write it with `func` (or
`function`, which means the same):

```murka
func greet(name)
    print(f"Hello, {name}!")
end

greet("Murka")      # prints Hello, Murka!
greet("Barsik")     # prints Hello, Barsik!
```

- `name` is a **parameter**: a variable that gets the value you give in the call.
- Call a function with its name and parentheses: `greet("Murka")`. On a line of its own you may
  leave out the parentheses: `greet "Murka"` (section 5.15).

**Return a value** with `return`:

```murka
func add(a, b)
    return a + b
end

var sum = add(2, 3)
print(sum)          # prints 5
```

`return` without a value (or the end of the function) gives `nil`. The value must start on the
same line as `return`.

**Default values** for parameters:

```murka
func heal(amount = 10)
    return amount
end

print(heal())       # 10
print(heal(25))     # 25
```

**Typed parameters** lock the type, like typed variables:

```murka
func hurt(amount: int)
    print(f"ouch: {amount}")
end

hurt(5)
```

**`function` is the same as `func`:**

```murka
function square(x)
    return x * x
end

print(square(4))    # 16
```

Rules:

- You must give every parameter that has no default value. Extra values are an error.
- A function can call itself (recursion). The limit of nested calls is 1000.
- At the top level of a file, a function can be used before the line where it is written.
- A top-level function name cannot be assigned a new value.

### 5.14 Anonymous functions and closures

A function is a value. You can store it in a variable or give it to another function. A function
without a name is written `func(params) ... end`:

```murka
var double = func(x) return x * 2 end
print(double(21))           # 42

func apply(f, value)
    return f(value)
end

print(apply(double, 5))     # 10
print(apply(func(x) return x + 1 end, 5))   # 6
```

A function made inside another function can use and change the variables of the outer function,
also later. This is a **closure**:

```murka
func makeCounter()
    var count = 0
    return func()
        count += 1
        return count
    end
end

var next = makeCounter()
print(next())    # 1
print(next())    # 2
```

### 5.15 Calls without parentheses

When a call stands **alone on a line**, you may leave out the parentheses:

```murka
func greet(name)
    print(f"Hello, {name}!")
end

greet("Murka")      # with parentheses
greet "Murka"       # the same, without them
print "hi"          # the same as print("hi")
```

Several values are separated by commas, as in the form with parentheses:

```murka
create.Square "Кот", 0, -200, 100, 100
Кот.type = dynamic
Кот.move 5, 0       # the same as Кот.move(5, 0)
Кот.jump 500        # the same as Кот.jump(500)
wait 2              # the same as wait(2)
```

Inside a class, `self.` is optional here too: `jump 500`, `move 5, 0`.

A call **without values** needs no parentheses either:

```murka
func reset()
    print("reset!")
end

reset           # the same as reset()
```

This is how many engine actions are written: `camera.reset`, `Music.stop`, `game.exit`,
`Player.animation.stop`.

Rules:

- This works only when the call is the **whole line** (or the whole statement after `;`, or the
  statement of a one-line block: `if hit then jump 500 end`).
- **Inside an expression the parentheses are needed:** `var n = random.int(1, 6)`,
  `if Player.isTouching("Floor") then`, `print(len(items))`. `var x = wait 2` is an error:
  `missing parentheses: inside an expression write wait(2)`.
- A minus right before a number makes it negative: `jump -5` is `jump(-5)`. With spaces on both
  sides it is a subtraction: `jump - 5` is an error.
- A list as the first value needs parentheses: `show([1, 2])`.
- A property is a value, not an action: `Кот.x 5` is an error that says
  `to change it write Кот.x = 5`.
- A call does not start a block: `wait 2 then ... end` is an error. Write the next lines below the
  call:

  ```murka
  wait 2
  print("2 seconds passed")
  ```
- A value alone on a line (for example `Player.isGrounded`) is an error: "this line does nothing:
  ... is a value, not an action".

### 5.16 Classes

A **class** describes a kind of object: its values (**fields**) and its functions (**methods**).

**In a game, every class is a game object.** An object of your class can have a picture, a
position, physics and events, like any other object. (The engine part of classes is in section
6.8.)

```murka
class Hero
    var lives: int = 3          # a typed field
    var coins = 0               # a field
    const MAX_LIVES = 5         # a constant of the class
    texture = load.texture("pictures/cat.png")   # sets an engine property for every new Hero

    func collect(n)             # a method
        coins += n
        print(f"{name} has {coins} coins")
    end

    func ready()                # called by the engine when the object starts
        print("Hero is ready")
    end
end

create.class.Hero("Hero", 0, 0)   # make one Hero object in the scene
Hero.collect(5)                   # call a method: prints Hero has 5 coins
print(Hero.lives, Hero.MAX_LIVES)
```

**What can be written in a class body:**

| Line | Meaning |
|------|---------|
| `var name = value` | a new field |
| `var name: type = value` | a new field with a locked type |
| `name = value` | sets an engine property (like `texture`, `size`, `type`) or a parent's field; otherwise a new field |
| `self.name = value` | the same |
| `texture.flipX = true`, `body.shape = "box"` | sets a part of a property (its owner must be set on a line above) |
| `const NAME = value` | a constant |
| `func name(...) ... end` | a method or an event handler |

Other code (a call, an `if`, a loop) is not allowed in a class body. Put such code into
`func ready()`.

Field values are made **for each object**: `items = []` gives each object its own list.

**Field names.** In a game, a field may not have the name of an engine property such as `x`, `y`,
`name`, `size`, `alpha`, `color`, `type`, `scale`, `rotation`, `texture`, `visible` (the full list
is in section 6.5). Use other names, for example `speed`, `hp`, `startX`.

**The constructor `init`.** If a class has a method `init`, it runs when an object is made. The
extra values after `x, y` in `create.class.Name(name, x, y, ...)` go to `init`:

```murka
class Enemy
    var hp = 1
    size = 60, 60
    shape = "Square"
    color = 255, 80, 80

    func init(startHp)
        hp = startHp
    end
end

create.class.Enemy("Bat", -100, 0, 3)
print(Bat.hp)        # 3
```

**`toString`.** If a class has a method `toString()` that returns a text, `print`, `str` and
f-strings use it:

```murka
class Coin
    var value = 10
    func toString()
        return f"Coin worth {value}"
    end
end

create.class.Coin("Coin", 0, 0)
print(Coin)          # prints Coin worth 10
```

**Calling a class directly.** `Hero()` (the class name with parentheses) makes an object that is
not in the scene. Games normally use `create.class.Hero(...)` instead.

### 5.17 Inheritance and super

A class can **extend** another class. The new class (the child) has everything the parent has, and
can add or change things.

```murka
class Animal
    var sound = "..."
    func speak()
        print(f"{name} says {sound}")
    end
end

class Cat extends Animal
    sound = "meow"              # sets the parent's field
    func speak()
        super.speak()           # run the parent's version first
        print("and purrs")
    end
end

create.class.Cat("Murka", 0, 0)
Murka.speak()
print(Murka is Cat, Murka is Animal)    # true true
```

- `extends` takes one parent (single inheritance).
- A method with the same name as a parent's method replaces it. `super.method(...)` calls the
  parent's version.
- A child `init` does not call the parent's `init` automatically. Call `super.init(...)` yourself
  when you need it.
- `x is Animal` is true for objects of `Animal` and all its child classes.
- A class without `extends` extends `GameObject` (the basic game object). `class Title extends Text`
  makes a text class (section 6.24). You can also extend `Scroll` and `Joystick`.
- In one file, write the parent class before the child class.
- Class names must be unique in the whole project.

### 5.18 Optional `self`

Inside a method, **`self`** means "this object". You do not need to write `self.`: a name that is a
member of the class (a field, a method, an engine property) means the member.

```murka
class Ball
    var bounces = 0
    shape = "Circle"
    size = 50, 50

    func bounce()
        bounces += 1             # the same as self.bounces += 1
        alpha -= 10              # the same as self.alpha -= 10
        print(name, bounces)     # name is self.name
    end
end

create.class.Ball("Ball", 0, 0)
Ball.bounce()
```

Rules to remember:

- **Parameters and local variables come first.** In `func moveTo(x)`, `x` is the parameter, and
  `self.x` is the object's position.
- **`x = 5` inside a method moves the object.** To make a new local variable with the name of a
  member, use `var`: `var x = 5`.
- **Built-in names are never hidden.** Inside a method, `type(v)`, `print(...)`, `draw.rect(...)`
  always mean the built-in. For the object's property `type` write `self.type`. (In the class body,
  `type = dynamic` sets the property: that works.)

### 5.19 Several files: import

Big games are easier to read in several files. A file can use another file with `import`.

```murka
# File: utils.murka
func double(x)
    return x * 2
end

func clamp01(v)
    return math.clamp(v, 0, 1)
end
```

```murka
# File: lib/helpers.murka
func greet(name)
    return f"Hello, {name}!"
end
```

```murka
# File: main.murka
import "utils"                      # use as utils.double(...)
import "lib/helpers" as h           # use as h.greet(...)
from "utils" import clamp01         # use clamp01(...) directly

print(utils.double(4))              # 8
print(h.greet("Murka"))             # Hello, Murka!
print(clamp01(5))                   # 1
```

Rules:

- Write the path **without** the extension, with `/` between folders. The engine finds `.murka` or
  `.mpl`. (If both files exist, it is an error.)
- The path is looked up next to the importing file first, then from the project folder.
- `import "a/b/enemy"` makes the name `enemy` (the last part of the path). Use `as` for another
  name.
- `from "file" import name1, name2` brings chosen names directly. `as` works here too:
  `from "utils" import clamp01 as clamp`.
- Names that start with `_` are private to their file.
- Each file runs only once, even if several files import it.
- Write `import` lines at the top level of a file.
- Other files cannot change a file's variables directly. Write a function in that file instead.
- A **scene script** cannot be imported. Put shared code into a normal file.

Things you do **not** need to import:

- **Classes**: `create.class.Enemy(...)`, `find.class("Enemy")` find a class in any file of the
  project.
- **Global variables** (`global`): every file sees them.
- **Engine modules** (`create`, `camera`, `audio`, ...) and built-in functions.

### 5.20 Waiting and repeating: wait and every

`wait(seconds)` pauses **this piece of code**. The rest of the game goes on. After the time, the
code continues on the next line.

```murka
print("Ready...")
wait(1)
print("Set...")
wait(1)
print("Go!")
```

On a line of its own, `wait` can be written without parentheses (section 5.15), and then the time
can have a **unit**:

```murka
wait 2          # 2 seconds, the same as wait(2)
wait 500 ms     # half a second
wait 1 m        # one minute
```

Units: `ms` (milliseconds), `s` (seconds), `m` (minutes), `h` (hours). Without a unit the time is
in seconds. Units work only without parentheses: `wait(500 ms)` is an error; write `wait 500 ms`
or `wait(0.5)`.

- `wait` works in: the top-level code of a scene script, `ready()`, event handlers (`pressed`,
  `collision`, ...), `back()`, and functions called from them.
- `wait` does **not** work in `update(dt)`, `physicsUpdate(dt)`, `draw()` and `input(event)`,
  because they run every frame and must finish in that frame. It is an error there.
- `wait` alone (or `wait()` or `wait(0)`) waits until the next frame.
- Waiting code stops when its object is destroyed or its scene ends.
- Waiting follows `game.timeScale` and stops while `game.paused` is true.
- While a handler waits, the same event can start the handler again. Each run waits on its own.
- Code after an endless `while true do ... wait(...) ... end` loop at the top level never runs. Put
  such loops at the end of the file, or in `ready()`. Or use `every` (below).

**Repeating: every.** `every` runs the lines inside it again and again, with a pause between the
runs:

```murka
var seconds = 0
create.Text("Clock", 0, 300, 1, RGB(255, 255, 255), "0")

every 1 s do
    seconds += 1
    Clock.text = seconds
end
```

- The time can have a unit: `every 500 ms do`, `every 2 s do`, `every 5 m do`, `every 1 h do`.
  Without a unit it is seconds: `every 2 do`. Write a space between the number and the unit:
  `1 s`, not `1s`.
- The first run comes **after** the time, not at once (the clock above shows 1 after one second).
- The time can be a variable or a calculation: `every spawnTime s do`. It is read once, when the
  `every` line runs. It must be more than 0.
- `every` does not stop the script: the lines after the block run at once (unlike an endless
  `while` loop).
- **`break`** inside stops the timer. `continue` ends this run; the next run comes after the time.

```murka
var count = 0
every 1 s do
    count += 1
    print(count)
    if count == 3 then
        break        # prints 1, 2, 3, then the timer stops
    end
end
print("this line runs at once")
```

- `wait` works inside. If a run is still waiting when the next run is due, that run is skipped.
- **Where you can write `every`:** at the top level of a scene script (also inside an `if` there),
  in `ready()`, and in a class body (then every object of the class gets its own timer, section
  6.8). Not inside a loop, a function, an event handler, `update(dt)` or `draw()`: there it would
  start one more timer again and again. The error says where to put it.
- It follows game time: it stops while `game.paused` is true and follows `game.timeScale`.
- A timer stops when its scene ends. A timer of an object also stops when the object is
  destroyed.
- `return` cannot be used inside `every`: use `break`.
- At most 10 000 timers can run at once. A class-body `every` gives **every object** of the class its
  own timer, so if the block creates objects of the **same class**, the timers multiply and the game
  stops with the error `too many every timers are running at once`. Put such an `every` at the top
  level of the scene script (one timer), or create objects of another class inside it:

```murka
every 1 s do                         # at the top level: one timer
    create.class.Enemy("Enemy", 0, 0)
end
```

- When a `wait` ends at the same moment as a timer run is due, the timer runs first: with
  `every 250 ms` running, `wait 2 s` ends after 8 runs.
- To change the speed while the game runs, use a loop with `wait` instead:
  `while true do wait(delay) ... end`.

### 5.21 Errors: try, catch, finally, throw

When something goes wrong (for example an index outside a list), MurkaPL raises an **error**. You
can catch errors with `try`:

```murka
var items = [1, 2, 3]
try
    print(items[10])
catch err
    print("Problem:", err.message)
finally
    print("this always runs")
end
```

- The code in `try` runs. If an error happens, the code in `catch` runs. `err` is the error.
- `finally` runs in every case: after success, after an error, and after `return`, `break` or
  `continue`.
- `catch` without a name is allowed. `catch` may be left out when `finally` is there.

**Raise your own error** with `throw`:

```murka
func setLevel(n)
    if n < 1 then
        throw "the level must be 1 or more"
    end
    return n
end

try
    setLevel(0)
catch e
    print(e.message)     # the level must be 1 or more
end
```

The error value is an object of the built-in class `Error`. It has the fields `message` (the text),
`value` (the thrown value) and `trace` (a list of `file:line` places). You can make your own error
classes:

```murka
class LevelError extends Error
end

try
    throw LevelError("level file is broken")
catch e
    if e is LevelError then
        print("level problem:", e.message)
    else
        throw e
    end
end
```

**Errors you do not catch** stop the game in editor runs and show the error screen. In exported
games they are written to the log, and the game goes on. A "script timeout" (an endless loop
without `wait`) cannot be caught.

### 5.22 Built-in functions

These functions are always available:

| Function | What it does | Example |
|----------|--------------|---------|
| `print(value, ...)` | Shows values in the console, separated by spaces. | `print("score:", score)` |
| `str(value)` | The value as a text. | `str(5)` is `"5"` |
| `int(value)` | A whole number. Cuts off decimals (toward 0). Reads texts. | `int(3.9)` is `3`, `int("42")` is `42` |
| `float(value)` | A number with decimals. Reads texts. | `float("2.5")` is `2.5` |
| `type(value)` | The type name: `"int"`, `"string"`, `"list"`, ... (for objects: the class name). | `type(5)` is `"int"` |
| `len(value)` | Number of characters of a text, or items of a list or map. | `len([1, 2])` is `2` |
| `range(stop)`, `range(start, stop, step)` | Whole numbers from start up to (not including) stop. | `range(3)` |
| `assert(condition, message)` | Stops with an error when the condition is false. | `assert(lives >= 0, "negative lives")` |
| `wait(seconds)` | Pauses this code (section 5.20). | `wait(2)`, `wait 2`, `wait 500 ms` |
| `input(prompt)` | Reads a typed line. Works only in the desktop `murka script` command; games give `nil`. | |
| `Error(message)` | Makes an error value (section 5.21). | `throw Error("broken")` |
| `RGB(r, g, b)`, `RGBA(r, g, b, a)` | Make a color (section 6.6). | `RGB(255, 0, 0)` |

Floats always print with a point: `str(1.0)` is `"1.0"`. `print(10 / 2)` prints `5.0`.

### 5.23 The math module

| Name | What it gives | Example |
|------|---------------|---------|
| `math.pi` | 3.14159... | `2 * math.pi` |
| `math.inf` | a number bigger than every other | `var best = math.inf` |
| `math.nan` | "not a number" | |
| `math.sqrt(x)` | square root | `math.sqrt(16)` is `4.0` |
| `math.abs(x)` | the value without its sign | `math.abs(-5)` is `5` |
| `math.floor(x)` | rounds down | `math.floor(2.7)` is `2` |
| `math.ceil(x)` | rounds up | `math.ceil(2.1)` is `3` |
| `math.round(x)` | rounds to the nearest whole number (halves away from 0) | `math.round(2.5)` is `3` |
| `math.min(a, b, ...)` | the smallest number (also of one list) | `math.min(3, 1, 2)` is `1` |
| `math.max(a, b, ...)` | the biggest number (also of one list) | `math.max([1, 5, 2])` is `5` |
| `math.clamp(x, min, max)` | keeps x between min and max | `math.clamp(150, 0, 100)` is `100` |
| `math.lerp(a, b, t)` | the value at t (0 to 1) between a and b | `math.lerp(0, 100, 0.25)` is `25.0` |
| `math.sin(r)`, `math.cos(r)`, `math.tan(r)` | sine, cosine, tangent of an angle in **radians** | `math.sin(math.pi / 2)` |
| `math.atan2(y, x)` | the angle of the point (x, y), in radians | `math.atan2(dy, dx)` |

Note: the math functions use **radians**, but the engine (`rotation`) uses **degrees**. To convert:
`radians = degrees * math.pi / 180`, `degrees = radians * 180 / math.pi`.

```murka
var angle = 90
var r = angle * math.pi / 180
print(math.round(math.sin(r)))     # 1
```

You must write `math.` before these names: `round(x)` alone is an error ("did you mean
math.round?").

### 5.24 The random module

| Function | What it gives | Example |
|----------|---------------|---------|
| `random.int(min, max)` | a whole number from min to max (both included) | `random.int(1, 6)` |
| `random.float()` | a number from 0 to 1 | `random.float()` |
| `random.choice(list)` | a random item of a list | `random.choice(["red", "blue"])` |
| `random.seed(n)` | restarts the numbers; the same seed gives the same numbers | `random.seed(42)` |

```murka
var dice = random.int(1, 6)
print(f"You rolled {dice}")
var color = random.choice(["red", "green", "blue"])
print(color)
```

### 5.25 List methods

| Method | What it does |
|--------|--------------|
| `list.push(item)` | adds an item at the end |
| `list.pop()` | removes the last item and gives it back |
| `list.insert(index, item)` | puts an item at the index |
| `list.removeAt(index)` | removes the item at the index and gives it back |
| `list.remove(item)` | removes the first item equal to this one |
| `list.clear()` | removes every item |
| `list.contains(item)` | `true` if the item is in the list |
| `list.indexOf(item)` | the index of the item, or `nil` |
| `list.slice(start, end)` | a new list of the items from start up to (not including) end; `end` may be left out |
| `list.sort()` | sorts the list (numbers or texts) |
| `list.sort(keyFunc)` | sorts by the value `keyFunc(item)` gives |
| `list.reverse()` | reverses the order |
| `list.copy()` | a new list with the same items |
| `list.join(separator)` | the items as one text, with the separator between them |

### 5.26 Map methods

| Method | What it does |
|--------|--------------|
| `map.get(key, default)` | the value of the key, or the default (`nil` if not given) |
| `map.set(key, value)` | stores a value under the key (the same as `map[key] = value`) |
| `map.remove(key)` | removes the key and gives its value |
| `map.contains(key)` | `true` if the key is in the map (the same as `key in map`) |
| `map.keys()` | a list of the keys |
| `map.values()` | a list of the values |
| `map.clear()` | removes every entry |
| `map.copy()` | a new map with the same entries |

### 5.27 String methods

| Method | What it does |
|--------|--------------|
| `s.sub(start, end)` | the characters from start up to (not including) end; `end` may be left out |
| `s.find(text, start)` | the index where the text is, or `nil`; `start` may be left out |
| `s.split(separator)` | the parts between the separators, as a list; without a separator it splits at spaces |
| `s.replace(old, new)` | replaces every `old` with `new` |
| `s.trim()` | the text without spaces at both ends |
| `s.upper()` | the text in CAPITALS |
| `s.lower()` | the text in small letters |
| `s.startsWith(text)` | `true` if the text starts with this |
| `s.endsWith(text)` | `true` if the text ends with this |

There is no `s.length`: use `len(s)`.

### 5.28 Keywords

These words have a special meaning. You cannot use them as names:

```text
and       as        break     catch     class     const     continue  do
elif      else      end       extends   false     finally   for       from
func      function  global    if        import    in        is        nil
not       or        return    self      super     then      throw     true
try       var       while
```

These words are reserved for the future and also cannot be names: `await`, `enum`, `export`,
`match`, `signal`, `yield`.

`every`, the units `ms`, `s`, `m`, `h`, the event names (`pressed`, `hold`, `released`,
`collision`, `back`) and the shape words (`box`, `circle`, ...) are **not** keywords. They are
special only in their place (`every 1 s do`, `pressed("Jump")`, `body.shape = box`), so you may
still use them as names: `var every = 2`, `var s = 10`.

---

## 6. The engine

This section explains how the game world works and lists every engine module, object property and
event.

The engine API has two patterns:

| Pattern | Form | Examples |
|---------|------|----------|
| **Action** | `module.what(values)` | `create.Square("Wall", 0, -300, 600, 40)`, `audio.play("Jump")`, `camera.follow("Player")` |
| **Property** | `object.property = value` | `Player.x = 50`, `Button.alpha = 60`, `Player.texture.scale = 2`, `camera.zoom = 1.5` |

Engine modules (`create`, `destroy`, `find`, `load`, `save`, `scene`, `camera`, `draw`, `audio`,
`touch`, `screen`, `device`, `hardware`, `game`, `group`) are always available. You never import
them.

### 6.1 Coordinates and units

```text
                 y
                 ^   (0, 640)
                 |
   (-360, 0) ----+---- (360, 0)  --> x
                 |
                 |   (0, -640)
```

- **(0, 0) is the center of the screen** (when the camera has not moved).
- **x grows to the right. y grows up.** So a negative `y` is below the center.
- Units are **game pixels** of the design size: 720 × 1280 for portrait games, 1280 × 720 for
  landscape games. The engine scales them to the real screen. A portrait game shows at least x from
  -360 to 360 and y from -640 to 640. Phones with another shape show a little more on the longer
  side (`screen.width` and `screen.height` tell how much).
- An object's `x`, `y` is its **center**.
- Pairs of values are **always x first, then y**: `xy = 100, 200`, `size = 300, 50` (width 300,
  height 50).
- Angles are in **degrees**. A positive rotation turns **clockwise**.
- **Percent** values go from 0 to 100: `alpha` (0 = invisible), `volume`, `gravity` (100 = normal).
- Color channels go from 0 to 255.
- Time is in **seconds**.

### 6.2 Scenes and the scene script

A **scene** is one screen of the game. A project has one or more scenes. One of them is the
**main scene**: the game starts with it.

Each scene has a **scene script**. When the scene starts:

1. The objects of the scene's `.mscn` file are created, if the scene has one (section 7.3). Most
   projects do not have one.
2. The scene script's top-level code runs, from top to bottom. It usually creates the objects
   (`create...`), loads sounds and sets things up. It may also `wait`.
3. The scene script's `func ready()` runs, if it has one.

While the scene is shown, the scene script's event handlers (`func pressed("Play")`, ...) and
callbacks (`func update(dt)`, ...) work.

**Leaving a scene ends it**: its objects are destroyed and its waiting code stops. Coming back
starts the scene fresh (its file variables start again). Data that must survive a scene change goes
into **global variables** (section 5.3) or **save data** (section 6.15). Sounds, loaded animations
and globals stay when the scene changes.

### 6.3 The game loop and callbacks

The engine draws the game many times a second. One picture is a **frame**. In each frame, the
engine:

1. handles touches and keys (`pressed`, `released`, `input(event)`);
2. runs physics steps, 60 times a second (`hold`, `physicsUpdate(dt)`, the physics, `collision`);
3. moves animations and smooth changes, and wakes up waiting code (`wait`);
4. calls `update(dt)` (the scene script first, then the objects);
5. destroys objects, switches the scene, writes save data;
6. draws everything (with `draw()`).

You can write these **callbacks** in a scene script (for the whole scene) or in a class (for each
object of the class). All of them are optional.

| Callback | When it runs |
|----------|--------------|
| `func ready()` | Once, when the object (or the scene) starts. |
| `func update(dt)` | Every frame. `dt` is the time since the last frame in seconds. |
| `func physicsUpdate(dt)` | Before every physics step: exactly 60 times a second. `dt` is 1/60. |
| `func draw()` | Every frame, to draw lines, rectangles and circles (section 6.18). |
| `func input(event)` | For every raw touch and key event (section 6.20). |

**Use `dt` for smooth movement.** Phones have different frame rates. Multiply speeds by `dt`, so
that the game runs at the same speed on every phone:

```murka
create.Square("Box", -300, 0, 50, 50)

func update(dt)
    Box.x += 100 * dt          # 100 pixels per second on every phone
    if Box.x > 300 then
        Box.x = -300
    end
end
```

`wait` is not allowed in `update`, `physicsUpdate`, `draw` and `input`.

### 6.4 Objects and names

An **object** is anything you see or touch in the game. Objects are made by code (`create...`) or
placed in the scene editor (which also writes `create...` lines).

Every object has a **name** (a text). You use the name to reach the object:

```murka
create.Square("Player", 0, 0, 80, 80)
Player.x = 50                          # by its name, directly
find.object("Player").alpha = 50       # by its name as a text
```

**Known names.** You can write a name directly (`Player.x`) when the project "knows" the name:
it is given in quotes to a `create...` call somewhere in the project, or it is an object of a scene
file. A typo like `Plyaer.x` is a compile error with a "did you mean 'Player'?" hint.

Names may use letters of any language: after `create.Square("Кот", 0, 0, 100, 100)` you can write
`Кот.x = 100`.

If the name is made while the game runs (`create.Square(f"Enemy{i}", ...)`), the compiler cannot
know it. Use `find.object(f"Enemy{i}")` to reach such objects. Names with spaces (`"Score Label"`)
or other signs (`"Coin-1"`) also work only with `find.object(...)`.

**Names are looked up while the game runs.** `Player.x` looks for the object named `Player` in the
current scene each time the line runs. If there is none (not created yet, or destroyed), it is an
error: `there is no object named 'Player' in this scene`.

**Keep the object in a variable.** `create...` gives the new object back. You can keep it:

```murka
var wall = create.Square("Wall", 0, -300, 600, 40)
wall.color = 100, 100, 100
```

**Several objects with one name.** Names work like tags. Several objects may have the same name:

- The bare name (`Enemy`) means the **oldest** of them.
- `Enemy[0]` is the oldest, `Enemy[1]` the next one, `Enemy[-1]` the newest.
- `find.objects("Enemy")` gives a list of all of them, oldest first.
- Event handlers for that name (`func pressed("Enemy")`, `func collision("Player", "Enemy")`) react
  to **each** of them. `event.object` (or `event.other`) is the one that was really touched.

```murka
for i in range(3) do
    create.Circle("Enemy", -200 + i * 200, 0, 30)
end

print(len(find.objects("Enemy")))    # 3
Enemy[1].color = 255, 0, 0           # the second one becomes red
Enemy[-1].alpha = 50                 # the newest one becomes half transparent
for e in find.objects("Enemy") do
    e.y += 100
end
```

To change **all** objects of one name with one line, make a group: `create.Group("Coins",
"Coin")`, then `Coins.visible = false` (section 6.32). The bare name `Coin` changes only the oldest
coin.

**Destroyed objects.** After `destroy.object(...)`, the name no longer finds the object. Using a
destroyed object you kept in a variable is an error (`object 'X' was destroyed`). `obj.exists` is
`false` for a destroyed object and is safe to read. On a bare name it is safe too: `Coin.exists` is
`false` when no object named `Coin` is in the scene (every other use of that name is then an error).

**Drawing order.** Objects are drawn in the order they were created: newer objects are on top.
Objects with `fixed = true` are drawn above all others.

**The name "Camera"** is reserved for the camera. You cannot name an object `"Camera"`.

### 6.5 Object properties (GameObject)

Every object has these properties. Read them with `obj.property` and set them with
`obj.property = value`.

| Property | Meaning | Example |
|----------|---------|---------|
| `name` | the object's name (text) | `print(Player.name)` |
| `x`, `y` | the center, in pixels | `Player.x = 50` |
| `xy` | the center as a pair `[x, y]` | `Player.xy = 0, 200` |
| `rotation` | turn in degrees, clockwise | `Wheel.rotation += 90` |
| `scale` | multiplies the size; 1 = normal | `Coin.scale = 2` |
| `size` | `[width, height]` in pixels | `Wall.size = 100, 500` |
| `alpha` | 0 = invisible, 100 = solid | `Button.alpha = 50` |
| `color` | fill color of shapes; tint of pictures (white = no tint) | `Player.color = 255, 0, 0` |
| `texture` | the picture (section 6.14) | `Player.texture = load.texture("pictures/cat.png")` |
| `rounding` | rounds the corners, in pixels; a big value gives a circle | `Button.rounding = 20` |
| `shape` | `"Square"`, `"Circle"` or `nil` (what is drawn without a picture) | `Ball.shape = "Circle"` |
| `fixed` | `true`: stays on the screen and ignores the camera (buttons, score) | `Score.fixed = true` |
| `visible` | `false` hides the object and its children: not drawn, no taps; physics and scripts go on | `Ghost.visible = false` |
| `flipX` | `true` mirrors the picture (and its collision) left to right | `Player.flipX = true` |
| `exists` | read only: `false` after the object was destroyed (on a bare name: when no object of that name is in the scene) | `if e.exists then ... end`, `if Coin.exists then ... end` |

Physics properties (section 6.25):

| Property | Meaning |
|----------|---------|
| `type` | physics body: `dynamic`, `static`, `kinematic` or `nil` (no physics, the default) |
| `gravity` | percent of the game's gravity this object feels; 100 = normal |
| `body.shape`, `body.rounding`, `body.canRotate`, `body.sensor`, `body.friction`, `body.bounce` | body settings |
| `collision` | collision shapes from a `.mcol` file (section 6.26) |
| `isGrounded` | read only: `true` while it stands on something |
| `groundCheck.distance`, `groundCheck.angle` | how `isGrounded` looks for ground |
| `animation` | frame animations (section 6.28) |

Parts with their own properties:

| Part | Its properties |
|------|----------------|
| `texture` | `texture.scale` (picture size inside the object), `texture.rounding` (rounds only the picture), `texture.flipX` (mirrors only the picture) |
| `color` | `color.r`, `color.g`, `color.b` (0–255), `color.a` (0–100) |
| `collision` | `collision.flipX` (mirrors only the collision), `collision.path` (read only) |
| `body` | `rounding`, `shape`, `canRotate`, `sensor`, `friction`, `bounce` |
| `groundCheck` | `distance`, `angle` |
| `animation` | `play(...)`, `stop`, `pause`, `resume`, `speed`, `loop`, `name` |

Methods:

| Method | What it does |
|--------|--------------|
| `obj.move(dx, dy)` | moves by dx, dy pixels and stops at walls (section 6.25) |
| `obj.jump(speed)` | sets the upward speed in pixels per second (dynamic objects only) |
| `obj.isTouching(name)` | `true` while touching an object with that name (or that object) |
| `obj.isTouching.class(className)` | `true` while touching an object of that class |
| `obj.shake(magnitude, frequency, seconds)` | shakes the picture for a while (section 6.27) |

**Defaults.** A new object: `alpha` 100, `scale` 1, `rotation` 0, `color` white, `visible` true,
`fixed` false, `flipX` false, `gravity` 100, `type` nil. Without a size, an object with a picture
has the picture's size; an object without a picture is 100 × 100.

**Several values.** `size`, `xy` and `color` take several values separated by commas. Reading them
gives a list: `Player.xy` is `[x, y]`, so `Player.xy[0]` is `x`.

**Allowed ranges.** `alpha` and `volume` are 0–100, color channels 0–255, `color.a` 0–100,
`rounding` 0 or more. A number out of range written in the code (`A.alpha = 150`) is a compile
error. A value computed out of range while the game runs is a run-time error in editor runs, and is
changed to the nearest allowed value in exported games.

**Part examples:**

```murka
create.Picture("Cat", 0, 0, "pictures/cat.png")
Cat.texture.scale = 2          # the picture is drawn 2 times bigger; the object keeps its size
Cat.texture.rounding = 10      # rounds only the picture's corners
Cat.color.r = 200              # change only the red channel of the tint
Cat.flipX = true               # look to the other side
print(Cat.size, Cat.xy)
```

### 6.6 Colors

A color can be written in several ways:

```murka
create.Square("A", 0, 0, 100, 100)
A.color = 255, 0, 0               # red, green, blue (0-255)
A.color = 255, 0, 0, 50           # with alpha (0-100)
A.color = "#32a836"               # hex, in quotes
A.color = RGB(0, 128, 255)        # a color value
A.color = RGBA(0, 0, 0, 50)       # a color value with alpha
A.color.g += 50                   # change one channel
print(A.color, A.color.r)
```

- `"#rgb"`, `"#rrggbb"` and `"#rrggbbaa"` work. The quotes are required, because `#` starts a
  comment.
- Colors have no names: `"red"` is an error.
- For a shape (square, circle) `color` is the fill color. For a picture it is a **tint**: white
  (the default) shows the picture as it is.
- `color.a` and the 4th value of `RGBA` are 0–100, like `alpha`.

### 6.7 Smooth changes (.smooth)

Write `.smooth` after a property to change it **smoothly** over time (a "tween"):

```murka
create.Square("Box", 0, 0, 100, 100)
Box.x.smooth = 300, 1              # move to x = 300 in 1 second
Box.alpha.smooth = 0, 0.5          # fade out in 0.5 seconds
Box.rotation.smooth = 90, 2        # turn to 90 degrees in 2 seconds
Box.size.smooth = 200, 50, 0.5     # several values: the last one is the time
Box.color.smooth = RGB(255, 0, 0), 0.5
Box.xy.smooth = 100, -100, 1
camera.zoom.smooth = 1.5, 1
```

Rules:

- The **last** value is the time in seconds. The values before it are the target (one for `x`, two
  for `size` and `xy`, a color for `color`).
- The change runs in the background. The next line runs at once. To wait until it ends, use
  `wait(...)`.
- A new smooth change of the same property replaces the old one. Setting the property directly
  (`Box.x = 0`) stops it.
- It starts slowly and ends slowly (ease in and out).
- It follows `game.timeScale`, stops while `game.paused` is true, and stops when the object is
  destroyed.
- It works on number properties of objects, the camera, sounds (`Music.volume.smooth = 0, 2`),
  `animation.speed`, and number fields of your classes (`self.hp.smooth = 0, 1`).
- Inside a class, `alpha.smooth = 0, 1` works without `self.`.
- `true`/`false` properties (`visible`, `fixed`, `flipX`) cannot change smoothly.

Do not mix it up with `camera.smooth = 0.2`: that is a normal camera setting (section 6.17).

### 6.8 Classes as game objects

In a game, every class is a kind of game object (section 5.16). A class without `extends` extends
`GameObject`.

**Make an object of a class:**

```text
create.class.ClassName(name, x, y)
create.class.ClassName(name, x, y, extra values for init...)
create.ClassName(name, x, y)          (a short form)
```

**Set properties for every object** in the class body:

```murka
class Player
    var speed: float = 300
    texture = load.texture("pictures/cat.png")
    size = 128, 128
    type = dynamic
    body.canRotate = false

    func update(dt)
        if touch.pressed then
            if touch.x > x then
                move(speed * dt, 0)
            else
                move(-speed * dt, 0)
            end
        end
    end
end

create.Square("Ground", 0, -500, 720, 40).type = static
create.class.Player("Player", 0, 0)
```

**Order when an object is made:**

1. the object is made;
2. the class body lines and field values run, parent class first;
3. `init(extra values)` runs, if the class has it;
4. the name, `x` and `y` from `create` are set (they win over the class body);
5. the object enters the scene;
6. `ready()` runs. The line after `create` runs when `ready()` has finished or waits.

**Events inside a class** (section 6.9): `func pressed()`, `func hold()`, `func released()` mean
"this object was tapped / held / released"; you may also write them without `func`:
`pressed() ... end`. `func collision(other)` means "this object touched something".

**Timers inside a class.** An `every` block in the class body gives each object its own timer
(section 5.20):

```murka
class Lamp
    shape = "Square"
    every 500 ms do
        visible = not visible      # blinks twice a second
    end
end

create.class.Lamp("Lamp", 0, 0)
```

**A class and an object with one name.** `create.class.Player("Player", 0, 0)` and then
`Player.jump(500)` works: the bare name `Player` means the object. Class constants also work
through the object: `Player.MAX_HP`.

### 6.9 Events: pressed, hold, released, collision, back

An **event handler** is code that runs when something happens. Write the event, the object's name
in quotes, the code, and `end`:

```murka
create.Square("PlayButton", 0, 0, 300, 100)
create.Square("Left", -250, -500, 150, 150)
create.Square("Hero", 0, -300, 80, 80)

pressed("PlayButton")             # a finger went down on PlayButton
    print("play!")
end

hold("Left")                      # 60 times a second while a finger is on Left
    Hero.move(-5, 0)
end

released("PlayButton")            # the finger left PlayButton
    print("released")
end
```

You can also write the word `func` in front: `func pressed("PlayButton") ... end` means exactly the
same. Many examples in this manual use that form. A short handler fits on one line:

```murka
create.Square("Jump", 250, -500, 150, 150)
create.Square("Hero", 0, -300, 80, 80)
Hero.type = dynamic
create.Square("Floor", 0, -400, 720, 40).type = static

pressed("Jump") Hero.jump 500 end
```

If your file has its own function or variable named like an event (for example `func pressed(a)`),
`pressed("A")` calls it instead, and the editor warns you. Rename your function.

| Event | When |
|-------|------|
| `pressed` | a finger goes down on the object |
| `hold` | **60 times a second** while a finger is on the object (so `x -= 5` in `hold` moves 300 pixels per second on every phone) |
| `released` | the finger that was on the object lifts, or slides off it |
| `collision` | two physics objects start touching (section 6.25) |
| `back` | the Android Back button (no name) |

**Where handlers can be written:**

| Written | Meaning |
|---------|---------|
| top level: `func pressed("A")` | object `A` was tapped |
| top level: `func collision("A")` | anything touched `A` |
| top level: `func collision("A", "B")` | `A` touched `B` |
| top level: `func collision.class("A", "B")` | an object of class `A` touched an object of class `B` (also `collision.class("A")`) |
| in a class: `func pressed()`, `func hold()`, `func released()` | **this** object was tapped / held / released |
| in a class: `func collision("Enemy")`, `func collision.class("Enemy")` | **this** object touched `Enemy` / an object of class `Enemy` |
| in a class: `func collision(other)` | this object touched anything; `other` is that object |
| in a class: `func pressed("A")` | object `A` was tapped (runs for every object of this class) |

Each of these works without `func` too: `pressed("A") ... end`, and in a class `pressed() ... end`.
Only a handler with a parameter needs `func`: `func collision(other) ... end`.

Details:

- A handler is not a normal function: you cannot call it by name. You may write several handlers
  for the same event; they run in the order they are written.
- Only the **topmost** object under the finger gets `pressed`/`hold`/`released` (objects with
  `fixed = true` are above all others). Objects without any press handler let the touch through to
  the objects below.
- An invisible object (`alpha = 0`) still takes taps. A hidden object (`visible = false`) does not.
- With multitouch, each finger works on its own: `hold("Left")` and `pressed("Jump")` work at the
  same time.
- `wait` works inside handlers.
- A handler for a name that the project does not know gives a warning: check the spelling.
- Handlers in a scene script work while that scene is shown.
- The name in quotes may be a **group** (section 6.32): `pressed("Menu")` runs when any object of
  the group `Menu` is tapped, and `event.object` is that object.

**Back button.** `back()` runs when the Android Back button is pressed (on a computer:
Backspace).

```murka
back()
    game.exit
end
```

(`func back() ... end` is the same.)

- Write it at the top level of the scene script or of an imported file (not in a class). It has no
  name in quotes and no parameters.
- **A game never closes on Back by itself.** Without `func back()`, Back does nothing in an
  exported game. (In editor runs, Back without `func back()` returns to the editor.)

### 6.10 The event value

Inside every handler there is a hidden value named **`event`**. It tells what happened:

| Field | Meaning |
|-------|---------|
| `event.object` | the object of the event (in a class: `self`) |
| `event.other` | the other object in a collision |
| `event.touch` | the finger: `event.touch.x`, `event.touch.y`, `event.touch.id` |
| `event.scrolled` | in `released`: `true` when a scroll took the finger (section 6.29) |

```murka
for i in range(3) do
    create.Circle("Coin", -200 + i * 200, 0, 40)
end

func pressed("Coin")
    print("tapped at", event.touch.x, event.touch.y)
    destroy.object(event.object)       # destroys the coin that was tapped
end
```

In `input(event)` the event has other fields (section 6.20).

### 6.11 create

`create` makes objects. Each call gives the new object back. New objects appear in the current scene
at once, and their `ready()` runs at once.

| Call | Makes |
|------|-------|
| `create.Square(name, x, y, width, height)` | a rectangle |
| `create.Circle(name, x, y, radius)` | a circle |
| `create.Text(name, x, y, scale, color, text)` | a text (section 6.24) |
| `create.Picture(name, x, y, path)` | an object that shows a picture, with the picture's size |
| `create.Picture(name, x, y, path, width, height)` | the same, with this size |
| `create.Scroll(name, x, y, width, height)` | a scrolling area (section 6.29) |
| `create.Joystick(name, x, y, width, height, radius)` | an on-screen joystick (section 6.30) |
| `create.Animation(name, picture, ...)` | a named frame animation (section 6.28); not an object |
| `create.class.ClassName(name, x, y, ...)` | an object of your class (section 6.8) |
| `create.shape.Square(...)`, `create.shape.Circle(...)` | a shape, also when you have a class named `Square` or `Circle` |
| `create.Group(name, objects...)` | a group of objects, not an object itself (section 6.32) |

- Every built-in kind can also be written in small letters: `create.square`, `create.circle`,
  `create.text`, `create.picture`, `create.scroll`, `create.joystick`, `create.animation`,
  `create.group`. Class names must be written exactly.
- If you have a class with the name of a built-in kind (`class Square`), plain `create.Square` is
  an error; write `create.shape.Square(...)` or `create.class.Square(...)`.
- The color of `create.Text` is one value: `RGB(255, 255, 255)`, `"#ffffff"` or a list
  `[255, 255, 255]`.
- The path of `create.Picture` is a text in quotes, from the project folder.

```murka
create.Square("Ground", 0, -500, 720, 60)
create.Circle("Ball", 0, 300, 40)
create.Text("Score", 0, 550, 1, RGB(255, 255, 255), "Score: 0")
create.Picture("Cat", 0, 0, "pictures/cat.png")
create.Picture("BigCat", 200, 0, "pictures/cat.png", 200, 200)
var box = create.square("Box", -200, 0, 50, 50)
box.color = "#ffaa00"
```

### 6.12 destroy

| Call | What it destroys |
|------|------------------|
| `destroy.object(name)` | the object with this name (the oldest one); also takes an object: `destroy.object(self)` |
| `destroy.shape(shape)` | every object whose `shape` is `"Square"` or `"Circle"` |
| `destroy.class(className)` | every object of this class (and its child classes) |
| `destroy.group(name)` | every object of the group, and the group (section 6.32) |
| `destroy.all()` | every object of the current scene |

- The name stops working at once. The object disappears at the end of the frame.
- Destroying an object also destroys its children, stops its smooth changes and its waiting code.
- `destroy.object("Name")` with no such object is an error. Destroying an object that is already
  destroyed (through a variable) does nothing.

```murka
create.Square("Box", 0, 0, 100, 100)
wait(1)
destroy.object("Box")
```

### 6.13 find

| Call | Gives |
|------|-------|
| `find.object(name)` | the object with this name (the oldest), or `nil` if there is none |
| `find.objects(name)` | a list of every object with this name, oldest first (empty if none) |
| `find.objectAt(name, index)` | the object at this place of `find.objects(name)` |
| `find.class(className)` | a list of every object of this class (and its child classes) |
| `Name[index]` | the short form of `find.objectAt("Name", index)` |
| `find.group(name)` | the group with this name, or `nil` if there is none (section 6.32) |

- The lists are **snapshots**: objects made later are not added. Objects destroyed later stay in
  the list; check `obj.exists`.
- `find.object` gives `nil` when nothing is found. Check it before you use it:

```murka
var boss = find.object("Boss")
if boss != nil then
    boss.alpha = 50
else
    print("no boss yet")
end
```

- `Enemy[9]` with only 3 objects named `Enemy` is an error that says how many exist.
- `Enemy[0] = ...` is an error: change a property instead (`Enemy[0].x = 5`).
- Count objects with `len(find.objects("Enemy"))`.

### 6.14 load

| Call | Gives |
|------|-------|
| `load.texture(path)` | a picture (PNG or JPEG) for `obj.texture` |
| `load.font(path)` | a font (TTF or OTF) for `obj.font` |
| `load.audio(name, path)` | loads a sound (WAV, OGG, MP3) under a name (section 6.19) |
| `load.collision(path)` | collision shapes from a `.mcol` file (section 6.26) |
| `load.data(key)`, `load.data(key, default)` | a saved value (section 6.15) |

- Paths are texts in quotes, from the project folder, with `/`: `"pictures/cat.png"`.
- A file is read once and kept: loading the same path again is fast.
- A missing or broken file is an error of that line. `murka check` and the editor's checks also
  report a missing file written as a text in quotes.
- Pictures may be up to 16384 pixels on a side (50 million pixels in all). If a phone's graphics
  chip cannot hold a big picture, it is shrunk automatically when drawn.

```murka
create.Square("Hero", 0, 0, 128, 128)
Hero.texture = load.texture("pictures/cat.png")
create.Text("Title", 0, 300, 1.5, RGB(255, 255, 255), "Hello")
Title.font = load.font("fonts/pixel.ttf")
```

### 6.15 Save data

Save data keeps values **between game starts** (records, settings, progress).

| Call | What it does |
|------|--------------|
| `save.data(key, value)` | stores a value under a key (a text) |
| `load.data(key)` | gives the saved value, or `nil` if nothing is saved |
| `load.data(key, default)` | gives the saved value, or `default` if nothing is saved |
| `save.delete(key)` | forgets a saved value |
| `save.all()` | stores every global variable under its own name |

```murka
var best = load.data("Record", 0)
var score = 120
if score > best then
    save.data("Record", score)
    print("new record!")
end
save.data("Settings", {music: 80, sound: true})
print(load.data("Settings"))
```

- Values that can be saved: numbers, texts, `true`/`false`, `nil`, and lists and maps of these.
  Saving an object, a function or a picture is an error.
- The value is kept in memory at once and written to the file at the end of the frame (and when the
  game is paused or closed). You do not need a "flush" command.
- `save.all()` saves every `global` variable. Read one back with `load.data("name")`. Globals whose
  value cannot be saved are skipped with a warning.
- Editor runs keep their own save data, separate from the exported game.
- Save data is removed when the game is uninstalled.

### 6.16 scene

| Call | What it does |
|------|--------------|
| `scene.switch(name)` | goes to another scene (at the end of this frame) |
| `scene.reload()` | starts the current scene again |
| `scene.preload(name)` | prepares a scene in memory (pictures, fonts), so the next switch is faster |
| `scene.unload(name)` | forgets a prepared scene |

```murka
create.Square("PlayButton", 0, 0, 300, 120)

func pressed("PlayButton")
    scene.switch("Level2")
end
```

- The switch happens at the end of the frame. The code after `scene.switch` still runs in this
  frame.
- A name that is not a scene is an error with a "did you mean" hint.
- Scenes are made in the editor (**New scene**, section 4.10), not in code.
- `scene.reload` and `scene.reload()` both work.

### 6.17 camera

The camera decides which part of the world is shown. Without camera code, the camera is at (0, 0)
with zoom 1. `Camera` (with a capital C) is another spelling of `camera`.

| Property / call | Meaning |
|-----------------|---------|
| `camera.follow(name)` | the camera follows the object (a name or an object) |
| `camera.smooth = seconds` | how softly it follows: 0 = at once; bigger = slower (about the seconds it needs to catch up) |
| `camera.offset = x, y` | shift from the followed object |
| `camera.x`, `camera.y` | the camera center; setting them stops following |
| `camera.zoom` | 1 = normal, 2 = everything twice as big |
| `camera.stop` | stops following |
| `camera.reset` | back to (0, 0), zoom 1, offset 0, not following, no shake |
| `camera.limit.left`, `.right`, `.top`, `.bottom` | the camera never shows anything beyond these lines; `nil` = no limit |
| `camera.shake(magnitude, frequency, seconds)` | the whole view shakes (section 6.27) |

```murka
create.Square("Ground", 0, -500, 4000, 60)
create.Square("Hero", 0, 0, 80, 80)
camera.follow("Hero")
camera.smooth = 0.3
camera.offset = 0, 150
camera.limit.left = -2000
camera.limit.right = 2000
camera.zoom = 1.2

func update(dt)
    Hero.x += 200 * dt
end
```

- Objects with `fixed = true` (and `draw.fixed` drawings) ignore the camera: use this for buttons
  and the score.
- `camera.zoom.smooth = 2, 1` is a smooth zoom.
- Limits use the visible area, so they depend on the zoom and the screen shape.

### 6.18 draw

`draw` makes simple drawings **for one frame**. You draw inside `func draw()`, which runs every
frame, so the picture is always up to date.

| Call | Draws |
|------|-------|
| `draw.rect(x, y, width, height, color)` | a filled rectangle; `x, y` is the **top-left corner** (it goes to the right and down) |
| `draw.circle(x, y, radius, color)` | a filled circle; `x, y` is the center |
| `draw.line(x1, y1, x2, y2, width, color)` | a line |
| `draw.fixed = true` | the next drawings of this `draw()` ignore the camera |

The color may be left out (white). The line width may be left out (1).

```murka
var health = 70

func draw()
    draw.fixed = true                                   # stays on the screen
    draw.rect(-300, 600, 200, 20, RGB(80, 80, 80))      # background of the bar
    draw.rect(-300, 600, health * 2, 20, RGB(0, 255, 0))
    draw.circle(0, 0, 10, RGB(255, 0, 0))
    draw.line(-100, -100, 100, 100, 3, RGBA(255, 255, 255, 50))
end
```

- `func draw()` can be in a scene script (drawings of the scene) or in a class (drawings of that
  object, drawn right above it).
- Calling `draw.*` anywhere else (for example in `update`) is an error.
- `draw()` must not change the game: no `create`, `destroy`, property changes, `wait`, scene
  switches or saves there. It may read anything.
- Every `draw()` call starts with `draw.fixed = false`.
- Inside `func draw()`, `draw.rect` still means the engine's `draw` module.
- There is no `draw.text`. Use a Text object (section 6.24).
- Drawings do not need to be cleared: they last one frame.

Drawing order: each object's drawings right above that object; the scene's drawings above all world
objects; then `fixed` objects; then `fixed` drawings.

### 6.19 audio

**Load a sound with a name**, then play it by name:

```murka
load.audio("Jump", "sounds/jump.wav")
load.audio("Music", "sounds/music.ogg")

audio.play("Music", true)       # true: repeat forever
audio.play("Jump")
audio.play("sounds/catch.wav")  # a file path also works (loaded on first use)

Music.volume = 80               # 0-100
Music.volume.smooth = 0, 2      # fade out in 2 seconds
audio.volume = 70               # volume of all sounds
```

| Call / property | Meaning |
|-----------------|---------|
| `load.audio(name, path)` | loads a sound or music file (WAV, OGG, MP3) under a name; gives the sound |
| `audio.play(nameOrPath)` | plays a sound once |
| `audio.play(nameOrPath, true)` | plays it again and again |
| `audio.volume` | volume of all sounds, 0–100 |
| `Name.play()`, `Name.play(true)` | plays the sound (a new copy) |
| `Name.pause` | pauses every copy of the sound |
| `Name.resume` | goes on where `pause` stopped |
| `Name.stop` | stops every copy of the sound |
| `Name.volume` | volume of this sound, 0–100 |
| `audio.Name` | always the sound named `Name` |

**Names of sounds.** After `load.audio("Music", ...)`, you can write `Music.stop` or
`audio.Music.stop`. If an object has the same name as a sound (for example a button `Jump` and a
sound `Jump`), the bare name `Jump` means the **object**, and the compiler warns. Then write
`audio.Jump` for the sound.

Details:

- Each `play` of a short sound starts a new copy, so quick effects can overlap. A long sound (music)
  starts again from the beginning instead.
- `play` after `pause` starts a new copy: use `resume` to go on.
- Files up to 10 seconds are loaded into memory. Longer files (music) are streamed while they play.
- Sounds go on when the scene changes (music keeps playing).
- `game.paused = true` pauses all sounds. `game.paused = false` lets them go on. A sound that you
  paused yourself stays paused.
- `game.restart` stops all sounds and sets all volumes back to 100.
- At most 32 sounds play at once.
- `volume` is percent: write `50` for half, not `0.5`. Equal steps sound like equal steps of
  loudness.

### 6.20 touch, input(event) and keys

**The touch module** tells where the fingers are:

| Property | Meaning |
|----------|---------|
| `touch.pressed` | `true` while at least one finger is down |
| `touch.x`, `touch.y` | position of the first finger (world coordinates) |
| `touch.id` | id of the first finger, or `nil` |
| `touch.count` | how many fingers are down |
| `touch[i].x`, `touch[i].y`, `touch[i].id` | each finger; `touch[0]` went down first |

```murka
create.Circle("Dot", 0, 0, 30)

func update(dt)
    if touch.pressed then
        Dot.xy = touch.x, touch.y         # the dot follows the finger
    end
    if touch.count == 2 then
        print("two fingers:", touch[1].x, touch[1].y)
    end
end
```

- Positions are in world coordinates (through the camera), so `Player.x = touch.x` works with a
  moving camera.
- With no finger down: `touch.pressed` is `false`, `touch.count` is 0, `touch.id` is `nil`, and
  `touch.x`/`touch.y` keep the last position (0, 0 before the first touch).
- `touch[i]` is `nil` when fewer fingers are down. Check `touch.count` first.
- Multitouch is on by default. `game.multitouch = false` makes the game see only one finger.
- For a quick tap, `touch.pressed` may already be `false` inside `pressed`. Use `event.touch` there.

**`func input(event)`** receives every raw event:

| Field | Meaning |
|-------|---------|
| `event.type` | `"down"`, `"move"`, `"up"` or `"key"` |
| `event.x`, `event.y`, `event.id` | the finger (for touches) |
| `event.touch` | the finger (`x`, `y`, `id`), or `nil` for keys |
| `event.key` | the key (for key events) |

```murka
func input(event)
    if event.type == "down" then
        print("finger down at", event.x, event.y)
    elif event.type == "key" then
        print("key:", event.key)
    end
end
```

**Keys.** Only key presses are reported (no key releases, no repeats). Key names: `"back"`,
`"left"`, `"right"`, `"up"`, `"down"`, `"space"`, `"enter"`, `"a"` to `"z"`, `"0"` to `"9"`. On
Android they come from hardware keyboards and gamepads. The Back button is `"back"`; reading it in
`input` changes nothing (use `func back()` to react to Back).

### 6.21 screen

| Property | Meaning |
|----------|---------|
| `screen.width`, `screen.height` | the visible game area in game pixels |
| `screen.orientation` | `"portrait"` or `"landscape"`: how the game is shown now |
| `screen.dpi` | dots per inch of the screen |

The visible area is at least the design size. On phones with another shape, the longer side shows
more. To place something at an edge, use `screen.width / 2` and `screen.height / 2`:

```murka
create.Square("PauseButton", 0, 0, 80, 80)
PauseButton.fixed = true

func update(dt)
    PauseButton.x = screen.width / 2 - 60      # always 60 px from the right edge
    PauseButton.y = screen.height / 2 - 60     # and 60 px from the top
end
```

**Auto orientation.** In an **Auto** project, the game turns with the phone. After a turn,
`screen.width`, `screen.height` and `screen.orientation` change. There is no callback and nothing
moves by itself, so read these values in `update` (as above) if you place things at the edges.

### 6.22 device and hardware

Read-only information about the phone (or computer). None of these needs a permission.

| Property | Example value |
|----------|---------------|
| `device.model` | `"Pixel 7"` |
| `device.manufacturer` | `"Google"` |
| `device.os` | `"Android"` (on a computer: `"Linux"`) |
| `device.osVersion` | `"14"` |
| `hardware.cpu` | the processor name |
| `hardware.gpu` | the graphics chip name |
| `hardware.ram` | total memory in MB (a whole number) |

Unknown values are `""` (and `hardware.ram` is 0).

```murka
print(device.manufacturer, device.model, device.os, device.osVersion)
print(hardware.ram, "MB")
```

### 6.23 game

| Property / call | Meaning |
|-----------------|---------|
| `game.gravity` | world gravity in percent: 100 = normal, 0 = none |
| `game.paused` | `true` stops physics, `update`, animations, smooth changes, `wait` and sounds; touch events still work |
| `game.timeScale` | slow motion below 1, fast above 1 (0.5 = half speed) |
| `game.fpsLimit` | the most frames per second (0 = no limit) |
| `game.multitouch` | `false`: the game sees only one finger |
| `game.restart` | starts the game again from the main scene; globals are reset |
| `game.exit` | closes the game (in editor runs: back to the editor) |

The start values come from the project settings (`project.mproj`, section 7.2).

A pause button:

```murka
create.Square("PauseButton", 300, 580, 80, 80)
PauseButton.fixed = true

func pressed("PauseButton")
    game.paused = not game.paused
end
```

Touch handlers and `input(event)` still run during a pause, so the same button can resume the game.

### 6.24 Text objects

```text
create.Text(name, x, y, scale, color, text)
```

```murka
create.Text("Score", 0, 500, 1, RGB(255, 255, 255), "Score: 0")
Score.fixed = true
var points = 0

func pressed("Score")
    points += 1
    Score.text = f"Score: {points}"
end
```

Text properties (in addition to the normal object properties):

| Property | Meaning |
|----------|---------|
| `text` | the shown text; `\n` starts a new line; numbers and other values are shown as `print` shows them |
| `font` | the font: `Score.font = load.font("fonts/pixel.ttf")`; `nil` = the default font (Noto Sans) |
| `color` | the letter color |
| `scale` | the letter size: 1 = 32-pixel letters |
| `size` | read: the measured text box at scale 1 (useful to place things next to the text) |

- Lines are centered on the object's `x`, `y`. There is no automatic line wrapping.
- Latin, Cyrillic and Greek letters work. Arabic, Indic scripts and color emoji are not supported.
- `Score.text = score` shows a number. `nil` is an error: write `""` for an empty text.
- To make a text class, write `class Title extends Text`.

### 6.25 Physics

Objects with a physics **body** fall, collide and bounce. Set the body type with `type`:

| Type | Behavior |
|------|----------|
| `dynamic` | falls, turns, is pushed, collides |
| `static` | never moves (floors, walls) |
| `kinematic` | moves only by code (moving platforms); collides only after `body.shape` is set |
| `nil` | no physics (the default) |

```murka
create.Square("Ground", 0, -500, 720, 40)
Ground.type = static

create.Square("Box", 0, 300, 80, 80)
Box.type = dynamic

create.Circle("Ball", 100, 500, 30)
Ball.type = dynamic
Ball.body.bounce = 80
```

`dynamic`, `static` and `kinematic` are written without quotes.

**Gravity.** `game.gravity` (default 100) is the world's gravity in percent: 100 is normal (980
pixels per second², down). `obj.gravity` (default 100) is the percent of the world gravity this
object feels: 300 falls three times as hard, 0 floats, a negative value floats up.

**Moving:**

| Way | What it does |
|-----|--------------|
| `obj.move(dx, dy)` | moves by dx, dy pixels and **stops at walls**; pushes loose objects |
| `obj.x = 50` | puts the object there at once (a "teleport"; may go into walls) |
| `obj.jump(speed)` | sets the upward speed in pixels per second (dynamic objects only) |

- `move` of a dynamic or kinematic object happens in the next physics step. `x` read right after
  `move` is still the old value.
- A dynamic object slides along walls. A kinematic object stops at the first obstacle; while it
  moves, it carries dynamic objects (a lift).
- An object without a body moves at once, like `x += dx`.
- `jump` does not check the ground. Write `if isGrounded then jump(500) end`.
- Inside a class, write `move(5, 0)` and `jump(500)` without the object name.

**Touching:**

| Property / method | Meaning |
|-------------------|---------|
| `obj.isGrounded` | `true` while it stands on something (walls do not count) |
| `obj.isTouching(name)` | `true` while touching an object with that name (or that object) |
| `obj.isTouching.class(className)` | `true` while touching an object of that class |
| `obj.groundCheck.distance` | how far below to look for ground, pixels (default 2) |
| `obj.groundCheck.angle` | the steepest ground that still counts, degrees (default 45) |

**Body settings:**

| Property | Meaning |
|----------|---------|
| `body.canRotate = false` | keeps a dynamic object upright (good for players) |
| `body.friction` | 0–200 percent, default 60. 0 is slippery ice. |
| `body.bounce` | 0–100 percent, default 0. The part of the speed kept in a bounce. |
| `body.sensor = true` | the body touches (collision events, `isTouching`) but never pushes and is never pushed |
| `body.shape` | the collision shape (section 6.26) |
| `body.rounding` | rounds the corners of the body only |

**Collision events:**

```murka
create.Square("Ground", 0, -500, 720, 40).type = static
create.Square("Player", 0, 0, 80, 80)
Player.type = dynamic
Player.body.canRotate = false
create.Circle("Coin", 0, -300, 25)
Coin.type = static
Coin.body.sensor = true            # the player goes through the coin

func collision("Player", "Coin")
    print("coin!")
    destroy.object(event.other)    # event.other is the Coin
end

func collision("Player", "Ground")
    print("landed")
end
```

- A collision event runs once when two objects **start** touching.
- One of the two objects must be **dynamic** (static and kinematic objects do not collide with each
  other).
- `func collision("A", "B")`: `event.object` is the `A`, `event.other` is the `B`.
- An object destroyed in a handler is skipped by the following handlers.

**Sensors.** A sensor body (`body.sensor = true`) is good for things to pick up (coins, fish) and
zones to enter. A **dynamic** sensor still falls and goes through the ground, so usually make
pickups `static` sensors. Standing on a sensor does not count as `isGrounded`, and `move` ignores
sensors.

**When does an object get its body?** At the next physics step after `type` is set, or at once when
`move`, `jump`, `isTouching` or `isGrounded` is used. `type = nil` removes the body.

**Units.** 100 pixels are one meter for the physics.

**Debug outlines.** Long-press **Run** → **Run with collision outlines** to see the bodies.

### 6.26 Collision shapes and .mcol files

`body.shape` chooses the shape of a physics body:

| Value | Shape |
|-------|-------|
| `"auto"` | (default) the outline of the object's picture; for objects without a picture a rectangle of the object's size, or a circle for `create.Circle` objects. Kinematic objects get no automatic shape. |
| `"box"` | a rectangle of the object's size (rounded by `rounding`) |
| `"circle"` | a circle (diameter: the smaller side) |
| `"texture"` | always the outline of the picture (also for circles and kinematic objects) |
| `"collision"` | the shapes of the object's collision file (set by `obj.collision = ...`) |
| `nil` | no collision (a dynamic object then falls through everything) |

The words can be written **with or without quotes**: `Cat.body.shape = box` is the same as
`Cat.body.shape = "box"`.

```murka
create.Circle("Ball", 0, 300, 40)
Ball.type = dynamic
Ball.body.shape = circle
if Ball.body.shape == circle then
    print("a round body")
end
```

Without quotes they work only after `body.shape =` (and when you compare with `body.shape`).
Anywhere else write them in quotes: `var shape = "box"`. If you have your own variable named `box`,
`body.shape = box` uses your variable, and the editor warns you: then write `"box"`.

**Collision files.** Make a `.mcol` file in the collision editor (section 4.12), then use it:

```text
obj.collision = load.collision("collisions/cat.mcol")
```

```murka
create.Square("Ground", 0, -500, 720, 40).type = static
create.Picture("Cat", 0, 0, "pictures/cat.png")
Cat.type = dynamic
Cat.collision = load.collision("collisions/cat.mcol")    # also sets body.shape = "collision"
print(Cat.body.shape, Cat.collision.path)
```

- Setting `collision` sets `body.shape = "collision"`. `Cat.collision = nil` goes back to `"auto"`.
- The shapes follow the object's size: they are stretched when the object is bigger than the
  picture.
- `flipX` mirrors the picture and the collision. `texture.flipX` mirrors only the picture.
  `collision.flipX` mirrors only the collision. Two switches cancel each other.
- An animated object keeps the outline of the picture its body was made from (frames do not change
  the body).
- `rounding` does not round an outline or a collision file. Use `body.shape = "box"` for a rounded
  rectangle.
- A collision event runs once per start of touching, even if several pieces touch.

### 6.27 Shake

```text
obj.shake(magnitude, frequency, seconds)
camera.shake(magnitude, frequency, seconds)
```

- `magnitude`: how far it moves, in pixels.
- `frequency`: shakes per second (0.1 to 60).
- `seconds`: how long. The shake gets weaker until it stops.

```murka
create.Square("Box", 0, 0, 100, 100)
Box.shake(10, 8, 0.5)          # the box shakes for half a second
camera.shake(30, 6, 1)         # the whole view shakes for 1 second
```

- All three values are required.
- `obj.shake(0, 0, 0)` or `camera.shake(0, 0, 0)` stops a shake. A new shake replaces the running
  one.
- The shake is **only visual**: `x`, `y`, physics and taps use the place without the shake.
- Children of the object shake with it.
- A camera shake does not move `fixed` objects and `draw.fixed` drawings.
- It follows `game.timeScale` and stops during `game.paused`. `camera.reset` stops a camera shake.

### 6.28 Animations

A frame animation is a list of pictures shown one after another.

**1. Make the animation** (once, for the whole game):

```text
create.Animation(name, picture1, picture2, ...)
```

**2. Play it on an object:**

```text
obj.animation.play(name)
obj.animation.play(name, framesPerSecond, loop)
```

```murka
create.Animation("CatRun", "pictures/cat_run1.png", "pictures/cat_run2.png",
    "pictures/cat_run3.png", "pictures/cat_run4.png")
create.Picture("Cat", 0, 0, "pictures/cat_sit.png", 128, 96)
Cat.animation.play("CatRun", 12, true)     # 12 frames per second, repeat
print(Cat.animation.name)                  # CatRun
wait(2)
Cat.animation.stop                         # back to the first frame
Cat.texture = load.texture("pictures/cat_sit.png")
```

| Property / call | Meaning |
|-----------------|---------|
| `obj.animation.play(name, fps = 12, loop = true)` | starts the animation |
| `obj.animation.stop` | stops and shows the first frame; `name` becomes `nil` |
| `obj.animation.pause` | freezes on the current frame |
| `obj.animation.resume` | goes on after `pause` |
| `obj.animation.speed` | frames per second (default 12); can change smoothly |
| `obj.animation.loop` | `true`: starts again after the last frame; `false`: stops on it |
| `obj.animation.name` | the playing animation, or `nil` |

- Animation names are only used as texts (`"CatRun"`), so they never clash with object names.
- Playing the animation that already plays does **not** restart it. So you can call `play` every
  frame in `update`.
- A play-once animation (`loop = false`) stays on its last frame, and `name` becomes `nil`. So
  `if Cat.animation.name == nil` tells that it ended.
- Setting `texture` stops the animation.
- Animations live for the whole game: scene changes keep them.
- `create.Animation` also takes a list of paths: `create.Animation("Run", ["a.png", "b.png"])`.
- Animations follow `game.timeScale` and stop while `game.paused` is true.

Switching between run, jump and idle:

```murka
create.Animation("Run", "pictures/cat_run1.png", "pictures/cat_run2.png")
create.Square("Ground", 0, -500, 720, 40).type = static
create.Picture("Player", 0, 0, "pictures/cat_sit.png", 128, 96)
Player.type = dynamic
Player.body.canRotate = false

func update(dt)
    if not Player.isGrounded then
        Player.texture = load.texture("pictures/cat_jump.png")
    elif touch.pressed then
        Player.animation.play("Run", 10, true)
        Player.move(200 * dt, 0)
    else
        Player.texture = load.texture("pictures/cat_sit.png")
    end
end
```

### 6.29 Scroll (scrolling areas)

A **Scroll** is a rectangle whose member objects move together inside it. The finger drags them,
and they are cut off at the edges. Use it for shops, level lists and long menus.

```text
create.Scroll(name, x, y, width, height)
```

```murka
create.Scroll("Shop", 0, 0, 600, 800)
Shop.color = RGB(40, 40, 40)          # a background (a new scroll is see-through)
Shop.fixed = true                     # stays on the screen when the camera moves
for i in range(10) do
    create.Square("Item", 0, 300 - i * 150, 500, 120)
end
Shop.objects = "Item"                 # every object named Item is inside
Shop.direction = vertical

func released("Item")
    if not event.scrolled then
        print("bought the item at", event.object.y)
    end
end
```

| Property | Meaning |
|----------|---------|
| `objects` | the members, by name (or objects); replaces the list; `nil` empties it |
| `direction` | `vertical` (default), `horizontal` or `both` |
| `deadzone` | how far (pixels) a finger moves before it scrolls instead of pressing (default 10) |
| `momentum` | `true` (default): a quick swipe keeps it moving and slowing down |
| `scroll.x`, `scroll.y` | how far it is scrolled from the start, in pixels (can be set, also with `.smooth`) |
| `scroll.maxX`, `scroll.maxY` | read only: how far it can scroll |
| `color`, `texture` | the background |
| `fixed` | `false` by default: the scroll moves with the camera like any object |

Members:

- A **name** in `objects` takes every object with that name, also objects made later.
- Members keep the same coordinates as everything else: place them where they must be when the
  scroll is at its start. Scrolling only changes where they are drawn and touched.
- Moving the scroll moves its members. Destroying the scroll destroys its members.
- Not allowed as members: another scroll, a joystick, objects with a physics `type`.

Touches inside a scroll:

- A finger down on a member presses it at once (`pressed`, then `hold`).
- When the finger moves farther than `deadzone`, the scroll takes the finger: the member gets
  `released` with `event.scrolled == true`, and the content follows the finger.
- So: do the action in `released` with `if not event.scrolled then ... end`, or do it in `pressed`
  and use a bigger `deadzone`.
- Write the choice words without quotes or in quotes: `Shop.direction = horizontal` or
  `Shop.direction = "horizontal"`.

### 6.30 Joystick

A **Joystick** is an on-screen stick for moving with a finger.

```text
create.Joystick(name, x, y, width, height, radius)
```

The rectangle (`x`, `y`, `width`, `height`) is the invisible area where a finger can start the
joystick. `radius` is how far the knob moves from the center.

```murka
create.Square("Cat", 0, 0, 80, 80)
create.Joystick("Move", -200, -400, 400, 400, 100)
Move.fixed = true                     # stays on the screen when the camera moves
Move.type = dynamic                   # appears where the finger lands

func update(dt)
    Cat.move(Move.direction.x * 300 * dt, Move.direction.y * 300 * dt)
    if Move.strength > 0 then
        Cat.rotation = Move.angle
    end
end
```

| Property | Meaning |
|----------|---------|
| `type` | `fixed` (default: always shown at the area's center), `dynamic` (hidden until touched; appears where the finger lands), `following` (like `dynamic`, and the base follows a finger that goes farther than `radius`) |
| `radius` | how far the knob moves; also the base circle's radius |
| `deadzone` | pixels from the center before it counts (default 10) |
| `strength` | read only: 0 (not pushed) to 100 (at the edge), a whole number |
| `direction.x`, `direction.y` | read only: −1 to 1, right and up are positive, already times the strength |
| `angle` | read only: degrees clockwise, 0 = up, 90 = right; `nil` inside the deadzone |
| `active` | read only: `true` while a finger holds it |
| `color`, `alpha`, `texture` | the look of the base (default: white circle, 30 % alpha) |
| `knob.color`, `knob.texture`, `knob.size` | the look of the knob (default: white circle, 70 % alpha); `knob.size` is the diameter |
| `fixed` | `false` by default; `true` keeps it on the screen |
| `visible` | `false` hides it and lets go of its finger |

- A joystick holds its finger until the finger lifts, also when it slides out of the area.
- Each joystick holds one finger, so two joysticks work at the same time.
- `pressed`, `hold` and `released` run for a joystick like for any object.
- Inside a class, `fixed` means the object's own property. There write the type in quotes:
  `type = "fixed"`.
- The scene editor's **+ Add → Joystick** writes `fixed = true` for you.

### 6.31 Constants and choice words

| Word | Used for |
|------|----------|
| `dynamic`, `static`, `kinematic` | physics body types: `obj.type = dynamic` |
| `vertical`, `horizontal`, `both` | scroll directions: `Shop.direction = vertical` |
| `fixed`, `dynamic`, `following` | joystick types: `Move.type = following` |
| `auto`, `box`, `circle`, `texture`, `collision` | body shapes, only after `body.shape =`: `Cat.body.shape = box` (section 6.26) |
| `true`, `false`, `nil` | language values |
| `math.pi`, `math.inf`, `math.nan` | numbers |

The choice words can also be written in quotes (`"vertical"`).

### 6.32 Groups

A **group** puts several objects together, so one line changes all of them:

```murka
create.Square("PlayButton", 0, 0, 300, 100)
create.Text("Title", 0, 300, 2, RGB(255, 255, 255), "My Game")
create.Group("Menu", PlayButton, Title)

Menu.x += 300                # the whole menu moves 300 pixels to the right
Menu.alpha.smooth = 0, 0.5   # the whole menu fades out in half a second
wait 0.5
Menu.visible = false         # and hides
```

- `create.Group(name, objects...)` makes a group. The objects can be written by name (`PlayButton`
  or `"PlayButton"`) or be objects (`self`, a variable). `create.group(...)` works too.
- A group is **not an object**: it is not drawn and has no place of its own. It ends with its
  scene.
- **A name takes every object with this name**, also ones made later:

  ```murka
  create.Group("Coins", "Coin")
  for i in range(5) do
      create.Circle("Coin", -200 + i * 100, 0, 30)
  end
  Coins.color = 255, 220, 0      # all five coins become yellow
  ```

**What a group can change:**

| Property | What it does |
|----------|--------------|
| `visible`, `alpha`, `color` | sets the value of every object |
| `x`, `y`, `xy` | moves every object by the same amount: `Menu.x += 300` moves all by 300; `Menu.x = 0` puts the first object at 0, and the others keep their distance to it |
| `.smooth` of these | a smooth change of every object: `Menu.alpha.smooth = 0, 0.5` |

Reading `Menu.x` gives the value of the **first** object of the group. For anything else
(`rotation`, `texture`, `jump`, ...) use a loop over the objects:

```murka
for o in Menu.objects do
    o.rotation = 45
end
```

**More about groups:**

| Write | Meaning |
|-------|---------|
| `Menu.objects` | a list of the objects in the group now |
| `Menu.objects = "A", "B"` | the group now has these objects instead |
| `Menu.objects = nil` | the group becomes empty (the objects stay in the game) |
| `Menu.add(Coin)`, `Menu.remove(Coin)` | add or take out objects or names (the objects stay in the game) |
| `Menu.count` | how many objects the group has now |
| `Menu.exists` | `false` after `destroy.group("Menu")` (no error) |
| `find.group("Menu")` | the group, or `nil` if there is none |
| `destroy.group("Menu")` | destroys **every object of the group**, and the group |

- An object may be in several groups. A destroyed object leaves its groups by itself.
- A group changes its objects **at the moment you set the value**. An object that joins later keeps
  its own values.
- Setting a value (`=`) of an empty group does nothing. Reading from an empty group is an error,
  and so is `Menu.x += 5` (it reads first): `group 'Menu' has no objects`.
- **Events:** `pressed("Menu")` runs when any object of the group is tapped; `event.object` is that
  object. `collision("Cat", "Walls")` and `Cat.isTouching("Walls")` work with a group `Walls` too.

```murka
pressed("Menu")
    print(event.object.name)     # PlayButton or Title
end
```

**An object and a group with one name.** If an object `Shop` and a group `Shop` both exist, the
bare name `Shop` means the **object**, and the editor warns you. Write `group.Shop` for the group:

```murka
create.Square("Shop", 0, 0, 300, 300)      # an object named Shop
create.Circle("Coin", 0, 0, 30)
create.Group("Shop", Coin)                 # and a group named Shop
group.Shop.visible = false                 # the group: hides the coin
```

**Objects with one name are not a group.** Several objects named `Coin` (section 6.4) are reached
by the bare name `Coin` one at a time (it means the oldest). A group changes all of its objects at
once.

---

## 7. Project files

You can make whole games without opening these files by hand. This section explains them, so you
know what is in your project folder.

### 7.1 The project folder

A typical project folder:

```text
project.mproj          the project settings
main.murka             the script of the main scene
Level1.murka           the script of another scene
utils.murka            shared code (imported by other scripts)
icon.png               the game icon (set in Project settings)
pictures/cat.png       pictures (imported resources)
sounds/jump.wav        sounds and music
fonts/pixel.ttf        fonts
collisions/cat.mcol    collision shapes (made in the collision editor)
export/                APK and AAB files made on a computer (never packed into a game)
```

You can use any folders you like. `pictures/`, `sounds/`, `fonts/` and `collisions/` are the ones
the editor suggests.

### 7.2 project.mproj

`project.mproj` holds the project settings. The editor writes it (Create project, Project settings,
New scene). You can also open it in the code editor. Example:

```text
mproj 1

name = "Cat Tap"
package = "com.yourname.cattap"
version = "1.0.0"
versionCode = 1
engineVersion = "0.1.0"
mainScene = "Main"
scenes = {Main: {script: res("main.murka")}, Level1: {script: res("Level1.murka")}}
scriptExtension = ".murka"
icon = res("icon.png")
display = {width: 720, height: 1280, stretch: "expand", orientation: "portrait"}
game = {gravity: 100.0, timeScale: 1.0, fpsLimit: 60, multitouch: true}
rendering = {defaultFilter: "linear", clearColor: "#1d1d26"}
```

| Key | Meaning |
|-----|---------|
| `name` | the app name (**App name**) |
| `package` | the package name |
| `version`, `versionCode` | **Version name** and **Version code** |
| `mainScene` | the scene the game starts with |
| `scenes` | every scene: its `script`, and optionally a `.mscn` `file` |
| `scriptExtension` | the extension of new scripts |
| `icon` | the game icon |
| `display` | `width`, `height` (design size), `orientation` (`"portrait"`, `"landscape"`, `"auto"`), `stretch` (see below) |
| `game` | start values of `game.gravity`, `game.timeScale`, `game.fpsLimit`, `game.multitouch` |
| `physics` | `tickRate` (physics steps per second, default 60), `pixelsPerMeter` (default 100) |
| `rendering` | `clearColor` (**Background color**), `defaultFilter` (`"linear"` smooth, or `"nearest"` for sharp pixel art) |
| `exportExclude` | a list of file patterns not to pack into exported games, like `["notes/*"]` |

`stretch` decides how the game fits screens of another shape:

- `"expand"` (default): the game fills the screen; the longer side shows more of the world.
- `"keep"`: the design size is kept; black bars fill the rest.
- `"stretch"`: the game is stretched to fill the screen (pictures may look wider or taller).

Values use the same simple format as scene files: texts in quotes, numbers, `true`/`false`, lists
`[...]`, maps `{key: value}` and file paths `res("path")`. Lines starting with `#` are comments.

### 7.3 Scene files (.mscn)

The editor writes scenes as code (`create...` lines in the scene script). A scene can **also** have
a `.mscn` file: a text file that lists objects. You do not need one. Some example projects use them.
To use one, add `file: res("name.mscn")` to the scene in `project.mproj`:

```text
scenes = {Main: {file: res("main.mscn"), script: res("main.murka")}}
```

A small `.mscn` file:

```text
# Objects placed by hand
mscn 1

node Main: Node
    node Title: Text
        y = 400.0
        scale = 2.0
        color = "#ffffff"
        text = "My Game"
    end
    node Floor: GameObject
        y = -500.0
        size = [720.0, 40.0]
        color = "#6fbf5a"
        shape = "Square"
        type = "static"
    end
    node Hero: GameObject
        texture = res("pictures/cat.png")
        type = "dynamic"
        script = res("hero.murka")
        fields
            speed = 300.0
        end
    end
end
```

- The first line (after comments) is `mscn 1`.
- There is one root `node` of type `Node`. Objects are `node Name: Kind` blocks inside it, with one
  `property = value` per line, ended by `end`. Kinds: `GameObject`, `Text`, `Scroll`, `Joystick`,
  `Camera`.
- `script = res("file")` gives the object the class of that file. `fields ... end` sets locked
  fields of the class.
- Objects of the `.mscn` file are created before the scene script runs. The script can use their
  names.
- The scene editor shows `.mscn` objects but cannot change them.

### 7.4 Collision files (.mcol)

The collision editor writes `.mcol` files. Their units are pixels of the picture, (0, 0) is the
picture's center, y up. Example:

```text
mcol 1

picture = res("pictures/cat.png")
size = [128, 96]
shapes = [
    {polygon: [[-40, -48], [40, -48], [52, 10], [0, 48], [-52, 10]]},
    {rect: [0, 30, 40, 16]},
    {circle: [0, 30, 12]},
    {capsule: [-20, 0, 60, 20], rotation: 90},
]
```

- `picture` is used only by the editor. The game never opens it.
- `size` is the box the coordinates belong to (the picture's size when the file was made).
- Shapes: `polygon` (3 to 1000 points), `rect` (`[x, y, width, height]`, optional `rotation`),
  `circle` (`[x, y, radius]`), `capsule` (`[x, y, width, height]`, optional `rotation`).
- Limits: 256 shapes, 1000 points per polygon.
- When the editor saves a file, it writes it in its own form, so hand-written comments are lost.

### 7.5 Save data file

Save data (section 6.15) is kept by the engine in a file named `save.msav`, in the private storage
of the game on the phone. You do not open it yourself.

---

## 8. The desktop runner: murka

`murka` is a program for **Linux computers**. It runs MurkaEngine games in a window and checks
them. It is useful if you also work on a computer (for example with a project in a shared folder,
or a project `.zip`). It runs exactly the same engine as the phone.

### 8.1 Running a game

```sh
murka run path/to/game
```

- The window has the game's design size, fitted to the monitor.
- The **left mouse button** is a finger. **Ctrl** with the mouse adds a second finger, mirrored
  around the center.
- **Backspace** is the Back button. Arrows, space, enter, letters and digits are keys.
- **F2** shows or hides the physics outlines. **Esc** or closing the window quits.
- Save data is kept in `~/.local/share/murkaengine/saves/<package>/`.

Useful options:

| Option | Meaning |
|--------|---------|
| `--size WxH` | the window size, for example `--size 1280x720` (also to test Auto orientation) |
| `--debug-physics` | draw the outline of every physics body |
| `--gles` | use OpenGL ES 3.0, as on Android |
| `--frames N` | quit after N frames |
| `--no-timeout` | no 5-second script timeout |
| `--continue-on-error` | do not stop at the first error (like an exported game) |
| `--save-dir DIR` | keep save data in this folder |
| `--input FILE` | play touches and keys from a file (for tests) |
| `--lang en`, `--lang ru`, `--lang uk` | the language of the messages (any command) |

Runs without a window (for tests on a computer without a display):

```sh
murka run --headless --frames 120 path/to/game
murka run --screenshot shot.png --frames 60 path/to/game
```

`--headless` prints the output of `print` and the errors. `--screenshot` saves the last frame as a
PNG.

### 8.2 Checking a game

```sh
murka check path/to/game
```

This compiles all scripts and reads all scene files, without running the game. It prints every
error and warning, then a summary line. The editor's problem list uses the same checks.

### 8.3 Running a single script

```sh
murka script file.murka
```

This runs one MurkaPL file **without the engine**: only the language and its built-in modules
(`print`, `math`, `random`, ...). Classes are plain classes there (not game objects). `input()`
reads a line you type. `wait(seconds)` really waits. Use it to learn and test the language.

### 8.4 Exporting on a computer

```sh
murka keygen mykey.p12
murka export --keystore mykey.p12 path/to/game
murka export --aab --keystore mykey.p12 path/to/game
```

- `murka keygen` makes a signing key file (RSA 2048, valid 10000 days). Keep a copy and its
  password.
- `murka export` checks the game, then builds a signed APK into `<game>/export/`. `--aab` builds an
  app bundle for Google Play. `--abi arm64-v8a`, `--abi armeabi-v7a` or `--abi both` (default)
  chooses the engine builds. Without `--keystore`, a test key is used.
- On a computer, export needs the MurkaEngine player template and engine libraries (from a
  MurkaEngine source checkout, or `--template` and `--libs` options; see `murka --help`). On the
  phone, the editor has everything built in.
- `murka apk-check file.apk` and `murka aab-check file.aab` check a built file.

Other commands: `murka --version`, `murka --help`. (`murka scene` and `murka collision` are tools
for the editors' file formats.)

---

## 9. Limits

| What | Limit |
|------|-------|
| Android version | 8.0 or newer |
| Processors | arm64-v8a and armeabi-v7a |
| Design size | 720 × 1280 (portrait) or 1280 × 720 (landscape); `display` in `project.mproj` can change it |
| Physics steps | 60 per second (`hold` and `physicsUpdate` follow them) |
| Sounds playing at once | 32 |
| Sound formats | WAV, OGG, MP3 |
| Picture formats | PNG, JPEG; at most 16384 pixels on a side and 50 million pixels |
| Font formats | TTF, OTF |
| Text | no automatic line wrapping; Latin, Cyrillic, Greek (no Arabic, Indic scripts or color emoji) |
| Script timeout (editor runs and `murka run`) | 5 seconds without `wait` in one piece of code |
| Nested function calls | 1000 |
| Code nesting (blocks inside blocks) | 128 levels |
| Script file size | 16 MB (the code editor opens files up to 4 MB) |
| Names in code | letters of any language, digits and `_` |
| Collision files | 256 shapes, 1000 points per polygon |
| Exported game | at most 60000 files and 2 GB |
| Version code | 1 to 2100000000 |
| Signing keys | RSA, 2048 bits or more |

Things that do not exist in MurkaEngine (so you do not search for them): 3D, a `draw.text`
command, sound panning, script access to the background color (it is set in Project settings),
a callback when the phone turns (read `screen.*` instead), named function arguments.

---

## 10. Common errors and how to fix them

Every error message shows the file, the line and the column. Many messages have `usage:`,
`example:` and `note:` lines that show the right way. Read them first.

### 10.1 Mistakes in writing code

| Message (beginning) | Cause | Fix |
|---------------------|-------|-----|
| `expected 'then' after the 'if' condition` | `then` is missing | `if score > 10 then` |
| `expected 'do' ...` | `do` is missing after `while` or `for` | `while lives > 0 do` |
| `this 'func' has no matching 'end'` | an `end` is missing | add `end` for every `func`, `if`, `for`, `while`, `class`, `try` |
| `undefined name 'Plyaer' (did you mean 'Player'?)` | a typo, or a name that does not exist | fix the name; names are case-sensitive |
| `undefined name 'round' (did you mean math.round?)` | a math function without `math.` | `math.round(x)` |
| `missing parentheses: inside an expression write wait(2)` | a call without `( )` inside an expression | `var x = random.int(1, 6)`; without parentheses only on a line of its own |
| `wait 2 then: a call does not start a block` | a block after a call | write the next lines below `wait 2` |
| `time units work in every and after wait without parentheses` | `wait(500 ms)` or a unit after another call | `wait 500 ms` or `wait(0.5)` |
| `'thеn' looks like the keyword 'then', but its letter 'е' is Cyrillic` | a Cyrillic letter in an English word | switch the keyboard to English and type the word again |
| `undefined name 'сount': it looks like 'count', but the letter ...` | a look-alike letter of another alphabet | type the letter again on the right keyboard |
| `an apostrophe ' starts a text, so it cannot be inside a name` | `м'ята = 1` | `мята` or `м_ята` |
| `'😺' cannot be part of a name` | an emoji or a sign in a name | names use letters, digits and `_` |
| `every needs a time and do` | `do` is missing | `every 1 s do` |
| `unknown time unit 'sec'` | a wrong unit | `ms`, `s`, `m` or `h` |
| `every can be written only at the top level of a file, in a class body or in ready()` | `every` inside a loop, a function or a handler | move it to the top level or into `ready()` |
| `return cannot be used inside every` | `return` in an `every` block | `break` stops the timer |
| `this line does nothing: ... is a value, not an action` | a value alone on a line | use the value: `if Player.isGrounded then ... end` |
| `only fields, constants, methods and property settings are allowed in a class body` | code directly in a class | put it into `func ready()` |
| `'type' is a built-in name, so it does not mean self.type here` | `type = ...` inside a method | `self.type = kinematic` |
| `field 'x' in class Point clashes with property 'x'` | a field named like an engine property | choose another name (`startX`) |
| `150 is out of range for 'alpha' (0 to 100)` | a value outside its range | use 0 to 100 |
| `'function' is a keyword` | a keyword used as a name | choose another name |

Here are some of these mistakes and their fixes:

```murka
# Wrong: then is missing
var score = 20
if score > 10
    print("good")
end
```

```murka
# Right
var score = 20
if score > 10 then
    print("good")
end
```

```murka
# Wrong: a call does not start a block
wait 2 then
    print("2 seconds passed")
end
```

```murka
# Right
wait 2
print("2 seconds passed")
```

```murka
# Wrong: code directly in the class body
class Hero
    print("hello")
end
```

```murka
# Right
class Hero
    func ready()
        print("hello")
    end
end
```

### 10.2 Errors while the game runs

| Message (beginning) | Cause | Fix |
|---------------------|-------|-----|
| `there is no object named 'Player' in this scene` | the object is not created yet, was destroyed, or is in another scene | create it before you use it; check with `find.object("Player") != nil` |
| `find.object found no object named 'Enemy', so it gave nil` | `find.object` found nothing | check `if obj != nil then` |
| `object 'X' was destroyed` | you use an object after `destroy` | check `obj.exists` first |
| `cannot add string and int` | `"Score: " + 5` | `f"Score: {score}"` or `"Score: " + str(score)` |
| `wait does not work in update(dt)` | `wait` in a callback that runs every frame | start waiting code from `ready()` or a handler |
| `draw.rect can only be used inside func draw()` | drawing outside `draw()` | move it into `func draw()` |
| `list index 5 is out of range (length 3)` | an index outside the list | check `len(list)` first |
| `map has no key "b"` | reading a missing key | `m.get("b", default)` |
| `cannot assign string to 'hp' (locked to int)` | a wrong type for a typed variable | store the right type, or remove the type |
| `integer division by zero` | `x // 0` or `x % 0` | check that the divisor is not 0 |
| `jump works only on dynamic objects` | `jump` on an object that is not `dynamic` | `obj.type = dynamic` |
| `script timeout` | a loop that never ends and never waits | add `wait(...)` inside the loop, or end the loop |
| `there is no picture 'cat.png' in the project` | a wrong path | use the full path from the project folder: `"pictures/cat.png"` |
| `touch[0] is nil: no finger is down` | reading a finger that is not down | check `touch.count` first |
| `'Кот.x' is a value, not an action: to change it write Кот.x = 5` | `Кот.x 5` without `=` | `Кот.x = 5` |
| `GameObject has no property 'х'` with the note `... the letter 'х' in 'х' is Cyrillic` | `Кот.х` typed with a Cyrillic `х` | type `x` on the English keyboard |
| `group 'Menu' has no objects, so it has no x to read` | reading from an empty group (also `Menu.x += 5`) | add objects first, or check `Menu.count > 0` |
| `a group cannot set 'rotation' for its objects` | a property that groups do not change | `for o in Menu.objects do o.rotation = 45 end` |
| `there is no group named 'Menu' in this scene` | the group is not made yet, or was destroyed | `create.Group("Menu", ...)` first |

```murka
# Wrong: a text plus a number
var score = 3
print("Score: " + score)
```

```murka
# Right
var score = 3
print(f"Score: {score}")
print("Score: " + str(score))
```

```murka
# Wrong: wait inside update
func update(dt)
    wait(1)
end
```

```murka
# Right: a loop with wait in the top-level code
while true do
    wait(1)
    print("one more second")
end
```

### 10.3 Things that do not work as expected

- **Nothing happens when I tap an object.** Check the name in `func pressed("Name")` (the editor
  warns about unknown names). Check that no `fixed` or newer object with a press handler covers it.
  Check that the object is not `visible = false`.
- **My object does not fall.** It needs `obj.type = dynamic`, and something `static` under it to
  land on.
- **My object falls through the floor.** The floor needs `type = static`. Check `body.shape` is not
  `nil` and `body.sensor` is not `true` for the floor.
- **The score is drawn in the wrong place when the camera moves.** Set `Score.fixed = true`.
- **My `global` variable starts again at its first value.** It does not: the value after `=` is
  used only the first time. If you want to reset it, assign it: `score = 0`.
- **My code after a `while true` loop never runs.** An endless loop never ends. Put it at the end of
  the file, or in `ready()`.
- **The game is faster on one phone than on another.** Multiply speeds by `dt` in `update`, or move
  objects in `hold` / `physicsUpdate` (they run 60 times a second everywhere).
- **A sound does not play.** Check the name used in `load.audio`. If an object has the same name,
  write `audio.Name.play()`. Check `audio.volume` and the phone's volume.
- **`Music.volume = 0.5` is almost silent.** Volume is percent: write `50`.
- **I cannot update my published game.** You need the same key (and password) as before, and a
  higher **Version code**.

---

## 11. FAQ

**Do I need a computer?**
No. You can make, run and export games on the phone. The desktop program `murka` is optional.

**Is MurkaPL hard to learn?**
It is made for beginners. Start with section 3, then section 5. Copy the examples and change them.

**Can I use `.murka` and `.mpl` in one project?**
Yes. Both always work. The project setting only chooses the extension of new files.

**Can I sell my game?**
Yes. Games made with MurkaEngine may use any license, also closed-source and commercial.

**Can people see my code in an exported game?**
The scripts are packed into the APK as text, so a person who unpacks the APK can read them.

**Where are my projects?**
Projects **In the app** are inside MurkaEngine's private storage. Projects **In a folder** are in
the folder you chose. Use **Export project (.zip)** for a backup.

**How do I move a project to another phone?**
Export it as a `.zip` (section 4.15), copy the file, and use **Import project (.zip)** on the other
phone.

**Why does my game not close with the Back button?**
Games never close on Back by themselves. Add `func back() game.exit end` if you want that.

**Why does the editor say "Unsaved work found"?**
The editor found an autosave newer than your last save (for example the phone turned off). Choose
which version to keep.

**How do I make a button?**
Create a shape, a picture or a text, set `fixed = true` if the camera moves, and write
`func pressed("ButtonName") ... end`.

**Can I write names in Russian or Ukrainian?**
Yes. Objects, variables, functions, classes, scenes and files may have names in any language:
`create.Square("Кот", 0, 0, 100, 100)`, then `Кот.x = 100`. Keywords and engine words stay
English (`if`, `create`, `x`).

**How do I change many objects at once?**
Put them into a group: `create.Group("Menu", PlayButton, Title)`, then `Menu.visible = false`
(section 6.32).

**How do I make many enemies?**
Create them in a loop with one name (`create.class.Enemy("Enemy", x, y)`), then use
`func collision("Player", "Enemy")`, `Enemy[i]` or `find.objects("Enemy")`.

**How do I keep the score between scenes?**
Use a `global` variable. To keep it after the game closes, use `save.data` and `load.data`.

**How do I make the game the same on all screens?**
Place things relative to `screen.width` and `screen.height`, and use `fixed = true` for the user
interface.

**Can I use my own font?**
Yes: import a TTF or OTF file and write `Score.font = load.font("fonts/myfont.ttf")`.

**Can I make the editor's text bigger or change its colors?**
Change **Color** and **Theme** in the app settings. The code editor's colors follow the theme.

**What do "Bytecode VM" and the ABI choice mean in the export dialog?**
Bytecode VM is the way your scripts run in the game (the only way today). The ABI is the processor
type of the phones the game supports. **Both** works on all supported phones.

**What happens if I lose my signing key?**
You can no longer publish updates of games signed with it. Always keep a copy of the key file and
its password in a safe place.

---

## 12. Planned: visual programming

A visual programming mode (code made of blocks or nodes instead of text) is planned. It is not
available yet. In the **Create project** screen, **Coding mode → Visual** is shown as coming soon.

---

## 13. Complete examples

### 13.1 Two buttons move a player

A player with physics, a floor, and two buttons that move the player left and right while you hold
them.

```murka
class Player
    texture = load.texture("pictures/cat.png")
    size = 100, 100
    type = dynamic
    body.canRotate = false
end

create.Square("Floor", 0, -500, 720, 40).type = static
create.class.Player("Player", 0, 0)
create.Square("InLeft", -250, -580, 150, 100)
create.Square("InRight", 250, -580, 150, 100)
InLeft.fixed = true
InRight.fixed = true

func hold("InLeft")
    Player.move(-5, 0)
end

func hold("InRight")
    Player.move(5, 0)
end
```

### 13.2 A tapping cube that fades and jumps

```murka
class Cube
    var taps = 0
    size = 150, 150
    shape = "Square"
    color = 255, 200, 0
    type = dynamic

    func pressed()
        taps += 1
        alpha.smooth = 50, 0.3
        if isGrounded then
            jump(600)
        end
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

### 13.3 Catch the falling coins

Coins fall from the top. Move the basket with your finger. Each caught coin gives a point. The best
score is saved.

```murka
var score = 0
var best = load.data("best", 0)

create.Text("Score", 0, 560, 1, RGB(255, 255, 255), "Score: 0")
create.Text("Best", 0, 500, 0.7, RGB(200, 200, 200), f"Best: {best}")
Score.fixed = true
Best.fixed = true

create.Square("Basket", 0, -500, 160, 40)
Basket.color = "#c08040"
Basket.type = kinematic
Basket.body.shape = "box"

create.Square("Floor", 0, -700, 2000, 40).type = static

func update(dt)
    if touch.pressed then
        Basket.x = math.clamp(touch.x, -300, 300)
    end
end

func collision("Coin", "Basket")
    score += 1
    Score.text = f"Score: {score}"
    if score > best then
        best = score
        save.data("best", best)
        Best.text = f"Best: {best}"
    end
    destroy.object(event.object)
end

func collision("Coin", "Floor")
    destroy.object(event.object)
end

while true do
    var coin = create.Circle("Coin", random.int(-300, 300), 700, 25)
    coin.color = 255, 215, 0
    coin.type = dynamic
    wait(1)
end
```

### 13.4 A menu scene and a game scene

`project.mproj` lists two scenes, `Main` (the main scene, `main.murka`) and `Level2`
(`level2.murka`). Make the second scene with **New scene** in the project menu.

```murka
# File: main.murka
global lastScore = -1

create.Text("Title", 0, 300, 2, RGB(255, 255, 255), "My Game")
create.Square("PlayButton", 0, 0, 320, 110)
PlayButton.color = "#ff9a3c"
PlayButton.rounding = 30
create.Text("PlayLabel", 0, 0, 1.3, RGB(255, 255, 255), "Play")
if lastScore >= 0 then
    create.Text("Last", 0, -200, 0.8, RGB(220, 220, 220), f"Last game: {lastScore}")
end

func pressed("PlayButton")
    scene.switch("Level2")
end

func back()
    game.exit
end
```

```murka
# File: level2.murka
var points = 0
create.Text("Points", 0, 500, 1, RGB(255, 255, 255), "Tap the circle!")
create.Circle("Target", 0, 0, 80)
Target.color = 90, 200, 255

func pressed("Target")
    points += 1
    Points.text = f"Points: {points}"
    Target.xy = random.int(-250, 250), random.int(-400, 400)
end

func back()
    lastScore = points
    scene.switch("Main")
end

wait(10)
lastScore = points
scene.switch("Main")
```

### 13.5 A menu group, a timer and Russian names

```murka
var очки = 0
create.Text("Счёт", 0, 550, 1, RGB(255, 255, 255), "0")
create.Square("Играть", 0, 0, 320, 110)
create.Text("Название", 0, 300, 2, RGB(255, 255, 255), "Кот и рыбы")
create.Group("Меню", Играть, Название)

pressed("Играть")
    Меню.alpha.smooth = 0, 0.5
    wait 500 ms
    Меню.visible = false
end

every 1 s do
    очки += 1
    Счёт.text = очки
    if очки == 60 then break end
end

back()
    game.exit
end
```
