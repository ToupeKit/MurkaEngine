package com.kbs.murkaengine.editor.ui.collision

import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.collision.CollisionFiles
import com.kbs.murkaengine.editor.collision.NewCollision
import com.kbs.murkaengine.editor.collision.NewCollisionTarget
import com.kbs.murkaengine.editor.project.ProjectFiles
import com.kbs.murkaengine.editor.project.ProjectStorage
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.workspace.ImportDialog
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Picture files the editor shows (and Auto can trace). */
val PICTURE_EXTENSIONS = setOf("png", "jpg", "jpeg", "webp", "gif", "bmp")

/** Decoding pictures for display only (Rust reads them for tracing, §5.6). */
object PictureDecode {
    /** The power of two that brings [w] × [h] to at most [maxSide] pixels a side. */
    fun sampleSize(w: Int, h: Int, maxSide: Int): Int {
        var s = 1
        while (max(w, h) / s > maxSide && s < 1 shl 12) s *= 2
        return s
    }

    /** The picture [path] of the project, at most [maxSide] a side; null when unreadable. */
    suspend fun load(session: WorkspaceSession, path: String, maxSide: Int): ImageBitmap? = withContext(Dispatchers.IO) {
        val storage = session.storage ?: return@withContext null
        load(storage, path, maxSide)
    }

    /**
     * The picture [path] of [storage], at most [maxSide] a side (off the main thread; a huge
     * picture from a stranger's project is never decoded at full size); null when unreadable.
     */
    suspend fun load(storage: ProjectStorage, path: String, maxSide: Int): ImageBitmap? = withContext(Dispatchers.IO) {
        try {
            val bytes = storage.read(path)
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return@withContext null
            val opts = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, maxSide) }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)?.asImageBitmap()
        } catch (_: Exception) {
            null
        } catch (_: OutOfMemoryError) {
            null
        }
    }
}

