package com.kbs.murkaengine.editor.project

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.File
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

enum class ProjectStatus {
    Available,

    /** The folder permission was revoked (or the app was reinstalled). */
    NoAccess,

    /** The folder or its `project.mproj` is gone (deleted, SD card removed). */
    Missing,
}

data class ProjectSummary(val entry: RegistryEntry, val status: ProjectStatus) {
    val id: String get() = entry.id
    val name: String get() = entry.name
    val isFolder: Boolean get() = entry.location is ProjectLocation.Folder
}

/** Where a new project goes; a folder target is a tree the user just granted. */
sealed interface NewProjectTarget {
    data object Internal : NewProjectTarget
    data class Folder(val treeUri: Uri) : NewProjectTarget
}

sealed interface CreateResult {
    data class Created(val id: String) : CreateResult

    /** The picked folder already holds a project.mproj; nothing was written. */
    data object ProjectExists : CreateResult

    /** A zip import into a picked folder would overwrite files already there ([paths]). */
    data class FilesExist(val paths: List<String>) : CreateResult
    data class Failed(val message: String) : CreateResult
}

/** What a picked folder holds, for the create dialog (decision 44b). */
data class FolderInfo(
    val displayName: String,
    /** Files and folders directly in it. */
    val entryCount: Int,
    /** The `name` of the project.mproj already there (or "" when it has none), null without one. */
    val existingProject: String?,
    /** The id of the list entry that already uses this folder, if any. */
    val listedId: String?,
)

sealed interface AddResult {
    data class Added(val id: String) : AddResult
    data class AlreadyListed(val id: String) : AddResult
    data class Failed(val message: String) : AddResult
}

/**
 * Projects of the editor: the registry (docs/ARCHITECTURE.md §11.4) plus the storage of each
 * project. The list survives restarts; folder projects whose permission or folder is gone
 * stay in the list with a status instead of failing.
 */
class ProjectRepository(private val context: Context) {
    private val resolver = context.contentResolver
    private val registry = ProjectRegistry(File(context.filesDir, "projects.mreg"))
    private val projectsDir = File(context.filesDir, "projects")
    private val mutex = Mutex()

    private val _projects = MutableStateFlow<List<ProjectSummary>?>(null)

    /** Null until the first load; most recently opened first. */
    val projects: StateFlow<List<ProjectSummary>?> = _projects.asStateFlow()

    fun storageFor(entry: RegistryEntry): ProjectStorage = when (val l = entry.location) {
        ProjectLocation.Internal -> InternalProjectStorage(File(projectsDir, entry.id))
        is ProjectLocation.Folder -> SafProjectStorage(resolver, Uri.parse(l.treeUri), l.documentId)
    }

    fun entry(id: String): RegistryEntry? = registry.get(id)

    /** Re-reads the registry and checks every project (folder projects cost one query each). */
    suspend fun refresh() = mutex.withLock {
        val entries = withContext(Dispatchers.IO) { registry.load() }
        _projects.value = entries.map { ProjectSummary(it, status(it)) }.sorted()
    }

    private fun List<ProjectSummary>.sorted() =
        sortedByDescending { maxOf(it.entry.lastOpened, it.entry.created) }

    private suspend fun publish() {
        val old = _projects.value.orEmpty().associateBy { it.id }
        _projects.value = registry.entries.map { e ->
            ProjectSummary(e, old[e.id]?.status ?: status(e))
        }.sorted()
    }

    private suspend fun status(entry: RegistryEntry): ProjectStatus = withContext(Dispatchers.IO) {
        when (val l = entry.location) {
            ProjectLocation.Internal ->
                if (File(File(projectsDir, entry.id), MprojDocument.FILE_NAME).isFile) ProjectStatus.Available else ProjectStatus.Missing
            is ProjectLocation.Folder -> {
                val tree = Uri.parse(l.treeUri)
                val granted = resolver.persistedUriPermissions.any {
                    it.uri == tree && it.isReadPermission && it.isWritePermission
                }
                if (!granted) {
                    ProjectStatus.NoAccess
                } else {
                    val storage = SafProjectStorage(resolver, tree, l.documentId)
                    val ok = storage.isAvailable() && runCatching { storage.stat(MprojDocument.FILE_NAME) }.getOrNull() != null
                    if (ok) ProjectStatus.Available else ProjectStatus.Missing
                }
            }
        }
    }

