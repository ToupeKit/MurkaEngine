package com.kbs.murkaengine.editor.ui.scene

import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.scene.LayerRow
import com.kbs.murkaengine.editor.scene.LayerSection
import com.kbs.murkaengine.editor.scene.Layers
import com.kbs.murkaengine.editor.scene.RowSlots
import com.kbs.murkaengine.editor.scene.ObjKind
import com.kbs.murkaengine.editor.scene.SceneDoc
import com.kbs.murkaengine.editor.scene.SceneObject
import com.kbs.murkaengine.editor.scene.Selection
import kotlin.math.roundToInt

/** The icon of an object kind (Layers rows, Add menu). */
fun kindIcon(kind: ObjKind): Int = when (kind) {
    ObjKind.Square -> R.drawable.ic_square
    ObjKind.Circle -> R.drawable.ic_circle
    ObjKind.Text -> R.drawable.ic_text
    ObjKind.Picture -> R.drawable.ic_image
    ObjKind.Scroll -> R.drawable.ic_scroll
    ObjKind.Joystick -> R.drawable.ic_joystick
    ObjKind.Class -> R.drawable.ic_class
}

private val ROW_HEIGHT = 48.dp

/**
 * The Layers panel (docs/scene-editor.md §4.6): the shown objects in draw order, top of a
 * list = drawn on top, in sections; long-press and drag reorders inside a section through
 * the `order` operation ([onMove] with the new list position). A refused move springs back
 * (the list is the scene document, re-read after every edit).
 */
@Composable
fun LayersPanel(
    doc: SceneDoc,
    selection: Selection?,
    onSelect: (Selection) -> Unit,
    onMove: (index: Int, listPos: Int) -> Unit,
    onToggleVisible: (SceneObject) -> Unit,
    onHidden: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val byIndex = doc.objects.associateBy { it.index }
    Column(modifier.verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
        if (doc.camera.present) {
            LayerRow(
                title = stringResource(R.string.scene_camera),
                iconRes = R.drawable.ic_camera,
                selected = selection == Selection.Camera,
                locked = doc.camera.locked,
                onClick = { onSelect(Selection.Camera) },
            )
        }
        for (section in listOf(LayerSection.Fixed, LayerSection.Objects)) {
            val rows = Layers.rows(doc.objects, section)
            if (rows.isEmpty()) continue
            SectionHeader(stringResource(if (section == LayerSection.Fixed) R.string.scene_layers_fixed else R.string.scene_layers_objects))
            ReorderableSection(rows, doc.objects, byIndex, selection, onSelect, onMove, onToggleVisible)
        }
        if (doc.objects.isEmpty()) {
            Text(
                stringResource(R.string.scene_layers_empty),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(16.dp),
            )
        }
        if (doc.mscn.isNotEmpty()) {
            SectionHeader(stringResource(R.string.scene_layers_scene_file))
            for (m in doc.mscn) {
                LayerRow(title = m.name, iconRes = R.drawable.ic_file, selected = false, locked = true, dim = true, onClick = null)
            }
        }
        if (doc.hidden.isNotEmpty() || doc.mscn.isNotEmpty()) {
            HiddenChip(doc, onHidden, Modifier.padding(horizontal = 12.dp, vertical = 8.dp))
        }
        Text(
            stringResource(R.string.scene_layers_note) + " " + stringResource(R.string.scene_layers_drag),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )
    }
}

@Composable
private fun SectionHeader(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp).semantics { heading() },
    )
}

/**
 * One section's rows; scroll members are indented under their scroll (docs/m15.1.md §11)
 * and move only among that scroll's members.
 */
@Composable
private fun ReorderableSection(
    rows: List<LayerRow>,
    objects: List<SceneObject>,
    byIndex: Map<Int, SceneObject>,
    selection: Selection?,
    onSelect: (Selection) -> Unit,
    onMove: (Int, Int) -> Unit,
    onToggleVisible: (SceneObject) -> Unit,
) {
    val rowPx = with(LocalDensity.current) { ROW_HEIGHT.toPx() }
    // The drag handler below lives as long as its pointerInput keys (index, list), which stay
    // equal after a move (indexes are places, the names move): it must call the latest
    // callbacks, not the ones of the composition that started it.
    val currentOnMove by rememberUpdatedState(onMove)
    val currentOnSelect by rememberUpdatedState(onSelect)
    var dragged by remember(rows) { mutableStateOf<Int?>(null) }
    var offset by remember(rows) { mutableFloatStateOf(0f) }
    // The rows a dragged row may move over: its scroll's members, or the whole section.
    fun range(from: Int): IntRange {
        if (rows[from].depth == 0) return rows.indices
        var first = from
        while (first > 0 && rows[first - 1].depth == 1) first--
        var last = from
        while (last + 1 < rows.size && rows[last + 1].depth == 1) last++
        return first..last
    }
    fun target(from: Int): Int = range(from).let { r -> (from + (offset / rowPx).roundToInt()).coerceIn(r.first, r.last) }
    val from = dragged?.let { d -> rows.indexOfFirst { it.index == d } } ?: -1
    val to = if (from >= 0) target(from) else -1
    Column {
        rows.forEachIndexed { pos, row ->
            val index = row.index
            val o = byIndex[index] ?: return@forEachIndexed
            val isDragged = index == dragged
            // Rows between the old and new place make room for the dragged one.
            val shift = when {
                from < 0 || isDragged -> 0f
                pos in (from + 1)..to -> -rowPx
                pos in to until from -> rowPx
                else -> 0f
            }
            val movable = !o.fixedLocked && Layers.peers(objects, index).size > 1
            LayerRow(
                title = o.name,
                depth = row.depth,
                iconRes = kindIcon(o.kind),
                selected = (selection as? Selection.Object)?.index == index,
                locked = o.fixedLocked,
                group = o.group,
                visible = o.bool("visible") ?: true,
                canToggleVisible = !o.isLocked("visible"),
                onToggleVisible = { onToggleVisible(o) },
                onClick = { onSelect(Selection.Object(index)) },
                modifier = Modifier
                    .zIndex(if (isDragged) 1f else 0f)
                    .graphicsLayer {
                        translationY = if (isDragged) offset else shift
                        shadowElevation = if (isDragged) 8f else 0f
                    }
                    .then(
                        if (movable) {
                            Modifier.pointerInput(index, rows) {
                                detectDragGesturesAfterLongPress(
                                    onDragStart = {
                                        dragged = index
                                        offset = 0f
                                        currentOnSelect(Selection.Object(index))
                                    },
                                    onDrag = { change, amount ->
                                        change.consume()
                                        offset += amount.y
                                    },
                                    onDragEnd = {
                                        val start = rows.indexOfFirst { it.index == index }
                                        val drop = if (start >= 0) Layers.dropPosition(rows, start, target(start)) else null
                                        dragged = null
                                        offset = 0f
                                        if (drop != null) currentOnMove(index, drop)
                                    },
                                    onDragCancel = {
                                        dragged = null
                                        offset = 0f
                                    },
                                )
                            }
                        } else {
                            Modifier
                        },
                    ),
            )
        }
    }
}

