# MurkaEngine Android build

Gradle project for the game player and the editor (`docs/ARCHITECTURE.md` §13, §15,
`docs/editor-ui.md`).

| Module | What |
|--------|------|
| `player-core` | Android library: `PlayerActivity`, `GameView` (GLSurfaceView), `NativeBridge` (JNI), and `libmurka.so` for arm64-v8a + armeabi-v7a, built from `../engine` by cargo-ndk |
| `player` | the player template APK (`com.kbs.murkaengine.player`) with a packed game in `assets/game/` |
| `editor` | the editor app (`com.kbs.murkaengine`): Jetpack Compose, Material 3 Expressive |

Versions: Gradle 9.9.2 (wrapper), Android Gradle plugin 9.5.3, Kotlin 2.4.21 (AGP built-in
Kotlin), compileSdk/targetSdk 36, minSdk 26, NDK 27.2.12479018, JDK 17 or newer (21 works).

## Needs

- `ANDROID_HOME` pointing at the SDK (`~/Android/Sdk`) with `platforms;android-36`,
  `build-tools;36.0.0` and `ndk;27.2.12479018`, or a `local.properties` with `sdk.dir=...`
  (never committed).
- Rust with the targets `aarch64-linux-android` and `armv7-linux-androideabi`, and
  `cargo-ndk` (`cargo install cargo-ndk`). Gradle finds `cargo` in `~/.cargo/bin`.

## Build

```sh
cd android
./gradlew :player:assembleDebug                       # packs engine/examples/hello
./gradlew :player:assembleDebug -Pmurka.game=/path/to/MyGame   # another project folder
```

The APK is `player/build/outputs/apk/debug/player-debug.apk` (debug-signed). Besides the game
in `assets/game/`, it carries the engine's own files in `assets/engine/`: `player-core`'s task
`packEngineAssets<Variant>` copies `../engine/assets/` there (the default font
`fonts/NotoSans-Regular.ttf` and its license `fonts/OFL.txt`, which must always ship together;
`docs/ARCHITECTURE.md` §7.4, §17). The first build
downloads Gradle and the Android plugin into `~/.gradle`. `../engine/tools/check.sh
--android-apk` runs the same build after the Rust checks.

### Properties (used by `murka export`)

| Property | Default | What |
|----------|---------|------|
| `-Pmurka.game=DIR` | `../engine/examples/hello` | the project packed into `assets/game/` (without hidden files, the top-level `export/` folder and `*.jks`/`*.keystore`/`*.p12`/`*.pfx`/`*.pem`/`*.key` keys at any depth) |
| `-Pmurka.applicationId=ID` | `com.kbs.murkaengine.player` | package name |
| `-Pmurka.label=TEXT` | `name` of `project.mproj` | app name under the icon |
| `-Pmurka.versionName=V`, `-Pmurka.versionCode=N` | `0.1.0`, `1` | version |
| `-Pmurka.orientation=portrait\|landscape` | `display.orientation` of `project.mproj` | screen orientation |

Values may use `\uXXXX` escapes (the export sends non-ASCII text that way). The release build
(`:player:assembleRelease`) has no signing config: it makes
`player/build/outputs/apk/release/player-release-unsigned.apk`, which `murka export --keystore`
aligns and signs with `apksigner`, so signing passwords never pass through Gradle.

### Player template (game export, `docs/export.md` §5)

```sh
./gradlew :player:assembleTemplate   # player/build/outputs/apk/template/player-template-unsigned.apk
```

