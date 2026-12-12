package com.kbs.murkaengine.editor.ui.workspace

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationDrawerItem
import androidx.compose.material3.NavigationDrawerItemDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.project.FileEntry
import com.kbs.murkaengine.editor.project.ProjectFiles
import com.kbs.murkaengine.editor.project.TreeItem
import com.kbs.murkaengine.editor.workspace.SceneEntry
import com.kbs.murkaengine.editor.ui.collision.isCollisionFile
import com.kbs.murkaengine.editor.ui.components.TooltipIconButton
import com.kbs.murkaengine.editor.ui.components.icon

/** What the drawer asks the workspace to do. */
interface DrawerActions {
    fun openFile(path: String)
    /** A file the editor would open elsewhere (a `.mcol`), in the code editor. */
    fun openAsText(path: String)
    /** The drawer item "Collision editor" (docs/collision-editor.md §5.1). */
    fun collisionEditor()
    fun toggleFolder(path: String)
    fun newFile(dir: String)
    fun newFolder(dir: String)
    fun rename(entry: FileEntry)
    fun delete(entry: FileEntry)
    fun importResource()
    fun comingLater()
    fun openScene(name: String)
    /** The drawer item "Visual scene editor": the last edited scene, else the main one. */
    fun sceneEditor()
    fun newScene()
    fun setMainScene(name: String)
    fun projectSettings()
    fun appSettings()
    fun leave()
}

/** The project menu (docs/editor-ui.md): the file tree, then the project actions. */
@Composable
fun WorkspaceDrawerContent(
    projectName: String,
    tree: List<TreeItem>,
    scenes: List<SceneEntry>,
    expanded: Set<String>,
    currentPath: String?,
    modifiedPaths: Set<String>,
    actions: DrawerActions,
) {
    LazyColumn(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
        item {
            Text(
                projectName,
                style = MaterialTheme.typography.titleLarge,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp)
                    .semantics { heading() },
            )
        }
        // Scenes (docs/scene-editor.md §9), above the files.
        item {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.workspace_scenes),
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.weight(1f).semantics { heading() },
                )
                TooltipIconButton(stringResource(R.string.workspace_new_scene), onClick = actions::newScene) {
                    Icon(Icons.Filled.Add, null)
                }
            }
        }
        if (scenes.isEmpty()) {
            item {
                Text(
                    stringResource(R.string.workspace_scenes_empty),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }
        items(scenes, key = { "scene:" + it.name }) { scene -> SceneRow(scene, actions) }
        item { HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp)) }
        item {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(R.string.workspace_files),
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.weight(1f).semantics { heading() },
                )
                TooltipIconButton(stringResource(R.string.workspace_new_file), onClick = { actions.newFile("") }) {
                    Icon(icon(R.drawable.ic_new_file), null)
                }
                TooltipIconButton(stringResource(R.string.workspace_new_folder), onClick = { actions.newFolder("") }) {
                    Icon(icon(R.drawable.ic_new_folder), null)
                }
            }
        }
        if (tree.isEmpty()) {
            item {
                Text(
                    stringResource(R.string.workspace_files_empty),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }
        items(tree, key = { it.entry.path }) { item ->
            TreeRow(
                item = item,
                isExpanded = item.entry.path in expanded,
                selected = item.entry.path == currentPath,
                modified = item.entry.path in modifiedPaths,
                actions = actions,
            )
        }
        item { HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp)) }
        item { DrawerAction(stringResource(R.string.workspace_import_resource), icon(R.drawable.ic_download), actions::importResource) }
        item { DrawerAction(stringResource(R.string.workspace_scene_editor), icon(R.drawable.ic_dashboard), actions::sceneEditor) }
        item { DrawerAction(stringResource(R.string.workspace_collision_editor), icon(R.drawable.ic_shapes), actions::collisionEditor) }
        item { HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp)) }
        item { DrawerAction(stringResource(R.string.project_settings_title), icon(R.drawable.ic_tag), actions::projectSettings) }
        item {
            DrawerAction(stringResource(R.string.settings_app_title), rememberVectorPainter(Icons.Filled.Settings), actions::appSettings)
        }
        item {
            DrawerAction(stringResource(R.string.workspace_leave), rememberVectorPainter(Icons.AutoMirrored.Filled.ExitToApp), actions::leave)
        }
        item { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
private fun TreeRow(item: TreeItem, isExpanded: Boolean, selected: Boolean, modified: Boolean, actions: DrawerActions) {
    val e = item.entry
    var menu by remember { mutableStateOf(false) }
    val isText = !e.isDirectory && ProjectFiles.isText(e.name)
    val toggleLabel = stringResource(
        if (isExpanded) R.string.workspace_folder_collapse else R.string.workspace_folder_expand,
        e.name,
    )
    Surface(
        color = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
        shape = CircleShape,
        modifier = Modifier
            .fillMaxWidth()
            .clip(CircleShape)
            .combinedClickable(
                onClick = { if (e.isDirectory) actions.toggleFolder(e.path) else actions.openFile(e.path) },
                onLongClick = { menu = true },
                onClickLabel = if (e.isDirectory) toggleLabel else null,
            ),
    ) {
        Row(
            Modifier.padding(start = (8 + 16 * item.depth).dp, end = 4.dp).height(48.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (e.isDirectory) {
                Icon(
                    if (isExpanded) Icons.Filled.KeyboardArrowDown else Icons.AutoMirrored.Filled.KeyboardArrowRight,
                    null,
                    Modifier.size(20.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                Spacer(Modifier.width(20.dp))
            }
            Spacer(Modifier.width(4.dp))
            Icon(
                icon(
                    when {
                        e.isDirectory -> R.drawable.ic_folder
                        isText -> R.drawable.ic_code
                        ProjectFiles.suggestedFolder(e.name, null) == "pictures" -> R.drawable.ic_image
                        else -> R.drawable.ic_file
                    },
                ),
                null,
                Modifier.size(20.dp),
                tint = if (selected) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.width(12.dp))
            Text(
                e.name + if (modified) " •" else "",
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = if (selected) FontWeight.Medium else null,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Box {
                val more = stringResource(R.string.workspace_file_menu, e.name)
                IconButton(onClick = { menu = true }, modifier = Modifier.semantics { contentDescription = more }) {
                    Icon(Icons.Filled.MoreVert, null)
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (e.isDirectory) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.workspace_new_file)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_new_file), null) },
                            onClick = {
                                menu = false
                                actions.newFile(e.path)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.workspace_new_folder)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_new_folder), null) },
                            onClick = {
                                menu = false
                                actions.newFolder(e.path)
                            },
                        )
                    }
                    if (!e.isDirectory && isCollisionFile(e.path)) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.collision_open_as_text)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_code), null) },
                            onClick = {
                                menu = false
                                actions.openAsText(e.path)
                            },
                        )
                    }
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.action_rename)) },
                        leadingIcon = { Icon(Icons.Filled.Edit, null) },
                        onClick = {
                            menu = false
                            actions.rename(e)
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.action_delete)) },
                        leadingIcon = { Icon(Icons.Filled.Delete, null) },
                        onClick = {
                            menu = false
                            actions.delete(e)
                        },
                    )
                }
            }
        }
    }
}

