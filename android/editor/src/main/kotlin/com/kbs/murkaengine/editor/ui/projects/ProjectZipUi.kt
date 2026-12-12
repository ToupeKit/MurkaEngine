package com.kbs.murkaengine.editor.ui.projects

import android.content.Context
import android.net.Uri
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.ProjectZip
import com.kbs.murkaengine.editor.project.CreateResult
import com.kbs.murkaengine.editor.project.NewProjectTarget
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.icon
import java.io.File
import java.util.UUID
import java.util.zip.ZipException
import java.util.zip.ZipFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * "Export as .zip" of a project (docs/export.md §14): the system's "Save as" screen, then the
 * project's files (changed files are saved first) are zipped straight into the chosen file.
 * Returns the function that starts it for a project id.
 */
@Composable
fun rememberProjectZipExporter(app: EditorApplication, onMessage: (String) -> Unit): (String) -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    // Saveable: the "Save as" screen may outlive this activity (rotation).
    var exportingId by rememberSaveable { mutableStateOf<String?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri: Uri? ->
        val id = exportingId
        exportingId = null
        val entry = id?.let(app.projects::entry)
        if (uri != null && entry != null) {
            app.appScope.launch {
                val text = try {
                    app.openSession(entry.id)?.save(quiet = true)
                    val summary = withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri, "wt")?.use { out ->
                            ProjectZip.export(app.projects.storageFor(entry), out, entry.name)
                        } ?: throw java.io.IOException("cannot write there")
                    }
                    if (summary.skippedKeys.isEmpty()) {
                        resources.getString(R.string.export_zip_done)
                    } else {
                        resources.getQuantityString(R.plurals.export_zip_skipped_keys, summary.skippedKeys.size, summary.skippedKeys.size)
                    }
                } catch (e: Exception) {
                    resources.getString(R.string.export_zip_failed, e.message ?: e.javaClass.simpleName)
                }
                onMessage(text)
            }
        }
    }
    return { id ->
        val entry = app.projects.entry(id)
        if (entry != null) {
            exportingId = id
            launcher.launch(ProjectZip.folderName(entry.name) + ".zip")
        }
    }
}

/** An import problem as the text the user reads. */
fun importProblemText(context: Context, e: Throwable): String = when (e) {
    is ProjectZip.ImportProblem.NotZip -> context.getString(R.string.zip_import_not_zip)
    is ProjectZip.ImportProblem.NoProject -> context.getString(R.string.zip_import_no_project)
    is ProjectZip.ImportProblem.Unsafe -> context.getString(R.string.zip_import_unsafe, e.name)
    is ProjectZip.ImportProblem.TooManyFiles -> context.resources.getQuantityString(R.plurals.zip_import_too_many, e.count, e.count)
    is ProjectZip.ImportProblem.NoRoom -> context.getString(
        R.string.zip_import_no_room,
        Formatter.formatShortFileSize(context, e.needed),
        Formatter.formatShortFileSize(context, e.free),
    )
    is ProjectZip.ImportProblem.Inflates -> context.getString(R.string.zip_import_inflates, e.name)
    // Android 14+ refuses entry names with ".." or a leading "/" when the zip is opened.
    is ZipException -> if ("path" in e.message.orEmpty()) {
        context.getString(R.string.zip_import_unsafe, e.message.orEmpty())
    } else {
        context.getString(R.string.zip_import_not_zip)
    }
    else -> context.getString(R.string.zip_import_failed, e.message ?: e.javaClass.simpleName)
}

private enum class ImportStorage { Internal, Folder }

/**
 * "Import project (.zip)" (docs/export.md §14) for the picked [uri]: the zip is copied into
 * the cache and checked (zip slip, size, one top folder), then a dialog shows the game's
 * name (editable) and the storage choice; the import makes a new project and opens it.
 */
