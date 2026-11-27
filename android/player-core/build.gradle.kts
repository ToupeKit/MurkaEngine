// player-core: the Android side of the game player (docs/ARCHITECTURE.md §13.1).
// PlayerActivity, the GLSurfaceView glue and the JNI bridge, plus libmurka.so for both ABIs,
// built from the Rust workspace in ../engine by cargo-ndk (task cargoNdk<Variant>).

import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.library")
}

/** ABIs of the engine (CLAUDE.md): 64- and 32-bit ARM. */
val engineAbis = listOf("arm64-v8a", "armeabi-v7a")
val engineMinSdk = 26
/** The NDK that tools/check.sh uses too (installed with sdkmanager). */
val engineNdk = "27.2.12479018"

android {
    namespace = "com.kbs.murkaengine.player.core"
    compileSdk = 36
    ndkVersion = engineNdk

    defaultConfig {
        minSdk = engineMinSdk
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

/**
 * Builds libmurka.so with `cargo ndk` for every engine ABI into [outputDir]/<abi>/.
 * Cargo decides what to rebuild; Gradle skips the task while no engine source changed.
 */
abstract class CargoNdkBuild : DefaultTask() {
    /** The Rust workspace (engine/). */
    @get:Internal
    abstract val workspace: DirectoryProperty

    /** Sources that affect the library (crates, manifests, lock file, cargo config). */
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Input
    abstract val release: Property<Boolean>

    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val platform: Property<Int>

    @get:Input
    abstract val ndkPath: Property<String>

    @get:OutputDirectory
    abstract val outputDir: DirectoryProperty

    @get:Inject
    abstract val exec: ExecOperations

    @TaskAction
    fun build() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
        val home = System.getProperty("user.home")
        val cargoBin = File(home, ".cargo/bin")
        val args = mutableListOf("ndk", "--platform", platform.get().toString())
        abis.get().forEach { args += listOf("-t", it) }
        args += listOf("-o", out.absolutePath, "build", "-p", "murka-android")
        if (release.get()) args += "--release"
        exec.exec {
            workingDir = workspace.get().asFile
            executable = File(cargoBin, "cargo").takeIf { it.canExecute() }?.path ?: "cargo"
            args(args)
            environment("ANDROID_NDK_HOME", ndkPath.get())
            // Gradle may run without the login shell's PATH (IDE launches).
            environment("PATH", cargoBin.path + File.pathSeparator + (System.getenv("PATH") ?: ""))
            // Incremental artifacts cost a lot of disk and do not help a cross build much.
            environment("CARGO_INCREMENTAL", "0")
        }
    }
}

val engineDir = rootProject.layout.projectDirectory.dir("../engine")

androidComponents {
    val ndkDir = sdkComponents.ndkDirectory
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val cargo = tasks.register<CargoNdkBuild>("cargoNdk$name") {
            group = "build"
            description = "Builds libmurka.so (${engineAbis.joinToString()}) with cargo-ndk."
            workspace.set(engineDir)
            sources.from(
                engineDir.dir("crates").asFileTree.matching {
                    exclude("murka-cli/**", "*/tests/**")
                },
                engineDir.file("Cargo.toml"),
                engineDir.file("Cargo.lock"),
                engineDir.file(".cargo/config.toml"),
            )
            release.set(variant.buildType == "release")
            abis.set(engineAbis)
            platform.set(engineMinSdk)
            ndkPath.set(ndkDir.map { it.asFile.absolutePath })
            outputDir.set(layout.buildDirectory.dir("rust/${variant.name}"))
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargo, CargoNdkBuild::outputDir)
    }
}
