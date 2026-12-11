package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.PackageName
import com.kbs.murkaengine.editor.project.assignment
import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.str
import com.kbs.murkaengine.editor.util.strings
import java.io.File

/**
 * What an export makes (docs/export.md §13.3, §16): an APK to install and share, or an app
 * bundle (AAB) to upload to Google Play, which cannot be installed directly.
 */
enum class ExportFormat(
    /** The value of `format` in the `mexport 1` request. */
    val requestName: String,
    val extension: String,
    /** The MIME type for "Save to…" and "Share" (AAB has no registered one). */
    val mime: String,
    /** Android installs it (the result sheet offers Install). */
    val installable: Boolean,
) {
    Apk("apk", "apk", "application/vnd.android.package-archive", true),
    Aab("aab", "aab", "application/octet-stream", false),
    ;

    companion object {
        fun fromName(name: String?): ExportFormat? = entries.firstOrNull { it.name == name || it.requestName == name }
    }
}

/** The ABI choice of the Export APK / AAB dialog (docs/export.md §13.3). */
enum class AbiChoice(val abis: List<String>) {
    Arm64(listOf(ARM64)),
    Armv7(listOf(ARMV7)),
    Both(listOf(ARM64, ARMV7)),
    ;

    companion object {
        fun fromName(name: String?): AbiChoice? = entries.firstOrNull { it.name == name }
    }
}

const val ARM64 = "arm64-v8a"
const val ARMV7 = "armeabi-v7a"

/** A note under the ABI choice. */
enum class AbiNote {
    None,

    /** armeabi-v7a alone: Google Play needs arm64-v8a, many new phones are 64-bit only. */
    Armv7Only,

    /** armeabi-v7a alone on a 64-bit-only phone: the APK will not install here. */
    Armv7NotThisPhone,
}

/** The pure rules of the Export APK dialog (JVM-tested). */
object ExportDialogRules {
    /** A choice is possible when the editor's APK has every ABI of it. */
    fun enabled(choice: AbiChoice, available: Set<String>): Boolean = available.containsAll(choice.abis)

    /**
     * The first choice: the one remembered from the last export (any project), else Both;
     * a choice the editor cannot build falls back to one it can.
     */
    fun initial(remembered: AbiChoice?, available: Set<String>): AbiChoice =
        remembered?.takeIf { enabled(it, available) }
            ?: AbiChoice.Both.takeIf { enabled(it, available) }
            ?: AbiChoice.entries.firstOrNull { enabled(it, available) }
            ?: AbiChoice.Arm64

    fun note(choice: AbiChoice, phoneRuns32Bit: Boolean, format: ExportFormat = ExportFormat.Apk): AbiNote = when {
        choice != AbiChoice.Armv7 -> AbiNote.None
        // A bundle is never installed on this phone: only Google Play's 64-bit rule matters.
        phoneRuns32Bit || format == ExportFormat.Aab -> AbiNote.Armv7Only
        else -> AbiNote.Armv7NotThisPhone
    }

    /**
     * A bundle signed with the default key: Google Play would take that key as the game's
     * upload key, which every MurkaEngine install can make again.
     */
    fun defaultKeyNote(format: ExportFormat, ownKey: Boolean): Boolean = format == ExportFormat.Aab && !ownKey

    /** ABIs that have `lib/<abi>/libmurka.so` among [entryNames] (the editor APK's entries). */
    fun abisIn(entryNames: Sequence<String>): Set<String> = entryNames.mapNotNull { name ->
        listOf(ARM64, ARMV7).firstOrNull { name == "lib/$it/libmurka.so" }
    }.toSet()
}

/** The `mexport 1` request of `NativeBridge.exportRun` (murka-android `export.rs`). */
object ExportRequest {
    fun write(
        project: File,
        template: File,
        libs: List<String>,
        abis: List<String>,
        key: File,
        alias: String?,
        outputDir: File,
        defaultKey: Boolean,
        format: ExportFormat = ExportFormat.Apk,
    ): String = buildString {
        fun put(name: String, value: DataValue) {
            append(assignment(name, value)).append('\n')
        }
        append("mexport 1\n\n")
        put("project", DataValue.Str(project.absolutePath))
        put("template", DataValue.Str(template.absolutePath))
        put("libs", DataValue.ListValue(libs.map { DataValue.Str(it) }))
        put("abis", DataValue.ListValue(abis.map { DataValue.Str(it) }))
        put("key", DataValue.Str(key.absolutePath))
        if (alias != null) put("alias", DataValue.Str(alias))
        put("outputDir", DataValue.Str(outputDir.absolutePath))
        put("defaultKey", DataValue.Bool(defaultKey))
        // Left out for APKs: the request stays what it was before app bundles.
        if (format != ExportFormat.Apk) put("format", DataValue.Str(format.requestName))
    }
}

