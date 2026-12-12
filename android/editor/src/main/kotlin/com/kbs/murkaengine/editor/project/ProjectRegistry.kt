package com.kbs.murkaengine.editor.project

import java.io.File
import java.io.IOException

/** Where a project's files live (docs/ARCHITECTURE.md §11.4). */
sealed interface ProjectLocation {
    /** `filesDir/projects/<id>/`. */
    data object Internal : ProjectLocation

    /** A folder picked with the system picker: the granted tree and the project folder in it. */
    data class Folder(val treeUri: String, val documentId: String) : ProjectLocation
}

data class RegistryEntry(
    val id: String,
    /** The project's `name`, cached for the list (the manifest stays the authority). */
    val name: String,
    val location: ProjectLocation,
    val created: Long,
    val lastOpened: Long,
)

/**
 * The editor's list of projects, in its private storage. Stored in the engine's data syntax
 * (header `mreg 1`, one `projects = [...]` entry), so it reuses the manifest reader and stays
 * readable when debugging. Writes are atomic (temporary file + rename).
 */
class ProjectRegistry(private val file: File) {
    @Volatile
    var entries: List<RegistryEntry> = emptyList()
        private set

    /** Reads the file; a missing file is an empty registry, a broken one is kept aside. */
    @Synchronized
    fun load(): List<RegistryEntry> {
        entries = if (file.isFile) {
            try {
                decode(file.readText())
            } catch (e: Exception) {
                // Never lose the user's list silently: keep the broken file for inspection.
                file.copyTo(File(file.parentFile, file.name + ".broken"), overwrite = true)
                emptyList()
            }
        } else {
            emptyList()
        }
        return entries
    }

    @Synchronized
    fun add(entry: RegistryEntry) = save(entries.filter { it.id != entry.id } + entry)

    @Synchronized
    fun update(id: String, change: (RegistryEntry) -> RegistryEntry) =
        save(entries.map { if (it.id == id) change(it) else it })

    @Synchronized
    fun remove(id: String) = save(entries.filter { it.id != id })

    fun get(id: String): RegistryEntry? = entries.firstOrNull { it.id == id }

    private fun save(list: List<RegistryEntry>) {
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, file.name + ".tmp")
        tmp.writeText(encode(list))
        if (!tmp.renameTo(file)) {
            tmp.delete()
            throw IOException("cannot save the project list")
        }
        entries = list
    }

    companion object {
        private const val HEADER = "mreg 1"

        fun encode(list: List<RegistryEntry>): String {
            val items = list.map { e ->
                val fields = ArrayList<Pair<String, DataValue>>()
                fields += "id" to DataValue.Str(e.id)
                fields += "name" to DataValue.Str(e.name)
                when (val l = e.location) {
                    ProjectLocation.Internal -> fields += "storage" to DataValue.Str("internal")
                    is ProjectLocation.Folder -> {
                        fields += "storage" to DataValue.Str("folder")
                        fields += "tree" to DataValue.Str(l.treeUri)
                        fields += "document" to DataValue.Str(l.documentId)
                    }
                }
                fields += "created" to DataValue.Int(e.created)
                fields += "lastOpened" to DataValue.Int(e.lastOpened)
                DataValue.MapValue(fields)
            }
            return "$HEADER\n\n" + assignment("projects", DataValue.ListValue(items)) + "\n"
        }

        fun decode(text: String): List<RegistryEntry> {
            val tokens = tokenize(text).filter { it.kind != Tok.NEWLINE }
            val r = ValueReader(tokens)
            val h = r.next()
            val v = r.next()
            if (h.text != "mreg" || v.kind != Tok.INT || v.intValue != 1L) r.fail("not a project list", h)
            val out = ArrayList<RegistryEntry>()
            while (r.peek.kind != Tok.EOF) {
                val key = r.next()
                r.expectPunct("=")
                val value = r.value()
                if (key.text != "projects") continue // a newer editor's data: ignored
                for (item in (value as? DataValue.ListValue)?.items.orEmpty()) {
                    val m = item as? DataValue.MapValue ?: continue
                    fun str(k: String) = (m[k] as? DataValue.Str)?.value
                    fun long(k: String) = (m[k] as? DataValue.Int)?.value ?: 0L
                    val id = str("id") ?: continue
                    val location = when (str("storage")) {
                        "internal" -> ProjectLocation.Internal
                        "folder" -> ProjectLocation.Folder(str("tree") ?: continue, str("document") ?: continue)
                        else -> continue
                    }
                    out += RegistryEntry(id, str("name") ?: "", location, long("created"), long("lastOpened"))
                }
            }
            return out
        }
    }
}
