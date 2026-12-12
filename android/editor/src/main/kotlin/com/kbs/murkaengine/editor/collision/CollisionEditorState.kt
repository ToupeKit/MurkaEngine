package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.engine.GuardedHandle
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** What the collision editor tells the user (the screen turns these into texts). */
sealed interface CollisionMessage {
    data class Engine(val text: String, val hints: List<String> = emptyList()) : CollisionMessage
    /** The file changed while an edit was written: it was read again. */
    data object Stale : CollisionMessage
    /** The file was edited as text: undo starts again. */
    data object UndoReset : CollisionMessage
    /** The first write reformatted a hand-written file and dropped its comments. */
    data object CommentsDropped : CollisionMessage
}

/** A state of the editor that undo goes back to. */
data class CollisionSnapshot(val model: McolModel, val selection: CollisionSelection?)

/**
 * The collision editor of one `.mcol` file (docs/collision-editor.md §5.5): the model, the
 * selection, the split and problems from Rust, and the write-through pipeline (model →
 * `collisionWrite` → canonical text → [WorkspaceSession.applyEdits]) with snapshot undo. It
 * lives in the session, so undo survives a visit to the code editor or a run.
 */
class CollisionEditorState(val session: WorkspaceSession, val path: String) {
    var model by mutableStateOf<McolModel?>(null)
        private set
    /** The file cannot be read as `.mcol` (the banner shows it); null when it can. */
    var parseError by mutableStateOf<McolRead.ParseError?>(null)
        private set
    var analysis by mutableStateOf(McolAnalysis.Empty)
        private set
    var pictureFound by mutableStateOf(false)
        private set
    var pictureSize by mutableStateOf<Pair<Int, Int>?>(null)
        private set
    var loaded by mutableStateOf(false)
        private set
    var selection by mutableStateOf<CollisionSelection?>(null)
    var busy by mutableStateOf(false)
        private set

    /** The view (file units as world); null until the canvas has a size. */
    var view by mutableStateOf<SceneView?>(null)
    var followFit by mutableStateOf(true)

    // View settings of this editor (not app settings: picture pixels, not game pixels).
    var snap by mutableStateOf(true)
    var showGrid by mutableStateOf(true)
    var gridSize by mutableIntStateOf(DEFAULT_GRID)
    var showPieces by mutableStateOf(false)

    /** "Keep" was chosen for this picture size: the size banner stays hidden. */
    var keptPictureSize by mutableStateOf<Pair<Int, Int>?>(null)

    var undoTick by mutableIntStateOf(0)
        private set
    val undo = SnapshotUndo<CollisionSnapshot>()

    private var loadedVersion: Long? = null
    private var canonical = true
    private var hasComments = false
    private val lock = Mutex()
    private val messageChannel = Channel<CollisionMessage>(Channel.BUFFERED)
    val messages = messageChannel.receiveAsFlow()

    /** The open Auto trace (guarded: a late [trace] after [releaseTrace] does nothing). */
    private var traceHandle: GuardedHandle? = null

    private fun say(m: CollisionMessage) {
        messageChannel.trySend(m)
    }

    val grid: Double? get() = if (snap) gridSize.toDouble() else null

    /** The document's version changed since the editor read or wrote it (edited as text). */
    fun outdated(): Boolean = session.docs[path]?.version != loadedVersion

    /** Reads the file (its open document) again; undo restarts when it changed elsewhere. */
    suspend fun reload() = lock.withLock { readLocked() }

    suspend fun reloadIfOutdated() {
        if (!busy && loaded && outdated()) reload()
    }

    private suspend fun readLocked() {
        session.openFile(path, show = false)
        val doc = session.docs[path]
        if (doc == null) {
            parseError = McolRead.ParseError(0, 0, AppStrings.get(R.string.collision_cannot_open, path), emptyList())
            model = null
            loaded = true
            return
        }
        val version = doc.version
        val text = doc.text()
        val changedElsewhere = loadedVersion != null && loadedVersion != version
        val json = EngineBridge.collisionRead(session.rustProjectDir(), text)
        when (val r = McolJson.read(json)) {
            is McolRead.Ok -> {
                parseError = null
                model = r.model
                analysis = r.analysis
                pictureFound = r.pictureFound
                pictureSize = r.pictureSize
                canonical = r.canonical
                hasComments = text.lineSequence().any { it.trimStart().startsWith("#") }
                val n = r.model.shapes.size
                selection = selection?.takeIf { it.shape < n }?.let { s ->
                    val points = r.model.shapes[s.shape].points.size
                    if (s.point != null && s.point >= points) s.copy(point = null) else s
                }
            }
            is McolRead.ParseError -> {
                parseError = r
                model = null
                selection = null
            }
        }
        if (changedElsewhere && (undo.canUndo || undo.canRedo)) {
            undo.clear()
            undoTick++
            say(CollisionMessage.UndoReset)
        }
        loadedVersion = version
        loaded = true
    }

    /**
     * Writes [next] as one undo step (or, with [record] false, without one: undo/redo
     * themselves). Returns false when nothing was written (refused, or the file changed;
     * then it is read again).
     */
    suspend fun commit(next: McolModel, nextSelection: CollisionSelection?, record: Boolean = true): Boolean = lock.withLock {
        commitLocked(next, nextSelection, record)
    }