    /** Keeps the access to a picked tree across restarts. */
    fun takePermission(treeUri: Uri) {
        resolver.takePersistableUriPermission(
            treeUri,
            Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        )
    }

    /** Releases a tree no project uses any more (the number of grants is limited, §11.4). */
    private fun releaseIfUnused(treeUri: String) {
        if (registry.entries.none { (it.location as? ProjectLocation.Folder)?.treeUri == treeUri }) {
            runCatching {
                resolver.releasePersistableUriPermission(
                    Uri.parse(treeUri),
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
                )
            }
        }
    }

    /**
     * Creates a project. A folder target is the project folder itself (decision 44b): the
     * files go directly into the picked folder, next to whatever is already there. A folder
     * that already has a project.mproj is never overwritten, and an existing starter script
     * name (`main.murka`) is kept as it is.
     */
    suspend fun create(settings: NewProjectSettings, target: NewProjectTarget): CreateResult = mutex.withLock {
        val id = UUID.randomUUID().toString()
        val now = System.currentTimeMillis()
        try {
            val location: ProjectLocation
            val storage: ProjectStorage
            when (target) {
                NewProjectTarget.Internal -> {
                    location = ProjectLocation.Internal
                    storage = InternalProjectStorage(File(projectsDir, id))
                }
                is NewProjectTarget.Folder -> {
                    val treeId = DocumentsContract.getTreeDocumentId(target.treeUri)
                    location = ProjectLocation.Folder(target.treeUri.toString(), treeId)
                    storage = SafProjectStorage(resolver, target.treeUri, treeId)
                    if (storage.stat(MprojDocument.FILE_NAME) != null) return@withLock CreateResult.ProjectExists
                }
            }
            storage.createDirectory("")
            val script = "main" + settings.extension.suffix
            if (storage.stat(script) == null) storage.writeText(script, MprojDocument.starterScript())
            // The manifest last: a folder only counts as a project once everything is there.
            storage.writeText(MprojDocument.FILE_NAME, MprojDocument.newProject(settings))
            withContext(Dispatchers.IO) { registry.add(RegistryEntry(id, settings.name, location, now, 0L)) }
            _projects.value = (_projects.value.orEmpty() + ProjectSummary(registry.get(id)!!, ProjectStatus.Available)).sorted()
            CreateResult.Created(id)
        } catch (e: Exception) {
            if (target == NewProjectTarget.Internal) File(projectsDir, id).deleteRecursively()
            CreateResult.Failed(e.message ?: e.javaClass.simpleName)
        }
    }

    /** Looks into a picked folder: its name, how full it is, and whether it is a project already. */
    suspend fun inspectFolder(treeUri: Uri): FolderInfo = withContext(Dispatchers.IO) {
        val treeId = DocumentsContract.getTreeDocumentId(treeUri)
        val storage = SafProjectStorage(resolver, treeUri, treeId)
        val entries = storage.list("")
        val name = resolver.query(
            DocumentsContract.buildDocumentUriUsingTree(treeUri, treeId),
            arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null,
        )?.use { if (it.moveToFirst()) it.getString(0) else null } ?: treeId.substringAfterLast('/').substringAfterLast(':')
        val existing = if (entries.any { it.name == MprojDocument.FILE_NAME && !it.isDirectory }) {
            runCatching { MprojDocument.parse(storage.readText(MprojDocument.FILE_NAME)).name }.getOrNull() ?: ""
        } else {
            null
        }
        FolderInfo(name, entries.size, existing, listedIdFor(treeUri, treeId))
    }

