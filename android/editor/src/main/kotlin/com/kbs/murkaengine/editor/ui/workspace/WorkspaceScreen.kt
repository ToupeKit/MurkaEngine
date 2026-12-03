package com.kbs.murkaengine.editor.ui.workspace

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.PermanentDrawerSheet
import androidx.compose.material3.PermanentNavigationDrawer
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.EditorApplication
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.FileEntry
import com.kbs.murkaengine.editor.ui.Navigator
import com.kbs.murkaengine.editor.ui.Route
import com.kbs.murkaengine.editor.ui.components.Placeholder
import com.kbs.murkaengine.editor.ui.components.ScreenScaffold
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon
import kotlinx.coroutines.launch

/**
 * An open project. M13.1 is the frame only: the drawer with the project's files and the
 * project actions, and a placeholder where the code editor comes in M13.2.
 */
@Composable
fun WorkspaceScreen(app: EditorApplication, nav: Navigator, projectId: String) {
    val projects by app.projects.projects.collectAsState()
    val summary = projects?.firstOrNull { it.id == projectId }
    val entry = summary?.entry
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var files by remember { mutableStateOf<List<FileEntry>?>(null) }

    LaunchedEffect(projectId) { app.projects.markOpened(projectId) }
    LaunchedEffect(entry?.location) {
        if (entry != null) {
            files = runCatching { app.projects.storageFor(entry).list("") }.getOrNull()
        }
    }

    val later = stringResource(R.string.workspace_coming_later)
    val fileLater = stringResource(R.string.workspace_file_later)
    fun soon(text: String = later) {
        scope.launch {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
        }
    }

    BoxWithConstraints {
        val permanent = maxWidth >= 840.dp
        val drawerState = rememberDrawerState(DrawerValue.Closed)
        fun closeDrawer() {
            scope.launch { drawerState.close() }
        }

        val drawerContent: @Composable ColumnScope.() -> Unit = {
            Column(
                Modifier
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 16.dp),
            ) {
                Text(
                    summary?.name ?: "",
                    style = MaterialTheme.typography.titleLarge,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier
                        .padding(horizontal = 16.dp, vertical = 8.dp)
                        .semantics { heading() },
                )
                DrawerSection(stringResource(R.string.workspace_files))
                when (val list = files) {
                    null -> Text(
                        stringResource(R.string.workspace_files_loading),
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    )
                    else -> list.forEach { f ->
                        DrawerItem(
                            f.name,
                            icon(if (f.isDirectory) R.drawable.ic_folder else R.drawable.ic_file),
                        ) { soon(fileLater) }
                    }
                }
                HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
                DrawerItem(stringResource(R.string.workspace_collision_editor), icon(R.drawable.ic_shapes)) { soon() }
                DrawerItem(stringResource(R.string.workspace_import_resource), icon(R.drawable.ic_download)) { soon() }
                DrawerItem(stringResource(R.string.workspace_scene_editor), icon(R.drawable.ic_dashboard)) { soon() }
                HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
                DrawerItem(stringResource(R.string.project_settings_title), icon(R.drawable.ic_tag)) {
                    closeDrawer()
                    nav.push(Route.ProjectSettings(projectId))
                }
                DrawerItem(stringResource(R.string.settings_app_title), rememberVectorPainter(Icons.Filled.Settings)) {
                    closeDrawer()
                    nav.push(Route.AppSettings)
                }
                DrawerItem(stringResource(R.string.workspace_leave), rememberVectorPainter(Icons.AutoMirrored.Filled.ExitToApp)) {
                    closeDrawer()
                    nav.back()
                }
                Spacer(Modifier.height(16.dp))
            }
        }

        val screen: @Composable () -> Unit = {
            ScreenScaffold(
                title = summary?.name ?: stringResource(R.string.workspace_title),
                onBack = null,
                snackbarHostState = snackbar,
                navigationIcon = if (permanent) {
                    null
                } else {
                    {
                        TooltipIconButton(stringResource(R.string.workspace_open_drawer), onClick = {
                            scope.launch { drawerState.open() }
                        }) { Icon(Icons.Filled.Menu, null) }
                    }
                },
                actions = {
                    TooltipIconButton(stringResource(R.string.workspace_ai), onClick = { nav.push(Route.AiChat) }) {
                        Icon(icon(R.drawable.ic_sparkle), null)
                    }
                    TooltipIconButton(stringResource(R.string.workspace_save), onClick = {}, enabled = false) {
                        Icon(icon(R.drawable.ic_save), null)
                    }
                    TooltipIconButton(stringResource(R.string.workspace_run), onClick = {}, enabled = false) {
                        Icon(Icons.Filled.PlayArrow, null)
                    }
                },
            ) { padding ->
                if (projects != null && summary == null) {
                    Placeholder(padding, icon(R.drawable.ic_no_folder), stringResource(R.string.project_settings_error_title), stringResource(R.string.workspace_not_found))
                } else {
                    Placeholder(
                        padding = padding,
                        iconPainter = icon(R.drawable.ic_code),
                        title = stringResource(R.string.workspace_placeholder_title),
                        text = stringResource(R.string.workspace_placeholder_text),
                    )
                }
            }
        }

        if (permanent) {
            PermanentNavigationDrawer(
                drawerContent = { PermanentDrawerSheet(Modifier.width(320.dp).fillMaxHeight()) { drawerContent() } },
            ) { screen() }
        } else {
            // Back closes the open drawer first (the drawer handles predictive back itself).
            BackHandler(enabled = drawerState.isOpen) { closeDrawer() }
            ModalNavigationDrawer(
                drawerState = drawerState,
                drawerContent = { ModalDrawerSheet(drawerState = drawerState, modifier = Modifier.width(320.dp)) { drawerContent() } },
            ) { screen() }
        }
    }
}

@Composable
private fun DrawerSection(title: String) {
    Text(
        title,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 8.dp)
            .semantics { heading() },
    )
}

@Composable
private fun DrawerItem(label: String, iconPainter: Painter, onClick: () -> Unit) {
    NavigationDrawerItem(
        label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        selected = false,
        onClick = onClick,
        icon = { Icon(iconPainter, null) },
        modifier = Modifier.padding(NavigationDrawerItemDefaults.ItemPadding),
    )
}
