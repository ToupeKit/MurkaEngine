package com.kbs.murkaengine.editor.ui.export

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.Formatter
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.export.ApkInstaller
import com.kbs.murkaengine.editor.export.ApkResult
import com.kbs.murkaengine.editor.export.ExportError
import com.kbs.murkaengine.editor.export.ExportFormat
import com.kbs.murkaengine.editor.export.ExportWarning
import com.kbs.murkaengine.editor.export.InstallFailure
import com.kbs.murkaengine.editor.export.InstallStatus
import com.kbs.murkaengine.editor.export.KeyRegistry
import com.kbs.murkaengine.editor.export.WarningText
import com.kbs.murkaengine.editor.project.PackageName
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The authority of the editor's FileProvider (AndroidManifest.xml `${applicationId}.files`,
 * res/xml/file_paths.xml). It follows the package name, so a test build with another
 * application id can be installed next to the editor.
 */
fun filesAuthority(context: Context): String = context.packageName + ".files"

/** A sheet that the user closes (results). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ResultSheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = content,
        )
    }
}

/**
 * The finished APK (docs/export.md §13.3 step 5, §13.4): name, version and size, warnings,
 * then Install (PackageInstaller session), Save to… (system "Save as") and Share
 * (FileProvider). Nothing is saved anywhere by itself (question 73a). An app bundle (E9) gets
 * Save to… and Share only: Android cannot install an .aab, it goes to Google Play.
 */
