package com.kbs.murkaengine.editor.ui.export

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.export.ARM64
import com.kbs.murkaengine.editor.export.ARMV7
import com.kbs.murkaengine.editor.export.AbiChoice
import com.kbs.murkaengine.editor.export.AbiNote
import com.kbs.murkaengine.editor.export.ExportDialogRules
import com.kbs.murkaengine.editor.export.ExportFormat
import com.kbs.murkaengine.editor.export.ExportState
import com.kbs.murkaengine.editor.export.KeyEntry
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.components.Choice
import com.kbs.murkaengine.editor.ui.components.ChoiceGroup
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A password the export needs before it can start (or start again). */
private data class PasswordAsk(
    val key: KeyEntry,
    val format: ExportFormat,
    val abis: List<String>,
    val keyPassword: Boolean,
    val error: String?,
)

/**
 * Everything of "Build APK" and "Build AAB" for one project (docs/export.md §13.3, §16): the
 * Export APK / Export AAB dialog (shown while [dialogFormat] is set), the key sheet, Create key, the password dialog, and the
 * progress and result sheets of the app-wide [com.kbs.murkaengine.editor.export.ExportRunner]
 * (an export survives rotations and leaving the screen; its result shows when it returns).
 */
@Composable
fun ExportApkFlow(
    app: EditorApplication,
    nav: Navigator,
    projectId: String,
    dialogFormat: ExportFormat?,
    onDialogFormatChange: (ExportFormat?) -> Unit,
    onMessage: (String) -> Unit,
) {
    val runner = app.exports
    val scope = rememberCoroutineScope()
    val exportState by runner.state.collectAsStateWithLifecycle()
    val keyId by app.settings.exportKey(projectId).collectAsStateWithLifecycle(initialValue = null)
    val rememberedAbi by app.settings.exportAbi.collectAsStateWithLifecycle(initialValue = null)
    var keysVersion by remember { mutableIntStateOf(0) }
    val keys by produceState(emptyList(), keysVersion) {
        value = withContext(Dispatchers.IO) { runner.keys.list() }
    }
    val chosen = keys.firstOrNull { it.id == keyId }
    var abiName by rememberSaveable { mutableStateOf<String?>(null) }
    val available = runner.availableAbis
    val abi = AbiChoice.fromName(abiName) ?: ExportDialogRules.initial(rememberedAbi, available)
    var lastAbis by rememberSaveable { mutableStateOf(AbiChoice.Both.abis.joinToString(",")) }
    var lastFormat by rememberSaveable { mutableStateOf(ExportFormat.Apk.name) }
    var keySheet by rememberSaveable { mutableStateOf(false) }
    var createKey by rememberSaveable { mutableStateOf(false) }
    var backupFor by remember { mutableStateOf<KeyEntry?>(null) }
    var passwordAsk by remember { mutableStateOf<PasswordAsk?>(null) }
    val saveKeyCopy = rememberKeyCopySaver(app, onMessage)

    fun chooseKey(id: String?) {
        scope.launch { app.settings.setExportKey(projectId, id) }
    }

    fun export(format: ExportFormat, abis: List<String>) {
        lastAbis = abis.joinToString(",")
        lastFormat = format.name
        val key = chosen
        if (key == null) {
            runner.start(projectId, format, abis, null, null)
            return
        }
        val cached = runner.passwords.get(key.id)
        if (cached != null) {
            runner.start(projectId, format, abis, key.id, cached)
        } else {
            passwordAsk = PasswordAsk(key, format, abis, keyPassword = false, error = null)
        }
    }

    if (dialogFormat != null) {
        ExportApkDialog(
            format = dialogFormat,
            available = available,
            choice = abi,
            onChoice = { abiName = it.name },
            key = chosen,
            debugEngine = runner.editorDebuggable,
            phoneRuns32Bit = runner.phoneRuns32Bit,
            onOpenKeys = { keySheet = true },
            onCreateKey = { createKey = true },
            onResetKey = { chooseKey(null) },
            onExport = {
                onDialogFormatChange(null)
                scope.launch { app.settings.setExportAbi(abi) }
                export(dialogFormat, abi.abis)
            },
            onDismiss = { onDialogFormatChange(null) },
        )
    }

    if (keySheet) {
        KeySheet(
            app = app,
            keys = keys,
            chosenId = chosen?.id,
            onChoose = {
                chooseKey(it)
                keySheet = false
            },
            onCreate = {
                keySheet = false
                createKey = true
            },
            onKeysChanged = { keysVersion++ },
            onMessage = onMessage,
            onDismiss = { keySheet = false },
        )
    }

    if (createKey) {
        CreateKeyDialog(
            app = app,
            onCreated = { entry ->
                createKey = false
                keysVersion++
                chooseKey(entry.id)
                backupFor = entry
            },
            onDismiss = { createKey = false },
        )
    }

    backupFor?.let { k ->
        KeyBackupDialog(
            key = k,
            onSave = {
                backupFor = null
                saveKeyCopy(k)
            },
            onDismiss = { backupFor = null },
        )
    }

    passwordAsk?.let { ask ->
        PasswordDialog(
            keyName = ask.key.name,
            askKeyPassword = ask.keyPassword,
            initialError = ask.error,
            onConfirm = { passwords ->
                passwordAsk = null
                runner.start(projectId, ask.format, ask.abis, ask.key.id, passwords)
                null
            },
            onDismiss = { passwordAsk = null },
        )
    }

    when (val s = exportState?.takeIf { it.projectId == projectId }) {
        is ExportState.Running -> ExportProgressSheet(s, onCancel = runner::cancel)
        is ExportState.Done -> ExportDoneSheet(app, s.result, onDismiss = runner::dismiss)
        is ExportState.Problems -> ExportProblemsSheet(
            s.diagnostics,
            onOpen = { d ->
                runner.dismiss()
                app.session(projectId).jumpTo(d.file, d.line, d.col)
                nav.openWorkspace(projectId)
            },
            onDismiss = runner::dismiss,
        )
        is ExportState.Failed -> {
            val wrongPassword = stringResource(R.string.password_wrong)
            ExportFailedSheet(
                s.error,
                s.format,
                onRetry = {
                    runner.dismiss()
                    val key = s.keyId?.let { id -> keys.firstOrNull { it.id == id } }
                    if (key != null && (s.error.wrongPassword || s.error.keyPasswordNeeded)) {
                        passwordAsk = PasswordAsk(
                            key,
                            s.format,
                            lastAbis.split(',').filter { it.isNotEmpty() },
                            keyPassword = s.error.keyPasswordNeeded,
                            error = if (s.error.wrongPassword) wrongPassword else null,
                        )
                    } else {
                        onDialogFormatChange(ExportFormat.fromName(lastFormat) ?: s.format)
                    }
                },
                onDismiss = runner::dismiss,
            )
        }
        null -> Unit
    }
}

