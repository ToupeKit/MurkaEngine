# MurkaEngine Architecture

Status: **v0.1 draft**, owned by the architect. This document is the source of truth for the
architecture. Focused designs live next to it:

- `docs/murkapl.md` — MurkaPL language specification and bytecode VM design.
- `docs/mscn.md` — `.mscn` scene format, shared value syntax, project manifest, save files.
- `docs/engine-api.md` — the scripting-facing engine API (objects, names, properties, events,
  `create`/`destroy`/`camera`/`audio`/... modules), **draft v0.1** based on the user's own examples
  (`docs/примеры + ответы.txt`) and the user's decisions E1–E11 (its §22). Where it disagrees with
  illustrative API names in this document, `murkapl.md` or `mscn.md` (node property names,
  `input.touching()`, `Node2D`/`Sprite`/`PhysicsBody` as user-facing types, y-down coordinates,
  radians, ...), **`engine-api.md` wins**. The architecture depends only on the *mechanisms* (class
  registry, native modules, callback dispatch), never on specific API names.
- `docs/editor-ui.md` — the editor app's UI decisions; `docs/scene-editor.md` — design of the
  visual scene editor (M14): scene-script round trip in `murka-core::scenecode`, preview by the
  Rust renderer (`murka-runtime::ScenePreview`) in a `GLSurfaceView` in the editor.
- `docs/collision-editor.md` — design of the collision editor (M14.1; Rust part and JNI
  implemented, editor UI next): `.mcol` files, `load.collision`, traced outlines and convex
  pieces in `murka-core::collision`.

---

## 1. Principles

1. **Platform-independent core.** `murka-lang` and `murka-core` (and the libraries under them)
   contain no Android, JNI, windowing, GL or audio-device code. Platform specifics live in
   `murka-android` and `murka-cli`.
2. **The VM does not know the text syntax.** The AST is the contract; visual scripts will produce
   the same AST and bytecode.
3. **Headless first.** The engine runs a frame without a GPU: it produces a `DrawList` (plain data)
   that the renderer consumes. Almost everything is testable with `cargo test` on desktop.
4. **One game thread.** Scene tree, VM, physics and rendering run on one thread. Only audio has its
   own threads. No locks in game logic.
5. **Three targets always build**: `aarch64-linux-android`, `armv7-linux-androideabi` (32-bit) and
   desktop Linux (`x86_64-unknown-linux-gnu`). Nothing may assume 64-bit pointers.
6. **Lean dependencies**, all GPLv3-compatible (section 17). No serde, no proc-macro-heavy crates in
   the engine unless a real need appears.
7. **2D now, not 2D forever**: base types (`Node`, math library, class registry, resource system)
   do not assume 2D; 2D lives in `Node2D` and the 2D renderer path.
8. **Simple and explicit over clever**: enums over trait-object hierarchies, indices over pointers,
   data over callbacks where possible.

---

## 2. System overview

```
 ┌──────────────────────────── Android device ─────────────────────────────┐
 │                                                                         │
 │  Editor app (Kotlin, Compose M3)          Game process ":game"          │
 │  ┌──────────────────────────────┐        ┌─────────────────────────┐    │
 │  │ project list, files, code    │ Intent │ PlayerActivity          │    │
 │  │ editor, scene tree,          ├───────►│  GLSurfaceView (ES 3.0) │    │
 │  │ inspector, export            │        │  ─ JNI ─► libmurka.so   │    │
 │  │   │ JNI (editor functions)   │◄───────┤  logs / errors          │    │
 │  │   ▼                          │        └─────────────────────────┘    │
 │  │ libmurka.so: check scripts,  │                                       │
 │  │ parse/write .mscn, class     │  Export: player-template.apk          │
 │  │ registry as JSON             │  + game files → zipalign → sign → APK │
 │  └──────────────────────────────┘                                       │
 └─────────────────────────────────────────────────────────────────────────┘

 Desktop (Linux): `murka run <game_dir>` → same murka-runtime, winit + glutin window, cpal audio.
```

Inside `libmurka.so` / the `murka` binary:

```
 platform host (murka-android | murka-cli)
   │ events, surface, time            ▲ quit, logs
   ▼                                  │
 murka-runtime::Player ── owns ──► murka-core::Engine ──► DrawList ──► murka-render::Renderer ──► GL
                                        │  scene tree, class registry, VM (murka-lang),
                                        │  physics (murka-physics → Box2D), audio control
                                        ▼
                                   murka-audio::Mixer ◄── audio thread (AAudio | cpal)
```

---

## 3. Repository layout

```
engine/                        Rust workspace (Cargo.toml with [workspace])
  crates/
    murka-i18n/                engine message catalogue: locales/{en,ru,uk}/<area>.txt, build.rs
                               generating the `Msg` enum, plurals, process language
    murka-lang/                MurkaPL: lexer, parser, AST, resolver, compiler, VM, GC, core library
    murka-core/                engine core: scene tree, nodes, class registry, game loop, .mscn,
                               project manifest, VFS, resources (image/font decoding), input model,
                               save data, MurkaPL engine bindings, DrawList
    murka-physics/             safe Box2D v3 wrapper (world, bodies, shapes, events, debug draw)
    murka-box2d-sys/           vendored Box2D C sources + pre-generated FFI bindings, built with cc
      vendor/box2d/            Box2D v3.2.0 (MIT) with LICENSE and VERSION (tag + commit)
    murka-audio/               decoding (symphonia), mixer, command queue; no device code
    murka-render/              OpenGL ES 3.0 / GL 3.3 renderer (glow): textures, batching, shaders
    murka-runtime/             platform-agnostic player: owns Engine + Renderer, frame timing,
                               surface/context lifecycle, Platform trait
    murka-android/             cdylib `libmurka.so`: JNI entry points (player + editor), AAudio
                               output, APK asset VFS, GL loader, logcat
    murka-export/              game export without Android tools (docs/export.md): ZIP, packing,
                               binary manifest patch, icon, APK v2/v3 signing + verifier, keys
                               (PKCS#12/JKS read, PKCS#12 write, self-signed certificate)
      tests/fixtures/          small aapt2-made manifests and a template (no keys)
    murka-cli/                 desktop binary `murka`: run / check / script / export / keygen /
                               apk-check; winit+glutin, cpal
  assets/                      engine files shipped in every game: fonts/ (Noto Sans + OFL.txt),
                               NOTICES.txt (license notices of the runtime, docs/export.md §15)
  tests/projects/              fixture game projects for headless integration tests
  examples/                    small example games (also used for manual testing)
  tools/                       scripts: check.sh (fmt, clippy, tests, notices, cross builds),
                               gen-box2d-bindings.sh, gen-export-fixtures.sh (aapt2)
  deny.toml                    cargo-deny license allowlist
  .cargo/config.toml           per-target linker flags (e.g. 16 KB pages on arm64)
android/                       Gradle project
  player-core/                 Android library: PlayerActivity, GLSurfaceView glue, Kotlin JNI bridge
  player/                      application: the player template APK (game export base)
  editor/                      application: the editor (Compose, Material 3); depends on player-core;
                               bundles player-template.apk as an asset
docs/                          architecture and design documents
```

This replaces the planned layout in `CLAUDE.md` (that section is updated to match). Changes:
`murka-runtime` is now the platform-agnostic player, the JNI cdylib moved to the new
`murka-android`, and Box2D's C build moved to a separate `murka-box2d-sys` crate.

---

## 4. Crates and dependencies

### 4.1 Responsibilities

