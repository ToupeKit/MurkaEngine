package com.kbs.murkaengine.editor.workspace

import com.kbs.murkaengine.editor.project.ProjectPaths
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/** One autosave: the texts of the files that had unsaved changes, and when it was made. */
data class AutosaveSnapshot(val time: Long, val files: Map<String, String>)

/** What to do with an autosave when a project opens (docs/editor-ui.md, "Saving"). */
sealed interface AutosaveDecision {
    /** No autosave. */
    data object None : AutosaveDecision

    /** The autosave is not newer than the last manual save, or says nothing new: delete it. */
    data object Discard : AutosaveDecision

    /** Ask the user: "last manual save" or "last autosave" (the other one is deleted). */
    data class Ask(val snapshot: AutosaveSnapshot, val changedFiles: List<String>) : AutosaveDecision
}

object AutosavePolicy {
    /** Autosave every 2 minutes (docs/editor-ui.md). */
    const val INTERVAL_MS = 2 * 60 * 1000L

    /**
     * [lastManualSave]: when the editor last finished a manual save of this project (0 =
     * never). [onDisk]: the current text of each autosaved file (null = missing).
     *
     * The autosave is offered only when it was made after the last manual save **and** at
     * least one file differs from the disk. The second rule also covers a manual save that
     * was cut off (crash, empty battery) after its files were written but before it was
     * recorded: then the texts are equal and nothing needs asking.
     */
    fun decide(snapshot: AutosaveSnapshot?, lastManualSave: Long, onDisk: Map<String, String?>): AutosaveDecision {
        if (snapshot == null) return AutosaveDecision.None
        if (snapshot.time <= lastManualSave) return AutosaveDecision.Discard
        val changed = snapshot.files.filter { (path, text) -> onDisk[path] != text }.keys.sorted()
        return if (changed.isEmpty()) AutosaveDecision.Discard else AutosaveDecision.Ask(snapshot, changed)
    }
}

/**
 * The autosaves of one project, in the editor's private storage
 * (`filesDir/autosave/<project id>/`, never in the project folder: games, exports and the
 * engine never see them, and folder projects stay clean, docs/ARCHITECTURE.md §11.4).
 *
 * Crash safety: a snapshot is written into `gen-<time>.tmp/`, every file synced to the disk,
 * then the folder is renamed to `gen-<time>/` (one atomic step) and older ones are deleted.
 * A crash leaves either the previous complete snapshot or the new one, never half of one
 * (leftover `.tmp` folders are ignored and removed). The time of the last finished manual
 * save is in `saved` (written atomically too).
 */
class AutosaveStore(val dir: File) {
    private fun generations(): List<Pair<Long, File>> =
        dir.listFiles().orEmpty()
            .filter { it.isDirectory && it.name.startsWith(GEN) && !it.name.endsWith(TMP) }
            .mapNotNull { f -> f.name.removePrefix(GEN).toLongOrNull()?.let { it to f } }
            .sortedBy { it.first }

    /** The newest complete snapshot, or null. */
    fun load(): AutosaveSnapshot? {
        val (time, folder) = generations().lastOrNull() ?: return null
        val files = LinkedHashMap<String, String>()
        val root = File(folder, FILES)
        root.walkTopDown().filter { it.isFile }.forEach { f ->
            val path = f.relativeTo(root).invariantSeparatorsPath
            files[path] = f.readText(Charsets.UTF_8)
        }
        return AutosaveSnapshot(time, files)
    }

    /** Writes a snapshot of [files] (project path -> text); returns its time. */
    fun write(files: Map<String, String>, time: Long = System.currentTimeMillis()): Long {
        dir.mkdirs()
        // Times must grow even if the clock does not (two saves in one millisecond).
        val t = maxOf(time, (generations().lastOrNull()?.first ?: 0L) + 1)
        val tmp = File(dir, "$GEN$t$TMP")
        tmp.deleteRecursively()
        val root = File(tmp, FILES)
        for ((path, text) in files) {
            val f = File(root, ProjectPaths.normalize(path))
            f.parentFile?.mkdirs()
            FileOutputStream(f).use {
                it.write(text.toByteArray(Charsets.UTF_8))
                it.fd.sync()
            }
        }
        root.mkdirs()
        val done = File(dir, "$GEN$t")
        if (!tmp.renameTo(done)) {
            tmp.deleteRecursively()
            throw IOException("cannot store the autosave")
        }
        // The new snapshot is complete: older ones and leftovers can go.
        dir.listFiles().orEmpty().filter { it.name.startsWith(GEN) && it != done }.forEach { it.deleteRecursively() }
        return t
    }

    /** Deletes every snapshot (after a manual save, or when the user chose the manual save). */
    fun clear() {
        dir.listFiles().orEmpty().filter { it.name.startsWith(GEN) }.forEach { it.deleteRecursively() }
    }

    /** When the last manual save finished (0 = unknown). */
    fun lastManualSave(): Long = File(dir, SAVED).takeIf { it.isFile }?.readText()?.trim()?.toLongOrNull() ?: 0L

    fun markManualSave(time: Long = System.currentTimeMillis()) {
        dir.mkdirs()
        val tmp = File(dir, "$SAVED$TMP")
        FileOutputStream(tmp).use {
            it.write(time.toString().toByteArray())
            it.fd.sync()
        }
        if (!tmp.renameTo(File(dir, SAVED))) {
            tmp.delete()
            throw IOException("cannot record the save")
        }
    }

    /** Everything of this project (the project was deleted). */
    fun deleteAll() {
        dir.deleteRecursively()
    }

    private companion object {
        const val GEN = "gen-"
        const val TMP = ".tmp"
        const val FILES = "files"
        const val SAVED = "saved"
    }
}
