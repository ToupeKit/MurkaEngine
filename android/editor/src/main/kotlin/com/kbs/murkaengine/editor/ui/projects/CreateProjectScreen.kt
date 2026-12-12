package com.kbs.murkaengine.editor.ui.projects

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.AddResult
import com.kbs.murkaengine.editor.project.CreateResult
import com.kbs.murkaengine.editor.project.FolderInfo
import com.kbs.murkaengine.editor.project.FpsSlider
import com.kbs.murkaengine.editor.project.MprojDocument
import com.kbs.murkaengine.editor.project.NewProjectSettings
import com.kbs.murkaengine.editor.project.NewProjectTarget
import com.kbs.murkaengine.editor.project.Orientation
import com.kbs.murkaengine.editor.project.PackageName
import com.kbs.murkaengine.editor.project.ScriptExtension
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.FormColumn
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.launch

private enum class Storage { Internal, Folder }

private enum class CodingMode { Text, Visual }

/**
 * The new-project form. "In a folder…" makes the picked folder the project folder itself
 * (decision 44b): a folder with a project.mproj is offered as an existing project instead, and
 * a folder with other files asks before the project files are added next to them.
 */
@Composable
fun CreateProjectScreen(app: EditorApplication, nav: Navigator) {
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }

    var name by rememberSaveable { mutableStateOf("") }
    var nameTouched by rememberSaveable { mutableStateOf(false) }
    var packageName by rememberSaveable { mutableStateOf("") }
    // Until the user edits the package, it follows the name.
    var packageEdited by rememberSaveable { mutableStateOf(false) }
    // Errors show for touched fields, and for all of them after Create was pressed.
    var submitted by rememberSaveable { mutableStateOf(false) }
    var storage by rememberSaveable { mutableStateOf(Storage.Internal) }
    var folder by rememberSaveable { mutableStateOf<String?>(null) }
    var folderInfo by remember { mutableStateOf<FolderInfo?>(null) }
    var showExisting by remember { mutableStateOf(false) }
    var confirmNotEmpty by remember { mutableStateOf(false) }
    var orientation by rememberSaveable { mutableStateOf(Orientation.Landscape) }
    var fpsPosition by rememberSaveable { mutableFloatStateOf(FpsSlider.positionOf(MprojDocument.DEFAULT_FPS)) }
    var extension by rememberSaveable { mutableStateOf(ScriptExtension.Murka) }
    var creating by remember { mutableStateOf(false) }

    val cannotRead = stringResource(R.string.create_error_folder_unreadable)
    // Inspect the picked folder (again after a rotation): name, contents, an existing project.
    LaunchedEffect(folder) {
        folderInfo = null
        val tree = folder ?: return@LaunchedEffect
        runCatching { app.projects.inspectFolder(Uri.parse(tree)) }
            .onSuccess {
                folderInfo = it
                if (it.existingProject != null) showExisting = true
            }
            .onFailure {
                folder = null
                storage = Storage.Internal
                snackbar.showSnackbar(cannotRead)
            }
    }

    fun forgetFolder() {
        folder?.let { old -> runCatching { app.projects.releaseUnused(Uri.parse(old)) } }
        folder = null
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            if (uri.toString() != folder) forgetFolder()
            runCatching { app.projects.takePermission(uri) }
            folder = uri.toString()
            storage = Storage.Folder
        } else if (folder == null) {
            storage = Storage.Internal
        }
    }

    val effectivePackage = if (packageEdited) packageName else PackageName.proposeFrom(name)
    val info = folderInfo
    val folderReady = storage == Storage.Internal || (info != null && info.existingProject == null)
    val valid = name.isNotBlank() && PackageName.check(effectivePackage).isValid && folderReady

    val failed = stringResource(R.string.create_error_failed)
    val projectThere = stringResource(R.string.create_error_project_exists)

    fun create() {
        creating = true
        scope.launch {
            val settings = NewProjectSettings(
                name = name.trim(),
                packageName = effectivePackage,
                orientation = orientation,
                fpsLimit = FpsSlider.fpsAt(fpsPosition),
                extension = extension,
            )
            val target = if (storage == Storage.Folder) NewProjectTarget.Folder(Uri.parse(folder)) else NewProjectTarget.Internal
            when (val r = app.projects.create(settings, target)) {
                is CreateResult.Created -> {
                    app.projects.markOpened(r.id)
                    nav.replaceTop(Route.Workspace(r.id))
                }
                CreateResult.ProjectExists -> snackbar.showSnackbar(projectThere)
                is CreateResult.Failed -> snackbar.showSnackbar(failed.format(r.message))
                // Only zip imports answer this; a new project keeps existing files.
                is CreateResult.FilesExist -> snackbar.showSnackbar(failed.format(r.paths.joinToString()))
            }
            creating = false
        }
    }

    fun onCreatePressed() {
        submitted = true
        when {
            storage == Storage.Folder && info?.existingProject != null -> showExisting = true
            !valid -> Unit // the errors are now visible on the fields
            storage == Storage.Folder && info != null && info.entryCount > 0 -> confirmNotEmpty = true
            else -> create()
        }
    }

    ScreenScaffold(
        title = stringResource(R.string.create_title),
        onBack = nav::back,
        snackbarHostState = snackbar,
    ) { padding ->
        FormColumn(padding) {
            FieldCard(stringResource(R.string.create_name), rememberVectorPainter(Icons.Filled.Edit)) {
                NameField(
                    name,
                    {
                        name = it
                        nameTouched = true
                    },
                    stringResource(R.string.create_name),
                    showErrors = nameTouched || submitted,
                )
            }
            FieldCard(stringResource(R.string.create_package), icon(R.drawable.ic_tag)) {
                PackageField(
                    effectivePackage,
                    {
                        packageEdited = true
                        packageName = it
                    },
                    showErrors = packageEdited || submitted,
                )
            }
            FieldCard(stringResource(R.string.create_storage), icon(R.drawable.ic_folder)) {
                ChoiceGroup(
                    choices = listOf(
                        Choice(Storage.Internal, stringResource(R.string.storage_internal), icon(R.drawable.ic_phone_android)),
                        Choice(Storage.Folder, stringResource(R.string.storage_folder), icon(R.drawable.ic_folder)),
                    ),
                    selected = storage,
                    onSelect = {
                        if (it == Storage.Folder && folder == null) picker.launch(null) else storage = it
                    },
                )
                val tree = folder
                if (storage == Storage.Folder && tree != null) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            when {
                                info == null -> stringResource(R.string.create_folder_checking)
                                info.existingProject != null -> stringResource(R.string.create_folder_has_project, info.displayName)
                                info.entryCount == 0 -> stringResource(R.string.create_folder_target, info.displayName)
                                else -> stringResource(R.string.create_folder_target_not_empty, info.displayName, info.entryCount)
                            },
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (info?.existingProject != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = { picker.launch(Uri.parse(tree)) }) { Text(stringResource(R.string.action_change)) }
                    }
                } else {
                    Text(
                        stringResource(if (storage == Storage.Internal) R.string.storage_internal_hint else R.string.storage_folder_hint),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            FieldCard(stringResource(R.string.create_orientation), icon(R.drawable.ic_landscape)) {
                OrientationChoice(orientation) { orientation = it }
            }
            FieldCard(stringResource(R.string.create_max_fps), icon(R.drawable.ic_speed)) {
                FpsField(fpsPosition, { fpsPosition = it })
            }
            FieldCard(stringResource(R.string.create_coding_mode), icon(R.drawable.ic_code)) {
                ChoiceGroup(
                    choices = listOf(
                        Choice(CodingMode.Text, stringResource(R.string.coding_text), icon(R.drawable.ic_code)),
                        Choice(CodingMode.Visual, stringResource(R.string.coding_visual), icon(R.drawable.ic_dashboard), enabled = false),
                    ),
                    selected = CodingMode.Text,
                    onSelect = {},
                )
                Text(
                    stringResource(R.string.coding_visual_soon),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            FieldCard(stringResource(R.string.create_extension), icon(R.drawable.ic_file)) {
                ChoiceGroup(
                    choices = ScriptExtension.entries.map { Choice(it, it.suffix) },
                    selected = extension,
                    onSelect = { extension = it },
                )
                Text(
                    stringResource(R.string.create_extension_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Button(
                onClick = ::onCreatePressed,
                enabled = !creating,
                shapes = ButtonDefaults.shapes(),
                contentPadding = ButtonDefaults.contentPaddingFor(ButtonDefaults.MediumContainerHeight),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 8.dp)
                    .heightIn(min = ButtonDefaults.MediumContainerHeight),
            ) {
                if (creating) {
                    CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                } else {
                    Icon(Icons.Filled.Check, null)
                }
                Spacer(Modifier.size(8.dp))
                Text(
                    stringResource(R.string.action_create),
                    style = ButtonDefaults.textStyleFor(ButtonDefaults.MediumContainerHeight),
                )
            }
        }
    }

    val existing = folderInfo
    if (showExisting && existing?.existingProject != null) {
        val listed = existing.listedId
        AlertDialog(
            onDismissRequest = { showExisting = false },
            icon = { Icon(icon(R.drawable.ic_folder), null) },
            title = { Text(stringResource(R.string.create_existing_title)) },
            text = {
                Text(
                    if (listed != null) {
                        stringResource(R.string.create_existing_listed, existing.displayName)
                    } else {
                        stringResource(
                            R.string.create_existing_text,
                            existing.displayName,
                            existing.existingProject.ifBlank { existing.displayName },
                        )
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    showExisting = false
                    val tree = folder ?: return@TextButton
                    scope.launch {
                        when (val r = app.projects.addExisting(Uri.parse(tree))) {
                            is AddResult.Added -> nav.replaceTop(Route.Workspace(r.id))
                            is AddResult.AlreadyListed -> nav.replaceTop(Route.Workspace(r.id))
                            is AddResult.Failed -> snackbar.showSnackbar(failed.format(r.message))
                        }
                    }
                }) { Text(stringResource(if (listed != null) R.string.create_existing_open else R.string.create_existing_add)) }
            },
            dismissButton = {
                TextButton(onClick = {
                    showExisting = false
                    picker.launch(folder?.let(Uri::parse))
                }) { Text(stringResource(R.string.create_choose_other_folder)) }
            },
        )
    }

    if (confirmNotEmpty && info != null) {
        AlertDialog(
            onDismissRequest = { confirmNotEmpty = false },
            icon = { Icon(icon(R.drawable.ic_folder), null) },
            title = { Text(stringResource(R.string.create_not_empty_title)) },
            text = {
                Text(
                    stringResource(R.string.create_not_empty_text, info.displayName, info.entryCount, "main" + extension.suffix),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmNotEmpty = false
                    create()
                }) { Text(stringResource(R.string.create_here)) }
            },
            dismissButton = { TextButton(onClick = { confirmNotEmpty = false }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }
}
