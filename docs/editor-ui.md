# MurkaEngine editor: UI decisions (user-approved, 2026-12-03)

Source of truth for the Android editor app (`android/editor`). Mockups in `примеры/` (not committed)
show the *idea* only: they have wrong colors, shapes and button placement. Do **not** copy them;
build proper **Material 3 Expressive** UI (`androidx.compose.material3`, Apache-2.0, checked:
1.5.0 stable on Google Maven, Dec 2026).

UI language: **English only** for now; every user-visible text lives in `strings.xml` so Russian and
Ukrainian can be added later (no language picker until translations exist).

## Milestone split (the user confirms each part before the next one starts)

| Part | Content |
|------|---------|
| M13.1 | App shell: home screen, project list, create project, app settings (theme, colors, icons), project settings (without build/export actions), links, about |
| M13.2 | Code editor, file browser (drawer), asset import, save/autosave, run the game, console |
| M14 | Visual scene editor |
| M14.1 | Collision editor + `load.collision` / `.mcol` |
| M15 | Export: APK (bytecode VM; AOT shown as "not available yet"), AAB, project `.zip` export/import, game icon, build ABIs |

## Home screen (M13.1)

- Logo (app icon) + "MurkaEngine".
- **No projects yet:** primary button "Create project". **At least one project:** the button becomes
  "Projects" (project list); "Create project" is inside the project list screen.
- Items: Settings, Telegram channel (`https://t.me/KittenBoxStudio`), GitHub
  (`https://github.com/ToupeKit/MurkaEngine`, private for now; keep the link), About.

## Project list / create project (M13.1)

- Project cards (name, last opened/modified), open on tap; delete/rename via menu.
- Create project fields:
  - Name; package (validated like `murka export`, see `engine/crates/murka-cli/src/export.rs`).
  - Storage: **"In the app"** (default) or **"In a folder…"** (SAF picker) — ARCHITECTURE §11.
    **Decision 44b:** the project files go **directly into the picked folder** (no subfolder is
    made); the picked folder is the project folder.
    - The folder already has a `project.mproj`: nothing is overwritten. The editor offers
      **"Add project"** (adds that existing project to the list unchanged, then opens it) or
      **"Choose another folder"**; if that project is already in the list, it offers "Open project".
      Create refuses such a folder.
    - The folder has other files: Create first asks for confirmation ("The folder is not empty"),
      then adds `project.mproj` and the starter script next to them; nothing already there is
      changed or deleted (an existing `main.murka` / `main.mpl` is kept as the main script).
    - Relinking a project whose folder permission was lost: the user picks the project folder
      itself (it must contain `project.mproj`).
    - Deleting a folder project removes it from the list; deleting the folder and everything in it
      is an extra, unchecked-by-default option.
  - Orientation: **Landscape / Portrait / Auto** (M15.1: Auto = the game turns with the phone;
    a short explanation shows under the buttons while Auto is chosen; an auto project stores
    720×1280).
  - Max FPS: slider **10…144**, the position after 144 = **"Unlimited"** (fpsLimit 0).
  - Coding mode: Text (default) / Visual — Visual is disabled and marked "coming soon".
  - File extension: small switch `.murka` (default) / `.mpl`.

## Project settings (M13.1 screen, export actions come in M15)

App name, package, version, max FPS, orientation (Landscape / Portrait / Auto, same row and
explanation as the new-project dialog; switching turns the stored design size: landscape stores
1280×720, portrait and auto 720×1280), game icon (pick from gallery / reset; used by export
in M15 and by `murka export`). **No "Build"/ABI section here** (decision 42: the ABI choice lives
only in the Export APK dialog, which remembers the last choice). No engine parts can be disabled.
Export section (M15, built): **Build APK** and **Build AAB** side by side, **Export project
(.zip)** under them. APK asks **"Bytecode VM"** (default) or **"AOT"** — AOT is disabled, "not available
yet". Waiting setting edits are saved before either starts.

