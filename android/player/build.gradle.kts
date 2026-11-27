// player: the player template APK (docs/ARCHITECTURE.md §13.1, §13.4). It is player-core plus
// libmurka.so and a game packed into assets/game/ (with the index assets/game.index). The
// editor's export (M15) will start from this APK and replace the game, package name, label,
// icon and orientation.
//
// The packed game defaults to engine/examples/hello; another one with
//   ./gradlew :player:assembleDebug -Pmurka.game=/path/to/project
// (a relative path is relative to android/, where gradlew runs:
//   -Pmurka.game=../engine/tests/projects/two-buttons)

import java.io.File

plugins {
    id("com.android.application")
}

val gameDir: File = (findProperty("murka.game") as String?)
    ?.let { rootProject.file(it) }
    ?: rootProject.file("../engine/examples/hello")

/** A few manifest values, read from project.mproj at configuration time. */
val gameManifest: String = gameDir.resolve("project.mproj").let {
    require(it.isFile) { "no project.mproj in $gameDir (set -Pmurka.game=<project dir>)" }
    it.readText()
}

fun mprojString(key: String): String? =
    Regex("""(?m)^\s*$key\s*=\s*"((?:[^"\\]|\\.)*)"""").find(gameManifest)?.groupValues?.get(1)

val gameName = mprojString("name") ?: "Murka game"
val gameOrientation = Regex("""orientation\s*:\s*"(portrait|landscape)"""")
    .find(gameManifest)?.groupValues?.get(1) ?: "portrait"

android {
    namespace = "com.kbs.murkaengine.player.app"
    compileSdk = 36
    ndkVersion = "27.2.12479018"

    defaultConfig {
        // Placeholder: export replaces it with the game's package name.
        applicationId = "com.kbs.murkaengine.player"
        minSdk = 26
        // Google Play: new apps and updates must target API 36 since 2026-08-31.
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
        manifestPlaceholders["gameName"] = gameName
        manifestPlaceholders["gameOrientation"] =
            if (gameOrientation == "landscape") "sensorLandscape" else "sensorPortrait"
    }

    buildTypes {
        release {
            // Kept off for now: R8 would need the native method keep rules only
            // (player-core/consumer-rules.pro), but the template is not shipped yet (M15).
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    androidResources {
        // aapt's default also drops folders whose names start with "_" ("<dir>_*"); a game
        // may use such folders, and every file of the index must be in the APK.
        ignoreAssetsPattern = "!.svn:!.git:!.ds_store:!*.scc:.*:!CVS:!thumbs.db:!picasa.ini:!*~"
    }

    packaging {
        jniLibs {
            // Uncompressed and page-aligned in the APK (16 KB alignment for Android 15+
            // devices with 16 KB pages); loaded in place, never extracted.
            useLegacyPackaging = false
        }
    }
}

dependencies {
    implementation(project(":player-core"))
}

/**
 * Copies a MurkaEngine project into assets/game/ and writes assets/game.index, the file
 * list that `ApkAssetVfs` reads (engine/crates/murka-android/src/assets.rs). Editor-private
 * data (`.murka/`) and other hidden files are left out.
 */
abstract class PackGame : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val gameProject: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun pack() {
        val root = gameProject.get().asFile
        val out = outputDir.get().asFile
        out.deleteRecursively()
        val game = out.resolve("game")
        val files = root.walkTopDown()
            .onEnter { dir -> dir == root || !dir.name.startsWith(".") }
            .filter { it.isFile && !it.name.startsWith(".") }
            .map { it.relativeTo(root).invariantSeparatorsPath }
            .sorted()
            .toList()
        require("project.mproj" in files) { "$root has no project.mproj" }
        for (path in files) {
            root.resolve(path).copyTo(game.resolve(path), overwrite = true)
        }
        out.resolve("game.index").writeText(
            (listOf("murka-index 1") + files).joinToString("\n", postfix = "\n"),
        )
    }
}

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val pack = tasks.register<PackGame>("packGame$name") {
            group = "build"
            description = "Packs the MurkaEngine project $gameDir into assets/game/."
            gameProject.set(gameDir)
            outputDir.set(layout.buildDirectory.dir("murka/${variant.name}/assets"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(pack, PackGame::outputDir)
    }
}