/** What an exported APK or app bundle is. */
data class ApkResult(
    val file: File,
    val format: ExportFormat,
    val size: Long,
    val packageName: String,
    val name: String,
    val versionName: String,
    val versionCode: Long,
    val abis: List<String>,
    val certSha256: String,
    val warnings: List<ExportWarning>,
)

/**
 * A warning of a finished export: its [kind] (`examplePackage`, `javaKeywordPackage`,
 * `uppercasePackage`, `noIcon`, `no64Bit`; empty from an older engine) and the CLI's [message]. The
 * editor shows its own text for the kinds it knows (the CLI's texts point at project.mproj).
 */
data class ExportWarning(val kind: String, val message: String)

/** What the result sheet says for an [ExportWarning] (the editor's own strings). */
sealed interface WarningText {
    /** No icon: set one in Project settings → Game icon. */
    data object NoIcon : WarningText

    /** A bundle without arm64-v8a: Google Play refuses it. */
    data object No64Bit : WarningText
    data object ExamplePackage : WarningText
    data class JavaKeyword(val word: String) : WarningText
    data object Uppercase : WarningText

    /** A kind the editor has no text for: the engine's message, starting with a capital. */
    data class Plain(val text: String) : WarningText

    companion object {
        fun of(warning: ExportWarning, packageName: String): WarningText = when (warning.kind) {
            "noIcon" -> NoIcon
            "no64Bit" -> No64Bit
            "examplePackage" -> ExamplePackage
            "uppercasePackage" -> Uppercase
            "javaKeywordPackage" -> PackageName.check(packageName).warnings
                .firstNotNullOfOrNull { (it as? PackageName.Warning.JavaKeyword)?.word }
                ?.let(::JavaKeyword)
                ?: plain(warning.message)
            else -> plain(warning.message)
        }

        private fun plain(message: String) = Plain(message.replaceFirstChar { it.uppercaseChar() })
    }
}

/** An export or key error: the engine's kind, message and hints (the error-hints rule). */
data class ExportError(
    val kind: String,
    val message: String,
    val hints: List<String> = emptyList(),
    /** The key names of the file (kind "aliasNotFound"). */
    val aliases: List<String> = emptyList(),
) {
    val wrongPassword: Boolean get() = kind == "wrongPassword"
    val keyPasswordNeeded: Boolean get() = kind == "keyPasswordNeeded"
    val cancelled: Boolean get() = kind == "cancelled"
}

/** The JSON answers of `exportRun`, `keystoreInspect` and `keystoreCreate`. */
object ExportAnswers {
    @Suppress("UNCHECKED_CAST")
    private fun root(json: String): Map<String, Any?>? = try {
        MiniJson.parse(json) as? Map<String, Any?>
    } catch (_: MiniJson.ParseException) {
        null
    }

    private fun error(r: Map<String, Any?>): ExportError = ExportError(
        kind = r.str("kind").ifEmpty { "io" },
        message = r.str("message"),
        hints = r.strings("hints"),
        aliases = r.strings("aliases"),
    )

    private fun unreadable(json: String) = ExportError("io", AppStrings.get(R.string.engine_answer_unreadable_detail, json.take(200)))

    fun parseExport(json: String): Result<ApkResult> {
        val r = root(json) ?: return failure(unreadable(json))
        if (r["ok"] != true) return failure(error(r))
        return Result.success(
            ApkResult(
                file = File(r.str("output")),
                format = ExportFormat.fromName(r.str("format")) ?: ExportFormat.Apk,
                size = (r["size"] as? Number)?.toLong() ?: 0L,
                packageName = r.str("package"),
                name = r.str("name"),
                versionName = r.str("versionName"),
                versionCode = (r["versionCode"] as? Number)?.toLong() ?: 0L,
                abis = r.strings("abis"),
                certSha256 = r.str("certSha256"),
                warnings = r.strings("warnings").let { texts ->
                    val kinds = r.strings("warningKinds")
                    texts.mapIndexed { i, text -> ExportWarning(kinds.getOrElse(i) { "" }, text) }
                },
            ),
        )
    }

    /** `{ok:true, format, keys}`: the format and the keys. */
    fun parseKeys(json: String): Result<Pair<String, List<KeyInfo>>> {
        val r = root(json) ?: return failure(unreadable(json))
        if (r["ok"] != true) return failure(error(r))
        return Result.success(r.str("format") to KeyRegistry.parseKeys(r))
    }

    private fun failure(e: ExportError) = Result.failure<Nothing>(ExportFailure(e))
}

/** An [ExportError] as an exception (for [Result]). */
class ExportFailure(val error: ExportError) : Exception(error.message)

/** The error of a failed [Result] of [ExportAnswers]. */
fun Throwable.exportError(): ExportError = (this as? ExportFailure)?.error ?: ExportError("io", message ?: javaClass.simpleName)