Export APK dialog (M15, mockup `photo_2026-12-03_14-35-42.jpg`, built): android icon + "Export APK",
ABI group arm64-v8a / armeabi-v7a / Both (ABIs missing from the editor APK disabled with the reason;
notes for armeabi-v7a alone), build type Bytecode VM / AOT (disabled), signing card (default key or
the chosen key; tap = key sheet), under it the always-visible **Create key** and **Choose key**
buttons, **Reset to default key** when an own key is chosen, a debug-engine note in debug editor
builds, Cancel / Export APK. Two columns on wide windows (landscape), one scrolling column
otherwise. Then: password dialog (own key, once per session), progress sheet (steps, Cancel),
result sheet (Install / Save to… / Share) or the script problem list (tap = open the file at the
line). Key sheet: default key + saved keys (choose; menu Save a copy… / Delete), Import key file…,
Create key. **Build AAB** (E9) opens the same dialog titled "Export AAB" (upload icon, "An app
bundle for Google Play", action Export AAB); armeabi-v7a alone always gets the Google Play
64-bit note; under the signing card a note says the key becomes the game's upload key (with the
default key: create or choose an own key, the default key is only for testing). Its progress
sheet is "Building the AAB"; its result sheet has **Save to…** (main action) and **Share** only
(no Install: Android cannot install an `.aab`) and says to upload the file in the Play Console.
Project list: **Import project (.zip)** (top bar; also on the empty list) and
"Export as .zip" in each card's menu.
**Design: `docs/export.md`** (architect, 2026-12-05): dialog details §13.3, keys (import, create on
the phone, default key, passwords only in memory) §11, result sheet Install / Save to… / Share
§13.4, project zip §14; user questions 70–73 in its §22.

## App settings (M13.1)

- Color: **Wallpaper colors** (Material You, default), Purple, Blue, Green, Red, Orange, Yellow, Gray.
  The whole scheme is generated from the chosen seed color (calm M3 tones, never raw saturated colors).
- Theme: **System** (default), **Light**, **Dark**, **Black** (pure black / AMOLED dark).
- App icon, in this order: **Saturn with stars** (`примеры/saturn with stars.png`, default, the main
  icon since 1.0), **Saturn** (`icon.png`), **Kitten** (`icon2.png`), **Volumetric** (`icon3.png`).
  Switched with `activity-alias` entries; make proper adaptive icons (foreground + background, safe
  zone) from the PNGs. Warn before switching that the launcher may refresh and the home-screen
  shortcut may disappear. At start the editor re-applies the stored choice, so an update that adds
  an icon (enabled by its manifest default) never leaves two launcher entries.
- Changes apply immediately.

## Code editor (M13.2)

- Syntax highlighting, line numbers, errors in lines (from Rust `murka check`), simple and fast.
  No autocomplete / symbol bar for now.
- Top bar: drawer (☰), title, **AI** button (shows "AI assistant is not available yet"),
  **Save**, **Run**.
- **Saving:** manual Save button + **autosave every 2 minutes** into a separate autosave copy
  (does not overwrite the manual save). Leaving a project with unsaved changes asks to save.
  When a project is opened and an autosave is **newer** than the last manual save, a dialog asks
  which one to use: "last manual save" or "last autosave", stating in the dialog text that the
  other one will be **deleted** after the choice.
- Drawer: project files, Collision editor, Import resource, Visual scene editor, Project settings,
  App settings, Leave project.

### How M13.2 implements it (details decided while building; confirm with the user)

