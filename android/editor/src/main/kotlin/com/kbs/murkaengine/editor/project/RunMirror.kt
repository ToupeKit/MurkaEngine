package com.kbs.murkaengine.editor.project

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The run mirror of a folder (SAF) project (docs/ARCHITECTURE.md §11.4): a real directory
 * `filesDir/mirror/<project id>/` with the same files, because Rust (the game process and
 * `checkProject`) only reads real folders. [sync] copies the files whose size or
 * last-modified time changed and deletes what disappeared, so an unchanged project costs one
 * listing per folder. Hidden entries and `export/` are not mirrored (the engine ignores them).
 */
class RunMirror(val dir: File) {
    data class Stats(val copied: Int, val deleted: Int, val kept: Int)

    /** Brings [dir] in line with [storage]; [full] copies every file (the "full resync"). */
    suspend fun sync(storage: ProjectStorage, full: Boolean = false): Stats = withContext(Dispatchers.IO) {
        var copied = 0
        var deleted = 0
        var kept = 0
        if (!dir.isDirectory && !dir.mkdirs()) throw IOException("cannot create the run mirror")

        suspend fun walk(path: String, target: File) {
            val entries = storage.list(path).filter(ProjectFiles::isVisible)
            val names = entries.map { it.name }.toSet()
            // Files and folders that are gone from the project (or changed kind) go first.
            target.listFiles()?.forEach { f ->
                val e = entries.firstOrNull { it.name == f.name }
                if (f.name !in names || e == null || e.isDirectory != f.isDirectory) {
                    f.deleteRecursively()
                    deleted++
                }
            }
            for (e in entries) {
                val t = File(target, e.name)
                if (e.isDirectory) {
                    if (!t.isDirectory && !t.mkdirs()) throw IOException("cannot create ${e.path} in the run mirror")
                    walk(e.path, t)
                } else {
                    val same = !full && t.isFile && t.length() == e.size &&
                        (e.lastModified == 0L || t.lastModified() == e.lastModified)
                    if (same) {
                        kept++
                    } else {
                        // Streamed: a big sound or video must never sit in memory as a whole.
                        copy(t, storage, e.path)
                        // The provider's time, so the next sync sees the file as unchanged.
                        if (e.lastModified > 0) t.setLastModified(e.lastModified)
                        copied++
                    }
                }
            }
        }
        walk("", dir)
        Stats(copied, deleted, kept)
    }

    /** Puts one file the editor just saved into the mirror (no full sync needed for it). */
    suspend fun put(path: String, data: ByteArray, lastModified: Long) = withContext(Dispatchers.IO) {
        val t = File(dir, ProjectPaths.normalize(path))
        t.parentFile?.mkdirs()
        write(t, data)
        if (lastModified > 0) t.setLastModified(lastModified)
        Unit
    }

    private fun write(target: File, data: ByteArray) {
        val tmp = File(target.parentFile, ".${target.name}.mirror-tmp")
        FileOutputStream(tmp).use { it.write(data) }
        replace(tmp, target)
    }

    /** Copies the project file [path] to [target] through a stream (never whole in memory). */
    private suspend fun copy(target: File, storage: ProjectStorage, path: String) {
        val tmp = File(target.parentFile, ".${target.name}.mirror-tmp")
        try {
            FileOutputStream(tmp).use { storage.readTo(path, it) }
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
        replace(tmp, target)
    }

    private fun replace(tmp: File, target: File) {
        if (!tmp.renameTo(target)) {
            tmp.delete()
            throw IOException("cannot write ${target.name} in the run mirror")
        }
    }

    fun delete() {
        dir.deleteRecursively()
    }
}