/** A scene of project.mproj: tap opens it in the scene editor; the menu sets it as main. */
@Composable
private fun SceneRow(scene: SceneEntry, actions: DrawerActions) {
    var menu by remember { mutableStateOf(false) }
    Surface(
        color = Color.Transparent,
        shape = CircleShape,
        modifier = Modifier
            .fillMaxWidth()
            .clip(CircleShape)
            .combinedClickable(onClick = { actions.openScene(scene.name) }, onLongClick = { menu = true }),
    ) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp).height(48.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon(R.drawable.ic_dashboard), null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.width(12.dp))
            Text(scene.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            if (scene.main) {
                Spacer(Modifier.width(6.dp))
                Icon(Icons.Filled.Star, stringResource(R.string.scene_main_mark), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
            }
            Spacer(Modifier.weight(1f))
            Box {
                val more = stringResource(R.string.scene_menu, scene.name)
                IconButton(onClick = { menu = true }, modifier = Modifier.semantics { contentDescription = more }) {
                    Icon(Icons.Filled.MoreVert, null)
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.scene_set_main)) },
                        leadingIcon = { Icon(Icons.Filled.Star, null) },
                        enabled = !scene.main,
                        onClick = {
                            menu = false
                            actions.setMainScene(scene.name)
                        },
                    )
                    scene.script?.let { script ->
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.scene_open_script)) },
                            leadingIcon = { Icon(icon(R.drawable.ic_code), null) },
                            onClick = {
                                menu = false
                                actions.openFile(script)
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DrawerAction(label: String, iconPainter: Painter, onClick: () -> Unit) {
    NavigationDrawerItem(
        label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        selected = false,
        onClick = onClick,
        icon = { Icon(iconPainter, null) },
        modifier = Modifier.padding(NavigationDrawerItemDefaults.ItemPadding),
    )
}
