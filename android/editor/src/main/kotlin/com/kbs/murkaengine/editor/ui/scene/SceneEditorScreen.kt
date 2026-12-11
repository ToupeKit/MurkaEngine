package com.kbs.murkaengine.editor.ui.scene

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import kotlin.math.roundToInt
import com.kbs.murkaengine.editor.scene.ToolbarPlacement
import com.kbs.murkaengine.editor.scene.ScreenRect
import com.kbs.murkaengine.editor.scene.Handles
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.ui.layout.Layout
import androidx.compose.material3.FloatingActionButton
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.scene.CanvasCommit
import com.kbs.murkaengine.editor.scene.CopiedObject
import com.kbs.murkaengine.editor.scene.Layers
import com.kbs.murkaengine.editor.scene.ObjKind
import com.kbs.murkaengine.editor.scene.Place
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.SceneColor
import com.kbs.murkaengine.editor.scene.SceneDoc
import com.kbs.murkaengine.editor.scene.SceneEditorState
import com.kbs.murkaengine.editor.scene.SceneMessage
import com.kbs.murkaengine.editor.scene.SceneObject
import com.kbs.murkaengine.editor.scene.SceneOps
import com.kbs.murkaengine.editor.scene.SceneStatus
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.scene.ScrollMembers
import com.kbs.murkaengine.editor.scene.Selection
import com.kbs.murkaengine.editor.scene.Snap
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.collision.NewCollisionDialog
import com.kbs.murkaengine.editor.ui.components.BackButton
import com.kbs.murkaengine.editor.ui.components.RunButton
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.workspace.ImportDialog
import com.kbs.murkaengine.editor.ui.workspace.ProblemsSheet
import com.kbs.murkaengine.editor.ui.workspace.messageText
import com.kbs.murkaengine.editor.workspace.UiMessage
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import java.io.File
import kotlin.math.round
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** Dialogs and sheets of the scene editor (one at a time). */
private sealed interface SceneDialog {
    data class Color(val o: SceneObject, val current: SceneColor, val key: String) : SceneDialog
    data class Members(val o: SceneObject) : SceneDialog
    data class PickPicture(val forAdd: Boolean) : SceneDialog
    data class Rename(val o: SceneObject) : SceneDialog
    data class RenameConfirm(val o: SceneObject, val newName: String, val group: Boolean, val changed: List<Place>, val unchanged: List<Place>) : SceneDialog
    data class Delete(val o: SceneObject, val uses: List<Place>) : SceneDialog
    data class Import(val request: WorkspaceSession.ImportRequest, val forAdd: Boolean) : SceneDialog
    data object Hidden : SceneDialog
    data object Problems : SceneDialog
    data class NewCollision(val o: SceneObject) : SceneDialog
}

internal fun Context.findActivity(): Activity? {
    var c: Context? = this
    while (c is ContextWrapper) {
        if (c is Activity) return c
        c = c.baseContext
    }
    return null
}

/**
 * The scene editor is always landscape (§7): locked on enter, restored on leave. Counted, so
 * switching scenes (the old screen leaves while the new one enters) never restores the
 * orientation in between.
 */
internal object LandscapeLocks {
    private var count = 0
    private var previous = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED

    fun acquire(activity: Activity) {
        if (count++ == 0) previous = activity.requestedOrientation
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    }

    fun release(activity: Activity) {
        if (count > 0 && --count == 0) activity.requestedOrientation = previous
    }
}

@Composable
internal fun LandscapeLock() {
    val activity = LocalContext.current.findActivity()
    DisposableEffect(activity) {
        activity?.let(LandscapeLocks::acquire)
        onDispose { activity?.let(LandscapeLocks::release) }
    }
}

