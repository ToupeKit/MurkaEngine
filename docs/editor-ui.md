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
  - Orientation: **Landscape / Portrait only** (no "auto").
  - Max FPS: slider **10…144**, the position after 144 = **"Unlimited"** (fpsLimit 0).
  - Coding mode: Text (default) / Visual — Visual is disabled and marked "coming soon".
  - File extension: small switch `.murka` (default) / `.mpl`.

## Project settings (M13.1 screen, export actions come in M15)

App name, package, version, max FPS, orientation, game icon (pick from gallery / reset; used by export
in M15 and by `murka export`). **No "Build"/ABI section here** (decision 42: the ABI choice lives
only in the Export APK dialog, which remembers the last choice). No engine parts can be disabled.
Export buttons (M15): Export project (.zip), Build APK, Build AAB; APK/AAB ask **"Bytecode VM"**
(default) or **"AOT (native)"** — AOT shows "not available yet".

Export APK dialog (M15, mockup `photo_2026-12-03_14-35-42.jpg`): ABI choice (arm64-v8a /
armeabi-v7a / both), build type (Bytecode VM / AOT "not available yet"), signing: "Choose your own
key" (.jks / .keystore) or "Reset own key" (debug key), Cancel / Export APK.

## App settings (M13.1)

- Color: **Wallpaper colors** (Material You, default), Purple, Blue, Green, Red, Orange, Yellow, Gray.
  The whole scheme is generated from the chosen seed color (calm M3 tones, never raw saturated colors).
- Theme: **System** (default), **Light**, **Dark**, **Black** (pure black / AMOLED dark).
- App icon: **Saturn** (`примеры/icon.png`, default), **Kitten** (`icon2.png`), **Volumetric**
  (`icon3.png`). Switched with `activity-alias` entries; make proper adaptive icons (foreground +
  background, safe zone) from the PNGs. Warn before switching that the launcher may refresh and the
  home-screen shortcut may disappear.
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

## Visual scene editor (M14)

- **Changes are written into the code** (user decision, instead of `.mscn`): the editor edits the
  `create.*` lines of the scene script (design of a safe, round-trippable format = architect task in
  M14).
- One **"+ Add"** button with a list: Square, Circle, Text, Picture, Camera, user classes, and
  **Scroll** (shows "not available yet"). Properties panel, undo/redo, zoom, grid with snapping,
  copy/paste/delete, move/rotate/resize handles.
- Scene editor and collision editor are **always landscape**; other screens follow the device.

## Collision editor (M14.1)

- `Cat.collision = load.collision("cat.mcol")`; `.mcol` holds shapes: polygon (points), rectangle,
  circle, capsule. A picture is shown under the grid.
- **"Auto"** traces the opaque part of the picture; the user then moves the points.
- Any outline is allowed: concave / more than 8 points are split into convex pieces (Box2D limit)
  automatically.

## AI assistant (future, not now)

- A chat screen exists and says "coming soon" (AI button in the code editor shows "not available
  yet"). Later: a downloadable local model (e.g. Qwen2.5 1.5B — license must be checked per size)
  with MurkaPL/MurkaEngine docs; it names itself as its model running in MurkaEngine and knows the
  official Telegram/GitHub links above.
- Later screens (mockups `photo_2026-12-03_14-35-35.jpg`, `..._14-35-38.jpg`): "Neural network"
  list of downloadable models (name, weight class, size, download button) and a model picker bottom
  sheet in the chat. Every model's license must be checked before it is offered.
