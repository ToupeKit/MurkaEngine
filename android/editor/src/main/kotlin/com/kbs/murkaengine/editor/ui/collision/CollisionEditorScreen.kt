package com.kbs.murkaengine.editor.ui.collision

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.VerticalDivider
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.collision.CollisionEditorState
import com.kbs.murkaengine.editor.collision.CollisionFiles
import com.kbs.murkaengine.editor.collision.CollisionMessage
import com.kbs.murkaengine.editor.collision.CollisionSelection
import com.kbs.murkaengine.editor.collision.McolEdit
import com.kbs.murkaengine.editor.collision.McolModel
import com.kbs.murkaengine.editor.collision.McolNumbers
import com.kbs.murkaengine.editor.collision.McolShape
import com.kbs.murkaengine.editor.collision.McolShapes
import com.kbs.murkaengine.editor.collision.McolSnap
import com.kbs.murkaengine.editor.collision.McolTrace
import com.kbs.murkaengine.editor.collision.PolygonDraft
import com.kbs.murkaengine.editor.collision.ShapeKind
import com.kbs.murkaengine.editor.scene.Box
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.scene.ScreenRect
import com.kbs.murkaengine.editor.scene.Snap
import com.kbs.murkaengine.editor.scene.ToolbarPlacement
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.BackButton
import com.kbs.murkaengine.editor.ui.components.RunButton
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.scene.LandscapeLock
import com.kbs.murkaengine.editor.ui.scene.PicturePickerDialog
import com.kbs.murkaengine.editor.ui.workspace.ImportDialog
import com.kbs.murkaengine.editor.ui.workspace.messageText
import com.kbs.murkaengine.editor.workspace.UiMessage
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import kotlin.math.round
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** Dialogs and sheets of the collision editor (one at a time). */
private sealed interface CollisionDialog {
    data object NewFile : CollisionDialog
    data object Problems : CollisionDialog
    data object Numbers : CollisionDialog
    data object Auto : CollisionDialog
    data object ChoosePicture : CollisionDialog
    data class Import(val request: WorkspaceSession.ImportRequest) : CollisionDialog
}

/**
 * The collision editor (docs/collision-editor.md §5): a `.mcol` file over its picture. Every
 * change is a new model written through [CollisionEditorState] (one undo step each).
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
/** Room kept free by the floating selection toolbar (top) and the Add row / info card / zoom pill (bottom). */
private const val FIT_TOP_DP = 56.0
private const val FIT_BOTTOM_DP = 64.0