@Composable
fun ImportProjectDialog(app: EditorApplication, uri: Uri, onImported: (String) -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    var zipFile by remember { mutableStateOf<File?>(null) }
    var zip by remember { mutableStateOf<ZipFile?>(null) }
    var plan by remember { mutableStateOf<ProjectZip.Plan?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var name by rememberSaveable { mutableStateOf("") }
    var storage by rememberSaveable { mutableStateOf(ImportStorage.Internal) }
    var folder by rememberSaveable { mutableStateOf<String?>(null) }
    var folderName by remember { mutableStateOf<String?>(null) }
    var importing by remember { mutableStateOf(false) }
    var done by remember { mutableIntStateOf(0) }

    LaunchedEffect(uri) {
        val file = File(File(context.cacheDir, "import"), UUID.randomUUID().toString() + ".zip")
        var opened: ZipFile? = null
        try {
            val result = withContext(Dispatchers.IO) {
                file.parentFile?.mkdirs()
                // The copy may not fill the phone: a huge file stops at the room left.
                val room = file.parentFile!!.usableSpace - ProjectZip.FREE_SPACE_MARGIN
                context.contentResolver.openInputStream(uri)?.use { input ->
                    file.outputStream().use { ProjectZip.copyLimited(input, it, room) }
                } ?: throw java.io.IOException("cannot open the file")
                val z = try {
                    ZipFile(file)
                } catch (e: ZipException) {
                    if ("path" in e.message.orEmpty()) throw e else throw ProjectZip.ImportProblem.NotZip()
                }
                opened = z
                ProjectZip.plan(z, context.filesDir.usableSpace)
            }
            // Only now owned by the dialog (closed and deleted in onDispose).
            zipFile = file
            zip = opened
            plan = result
            if (name.isEmpty()) name = result.gameName?.takeIf { it.isNotBlank() } ?: displayZipName(context, uri)
        } catch (e: Exception) {
            // Also when the dialog left during the copy (cancelled): nothing may stay behind.
            withContext(NonCancellable + Dispatchers.IO) {
                runCatching { opened?.close() }
                file.delete()
            }
            if (e is CancellationException) throw e
            problem = importProblemText(context, e)
        }
    }
    DisposableEffect(Unit) {
        onDispose {
            runCatching { zip?.close() }
            zipFile?.delete()
        }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { picked ->
        if (picked != null) {
            scope.launch {
                runCatching { app.projects.takePermission(picked) }
                val info = runCatching { app.projects.inspectFolder(picked) }.getOrNull()
                if (info?.existingProject != null) {
                    app.projects.releaseUnused(picked)
                    problem = resources.getString(R.string.zip_import_exists)
                } else {
                    folder = picked.toString()
                    folderName = info?.displayName
                    storage = ImportStorage.Folder
                    problem = null
                }
            }
        } else if (folder == null) {
            storage = ImportStorage.Internal
        }
    }

    fun dismiss() {
        if (importing) return
        folder?.let { app.projects.releaseUnused(Uri.parse(it)) }
        onDismiss()
    }

    fun import() {
        val p = plan ?: return
        val z = zip ?: return
        val target = if (storage == ImportStorage.Folder) NewProjectTarget.Folder(Uri.parse(folder ?: return)) else NewProjectTarget.Internal
        importing = true
        problem = null
        scope.launch {
            when (val r = app.projects.importZip(z, p, name.trim(), target) { done = it }) {
                is CreateResult.Created -> onImported(r.id)
                CreateResult.ProjectExists -> problem = resources.getString(R.string.zip_import_exists)
                is CreateResult.Failed -> problem = resources.getString(R.string.zip_import_failed, r.message)
                is CreateResult.FilesExist -> problem = resources.getString(
                    R.string.zip_import_files_exist,
                    r.paths.take(3).joinToString(", ") + if (r.paths.size > 3) ", …" else "",
                )
            }
            importing = false
        }
    }

    val ready = plan != null && name.isNotBlank() && !importing && (storage == ImportStorage.Internal || folder != null)
    AlertDialog(
        onDismissRequest = ::dismiss,
        icon = { Icon(icon(R.drawable.ic_archive), null) },
        title = { Text(stringResource(R.string.zip_import_title)) },
        modifier = Modifier.widthIn(max = 640.dp).fillMaxWidth(0.92f),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                val p = plan
                when {
                    p == null && problem == null -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        CircularProgressIndicator(Modifier.size(24.dp))
                        Text(stringResource(R.string.zip_import_reading))
                    }
                    p != null -> {
                        OutlinedTextField(
                            value = name,
                            onValueChange = { name = it.replace("\n", "") },
                            label = { Text(stringResource(R.string.zip_import_name)) },
                            singleLine = true,
                            isError = name.isBlank(),
                            enabled = !importing,
                            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        Text(
                            pluralStringResource(R.plurals.zip_import_files, p.files.size, p.files.size, Formatter.formatShortFileSize(context, p.totalSize)),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (p.skippedKeys.isNotEmpty()) {
                            Text(
                                pluralStringResource(R.plurals.zip_import_keys_skipped, p.skippedKeys.size, p.skippedKeys.size),
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        ChoiceGroup(
                            choices = listOf(
                                Choice(ImportStorage.Internal, stringResource(R.string.storage_internal), icon(R.drawable.ic_phone_android), enabled = !importing),
                                Choice(ImportStorage.Folder, folderName ?: stringResource(R.string.storage_folder), icon(R.drawable.ic_folder), enabled = !importing),
                            ),
                            selected = storage,
                            onSelect = {
                                if (it == ImportStorage.Folder) picker.launch(null) else storage = it
                            },
                        )
                        Text(
                            stringResource(if (storage == ImportStorage.Internal) R.string.storage_internal_hint else R.string.storage_folder_hint),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (importing) {
                            Text(stringResource(R.string.zip_import_working, done, p.files.size))
                            LinearProgressIndicator(
                                progress = { if (p.files.isEmpty()) 0f else done.toFloat() / p.files.size },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
                problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(onClick = ::import, enabled = ready) { Text(stringResource(R.string.import_action)) }
        },
        dismissButton = {
            TextButton(onClick = ::dismiss, enabled = !importing) { Text(stringResource(R.string.action_cancel)) }
        },
    )
}

private fun displayZipName(context: Context, uri: Uri): String =
    com.kbs.murkaengine.editor.ui.export.displayName(context, uri).substringBeforeLast('.').ifBlank { "Game" }
