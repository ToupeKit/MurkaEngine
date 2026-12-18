package com.kbs.murkaengine.editor.project

import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.text.Normalizer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A file or folder of a project. [path] is project-relative with `/` separators. */
data class FileEntry(
    val name: String,
    val path: String,
    val isDirectory: Boolean,
    val size: Long,
    val lastModified: Long,
)

/**
 * Files of one project, wherever they live (docs/ARCHITECTURE.md §11.4). Every editor feature
 * (file browser, code editor, settings, asset import) goes through this interface only.
 * Paths are project-relative (`scripts/player.murka`, `""` for the root) and are checked by
 * [ProjectPaths.normalize]; all calls run off the main thread.
 */
interface ProjectStorage {
    /** Children of a folder, folders first, then by name. */
    suspend fun list(dir: String = ""): List<FileEntry>

    /** The entry at [path], or null when there is none. */
    suspend fun stat(path: String): FileEntry?

    suspend fun read(path: String): ByteArray

    /** Creates or replaces a file; missing parent folders are created. */
    suspend fun write(path: String, data: ByteArray)

    suspend fun createDirectory(path: String)

    /** Deletes a file or a folder with everything in it. */
    suspend fun delete(path: String)

    /** Renames the last part of [path]; returns the new path. */
    suspend fun rename(path: String, newName: String): String

    /** Creates or replaces a file from a stream (big files never sit in memory as a whole). */
    suspend fun writeFrom(path: String, source: InputStream) = write(path, source.readBytes())

    /** Copies a file into a stream. */
    suspend fun readTo(path: String, out: OutputStream) = out.write(read(path))
}

suspend fun ProjectStorage.readText(path: String): String = read(path).toString(Charsets.UTF_8)

suspend fun ProjectStorage.writeText(path: String, text: String) = write(path, text.toByteArray(Charsets.UTF_8))

/** Project paths: the same rules as the engine's `ResPath` (no escaping the project). */
object ProjectPaths {
    /** The normalized path, or an [IOException] for one that leaves the project. */
    fun normalize(path: String): String {
        if (path.startsWith("/") || '\\' in path) throw IOException("not a project path: $path")
        if (path.any { it.code < 0x20 || it.code == 0x7f }) throw IOException("control character in path")
        val parts = ArrayList<String>()
        for (part in path.split('/')) {
            when (part) {
                "", "." -> Unit
                ".." -> if (parts.isEmpty()) throw IOException("path leaves the project: $path") else parts.removeAt(parts.size - 1)
                else -> parts.add(part)
            }
        }
        return parts.joinToString("/")
    }

    fun parent(path: String): String = path.substringBeforeLast('/', "")

    fun name(path: String): String = path.substringAfterLast('/')

    fun join(dir: String, name: String): String = if (dir.isEmpty()) name else "$dir/$name"

    /**
     * A name that is safe as one path part: no `/`, not `.`/`..`. Also the check of names
     * that already exist (a folder's listing), so it stays as loose as file systems are;
     * names the editor makes pass [newNameProblem] too.
     */
    fun isValidName(name: String): Boolean =
        name.isNotBlank() && name != "." && name != ".." && '/' !in name && '\\' !in name &&
            name.none { it.code < 0x20 || it.code == 0x7f } && name.length <= 255

    /**
     * [name] in the one-code-point form (NFC: `й`, not `и` + U+0306), the form keyboards type.
     * Every name the editor makes goes through it: the engine compares paths exactly
     * (docs/m16.md §3S.3), so a decomposed file name would never match the script's text.
     */
    fun nfc(name: String): String = Normalizer.normalize(name, Normalizer.Form.NFC)

    /** Why a name cannot be given to a new file or folder ([newNameProblem]). */
    sealed interface NameProblem {
        data object Empty : NameProblem

        /** A character file systems refuse (`:` on SD cards, `?` on Windows) or a control one. */
        data class BadChar(val char: String) : NameProblem

        /** A space or a dot at the start or the end. */
        data object Edge : NameProblem

        /** A Windows device name (`CON`, `NUL`, `COM1`, ...), with any extension. */
        data object Reserved : NameProblem

        /** More than 255 bytes in UTF-8 (a Cyrillic letter takes two). */
        data object TooLong : NameProblem

        /** A separate accent mark that has no one-letter form. */
        data class AccentMark(val code: String) : NameProblem
    }

    private const val FORBIDDEN = "/\\:*?\"<>|"
    private val DEVICE_NAMES = setOf("con", "prn", "aux", "nul") +
        (1..9).flatMap { listOf("com$it", "lpt$it") }