@Composable
fun CollisionEditorScreen(app: EditorApplication, nav: Navigator, projectId: String, path: String) {
    val session = remember(projectId) { app.session(projectId) }
    val state = remember(session, path) { session.collisionEditors.getOrPut(path) { CollisionEditorState(session, path) } }
    val context = LocalContext.current
    val density = LocalDensity.current.density.toDouble()
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var dialog by remember { mutableStateOf<CollisionDialog?>(null) }
    var canvasSize by remember { mutableStateOf(IntSize.Zero) }
    var live by remember { mutableStateOf<Pair<McolModel, CollisionSelection?>?>(null) }
    var draft by remember { mutableStateOf<PolygonDraft?>(null) }
    var preview by remember { mutableStateOf<List<List<Pt>>?>(null) }
    var files by remember { mutableStateOf<List<String>>(emptyList()) }
    var pictureTick by remember { mutableIntStateOf(0) }
    var pendingSession by remember { mutableStateOf<UiMessage?>(null) }
    var pending by remember { mutableStateOf<CollisionMessage?>(null) }

    LandscapeLock()
    LaunchedEffect(path) { session.lastCollision = path }
    LaunchedEffect(session, state) {
        snapshotFlow { session.loading }.collectLatest { loading ->
            if (!loading) {
                if (!state.loaded || state.outdated()) state.reload()
                files = session.listProjectFiles(setOf("mcol"))
            }
        }
    }
    LaunchedEffect(state) {
        snapshotFlow { session.editCount }.collectLatest {
            delay(300)
            state.reloadIfOutdated()
        }
    }
    LaunchedEffect(session) { session.messages.collect { pendingSession = it } }
    LaunchedEffect(state) { state.messages.collect { pending = it } }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        session.filesChanged()
        pictureTick++
        scope.launch { if (state.loaded) state.reload() }
    }
    DisposableEffect(state) { onDispose { state.releaseTrace() } }

    // ---- messages ----------------------------------------------------------------------
    pendingSession?.let { m ->
        val text = messageText(m)
        LaunchedEffect(m) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
            pendingSession = null
        }
    }
    pending?.let { m ->
        val text = when (m) {
            is CollisionMessage.Engine -> (listOf(m.text) + m.hints).joinToString("\n")
            CollisionMessage.Stale -> stringResource(R.string.collision_stale)
            CollisionMessage.UndoReset -> stringResource(R.string.collision_undo_reset)
            CollisionMessage.CommentsDropped -> stringResource(R.string.collision_comments_dropped)
        }
        LaunchedEffect(m) {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text, duration = if (m is CollisionMessage.Engine) SnackbarDuration.Long else SnackbarDuration.Short)
            pending = null
        }
    }
    val minPointsText = stringResource(R.string.collision_min_points)
    fun snack(text: String) {
        scope.launch {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
        }
    }

    val model = state.model
    val picture by produceState<ImageBitmap?>(null, model?.picture, state.pictureFound, pictureTick) {
        val p = model?.picture
        value = if (p != null && state.pictureFound) PictureDecode.load(session, p, 4096) else null
    }
    val view = state.view ?: SceneView(0.0, 0.0, density)

    fun fit() {
        val m = state.model ?: return
        state.followFit = true
        if (canvasSize.width > 0) {
            state.view = SceneView.fit(
                canvasSize.width.toDouble(), canvasSize.height.toDouble(), Box(0.0, 0.0, m.width, m.height), 8 * density, density,
                COLLISION_ZOOM_MIN, COLLISION_ZOOM_MAX,
                top = FIT_TOP_DP * density, bottom = FIT_BOTTOM_DP * density,
            )
        }
    }
    LaunchedEffect(model?.width, model?.height, canvasSize) {
        if (model != null && canvasSize.width > 0 && (state.view == null || state.followFit)) fit()
    }

    fun commit(next: McolModel, sel: CollisionSelection?) {
        scope.launch {
            state.commit(next, sel)
            live = null
        }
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

    fun openAsText() {
        scope.launch {
            session.openFile(path)
            nav.backToWorkspace()
        }
    }

    fun viewCenter(): Pt {
        val v = state.view ?: return Pt(0.0, 0.0)
        return Pt(v.cx, v.cy)
    }

    fun finishDraft() {
        val d = draft ?: return
        val m = state.model ?: return
        if (!d.canFinish) return
        draft = null
        commit(m.copy(shapes = m.shapes + d.shape()), CollisionSelection(m.shapes.size))
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) scope.launch { session.prepareImport(uri)?.let { dialog = CollisionDialog.Import(it) } }
    }

    val canvasActions = object : CollisionCanvasActions {
        override fun view(v: SceneView) {
            state.followFit = false
            state.view = v
        }

        override fun select(s: CollisionSelection?) {
            state.selection = s
        }

        override fun live(m: McolModel?, sel: CollisionSelection?) {
            live = m?.let { it to sel }
            if (m != null) state.selection = sel
        }

        override fun commit(m: McolModel, sel: CollisionSelection?) = commit(m, sel)

        override fun draftTap(p: Pt, onFirst: Boolean) {
            val d = draft ?: return
            val (next, closed) = d.tap(p, onFirst)
            draft = next
            if (closed) finishDraft()
        }
    }

    BackHandler(enabled = draft != null) { draft = null }

    Scaffold(
        topBar = {
            CollisionTopBar(
                session = session,
                state = state,
                path = path,
                files = files,
                drawing = draft != null,
                onBack = { nav.back() },
                onPick = { if (it != path) nav.replaceTop(Route.CollisionEditor(projectId, it)) },
                onNew = { dialog = CollisionDialog.NewFile },
                onUndo = {
                    val d = draft
                    if (d != null) draft = d.undo() else scope.launch { state.undo() }
                },
                onRedo = { scope.launch { state.redo() } },
                onProblems = { dialog = CollisionDialog.Problems },
                onText = ::openAsText,
                onRun = ::run,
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
        BoxWithConstraints(
            Modifier
                .weight(1f)
                .fillMaxHeight()
                .clipToBounds()
                .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                .onSizeChanged { canvasSize = it },
        ) {
            val compact = maxWidth < 420.dp
            val err = state.parseError
            when {
                !state.loaded -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                err != null -> ParseErrorCard(err.line, err.message, err.hints, ::openAsText)
                model != null -> {
                    val shown = live?.first ?: model
                    val sel = if (live != null) live?.second else state.selection
                    CollisionCanvas(
                        c = CollisionCanvasModel(
                            model = shown,
                            selection = sel,
                            analysis = if (live != null) state.analysis.copy(pieces = emptyList(), problems = emptyList()) else state.analysis,
                            picture = picture,
                            showGrid = state.showGrid,
                            gridSize = state.gridSize,
                            grid = state.grid,
                            showPieces = state.showPieces,
                            draft = draft,
                            preview = preview,
                        ),
                        view = view,
                        actions = canvasActions,
                    )
                    // Banners: picture missing, picture size changed.
                    Column(Modifier.align(Alignment.TopCenter).padding(12.dp).widthIn(max = 560.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val pic = model.picture
                        val ps = state.pictureSize
                        if (pic != null && !state.pictureFound) {
                            Banner(stringResource(R.string.collision_picture_missing, pic), error = true) {
                                TextButton(onClick = { dialog = CollisionDialog.ChoosePicture }) { Text(stringResource(R.string.collision_choose_picture)) }
                            }
                        } else if (pic != null && ps != null && (ps.first.toDouble() != model.width || ps.second.toDouble() != model.height) && state.keptPictureSize != ps) {
                            Banner(
                                stringResource(
                                    R.string.collision_picture_resized, ps.first, ps.second,
                                    McolNumbers.format(model.width), McolNumbers.format(model.height),
                                ),
                                error = false,
                            ) {
                                TextButton(onClick = { state.keptPictureSize = ps }) { Text(stringResource(R.string.collision_keep)) }
                                TextButton(onClick = {
                                    commit(McolEdit.scaleTo(model, ps.first.toDouble(), ps.second.toDouble()), state.selection)
                                }) { Text(stringResource(R.string.collision_scale_shapes)) }
                            }
                        }
                        draft?.let { DraftBar(it, onDone = ::finishDraft, onCancel = { draft = null }) }
                    }
                    if (state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.TopCenter))

                    // The selection toolbar above the selected shape (hidden while dragging).
                    val selShape = state.selection?.let { model.shapes.getOrNull(it.shape) }
                    if (selShape != null && live == null && draft == null) {
                        val cw = canvasSize.width.toDouble()
                        val ch = canvasSize.height.toDouble()
                        val b = McolShapes.bounds(selShape)
                        val a = view.toScreen(cw, ch, Pt(b[0], b[3]))
                        val z = view.toScreen(cw, ch, Pt(b[2], b[1]))
                        val rect = ScreenRect(a.x, a.y, z.x, z.y)
                        val dpx = density
                        Layout(
                            content = {
                                SelectionToolbar(
                                    shape = selShape,
                                    point = state.selection?.point,
                                    onDuplicate = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        commit(McolEdit.duplicate(model, s.shape, state.grid ?: 8.0), CollisionSelection(model.shapes.size))
                                    },
                                    onDelete = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        commit(McolEdit.delete(model, s.shape), null)
                                    },
                                    onDeletePoint = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        val k = s.point ?: return@SelectionToolbar
                                        val next = McolEdit.deletePoint(model, s.shape, k)
                                        if (next == null) snack(minPointsText) else commit(next, CollisionSelection(s.shape))
                                    },
                                    onToPolygon = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        commit(McolEdit.toPolygon(model, s.shape), CollisionSelection(s.shape))
                                    },
                                    onFront = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        commit(McolEdit.toFront(model, s.shape), CollisionSelection(model.shapes.size - 1))
                                    },
                                    onBack = {
                                        val s = state.selection ?: return@SelectionToolbar
                                        commit(McolEdit.toBack(model, s.shape), CollisionSelection(0))
                                    },
                                )
                            },
                            modifier = Modifier.fillMaxSize(),
                        ) { ms, c ->
                            val margin = 8 * dpx
                            val bar = ms[0].measure(c.copy(minWidth = 0, minHeight = 0))
                            val (x, y) = ToolbarPlacement.place(
                                canvasW = c.maxWidth.toDouble(),
                                canvasH = c.maxHeight.toDouble(),
                                barW = bar.width.toDouble(),
                                barH = bar.height.toDouble(),
                                sel = rect,
                                gapAbove = (if (selShape.boxed) 68.0 else 28.0) * dpx,
                                gapBelow = 28.0 * dpx,
                                margin = margin,
                                bottomLimit = c.maxHeight - 92 * dpx,
                            )
                            layout(c.maxWidth, c.maxHeight) { bar.place(x.roundToInt(), y.roundToInt()) }
                        }
                    }

                    // Bottom: "+ Add" (start), the info bar and the zoom pill (end).
                    FlowRow(
                        Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(12.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                        itemVerticalAlignment = Alignment.CenterVertically,
                    ) {
                        // Add and the info card sit at the start (the fitted shape is centered, so its
                        // handles stay clear); the zoom pill is at the end.
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            AddButton(
                                compact = compact,
                                canAuto = model.picture != null && state.pictureFound,
                                onPolygon = {
                                    state.selection = null
                                    draft = PolygonDraft()
                                },
                                onShape = { kind ->
                                    val s = McolEdit.newShape(kind, viewCenter(), model.width, model.height, state.grid)
                                    commit(model.copy(shapes = model.shapes + s), CollisionSelection(model.shapes.size))
                                },
                                onAuto = { dialog = CollisionDialog.Auto },
                            )
                            val selection = (if (live != null) live?.second else state.selection)
                            val infoModel = live?.first ?: model
                            selection?.let { s ->
                                infoModel.shapes.getOrNull(s.shape)?.let { shape ->
                                    InfoBar(shape, s.point, onClick = { if (live == null) dialog = CollisionDialog.Numbers })
                                }
                            }
                        }
                        Row {
                            ZoomPill(
                                zoom = view.zoom(density),
                                onZoom = { f ->
                                    if (canvasSize.width > 0) {
                                        state.followFit = false
                                        state.view = view.zoomAround(
                                            canvasSize.width.toDouble(), canvasSize.height.toDouble(),
                                            canvasSize.width / 2.0, canvasSize.height / 2.0, f, density,
                                            COLLISION_ZOOM_MIN, COLLISION_ZOOM_MAX,
                                        )
                                    }
                                },
                                onFit = ::fit,
                            )
                        }
                    }
                }
            }
        }
        if (dialog == CollisionDialog.Auto && model != null) {
            VerticalDivider()
            AutoPanel(
                state = state,
                onPreview = { preview = it },
                onApply = { outlines, replace ->
                    dialog = null
                    preview = null
                    val m = state.model ?: return@AutoPanel
                    commit(McolEdit.applyTrace(m, outlines.outlines, outlines.width, outlines.height, replace), null)
                },
                onDismiss = {
                    dialog = null
                    preview = null
                },
            )
        }
        }
    }

    // ---- dialogs -------------------------------------------------------------------------
    when (val d = dialog) {
        CollisionDialog.NewFile -> NewCollisionDialog(
            session = session,
            initialPicture = null,
            onReady = { p ->
                dialog = null
                if (p != path) nav.replaceTop(Route.CollisionEditor(projectId, p))
            },
            onDismiss = { dialog = null },
        )
        CollisionDialog.Problems -> ProblemsSheet(
            state = state,
            onPick = { shape, point ->
                dialog = null
                state.selection = if (shape >= 0) CollisionSelection(shape, point) else null
            },
            onDismiss = { dialog = null },
        )
        CollisionDialog.Numbers -> {
            val m = model
            val s = state.selection
            val shape = s?.let { m?.shapes?.getOrNull(it.shape) }
            if (m == null || s == null || shape == null) {
                dialog = null
            } else {
                NumbersDialog(shape, s.point, onApply = { next ->
                    dialog = null
                    commit(McolEdit.setShape(m, s.shape, next), s)
                }, onDismiss = { dialog = null })
            }
        }
        CollisionDialog.Auto -> Unit // the side panel of the screen
        CollisionDialog.ChoosePicture -> {
            val pictures by produceState<List<String>>(emptyList(), session) { value = session.listProjectFiles(PICTURE_EXTENSIONS) }
            PicturePickerDialog(
                pictures = pictures,
                onPick = { p ->
                    dialog = null
                    state.model?.let { m -> commit(m.copy(picture = p), state.selection) }
                },
                onImport = {
                    dialog = null
                    importLauncher.launch(arrayOf("image/*"))
                },
                onDismiss = { dialog = null },
            )
        }
        is CollisionDialog.Import -> ImportDialog(
            session = session,
            request = d.request,
            onImport = { folder, name, replace ->
                dialog = null
                scope.launch {
                    val p = session.importFile(d.request, folder, name, replace) ?: return@launch
                    state.model?.let { m -> commit(m.copy(picture = p), state.selection) }
                    pictureTick++
                }
            },
            onDismiss = { dialog = null },
        )
        null -> Unit
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CollisionTopBar(
    session: WorkspaceSession,
    state: CollisionEditorState,
    path: String,
    files: List<String>,
    drawing: Boolean,
    onBack: () -> Unit,
    onPick: (String) -> Unit,
    onNew: () -> Unit,
    onUndo: () -> Unit,
    onRedo: () -> Unit,
    onProblems: () -> Unit,
    onText: () -> Unit,
    onRun: (Boolean) -> Unit,
) {
    val scope = rememberCoroutineScope()
    TopAppBar(
        navigationIcon = { BackButton(onBack) },
        title = {
            var open by remember { mutableStateOf(false) }
            Box {
                val pick = stringResource(R.string.collision_pick_file)
                val name = CollisionFiles.displayName(path)
                TextButton(onClick = { open = true }, modifier = Modifier.semantics { contentDescription = "$pick: $path" }) {
                    Text(name, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Icon(Icons.Filled.ArrowDropDown, null)
                }
                DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.collision_new)) },
                        leadingIcon = { Icon(icon(R.drawable.ic_new_file), null) },
                        onClick = {
                            open = false
                            onNew()
                        },
                    )
                    if (files.isNotEmpty()) HorizontalDivider()
                    for (f in files) {
                        DropdownMenuItem(
                            text = { Text(f) },
                            trailingIcon = if (f == path) ({ Icon(Icons.Filled.Check, null) }) else null,
                            onClick = {
                                open = false
                                onPick(f)
                            },
                        )
                    }
                }
            }
        },
        actions = {
            val tick = state.undoTick
            TooltipIconButton(
                stringResource(if (drawing) R.string.collision_draw_undo else R.string.workspace_undo),
                onClick = onUndo,
                enabled = tick >= 0 && !state.busy && (drawing || state.undo.canUndo),
            ) { Icon(icon(R.drawable.ic_undo), null) }
            TooltipIconButton(
                stringResource(R.string.workspace_redo),
                onClick = onRedo,
                enabled = tick >= 0 && !drawing && state.undo.canRedo && !state.busy,
            ) { Icon(icon(R.drawable.ic_redo), null) }
            FilledTonalIconToggleButton(checked = state.snap, onCheckedChange = { state.snap = it }) {
                Icon(icon(R.drawable.ic_snap), stringResource(R.string.collision_snap))
            }
            Box {
                var gridMenu by remember { mutableStateOf(false) }
                TooltipIconButton(stringResource(R.string.collision_grid), onClick = { gridMenu = true }) { Icon(icon(R.drawable.ic_grid), null) }
                DropdownMenu(expanded = gridMenu, onDismissRequest = { gridMenu = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.collision_grid_show)) },
                        trailingIcon = { if (state.showGrid) Icon(Icons.Filled.Check, null) },
                        onClick = { state.showGrid = !state.showGrid },
                    )
                    HorizontalDivider()
                    for (g in CollisionEditorState.GRID_SIZES) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.collision_grid_size, g)) },
                            trailingIcon = { if (state.gridSize == g) Icon(Icons.Filled.Check, null) },
                            onClick = {
                                gridMenu = false
                                state.gridSize = g
                            },
                        )
                    }
                }
            }
            FilledTonalIconToggleButton(checked = state.showPieces, onCheckedChange = { state.showPieces = it }) {
                Icon(icon(R.drawable.ic_layers), stringResource(R.string.collision_pieces))
            }
            if (state.showPieces) {
                Text(
                    pluralStringResource(R.plurals.collision_pieces_count, state.analysis.pieceCount, state.analysis.pieceCount),
                    style = MaterialTheme.typography.labelLarge,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
            }
            val problems = state.analysis.problems.size
            TextButton(onClick = onProblems) {
                if (problems > 0) {
                    Icon(icon(R.drawable.ic_marker_error), null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                    Spacer(Modifier.width(4.dp))
                    Text(stringResource(R.string.collision_problems, problems), maxLines = 1)
                } else {
                    Text(stringResource(R.string.collision_no_problems), maxLines = 1)
                }
            }
            TooltipIconButton(stringResource(R.string.collision_text), onClick = onText) { Icon(icon(R.drawable.ic_code), null) }
            TooltipIconButton(
                stringResource(R.string.workspace_save),
                onClick = { scope.launch { session.save() } },
                enabled = session.dirty && !session.saving,
            ) { Icon(icon(R.drawable.ic_save), null) }
            RunButton(onRun = onRun, modifier = Modifier.padding(start = 4.dp, end = 8.dp))
        },
    )
}

