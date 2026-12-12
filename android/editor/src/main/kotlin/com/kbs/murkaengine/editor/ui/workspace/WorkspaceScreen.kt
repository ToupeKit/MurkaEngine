package com.kbs.murkaengine.editor.ui.workspace

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.view.inputmethod.InputMethodManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.PermanentDrawerSheet
import androidx.compose.material3.PermanentNavigationDrawer
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.engine.Diagnostic
import com.kbs.murkaengine.editor.project.FileEntry
import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.Placeholder
import com.kbs.murkaengine.editor.ui.components.RunButton
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import com.kbs.murkaengine.editor.ui.scene.NewSceneDialog
import com.kbs.murkaengine.editor.workspace.Message
import com.kbs.murkaengine.editor.workspace.UiMessage
import com.kbs.murkaengine.editor.workspace.WorkspaceSession
import com.kbs.murkaengine.editor.collision.NewCollision
import com.kbs.murkaengine.editor.ui.collision.CollisionFilesSheet
import com.kbs.murkaengine.editor.ui.collision.NewCollisionDialog
import com.kbs.murkaengine.editor.ui.collision.isCollisionFile
import io.github.rosemoe.sora.widget.CodeEditor
import kotlinx.coroutines.launch

/** The dialogs of the workspace (one at a time). */
private sealed interface WsDialog {
    data class NewFile(val dir: String) : WsDialog
    data class NewFolder(val dir: String) : WsDialog
    data class Rename(val entry: FileEntry) : WsDialog
    data class Delete(val entry: FileEntry) : WsDialog
    data object Leave : WsDialog
    data class Import(val request: WorkspaceSession.ImportRequest) : WsDialog
    data object NewScene : WsDialog
    data class CollisionFiles(val files: Map<String, String?>) : WsDialog
    data object NewCollision : WsDialog
}

private enum class Sheet { Console, Problems }

@Composable
internal fun messageText(m: UiMessage): String = when (m.text) {
    Message.Saved -> stringResource(R.string.msg_saved)
    Message.SaveFailed -> stringResource(R.string.msg_save_failed, m.arg)
    Message.NotText -> stringResource(R.string.msg_not_text, m.arg)
    Message.FileOpenFailed -> stringResource(R.string.msg_open_failed, m.arg)
    Message.TooBig -> stringResource(R.string.msg_too_big, m.arg)
    Message.FileExists -> stringResource(R.string.msg_exists, m.arg)
    Message.InvalidName -> stringResource(R.string.msg_invalid_name, m.arg)
    Message.OpFailed -> stringResource(R.string.msg_op_failed, m.arg)
    Message.Imported -> stringResource(R.string.msg_imported, m.arg)
    Message.RunError -> stringResource(R.string.msg_run_error, m.arg)
    Message.RunCrashed -> stringResource(R.string.msg_run_crashed)
    Message.RunFailed -> stringResource(R.string.msg_run_failed, m.arg)
    Message.Recovered -> stringResource(R.string.msg_recovered)
    Message.MprojModified -> stringResource(R.string.msg_mproj_modified)
    Message.SceneExists -> stringResource(R.string.msg_scene_exists, m.arg)
    Message.SceneInvalidName -> stringResource(R.string.msg_scene_invalid_name, m.arg)
}

