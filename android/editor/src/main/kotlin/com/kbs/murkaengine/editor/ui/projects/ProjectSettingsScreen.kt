package com.kbs.murkaengine.editor.ui.projects

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.graphics.Color
import com.kbs.murkaengine.editor.scene.SceneColor
import com.kbs.murkaengine.editor.ui.scene.ColorDialog
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.FpsSlider
import com.kbs.murkaengine.editor.project.GameIcon
import com.kbs.murkaengine.editor.project.MprojDocument
import com.kbs.murkaengine.editor.project.Orientation
import com.kbs.murkaengine.editor.project.PackageName
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.components.FormColumn
import com.kbs.murkaengine.editor.ui.components.Placeholder
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.export.ExportFormat
import com.kbs.murkaengine.editor.ui.export.ExportApkFlow
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Highest `versionCode` Google Play accepts. */
private const val MAX_VERSION_CODE = 2_100_000_000L

/** The icon preview is decoded at most this many pixels a side (an icon is 512). */
private const val ICON_PREVIEW_SIDE = 512

/**
 * Settings of one project, stored in its project.mproj (export buttons come in M15).
 * Every valid change is written by itself after a short pause; invalid values (an empty
 * name, a bad package) are shown as errors and not written.
 */
@Composable
fun ProjectSettingsScreen(app: EditorApplication, nav: Navigator, projectId: String) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    val entry = remember(projectId) { app.projects.entry(projectId) }

    var doc by remember { mutableStateOf<MprojDocument?>(null) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var name by remember { mutableStateOf("") }
    var packageName by remember { mutableStateOf("") }
    var version by remember { mutableStateOf("") }
    var versionCode by remember { mutableStateOf("") }
    var fpsPosition by remember { mutableFloatStateOf(0f) }
    var orientation by remember { mutableStateOf(Orientation.Landscape) }
    var clearColor by remember { mutableStateOf(MprojDocument.DEFAULT_CLEAR_COLOR) }
    var colorDialog by rememberSaveable { mutableStateOf(false) }
    var iconBitmap by remember { mutableStateOf<ImageBitmap?>(null) }
    var iconBusy by remember { mutableStateOf(false) }
    // A save runs after edits stop for a moment.
    var pendingSave by remember { mutableStateOf<Job?>(null) }

    suspend fun loadIcon(d: MprojDocument) {
        val path = d.icon
        iconBitmap = if (path == null || entry == null) {
            null
        } else {
            // Decoded off the main thread and scaled down: a project's icon may be any picture.
            com.kbs.murkaengine.editor.ui.collision.PictureDecode.load(app.projects.storageFor(entry), path, ICON_PREVIEW_SIDE)
        }
    }

    LaunchedEffect(projectId) {
        if (entry == null) {
            loadError = ""
            return@LaunchedEffect
        }
        runCatching { app.projects.readManifest(entry) }
            .onSuccess { d ->
                doc = d
                name = d.name.orEmpty()
                packageName = d.packageName.orEmpty()
                version = d.version ?: "1.0.0"
                versionCode = (d.versionCode ?: 1L).toString()
                fpsPosition = FpsSlider.positionOf(d.fpsLimit)
                orientation = d.orientation
                clearColor = d.clearColor
                loadIcon(d)
            }
            .onFailure { loadError = it.message ?: it.javaClass.simpleName }
    }

    val nameValid = name.isNotBlank()
    val packageValid = PackageName.check(packageName).isValid
    val versionValid = version.isNotBlank()
    val codeValue = versionCode.toLongOrNull()
    val codeValid = codeValue != null && codeValue in 1..MAX_VERSION_CODE

    /** Applies the valid fields to the manifest and writes it (in the app scope, so leaving the screen never loses it). */
    fun save(): Job? {
        val d = doc ?: return null
        if (entry == null) return null
        if (nameValid) d["name"] = DataValue.Str(name.trim())
        if (packageValid) d["package"] = DataValue.Str(packageName)
        if (versionValid) d["version"] = DataValue.Str(version.trim())
        if (codeValid) d["versionCode"] = DataValue.Int(codeValue)
        if (FpsSlider.fpsAt(fpsPosition) != d.fpsLimit) d.setFpsLimit(FpsSlider.fpsAt(fpsPosition))
        if (orientation != d.orientation) d.setOrientation(orientation)
        if (clearColor != d.clearColor) {
            if (clearColor == MprojDocument.DEFAULT_CLEAR_COLOR) d.resetClearColor() else d.setClearColor(clearColor)
        }
        val text = d.text
        return app.appScope.launch {
            runCatching { app.projects.writeManifest(entry, MprojDocument.parse(text)) }
                .onFailure { snackbar.showSnackbar(it.message ?: "") }
        }
    }

    /** Writes a waiting save now (before an export reads the manifest). */
    suspend fun flushSave() {
        val waiting = pendingSave ?: return
        waiting.cancel()
        pendingSave = null
        save()?.join()
    }

    fun edited() {
        pendingSave?.cancel()
        pendingSave = scope.launch {
            delay(600)
            pendingSave = null
            save()
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            if (pendingSave != null) {
                pendingSave?.cancel()
                save()
            }
        }
    }

    if (colorDialog) {
        ColorDialog(
            initial = SceneColor.parseHex(clearColor) ?: SceneColor.White,
            onApply = {
                clearColor = it.hex
                colorDialog = false
                edited()
            },
            onDismiss = { colorDialog = false },
        )
    }

    val iconError = stringResource(R.string.project_icon_error)
    val pickIcon = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        val d = doc
        if (uri != null && d != null && entry != null) {
            iconBusy = true
            scope.launch {
                runCatching {
                    val bytes = GameIcon.fromPicture(context, uri)
                    app.projects.storageFor(entry).write(GameIcon.PATH, bytes)
                    d["icon"] = DataValue.Res(GameIcon.PATH)
                    app.projects.writeManifest(entry, d)
                    loadIcon(d)
                }.onFailure { snackbar.showSnackbar(iconError) }
                iconBusy = false
            }
        }
    }

    fun resetIcon() {
        val d = doc ?: return
        if (entry == null) return
        scope.launch {
            runCatching {
                val path = d.icon
                d.remove("icon")
                app.projects.writeManifest(entry, d)
                // Only the editor's own icon file is removed; another picture the manifest pointed to stays.
                if (path == GameIcon.PATH) app.projects.storageFor(entry).delete(GameIcon.PATH)
                iconBitmap = null
            }.onFailure { snackbar.showSnackbar(it.message ?: "") }
        }
    }

    val showMessage: (String) -> Unit = { text -> scope.launch { snackbar.showSnackbar(text) } }
    // The open export dialog: ExportFormat's name (APK or AAB), null when closed.
    var exportDialog by rememberSaveable { mutableStateOf<String?>(null) }
    val exportZip = rememberProjectZipExporter(app, showMessage)
    if (entry != null) {
        ExportApkFlow(
            app = app,
            nav = nav,
            projectId = projectId,
            dialogFormat = ExportFormat.fromName(exportDialog),
            onDialogFormatChange = { exportDialog = it?.name },
            onMessage = showMessage,
        )
    }

    ScreenScaffold(
        title = stringResource(R.string.project_settings_title),
        onBack = nav::back,
        snackbarHostState = snackbar,
    ) { padding ->
        val error = loadError
        when {
            error != null -> Placeholder(
                padding = padding,
                iconPainter = rememberVectorPainter(Icons.Filled.Warning),
                title = stringResource(R.string.project_settings_error_title),
                text = if (error.isEmpty()) stringResource(R.string.workspace_not_found) else stringResource(R.string.project_settings_error_text, error),
            )
            doc == null -> Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
            else -> FormColumn(padding) {
                Text(
                    stringResource(R.string.project_settings_autosave),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
                FieldCard(stringResource(R.string.project_app_name), rememberVectorPainter(Icons.Filled.Edit)) {
                    NameField(name, {
                        name = it
                        edited()
                    }, stringResource(R.string.project_app_name))
                }
                FieldCard(stringResource(R.string.create_package), icon(R.drawable.ic_tag)) {
                    PackageField(packageName, {
                        packageName = it
                        edited()
                    })
                }
                FieldCard(stringResource(R.string.project_version), icon(R.drawable.ic_update)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        OutlinedTextField(
                            value = version,
                            onValueChange = {
                                version = it.replace("\n", "")
                                edited()
                            },
                            label = { Text(stringResource(R.string.project_version_name)) },
                            singleLine = true,
                            isError = !versionValid,
                            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next),
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = versionCode,
                            onValueChange = { v ->
                                versionCode = v.filter { it.isDigit() }.take(10)
                                edited()
                            },
                            label = { Text(stringResource(R.string.project_version_code)) },
                            singleLine = true,
                            isError = !codeValid,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Text(
                        stringResource(if (codeValid) R.string.project_version_hint else R.string.project_version_code_error),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (codeValid) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                    )
                }
                FieldCard(stringResource(R.string.create_max_fps), icon(R.drawable.ic_speed)) {
                    FpsField(fpsPosition, {
                        fpsPosition = it
                    }, onChangeFinished = ::edited)
                }
                FieldCard(stringResource(R.string.create_orientation), icon(R.drawable.ic_landscape)) {
                    OrientationChoice(orientation) {
                        orientation = it
                        edited()
                    }
                }
                FieldCard(stringResource(R.string.project_background), icon(R.drawable.ic_image)) {
                    val swatch = SceneColor.parseHex(clearColor) ?: SceneColor.White
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(MaterialTheme.shapes.small)
                            .clickable { colorDialog = true },
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Box(
                            Modifier
                                .size(32.dp)
                                .clip(CircleShape)
                                .background(Color(SceneColor.channel(swatch.r), SceneColor.channel(swatch.g), SceneColor.channel(swatch.b)))
                                .border(1.dp, MaterialTheme.colorScheme.outline, CircleShape),
                        )
                        Text(clearColor, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                        OutlinedButton(
                            onClick = {
                                clearColor = MprojDocument.DEFAULT_CLEAR_COLOR
                                edited()
                            },
                            shapes = ButtonDefaults.shapes(),
                            enabled = clearColor != MprojDocument.DEFAULT_CLEAR_COLOR,
                        ) { Text(stringResource(R.string.project_background_reset)) }
                    }
                    Text(
                        stringResource(R.string.project_background_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                FieldCard(stringResource(R.string.project_icon), icon(R.drawable.ic_image)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Box(
                            Modifier
                                .size(96.dp)
                                .clip(MaterialTheme.shapes.extraLarge)
                                .background(MaterialTheme.colorScheme.surfaceContainerHighest),
                            contentAlignment = Alignment.Center,
                        ) {
                            val bmp = iconBitmap
                            when {
                                iconBusy -> CircularProgressIndicator()
                                bmp != null -> Image(bmp, stringResource(R.string.project_icon), Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                                else -> Icon(icon(R.drawable.ic_image), stringResource(R.string.project_icon_default), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilledTonalButton(
                                onClick = { pickIcon.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
                                shapes = ButtonDefaults.shapes(),
                                enabled = !iconBusy,
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Icon(icon(R.drawable.ic_image), null, Modifier.size(18.dp))
                                Spacer(Modifier.size(8.dp))
                                Text(stringResource(R.string.project_icon_pick))
                            }
                            OutlinedButton(
                                onClick = ::resetIcon,
                                shapes = ButtonDefaults.shapes(),
                                enabled = !iconBusy && iconBitmap != null,
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Icon(Icons.Filled.Refresh, null, Modifier.size(18.dp))
                                Spacer(Modifier.size(8.dp))
                                Text(stringResource(R.string.project_icon_reset))
                            }
                        }
                    }
                    Text(
                        stringResource(R.string.project_icon_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                FieldCard(stringResource(R.string.project_export), icon(R.drawable.ic_download)) {
                    fun openExport(format: ExportFormat) {
                        scope.launch {
                            flushSave()
                            exportDialog = format.name
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        FilledTonalButton(
                            onClick = { openExport(ExportFormat.Apk) },
                            shapes = ButtonDefaults.shapes(),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(icon(R.drawable.ic_android), null, Modifier.size(18.dp))
                            Spacer(Modifier.size(8.dp))
                            Text(stringResource(R.string.export_apk_button), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        FilledTonalButton(
                            onClick = { openExport(ExportFormat.Aab) },
                            shapes = ButtonDefaults.shapes(),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(icon(R.drawable.ic_upload), null, Modifier.size(18.dp))
                            Spacer(Modifier.size(8.dp))
                            Text(stringResource(R.string.export_aab_button), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    OutlinedButton(
                        onClick = {
                            scope.launch {
                                flushSave()
                                exportZip(projectId)
                            }
                        },
                        shapes = ButtonDefaults.shapes(),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(icon(R.drawable.ic_archive), null, Modifier.size(18.dp))
                        Spacer(Modifier.size(8.dp))
                        Text(stringResource(R.string.export_zip_button))
                    }
                    Text(
                        listOf(
                            stringResource(R.string.export_apk_hint),
                            stringResource(R.string.export_aab_hint),
                            stringResource(R.string.export_zip_hint),
                        ).joinToString(" "),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}