@Composable
private fun Banner(text: String, error: Boolean, actions: @Composable () -> Unit) {
    Surface(
        color = if (error) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.secondaryContainer,
        contentColor = if (error) MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.onSecondaryContainer,
        shape = MaterialTheme.shapes.large,
        shadowElevation = 2.dp,
    ) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f, fill = false))
            Spacer(Modifier.width(8.dp))
            actions()
        }
    }
}

@Composable
private fun DraftBar(draft: PolygonDraft, onDone: () -> Unit, onCancel: () -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.tertiaryContainer,
        contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
        shape = MaterialTheme.shapes.extraLarge,
        shadowElevation = 3.dp,
    ) {
        Row(Modifier.padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.collision_draw_hint), style = MaterialTheme.typography.bodyMedium)
            Spacer(Modifier.width(8.dp))
            TextButton(onClick = onDone, enabled = draft.canFinish) { Text(stringResource(R.string.collision_draw_done)) }
            TextButton(onClick = onCancel) { Text(stringResource(R.string.collision_draw_cancel)) }
        }
    }
}

@Composable
private fun ParseErrorCard(line: Int, message: String, hints: List<String>, onOpenText: () -> Unit) {
    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh), modifier = Modifier.widthIn(max = 520.dp)) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.collision_parse_error_title), style = MaterialTheme.typography.titleLarge)
                Text(
                    (listOf(stringResource(R.string.collision_parse_error_where, line, message)) + hints).joinToString("\n"),
                    style = MaterialTheme.typography.bodyMedium,
                    fontFamily = FontFamily(android.graphics.Typeface.MONOSPACE),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Button(onClick = onOpenText) { Text(stringResource(R.string.collision_open_as_text)) }
            }
        }
    }
}