| Crate | Owns | Must not contain |
|-------|------|------------------|
| `murka-i18n` | The engine's message catalogue (`docs/m15.1.md` §10.2): stable keys with English, Russian and Ukrainian texts in `locales/<lang>/<area>.txt`, the generated `Msg` enum and static tables (`build.rs`), placeholders and integer plurals, the process language (`set_lang`/`lang`), `t!`/`tr`. A leaf crate with no dependencies. | Any engine knowledge, any I/O at run time. |
| `murka-lang` | Everything about MurkaPL: tokens, AST, compiler, bytecode, VM, GC, diagnostics, core library (`print`, `math`, strings, lists, maps), native interface types, the API docs index (`docs.rs`: `Doc`/`DocIndex`, the core library's tables; used by error hints and later the editor's autocomplete, `murkapl.md` §22.1). Generic over the host type. | Any engine concept (nodes, files on disk, GL). Source loading goes through a `SourceLoader` trait. |
| `murka-box2d-sys` | Box2D C sources, `build.rs` (cc), raw `extern "C"` bindings. | Any safe API or engine types. |
| `murka-physics` | Safe Box2D API: `PhysicsWorld`, body/shape handles, unit conversion, event collection, debug-draw callbacks into plain data. | Scene tree or script knowledge. |
| `murka-audio` | Decoders, `Sound` / `Music` data, `Mixer` (pure function of commands → samples), lock-free command and event queues, music streaming worker thread. | Device output (AAudio, ALSA). Backends live in platform crates and call `Mixer::render`. |
| `murka-core` | `Engine` (game loop), `SceneTree`, node kinds, class registry, `.mscn` and value syntax (parse/write), project manifest, `Vfs` trait + `DirVfs`, resource manager (PNG/JPEG decoding, fonts and glyph atlas via fontdue, texture metadata), input model, save store, MurkaPL bindings and the engine API docs table (`script/docs.rs`), `DrawList` production. | GL calls, windowing, JNI, device audio. |
| `murka-render` | `Renderer`: GL resources, shader programs, sprite batcher, texture upload from `murka-core`'s texture store, context-loss recovery. | Game logic. It only consumes a `DrawList`. |
| `murka-runtime` | `Player`: creates the `Engine` from a project (VFS + manifest), owns the `Renderer`, frame timing, pause/resume, surface lifecycle, error overlay policy; the `Platform` trait that hosts implement (log sink, quit request, save directory, display metrics). | Platform APIs (no JNI, no winit). |
| `murka-android` | `cdylib` named `murka`: JNI functions for the player and the editor, AAudio output backend, `ApkAssetVfs` (AAssetManager), GL function loader, logcat output, panic → Java exception conversion. | Engine logic (it only adapts). |
| `murka-export` | The game export (`docs/export.md`): `build_apk` (template + engine libraries + game → signed APK), ZIP read/write with alignment, game packing and `game.index`, Android binary XML manifest patch, launcher icon layers, APK Signature Scheme v2/v3 signing and verification, key files (PKCS#12 and JKS read, PKCS#12 write, self-signed X.509), `check_apk`, `Progress` with cancel. Pure Rust, runs on the desktop and (from E6) in `libmurka.so`. | GL, JNI, UI, processes (no external tools). |
| `murka-cli` | `murka` binary: `run`, `check`, `script`, `export`, `keygen`, `apk-check` subcommands; winit + glutin window and GL context; cpal output backend; desktop input mapping (mouse as touch). | Engine logic. |

### 4.2 Dependency graph (crate → depends on)

```
murka-cli ──────┐
                ├──► murka-runtime ──► murka-render ──► murka-core
murka-android ──┘          │                               │
                           └──────────► murka-core         ├──► murka-lang
                                                           ├──► murka-physics ──► murka-box2d-sys
                                                           └──► murka-audio

murka-cli ──► murka-export ──► murka-core, murka-lang (diagnostics of the project check)
(murka-android ──► murka-export from E6, for the export in the editor)

murka-lang, murka-core, murka-export, murka-android, murka-cli ──► murka-i18n (leaf: messages)

Platform crates also use murka-core directly (Vfs, input event types) and murka-audio (Mixer, to
implement an output backend).
```

Rules:

- Arrows only point down. `murka-lang`, `murka-physics`, `murka-audio`, `murka-box2d-sys` never
  depend on `murka-core`. `murka-i18n` depends on nothing; any crate that shows text may use it
  (it has no engine knowledge, so `murka-lang` stays engine-free). `murka-core` never depends on `murka-render`, `murka-runtime` or platform
  crates.
- Only `murka-android` may depend on `jni`/`ndk`; only `murka-cli` on `winit`/`glutin`/`cpal`.
- Any new cross-crate dependency needs an architect review.

---

## 5. Threading model

| Thread | Android | Desktop | Runs |
|--------|---------|---------|------|
| Game thread | `GLSurfaceView`'s GL thread | main thread (winit event loop) | Everything in `Player`: input processing, scripts, physics, animation, DrawList, rendering. |
| UI thread | Android main thread | (same as game thread) | Android only: receives touch/key/lifecycle events and forwards them to the game thread with `GLSurfaceView.queueEvent`, so **all JNI calls into a player run on the GL thread**. |
| Audio callback | AAudio data callback thread | cpal callback thread | `Mixer::render` only. Real-time safe: no allocation, no locks, no I/O. |
| Music decoder | worker thread owned by `murka-audio` | same | Decodes streamed music into ring buffers ahead of playback. |

Communication game ↔ audio uses `rtrb` single-producer/single-consumer ring buffers (commands one
way, events like "sound finished" back). Rust code asserts in debug builds that player JNI calls
arrive on the thread that created the player.

Editor JNI calls (script check, scene parse/write) are stateless or use their own state objects and
may run on any Kotlin thread (the editor calls them from a background dispatcher).

---

## 6. Runtime model

### 6.1 Scene tree and nodes

- `SceneTree` is an **arena**: `Vec<Slot<Node>>` plus a free list. Nodes are addressed by
  `NodeId { index: u32, generation: u32 }`. A stale id (freed node) is detected by the generation.
  No `Rc`, no parent pointers.
- `Node` has common fields (name, parent, ordered children, flags such as `visible` and `in_tree`,
  optional script instance) and a `kind: NodeKind` enum carrying type-specific data:

  ```rust
  // Sketch. The set of kinds and their fields are provisional (engine API pending).
  enum NodeKind {
      Node,
      Node2D(Node2D),                      // transform: position, rotation, scale, z_index
      Sprite(Node2D, SpriteData),
      AnimatedSprite(Node2D, AnimSpriteData),
      Label(Node2D, LabelData),
      Camera(Node2D, CameraData),
      CanvasLayer(CanvasLayerData),        // screen-space layer for HUD, ignores the camera
      PhysicsBody(Node2D, BodyData),
      CollisionShape(Node2D, ShapeData),
      AudioPlayer(AudioPlayerData),
      Timer(TimerData),
  }
  ```
  The base `Node` has **no transform**, so a later `Node3D` family fits without changing it.
  Node types from the brief (`Node`, `Node2D`, `Sprite`, `Label`, `AnimatedSprite`, `PhysicsBody`,
  `Camera`, `AudioPlayer`) are kept; the rest are proposals.
  **Update (engine API draft, `docs/engine-api.md` §1.3, §18):** the user-facing object model is a
  "fat" `GameObject` node (transform + optional shape/texture/animation + optional physics body,
  no child nodes needed) and `Text` (extends `GameObject`), plus `Node` (scene roots) and `Camera`.
  The enum above is expected to shrink to roughly `Node`, `GameObject(ObjectData)`,
  `Text(ObjectData, TextData)`, `Camera(CameraData)`; sounds are not nodes. Final shape: M5.
  **Implemented (M5 part A, `murka-core::node`/`tree`):** exactly those four kinds; properties are
  typed fields mapped to registry names (`NodeKind::get`/`set`). Nodes are created detached;
  attaching to an in-tree parent makes the subtree enter the tree (post-order list returned for
  `ready()`). Each node records its **scene run** (`SceneRunId`); ending a scene frees every node of
  its run, in the tree or detached (objects made with `Player()` and never added die with the
  scene). The name index holds alive in-tree nodes, oldest first. `NodeId::to_bits()` packs an id
  into the `u64` of the VM's `NativeHandle`/`FiberOwner`.
- **Class registry** (`murka-core::classdb`): for every node type and engine value type: name,
  parent class, properties (name, lock type, default, getter, setter, editor hints), methods
  (native functions), constructibility. It is the **single source of truth** used by:
  the VM bindings (`NativeClassDesc`, see `docs/murkapl.md` §24), the `.mscn` loader and writer
  (property validation, order, defaults), the editor inspector (exported as JSON over JNI),
  generated API docs, and later the visual-scripting palette.
- Rejected: trait objects per node type (`Box<dyn NodeBehavior>`: dynamic dispatch, borrow-checker
  pain when nodes touch each other, harder serialization); an ECS (`hecs`, `bevy_ecs`: powerful but
  mismatched with a Godot-style tree plus object-oriented scripts, and more concepts for users and
  contributors).

### 6.2 Scripts on nodes

- A node has at most one script. The script is a MurkaPL module; the class used is chosen as
  described in `docs/murkapl.md` §13.5 and must extend the node's engine type.
- The node's VM object is the script **instance** (an `Instance` with `native_base` = the node).
  Nodes without a script get a lightweight `NativeObject` wrapper on first access from a script.
  Either way there is exactly one VM object per node, rooted while the node lives, so identity and
  script state are stable.
- Field defaults → `init()` → `.mscn` `fields` values → enter tree → `ready()`.
- Creating a node from a script (`Player()` for a class that extends an engine node type) creates
  the engine node outside the tree; it joins the tree when added to a parent.

### 6.3 Frame loop

`Engine::frame(real_dt, events) -> &DrawList` runs on the game thread:

```
dt = min(real_dt, 0.1 s)                       # no giant steps after a pause or a hitch

1. INPUT     update input state from the event queue;
             for each event: pressed/released handlers, then input(event): the scene
             script first, then nodes in tree order (M8: every callback gets every
             event; there is no "handled" flag, see section 10)

2. PHYSICS   accumulator += dt
             while accumulator >= fixed_dt and steps < max_steps (5):
                 call physicsUpdate(fixed_dt) in tree order
                 push transforms of script-moved bodies to Box2D (teleport)
                 world.step(fixed_dt, sub_steps = 4)
                 pull moved body transforms back into nodes (Box2D body move events)
                 dispatch contact and sensor events to scripts (callback names: pending)
                 accumulator -= fixed_dt
             if max_steps was hit: drop the remaining accumulator (slow down, don't spiral)
             render alpha = accumulator / fixed_dt (render interpolation, §8.3)

3. ANIMATE   advance AnimatedSprite frames, tweens and timers (fire their events)

4. UPDATE    call update(dt) in tree order

5. FLUSH     free nodes queued for deletion (exit tree, destroy bodies, release VM roots),
             perform a pending scene change

6. GC        vm.collect_garbage_if_needed()

   (paused: every body is drawn where it is, prev = curr; then the camera follows
    the drawn position of its target)

7. DRAW      compute global transforms (bodies: lerp(prev, curr, alpha), §8.3); walk
             visible nodes; built-in nodes emit commands;
             nodes whose script defines draw() get it called with a draw context
             (immediate mode: commands are rebuilt every frame); sort by
             (canvas layer, z_index, tree order) → DrawList
```

The runtime then renders the `DrawList`. `fixed_dt = 1 / physics.tickRate` (default 60 Hz).

The engine API draft (`docs/engine-api.md` §17) fills in the pending names: step 1 dispatches
`pressed`/`released` handlers, step 2 runs `hold` handlers once per fixed step and dispatches
`collision` handlers, step 3 also resumes fibers suspended by `wait(seconds)`, step 5 also writes
saves, and step 7 calls `draw()` per frame as above (user decision E8) and draws `fixed`
(screen-space) objects and drawings last. The callback `physics_update` is renamed `physicsUpdate`
(decision E5).

Callback dispatch rules:

- All callbacks are **optional**. When a script class is created, the VM records which engine
  callbacks it defines (`callback_mask`); the tree keeps per-callback lists of nodes, so nodes
  without `update` cost nothing in step 4.
- "Tree order" is pre-order depth-first (parent before children, children in order).
- Each phase iterates over a **snapshot** of the callback list. Nodes added during a phase join from
  the next phase/frame; nodes removed during a phase are skipped (checked with `in_tree`).
- `ready()` runs **immediately** when a node (sub)tree enters the scene tree, in post-order
  (children first), including when a script adds a node mid-frame.
- Deleting is deferred (`queue_free`-style, end of frame) so callbacks never see half-destroyed
  nodes. Removing a node from the tree is immediate.
- `draw()` is only valid during step 7; draw commands issued elsewhere are an error.

### 6.4 Script errors at runtime

An error that escapes a callback is logged with message and trace (`file:line`). Then:

- **Editor run and desktop `murka run`** (debug): the game stops and shows an error screen
  (message, trace, "back to editor"); the editor console highlights the location.
  (Implemented on Android in M13.2, §13.1; the editor also opens the file at that line.)
- **Exported game**: log and continue (the failing callback is skipped for that frame).
  (Decided by the user, §20 D9.)

The script timeout (`docs/murkapl.md` §21.6) is **5 s per top-level script call (or per resume of
a waiting fiber) in editor runs**
(and in desktop `murka run` unless `--no-timeout`), and **disabled in exported games** (§20 D10).
A timeout is reported like any other uncaught script error.

Panics in Rust are bugs, not script errors: at the JNI boundary they are caught (`catch_unwind`)
and turned into a Java exception; the player process then shows a crash message.

### 6.5 Scenes

- `change_scene(path)`-style switching is deferred to step 5: the old scene subtree is freed, the
  new one instantiated from its (cached) `SceneDesc`.
- Nodes that survive scene changes (Godot "autoloads") and true globals are deliberately left open
  until the user's API examples (see `docs/murkapl.md` §16).
- **Update:** `docs/engine-api.md` §15 proposes scenes = name + optional `.mscn` + optional scene
  script (re-run fresh on every scene start), `scene.switch`/`preload`/`reload`/`unload`, and
  `global` variables in a VM-wide table that survives scene switches. No autoload nodes in v1.
- **Implemented (M5 part A, `murka-core::engine`):** the frame loop with `FrameHooks` (one method per
  phase), `World::switch_scene`/`reload_scene`/`restart`/`preload_scene`/`unload_scene`, and the scene
  start order: free the old run → instantiate the `.mscn` (or an empty `Node` root named after the
  scene) → `set_root` → `FrameHooks::scene_started(entered nodes in post-order)`, where part B runs
  `ready()` and then the scene script. While `game.paused` is set, the fixed-step clock runs on
  unscaled real time and each step only runs `hold` handlers. The automatic `Camera` node (engine-api
  §1.3) is created by the `camera` module in M6; until then the `DrawList` uses the first `Camera`
  node in tree order, or the default view.
- **Implemented (M5 part B, `murka-core::script`):** the VM's host type is the `World`; the
  bindings keep their state in `World::script` (object identity, tweens, drawings, saves).
  `ScriptHooks` implements `FrameHooks`; `Game` = `Engine` + `ScriptHooks` (compile every
  script, start, frames, injected presses for tests, error policy). A new hook,
  `FrameHooks::prepare_draw(&mut World)`, runs the `draw()` callbacks before the `DrawList` is
  built (the list builder only sees `&SceneTree`); their drawings are replayed by
  `draw_object`/`draw_scene`. The world's VFS is an `Rc<dyn Vfs>` shared with the MurkaPL
  source loader. Fibers wake on a virtual clock advanced in ANIMATE by the scaled `dt`.
  Every `ready()` runs on its own fiber owned by its object (or the scene) and may `wait`:
  `create.class.X(...)` starts it inside the create call with `Vm::resume_nested` (the creating
  code is parked meanwhile) and the hooks schedule it when it waits.
  Details and gap decisions: `engine-api.md` §22.1.

---

## 7. Rendering

### 7.1 API and bindings

- **One renderer** in `murka-render` using **`glow`** (thin, safe-ish GL bindings that cover both
  OpenGL ES 3.0 and OpenGL 3.3 core with one API, function pointers loaded at runtime).
  Rejected: `wgpu` (large, Vulkan-first, would replace our GL ES 3.0 requirement, big binary on
  32-bit), `glium` (desktop-oriented, unmaintained direction), raw `gl` crate (desktop GL only),
  `miniquad` (owns the Android activity, conflicts with our Kotlin host).
- Shaders are written once in GLSL ES 3.00; the renderer swaps the first line
  (`#version 300 es` + precision vs `#version 330 core`) at load time.
- The renderer uses only features available in both GL ES 3.0 and GL 3.3 core: VAOs, sampler
  objects, `GL_TEXTURE_SWIZZLE_*`, `u16` indices, `glBufferData` orphaning. No compute, no
  extensions required. The renderer asks `GL_MAX_TEXTURE_SIZE` after
  creating its context (GL ES 3.0, GL 3.3, and the scene-editor preview's context alike) and
  `Renderer::upload_pending` hands it to `TextureStore::set_gpu_max_size` before taking
  uploads; a picture larger than the GPU's limit is shrunk (area averaging on premultiplied
  pixels, aspect ratio kept) only in the upload, while the store's `TextureInfo` size, which sizes
  objects, stays the file's own, so a game looks the same on every device (less sharp on a small GPU).
  Without a GL context (headless, `murka check`, tests) nothing is shrunk. Decoding has hard caps
  against decompression bombs: 16384 px per side and 50 million pixels.

### 7.2 Context creation

| | Desktop | Android |
|---|---------|---------|
| Window/surface | `winit` 0.30 | `GLSurfaceView` (Kotlin, in `player-core`) |
| Context | `glutin` 0.32 + `glutin-winit`: GL 3.3 core; `murka run --gles` requests GL ES 3.0 through EGL (Mesa supports it) to test the exact Android shader path on the desktop | `GLSurfaceView` with `setEGLContextClientVersion(3)`, `setPreserveEGLContextOnPause(true)`, RGBA8888, no depth |
| GL function loader | glutin's `get_proc_address` (`glow::Context::from_loader_function_cstr`) | `dlopen`/`dlsym` (via `libc`) on `libGLESv3.so`, falling back to `eglGetProcAddress` from `libEGL.so` (older drivers return null for core functions from `eglGetProcAddress`); `murka-android/src/android/gl.rs` |

`GLSurfaceView` was chosen over a Rust-managed EGL context on a `SurfaceView` because it handles
the EGL setup, the render thread and pause/resume for us, with well-known behavior on old devices.
The `Player` API does not depend on who owns EGL (it only receives "surface created / changed /
lost" and "frame" calls), so the android-expert can move to `SurfaceView` + own EGL + Choreographer
(or Android Frame Pacing) later without touching the engine.

**Implemented (M6), `murka-runtime::Player`:** `open`, `start`, `surface_created(glow::Context)`
(a second call means a lost context: the old renderer is dropped without GL calls and the texture
store re-decodes everything), `surface_changed(w, h)` (also sets `screen.width/height`),
`surface_lost`, `update(dt)` (one engine frame), `render()` (uploads pending textures, draws the
last `DrawList` into the bound framebuffer), `read_pixels`, `take_log`, `fps_limit`, `shutdown`.
`FramePacer` implements `game.fpsLimit` on a fixed time grid; `FrameClock` measures real `dt`.
The `Platform` trait (log sink, display metrics) is deferred to M7, when the second host exists.
On desktop the window uses GLX or EGL as glutin prefers (EGL first with `--gles`, like Android);
winit is built for X11 and Wayland without client-side decorations (they need a font renderer),
so on GNOME/Wayland the window has no title bar.

### 7.3 2D pipeline

- `murka-core` produces a `DrawList`: per canvas layer a view transform plus a list of
  `DrawCmd` (textured quads already transformed to layer space, triangle lists for shapes and text,
  scissor changes). It contains only plain data (`TextureId`, `SamplerKind`, vertices, colors), so
  core tests can snapshot it as text.
- `murka-render` batches commands into one dynamic vertex buffer per frame
  (vertex = position `f32×2`, UV `f32×2`, color `u8×4` = 20 bytes; `u16` quad indices, up to 16 384
  quads per draw call). A batch breaks on texture, sampler, blend mode or layer change.
- **Premultiplied alpha** everywhere (textures are premultiplied at decode time; blend
  `ONE, ONE_MINUS_SRC_ALPHA`). One shader program (texture × vertex color) covers sprites, shapes
  (1×1 white texture) and text (see 7.4).
- Texture filtering (linear or nearest for pixel art) is a sampler object chosen per draw from the
  node or the project default, so one texture can be drawn both ways.
- Stretch/resolution: the manifest defines a design resolution and a stretch mode (`keep` =
  letterbox, `expand` = keep aspect and show more world on the longer axis, `stretch`). The camera
  node's transform is applied on top; `CanvasLayer` content ignores the camera.
- Textures: `murka-core` decodes images (`png`, `zune-jpeg`) into RGBA8, assigns a `TextureId` and
  queues an upload; the renderer drains the queue each frame and frees the CPU copy (except
  generated textures such as the glyph atlas, which keep it).
- **Implemented (M6):**
  - `murka-core::texture`: `decode_image` (PNG via `png`, JPEG via `zune-jpeg`, chosen by the
    file's magic bytes; premultiplied RGBA8; above the hard caps (16384 px per side, 50 Mpx) or broken files are errors with
    the file name) and `TextureStore` (one `TextureId` per path, size, pending uploads,
    `requeue_all` for a lost context). `World::textures` holds it. `load.texture` decodes at
    once (a broken picture is an error of that line); objects placed in a `.mscn` are decoded
    when the scene starts (an error stops the scene like a missing file); anything else set
    without decoding is decoded before drawing (a failure is logged once). `ObjectData` keeps
    `texture_id` and `texture_size` next to the `texture` path (not properties); the default
    `size` is the texture's size, else 100×100 (`ObjectData::effective_size`).
  - `murka-core::view`: `fit(design, surface, stretch) -> ViewFit { viewport, visible }` (the
    three stretch modes) and `clamp_camera` (camera limits), used by both the engine
    (`screen.width/height` = `visible`, `World::set_surface_size`) and the renderer.
  - `DrawList` also carries `stretch` and `filter` (the project's `defaultFilter`), and
    `DrawCmd::Sprite` carries the `texture_id`. Rounding is scaled with the object's `scale`.
  - `murka-render`: `batch` (pure, unit-tested) turns every item into **one quad**; shapes
    (rect, rounded rect, circle, line, the M9 text placeholder box) are drawn by a rounded-box
    **signed distance in the fragment shader**, smoothed over one screen pixel, so rotated
    edges and circles are anti-aliased without MSAA. The smoothing width comes from the
    derivatives of the (affine) position inside the shape, not from `fwidth` of the distance
    (wrong at corners); unrounded rects take the smaller of the two per-axis edge coverages,
    so pixel-aligned rects and their corners are exact. Shape quads grow by one screen
    pixel for that edge. The vertex is therefore **40 bytes**: position, UV, position inside
    the shape (`f32×2` each), half size and corner radius (`f32×3`), premultiplied color
    (`u8×4`) — instead of the 20 bytes sketched above. Sprites use the same mask for
    `rounding`/`texture.rounding`. A batch breaks on texture or space (world/screen) change or
    after 16 384 quads; GL ES 3.0 has no base-vertex draws, so each batch re-points the vertex
    attributes at its byte offset in the one orphaned vertex buffer and reuses one static `u16`
    quad index buffer. Letterbox bars are cleared black, the game area with the clear color
    (scissor). `texture.scale` draws the picture that much larger around the object's center
    (not clipped to the object). The GL version comes from `glow`'s parsed version string
    (`is_embedded`), which picks the shader header.
  - **Clipping (M15.1 part D, `Scroll`):** `DrawCmd::PushClip { rect }` / `DrawCmd::PopClip`
    items (rect = left, bottom, right, top in the item's space) bracket the members of a
    `Scroll`. `Geometry::build` turns the open clip into framebuffer pixels through the same
    projection as the quads, cut to the game area and intersected with outer clips; it is part
    of `Batch` (`clip: Option<[i32; 4]>`, a batch breaks when it changes) and the renderer sets
    `glScissor` per batch (`None` = the game area). Works the same on GL ES 3.0 and GL 3.3; the
    editor preview maps clip rects like other world items.
  - Camera (`camera` module): `camera.follow(name | object)` stores the target in
    `CameraData::follow`; after FLUSH (before DRAW) `World::update_camera` moves the camera to
    the target's world position + `offset`, clamped to the limits, with `smooth` as an
    exponential approach that covers 95% of the way in `smooth` seconds (frame-rate
    independent). Setting `camera.x`/`y` (or smoothing them), `camera.stop` and `camera.reset`
    end following; a destroyed target ends it too. Limits are applied to the drawn view in every
    case (also for a camera moved by hand).

### 7.4 Text and TTF

- **`fontdue`** rasterizes glyphs (pure Rust, small, TTF/OTF). Glyphs are rasterized on demand at
  the **physical** pixel size (font size × stretch scale, so text stays sharp on high-density
  screens) into a shelf-packed `R8` atlas (1024×1024 pages, more pages when full). The atlas
  texture uses swizzle `RRRR`, so it samples as premultiplied white × coverage and uses the same
  shader as sprites.
- Layout (line breaks at a width, alignment, kerning) lives in `murka-core`, because `Label` needs
  its size for layout anyway. v1 has no complex shaping: Latin, Cyrillic, Greek and CJK render
  correctly; Arabic/Indic shaping and color emoji do not. Upgrade path: `rustybuzz` for shaping.
- The default font is **Noto Sans** (Regular, SIL OFL 1.1), shipped as a **separate asset file**
  (not compiled into the binary with `include_bytes!`) in the editor and in the player template, with
  its `OFL.txt` next to it. It covers Latin, Cyrillic and Greek. Games may bundle their own fonts.
- Rejected: `cosmic-text` (complete but heavy), `ab_glyph` (fine, but fontdue is simpler for an
  atlas workflow), SDF text (later, if large scaling text becomes common).
- **Implemented (M9), `murka-core::text`:**
  - `Font` (fontdue with `load_substitutions` off; the file's magic is checked first, so a WOFF
    or a renamed picture gets a plain message, and parsing runs under `catch_unwind`).
    Kerning: fontdue only reads the old `kern` table, which Noto Sans does not have, so the
    pair adjustments of the `GPOS` `kern` feature are read with `ttf-parser` (already in the
    tree through fontdue), cached per pair; the `kern` table is the fallback.
  - `layout` (font units, y up, from the box center): lines at `\n`, advances + kerning, one
    line height (`ascent − descent + lineGap` of `hhea`) apart, each line centered in the box
    (`engine-api.md` §22.5). The box: longest line × (first ascent to last descent).
  - `GlyphAtlas`: shelf packing (best-fitting shelf no more than 25% taller, else a new
    shelf), 1 px empty padding per glyph, `R8` pages of 1024², page ids from
    `TextureStore::add_generated`. The CPU copy of every page stays; changes go to the
    renderer as row ranges (`CoverageUpload`, `Renderer::upload_coverage` →
    `glTexSubImage2D`), a new or re-queued page goes up whole. After 4 pages the frame still
    gets a 5th, and the next frame starts the atlas over (all glyphs are rasterized again):
    a text whose scale or the camera zoom changes smoothly makes new sizes every frame.
  - `TextSystem` (`World::text`): fonts by path (failures remembered and reported once), the
    default font, the glyph cache keyed by (font, glyph, real pixels per em).
    `World::resolve_text` measures a `Text` at scale 1 into `ObjectData::text_size` (the
    default `size`, used by hit tests) when it is created, when a script sets `text`/`font`,
    when its scene starts, and before drawing for anything else (`NodeKind::set` clears it).
  - Drawing: `DrawCmd::Text` gets `size` and `glyphs` (`GlyphQuad`: atlas page, offset from
    the text center, size, UV) from `TextSystem::prepare`, run by the engine right after the
    list is built. Glyphs are rasterized at `32 × |scale| × real pixels per game pixel` (the
    larger axis of the stretch fit; × camera zoom for world texts), rounded to whole pixels
    and capped at 256 px per em (larger texts stretch those bitmaps). The batcher draws one
    unmasked quad per glyph (`TextureKey::Glyphs`, always the linear sampler) and moves the
    glyphs of unrotated texts onto whole screen pixels, so bitmaps map texel for pixel.
  - Default font (`DefaultFont`): `Search` (desktop and tests) reads
    `<folder of the program>/assets/fonts/NotoSans-Regular.ttf`, else
    `engine/assets/fonts/NotoSans-Regular.ttf` through a path compiled in from
    `CARGO_MANIFEST_DIR` (parsed once per process); `Data` is given by the host (Android
    reads `assets/engine/fonts/NotoSans-Regular.ttf`, copied with `OFL.txt` by the Gradle task
    `packEngineAssets<Variant>` of `player-core`); without a font texts are measured roughly
    (0.55 em per character, 1.36 em per line), not drawn, and a warning says where the font
    was looked for. The font is read at run time, never with `include_bytes!` (§17).

### 7.5 GL context loss

`onSurfaceCreated` on Android means a **new** context (with `preserveEGLContextOnPause` it is only
called again when the context was really lost). The renderer then forgets all GL object names
without deleting them, recreates shaders and buffers, and marks every texture for re-upload; the
resource manager re-decodes image textures from their source path and re-uploads generated
textures from their CPU copy. Game state (scene, VM, physics) is untouched. The same path is
exercised on desktop for testing (`Player::simulate_context_loss`): **F9** in the `murka run`
window, or `murka run --simulate-context-loss FRAME` (window or `--screenshot`), which treats
the context as lost right after frame FRAME is drawn. The old `Renderer` is dropped without
deleting its GL objects, a new one is built on the still-current context, and
`World::requeue_textures` makes `upload_pending` decode pictures again and `upload_glyphs`
send every glyph atlas page again from its CPU copy, exactly as after `onSurfaceCreated` on
Android. `tests/context_loss_cli.rs` checks that the screenshot of text and a picture is the
same with and without the loss (GL 3.3 and GL ES 3.0).

---

## 8. Physics

### 8.1 Building Box2D

- Box2D **v3.2.0** (latest release at the time of writing, MIT) is vendored in
  `murka-box2d-sys/vendor/box2d` with its `LICENSE` and a `VERSION` file (tag and commit).
- `build.rs` compiles `src/*.c` with the `cc` crate: `-std=c17`, `-ffp-contract=off` (Box2D's
  cross-platform determinism requirement), **always optimized** (`-O2`, even in Rust debug builds,
  so desktop debug runs stay fast). `BOX2D_DOUBLE_PRECISION` stays **off** (it changes the public
  position type).
- SIMD is selected by Box2D's own `src/core.h`: SSE2 on x86_64, NEON on aarch64, and the **scalar
  path on 32-bit ARM** (`__arm__` maps to `B2_SIMD_NONE` in v3.2.0), so armeabi-v7a needs no special
  flags. AVX2 is not enabled (portability).
- `b2SetAssertFcn` installs a Rust `extern "C"` handler that logs `file:line` and aborts (never
  unwinds across FFI).
- **Implemented (M10):** `build.rs` compiles `vendor/box2d/src/*.c` (sorted) plus
  `csrc/layout.c` with `cc`: `-std=c17`, `-ffp-contract=off`, `-O2`, `NDEBUG` only in release
  builds (Box2D's asserts stay on in debug builds and go to the abort handler, which is
  `b2SetAssertCallback` in v3.2.0). The vendored tree also needs the two `.inl` files of
  `src/` (`contact_solver_wide.inl`, `recording_ops.inl`, unmodified from the same tag).
  `csrc/layout.c` reports `sizeof`/`_Alignof` of every bound struct as the target's C
  compiler sees them; the crate's tests compare them with the Rust bindings (the armv7
  check runs wherever the test binary runs).
- **Vendored patch (M15.1, bug 97b):** `src/physics_world.c` carries upstream's fix dd8bd3fb
  (#1129, after v3.2.0): a non-touching contact is not recycled when one of its bodies had a time
  of impact. Without it a landing body could pass one step of velocity into the ground. Listed in
  `vendor/box2d/VERSION`; drop it when updating to a release that contains it.

### 8.2 Bindings: pre-generated

- The raw bindings are **generated once** with `bindgen-cli` by `tools/gen-box2d-bindings.sh`
  (allowlist `b2.*`, `--no-layout-tests`) and committed as `murka-box2d-sys/src/bindings.rs`. They
  are regenerated only when Box2D is updated, with the same defines as `build.rs`.
- Why not bindgen at build time: it needs libclang on every build machine and extra sysroot
  arguments for NDK cross-compiles, and slows every clean build. The Box2D API changes rarely.
- 32-bit safety: Box2D structs contain pointers (`void* userData`, callback function pointers), so
  their size differs between targets. bindgen emits pointer-typed fields (`*mut c_void`,
  `Option<unsafe extern "C" fn ...>`), and `#[repr(C)]` lays them out per target, so the same file is
  correct on 32-bit and 64-bit. Layout tests are therefore disabled in the generated file and
  replaced by hand-written size checks for the fixed-size id types (`b2BodyId`, `b2ShapeId`, ...),
  run on desktop and on armv7.
- `static inline` math helpers in Box2D headers are not bound; Rust uses `glam` for math.
  **Implemented (M10):** no `glam` yet: `murka-physics` uses `[f64; 2]` and Box2D's exported
  deterministic `b2ComputeCosSin`/`b2Atan2` for rotations. `tools/gen-box2d-bindings.sh`
  runs bindgen with `--rust-edition 2024`, `--use-core`, `--default-enum-style consts`,
  `--no-layout-tests`, allowlist `b2.*`/`B2_.*` (`--check` verifies the committed file).

### 8.3 Mapping to nodes

- One Box2D world per running scene tree, owned by `murka-core` through `murka-physics`.
- `PhysicsBody` nodes (body type static / kinematic / dynamic) create a Box2D body when they enter
  the tree and destroy it when they leave. `CollisionShape` children add shapes (circle, box,
  capsule, convex polygon, segment) with density, friction, restitution, sensor flag and
  collision layers. Names and properties are provisional (engine API pending).
- **User data on 32-bit**: Box2D's `userData` is a `void*` (32 bits on armv7), while a `NodeId` is 64
  bits. So `userData` stores a `u32` index into a side table that maps to the `NodeId`.
- **Units**: the API uses pixels; Box2D works in meters (it is tuned for objects of 0.1–10 m).
  `physics.pixelsPerMeter` (default 100) converts at the wrapper boundary. Coordinates are
  **y-down** (screen-like, as in Godot), angles in radians, gravity default 980 px/s² (9.8 m/s²).
  **Superseded by the user's decision E1 (`docs/engine-api.md` §1.4):** world coordinates are
  **y-up** with (0, 0) at the screen center when the camera is at rest, angles in the script API are
  **degrees, positive = clockwise**, and gravity is a percentage (100 = 980 game px/s²). The core
  uses y-up internally as well (Box2D is y-up, so only meters/radians are converted at the wrapper);
  the flip to screen pixels is part of the renderer's view matrix.
- **Transform sync**: after each step, the wrapper reads Box2D's body move events (only moved
  bodies) and writes the new transform into the node, converted into the parent's space. Before each
  step, bodies whose node transform was changed by a script are teleported
  (`b2Body_SetTransform`). Non-uniform scale on physics nodes is not supported (warning).
- **Events**: contact begin/end and sensor begin/end events are read from Box2D's event arrays after
  each step (Box2D v3 does not call back during the step) and delivered to scripts in step 2 of the
  frame. Queries (ray cast, overlap) are exposed through the engine API later.
- **Fixed timestep**: 60 Hz default, 4 sub-steps, single-threaded Box2D (`workerCount = 1`) in v1.
- **Render interpolation** (always on, no switch): frames come at uneven times (a 60 Hz game
  measures 15/18.4 ms frames on a 120 Hz phone), so a frame runs 0, 1 or 2 fixed steps and
  bodies drawn at the last step's pose stutter. Each body therefore keeps its node's local
  pose (`x`, `y`, `rotation`) from just before Box2D's step (after `physicsUpdate` and the
  sync, so a teleport there starts the step at the new place) and just after the write-back.
  The DRAW phase shows it at `lerp(prev, curr, alpha)`, `alpha = accumulator / fixed_dt`,
  rotation the short way round (`draw::RenderPoses`, `ScenePhysics::shown_poses`); children
  move with their parent's drawn transform. The drawing trails the simulation by one fixed
  step (constant, so it looks even; at exactly one step per frame, as in headless runs, the
  pose before the last step is drawn). It is render-only: scripts, touches, collisions
  and the debug outlines use the real values. A node whose pose no longer equals `curr`
  (a script set `x`/`y`/`rotation`, a smooth change runs, it was reparented) is drawn at its
  real values, so teleports and respawns snap; new bodies, a new scene (`physics.reset`)
  and `game.restart` have no `prev`; while paused `prev = curr` (no wobble, resumes from
  there). The followed object of `camera.follow` is followed at its drawn position, so it
  does not shake against the camera (`camera.x`/`y` therefore follow the drawn position).
  Bodies moved per frame in `update` (assigning `x`) are already smooth and unaffected;
  `move()` called in `update` still lands in whole steps (use `physicsUpdate` for that).
- **Frame time snapping** (`murka-runtime::FrameClock::tick_paced`, used by the Android
  host and the desktop window): with `game.fpsLimit` set, a measured frame time within 20%
  of the period counts as exactly one period; the difference is kept and paid out once it
  reaches half a period, so game time never drifts from real time. Frames paced on the
  `FramePacer` grid are shown evenly, so this removes wake-up noise from `dt`.
- **Debug draw**: `b2World_Draw` callbacks fill a debug `DrawList` layer, toggled by
  `murka run --debug-physics` and an editor run option.
- **Implemented (M10)** (details and gap decisions: `engine-api.md` §22.6):
  - `murka-physics`: `PhysicsWorld` (owns a `b2WorldId`, destroyed on drop), `Body` handles
    (every call checks `b2Body_IsValid`, so stale handles are no-ops), `BodySettings`,
    `ShapeSettings`/`Geometry` (rounded box → `b2MakeRoundedBox`, a capsule or a circle when
    the rounding reaches half the smaller side), contact/sensor/move events copied after each
    step, `contacts`, `cast_body` (`b2World_CastShape` with the body's own shapes),
    `debug_lines`. Units at the boundary: pixels, y up, clockwise degrees.
  - `murka-core::physics::ScenePhysics` lives in `World::physics`, one per scene run
    (`Engine::start_scene` resets it, which destroys the Box2D world). The Box2D world is made
    when the first object gets a body. Body user data is a `u32` slot of a side table.
  - Each fixed step (`World::step_physics`, after `physicsUpdate`): **sync** (tree order:
    make, update or remove bodies from `type`, `gravity`, `body.canRotate`, the shape,
    `body.sensor` (every shape a Box2D sensor; a change rebuilds the shapes) and the material
    (`body.friction`/`body.bounce` → `b2Shape_SetFriction`/`SetRestitution`);
    compare the world pose with the pose remembered after the last step and teleport on a
    difference; apply `game.gravity`), **pending moves** are limited by a shape cast
    (`ScenePhysics::limit_move`: up to the first solid surface, sliding for dynamic bodies,
    loose dynamic bodies pushed; `engine-api.md` §22.6) and become one-step speeds of the
    axes still moving (a stopped axis keeps the body's own speed), `b2World_Step`
    (4 sub-steps, `workerCount = 1`), speeds of moved axes restored, move events written back
    (parent space; continuous rotation), contact begin events and sensor begin events → `(older,
    newer)` object pairs for `FrameHooks::collisions` (shape pairs counted per object pair, so a
    touch reports once; sensor pairs only when one body is dynamic, like contacts; sensor
    overlaps also answer `isTouching`; `engine-api.md` §22.12).
  - Destroyed objects lose their body at the next sync (so they stop colliding within the
    frame); freed nodes are forgotten in FLUSH.
  - Box2D's world table is global and unlocked, so `murka-physics` serializes
    `b2CreateWorld`/`b2DestroyWorld` with a mutex (tests and editor checks make worlds on
    several threads; everything else touches only its own world). A dynamic body without
    shapes gets 1 kg so gravity still moves it. Rotations read back use Rust's exact `atan2`
    (Box2D's `b2Atan2` is an approximation), and a move event that only returns the 32-bit
    rounding of where the body was put is not written back, so resting and teleported
    objects keep their exact values.
  - Debug overlay: `Engine` appends the outlines as `DrawCmd::Line` items (world space,
    2 screen pixels wide) at the end of the `DrawList` when `world.physics.debug_draw` is set
    (`GameConfig::physics_debug`, `murka run --debug-physics`, F2 in the window).
- **Implemented (M14.1, collision shapes; `docs/collision-editor.md` §4):**
  - `murka-physics::Geometry` gained `Polygon` (up to 8 points, through `b2ComputeHull`),
    `Capsule { a, b, radius }` and an offset `Circle { center, radius }`; `add_shape` returns
    `false` for degenerate geometry (Box2D asserts are never reached).
  - `murka-core::collision`: the `.mcol` format (`mcol`), the convex split (`decompose`: ear
    clipping + Hertel–Mehlhorn, ≤ 8 corners), picture tracing (`trace`: alpha mask, pixel-edge
    contours, Douglas–Peucker), the per-run `CollisionStore` in `World::collisions` (files and
    traces cached per path for the whole run, warmed at scene start and by `scene.preload`) and
    the editor JSON (`json`). Physics never reads files: `World::prepare_body` loads or traces
    what an object needs before each sync and before `move`/`jump`/`isTouching`/`isGrounded`.
  - `ScenePhysics` builds each body from a `ShapePlan` (none, one box/circle, or a shared
    `ConvexSet` with its scale and mirror; pieces compare by identity, so a body is rebuilt only
    when the file, the traced picture, the size/scale or the effective mirror change). The
    choice is the table of collision-editor §4.6 (`physics::shape_source`). When every piece is
    too small for Box2D the rectangle is used.
  - Collision events: touching shape pairs are counted per object pair
    (`ScenePhysics::touching`; begins counted before ends in a step), so a body of several
    pieces reports one `collision` per start of touching; a body's entries are dropped when it
    is removed or its shapes are rebuilt.

---

## 9. Audio

- **Formats**: WAV, OGG Vorbis, MP3 via **`symphonia`** (pure Rust; features `wav`, `pcm`, `ogg`,
  `vorbis`, `mp3`, default features off). One crate for all three formats instead of `hound` +
  `lewton` (unmaintained since 2021) + `minimp3` (C, unmaintained).
- **Sounds vs music**: short sounds are decoded fully at load into `i16` PCM (half the memory of
  `f32`). Music is kept compressed in memory and decoded by the music worker thread into per-stream
  ring buffers about 0.5 s ahead, so the audio callback never decodes.
- **Mixer** (`murka-audio`): stereo `f32` at the device rate, linear resampling per voice, volume,
  pan, looping, buses (master / music / effects), a soft limiter on the master. Max 32 voices
  (configurable). `Mixer::render(&mut [f32])` is a pure, real-time-safe function, testable by
  rendering into a buffer.
- **Output backends** (in platform crates):
  - Android: **AAudio directly**, declared by hand in `murka-android/src/android/ffi.rs` (no
    `ndk` crate, §13.2; links `libaaudio`, API level 26), in `android/aaudio.rs`: float output,
    low-latency performance mode, shared mode, data callback calls `Mixer::render` (device
    channel counts other than 2 are converted). The error callback reopens the stream after
    `AAUDIO_ERROR_DISCONNECTED` (headphones unplugged, device change) from a separate thread, as
    AAudio requires. The stream stops on Activity pause and starts again on resume (a stream
    that cannot start is reopened).
  - Desktop: **`cpal`** (ALSA backend; works under PipeWire/PulseAudio through their ALSA plugins;
    needs the `alsa-lib` system package, normally installed on Arch).
  - Rejected: `cpal` on Android (its AAudio host needs a JNI context via `ndk-context` for device
    queries and adds an indirection we don't need; direct AAudio is a few hundred lines);
    OpenSL ES (deprecated); Oboe (C++, more build complexity than it saves at minSdk 26).
- **Who renders the mixer** (M11): `murka-core` makes the controller/mixer pair
  (`murka_audio::channel`) in `World::audio`. A host with a device takes the mixer
  (`Game::take_mixer`) and renders it from its callback; without one (tests, `--headless`,
  `--screenshot`, no sound device) the game renders it each frame into a scratch buffer (a
  null output), so sounds start, end and free their memory the same way. A device that cannot
  be opened is a warning, never an error. `Game::set_audio_paused` (Android pause) makes the
  mixer render silence without moving on. `game.paused` sends `Command::GamePaused`: every
  voice fades out and holds its position (voices started meanwhile hold from the start); a
  voice paused by `PauseGroup` stays paused when the game goes on.
- **Real-time safety** (M11): decoded sounds are `Arc`s sent in commands; a voice that ends
  sends its source back in an event, so memory is freed on the game thread. Streams: one
  `rtrb` ring buffer of 0.5 s per playing copy, filled by the `murka-music` worker thread
  (polls every 20 ms); looping restarts the decoder at the end. Volume changes, stop and pause
  ramp over 256 frames (no clicks); the limiter is linear up to 0.8 and bends smoothly towards 1.
  Gains are sanitized when a command arrives (NaN and negative = 0, at most `MAX_GAIN` = 16) and
  pan to -1..1, so the output is always finite. The command queue holds 1024 commands; a burst
  that does not fit waits in a game-thread backlog sent on the next frames, where stop / pause /
  resume and gain commands are merged (the last state wins, so a final `stop` is never lost) and
  at most 32 plays wait (later plays fail and are logged once per sound per frame).
- Audio focus, ducking and Bluetooth latency handling: android-expert, later.

---

## 10. Input

- **Model**: a stream of events plus a polled state snapshot, updated at the start of each frame.
  - Touch events: `Down`, `Move`, `Up`, `Cancel`, each with a **pointer id** (stable while the
    finger is down; Android's pointer id is used directly), position in viewport coordinates
    (after stretch) and, derived from it, world coordinates (through the camera), and pressure.
    Multitouch is native: each finger is its own pointer id. `Cancel` (e.g. the system takes over
    the gesture) cancels all active touches.
  - Key events: keyboard keys on desktop, hardware keys on Android, and **Back**. Back never
    closes a running game by itself: it runs the scripts' top-level `func back()` (the game quits
    with `game.exit` there); without a running game the player finishes at once.
  - Android `MotionEvent` batches: v1 uses the latest sample of each pointer per event; historical
    samples can be added later for drawing-style games.
- **Desktop emulation**: left mouse button acts as touch pointer 0 (down/move/up). Holding a
  modifier (Ctrl) adds a second pointer mirrored around the window center, to test pinch gestures.
  Mouse movement without a button produces no touch events.
- Script access: `input(event)` callback plus polling functions. Names and shapes of the event
  object and polling functions are **pending the user's examples**. Draft: `docs/engine-api.md`
  §6.8 (`touch.x`, `touch[i]`, `game.multitouch`) and §7 (`pressed`/`hold`/`released` handlers).
- Text input (soft keyboard) is not in v1.
- **Implemented (M8, `murka-core::input` + `script/hooks.rs`):**
  - Hosts push `RawInput` into `World::input` (`Game::touch` in surface pixels, top-left
    origin, y down; `Game::touch_at` in screen game coordinates for tests and
    `murka run --input`; `Game::key(name)`). Phase 1 of the frame (`InputState::process`)
    maps positions through `view::fit` (stretch mode) and the camera **of the last drawn
    frame** (`ViewMapping`, the inverse of the renderer's projection), keeps the fingers in
    down order (`touch[0]` = oldest still down), turns `Cancel` and lost `Up`s into `Up`s,
    and applies `game.multitouch = false` (a finger that goes down while another is down is
    ignored until it lifts). The queue is bounded (4096 events per frame).
  - Hit testing (`input::objects_under`) walks the tree like `build_draw_list` and tests each
    object's shape in its own rotated/scaled frame (rectangles with rounded corners, circles
    for `Circle` shapes without a texture; `alpha` does not matter; `fixed` objects in screen
    coordinates, others in world coordinates), topmost first (`fixed` above all, newer above
    older). The bindings take the first object that has a press handler.
  - A finger is **on** the object it pressed until it lifts or is no longer inside it (it
    slid off, or the object moved away): then `released` runs. A finger never presses a
    second object. `hold` runs once per fixed step for each object with a finger on it (also
    while paused). Scene switches let go of every object.
  - `input(event)` runs for every event (touch down/move/up and keys), the scene script
    first, then objects in tree order; there is no "handled" flag that stops it. A Back key
    also runs the top-level `func back()` of the scene script and imported files (on a fiber,
    after `input(event)`); `event.key` reads change nothing. Esc quits the desktop window.
  - Desktop: left mouse = finger 0, Ctrl at press adds finger 1 mirrored around the window
    center, touch screens pass their fingers (ids from 16), Backspace = Back, arrows/space/
    enter/letters/digits are keys (presses only, no repeats, no key-up events in v1).
  - **Scroll capture (M15.1 part D, `murka-core::scroll::ScrollSystem`):** a finger that goes
    down inside a `Scroll` presses the member under it as usual (hit tests of members are cut
    to the area) and is also noted by the scroll. Moved past the `deadzone`, the scroll takes
    the finger: the hooks drop it from the pressed object (`released` with
    `event.scrolled = true`, no more `hold`) and the scroll follows it until it lifts (then
    fling). `World::step_scrolls` (before the camera update in the frame) syncs membership,
    the range and the fling. Scene switches drop scroll fingers.
  - **Joystick capture (M15.1 part E, `murka-core::joystick`):** a finger that goes down with
    a free `Joystick` as the topmost object under it (its upright touch area) is taken by that
    joystick until it lifts (`JoystickData::pointer`; `World::joysticks` lists the holding
    ones). The hooks press the joystick (if it has handlers) and nothing else; slide-off does
    not release it (`check_slide_off` skips the finger). A held joystick is skipped by the hit
    test of further fingers, so they reach what is below; one finger per joystick, so several
    joysticks work at once. Down/move/up recompute the joystick's values at once
    (`World::joystick_finger_*`), and after the frame's events `World::update_joysticks`
    recomputes them for the fingers' current world positions (the camera may have moved) and
    lets go of hidden, destroyed or removed joysticks. The values are ready before
    `physicsUpdate`/`update`; a new scene clears the list (its joysticks are new nodes).
  - Android: `GameView.onTouchEvent` sends the action's pointer for DOWN/POINTER_DOWN and
    UP/POINTER_UP, every pointer's latest sample for MOVE (no historical samples), CANCEL;
    copied on the UI thread, sent to `NativeBridge.touch` on the GL thread with
    `queueEvent`. Keys go to `NativeBridge.key` (key codes mapped to names in Rust).

---

## 11. Files: VFS, resources, projects

### 11.1 Virtual file system

```rust
// murka-core (sketch)
pub trait Vfs {
    fn read(&self, path: &ResPath) -> io::Result<Vec<u8>>;
    fn exists(&self, path: &ResPath) -> bool;
    fn list(&self, dir: &ResPath) -> io::Result<Vec<DirEntry>>;
}
```

- `ResPath` is a normalized project-relative path (`/` separators, no leading `/`, cannot escape
  the root, case-sensitive everywhere).
- `DirVfs` (in `murka-core`, uses `std::fs`): desktop, and editor-run games on Android (projects are
  plain directories in app storage).
- `ApkAssetVfs` (in `murka-android`, `AAssetManager` through hand-declared NDK functions):
  exported games, rooted at `assets/game/` inside the APK, with the file index
  `assets/game.index` (§13.5). **Implemented (M7).**
- The VFS is read-only. Writing (saves) goes through the save store with a real directory.
- **Implemented (M5 part A):** `ResPath::new` normalizes (`.`, `..`, empty parts) and rejects
  absolute paths, backslashes, control characters and `..` above the root. `DirVfs` canonicalizes
  every access and refuses (and hides from `list`) paths whose real location is outside the
  canonical root, so symlinks cannot leak files. `list` is sorted. `MemoryVfs` serves tests and
  unsaved editor files.

### 11.2 Resource manager

Path-keyed cache with reference-counted handles: textures, fonts, sounds, music, scene descriptions,
script modules. Loading is synchronous in v1 (on the game thread, at scene load or on demand);
async loading and loading screens come later. Unused resources are released on scene change.
Image formats in v1: PNG and JPEG (WebP later).

### 11.3 Project folder

```
MyGame/
  project.mproj        manifest (required, at the root); format in docs/mscn.md §8.1
  main.mscn            main scene (the manifest's scenes may point anywhere)
  scenes/  scripts/  sprites/  sounds/  fonts/      conventions only, any layout works
  .murka/              editor-private (reserved; tolerated, never packed or exported)
  export/              APKs made by `murka export` (§14.1); never packed into a game
```

Besides hidden files and folders, the packer leaves out the top-level `export/` folder and
signing keys (`*.jks`, `*.keystore`, `*.p12`, `*.pfx`, `*.pem`, `*.key`, any depth, case-insensitive), so neither earlier APKs nor a key put
into the game folder by mistake ever ship inside an APK.

The manifest holds: name, package id, version name/code, engine version, main scene, extension for
new scripts (`.murka` or `.mpl`), icon, display (design size, stretch mode, orientation), physics
settings, rendering defaults, and an optional export-exclude list. Paths in it use `res("...")`.

The **new-project dialog** asks for: name, script extension (`.murka` / `.mpl`), **orientation**
(landscape, portrait or auto), and **storage location** (section 11.4). The orientation sets the
defaults: portrait → design size 720×1280, landscape → 1280×720, auto → 720×1280 (turned with
the phone at run time, section 13.1); stretch mode `expand` in all cases. All three values can be
changed later in the project settings.

### 11.4 Project storage on Android (two backends)

The user chooses per project, when creating or importing it (§20 D11):

| Backend | Location | Pros | Cons |
|---------|----------|------|------|
| **Internal** | `filesDir/projects/<project id>/` (plain `java.io.File` / `std::fs`) | Fast, simple, private, always available | Invisible to other apps and to a PC; removed when the editor is uninstalled |
| **Shared folder** | A folder the user picks with the system picker (`ACTION_OPEN_DOCUMENT_TREE`, Storage Access Framework), with a persisted URI permission | Visible in file managers, editable with other apps, survives uninstall, can be synced to a PC | Slow per-file access, provider quirks (below) |

Design:

- The editor (Kotlin) owns a **`ProjectStorage` interface** with two implementations,
  `InternalProjectStorage` and `SafProjectStorage`: list a directory, read, write, create, delete,
  rename, last-modified/size. All editor features (file browser, code editor, scene editor, asset
  import) use only this interface. A **project registry** (in the editor's private storage) records
  each project's id, display name, backend and location (path or tree URI).
- **Rust never accesses SAF.** Everything in Rust works on real directories (`DirVfs`, `std::fs`).
  - Internal projects: Rust reads the project directory directly.
  - Shared-folder projects: before a run (and before `checkScripts`), the editor **syncs** the
    project into an internal **run mirror** `filesDir/mirror/<project id>/`, copying only files whose
    size or last-modified time changed and deleting files that disappeared. The game process and the
    editor JNI functions then use the mirror like an internal project. One full scan uses one
    `DocumentsContract` child query per directory, so an unchanged project syncs quickly.
  - Rejected: a Rust `Vfs` that calls back into Kotlin/ContentResolver for each file (one JNI + IPC
    round trip per read, on the GL thread, plus SAF permission handling inside the `:game` process).
  - Rejected: opening file descriptors per file and passing them to Rust (same per-file IPC cost,
    and directory listing still needs SAF).
- **Import / export as `.zip` exist for both backends.** Export writes the project (without
  `.murka/`) to a zip the user saves with `ACTION_CREATE_DOCUMENT`; import reads a zip
  (`ACTION_OPEN_DOCUMENT`) and asks which backend to unpack into. Importing an existing shared
  folder ("open folder as project") is the same as creating a shared-folder project on a folder that
  already has a `project.mproj`.
- Editor-private data for shared-folder projects (caches, run mirror, editor state) stays in
  internal storage, not in the user's folder. `.murka/` in a shared folder is tolerated and excluded
  from export.
- **Implemented (M13.2):** editor-private data of **every** project lives in the editor's
  `filesDir`, keyed by project id: `autosave/<id>/` (autosave snapshots and the time of the last
  manual save, `editor-ui.md` "Saving"), `mirror/<id>/` (run mirror, folder projects only),
  `runs/<id>/run.log` (the log of the last editor run, §13.1) and `run-saves/<id>/` (§12).
  Deleting a project deletes them. `RunMirror.sync` compares size and last-modified time per
  file, skips hidden entries and `export/`, and the editor writes each saved file into the
  mirror directly; it re-syncs before every run, after file operations and when the editor
  comes back to the front.

SAF pitfalls the implementation must handle (android-expert to verify and extend):

1. **Per-call cost**: every SAF operation is an IPC to the documents provider (often milliseconds).
   `DocumentFile.findFile()` / `listFiles()` are especially slow (O(n) queries per lookup, O(n²) for
   a tree walk). Use `DocumentsContract.buildChildDocumentsUriUsingTree` queries with a minimal
   projection, cache document ids per path, and batch work off the main thread.
2. **MIME types and extensions**: creating a file with MIME `text/plain` can make a provider append
   `.txt` (`player.murka.txt`). Create files with `application/octet-stream` (or a type that matches
   the extension) and verify the resulting display name.
3. **Name conflicts**: providers may silently rename (`enemy (1).png`) instead of failing. Check the
   returned name.
4. **Truncation**: write with mode `"wt"`, not `"w"`; on some Android versions `"w"` does not
   truncate and leaves stale bytes at the end of a shorter file.
5. **No atomic rename** on many providers: write `.mscn`/scripts directly with `"wt"` (keep the
   previous content in memory for undo), and never rely on rename-over for shared-folder projects.
   Saves (§12) are unaffected because they are always internal.
6. **Case-insensitive file systems** (SD cards, FAT/exFAT): MurkaEngine paths are case-sensitive, so
   the editor warns about names that differ only in case.
7. **Restricted locations**: on Android 11+ the picker does not allow the root of shared storage,
   `Download/` itself, or `Android/data`; the user must pick or create a subfolder.
8. **Permissions can disappear**: the user may revoke access, delete the folder or remove the SD
   card. The project list must show such projects as unavailable instead of crashing. The number of
   persisted URI permissions is limited (128 before Android 11, 512 after), so the registry releases
   permissions of removed projects.
9. **No change notifications**: files edited by other apps are detected by rescanning when the
   editor resumes and before each run (the sync above already does this).
10. **Last-modified times** are unreliable on some providers; the sync compares size and time, and
    the editor offers a "full resync" action that copies everything.

`MANAGE_EXTERNAL_STORAGE` ("all files access") is not used: Google Play restricts it to specific app
categories, and SAF covers the need.

---

## 12. Save data

- `SaveStore` (in `murka-core`): an in-memory map of key → data value (`nil`, bool, int, float,
  string, list, map; no objects/functions/resources — checked on save), loaded lazily from
  `<save_dir>/<slot>.msav` (format: `docs/mscn.md` §8.2).
- Writes are **atomic**: write a temporary file, `fsync`, rename. The store flushes on explicit
  request, on Activity pause, and on game exit.
- Save directories:
  - exported game: the game app's own `filesDir/saves/`;
  - editor run: `filesDir/run-saves/<project id>/` of the editor app, so test runs don't mix with
    other projects (a "clear saves" button in the editor);
  - desktop: `$XDG_DATA_HOME/murkaengine/saves/<package>/` (default `~/.local/share/...`), or
    `--save-dir` (implemented in M12 for window runs; `--headless`/`--screenshot` keep saves in
    memory unless `--save-dir`). A package that is not plain ASCII (`игра`, `a/b`) gets the
    folder `<its safe characters>-<FNV-1a hash of the full name>`, so such games never share
    saves and the folder stays inside `saves/`.
  - a damaged `save.msav` is renamed to `save.msav.broken-<n>` before the first new write (the
    warning in the log names that file); a run that only reads leaves it as it is.
- Script API names: draft in `docs/engine-api.md` §14 (`save.data`, `load.data`, `save.delete`,
  `save.all`). Writes requested by scripts are flushed at the end of the frame.

---

## 13. Android integration

The android-expert owns the details of this section; this is the architectural frame.

### 13.1 Modules and processes

- `player-core` (Android library): `PlayerActivity` (fullscreen, immersive, edge-to-edge,
  `configChanges` set so rotation/keyboard changes don't recreate it), `GLSurfaceView` glue
  (`GameView`) and the Kotlin JNI bridge (`NativeBridge`). It also builds `libmurka.so` (task
  `cargoNdk<Variant>`, §15). It uses **no AndroidX** library, only platform APIs, so nothing adds
  content providers or other package-derived components to the template.
- `player` (application): the **player template** — `player-core` + `libmurka.so` for both ABIs +
  manifest + a packed game in `assets/game/` (task `packGame<Variant>`; default
  `engine/examples/hello`, another with `-Pmurka.game=<dir>`). For M15 it is copied into the
  editor's assets as `player-template.apk` by a Gradle task; export replaces the game.
- `editor` (application): Compose + Material 3 (dynamic color). Declares `PlayerActivity` from
  `player-core` with `android:process=":game"`, so a running game is isolated: a crash, `abort`
  from a Box2D assert, a leak or a stuck script never takes the editor down, and every run starts
  with a fresh process. The editor passes the project path, start scene and debug flags in the
  Intent; logs and errors come back over a bound-service `Messenger` (or similar; android-expert
  decides).
  **Implemented (M13.2):** the editor starts `PlayerActivity` (same task) with the extras
  `EDITOR_RUN`, `PROJECT_DIR` (the project folder or its run mirror), `SAVE_DIR`
  (`run-saves/<id>/`), `LOG_FILE` and `ORIENTATION`. Logs and the stop error come back through
  a **file** instead of a `Messenger`: the `:game` process writes the run log
  (`murka-android/src/run_log.rs`: one record per line, `start`, `out` for `print` output,
  `log` for engine messages, `error` with the structured stop error as JSON, `end`), written
  through at once so a crash keeps everything up to it, capped at 4 MB. The editor reads it
  when it comes back to the front (`RunLog.kt`); no live connection between the processes is
  needed, and the console keeps the last run across restarts. A script error shows the error
  screen of §6.4 (plain Views, player-core has no AndroidX): message, `file, line`, hints,
  trace, "Back to editor". When an editor-run activity finishes, its process ends
  (`Process.killProcess` after `onDestroy`), so the next run starts fresh.
- Both apps ship the same `libmurka.so`. Manifest: `minSdk 26`, ABIs `arm64-v8a` and
  `armeabi-v7a`, `<uses-feature android:glEsVersion="0x00030000" android:required="true"/>`.

Identifiers (§20 D12):

| Module | `applicationId` | Kotlin `namespace` (proposal) |
|--------|-----------------|-------------------------------|
| `editor` | **`com.kbs.murkaengine`** | `com.kbs.murkaengine.editor` |
| `player` (template) | **`com.kbs.murkaengine.player`** (placeholder; export replaces it with the game's package name) | `com.kbs.murkaengine.player.app` |
| `player-core` (library) | — | `com.kbs.murkaengine.player.core` |

Because export changes the package name but not the Kotlin class names, the template manifest must
name every component with its **fully qualified class name** (never the relative `.PlayerActivity`
form, which resolves against the package), and any `${applicationId}`-based values in the template
(content provider authorities such as `androidx.startup`'s, permissions, file provider authorities)
must be rewritten by export, or two exported games would conflict on install. **Confirmed (M7):**
the template has no content providers, permissions or `${applicationId}` values at all (no
AndroidX; check the merged manifest when adding a dependency).

**Implemented (M7), template manifest** (`android/player/src/main/AndroidManifest.xml`):
`targetSdk 36` (Google Play requires API 36 for new apps and updates since 2026-08-31),
`compileSdk 36`, `minSdk 26`; `android:appCategory="game"` (Android 16 ignores orientation and
resizability restrictions of apps targeting API 36 on screens of sw600dp and more, **except
games**); `android:enableOnBackInvokedCallback="true"`; the activity locked to
`sensorLandscape`/`sensorPortrait` from `project.mproj`, or `fullUser` for `display.orientation =
"auto"` (M15.1: all four sides, but the phone's rotation lock is respected)
(`manifestPlaceholders`, so export patches one attribute), `launchMode="singleTask"`,
`configChanges` covering orientation, screen size and layout, smallest width, density, keyboard,
navigation, UI mode, font scale, locale and layout direction.

**Auto orientation (M15.1 part F).** Turning the phone does not recreate the activity (rotation is
in `configChanges`) and the GL context stays: `GLSurfaceView` only calls `onSurfaceChanged` with
the new size. The engine takes the orientation from the surface (wider than tall = landscape) and
turns the design size with it (720×1280 ↔ 1280×720, `DisplaySettings::design_size`), so
`screen.width/height/orientation`, touch mapping and the renderer's fit follow; there is no script
callback (`docs/engine-api.md` §6.9, §22.15). Editor runs pass `ORIENTATION = "auto"` and the
activity requests `SCREEN_ORIENTATION_FULL_USER` before the first frame; JNI `orientation(h)`
returns 0 portrait, 1 landscape, 2 auto. On the desktop the `murka run` window is resizable and
behaves the same way. Native libraries are stored uncompressed and 16 KB-aligned
(`useLegacyPackaging = false`), so the system loads them in place.

### 13.2 JNI boundary

- Crate: **`jni-sys` 0.4** (raw `jni.h` definitions; changed in M7 from the planned `jni` 0.22:
  the boundary is a dozen static natives with primitive arguments, so a thin hand-written layer
  in `murka-android/src/android/jni.rs` is simpler than `jni`'s lifetimes and pulls in less).
  Native methods are registered in `JNI_OnLoad` with `RegisterNatives` rather than relying on
  `Java_...` symbol names, so renaming Kotlin classes (or package changes in exported games)
  never breaks linking. The class is `com.kbs.murkaengine.player.core.NativeBridge` (a Kotlin
  `object` with `@JvmStatic external` functions; `consumer-rules.pro` keeps it from R8).
- The NDK functions (`AAssetManager_*`, `AAsset_*`, `__android_log_write`) are declared by hand
  in `android/ffi.rs` (no `ndk`/`ndk-sys`); AAudio (M11) adds its declarations there too.
- **Implemented player functions (M7)**, all static, handle = `jlong` holding a boxed player:
  `create(AssetManager, saveDir, device: String[4], ramMb: Long, dpi: Float, editorRun) -> Long`
  (throws on a broken package), `orientation(h) -> Int`, `fpsLimit(h) -> Int`,
  `surfaceCreated(h)`, `surfaceChanged(h, w, h)`, `surfaceDestroyed(h)`,
  `drawFrame(h) -> Int` (0 running, 1 `game.exit`, 2 stopped by an error), `pause(h)`,
  `resume(h)`, `back(h) -> Boolean`, `destroy(h)`. All are
  called on the GL thread, `create` included (in the first `onSurfaceCreated`); the UI thread
  uses `queueEvent`. **M8:** `touch(h, phase, pointerId, x, y)` (phase 0 down, 1 move, 2 up,
  3 cancel; view pixels), `key(h, keyCode)` (Android key codes; Rust maps digits, letters,
  D-pad, space and enter to names, others are ignored), and `back(h)` now queues a `"back"`
  key for the next frame (which runs `func back()`) and returns `true` while a game runs
  (the system must not finish the activity; the game quits only through `game.exit`), `false` without a running game (not started, or
  stopped by an error), and the activity finishes at once. Safe-area insets are not passed
  to the engine: `engine-api.md` has no API for them yet (the game draws over the cutout).
- The platform-independent part (`murka-android/src/host.rs`: start on the first surface size,
  pause/resume, error stop, `game.fpsLimit` pacing, log collection) is unit-tested on the
  desktop; `cfg(target_os = "android")` guards only the JNI/NDK layer.
- Upcalls (Rust → Kotlin) are few: request finish, set keep-screen-on, log line to the editor,
  report an error. The Kotlin side marshals them to the UI thread. M7 has none: `drawFrame`'s
  result asks for finish, `fpsLimit` is polled after each frame, the screen is always kept on.
- Editor functions (`projectDir` is always a real directory: the project itself for internal
  projects, the run mirror for shared-folder projects, see 11.4):
  `checkScripts(projectDir) -> diagnostics JSON`, `parseScene(text) -> JSON`,
  `writeScene(json) -> text`, `classRegistry() -> JSON`, `tokenize(source) -> JSON` (for syntax
  highlighting later). JSON is produced by a small hand-written writer in `murka-core` (no serde).
- **Implemented (M13.2):** `checkProject(projectDir, paths: String[], texts: String[]): String`
  (the `checkScripts` above, with the editor's unsaved texts laid over the files through
  `murka-core`'s `OverlayVfs`; the answer is `CheckReport::to_json`: counts and a list of
  `{file, line, col, len, severity, message, hints, notes}`, columns in code points, `len` -1 =
  to the end of the line; `murka-core/src/json.rs` writes it), `createFromDir(assets,
  projectDir, saveDir, logFile, device, ramMb, dpi, editorRun): Long` (a player over a
  `DirVfs`; the `AssetManager` still gives the default font) and `errorReport(h): String` (the
  error that stopped the game as JSON, `murka-android/src/error_report.rs`, which reads the
  first error back from the engine's rendered text). Java strings are returned with
  `NewString` (UTF-16), never `NewStringUTF`. Syntax highlighting is done in Kotlin (a
  per-line tokenizer for the code editor) instead of `tokenize` over JNI: it runs for each
  changed line while typing, where a JNI round trip per line would cost more than the lexing.
  The planned `parseScene`/`writeScene`/`classRegistry` are **replaced** by the M14 design
  (`docs/scene-editor.md` §5.3): the scene editor writes the scene script, not `.mscn`
  (`sceneEdit`, `sceneUses` on any thread; `preview*` functions on the preview's GL thread).
- **Implemented (M14.1, `docs/collision-editor.md` §7):** `collisionRead(projectDir, text)`,
  `collisionWrite(projectDir, model)` (the model is `.mcol` text), `collisionAnalyze(model)`,
  `collisionTraceOpen(projectDir, picture): Long` (a boxed trace handle; throws with the reason
  instead of returning 0 silently), `collisionTrace(h, detail)`, `collisionTraceClose(h)`; all
  stateless or handle-based and callable on any thread, serialized by `EngineBridge`'s
  `collisionLock`. `create`/`createFromDir` gained a last `physicsDebug: Boolean` (intent extra
  `PlayerActivity.EXTRA_PHYSICS_DEBUG`, "Run with collision outlines"; honored in editor runs
  only).
- Every JNI entry point wraps its body in `catch_unwind` and converts panics into a Java
  `RuntimeException`. Release builds keep `panic = "unwind"` for this reason.
- No global mutable state in Rust except the panic hook (logs panics to logcat, set in
  `JNI_OnLoad`) and the `dlopen` handles of the GL libraries; everything else lives in the
  player behind the handle.
- **Logcat:** script `print` output under the tag `MurkaGame` (info), engine messages under
  `Murka` (errors, warnings, GL context and start notes); long lines are split at 4000 bytes.

### 13.3 Lifecycle

| Event | Action |
|-------|--------|
| `onPause` | `queueEvent(pause)`: stop AAudio stream, flush saves, stop game time; then `GLSurfaceView.onPause()` |
| `onResume` | `GLSurfaceView.onResume()`; `queueEvent(resume)`: restart audio, reset the frame timer (no huge `dt`) |
| `onSurfaceCreated` | first time: `create` (then the orientation is applied with `setRequestedOrientation`); every time: new GL context → renderer rebuild (section 7.5) |
| `onSurfaceChanged` | resize: recompute stretch and viewport; the first call starts the game (scripts see the real `screen.width/height`) |
| `surfaceDestroyed` | `queueEvent(surfaceDestroyed)` before `GLSurfaceView` releases the EGL surface (the context is kept when the driver allows) |
| `onDrawFrame` | sleep if `game.fpsLimit` says the frame is not due; update + draw; result 1 → `finish()`, 2 → `RENDERMODE_WHEN_DIRTY`; on Android 11+ `Surface.setFrameRate(fpsLimit)` hints the display mode (a 120 Hz panel may drop to 60 Hz) |
| Back | Android 13+: `OnBackInvokedCallback` (required: with targetSdk 36 on Android 16, `onBackPressed` and `KEYCODE_BACK` are not delivered); older: `onBackPressed`. `back` gives it to the running game (`input(event)` with `event.key == "back"`, then the script's `func back()`) and returns true so the activity stays; the game closes only when `back()` calls `game.exit` (the next `drawFrame` returns 1 and the activity finishes); without a running game (not started, or stopped by an error) `finish()` at once; Home and recents always work |
| `onDestroy` | `queueEvent(destroy)` and wait for it (2 s at most), so saves are on disk; GL objects are not deleted (no current context is guaranteed; they die with the context); for editor runs the `:game` process may exit afterwards |
| process death in background | game restarts from the main scene next time; saves are on disk |

Window (M7): `FLAG_KEEP_SCREEN_ON`; immersive (`WindowInsetsController.hide(systemBars())` with
`BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE` on Android 11+, `SYSTEM_UI_FLAG_IMMERSIVE_STICKY` and
friends before, re-applied on focus); edge-to-edge and into display cutouts
(`LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS` on 11+, `SHORT_EDGES` on 9–10). The game is drawn over
the whole surface; safe-area insets for scripts are not passed yet (M8 skipped them: no
script API asks for them; open question in `engine-api.md` §22.3).
`screen.dpi` = the mean of `DisplayMetrics.xdpi/ydpi` (physical), or `densityDpi` when those are
implausible (outside half to twice the bucket). `device.*`/`hardware.*` come from `Build`
(`SOC_MODEL` on 12+, `HARDWARE` before) and `ActivityManager.MemoryInfo.totalMem`; `hardware.gpu`
from `GL_RENDERER` when the context exists. If the package cannot be opened (no index, broken
manifest) the activity shows the error as text instead of the game.

### 13.4 Game export (high level)

1. Copy `player-template.apk` from the editor's assets.
2. Add the game under `assets/game/` (scripts **as source** in v1, §20 D17; scenes; assets; not
   `.murka/`), the default font if the game uses it, plus third-party license notices (required by
   the MIT/Apache/MPL/OFL components inside the runtime). For shared-folder projects the files come
   from the synced run mirror.
3. Patch the binary `AndroidManifest.xml`: package name (the placeholder
   `com.kbs.murkaengine.player` becomes the game's package chosen by the user), version, label,
   orientation, and any package-derived values (see 13.1); replace the icon.
4. Align: 4-byte alignment for stored entries and **16 KB alignment for uncompressed `.so` files**
   (Android 15+ 16 KB page size devices; also link arm64 libraries with
   `-Wl,-z,max-page-size=16384`, which NDK r27 does not do by default).
5. Sign with **APK Signature Scheme v2 + v3** using the user's keystore (created and stored by the
   editor). Candidate library: Google's `apksig` (Java, Apache-2.0).

The Game Exception in `LICENSE-ADDITIONAL-TERMS.md` covers the embedded runtime.

**M15 design: `docs/export.md`** (architect, 2026-12-05; user questions 70–73 open). Changes to
the steps above: the packaging, manifest patch, alignment, signing and keystore code is a new
platform-independent crate **`murka-export`** (used by `murka-cli` and over JNI by the editor;
no `apksig`, Gradle or SDK tools at export time); the template is a `template` build type
**without native libraries**, which export takes from the editor's own APK; the icon becomes
replaceable PNG layers; keys are PKCS#12 or JKS read in Rust (Android cannot read JKS).

**Built (M15 E1–E8).** The editor runs the same `murka-export` code through seven JNI functions
(`exportCreate/Run/Progress/Cancel/Close`, `keystoreInspect/Create`; request = flat value-syntax
`mexport 1` file, answers = JSON). The template APK (`:player:assembleTemplate`, about 270 KB) is
an editor asset copied to `cacheDir/template/`; `libmurka.so` for each ABI is read from the
editor's own installed APK, so **the template and the editor must be built from the same
source**. `ExportRunner` (app scope) saves, checks scripts, prepares the key (default key
`noBackupFilesDir/keys/default.p12`, own keys listed in `keys.json` there, passwords in memory
only), exports into `cacheDir/export/<project id>/`, and the result sheet saves the APK via
`ACTION_CREATE_DOCUMENT` or shares it through the editor's `FileProvider` (`com.kbs.murkaengine.files`). The
editor does not install games: with `REQUEST_INSTALL_PACKAGES` Google Play Protect blocks it as
harmful (`docs/export.md` §13.4). Project `.zip`
export/import is Kotlin (`export/ProjectZip.kt`). Details and deviations: `docs/export.md`
§21.1.

**Built (M15 E9): app bundles for Google Play.** `murka-export::build_aab` makes a `.aab` from
the **AAB kit** `player-aab-kit.zip` (`:player:aabKit`: the template's unsigned bundle from
`bundleTemplate`, about 285 KB; protobuf manifest, `resources.pb`, `res/`, dex, engine assets,
`BundleConfig.pb` with 16 KB native alignment and the no-compress globs), shipped next to the
template as the editor asset `player/player-aab-kit.zip`. Export patches the protobuf manifest
(`aab/proto_xml.rs`, a small wire-format reader/writer, no `prost`), replaces the icon layers,
adds `base/lib/<abi>/libmurka.so` (from the editor APK, like APK export), the game under
`base/assets/game/` with `game.index`, and writes `base/assets.pb` and `base/native.pb`; it signs
with a **JAR (v1) signature** (`aab/jar_sign.rs`: `META-INF/MANIFEST.MF`, `CERT.SF`,
`CERT.RSA` = PKCS#7 SignedData, SHA-256, RSA), the format `jarsigner` makes and Google Play
expects for an upload key. The JNI request takes `format = "aab"` (the kit is then `template`);
the editor's "Build AAB" uses the same dialog and a result sheet with Save to… / Share only.
Details: `docs/export.md` §21.2.

---

### 13.5 The packed game in the APK

`AAssetDir` lists only the files of one folder, never subfolders, so the packer (the Gradle task
`packGame<Variant>` now, export in M15) writes **`assets/game.index`** next to `assets/game/`:
the line `murka-index 1` (the export adds ` lang=ru` or ` lang=uk`: the editor's language at
export time, which the player passes to `murka_i18n::set_lang` before the game compiles;
`docs/m15.1.md` §10.2, answer 99c), then one file per line, relative to `game/`, `/` separators,
sorted.
`ApkAssetVfs` answers `exists`/`list` from the index and reads files with `AAssetManager_open`;
a file that is not in the index does not exist for the game. Hidden files and folders
(`.murka/`) are not packed. The player's `aapt` ignore pattern drops the default `<dir>_*` rule,
so folders starting with `_` are packed too.

## 14. Desktop runner (`murka-cli`)

```
murka run <game_dir> [--size WxH] [--gles] [--debug-physics] [--save-dir DIR]
                     [--headless --frames N --fixed-dt S] [--continue-on-error]
                     [--no-timeout] [--simulate-context-loss FRAME]
murka check <game_dir>        compile all scripts and parse all scenes, print diagnostics
murka script [--no-timeout] [--root <dir>] <file.murka>
                              run a MurkaPL file (and the modules it imports) with only
                              the core library (script timeout 5 s unless --no-timeout;
                              project root: the file's folder unless --root); the file's
                              top level runs on a fiber and wait(seconds) sleeps
```

- `run` opens a winit window sized to the design resolution (scaled to fit the monitor), creates a
  GL 3.3 core context (or GL ES 3.0 with `--gles`), cpal audio, and drives `murka-runtime::Player`
  exactly like Android does.
- `--headless` runs without window, GL or audio device (a null renderer and a null audio output),
  for a fixed number of frames with a fixed `dt`, and can dump the final `DrawList` and the log.
  Used by integration tests.
- Exit code is non-zero on script errors in `check` and in `--headless` runs.
- **Implemented (M5):** `murka run --headless [--frames N] [--dt S] [--snapshot] [--no-timeout]
  [--continue-on-error] [--save-dir DIR] <dir>` (`--fixed-dt` is accepted as another name
  for `--dt`; default 60 frames of 1/60 s; `--dt` must be more than 0, and a frame longer
  than 0.1 s counts as 0.1 s like in the engine's frame loop; `murka run --help` prints the
  usage; saves in memory unless `--save-dir`) and
  `murka check <dir>` (manifest, every `.mscn` parsed and instantiated, every script
  compiled with the engine's names and ranges; diagnostics on stderr with `file:line:col`,
  a summary on stdout). Since M9 `check` also rejects a string literal path of
  `load.texture("...")` / `load.font("...")` that is not a project file
  (`HostInfo::literal_args`), with the run-time message and hints. (`murka run` without `--headless` opens a window since M6, below.)
- **Implemented (M6):** `murka run [--gles] [--size WxH] [--no-vsync] [--frames N] <dir>` opens a
  window (title = project name, design size scaled down to 90% of the monitor unless `--size`,
  resizable; stretch mode per manifest), vsync on, `game.fpsLimit` paced with
  `ControlFlow::WaitUntil`; Esc, closing the window or `game.exit` quit (saves are flushed).
  Script errors go to stderr; the game stops, the last frame stays visible and the title says
  so (exit code 1 after closing). `murka run --screenshot OUT.png [--frames N] [--dt S]
  [--gles] [--size WxH] <dir>` runs N frames (default 60) of a fixed `dt` **offscreen** and
  writes the last frame as an RGBA PNG: an EGL **device** display (`EGL_EXT_platform_device`,
  tried device by device), a surfaceless context of the requested API and an RGBA8
  framebuffer object, so it needs no window or display server (Mesa offers its software
  renderer as a device too). Exit code **3** means "no OpenGL available"; the renderer pixel
  tests (`murka-cli/tests/render_pixels.rs`) skip on it.
- **Implemented (M10):** `--debug-physics` for every `run` (window, `--headless`
  `--snapshot`, `--screenshot`): the outlines of the physics bodies over the game; F2 shows
  or hides them in the window.
- **Implemented (M8):** `--input FILE` for every `run` (window, `--headless`,
  `--screenshot`): one action per line, `<frame> down|move|up|tap X Y [FINGER]`,
  `<frame> cancel`, `<frame> key NAME` (`#` comments; frames count from 1 and the actions
  of frame N are given right before it runs; X, Y in screen game coordinates, so a file
  works with any `--size`; `tap` = down in that frame, up in the next). The window's mouse,
  touch and keyboard mapping is in section 10.
- Argument parsing is hand-written (a handful of flags; no `clap`).

### 14.1 `murka export`, `murka keygen`, `murka apk-check`, `murka aab-check` (M15)

Since M15 the desktop export is built on the `murka-export` crate, the same code the editor
uses on the phone (`docs/export.md` §12): no JDK, `zipalign`, `apksigner` or `keytool` is
needed. Gradle is only needed once, to build the player template, when none is given or found.

```
murka export [--aab] [--package ID] [--keystore FILE [--alias NAME]]
             [--abi arm64-v8a|armeabi-v7a|both] [--template APK|KIT] [--libs APK|DIR]
             [--out FILE] <game_dir>
murka keygen [--alias NAME] [--name TEXT] <file.p12>
murka apk-check [--template] <file.apk>
murka aab-check [--kit] <file.aab>
```

- **First the checks of `murka check`**; errors stop the export. Then `project.mproj` (name,
  version, versionCode, orientation) and the package name (`package`, or `--package`, which
  wins): a legal `applicationId`, not MurkaEngine's own; errors show an example
  (`com.yourname.catgame`); `com.example.*`, capitals and Java keywords give warnings.
- **Template:** `--template`, else `android/player/build/outputs/apk/template/
  player-template-unsigned.apk` (`MURKA_ANDROID_DIR` overrides `android/`; default: the source
  checkout the binary was built from), else `./gradlew :player:assembleTemplate` is run once
  (missing JDK 17+, SDK platform 36 or build tools 36.0.0 are reported together with their
  install commands; Gradle's environment has the password variables removed).
- **Engine libraries:** `--libs` (an APK with `lib/<abi>/libmurka.so`, like the editor's, or a
  folder with `<abi>/libmurka.so`), else player-core's cargo-ndk output
  `android/player-core/build/rust/release/`, else `.../debug/` with a warning, else an error with
  the `cargo ndk` command. `--abi` chooses what ships (default both).
- **Key:** without `--keystore` the default test key: `~/.android/debug.keystore` (password
  `android`) if the SDK made one, else `$XDG_DATA_HOME/murka/debug-key.p12` (made once,
  alias `androiddebugkey`, mode 0600). With `--keystore` (PKCS#12 or JKS): passwords are asked
  on the terminal without echo, or read from `MURKA_KEYSTORE_PASSWORD` / `MURKA_KEY_PASSWORD`;
  they stay in wiped memory and are never written to disk, a command line or a log. The key is
  opened before packing, so a wrong password or alias fails fast; a JKS key with its own
  password asks for it. A keystore inside the game folder gives a warning (key files are never
  packed).
- **Output:** `--out`, or `<game_dir>/export/<name>-<version>[-debug].apk` (`-debug` with the
  test key; letters of any script stay, `Котик_и_рыбки-1.0.0-debug.apk`). The file is written
  as `<output>.part` and renamed when signed. stdout gets the APK path; stderr a summary (size,
  package, version, template, library sources, signer SHA-256, `adb install -r` hint).
- **`keygen`** makes a PKCS#12 file in Rust (RSA 2048, SHA-256 self-signed certificate valid
  10000 days, `CN=` from `--name`, alias `game` by default; PBES2/AES-256 + HMAC-SHA256 MAC):
  password twice or `MURKA_KEYSTORE_PASSWORD`, at least 6 characters; never overwrites or
  follows a link (`create_new`), mode 0600, then a "keep it safe" warning with the SHA-256.
  `.gitignore` ignores `*.jks`, `*.keystore`, `*.p12` and `export/`.
- **`apk-check`** prints package, version, label, min SDK, orientation, ABIs and entries,
  checks the alignment of every entry and the v2 + v3 signatures (`verify_apk`) and the
  `game.index`; `--template` instead checks a template (unsigned, no libraries or game, icon
  layers and `classes.dex`/`resources.arsc` present, the manifest patchable). Exit code 1 on any
  problem.
- **`--aab`** (E9) makes an Android App Bundle for Google Play instead, with the same flags:
  `--template` is then the AAB kit (default `android/player/build/outputs/aab-kit/
  player-aab-kit.zip`, else `./gradlew :player:aabKit` once), the output
  `<name>-<version>[-debug].aab`, JAR-signed (SHA-256) with the key. The summary says to upload
  it in the Play Console; a bundle signed with the default test key or without arm64-v8a gets a
  note.
- **`aab-check`** prints the same manifest lines for a bundle and checks the required entries,
  `native.pb` against `base/lib/`, the `game.index`, every entry's digest and the JAR signature
  (MANIFEST.MF first); `--kit` checks an AAB kit instead (unsigned, no libraries or game, icon
  layers present, the manifest patchable).

---

## 15. Build

- Rust stable, edition 2024. Workspace profiles:
  - `dev`: dependencies at `opt-level = 2` (`[profile.dev.package."*"]`), workspace crates at
    `opt-level = 1`, so debug games run at playable speed.
  - `release`: `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `panic = "unwind"`
    (JNI `catch_unwind`), debug info stripped by the Android Gradle plugin.
- Android: `cargo-ndk` builds `libmurka.so` for `arm64-v8a` and `armeabi-v7a` (NDK 27.2), invoked
  from a Gradle task (builder agent owns the details). `.cargo/config.toml` adds
  `-C link-arg=-Wl,-z,max-page-size=16384` for `aarch64-linux-android`.
- **Implemented (M7), Gradle project `android/`:** Gradle wrapper **9.9.2**, Android Gradle
  plugin **9.5.3** (needs Gradle 9.6+, JDK 17+; built-in Kotlin, no `kotlin-android` plugin),
  Kotlin Gradle plugin pinned to **2.4.21** (root `buildscript` classpath; AGP 9.5 alone would
  use 2.2.10), `compileSdk 36`, `targetSdk 36`, `minSdk 26`, `ndkVersion 27.2.12479018`, Java/JVM
  target 17. Repositories: `google()` and `mavenCentral()` only. Configuration cache on.
  `player-core` registers `cargoNdk<Variant>`: `cargo ndk --platform 26 -t arm64-v8a
  -t armeabi-v7a -o player-core/build/rust/<variant> build -p murka-android` (plus `--release`
  for release variants; `CARGO_INCREMENTAL=0`; `ANDROID_NDK_HOME` from AGP's NDK), added to the
  variant's `jniLibs` as a generated source directory, so nothing is copied into
  `src/main/jniLibs`. Debug APKs carry the `dev`-profile library; AGP strips its debug info.
  `./gradlew :player:assembleDebug` → `android/player/build/outputs/apk/debug/player-debug.apk`
  (debug-signed; no keystore in the repository).
- `tools/check.sh`: `cargo fmt --check`, `cargo clippy`, `cargo test`, and `cargo build` for both
  Android targets. Every milestone must pass it. `tools/check.sh --android-apk` also runs the
  Gradle build of the debug player APK (off by default, to keep the gate fast).

---

## 16. Testing strategy

| Area | How | Where |
|------|-----|-------|
| MurkaPL | Unit tests per stage (lexer, parser, resolver, compiler, VM). **Data-driven script tests**: `.murka`/`.mpl` files with `# expect: <output>`, `# expect-error: <line>: <message>`, `# expect-runtime-error: ...` annotations, run by a Rust harness with a test host that captures `print`. A `gc-stress` feature collects on every allocation; the suite runs in both modes. | `murka-lang/tests/scripts/**`, `murka-lang/tests/scripts.rs` |
| Scene format | Parse/write round-trip and canonical-form golden tests; error diagnostics with positions. | `murka-core` |
| Engine | **Headless integration tests**: load a fixture project, run N frames with fixed `dt` and injected input events, assert node state, printed output and a text snapshot of the `DrawList`. | `engine/tests/projects/*`, `murka-core/tests` |
| Physics | Wrapper behavior (a falling box comes to rest, contact events fire, units convert), FFI id-size checks. **M10:** struct layouts against `csrc/layout.c`; headless game tests (landing, `isGrounded`, jump height, collision handler order and `event.other`, destroy in a handler, scene switch, pause/`timeScale`, kinematic `move`, determinism); `--debug-physics` screenshot. | `murka-box2d-sys`, `murka-physics`, `murka-core/tests/m10_physics.rs`, `murka-cli/tests/m10_physics_cli.rs` |
| Audio | Mixer output for known inputs (silence, one voice, resampling, looping); decoding tiny generated fixtures (no third-party audio files). | `murka-audio` |
| Renderer | Batching logic unit-tested without GL (batch splitting from a `DrawList`). GL output is tested through `murka run --screenshot` (offscreen EGL, GL 3.3 and GL ES 3.0): fixture projects draw known scenes and pixels are compared with a tolerance; skipped with a message when no EGL device exists. Manual checks with `murka run` and `murka run --gles` on `engine/examples/hello`. Text: `murka-cli/tests/render_text.rs` checks that Latin and Cyrillic texts draw their color inside their measured box. | `murka-render`, `murka-cli/tests/render_pixels.rs`, `murka-cli/tests/render_text.rs`, `engine/examples` |
| Cross builds | Both Android targets compile at every milestone (`tools/check.sh`). | |
| 32-bit runtime | Test binaries for `armv7-linux-androideabi` built with `cargo ndk` and run on a device or emulator through `adb shell` (when a device is available): at least `murka-lang` and `murka-physics` suites. | |
| Android | Manual smoke checklist per milestone (start, rotate, pause/resume, context loss, back, audio after headphone change), later instrumentation tests by the android-expert. | `android/` |

Error messages are tested as full rendered snapshots (`murka-lang/tests/m85_hints.rs`,
`murka-core/tests/m85_hints.rs`); the same files assert that every registered native has API
docs (`Vm::undocumented()` is empty).

Tests must be deterministic: fixed `dt`, seeded random, no real sleeps, no network.

---

## 17. Dependencies and licenses

All engine dependencies must be GPLv3-compatible. Versions are the latest stable on crates.io at
the time of writing (2026-11); the coder pins minor versions in `Cargo.toml`. `deny.toml`
(cargo-deny) enforces an allowlist for **transitive** dependencies too: MIT, Apache-2.0, Zlib,
BSD-2-Clause, BSD-3-Clause, ISC, MPL-2.0, Unicode-3.0, BSL-1.0, CC0-1.0, Unlicense.

`glam` and `indexmap` were planned here but are not used (pre-release audit 2026-12-12: math uses
`[f64; 2]`; `indexmap` is only a transitive build-time dependency of the desktop runner).

| Dependency | Version | License | Used in | Purpose |
|------------|---------|---------|---------|---------|
| Box2D (C, vendored) | 3.2.0 | MIT | murka-box2d-sys | physics |
| `cc` | 1.x | MIT OR Apache-2.0 | murka-box2d-sys (build) | compile Box2D (+ `find-msvc-tools`, `jobserver`, `shlex`, `libc`: MIT OR Apache-2.0, already in the tree) |
| `log` | 0.4 | MIT OR Apache-2.0 | all | logging facade |
| `png` | 0.18 | MIT OR Apache-2.0 | murka-core, murka-cli | PNG decoding; PNG writing for `--screenshot` |
| `zune-jpeg` | 0.5 | MIT OR Apache-2.0 OR Zlib | murka-core | JPEG decoding |
| `zune-core` | 0.5 | MIT OR Apache-2.0 OR Zlib | murka-core | decoder options/colorspace types of `zune-jpeg` |
| `fontdue` | 0.9 | MIT OR Apache-2.0 OR Zlib | murka-core | TTF/OTF rasterization (+ `ttf-parser`, `hashbrown`, `allocator-api2`, `equivalent`: MIT OR Apache-2.0; `foldhash`: Zlib; `core_maths`, `libm`: MIT) |
| `ttf-parser` | 0.25 | MIT OR Apache-2.0 | murka-core | `GPOS` pair kerning (the same version fontdue uses; features `std`, `opentype-layout`) |
| `symphonia` | 0.6 | **MPL-2.0** | murka-audio | WAV/OGG/MP3 decoding |
| `rtrb` | 0.4 | MIT OR Apache-2.0 | murka-audio | lock-free SPSC ring buffers |
| `glow` | 0.18 | MIT OR Apache-2.0 OR Zlib | murka-render, murka-runtime, murka-cli | GL ES 3.0 / GL 3.3 bindings |
| `winit` | 0.30 | Apache-2.0 | murka-cli | desktop window and input (features: `x11`, `wayland`, `wayland-dlopen`, `rwh_06`; no CSD) |
| `glutin` | 0.32 | Apache-2.0 | murka-cli | desktop GL context, offscreen EGL device context (features: `egl`, `glx`, `x11`, `wayland`) |
| `glutin-winit` | 0.5 | MIT | murka-cli | glue for the two above (same features) |
| `raw-window-handle` | 0.6 | MIT OR Apache-2.0 OR Zlib | murka-cli | window handle glue |
| `cpal` | 0.18 | Apache-2.0 | murka-cli | desktop audio output, default features (ALSA only) |
| `jni-sys` | 0.4 | MIT OR Apache-2.0 | murka-android (Android only) | raw JNI definitions (+ `jni-sys-macros`, a build-time proc macro: `syn`/`quote`/`proc-macro2`/`unicode-ident`, MIT OR Apache-2.0, `unicode-ident` also Unicode-3.0) |
| `libc` | 0.2 | MIT OR Apache-2.0 | murka-android (Android only) | `dlopen`/`dlsym` for the GL loader |
| `rsa` (RustCrypto) | 0.10 | MIT OR Apache-2.0 | murka-export | RSA key generation, PKCS#1 v1.5 SHA-256 signing and verification (features `std`, `encoding`, `getrandom`, `pkcs1v15`; 0.10 fixes RUSTSEC-2023-0071) |
| `sha2`, `sha1` | 0.11 | MIT OR Apache-2.0 | murka-export | APK digests, certificates; SHA-1 for JKS and legacy PKCS#12 |
| `hmac` | 0.13 | MIT OR Apache-2.0 | murka-export | PKCS#12 MAC |
| `pbkdf2` | 0.13 | MIT OR Apache-2.0 | murka-export | PBES2 key derivation (feature `hmac` only) |
| `aes`, `cbc` | 0.9, 0.2 | MIT OR Apache-2.0 | murka-export | PBES2 AES-CBC (`cbc` feature `alloc`) |
| `des`, `rc2` | 0.9 | MIT OR Apache-2.0 | murka-export | legacy PKCS#12 (3DES keys, RC2-40 certificates) |
| `getrandom` | 0.4 | MIT OR Apache-2.0 | murka-export | randomness for keys, salts, IVs (feature `sys_rng`) |
| `zeroize` | 1 | Apache-2.0 OR MIT | murka-export | wiping passwords and key bytes |
| `flate2`, `crc32fast` | 1.1, 1.5 | MIT OR Apache-2.0 | murka-export | APK deflate and CRC-32 (already in the tree through `png`; rust backend `miniz_oxide`) |
| Noto Sans Regular (font file, not code) | latest release | **SIL OFL 1.1** | editor + player template assets | default font (Latin, Cyrillic, Greek) |
| Sora Editor core (`io.github.rosemoe:editor`, Kotlin/Java) | 0.24.7 | **LGPL-2.1-or-later** | editor app only | code editor widget (M13.2); brings `androidx.annotation`, `androidx.collection` (Apache-2.0) and the Kotlin stdlib |

Checked in M6 (`cargo tree --target all`): every transitive dependency of the new crates is in
the allowlist (mostly MIT / Apache-2.0 / Zlib; `adler2` 0BSD OR MIT OR Apache-2.0; `rustix`
Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT; `libloading` 0.8 ISC via glutin; `r-efi`
MIT OR Apache-2.0 OR LGPL-2.1-or-later only on UEFI targets). All X11/Wayland/EGL/GL system
libraries are loaded at run time (`dlopen`), so building needs no `-dev` packages. The Android
dependency tree only gains `glow`, `png` (+ `fdeflate`, `flate2`, `miniz_oxide`, `crc32fast`,
`simd-adler32`, `adler2`, `bitflags`), `zune-jpeg` and `zune-core`.

Changed in M7: `jni` 0.22, `ndk` 0.9, `libloading` and `android_logger` are **not** used. The
NDK's asset manager and logcat are a handful of C functions declared in `murka-android`, and the
JNI boundary is small enough for `jni-sys`. AAudio (M11) will be declared the same way.

Checked in M11 (`cargo tree`): `symphonia` 0.6 brings only its own MPL-2.0 sub-crates
(`symphonia-core`, `-common`, `-metadata`, `-format-riff`, `-format-ogg`, `-codec-pcm`,
`-codec-vorbis`, `-bundle-mp3`) and `lazy_static`, `log`, `regex-lite`, `smallvec`, `bitflags`,
`bytemuck`, `num-complex`, `num-traits`, `autocfg` (MIT OR Apache-2.0, `bytemuck` also Zlib) and
`extended` (MIT); no SIMD FFT crate (default features off). `cpal` on Linux brings `alsa` 0.11
(MIT OR Apache-2.0), `alsa-sys` 0.4 (MIT; finds `alsa-lib` with `pkg-config`, MIT OR
Apache-2.0), `dasp_sample` (MIT OR Apache-2.0) and `cfg-if`; its macOS/Windows-only crates in
the lock file (`coreaudio-rs`, `objc2-*`, `block2`, `mach2`, `windows*`, `num-derive`) are MIT,
Apache-2.0, Zlib or BSD-2-Clause and never built. The ID3v2 tag at the start of most MP3 files is
skipped by symphonia's probe without the `id3v2` feature (tested), so it stays off.

Dev tools (not linked into anything): `bindgen-cli` (BSD-3-Clause), `cargo-ndk`
(MIT OR Apache-2.0), `cargo-deny` (MIT OR Apache-2.0).
M12.1 adds no crates: `murka export` / `murka keygen` run the JDK's `keytool` (GPLv2 with the
Classpath Exception, OpenJDK) and the SDK build tools' `zipalign` and `apksigner` (Apache-2.0)
as separate processes; passwords are read without echo with `stty` (no `rpassword`).
M15 (`murka-export`, `docs/export.md` §20) adds the RustCrypto crates above and their support
crates, all MIT OR Apache-2.0: `crypto-bigint`, `crypto-primes`, `crypto-common`, `cipher`,
`digest`, `block-buffer`, `block-padding`, `inout`, `hybrid-array`, `typenum`, `pkcs1`, `pkcs8`,
`spki`, `der` (ASN.1 of the PKCS#8/SPKI encodings; our own PKCS#12/JKS/X.509 DER code is a small
reader/writer in `murka-export`), `const-oid`, `base64ct`, `pem-rfc7468`, `signature`,
`rand_core`, `cmov`, `ctutils`, `cpubits`, `cpufeatures` (and `r-efi`, UEFI-only, never built).
The tools of M12.1 (`keytool`, `zipalign`, `apksigner`) are no longer run by `murka`; tests use
them, and `openssl`, only to check interoperability when they are installed. The workspace
`rust-version` is 1.89 (the RustCrypto 0.10/0.11 releases need it).
`engine/assets/NOTICES.txt` lists every third-party crate linked into `libmurka.so` with the
license text it is used under (MIT where there is a choice; Zlib; MPL-2.0 with the Symphonia
source location), Box2D, and the Kotlin standard library; `tools/check.sh` fails when a linked
crate is missing from it (`cargo tree -e normal,no-proc-macro` for both Android targets).
Android side: AndroidX, Jetpack Compose, Material 3, Kotlin stdlib and `apksig` are Apache-2.0.
Sora Editor (M13.2) is LGPL-2.1-or-later, which is GPLv3-compatible (LGPL 2.1 §3 allows
conveying it under the GPL); it is only in the editor app, never in exported games.

Notes:

- **Apache-2.0** is compatible with GPLv3 (not with GPLv2). Its NOTICE requirements apply to the
  exported runtime.
- **MPL-2.0** (`symphonia`) is GPLv3-compatible (MPL-2.0 §3.3). It is file-level copyleft, so
  proprietary games under the Game Exception can include it, provided the notice says where the
  source of the MPL files is available. Exported games carry `assets/engine/NOTICES.txt`.
- **SIL OFL 1.1** (Noto Sans): the FSF lists the OFL as a free license that is not GPL-compatible
  for *combining into one program*. That does not matter here because the font is **data shipped as
  a separate file** next to the GPL program (mere aggregation), never compiled or linked into it.
  This is why the font must not be embedded with `include_bytes!`. The OFL allows bundling the font
  with any software, including proprietary exported games, as long as `OFL.txt` goes with it and the
  font is not sold on its own. The export step copies `OFL.txt` into the notices.

---

## 18. Future-proofing

- **Visual scripting**: the editor builds a MurkaPL AST from block graphs (`murka-lang::ast` is a
  public, documented type), so visual scripts use the same resolver, type locks, compiler and VM.
  The class registry gives the palette its node types, properties, methods and types (locked
  fields give typed pins). `SourceLoc` already abstracts "where": for graphs it points at a block.
- **3D later**: base `Node` has no transform; `glam` has 3D types; the class registry, resources,
  VM bindings, input and audio are dimension-agnostic. A 3D mode would add `Node3D` kinds, a 3D
  render path next to the 2D batcher (GL ES 3.0 is enough for basic 3D) and a separate 3D physics
  crate. The `DrawList` is 2D by design and would get a sibling, not a rewrite.
- **Native compilation later**: the bytecode has a well-defined semantics (checked integer
  arithmetic, explicit type checks, no interpreter-dependent behavior), so an ahead-of-time
  translator (bytecode → C or Rust, compiled on a desktop) or a JIT stays possible. On-device AOT
  is unlikely (no toolchain on the phone), so the VM remains the primary execution path.
- **Coroutines**: the VM has fibers and `wait(seconds)` (milestone M4.6, `docs/murkapl.md`
  §21.4, §24.10); the host spawns, resumes and cancels them. Script-level coroutines
  (`yield`, creating fibers from scripts) stay possible later on the same mechanism.
- **Hot reload**: modules are addressed by path, and node state lives in instances with named
  fields, which makes reloading a script in a running game feasible later.

---

## 19. Roadmap

Each milestone is small, ends with `tools/check.sh` passing (including both Android targets), and
has a concrete demo or test.

| # | Milestone | Done when |
|---|-----------|-----------|
| M0 | **Workspace skeleton**: crates (empty), workspace profiles, `.cargo/config.toml`, `tools/check.sh`, `deny.toml`. | `check.sh` passes for desktop + both Android targets. |
| M1 | **MurkaPL core**: lexer, parser, AST, resolver (local-by-default rules), compiler, VM for expressions, variables, `if`/`while`, functions, `print`; diagnostics; basic GC; `murka script`. | `murka script hello.murka` works; script test harness runs the first suite. |
| M2 | **MurkaPL data and closures**: upvalues, lists, maps, strings (char semantics), f-strings, `for`/`range`, core library. | Suite covers each feature incl. error paths; GC stress mode green. |
| M3 | **MurkaPL classes and errors**: classes, inheritance, `super`, type locks, `try`/`catch`/`finally`/`throw`, traces, depth limit, timeout. | Suite green; tests also run on armv7 via adb if a device is available. |
| M4 | **MurkaPL modules and native interface**: `import` forms, both extensions, cycles, `SourceLoader`, native modules/classes with a test host. **Added by the engine API draft** (`engine-api.md` §19): engine modules as singleton native objects with settable properties, dynamic member / call / index hooks, part objects, host-name hook, GC finalizer callback for host objects, compile-time host info in `CompileEnv`. | Multi-file test projects pass; test host exercises every hook. |
| M4.5 | **MurkaPL for the engine API** (new; `engine-api.md` §20 L1–L13, L16): project index pre-pass, known host names (class-vs-object and object-vs-sound rules), optional `self`, host default base class, class-body property lines, one-target multi-value packing, `.smooth` → `Tween`, event handler declarations with `event`, keywords as member names after `.`, `global`, unreserve `static`, statement-level calls without `()`, camelCase renames of the core (`physicsUpdate`, `toString`, `removeAt`, `indexOf`, `startsWith`, `endsWith`), callbacks never hide built-ins. | Language suite covers each change with a test host that defines a fake `GameObject` class, known names and handler events; M1–M3 suites and examples updated for the behavior changes (optional `self`, camelCase). |
| M4.6 | **Fibers and `wait`** (new; L14): one fiber per host entry, suspending natives, host API to spawn/resume/cancel fibers, per-resume timeout, `wait` in `murka script`. | Tests with a virtual clock: loops with `wait`, cancellation, errors for `wait` in nested native calls. |
| — | **Gate: engine API design.** `docs/engine-api.md` written; the user answered all questions (decisions E1–E11, 2026-11). M4.5 can start; M5+ bindings follow the document. | Done (answers recorded); later changes go through the architect. |
| M5 | **Headless engine** (part A done: VFS, manifest, `.mscn` parse/write/instantiate, `SceneTree`, class registry, `DrawList`, frame loop and scene switching without scripts; part B done: MurkaPL bindings, script attachment, scene scripts, handlers, fibers, globals, `murka run --headless`, `murka check`): `SceneTree`, class registry (`GameObject`, `Text`, `Camera`, ranges), `.mscn` parse/write/instantiate, manifest (scene list), `DirVfs`, script attachment, scene scripts, object names index, `create`/`destroy`/`find`, globals across scene switches, fiber scheduling, handler tables, `game.paused`/`timeScale`, frame loop with callbacks, `murka run --headless`, `murka check`. | Fixture projects (incl. the user's two-button example without input) run N frames with expected output and DrawList snapshots. |
| M6 | **Desktop window and objects** (done): winit/glutin, `murka-render` (batcher, textures, premultiplied alpha), `GameObject` drawing (shapes, textures, alpha, color, rounding, `fixed`), `camera` module, stretch modes, per-frame `draw()` with `draw.*`, `screen.*`; `murka run --screenshot` for tests without a display. | `murka run examples/hello` shows objects moved by a script, in GL 3.3 and `--gles`. |
| M7 | **Android bring-up** (built; device checks pending): `murka-android`, Gradle `player-core` + `player`, GLSurfaceView, `ApkAssetVfs`, GL loader, lifecycle, context loss, logcat, `device.*`/`hardware.*`/`screen.dpi`, `game.fpsLimit`. | The same example runs on arm64-v8a and armeabi-v7a devices; survives pause/resume and rotation. |
| M8 | **Input** (built; device checks pending): touch/multitouch model, MotionEvent mapping, mouse emulation, keys and Back, `touch` module, `pressed`/`hold`/`released` handlers, `input(event)`, `murka run --input`. | Two-button example on device; headless tests with injected touches. |
| M8.5 | **Beginner error hints** (done): API docs for every native (`usage`, summary, example, notes), `usage:`/`example:`/`note:` lines under compile and runtime errors, compile-time arity/module/member checks, `xy.smooth`. | Snapshot tests of rendered messages; doc coverage test. |
| M9 | **Text** (built; device checks pending): fontdue, glyph atlas, `Text` objects, `load.font`, default font. | Latin + Cyrillic text renders sharply on desktop and device. |
| M10 | **Physics** (built; device checks pending): `murka-box2d-sys` on all three targets, `murka-physics`, body types on `GameObject`, automatic rectangle shapes (circles for `create.Circle`), rounding, gravity percent, `jump`, `move` with collisions, `isTouching`, `isGrounded`/`groundCheck`, `collision` handlers, fixed-step sync, debug draw. (Exact texture outlines: right after v1, decision E10.) | Platformer example (jump on platforms) on device (both ABIs); headless physics tests. |
| M11 | **Audio** (built; device checks pending): decoders, mixer, music streaming, cpal and AAudio backends, `load.audio`, `audio` module, named sounds. | WAV/OGG/MP3 play on desktop and device; mixer tests; audio survives pause/resume and headphone unplug. |
| M12 | **Animation** (built; device checks pending) **(v1 scope: frame animations via `create.Animation`/`obj.animation`, `.smooth` tweens; no keyframe tracks), saves (`save`/`load.data`), scene switching and preloading, `game.restart`.** Example `examples/catgame`; details in `engine-api.md` §22.8. | Example game using all v1 runtime features runs on desktop and device. **Runtime feature-complete for v1.** |
| M13 | **Editor skeleton** (Compose M3): project registry and new-project dialog (name, extension, orientation, storage backend), `ProjectStorage` with internal and shared-folder (SAF) backends + run-mirror sync, project zip import/export, file browser, asset import, code editor with diagnostics from Rust, run in `:game` process with error screen, log console. **M13.1 done** (app shell); **M13.2 built** (code editor, file tree, import, save/autosave, runs, console; `docs/editor-ui.md`); project zip import/export moves to M15 with export. | Create one internal and one shared-folder project on the phone, write a script, run it, see errors with line numbers; export a project to zip and import it back. |
| M14 | **Visual scene editor** (redesigned, `docs/scene-editor.md`; user decision 31б: changes are written into the scene script's top-level `create.*` lines, not `.mscn`): `create.Picture`, scene-code reader/editor in Rust with verified minimal text edits, preview by `murka-render` in a `GLSurfaceView`, move/resize/rotate handles, grid and snapping, properties panel, add/copy/paste/delete/draw order, camera frame, undo/redo, scenes in the drawer. | Build the example game's scene entirely on the phone. |
| M14.1 | **Collision editor** (`docs/collision-editor.md`; Rust part C1–C6 built): `.mcol` files, `load.collision`, `obj.collision`, `texture.flipX`/`collision.flipX`, `body.shape` `"auto"` = picture outline (62b), convex pieces, `murka collision`, JNI; then the Compose editor (C7) and scene-editor integration (C8). | A concave `.mcol` shape and a traced picture hold a ball (`tests/projects/collision`); the editor edits and traces on the phone. |
| M15 | **Export** (design `docs/export.md`, phases E1–E9): crate `murka-export`, player template in editor assets, asset injection, manifest/icon patch, alignment (incl. 16 KB `.so`), v2/v3 signing, keystore management, license notices, project zip export/import, AAB (question 70). | An exported APK installs and runs on a device without the editor. **Version 1.** |
| M15.1 | **Pre-release additions** (`docs/m15.1.md`): `function`, `find.objects`/`Enemy[i]`, lowercase kinds, shake, `Scroll`, `Joystick`, orientation "auto", editor and engine languages (en/ru/uk, `murka-i18n`). | Done; release 1.0. |

After release 1.0 (the user's list of 2026-12-17, split by answer 109a):

| # | Milestone | Done when |
|---|-----------|-----------|
| M16 | **Language** (designed, `docs/m16.md`, answers 110–115, questions 116–120): calls without parentheses as statements (`wait 2`, `jump 500`), bare `body.shape` words, Unicode (Cyrillic) names everywhere, event handlers without `func`, `every N unit do ... end` timers, groups (`create.Group`, `group.Name`, `find.group`, `destroy.group`). | Language suite and engine tests cover each part; examples run unchanged; editor highlights the new forms. |
| M17 | **Graphics, physics, UI** (planned, not designed): curves with anti-aliasing (`draw.curve`, `create.curve`), automatic screen adaptation (anchors, project setting), particles (smoke, sparks, explosion, rain, snow; count), UI widgets (input field, slider, toggle), raycast, joints. | — |
| M18 | **Fonts and AOT** (planned, not designed): replace `ttf-parser` with `skrifa` (`fontdue` depends on `ttf-parser`, so the rasterizer changes too; RUSTSEC-2026-0192), AOT build option in export (the dialog already shows "AOT (not available yet)"). | — |
| M19 | **Local AI models** (planned, not designed): `llama.cpp` only, GGUF models from official or `bartowski` Hugging Face accounts, downloaded from the releases of a separate GitHub repository, nothing preinstalled; an own API key option. | — |

The visual drag-and-drop scene viewport (the Rust renderer in a GL view inside the editor, with
selection and move/rotate/scale handles), planned for right after v1, moved into M14.

Later (unordered): keyframe property
animation tracks, hot reload, `.mbc` bytecode, physics interpolation, tilemaps, visual scripting.
(Unicode identifiers moved to M16; particles and UI widgets to M17; syntax highlighting exists
since M13.2.)

---

## 20. Decisions by the user and open questions

### 20.1 Still open

(None at the moment.)

### 20.2 Resolved decisions

These were open questions in the first draft. The user decided them (2026-11), and the documents
follow them. Ids `D2`–`D17` are used for references from other sections and documents.

| Id | Topic | Decision | Where it applies |
|----|-------|----------|------------------|
| D2 | Indexing | **0-based** for lists and strings; negative indices count from the end. | `murkapl.md` §10, §11 |
| D3 | Imports | `import "enemy"` binds the **module object** (`enemy.Enemy`); `import "x" as y`; `from "enemy" import Enemy` binds names directly. | `murkapl.md` §13 |
| D4 | Object construction | **`Player(args)`** (calling the class); `init` is the constructor. | `murkapl.md` §9.2 |
| D5 | Truthiness | **Lua style**: only `nil` and `false` are false. | `murkapl.md` §3.1 |
| D6 | Comments | **`#`** line comments. | `murkapl.md` §2.1 |
| D7 | Block keywords | **`then`** after `if`/`elif` conditions and **`do`** after `while`/`for` headers are **required**. | `murkapl.md` §2.6, §7 |
| D8 | Identifiers | **ASCII only in v0.1.** Unicode (e.g. Cyrillic) identifiers are planned; the lexer is designed so they can be enabled without breaking anything. **Superseded by answer 112a (2026-12-17):** Unicode names everywhere in M16 (`docs/m16.md` §3: `char::is_alphabetic`, no NFC, look-alike hints). | `murkapl.md` §2.2, `m16.md` §3 |
| D9 | Uncaught script errors | **Exported games: log and continue. Editor runs: stop and show an error screen** (message, trace, back to editor). | §6.4, `murkapl.md` §12.2 |
| D10 | Script timeout | **5 s in editor runs** (also desktop `murka run`), **disabled in exported games**. | §6.4, `murkapl.md` §21.6 |
| D11 | Project storage on Android | The user **chooses per project**: app-internal storage or a user-visible shared folder (SAF). Zip **import and export exist for both**. | §11.4 |
| D12 | Application IDs | Editor: **`com.kbs.murkaengine`**. Player template: **`com.kbs.murkaengine.player`** (placeholder replaced by export with the game's package name). | §13.1, §13.4 |
| D13 | Default font | **Noto Sans (SIL OFL 1.1)**, shipped as a separate file. | §7.4, §17 |
| D14 | Animations in v1 | **`AnimatedSprite` + tweens + timers.** Keyframe tracks after v1. Implemented (M12) as the `animation` part of every object (no separate node type: `create.Animation` + `obj.animation.play`), `.smooth` and `wait`. | §19 (M12), `engine-api.md` §12, §22.8 |
| D15 | Editor scope in v1 | Originally: tree, inspector, code editor, run, export; visual viewport right after v1. **Superseded (2026-12-03):** code editor, run and export as before, and the **visual scene editor with a drag-and-drop viewport is in v1 (M14)**; it writes the scene script's `create.*` lines instead of `.mscn` (decision 31б, `docs/editor-ui.md`), design and decisions 50–60 in `docs/scene-editor.md`. | §19, `scene-editor.md` |
| D16 | New project screen setup | The **new-project dialog asks for the orientation**: portrait → 720×1280, landscape → 1280×720; stretch mode **`expand`**. | §11.3, `mscn.md` §8.1 |
| D17 | Script distribution | Exported games ship **script source in v1**; `.mbc` bytecode later. | §13.4, `murkapl.md` §27 |
| D1 | Engine scripting API | Based on the user's examples (`docs/примеры + ответы.txt`) and answers (position `x`/`y`/`xy`, degrees, optional `self.`, engine modules always available, then E1–E11): **`docs/engine-api.md`** (draft v0.2). Highlights: center origin, y-up, clockwise degrees; tag-like object names; every class is a game object; argument-less actions without `()`; camelCase everywhere; `Player.move(dx, dy)` with collisions; scenes made in the editor; per-frame `draw()`; percentages for gravity/alpha/volume. | `engine-api.md` §22 |

(D1 was the open engine API question of the first draft; it is resolved above.)
