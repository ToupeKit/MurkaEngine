// player: the game player APK (docs/ARCHITECTURE.md §13.1, §13.4). It is player-core plus
// libmurka.so and a game packed into assets/game/ (with the index assets/game.index).
//
// Build types:
//   debug, release  a playable APK of one game (the hello example by default, another with
//                   -Pmurka.game=DIR), for testing the player itself
//   template        the player template of game export (docs/export.md §5.1): release, not
//                   debuggable, unsigned, R8 on, without libmurka.so and without a game.
//                   The editor ships it in its assets as player/player-template.apk; export
//                   (murka-export) adds the engine library, the game, the icon, patches the
//                   binary manifest and signs the APK. Output:
//                   build/outputs/apk/template/player-template-unsigned.apk
//                   Its app bundle (:player:bundleTemplate) becomes the AAB kit of app bundle
//                   export (docs/export.md §16, E9) with :player:aabKit:
//                   build/outputs/aab-kit/player-aab-kit.zip, shipped in the editor's assets
//                   as player/player-aab-kit.zip.
//
// The packed game of debug/release defaults to engine/examples/hello; another one with
//   ./gradlew :player:assembleDebug -Pmurka.game=/path/to/project
// (a relative path is relative to android/, where gradlew runs:
//   -Pmurka.game=../engine/tests/projects/two-buttons)
//
// Debug/release builds may also set the app's identity (the template never takes these, so
// its placeholders stay fixed):
//   -Pmurka.applicationId=com.my.game   package name (default: the template's placeholder)
//   -Pmurka.label=...                   app name on the phone (default: `name` of project.mproj)
//   -Pmurka.versionName=1.0.0 -Pmurka.versionCode=1
//   -Pmurka.orientation=portrait|landscape|auto   (default: display.orientation of project.mproj)
// Values may use \uXXXX escapes (so non-ASCII text arrives intact whatever the locale of the
// Gradle JVM).

import com.android.build.api.artifact.SingleArtifact
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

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
    ?: Regex("""orientation\s*:\s*"(portrait|landscape|auto)"""").find(gameManifest)?.groupValues?.get(1)
    ?: "portrait"
require(gameOrientation in listOf("portrait", "landscape", "auto")) {
    "murka.orientation must be portrait, landscape or auto, got $gameOrientation"
}
/** The template's placeholders, patched by export (docs/export.md §5.1, §7). */
val templateApplicationId = "com.kbs.murkaengine.player"
val templateLabel = "MurkaGame"
val templateVersionName = "0.1.0"
val templateVersionCode = 1

val gameApplicationId = murkaProperty("applicationId") ?: templateApplicationId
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
        // The template's placeholder unless -Pmurka.applicationId gives another one.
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
        // auto: fullUser (any of the four sides, but the phone's rotation lock is respected).
        manifestPlaceholders["gameOrientation"] = when (gameOrientation) {
            "landscape" -> "sensorLandscape"
            "auto" -> "fullUser"
            else -> "sensorPortrait"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
        create("template") {
            initWith(getByName("release"))
            isDebuggable = false
            // Unsigned: export signs the finished APK with the user's key (APK Signature
            // Scheme v2 + v3).
            signingConfig = null
            // R8 keeps the dex small (a few dozen KB instead of the Kotlin standard library);
            // player-core's consumer-rules.pro keeps NativeBridge's natives for RegisterNatives.
            isMinifyEnabled = true
            isShrinkResources = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            manifestPlaceholders["gameName"] = templateLabel
            manifestPlaceholders["gameOrientation"] = "sensorPortrait"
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

/**
 * The AAB kit (docs/export.md §16): the template's unsigned app bundle, checked and rewritten
 * with fixed entry times. It holds BundleConfig.pb, BUNDLE-METADATA/ and the base module in
 * protobuf format (manifest, resources.pb, res/, dex, root/, assets/engine/); murka-export adds
 * the engine libraries, the game, the icon and the JAR signature.
 */
abstract class AabKit : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val bundle: RegularFileProperty

    @get:OutputFile
    abstract val kit: RegularFileProperty

    @TaskAction
    fun make() {
        val out = kit.get().asFile
        out.parentFile.mkdirs()
        ZipFile(bundle.get().asFile).use { aab ->
            val names = aab.entries().asSequence().map { it.name }.toList()
            for (needed in listOf(
                "BundleConfig.pb",
                "base/manifest/AndroidManifest.xml",
                "base/resources.pb",
                "base/dex/classes.dex",
                "base/res/mipmap-xxxhdpi-v4/ic_launcher_background.png",
                "base/res/mipmap-xxxhdpi-v4/ic_launcher_foreground.png",
            )) {
                require(needed in names) {
                    "the template bundle has no $needed (resource path shortening on? see gradle.properties)"
                }
            }
            require(names.none { it.startsWith("base/lib/") }) { "the template bundle has native libraries" }
            require(names.none { it.startsWith("base/assets/game") }) { "the template bundle has a game" }
            ZipOutputStream(out.outputStream().buffered()).use { zip ->
                for (entry in aab.entries().asSequence().filter { !it.isDirectory }.sortedBy { it.name }) {
                    // JAR signature files of a signed bundle are made again by export.
                    val signature = entry.name.startsWith("META-INF/") && entry.name.count { it == '/' } == 1
                    if (signature) continue
                    zip.putNextEntry(ZipEntry(entry.name).apply { time = 347_155_200_000L }) // 1981-01-01
                    aab.getInputStream(entry).use { it.copyTo(zip) }
                    zip.closeEntry()
                }
            }
        }
    }
}

androidComponents {
    // The AAB kit, from the template's app bundle.
    onVariants(selector().withBuildType("template")) { variant ->
        tasks.register<AabKit>("aabKit") {
            group = "build"
            description = "Makes the AAB kit of app bundle export from the template bundle."
            bundle.set(variant.artifacts.get(SingleArtifact.BUNDLE))
            kit.set(layout.buildDirectory.file("outputs/aab-kit/player-aab-kit.zip"))
        }
    }
    // The template has fixed placeholders whatever -Pmurka.* says (export patches them).
    onVariants(selector().withBuildType("template")) { variant ->
        variant.applicationId.set(templateApplicationId)
        variant.outputs.forEach {
            it.versionCode.set(templateVersionCode)
            it.versionName.set(templateVersionName)
        }
    }
    onVariants { variant ->
        // The template carries no game: export adds it (docs/export.md §6).
        if (variant.buildType == "template") return@onVariants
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