@Composable
private fun LayerRow(
    title: String,
    iconRes: Int,
    selected: Boolean,
    locked: Boolean,
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
    depth: Int = 0,
    group: Int = 1,
    visible: Boolean = true,
    canToggleVisible: Boolean = false,
    onToggleVisible: (() -> Unit)? = null,
    dim: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        color = if (selected) colors.secondaryContainer else colors.surfaceContainerLow,
        modifier = modifier
            .fillMaxWidth()
            .padding(start = 8.dp + 20.dp * depth, end = 8.dp, top = 1.dp, bottom = 1.dp)
            .clip(MaterialTheme.shapes.medium)
            .then(if (onClick != null) Modifier.combinedClickable(onClick = onClick) else Modifier),
    ) {
        // The trailing slot (lock, eye) is placed at the row's end by [RowSlots], so the eye
        // icons form one column whatever the title's length (a Row with two weights left
        // the unused part of the title's share empty, shifting the icons).
        Layout(
            content = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val tint = if (dim) colors.onSurfaceVariant.copy(alpha = 0.6f) else if (selected) colors.onSecondaryContainer else colors.onSurfaceVariant
                    Icon(painterResource(iconRes), null, Modifier.size(20.dp), tint = tint)
                    Spacer(Modifier.width(12.dp))
                    Text(
                        title,
                        style = MaterialTheme.typography.bodyLarge,
                        color = if (dim) colors.onSurfaceVariant else colors.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    if (group > 1) {
                        Spacer(Modifier.width(6.dp))
                        Text(
                            stringResource(R.string.scene_group_badge, group),
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.onTertiaryContainer,
                            maxLines = 1,
                            modifier = Modifier
                                .clip(MaterialTheme.shapes.small)
                                .background(colors.tertiaryContainer)
                                .padding(horizontal = 6.dp, vertical = 2.dp),
                        )
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (locked) {
                        val why = stringResource(R.string.scene_layers_fixed_code)
                        Icon(Icons.Filled.Lock, why, Modifier.padding(horizontal = 4.dp).size(16.dp), tint = colors.onSurfaceVariant)
                    }
                    if (onToggleVisible != null) {
                        val label = stringResource(R.string.scene_toggle_visible, title)
                        IconButton(
                            onClick = onToggleVisible,
                            enabled = canToggleVisible,
                            modifier = Modifier.semantics { contentDescription = label },
                        ) {
                            Icon(painterResource(if (visible) R.drawable.ic_visibility else R.drawable.ic_visibility_off), null, Modifier.size(20.dp))
                        }
                    }
                }
            },
            modifier = Modifier.fillMaxWidth().height(ROW_HEIGHT - 2.dp).padding(start = 12.dp, end = 4.dp),
        ) { measurables, c ->
            val loose = c.copy(minWidth = 0, minHeight = 0)
            val trailing = measurables[1].measure(loose)
            val leading = measurables[0].measure(loose.copy(maxWidth = RowSlots.leadingWidth(c.maxWidth, trailing.width)))
            layout(c.maxWidth, c.maxHeight) {
                leading.place(0, (c.maxHeight - leading.height) / 2)
                trailing.place(RowSlots.trailingX(c.maxWidth, trailing.width), (c.maxHeight - trailing.height) / 2)
            }
        }
    }
}

/** "3 objects made in code aren't shown" (§2.5); a tap lists them. */
@Composable
fun HiddenChip(doc: SceneDoc, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val parts = buildList {
        if (doc.hidden.isNotEmpty()) add(androidx.compose.ui.res.pluralStringResource(R.plurals.scene_hidden_count, doc.hidden.size, doc.hidden.size))
        if (doc.mscn.isNotEmpty()) add(androidx.compose.ui.res.pluralStringResource(R.plurals.scene_mscn_count, doc.mscn.size, doc.mscn.size))
    }
    if (parts.isEmpty()) return
    androidx.compose.material3.AssistChip(
        onClick = onClick,
        label = { Text(parts.joinToString(" · "), maxLines = 2, overflow = TextOverflow.Ellipsis) },
        leadingIcon = { Icon(painterResource(R.drawable.ic_visibility_off), null, Modifier.size(18.dp)) },
        modifier = modifier,
    )
}