/**
 * An open project (docs/editor-ui.md "Code editor (M13.2)"): the code editor with the project
 * menu (file tree and project actions) in a drawer; top bar with the menu, the file name, AI,
 * Save and Run; a bar under the editor with undo/redo, the problem count and the console.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WorkspaceScreen(app: EditorApplication, nav: Navigator, projectId: String) {
    val session = remember(projectId) { app.session(projectId) }
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var dialog by remember { mutableStateOf<WsDialog?>(null) }
    var sheet by remember { mutableStateOf<Sheet?>(null) }
    var markerDiagnostics by remember { mutableStateOf<List<Diagnostic>?>(null) }
    var editor by remember { mutableStateOf<CodeEditor?>(null) }
    var editTick by remember { mutableIntStateOf(0) }
    var pendingMessage by remember { mutableStateOf<UiMessage?>(null) }

    LaunchedEffect(projectId) { app.projects.markOpened(projectId) }
    LaunchedEffect(session) { session.messages.collect { pendingMessage = it } }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { session.onResumed() }

    // Snackbars need the message's text from resources, so they are shown from composition.
    pendingMessage?.let { m ->
        val text = messageText(m)
        val action = stringResource(R.string.workspace_console)
        LaunchedEffect(m) {
            snackbar.currentSnackbarData?.dismiss()
            val result = snackbar.showSnackbar(
                text,
                actionLabel = if (m.console) action else null,
                duration = if (m.console) SnackbarDuration.Long else SnackbarDuration.Short,
            )
            if (result == SnackbarResult.ActionPerformed) sheet = Sheet.Console
            pendingMessage = null
        }
    }

    val aiText = stringResource(R.string.workspace_ai_unavailable)
    val laterText = stringResource(R.string.workspace_coming_later)
    fun snack(text: String) {
        scope.launch {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
        }
    }

    fun close() {
        app.closeSession(projectId)
        nav.back()
    }

    fun leave() {
        if (session.dirty) dialog = WsDialog.Leave else close()
    }

    fun run(outlines: Boolean = false) {
        scope.launch {
            val intent = session.prepareRun(physicsDebug = outlines) ?: return@launch
            try {
                context.startActivity(intent)
            } catch (e: ActivityNotFoundException) {
                snack(e.message ?: e.toString())
            }
        }
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                session.prepareImport(uri)?.let { dialog = WsDialog.Import(it) }
            }
        }
    }

    val drawerState = rememberDrawerState(DrawerValue.Closed)
    fun closeDrawer() {
        scope.launch { drawerState.close() }
    }
    // The keyboard of the code editor (a View) would stay over the opening drawer and hide its
    // file list: put it away as soon as the drawer starts to open.
    val hostView = LocalView.current
    LaunchedEffect(drawerState.targetValue) {
        if (drawerState.targetValue == DrawerValue.Open) {
            hostView.context.getSystemService(InputMethodManager::class.java)
                ?.hideSoftInputFromWindow(hostView.windowToken, 0)
        }
    }

    BoxWithConstraints {
        val permanent = maxWidth >= 840.dp

        val actions = object : DrawerActions {
            override fun openFile(path: String) {
                closeDrawer()
                // Collision files open in the collision editor (docs/collision-editor.md §5.1).
                if (isCollisionFile(path)) {
                    nav.push(Route.CollisionEditor(projectId, path))
                } else {
                    scope.launch { session.openFile(path) }
                }
            }

            override fun openAsText(path: String) {
                closeDrawer()
                scope.launch { session.openFile(path) }
            }

            override fun collisionEditor() {
                scope.launch {
                    val files = NewCollision.existing(session)
                    val last = session.lastCollision?.takeIf { it in files }
                    dialog = when {
                        files.isEmpty() -> WsDialog.NewCollision
                        last != null -> {
                            closeDrawer()
                            nav.push(Route.CollisionEditor(projectId, last))
                            null
                        }
                        else -> WsDialog.CollisionFiles(files)
                    }
                }
            }

            override fun toggleFolder(path: String) = session.toggleFolder(path)
            override fun newFile(dir: String) {
                dialog = WsDialog.NewFile(dir)
            }

            override fun newFolder(dir: String) {
                dialog = WsDialog.NewFolder(dir)
            }

            override fun rename(entry: FileEntry) {
                dialog = WsDialog.Rename(entry)
            }

            override fun delete(entry: FileEntry) {
                dialog = WsDialog.Delete(entry)
            }

            override fun importResource() {
                closeDrawer()
                importLauncher.launch(arrayOf("*/*"))
            }

            override fun comingLater() = snack(laterText)

            override fun openScene(name: String) {
                closeDrawer()
                nav.push(Route.SceneEditor(projectId, name))
            }

            override fun sceneEditor() {
                val name = session.lastScene?.takeIf { n -> session.scenes.any { it.name == n } }
                    ?: session.scenes.firstOrNull { it.main }?.name
                    ?: session.scenes.firstOrNull()?.name
                if (name == null) {
                    dialog = WsDialog.NewScene
                } else {
                    openScene(name)
                }
            }

            override fun newScene() {
                dialog = WsDialog.NewScene
            }

            override fun setMainScene(name: String) {
                scope.launch { session.setMainScene(name) }
            }
            override fun projectSettings() {
                closeDrawer()
                nav.push(Route.ProjectSettings(projectId))
            }

            override fun appSettings() {
                closeDrawer()
                nav.push(Route.AppSettings)
            }

            override fun leave() {
                closeDrawer()
                leave()
            }
        }

        val drawer: @Composable () -> Unit = {
            WorkspaceDrawerContent(
                projectName = session.projectName,
                tree = session.tree,
                scenes = session.scenes,
                expanded = session.expanded,
                currentPath = session.currentPath,
                modifiedPaths = session.docs.values.filter { it.modified }.map { it.path }.toSet(),
                actions = actions,
            )
        }

        val screen: @Composable () -> Unit = {
            val doc = session.current
            Scaffold(
                topBar = {
                    TopAppBar(
                        navigationIcon = {
                            if (!permanent) {
                                TooltipIconButton(stringResource(R.string.workspace_open_drawer), onClick = {
                                    scope.launch { drawerState.open() }
                                }) { Icon(Icons.Filled.Menu, null) }
                            }
                        },
                        title = {
                            Column {
                                val unsaved = stringResource(R.string.workspace_unsaved)
                                Text(
                                    (doc?.path?.let(ProjectPaths::name) ?: session.projectName) + if (doc?.modified == true) " •" else "",
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = if (doc?.modified == true) Modifier.semantics { contentDescription = "${doc.path}, $unsaved" } else Modifier,
                                )
                                if (doc != null) {
                                    Text(
                                        session.projectName,
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        },
                        actions = {
                            TooltipIconButton(stringResource(R.string.workspace_ai), onClick = { snack(aiText) }) {
                                Icon(icon(R.drawable.ic_sparkle), null)
                            }
                            TooltipIconButton(
                                stringResource(R.string.workspace_save),
                                onClick = { scope.launch { session.save() } },
                                enabled = session.dirty && !session.saving,
                            ) { Icon(icon(R.drawable.ic_save), null) }
                            RunButton(
                                onRun = ::run,
                                enabled = !session.loading && session.openError == null,
                                modifier = Modifier.padding(start = 4.dp, end = 8.dp),
                            )
                        },
                    )
                },
                snackbarHost = { SnackbarHost(snackbar) },
                contentWindowInsets = WindowInsets(0),
            ) { padding ->
                Column(
                    Modifier
                        .fillMaxSize()
                        .padding(padding)
                        .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                        .windowInsetsPadding(WindowInsets.ime.union(WindowInsets.navigationBars).only(WindowInsetsSides.Bottom)),
                ) {
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        when {
                            session.loading -> CircularProgressIndicator(Modifier.align(Alignment.Center))
                            session.openError != null -> Placeholder(
                                PaddingValues(0.dp),
                                icon(R.drawable.ic_no_folder),
                                stringResource(R.string.project_settings_error_title),
                                session.openError ?: "",
                            )
                            doc == null -> Placeholder(
                                PaddingValues(0.dp),
                                icon(R.drawable.ic_code),
                                stringResource(R.string.workspace_no_file_title),
                                stringResource(R.string.workspace_no_file_text),
                            ) {
                                if (!permanent) {
                                    TextButton(onClick = { scope.launch { drawerState.open() } }) {
                                        Text(stringResource(R.string.workspace_open_menu))
                                    }
                                }
                            }
                            else -> CodeEditorView(
                                session = session,
                                doc = doc,
                                diagnostics = session.diagnosticsFor(doc.path),
                                onMarker = { markerDiagnostics = it },
                                onChanged = { editTick++ },
                                onEditor = { editor = it },
                                modifier = Modifier.fillMaxSize(),
                                // The tooltip popup would float over the opening drawer.
                                tooltips = permanent || (drawerState.currentValue == DrawerValue.Closed && drawerState.targetValue == DrawerValue.Closed),
                            )
                        }
                    }
                    HorizontalDivider()
                    EditorBottomBar(
                        session = session,
                        editor = editor,
                        editTick = editTick,
                        onUndo = {
                            editor?.undo()
                            editTick++
                        },
                        onRedo = {
                            editor?.redo()
                            editTick++
                        },
                        onProblems = { sheet = Sheet.Problems },
                        onConsole = { sheet = Sheet.Console },
                    )
                }
            }
        }

        if (permanent) {
            PermanentNavigationDrawer(
                drawerContent = { PermanentDrawerSheet(Modifier.width(320.dp).fillMaxHeight()) { drawer() } },
            ) { screen() }
            BackHandler(enabled = true) { leave() }
        } else {
            // Back closes the open drawer first, then leaves the project (asking to save).
            BackHandler(enabled = drawerState.isOpen) { closeDrawer() }
            BackHandler(enabled = !drawerState.isOpen) { leave() }
            ModalNavigationDrawer(
                drawerState = drawerState,
                // An edge swipe would fight with scrolling the code sideways: the menu button
                // opens the drawer; swipes only close it.
                gesturesEnabled = drawerState.isOpen,
                drawerContent = { ModalDrawerSheet(drawerState = drawerState, modifier = Modifier.width(320.dp)) { drawer() } },
            ) { screen() }
        }
    }

    // ---- sheets and dialogs --------------------------------------------------------------

    when (sheet) {
        Sheet.Console -> ConsoleSheet(
            output = session.runOutput,
            onJump = { file, line ->
                sheet = null
                session.jumpTo(file, line, 1)
            },
            onCopy = {
                val text = buildString {
                    session.runOutput?.lines?.forEach { appendLine(it.text) }
                    session.runOutput?.error?.let { append(it.text) }
                }
                val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                clipboard.setPrimaryClip(ClipData.newPlainText(resources.getString(R.string.console_clip_label), text))
            },
            onClear = { session.clearConsole() },
            onDismiss = { sheet = null },
        )
        Sheet.Problems -> ProblemsSheet(
            result = session.check,
            onOpen = { d ->
                sheet = null
                session.jumpTo(d.file, d.line, d.col)
            },
            onDismiss = { sheet = null },
        )
        null -> Unit
    }
    markerDiagnostics?.let { DiagnosticSheet(it) { markerDiagnostics = null } }

    session.recovery?.let { ask ->
        RecoveryDialog(
            ask = ask,
            lastManualSave = session.autosave.lastManualSave(),
            onManual = session::keepManualSave,
            onAutosave = session::restoreAutosave,
        )
    }

    val root = stringResource(R.string.project_root)
    when (val d = dialog) {
        is WsDialog.NewFile -> NameDialog(
            title = stringResource(R.string.dialog_new_file_title),
            initial = "",
            confirm = stringResource(R.string.action_create),
            supporting = stringResource(R.string.dialog_new_file_in, d.dir.ifEmpty { root }) + ". " +
                stringResource(R.string.dialog_new_file_hint, session.scriptExtension),
            onConfirm = {
                dialog = null
                // The new file opens in the editor.
                closeDrawer()
                session.createFile(d.dir, it)
            },
            onDismiss = { dialog = null },
        )
        is WsDialog.NewFolder -> NameDialog(
            title = stringResource(R.string.dialog_new_folder_title),
            initial = "",
            confirm = stringResource(R.string.action_create),
            supporting = stringResource(R.string.dialog_new_file_in, d.dir.ifEmpty { root }),
            onConfirm = {
                dialog = null
                session.createFolder(d.dir, it)
            },
            onDismiss = { dialog = null },
        )
        is WsDialog.Rename -> NameDialog(
            title = stringResource(R.string.dialog_rename_title, d.entry.name),
            initial = d.entry.name,
            confirm = stringResource(R.string.action_rename),
            supporting = null,
            onConfirm = {
                dialog = null
                if (it != d.entry.name) session.rename(d.entry.path, it)
            },
            onDismiss = { dialog = null },
        )
        is WsDialog.Delete -> DeleteDialog(
            name = d.entry.name,
            isDirectory = d.entry.isDirectory,
            onConfirm = {
                dialog = null
                session.delete(d.entry.path)
            },
            onDismiss = { dialog = null },
        )
        WsDialog.Leave -> LeaveDialog(
            files = session.dirtyFiles,
            onSave = {
                dialog = null
                scope.launch { if (session.save(quiet = true)) close() }
            },
            onDiscard = {
                dialog = null
                scope.launch {
                    session.discardChanges()
                    close()
                }
            },
            onDismiss = { dialog = null },
        )
        is WsDialog.Import -> ImportDialog(
            session = session,
            request = d.request,
            onImport = { folder, name, replace ->
                dialog = null
                session.import(d.request, folder, name, replace)
            },
            onDismiss = { dialog = null },
        )
        WsDialog.NewScene -> NewSceneDialog(
            extension = session.scriptExtension,
            existing = session.scenes.map { it.name },
            onCreate = { name ->
                dialog = null
                scope.launch {
                    session.newScene(name)?.let {
                        closeDrawer()
                        nav.push(Route.SceneEditor(projectId, it))
                    }
                }
            },
            onDismiss = { dialog = null },
        )
        is WsDialog.CollisionFiles -> CollisionFilesSheet(
            session = session,
            files = d.files,
            onOpen = { p ->
                dialog = null
                closeDrawer()
                nav.push(Route.CollisionEditor(projectId, p))
            },
            onNew = { dialog = WsDialog.NewCollision },
            onDismiss = { dialog = null },
        )
        WsDialog.NewCollision -> NewCollisionDialog(
            session = session,
            initialPicture = null,
            onReady = { p ->
                dialog = null
                closeDrawer()
                nav.push(Route.CollisionEditor(projectId, p))
            },
            onDismiss = { dialog = null },
        )
        null -> Unit
    }
}

