# MurkaEngine: handoff for an AI assistant

Read this file first. It tells you what the project is, where it stands, how the user works and
what must never be done. It is kept up to date after every milestone and release (last update:
2026-12-18, after M16).

## 1. How to talk to the user

- The user is **Russian-speaking** and a **beginner programmer**. Always answer **in Russian**:
  simple words, short code examples, no jargon without an explanation. Russian text uses «ё».
  Ukrainian text uses «проєкт».
- Code, identifiers, comments, commit messages and docs are **in English**.
- The user designs features by giving examples and answers **numbered questions**. When a decision
  is theirs, offer options a), b), c) and mark the recommended one with ⭐. Continue the numbering:
  the **next question number is 122**. Answers are recorded in the design doc of the milestone.
- Ask before large or unclear work. **Do not expand the scope on your own.** Do not remove a
  feature without asking (removing the Install button was the user's decision, question 107a).
- The user's own words for actions:
  - **"commit dev"**: commit on `dev`, push `dev`.
  - **"commit main"**: commit on `dev`, push `dev`, merge `dev` into `main` (`--no-ff`), push
    `main`, switch back to `dev`.
  - **"продолжай"**: continue the current task.

## 2. What MurkaEngine is

A **2D game engine and game editor that runs on Android**. Games are written in the engine's own
language **MurkaPL** (`.murka` / `.mpl`, Lua/Python-like, blocks end with `end`), compiled to
bytecode and run by our own VM. Physics is Box2D v3 (C, vendored). The editor is Kotlin + Jetpack
Compose (Material 3) and exports games to APK/AAB **on the phone**. A desktop runner (`murka`,
Linux) runs the same games for tests. License: GPLv3 with additional terms; games may use any
license.

- Public repo: https://github.com/ToupeKit/MurkaEngine (branches `main` = stable, `dev` = work).
- Editor package: `com.kbs.murkaengine`, version 1.0 (versionCode 1), minSdk 26, targetSdk 36,
  ABIs arm64-v8a and armeabi-v7a.

## 3. Where things are

| What | Where |
|------|-------|
| Project rules for Claude Code (local, gitignored) | `CLAUDE.md` |
| Architecture (source of truth), roadmap §19, decisions §20 | `docs/ARCHITECTURE.md` |
| Engine API for games (source of truth, decisions E1–E11 in §22) | `docs/engine-api.md` |
| MurkaPL language spec | `docs/murkapl.md` |
| Scene file format `.mscn` | `docs/mscn.md` |
| Editor, scene editor, collision editor | `docs/editor-ui.md`, `docs/scene-editor.md`, `docs/collision-editor.md` |
| Game export, keys, project zip (questions 70–73, 107) | `docs/export.md` |
| Last milestone M15.1 (questions 75–101) | `docs/m15.1.md` |
| Pre-release audit (questions 102–106) and dependency report | `docs/audit-1.0.md`, `docs/audit-1.0-deps.md` |
| User manual (en/ru/uk, full and compact) | `docs/manual/{en,ru,uk}/{full,compact}.md` |
| Rust workspace (lang, core, physics, audio, render, runtime, android, export, i18n, cli) | `engine/crates/` |
| Example games, test fixtures | `engine/examples/`, `engine/tests/projects/` |
| Android Gradle project (player-core, player template, editor) | `android/` |
| Project agents (architect, coder, seeker, builder, tester, android-expert, fixer) | `.claude/agents/` |
| The user's mockups and pictures (local only, gitignored) | `примеры/` |

The design docs are older than the code in places (for example `editor-ui.md` still says the UI
has no language choice). **The code and the user manual describe the real behaviour.**

## 4. Current state

- **Release 1.0 is out.** GitHub releases: `v1.0-r2` (Latest, from `main`) and `v1.0-r2-dev`
  (from `dev`); `v1.0` / `v1.0-dev` are older but hold the same, fixed APK. Release text "Release!"
  plus a ru/uk/en change list.
- Milestones M0–M15.1 are done (see `docs/ARCHITECTURE.md` §19).
- **M16 (language) is done** (2026-12-18, `docs/m16.md`): Unicode/Cyrillic names, events without
  `func`, calls without parentheses (`jump 500`, `wait 500 ms`), bare `body.shape = box`,
  `every N ms|s|m|h do ... end`, groups (`create.Group`, `group.Shop`), Cyrillic scene/file names.
  Tests: Rust 2351 passed, Kotlin 367 passed. Checked on the phone with a debug build (project
  "M16Test"); not yet checked there: typing Cyrillic in dialogs, `every` on screen, CP866 zip import.
- Next: M17 graphics/physics/UI, M18 skrifa + AOT, M19 local AI (planned, not designed;
  `docs/ARCHITECTURE.md` §19).
- The phone now has the **debug** editor (release 1.0 was uninstalled with the user's permission).
- Tests at release: Rust 2179 passed (1 ignored), Kotlin 336 passed (1 skipped).
- All commits use the author email `208387772+ToupeKit@users.noreply.github.com` (history was
  rewritten once, with the user's permission, before the repo became public).

## 5. Build and test

```sh
# Engine: format, clippy, cargo-deny, all Rust tests, i18n strict test, Android cargo-ndk build.
# Run in the background, it takes long; CARGO_INCREMENTAL=0 saves disk space.
cd engine && CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 tools/check.sh --strict

# Editor: unit tests, lint, debug and release APK.
cd android && ./gradlew :editor:testDebugUnitTest :editor:lintDebug :editor:assembleDebug :editor:assembleRelease

# Run a game on the PC.
engine/target/debug/murka run engine/examples/catgame
engine/target/debug/murka run --headless --frames 600 <game dir>   # for tests
```

- The release APK is signed with the user's own key. Its path and passwords are in the user's
  `~/.gradle/gradle.properties` (`murka.release.storeFile`, `...storePassword`, `...keyAlias`,
  `...keyPassword`). **Never read, print or commit the passwords or the key file.**
- Disk space is tight: a full debug build is several GB. If free space drops below ~1.5 GB, run
  `cargo clean`.
- Arch Linux: install system packages with `pacman` only (never `yay`/AUR). `sudo` commands are run
  by the user; give them the exact command.

## 6. Rules that must never be broken

1. **Never commit or push** without "commit dev" / "commit main". **Never force-push** and never
   rewrite pushed history. (One exception was allowed once, on 2026-12-12. You may suggest it
   with reasons, but act only on a new explicit permission.)
2. **Never commit secrets**: keystores (`*.jks`, `*.keystore`, `*.p12`, `*.pfx`), `local.properties`,
   `gradle.properties` with passwords, tokens, `.env`. Run `gitleaks` on staged files before a
   commit.
3. **Do not add `REQUEST_INSTALL_PACKAGES`** to the editor. With it, Google Play Protect blocks the
   editor as a "harmful app" (found with test builds on 2026-12-12; `docs/export.md` §13.4).
4. **Before any new dependency, library, plugin or third-party code or asset**: tell the user its
   name, repository link, purpose, license and star count, check the repository (source, build
   scripts, transitive dependencies, history, known vulnerabilities), and wait for the user's
   permission. The license must be GPLv3-compatible. Keep `engine/assets/NOTICES.txt` in sync
   (check.sh checks it).
5. **Keep the user's personal data private**: no email, name, location or phone serials in
   commits, docs, URLs or requests to outside services.
6. `CLAUDE.md` is gitignored, but commits older than M13.1 still track it: before checking out such
   a commit, copy `CLAUDE.md` aside, or git will delete it.
7. Keep the Box2D v3.2.0 patch (upstream commit dd8bd3fb, see `engine/crates/murka-box2d-sys/vendor/box2d/VERSION`) when
   updating Box2D, until an official release contains it.

## 7. Working on the user's phone (adb)

- Never unlock the phone. Never clear app data. Do not open the system file picker or the "Import
  resource" item (it shows the user's accounts). Never swipe near the bottom edge (home gesture) or
  over the on-screen keyboard (it types by swipe).
- Use only your own test project. Never open or change the user's projects. Before tapping Run,
  check that the open project's title is your test project: the editor reopens the last project.
- Do not install a release build over a debug build (different signature: it would need an
  uninstall, and projects stored "In the app" would be lost).
- When reading logcat, filter by the app's tags only: system lines contain account data.
- **Before any release, the user must open the APK on the phone by hand** (browser or Files app).
  An `adb install` does not show Play Protect's warning; that is how the 1.0 problem was missed.

## 8. How milestones are run

1. Design: the architect writes or updates the design doc; the user answers numbered questions.
2. Code: the coder implements (Opus for hard work, Sonnet for simple tasks).
3. The main assistant re-runs `check.sh` and a small demo itself.
4. The tester writes and runs tests; the fixer fixes failures.
5. Phone check when the editor changed.
6. Keep a status table (part / what / state ✅🧪📱⏳⬜ / notes) in the milestone's design doc and
   update it after every step.
7. Wait for "commit dev" / "commit main".

Every engine error must be beginner-friendly: it says what is wrong and shows the correct usage
with one to three examples ("usage:", "examples:"). Add such hints for every new API.

## 9. Open items (ideas after 1.0, not started)

- Some engine runtime errors are not translated yet (for example `wait` in `update(dt)`, "map has
  no key"); about 37 messages in `murka-lang/src/vm.rs` use plain `format!`.
- `ttf-parser` is unmaintained (RUSTSEC-2026-0192, ignored with a reason in `engine/deny.toml`);
  replacing it with `skrifa` is planned for M18 (`fontdue` depends on `ttf-parser` too).
- Several design docs are behind the code (`editor-ui.md`, `engine-api.md` §10.2,
  `scene-editor.md` §8/§15, `mscn.md` examples).
- Visual programming (node graph or puzzle blocks; style not chosen). It must compile to the same
  MurkaPL bytecode.
- The next release needs a higher `versionCode` (it is still 1).

## 10. Keeping this file current

After every milestone, release or important decision, update §4 (state), §9 (open items), the next
question number in §1 and the date at the top. Keep it free of personal data and secrets.