- **Editor widget:** Sora Editor 0.24.7 core (`io.github.rosemoe:editor`, LGPL-2.1-or-later,
  GPLv3-compatible; checked on github.com/Rosemoe/sora-editor and its Maven POM). It is a View
  inside Compose; it stays smooth on files of thousands of lines (incremental layout and
  highlighting on a background thread). Highlighting comes from our own MurkaPL tokenizer
  (`code/MurkaTokenizer.kt`: keywords, constants, numbers, strings, f-strings with their
  `{...}` parts, `"""` strings across lines, comments, engine modules, core functions, names
  after `func`/`class`/`extends`); colors are fixed hues harmonized to the app's theme color.
  Auto-indent after block openers (`func`, `if ... then`, `for ... do`, ...). Undo/redo buttons
  under the editor (Sora's history, kept per file while the project is open). No word wrap
  (line numbers stay exact; the code scrolls sideways).
- **Diagnostics:** `NativeBridge.checkProject` (the `murka check` checks) runs on a background
  thread 0.7 s after the last edit and when a file opens, with the **unsaved texts** of all
  changed files over the files on disk. Errors and warnings get a wavy underline and a marker
  in the line-number gutter; a tap on the marker opens a sheet with the full messages and
  hints. The bar under the editor shows "Errors: n · Warnings: m" (tap: list of all problems
  of the project, tap one to jump there).
- **Files in the drawer:** a tree (folders open in place, hidden files and `export/` are not
  shown). Every file and folder has a menu (rename, delete with confirmation; folders also new
  file / new folder); "New file" / "New folder" buttons for the project folder. A new script
  name without an extension gets the project's extension. Text files open in the editor
  (`.murka`, `.mpl`, `.mscn`, `.mproj`, `.txt`, `.json`, ...); other files show a message.
  Several files can be open with unsaved changes at once (the drawer marks them with •).
- **Saving:** Save writes every changed file. Autosave every 2 minutes and whenever the app
  goes to the background (so a phone that closes the app in the background loses nothing).
  Autosaves live in the editor's private storage (`filesDir/autosave/<project id>/`), never in
  the project folder, so games, exports and other apps never see them. A manual save first
  stores the texts as an autosave snapshot, then writes the files, then records the save and
  deletes the snapshot: a phone that dies in the middle offers the snapshot on the next open.
  Internal project files are written to a temporary file, synced and renamed (never half a
  file). The recovery dialog shows both times and the changed files, and cannot be dismissed
  without a choice; "Last autosave" writes the autosave into the project files (it becomes
  the manual save), "Last manual save" deletes the autosave. "Don't save" when leaving also
  deletes the autosave.
- **Import resource:** the system file picker (any file); a dialog proposes the folder by
  type (`pictures/`, `sounds/`, `fonts/`, else the project folder) and the name; if the name
  exists there (ignoring case) it offers "Keep both" (`cat_2.png`) or "Replace".
- **Run:** Run **saves the changed files first**, then starts the game (like Godot): the game
  runs exactly what is in the project, and export later ships the same files. The game runs in
  the `:game` process (PlayerActivity of player-core) from the project folder (folder projects:
  from the run mirror, synced right before). A script error stops the game and shows the error
  screen (message, file and line, hints, call trace, "Back to editor"); back in the editor the
  file opens at that line with an error marker, and a snackbar offers the console.
  **Back** (button or gesture) during a run returns to the editor when the game has no
  `func back()` (checked at each press; a game that only reads key "back" in `input(event)`
  does not count); with one, the game owns Back. Exported games are not affected.
- **Console:** a bottom sheet (button under the editor) with the `print()` output and the
  engine's messages of the last run, kept after the game closes and across app restarts
  (until the next run or "Clear"); "Copy" copies it; a tap on a `file:line` message jumps
  there. Saves of editor runs go to `filesDir/run-saves/<project id>/`.

## Visual scene editor (M14)

- **Changes are written into the code** (user decision, instead of `.mscn`): the editor edits the
  `create.*` lines of the scene script (design of a safe, round-trippable format = architect task in
  M14).
- One **"+ Add"** button with a list: Square, Circle, Text, Picture, Camera, user classes, and
  **Scroll** (shows "not available yet"). Properties panel, undo/redo, zoom, grid with snapping,
  copy/paste/delete, move/rotate/resize handles.
- Scene editor and collision editor are **always landscape**; other screens follow the device.
- **Design: `docs/scene-editor.md`** (architect, 2026-12-03; user decisions 50a, 51a, 52a, 53a,
  54a, 55a + Layers panel, 56a, 57a, 58b, 59b, 60a in its §14): what code the editor reads and
  writes, safe text edits in Rust with verification, preview drawn by the Rust renderer in a
  `GLSurfaceView`, `create.Picture`, gestures/handles/snapping, properties panel, Layers panel
  (draw order = order of the create lines), name groups on paste, rename across scripts, scenes
  in the drawer, step plan S1–S7.
- **Built (M14 phase 2):** the scene editor screen (`ui/scene/`): top bar (back, scene picker with
  the main scene starred, Layers, undo/redo, snap, grid menu, errors, code, save, run), GL preview
  with a Compose overlay, "+ Add" menu, floating toolbar (copy, paste, delete, forward, backward,
  open in code), properties panel, Layers panel, color/rename/delete dialogs; a **Scenes** section
  at the top of the drawer (tap opens, menu: Set as main, Open script; New scene). Differences
  from the design: `docs/scene-editor.md` §15.

## Collision editor (M14.1)

- `Cat.collision = load.collision("cat.mcol")`; `.mcol` holds shapes: polygon (points), rectangle,
  circle, capsule. A picture is shown under the grid.
- **"Auto"** traces the opaque part of the picture; the user then moves the points.
- Any outline is allowed: concave / more than 8 points are split into convex pieces (Box2D limit)
  automatically.
- **Design: `docs/collision-editor.md`** (architect, 2026-12-04; user decisions 62b, 63a + separate
  `texture.flipX`/`collision.flipX`, 64b, 65a, 66a, 67a as a long press on Run, 68a in its §16):
  `.mcol` format, `load.collision` / `obj.collision`, `body.shape = "texture"`, tracing and convex
  split in Rust, editor screen and tools, JNI, step plan C1–C8.
- **Built (Rust part, C1–C6):** the engine side works on the desktop (`murka collision`,
  `murka run --debug-physics`, fixture `engine/tests/projects/collision`); the JNI functions,
  `EngineBridge` wrappers (`collisionRead`/`Write`/`Analyze`/`TraceOpen`/`Trace`/`TraceClose`
  under `collisionLock`) and the `PlayerActivity.EXTRA_PHYSICS_DEBUG` extra exist, but no screen
  uses them yet. The editor screen (C7), "Run with collision outlines" (C8a) and the scene-editor
  Collision field (C8b) come next. Callers pass `WorkspaceSession.rustProjectDir()` so a folder
  project's run mirror is synced before pictures are read.
- **Built (editor part, C7–C8):** the collision editor screen (`ui/collision/`, logic in
  `collision/`): `Route.CollisionEditor`, landscape lock shared with the scene editor, Compose
  canvas (checkerboard, picture, grid, dashed size box, shapes, points, "+" ghosts, handles,
  pieces, problem marks), "+ Add" (Polygon drawing mode, Rectangle, Circle, Capsule, Auto…),
  selection toolbar, info bar with a numbers dialog, Auto sheet with a live preview, banners
  (picture not found / size changed / parse error), snapshot undo. The drawer item "Collision
  editor" (file sheet or New collision), `.mcol` taps in the file tree (menu: "Open as text"),
  the Run button's long press (Run / Run with collision outlines) in the code, scene and
  collision editors, and the scene editor's **Collision** field in the Physics section with a
  dashed outline of the selected physics object. Differences from the design:
  `docs/collision-editor.md` "Implementation notes (C7–C8)".

## AI assistant (future, not now)

- A chat screen exists and says "coming soon" (AI button in the code editor shows "not available
  yet"). Later: a downloadable local model (e.g. Qwen2.5 1.5B — license must be checked per size)
  with MurkaPL/MurkaEngine docs; it names itself as its model running in MurkaEngine and knows the
  official Telegram/GitHub links above.
- Later screens (mockups `photo_2026-12-03_14-35-35.jpg`, `..._14-35-38.jpg`): "Neural network"
  list of downloadable models (name, weight class, size, download button) and a model picker bottom
  sheet in the chat. Every model's license must be checked before it is offered.
