package com.kbs.murkaengine.editor.export

import android.content.pm.ApplicationInfo
import android.os.Build
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.project.ProjectLocation
import com.kbs.murkaengine.editor.project.RunMirror
import com.kbs.murkaengine.player.core.NativeBridge
import java.io.File
import java.io.IOException
import java.util.zip.ZipFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The steps of an export, in order (the progress sheet lists them). */
enum class ExportStep { Saving, Checking, Key, Packing, Engine, Signing }

/** What the export of a project is doing or did; null in [ExportRunner.state] = nothing. */
sealed interface ExportState {
    val projectId: String

    data class Running(
        override val projectId: String,
        val step: ExportStep,
        /** 0..1000 within [step] (Packing, Engine, Signing). */
        val permille: Int = 0,
        val cancelling: Boolean = false,
        val format: ExportFormat = ExportFormat.Apk,
    ) : ExportState

    /** The scripts have errors: nothing was built. */
    data class Problems(override val projectId: String, val diagnostics: List<Diagnostic>) : ExportState

    data class Failed(
        override val projectId: String,
        val error: ExportError,
        val keyId: String?,
        val format: ExportFormat = ExportFormat.Apk,
    ) : ExportState

    data class Done(override val projectId: String, val result: ApkResult) : ExportState
}

/** The state with the export's [format] (Running and Failed carry it for their titles). */
private fun ExportState.withFormat(format: ExportFormat): ExportState = when (this) {
    is ExportState.Running -> copy(format = format)
    is ExportState.Failed -> copy(format = format)
    else -> this
}

/**
 * Exports APKs and app bundles from the editor (docs/export.md §2, §13.2, §16): saves the
 * project, syncs the run mirror, checks the scripts, copies the player template (or the AAB
 * kit) out of the assets, makes the default key when needed, and calls murka-export over JNI with libmurka.so taken from the editor's
 * own installed APK. One export at a time; it runs in the app scope, so it survives rotations
 * and leaving the settings screen, and its [state] is shown again when the screen returns.
 */
class ExportRunner(private val app: EditorApplication) {
    val keys = KeyRegistry(File(app.noBackupFilesDir, "keys"))
    val passwords = PasswordCache()

    private val _state = MutableStateFlow<ExportState?>(null)
    val state: StateFlow<ExportState?> = _state.asStateFlow()

    private var job: Job? = null
    @Volatile
    private var handle: EngineBridge.ExportHandle? = null

    /** The format of the running (or last) export. */
    @Volatile
    private var format: ExportFormat = ExportFormat.Apk

    /** The editor is a debug build: its libmurka.so is the slower dev-profile engine (§5.2). */
    val editorDebuggable: Boolean
        get() = app.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0

    /** The phone runs 32-bit apps (64-bit-only phones cannot install an armeabi-v7a-only APK). */
    val phoneRuns32Bit: Boolean get() = Build.SUPPORTED_32_BIT_ABIS.isNotEmpty()

    /** The editor's installed APKs (base and splits): they hold `lib/<abi>/libmurka.so` (§5.2). */
    private fun libSources(): List<String> =
        listOf(app.applicationInfo.sourceDir) + app.applicationInfo.splitSourceDirs.orEmpty()

    /** The ABIs the editor can export (an editor installed from an AAB may have only one). */
    val availableAbis: Set<String> by lazy {
        libSources().flatMap { path ->
            runCatching { ZipFile(path).use { z -> ExportDialogRules.abisIn(z.entries().asSequence().map { it.name }) } }
                .getOrDefault(emptySet())
        }.toSet()
    }

    val running: Boolean get() = _state.value is ExportState.Running

    /** Hides a finished export's result (the sheet was closed). */
    fun dismiss() {
        if (_state.value !is ExportState.Running) _state.value = null
    }

    /**
     * Starts exporting [projectId] as [format] for [abis], signed with the key [keyId] (null =
     * the default key) opened with [passwords] (taken over and wiped; null for the default key).
     */
    fun start(projectId: String, format: ExportFormat, abis: List<String>, keyId: String?, passwords: KeyPasswords?) {
        if (running) {
            passwords?.wipe()
            return
        }
        this.format = format
        _state.value = ExportState.Running(projectId, ExportStep.Saving, format = format)
        // A new APK may have the old one's path: its install status starts fresh.
        ApkInstaller.reset()
        job = app.appScope.launch {
            _state.value = try {
                export(projectId, format, abis, keyId, passwords).withFormat(format)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                ExportState.Failed(projectId, ExportError("io", e.message ?: e.javaClass.simpleName), keyId, format)
            } finally {
                passwords?.wipe()
                handle = null
            }
        }
    }

