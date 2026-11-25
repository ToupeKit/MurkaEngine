# MurkaEngine

MurkaEngine is a 2D game engine and game editor that runs **on Android** (primary target), with a
desktop (Linux) runner used for fast testing. Games are written in the engine's own language,
**MurkaPL**. A visual programming mode is planned for the future.

## Communication rules

- **Talk to the user in Russian.** The user gives instructions; we execute them.
- Agents talk to each other and to the main assistant **in English**.
- All code, identifiers, commit messages and code comments are **in English**.
- Ask clarifying questions before large or ambiguous work. Do not expand scope on your own.

## Tech stack

| Area | Choice |
|------|--------|
| Engine core | **Rust** (shared between Android and desktop) |
| Physics | **Box2D v3** (written in C), vendored and wrapped via Rust FFI |
| Rendering | **OpenGL ES 3.0** on Android, **OpenGL 3.3 core** on desktop, one shared renderer |
| Editor UI | **Kotlin + Jetpack Compose**, **Material Design 3** (Material You, dynamic color) |
| Rust ↔ Android | JNI (`cdylib` loaded by the Android app) |
| Scripting | **MurkaPL**, compiled to bytecode and executed by our own VM (native compilation maybe later) |
| Android | `minSdk 26` (Android 8.0, needed for AAudio), ABIs **arm64-v8a** and **armeabi-v7a** |
| Desktop | Linux, `murka run <game_dir>` to run a game in a window; also used for tests |

Scope: **2D only** for now. Keep the architecture open for a possible 3D mode later (don't hard-code
2D assumptions into core types where it costs nothing to avoid them).

## Features for version 1

Sprites, text and fonts (TTF), sound and music (**WAV, OGG, MP3**), touch and multitouch,
save data, scenes, animations, physics accessible from MurkaPL.

## Game loop and engine API

The scripting API is designed from the user's own examples: **`docs/engine-api.md` is the source of
truth** (decisions E1–E11 in its §22). Key points:

- Runtime model: a Godot-style scene tree; games see **named game objects** (`GameObject`, `Text`,
  ...) created in the editor or from code (`create.Square("InLeft", x, y, w, h)`), referenced by bare
  name (`Player.x = 50`) or string (`find.object("Score")`). Several objects may share a name (tag-like).
- Two patterns: actions `module.what(args)` (`create`, `destroy`, `find`, `load`, `save`, `scene`,
  `camera`, `draw`, `audio`, `touch`, `screen`, `device`, `game`) and properties
  `object.property[.part] = value`; `.smooth` for tweens (`Btn.alpha.smooth = 0, 0.5`).
- Event handlers: `func pressed("PlayButton") ... end`, `hold`, `released`, `collision`,
  `collision.class(...)`; inside a class `func pressed()` = this object was tapped.
- Engine callbacks, all **optional**: `ready()`, `update(dt)`, `physicsUpdate(dt)`, `draw()`
  (per-frame drawing), `input(event)`.
- Coordinates: origin at screen **center, y up**, pixels, pairs always `x, y`; angles in **degrees,
  clockwise**; gravity/alpha/volume in **percent** (gravity 100 = normal).
- Scenes are made in the editor and stored in **`.mscn`** files (text, diff-friendly); leaving a
  scene ends it.

## MurkaPL (Murka Programming Language)

- File extensions: **`.murka`** and **`.mpl`**. Both are always accepted and can be mixed. The choice
  in the "new project" dialog only sets the extension of newly created files.
- Syntax: Lua/Python-like, **blocks end with `end`**, English keywords.
- Dynamic typing by default; `var name: type = value` declares a variable whose type is **locked**
  (assigning a value of another type is an error).
- Variables are **local by default**; `global x = 0` declares a game-wide variable (approved, M4.5).
- Classes with single inheritance; **every class is a game object** (default base `GameObject`).
  Inside methods **`self.` is optional** (`x = 5` moves the object; `var x = 5` is a local).
- **camelCase everywhere**, including the core (`toString`, `startsWith`, `physicsUpdate`).
- A member access alone on a line is a call: `Music.pause`, `camera.reset` (parens optional when
  there are no arguments).
