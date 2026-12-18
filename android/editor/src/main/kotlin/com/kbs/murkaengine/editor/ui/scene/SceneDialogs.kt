package com.kbs.murkaengine.editor.ui.scene

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.scene.MemberChoice
import com.kbs.murkaengine.editor.scene.Place
import com.kbs.murkaengine.editor.scene.SceneColor
import com.kbs.murkaengine.editor.scene.SceneDoc
import com.kbs.murkaengine.editor.project.ProjectPaths
import com.kbs.murkaengine.editor.scene.SceneNames
import com.kbs.murkaengine.editor.scene.SceneObject
import kotlinx.coroutines.delay

/** Monospace that survives Samsung's font replacement (it swaps Compose's Monospace). */
val CodeFont = FontFamily(android.graphics.Typeface.MONOSPACE)

private val PRESETS = listOf(
    "#ffffff", "#9e9e9e", "#424242", "#000000", "#e53935", "#fb8c00", "#fdd835", "#43a047",
    "#00acc1", "#1e88e5", "#8e24aa", "#d81b60", "#6d4c41", "#ffccbc", "#c8e6c9", "#bbdefb",
)

/** Color dialog (§8.1): presets, R/G/B sliders and hex. No alpha: an existing one is kept. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ColorDialog(initial: SceneColor, onApply: (SceneColor) -> Unit, onDismiss: () -> Unit) {
    var c by remember { mutableStateOf(initial) }
    var hex by remember { mutableStateOf(initial.hex) }
    fun set(n: SceneColor) {
        c = n
        hex = n.hex
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_color_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(40.dp)
                        .clip(MaterialTheme.shapes.medium)
                        .background(Color(SceneColor.channel(c.r), SceneColor.channel(c.g), SceneColor.channel(c.b)))
                        .border(1.dp, MaterialTheme.colorScheme.outline, MaterialTheme.shapes.medium),
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (p in PRESETS) {
                        val pc = SceneColor.parseHex(p) ?: continue
                        val label = stringResource(R.string.scene_color_preset, p)
                        Box(
                            Modifier
                                .size(32.dp)
                                .clip(CircleShape)
                                .background(Color(SceneColor.channel(pc.r), SceneColor.channel(pc.g), SceneColor.channel(pc.b)))
                                .border(1.dp, MaterialTheme.colorScheme.outline, CircleShape)
                                .clickable { set(pc.copy(a = c.a)) }
                                .semantics { contentDescription = label },
                        )
                    }
                }
                ChannelSlider(stringResource(R.string.scene_color_red), c.r) { set(c.copy(r = it)) }
                ChannelSlider(stringResource(R.string.scene_color_green), c.g) { set(c.copy(g = it)) }
                ChannelSlider(stringResource(R.string.scene_color_blue), c.b) { set(c.copy(b = it)) }
                OutlinedTextField(
                    value = hex,
                    onValueChange = { t ->
                        hex = t
                        SceneColor.parseHex(t)?.let { c = it.copy(a = c.a) }
                    },
                    label = { Text(stringResource(R.string.scene_color_hex)) },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = CodeFont),
                    isError = SceneColor.parseHex(hex) == null,
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onApply(c) }) { Text(stringResource(R.string.scene_apply)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun ChannelSlider(label: String, value: Double, onChange: (Double) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = MaterialTheme.typography.labelLarge, modifier = Modifier.width(56.dp))
        val state = remember { SliderState(value.toFloat().coerceIn(0f, 255f), trackRange = 0f..255f) }
        state.value = value.toFloat().coerceIn(0f, 255f)
        Slider(
            state = state,
            onValueChange = { onChange(Math.round(it).toDouble()) },
            modifier = Modifier.weight(1f).semantics { contentDescription = label },
        )
        Text(SceneColor.channel(value).toString(), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.width(36.dp))
    }
}

/** Picture picker for "+ Add → Picture" (§8): the project's pictures and "Import…". */
@Composable
fun PicturePickerDialog(pictures: List<String>, onPick: (String) -> Unit, onImport: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_pick_picture)) },
        text = {
            if (pictures.isEmpty()) {
                Text(stringResource(R.string.scene_no_pictures))
            } else {
                LazyColumn(Modifier.heightIn(max = 320.dp)) {
                    items(pictures) { p ->
                        ListItem(
                            leadingContent = { Icon(painterResource(R.drawable.ic_image), null) },
                            modifier = Modifier.clickable { onPick(p) },
                        ) { Text(p, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onImport) { Text(stringResource(R.string.scene_picture_import)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/**
 * "Objects inside" a scroll (docs/m15.1.md §11): a checkbox per name of the scene. Names
 * that cannot be inside a scroll (another scroll, a joystick, an object with physics, the
 * scroll itself) are disabled with the reason. [onApply] gets the chosen names.
 */
@Composable
fun ScrollMembersDialog(scroll: String, choices: List<MemberChoice>, onApply: (Set<String>) -> Unit, onDismiss: () -> Unit) {
    var chosen by remember(choices) { mutableStateOf(choices.filter { it.checked }.map { it.name }.toSet()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        // One line: a two-line title and the explanation would take the whole height of a
        // landscape phone; the explanation scrolls with the list instead.
        title = {
            Text(
                stringResource(R.string.scene_objects_title, scroll),
                style = MaterialTheme.typography.titleLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        text = {
            Column {
                LazyColumn {
                    item {
                        Text(
                            stringResource(R.string.scene_objects_text),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(bottom = 8.dp),
                        )
                    }
                    items(choices) { c ->
                        val on = c.name in chosen
                        fun toggle() {
                            chosen = if (on) chosen - c.name else chosen + c.name
                        }
                        ListItem(
                            leadingContent = { Checkbox(checked = on, onCheckedChange = { toggle() }, enabled = c.enabled) },
                            supportingContent = c.problem?.let { p -> { Text(memberProblemText(p)) } },
                            modifier = if (c.enabled) Modifier.clickable { toggle() } else Modifier,
                        ) {
                            Text(
                                c.name,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                color = if (c.enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { onApply(chosen) }) { Text(stringResource(R.string.scene_apply)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

@Composable
private fun memberProblemText(problem: String): String = stringResource(
    when (problem) {
        "self" -> R.string.scene_member_self
        "scroll" -> R.string.scene_member_scroll
        "joystick" -> R.string.scene_member_joystick
        else -> R.string.scene_member_body
    },
)

/**
 * Rename (§4.7), step 1: the new name, and for a group whether only this object or all of
 * them are renamed. [onNext] gets the name and the group choice; the screen then asks Rust
 * for the lists ([RenameConfirmDialog]).
 */
@Composable
fun RenameDialog(o: SceneObject, doc: SceneDoc, onNext: (String, Boolean) -> Unit, onDismiss: () -> Unit) {
    var value by remember { mutableStateOf(TextFieldValue(o.name, TextRange(0, o.name.length))) }
    var all by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val name = value.text.trim()
    val valid = SceneNames.isValid(name)
    val joins = name != o.name && doc.objects.any { it.name == name }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_rename_title, o.name)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(
                    value = value,
                    onValueChange = { value = it },
                    label = { Text(stringResource(R.string.scene_prop_name)) },
                    singleLine = true,
                    isError = name.isNotEmpty() && !valid,
                    supportingText = {
                        when {
                            name.isNotEmpty() && !valid -> Text(stringResource(R.string.scene_name_invalid))
                            joins -> Text(stringResource(R.string.scene_rename_join, name))
                            else -> Unit
                        }
                    },
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None, imeAction = ImeAction.Done),
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                )
                if (o.group > 1) {
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        SegmentedButton(selected = !all, onClick = { all = false }, shape = SegmentedButtonDefaults.itemShape(0, 2)) {
                            Text(stringResource(R.string.scene_rename_this), maxLines = 1)
                        }
                        SegmentedButton(selected = all, onClick = { all = true }, shape = SegmentedButtonDefaults.itemShape(1, 2)) {
                            Text(pluralStringResource(R.plurals.scene_rename_all, o.group, o.group, o.name), maxLines = 1)
                        }
                    }
                    if (!all) {
                        Text(stringResource(R.string.scene_rename_group_note, o.name), style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onNext(name, all) }, enabled = valid && name != o.name) { Text(stringResource(R.string.scene_rename_next)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
    LaunchedEffect(Unit) {
        delay(100)
        focus.requestFocus()
    }
}

@Composable
private fun PlaceRow(p: Place, onOpen: (Place) -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.small)
            .clickable { onOpen(p) }
            .padding(vertical = 6.dp, horizontal = 4.dp),
    ) {
        Text(stringResource(R.string.scene_place, p.file, p.line), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
        Text(p.text.trim(), style = MaterialTheme.typography.bodySmall, fontFamily = CodeFont, maxLines = 2, overflow = TextOverflow.Ellipsis)
        p.why?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
}

/** Rename, step 2: what will change and what will not; Rename applies it as one undo step. */
@Composable
fun RenameConfirmDialog(
    oldName: String,
    newName: String,
    changed: List<Place>,
    unchanged: List<Place>,
    onOpen: (Place) -> Unit,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_rename_confirm_title, oldName, newName)) },
        text = {
            LazyColumn(Modifier.heightIn(max = 360.dp)) {
                item { Text(pluralStringResource(R.plurals.scene_rename_summary, changed.size, changed.size), style = MaterialTheme.typography.bodyMedium) }
                if (changed.isNotEmpty()) {
                    item { Text(stringResource(R.string.scene_rename_changed), style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 8.dp)) }
                    items(changed) { PlaceRow(it, onOpen) }
                }
                if (unchanged.isNotEmpty()) {
                    item { HorizontalDivider(Modifier.padding(vertical = 8.dp)) }
                    item { Text(stringResource(R.string.scene_rename_unchanged), style = MaterialTheme.typography.titleSmall) }
                    items(unchanged) { PlaceRow(it, onOpen) }
                }
            }
        },
        confirmButton = { TextButton(onClick = onConfirm) { Text(stringResource(R.string.action_rename)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** Delete with a question (§4.4): code still uses the name, or the first member of a group. */
@Composable
fun SceneDeleteDialog(o: SceneObject, uses: List<Place>, onOpen: (Place) -> Unit, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_delete_title, o.name)) },
        text = {
            LazyColumn(Modifier.heightIn(max = 320.dp)) {
                if (o.group > 1 && o.groupFirst) {
                    item { Text(stringResource(R.string.scene_delete_group_first, o.name), style = MaterialTheme.typography.bodyMedium) }
                }
                if (uses.isNotEmpty()) {
                    item { Text(stringResource(R.string.scene_delete_uses, o.name), style = MaterialTheme.typography.bodyMedium) }
                    items(uses) { PlaceRow(it, onOpen) }
                }
            }
        },
        confirmButton = { TextButton(onClick = onConfirm) { Text(stringResource(R.string.action_delete)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
}

/** The objects the editor does not show (§2.5), each with its reason; a tap opens the code. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HiddenSheet(doc: SceneDoc, onOpen: (Int) -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        LazyColumn(Modifier.padding(horizontal = 16.dp)) {
            item { Text(stringResource(R.string.scene_hidden_title), style = MaterialTheme.typography.titleLarge) }
            item {
                Text(
                    stringResource(R.string.scene_hidden_text),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(vertical = 8.dp),
                )
            }
            items(doc.hidden) { h ->
                ListItem(
                    supportingContent = { Text(stringResource(R.string.scene_hidden_line, h.line, h.reason)) },
                    modifier = Modifier.clickable { onOpen(h.line) },
                ) { Text(h.name ?: "—") }
            }
            items(doc.mscn) { m ->
                ListItem { Text(stringResource(R.string.scene_mscn_row, m.name)) }
            }
            item { Spacer(Modifier.height(24.dp)) }
        }
    }
}

/** New scene (§9): the name; the file is `<Name><ext>`. */
@Composable
fun NewSceneDialog(extension: String, existing: List<String>, onCreate: (String) -> Unit, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val clean = ProjectPaths.nfc(name.trim())
    val valid = SceneNames.isSceneName(clean) && existing.none { it.equals(clean, ignoreCase = true) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.scene_new_title)) },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text(stringResource(R.string.dialog_name)) },
                singleLine = true,
                isError = clean.isNotEmpty() && !valid,
                supportingText = {
                    Text(
                        if (clean.isNotEmpty() && !SceneNames.isSceneName(clean)) {
                            stringResource(R.string.scene_new_invalid)
                        } else {
                            stringResource(R.string.scene_new_hint, (clean.ifEmpty { "Level1" }) + extension)
                        },
                    )
                },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None, imeAction = ImeAction.Done),
                modifier = Modifier.fillMaxWidth().focusRequester(focus),
            )
        },
        confirmButton = { TextButton(onClick = { onCreate(clean) }, enabled = valid) { Text(stringResource(R.string.action_create)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_cancel)) } },
    )
    LaunchedEffect(Unit) {
        delay(100)
        focus.requestFocus()
    }
}
