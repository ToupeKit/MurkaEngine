package com.kbs.murkaengine.editor.project

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * A project in a folder the user picked (Storage Access Framework, docs/ARCHITECTURE.md §11.4).
 * [treeUri] is the granted tree, [rootDocumentId] the project folder inside it (the tree's own
 * folder or a subfolder of it).
 *
 * Handles the SAF pitfalls listed in §11.4: one child query per folder with a small projection
 * and cached document ids instead of `DocumentFile.findFile`; files are created as
 * `application/octet-stream` and their resulting names are checked (no `.txt` appended, no
 * silent `name (1)`); writes use mode `"wt"` (truncate); no rename-over.
 */
class SafProjectStorage(
    private val resolver: ContentResolver,
    val treeUri: Uri,
    val rootDocumentId: String,
) : ProjectStorage {
    private val ids = ConcurrentHashMap<String, String>().apply { put("", rootDocumentId) }

    private fun docUri(id: String): Uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)

    private class Child(val id: String, val name: String, val mime: String, val size: Long, val modified: Long)

    private fun children(parentId: String): List<Child> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
        val projection = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
        )
        val cursor = resolver.query(uri, projection, null, null, null)
            ?: throw FileNotFoundException("folder not available")
        return cursor.use { c ->
            buildList {
                while (c.moveToNext()) {
                    val id = c.getString(0) ?: continue
                    val name = c.getString(1) ?: continue
                    // The folder's app names the documents: a name that is not one plain path
                    // part ("a/../../x", "..") could make a path leave the project, or the run
                    // mirror write outside its folder. Such a document is skipped.
                    if (!ProjectPaths.isValidName(name)) continue
                    add(
                        Child(
                            id, name, c.getString(2) ?: "",
                            if (c.isNull(3)) 0L else c.getLong(3),
                            if (c.isNull(4)) 0L else c.getLong(4),
                        ),
                    )
                }
            }
        }
    }

    /** The document id of [path] (normalized), or null when it does not exist. */
    private fun resolve(path: String): String? {
        ids[path]?.let { return it }
        val parent = ProjectPaths.parent(path)
        val parentId = resolve(parent) ?: return null
        val name = ProjectPaths.name(path)
        var found: String? = null
        // One query caches every sibling, so walking a folder costs one IPC, not one per file.
        for (child in children(parentId)) {
            val childPath = ProjectPaths.join(parent, child.name)
            ids[childPath] = child.id
            if (child.name == name) found = child.id
        }
        return found
    }

    private fun forget(path: String) {
        ids.keys.removeAll { it == path || it.startsWith("$path/") }
    }

    private fun toEntry(c: Child, path: String) =
        FileEntry(c.name, path, c.mime == Document.MIME_TYPE_DIR, c.size, c.modified)

    /** True when the folder can be read (the permission is still there and it exists). */
    suspend fun isAvailable(): Boolean = withContext(Dispatchers.IO) {
        try {
            resolver.query(docUri(rootDocumentId), arrayOf(Document.COLUMN_DOCUMENT_ID), null, null, null)
                ?.use { it.moveToFirst() } ?: false
        } catch (_: SecurityException) {
            false
        } catch (_: Exception) {
            false
        }
    }

    override suspend fun list(dir: String): List<FileEntry> = withContext(Dispatchers.IO) {
        val d = ProjectPaths.normalize(dir)
        val id = resolve(d) ?: throw FileNotFoundException("no folder: $dir")
        children(id).map { c ->
            val p = ProjectPaths.join(d, c.name)
            ids[p] = c.id
            toEntry(c, p)
        }.sortedWith(ProjectPaths.dirsFirst)
    }

    override suspend fun stat(path: String): FileEntry? = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        if (p.isEmpty()) return@withContext FileEntry("", "", true, 0, 0)
        val parentId = resolve(ProjectPaths.parent(p)) ?: return@withContext null
        children(parentId).firstOrNull { it.name == ProjectPaths.name(p) }?.let { toEntry(it, p) }
    }

    override suspend fun read(path: String): ByteArray = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        val id = resolve(p) ?: throw FileNotFoundException("no file: $path")
        resolver.openInputStream(docUri(id))?.use { it.readBytes() }
            ?: throw IOException("cannot read $path")
    }

    /** Creates a child document and checks that the provider kept the name. */
    private fun create(parentId: String, name: String, mime: String): String {
        val uri = DocumentsContract.createDocument(resolver, docUri(parentId), mime, name)
            ?: throw IOException("cannot create $name")
        val id = DocumentsContract.getDocumentId(uri)
        val actual = resolver.query(uri, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
        if (actual != name) {
            // The provider renamed it ("a.murka.txt", "a (1).murka"): undo, never keep a wrong name.
            runCatching { DocumentsContract.deleteDocument(resolver, uri) }
            throw IOException("the folder's app changed the name $name to $actual")
        }
        return id
    }

    private fun ensureDir(path: String): String {
        resolve(path)?.let { return it }
        val parentId = ensureDir(ProjectPaths.parent(path))
        return create(parentId, ProjectPaths.name(path), Document.MIME_TYPE_DIR).also { ids[path] = it }
    }

    override suspend fun write(path: String, data: ByteArray) = writeWith(path) { it.write(data) }

    override suspend fun writeFrom(path: String, source: InputStream) = writeWith(path) { source.copyTo(it, 1 shl 16) }

    override suspend fun readTo(path: String, out: OutputStream) = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        val id = resolve(p) ?: throw FileNotFoundException("no file: $path")
        resolver.openInputStream(docUri(id))?.use { it.copyTo(out, 1 shl 16) }
            ?: throw IOException("cannot read $path")
        Unit
    }

    private suspend fun writeWith(path: String, body: (OutputStream) -> Unit) = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        if (p.isEmpty()) throw IOException("cannot write the project folder itself")
        val id = resolve(p) ?: run {
            val parentId = ensureDir(ProjectPaths.parent(p))
            create(parentId, ProjectPaths.name(p), "application/octet-stream").also { ids[p] = it }
        }
        // "wt": plain "w" does not truncate on some Android versions (stale bytes at the end).
        resolver.openOutputStream(docUri(id), "wt")?.use(body)
            ?: throw IOException("cannot write $path")
        Unit
    }

    override suspend fun createDirectory(path: String) = withContext(Dispatchers.IO) {
        ensureDir(ProjectPaths.normalize(path))
        Unit
    }

    override suspend fun delete(path: String) = withContext(Dispatchers.IO) {
        val p = ProjectPaths.normalize(path)
        if (p.isEmpty()) throw IOException("cannot delete the project folder itself")
        val id = resolve(p) ?: return@withContext
        if (!DocumentsContract.deleteDocument(resolver, docUri(id))) throw IOException("cannot delete $path")
        forget(p)
    }

    override suspend fun rename(path: String, newName: String): String = withContext(Dispatchers.IO) {
        if (!ProjectPaths.isValidName(newName)) throw IOException("invalid name: $newName")
        val p = ProjectPaths.normalize(path)
        val id = resolve(p) ?: throw FileNotFoundException("no file: $path")
        val newPath = ProjectPaths.join(ProjectPaths.parent(p), newName)
        if (resolve(newPath) != null) throw IOException("$newName already exists")
        // Null is also what a provider returns when the document id did not change (failures
        // throw), so the old id is kept then.
        val newUri = DocumentsContract.renameDocument(resolver, docUri(id), newName)
        forget(p)
        val newId = newUri?.let(DocumentsContract::getDocumentId) ?: id
        val actual = resolver.query(docUri(newId), arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
        if (actual != newName) throw IOException("cannot rename $path to $newName")
        ids[newPath] = newId
        newPath
    }
}