@Composable
fun ExportDoneSheet(app: EditorApplication, result: ApkResult, onDismiss: () -> Unit) {
    val context = LocalContext.current
    // System screens (the install confirmation, settings, share) are started from the
    // activity, not from the sheet's own window.
    val activity = LocalActivity.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    // The APK and its status are one state value, read on every composition: the sheet
    // recomposes on every change of the install (a status read only when the path matched
    // once kept the sheet on Idle, with no spinner and no confirmation).
    val installState by ApkInstaller.state.collectAsStateWithLifecycle()
    val install = installState.statusOf(result.file.path)
    var askPermission by rememberSaveable { mutableStateOf(false) }
    var message by rememberSaveable { mutableStateOf<String?>(null) }

    fun startScreen(intent: Intent) {
        if (activity != null) {
            activity.startActivity(intent)
        } else {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }

    // The system's confirmation screen is started by the visible activity (never from the
    // status receiver: that would be a background activity start).
    LaunchedEffect(install) {
        val s = install as? InstallStatus.NeedsUser ?: return@LaunchedEffect
        try {
            startScreen(s.intent)
            ApkInstaller.userActionStarted()
        } catch (e: ActivityNotFoundException) {
            ApkInstaller.userActionFailed(e.message ?: e.javaClass.simpleName)
        } catch (e: SecurityException) {
            ApkInstaller.userActionFailed(e.message ?: e.javaClass.simpleName)
        }
    }

    val aab = result.format == ExportFormat.Aab
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(result.format.mime)) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                message = runCatching {
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri, "wt")?.use { out -> result.file.inputStream().use { it.copyTo(out) } }
                            ?: throw java.io.IOException("cannot write there")
                    }
                }.fold(
                    onSuccess = { resources.getString(if (aab) R.string.export_aab_saved else R.string.export_saved) },
                    onFailure = {
                        resources.getString(if (aab) R.string.export_aab_save_failed else R.string.export_save_failed, it.message.orEmpty())
                    },
                )
            }
        }
    }

    fun share() {
        val uri = FileProvider.getUriForFile(context, filesAuthority(context), result.file)
        val send = Intent(Intent.ACTION_SEND)
            .setType(result.format.mime)
            .putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        send.clipData = ClipData.newRawUri(result.file.name, uri)
        try {
            startScreen(Intent.createChooser(send, resources.getString(if (aab) R.string.export_aab_share_title else R.string.export_share_title)))
        } catch (_: ActivityNotFoundException) {
            message = resources.getString(R.string.error_no_app_for_link)
        }
    }

    fun install() {
        if (!ApkInstaller.canInstall(context)) {
            askPermission = true
            return
        }
        app.appScope.launch { ApkInstaller.install(app, result.file, result.packageName) }
    }

    ResultSheet(onDismiss) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Filled.CheckCircle, null, Modifier.size(28.dp), tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.size(12.dp))
            Text(
                stringResource(R.string.export_ready, result.name, result.versionName, Formatter.formatShortFileSize(context, result.size)),
                style = MaterialTheme.typography.titleLarge,
            )
        }
        Text(
            stringResource(R.string.export_ready_details, result.packageName, result.versionCode, result.abis.joinToString(", ")),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            stringResource(R.string.export_cert, KeyRegistry.fingerprint(result.certSha256, 8)),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (aab) {
            Text(
                stringResource(R.string.export_aab_ready_hint),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (result.warnings.isNotEmpty()) {
            Text(stringResource(R.string.export_warnings), style = MaterialTheme.typography.titleSmall)
            result.warnings.forEach { Text("• ${warningText(it, result.packageName)}", style = MaterialTheme.typography.bodyMedium) }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            // Confirming keeps Install enabled: the confirmation may close without an answer.
            val installing = install is InstallStatus.Installing || install is InstallStatus.NeedsUser
            if (result.format.installable) {
                Button(onClick = ::install, enabled = !installing, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_phone_android), null, Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.export_install))
                }
                FilledTonalButton(onClick = { saveLauncher.launch(result.file.name) }, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_download), null, Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.export_save))
                }
            } else {
                // Save to… is the main action of a bundle (it is uploaded from a computer or Files).
                Button(onClick = { saveLauncher.launch(result.file.name) }, shapes = ButtonDefaults.shapes()) {
                    Icon(icon(R.drawable.ic_download), null, Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.export_save))
                }
            }
            OutlinedButton(onClick = ::share, shapes = ButtonDefaults.shapes()) {
                Icon(Icons.Filled.Share, null, Modifier.size(18.dp))
                Spacer(Modifier.size(8.dp))
                Text(stringResource(R.string.export_share))
            }
        }
        if (result.format.installable) InstallStatusLine(install)
        message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
    }

    if (askPermission) {
        AlertDialog(
            onDismissRequest = { askPermission = false },
            icon = { Icon(icon(R.drawable.ic_phone_android), null) },
            title = { Text(stringResource(R.string.install_permission_title)) },
            text = { Text(stringResource(R.string.install_permission_text)) },
            confirmButton = {
                TextButton(onClick = {
                    askPermission = false
                    try {
                        startScreen(ApkInstaller.permissionIntent(context))
                    } catch (_: ActivityNotFoundException) {
                        message = resources.getString(R.string.error_no_app_for_link)
                    }
                }) { Text(stringResource(R.string.install_permission_open)) }
            },
            dismissButton = { TextButton(onClick = { askPermission = false }) { Text(stringResource(R.string.action_cancel)) } },
        )
    }
}

/** The editor's wording of an export warning (the engine's texts are the CLI's). */
@Composable
private fun warningText(warning: ExportWarning, packageName: String): String {
    val shown = if (packageName.length > 60) packageName.take(60) + "…" else packageName
    return when (val t = WarningText.of(warning, packageName)) {
        WarningText.NoIcon -> stringResource(R.string.export_warning_no_icon)
        WarningText.No64Bit -> stringResource(R.string.export_warning_no_64_bit)
        WarningText.ExamplePackage -> stringResource(R.string.package_warning_example, shown, PackageName.EXAMPLE)
        is WarningText.JavaKeyword -> stringResource(R.string.package_warning_keyword, shown, t.word, PackageName.EXAMPLE)
        WarningText.Uppercase -> stringResource(R.string.package_warning_uppercase, shown)
        is WarningText.Plain -> t.text
    }
}

