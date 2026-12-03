package com.kbs.murkaengine.editor.workspace

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.engine.CheckResult
import com.kbs.murkaengine.editor.engine.ConsoleKind
import com.kbs.murkaengine.editor.engine.ConsoleLine
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.engine.ErrorReport
import com.kbs.murkaengine.editor.engine.RunLogReader
import com.kbs.murkaengine.editor.engine.RunOutput
import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.MprojDocument
import com.kbs.murkaengine.editor.project.Orientation
import com.kbs.murkaengine.editor.project.ProjectFiles
import com.kbs.murkaengine.editor.project.ProjectLocation
import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.project.ProjectStorage
import com.kbs.murkaengine.editor.project.RunMirror
import com.kbs.murkaengine.editor.project.TreeItem
import com.kbs.murkaengine.editor.project.readText
import com.kbs.murkaengine.editor.project.writeText
import com.kbs.murkaengine.player.core.PlayerActivity
import io.github.rosemoe.sora.text.Content
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * A file open in the code editor. [content] is Sora's text model: it keeps the text, the
 * cursor and the undo history while another file is shown. [savedText] is what is on disk.
 */
class OpenDoc(val path: String, var savedText: String, content: Content) {
    var content: Content by mutableStateOf(content)
    var modified by mutableStateOf(false)

    /** Grows with every edit; saves and autosaves remember the version they wrote. */
    var version = 0L
    var autosavedVersion = 0L

    fun text(): String = content.toString()
}

/** A place the editor should show (after a run error, or a tap in the console). */
data class Jump(val path: String, val line: Int, val col: Int)

/** Messages for the snackbar; [console] adds a "Console" action. */
data class UiMessage(val text: Message, val arg: String = "", val console: Boolean = false)

enum class Message {
    SaveFailed, NotText, FileOpenFailed, FileExists, InvalidName, OpFailed, Saved, Imported,
    RunError, RunCrashed, RunFailed, Recovered,
}

/**
 * Everything about one open project in the editor (docs/editor-ui.md "Code editor"): open
 * files, the file tree, diagnostics, saving and autosaving, runs and their console. It lives
 * in [EditorApplication.sessions] while the project is open, so it survives going to the
 * settings screens and configuration changes; process death is covered by the autosave.
 */