/** "+ Add" (§5.2): Polygon, Rectangle, Circle, Capsule, Auto…. */
@Composable
private fun AddButton(compact: Boolean, canAuto: Boolean, onPolygon: () -> Unit, onShape: (ShapeKind) -> Unit, onAuto: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        if (compact) {
            val label = stringResource(R.string.collision_add)
            FloatingActionButton(onClick = { open = true }, modifier = Modifier.semantics { contentDescription = label }) {
                Icon(Icons.Filled.Add, null)
            }
        } else {
            ExtendedFloatingActionButton(
                onClick = { open = true },
                icon = { Icon(Icons.Filled.Add, null) },
                text = { Text(stringResource(R.string.collision_add)) },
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
                    leadingIcon = { Icon(icon(iconRes), null) },
                    enabled = enabled,
                    onClick = {
                        open = false
                        action()
                    },
                )
            }
            item(R.string.collision_add_polygon, R.drawable.ic_shapes) { onPolygon() }
            item(R.string.collision_add_rect, R.drawable.ic_square) { onShape(ShapeKind.Rect) }
            item(R.string.collision_add_circle, R.drawable.ic_circle) { onShape(ShapeKind.Circle) }
            item(R.string.collision_add_capsule, R.drawable.ic_circle) { onShape(ShapeKind.Capsule) }
            HorizontalDivider()
            item(
                R.string.collision_add_auto,
                R.drawable.ic_sparkle,
                enabled = canAuto,
                supporting = if (canAuto) null else stringResource(R.string.collision_auto_no_picture),
            ) { onAuto() }
        }
    }
}