    /** Stops the running export (its half-made APK is deleted). */
    fun cancel() {
        val s = _state.value as? ExportState.Running ?: return
        _state.value = s.copy(cancelling = true)
        val h = handle
        if (h != null) {
            EngineBridge.exportCancel(h)
        } else {
            // Not in Rust yet (saving, checking): stop right here.
            job?.cancel()
            _state.value = ExportState.Failed(s.projectId, ExportError("cancelled", ""), null, s.format)
        }
    }

    private fun step(projectId: String, step: ExportStep) {
        _state.value = ExportState.Running(projectId, step, format = format)
    }

    private suspend fun export(
        projectId: String,
        format: ExportFormat,
        abis: List<String>,
        keyId: String?,
        passwords: KeyPasswords?,
    ): ExportState {
        val entry = app.projects.entry(projectId)
            ?: return ExportState.Failed(projectId, ExportError("badProject", "the project is not in the list any more"), keyId)

        // 1. Changed files are saved first, like Run; Rust reads a real folder.
        val session = app.openSession(projectId)
        if (session != null && !session.save(quiet = true)) {
            return ExportState.Failed(projectId, ExportError("io", "the changed files could not be saved"), keyId)
        }
        val projectDir = session?.rustProjectDir() ?: when (entry.location) {
            ProjectLocation.Internal -> File(app.filesDir, "projects/$projectId")
            is ProjectLocation.Folder -> RunMirror(File(app.filesDir, "mirror/$projectId")).let { m ->
                m.sync(app.projects.storageFor(entry))
                m.dir
            }
        }

        // 2. murka check: errors stop the export (warnings do not).
        step(projectId, ExportStep.Checking)
        val check = EngineBridge.check(projectDir, emptyMap())
        check.failure?.let { return ExportState.Failed(projectId, ExportError("badProject", it), keyId) }
        if (check.errors > 0) return ExportState.Problems(projectId, check.diagnostics.filter { it.isError })

        // 3. The key (the default key is made on the first export without an own key).
        step(projectId, ExportStep.Key)
        val keyFile: File
        val alias: String?
        val store: CharArray
        val keyPassword: CharArray?
        if (keyId == null) {
            ensureDefaultKey()?.let { return ExportState.Failed(projectId, it, null) }
            keyFile = keys.defaultKeyFile
            alias = KeyRegistry.DEFAULT_ALIAS
            store = KeyRegistry.DEFAULT_PASSWORD.toCharArray()
            keyPassword = null
        } else {
            val key = keys.get(keyId)
                ?: return ExportState.Failed(projectId, ExportError("unsupportedKey", "the chosen key was deleted"), keyId)
            val p = passwords ?: return ExportState.Failed(projectId, ExportError("wrongPassword", ""), keyId)
            keyFile = keys.fileOf(key)
            alias = key.alias
            store = p.store.copyOf()
            keyPassword = p.key?.copyOf()
        }

        // 4. The template (or the AAB kit), the output folder, the request.
        val template = if (format == ExportFormat.Aab) {
            assetCopy(KIT_ASSET, "player-aab-kit.zip", "kit-stamp")
        } else {
            assetCopy(TEMPLATE_ASSET, "player-template.apk", "stamp")
        }
        val outputDir = File(app.cacheDir, "export/$projectId")
        withContext(Dispatchers.IO) {
            outputDir.listFiles()?.forEach { it.delete() }
        }
        val request = ExportRequest.write(
            project = projectDir,
            template = template,
            libs = libSources(),
            abis = abis,
            key = keyFile,
            alias = alias,
            outputDir = outputDir,
            defaultKey = keyId == null,
            format = format,
        )

        // 5. Build and sign (Rust), polling the progress meanwhile.
        step(projectId, ExportStep.Packing)
        val poll = app.appScope.launch {
            while (isActive) {
                delay(100)
                val h = handle ?: continue
                val code = EngineBridge.exportProgress(h)
                val current = _state.value as? ExportState.Running ?: continue
                val s = when (code / 10_000) {
                    NativeBridge.EXPORT_STAGE_ENGINE -> ExportStep.Engine
                    NativeBridge.EXPORT_STAGE_SIGNING, NativeBridge.EXPORT_STAGE_DONE -> ExportStep.Signing
                    else -> ExportStep.Packing
                }
                _state.value = current.copy(step = s, permille = code % 10_000)
            }
        }
        val answer = try {
            EngineBridge.export(request, store, keyPassword) { handle = it }
        } finally {
            poll.cancel()
            handle = null
        }
        return ExportAnswers.parseExport(answer).fold(
            onSuccess = { result ->
                // The password worked: no need to ask again in this session.
                if (keyId != null && passwords != null) this.passwords.put(keyId, passwords)
                ExportState.Done(projectId, result)
            },
            onFailure = {
                val e = it.exportError()
                if (keyId != null && (e.wrongPassword || e.keyPasswordNeeded)) this.passwords.forget(keyId)
                ExportState.Failed(projectId, e, keyId)
            },
        )
    }

