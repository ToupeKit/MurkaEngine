package com.kbs.murkaengine.editor.ui.export

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.KeyEntry
import com.kbs.murkaengine.editor.export.KeyInfo
import com.kbs.murkaengine.editor.export.KeyPasswords
import com.kbs.murkaengine.editor.export.KeyRegistry
import com.kbs.murkaengine.editor.export.exportError
import com.kbs.murkaengine.editor.ui.components.GroupColumn
import com.kbs.murkaengine.editor.ui.components.GroupItem
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A key file copied in, waiting for its password (and maybe the choice of its key). */
private class PendingImport(val id: String, val file: File, val displayName: String)

/** The display name of a picked document (its file name), or "key". */
fun displayName(context: Context, uri: Uri): String = runCatching {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
        ?.use { if (it.moveToFirst()) it.getString(0) else null }
}.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: "key"

/**
 * The key sheet (docs/export.md §11.2): the default key and the saved keys (name, key name,
 * short fingerprint, valid until), tap = choose for this project; per key "Save a copy…" and
 * "Delete"; at the bottom "Import key file…" and "Create key".
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun KeySheet(
    app: EditorApplication,
    keys: List<KeyEntry>,
    chosenId: String?,
    onChoose: (String?) -> Unit,
    onCreate: () -> Unit,
    onKeysChanged: () -> Unit,
    onMessage: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var deleting by remember { mutableStateOf<KeyEntry?>(null) }
    var pending by remember { mutableStateOf<PendingImport?>(null) }
    var choosing by remember { mutableStateOf<Pair<PendingImport, Pair<String, List<KeyInfo>>>?>(null) }
    var choosingPasswords by remember { mutableStateOf<KeyPasswords?>(null) }
    val saver = rememberKeyCopySaver(app, onMessage)
    // A key file copied in but never confirmed is removed when the sheet goes away.
    DisposableEffect(Unit) {
        onDispose {
            pending?.let { app.exports.keys.discard(it.file) }
            choosing?.let { app.exports.keys.discard(it.first.file) }
            choosingPasswords?.wipe()
        }
    }

    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val name = withContext(Dispatchers.IO) { displayName(context, uri) }
                runCatching {
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openInputStream(uri)?.use { app.exports.keys.copyIn(it, name) }
                            ?: throw java.io.IOException("cannot open the file")
                    }
                }.onSuccess { (id, file) -> pending = PendingImport(id, file, name) }
                    .onFailure {
                        onMessage(
                            if (it is KeyRegistry.KeyFileTooBig) {
                                resources.getString(R.string.keys_too_big)
                            } else {
                                resources.getString(R.string.keys_import_failed, it.message.orEmpty())
                            },
                        )
                    }
            }
        }
    }

    /** Registers [info] of [p] as a key, makes it this project's key and keeps its password. */
    suspend fun register(p: PendingImport, format: String, info: KeyInfo, passwords: KeyPasswords) {
        val entry = KeyEntry(
            id = p.id,
            name = p.displayName.substringBeforeLast('.').ifEmpty { p.displayName },
            file = p.file.name,
            format = format,
            alias = info.alias,
            subject = info.subject,
            notAfter = info.notAfter,
            sha256 = info.sha256,
            created = System.currentTimeMillis(),
        )
        withContext(Dispatchers.IO) { app.exports.keys.add(entry) }
        app.exports.passwords.put(entry.id, passwords)
        onKeysChanged()
        onChoose(entry.id)
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.keys_title), style = MaterialTheme.typography.titleLarge)
            Text(
                stringResource(R.string.keys_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            GroupColumn {
                val count = keys.size + 1
                KeyRow(
                    index = 0,
                    count = count,
                    title = stringResource(R.string.export_key_default),
                    supporting = stringResource(R.string.keys_default_hint),
                    selected = chosenId == null,
                    onClick = { onChoose(null) },
                )
                keys.forEachIndexed { i, k ->
                    KeyRow(
                        index = i + 1,
                        count = count,
                        title = k.name,
                        supporting = stringResource(R.string.keys_valid_until, k.alias, k.shortFingerprint, k.notAfter),
                        selected = chosenId == k.id,
                        onClick = { onChoose(k.id) },
                        menu = {
                            KeyMenu(
                                name = k.name,
                                onSave = { saver(k) },
                                onDelete = { deleting = k },
                            )
                        },
                    )
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton(onClick = { importer.launch(arrayOf("*/*")) }, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_upload), null, Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.keys_import))
                }
                OutlinedButton(onClick = onCreate, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_key), null, Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.export_key_create))
                }
            }
        }
    }

    deleting?.let { k ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            icon = { Icon(Icons.Filled.Delete, null) },
            title = { Text(stringResource(R.string.keys_delete_title, k.name)) },
            text = { Text(stringResource(R.string.keys_delete_text)) },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    scope.launch {
                        app.exports.deleteKey(k.id)
                        if (chosenId == k.id) onChoose(null)
                        onKeysChanged()
                    }
                }) { Text(stringResource(R.string.action_delete), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }

    pending?.let { p ->
        PasswordDialog(
            keyName = p.displayName,
            askKeyPassword = false,
            onConfirm = { passwords ->
                val inspected = app.exports.inspect(p.file, passwords.store.copyOf())
                inspected.fold(
                    onSuccess = { (format, infos) ->
                        val usable = infos.filter { it.algorithm == "RSA" && it.bits >= 2048 }
                        when {
                            usable.isEmpty() -> {
                                passwords.wipe()
                                val k = infos.firstOrNull()
                                resources.getString(
                                    R.string.keys_unusable,
                                    k?.algorithm ?: resources.getString(R.string.keys_algorithm_unknown),
                                    (k?.bits ?: 0).let { resources.getQuantityString(R.plurals.keys_bits, it, it) },
                                )
                            }
                            usable.size == 1 -> {
                                // Registered before this dialog goes away (its scope runs this).
                                try {
                                    register(p, format, usable[0], passwords)
                                } finally {
                                    passwords.wipe()
                                }
                                pending = null
                                null
                            }
                            else -> {
                                pending = null
                                choosing = p to (format to usable)
                                choosingPasswords = passwords
                                null
                            }
                        }
                    },
                    onFailure = {
                        passwords.wipe()
                        val e = it.exportError()
                        (listOf(e.message) + e.hints).joinToString("\n")
                    },
                )
            },
            onDismiss = {
                pending = null
                app.exports.keys.discard(p.file)
            },
        )
    }

    choosing?.let { (p, found) ->
        val (format, infos) = found
        AlertDialog(
            onDismissRequest = {
                choosing = null
                choosingPasswords?.wipe()
                choosingPasswords = null
                app.exports.keys.discard(p.file)
            },
            icon = { Icon(icon(R.drawable.ic_key), null) },
            title = { Text(stringResource(R.string.keys_choose_alias_title)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    Text(stringResource(R.string.keys_choose_alias_text))
                    infos.forEach { info ->
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .selectable(selected = false, role = Role.Button, onClick = {
                                    val passwords = choosingPasswords ?: return@selectable
                                    choosing = null
                                    choosingPasswords = null
                                    scope.launch {
                                        register(p, format, info, passwords)
                                        passwords.wipe()
                                    }
                                })
                                .padding(vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(icon(R.drawable.ic_key), null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.size(12.dp))
                            Column {
                                Text(info.alias, style = MaterialTheme.typography.titleSmall)
                                Text(
                                    "${info.subject} · ${KeyRegistry.fingerprint(info.sha256, 6)}",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            },
            confirmButton = {},
            dismissButton = {
                TextButton(onClick = {
                    choosing = null
                    choosingPasswords?.wipe()
                    choosingPasswords = null
                    app.exports.keys.discard(p.file)
                }) { Text(stringResource(R.string.action_cancel)) }
            },
        )
    }
}

@Composable
private fun KeyRow(
    index: Int,
    count: Int,
    title: String,
    supporting: String,
    selected: Boolean,
    onClick: () -> Unit,
    menu: (@Composable () -> Unit)? = null,
) {
    GroupItem(
        index = index,
        count = count,
        title = title,
        supporting = supporting,
        icon = icon(R.drawable.ic_key),
        onClick = onClick,
        trailing = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                RadioButton(selected = selected, onClick = null)
                menu?.invoke()
            }
        },
    )
}

@Composable
private fun KeyMenu(name: String, onSave: () -> Unit, onDelete: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        TooltipIconButton(label = stringResource(R.string.keys_menu, name), onClick = { open = true }) {
            Icon(Icons.Filled.MoreVert, null)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.keys_save_copy)) },
                leadingIcon = { Icon(icon(R.drawable.ic_download), null) },
                onClick = {
                    open = false
                    onSave()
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

/**
 * "Save a copy…" of a key file through the system's "Save as" screen (the file stays
 * encrypted with its password). Returns the function that starts it for a key.
 */
@Composable
fun rememberKeyCopySaver(app: EditorApplication, onMessage: (String) -> Unit): (KeyEntry) -> Unit {
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    // Saveable: the system's "Save as" screen may outlive this activity (rotation).
    var savingId by rememberSaveable { mutableStateOf<String?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri: Uri? ->
        val key = savingId?.let { app.exports.keys.get(it) }
        savingId = null
        if (uri != null && key != null) {
            scope.launch {
                runCatching {
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri, "wt")?.use { out ->
                            app.exports.keys.fileOf(key).inputStream().use { it.copyTo(out) }
                        } ?: throw java.io.IOException("cannot write there")
                    }
                }.onSuccess { onMessage(resources.getString(R.string.keys_saved)) }
                    .onFailure { onMessage(resources.getString(R.string.keys_save_failed, it.message.orEmpty())) }
            }
        }
    }
    return { key ->
        savingId = key.id
        val ext = if (key.format == "jks") "jks" else "p12"
        launcher.launch("${com.kbs.murkaengine.editor.export.ProjectZip.folderName(key.name)}.$ext")
    }
}