/**
 * The visual scene editor (docs/scene-editor.md §6–§8): the GL preview with the Compose
 * overlay, the Layers and properties panels, the Add menu and the floating toolbar. Every
 * change is an edit of the scene script through [SceneEditorState].
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun SceneEditorScreen(app: EditorApplication, nav: Navigator, projectId: String, scene: String) {
    val session = remember(projectId) { app.session(projectId) }
    val state = remember(session, scene) { session.sceneEditors.getOrPut(scene) { SceneEditorState(session, scene) } }
    val settings = LocalAppSettings.current
    val context = LocalContext.current
    val density = LocalDensity.current.density.toDouble()
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var dialog by remember { mutableStateOf<SceneDialog?>(null) }
    var preview by remember { mutableStateOf<ScenePreviewView?>(null) }
    var projectDir by remember { mutableStateOf<File?>(null) }
    var frameShown by remember { mutableStateOf(false) }
    var canvasSize by remember { mutableStateOf(IntSize.Zero) }
    var live by remember { mutableStateOf<LiveEdit?>(null) }
    var propsOpen by remember { mutableStateOf(true) }
    var layersOpen by remember { mutableStateOf<Boolean?>(null) }
    var pendingSession by remember { mutableStateOf<UiMessage?>(null) }
    var pendingScene by remember { mutableStateOf<SceneMessage?>(null) }

    LandscapeLock()
    LaunchedEffect(scene) { session.lastScene = scene }
    LaunchedEffect(session) {
        snapshotFlow { session.loading }.collectLatest { loading ->
            if (!loading) {
                session.refreshScenes()
                projectDir = session.rustProjectDir()
            }
        }
    }
    LaunchedEffect(session) { session.messages.collect { pendingSession = it } }
    LaunchedEffect(state) { state.messages.collect { pendingScene = it } }

    // The preview is attached: read the scene.
    LaunchedEffect(preview) {
        val p = preview ?: return@LaunchedEffect
        state.preview = p
        state.reload()
    }
    DisposableEffect(state) { onDispose { state.preview = null } }
    // Edits elsewhere (the code editor, undo) and the return from other screens.
    LaunchedEffect(state) {
        snapshotFlow { session.editCount }.collectLatest {
            delay(400)
            state.reloadIfOutdated()
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { preview?.onPause() }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        preview?.onResume()
        // Other apps may have changed a folder project's pictures.
        session.filesChanged()
        scope.launch { if (state.preview != null) state.reload() }
    }

    // ---- messages ----------------------------------------------------------------------
    pendingSession?.let { m ->
        val text = messageText(m)
        LaunchedEffect(m) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
            pendingSession = null
        }
    }
    pendingScene?.let { m ->
        val text = when (m) {
            is SceneMessage.Engine -> (listOf(m.text) + m.hints).joinToString("\n")
            SceneMessage.Stale -> stringResource(R.string.scene_stale)
            SceneMessage.UndoReset -> stringResource(R.string.scene_undo_reset)
            is SceneMessage.Locked -> if (m.line > 0) stringResource(R.string.scene_locked_msg, m.key, m.line) else stringResource(R.string.scene_locked_group)
        }
        LaunchedEffect(m) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text, duration = if (m is SceneMessage.Engine) SnackbarDuration.Long else SnackbarDuration.Short)
            pendingScene = null
        }
    }
    val undoLabel = stringResource(R.string.scene_undo_action)
    val deletedText = stringResource(R.string.scene_deleted, "%s")
    val cameraExistsText = stringResource(R.string.scene_add_camera_exists)
    val copiedText = stringResource(R.string.scene_copied, "%s")
    fun snack(text: String) {
        scope.launch {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
        }
    }

    val doc = state.doc
    val grid = if (settings.sceneSnap) settings.sceneGridSize.toDouble() else null
    val view = state.view ?: SceneView(0.0, 0.0, density)
    val gridColor = MaterialTheme.colorScheme.outlineVariant
    val axisColor = MaterialTheme.colorScheme.primary
    val previewGrid = if (settings.sceneGrid && doc?.status == SceneStatus.Ok) {
        PreviewGrid(
            step = drawnGridStep(settings.sceneGridSize, view, density),
            base = settings.sceneGridSize.toDouble(),
            weak = gridColor.copy(alpha = 0.35f).toArgb(),
            strong = gridColor.copy(alpha = 0.7f).toArgb(),
            axis = axisColor.copy(alpha = 0.6f).toArgb(),
            linePx = 1.0,
            axisPx = 1.5 * density,
        )
    } else {
        null
    }

    // The view fits the frame when the scene and the canvas size are first known, and again
    // whenever the canvas changes size (a panel opened or closed, the screen turned) until
    // the user pans or zooms; after that the view keeps its center.
    LaunchedEffect(doc != null, canvasSize, state.landscapePreview) {
        if (doc != null && canvasSize.width > 0 && (state.view == null || state.followFit)) {
            state.view = SceneView.fit(canvasSize.width.toDouble(), canvasSize.height.toDouble(), doc.frame, 8 * density, density, top = 56 * density, bottom = 64 * density)
        }
    }

    fun fitFrame() {
        val d = state.doc ?: return
        state.followFit = true
        if (canvasSize.width > 0) state.view = SceneView.fit(canvasSize.width.toDouble(), canvasSize.height.toDouble(), d.frame, 8 * density, density, top = 56 * density, bottom = 64 * density)
    }

    fun viewCenter(): Pt {
        val v = state.view ?: return Pt(0.0, 0.0)
        return Pt(Snap.value(v.cx, grid), Snap.value(v.cy, grid))
    }

    fun edit(op: String, after: ((Int?) -> Selection?)? = null) {
        scope.launch { if (after != null) state.edit(op, after) else state.edit(op) }
    }

    fun openCode(line: Int, path: String? = state.scriptPath) {
        val p = path ?: return
        session.jumpTo(p, line.coerceAtLeast(1), 1)
        nav.back()
    }

    fun run(outlines: Boolean) {
        scope.launch {
            val intent = session.prepareRun(physicsDebug = outlines) ?: return@launch
            try {
                context.startActivity(intent)
            } catch (e: ActivityNotFoundException) {
                snack(e.message ?: e.toString())
            }
        }
    }

    fun addObject(kind: ObjKind, className: String? = null, picture: String? = null) {
        val c = viewCenter()
        edit(SceneOps.add(kind, className, null, SceneOps.addValues(kind, c.x, c.y, picture)))
    }

    fun deleteNow(o: SceneObject) {
        scope.launch {
            if (state.edit(SceneOps.delete(o.index, o.name)) { null }) {
                snackbar.currentSnackbarData?.dismiss()
                val r = snackbar.showSnackbar(deletedText.format(o.name), actionLabel = undoLabel, duration = SnackbarDuration.Short)
                if (r == SnackbarResult.ActionPerformed) state.undo()
            }
        }
    }

    fun delete(o: SceneObject) {
        scope.launch {
            val uses = if (o.group == 1) state.uses(o.name) else emptyList()
            if (uses.isNotEmpty() || (o.group > 1 && o.groupFirst)) dialog = SceneDialog.Delete(o, uses) else deleteNow(o)
        }
    }

    var importForAdd by remember { mutableStateOf(true) }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        val forAdd = importForAdd
        if (uri != null) {
            scope.launch { session.prepareImport(uri)?.let { dialog = SceneDialog.Import(it, forAdd) } }
        }
    }
    fun startImport(forAdd: Boolean) {
        importForAdd = forAdd
        dialog = null
        importLauncher.launch(arrayOf("image/*"))
    }

    val canvasActions = object : CanvasActions {
        override fun view(v: SceneView) {
            state.followFit = false
            state.view = v
        }

        override fun select(s: Selection?) {
            state.selection = s
        }

        override fun live(e: LiveEdit?) {
            live = e
            when {
                e == null -> preview?.clearOverride()
                // A joystick's radius is drawn by the overlay; the object itself stays.
                e.kind == DragKind.Radius -> Unit
                e.index != null -> preview?.setOverride(e.index, e.box)
            }
        }

        override fun commit(e: LiveEdit) {
            val d = state.doc ?: return
            val op: String? = if (e.index == null) {
                val values = if (e.kind == DragKind.Move) {
                    CanvasCommit.cameraMove(d.camera, e.box)
                } else {
                    val z = CanvasCommit.cameraZoom(d.camera, e.start, e.box, settings.sceneSnap)
                    if (z != d.camera.zoom) listOf("zoom" to SceneOps.num(z)) else emptyList()
                }
                values.takeIf { it.isNotEmpty() }?.let(SceneOps::camera)
            } else {
                val o = d.objects.firstOrNull { it.index == e.index }
                val values = when {
                    o == null -> emptyList()
                    e.kind == DragKind.Move -> CanvasCommit.move(o, e.box, d.camera)
                    e.kind == DragKind.Rotate -> CanvasCommit.rotate(o, e.box)
                    e.kind == DragKind.Radius -> CanvasCommit.radius(o, e.radius)
                    else -> CanvasCommit.resize(o, e.start, e.box, d.camera)
                }
                if (o != null && values.isNotEmpty()) SceneOps.set(o.index, o.name, values) else null
            }
            if (op == null) {
                live(null)
                return
            }
            scope.launch {
                // The override stays until the re-read scene arrives, so nothing jumps back.
                if (e.index == null) state.edit(op) { Selection.Camera } else state.edit(op)
                live = null
            }
        }

        override fun locked(o: SceneObject, key: String) {
            state.notify(SceneMessage.Locked(key, o.locked[key]?.takeIf { it.reason == "code" }?.line ?: 0))
        }
    }

    val propertyActions = object : PropertyActions {
        override fun set(values: List<Pair<String, DataValue>>) {
            val o = state.selectedObject ?: return
            edit(SceneOps.set(o.index, o.name, values))
        }

        override fun rename() {
            state.selectedObject?.let { dialog = SceneDialog.Rename(it) }
        }

        override fun pickColor(current: SceneColor, key: String) {
            state.selectedObject?.let { dialog = SceneDialog.Color(it, current, key) }
        }

        override fun chooseMembers() {
            state.selectedObject?.let { dialog = SceneDialog.Members(it) }
        }

        override fun objectName(index: Int): String? = state.doc?.obj(index)?.name

        override fun pictureMenu(): List<String> = state.doc?.pictures.orEmpty()
        override fun importPicture() = startImport(forAdd = false)
        override fun openCode(line: Int) = openCode(line, state.scriptPath)
        override fun collisionFiles(): List<String> = state.doc?.collisions.orEmpty()

        override fun newCollision() {
            state.selectedObject?.let { dialog = SceneDialog.NewCollision(it) }
        }

        override fun editCollision(path: String) = nav.push(Route.CollisionEditor(projectId, path))
    }

    BackHandler(enabled = dialog == null) { nav.back() }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        // Both side panels only on really wide windows (the canvas keeps at least half the
        // width); elsewhere opening one closes the other.
        val bothPanels = maxWidth >= 1200.dp
        val showLayers = layersOpen ?: bothPanels
        val propsAllowed = bothPanels || !showLayers
        Scaffold(
            topBar = {
                SceneTopBar(
                    session = session,
                    state = state,
                    scene = scene,
                    showLayers = showLayers,
                    settings = settings,
                    onBack = { nav.back() },
                    onPickScene = { if (it != scene) nav.replaceTop(Route.SceneEditor(projectId, it)) },
                    onLayers = {
                        val open = !showLayers
                        layersOpen = open
                        if (open && !bothPanels) propsOpen = false
                    },
                    onSnap = { scope.launch { app.settings.setSceneSnap(!settings.sceneSnap) } },
                    onGrid = { scope.launch { app.settings.setSceneGrid(it) } },
                    onGridSize = { scope.launch { app.settings.setSceneGridSize(it) } },
                    onProblems = { dialog = SceneDialog.Problems },
                    onCode = { openCode(state.selectedObject?.line ?: 1) },
                    onRun = ::run,
                    landscape = doc?.takeIf { it.autoOrientation }?.landscape,
                    onTurn = {
                        state.showLandscape(!state.landscapePreview)
                        fitFrame()
                    },
                )
            },
            snackbarHost = { SnackbarHost(snackbar) },
            contentWindowInsets = WindowInsets(0),
        ) { padding ->
            Row(
                Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)),
            ) {
                AnimatedVisibility(visible = showLayers && doc != null, enter = expandHorizontally(), exit = shrinkHorizontally()) {
                    Row {
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, modifier = Modifier.width(280.dp).fillMaxHeight()) {
                            doc?.let { d ->
                                LayersPanel(
                                    doc = d,
                                    selection = state.selection,
                                    onSelect = { state.selection = it },
                                    onMove = { index, pos ->
                                        // The document as it is at the drop, never one captured
                                        // earlier: indexes stay while names move between them.
                                        val now = state.doc ?: return@LayersPanel
                                        Layers.orderOp(now.objects, index, pos)?.let { op -> edit(op) }
                                    },
                                    onToggleVisible = { o ->
                                        edit(SceneOps.set(o.index, o.name, listOf("visible" to DataValue.Bool(!(o.bool("visible") ?: true)))))
                                    },
                                    onHidden = { dialog = SceneDialog.Hidden },
                                )
                            }
                        }
                        VerticalDivider()
                    }
                }
                // ---- canvas ----
                // Clipped: the overlay (frame, handles) never draws over the side panels.
                BoxWithConstraints(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .clipToBounds()
                        .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                        .onSizeChanged { canvasSize = it },
                ) {
                    val compact = maxWidth < 420.dp
                    val dir = projectDir
                    if (dir != null && session.scenes.any { it.name == scene }) {
                        AndroidView(
                            factory = { ctx ->
                                ScenePreviewView(ctx, dir.absolutePath).also { v ->
                                    v.onFrameShown = { frameShown = true }
                                    preview = v
                                }
                            },
                            update = { v ->
                                v.sceneView = view
                                v.grid = previewGrid
                                v.requestRender()
                            },
                            onRelease = { v ->
                                if (state.preview === v) state.preview = null
                                if (preview === v) preview = null
                            },
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                    // Until the first frame, the surface would show black: cover it.
                    val cover by animateFloatAsState(if (frameShown) 0f else 1f, label = "cover")
                    if (cover > 0f) {
                        Box(Modifier.fillMaxSize().alpha(cover).background(MaterialTheme.colorScheme.surfaceContainerLowest))
                    }
                    when {
                        session.scenes.isNotEmpty() && session.scenes.none { it.name == scene } -> CanvasMessage(
                            stringResource(R.string.scene_no_scenes_title),
                            stringResource(R.string.scene_no_scenes_text),
                        )
                        doc == null -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                        doc.status == SceneStatus.Ok -> SceneCanvas(
                            doc = doc,
                            view = view,
                            selection = state.selection,
                            live = live,
                            options = CanvasOptions(settings.sceneGrid, settings.sceneSnap, settings.sceneGridSize),
                            actions = canvasActions,
                        )
                        doc.status == SceneStatus.NoScript -> CanvasMessage(
                            stringResource(R.string.scene_no_script_title),
                            stringResource(R.string.scene_no_script_text),
                        ) {
                            Button(onClick = { scope.launch { if (session.createSceneScript(scene)) state.reload() } }) {
                                Text(stringResource(R.string.scene_create_script))
                            }
                        }
                        doc.status == SceneStatus.ParseError -> CanvasMessage(
                            stringResource(R.string.scene_parse_error_title),
                            doc.error?.let { e ->
                                (listOf(stringResource(R.string.scene_parse_error_where, e.file, e.line, e.message)) + e.hints).joinToString("\n")
                            }.orEmpty(),
                            mono = true,
                        ) {
                            Button(onClick = { doc.error?.let { e -> session.jumpTo(e.file, e.line, e.col); nav.back() } }) {
                                Text(stringResource(R.string.scene_open_in_code))
                            }
                        }
                        else -> CanvasMessage(stringResource(R.string.scene_failed_title), doc.error?.message.orEmpty())
                    }
                    if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.TopCenter))
                    if (doc != null && doc.status == SceneStatus.Ok) {
                        if (!showLayers && (doc.hidden.isNotEmpty() || doc.mscn.isNotEmpty())) {
                            HiddenChip(doc, { dialog = SceneDialog.Hidden }, Modifier.align(Alignment.TopStart).padding(12.dp))
                        }
                        // The selection toolbar floats above the selection (below it when there
                        // is no room), so it never hides the object or its handles; hidden while
                        // dragging.
                        val sel = state.selectedObject
                        val clip = session.sceneClipboard
                        val camSel = state.selection == Selection.Camera && doc.camera.present
                        if ((sel != null || clip != null) && live == null) {
                            val selBox = sel?.box ?: doc.frame.takeIf { camSel }
                            val selRect = selBox?.let { b ->
                                val cw = canvasSize.width.toDouble()
                                val ch = canvasSize.height.toDouble()
                                val pts = if (b.circle) {
                                    listOf(Pt(b.x - b.w / 2, b.y + b.w / 2), Pt(b.x + b.w / 2, b.y - b.w / 2))
                                } else {
                                    Handles.corners.map { Handles.position(b, it) }
                                }.map { view.toScreen(cw, ch, it) }
                                ScreenRect(pts.minOf { it.x }, pts.minOf { it.y }, pts.maxOf { it.x }, pts.maxOf { it.y })
                            }
                            val dpx = density
                            Layout(
                                content = {
                                    SelectionToolbar(
                                        sel = sel,
                                        clip = clip,
                                        up = sel?.let { Layers.step(doc.objects, it.index, forward = true) },
                                        down = sel?.let { Layers.step(doc.objects, it.index, forward = false) },
                                        onCopy = { o ->
                                            session.sceneClipboard = CopiedObject.of(o)
                                            snack(copiedText.format(o.name))
                                        },
                                        onPaste = { c ->
                                            val at = viewCenter()
                                            edit(SceneOps.paste(c, at.x, at.y))
                                        },
                                        onDelete = { delete(it) },
                                        onOrder = { o, to -> edit(SceneOps.order(o.index, o.name, to)) },
                                        onCode = { openCode(it.line) },
                                    )
                                },
                                modifier = Modifier.fillMaxSize(),
                            ) { ms, c ->
                                val margin = 8 * dpx
                                val bar = ms[0].measure(c.copy(minWidth = 0, minHeight = 0, maxWidth = (c.maxWidth - 2 * margin.toInt()).coerceAtLeast(0)))
                                val rotates = sel?.canRotate == true
                                val (x, y) = ToolbarPlacement.place(
                                    canvasW = c.maxWidth.toDouble(),
                                    canvasH = c.maxHeight.toDouble(),
                                    barW = bar.width.toDouble(),
                                    barH = bar.height.toDouble(),
                                    sel = selRect,
                                    gapAbove = (if (rotates) 68.0 else 28.0) * dpx,
                                    gapBelow = (if (sel != null) 52.0 else 28.0) * dpx,
                                    margin = margin,
                                    bottomLimit = c.maxHeight - 92 * dpx,
                                )
                                layout(c.maxWidth, c.maxHeight) { bar.place(x.roundToInt(), y.roundToInt()) }
                            }
                        }
                        // Bottom: "+ Add" (start) and the zoom pill (end); on a narrow canvas the
                        // pill wraps under the button.
                        Column(
                            Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(12.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            FlowRow(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                                itemVerticalAlignment = Alignment.CenterVertically,
                            ) {
                                AddButton(
                                    doc = doc,
                                    compact = compact,
                                    onAdd = { kind, cls -> addObject(kind, cls) },
                                    onPicture = { dialog = SceneDialog.PickPicture(forAdd = true) },
                                    onCamera = {
                                        if (doc.camera.present) {
                                            snack(cameraExistsText)
                                        } else {
                                            val c = viewCenter()
                                            edit(SceneOps.camera(listOf("x" to SceneOps.num(c.x), "y" to SceneOps.num(c.y)))) { Selection.Camera }
                                        }
                                    },
                                )
                                ZoomButtons(
                                    zoom = view.zoom(density),
                                    onZoom = { f ->
                                        if (canvasSize.width > 0) {
                                            state.followFit = false
                                            state.view = view.zoomAround(
                                                canvasSize.width.toDouble(), canvasSize.height.toDouble(),
                                                canvasSize.width / 2.0, canvasSize.height / 2.0, f, density,
                                            )
                                        }
                                    },
                                    onFit = ::fitFrame,
                                )
                            }
                        }
                        // Collapsed properties: a tab on the right edge.
                        if (state.selection != null && !(propsOpen && propsAllowed)) {
                            FilledIconButton(
                                onClick = {
                                    propsOpen = true
                                    if (!bothPanels) layersOpen = false
                                },
                                modifier = Modifier.align(Alignment.TopEnd).padding(12.dp),
                            ) {
                                val label = stringResource(R.string.scene_props_show)
                                Icon(Icons.Filled.ArrowDropDown, label)
                            }
                        }
                    }
                }
                // ---- properties ----
                val selected = state.selectedObject
                val cameraSelected = state.selection == Selection.Camera && doc?.camera?.present == true
                AnimatedVisibility(
                    visible = propsOpen && propsAllowed && doc?.status == SceneStatus.Ok && (selected != null || cameraSelected),
                    enter = expandHorizontally(expandFrom = Alignment.Start),
                    exit = shrinkHorizontally(shrinkTowards = Alignment.Start),
                ) {
                    Row {
                        VerticalDivider()
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, modifier = Modifier.width(320.dp).fillMaxHeight()) {
                            Column(Modifier.imePadding()) {
                                Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        stringResource(R.string.scene_props),
                                        style = MaterialTheme.typography.titleMedium,
                                        modifier = Modifier.weight(1f),
                                    )
                                    TooltipIconButton(stringResource(R.string.scene_props_hide), onClick = { propsOpen = false }) {
                                        Icon(Icons.Filled.Close, null)
                                    }
                                }
                                HorizontalDivider()
                                when {
                                    selected != null -> PropertiesPanel(selected, propertyActions, Modifier.weight(1f))
                                    cameraSelected -> CameraPanel(
                                        camera = doc.camera,
                                        onSet = { edit(SceneOps.camera(it)) { Selection.Camera } },
                                        onDelete = { edit(SceneOps.cameraDelete()) { null } },
                                        onOpenCode = { openCode(it) },
                                        modifier = Modifier.weight(1f),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ---- dialogs -------------------------------------------------------------------------
    when (val d = dialog) {
        is SceneDialog.Color -> ColorDialog(
            initial = d.current,
            onApply = { c ->
                dialog = null
                edit(SceneOps.set(d.o.index, d.o.name, listOf(d.key to SceneOps.color(c))))
            },
            onDismiss = { dialog = null },
        )
        is SceneDialog.Members -> doc?.let { current ->
            val scroll = current.obj(d.o.index)?.takeIf { it.name == d.o.name } ?: d.o
            val choices = ScrollMembers.choices(current, scroll)
            ScrollMembersDialog(
                scroll = scroll.name,
                choices = choices,
                onApply = { chosen ->
                    dialog = null
                    val before = ScrollMembers.current(scroll)
                    val after = ScrollMembers.apply(before, choices, chosen)
                    if (after != before) edit(SceneOps.set(scroll.index, scroll.name, listOf("objects" to SceneOps.names(after))))
                },
                onDismiss = { dialog = null },
            )
        }
        is SceneDialog.PickPicture -> PicturePickerDialog(
            pictures = doc?.pictures.orEmpty(),
            onPick = { p ->
                dialog = null
                addObject(ObjKind.Picture, picture = p)
            },
            onImport = { startImport(d.forAdd) },
            onDismiss = { dialog = null },
        )
        is SceneDialog.Import -> ImportDialog(
            session = session,
            request = d.request,
            onImport = { folder, name, replace ->
                dialog = null
                scope.launch {
                    val path = session.importFile(d.request, folder, name, replace) ?: return@launch
                    preview?.reloadFiles()
                    if (d.forAdd) {
                        addObject(ObjKind.Picture, picture = path)
                    } else {
                        state.selectedObject?.let { o -> edit(SceneOps.set(o.index, o.name, listOf("picture" to DataValue.Str(path)))) }
                            ?: state.reload()
                    }
                }
            },
            onDismiss = { dialog = null },
        )
        is SceneDialog.Rename -> doc?.let { current ->
            RenameDialog(
                o = d.o,
                doc = current,
                onNext = { newName, group ->
                    scope.launch {
                        val check = state.renameCheck(d.o, newName, group)
                        dialog = if (check != null) SceneDialog.RenameConfirm(d.o, newName, group, check.changed, check.unchanged) else null
                    }
                },
                onDismiss = { dialog = null },
            )
        }
        is SceneDialog.RenameConfirm -> RenameConfirmDialog(
            oldName = d.o.name,
            newName = d.newName,
            changed = d.changed,
            unchanged = d.unchanged,
            onOpen = { p ->
                dialog = null
                openCode(p.line, p.file)
            },
            onConfirm = {
                dialog = null
                scope.launch {
                    // The other files that change are opened first, so their versions are known.
                    for (f in (d.changed.map { it.file }).distinct()) session.openFile(f, show = false)
                    state.edit(SceneOps.rename(d.o.index, d.o.name, d.newName, d.group, check = false))
                }
            },
            onDismiss = { dialog = null },
        )
        is SceneDialog.Delete -> SceneDeleteDialog(
            o = d.o,
            uses = d.uses,
            onOpen = { p ->
                dialog = null
                openCode(p.line, p.file)
            },
            onConfirm = {
                dialog = null
                deleteNow(d.o)
            },
            onDismiss = { dialog = null },
        )
        SceneDialog.Hidden -> doc?.let { current ->
            HiddenSheet(current, onOpen = { line ->
                dialog = null
                openCode(line)
            }, onDismiss = { dialog = null })
        }
        SceneDialog.Problems -> ProblemsSheet(
            result = session.check,
            onOpen = { diag ->
                dialog = null
                openCode(diag.line, diag.file)
            },
            onDismiss = { dialog = null },
        )
        is SceneDialog.NewCollision -> NewCollisionDialog(
            session = session,
            initialPicture = d.o.text("picture"),
            onReady = { p ->
                dialog = null
                // The new file is chosen for the object, then opened (back returns here).
                scope.launch {
                    state.edit(SceneOps.set(d.o.index, d.o.name, listOf("collision" to DataValue.Str(p))))
                    nav.push(Route.CollisionEditor(projectId, p))
                }
            },
            onDismiss = { dialog = null },
        )
        null -> Unit
    }
}

@Composable
private fun CanvasMessage(title: String, text: String, mono: Boolean = false, extra: @Composable () -> Unit = {}) {
    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh), modifier = Modifier.widthIn(max = 520.dp)) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(title, style = MaterialTheme.typography.titleLarge)
                if (text.isNotEmpty()) {
                    Text(text, style = MaterialTheme.typography.bodyMedium, fontFamily = if (mono) CodeFont else null, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                extra()
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SceneTopBar(
    session: WorkspaceSession,
    state: SceneEditorState,
    scene: String,
    showLayers: Boolean,
    settings: AppSettings,
    onBack: () -> Unit,
    onPickScene: (String) -> Unit,
    onLayers: () -> Unit,
    onSnap: () -> Unit,
    onGrid: (Boolean) -> Unit,
    onGridSize: (Int) -> Unit,
    onProblems: () -> Unit,
    onCode: () -> Unit,
    onRun: (Boolean) -> Unit,
    landscape: Boolean?,
    onTurn: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    TopAppBar(
        navigationIcon = {
            BackButton(onBack)
        },
        title = {
            var open by remember { mutableStateOf(false) }
            Box {
                val pick = stringResource(R.string.scene_pick)
                TextButton(onClick = { open = true }, modifier = Modifier.semantics { contentDescription = "$pick: $scene" }) {
                    Column {
                        Text(scene, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Icon(Icons.Filled.ArrowDropDown, null)
                }
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    for (s in session.scenes) {
                        DropdownMenuItem(
                            text = { Text(s.name) },
                            leadingIcon = if (s.main) ({ Icon(Icons.Filled.Star, stringResource(R.string.scene_main_mark)) }) else null,
                            trailingIcon = if (s.name == scene) ({ Icon(Icons.Filled.Check, null) }) else null,
                            onClick = {
                                open = false
                                onPickScene(s.name)
                            },
                        )
                    }
                }
            }
        },
        actions = {
            FilledTonalIconToggleButton(checked = showLayers, onCheckedChange = { onLayers() }) {
                Icon(painterResource(R.drawable.ic_layers), stringResource(R.string.scene_layers))
            }
            // An auto-orientation game: the frame in portrait or landscape (docs/m15.1.md §7).
            if (landscape != null) {
                TooltipIconButton(
                    stringResource(if (landscape) R.string.scene_preview_portrait else R.string.scene_preview_landscape),
                    onClick = onTurn,
                ) { Icon(icon(if (landscape) R.drawable.ic_landscape else R.drawable.ic_portrait), null) }
            }
            val tick = state.undoTick
            TooltipIconButton(stringResource(R.string.workspace_undo), onClick = { scope.launch { state.undo() } }, enabled = tick >= 0 && state.undo.canUndo && !state.busy) {
                Icon(icon(R.drawable.ic_undo), null)
            }
            TooltipIconButton(stringResource(R.string.workspace_redo), onClick = { scope.launch { state.redo() } }, enabled = tick >= 0 && state.undo.canRedo && !state.busy) {
                Icon(icon(R.drawable.ic_redo), null)
            }
            FilledTonalIconToggleButton(checked = settings.sceneSnap, onCheckedChange = { onSnap() }) {
                Icon(painterResource(R.drawable.ic_snap), stringResource(R.string.scene_snap))
            }
            Box {
                var gridMenu by remember { mutableStateOf(false) }
                TooltipIconButton(stringResource(R.string.scene_grid), onClick = { gridMenu = true }) {
                    Icon(icon(R.drawable.ic_grid), null)
                }
                DropdownMenu(expanded = gridMenu, onDismissRequest = { gridMenu = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.scene_grid_show)) },
                        trailingIcon = { if (settings.sceneGrid) Icon(Icons.Filled.Check, null) },
                        onClick = { onGrid(!settings.sceneGrid) },
                    )
                    HorizontalDivider()
                    for (g in AppSettings.GRID_SIZES) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.scene_grid_size, g)) },
                            trailingIcon = { if (settings.sceneGridSize == g) Icon(Icons.Filled.Check, null) },
                            onClick = {
                                gridMenu = false
                                onGridSize(g)
                            },
                        )
                    }
                }
            }
            val errors = session.check.errors
            TextButton(onClick = onProblems) {
                if (errors > 0) {
                    Icon(icon(R.drawable.ic_marker_error), null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                    Spacer(Modifier.width(4.dp))
                    Text(stringResource(R.string.scene_errors, errors), maxLines = 1)
                } else {
                    Text(stringResource(R.string.scene_no_errors), maxLines = 1)
                }
            }
            TooltipIconButton(stringResource(R.string.scene_code), onClick = onCode) { Icon(icon(R.drawable.ic_code), null) }
            TooltipIconButton(
                stringResource(R.string.workspace_save),
                onClick = { scope.launch { session.save() } },
                enabled = session.dirty && !session.saving,
            ) { Icon(icon(R.drawable.ic_save), null) }
            RunButton(onRun = onRun, modifier = Modifier.padding(start = 4.dp, end = 8.dp))
        },
    )
}

/** "+ Add" (§8): an extended FAB with the list of things to add. */
@Composable
private fun AddButton(
    doc: SceneDoc,
    compact: Boolean,
    onAdd: (ObjKind, String?) -> Unit,
    onPicture: () -> Unit,
    onCamera: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        // A narrow canvas gets the icon-only button (same action, labelled for TalkBack).
        if (compact) {
            val label = stringResource(R.string.scene_add)
            FloatingActionButton(onClick = { open = true }, modifier = Modifier.semantics { contentDescription = label }) {
                Icon(Icons.Filled.Add, null)
            }
        } else {
            ExtendedFloatingActionButton(
                onClick = { open = true },
                icon = { Icon(Icons.Filled.Add, null) },
                text = { Text(stringResource(R.string.scene_add)) },
            )
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            @Composable
            fun item(label: Int, iconRes: Int, enabled: Boolean = true, supporting: String? = null, action: () -> Unit) {
                DropdownMenuItem(
                    text = {
                        Column {
                            Text(stringResource(label))
                            supporting?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    },
                    leadingIcon = { Icon(painterResource(iconRes), null) },
                    enabled = enabled,
                    onClick = {
                        open = false
                        action()
                    },
                )
            }
            item(R.string.scene_add_square, R.drawable.ic_square) { onAdd(ObjKind.Square, null) }
            item(R.string.scene_add_circle, R.drawable.ic_circle) { onAdd(ObjKind.Circle, null) }
            item(R.string.scene_add_text, R.drawable.ic_text) { onAdd(ObjKind.Text, null) }
            item(R.string.scene_add_picture, R.drawable.ic_image) { onPicture() }
            item(
                R.string.scene_add_camera,
                R.drawable.ic_camera,
                enabled = !doc.camera.present,
                supporting = if (doc.camera.present) stringResource(R.string.scene_add_camera_exists) else null,
            ) { onCamera() }
            item(R.string.scene_add_scroll, R.drawable.ic_scroll) { onAdd(ObjKind.Scroll, null) }
            item(R.string.scene_add_joystick, R.drawable.ic_joystick) { onAdd(ObjKind.Joystick, null) }
            HorizontalDivider()
            Text(
                stringResource(R.string.scene_add_classes),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            if (doc.classes.isEmpty()) {
                DropdownMenuItem(text = { Text(stringResource(R.string.scene_no_classes)) }, onClick = {}, enabled = false)
            }
            for (c in doc.classes) {
                DropdownMenuItem(
                    text = { Text(c.name) },
                    leadingIcon = { Icon(painterResource(R.drawable.ic_class), null) },
                    onClick = {
                        open = false
                        onAdd(ObjKind.Class, c.name)
                    },
                )
            }
        }
    }
}

/** Zoom out, the zoom (tap: fit the frame), zoom in (§6.3). */
@Composable
private fun ZoomButtons(zoom: Double, onZoom: (Double) -> Unit, onFit: () -> Unit) {
    Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.surfaceContainerHigh, tonalElevation = 2.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TooltipIconButton(stringResource(R.string.scene_zoom_out), onClick = { onZoom(1 / 1.25) }) { Icon(icon(R.drawable.ic_remove), null) }
            val percent = round(zoom * 100).toInt()
            val fit = stringResource(R.string.scene_zoom_fit, percent)
            TextButton(onClick = onFit, modifier = Modifier.semantics { contentDescription = fit }) {
                Text(stringResource(R.string.scene_zoom_label, percent))
            }
            TooltipIconButton(stringResource(R.string.scene_zoom_in), onClick = { onZoom(1.25) }) { Icon(Icons.Filled.Add, null) }
        }
    }
}

