package com.kbs.murkaengine.editor.scene

/**
 * One minimal replace in a file (docs/scene-editor.md §4.1.2): at UTF-16 [offset] the text
 * [removed] becomes [inserted].
 */
data class FileChange(val path: String, val offset: Int, val removed: String, val inserted: String) {
    fun inverse() = FileChange(path, offset, inserted, removed)
}

object TextDiff {
    /**
     * The one replace that turns [old] into [new]: the common prefix and suffix stay. Never
     * splits a surrogate pair (an emoji stays whole on both sides). Null when the texts are
     * equal.
     */
    fun replace(path: String, old: String, new: String): FileChange? {
        if (old == new) return null
        var p = 0
        val maxP = minOf(old.length, new.length)
        while (p < maxP && old[p] == new[p]) p++
        if (p > 0 && Character.isHighSurrogate(old[p - 1])) p--
        var s = 0
        val maxS = minOf(old.length, new.length) - p
        while (s < maxS && old[old.length - 1 - s] == new[new.length - 1 - s]) s++
        if (s > 0 && Character.isLowSurrogate(old[old.length - s])) s--
        return FileChange(path, p, old.substring(p, old.length - s), new.substring(p, new.length - s))
    }

    /** [text] with [change] applied (tests and checks). */
    fun apply(text: String, change: FileChange): String {
        require(text.regionMatches(change.offset, change.removed, 0, change.removed.length)) { "the text changed" }
        return text.substring(0, change.offset) + change.inserted + text.substring(change.offset + change.removed.length)
    }
}

/** The version check of a scene edit (§4.1.2): all files or none. */
object EditVersions {
    /**
     * Whether new texts of [files], computed by Rust from the documents at [versions], may be
     * applied now ([now]: a document's current version, null when it is not open). A file the
     * edit read must still be open at that version; a file it did not read (a newly created
     * one) only has to be open.
     */
    fun applicable(versions: Map<String, Long>, files: Set<String>, now: (String) -> Long?): Boolean =
        files.all { path ->
            val v = now(path) ?: return@all false
            versions[path]?.let { it == v } ?: true
        }
}

/** What is selected in the scene editor. */
sealed interface Selection {
    data class Object(val index: Int) : Selection
    data object Camera : Selection
}

/** The open documents as the undo stack sees them. */
interface TextTarget {
    /** The version of [path]'s document, or null when it is not open. */
    fun version(path: String): Long?

    /** Applies [change] (its [FileChange.removed] is at its offset); returns the new version. */
    fun apply(change: FileChange): Long
}

/**
 * One scene edit: its replaces, the document versions right after them (read once, by
 * [SceneUndoStack.push]), and the selection before and after.
 */
data class UndoEntry(
    val changes: List<FileChange>,
    val versions: Map<String, Long>,
    val selectionBefore: Selection?,
    val selectionAfter: Selection?,
)

/**
 * The scene editor's own undo/redo (§7): an entry is applied backwards (or forwards again)
 * only while every document it touches still has the version this stack last left it at; a
 * change made in the code editor in between clears both stacks (the offsets of the entries
 * would no longer fit the text).
 */
class SceneUndoStack(private val max: Int = 100) {
    private val undo = ArrayDeque<UndoEntry>()
    private val redo = ArrayDeque<UndoEntry>()

    /** The version of each document after the stack's last step (edit, undo or redo). */
    private val expected = HashMap<String, Long>()

    val canUndo: Boolean get() = undo.isNotEmpty()
    val canRedo: Boolean get() = redo.isNotEmpty()

    sealed interface Result {
        data class Done(val selection: Selection?) : Result
        /** A document changed elsewhere: both stacks were cleared. */
        data object Stale : Result
        data object Empty : Result
    }

    /**
     * Records a new edit. [before]: the documents' versions the edit was made from; when a
     * document the stack knows changed elsewhere since, the older entries are dropped first.
     */
    fun push(entry: UndoEntry, before: Map<String, Long>) {
        val touched = entry.changes.map { it.path }.distinct()
        if (touched.any { p -> expected[p]?.let { it != before[p] } == true }) clear()
        expected.putAll(entry.versions)
        undo.addLast(entry)
        while (undo.size > max) undo.removeFirst()
        redo.clear()
    }

    fun clear() {
        undo.clear()
        redo.clear()
        expected.clear()
    }

    fun undo(target: TextTarget): Result {
        val e = undo.lastOrNull() ?: return Result.Empty
        if (!current(e, target)) {
            clear()
            return Result.Stale
        }
        undo.removeLast()
        for (c in e.changes.asReversed()) expected[c.path] = target.apply(c.inverse())
        redo.addLast(e)
        return Result.Done(e.selectionBefore)
    }

    fun redo(target: TextTarget): Result {
        val e = redo.lastOrNull() ?: return Result.Empty
        if (!current(e, target)) {
            clear()
            return Result.Stale
        }
        redo.removeLast()
        for (c in e.changes) expected[c.path] = target.apply(c)
        undo.addLast(e)
        return Result.Done(e.selectionAfter)
    }

    private fun current(e: UndoEntry, target: TextTarget): Boolean =
        e.changes.all { c -> expected[c.path]?.let { it == target.version(c.path) } == true }
}
