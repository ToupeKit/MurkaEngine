// Versions: AGP 9.5.3 (needs Gradle >= 9.6; the wrapper uses 9.9.2), Kotlin through AGP's
// built-in Kotlin support, pinned to KGP 2.4.21 here (AGP 9.5 would default to 2.2.10).
// The editor also needs the Compose compiler plugin, which ships with Kotlin (same version).
buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.21")
    }
}

plugins {
    id("com.android.application") version "9.5.3" apply false
    id("com.android.library") version "9.5.3" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
}