/**
 * The Export APK dialog (mockup `примеры/photo_2026-12-03_14-35-42.jpg`, docs/export.md
 * §13.3): ABI, build type, signing (the key card, then "Create key" and "Choose key" always
 * visible, "Reset to default key" for an own key), notes, Cancel / Export APK. Two columns on
 * wide windows (landscape phones: settings left, signing right), one column otherwise. The
 * same dialog is "Export AAB" for app bundles ([format]), with Google Play's notes.
 */
@Composable
fun ExportApkDialog(
    format: ExportFormat,
    available: Set<String>,
    choice: AbiChoice,
    onChoice: (AbiChoice) -> Unit,
    key: KeyEntry?,
    debugEngine: Boolean,
    phoneRuns32Bit: Boolean,
    onOpenKeys: () -> Unit,
    onCreateKey: () -> Unit,
    onResetKey: () -> Unit,
    onExport: () -> Unit,
    onDismiss: () -> Unit,
) {
    val canExport = ExportDialogRules.enabled(choice, available)
    AlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.widthIn(max = 860.dp).fillMaxWidth(0.94f),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        title = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    icon(if (format == ExportFormat.Aab) R.drawable.ic_upload else R.drawable.ic_android),
                    null,
                    Modifier.size(32.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
                Spacer(Modifier.size(12.dp))
                Column {
                    Text(stringResource(if (format == ExportFormat.Aab) R.string.export_aab_dialog_title else R.string.export_dialog_title))
                    Text(
                        stringResource(if (format == ExportFormat.Aab) R.string.export_aab_dialog_subtitle else R.string.export_dialog_subtitle),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        },
        text = {
            BoxWithConstraints {
                val wide = maxWidth >= 600.dp
                val build: @Composable (Modifier) -> Unit = { m ->
                    BuildColumn(m, format, available, choice, onChoice, phoneRuns32Bit, debugEngine)
                }
                val signing: @Composable (Modifier) -> Unit = { m ->
                    SigningColumn(m, format, key, onOpenKeys, onCreateKey, onResetKey)
                }
                if (wide) {
                    Row(Modifier.verticalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                        build(Modifier.weight(1f))
                        signing(Modifier.weight(1f))
                    }
                } else {
                    Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                        build(Modifier.fillMaxWidth())
                        signing(Modifier.fillMaxWidth())
                    }
                }
            }
        },
        confirmButton = {
            Button(onClick = onExport, enabled = canExport, shapes = ButtonDefaults.shapes()) {
                Icon(icon(R.drawable.ic_open_in_new), null, Modifier.size(18.dp))
                Spacer(Modifier.size(8.dp))
                Text(stringResource(if (format == ExportFormat.Aab) R.string.export_aab_action else R.string.export_action))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun SectionLabel(text: String) {
    Text(text, style = MaterialTheme.typography.titleSmall, modifier = Modifier.semantics { heading() })
}

@Composable
private fun Note(text: String, error: Boolean = false) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun BuildColumn(
    modifier: Modifier,
    format: ExportFormat,
    available: Set<String>,
    choice: AbiChoice,
    onChoice: (AbiChoice) -> Unit,
    phoneRuns32Bit: Boolean,
    debugEngine: Boolean,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel(stringResource(R.string.export_abi))
        ChoiceGroup(
            choices = listOf(
                Choice(AbiChoice.Arm64, ARM64, icon(R.drawable.ic_memory), ExportDialogRules.enabled(AbiChoice.Arm64, available)),
                Choice(AbiChoice.Armv7, ARMV7, icon(R.drawable.ic_memory), ExportDialogRules.enabled(AbiChoice.Armv7, available)),
                Choice(AbiChoice.Both, stringResource(R.string.export_abi_both), icon(R.drawable.ic_layers), ExportDialogRules.enabled(AbiChoice.Both, available)),
            ),
            selected = choice,
            onSelect = onChoice,
            // "arm64-v8a" must never break in the middle (portrait phones, large fonts).
            singleLineLabels = true,
        )
        listOf(ARM64, ARMV7).filter { it !in available }.forEach {
            Note(stringResource(R.string.export_abi_missing, it), error = true)
        }
        when (ExportDialogRules.note(choice, phoneRuns32Bit, format)) {
            AbiNote.None -> Unit
            AbiNote.Armv7Only -> Note(stringResource(R.string.export_abi_note_v7))
            AbiNote.Armv7NotThisPhone -> Note(stringResource(R.string.export_abi_note_v7_here), error = true)
        }
        Spacer(Modifier.size(4.dp))
        SectionLabel(stringResource(R.string.export_build_type))
        ChoiceGroup(
            choices = listOf(
                Choice(true, stringResource(R.string.export_build_vm), icon(R.drawable.ic_bolt)),
                Choice(false, stringResource(R.string.export_build_aot), icon(R.drawable.ic_speed), enabled = false),
            ),
            selected = true,
            onSelect = {},
        )
        Note(stringResource(R.string.export_build_aot_later))
        if (debugEngine) Note(stringResource(R.string.export_debug_engine))
    }
}

@Composable
private fun SigningColumn(
    modifier: Modifier,
    format: ExportFormat,
    key: KeyEntry?,
    onOpenKeys: () -> Unit,
    onCreateKey: () -> Unit,
    onResetKey: () -> Unit,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel(stringResource(R.string.export_signing))
        val title = key?.name ?: stringResource(R.string.export_key_default)
        val supporting = if (key != null) {
            stringResource(R.string.export_key_own_hint, key.alias, key.shortFingerprint)
        } else {
            stringResource(R.string.export_key_default_hint)
        }
        Surface(
            onClick = onOpenKeys,
            shape = MaterialTheme.shapes.large,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(icon(R.drawable.ic_key), null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.size(16.dp))
                Column(Modifier.weight(1f)) {
                    Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        supporting,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, stringResource(R.string.export_key_open))
            }
        }
        // Always visible (the user's request): make a new key, or pick a saved/imported one.
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilledTonalButton(onClick = onCreateKey, shapes = ButtonDefaults.shapes(), modifier = Modifier.weight(1f)) {
                Icon(icon(R.drawable.ic_key), null, Modifier.size(18.dp))
                Spacer(Modifier.size(8.dp))
                Text(stringResource(R.string.export_key_create), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            OutlinedButton(onClick = onOpenKeys, shapes = ButtonDefaults.shapes(), modifier = Modifier.weight(1f)) {
                Icon(icon(R.drawable.ic_folder), null, Modifier.size(18.dp))
                Spacer(Modifier.size(8.dp))
                Text(stringResource(R.string.export_key_choose), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (ExportDialogRules.defaultKeyNote(format, ownKey = key != null)) {
            Note(stringResource(R.string.export_aab_default_key))
        } else if (format == ExportFormat.Aab) {
            Note(stringResource(R.string.export_aab_upload_key))
        }
        if (key != null) {
            TextButton(onClick = onResetKey, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Filled.Refresh, null, Modifier.size(18.dp))
                Spacer(Modifier.size(8.dp))
                Text(stringResource(R.string.export_key_reset))
            }
        }
    }
}
