package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.project.ProjectPaths

/** Where a new collision goes (docs/collision-editor.md §5.1, decision 64b). */
sealed interface NewCollisionTarget {
    /** A file made for the same picture exists: open it instead. */
    data class Open(val path: String) : NewCollisionTarget

    data class Create(val path: String) : NewCollisionTarget
}

/** Names of new `.mcol` files and what the editor reads of existing ones without Rust. */
object CollisionFiles {
    const val FOLDER = "collisions"
    const val EXTENSION = ".mcol"

    /** Longest base name made from a picture: room for `_99` and the extension in 255. */
    private const val MAX_BASE = 200

    private val pictureLine = Regex("""(?m)^\s*picture\s*=\s*res\(\s*"((?:[^"\\]|\\.)*)"\s*\)""")

    /** The `picture` of a `.mcol` text (only the editor's own form `res("...")`), or null. */
    fun pictureOf(text: String): String? =
        pictureLine.find(text)?.groupValues?.get(1)?.replace("\\\"", "\"")?.replace("\\\\", "\\")

    /** `pictures/cat.png` → `cat`; names that cannot be file names fall back to `collision`. */
    fun baseName(picture: String): String {
        val name = ProjectPaths.name(picture).substringBeforeLast('.')
        val clean = name.filter { it.isLetterOrDigit() || it == '_' || it == '-' }
        return clean.take(MAX_BASE).ifEmpty { "collision" }
    }

    /**
     * The file for a new collision of [picture] (null: "No picture"). [existing]: the
     * project's `.mcol` paths with the picture each was made for (null when it has none or
     * is unreadable). Picture files go to `collisions/<name>.mcol`; a file of that name made
     * for the same picture is opened instead; one made for another picture gives `<name>_2`,
     * `<name>_3`, ... ("Keep both" of import). Without a picture: `collision1`, `collision2`,
     * ... (the lowest free number). Names are compared ignoring case (SD cards).
     */
    fun target(picture: String?, existing: Map<String, String?>): NewCollisionTarget {
        val byLower = existing.mapKeys { it.key.lowercase() }
        fun path(name: String) = "$FOLDER/$name$EXTENSION"
        if (picture == null) {
            var n = 1
            while (path("collision$n").lowercase() in byLower) n++
            return NewCollisionTarget.Create(path("collision$n"))
        }
        val base = baseName(picture)
        var n = 1
        while (true) {
            val candidate = path(if (n == 1) base else "${base}_$n")
            val key = candidate.lowercase()
            if (key !in byLower) return NewCollisionTarget.Create(candidate)
            if (byLower[key] == picture) {
                return NewCollisionTarget.Open(existing.keys.first { it.lowercase() == key })
            }
            n++
        }
    }

    /**
     * A name typed in the dialog as a project path in `collisions/` (the extension is added
     * when missing); null when it is not a valid file name.
     */
    fun pathForName(typed: String): String? {
        var name = ProjectPaths.nfc(typed.trim())
        if (name.isEmpty() || name.all { it == '.' }) return null
        if (!name.lowercase().endsWith(EXTENSION)) name += EXTENSION
        if (!ProjectPaths.isValidName(name) || name.length <= EXTENSION.length) return null
        if (ProjectPaths.newNameProblem(name) != null) return null
        return "$FOLDER/$name"
    }

    /** The name the dialog shows for [path] (without folder and extension). */
    fun displayName(path: String): String = ProjectPaths.name(path).removeSuffix(EXTENSION)
}

/**
 * Undo/redo of model snapshots (§5.5): max [limit] entries per side. An entry is the state
 * before an edit; undo hands back the older state and keeps the current one for redo.
 */
class SnapshotUndo<T>(private val limit: Int = 100) {
    private val undoStack = ArrayDeque<T>()
    private val redoStack = ArrayDeque<T>()

    val canUndo: Boolean get() = undoStack.isNotEmpty()
    val canRedo: Boolean get() = redoStack.isNotEmpty()

    /** Records [before], the state an edit started from; a new edit clears redo. */
    fun push(before: T) {
        undoStack.addLast(before)
        while (undoStack.size > limit) undoStack.removeFirst()
        redoStack.clear()
    }

    /** The state to go back to (null: nothing to undo); [current] goes to redo. */
    fun undo(current: T): T? {
        val prev = undoStack.removeLastOrNull() ?: return null
        redoStack.addLast(current)
        while (redoStack.size > limit) redoStack.removeFirst()
        return prev
    }

    fun redo(current: T): T? {
        val next = redoStack.removeLastOrNull() ?: return null
        undoStack.addLast(current)
        while (undoStack.size > limit) undoStack.removeFirst()
        return next
    }

    /** Puts back what [undo]/[redo] took when applying it failed. */
    fun restore(taken: T, wasUndo: Boolean) {
        if (wasUndo) {
            redoStack.removeLastOrNull()
            undoStack.addLast(taken)
        } else {
            undoStack.removeLastOrNull()
            redoStack.addLast(taken)
        }
    }

    fun clear() {
        undoStack.clear()
        redoStack.clear()
    }
}
