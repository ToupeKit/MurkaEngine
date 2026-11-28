// player: the player template APK (docs/ARCHITECTURE.md §13.1, §13.4). It is player-core plus
// libmurka.so and a game packed into assets/game/ (with the index assets/game.index). The
// editor's export (M15) will start from this APK and replace the game, package name, label,
// icon and orientation.
//
// The packed game defaults to engine/examples/hello; another one with
//   ./gradlew :player:assembleDebug -Pmurka.game=/path/to/project
// (a relative path is relative to android/, where gradlew runs:
//   -Pmurka.game=../engine/tests/projects/two-buttons)
//
// `murka export` (engine/crates/murka-cli/src/export.rs) also sets the app's identity:
//   -Pmurka.applicationId=com.my.game   package name (default: the template's placeholder)
//   -Pmurka.label=...                   app name on the phone (default: `name` of project.mproj)
//   -Pmurka.versionName=1.0.0 -Pmurka.versionCode=1
//   -Pmurka.orientation=portrait|landscape   (default: display.orientation of project.mproj)
// Values may use \uXXXX escapes (the export sends non-ASCII text that way, so it arrives
// intact whatever the locale of the Gradle JVM). Signing keys never pass through Gradle:
// the export builds an unsigned release APK and signs it with apksigner itself.

import java.io.File

plugins {
    id("com.android.application")
}

/** `\uXXXX` escapes decoded (one UTF-16 unit each, so surrogate pairs come out whole). */
fun unescapeUnicode(text: String): String =
    Regex("""\\u([0-9a-fA-F]{4})""").replace(text) { it.groupValues[1].toInt(16).toChar().toString() }

/** `-Pmurka.<name>`, decoded, or null when it is missing or empty. */
fun murkaProperty(name: String): String? =
    (findProperty("murka.$name") as String?)?.let(::unescapeUnicode)?.takeIf { it.isNotEmpty() }

val gameDir: File = murkaProperty("game")
    ?.let { rootProject.file(it) }
    ?: rootProject.file("../engine/examples/hello")

/** A few manifest values, read from project.mproj at configuration time. */
val gameManifest: String = gameDir.resolve("project.mproj").let {
    require(it.isFile) { "no project.mproj in $gameDir (set -Pmurka.game=<project dir>)" }
    it.readText()
}

fun mprojString(key: String): String? =
    Regex("""(?m)^\s*$key\s*=\s*"((?:[^"\\]|\\.)*)"""").find(gameManifest)?.groupValues?.get(1)
        ?.replace(Regex("""\\(.)""")) { it.groupValues[1] }

/**
 * The label as aapt2 reads an attribute: a leading `@` or `?` would make it a resource
 * reference, so it is escaped; quotes and backslashes are escaped too (the XML escaping of
 * `&` and `<` is done by the manifest merger).
 */
fun aaptText(text: String): String {
    val escaped = text.replace("\\", "\\\\").replace("\"", "\\\"").replace("'", "\\'")
        .replace(Regex("""[\r\n\t]+"""), " ")
    return if (escaped.startsWith("@") || escaped.startsWith("?")) "\\$escaped" else escaped
}

val gameName = murkaProperty("label") ?: mprojString("name") ?: "Murka game"
val gameOrientation = murkaProperty("orientation")
    ?: Regex("""orientation\s*:\s*"(portrait|landscape)"""").find(gameManifest)?.groupValues?.get(1)
    ?: "portrait"
require(gameOrientation == "portrait" || gameOrientation == "landscape") {
    "murka.orientation must be portrait or landscape, got $gameOrientation"
}
val gameApplicationId = murkaProperty("applicationId") ?: "com.kbs.murkaengine.player"
val gameVersionName = murkaProperty("versionName") ?: "0.1.0"
val gameVersionCode = murkaProperty("versionCode")?.let {
    requireNotNull(it.toIntOrNull()?.takeIf { code -> code in 1..2_100_000_000 }) {
        "murka.versionCode must be a whole number from 1 to 2100000000, got $it"
    }
} ?: 1

android {
    namespace = "com.kbs.murkaengine.player.app"
    compileSdk = 36
    ndkVersion = "27.2.12479018"

    defaultConfig {
        // The template's placeholder unless `murka export` gives the game's package name.
        applicationId = gameApplicationId
        minSdk = 26
        // Google Play: new apps and updates must target API 36 since 2026-08-31.
        targetSdk = 36
        versionCode = gameVersionCode
        versionName = gameVersionName
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
        manifestPlaceholders["gameName"] = aaptText(gameName)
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
 * data (`.murka/`) and other hidden files are left out, and so are the project's `export/`
 * folder (earlier APKs of `murka export`) and signing keys, which must never ship.
 */
abstract class PackGame : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val gameProject: DirectoryProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    /** Key files (keystores, .pem, .key) by their usual extensions, at any depth (a script-level function would make this
     *  task class an inner class, which Gradle cannot create). */
    private fun isSigningKey(file: File): Boolean =
        file.extension.lowercase() in setOf("jks", "keystore", "p12", "pfx", "pem", "key")

    @TaskAction
    fun pack() {
        val root = gameProject.get().asFile
        val out = outputDir.get().asFile
        out.deleteRecursively()
        val game = out.resolve("game")
        val files = root.walkTopDown()
            .onEnter { dir ->
                dir == root || !(dir.name.startsWith(".") || dir.parentFile == root && dir.name == "export")
            }
            .filter { it.isFile && !it.name.startsWith(".") && !isSigningKey(it) }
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
