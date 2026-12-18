package com.kbs.murkaengine.editor.project

import java.io.IOException
import java.io.InputStream

/** A file or folder in the file tree of the drawer; [depth] 0 = in the project folder. */
data class TreeItem(val entry: FileEntry, val depth: Int)

/** File operations of the drawer and resource import, on top of [ProjectStorage]. */
object ProjectFiles {
    /** The largest text file the code editor opens (scripts and scenes are far smaller). */
    const val MAX_TEXT_BYTES = 4L shl 20

    /** Files the code editor opens (text); everything else is a resource. */
    private val textExtensions = setOf("murka", "mpl", "mscn", "mproj", "mcol", "txt", "md", "json", "csv", "xml")

    val scriptExtensions = setOf("murka", "mpl")

    fun extension(name: String): String = name.substringAfterLast('.', "").lowercase()

    fun isText(name: String): Boolean = extension(name) in textExtensions

    fun isScript(name: String): Boolean = extension(name) in scriptExtensions

    /** Hidden entries (`.murka/`, temporary files) and `export/` APKs are not shown. */
    fun isVisible(entry: FileEntry): Boolean =
        !entry.name.startsWith(".") && !(entry.isDirectory && entry.path == "export")

    /**
     * The visible tree: folders first, then files, children of the [expanded] folders under
     * them. One listing per shown folder (cheap for folder projects too).
     */
    suspend fun tree(storage: ProjectStorage, expanded: Set<String>): List<TreeItem> {
        val out = ArrayList<TreeItem>()
        suspend fun walk(dir: String, depth: Int) {
            val entries = try {
                storage.list(dir)
            } catch (_: IOException) {
                return
            }
            for (e in entries) {
                if (!isVisible(e)) continue
                out += TreeItem(e, depth)
                if (e.isDirectory && e.path in expanded && depth < 16) walk(e.path, depth + 1)
            }
        }
        walk("", 0)
        return out
    }

    /**
     * A name like [wanted] that is not in [taken]: `cat.png`, `cat_2.png`, `cat_3.png`, ...
     * (no spaces or brackets, so the path can go straight into a script). Names are compared
     * ignoring case: on case-insensitive storage (SD cards) `Cat.png` and `cat.png` are one
     * file, and in scripts they would only confuse (docs/ARCHITECTURE.md §11.4, pitfall 6).
     */
    fun uniqueName(wanted: String, taken: Set<String>): String {
        val lower = taken.map { it.lowercase() }.toSet()
        if (wanted.lowercase() !in lower) return wanted
        val dot = wanted.lastIndexOf('.')
        val (base, ext) = if (dot > 0) wanted.substring(0, dot) to wanted.substring(dot) else wanted to ""
        var n = 2
        while ("${base}_$n$ext".lowercase() in lower) n++
        return "${base}_$n$ext"
    }

    /** Where an imported file goes by default (docs/editor-ui.md: pictures/, sounds/, fonts/). */
    fun suggestedFolder(name: String, mime: String?): String {
        val ext = extension(name)
        return when {
            mime?.startsWith("image/") == true || ext in setOf("png", "jpg", "jpeg", "webp", "gif", "bmp") -> "pictures"
            mime?.startsWith("audio/") == true || ext in setOf("wav", "ogg", "mp3", "oga", "flac") -> "sounds"
            mime?.startsWith("font/") == true || ext in setOf("ttf", "otf") -> "fonts"
            else -> ""
        }
    }

    /**
     * A file name from the system picker made safe for a project path: no folders, no
     * control characters, never empty or hidden; one-letter accents (NFC) and `_` for the
     * characters new names may not have (docs/m16.md §3S.3, §3S.4), so it passes
     * [ProjectPaths.newNameProblem] unless it keeps an accent with no one-letter form.
     */
    fun cleanImportName(name: String?): String {
        var n = ProjectPaths.nfc(name ?: "").substringAfterLast('/').substringAfterLast('\\')
            .filter { it.code >= 0x20 && it.code != 0x7f }
            .map { if (it in ":*?\"<>|") '_' else it }
            .joinToString("")
            .trim()
        n = n.trimStart('.').trimEnd('.', ' ')
        if (n.isEmpty()) n = "file"
        if (ProjectPaths.newNameProblem(n) == ProjectPaths.NameProblem.Reserved) {
            val dot = n.indexOf('.')
            n = if (dot > 0) n.substring(0, dot) + "_" + n.substring(dot) else n + "_"
        }
        if (n.length <= MAX_NAME) return n
        val dot = n.lastIndexOf('.')
        val ext = if (dot > 0 && n.length - dot <= 16) n.substring(dot) else ""
        var cut = (MAX_NAME - ext.length).coerceAtLeast(1)
        if (cut < n.length && n[cut - 1].isHighSurrogate() && n[cut].isLowSurrogate()) cut--
        val base = n.substring(0, if (ext.isEmpty()) cut else minOf(cut, dot)).trimEnd('.', ' ')
        return base + ext
    }

    private const val MAX_NAME = 120

    /** Extensions of every file type the editor knows (text and assets). */
    private val knownExtensions = textExtensions +
        setOf("png", "jpg", "jpeg", "webp", "gif", "bmp", "wav", "ogg", "mp3", "oga", "flac", "ttf", "otf")

    /** A new script name: the project's extension is added when the user typed none. */
    fun withScriptExtension(name: String, extension: String): String {
        val n = name.trim()
        val last = n.substringAfterLast('/')
        if (last.contains('.') && extension(last) in knownExtensions) return n
        return n.trimEnd('.') + extension
    }

    /** Copies [data] to `<folder>/<name>` without overwriting: returns the path used. */
    suspend fun importFile(storage: ProjectStorage, folder: String, name: String, data: ByteArray): String =
        importFile(storage, folder, name, data.inputStream())

    /** Streams [data] to `<folder>/<name>` without overwriting: returns the path used. */
    suspend fun importFile(storage: ProjectStorage, folder: String, name: String, data: InputStream): String {
        if (folder.isNotEmpty()) storage.createDirectory(folder)
        val unique = uniqueName(name, storage.list(folder).map { it.name }.toSet())
        val path = ProjectPaths.join(folder, unique)
        storage.writeFrom(path, data)
        return path
    }
}
