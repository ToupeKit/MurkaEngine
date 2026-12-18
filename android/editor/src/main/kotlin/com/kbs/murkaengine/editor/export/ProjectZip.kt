package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.project.MprojDocument
import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.project.ProjectStorage
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/**
 * Project `.zip` export and import (docs/export.md §14), with plain `java.util.zip`.
 *
 * Export writes every project file under one top folder named after the game, leaving out
 * the editor's `.murka/`, the top-level `export/` (built APKs) and signing keys. Import
 * accepts `project.mproj` at the root or inside exactly one top folder (zips made by
 * computer tools), and refuses unsafe archives: names that leave the project (zip slip),
 * absolute names, drive letters, too many entries, more data than the phone has room for,
 * and entries that inflate past their declared size (zip bombs).
 */
object ProjectZip {
    const val MAX_ENTRIES = 60_000

    /** Room left on the phone after an import. */
    const val FREE_SPACE_MARGIN = 50L shl 20

    data class ExportSummary(val files: Int, val skippedKeys: List<String>)

    /** Signing keys never go into a project zip or an APK (murka-export's `is_signing_key`). */
    fun isSigningKey(name: String): Boolean =
        name.substringAfterLast('.', "").lowercase() in setOf("jks", "keystore", "p12", "pfx", "pem", "key")

    /** The folder name of a game in a zip (`Cat Runner` → `Cat Runner`; unsafe characters → `_`). */
    fun folderName(gameName: String): String {
        val clean = ProjectPaths.nfc(gameName).map { c -> if (c < ' ' || c in "/\\:*?\"<>|") '_' else c }.joinToString("").trim().trim('.')
        // At most 80 UTF-16 units, cut on a code point boundary (never half a surrogate pair).
        var end = minOf(clean.length, 80)
        if (end < clean.length && Character.isLowSurrogate(clean[end]) && Character.isHighSurrogate(clean[end - 1])) end--
        return clean.substring(0, end).ifEmpty { "game" }
    }

    /** Writes the project in [storage] as a zip into [out] (the caller closes [out]). */
    suspend fun export(storage: ProjectStorage, out: OutputStream, gameName: String): ExportSummary = withContext(Dispatchers.IO) {
        val top = folderName(gameName)
        val skipped = ArrayList<String>()
        var files = 0
        val zip = ZipOutputStream(out)
        suspend fun walk(dir: String) {
            for (e in storage.list(dir)) {
                ensureActive()
                if (dir.isEmpty() && e.isDirectory && (e.name == ".murka" || e.name == "export")) continue
                if (e.isDirectory) {
                    walk(e.path)
                } else if (isSigningKey(e.name)) {
                    skipped += e.path
                } else {
                    zip.putNextEntry(ZipEntry("$top/${e.path}").apply { if (e.lastModified > 0) time = e.lastModified })
                    storage.readTo(e.path, zip)
                    zip.closeEntry()
                    files++
                }
            }
        }
        walk("")
        zip.finish()
        ExportSummary(files, skipped)
    }

    /** Why a zip cannot be imported. */
    sealed class ImportProblem(message: String) : IOException(message) {
        class NotZip : ImportProblem("not a zip file")
        /** The names are not UTF-8 (old DOS/Windows zips); no encoding is guessed (docs/m16.md §9, 121a). */
        class BadNames : ImportProblem("the file names in the zip are not UTF-8")
        class NoProject : ImportProblem("no project.mproj at the top of the zip or in its only folder")
        class Unsafe(val name: String) : ImportProblem("unsafe file name in the zip: $name")
        class TooManyFiles(val count: Int) : ImportProblem("the zip has $count files; at most $MAX_ENTRIES")
        class NoRoom(val needed: Long, val free: Long) : ImportProblem("not enough space: needs $needed bytes, $free free")
        class Inflates(val name: String) : ImportProblem("$name holds more data than the zip says")
    }

    /**
     * Opens [file] as a zip. A zip that opens as ISO-8859-1 (which accepts any byte) but not as
     * UTF-8 is a good zip with old-encoding names: [ImportProblem.BadNames] instead of [ImportProblem.NotZip].
     * Names the platform refuses as unsafe (message mentions "path") are passed on as they are.
     */
    fun open(file: java.io.File): ZipFile = try {
        ZipFile(file)
    } catch (e: Exception) {
        if (e !is java.util.zip.ZipException && e !is IllegalArgumentException) throw e
        if ("path" in e.message.orEmpty()) throw e
        val readable = runCatching { ZipFile(file, Charsets.ISO_8859_1).use { true } }.getOrDefault(false)
        throw if (readable) ImportProblem.BadNames() else ImportProblem.NotZip()
    }

    /** One file to extract: its zip entry name and its project path. */
    data class PlannedFile(val entryName: String, val path: String, val size: Long)

    /** What an import would do. */
    data class Plan(val files: List<PlannedFile>, val totalSize: Long, val gameName: String?, val skippedKeys: List<String>)

    /**
     * A zip entry name as a safe project path, or [ImportProblem.Unsafe]. Letters with accents
     * become one code point (NFC): zips made on macOS store `й` as `и` + U+0306, and the
     * engine compares paths exactly (docs/m16.md §3S.3).
     */
    fun safePath(name: String): String {
        val n = name.replace('\\', '/')
        val unsafe = n.startsWith("/") || Regex("^[A-Za-z]:").containsMatchIn(n) ||
            n.split('/').any { it == ".." } || n.any { it.code < 0x20 || it.code == 0x7f }
        if (unsafe) throw ImportProblem.Unsafe(name)
        return try {
            ProjectPaths.normalize(ProjectPaths.nfc(n))
        } catch (_: IOException) {
            throw ImportProblem.Unsafe(name)
        }
    }