    private suspend fun commitLocked(next: McolModel, nextSelection: CollisionSelection?, record: Boolean): Boolean {
        val before = model ?: return false
        if (outdated()) {
            readLocked()
            say(CollisionMessage.Stale)
            return false
        }
        busy = true
        try {
            val version = session.docs[path]?.version ?: return false
            val answer = McolJson.write(EngineBridge.collisionWrite(session.rustProjectDir(), next.toText()))
            if (answer is McolWrite.Refused) {
                say(CollisionMessage.Engine(answer.message, answer.hints))
                return false
            }
            answer as McolWrite.Ok
            val changes = session.applyEdits(mapOf(path to version), mapOf(path to answer.text))
            if (changes == null) {
                readLocked()
                say(CollisionMessage.Stale)
                return false
            }
            if (record) {
                undo.push(CollisionSnapshot(before, selection))
                undoTick++
            }
            if (!canonical && hasComments && changes.isNotEmpty()) say(CollisionMessage.CommentsDropped)
            canonical = true
            hasComments = false
            model = next
            selection = nextSelection
            analysis = answer.analysis
            loadedVersion = session.docs[path]?.version
            return true
        } finally {
            busy = false
        }
    }

    suspend fun undo() = step(redo = false)

    suspend fun redo() = step(redo = true)

    private suspend fun step(redo: Boolean) = lock.withLock {
        val current = model ?: return@withLock
        if (outdated()) {
            readLocked()
            return@withLock
        }
        val now = CollisionSnapshot(current, selection)
        val target = (if (redo) undo.redo(now) else undo.undo(now)) ?: return@withLock
        undoTick++
        if (!commitLocked(target.model, target.selection, record = false)) {
            undo.restore(target, wasUndo = !redo)
            undoTick++
        }
    }

    // ---- Auto (§5.4) -----------------------------------------------------------------------

    /** Decodes and traces the model's picture once; null and the reason on failure. */
    suspend fun openTrace(): String? {
        closeTrace()
        val picture = model?.picture ?: return AppStrings.get(R.string.collision_no_picture)
        val dir = session.rustProjectDir()
        // Not cancellable: a handle made after the sheet closed would otherwise be lost.
        val open = withContext(NonCancellable) { EngineBridge.collisionTraceOpen(dir, picture) }
        traceHandle = open.handle
        return if (open.handle == null) (open.error ?: AppStrings.get(R.string.collision_cannot_trace)) else null
    }

    /** The outlines at [detail] (0–100) of the open trace. */
    suspend fun trace(detail: Int): McolTrace? {
        val h = traceHandle ?: return null
        return McolJson.trace(EngineBridge.collisionTrace(h, detail))
    }

    suspend fun closeTrace() {
        val h = traceHandle
        traceHandle = null
        if (h != null) EngineBridge.collisionTraceClose(h)
    }

    /** Frees the trace without waiting (the screen left while the Auto sheet was open). */
    fun releaseTrace() {
        val h = traceHandle
        traceHandle = null
        if (h != null) background.launch { EngineBridge.collisionTraceClose(h) }
    }

    private val background = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    companion object {
        /** Grid sizes in picture pixels (§5.2); 8 by default. */
        val GRID_SIZES = listOf(1, 2, 4, 8, 16, 32)
        const val DEFAULT_GRID = 8
    }
}

/** Making a new `.mcol` file (§5.1): created on disk at once, then edited through its document. */
object NewCollision {
    /** The picture's pixel size from its header (Rust reads it), or null. */
    suspend fun pictureSize(session: WorkspaceSession, picture: String): Pair<Int, Int>? {
        val probe = McolModel(picture, 1.0, 1.0, emptyList()).toText()
        val r = McolJson.read(EngineBridge.collisionRead(session.rustProjectDir(), probe))
        return (r as? McolRead.Ok)?.pictureSize
    }

    /** The `.mcol` files of the project with the picture each was made for. */
    suspend fun existing(session: WorkspaceSession): Map<String, String?> {
        val storage = session.storage ?: return emptyMap()
        return session.listProjectFiles(setOf("mcol")).associateWith { p ->
            val open = session.docs[p]?.text()
            val text = open ?: runCatching { storage.read(p).toString(Charsets.UTF_8) }.getOrNull()
            text?.let(CollisionFiles::pictureOf)
        }
    }

    /**
     * Creates [path] for [picture] (or a [width] × [height] box without one); [trace] runs
     * Auto at Detail 50 first. Returns null on success, else why it failed.
     */
    suspend fun create(
        session: WorkspaceSession,
        path: String,
        picture: String?,
        width: Double,
        height: Double,
        trace: Boolean,
    ): String? {
        val dir = session.rustProjectDir()
        var model = McolModel(picture, width, height, emptyList())
        if (picture != null && trace) {
            val open = EngineBridge.collisionTraceOpen(dir, picture)
            val handle = open.handle
            if (handle != null) {
                try {
                    McolJson.trace(EngineBridge.collisionTrace(handle, 50))?.let { t ->
                        model = McolEdit.applyTrace(model, t.outlines, t.width, t.height, replace = true)
                    }
                } finally {
                    EngineBridge.collisionTraceClose(handle)
                }
            }
        }
        val text = when (val w = McolJson.write(EngineBridge.collisionWrite(dir, model.toText()))) {
            is McolWrite.Ok -> w.text
            is McolWrite.Refused -> return w.message
        }
        return if (session.createTextFile(path, text)) null else ""
    }
}
