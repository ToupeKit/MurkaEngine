package com.kbs.murkaengine.editor.ui.projects

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.selection.toggleable
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.ProjectStatus
import com.kbs.murkaengine.editor.project.ProjectSummary
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.Placeholder
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.format.relativeTimeText
import kotlinx.coroutines.launch

@Composable
fun ProjectListScreen(app: EditorApplication, nav: Navigator) {
    val projects by app.projects.projects.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    var renaming by remember { mutableStateOf<ProjectSummary?>(null) }
    var deleting by remember { mutableStateOf<ProjectSummary?>(null) }
    var unavailable by remember { mutableStateOf<ProjectSummary?>(null) }
    var relinkId by rememberSaveable { mutableStateOf<String?>(null) }

    // Folders can be changed by other apps while the editor is in the background (§11.4 #9).
    LifecycleResumeEffect(Unit) {
        scope.launch { app.projects.refresh() }
        onPauseOrDispose { }
    }

    val notProjectFolder = stringResource(R.string.projects_relink_not_project)
    val relinkLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri: Uri? ->
        val id = relinkId
        relinkId = null
        if (uri != null && id != null) {
            scope.launch {
                val ok = runCatching {
                    app.projects.takePermission(uri)
                    app.projects.relink(id, uri)
                }.getOrDefault(false)
                if (!ok) snackbar.showSnackbar(notProjectFolder)
            }
        }
    }

    val showMessage: (String) -> Unit = { text -> scope.launch { snackbar.showSnackbar(text) } }
    val exportZip = rememberProjectZipExporter(app, showMessage)
    // The picked zip (saveable: the picker may outlive this activity).
    var importUri by rememberSaveable { mutableStateOf<String?>(null) }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) importUri = uri.toString()
    }
    val pickZip = { importLauncher.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) }

    ScreenScaffold(
        title = stringResource(R.string.projects_title),
        onBack = nav::back,
        snackbarHostState = snackbar,
        actions = {
            com.kbs.murkaengine.editor.ui.components.TooltipIconButton(
                label = stringResource(R.string.zip_import_menu),
                onClick = pickZip,
            ) { Icon(icon(R.drawable.ic_upload), null) }
        },
        floatingActionButton = {
            if (!projects.isNullOrEmpty()) {
                ExtendedFloatingActionButton(
                    onClick = { nav.push(Route.CreateProject) },
                    icon = { Icon(Icons.Filled.Add, null) },
                    text = { Text(stringResource(R.string.action_create_project)) },
                )
            }
        },
    ) { padding ->
        val list = projects
        when {
            list == null -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
            list.isEmpty() -> Placeholder(
                padding = padding,
                iconPainter = icon(R.drawable.ic_folder),
                title = stringResource(R.string.projects_empty_title),
                text = stringResource(R.string.projects_empty_text),
            ) {
                Spacer(Modifier.height(8.dp))
                Button(onClick = { nav.push(Route.CreateProject) }, shapes = ButtonDefaults.shapes()) {
                    Icon(Icons.Filled.Add, null)
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.action_create_project))
                }
                OutlinedButton(onClick = pickZip, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_upload), null)
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.zip_import_menu))
                }
            }
            else -> LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 300.dp),
                modifier = Modifier.fillMaxSize().padding(padding),
                contentPadding = PaddingValues(
                    start = 16.dp, end = 16.dp, top = 8.dp,
                    // Room for the FAB and the navigation bar under the last card.
                    bottom = 96.dp + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding(),
                ),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                items(list, key = { it.id }) { p ->
                    ProjectCard(
                        project = p,
                        onOpen = {
                            if (p.status == ProjectStatus.Available) {
                                nav.push(Route.Workspace(p.id))
                            } else {
                                unavailable = p
                            }
                        },
                        onRename = { renaming = p },
                        onExportZip = { exportZip(p.id) },
                        onDelete = { deleting = p },
                        modifier = Modifier.animateItem(),
                    )
                }
            }
        }
    }

    importUri?.let { u ->
        ImportProjectDialog(
            app = app,
            uri = Uri.parse(u),
            onImported = { id ->
                importUri = null
                nav.push(Route.Workspace(id))
            },
            onDismiss = { importUri = null },
        )
    }

    renaming?.let { p ->
        RenameDialog(
            initial = p.name,
            onDismiss = { renaming = null },
            onConfirm = { name ->
                renaming = null
                scope.launch {
                    runCatching { app.projects.rename(p.id, name) }
                        .onFailure { snackbar.showSnackbar(it.message ?: "") }
                }
            },
        )
    }
    deleting?.let { p ->
        DeleteDialog(
            project = p,
            onDismiss = { deleting = null },
            onConfirm = { deleteFolder ->
                deleting = null
                scope.launch {
                    runCatching { app.projects.delete(p.id, deleteFolder) }
                        .onFailure { snackbar.showSnackbar(it.message ?: "") }
                }
            },
        )
    }
    unavailable?.let { p ->
        AlertDialog(
            onDismissRequest = { unavailable = null },
            icon = { Icon(icon(R.drawable.ic_no_folder), null) },
            title = { Text(stringResource(R.string.projects_unavailable_title)) },
            text = {
                Text(
                    stringResource(
                        if (p.status == ProjectStatus.NoAccess) R.string.projects_unavailable_no_access else R.string.projects_unavailable_missing,
                    ),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    unavailable = null
                    relinkId = p.id
                    relinkLauncher.launch(null)
                }) { Text(stringResource(R.string.projects_relink)) }
            },
            dismissButton = {
                TextButton(onClick = {
                    unavailable = null
                    deleting = p
                }) { Text(stringResource(R.string.projects_remove_from_list)) }
            },
        )
    }
}

