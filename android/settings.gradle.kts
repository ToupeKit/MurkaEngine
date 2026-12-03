// MurkaEngine Android build (docs/ARCHITECTURE.md §13, §15).
//
//   player-core  Android library: PlayerActivity, GLSurfaceView glue, NativeBridge (JNI),
//                and libmurka.so built from engine/ with cargo-ndk
//   player       the player template APK (a packed game in assets/game/)
//   editor       the editor app (Compose, Material 3 Expressive; docs/editor-ui.md, milestone M13)

pluginManagement {
    repositories {
        google()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "MurkaEngine"
include(":player-core", ":player", ":editor")