@Composable
private fun ZoomPill(zoom: Double, onZoom: (Double) -> Unit, onFit: () -> Unit) {
    Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.surfaceContainerHigh, tonalElevation = 2.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TooltipIconButton(stringResource(R.string.scene_zoom_out), onClick = { onZoom(1 / 1.5) }) { Icon(icon(R.drawable.ic_remove), null) }
            val percent = round(zoom * 100).toInt()
            val fit = stringResource(R.string.collision_zoom_fit, percent)
            TextButton(onClick = onFit, modifier = Modifier.semantics { contentDescription = fit }) {
                Text(stringResource(R.string.scene_zoom_label, percent))
            }
            TooltipIconButton(stringResource(R.string.scene_zoom_in), onClick = { onZoom(1.5) }) { Icon(Icons.Filled.Add, null) }
        }
    }
}

/** The compact selection toolbar (§5.2). */
@Composable
private fun SelectionToolbar(
    shape: McolShape,
    point: Int?,
    onDuplicate: () -> Unit,
    onDelete: () -> Unit,
    onDeletePoint: () -> Unit,
    onToPolygon: () -> Unit,
    onFront: () -> Unit,
    onBack: () -> Unit,
) {
    Surface(
        shape = MaterialTheme.shapes.extraLarge,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 3.dp,
        tonalElevation = 3.dp,
    ) {
        Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            TooltipIconButton(stringResource(R.string.collision_duplicate), onClick = onDuplicate) {
                Icon(icon(R.drawable.ic_copy), null, Modifier.size(20.dp))
            }
            TooltipIconButton(stringResource(R.string.collision_delete), onClick = onDelete) {
                Icon(Icons.Filled.Delete, null, Modifier.size(20.dp))
            }
            if (point != null && shape.kind == ShapeKind.Polygon) {
                TooltipIconButton(stringResource(R.string.collision_delete_point), onClick = onDeletePoint) {
                    Icon(icon(R.drawable.ic_remove), null, Modifier.size(20.dp))
                }
            }
            Box {
                var menu by remember { mutableStateOf(false) }
                TooltipIconButton(stringResource(R.string.collision_more), onClick = { menu = true }) {
                    Icon(Icons.Filled.MoreVert, null, Modifier.size(20.dp))
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (shape.boxed) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.collision_to_polygon)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_shapes), null) },
                            onClick = {
                                menu = false
                                onToPolygon()
                            },
                        )
                    }
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.collision_to_front)) },
                        leadingIcon = { Icon(icon(R.drawable.ic_bring_forward), null) },
                        onClick = {
                            menu = false
                            onFront()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.collision_to_back)) },
                        leadingIcon = { Icon(icon(R.drawable.ic_send_backward), null) },
                        onClick = {
                            menu = false
                            onBack()
                        },
                    )
                }
            }
        }
    }
}

