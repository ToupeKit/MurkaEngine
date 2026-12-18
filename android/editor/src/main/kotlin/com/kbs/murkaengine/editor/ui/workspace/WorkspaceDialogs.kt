package com.kbs.murkaengine.editor.ui.workspace

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.format.uiLocale
import java.text.DateFormat
import java.util.Date
import com.kbs.murkaengine.editor.workspace.AutosaveDecision
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlinx.coroutines.delay

/** A dialog with one name field (new file, new folder, rename). */
@Composable
fun NameDialog(
    title: String,
    initial: String,
    confirm: String,
    supporting: String?,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    // The name part is selected, the extension is not ("player|.murka").
    val dot = initial.lastIndexOf('.').takeIf { it > 0 } ?: initial.length
    var value by remember { mutableStateOf(TextFieldValue(initial, TextRange(0, dot))) }
    val focus = remember { FocusRequester() }
    val typed = ProjectPaths.nfc(value.text.trim())
    val problem = ProjectPaths.newNameProblem(typed)
    val valid = problem == null && ProjectPaths.isValidName(typed)
    val shownProblem = problem?.takeIf { typed.isNotEmpty() }?.let { nameProblemText(it, typed) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                label = { Text(stringResource(R.string.dialog_name)) },
                singleLine = true,
                isError = shownProblem != null,
                supportingText = (shownProblem ?: supporting)?.let { { Text(it) } },
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Done,
                ),
                modifier = Modifier.focusRequester(focus),
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(value.text.trim()) }, enabled = valid) { Text(confirm) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
    LaunchedEffect(Unit) {
        delay(100)
        focus.requestFocus()
    }
}

/** Why [name] cannot be a new file or folder name, as the line under the name field. */
@Composable
fun nameProblemText(problem: ProjectPaths.NameProblem, name: String): String = when (problem) {
    ProjectPaths.NameProblem.Empty -> stringResource(R.string.msg_invalid_name, name)
    is ProjectPaths.NameProblem.BadChar -> stringResource(R.string.name_problem_char, problem.char)
    ProjectPaths.NameProblem.Edge -> stringResource(R.string.name_problem_edge)
    ProjectPaths.NameProblem.Reserved -> stringResource(R.string.name_problem_reserved)
    ProjectPaths.NameProblem.TooLong -> stringResource(R.string.name_problem_long)
    is ProjectPaths.NameProblem.AccentMark -> stringResource(R.string.name_problem_accent, problem.code)
}

@Composable
fun DeleteDialog(name: String, isDirectory: Boolean, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.dialog_delete_title, name)) },
        text = {
            Text(stringResource(if (isDirectory) R.string.dialog_delete_folder_text else R.string.dialog_delete_file_text))
        },
        confirmButton = { TextButton(onClick = onConfirm) { Text(stringResource(R.string.action_delete)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** Leaving a project with unsaved changes (docs/editor-ui.md "Saving"). */
@Composable
fun LeaveDialog(files: List<String>, onSave: () -> Unit, onDiscard: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(icon(R.drawable.ic_save), null) },
        title = { Text(stringResource(R.string.leave_title)) },
        text = { Text(stringResource(R.string.leave_text, files.joinToString(", "))) },
        confirmButton = { TextButton(onClick = onSave) { Text(stringResource(R.string.leave_save)) } },
        dismissButton = {
            Column(horizontalAlignment = androidx.compose.ui.Alignment.End) {
                TextButton(onClick = onDiscard) { Text(stringResource(R.string.leave_discard)) }
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) }
            }
        },
    )
}

/**
 * An autosave newer than the last manual save (docs/editor-ui.md): the user picks one, and
 * the text says that the other one is deleted. It cannot be dismissed without a choice.
 */
@Composable
fun RecoveryDialog(ask: AutosaveDecision.Ask, lastManualSave: Long, onManual: () -> Unit, onAutosave: () -> Unit) {
    // Exact times, not "5 min ago": the user compares two moments.
    val format = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, uiLocale())
    val auto = format.format(Date(ask.snapshot.time))
    val manual = if (lastManualSave > 0) format.format(Date(lastManualSave)) else stringResource(R.string.recovery_never)
    AlertDialog(
        onDismissRequest = {},
        properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
        icon = { Icon(icon(R.drawable.ic_update), null) },
        title = { Text(stringResource(R.string.recovery_title)) },
        text = { Text(stringResource(R.string.recovery_text, auto, manual, ask.changedFiles.joinToString(", "))) },
        confirmButton = { TextButton(onClick = onAutosave) { Text(stringResource(R.string.recovery_autosave)) } },
        dismissButton = { TextButton(onClick = onManual) { Text(stringResource(R.string.recovery_manual)) } },
    )
}

/** Import resource: name and folder of the copy; a name conflict offers Replace or Keep both. */
@Composable
fun ImportDialog(
    session: WorkspaceSession,
    request: WorkspaceSession.ImportRequest,
    onImport: (folder: String, name: String, replace: Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(request.name) }
    var folder by rememberSaveable { mutableStateOf(request.folder) }
    var conflict by remember { mutableStateOf(false) }
    LaunchedEffect(name, folder) {
        delay(150)
        conflict = runCatching {
            session.importConflict(ProjectPaths.normalize(ProjectPaths.nfc(folder.trim().trim('/'))), ProjectPaths.nfc(name.trim()))
        }.getOrDefault(false)
    }
    // The folder may already exist; a new one gets the rules of new names (docs/m16.md §3S.4).
    val folderOk = runCatching { ProjectPaths.normalize(ProjectPaths.nfc(folder.trim().trim('/'))) }
        .getOrNull()?.split('/')?.filter { it.isNotEmpty() }?.all { ProjectPaths.newNameProblem(it) == null } == true
    val typed = ProjectPaths.nfc(name.trim())
    val problem = ProjectPaths.newNameProblem(typed)
    val valid = problem == null && ProjectPaths.isValidName(typed) && folderOk
    val shownProblem = problem?.takeIf { typed.isNotEmpty() }?.let { nameProblemText(it, typed) }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(icon(R.drawable.ic_download), null) },
        title = { Text(stringResource(R.string.import_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text(stringResource(R.string.import_name)) },
                    singleLine = true,
                    isError = shownProblem != null,
                    supportingText = shownProblem?.let { { Text(it) } },
                )
                OutlinedTextField(
                    value = folder,
                    onValueChange = { folder = it },
                    label = { Text(stringResource(R.string.import_folder)) },
                    singleLine = true,
                    isError = !folderOk,
                    supportingText = { Text(stringResource(R.string.import_folder_hint)) },
                )
                if (conflict) {
                    Text(
                        stringResource(R.string.import_conflict, name.trim()),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onImport(folder, name, false) }, enabled = valid) {
                Text(stringResource(if (conflict) R.string.import_keep_both else R.string.import_action))
            }
        },
        dismissButton = {
            Column(horizontalAlignment = androidx.compose.ui.Alignment.End) {
                if (conflict) {
                    TextButton(onClick = { onImport(folder, name, true) }, enabled = valid) {
                        Text(stringResource(R.string.import_replace))
                    }
                }
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) }
            }
        },
    )
}