/** A small picture preview (pixel-crisp: most game pictures are small). */
@Composable
fun PictureThumb(session: WorkspaceSession, path: String?, size: Int = 56) {
    val image by produceState<ImageBitmap?>(null, session, path) {
        value = path?.let { PictureDecode.load(session, it, 256) }
    }
    Box(
        Modifier
            .size(size.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHighest),
        contentAlignment = Alignment.Center,
    ) {
        val img = image
        if (img != null) {
            Image(
                BitmapPainter(img, filterQuality = FilterQuality.None),
                contentDescription = null,
                contentScale = ContentScale.Fit,
                modifier = Modifier.size((size - 8).dp),
            )
        } else {
            Icon(icon(if (path == null) R.drawable.ic_shapes else R.drawable.ic_image), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/**
 * "New collision" (docs/collision-editor.md §5.1): a picture of the project (or "No
 * picture" with width and height), the file name (from the picture, editable) and "Trace
 * the outline now". The file is created on disk at once; [onReady] gets its path (an
 * existing file made for the same picture is opened instead).
 */
@Composable
fun NewCollisionDialog(session: WorkspaceSession, initialPicture: String?, onReady: (String) -> Unit, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    var pictures by remember { mutableStateOf<List<String>?>(null) }
    var existing by remember { mutableStateOf<Map<String, String?>>(emptyMap()) }
    var picture by remember { mutableStateOf(initialPicture) }
    var name by remember { mutableStateOf("") }
    var nameEdited by remember { mutableStateOf(false) }
    var width by remember { mutableStateOf("64") }
    var height by remember { mutableStateOf("64") }
    var trace by remember { mutableStateOf(initialPicture != null) }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var importRequest by remember { mutableStateOf<WorkspaceSession.ImportRequest?>(null) }
    var reloadTick by remember { mutableStateOf(0) }

    LaunchedEffect(reloadTick) {
        pictures = session.listProjectFiles(PICTURE_EXTENSIONS)
        existing = NewCollision.existing(session)
    }
    val target = remember(picture, existing) { CollisionFiles.target(picture, existing) }
    // The suggested name follows the picture until the user types one.
    LaunchedEffect(target) {
        if (!nameEdited) name = CollisionFiles.displayName((target as? NewCollisionTarget.Create)?.path ?: (target as NewCollisionTarget.Open).path)
    }
    val openExisting = (target as? NewCollisionTarget.Open)?.takeIf { !nameEdited }
    val typedPath = CollisionFiles.pathForName(name)
    val clash = typedPath != null && openExisting == null && existing.keys.any { it.equals(typedPath, ignoreCase = true) }
    val w = width.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it > 0 && it <= 100_000 }
    val h = height.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it > 0 && it <= 100_000 }
    val valid = !working && (openExisting != null || (typedPath != null && !clash && (picture != null || (w != null && h != null))))

    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) scope.launch { importRequest = session.prepareImport(uri) }
    }

    importRequest?.let { req ->
        ImportDialog(
            session = session,
            request = req,
            onImport = { folder, fileName, replace ->
                importRequest = null
                scope.launch {
                    val path = session.importFile(req, folder, fileName, replace) ?: return@launch
                    picture = path
                    trace = true
                    reloadTick++
                }
            },
            onDismiss = { importRequest = null },
        )
        return
    }

    AlertDialog(
        onDismissRequest = { if (!working) onDismiss() },
        title = { Text(stringResource(R.string.collision_new_title)) },
        modifier = Modifier.widthIn(max = 640.dp).fillMaxWidth(0.92f),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        text = {
            // Two columns: the screen is landscape, so the name and the trace switch stay in view.
            Row(Modifier.verticalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.collision_new_picture), style = MaterialTheme.typography.labelLarge)
                val list = pictures
                if (list == null) {
                    CircularProgressIndicator(Modifier.align(Alignment.CenterHorizontally))
                } else {
                    val options = listOf<String?>(null) + list
                    LazyRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        items(options) { p ->
                            val selected = p == picture
                            val label = p ?: stringResource(R.string.collision_no_picture)
                            Column(
                                Modifier
                                    .width(76.dp)
                                    .clip(RoundedCornerShape(10.dp))
                                    .border(
                                        if (selected) 2.dp else 0.dp,
                                        if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surface,
                                        RoundedCornerShape(10.dp),
                                    )
                                    .clickable(role = Role.RadioButton) {
                                        picture = p
                                        trace = p != null
                                    }
                                    .padding(4.dp)
                                    .semantics { contentDescription = label },
                                horizontalAlignment = Alignment.CenterHorizontally,
                            ) {
                                PictureThumb(session, p)
                                Text(
                                    p?.substringAfterLast('/') ?: stringResource(R.string.collision_no_picture),
                                    style = MaterialTheme.typography.labelSmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                    if (list.isEmpty()) {
                        Text(stringResource(R.string.collision_no_pictures), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                TextButton(onClick = { launcher.launch(arrayOf("image/*")) }) {
                    Icon(icon(R.drawable.ic_download), null, Modifier.size(18.dp))
                    Text(stringResource(R.string.collision_new_import), Modifier.padding(start = 8.dp))
                }
                if (picture == null) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = width,
                            onValueChange = { width = it },
                            label = { Text(stringResource(R.string.collision_new_width)) },
                            singleLine = true,
                            isError = w == null,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = height,
                            onValueChange = { height = it },
                            label = { Text(stringResource(R.string.collision_new_height)) },
                            singleLine = true,
                            isError = h == null,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = name,
                    onValueChange = {
                        name = it
                        nameEdited = true
                    },
                    label = { Text(stringResource(R.string.collision_new_name)) },
                    singleLine = true,
                    isError = typedPath == null || clash,
                    supportingText = {
                        Text(
                            when {
                                typedPath == null -> stringResource(R.string.collision_new_name_invalid)
                                clash -> stringResource(R.string.msg_exists, typedPath)
                                openExisting != null -> stringResource(R.string.collision_new_exists, openExisting.path)
                                else -> stringResource(R.string.collision_new_name_hint, CollisionFiles.displayName(typedPath))
                            },
                        )
                    },
                    modifier = Modifier.fillMaxWidth(),
                )
                if (picture != null && openExisting == null) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.collision_new_trace), Modifier.weight(1f))
                        Switch(checked = trace, onCheckedChange = { trace = it })
                    }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
                if (working) CircularProgressIndicator(Modifier.align(Alignment.CenterHorizontally))
            }
            }
        },
        confirmButton = {
            TextButton(
                enabled = valid,
                onClick = {
                    val open = openExisting
                    if (open != null) {
                        onReady(open.path)
                        return@TextButton
                    }
                    val path = typedPath ?: return@TextButton
                    working = true
                    error = null
                    scope.launch {
                        val pic = picture
                        val size = if (pic != null) NewCollision.pictureSize(session, pic) else null
                        val fw = size?.first?.toDouble() ?: w ?: 64.0
                        val fh = size?.second?.toDouble() ?: h ?: 64.0
                        val failure = NewCollision.create(session, path, pic, fw, fh, trace && pic != null)
                        working = false
                        if (failure == null) onReady(path) else if (failure.isNotEmpty()) error = failure else onDismiss()
                    }
                },
            ) {
                Text(stringResource(if (openExisting != null) R.string.collision_new_open else R.string.collision_new_create))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss, enabled = !working) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/**
 * The drawer's "Collision editor" (§5.1): the project's `.mcol` files with their pictures,
 * "New collision…" at the top.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CollisionFilesSheet(session: WorkspaceSession, files: Map<String, String?>, onOpen: (String) -> Unit, onNew: () -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(
            stringResource(R.string.collision_files_title),
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        )
        LazyColumn(Modifier.padding(bottom = 16.dp)) {
            item {
                ListItem(
                    leadingContent = { Icon(icon(R.drawable.ic_new_file), null) },
                    modifier = Modifier.clickable(onClick = onNew),
                ) { Text(stringResource(R.string.collision_new)) }
                HorizontalDivider()
            }
            items(files.keys.toList()) { path ->
                ListItem(
                    leadingContent = { PictureThumb(session, files[path], size = 48) },
                    supportingContent = files[path]?.let { p -> { Text(p, maxLines = 1, overflow = TextOverflow.Ellipsis) } },
                    modifier = Modifier.clickable { onOpen(path) },
                ) { Text(path, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            }
        }
    }
}

/** Whether [path] is a collision file (the file tree opens these in the collision editor). */
fun isCollisionFile(path: String): Boolean = ProjectFiles.extension(path.substringAfterLast('/')) == "mcol"