/** What the info bar shows for a shape or point (§5.2). */
internal object InfoText {
    fun numbers(s: McolShape, point: Int?): String {
        val f = McolNumbers::format
        point?.let { k -> s.points.getOrNull(k)?.let { p -> return "x ${f(p.x)}, y ${f(p.y)}" } }
        return when (s.kind) {
            ShapeKind.Polygon -> {
                val b = McolShapes.bounds(s)
                "x ${f((b[0] + b[2]) / 2)}, y ${f((b[1] + b[3]) / 2)} · ${f(b[2] - b[0])}×${f(b[3] - b[1])}"
            }
            ShapeKind.Circle -> "x ${f(s.x)}, y ${f(s.y)} · r ${f(s.r)}"
            else -> "x ${f(s.x)}, y ${f(s.y)} · ${f(s.w)}×${f(s.h)}" + if (s.rotation != 0.0) " · ${f(s.rotation)}°" else ""
        }
    }
}

@Composable
private fun InfoBar(shape: McolShape, point: Int?, onClick: () -> Unit) {
    val kind = when (shape.kind) {
        ShapeKind.Polygon -> if (point != null) stringResource(R.string.collision_point, point + 1) else pluralStringResource(R.plurals.collision_kind_polygon, shape.points.size, shape.points.size)
        ShapeKind.Rect -> stringResource(R.string.collision_kind_rect)
        ShapeKind.Circle -> stringResource(R.string.collision_kind_circle)
        ShapeKind.Capsule -> stringResource(R.string.collision_kind_capsule)
    }
    val edit = stringResource(R.string.collision_numbers_title)
    Surface(
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        tonalElevation = 2.dp,
        modifier = Modifier.clickable(onClick = onClick).semantics { contentDescription = "$edit: $kind" },
    ) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 6.dp)) {
            Text(kind, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(InfoText.numbers(shape, point), style = MaterialTheme.typography.bodyMedium, fontFamily = FontFamily(android.graphics.Typeface.MONOSPACE))
        }
    }
}