/** Undo, redo, the problem count and the console, under the editor and above the keyboard. */
@Composable
private fun EditorBottomBar(
    session: WorkspaceSession,
    editor: CodeEditor?,
    editTick: Int,
    onUndo: () -> Unit,
    onRedo: () -> Unit,
    onProblems: () -> Unit,
    onConsole: () -> Unit,
) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            // Read the tick so the buttons follow every edit.
            val canUndo = editTick >= 0 && session.current != null && editor?.canUndo() == true
            val canRedo = editTick >= 0 && session.current != null && editor?.canRedo() == true
            TooltipIconButton(stringResource(R.string.workspace_undo), onClick = onUndo, enabled = canUndo) {
                Icon(icon(R.drawable.ic_undo), null)
            }
            TooltipIconButton(stringResource(R.string.workspace_redo), onClick = onRedo, enabled = canRedo) {
                Icon(icon(R.drawable.ic_redo), null)
            }
            Spacer(Modifier.weight(1f))
            val check = session.check
            val (label, problem) = when {
                check.failure != null -> stringResource(R.string.workspace_problems_failed) to true
                check.errors + check.warnings == 0 -> stringResource(R.string.workspace_problems_none) to false
                else -> stringResource(R.string.workspace_problems_count, check.errors, check.warnings) to true
            }
            TextButton(onClick = onProblems) {
                if (problem) {
                    Icon(
                        if (check.errors > 0 || check.failure != null) icon(R.drawable.ic_marker_error) else rememberVectorPainter(Icons.Filled.Warning),
                        null,
                        Modifier.size(18.dp),
                        tint = if (check.errors > 0 || check.failure != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.tertiary,
                    )
                    Spacer(Modifier.width(6.dp))
                }
                Text(label, maxLines = 1)
            }
            TooltipIconButton(stringResource(R.string.workspace_console), onClick = onConsole) {
                Icon(icon(R.drawable.ic_terminal), null)
            }
        }
    }
}