The `template` build type is release-like (not debuggable, unsigned, R8), with **no native
libraries and no `assets/game/`** (player-core's `template` type does not run cargo-ndk); export
adds the game, takes `libmurka.so` from the editor's APK (or `--libs`), patches the manifest and
icon, aligns and signs. The icon is two PNG layers in `res/mipmap-xxxhdpi/` that export replaces.
`gradle.properties` sets `android.enableResourceOptimizations=false` so AGP keeps the resource
paths export looks for; `murka apk-check --template <apk>` checks a built template. The editor's
`:editor:assemble*` builds it and ships it as the asset `player/player-template.apk`; the
template and the editor's `libmurka.so` must come from the same source (JNI method names).

## Game APKs: `murka export`

From the engine folder (`cargo build -p murka-cli` makes `target/debug/murka`):

```sh
murka export examples/catgame                                  # debug APK, debug key
murka export --package com.yourname.catgame examples/catgame   # another package name
murka keygen ~/keys/my-games.jks                               # once: your own signing key
murka export --keystore ~/keys/my-games.jks examples/catgame   # release APK, signed with it
```

- First the same checks as `murka check`; errors stop it.
- The package name is `package` in `project.mproj` (or `--package`, which wins); the app name is
  `name` (Cyrillic works), the version `version` / `versionCode`, the orientation
  `display.orientation`. The default launcher icon stays (no custom icons yet). Games with
  different package names install side by side; `com.example.*` gives a warning (fine for
  testing, Google Play refuses it).
- The APK goes to `<game>/export/<name>-<version>.apk` (`...-debug.apk` for debug builds), for
  example `examples/catgame/export/Котик_и_рыбки-1.0.0-debug.apk`. Install it with
  `adb install -r "<file>"`.
- Missing tools (JDK, SDK platform 36, build tools 36.0.0, NDK 27.2, cargo-ndk, Rust targets) are
  listed with the command that installs them.
- Passwords of `--keystore` are asked without echo before the build starts (or come from
  `MURKA_KEYSTORE_PASSWORD` / `MURKA_KEY_PASSWORD`; the key password defaults to the keystore
  password). `--alias NAME` picks the key if the keystore has several.
- **`murka keygen`** makes a PKCS12 keystore with one key (alias `game`, `--name` for the
  certificate). Back the file and its password up and never share them: without them no update
  of a published game is possible. Never put keystores into a game folder or into git
  (`*.jks`, `*.keystore`, `*.p12` and `export/` are in `.gitignore`).

## Editor (M13.1 app shell, M13.2 code editor)

```sh
cd android
./gradlew :editor:assembleDebug        # editor/build/outputs/apk/debug/editor-debug.apk
./gradlew :editor:testDebugUnitTest    # JVM tests: projects, colors, tokenizer, autosave, files, run log
adb install -r editor/build/outputs/apk/debug/editor-debug.apk
adb shell am start -n com.kbs.murkaengine/com.kbs.murkaengine.editor.LauncherSaturn
```

Since M13.2 the editor depends on `player-core`: it ships `libmurka.so` (both ABIs, built by
`cargoNdk<Variant>`, so the editor build needs Rust and cargo-ndk like the player) and declares
`PlayerActivity` in its `:game` process for runs. Libraries: Compose BOM 2026.12.00
(material3 1.5.0), Activity, Lifecycle, Navigation 3, DataStore (all Apache-2.0), MaterialKolor
`material-color-utilities` 6.1.0 (MIT; Google's original code Apache-2.0) for the seed-color
schemes, and Sora Editor 0.24.7 core (`io.github.rosemoe:editor`, LGPL-2.1-or-later) for the
code editor.

- Projects live in `filesDir/projects/<id>/` ("Inside the app") or in a folder picked with the
  system picker ("In a folder…": the picked folder itself becomes the project folder, decision
  44b in `docs/editor-ui.md`). The list
  is `filesDir/projects.mreg`. A folder project whose permission or folder is gone stays in the
  list, marked, with "Choose folder" and "Remove from list".
- Editor-private data per project (never in the project folder): `filesDir/autosave/<id>/`,
  `filesDir/mirror/<id>/` (run mirror of folder projects), `filesDir/runs/<id>/run.log` (the
  console of the last run), `filesDir/run-saves/<id>/` (saves of editor runs).
- The launcher icon is one of three `activity-alias` entries (`LauncherSaturn`, `LauncherKitten`,
  `LauncherVolumetric`); App settings switch them. The icon layers in `editor/src/main/res/drawable-*`
  were made from `примеры/icon*.png` (WebP, 108 dp adaptive layers, art inside the 66 dp safe zone).
- Logs of a run from the editor: the console in the editor, or
  `adb logcat -s MurkaGame:V Murka:V` (the `:game` process is `com.kbs.murkaengine:game`).

### Manual checks (M13.2)

1. Create a project, open it: `main.murka` opens with colors and line numbers.
2. Type `x = = 1`: after a moment the line gets a wavy underline and a red marker; tap the
   marker: the message with hints. The bar below says "Errors: 1 · Warnings: 0".
3. Fix it, add `print("hi")`, tap Run: the game starts (saved first); Back closes it; the
   console (button under the editor) shows `hi`.
4. `print([1][5])` and Run: the error screen shows the message, file and line; "Back to
   editor" opens the file at that line with a marker.
5. Change something and leave (Back): "Save changes?" Save / Don't save / Cancel.
6. Change something, wait 2 minutes (or send the app to the background), force-stop it
   (`adb shell am force-stop com.kbs.murkaengine`), open the project again: the recovery dialog
   offers "Last manual save" / "Last autosave".
7. Menu: new file, new folder, rename, delete; Import resource puts a picture into `pictures/`
   (a second import of the same name offers "Keep both" / "Replace").

## Install and run

```sh
adb devices                                   # the phone must be listed as "device"
adb install -r player/build/outputs/apk/debug/player-debug.apk
adb shell am start -n com.kbs.murkaengine.player/com.kbs.murkaengine.player.core.PlayerActivity
```

(Or `./gradlew :player:installDebug`, then tap "Hello Murka" on the phone.)

## Logs

```sh
adb logcat -c                                 # optional: clear old lines
adb logcat -s MurkaGame:V Murka:V AndroidRuntime:E
```

- `MurkaGame`: the game's `print` output.
- `Murka`: engine messages: version and file count at start, the GL renderer, script errors with
  `file:line:col`, warnings, "GL context recreated" after a context loss, Rust panics.
- `AndroidRuntime`: Java/Kotlin crashes.

## Manual checks (M7)

1. Start: the hello example runs in landscape, fullscreen, no system bars.
2. Home and back to the game: it continues, no jump in the cat's position.
3. Rotate the phone 180°: the picture flips, the game keeps running.
4. Recent apps → split screen (if the phone has it): the game resizes and keeps running.
5. Back: the game closes.
6. Both ABIs: on a 64-bit phone the arm64 library is used; to test armeabi-v7a there, install
   with `adb install -r --abi armeabi-v7a player/build/outputs/apk/debug/player-debug.apk`.

## Manual checks (M10: physics)

Build the platformer example: `./gradlew :player:assembleDebug -Pmurka.game=../engine/examples/platformer`.

1. It starts in landscape; the orange player stands on the ground.
2. Hold `<` / `>`: the player walks and stops at walls; `Прыжок` jumps only from the ground
   (platforms, the moving purple lift).
3. Standing on the lift: it carries the player; walking into spikes shows "Ой!" and puts the
   player back at the start; coins disappear and the counter goes up.
4. Both thumbs at once: walk and jump at the same time (multitouch).
5. Home and back: the game continues where it was (physics does not jump ahead).
6. The same on armeabi-v7a (`adb install -r --abi armeabi-v7a ...`): Box2D runs its scalar
   (non-NEON) path there; the game must behave the same.

## Manual checks (M11: audio)

Build the platformer example as for M10 (it now has a jump sound, a coin sound and a streamed
24 s background music loop). Logcat (`Murka`) shows `audio output: <rate> Hz, <n> channels` at
start.

1. The music starts at once and loops without a gap or click; jumping and collecting coins play
   their sounds over it, without delay (low-latency stream).
2. Home and back: the sound stops while the game is in the background and continues where it
   was when it comes back.
3. Headphones (wired or Bluetooth) plugged in or out while the game runs: the sound moves to
   the new device within a second; logcat shows `audio output moved to the new device`.
4. Reaching the flag fades the music out over 2 seconds; the scene restarts with the music.
5. The same on armeabi-v7a (`adb install -r --abi armeabi-v7a ...`).
6. A phone without sound output (or an emulator without audio) still runs the game; logcat has
   one `warning: no sound: ...` line.

## Manual checks (M12: animation, saves, scenes)

Build the cat example: `./gradlew :player:assembleDebug -Pmurka.game=../engine/examples/catgame`
(its pictures and sounds are made by `engine/tools/gen-catgame-assets.py`).

1. Menu: the title, "Рекорд: 0", a cat that runs left and right under the title (frame
   animation, sharp pixels) and an "Играть" button that pulses (smooth scale).
2. "Играть": the game scene starts at once (it was preloaded); the cat sits on the grass.
3. Hold `<` / `>`: the cat runs with the running animation, looking the way it goes; release:
   it sits. "Прыжок" jumps only from the ground (the jumping picture while in the air).
4. Fish fall: catching one plays the catch sound and the counter pops; rocks take a life and the
   cat flashes red. "II" pauses everything (falling, animation, the flash) and shows
   "Новая игра" (`game.restart`: back to the menu); "II" again goes on.
5. Three rocks: "Игра окончена" (or "Новый рекорд!") fades in with "Ещё раз" (`scene.reload`)
   and "Меню" (`scene.switch`); the menu shows the new best and "Последняя игра: N".
6. Saves: close the game from recents (or `adb shell am force-stop <package>`) right after a new
   record, start it again: the menu shows the record. Home during the game, then force-stop:
   the record is still there (saves are written at the end of the frame and on pause).
7. Back: in the game it goes to the menu; in the menu it closes the game.
8. The same on armeabi-v7a (`adb install -r --abi armeabi-v7a ...`).

## Manual checks (M12.1: flipX, visible, murka export)

1. `murka export examples/catgame`, then
   `murka export --package com.example.platformer examples/platformer`; install both with
   `adb install -r ...`: two icons ("Котик и рыбки" and the platformer's name), both run, the
   first one in landscape.
2. In the cat game, hold `<`: the cat runs left with mirrored running frames, and sits looking
   left after it stops; `>` turns it back. The menu cat turns at each end of its run.
3. Export again with a higher `versionCode` in `project.mproj`: `adb install -r` updates the game
   and keeps its record (same package, same debug key).
4. `murka keygen /tmp/test.jks`, then `murka export --keystore /tmp/test.jks examples/catgame`:
   `export/Котик_и_рыбки-1.0.0.apk`; installing it over the debug build fails with
   `INSTALL_FAILED_UPDATE_INCOMPATIBLE` (another key), after `adb uninstall com.example.catgame`
   it installs and runs.