    /** Makes the default key if it is missing; the error, or null when it is there. */
    private suspend fun ensureDefaultKey(): ExportError? {
        if (keys.defaultKeyFile.isFile) return null
        withContext(Dispatchers.IO) { keys.dir.mkdirs() }
        val answer = EngineBridge.keystoreCreate(
            keys.defaultKeyFile,
            KeyRegistry.DEFAULT_PASSWORD.toCharArray(),
            KeyRegistry.DEFAULT_ALIAS,
            KeyRegistry.DEFAULT_NAME,
            KeyRegistry.KEY_DAYS,
        )
        return ExportAnswers.parseKeys(answer).exceptionOrNull()?.exportError()
    }

    /**
     * The player template or the AAB kit ([asset]), copied out of the assets once per editor
     * install (an update brings a new one: the copy is refreshed when the install time changes).
     */
    private suspend fun assetCopy(asset: String, name: String, stampName: String): File = withContext(Dispatchers.IO) {
        val dir = File(app.cacheDir, "template")
        val file = File(dir, name)
        val stampFile = File(dir, stampName)
        @Suppress("DEPRECATION")
        val info = app.packageManager.getPackageInfo(app.packageName, 0)
        val stamp = "${info.lastUpdateTime}"
        if (!file.isFile || !stampFile.isFile || stampFile.readText() != stamp) {
            dir.mkdirs()
            val tmp = File(dir, "$name.part")
            app.assets.open(asset).use { input -> tmp.outputStream().use { input.copyTo(it) } }
            if (!tmp.renameTo(file)) throw IOException("cannot copy $asset")
            stampFile.writeText(stamp)
        }
        file
    }

    // ---- keys -------------------------------------------------------------------------------

    /**
     * Makes a new key (RSA 2048, PKCS#12, 10 000 days) and adds it to the list; [password] is
     * taken over (cached for the session, then wiped).
     */
    suspend fun createKey(ownerName: String, alias: String, password: CharArray): Result<KeyEntry> {
        val (id, file) = withContext(Dispatchers.IO) { keys.newKeyFile("p12") }
        val cached = KeyPasswords(password.copyOf())
        try {
            val answer = EngineBridge.keystoreCreate(file, password, alias, ownerName.trim(), KeyRegistry.KEY_DAYS)
            val (format, infos) = ExportAnswers.parseKeys(answer).getOrElse { return Result.failure(it) }
            val info = infos.firstOrNull() ?: return Result.failure(ExportFailure(ExportError("io", "the new key file is empty")))
            val entry = KeyEntry(
                id = id,
                name = ownerName.trim().ifEmpty { info.subject.removePrefix("CN=") },
                file = file.name,
                format = format,
                alias = info.alias,
                subject = info.subject,
                notAfter = info.notAfter,
                sha256 = info.sha256,
                created = System.currentTimeMillis(),
            )
            withContext(Dispatchers.IO) { keys.add(entry) }
            passwords.put(id, cached)
            return Result.success(entry)
        } catch (e: Exception) {
            withContext(Dispatchers.IO) { keys.discard(file) }
            return Result.failure(e)
        } finally {
            cached.wipe()
        }
    }

    /** The keys of a key file opened with [password] (wiped here). */
    suspend fun inspect(file: File, password: CharArray): Result<Pair<String, List<KeyInfo>>> =
        ExportAnswers.parseKeys(EngineBridge.keystoreInspect(file, password))

    /** Deletes a key: its file, its list entry and its cached password. */
    suspend fun deleteKey(id: String) {
        withContext(Dispatchers.IO) { keys.remove(id) }
        passwords.forget(id)
    }

    companion object {
        const val TEMPLATE_ASSET = "player/player-template.apk"
        const val KIT_ASSET = "player/player-aab-kit.zip"
    }
}