@Composable
private fun ProjectCard(
    project: ProjectSummary,
    onOpen: () -> Unit,
    onRename: () -> Unit,
    onExportZip: () -> Unit,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val available = project.status == ProjectStatus.Available
    Card(
        onClick = onOpen,
        modifier = modifier.fillMaxWidth(),
        colors = if (available) {
            CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)
        } else {
            CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)
        },
        shape = MaterialTheme.shapes.large,
    ) {
        Row(
            Modifier.padding(start = 16.dp, top = 12.dp, bottom = 12.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier
                    .size(48.dp)
                    .padding(4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    when {
                        !available -> rememberVectorPainter(Icons.Filled.Warning)
                        project.isFolder -> icon(R.drawable.ic_folder)
                        else -> icon(R.drawable.ic_phone_android)
                    },
                    contentDescription = null,
                    tint = if (available) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onErrorContainer,
                )
            }
            Column(
                Modifier
                    .weight(1f)
                    .padding(horizontal = 12.dp),
            ) {
                Text(
                    project.name.ifBlank { stringResource(R.string.projects_unnamed) },
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                val e = project.entry
                val time = if (e.lastOpened > 0) e.lastOpened else e.created
                val ago = relativeTimeText(time)
                Text(
                    stringResource(if (e.lastOpened > 0) R.string.projects_opened else R.string.projects_created, ago),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    when (project.status) {
                        ProjectStatus.Available -> stringResource(if (project.isFolder) R.string.storage_folder_short else R.string.storage_internal_short)
                        ProjectStatus.NoAccess -> stringResource(R.string.projects_status_no_access)
                        ProjectStatus.Missing -> stringResource(R.string.projects_status_missing)
                    },
                    style = MaterialTheme.typography.labelMedium,
                    color = if (available) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onErrorContainer,
                )
            }
            ProjectMenu(project.name, onRename = onRename, onExportZip = onExportZip, onDelete = onDelete, canRename = available)
        }
    }
}

@Composable
private fun ProjectMenu(name: String, onRename: () -> Unit, onExportZip: () -> Unit, onDelete: () -> Unit, canRename: Boolean) {
    var open by remember { mutableStateOf(false) }
    Box {
        com.kbs.murkaengine.editor.ui.components.TooltipIconButton(
            label = stringResource(R.string.projects_menu, name),
            onClick = { open = true },
        ) { Icon(Icons.Filled.MoreVert, null) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.action_rename)) },
                leadingIcon = { Icon(Icons.Filled.Edit, null) },
                enabled = canRename,
                onClick = {
                    open = false
                    onRename()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.export_zip_menu)) },
                leadingIcon = { Icon(icon(R.drawable.ic_archive), null) },
                enabled = canRename,
                onClick = {
                    open = false
                    onExportZip()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.action_delete)) },
                leadingIcon = { Icon(Icons.Filled.Delete, null) },
                onClick = {
                    open = false
                    onDelete()
                },
            )
        }
    }
}

@Composable
private fun RenameDialog(initial: String, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    var name by rememberSaveable { mutableStateOf(initial) }
    val valid = name.isNotBlank()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.projects_rename_title)) },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it.replace("\n", "") },
                label = { Text(stringResource(R.string.create_name)) },
                singleLine = true,
                isError = !valid,
                supportingText = if (!valid) {
                    { Text(stringResource(R.string.create_name_empty)) }
                } else {
                    null
                },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(name.trim()) }, enabled = valid) { Text(stringResource(R.string.action_rename)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun DeleteDialog(project: ProjectSummary, onDismiss: () -> Unit, onConfirm: (deleteFolder: Boolean) -> Unit) {
    var deleteFolder by rememberSaveable { mutableStateOf(false) }
    val folder = project.isFolder
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(Icons.Filled.Delete, null) },
        title = {
            Text(
                stringResource(
                    if (folder) R.string.projects_remove_title else R.string.projects_delete_title,
                    project.name,
                ),
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(if (folder) R.string.projects_remove_text else R.string.projects_delete_text))
                if (folder && project.status == ProjectStatus.Available) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .toggleable(value = deleteFolder, role = Role.Checkbox, onValueChange = { deleteFolder = it }),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(checked = deleteFolder, onCheckedChange = null)
                        Spacer(Modifier.size(8.dp))
                        Text(stringResource(R.string.projects_delete_folder_too))
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(deleteFolder) }) {
                Text(
                    stringResource(if (folder && !deleteFolder) R.string.projects_remove_from_list else R.string.action_delete),
                    color = MaterialTheme.colorScheme.error,
                )
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}