    private fun listedIdFor(treeUri: Uri, docId: String): String? = registry.entries.firstOrNull {
        val l = it.location as? ProjectLocation.Folder
        l != null && l.treeUri == treeUri.toString() && l.documentId == docId
    }?.id

    /** Adds the project that a picked folder already holds to the list (nothing in it changes). */
    suspend fun addExisting(treeUri: Uri): AddResult = mutex.withLock {
        try {
            val treeId = DocumentsContract.getTreeDocumentId(treeUri)
            listedIdFor(treeUri, treeId)?.let { return@withLock AddResult.AlreadyListed(it) }
            val doc = MprojDocument.parse(SafProjectStorage(resolver, treeUri, treeId).readText(MprojDocument.FILE_NAME))
            val id = UUID.randomUUID().toString()
            val entry = RegistryEntry(id, doc.name ?: "", ProjectLocation.Folder(treeUri.toString(), treeId), System.currentTimeMillis(), 0L)
            withContext(Dispatchers.IO) { registry.add(entry) }
            _projects.value = (_projects.value.orEmpty() + ProjectSummary(entry, ProjectStatus.Available)).sorted()
            AddResult.Added(id)
        } catch (e: Exception) {
            AddResult.Failed(e.message ?: e.javaClass.simpleName)
        }
    }

    /**
     * Imports a project zip (docs/export.md §14) as a new project (always a new id) named
     * [name] (made unique in the list). A folder target is the project folder itself, like
     * [create]; one that already holds a project.mproj, or files of the same names as files
     * of the zip, is refused. A failed import removes what it wrote.
     */
    suspend fun importZip(
        zip: java.util.zip.ZipFile,
        plan: com.kbs.murkaengine.editor.export.ProjectZip.Plan,
        name: String,
        target: NewProjectTarget,
        onFile: (Int) -> Unit = {},
    ): CreateResult = mutex.withLock {
        val id = UUID.randomUUID().toString()
        val unique = com.kbs.murkaengine.editor.export.ProjectZip.uniqueName(name, registry.entries.map { it.name })
        var storage: ProjectStorage? = null
        var existingTop = emptySet<String>()
        try {
            val location: ProjectLocation
            when (target) {
                NewProjectTarget.Internal -> {
                    location = ProjectLocation.Internal
                    storage = InternalProjectStorage(File(projectsDir, id))
                }
                is NewProjectTarget.Folder -> {
                    val treeId = DocumentsContract.getTreeDocumentId(target.treeUri)
                    location = ProjectLocation.Folder(target.treeUri.toString(), treeId)
                    storage = SafProjectStorage(resolver, target.treeUri, treeId)
                    if (storage.stat(MprojDocument.FILE_NAME) != null) return@withLock CreateResult.ProjectExists
                    existingTop = storage.list("").map { it.name }.toSet()
                    // Never overwrite the user's own files in the picked folder.
                    val clashes = com.kbs.murkaengine.editor.export.ProjectZip.conflicts(plan, storage, existingTop)
                    if (clashes.isNotEmpty()) return@withLock CreateResult.FilesExist(clashes)
                }
            }
            storage.createDirectory("")
            com.kbs.murkaengine.editor.export.ProjectZip.extract(zip, plan, storage, onFile)
            val doc = MprojDocument.parse(storage.readText(MprojDocument.FILE_NAME))
            doc["name"] = DataValue.Str(unique)
            storage.writeText(MprojDocument.FILE_NAME, doc.text)
            withContext(Dispatchers.IO) { registry.add(RegistryEntry(id, unique, location, System.currentTimeMillis(), 0L)) }
            _projects.value = (_projects.value.orEmpty() + ProjectSummary(registry.get(id)!!, ProjectStatus.Available)).sorted()
            CreateResult.Created(id)
        } catch (e: Exception) {
            withContext(kotlinx.coroutines.NonCancellable + Dispatchers.IO) {
                when (target) {
                    NewProjectTarget.Internal -> File(projectsDir, id).deleteRecursively()
                    is NewProjectTarget.Folder -> storage?.let { s ->
                        val written = plan.files.map { it.path.substringBefore('/') }.toSet() - existingTop
                        for (top in written) runCatching { s.delete(top) }
                    }
                }
            }
            if (e is kotlinx.coroutines.CancellationException) throw e
            CreateResult.Failed(e.message ?: e.javaClass.simpleName)
        }
    }