- Multiple files, linked with `import "file"` (like Love2D's multi-file projects).
- Pipeline: lexer → parser → AST → bytecode compiler → bytecode VM.
- Engine modules are always available (no import). Approved language changes for the engine API
  are listed in `docs/murkapl.md` §16.1 (milestones M4.5 and M4.6 = `wait(seconds)` on fibers).

Example (target syntax, see `docs/engine-api.md`):

```
class Player
    var speed: float = 200
    texture = load.texture("cat.png")
    type = dynamic                       # class-body line: physics body type

    func update(dt)
        if touch.pressed then
            move(speed * dt, 0)
        end
    end

    func pressed()
        if isGrounded then
            jump(500)
        end
    end
end

create.class.Player("Player", 0, 0)
```

### Future: visual programming

A visual mode is planned, either node graphs (like Unreal Blueprints) or puzzle-style blocks
(like Pocket Code / Sobixel); the style is not chosen yet. **Visual scripts must compile to the same
MurkaPL bytecode**, so the VM and engine APIs must not depend on the text syntax.

## Game export

The editor exports games as APKs **on the device**: a prebuilt "player" runtime APK is shipped inside
the editor; export injects the game's scripts/scenes/assets into it, then zip-aligns and signs it.
Owned by the **android-expert** agent.

## Repository layout (planned, owned by the architect)

```
engine/                     Rust workspace
  crates/murka-lang         MurkaPL: lexer, parser, AST, compiler, bytecode VM, GC (no engine deps)
  crates/murka-core         scene tree, nodes, class registry, game loop, .mscn, VFS, resources,
                            input model, save data, MurkaPL engine bindings, DrawList (no GL/JNI)
  crates/murka-physics      safe Box2D v3 wrapper
  crates/murka-box2d-sys    vendored Box2D C sources + pre-generated FFI bindings (cc build)
  crates/murka-audio        decoding + mixer (device output lives in platform crates)
  crates/murka-render       OpenGL ES 3.0 / GL 3.3 renderer (glow), consumes DrawList
  crates/murka-runtime      platform-agnostic game player (Engine + Renderer + frame timing)
  crates/murka-android      cdylib libmurka.so: JNI (player + editor), AAudio, APK assets
  crates/murka-cli          desktop binary: `murka run <dir>`, `murka check`, `murka script`
  tests/projects/           fixture games for headless tests
  examples/                 example games
  tools/                    check.sh, gen-box2d-bindings.sh
android/                    Gradle project
  player-core/              library: PlayerActivity, GLSurfaceView glue, JNI bridge
  player/                   player template APK (base for game export)
  editor/                   editor app (Compose, M3)
docs/                       ARCHITECTURE.md, murkapl.md, mscn.md, engine-api.md (draft)
```

`docs/ARCHITECTURE.md` is the source of truth for architecture once it exists. Update this section
when the real layout changes.

## Agents (`.claude/agents/`)

| Agent | Model | Role |
|-------|-------|------|
| `architect` | Opus | Designs and guards the architecture, writes design docs |
| `coder` | Opus | Writes code |
| `seeker` | Haiku | Finds code, files, and places where code must be written |
| `builder` | Sonnet | Builds the editor/engine APK (Gradle + cargo-ndk) and desktop binaries |
| `tester` | Sonnet | Writes and runs Rust tests and MurkaPL language tests, reports results |
| `android-expert` | Opus | Android best practices from official Google docs; owns game export to APK |
| `fixer` | Sonnet | Fixes bugs and build/test failures |

If a task is too hard for an agent's default model, the main assistant may run that agent with
Opus instead.

## Git workflow

- GitHub repo: **private**, branches `main` (stable) and `dev` (work). Work happens on `dev`.
- User says **"commit dev"** → commit on `dev`, push `dev` to GitHub.
- User says **"commit main"** → commit on `dev`, push `dev`, merge `dev` into `main`, push `main`,
  switch back to `dev`.
- Never commit or push without one of these commands. Never force-push.
- Never commit secrets (keystores, `local.properties`, tokens).

## Environment

- Arch Linux. Install system packages with **`pacman` only** (never `yay`/AUR). `sudo` commands
  are run by the user; give them the exact command.
- Rust via `rustup`; Android targets `aarch64-linux-android`, `armv7-linux-androideabi`.
- Android SDK/NDK in `~/Android/Sdk` (installed with `sdkmanager`). JDK 21.

## License

GPLv3 (`LICENSE`) with additional terms and a game exception (`LICENSE-ADDITIONAL-TERMS.md`):
forks must be clearly marked as forks of MurkaEngine and must not present themselves as the
official app; games made with MurkaEngine may use any license, including closed-source/commercial.
Box2D is MIT, which is compatible. Check the license of every new dependency (must be
GPLv3-compatible).
