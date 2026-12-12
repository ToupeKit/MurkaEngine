package com.kbs.murkaengine.editor.scene

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** The preview's GL-thread calls, as the scene editor uses them (ScenePreviewView). */
interface PreviewAccess {
    /** `previewLoad`: the scene document JSON, or null when the preview is gone. */
    suspend fun load(texts: Map<String, String>, scene: String): String?

    /** Draws object [index] at [box] (world) until the next load or [clearOverride]. */
    fun setOverride(index: Int, box: Box)

    fun clearOverride()

    /** Forgets decoded pictures (after an import). */
    fun reloadFiles()

    fun redraw()
}

/** What the scene editor tells the user (the screen turns these into texts). */
sealed interface SceneMessage {
    /** A text from the engine (refusals, notes). */
    data class Engine(val text: String, val hints: List<String> = emptyList()) : SceneMessage
    /** The code changed while an edit was computed. */
    data object Stale : SceneMessage
    /** Scene undo was reset because the code changed elsewhere. */
    data object UndoReset : SceneMessage
    /** Something the editor cannot change here (a locked value). */
    data class Locked(val key: String, val line: Int) : SceneMessage
}

/**
 * The scene editor of one scene (docs/scene-editor.md §7): the scene document, the
 * selection, the edit pipeline (op → Rust → new texts → [WorkspaceSession.applyEdits]) and
 * the scene's own undo/redo. It lives in the session, so selection and undo survive a visit
 * to the code editor.
 */
class SceneEditorState(val session: WorkspaceSession, val scene: String) {
    var doc by mutableStateOf<SceneDoc?>(null)
        private set
    var selection by mutableStateOf<Selection?>(null)
    var busy by mutableStateOf(false)
        private set

    /** The editor view; null until the canvas has a size (then it fits the frame). */
    var view by mutableStateOf<SceneView?>(null)

    /** The view follows "fit the frame" on canvas size changes until the user pans or zooms. */
    var followFit by mutableStateOf(true)

    /**
     * An auto-orientation game is previewed in landscape (docs/m15.1.md §7); portrait by
     * default. Only the frame turns: objects keep their coordinates.
     */
    var landscapePreview by mutableStateOf(false)
        private set

    fun showLandscape(on: Boolean) {
        landscapePreview = on
        doc = doc?.turned(on)
    }

    /** Grows whenever undo/redo availability may have changed. */
    var undoTick by mutableIntStateOf(0)
        private set

    val undo = SceneUndoStack()
    var preview: PreviewAccess? = null

    private var loadedVersions: Map<String, Long>? = null
    private val editLock = Mutex()
    private val messageChannel = Channel<SceneMessage>(Channel.BUFFERED)
    val messages = messageChannel.receiveAsFlow()

    private fun say(m: SceneMessage) {
        messageChannel.trySend(m)
    }

    fun notify(m: SceneMessage) = say(m)

    val selectedObject: SceneObject?
        get() = (selection as? Selection.Object)?.let { s -> doc?.objects?.firstOrNull { it.index == s.index } }

    /** The scene's script path (project.mproj), if it has one. */
    val scriptPath: String? get() = session.scenes.firstOrNull { it.name == scene }?.script ?: doc?.script

    private val target = object : TextTarget {
        override fun version(path: String): Long? = session.docs[path]?.version
        override fun apply(change: FileChange): Long = session.applyChange(change)
    }

    /** True when an open document changed since the scene was read. */
    fun outdated(): Boolean = loadedVersions != session.versions()

    /**
     * Reads the scene again (the script is opened as a document first, so its text and
     * version are known) and redraws the preview.
     */
    suspend fun reload() {
        val p = preview ?: return
        scriptPath?.let { session.openFile(it, show = false) }
        session.rustProjectDir()
        val versions = session.versions()
        val json = p.load(session.openTexts(), scene) ?: return
        val d = SceneDoc.parse(json).turned(landscapePreview)
        doc = d
        loadedVersions = versions
        // The selection must still exist.
        when (val s = selection) {
            is Selection.Object -> if (d.objects.none { it.index == s.index }) selection = null
            Selection.Camera -> if (!d.camera.present) selection = null
            null -> Unit
        }
        p.redraw()
    }

    /** Reloads when an open document changed since the last read. */
    suspend fun reloadIfOutdated() {
        if (!busy && outdated()) editLock.withLock { reload() }
    }

    /**
     * Runs one edit operation ([SceneOps]) and applies its texts as one undo step. [after]
     * chooses the selection from the answer's `focus`. Returns true when the text changed.
     */
    suspend fun edit(op: String, after: (Int?) -> Selection? = { f -> f?.let { Selection.Object(it) } }): Boolean = editLock.withLock {
        busy = true
        try {
            val dir = session.rustProjectDir()
            val versions = session.versions()
            val answer = EditAnswer.parse(EngineBridge.sceneEdit(dir, session.openTexts(), scene, op))
            when (answer) {
                is EditAnswer.Refused -> {
                    say(SceneMessage.Engine(answer.message, answer.hints))
                    reload()
                    false
                }
                is EditAnswer.RenameCheck -> false
                is EditAnswer.Texts -> {
                    val before = selection
                    val changes = session.applyEdits(versions, answer.files)
                    if (changes == null) {
                        say(SceneMessage.Stale)
                        reload()
                        return@withLock false
                    }
                    val selected = after(answer.focus)
                    if (changes.isNotEmpty()) {
                        val now = changes.map { it.path }.distinct().associateWith { session.docs[it]?.version ?: -1L }
                        undo.push(UndoEntry(changes, now, before, selected), versions)
                        undoTick++
                    }
                    answer.note?.let { say(SceneMessage.Engine(it)) }
                    selection = selected
                    reload()
                    changes.isNotEmpty()
                }
            }
        } finally {
            busy = false
        }
    }

    /** `rename` with `check: true`: the lists of places, or null (the refusal was shown). */
    suspend fun renameCheck(o: SceneObject, newName: String, group: Boolean): EditAnswer.RenameCheck? = editLock.withLock {
        val dir = session.rustProjectDir()
        when (val a = EditAnswer.parse(EngineBridge.sceneEdit(dir, session.openTexts(), scene, SceneOps.rename(o.index, o.name, newName, group, check = true)))) {
            is EditAnswer.RenameCheck -> a
            is EditAnswer.Refused -> {
                say(SceneMessage.Engine(a.message, a.hints))
                null
            }
            is EditAnswer.Texts -> null
        }
    }

    /** Places that use [name] outside its blocks (delete asks first when there are some). */
    suspend fun uses(name: String): List<Place> {
        val dir = session.rustProjectDir()
        return EditAnswer.parseUses(EngineBridge.sceneUses(dir, session.openTexts(), scene, name)).orEmpty()
    }

    suspend fun undo() = step(redo = false)

    suspend fun redo() = step(redo = true)

    private suspend fun step(redo: Boolean) = editLock.withLock {
        val r = if (redo) undo.redo(target) else undo.undo(target)
        undoTick++
        when (r) {
            is SceneUndoStack.Result.Done -> {
                selection = r.selection
                reload()
            }
            SceneUndoStack.Result.Stale -> {
                say(SceneMessage.UndoReset)
                reload()
            }
            SceneUndoStack.Result.Empty -> Unit
        }
    }
}