class WorkspaceSession(private val app: EditorApplication, val projectId: String) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val filesDir = app.filesDir
    private val entry = app.projects.entry(projectId)
    val storage: ProjectStorage? = entry?.let(app.projects::storageFor)
    private val mirror: RunMirror? =
        if (entry?.location is ProjectLocation.Folder) RunMirror(File(filesDir, "mirror/$projectId")) else null

    /** The real folder Rust reads: the project itself, or the run mirror of a folder project. */
    private val projectDir: File = mirror?.dir ?: File(filesDir, "projects/$projectId")
    val autosave = AutosaveStore(File(filesDir, "autosave/$projectId"))
    private val runLog = File(filesDir, "runs/$projectId/run.log")
    private val saveLock = Mutex()
    private var mirrorStale = true

    var loading by mutableStateOf(true)
        private set
    var openError by mutableStateOf<String?>(null)
        private set
    var projectName by mutableStateOf(entry?.name ?: "")
        private set
    var tree by mutableStateOf<List<TreeItem>>(emptyList())
        private set
    var expanded by mutableStateOf(setOf<String>())
        private set
    val docs = mutableStateMapOf<String, OpenDoc>()
    var currentPath by mutableStateOf<String?>(null)
        private set
    var check by mutableStateOf(CheckResult.Empty)
        private set
    var runOutput by mutableStateOf<RunOutput?>(null)
        private set

    /** The error of the last run, shown as a marker in its file until that file changes. */
    var runError by mutableStateOf<ErrorReport?>(null)
        private set
    var recovery by mutableStateOf<AutosaveDecision.Ask?>(null)
        private set
    var pendingJump by mutableStateOf<Jump?>(null)
    var saving by mutableStateOf(false)
        private set

    /** The extension of new scripts (`.murka` or `.mpl`, project.mproj). */
    var scriptExtension = ".murka"
        private set
    private var orientation = Orientation.Landscape
    private var mainScript: String? = null

    private val messageChannel = Channel<UiMessage>(Channel.BUFFERED)
    val messages = messageChannel.receiveAsFlow()
    private var checkJob: Job? = null
    private var runPending = false

    val current: OpenDoc? get() = currentPath?.let { docs[it] }
    val dirty: Boolean get() = docs.values.any { it.modified }
    val dirtyFiles: List<String> get() = docs.values.filter { it.modified }.map { it.path }.sorted()

    private fun message(m: Message, arg: String = "", console: Boolean = false) {
        messageChannel.trySend(UiMessage(m, arg, console))
    }

    fun start() {
        scope.launch { open() }
        scope.launch {
            while (isActive) {
                delay(AutosavePolicy.INTERVAL_MS)
                autosaveNow()
            }
        }
    }

    fun close() {
        scope.cancel()
    }

    private suspend fun open() {
        val storage = storage
        if (storage == null) {
            openError = "not in the project list"
            loading = false
            return
        }
        try {
            val doc = MprojDocument.parse(storage.readText(MprojDocument.FILE_NAME))
            projectName = doc.name ?: projectName
            scriptExtension = doc.scriptExtension?.takeIf { it == ".murka" || it == ".mpl" } ?: ".murka"
            orientation = doc.orientation
            mainScript = mainScriptOf(doc)
            syncMirror()
            refreshTree()
            checkAutosave()
            val first = mainScript?.takeIf { storage.stat(it) != null }
                ?: tree.firstOrNull { !it.entry.isDirectory && ProjectFiles.isScript(it.entry.name) }?.entry?.path
            first?.let { openFile(it) }
            loadRunLog(jump = false)
        } catch (e: Exception) {
            openError = e.message ?: e.javaClass.simpleName
        } finally {
            loading = false
        }
    }

    /** The script of the main scene (`scenes.<mainScene>.script`), if the manifest has one. */
    private fun mainScriptOf(doc: MprojDocument): String? {
        val main = doc.string("mainScene") ?: return null
        val scene = doc.map("scenes")?.get(main) as? DataValue.MapValue ?: return null
        return (scene["script"] as? DataValue.Res)?.path
    }

    // ---- files -----------------------------------------------------------------------------

    suspend fun refreshTree() {
        val s = storage ?: return
        tree = ProjectFiles.tree(s, expanded)
    }

    fun toggleFolder(path: String) {
        expanded = if (path in expanded) expanded - path else expanded + path
        scope.launch { refreshTree() }
    }

    /** Reads [bytes] as UTF-8 text, or null for binary data. */
    private fun decodeText(bytes: ByteArray): String? = try {
        Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes)).toString()
            .takeIf { '\u0000' !in it }
    } catch (_: CharacterCodingException) {
        null
    }

    suspend fun openFile(path: String) {
        docs[path]?.let {
            currentPath = path
            return
        }
        val s = storage ?: return
        if (!ProjectFiles.isText(ProjectPaths.name(path))) {
            message(Message.NotText, ProjectPaths.name(path))
            return
        }
        val bytes = try {
            s.read(path)
        } catch (e: IOException) {
            message(Message.FileOpenFailed, e.message ?: path)
            return
        }
        val text = withContext(Dispatchers.Default) { decodeText(bytes) }
        if (text == null) {
            message(Message.NotText, ProjectPaths.name(path))
            return
        }
        docs[path] = OpenDoc(path, text, Content(text))
        currentPath = path
        scheduleCheck(0)
    }

    /** Called by the editor view for every edit of the shown file. */
    fun onEdited(doc: OpenDoc) {
        doc.version++
        doc.modified = true
        if (runError?.file == doc.path) runError = null
        scheduleCheck()
    }

    fun createFile(dir: String, name: String) = fileOp {
        val s = storage ?: return@fileOp
        val fileName = ProjectFiles.withScriptExtension(name, scriptExtension)
        if (!ProjectPaths.isValidName(fileName)) return@fileOp message(Message.InvalidName, fileName)
        val path = ProjectPaths.join(dir, fileName)
        if (exists(dir, fileName)) return@fileOp message(Message.FileExists, fileName)
        s.writeText(path, "")
        if (dir.isNotEmpty()) expanded = expanded + dir
        afterTreeChange()
        openFile(path)
    }

    fun createFolder(dir: String, name: String) = fileOp {
        val s = storage ?: return@fileOp
        if (!ProjectPaths.isValidName(name.trim())) return@fileOp message(Message.InvalidName, name)
        if (exists(dir, name.trim())) return@fileOp message(Message.FileExists, name.trim())
        val path = ProjectPaths.join(dir, name.trim())
        s.createDirectory(path)
        expanded = expanded + path + dir
        afterTreeChange()
    }

    fun rename(path: String, newName: String) = fileOp {
        val s = storage ?: return@fileOp
        val name = newName.trim()
        if (!ProjectPaths.isValidName(name)) return@fileOp message(Message.InvalidName, name)
        val parent = ProjectPaths.parent(path)
        // Another file with this name (a change of case only is a rename of the same file).
        if (!name.equals(ProjectPaths.name(path), ignoreCase = true) && exists(parent, name)) {
            return@fileOp message(Message.FileExists, name)
        }
        val newPath = s.rename(path, name)
        // Open files inside keep their text, cursor and unsaved changes under the new path.
        for (old in docs.keys.toList()) {
            if (old == path || old.startsWith("$path/")) {
                val d = docs.remove(old) ?: continue
                val moved = newPath + old.removePrefix(path)
                docs[moved] = OpenDoc(moved, d.savedText, d.content).also {
                    it.modified = d.modified
                    it.version = d.version
                }
                if (currentPath == old) currentPath = moved
            }
        }
        expanded = expanded.map { if (it == path || it.startsWith("$path/")) newPath + it.removePrefix(path) else it }.toSet()
        afterTreeChange()
    }

    fun delete(path: String) = fileOp {
        val s = storage ?: return@fileOp
        s.delete(path)
        for (old in docs.keys.toList()) {
            if (old == path || old.startsWith("$path/")) {
                docs.remove(old)
                if (currentPath == old) currentPath = null
            }
        }
        if (currentPath == null) currentPath = docs.keys.firstOrNull()
        afterTreeChange()
    }

    private suspend fun exists(dir: String, name: String): Boolean =
        storage?.list(dir)?.any { it.name.equals(name, ignoreCase = true) } == true

    private suspend fun afterTreeChange() {
        mirrorStale = true
        refreshTree()
        scheduleCheck(0)
    }

    private fun fileOp(block: suspend () -> Unit) {
        scope.launch {
            try {
                block()
            } catch (e: Exception) {
                message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
                runCatching { refreshTree() }
            }
        }
    }

    // ---- resource import -------------------------------------------------------------------

    /** A file picked for import, waiting for the user to confirm its name and folder. */
    data class ImportRequest(val uri: Uri, val name: String, val mime: String?, val folder: String)

    suspend fun prepareImport(uri: Uri): ImportRequest? = withContext(Dispatchers.IO) {
        val resolver = app.contentResolver
        val displayName = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null }
        }.getOrNull() ?: uri.lastPathSegment
        val mime = resolver.getType(uri)
        val name = ProjectFiles.cleanImportName(displayName)
        ImportRequest(uri, name, mime, ProjectFiles.suggestedFolder(name, mime))
    }

    /** True when `<folder>/<name>` already exists (the dialog offers to replace or keep both). */
    suspend fun importConflict(folder: String, name: String): Boolean = try {
        exists(folder, name)
    } catch (_: IOException) {
        false
    }

    fun import(request: ImportRequest, folder: String, name: String, replace: Boolean) = fileOp {
        val s = storage ?: return@fileOp
        val cleanFolder = ProjectPaths.normalize(folder.trim().trim('/'))
        val cleanName = ProjectFiles.cleanImportName(name)
        if (!ProjectPaths.isValidName(cleanName)) return@fileOp message(Message.InvalidName, cleanName)
        val data = withContext(Dispatchers.IO) {
            app.contentResolver.openInputStream(request.uri)?.use { it.readBytes() }
                ?: throw IOException("cannot read the file")
        }
        val path = if (replace) {
            if (cleanFolder.isNotEmpty()) s.createDirectory(cleanFolder)
            val existing = s.list(cleanFolder).firstOrNull { it.name.equals(cleanName, ignoreCase = true) }
            val target = ProjectPaths.join(cleanFolder, existing?.name ?: cleanName)
            s.write(target, data)
            target
        } else {
            ProjectFiles.importFile(s, cleanFolder, cleanName, data)
        }
        if (cleanFolder.isNotEmpty()) expanded = expanded + cleanFolder
        afterTreeChange()
        message(Message.Imported, path)
    }

    // ---- checks ----------------------------------------------------------------------------

    /** Re-checks the project [delayMs] after the last edit (debounced). */
    fun scheduleCheck(delayMs: Long = CHECK_DELAY_MS) {
        checkJob?.cancel()
        checkJob = scope.launch {
            delay(delayMs)
            runCheck()
        }
    }

    private suspend fun runCheck() {
        try {
            syncMirror()
        } catch (_: Exception) {
            // The check then sees the mirror as it was; the next sync tries again.
        }
        val overlays = docs.values.filter { it.modified }.associate { it.path to it.text() }
        check = EngineBridge.check(projectDir, overlays)
    }

    /** The diagnostics of a file: the check's plus the last run's error. */
    fun diagnosticsFor(path: String): List<Diagnostic> {
        val list = check.forFile(path)
        val e = runError
        return if (e != null && e.file == path && e.line > 0) {
            list + Diagnostic(e.file, e.line, e.col.coerceAtLeast(1), -1, true, e.message, e.hints)
        } else {
            list
        }
    }

    private suspend fun syncMirror() {
        val m = mirror ?: return
        val s = storage ?: return
        if (mirrorStale) {
            m.sync(s)
            mirrorStale = false
        }
    }

    // ---- saving ----------------------------------------------------------------------------

    /**
     * Saves every changed file (docs/editor-ui.md "Saving"). The texts are first written as an
     * autosave snapshot, then into the project, then the save is recorded and the snapshot
     * deleted: if the phone dies in the middle, the next open finds the snapshot and offers it.
     */
    suspend fun save(quiet: Boolean = false): Boolean = saveLock.withLock {
        val s = storage ?: return@withLock false
        val changed = docs.values.filter { it.modified }
        if (changed.isEmpty()) return@withLock true
        saving = true
        try {
            val texts = changed.associate { it.path to it.text() }
            val versions = changed.associate { it.path to it.version }
            val snapshotTime = withContext(Dispatchers.IO) { autosave.write(texts) }
            for ((path, text) in texts) {
                val bytes = text.toByteArray(Charsets.UTF_8)
                s.write(path, bytes)
                mirror?.put(path, bytes, s.stat(path)?.lastModified ?: 0L)
            }
            withContext(Dispatchers.IO) {
                autosave.markManualSave(maxOf(System.currentTimeMillis(), snapshotTime))
                autosave.clear()
            }
            for (d in changed) {
                d.savedText = texts.getValue(d.path)
                // An edit made while saving stays unsaved.
                if (d.version == versions[d.path]) d.modified = false
                d.autosavedVersion = d.version
            }
            if (!quiet) message(Message.Saved)
            true
        } catch (e: Exception) {
            message(Message.SaveFailed, e.message ?: e.javaClass.simpleName)
            false
        } finally {
            saving = false
        }
    }

    /**
     * Writes the unsaved texts into the autosave (every 2 minutes, and when the app goes to
     * the background); never touches the project files.
     */
    suspend fun autosaveNow() = saveLock.withLock {
        val changed = docs.values.filter { it.modified }
        if (changed.none { it.version != it.autosavedVersion }) return@withLock
        val texts = changed.associate { it.path to it.text() }
        val versions = changed.associate { it.path to it.version }
        try {
            withContext(Dispatchers.IO) { autosave.write(texts) }
            for (d in changed) d.autosavedVersion = versions.getValue(d.path)
        } catch (_: IOException) {
            // Storage full or similar: the next tick tries again; the texts are in memory.
        }
    }

    /** Leaving without saving: the changes and their autosave are dropped. */
    suspend fun discardChanges() = saveLock.withLock {
        withContext(Dispatchers.IO) { autosave.clear() }
        for (d in docs.values) d.modified = false
    }

    private suspend fun checkAutosave() {
        val s = storage ?: return
        val snapshot = withContext(Dispatchers.IO) { autosave.load() }
        val onDisk = snapshot?.files?.keys?.associateWith { path ->
            try {
                s.readText(path)
            } catch (_: IOException) {
                null
            }
        }.orEmpty()
        when (val d = AutosavePolicy.decide(snapshot, autosave.lastManualSave(), onDisk)) {
            AutosaveDecision.None -> Unit
            AutosaveDecision.Discard -> withContext(Dispatchers.IO) { autosave.clear() }
            is AutosaveDecision.Ask -> recovery = d
        }
    }

    /** "Last manual save": the autosave is deleted. */
    fun keepManualSave() {
        recovery = null
        scope.launch { withContext(Dispatchers.IO) { autosave.clear() } }
    }

    /** "Last autosave": its texts replace the manual save in the project, then it is deleted. */
    fun restoreAutosave() {
        val ask = recovery ?: return
        recovery = null
        scope.launch {
            saveLock.withLock {
                val s = storage ?: return@withLock
                try {
                    for ((path, text) in ask.snapshot.files) {
                        val bytes = text.toByteArray(Charsets.UTF_8)
                        s.write(path, bytes)
                        mirror?.put(path, bytes, s.stat(path)?.lastModified ?: 0L)
                        docs[path]?.let { d ->
                            d.content = Content(text)
                            d.savedText = text
                            d.modified = false
                        }
                    }
                    withContext(Dispatchers.IO) {
                        autosave.markManualSave(maxOf(System.currentTimeMillis(), ask.snapshot.time))
                        autosave.clear()
                    }
                    mirrorStale = true
                    message(Message.Recovered)
                } catch (e: Exception) {
                    message(Message.SaveFailed, e.message ?: e.javaClass.simpleName)
                }
            }
            refreshTree()
            scheduleCheck(0)
        }
    }

    // ---- runs ------------------------------------------------------------------------------

    /**
     * Prepares a run: saves the changed files first (the game runs exactly what is in the
     * project, like export would), syncs the run mirror of a folder project, and returns the
     * Intent of PlayerActivity in the `:game` process. Null when saving failed.
     */
    suspend fun prepareRun(): Intent? {
        if (!save(quiet = true)) return null
        return try {
            // Project settings may have changed the orientation since the project opened.
            storage?.let { s ->
                runCatching { MprojDocument.parse(s.readText(MprojDocument.FILE_NAME)) }.getOrNull()?.let {
                    orientation = it.orientation
                    scriptExtension = it.scriptExtension?.takeIf { e -> e == ".murka" || e == ".mpl" } ?: scriptExtension
                }
            }
            mirror?.let { m -> storage?.let { m.sync(it) } }
            mirrorStale = false
            val saves = File(filesDir, "run-saves/$projectId")
            withContext(Dispatchers.IO) {
                runLog.parentFile?.mkdirs()
                runLog.delete()
                saves.mkdirs()
            }
            runPending = true
            Intent(app, PlayerActivity::class.java)
                .putExtra(PlayerActivity.EXTRA_EDITOR_RUN, true)
                .putExtra(PlayerActivity.EXTRA_PROJECT_DIR, projectDir.absolutePath)
                .putExtra(PlayerActivity.EXTRA_SAVE_DIR, saves.absolutePath)
                .putExtra(PlayerActivity.EXTRA_LOG_FILE, runLog.absolutePath)
                .putExtra(PlayerActivity.EXTRA_ORIENTATION, orientation.id)
        } catch (e: Exception) {
            message(Message.RunFailed, e.message ?: e.javaClass.simpleName)
            null
        }
    }

    /** The editor is back in front: after a run, read its log and show where it failed. */
    fun onResumed() {
        if (runPending) {
            runPending = false
            scope.launch { loadRunLog(jump = true) }
        } else if (mirror != null) {
            // Other apps may have changed the folder (no change notifications, §11.4).
            mirrorStale = true
            scope.launch { refreshTree() }
        }
    }

    private suspend fun loadRunLog(jump: Boolean) {
        val text = withContext(Dispatchers.IO) { if (runLog.isFile) runLog.readText() else null } ?: return
        var out = RunLogReader.parse(text)
        if (out.started && !out.ended && out.error == null && jump) {
            out = out.copy(lines = out.lines + ConsoleLine(ConsoleKind.Error, app.getString(R.string.console_crash)))
            message(Message.RunCrashed, console = true)
        }
        runOutput = out
        val e = out.error ?: return
        if (!jump) return
        runError = e
        if (e.file.isNotEmpty() && e.line > 0) {
            openFile(e.file)
            pendingJump = Jump(e.file, e.line, e.col)
        }
        message(Message.RunError, e.message, console = true)
    }

    fun clearConsole() {
        runOutput = null
        scope.launch(Dispatchers.IO) { runLog.delete() }
    }

    /** Opens a file and shows a place in it (console and problem list taps). */
    fun jumpTo(path: String, line: Int, col: Int) {
        scope.launch {
            openFile(path)
            if (docs.containsKey(path)) pendingJump = Jump(path, line, col)
        }
    }

    companion object {
        const val CHECK_DELAY_MS = 700L
    }
}