/** Editing the numbers of the info bar: one Apply = one undo step. */
@Composable
private fun NumbersDialog(shape: McolShape, point: Int?, onApply: (McolShape) -> Unit, onDismiss: () -> Unit) {
    val f = McolNumbers::format
    val p = point?.let { shape.points.getOrNull(it) }
    val b = McolShapes.bounds(shape)
    val center = Pt((b[0] + b[2]) / 2, (b[1] + b[3]) / 2)
    // (label, start value) per field.
    val fields: List<Pair<Int, Double>> = when {
        p != null -> listOf(R.string.collision_x to p.x, R.string.collision_y to p.y)
        shape.kind == ShapeKind.Polygon -> listOf(R.string.collision_x to center.x, R.string.collision_y to center.y)
        shape.kind == ShapeKind.Circle -> listOf(R.string.collision_x to shape.x, R.string.collision_y to shape.y, R.string.collision_r to shape.r)
        else -> listOf(
            R.string.collision_x to shape.x, R.string.collision_y to shape.y,
            R.string.collision_w to shape.w, R.string.collision_h to shape.h, R.string.collision_rotation to shape.rotation,
        )
    }
    val texts = remember(shape, point) { fields.map { mutableStateOf(f(it.second)) } }
    val values = texts.map { it.value.trim().replace(',', '.').toDoubleOrNull()?.takeIf { v -> v.isFinite() } }
    val sizesOk = when {
        p != null || shape.kind == ShapeKind.Polygon -> true
        shape.kind == ShapeKind.Circle -> (values[2] ?: 0.0) >= McolSnap.MIN_SIZE
        else -> (values[2] ?: 0.0) >= McolSnap.MIN_SIZE && (values[3] ?: 0.0) >= McolSnap.MIN_SIZE
    }
    val valid = values.all { it != null } && sizesOk
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.collision_numbers_title)) },
        text = {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                fields.forEachIndexed { i, (label, _) ->
                    OutlinedTextField(
                        value = texts[i].value,
                        onValueChange = { texts[i].value = it },
                        label = { Text(stringResource(label)) },
                        singleLine = true,
                        isError = values[i] == null,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.width(120.dp),
                    )
                }
            }
        },
        confirmButton = {
            TextButton(enabled = valid, onClick = {
                val v = values.map { it ?: 0.0 }
                val next = when {
                    point != null && p != null -> shape.copy(points = shape.points.toMutableList().also { it[point] = Pt(v[0], v[1]) })
                    shape.kind == ShapeKind.Polygon -> shape.moved(v[0] - center.x, v[1] - center.y)
                    shape.kind == ShapeKind.Circle -> shape.copy(x = v[0], y = v[1], r = v[2])
                    else -> shape.copy(x = v[0], y = v[1], w = v[2], h = v[3], rotation = Snap.normalizeAngle(v[4]))
                }
                onApply(next)
            }) { Text(stringResource(R.string.collision_apply)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ProblemsSheet(state: CollisionEditorState, onPick: (Int, Int?) -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(
            stringResource(R.string.collision_problems_title),
            style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        )
        val problems = state.analysis.problems
        if (problems.isEmpty()) {
            Text(
                stringResource(R.string.collision_problems_none),
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(horizontal = 24.dp, vertical = 16.dp),
            )
        }
        LazyColumn(Modifier.padding(bottom = 16.dp)) {
            items(problems) { p ->
                ListItem(
                    leadingContent = {
                        Icon(
                            icon(if (p.error) R.drawable.ic_marker_error else R.drawable.ic_marker_warning),
                            null,
                            tint = if (p.error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.tertiary,
                        )
                    },
                    supportingContent = if (p.hints.isNotEmpty()) ({ Text(p.hints.joinToString("\n")) }) else null,
                    modifier = Modifier.clickable { onPick(p.shape, p.point) },
                ) { Text(p.message) }
            }
        }
    }
}

/**
 * Auto (§5.4): Detail with a live preview on the canvas, Replace all / Add, Apply (one undo
 * step). The trace is opened once per panel; it is a side panel (not a sheet) so the canvas with the preview stays visible; the slider only re-simplifies.
 */
@Composable
private fun AutoPanel(
    state: CollisionEditorState,
    modifier: Modifier = Modifier,
    onPreview: (List<List<Pt>>?) -> Unit,
    onApply: (McolTrace, Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    var opened by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var detail by remember { mutableFloatStateOf(50f) }
    var trace by remember { mutableStateOf<McolTrace?>(null) }
    var replace by remember { mutableStateOf(state.model?.shapes?.isNotEmpty() == true) }
    LaunchedEffect(Unit) {
        error = state.openTrace()
        opened = true
    }
    LaunchedEffect(opened, detail.roundToInt()) {
        if (!opened || error != null) return@LaunchedEffect
        delay(60)
        val t = state.trace(detail.roundToInt())
        trace = t
        val m = state.model
        onPreview(
            if (t != null && m != null) {
                McolEdit.applyTrace(m.copy(shapes = emptyList()), t.outlines, t.width, t.height, replace = true).shapes.map { it.points }
            } else {
                null
            },
        )
    }
    // Not in this panel's scope: it is cancelled as the panel leaves, which would leak the handle.
    fun close(then: () -> Unit) {
        state.releaseTrace()
        then()
    }
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, modifier = modifier.width(320.dp).fillMaxHeight()) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(stringResource(R.string.collision_auto_title), style = MaterialTheme.typography.titleMedium)
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val e = error
            when {
                !opened -> Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(24.dp))
                    Spacer(Modifier.width(12.dp))
                    Text(stringResource(R.string.collision_auto_working))
                }
                e != null -> Text(e, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                else -> {
                    val label = stringResource(R.string.collision_auto_detail)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                        Text(detail.roundToInt().toString(), style = MaterialTheme.typography.bodyMedium)
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.collision_auto_less), style = MaterialTheme.typography.labelMedium)
                        val slider = remember { SliderState(detail, trackRange = 0f..100f) }
                        slider.value = detail
                        Slider(
                            state = slider,
                            onValueChange = { detail = it },
                            modifier = Modifier.weight(1f).padding(horizontal = 8.dp).semantics { contentDescription = label },
                        )
                        Text(stringResource(R.string.collision_auto_more), style = MaterialTheme.typography.labelMedium)
                    }
                    trace?.let { t ->
                        Text(
                            stringResource(
                                R.string.collision_auto_numbers,
                                pluralStringResource(R.plurals.collision_auto_outlines, t.outlines.size, t.outlines.size),
                                pluralStringResource(R.plurals.collision_auto_points, t.points, t.points),
                                pluralStringResource(R.plurals.collision_auto_pieces, t.pieceCount, t.pieceCount),
                            ),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    val options = listOf(true to R.string.collision_auto_replace, false to R.string.collision_auto_add)
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        options.forEachIndexed { i, (value, text) ->
                            SegmentedButton(
                                selected = replace == value,
                                onClick = { replace = value },
                                shape = SegmentedButtonDefaults.itemShape(i, options.size),
                            ) { Text(stringResource(text), maxLines = 1) }
                        }
                    }
                }
            }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = { close(onDismiss) }) { Text(stringResource(R.string.action_cancel)) }
                Button(
                    onClick = { trace?.let { t -> close { onApply(t, replace) } } },
                    enabled = error == null && trace?.outlines?.isNotEmpty() == true,
                ) { Text(stringResource(R.string.collision_auto_apply)) }
            }
        }
    }
}