    /** Gives back the grant of a folder that was picked but not used for a project. */
    fun releaseUnused(treeUri: Uri) = releaseIfUnused(treeUri.toString())

    suspend fun readManifest(entry: RegistryEntry): MprojDocument =
        MprojDocument.parse(storageFor(entry).readText(MprojDocument.FILE_NAME))

    suspend fun writeManifest(entry: RegistryEntry, doc: MprojDocument) {
        storageFor(entry).writeText(MprojDocument.FILE_NAME, doc.text)
        val name = doc.name
        if (name != null && name != entry.name) {
            mutex.withLock {
                withContext(Dispatchers.IO) { registry.update(entry.id) { it.copy(name = name) } }
                publish()
            }
        }
    }

    /** Renames the project: its `name` in project.mproj and in the list (folders keep their names). */
    suspend fun rename(id: String, newName: String) {
        val entry = registry.get(id) ?: return
        val doc = readManifest(entry)
        doc["name"] = DataValue.Str(newName)
        writeManifest(entry, doc)
    }

    suspend fun markOpened(id: String) = mutex.withLock {
        withContext(Dispatchers.IO) { registry.update(id) { it.copy(lastOpened = System.currentTimeMillis()) } }
        publish()
    }

    /**
     * Deletes a project. Internal projects lose their files. Folder projects leave the list;
     * their folder is deleted only with [deleteFolder].
     */
    suspend fun delete(id: String, deleteFolder: Boolean) = mutex.withLock {
        val entry = registry.get(id) ?: return@withLock
        withContext(Dispatchers.IO) {
            when (val l = entry.location) {
                ProjectLocation.Internal -> File(projectsDir, id).deleteRecursively()
                is ProjectLocation.Folder -> if (deleteFolder) {
                    DocumentsContract.deleteDocument(
                        resolver,
                        DocumentsContract.buildDocumentUriUsingTree(Uri.parse(l.treeUri), l.documentId),
                    )
                }
            }
            registry.remove(id)
            (entry.location as? ProjectLocation.Folder)?.let { releaseIfUnused(it.treeUri) }
            // The editor's private data of the project: autosaves, run mirror, run log, saves.
            for (dir in listOf("autosave", "mirror", "runs", "run-saves")) {
                File(File(context.filesDir, dir), id).deleteRecursively()
            }
            // Its last exported APK (docs/export.md §13.4).
            File(File(context.cacheDir, "export"), id).deleteRecursively()
        }
        publish()
    }

    /**
     * Points a folder project at a folder picked again (after the permission was lost):
     * the picked folder must be the project folder (it holds `project.mproj`).
     */
    suspend fun relink(id: String, treeUri: Uri): Boolean = mutex.withLock {
        val entry = registry.get(id) ?: return@withLock false
        val docId = DocumentsContract.getTreeDocumentId(treeUri)
        val storage = SafProjectStorage(resolver, treeUri, docId)
        val ok = runCatching { storage.stat(MprojDocument.FILE_NAME) != null }.getOrDefault(false)
        if (!ok) return@withLock false
        val old = entry.location as? ProjectLocation.Folder
        withContext(Dispatchers.IO) {
            registry.update(id) { it.copy(location = ProjectLocation.Folder(treeUri.toString(), docId)) }
            old?.let { if (it.treeUri != treeUri.toString()) releaseIfUnused(it.treeUri) }
        }
        _projects.value = registry.entries.map { ProjectSummary(it, status(it)) }.sorted()
        true
    }
}