    /**
     * Why [name] (already [nfc]) cannot be the name of a new file or folder, or null when it
     * can (docs/m16.md §3S.4). Letters of any language are fine; the rules keep a project
     * usable in the shared folder, on SD cards and in a zip unpacked on Windows.
     */
    fun newNameProblem(name: String): NameProblem? {
        if (name.isEmpty() || name == "." || name == "..") return NameProblem.Empty
        var i = 0
        while (i < name.length) {
            val cp = name.codePointAt(i)
            if (cp < 0x20 || cp == 0x7f || (cp < 0x80 && cp.toChar() in FORBIDDEN)) {
                return NameProblem.BadChar(String(Character.toChars(cp)))
            }
            i += Character.charCount(cp)
        }
        if (name.first() == ' ' || name.first() == '.' || name.last() == ' ' || name.last() == '.') return NameProblem.Edge
        if (name.substringBefore('.').trimEnd().lowercase() in DEVICE_NAMES) return NameProblem.Reserved
        if (name.toByteArray(Charsets.UTF_8).size > 255) return NameProblem.TooLong
        var j = 0
        while (j < name.length) {
            val cp = name.codePointAt(j)
            if (isCombiningMark(cp)) return NameProblem.AccentMark("U+" + Integer.toHexString(cp).uppercase().padStart(4, '0'))
            j += Character.charCount(cp)
        }
        return null
    }

    internal val dirsFirst = compareBy<FileEntry>({ !it.isDirectory }, { it.name.lowercase() }, { it.name })
}

/** A project in the app's private storage: plain files (`filesDir/projects/<id>/`). */
class InternalProjectStorage(val root: File) : ProjectStorage {
    private fun file(path: String): File {
        val p = ProjectPaths.normalize(path)
        return if (p.isEmpty()) root else File(root, p)
    }

    private fun entry(f: File, path: String) =
        FileEntry(f.name, path, f.isDirectory, if (f.isFile) f.length() else 0L, f.lastModified())

    override suspend fun list(dir: String): List<FileEntry> = withContext(Dispatchers.IO) {
        val d = ProjectPaths.normalize(dir)
        val f = file(d)
        val children = f.listFiles() ?: throw FileNotFoundException("no folder: $dir")
        children.map { entry(it, ProjectPaths.join(d, it.name)) }.sortedWith(ProjectPaths.dirsFirst)
    }

    override suspend fun stat(path: String): FileEntry? = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        file(p).takeIf { it.exists() }?.let { entry(it, p) }
    }

    override suspend fun read(path: String): ByteArray = withContext(Dispatchers.IO) { file(path).readBytes() }

    override suspend fun write(path: String, data: ByteArray) = writeWith(path) { it.write(data) }

    override suspend fun writeFrom(path: String, source: InputStream) = writeWith(path) { source.copyTo(it, 1 shl 16) }

    override suspend fun readTo(path: String, out: OutputStream) = withContext(Dispatchers.IO) {
        file(path).inputStream().use { it.copyTo(out, 1 shl 16) }
        Unit
    }

    private suspend fun writeWith(path: String, body: (OutputStream) -> Unit) = withContext(Dispatchers.IO) {
        val target = file(path)
        if (target == root) throw IOException("cannot write the project folder itself")
        target.parentFile?.mkdirs()
        // Write next to the file, sync it to the disk, then rename over it: an interrupted
        // save (crash, empty battery) leaves the old file or the new one, never half a file.
        val tmp = File(target.parentFile, ".${target.name}.tmp")
        try {
            FileOutputStream(tmp).use {
                body(it)
                it.fd.sync()
            }
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
        if (!tmp.renameTo(target)) {
            tmp.delete()
            throw IOException("cannot write ${target.name}")
        }
    }

    override suspend fun createDirectory(path: String) = withContext(Dispatchers.IO) {
        val d = file(path)
        if (!d.isDirectory && !d.mkdirs()) throw IOException("cannot create folder $path")
    }

    override suspend fun delete(path: String) = withContext(Dispatchers.IO) {
        val f = file(path)
        if (f == root) throw IOException("cannot delete the project folder itself")
        if (f.exists() && !f.deleteRecursively()) throw IOException("cannot delete $path")
    }

    override suspend fun rename(path: String, newName: String): String = withContext(Dispatchers.IO) {
        if (!ProjectPaths.isValidName(newName)) throw IOException("invalid name: $newName")
        val p = ProjectPaths.normalize(path)
        val from = file(p)
        val newPath = ProjectPaths.join(ProjectPaths.parent(p), newName)
        val to = file(newPath)
        if (to.exists()) throw IOException("$newName already exists")
        if (!from.renameTo(to)) throw IOException("cannot rename $path")
        newPath
    }
}
