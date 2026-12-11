// editor: the MurkaEngine editor app (docs/ARCHITECTURE.md §13.1, docs/editor-ui.md).
// Jetpack Compose with Material 3 Expressive. M13.1: the app shell (home, project list,
// new-project dialog, project and app settings, about). M13.2: the code editor (Sora Editor),
// file tree, resource import, save/autosave, runs in the ":game" process and the console.
// It depends on player-core: PlayerActivity for runs and libmurka.so (both ABIs, built by
// player-core's cargoNdk task) for script checks over JNI.
// M15: game export (docs/export.md). The player template (:player:assembleTemplate, no
// native libraries) is copied into the editor's assets as player/player-template.apk; export
// adds libmurka.so from the editor's own installed APK. E9: the AAB kit (:player:aabKit) is
// copied next to it as player/player-aab-kit.zip for app bundle export.

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.kbs.murkaengine.editor"
    // Compose BOM 2026.12 (material3 1.5.0, compose 1.13, core 1.19) must be compiled
    // against API 37.1 or newer (SDK package "platforms;android-37.2"); the target stays 36
    // (docs/ARCHITECTURE.md §13.1).
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    // Same NDK as player-core: without it AGP cannot strip libmurka.so (the debug APK grew to
    // 171 MB with the unstripped debug info of both ABIs).
    ndkVersion = "27.2.12479018"

    defaultConfig {
        // docs/ARCHITECTURE.md §20.2 D12.
        applicationId = "com.kbs.murkaengine"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            // Not shipped yet; R8 rules for Compose come with the first release build.
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }

    // Only our languages (docs/m15.1.md §10.1): AppCompat and Compose libraries carry 80+
    // translations of their own strings, which would only grow the APK.
    androidResources {
        localeFilters += listOf("en", "ru", "uk")
    }

    testOptions {
        // Plain JVM tests: the logic under test never touches the Android framework.
        unitTests.isReturnDefaultValues = false
    }
}

dependencies {
    // PlayerActivity (runs in the ":game" process), NativeBridge and libmurka.so.
    implementation(project(":player-core"))

    // The code editor widget: Sora Editor core (LGPL-2.1-or-later, GPLv3-compatible; only the
    // core module, no TextMate/tree-sitter). Highlighting comes from our own MurkaPL tokenizer.
    implementation("io.github.rosemoe:editor:0.24.7")

    val composeBom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(composeBom)
    // material3 1.5.0 through the BOM: Material 3 Expressive (MaterialExpressiveTheme,
    // button groups, segmented list items, flexible app bars).
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.compose.ui:ui")

    implementation("androidx.activity:activity-compose:1.13.0")
    // Per-app languages (docs/m15.1.md §10.1): AppCompatDelegate.setApplicationLocales applies
    // the choice on Android 8+ (the platform's own LocaleManager only exists on 13+).
    // Apache-2.0. MainActivity is an AppCompatActivity because of it.
    implementation("androidx.appcompat:appcompat:1.8.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1")
    implementation("androidx.navigation3:navigation3-runtime:1.2.2")
    implementation("androidx.navigation3:navigation3-ui:1.2.2")
    implementation("androidx.datastore:datastore-preferences:1.3.0")

    // Seed color -> full Material color scheme (HCT tonal palettes). MaterialKolor's Kotlin
    // port of Google's material-color-utilities: MIT, upstream code Apache-2.0.
    implementation("com.materialkolor:material-color-utilities:6.1.0")

    testImplementation("junit:junit:4.13.2")
}

/**
 * Copies the player template APK (docs/export.md §5.1) and the AAB kit (§16, E9) into
 * generated assets as `player/player-template.apk` and `player/player-aab-kit.zip`. Both are
 * built by :player (`assembleTemplate`, `aabKit`), which compiles no Rust for them
 * (player-core's template build type has no cargoNdk task).
 */
abstract class PlayerTemplateAsset : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val templateApk: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val aabKit: RegularFileProperty

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @TaskAction
    fun copy() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        templateApk.get().asFile.copyTo(out.resolve("player/player-template.apk"), overwrite = true)
        aabKit.get().asFile.copyTo(out.resolve("player/player-aab-kit.zip"), overwrite = true)
    }
}

/** Where :player puts its template and kit (the desktop `murka export` reads the same paths). */
val playerTemplateApk = rootProject.layout.projectDirectory
    .file("player/build/outputs/apk/template/player-template-unsigned.apk")
val playerAabKit = rootProject.layout.projectDirectory
    .file("player/build/outputs/aab-kit/player-aab-kit.zip")

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val template = tasks.register<PlayerTemplateAsset>("playerTemplateAsset$name") {
            group = "build"
            description = "Copies the player template APK and the AAB kit into assets/player/."
            dependsOn(":player:assembleTemplate", ":player:aabKit")
            templateApk.set(playerTemplateApk)
            aabKit.set(playerAabKit)
            outputDir.set(layout.buildDirectory.dir("murka/${variant.name}/assets"))
        }
        variant.sources.assets?.addGeneratedSourceDirectory(template, PlayerTemplateAsset::outputDir)
    }
}