@Composable
private fun InstallStatusLine(status: InstallStatus) {
    when (status) {
        InstallStatus.Idle -> Unit
        InstallStatus.Installing, is InstallStatus.NeedsUser, InstallStatus.Confirming -> Row(verticalAlignment = Alignment.CenterVertically) {
            CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
            Spacer(Modifier.size(12.dp))
            Text(stringResource(R.string.install_installing))
        }
        InstallStatus.Installed -> Text(stringResource(R.string.install_done), color = MaterialTheme.colorScheme.primary)
        is InstallStatus.Failed -> Text(
            when (status.failure) {
                InstallFailure.SignatureConflict -> stringResource(R.string.install_conflict)
                InstallFailure.Downgrade -> stringResource(R.string.install_downgrade)
                InstallFailure.Incompatible -> stringResource(R.string.install_incompatible)
                InstallFailure.Storage -> stringResource(R.string.install_storage)
                InstallFailure.Cancelled -> stringResource(R.string.install_cancelled)
                InstallFailure.Blocked -> stringResource(R.string.install_blocked)
                InstallFailure.Invalid -> stringResource(R.string.install_invalid)
                InstallFailure.Other -> stringResource(R.string.install_other, status.systemMessage)
            },
            color = MaterialTheme.colorScheme.error,
        )
    }
}

/** An export that failed: the message, its hints, and "Try again". */
@Composable
fun ExportFailedSheet(error: ExportError, format: ExportFormat, onRetry: () -> Unit, onDismiss: () -> Unit) {
    ResultSheet(onDismiss) {
        if (error.cancelled) {
            Text(stringResource(R.string.export_cancelled), style = MaterialTheme.typography.titleLarge)
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Filled.Warning, null, Modifier.size(28.dp), tint = MaterialTheme.colorScheme.error)
                Spacer(Modifier.size(12.dp))
                Text(
                    stringResource(if (format == ExportFormat.Aab) R.string.export_aab_failed_title else R.string.export_failed_title),
                    style = MaterialTheme.typography.titleLarge,
                )
            }
            if (error.wrongPassword && error.message.isEmpty()) {
                Text(stringResource(R.string.password_wrong))
            } else {
                Text(error.message, style = MaterialTheme.typography.bodyLarge)
            }
            error.hints.forEach {
                Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.align(Alignment.End)) {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_close)) }
            Button(onClick = onRetry, shapes = ButtonDefaults.shapes()) { Text(stringResource(R.string.export_retry)) }
        }
    }
}

/** Script errors stopped the export: the list; a tap opens the file at the line. */
@Composable
fun ExportProblemsSheet(diagnostics: List<Diagnostic>, onOpen: (Diagnostic) -> Unit, onDismiss: () -> Unit) {
    ResultSheet(onDismiss) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(icon(R.drawable.ic_marker_error), null, Modifier.size(28.dp), tint = MaterialTheme.colorScheme.error)
            Spacer(Modifier.size(12.dp))
            Text(
                pluralStringResource(R.plurals.export_problems_title, diagnostics.size, diagnostics.size),
                style = MaterialTheme.typography.titleLarge,
            )
        }
        Text(stringResource(R.string.export_problems_text), style = MaterialTheme.typography.bodyMedium)
        diagnostics.take(50).forEach { d ->
            Column(
                Modifier
                    .fillMaxWidth()
                    .clickable(enabled = d.file.isNotEmpty()) { onOpen(d) }
                    .padding(vertical = 6.dp),
            ) {
                if (d.file.isNotEmpty()) {
                    Text(
                        stringResource(R.string.export_problem_place, d.file, d.line),
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                Text(d.message, style = MaterialTheme.typography.bodyMedium)
                d.hints.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        }
        TextButton(onClick = onDismiss, modifier = Modifier.align(Alignment.End)) { Text(stringResource(R.string.action_close)) }
    }
}
