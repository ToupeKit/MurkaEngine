package com.kbs.murkaengine.editor.workspace

import com.kbs.murkaengine.editor.settings.AppLocale
import com.kbs.murkaengine.editor.util.AppStrings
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
import com.kbs.murkaengine.editor.engine.readRunLogSettled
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
import com.kbs.murkaengine.editor.scene.CopiedObject
import com.kbs.murkaengine.editor.scene.EditVersions
import com.kbs.murkaengine.editor.scene.FileChange
import com.kbs.murkaengine.editor.collision.CollisionEditorState
import com.kbs.murkaengine.editor.scene.SceneEditorState
import com.kbs.murkaengine.editor.scene.SceneNames
import com.kbs.murkaengine.editor.scene.TextDiff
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
    /** A text file too big for the code editor ([ProjectFiles.MAX_TEXT_BYTES]). */
    TooBig,
    RunError, RunCrashed, RunFailed, Recovered,
    /** Scene management needs project.mproj without unsaved changes (scene-editor.md §9). */
    MprojModified,
    SceneExists, SceneInvalidName,
}

/** A scene of `project.mproj` (`scenes` map): its script, and whether it is the main one. */
data class SceneEntry(val name: String, val script: String?, val main: Boolean)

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

    /** The scenes of project.mproj (drawer, scene picker). */
    var scenes by mutableStateOf<List<SceneEntry>>(emptyList())
        private set

    /** The scene last shown in the scene editor (the drawer item opens it again). */
    var lastScene: String? = null

    /** Grows with every edit of any open document (the scene editor reloads after them). */
    var editCount by mutableStateOf(0L)
        private set

    /** The scene editor's state per scene; it keeps selection and undo while the screen is away. */
    val sceneEditors = HashMap<String, SceneEditorState>()

    /** Collision editors by `.mcol` path (docs/collision-editor.md §5.5): undo survives visits. */
    val collisionEditors = HashMap<String, CollisionEditorState>()

    /** The `.mcol` file the collision editor showed last (the drawer item opens it). */
    var lastCollision: String? = null

    /** The scene editor's clipboard (works across scenes). */
    var sceneClipboard by mutableStateOf<CopiedObject?>(null)

    /** True while [applyEdits] changes documents (they are marked edited once, by it). */
    private var applyingEdit = false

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
            openError = AppStrings.get(R.string.workspace_not_in_list)
            loading = false
            return
        }
        try {
            val doc = MprojDocument.parse(storage.readText(MprojDocument.FILE_NAME))
            projectName = doc.name ?: projectName
            scriptExtension = doc.scriptExtension?.takeIf { it == ".murka" || it == ".mpl" } ?: ".murka"
            orientation = doc.orientation
            mainScript = mainScriptOf(doc)
            scenes = scenesOf(doc)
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

    /** The scenes of the manifest, main scene first, then by name. */
    private fun scenesOf(doc: MprojDocument): List<SceneEntry> {
        val main = doc.string("mainScene")
        return doc.map("scenes")?.entries.orEmpty().map { (name, v) ->
            SceneEntry(name, ((v as? DataValue.MapValue)?.get("script") as? DataValue.Res)?.path, name == main)
        }.sortedWith(compareBy({ !it.main }, { it.name.lowercase() }))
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

    /**
     * Opens [path] as a document; [show] makes it the code editor's current file (the scene
     * editor opens scripts without showing them).
     */
    suspend fun openFile(path: String, show: Boolean = true) {
        docs[path]?.let {
            if (show) currentPath = path
            return
        }
        val s = storage ?: return
        if (!ProjectFiles.isText(ProjectPaths.name(path))) {
            message(Message.NotText, ProjectPaths.name(path))
            return
        }
        val bytes = try {
            // A huge "text" file (a log, a data dump) would not fit in memory or in the editor.
            val size = s.stat(path)?.size ?: 0L
            if (size > ProjectFiles.MAX_TEXT_BYTES) {
                message(Message.TooBig, ProjectPaths.name(path))
                return
            }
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
        // Opened meanwhile (two callers): keep the first document, it may have edits.
        if (docs[path] == null) docs[path] = OpenDoc(path, text, Content(text))
        if (show) currentPath = path
        scheduleCheck(0)
    }

    /** Called by the editor view for every edit of the shown file. */
    fun onEdited(doc: OpenDoc) {
        // A scene edit marks its documents itself (once per file).
        if (applyingEdit) return
        markEdited(doc)
    }

    private fun markEdited(doc: OpenDoc) {
        doc.version++
        doc.modified = true
        editCount++
        if (runError?.file == doc.path) runError = null
        scheduleCheck()
    }

    // ---- scene editor edits (docs/scene-editor.md §7) ---------------------------------------

    /** The texts of every open document (the scene editor's calls lay them over the files). */
    fun openTexts(): Map<String, String> = docs.values.associate { it.path to it.text() }

    /** The version of every open document. */
    fun versions(): Map<String, Long> = docs.values.associate { it.path to it.version }

    /**
     * Applies the new texts of a scene edit: if every changed document still has the version
     * in [versions] (the texts the edit was computed from), each gets one minimal replace in
     * its Sora text, so the code editor, autosave and checks see it like a typed change.
     * Files that were not open are opened first. All or nothing: null when any document
     * changed meanwhile.
     */
    suspend fun applyEdits(versions: Map<String, Long>, files: Map<String, String>): List<FileChange>? {
        for (path in files.keys) {
            if (docs[path] == null) {
                if (path in versions) return null // closed or deleted meanwhile
                openFile(path, show = false)
                if (docs[path] == null) return null
            }
        }
        // No suspension from here on: the check and the changes are one main-thread step.
        if (!EditVersions.applicable(versions, files.keys) { docs[it]?.version }) return null
        val changes = files.mapNotNull { (path, text) -> TextDiff.replace(path, docs.getValue(path).text(), text) }
        for (c in changes) applyChange(c)
        return changes
    }

    /** Applies one replace to its open document (scene edits, scene undo); the new version. */
    fun applyChange(change: FileChange): Long {
        val d = docs[change.path] ?: throw IOException("${change.path} is not open")
        val content = d.content
        val start = change.offset
        val end = change.offset + change.removed.length
        applyingEdit = true
        try {
            when {
                change.removed.isEmpty() -> {
                    val pos = content.indexer.getCharPosition(start)
                    content.insert(pos.line, pos.column, change.inserted)
                }
                change.inserted.isEmpty() -> {
                    val a = content.indexer.getCharPosition(start)
                    val b = content.indexer.getCharPosition(end)
                    content.delete(a.line, a.column, b.line, b.column)
                }
                else -> content.replace(start, end, change.inserted)
            }
        } finally {
            applyingEdit = false
        }
        markEdited(d)
        return d.version
    }

    /** The folder Rust reads (the project, or the synced run mirror of a folder project). */
    suspend fun rustProjectDir(): File {
        try {
            syncMirror()
        } catch (_: Exception) {
            // Rust then reads the mirror as it was.
        }
        return projectDir
    }

    /** After an import or a change on disk: the run mirror is synced again before reads. */
    fun filesChanged() {
        mirrorStale = true
    }

    // ---- scenes (docs/scene-editor.md §9) ---------------------------------------------------

    /** Reads the scenes of project.mproj again (its unsaved text when it is open). */
    suspend fun refreshScenes() {
        val s = storage ?: return
        val text = docs[MprojDocument.FILE_NAME]?.text() ?: try {
            s.readText(MprojDocument.FILE_NAME)
        } catch (_: IOException) {
            return
        }
        runCatching { MprojDocument.parse(text) }.getOrNull()?.let {
            scenes = scenesOf(it)
            mainScript = mainScriptOf(it)
        }
    }

    /**
     * Changes project.mproj with [change] and writes it (like the project settings screen).
     * Refused while project.mproj has unsaved changes in the code editor.
     */
    private suspend fun editMproj(change: (MprojDocument) -> Unit): Boolean {
        val s = storage ?: return false
        val open = docs[MprojDocument.FILE_NAME]
        if (open?.modified == true) {
            message(Message.MprojModified)
            return false
        }
        return try {
            val doc = MprojDocument.parse(s.readText(MprojDocument.FILE_NAME))
            change(doc)
            val bytes = doc.text.toByteArray(Charsets.UTF_8)
            s.write(MprojDocument.FILE_NAME, bytes)
            mirror?.put(MprojDocument.FILE_NAME, bytes, s.stat(MprojDocument.FILE_NAME)?.lastModified ?: 0L)
            open?.let {
                it.content = Content(doc.text)
                it.savedText = doc.text
                it.modified = false
                it.version++
            }
            scenes = scenesOf(doc)
            mainScript = mainScriptOf(doc)
            scheduleCheck(0)
            true
        } catch (e: Exception) {
            message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
            false
        }
    }

    suspend fun setMainScene(name: String): Boolean = editMproj { it["mainScene"] = DataValue.Str(name) }

    /**
     * Creates a scene: `<name><ext>` with an empty text and `name: {script: res(...)}` in
     * `scenes`. Returns the scene name, or null (the reason went to the snackbar).
     */
    suspend fun newScene(rawName: String): String? {
        val s = storage ?: return null
        val name = ProjectPaths.nfc(rawName.trim())
        if (!SceneNames.isSceneName(name)) {
            message(Message.SceneInvalidName, name)
            return null
        }
        refreshScenes()
        if (scenes.any { it.name.equals(name, ignoreCase = true) }) {
            message(Message.SceneExists, name)
            return null
        }
        val file = name + scriptExtension
        return try {
            if (exists("", file)) {
                message(Message.FileExists, file)
                return null
            }
            if (docs[MprojDocument.FILE_NAME]?.modified == true) {
                message(Message.MprojModified)
                return null
            }
            s.writeText(file, "")
            val ok = editMproj { doc ->
                val scenesMap = doc.map("scenes") ?: DataValue.MapValue(emptyList())
                doc["scenes"] = scenesMap.with(name, DataValue.MapValue(listOf("script" to DataValue.Res(file))))
            }
            afterTreeChange()
            if (ok) name else null
        } catch (e: Exception) {
            message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
            null
        }
    }

    /** "Create script" for a scene without one: `<scene><ext>`, registered in project.mproj. */
    suspend fun createSceneScript(scene: String): Boolean {
        val s = storage ?: return false
        var file = scene + scriptExtension
        return try {
            var n = 2
            while (exists("", file)) file = "$scene${n++}$scriptExtension"
            if (docs[MprojDocument.FILE_NAME]?.modified == true) {
                message(Message.MprojModified)
                return false
            }
            s.writeText(file, "")
            val ok = editMproj { doc ->
                val scenesMap = doc.map("scenes") ?: DataValue.MapValue(emptyList())
                val entry = (scenesMap[scene] as? DataValue.MapValue) ?: DataValue.MapValue(emptyList())
                doc["scenes"] = scenesMap.with(scene, entry.with("script", DataValue.Res(file)))
            }
            afterTreeChange()
            ok
        } catch (e: Exception) {
            message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
            false
        }
    }

    fun createFile(dir: String, name: String) = fileOp {
        val s = storage ?: return@fileOp
        val fileName = ProjectFiles.withScriptExtension(ProjectPaths.nfc(name), scriptExtension)
        if (!isNewName(fileName)) return@fileOp message(Message.InvalidName, fileName)
        val path = ProjectPaths.join(dir, fileName)
        if (exists(dir, fileName)) return@fileOp message(Message.FileExists, fileName)
        s.writeText(path, "")
        if (dir.isNotEmpty()) expanded = expanded + dir
        afterTreeChange()
        openFile(path)
    }

    fun createFolder(dir: String, rawName: String) = fileOp {
        val s = storage ?: return@fileOp
        val name = ProjectPaths.nfc(rawName.trim())
        if (!isNewName(name)) return@fileOp message(Message.InvalidName, name)
        if (exists(dir, name)) return@fileOp message(Message.FileExists, name)
        val path = ProjectPaths.join(dir, name)
        s.createDirectory(path)
        expanded = expanded + path + dir
        afterTreeChange()
    }

    fun rename(path: String, newName: String) = fileOp {
        val s = storage ?: return@fileOp
        val name = ProjectPaths.nfc(newName.trim())
        if (!isNewName(name)) return@fileOp message(Message.InvalidName, name)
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

    /**
     * Every visible project file whose extension is in [extensions] (lower case), sorted by
     * path; `export/` and hidden folders are skipped.
     */
    suspend fun listProjectFiles(extensions: Set<String>): List<String> {
        val s = storage ?: return emptyList()
        val out = ArrayList<String>()
        suspend fun walk(dir: String, depth: Int) {
            val entries = try {
                s.list(dir)
            } catch (_: IOException) {
                return
            }
            for (e in entries) {
                if (!ProjectFiles.isVisible(e)) continue
                if (e.isDirectory) {
                    if (depth < 16) walk(e.path, depth + 1)
                } else if (ProjectFiles.extension(e.name) in extensions) {
                    out += e.path
                }
            }
        }
        walk("", 0)
        return out.sorted()
    }

    /**
     * Creates the text file [path] with [text] (its folder too, when missing); false when a
     * file of that name exists (case ignored) or the write failed (the user is told).
     */
    suspend fun createTextFile(path: String, text: String): Boolean {
        val s = storage ?: return false
        val dir = ProjectPaths.parent(path)
        val name = ProjectPaths.name(path)
        return try {
            if (dir.isNotEmpty()) s.createDirectory(dir)
            if (exists(dir, name)) {
                message(Message.FileExists, name)
                return false
            }
            s.writeText(path, text)
            if (dir.isNotEmpty()) expanded = expanded + dir
            afterTreeChange()
            true
        } catch (e: Exception) {
            message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
            false
        }
    }

    /** A name the editor may give a new file or folder (docs/m16.md §3S.4). */
    private fun isNewName(name: String): Boolean =
        ProjectPaths.isValidName(name) && ProjectPaths.newNameProblem(name) == null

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
        importFile(request, folder, name, replace)
    }

    /** Imports a picked file; its project path, or null (the reason went to the snackbar). */
    suspend fun importFile(request: ImportRequest, folder: String, name: String, replace: Boolean): String? {
        val s = storage ?: return null
        val cleanFolder = ProjectPaths.normalize(ProjectPaths.nfc(folder.trim().trim('/')))
        val cleanName = ProjectFiles.cleanImportName(name)
        if (!isNewName(cleanName)) {
            message(Message.InvalidName, cleanName)
            return null
        }
        return try {
            // Streamed into the project: a big sound or video must never sit in memory whole.
            val path = withContext(Dispatchers.IO) {
                app.contentResolver.openInputStream(request.uri)?.use { data ->
                    if (replace) {
                        if (cleanFolder.isNotEmpty()) s.createDirectory(cleanFolder)
                        val existing = s.list(cleanFolder).firstOrNull { it.name.equals(cleanName, ignoreCase = true) }
                        val target = ProjectPaths.join(cleanFolder, existing?.name ?: cleanName)
                        s.writeFrom(target, data)
                        target
                    } else {
                        ProjectFiles.importFile(s, cleanFolder, cleanName, data)
                    }
                }
            } ?: throw IOException("cannot read the file")
            if (cleanFolder.isNotEmpty()) expanded = expanded + cleanFolder
            afterTreeChange()
            message(Message.Imported, path)
            path
        } catch (e: Exception) {
            message(Message.OpFailed, e.message ?: e.javaClass.simpleName)
            runCatching { refreshTree() }
            null
        }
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
    suspend fun prepareRun(physicsDebug: Boolean = false): Intent? {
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
                .putExtra(PlayerActivity.EXTRA_PHYSICS_DEBUG, physicsDebug)
                .putExtra(PlayerActivity.EXTRA_LANGUAGE, AppLocale.code)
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

    /** Whether the editor's `:game` process (the game runs there) is still alive. */
    private fun gameProcessAlive(): Boolean {
        val am = app.getSystemService(android.content.Context.ACTIVITY_SERVICE) as android.app.ActivityManager
        val name = app.packageName + ":game"
        return am.runningAppProcesses?.any { it.processName == name } ?: false
    }

    private suspend fun loadRunLog(jump: Boolean) {
        // The editor resumes before the game activity's onDestroy writes "end": settle first.
        val text = withContext(Dispatchers.IO) {
            readRunLogSettled(
                read = { if (runLog.isFile) runLog.readText() else null },
                processAlive = if (jump) ::gameProcessAlive else ({ false }),
            )
        } ?: return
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

    /** Shows a scene editor message (its text comes from the scene editor). */
    fun notify(m: Message, arg: String = "") = message(m, arg)

    companion object {
        const val CHECK_DELAY_MS = 700L
    }
}