/**
 * The compact selection toolbar (§8): Copy, Paste, Delete, and a menu with the draw order
 * and "Open in code". One 48 dp row of small icon buttons.
 */
@Composable
private fun SelectionToolbar(
    sel: SceneObject?,
    clip: CopiedObject?,
    up: Int?,
    down: Int?,
    onCopy: (SceneObject) -> Unit,
    onPaste: (CopiedObject) -> Unit,
    onDelete: (SceneObject) -> Unit,
    onOrder: (SceneObject, Int) -> Unit,
    onCode: (SceneObject) -> Unit,
) {
    Surface(
        shape = MaterialTheme.shapes.extraLarge,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 3.dp,
        tonalElevation = 3.dp,
    ) {
        Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (sel != null) {
                TooltipIconButton(stringResource(R.string.scene_copy), onClick = { onCopy(sel) }) {
                    Icon(icon(R.drawable.ic_copy), null, Modifier.size(20.dp))
                }
            }
            if (clip != null) {
                TooltipIconButton(stringResource(R.string.scene_paste), onClick = { onPaste(clip) }) {
                    Icon(icon(R.drawable.ic_paste), null, Modifier.size(20.dp))
                }
            }
            if (sel != null) {
                TooltipIconButton(stringResource(R.string.scene_delete), onClick = { onDelete(sel) }) {
                    Icon(Icons.Filled.Delete, null, Modifier.size(20.dp))
                }
                Box {
                    var menu by remember { mutableStateOf(false) }
                    TooltipIconButton(stringResource(R.string.scene_more), onClick = { menu = true }) {
                        Icon(Icons.Filled.MoreVert, null, Modifier.size(20.dp))
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.scene_forward)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_bring_forward), null) },
                            enabled = up != null,
                            onClick = {
                                menu = false
                                up?.let { onOrder(sel, it) }
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.scene_backward)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_send_backward), null) },
                            enabled = down != null,
                            onClick = {
                                menu = false
                                down?.let { onOrder(sel, it) }
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.scene_open_in_code)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_code), null) },
                            onClick = {
                                menu = false
                                onCode(sel)
                            },
                        )
                    }
                }
            }
        }
    }
}