    /** Files computer tools add that are not part of a project. */
    private fun isJunk(path: String): Boolean =
        path.startsWith("__MACOSX/") || path == "__MACOSX" || path.substringAfterLast('/') == ".DS_Store"

    /**
     * Reads the central directory of [zip] (sizes as declared there) and decides what to
     * extract; the game's name comes from its project.mproj. [freeBytes] is the room left on
     * the phone.
     */
    fun plan(zip: ZipFile, freeBytes: Long): Plan {
        val entries = zip.entries().asSequence().toList()
        if (entries.size > MAX_ENTRIES) throw ImportProblem.TooManyFiles(entries.size)
        // Entries that name one file (`a.txt` and `./a.txt`, `й` and `и` + U+0306): the last
        // one wins, as when they were extracted one over the other.
        val byPath = LinkedHashMap<String, ZipEntry>()
        for (e in entries) {
            val path = safePath(e.name)
            if (e.isDirectory || path.isEmpty() || isJunk(path)) continue
            byPath.remove(path)
            byPath[path] = e
        }
        val files = byPath.map { (path, e) -> e to path }
        val prefix = when {
            files.any { it.second == MprojDocument.FILE_NAME } -> ""
            else -> {
                val tops = files.map { it.second.substringBefore('/', "") }.toSet()
                val top = tops.singleOrNull()?.takeIf { it.isNotEmpty() }
                if (top != null && files.any { it.second == "$top/${MprojDocument.FILE_NAME}" }) "$top/" else throw ImportProblem.NoProject()
            }
        }
        val planned = ArrayList<PlannedFile>()
        val keys = ArrayList<String>()
        for ((e, path) in files) {
            if (!path.startsWith(prefix)) continue
            val rel = path.removePrefix(prefix)
            when {
                rel.split('/').first() == ".murka" -> Unit
                isSigningKey(rel) -> keys += rel
                else -> planned += PlannedFile(e.name, rel, e.size.coerceAtLeast(0))
            }
        }
        val total = planned.sumOf { it.size }
        if (total + FREE_SPACE_MARGIN > freeBytes) throw ImportProblem.NoRoom(total + FREE_SPACE_MARGIN, freeBytes)
        val manifest = files.first { it.second == prefix + MprojDocument.FILE_NAME }.first
        val name = runCatching {
            if (manifest.size > (1 shl 20)) return@runCatching null
            val text = zip.getInputStream(manifest).use { limited(it, manifest.size, manifest.name).readBytes() }.toString(Charsets.UTF_8)
            MprojDocument.parse(text).name
        }.getOrNull()
        return Plan(planned, total, name, keys)
    }

    /**
     * Copies the picked zip into the editor's cache, at most [room] bytes: a file bigger than
     * the room left on the phone fails with [ImportProblem.NoRoom] instead of filling the disk.
     */
    fun copyLimited(input: InputStream, out: OutputStream, room: Long): Long {
        val buf = ByteArray(1 shl 16)
        var total = 0L
        while (true) {
            val n = input.read(buf)
            if (n < 0) return total
            total += n
            if (total > room) throw ImportProblem.NoRoom(total, room.coerceAtLeast(0))
            out.write(buf, 0, n)
        }
    }

    /**
     * Planned files that already exist in [storage], a folder the user picked that holds other
     * files ([existingTop]: the names directly in it). An import never overwrites them.
     */
    suspend fun conflicts(plan: Plan, storage: ProjectStorage, existingTop: Set<String>): List<String> {
        val result = ArrayList<String>()
        for (f in plan.files) {
            if (f.path.substringBefore('/') !in existingTop) continue
            if (storage.stat(f.path) != null) result += f.path
        }
        return result
    }

    /** Reads at most [declared] bytes; more data means a lying zip ([ImportProblem.Inflates]). */
    fun limited(input: InputStream, declared: Long, name: String): InputStream = object : FilterInputStream(input) {
        private var count = 0L

        private fun counted(n: Int): Int {
            if (n > 0) {
                count += n
                if (count > declared) throw ImportProblem.Inflates(name)
            }
            return n
        }

        override fun read(): Int {
            val b = super.read()
            if (b >= 0) counted(1)
            return b
        }

        override fun read(b: ByteArray, off: Int, len: Int): Int = counted(super.read(b, off, len))
    }

    /**
     * Writes the planned files into [storage] (a new, empty project), the manifest last, so a
     * folder only counts as a project once everything is there. [onFile] reports progress.
     */
    suspend fun extract(zip: ZipFile, plan: Plan, storage: ProjectStorage, onFile: (Int) -> Unit = {}) = withContext(Dispatchers.IO) {
        val ordered = plan.files.sortedBy { it.path == MprojDocument.FILE_NAME }
        ordered.forEachIndexed { i, f ->
            ensureActive()
            val entry = zip.getEntry(f.entryName) ?: throw IOException("${f.entryName} is missing in the zip")
            zip.getInputStream(entry).use { storage.writeFrom(f.path, limited(it, f.size, f.entryName)) }
            onFile(i + 1)
        }
    }

    /** [name], or `name (2)`, `name (3)`, ... when a project of the list already has it. */
    fun uniqueName(name: String, taken: Collection<String>): String {
        val base = name.trim().ifEmpty { "Game" }
        val lower = taken.map { it.lowercase() }.toSet()
        if (base.lowercase() !in lower) return base
        var n = 2
        while ("$base ($n)".lowercase() in lower) n++
        return "$base ($n)"
    }
}
